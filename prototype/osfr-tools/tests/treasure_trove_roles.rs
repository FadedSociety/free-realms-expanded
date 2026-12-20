#[path = "support/fight_kit.rs"]
mod fight_kit;

use fight_kit::{BRAWLER, content, enter};
use osfr_tools::encounter::EncounterEngine;

#[test]
fn trove_bruisers_are_present_before_either_home_releases_its_crew() {
    let mut engine = EncounterEngine::load(&content(), None).unwrap();
    engine.load_field_battles(&content().join("field_battles.json")).unwrap();
    engine.set_player_guid(1);
    engine.set_player_job(BRAWLER, 20);
    enter(&mut engine, 14041, 1000);
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let standing = engine.standing_enemies();
    let mut packs = [0, 0];
    for (i, slot) in fight.roster.iter().enumerate() {
        if slot.definition_id != 950108 { continue; }
        assert!(slot.tags.iter().any(|tag| tag == "camp"));
        assert!(standing.iter().any(|enemy| enemy.0 == fight.guid(Some(i))));
        // Seven at the landing, then two by the fire and five guarding the gold.
        packs[usize::from(slot.spot[0] > 290.)] += 1;
    }
    assert_eq!(packs, [7, 7]);

    for (home, crew) in [("camp_home", "camp_crew"), ("den_home", "den_crew")] {
        let mut run = engine.clone();
        let at = fight.roster.iter().find(|slot| slot.key == home).unwrap().spot;
        for now in (1200..=7000).step_by(200) {
            run.tick(at, BRAWLER, now).unwrap();
        }
        let enemies = run.standing_enemies();
        let mut released = 0;
        for (i, slot) in fight.roster.iter().enumerate() {
            if !slot.tags.iter().any(|tag| tag == crew) { continue; }
            let guid = fight.guid(Some(i));
            assert!(!standing.iter().any(|enemy| enemy.0 == guid));
            if enemies.iter().any(|enemy| enemy.0 == guid) {
                // Neither Bruiser nor Wiz-ord credit for a red-clad cart reinforcement.
                assert_eq!(slot.definition_id, 930065);
                released += 1;
            }
        }
        assert_eq!(released, 2, "{home} releases one at a time, about four seconds apart");
        assert!(!run.fight_run().unwrap().exit_is_open());
    }
}
