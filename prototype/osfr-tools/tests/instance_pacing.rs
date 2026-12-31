//! The owner's instance pacing (rc-0136, 2026-11-11): every instance fight a player enters
//! from the overworld (a battle starter's fight, or a field battle's own marker) is won solo
//! at its recommended level in 60 to 150 seconds, by the simulator's player with the job's
//! real rotation (`EncounterEngine::simulate_clear`, as `realm sim` runs it), on the shipped
//! engine and the job's shipped bar (`opening-abilities.json`, `job_abilities.json`).
//! "Won" is the run's own verdict: a fight file lets a knocked-out player get up (its
//! `knockouts`), a `field_battles.json` row ends at the first. Dungeons keep their own pace
//! and carry no `instance_pacing.json` row. The table of every fight's time, the health left,
//! the hearts taken and the knockouts prints with `--nocapture`.
use osfr_tools::{
    character_store::CharacterState,
    encounter::{EncounterEngine, pacing::PacingTable, sim::SimEnd},
    opening_abilities::OpeningAbilities,
};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::PathBuf};

const BRAWLER: i32 = 43;
/// Seconds one player should need, lowest and highest (the owner, 2026-11-11).
const BAND: (f32, f32) = (60.0, 150.0);

fn content() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content")
}

fn json(rel: &str) -> Value {
    serde_json::from_slice(&fs::read(content().join(rel)).unwrap()).unwrap()
}

/// Recommended level: the fight's own gate, or level 1 where it gives none.
fn level(gate: &Value) -> u32 {
    gate.as_u64().unwrap_or(0).max(1) as u32
}

/// (fight id, name, recommended level) of every overworld-entered instance fight that runs
/// today: each battle starter's fight file or battle row, and every `field_battles.json` row
/// whose own marker stands (no entrance runs or counts as it).
fn overworld_fights() -> Vec<(u32, String, u32)> {
    let battles = json("field_battles.json");
    let rows = battles["battles"].as_array().unwrap();
    let row = |id: u64| rows.iter().find(|b| b["id"].as_u64() == Some(id));
    let entrances = json("entrances.json");
    let entrances = entrances["entrances"].as_array().unwrap();
    let mut fights = Vec::new();
    for e in entrances.iter().filter(|e| e["kind"] == "starter") {
        let Some(id) = e["fight"].as_u64() else {
            continue;
        };
        // A starter that runs a battle row runs it under its own encounter id, as a click on it
        // does.
        let run = if row(id).is_some() { e["encounter_id"].as_u64().unwrap() } else { id };
        let file = content().join(format!("fights/{id}.json"));
        let gate = if let Some(b) = row(id).filter(|_| !file.is_file()) {
            b["required_combat_level"].clone()
        } else if file.is_file() {
            let fight: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            fight["entry"]["min_combat_level"].clone()
        } else {
            continue; // a starter whose fight is not built yet stands closed
        };
        fights.push((run as u32, e["title"].as_str().unwrap().to_owned(), level(&gate)));
    }
    let taken: BTreeSet<u64> = (entrances.iter())
        .flat_map(|e| [e["fight"].as_u64(), e["counts_as"].as_u64()])
        .flatten()
        .collect();
    for b in rows.iter().filter(|b| !taken.contains(&b["id"].as_u64().unwrap())) {
        let name = format!("battle {}", b["id"]);
        fights.push((b["id"].as_u64().unwrap() as u32, name, level(&b["required_combat_level"])));
    }
    fights
}

/// The shipped engine as `Gameplay::load` builds it: behaviours, field enemies, camps, battles.
fn engine() -> EncounterEngine {
    let dir = content();
    let mut engine = EncounterEngine::load(&dir, None).unwrap_or_else(|e| panic!("{e}"));
    engine.load_behaviours(&dir.join("behaviours.json")).unwrap();
    engine.load_field_enemies(&dir.join("field_enemies.json")).unwrap();
    engine.load_field_camps(&dir).unwrap();
    engine.load_field_battles(&dir.join("field_battles.json")).unwrap();
    engine.load_power_ups(&dir.join("power_ups.json")).unwrap();
    engine
}

/// The job's bar at a level, as the server gives it (slots 1 to 7).
fn bar(abilities: &OpeningAbilities, job: i32, level: u32) -> Vec<osfr_tools::opening_abilities::JobAbility> {
    (1..=7)
        .filter_map(|slot| abilities.job_slot(job, slot, level).cloned())
        .collect()
}

fn home() -> CharacterState {
    let world = json("encounters.json");
    let at = |v: &Value| [0, 1, 2].map(|i| v[i].as_f64().unwrap() as f32);
    CharacterState {
        guid: 1,
        zone_id: world["world"]["zone_id"].as_u64().unwrap_or(0) as u32,
        position: at(&world["world"]["position"]),
        rotation: [0.0, 0.0, 1.0],
    }
}

#[test]
fn a_pack_can_hit_together_without_bypassing_individual_cooldowns() {
    let engine = engine();
    for id in [14021, 14038, 12311] {
        let mut fight = engine.clone();
        fight.set_player_job(BRAWLER, 13);
        let entry = fight.begin(id, home(), BRAWLER).unwrap().zoning.unwrap().position;
        fight.on_zone_ready(BRAWLER, 0).unwrap();
        let center = if id == 14021 {
            // Walk into the stationary group rather than waiting at the safe entrance.
            fight.standing_enemies()[0].1
        } else {
            entry
        };
        let mut hits = std::collections::BTreeMap::new();
        let mut first = None;
        let mut repeated = false;
        let mut together = BTreeSet::new();
        for now in (50..=8000).step_by(50) {
            for packet in fight.tick(center, BRAWLER, now).unwrap().replies {
                if packet.starts_with(&[32, 0, 7, 0]) {
                    let guid = u64::from_le_bytes(packet[4..12].try_into().unwrap());
                    if now - *first.get_or_insert(now) < 1000 {
                        together.insert(guid);
                    }
                    if let Some(last) = hits.insert(guid, now) {
                        assert!(now - last >= 2300, "{id}: attacker {guid} repeated too soon");
                        repeated = true;
                    }
                }
            }
        }
        assert!(together.len() >= 2, "{id}: one attacker monopolized the pack");
        assert!(repeated, "{id}: pack stopped attacking");
        assert!(fight.player_health().0 < fight.player_health().1, "{id}: no damage");
    }
}

#[test]
fn incoming_groups_follow_the_current_player_not_the_door_or_previous_kill() {
    let e = engine();
    let settings = json("instance_pacing.json");
    let radius = settings["groups"]["radius_m"].as_f64().unwrap() as f32;
    let gap = settings["groups"]["max_gap_ms"].as_u64().unwrap();
    for id in [14022, 14038, 12311] {
        let mut fight = e.clone();
        fight.set_player_job(BRAWLER, 13);
        let entry = fight.begin(id, home(), BRAWLER).unwrap().zoning.unwrap().position;
        fight.on_zone_ready(BRAWLER, 0).unwrap();
        let mut now = 0;
        let mut center = entry;
        let mut cleared = 0;
        for round in 0..2 {
            while fight.standing_enemies().is_empty() && now - cleared <= gap + 2000 {
                now += 50;
                fight.tick(center, BRAWLER, now).unwrap();
            }
            let pack = fight.standing_enemies();
            assert!(pack.len() >= 2, "{id} group {round} missing");
            if round == 1 {
                assert!((gap..=gap + 200).contains(&(now - cleared)), "{id}: {}", now - cleared);
            }
            for (i, (_, p, _)) in pack.iter().enumerate() {
                let r = (p[0] - center[0]).hypot(p[2] - center[2]);
                assert!((radius - 1.0..=radius + 0.1).contains(&r), "{id} group {round}: {r}");
                for (_, q, _) in &pack[..i] {
                    assert!((p[0] - q[0]).hypot(p[2] - q[2]) > 1.0, "{id} stacked");
                }
            }
            if round == 0 {
                for _ in 0..90 {
                    let Some((guid, at, _)) = fight.standing_enemies().first().copied() else { break };
                    now += 800;
                    fight.attack(guid, at, BRAWLER, 0, now).unwrap();
                    fight.tick(at, BRAWLER, now).unwrap();
                }
                assert!(fight.standing_enemies().is_empty(), "{id}: first group alive");
                cleared = now;
                center[0] -= 16.0;
            }
        }
    }
}

#[test]
fn pixie_hunters_keeps_its_solo_clear_budget_with_independent_attackers() {
    let engine = engine();
    let mut abilities = OpeningAbilities::load(&content()).unwrap();
    abilities.load_job_abilities(&content().join("job_abilities.json")).unwrap();
    // The captured clearing (difficulty 2, no entry gate), and the authored level-3 starter.
    for (id, level) in [(12311, 1), (14085, 3)] {
        let sim = engine.simulate_clear(id, level, BRAWLER, &bar(&abilities, BRAWLER, level), home()).unwrap();
        println!("{id}: {:?} at {} s, health {}/{}", sim.end, sim.seconds, sim.health, sim.max_health);
        assert!(sim.end == SimEnd::Won && (BAND.0..=BAND.1).contains(&sim.seconds),
            "{id}: {:?} in {} s", sim.end, sim.seconds);
    }
}

#[test]
fn mudshell_cages_only_the_player_and_the_turtle_mouth_ends_drowning() {
    let mut e = engine();
    e.set_player_job(BRAWLER, 13);
    let zone = e.begin(14074, home(), BRAWLER).unwrap().zoning.unwrap();
    assert_eq!(zone.zone_id, 1249);
    e.on_zone_ready(BRAWLER, 1000).unwrap();
    let [(boss, at, false)] = e.standing_enemies()[..] else {
        panic!("Mudshell alone must be attackable on entry");
    };
    let run = e.fight_run().unwrap();
    let def = run.definition();
    assert_eq!(def.objectives.len(), 1);
    assert_eq!(def.objectives[0].text_id, 91294);
    let turtle = def.roster.iter().find(|s| s.key == "shore").unwrap();
    let [x, y, z] = turtle.spot;
    let back = [x + 1.4, y, z];
    let mouth = [x - 1.4, y, z];
    let notices = |packets: &[Vec<u8>]| packets.iter().filter(|p| p.starts_with(&[103, 0]))
        .map(|p| i32::from_le_bytes(p[2..6].try_into().unwrap())).collect::<Vec<_>>();
    // The filmed approach passes a turtle before combat. A wave pacing row
    // makes the boss ignore its chase limit and cast during zone loading.
    let full = e.player_health();
    for t in (1250..=15000).step_by(250) {
        e.tick(zone.position, BRAWLER, t).unwrap();
    }
    assert_eq!(e.player_health(), full);
    assert_eq!(e.standing_enemies()[0].1, at);
    assert!(!e.has_status(1, "drowning", 15000));
    let mut trapped = None;
    for t in (15250..=36000).step_by(250) {
        let out = e.tick(at, BRAWLER, t).unwrap();
        if e.has_status(1, "drowning", t) {
            assert_eq!(notices(&out.replies), [91837, 91836, 282]);
            trapped = Some(t);
            break;
        }
    }
    let t = trapped.expect("the engaged boss must actually cast");
    assert!(!e.has_status(boss, "drowning", t));
    assert!(!e.attack(boss, at, BRAWLER, 0, t + 50).unwrap().changed);
    let mut ko = e.clone();
    ko.receive_arena_damage(u32::MAX, t + 100);
    assert!(!ko.has_status(1, "drowning", t + 100));
    let hp = e.player_health().0;
    e.tick(back, BRAWLER, t + 1000).unwrap();
    assert!(e.has_status(1, "drowning", t + 1000));
    assert!(e.player_health().0 < hp, "the bubble must deal periodic damage");
    let out = e.tick(mouth, BRAWLER, t + 1250).unwrap();
    assert_eq!(notices(&out.replies), [91831]);
    assert!(!e.has_status(1, "drowning", t + 1250));
    let after = e.tick(mouth, BRAWLER, t + 1500).unwrap();
    assert!(!notices(&after.replies).contains(&91831));
    let (_, near_boss, _) = e.standing_enemies()[0];
    assert!(e.attack(boss, near_boss, BRAWLER, 0, t + 1600).unwrap().changed);
}

#[test]
fn grave_danger_requires_the_three_approaches_before_the_bones_can_be_broken() {
    let mut e = engine();
    e.set_player_guid(77);
    e.set_player_job(BRAWLER, 16);
    e.begin(14026, home(), BRAWLER).unwrap();
    e.on_zone_ready(BRAWLER, 1000).unwrap();
    let at = |key: &str| e.fight_run().unwrap().definition().roster.iter()
        .find(|s| s.key == key).unwrap().spot;
    let [first, second, third, pool] = ["first", "second", "third", "pool_south"].map(at);
    let mut now = 1000;
    for pos in [third, second, first, first, third, second, second, third] {
        now += 2500;
        e.tick(pos, BRAWLER, now).unwrap();
        assert!(e.standing_enemies().is_empty(), "premature reveal at {now}");
    }
    now += 2500;
    e.tick(third, BRAWLER, now).unwrap();
    let run = e.fight_run().unwrap();
    assert_eq!(run.alive("bone_cluster"), 9);
    assert_eq!(run.alive("actor:lord"), 1);
    assert!(!run.exit_is_open());
    let arena = e.open_arena(77).unwrap();
    assert!(e.enter_arena(&arena, 77));
    let mut players = [77, 78].map(|id| e.arena_participant(id, first).unwrap());
    players[0].position = pool;
    for p in &mut players { p.dodge = 0; p.absorb = 0; p.mitigation = 1.; }
    for _ in 0..2 {
        now += 1000;
        e.tick_shared_run(&players, now);
        let hits = e.tick_arena_enemies(&players, now, 100);
        assert_eq!([77, 78].map(|id| hits.iter().filter(|h| h.0 == id).map(|h| h.1).sum::<u32>()), [34, 0]);
    }
}

#[test]
fn mudshell_can_be_cleared_solo_after_rescuing_the_player() {
    let e = engine();
    let mut abilities = OpeningAbilities::load(&content()).unwrap();
    abilities.load_job_abilities(&content().join("job_abilities.json")).unwrap();
    let sim = e.simulate_clear(14074, 13, BRAWLER, &bar(&abilities, BRAWLER, 13), home()).unwrap();
    println!("Mudshell: {:?} in {} s, {} knockouts", sim.end, sim.seconds, sim.knockouts);
    assert_eq!(sim.end, SimEnd::Won);
    assert!((BAND.0..=BAND.1).contains(&sim.seconds));
}

#[test]
fn chugawump_anger_expires_once_while_down_and_rearms_with_a_new_tag() {
    use osfr_tools::encounter::{EncounterOutcome, wire};
    let mut e = engine();
    e.set_player_job(BRAWLER, 13);
    e.begin(14081, home(), BRAWLER).unwrap();
    e.on_zone_ready(BRAWLER, 1000).unwrap();
    let (boss, at, _) = e.standing_enemies()[0];
    let anger = |e: &mut EncounterEngine, now| {
        let mut out = EncounterOutcome::default();
        assert!(e.apply_status(boss, "chugawug_anger", 1500, now, &mut out));
        let p = out.replies.iter().find(|p| p.starts_with(&[35, 0, 41, 0])).unwrap();
        assert_eq!(p[4..12], boss.to_le_bytes());
        assert_eq!(p[16..20], 5225_i32.to_le_bytes());
        wire::detach(boss, i32::from_le_bytes(p[12..16].try_into().unwrap()))
    };
    let first = anger(&mut e, 1100);
    let ko = e.receive_arena_damage(u32::MAX, 1500);
    assert_eq!(e.player_health().0, 0);
    assert!(!ko.replies.contains(&first));
    assert_eq!(e.enemy_dealt_factor(boss), 1.5);
    assert!(!e.tick(at, BRAWLER, 2599).unwrap().replies.contains(&first));
    let end = e.tick(at, BRAWLER, 2600).unwrap();
    assert_eq!(e.player_health().0, 0);
    assert_eq!(end.replies.iter().filter(|p| **p == first).count(), 1);
    assert_eq!(e.enemy_dealt_factor(boss), 1.0);
    let revive = [vec![41, 0, 122, 0], vec![0; 9]].concat();
    let up = e.handle(&revive, 1, at, BRAWLER, 2700).unwrap();
    assert!(e.player_health().0 > 0);
    assert!(!up.replies.contains(&first));
    let second = anger(&mut e, 2800);
    assert_ne!(first, second);
    let end = e.tick(at, BRAWLER, 4300).unwrap();
    assert_eq!(end.replies.iter().filter(|p| **p == second).count(), 1);
    assert!(!end.replies.contains(&first));
    let next = e.tick(at, BRAWLER, 4500).unwrap();
    assert!(!next.replies.contains(&first) && !next.replies.contains(&second));
}

#[test]
fn chugawump_fights_alone_and_trades_defense_for_damage() {
    let mut engine = engine();
    let mut abilities = OpeningAbilities::load(&content()).unwrap();
    abilities.load_job_abilities(&content().join("job_abilities.json")).unwrap();
    let sim = engine.simulate_clear(14081, 13, BRAWLER, &bar(&abilities, BRAWLER, 13), home()).unwrap();
    println!("Chugawump: {:?} in {} s, {} knockouts", sim.end, sim.seconds, sim.knockouts);
    // Observe a full cycle without a knockout interrupting the boss's clock.
    engine.set_player_job(BRAWLER, 13);
    engine.toggle_god();
    let zone = engine.begin(14081, home(), BRAWLER).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "bw_random_encounter_bristlewood_01");
    engine.on_zone_ready(BRAWLER, 1000).unwrap();
    let [(boss, at, false)] = engine.standing_enemies()[..] else {
        panic!("single combat must start with one attackable opponent");
    };
    let mut loops = Vec::new();
    let mut tags = Vec::new();
    let mut removed = Vec::new();
    let mut welcomes = 0;
    let mut notices = Vec::new();
    // The approach takes longer than the first shield delay. Neither the
    // challenge nor the shield clock should start at the entrance.
    for now in (1250..=11000).step_by(250) {
        let out = engine.tick(zone.position, BRAWLER, now).unwrap();
        assert!(!out.replies.iter().any(|p| p.starts_with(&[15, 0, 4, 0]) && p[4..12] == boss.to_le_bytes()));
        assert!(!engine.has_status(boss, "chugawug_shield", now));
    }
    assert_eq!(engine.standing_enemies()[0].1, at);
    for now in (11250..=57000).step_by(250) {
        for p in engine.tick(at, BRAWLER, now).unwrap().replies {
            if p.starts_with(&[15, 0, 4, 0]) && p[4..12] == boss.to_le_bytes()
                && p[12..16] == 140274_i32.to_le_bytes()
            {
                assert_eq!(p[18], 0, "the challenge is a bubble, not a second HUD alert");
                welcomes += 1;
            }
            if p.starts_with(&[35, 0, 41, 0]) && p[4..12] == boss.to_le_bytes() {
                loops.push(i32::from_le_bytes(p[16..20].try_into().unwrap()));
                tags.push(i32::from_le_bytes(p[12..16].try_into().unwrap()));
            }
            if p.starts_with(&[35, 0, 42, 0]) && p[4..12] == boss.to_le_bytes() {
                removed.push(i32::from_le_bytes(p[12..16].try_into().unwrap()));
            }
            if p.starts_with(&[103, 0]) {
                let id = i32::from_le_bytes(p[2..6].try_into().unwrap());
                if matches!(id, 423162 | 423163) {
                    notices.push(id);
                    assert_eq!(engine.has_status(boss, "chugawug_shield", now), id == 423162);
                    assert!(!engine.has_status(1, "chugawug_shield", now));
                    assert!(!engine.has_status(1, "chugawug_anger", now));
                    assert_eq!(engine.enemy_dealt_factor(boss), if id == 423163 { 1.5 } else { 1.0 });
                }
            }
        }
    }
    assert_eq!(welcomes, 1);
    assert_eq!(loops, [16384, 5225, 16384]);
    assert_eq!(removed, tags[..2], "only the two expired loops should be removed, once each");
    assert_eq!(notices, [423162, 423163, 423162]);
    assert_eq!(sim.end, SimEnd::Won);
    assert!((BAND.0..=BAND.1).contains(&sim.seconds));
}

#[test]
fn bigfoot_defender_four_one_hp_hits_survive_a_zone_reload() {
    let mut engine = engine();
    engine.set_player_job(BRAWLER, 5);
    let zone = engine.begin(14115, home(), BRAWLER).unwrap().zoning.unwrap();
    assert_eq!(zone.zone_id, 1239);
    engine.on_zone_ready(BRAWLER, 1000).unwrap();
    let def = engine.fight_run().unwrap().definition();
    let slot = def.roster.iter().position(|s| s.key == "bigfoot").unwrap();
    let bigfoot = def.guid(Some(slot));
    let ward = def.roster[slot].spot;
    let [x, _, z] = def.exit_spot();
    assert!((x - ward[0]).hypot(z - ward[2]) < 8., "exit must be at the rescue, not the start");
    let idle = engine.player_health().0;
    for now in (1250..=5000).step_by(250) {
        engine.tick(zone.position, BRAWLER, now).unwrap();
    }
    assert_eq!(engine.player_health().0, idle);
    assert_eq!(engine.fight_run().unwrap().alive("counselors"), 0);
    let mut health = Vec::new();
    for now in (5250..=13250).step_by(250) {
        if now == 10000 {
            engine.on_zone_ready(BRAWLER, now).unwrap();
        }
        for p in engine.tick(ward, BRAWLER, now).unwrap().replies {
            if p.starts_with(&[35, 0, 5, 0]) && p[4..12] == bigfoot.to_le_bytes() {
                health.push(u32::from_le_bytes(p[20..24].try_into().unwrap()));
            }
        }
    }
    // The four arrive at different times. Once all are in reach, the reload
    // must not reset the ally's HP or multiply the damage from any counselor.
    assert!(health.len() >= 6, "{health:?}");
    assert!(health.windows(2).rev().take(4).all(|pair| pair[0] == pair[1] + 4), "{health:?}");
}

#[test]
fn birthday_eaters_finish_their_meals_unless_pulled_from_the_table() {
    for (id, level, actor, status, table) in [
        (14113, 1, "batch_1_1", "super_size", "cake_1"),
        (14114, 13, "monster", "cake_power", "log_cake"),
    ] {
        for pull in [false, true] {
            let mut engine = engine();
            engine.set_player_job(BRAWLER, level);
            let arrival = engine.begin(id, home(), BRAWLER).unwrap().zoning.unwrap().position;
            engine.on_zone_ready(BRAWLER, 1000).unwrap();
            let def = engine.fight_run().unwrap().definition();
            let eater = def.guid(def.roster.iter().position(|s| s.key == actor));
            let table = def.roster.iter().find(|s| s.key == table).unwrap().spot;
            // Approach without striking, then retreat. Only count hits after returning.
            if pull {
                engine.tick(table, BRAWLER, 1250).unwrap();
            }
            let before = engine.state().player_health;
            let until = if pull { 18_000 } else { 120_000 };
            let mut followed = false;
            let mut fed = false;
            for ms in (1500..=until).step_by(250) {
                engine.tick(arrival, BRAWLER, ms).unwrap();
                fed = engine.has_status(eater, status, ms);
                if id == 14114 {
                    let run = engine.fight_run().unwrap();
                    if ms == 1500 {
                        assert!(run.alive("helpers") > 4, "helpers cannot wait for boss damage");
                    }
                    if run.alive("cakes") > 0 {
                        assert!(!fed, "boss powered up before the last cake");
                    }
                }
                if fed { break; }
                if pull && engine.state().player_health < before {
                    followed = engine.standing_enemies().iter().any(|&(guid, at, _)| {
                        guid == eater && (arrival[0] - at[0]).hypot(arrival[2] - at[2]) < 5.
                    });
                    if followed { break; }
                }
            }
            if pull {
                assert!(followed && !fed, "{actor} did not follow");
            } else {
                assert!(fed, "{actor} abandoned its meal");
            }
        }
    }
}

#[test]
fn pondblasters_clear_both_bridges_without_cycling_the_first_pack() {
    let engine = engine();
    let mut abilities = OpeningAbilities::load(&content()).unwrap();
    abilities.load_job_abilities(&content().join("job_abilities.json")).unwrap();
    for (job, level) in [(35, 2), (BRAWLER, 1)] {
        let sim = engine.simulate_clear(14010, level, job, &bar(&abilities, job, level), home()).unwrap();
        eprintln!("Pondblasters job {job}: {:?} in {}s", sim.end, sim.seconds);
        assert_eq!(sim.end, SimEnd::Won, "job {job}");
        if job == BRAWLER {
            assert!((60.0..=150.0).contains(&sim.seconds), "{}s", sim.seconds);
        }
    }
}

#[test]
fn thugawug_bumbler_taking_aim_archer_can_clear_both_calls() {
    let engine = engine();
    let mut abilities = OpeningAbilities::load(&content()).unwrap();
    abilities.load_job_abilities(&content().join("job_abilities.json")).unwrap();
    for (job, low, high) in [(35, 40., 75.), (BRAWLER, 60., 150.)] {
        let sim = engine.simulate_clear(14076, 1, job, &bar(&abilities, job, 1), home()).unwrap();
        eprintln!("Bumbler job {job}: {:?} in {}s", sim.end, sim.seconds);
        assert_eq!(sim.end, SimEnd::Won, "job {job}");
        assert!((low..=high).contains(&sim.seconds), "job {job}: {}s", sim.seconds);
    }
}

#[test]
fn every_overworld_instance_fight_takes_one_to_two_and_a_half_minutes_solo() {
    let engine = engine();
    let mut abilities = OpeningAbilities::load(&content()).unwrap();
    abilities.load_job_abilities(&content().join("job_abilities.json")).unwrap();
    let (mut table, mut bad) = (String::new(), Vec::new());
    table.push_str(
        "fight  name                        level  result   seconds  health left  hearts  knockouts\n",
    );
    let fights = overworld_fights();
    assert!(fights.len() >= 20, "{} overworld instance fights", fights.len());
    for (id, name, level) in fights {
        if id == 12400 {
            // Honor Lost ends at the first knockout, even if faster than the pack budget.
            let mut ring = engine.clone();
            ring.set_player_job(BRAWLER, level);
            ring.begin(id, home(), BRAWLER).unwrap();
            ring.on_zone_ready(BRAWLER, 0).unwrap();
            let mongo = &ring.state().active.as_ref().unwrap().enemies[0];
            let sim = engine.simulate_clear(id, level, BRAWLER, &bar(&abilities, BRAWLER, level), home()).unwrap();
            assert_eq!(sim.end, SimEnd::Won, "{name}");
            assert_eq!(sim.dealt, i64::from(mongo.health), "one health bar must win the ring");
            assert!(sim.seconds <= BAND.1, "{name}: {}s", sim.seconds);
            continue;
        }
        if id == 14112 {
            // This quest duel is on film from arrival at 14s to victory by 34s
            // (vokALCeGZqY). The ordinary multi-pack band would stretch it 3–7x.
            let sim = engine.simulate_clear(id, 10, BRAWLER, &bar(&abilities, BRAWLER, 10), home()).unwrap();
            assert_eq!(sim.end, SimEnd::Won, "{name}");
            assert!((1.0..=20.0).contains(&sim.seconds), "{name}: {}s", sim.seconds);
            continue;
        }
        if id == 14098 {
            // Docaloc's volunteers wait for one simultaneous Shock Paddles cast
            // (medic_shock_paddles.rs). A normal Brawler rotation must never win.
            let sim = engine.simulate_clear(id, level, BRAWLER, &bar(&abilities, BRAWLER, level), home()).unwrap();
            assert_eq!(sim.end, SimEnd::Timeout, "{name} should wait for the Medic");
            assert_eq!(sim.dealt, 0, "{name}: ordinary attacks hurt the volunteers");
            continue;
        }
        let job = match id { 14118 => 12, 14119 => 35, _ => BRAWLER };
        let line = match engine.simulate_clear(id, level, job, &bar(&abilities, job, level), home()) {
            Err(why) => {
                let why = why.to_string();
                bad.push(format!("{id} {name}: {why}"));
                format!("{id:<6} {name:<27} {level:>5}  {why}\n")
            }
            Ok(sim) => {
                let paced = sim.end == SimEnd::Won && (BAND.0..=BAND.1).contains(&sim.seconds);
                if !paced {
                    bad.push(format!("{id} {name}: {:?} in {:.0} s", sim.end, sim.seconds));
                }
                format!(
                    "{id:<6} {name:<27} {level:>5}  {:<7} {:>7.0}  {:>5}/{:<5}  {:>6}  {:>9}\n",
                    format!("{:?}", sim.end),
                    sim.seconds,
                    sim.health,
                    sim.max_health,
                    sim.hearts,
                    sim.knockouts
                )
            }
        };
        table.push_str(&line);
    }
    println!("{table}");
    assert!(
        bad.is_empty(),
        "{} fights are not won solo in {}-{} s:\n{}",
        bad.len(),
        BAND.0,
        BAND.1,
        bad.join("\n")
    );
}

/// The owner: pacing is for the fights entered from the overworld; dungeons keep their pace.
#[test]
fn pacing_rows_are_overworld_fights_only() {
    // A starter that runs a battle row is paced under the row it counts as.
    let entrances = json("entrances.json");
    let ran: BTreeSet<u32> = (entrances["entrances"].as_array().unwrap().iter())
        .filter(|e| e["kind"] == "starter")
        .filter_map(|e| e["fight"].as_u64())
        .map(|id| id as u32)
        .collect();
    let overworld: BTreeSet<u32> = overworld_fights().into_iter().map(|f| f.0).collect();
    let overworld: BTreeSet<u32> = overworld.union(&ran).copied().collect();
    let table = PacingTable::load(&content()).unwrap();
    let ids: Vec<u32> = table.ids().collect();
    assert!(!ids.is_empty(), "the shipped table paces the overworld fights");
    for id in ids {
        assert!(overworld.contains(&id), "{id} has a pacing row but is no overworld instance fight");
    }
}
