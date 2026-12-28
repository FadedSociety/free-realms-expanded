//! Medic: Shock Paddles and You. Docaloc requires all three volunteers in one cast.
#[path = "common/job_playtest.rs"]
mod job_playtest;
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/quest_battle.rs"]
mod quest_battle;
#[path = "support/quest_loadout.rs"]
mod quest_loadout;
#[path = "support/quest_records.rs"]
mod quest_records;
#[path = "support/quest_training.rs"]
mod quest_training;

use npc_quest_chain::*;
use osfr_tools::{
    abilities::definition_reply,
    encounter::{EncounterPhase, director},
    gameplay::Gameplay,
    quest_engine::QuestStatus,
};
use quest_training::{cast, member, training_fixture};

const MEDIC: i32 = 11;
const DOCALOC: u64 = 9_000_000_071;
const QUEST: u32 = 3_090_023;
const MAP: ZoneQuests = ZoneQuests { default_file: "briarwood.json", files: &[], runtime: &[] };

fn lesson(fixture: &Fixture, mut game: Gameplay, fight: &director::Fight, paddles_kit: bool) {
    let quest = ZoneQuest::from_record(quest_records::shipped_quest(QUEST), DOCALOC, DOCALOC, MEDIC);
    let mut now = 1000;
    let at = MAP.at(CHARACTER, DOCALOC);
    game.initialize_world(&at, now).unwrap();
    MAP.accept(&mut game, CHARACTER, &quest, &mut now);
    // Infected Wounds is also available at level 15. Neither the gateway's
    // direct quest window nor the dialogue-row flow can displace the briefing.
    {
        let mut direct = game.clone();
        direct.open_quests_directly();
        let intro = MAP.talk(&mut direct, CHARACTER, DOCALOC, now);
        assert_eq!(dialogue_body(&intro), 93191);
        assert_eq!(pending_offer(&direct), None);
    }
    let intro = MAP.talk(&mut game, CHARACTER, DOCALOC, now);
    assert_eq!(dialogue_body(&intro), 93191);
    let instructions = MAP.answer(&mut game, CHARACTER, DOCALOC, 1, now + 10);
    assert_eq!(dialogue_body(&instructions), 93350);
    assert_eq!(counts(&game, QUEST), [0, 0, 0]);
    now += 20;
    let ready = MAP.answer(&mut game, CHARACTER, DOCALOC, 1, now);
    assert!(dialogue_closed(&ready.replies));
    assert!(objective_complete(&ready, QUEST, 1) && objective_activated(&ready, QUEST, 2));
    assert_eq!(counts(&game, QUEST), [1, 0, 0]);
    let trained = [&[36, 0, 12, 0][..], &62003_i32.to_le_bytes()].concat();
    let outside = send(&mut game, &at, &trained, now + 10);
    assert!(definition_reply(&outside.replies, 62003).is_none());
    let mut arena = quest_battle::enter(&mut game, &at, DOCALOC, QUEST, &mut now);
    assert_eq!(arena.zone_id, 1243);
    let ability = send(&mut game, &arena, &trained, now + 10);
    assert!(definition_reply(&ability.replies, 62003).is_some());
    let active = game.state().encounter.unwrap().active.unwrap();
    assert_eq!(active.encounter_id, 14098);
    assert_eq!(active.enemies.len(), 3);
    let first = active.enemies.iter().min_by(|a, b| a.position[0].total_cmp(&b.position[0])).unwrap();
    arena.position = first.position;
    now += 1000;
    cast(&mut game, &arena, 0, first.guid, now);
    now += 1000;
    if paddles_kit {
        // Only the westernmost volunteer is inside the six-metre circle. A
        // partial cast must neither spend the super nor remove that volunteer.
        arena.position[0] -= 5.;
        cast(&mut game, &arena, 1, first.guid, now);
    } else {
        // The equipped starter super is Target Vitals, not Shock Paddles.
        cast(&mut game, &arena, 1, first.guid, now);
        arena.position[0] -= 20.;
        cast(&mut game, &arena, 3, first.guid, now + 1);
    }
    assert_eq!(counts(&game, QUEST), [1, 0, 0]);
    let after = game.state().encounter.unwrap().active.unwrap();
    assert_eq!(after.phase, EncounterPhase::Fighting);
    for soldier in &after.enemies {
        assert!(soldier.health > 0 && !soldier.dormant);
    }
    arena.position = first.position;
    now += 1000;
    let hit = cast(&mut game, &arena, if paddles_kit { 1 } else { 3 }, first.guid, now);
    for soldier in &active.enemies {
        assert_eq!(enemy_hp(&hit.replies, soldier.guid), Some(0));
    }
    assert_eq!(counts(&game, QUEST), [1, 1, 0]);
    assert!(objective_complete(&hit, QUEST, 2) && objective_activated(&hit, QUEST, 3));
    let update_count = hit.replies.iter().filter(|p| has_family(p, 49, 9, Some(QUEST))
        && p.get(10..14) == Some(&2_u32.to_le_bytes()[..])).count();
    assert_eq!(update_count, 1, "one credit, not one per victim or alias");
    let index = hit.replies.iter().rposition(|p| p.starts_with(&[36, 0, 5, 0])).unwrap();
    assert_eq!(job_playtest::bar_ids(&hit.replies[..=index])[3], None);
    if game.state().encounter.unwrap().active.unwrap().phase == EncounterPhase::Fighting {
        arena.position = fight.exit_spot();
        now += 500;
        send(&mut game, &arena, &npc_interact(fight.guid(None)), now);
    }
    assert_eq!(game.state().encounter.unwrap().active.unwrap().phase, EncounterPhase::Won);
    quest_battle::leave(&mut game, &arena, &mut now);
    MAP.turn_in(&mut game, CHARACTER, &quest, MEDIC, &mut now);
    assert_eq!(quest_status(&game, QUEST), QuestStatus::Completed);
    fixture.paid_save(&game, &at, QUEST, 1, "shock paddles");
    assert!(game.state().inventory.items.iter().any(|item| item.definition_id == 18652 && item.count == 1));
}

#[test]
fn docaloc_accepts_a_single_three_soldier_hit_from_the_learned_skill_or_equipped_kit() {
    let (fixture, mut state) = training_fixture(MEDIC);
    seed_quest(&mut state, 3_090_019, QuestStatus::Completed, &[1, 1]);
    seed_quest(&mut state, 3_090_020, QuestStatus::Completed, &[6, 1]);
    seed_quest(&mut state, 3_090_021, QuestStatus::Completed, &[1, 1]);
    let fight = director::load_dir(&content_dir()).unwrap().into_iter().find(|f| f.id == 14098).unwrap();
    lesson(&fixture, member(&fixture, state.clone()), &fight, false);
    let weapon = state.inventory.equipment.iter().find(|s| s.profile_id == MEDIC && s.slot == 7).unwrap();
    let item = state.inventory.items.iter_mut().find(|i| i.id == weapon.item_id).unwrap();
    item.definition_id = 75071; // Clear + Shock Paddles, Power 3.
    lesson(&fixture, member(&fixture, state), &fight, true);
}
