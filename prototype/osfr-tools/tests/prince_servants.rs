//! 506rO_mhaSs: two, three, three royal servants, then the Prince himself.
#[path = "support/fight_kit.rs"]
mod fight_kit;
#[path = "support/scratch.rs"]
mod scratch;

use fight_kit::{BRAWLER, content, home};
use osfr_tools::{
    encounter::{EncounterEngine, Rank, is_pickup_guid},
    startup_world::parse_add_npc,
};
use std::collections::BTreeSet;

const PRINCE: u32 = 14086;
const SURFACE: f32 = -2.116;

// Zone 1248: approximate the two banks from the 2 m height samples. A submerged
// destination is not necessarily reachable: the water plane blocks the body.
fn banks() -> osfr_tools::terrain::Terrain {
    use osfr_tools::{obstacles::ZoneObstacles, terrain::{HeightGrid, Terrain}};
    let mut grid = HeightGrid::new([132., 172.], [168., 206.], 2.).unwrap();
    let node = |x: f32, z: f32| {
        let west = -2.7 + 0.5 * (x - 140.);
        let north = if z < 180. { -2.4 + 0.2 * (z - 180.) } else { -2.4 + 0.725 * (z - 180.) };
        [x, west.min(north).min(-0.2), z]
    };
    for x in (132..168).step_by(2) {
        for z in (172..206).step_by(2) {
            let (x, z) = (x as f32, z as f32);
            let a = node(x, z);
            let c = node(x + 2., z + 2.);
            grid.add_triangle([a, node(x + 2., z), c]);
            grid.add_triangle([a, c, node(x, z + 2.)]);
        }
    }
    let water = ZoneObstacles::from_world_triangles(
        vec![[[100., SURFACE, 140.], [260., SURFACE, 140.], [100., SURFACE, 300.]]], 8.,
    ).unwrap();
    let dir = scratch::Scratch::new("prince-banks");
    std::fs::write(dir.path().join("zone_1248.hgt"), grid.to_bytes()).unwrap();
    std::fs::write(dir.path().join("zone_1248.obs"), water.to_bytes()).unwrap();
    Terrain::load(dir.path()).unwrap()
}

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

fn check_tide(engine: &mut EncounterEngine, shared: bool, boss: u64, now: &mut u64, first: bool) {
    let points = &engine.fight_run().unwrap().definition().points;
    let shore = if shared { [148., -0.2, 193.7] } else { points["castle"][0] };
    let pool = points["tide_pools"][usize::from(shared)];
    let hp = |engine: &EncounterEngine| engine.state().active.as_ref().unwrap().enemies.iter()
        .find(|e| e.guid == boss).unwrap().health;
    let before = hp(engine);
    let mut warning = None;
    let mut anchor = None;
    let mut ended = false;
    let mut pulses = 0;
    let mut retreat = false;
    let mut facing_shore = false;
    let mut speech = Vec::new();
    for tick in 1..=84 {
        *now += 250;
        let mut packets;
        let wet = anchor.is_some() && !ended;
        if shared {
            let players = [engine.arena_participant(1, shore).unwrap(),
                engine.arena_participant(2, if wet { pool } else { shore }).unwrap()];
            packets = engine.tick_shared_run(&players, *now);
            for (member, damage, replies) in engine.tick_arena_enemies(&players, *now, 250) {
                if wet && damage > 0 {
                    assert_eq!(member, 2, "dry player hit by the tide");
                    pulses += 1;
                }
                packets.extend(replies);
            }
        } else {
            let enter = wet && pulses < 2;
            packets = advance(engine, false, if enter { pool } else { shore }, *now);
            for hit in packets.iter().filter(|p| wet && p.starts_with(&[32, 0, 7, 0])
                && p[4..12] == boss.to_le_bytes())
            {
                assert!(enter, "the tide followed the player onto dry ground");
                assert_ne!(hit[28..32], [0; 4], "harmless surf at {now}: {hit:?}");
                pulses += 1;
            }
        }
        speech.extend(calls(&packets, boss));
        for p in &packets {
            if p.starts_with(&[125, 0]) && p[2..10] == boss.to_le_bytes() && anchor.is_none() {
                let x = f32::from_le_bytes(p[10..14].try_into().unwrap());
                let z = f32::from_le_bytes(p[18..22].try_into().unwrap());
                let dx = f32::from_le_bytes(p[22..26].try_into().unwrap());
                let dz = f32::from_le_bytes(p[30..34].try_into().unwrap());
                if (x - pool[0]).hypot(z - pool[2]) < 0.11 {
                    facing_shore = dx * (shore[0] - x) + dz * (shore[2] - z) > 0.;
                } else if dx * (pool[0] - x) + dz * (pool[2] - z) > 0. {
                    retreat = true;
                }
            }
            if p.starts_with(&[103, 0]) && p[2..6] == 117009_i32.to_le_bytes() {
                assert_eq!(p[10..14], (if first { 3_i32 } else { 1 }).to_le_bytes());
                assert!(warning.replace(*now).is_none());
            }
            if p.starts_with(&[35, 0, 41, 0]) && p[16..20] == 16282_i32.to_le_bytes() {
                let id = u64::from_le_bytes(p[4..12].try_into().unwrap());
                assert_ne!(id, boss);
                assert!(anchor.replace((id, *now)).is_none());
                assert!(retreat && facing_shore, "boss must move, then face shore before casting");
                assert!(*now >= warning.expect("warning before surf") + 2000);
                let pos = engine.standing_enemies()[0].1;
                assert!((pos[0] - pool[0]).hypot(pos[2] - pool[2]) < 0.11, "wrong bank at {pos:?}");
                assert!(pos[1] < SURFACE && pos[1] + 0.5 > SURFACE, "not wading at {pos:?}");
            }
            if let Some((id, start)) = anchor
                && p.starts_with(&[35, 0, 42, 0]) && p[4..12] == id.to_le_bytes()
            {
                assert_eq!(*now - start, 9000);
                ended = true;
            }
        }
        assert!(engine.open_exit().is_none());
        if tick == 40 {
            assert_eq!(hp(engine), before);
        }
    }
    assert_eq!(speech, if first { vec![116821] } else { vec![] });
    assert!(ended && pulses >= 2, "shared={shared}, first={first}, warning={warning:?}, surf={anchor:?}, ended={ended}, pulses={pulses}, hp={:?}", engine.player_health());
    assert_eq!(hp(engine) > before, first);
    let pos = engine.standing_enemies()[0].1;
    assert!((pos[0] - shore[0]).hypot(pos[2] - shore[2]) < 4., "no return from pool: {pos:?}");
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
        let posts = ["trunk", "north", "south", "castle"].map(|name| fight.points[name][0]);
        let [goal] = fight.objectives.as_slice() else { panic!("only the Prince is a battle goal") };
        assert_eq!(goal.text_id, 116342);
        let [(boss, _, true)] = *engine.standing_enemies().as_slice() else {
            panic!("only the guarded Prince should be on stage");
        };
        let prince = arrival.replies.iter().filter_map(|p| parse_add_npc(p).ok())
            .find(|npc| npc.actor_id == boss).unwrap();
        assert_eq!((prince.name_string_id, prince.model_id), (116195, 4446));
        let piles: Vec<_> = arrival.replies.iter().filter_map(|p| parse_add_npc(p).ok())
            .filter(|npc| npc.name_string_id == 116199).collect();
        assert_eq!(piles.len(), 3);
        for post in &posts[..3] {
            let pile = piles.iter().find(|p| (p.position[0] - post[0]).hypot(p.position[2] - post[2]) < 7.)
                .expect("one visible pile by each servant group");
            assert_eq!((pile.hide_nameplate, pile.unknown_flag_41), (1, 0));
            assert_ne!(pile.disposition, 0);
        }
        let staged: BTreeSet<_> = arrival.replies.iter().filter_map(|p| parse_add_npc(p).ok())
            .filter(|npc| npc.name_string_id == 116198)
            .map(|npc| {
                assert_eq!((npc.model_id, npc.disposition), (470, 1));
                npc.actor_id
            }).collect();
        assert_eq!(staged.len(), 8, "all three groups must be visible before the first order");
        let heading = fight.place.heading;
        let toward = [posts[0][0] - entry[0], posts[0][2] - entry[2]];
        assert!(heading[0] * toward[0] + heading[2] * toward[1] > 0.99 * toward[0].hypot(toward[1]));
        let mut arena = shared.then(|| engine.open_arena(1).unwrap());
        if let Some(arena) = &mut arena {
            assert!(arena.admits());
            arena.members.insert(2);
            assert!(engine.enter_arena(arena, 1));
        }

        let mut dead = BTreeSet::new();
        let mut heart_collected = false;
        let mut tides = Vec::new();
        let mut speech: Vec<_> = calls(&arrival.replies, boss).collect();
        for (index, (count, kind, order)) in [(2, 930074, 116202), (3, 930008, 116205), (3, 930074, 116253), (1, 1408601, 116219)].into_iter().enumerate() {
            let final_phase = dead.len() == 8;
            let mut pack = BTreeSet::new();
            let start = now;
            if index > 0 {
                // A clean kill is not permission to pull the next camp across the map.
                for _ in 0..64 {
                    now += 250;
                    let packets = advance(&mut engine, shared, posts[index - 1], now);
                    assert!(calls(&packets, boss).next().is_none());
                    assert!(matches!(engine.standing_enemies().as_slice(), [(id, _, true)] if *id == boss));
                }
                let at = engine.standing_enemies()[0].1;
                assert!((at[0] - posts[index][0]).hypot(at[2] - posts[index][2]) < 1., "leader stopped at {at:?}");
                let reload = engine.on_zone_ready(BRAWLER, now).unwrap();
                let waiting: BTreeSet<_> = reload.replies.iter().filter_map(|p| parse_add_npc(p).ok())
                    .filter(|npc| npc.name_string_id == 116198 && npc.disposition == 1)
                    .map(|npc| npc.actor_id).collect();
                assert_eq!(waiting, staged.difference(&dead).copied().collect());
            }
            while pack.is_empty() {
                now += 250;
                assert!(now - start <= 30_000, "missing wave after {dead:?}");
                let packets = advance(&mut engine, shared, if index == 0 { entry } else { posts[index] }, now);
                speech.extend(calls(&packets, boss));
                assert!(!packets.iter().filter_map(|p| parse_add_npc(p).ok()).any(|npc| staged.contains(&npc.actor_id)));
                for p in packets.iter().filter(|p| p.starts_with(&[35, 0, 28, 0]) && p[12..16] == [0; 4]) {
                    let id = u64::from_le_bytes(p[4..12].try_into().unwrap());
                    assert!(staged.contains(&id) && !dead.contains(&id) && pack.insert(id));
                }
                let standing = engine.standing_enemies();
                if final_phase {
                    assert!(matches!(standing.as_slice(), [(id, _, false)] if *id == boss));
                    pack.insert(boss);
                    break;
                }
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
                assert_eq!(speech, [order]);
            }
            speech.clear();
            if final_phase {
                engine.set_terrain(Some(std::sync::Arc::new(banks())));
                if shared {
                    for _ in 0..12 {
                        now += 250;
                        let players = [1, 2].map(|id| engine.arena_participant(id, [148., -0.2, 193.7]).unwrap());
                        engine.tick_shared_run(&players, now);
                        engine.tick_arena_enemies(&players, now, 250);
                    }
                }
            }
            while !pack.is_empty() {
                assert!(engine.open_exit().is_none());
                let (target, at, _) = engine.standing_enemies().into_iter().find(|e| !e.2).unwrap();
                assert!(pack.contains(&target));
                now += 1000;
                assert!(now - start <= if final_phase { 90_000 } else { 60_000 }, "phase stalled on {target}");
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
                if final_phase && let [line @ (116220 | 116429)] = speech.as_slice() {
                    let first = *line == 116220;
                    check_tide(&mut engine, shared, boss, &mut now, first);
                    speech.clear();
                    tides.push(first);
                }
            }
        }
        assert!(speech.is_empty() && heart_collected);
        assert_eq!(tides, [true, false]);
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
