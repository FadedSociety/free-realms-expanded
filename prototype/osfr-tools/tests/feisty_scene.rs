//! Yoxys3l0-vg 134–154s: the exit is open at 9/10. Restore Nature is still playable.
#[path = "support/fight_kit.rs"]
mod fight_kit;

use fight_kit::{BRAWLER, click, content, enter, spawned};
use osfr_tools::encounter::{EncounterEngine, EncounterPhase, FightFact, director::fight::GoalState};

#[test]
fn the_tenth_essence_blooms_after_the_last_floren_falls() {
    let dir = content();
    let mut engine = EncounterEngine::load(&dir, None).unwrap();
    engine.load_behaviours(&dir.join("behaviours.json")).unwrap();
    engine.set_player_guid(1);
    engine.set_player_job(BRAWLER, 20);
    enter(&mut engine, 14082, 1000);
    engine.toggle_god();
    let arrival = engine.fight_run().unwrap().definition().place.arrive;
    let opening = engine.standing_enemies();
    assert_eq!(opening.len(), 10);
    let mut now = 112_000;
    engine.tick(arrival, BRAWLER, now).unwrap();
    assert_eq!(engine.standing_enemies(), opening, "the whole clearing rushed the entrance");
    let bubbles = engine.fight_run().unwrap().freeable();
    for (guid, spot) in bubbles.into_iter().take(9) {
        now += 100;
        engine.handle(&click(guid), 1, spot, BRAWLER, now).unwrap();
    }
    let bonus = |engine: &EncounterEngine| engine.fight_run().unwrap().goal("nature").unwrap();
    assert_eq!(bonus(&engine), (GoalState::Active, 9, 10));
    for _ in 0..80 {
        let Some((guid, spot, _)) = engine.standing_enemies().into_iter().next() else { break };
        now += 1000;
        engine.attack(guid, spot, BRAWLER, 0, now).unwrap();
    }
    let door = engine.open_exit().expect("no bubble should gate the exit");
    let door_guid = engine.fight_run().unwrap().definition().guid(None);
    assert_eq!(bonus(&engine), (GoalState::Active, 9, 10));

    now += 40_000;
    engine.tick(door, BRAWLER, now).unwrap();
    assert_eq!(engine.run_phase(), Some(EncounterPhase::Fighting));
    let (guid, spot) = engine.fight_run().unwrap().freeable()[0];
    let use_bubble = click(guid);
    engine.handle(&use_bubble, 1, arrival, BRAWLER, now + 100).unwrap();
    assert_eq!(bonus(&engine), (GoalState::Active, 9, 10), "remote click");
    let pop = engine.handle(&use_bubble, 1, spot, BRAWLER, now + 200).unwrap();
    assert_eq!(bonus(&engine), (GoalState::Done, 10, 10));
    assert!(pop.kills.is_empty());
    assert!(!pop.facts.iter().any(|f| matches!(f, FightFact::Freed { .. })));
    assert!(pop.replies.iter().any(|p| p.starts_with(&[35, 0, 16, 0]) && p[20..24] == 195_i32.to_le_bytes()));
    let flower = |p: &&Vec<u8>| p.starts_with(&[35, 0, 2, 0])
        && osfr_tools::startup_world::parse_add_npc(p).unwrap().model_id == 245;
    assert_eq!(pop.replies.iter().filter(flower).count(), 1);
    let again = engine.handle(&use_bubble, 1, spot, BRAWLER, now + 300).unwrap();
    assert!(spawned(&again.replies).is_empty(), "spent bubble bloomed twice");
    engine.handle(&click(door_guid), 1, door, BRAWLER, now + 400).unwrap();
    assert_eq!(engine.run_phase(), Some(EncounterPhase::Won));
}
