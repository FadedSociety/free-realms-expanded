//! 506rO_mhaSs: two, three, three royal servants, then the Prince himself.
#[path = "support/fight_kit.rs"]
mod fight_kit;

use fight_kit::{BRAWLER, content, home};
use osfr_tools::{
    encounter::{EncounterEngine, Rank, is_pickup_guid},
    startup_world::parse_add_npc,
};
use std::collections::BTreeSet;

const PRINCE: u32 = 14086;

fn advance(engine: &mut EncounterEngine, shared: bool, at: [f32; 3], now: u64) -> Vec<Vec<u8>> {
    if shared {
        let party = [1, 2].map(|id| engine.arena_participant(id, at).unwrap());
        let mut replies = engine.tick_shared_run(&party, now);
        replies.extend(engine.tick(at, BRAWLER, now).unwrap().replies);
        replies
    } else {
        engine.tick(at, BRAWLER, now).unwrap().replies
    }
}

fn calls(packets: &[Vec<u8>], boss: u64) -> impl Iterator<Item = i32> + '_ {
    packets.iter().filter_map(move |p| {
        if !p.starts_with(&[15, 0, 4, 0]) || p[4..12] != boss.to_le_bytes() {
            return None;
        }
        assert_eq!(p[18..23], [1, 1, 0, 0, 0], "red HUD speech");
        Some(i32::from_le_bytes(p[12..16].try_into().unwrap()))
    })
}

#[test]
fn royal_servants_release_the_same_prince_once_in_solo_and_party() {
    let dir = content();
    let mut game = EncounterEngine::load(&dir, None).unwrap();
    game.load_behaviours(&dir.join("behaviours.json")).unwrap();
    game.load_field_battles(&dir.join("field_battles.json")).unwrap();
    game.load_power_ups(&dir.join("power_ups.json")).unwrap();
    game.prepare_fights().unwrap();
    let mut origin = home();
    origin.position = game.entrances().unwrap().entrances.iter()
        .find(|row| row.fight == Some(PRINCE)).unwrap().at;
    game.set_player_guid(origin.guid);
    game.set_player_job(BRAWLER, 20);
    for shared in [false, true] {
        let mut engine = game.clone();
        let entry = engine.begin(PRINCE, origin.clone(), BRAWLER).unwrap().zoning.unwrap().position;
        let mut now = 1000;
        let arrival = engine.on_zone_ready(BRAWLER, now).unwrap();
        let fight = engine.fight_run().unwrap().definition();
        let gap = fight.pacing.as_ref().unwrap().wave_gap_ms;
        let [goal] = fight.objectives.as_slice() else { panic!("only the Prince is a battle goal") };
        assert_eq!(goal.text_id, 116342);
        let [(boss, _, true)] = *engine.standing_enemies().as_slice() else {
            panic!("only the guarded Prince should be on stage");
        };
        let prince = arrival.replies.iter().filter_map(|p| parse_add_npc(p).ok())
            .find(|npc| npc.actor_id == boss).unwrap();
        assert_eq!((prince.name_string_id, prince.model_id), (116195, 4446));
        let mut arena = shared.then(|| engine.open_arena(1).unwrap());
        if let Some(arena) = &mut arena {
            assert!(arena.admits());
            arena.members.insert(2);
            assert!(engine.enter_arena(arena, 1));
        }

        let mut dead = BTreeSet::new();
        let mut heart_collected = false;
        let mut speech: Vec<_> = calls(&arrival.replies, boss).collect();
        for (count, kind, order) in [(2, 930074, 116202), (3, 930008, 116205), (3, 930074, 116253), (1, 1408601, 116219)] {
            let final_phase = dead.len() == 8;
            let mut pack = BTreeSet::new();
            let start = now;
            if final_phase {
                assert!(matches!(engine.standing_enemies().as_slice(), [(id, _, false)] if *id == boss));
                pack.insert(boss);
            }
            while pack.is_empty() {
                now += 250;
                assert!(now - start <= 30_000, "missing wave after {dead:?}");
                let packets = advance(&mut engine, shared, entry, now);
                speech.extend(calls(&packets, boss));
                for npc in packets.iter().filter_map(|p| parse_add_npc(p).ok()) {
                    assert_eq!((npc.name_string_id, npc.model_id), (116198, 470));
                    assert!(npc.actor_id != boss && !dead.contains(&npc.actor_id) && pack.insert(npc.actor_id));
                }
                let standing = engine.standing_enemies();
                assert!(standing.iter().any(|e| e.0 == boss && e.2));
                assert_eq!(standing.len(), 1 + pack.len());
                for (i, (_, at, _)) in standing.iter().enumerate() {
                    for (_, other, _) in &standing[..i] {
                        assert!((at[0] - other[0]).hypot(at[2] - other[2]) > 1., "stacked actors");
                    }
                }
            }
            assert_eq!(pack.len(), count);
            if dead.is_empty() {
                assert_eq!(speech, [116200, 116201, 116202]);
            } else {
                if !final_phase {
                    assert!((gap..gap + 250).contains(&(now - start)), "must respect paced gap");
                }
                assert_eq!(speech, [order]);
            }
            speech.clear();
            while !pack.is_empty() {
                assert!(engine.open_exit().is_none());
                let (target, at, _) = engine.standing_enemies().into_iter().find(|e| !e.2).unwrap();
                assert!(pack.contains(&target));
                now += 1000;
                assert!(now - start <= 60_000, "phase stalled on {target}");
                let hit = engine.attack(target, at, BRAWLER, 0, now).unwrap();
                speech.extend(calls(&hit.replies, boss));
                for kill in hit.kills {
                    assert!(pack.remove(&kill.guid) && dead.insert(kill.guid));
                    assert_eq!((kill.kind, kill.fight, kill.solo), (kind, Some(PRINCE), !shared));
                    assert_eq!(kill.rank, if final_phase { Rank::Boss } else { Rank::Normal });
                }
                // Do not pin a random servant drop. If none drop a heart the boss's
                // guaranteed heart has the full budget. Walk over the first actual one.
                if !heart_collected && let Some(heart) = hit.replies.iter()
                    .filter_map(|p| parse_add_npc(p).ok())
                    .find(|n| is_pickup_guid(n.actor_id) && n.model_id == 736)
                {
                    let [x, y, z, _] = heart.position;
                    let pickup = engine.tick([x, y, z], BRAWLER, now).unwrap();
                    assert!(pickup.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0])
                        && p[6..14] == heart.actor_id.to_le_bytes()));
                    assert!(pickup.kills.is_empty());
                    heart_collected = true;
                }
                speech.extend(calls(&advance(&mut engine, shared, at, now), boss));
            }
        }
        assert!(speech.is_empty() && heart_collected);
        assert_eq!(dead.len(), 9);
        assert!(engine.standing_enemies().is_empty());
        let door = engine.open_exit().expect("the Prince opens the exit");
        advance(&mut engine, shared, entry, now + 500);
        if shared {
            let party = [1, 2].map(|id| engine.arena_participant(id, door).unwrap());
            engine.tick_shared_run(&party, now + 1000);
        }
        let win = engine.tick(door, BRAWLER, now + 1000).unwrap();
        assert_eq!(win.win_completed, Some(PRINCE));
        if let Some(arena) = &mut arena {
            engine.leave_arena(arena);
            assert!(arena.won());
        }
        assert_eq!(engine.exit().unwrap().zoning.unwrap().position, origin.position);
        assert_eq!(engine.pickup_count(), 0);
    }
}
