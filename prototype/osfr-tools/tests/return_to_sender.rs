#[path = "support/fight_kit.rs"]
mod fight_kit;

use fight_kit::{BRAWLER, content, home};
use osfr_tools::{
    encounter::{EncounterEngine, Rank},
    startup_world::parse_add_npc,
};

#[test]
fn six_operatives_then_mailbit_give_only_six_bounty_kills() {
    let dir = content();
    let mut engine = EncounterEngine::load(&dir, None).unwrap();
    engine.load_behaviours(&dir.join("behaviours.json")).unwrap();
    engine.load_field_battles(&dir.join("field_battles.json")).unwrap();
    engine.set_player_guid(1);
    engine.set_player_job(BRAWLER, 20);
    let starter = 100000004097;
    let (_, name, name_id, model, _, _) = engine.entrance_spawners().into_iter()
        .find(|s| s.0 == starter).expect("Evil Postman at the river fork");
    assert_eq!((name.as_str(), name_id, model), ("Evil Postman", 384822, 881));
    let (fight, open) = engine.entrance(starter).unwrap();
    assert!(open);
    let zone = engine.begin(fight, home(), BRAWLER).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "sg_random_encounter_clearing");
    let mut now = 1000;
    let ready = engine.on_zone_ready(BRAWLER, now).unwrap();
    engine.toggle_god();
    let spawns: Vec<_> = ready.replies.iter().filter_map(|p| parse_add_npc(p).ok()).collect();
    let boss = spawns.iter().find(|s| s.name_string_id == 384257).expect("Mailbit visible on arrival");
    assert_eq!((boss.npc_name.as_str(), boss.model_id), ("Mailbit", 881));

    let mut operatives = [0; 2];
    for n in 0..7 {
        let enemies = engine.standing_enemies();
        let (_, _, guarded) = enemies.iter().find(|e| e.0 == boss.actor_id).unwrap();
        assert_eq!(*guarded, n < 6, "Mailbit after {n} kills");
        assert!(engine.open_exit().is_none());
        let (guid, at, _) = enemies.into_iter().find(|e| !e.2).unwrap();
        if n == 6 {
            assert_eq!(guid, boss.actor_id);
            // Let the boss cast before the high-level Brawler finishes him.
            let landed = (0..120).any(|_| {
                now += 100;
                engine.tick(at, BRAWLER, now).unwrap().replies.iter().any(|p| {
                    p.starts_with(&[35, 0, 16, 0]) && p[4..12] == guid.to_le_bytes()
                        && p[20..24] == 15207_i32.to_le_bytes()
                })
            });
            assert!(landed, "Mailbit's Explosive Throw lands at the player");
        }
        let kill = (0..150).find_map(|_| {
            now += 1000;
            engine.attack(guid, at, BRAWLER, 0, now).unwrap().kills.into_iter().find(|k| k.guid == guid)
        }).expect("defeat the selected enemy");
        assert_eq!((kill.fight, kill.job), (Some(14040), 43));
        if n < 6 {
            assert_eq!(kill.kind, 950107);
            assert_ne!(kill.rank, Rank::Boss);
            let npc = spawns.iter().find(|s| s.actor_id == guid).unwrap();
            assert_eq!((npc.npc_name.as_str(), npc.name_string_id), ("PCA Operative", 383059));
            match npc.model_id {
                881 => operatives[0] += 1,
                877 => operatives[1] += 1,
                model => panic!("unexpected Operative model {model}"),
            }
        } else {
            assert_ne!(kill.kind, 950107, "the boss must not advance the bounty");
            assert_eq!(kill.rank, Rank::Boss);
        }
        now += 100;
        engine.tick(at, BRAWLER, now).unwrap();
    }
    assert_eq!(operatives, [3, 3]);
    assert!(engine.open_exit().is_some());
}
