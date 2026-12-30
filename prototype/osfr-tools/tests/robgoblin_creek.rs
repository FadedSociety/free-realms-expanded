use osfr_tools::{encounter::EncounterEngine, startup_world::parse_add_npc};

#[path = "support/fight_kit.rs"]
mod fight_kit;

#[test]
fn creek_nameplates_match_the_two_warrior_kill_counters() {
    const WARRIOR: i32 = 32;
    let dir = fight_kit::content();
    let mut engine = EncounterEngine::load(&dir, None).unwrap();
    engine.load_behaviours(&dir.join("behaviours.json")).unwrap();
    engine.load_field_battles(&dir.join("field_battles.json")).unwrap();
    engine.set_player_job(WARRIOR, 20);
    engine.set_player_guid(8);
    let (fight, open) = engine.entrance(100003100016).unwrap();
    assert!(open);
    let zone = engine.begin(fight, fight_kit::home(), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!((zone.zone_id, zone.name.as_str()), (1243, "sg_random_encounter_creek"));
    let ready = engine.on_zone_ready(WARRIOR, 0).unwrap();
    let spawns: Vec<_> = ready.replies.iter().filter_map(|p| parse_add_npc(p).ok()).collect();
    let mut counts = [0; 2];
    let mut now = 0;
    let mut position = zone.position;
    for _ in 0..180 {
        now += 1000;
        engine.tick(position, WARRIOR, now).unwrap();
        if engine.open_exit().is_some() {
            break;
        }
        let Some((guid, at, _)) = engine.standing_enemies().first().copied() else { continue };
        position = at;
        for kill in engine.attack(guid, at, WARRIOR, 0, now).unwrap().kills {
            assert_eq!((kill.fight, kill.job), (Some(14087), 32));
            let spawn = spawns.iter().find(|s| s.actor_id == kill.guid).expect("present on arrival");
            let (index, name, name_id, skin) = match kill.kind {
                // The current PC locale has no singular Fishmonger. Its literal must survive 35/2.
                1408702 => (0, "Robgoblin Fishmonger", 0, "Colander"),
                1408703 => (1, "Robgoblin Fisherman", 73039, "Bald"),
                kind => panic!("unexpected creek kill {kind}"),
            };
            assert_eq!((spawn.npc_name.as_str(), spawn.name_string_id), (name, name_id));
            assert_eq!((spawn.hide_nameplate, spawn.unknown_flag_41), (0, 1), "{name}");
            assert_eq!((spawn.model_id, spawn.texture_alias.as_str()), (189, skin));
            counts[index] += 1;
        }
    }
    assert!(engine.open_exit().is_some());
    assert_eq!(counts, [4, 7], "one clear, not the full contract totals");
}
