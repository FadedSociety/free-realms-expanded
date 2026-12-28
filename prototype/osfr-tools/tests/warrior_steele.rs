//! Steele's four moves are trained Warrior abilities, not four different weapon drops.
//! Exercise the shipped quest, bar, dungeon and reward path through ordinary client requests.
#[path = "common/combat_scale.rs"]
mod combat_scale;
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
use quest_training::{cast, member, training_fixture};

use npc_quest_chain::*;
use osfr_tools::{
    abilities::definition_reply,
    character_store::CharacterState,
    encounter::{EncounterPhase, director::{self, entrances::Table}},
    gameplay::{Gameplay, Outcome},
    quest_engine::QuestStatus,
};

const QUEST: u32 = 3_150_020;
const WARRIOR: i32 = 32;
const MAP: ZoneQuests = ZoneQuests { default_file: "snowhill.json", files: &[], runtime: &[] };

fn player() -> (Fixture, Gameplay) {
    let (fixture, mut state) = training_fixture(WARRIOR);
    // Steele's two earlier offers and the immediate prerequisite, Asking Old Folks.
    seed_quest(&mut state, 3_150_005, QuestStatus::Completed, &[1]);
    seed_quest(&mut state, 3_150_007, QuestStatus::Completed, &[1, 1]);
    seed_quest(&mut state, 3_150_019, QuestStatus::Completed, &[1, 1, 1]);
    let game = member(&fixture, state);
    (fixture, game)
}

fn training_bar(out: &Outcome, expected: Option<i32>) {
    let index = out.replies.iter().rposition(|p| p.starts_with(&[36, 0, 5, 0])).expect("bar refresh");
    let ids = job_playtest::bar_ids(&out.replies[..=index]);
    assert!(ids[0].is_some() && ids[1].is_some(), "retain Power Slash and Quake");
    assert_eq!(ids[3], expected);
    if let Some(id) = expected {
        assert!(definition_reply(&out.replies[..index], id).is_some(), "definition before bar");
    }
}

fn interrupts(game: &Gameplay, arena: &CharacterState, now: u64) {
    let mut quit = game.clone();
    training_bar(&send(&mut quit, arena, &quest_abandon(QUEST), now), None);
    let mut leave = game.clone();
    let instance = game.state().encounter.unwrap().active.unwrap().instance_id;
    let mut packet = vec![41, 0, 109, 0, 0, 0, 0, 0];
    packet.extend(instance.to_le_bytes());
    let back = send(&mut leave, arena, &packet, now);
    assert!(back.zoning.is_some());
    training_bar(&back, None);
    let request = [&[36, 0, 12, 0][..], &62004_i32.to_le_bytes()].concat();
    let outside = character_at(0, back.zoning.unwrap().position);
    leave.initialize_world(&outside, now + 1).unwrap();
    let lookup = send(&mut leave, &outside, &request, now + 2);
    assert!(definition_reply(&lookup.replies, 62004).is_none());
}

#[test]
fn steele_to_fastvi_one_weapon_four_moves_and_a_lethal_shout() {
    let (fixture, mut game) = player();
    let quest = ZoneQuest::from_record(quest_records::shipped_quest(QUEST), 9_000_000_208, 9_000_000_085, WARRIOR);
    let mut now = 1_000;
    game.initialize_world(&MAP.at(CHARACTER, quest.giver), now).unwrap();
    MAP.accept(&mut game, CHARACTER, &quest, &mut now);
    let doors = Table::load(&content_dir()).unwrap().unwrap();
    let door = doors.entrances.iter().find(|d| d.fight == Some(14027)).unwrap();
    let fight = director::load_dir(&content_dir()).unwrap().into_iter().find(|f| f.id == 14027).unwrap();
    let (slot, boss) = fight.roster.iter().enumerate().find(|(_, a)| a.definition_id == 950060).unwrap();
    let chillblaine = fight.guid(Some(slot));
    let mut arena = quest_battle::enter(&mut game, &character_at(0, door.at), door.guid, QUEST, &mut now);
    let sites = pickups("quest-fastvi-weapons-q3150020");
    assert_eq!(sites.len(), 6);
    for (i, site) in sites.iter().enumerate() {
        arena.position = site.position;
        arena.position[0] += 1.5;
        now += 100;
        game.update_npc_visibility(&arena).unwrap();
        let picked = send(&mut game, &arena, &npc_interact(site.guid), now);
        assert!(removed(&picked, site.guid));
        assert_eq!(counts(&game, QUEST)[0], i as u32 + 1);
        if i == 5 {
            training_bar(&picked, Some(62004));
        } else {
            assert!(definition_reply(&picked.replies, 62004).is_none());
        }
    }
    interrupts(&game, &arena, now + 1);
    let wolf = fight.roster.iter().position(|a| a.key == "wolf_b1").unwrap();
    arena.position = fight.roster[wolf].spot;
    now += 100;
    let wrong = cast(&mut game, &arena, 3, fight.guid(Some(wolf)), now);
    assert!(enemy_hp(&wrong.replies, fight.guid(Some(wolf))).is_none());
    arena.position = boss.spot;
    let sleeping = cast(&mut game, &arena, 3, chillblaine, now + 1);
    assert!(enemy_hp(&sleeping.replies, chillblaine).is_none());
    // Teek speaks on approach. The cave script wakes Chillblaine 2.8 s later.
    for _ in 0..32 {
        now += 100;
        game.tick(&arena, now).unwrap();
    }
    let stale = cast(&mut game, &arena, 3, u64::MAX, now);
    assert!(enemy_hp(&stale.replies, chillblaine).is_none());
    assert_eq!(counts(&game, QUEST), [6, 0, 0, 0, 0, 0, 0]);
    send(&mut game, &arena, &npc_interact(chillblaine), now + 1);
    for (index, next) in [62005, 62006, 62007].into_iter().enumerate() {
        now += 1_000;
        let target = if index == 0 { CHARACTER } else { chillblaine };
        let hit = cast(&mut game, &arena, 3, target, now);
        assert!(enemy_hp(&hit.replies, chillblaine).unwrap() > 0);
        assert!(objective_complete(&hit, QUEST, index as u32 + 2));
        training_bar(&hit, Some(next));
        let retry = cast(&mut game, &arena, 3, chillblaine, now);
        assert!(enemy_hp(&retry.replies, chillblaine).is_none(), "same swing, new key binding");
        assert_eq!(counts(&game, QUEST)[index + 2], 0);
    }
    // An ordinary Shout closes only the last casting objective and clears its key.
    let mut early = game.clone();
    let nonlethal = cast(&mut early, &arena, 3, chillblaine, now + 1_000);
    training_bar(&nonlethal, None);
    assert_eq!(counts(&early, QUEST), [6, 1, 1, 1, 1, 0, 0]);
    // Power Slash on the equipped Power 2 sword hits for less than one level-15
    // Shout. Leave the latter as the actual killing blow, without editing a save.
    let shout_damage = combat_scale::strike(WARRIOR, 15);
    for _ in 0..600 {
        now += 1_000;
        let basic = cast(&mut game, &arena, 0, chillblaine, now);
        let hp = enemy_hp(&basic.replies, chillblaine).expect("landed Power Slash");
        assert_ne!(hp, 0);
        if hp <= shout_damage {
            break;
        }
    }
    now += 1_000;
    let last = cast(&mut game, &arena, 3, chillblaine, now);
    assert_eq!(enemy_hp(&last.replies, chillblaine), Some(0));
    assert!(objective_complete(&last, QUEST, 5) && objective_complete(&last, QUEST, 6));
    assert_eq!(counts(&game, QUEST), [6, 1, 1, 1, 1, 1, 0]);
    arena.position = fight.exit_spot();
    now += 500;
    send(&mut game, &arena, &npc_interact(fight.guid(None)), now);
    assert_eq!(game.state().encounter.unwrap().active.unwrap().phase, EncounterPhase::Won);
    quest_battle::leave(&mut game, &arena, &mut now);
    MAP.turn_in(&mut game, CHARACTER, &quest, WARRIOR, &mut now);
    assert_eq!(quest_status(&game, QUEST), QuestStatus::Completed);
    let player = MAP.at(CHARACTER, quest.turnin);
    let inventory = fixture.paid_save(&game, &player, QUEST, 1, "Steele").inventory;
    for item in [46869, 46064] {
        assert!(inventory.items.iter().any(|i| i.definition_id == item && i.count > 0));
    }
}
