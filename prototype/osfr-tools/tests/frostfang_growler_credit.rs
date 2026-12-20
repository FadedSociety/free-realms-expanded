//! Growler Encroachment reaches 30 in one battle, before the Alpha falls (SB9kDl0GN9w 778s).
#[path = "support/fight_kit.rs"]
mod fight_kit;

use fight_kit::{BRAWLER, click, content, enter};
use osfr_tools::{
    encounter::EncounterEngine,
    quest_engine::{CharacterEligibility, QuestEngine, QuestEvent, QuestProgress, QuestStatus},
};

#[test]
fn the_pack_credits_gerolds_hunt_before_the_alpha_opens_the_exit() {
    const QUEST: u32 = 3_030_012;
    const FIGHT: u32 = 12_365;
    let load = |saved| {
        let eligibility = CharacterEligibility {
            player_level: 20,
            nonmember_quest_limit: 30,
            member_quest_limit: 30,
            ..Default::default()
        };
        QuestEngine::from_split_content(&content(), 1, eligibility, saved).unwrap()
    };
    let mut saved = load(None).state().clone();
    saved.quests.insert(QUEST, QuestProgress {
        status: QuestStatus::Active,
        counts: vec![0, 0],
    });
    let mut quest = load(Some(saved));
    let mut engine = EncounterEngine::load(content(), None).unwrap();
    engine.prepare_fights().unwrap();
    engine.set_player_job(BRAWLER, 20);
    let mut now = 1_000;
    enter(&mut engine, FIGHT, now);
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let alpha = fight.guid(Some(fight.roster.iter().position(|s| s.boss).unwrap()));
    let mut pack = [0_u32; 3];
    while !engine.fight_run().unwrap().exit_is_open() {
        now += 700;
        assert!(now < 600_000, "the pack never cleared");
        let enemies = engine.standing_enemies();
        if let Some((guid, at, _)) = enemies.iter().copied().find(|e| e.0 != alpha || enemies.len() == 1) {
            let hit = engine.attack(guid, at, BRAWLER, 0, now).unwrap();
            for fact in hit.kills {
                assert_eq!(fact.fight, Some(FIGHT));
                match fact.kind {
                    930081 => {
                        pack[0] += 1;
                        let mut archer = fact.clone();
                        archer.job = 2;
                        quest.on_event(QuestEvent::Kill { fact: archer }).unwrap();
                        let mut elsewhere = fact.clone();
                        elsewhere.fight = Some(14019);
                        quest.on_event(QuestEvent::Kill { fact: elsewhere }).unwrap();
                        assert_eq!(quest.progress(QUEST).unwrap().counts, [0, 0]);
                    }
                    2529 => pack[1] += 1,
                    930080 => pack[2] += 1,
                    _ if fact.guid == alpha => continue,
                    kind => panic!("unexpected wolf {kind}"),
                }
                quest.on_event(QuestEvent::Kill { fact }).unwrap();
                let credited = pack.iter().sum::<u32>();
                assert_eq!(quest.progress(QUEST).unwrap().counts, [credited.min(30), 0]);
                if credited == 30 {
                    assert!(!engine.fight_run().unwrap().exit_is_open());
                    assert!(engine.standing_enemies().iter().any(|e| e.0 == alpha));
                    assert_eq!(quest.current_objectives(QUEST)[0].id, 2);
                }
            }
        }
        engine.tick(fight.place.arrive, BRAWLER, now + 100).unwrap();
    }
    assert_eq!(pack, [1, 27, 8]);
    let won = engine.handle(&click(fight.guid(None)), 1, fight.exit_spot(), BRAWLER, now + 5_000).unwrap();
    assert_eq!(won.win_completed, Some(FIGHT));
    assert_eq!(quest.state().pending_turnin, None);
    quest.on_event(QuestEvent::TalkToNpc { npc_id: 9_000_000_098 }).unwrap();
    assert_eq!(quest.state().pending_turnin, Some(QUEST));
}
