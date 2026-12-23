//! Opt-in release measurement. Use OSFR_GATEWAY_REFERENCE and run with
//! --release --test load_gameplay -- --ignored --nocapture --test-threads=1.
//! Includes gateway checkpoints and shared field simulation. Excludes sockets, peer
//! delivery, per-viewer reconciliation and disk saves. Sessions replay the same route.
#[path = "common/content_copy.rs"]
mod content_copy;
#[path = "common/gateway_packets.rs"]
mod packets;

use osfr_tools::{gameplay::Gameplay, gateway::Gateway, npc_interaction::NpcInteraction};
use std::{hint::black_box, path::PathBuf, time::Instant};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn sample(name: &str, count: usize, mut op: impl FnMut() -> usize) {
    let rounds = std::env::var("PERF_ROUNDS").map_or(21, |s| s.parse().unwrap());
    for round in 0..rounds + 2 {
        let start = Instant::now();
        let mut observed = 0;
        for _ in 0..count {
            observed += black_box(op());
        }
        let ns = start.elapsed().as_nanos();
        if round >= 2 {
            println!("PERF {name} {} {count} {ns} {observed}", round - 2);
        }
    }
}

#[test]
#[ignore = "requires private reference and release timings"]
fn staged_gameplay() {
    let reference = PathBuf::from(std::env::var_os("OSFR_GATEWAY_REFERENCE").unwrap());
    let path = std::env::temp_dir().join(format!("load-gameplay-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let root = Scratch(path);
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    content_copy::copy_tree(&data.join("content"), &root.0);
    content_copy::copy_tree(&data.join("release"), &root.0);
    // The release journals bind to LF bytes, including on CRLF checkouts.
    for name in ["opening.json", "cooking.json", "forging.json", "smelting.json"] {
        let path = root.0.join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        if text.contains("\r\n") {
            std::fs::write(path, text.replace("\r\n", "\n")).unwrap();
        }
    }
    let folder = &root.0;
    let npc = NpcInteraction::load(&folder.join("npcs"), &folder.join("stores.json")).unwrap();
    let merchant = 9_000_000_028;
    let character = Gateway::reference_state(&reference).unwrap();
    let (_, mut pos) = npc.location(merchant).unwrap();
    pos[0] += 1.8;
    let guid = character.guid;
    let game = Gameplay::load(folder, None).unwrap();
    let mut base = Gateway::load_live(Some(&reference), character, folder, None).unwrap();
    let initial_field = base.take_shared_fields().unwrap();
    let login = packets::login(guid);
    let ready = packets::wrap(&[13, 0]);
    let loaded = packets::wrap(&[10, 0]);
    let enter = |g: &mut Gateway| {
        let mut bytes = 0;
        for p in [&login, &ready, &loaded] {
            let result = g.handle_at(p, 1000).unwrap();
            bytes += result.replies.iter().map(Vec::len).sum::<usize>();
        }
        assert!(bytes > 1000);
        bytes
    };
    println!();
    sample("login", 1, || enter(&mut base.clone()));
    enter(&mut base);
    base.stage_staff_pose(pos, [0.0, 0.0, 1.0], None, 1500).unwrap();
    let now = 2000;
    base.tick_at(now).unwrap();
    let at = base.state().position;
    assert_eq!(at, pos, "benchmark must start at the merchant");
    let moves = [0.1, 0.0].map(|dx| packets::wrap(&packets::move_to(guid, [at[0]+dx, at[1], at[2]])));
    let interact = packets::wrap(&packets::interact(merchant));
    let refresh = packets::wrap(&[165, 0, 8, 0]);
    let mut check = base.clone();
    let menu = check.handle_at(&interact, now + 100).unwrap();
    assert!(menu.replies.iter().any(|p| p[7..].starts_with(&[26,0,9,0])));
    assert!(check.handle_at(&refresh, now + 200).unwrap().replies.iter().any(|p| p[7..].starts_with(&[165,0,9,0])));
    sample("field_clone", 32, || { black_box(initial_field.clone()); 1 });
    sample("checkpoint", 64, || black_box(base.clone()).state().zone_id as usize);
    sample("game_clone", 64, || { black_box(game.clone()); 1 });
    sample("save_encode", 8, || serde_json::to_vec(&base.snapshot()).unwrap().len());
    let step = |g: &mut Gateway, packet: Option<&Vec<u8>>, ms: u64| {
        let mut staged = g.clone();
        let result = match packet {
            Some(p) => staged.handle_at(p, ms),
            None => staged.tick_at(ms),
        }.unwrap();
        let observed = result.replies.iter().map(Vec::len).sum::<usize>() + usize::from(result.state_changed);
        black_box(&result);
        *g = staged;
        observed
    };
    for name in ["tick", "move", "npc", "shop_refresh"] {
        let mut g = base.clone();
        let mut now = now;
        let mut n = 1;
        sample(name, 32, || {
            n += 1;
            now += 50;
            let packet = match name {
                "move" => Some(&moves[n % 2]),
                "npc" => Some(&interact),
                "shop_refresh" => Some(&refresh),
                _ => None,
            };
            let observed = step(&mut g, packet, now);
            if name == "move" {
                assert_eq!(g.state().position[0], at[0] + if n % 2 == 0 {0.1} else {0.0});
            }
            observed
        });
    }
    // Sequential 20 Hz game frames. Each player moves at 10 Hz and visits a merchant
    // and refreshes the store once per second. Same mix at each population.
    for players in [1, 4, 8, 16] {
        let mut clients = vec![base.clone(); players];
        let mut field = initial_field.clone();
        let mut now = now;
        let mut frame = 0;
        let mut latencies = Vec::new();
        sample(&format!("frame_{players}"), 20, || {
            let start = Instant::now();
            let mut events = 0;
            now += 50;
            let mut staged_field = field.clone();
            let participants: Vec<_> = clients.iter().enumerate().map(|(i, g)| {
                let mut p = g.field_participant().unwrap();
                p.guid += i as u64;
                p
            }).collect();
            if let Some(elapsed) = staged_field.due(now) {
                let mut staged = clients.clone();
                for g in &mut staged {
                    events += g.tick_shared_effects(&mut staged_field, now).unwrap().replies.len();
                }
                let (motion, hits) = staged[0].tick_shared_motion(
                    &mut staged_field, &participants, now, elapsed,
                ).unwrap();
                assert!(hits.is_empty(), "the merchant route must stay out of combat");
                events += black_box(motion).replies.len();
                for (g, p) in staged.iter_mut().zip(&participants) {
                    let engaged = staged_field.enemies_targeting(p.guid);
                    events += g.receive_field_damage(0, now, engaged).unwrap().replies.len();
                }
                clients = staged;
            }
            field = staged_field.clone();
            drop(staged_field);
            drop(participants);
            for g in &mut clients {
                events += step(g, None, now);
                if frame % 2 == 0 {
                    events += step(g, Some(&moves[frame / 2 % 2]), now);
                }
                if frame % 20 == 9 {
                    events += step(g, Some(&interact), now);
                } else if frame % 20 == 19 {
                    events += step(g, Some(&refresh), now);
                }
            }
            frame += 1;
            if frame > 40 {
                latencies.push(start.elapsed().as_nanos());
            }
            events
        });
        for ns in latencies {
            println!("FRAME {players} {ns}");
        }
    }
}
