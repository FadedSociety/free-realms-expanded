#[path = "support/fight_kit.rs"]
mod fight_kit;
#[path = "common/gateway_packets.rs"]
#[allow(dead_code)]
mod gateway_packets;

use fight_kit::{BRAWLER, content, enter};
use osfr_tools::{
    encounter::{EncounterEngine, Rank},
    startup_world::parse_add_npc,
};

#[test]
fn hideout_guard_variants_share_credit_but_the_patrolman_does_not() {
    let root = content();
    let mut engine = EncounterEngine::load(&root, None).unwrap();
    engine.load_field_battles(&root.join("field_battles.json")).unwrap();
    engine.set_player_guid(1);
    engine.set_player_job(BRAWLER, 20);
    let mut now = 2_000;
    let ready = enter(&mut engine, 13002, now);
    engine.toggle_god();

    let mut small = 0;
    let mut big = 0;
    for packet in ready.iter().filter(|p| p.starts_with(&[35, 0, 2, 0])) {
        let npc = parse_add_npc(packet).unwrap();
        match npc.name_string_id {
            22247 | 440716 => {
                assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (1, 0));
                small += 1;
            }
            139345 => big += 1,
            _ => {}
        }
    }
    assert_eq!((small, big), (68, 5));

    // bCHQ7gzDH2E 118–122s: the sentry shares a mesh with the patrolman,
    // but its name and credit belong with the vest-wearing guard in the pack.
    for (key, name, model, kind, line) in [
        ("sentry", 22247, 199, 1_300_223, Some(22254_i32)),
        ("guard4", 22247, 200, 1_300_223, Some(22255)),
        ("guard2", 440716, 199, 3460, None),
    ] {
        let fight = engine.fight_run().unwrap().definition();
        let i = fight.roster.iter().position(|s| s.key == key).unwrap();
        let guid = fight.guid(Some(i));
        let packet = ready.iter().find(|p| {
            p.starts_with(&[35, 0, 2, 0]) && p[4..12] == guid.to_le_bytes()
        }).unwrap();
        let npc = parse_add_npc(packet).unwrap();
        assert_eq!((npc.name_string_id, npc.model_id), (name, model), "{key}");
        if let Some(text) = line {
            let spot = fight.roster[i].spot;
            let mut spoken = 0;
            for _ in 0..10 {
                now += 200;
                let tick = engine.tick(spot, BRAWLER, now).unwrap();
                spoken += tick.replies.iter().map(|p| gateway_packets::body(p)).filter(|p| {
                    p.starts_with(&[15, 0, 4, 0]) && p[4..12] == guid.to_le_bytes()
                        && p[12..16] == text.to_le_bytes()
                }).count();
            }
            assert_eq!(spoken, 1, "{key}");
        }
        let kill = (0..150).find_map(|_| {
            now += 700;
            let (_, at, _) = engine.standing_enemies().into_iter().find(|e| e.0 == guid).unwrap();
            engine.attack(guid, at, BRAWLER, 0, now).unwrap().kills.into_iter().find(|k| k.guid == guid)
        }).expect("defeat the selected minion");
        assert_eq!((kill.kind, kill.rank, kill.fight, kill.job), (kind, Rank::Minion, Some(12360), 43));
    }
    let run = engine.fight_run().unwrap();
    assert_eq!(run.goal("bonus").unwrap().1, 0);
    assert!(!run.exit_is_open());
}
