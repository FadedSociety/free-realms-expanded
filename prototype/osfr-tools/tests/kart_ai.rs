//! C6: the kart race has a field. Seven AI racers join every race on a track `kart_ai.json` names,
//! drive the track's gate loop at tuned paces, and the race reports a real place, so "win the race"
//! credits only a first place and "place higher than <rival>" only a finish ahead of that rival.
//!
//! Client facts (retail capture, `lab/reports/original-minigame-packets`): the AI racers' `35/2`
//! AddNpc, `33/11` vehicle, `33/5` pose (slot in bits 3-5 of the control byte) and `33/14` progress
//! (place in `i32 @0x08`, the four leaders in `u64 @0x29..`); the vehicle block ends with the racer
//! guid, the grid pose and the slot. Reconstructed (R): the AI line and paces. These tests drive the
//! real Wildwood and Frost Ridge packages from the real content directory.
use osfr_tools::{
    character_store::CharacterState,
    content::MinigameRequirement,
    kart_ai::{self, KartAi},
    inventory::Inventory,
    kart_gateway::{KartGateway, KartGatewayContent, KartRewardClaim},
    profiles::Profiles,
    kart_service::{GateRule, KartServiceContent, RacePhase, ScheduledFrame},
    kart_tracks,
};
use std::{collections::BTreeSet, fs, path::PathBuf};

const PLAYER: u64 = 1;

fn content() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content")
}

fn character() -> CharacterState {
    CharacterState {
        guid: PLAYER,
        zone_id: 0,
        position: [10., 20., 30.],
        rotation: [0., 0., 1.],
    }
}

fn shipped() -> KartGateway {
    KartGateway::load(&content(), None).unwrap().unwrap()
}

fn gate_hit(position: [f32; 3]) -> Vec<u8> {
    let mut packet = vec![33, 0, 7, 0];
    packet.extend(PLAYER.to_le_bytes());
    for value in position.into_iter().chain([1.0]) {
        packet.extend(value.to_le_bytes());
    }
    packet
}

fn sub(frame: &[u8]) -> Option<u16> {
    (frame.len() >= 4 && frame[..2] == [33, 0]).then(|| u16::from_le_bytes([frame[2], frame[3]]))
}

fn f32_at(bytes: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

/// A decoded `33/14` (payload after the 4-byte inner header).
#[derive(Debug, Clone)]
struct Progress {
    guid: u64,
    place: i32,
    remaining: f32,
    clock: f32,
    laps: i32,
    local: bool,
    leaders: [u64; 4],
}

fn progress(frame: &[u8]) -> Progress {
    let p = &frame[4..];
    assert_eq!(p.len(), 73);
    Progress {
        guid: u64_at(p, 0),
        place: u32_at(p, 8) as i32,
        remaining: f32_at(p, 16),
        clock: f32_at(p, 29),
        laps: u32_at(p, 20) as i32,
        local: u64_at(p, 0) == PLAYER,
        leaders: [u64_at(p, 41), u64_at(p, 49), u64_at(p, 57), u64_at(p, 65)],
    }
}

/// The package a row races on: the Wildwood race or a track's.
fn race_of(scene: &str) -> KartServiceContent {
    if scene == "sg_kt_track" {
        let cfg: KartGatewayContent =
            serde_json::from_slice(&fs::read(content().join("kart_entry.json")).unwrap()).unwrap();
        return cfg.race.unwrap();
    }
    kart_tracks::load(&content())
        .unwrap()
        .remove(scene)
        .unwrap()
        .race
}

struct Race {
    kart: KartGateway,
    register: Vec<Vec<u8>>,
    before_green: Vec<Vec<u8>>,
    /// Everything the server sent from the green light on, in order.
    after_green: Vec<Vec<u8>>,
    race: KartServiceContent,
}

/// Enters `row`, registers, starts, lights green, then drives at `speed` m/s until the race ends
/// (gates in order on the ordered rule, nearest leaf first on a coverage track).
fn drive(row: u32, speed: f32) -> Race {
    let mut kart = shipped();
    kart.choose_row(&[], Some(row));
    kart.begin(&character()).unwrap();
    let scene = kart.scene().unwrap().scene.clone();
    let race = race_of(&scene);
    let active = kart.state().active.clone().unwrap();
    let mut register = vec![33, 0, 9, 0];
    register.extend(PLAYER.to_le_bytes());
    register.extend([0; 8]);
    let registered = kart.handle(&register, 1_500).unwrap();
    let mut go = vec![41, 0, 108, 0];
    go.extend(active.context.encounter_id.to_le_bytes());
    go.extend(active.context.instance_id.to_le_bytes());
    go.extend(PLAYER.to_le_bytes());
    // The client loads for a few seconds first: the schedule's states 4-6 and 33/4 go out then.
    let mut preparing = kart.tick(5_000).unwrap();
    kart.handle(&go, 6_000).unwrap();
    // Sample the actual green light, not the catch-up tick after the last scheduled frame.
    let green = race.schedule.iter().rfind(|s| s.frame == ScheduledFrame::GameState(9))
        .or_else(|| race.schedule.iter().find(|s| s.frame == ScheduledFrame::Countdown(0)))
        .unwrap();
    let countdown = kart.state().race.as_ref().unwrap();
    let start = countdown.countdown_started_ms + green.at_ms - countdown.countdown_offset_ms;
    let laps = countdown.session.laps;
    let opponents = u8::try_from(kart.entry_content().unwrap().npc_count).unwrap();
    let countdown_poses = kart.tick(start - 1).unwrap();
    let mut sent = kart.tick(start).unwrap();
    for slot in 1..=opponents {
        let pose = |p: &&Vec<u8>| sub(p) == Some(5) && (p[80] >> 3) & 7 == slot;
        let grid = registered.iter().find(pose).unwrap();
        let mut clock = u32_at(grid, 81);
        for frames in [&preparing, &countdown_poses] {
            let held = frames.iter().find(pose).unwrap();
            assert_eq!(&held[4..81], &grid[4..81], "row {row} slot {slot} drifted");
            assert!(u32_at(held, 81) > clock);
            clock = u32_at(held, 81);
        }
        assert!(u32_at(sent.iter().find(pose).unwrap(), 81) > clock);
    }
    preparing.extend(countdown_poses);
    // Go rebases the remaining schedule; drive from the actual start of racing.
    let mut now = start;
    let phase = |kart: &KartGateway| kart.state().race.as_ref().unwrap().phase;
    assert_eq!(phase(&kart), RacePhase::Racing, "{row}: green");
    let dist = |a: [f32; 3], b: [f32; 3]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).powi(2))
            .sum::<f32>()
            .sqrt()
    };
    let mut order: Vec<usize> = (0..race.gates.len()).collect();
    if let Some(GateRule::Coverage { finish_gate, .. }) = race.gate_rule {
        let mut remaining: Vec<usize> = order
            .iter()
            .copied()
            .filter(|i| *i as u32 + 1 != finish_gate)
            .collect();
        let mut at = race.start_position;
        order.clear();
        while !remaining.is_empty() {
            let next = (0..remaining.len())
                .min_by(|a, b| {
                    dist(at, race.gates[remaining[*a]].position)
                        .total_cmp(&dist(at, race.gates[remaining[*b]].position))
                })
                .unwrap();
            let index = remaining.swap_remove(next);
            at = race.gates[index].position;
            order.push(index);
        }
        order.push(finish_gate as usize - 1);
    }
    let mut last = race.start_position;
    'laps: for _lap in 0..laps {
        for index in &order {
            let gate = &race.gates[*index];
            // Tick the clock in 50 ms steps along the leg, as the gateway's tick does.
            let leg = (dist(last, gate.position) / speed * 1_000.0) as u64 + 1;
            let end = now + leg;
            while now + 50 < end {
                now += 50;
                sent.extend(kart.tick(now).unwrap());
            }
            now = end;
            sent.extend(kart.tick(now).unwrap());
            if phase(&kart) != RacePhase::Racing {
                break 'laps;
            }
            sent.extend(kart.handle(&gate_hit(gate.position), now).unwrap());
            last = gate.position;
            if phase(&kart) != RacePhase::Racing {
                break 'laps;
            }
        }
    }
    assert_eq!(phase(&kart), RacePhase::Finished, "row {row} at {speed} m/s");
    Race {
        kart,
        register: registered,
        before_green: preparing,
        after_green: sent,
        race,
    }
}

#[test]
fn rivals_leave_the_grid_forward_without_teleporting() {
    // Client race_mini_map initMap: Sacred Grove, Snowhill, Briarwood, Wilds, Seaside.
    // Independent road collision plus the captured 0.11 m chassis clearance.
    // The creation height is deliberately higher; do not hold the live karts there.
    for (row, map, contact) in [
        (28, 1, [85.30; 7]),
        (37, 2, [8.57, 10.07, 8.01, 8.01, 8.01, 8.01, 8.01]),
        (38, 3, [29.25, 28.82, 28.93, 28.26, 27.79, 29.43, 26.86]),
        (567, 4, [98.01, 98.01, 98.01, 98.01, 96.56, 96.56, 96.56]),
        (578, 5, [30.15, 29.88, 28.24, 28.13, 24.25, 24.32, 24.27]),
    ] {
        let race = drive(row, 40.0);
        let config = race.register.iter().find(|p| sub(p) == Some(34)).unwrap();
        assert_eq!(u32_at(config, 8), map, "row {row} projects racers onto the wrong track");
        for slot in 1..=7 {
            let pose = |p: &&Vec<u8>| sub(p) == Some(5) && (p[80] >> 3) & 7 == slot;
            let grid = race.register.iter().find(pose).unwrap();
            let go = race.after_green.iter().find(pose).unwrap();
            let y = f32_at(grid, 44);
            assert!((y - contact[usize::from(slot) - 1]).abs() < 0.25, "row {row} slot {slot}: {y}");
            if row == 37 && slot == 2 {
                assert!(f32_at(grid, 48) > 600.5, "outer slot must be on the bank");
            }
            let dot = f32_at(grid, 28) * f32_at(go, 28) + f32_at(grid, 36) * f32_at(go, 36);
            assert!(dot > 0.4, "row {row} slot {slot} turned at Go: {dot}");
            for axis in [40, 44, 48] {
                assert!((f32_at(grid, axis) - f32_at(go, axis)).abs() < 0.01, "row {row} slot {slot} jumped");
            }
        }
    }
}

#[test]
fn merging_rivals_follow_their_own_side_of_the_bank() {
    // Use the gateway: it orients the grid along the approach, not the raw track heading.
    for (row, cuts) in [
        (38, [
            (6, 896.01, 700.88, 23.55, -0.195, -0.014),
            (7, 904.18, 712.89, 20.63, -0.221, 0.134),
        ]),
        (37, [
            (1, 550.11, 620.96, 8.01, 0.0, 0.0),
            (2, 544.75, 602.08, 10.15, 0.0, 0.0),
        ]),
    ] {
        let race = drive(row, 40.0);
        for (slot, x, z, y, dx, dz) in cuts {
            let mut poses = race.after_green.iter().filter(|p| sub(p) == Some(5) && (p[80] >> 3) & 7 == slot);
            let p = poses.find(|p| (f32_at(p, 40) - x).hypot(f32_at(p, 48) - z) < 1.0)
                .unwrap_or_else(|| panic!("row {row} slot {slot} missed the grid cut"));
            let expected = y + dx * (f32_at(p, 40) - x) + dz * (f32_at(p, 48) - z);
            assert!((f32_at(p, 44) - expected).abs() < 0.35, "row {row} slot {slot}");
            let up = [f32_at(p, 16), f32_at(p, 20), f32_at(p, 24)];
            assert!(up[1] > 0.9 && (up[0] + up[1] * dx).hypot(up[2] + up[1] * dz) < 0.12);
            let dot = up[0] * f32_at(p, 52) + up[1] * f32_at(p, 56) + up[2] * f32_at(p, 60);
            assert!(dot.abs() < 0.01, "row {row} slot {slot} vertical drift: {dot}");
            let next = poses.next().unwrap();
            let dt = (u32_at(next, 81) - u32_at(p, 81)) as f32 / 1000.0;
            for axis in [40, 48] {
                let speed = (f32_at(next, axis) - f32_at(p, axis)) / dt;
                assert!((f32_at(p, axis + 12) - speed).abs() < 0.15, "row {row} slot {slot} merge drift");
            }
        }
    }
}

/// Independent XZ cuts through the placed road collision. The center of a checkpoint
/// curtain is not a road height: at the second Thunder Falls chute it is on the roof.
#[test]
fn rivals_follow_the_road_through_crests_and_under_the_tunnel() {
    for (row, x, z, floor, dx, dz) in [
        (28, 588.37, 366.14, 70.55, 0.01, -0.01),
        (37, 521.73, 315.85, 42.08, 0.15, -0.31),
        (38, 172.11, 518.96, 105.52, 0.0, 0.16),
        (567, 310.72, 365.96, 38.42, 0.0, -0.35),
        (578, 799.01, 554.32, 32.15, 0.17, 0.06),
        // Flat before the drop, not a long diagonal through the platform.
        (578, 214.44, 483.02, 37.65, 0.0, 0.0),
        (28, 662.21, 786.30, 46.27, 0.011, -0.054),
        (38, 279.19, 906.29, 43.77, 0.223, 0.003),
    ] {
        let race = drive(row, 40.0);
        let mut crossed = [false; 7];
        let mut launches = 0;
        let mut in_chute = false;
        for p in race.after_green.iter().filter(|p| sub(p) == Some(5)) {
            let slot = ((p[80] >> 3) & 7) as usize;
            let (px, py, pz) = (f32_at(p, 40), f32_at(p, 44), f32_at(p, 48));
            if row == 567 && slot == 6 {
                // One start down the entrance road, never back up it between laps.
                let inside = (540.0..560.0).contains(&px) && (pz - 499.45).abs() < 12.0;
                if inside {
                    launches += usize::from(!in_chute);
                    let expected = 53.5 + (px - 550.0) * 0.97;
                    assert!((py - expected).abs() < 0.6, "chute at {px}: {py}");
                    assert!(f32_at(p, 32) < -0.6 && f32_at(p, 56) < -10.0);
                }
                in_chute = inside;
            }
            if (px - x).hypot(pz - z) > 2.0 {
                continue;
            }
            let clearance = py - (floor + dx * (px - x) + dz * (pz - z));
            assert!((clearance - 0.11).abs() < 0.4, "row {row} slot {slot}: {clearance}");
            let forward_y = f32_at(p, 32);
            let speed = f32_at(p, 52).hypot(f32_at(p, 56)).hypot(f32_at(p, 60));
            assert!((forward_y * speed - f32_at(p, 56)).abs() < 0.01);
            if row == 567 {
                assert!(forward_y < -0.25, "the second chute goes downhill");
            }
            crossed[slot - 1] = true;
        }
        assert!(crossed.iter().all(|&v| v), "row {row}: {crossed:?}");
        if row == 567 {
            assert_eq!(launches, 1);
        }
    }
}

#[test]
fn the_leader_takes_the_supported_branches_and_falls_between_the_lips() {
    // X, Z, chassis Y, in race order. The air cuts lie well above the lower
    // floor but below the lip; linear ramps to the floor miss these cuts.
    let courses: &[(&str, &[[f32; 3]])] = &[
        ("sg_kt_track", &[
            [649.12, 793.54, 45.11], [469.13, 558.55, 36.18],
            [492.00, 481.74, 47.08], [704.63, 462.84, 72.90],
        ]),
        ("sh_kt_track", &[[444.41, 261.78, 53.63]]),
        ("sg_kt_track2", &[
            [310.72, 513.40, 10.73], [188.69, 483.05, 19.53], [197.10, 221.92, 57.05],
            [310.72, 513.40, 22.30], [347.52, 679.11, 25.78],
        ]),
        ("bw_kt_track", &[
            [545.51, 395.90, 53.09], [277.09, 890.43, 41.96], [457.43, 789.58, 18.92],
            [742.57, 965.84, 42.47], [825.55, 882.32, 43.94], [830.95, 863.06, 39.60],
        ]),
        ("ss_kt_track", &[
            [707.22, 659.36, 55.55], [623.14, 675.80, 69.95], [463.04, 627.39, 114.29],
            [239.40, 528.15, 49.47], [235.25, 475.88, 36.24],
        ]),
    ];
    let ai = KartAi::load(&content()).unwrap().unwrap();
    let tracks = kart_tracks::load(&content()).unwrap();
    for &(scene, cuts) in courses {
        let basis = tracks.get(scene).map_or(
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            |track| track.start_basis(),
        );
        let mut field = ai.field(None, scene, &race_of(scene), basis).unwrap();
        field.start(0);
        let mut next = 0;
        for now in (0..90_000).step_by(50) {
            let (frames, _) = field.tick(now, PLAYER, false);
            let pose = leader_pose(&frames);
            let [x, z, y] = cuts[next];
            if (f32_at(pose, 40) - x).hypot(f32_at(pose, 48) - z) < 1.1 {
                let actual = f32_at(pose, 44);
                assert!((actual - y).abs() < 0.55, "{scene} ({x}, {z}): {actual} vs {y}");
                next += 1;
                if next == cuts.len() {
                    break;
                }
            }
        }
        assert_eq!(next, cuts.len(), "{scene} missed cut {next}");
    }
}

#[test]
fn tangletrack_rivals_cross_both_banked_seams_without_popping() {
    let scene = "bw_kt_track";
    let ai = KartAi::load(&content()).unwrap().unwrap();
    let tracks = kart_tracks::load(&content()).unwrap();
    let mut field = ai.field(None, scene, &race_of(scene), tracks[scene].start_basis()).unwrap();
    field.start(0);
    let mut last = [None; 8];
    let mut crossed = [[false; 7]; 2];
    for now in (0..200_000).step_by(50) {
        let (frames, _) = field.tick(now, PLAYER, false);
        for p in frames.iter().filter(|p| sub(p) == Some(5)) {
            let slot = ((p[80] >> 3) & 7) as usize;
            if slot == 0 || p[80] & 0x40 == 0 {
                continue;
            }
            let (x, y, z, vy) = (f32_at(p, 40), f32_at(p, 44), f32_at(p, 48), f32_at(p, 56));
            let Some((old_y, old_vy)) = last[slot].replace((y, vy)) else { continue };
            // Both passing lanes on bw_kt_track2_bbec_413 have a single road deck.
            // Account for actual vertical travel rather than forbidding steep grades.
            for (i, (xs, zs)) in [(460.0..488.0, 370.0..390.0), (623.0..647.0, 405.0..430.0)]
                .into_iter().enumerate()
            {
                if xs.contains(&x) && zs.contains(&z) {
                    let jump = y - old_y - 0.025 * (old_vy + vy);
                    assert!(jump.abs() < 0.4, "slot {slot} popped {jump} m at ({x}, {z})");
                    crossed[i][slot - 1] = true;
                }
            }
        }
    }
    assert_eq!(crossed, [[true; 7]; 2]);
}

#[test]
fn tangletrack_outer_pass_follows_the_bank_exit() {
    let scene = "bw_kt_track";
    let ai = KartAi::load(&content()).unwrap().unwrap();
    let tracks = kart_tracks::load(&content()).unwrap();
    let track = &tracks[scene];
    let mut field = ai.field(Some(38), scene, &track.race, track.start_basis()).unwrap();
    field.start(0);
    let mut last = [None; 8];
    let mut banked = [false; 8];
    let mut crossed = [false; 8];
    for now in (0..40_000).step_by(50) {
        let (frames, _) = field.tick(now, PLAYER, false);
        for p in frames.iter().filter(|p| sub(p) == Some(5)) {
            let slot = ((p[80] >> 3) & 7) as usize;
            if !matches!(slot, 1 | 3) || p[80] & 0x40 == 0 {
                continue;
            }
            let (x, y, z) = (f32_at(p, 40), f32_at(p, 44), f32_at(p, 48));
            let vy = f32_at(p, 56);
            let pitch = f32_at(p, 32).asin().to_degrees();
            let Some((old_y, old_vy, old_pitch)) = last[slot].replace((y, vy, pitch)) else {
                continue;
            };
            if (417.0..421.0).contains(&x) && (384.0..385.0).contains(&z) {
                let roll = f32_at(p, 8).atan2(f32_at(p, 20)).to_degrees();
                banked[slot] |= roll > 50.0;
            }
            if (398.0..409.0).contains(&x) && (382.0..389.0).contains(&z) {
                let jump = y - old_y - 0.025 * (old_vy + vy);
                assert!(jump.abs() < 0.4, "slot {slot} popped {jump} m at ({x}, {z})");
                assert!((pitch - old_pitch).abs() < 10.0, "slot {slot}: {old_pitch} -> {pitch}");
            }
            if (403.0..404.0).contains(&x) && (387.0..387.5).contains(&z) {
                // Independent collision cuts + 0.11 m chassis clearance: 51.846 and 51.859.
                assert!(banked[slot], "slot {slot} missed the outer bank");
                assert!((y - 51.85).abs() < 0.20, "slot {slot} at ({x}, {z}): {y}");
                crossed[slot] = true;
            }
        }
    }
    assert!(crossed[1] && crossed[3], "missing outer passes: {crossed:?}");
}

#[test]
fn tangletrack_lapping_pass_stays_on_the_shoulder_when_the_player_brakes() {
    let scene = "bw_kt_track";
    let ai = KartAi::load(&content()).unwrap().unwrap();
    let tracks = kart_tracks::load(&content()).unwrap();
    let track = &tracks[scene];
    // Local offset, final speed, expected passing line Z and collision Y + 0.11 m.
    // Changing sides reverses the pass; holding speed leaves the leader in the middle.
    for (lane, speed, line, deck) in [
        (-0.30, 6.0, 383.91, 51.610),
        (0.30, 6.0, 381.86, 51.410),
        (-0.30, 9.04, 382.88, 51.454),
    ] {
        let mut field = ai.field(Some(38), scene, &track.race, track.start_basis()).unwrap();
        field.start(0);
        let mut crossed = false;
        for now in (96_000..=100_500).step_by(50) {
            // First-lap player on the straight, braking uniformly over 1.5 seconds.
            // All seven rivals advance normally; slot 6 catches up on its second lap.
            let t = (now - 96_000) as f32 / 1000.0;
            let braking = t.min(1.5);
            let d = speed * t + (9.04 - speed) * braking * (1.0 - braking / 3.0);
            let player = [
                413.76624 - 0.9749764 * d + 0.2223083 * lane,
                51.31 + 0.03 * d + 0.06 * (d - 24.0).max(0.0),
                381.83084 + 0.2223083 * d + 0.9749764 * lane,
            ];
            field.observe_local(player, 0, now);
            let (frames, _) = field.tick(now, PLAYER, false);
            for p in frames.iter().filter(|p| sub(p) == Some(5) && (p[80] >> 3) & 7 == 6) {
                let (x, y, z) = (f32_at(p, 40), f32_at(p, 44), f32_at(p, 48));
                if (408.6..409.6).contains(&x) {
                    let pace = f32_at(p, 52).hypot(f32_at(p, 60));
                    assert_eq!(pace < 30.0, speed < 9.04, "slot 6 speed: {pace}");
                    assert!((z - line).abs() < 0.15, "wrong pass at ({x}, {z})");
                    assert!((y - deck).abs() < 0.15, "slot 6 at ({x}, {z}): {y} vs {deck}");
                    crossed = true;
                }
            }
        }
        assert!(crossed, "missed shoulder for offset {lane}, speed {speed}");
    }
}

#[test]
fn the_two_thunder_falls_decks_do_not_alias_on_the_board() {
    let ai = KartAi::load(&content()).unwrap().unwrap();
    let tracks = kart_tracks::load(&content()).unwrap();
    let track = &tracks["sg_kt_track2"];
    let mut field = ai.field(None, "sg_kt_track2", &track.race, track.start_basis()).unwrap();
    field.start(0);
    field.observe_local([310.72, 10.73, 513.40], 0, 11_000);
    let under = field.local_board(11_000, PLAYER).remaining_m;
    // Follow the same lap back to exactly the same XZ, this time on the bridge.
    for (at, point) in [
        (16_000, [188.69, 19.53, 483.05]),
        (27_000, [197.10, 57.05, 221.92]),
        (36_000, [310.72, 38.54, 365.96]),
        (41_000, [310.72, 22.30, 513.40]),
    ] {
        field.observe_local(point, 0, at);
    }
    let over = field.local_board(41_000, PLAYER).remaining_m;
    assert!((850.0..950.0).contains(&(under - over)), "under {under}, over {over}");
}

#[test]
fn passing_on_the_wildwood_bank_follows_the_crossfall() {
    let ai = KartAi::load(&content()).unwrap().unwrap();
    let basis = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let mut field = ai.field(None, "sg_kt_track", &race_of("sg_kt_track"), basis).unwrap();
    field.start(0);
    // Block the high side half a second ahead, with a full lane change
    // available before the climb enters the driver's one-second preview.
    field.observe_local([466.93, 36.07, 562.51], 0, 42_100);
    let (frames, _) = field.tick(43_100, PLAYER, false);
    let p = leader_pose(&frames);
    let (x, z) = (f32_at(p, 40), f32_at(p, 48));
    let side = (x - 469.75) * 0.923 + (z - 557.06) * 0.385;
    assert!(side > 2.9, "did not move to the low lane: {x}, {z}");
    let y = 36.29 - 0.337 * (x - 469.75) - 0.213 * (z - 557.06);
    assert!((f32_at(p, 44) - y).abs() < 0.15);
    assert!(f32_at(p, 16) > 0.25 && f32_at(p, 24) > 0.15, "missing bank roll");
    assert_eq!(p[80] & 4, 0, "cannot recover until clear");
}

/// The 33/14 frames a finished race sent, in order.
fn finals(race: &Race) -> Vec<Progress> {
    let end = race
        .after_green
        .iter()
        .rposition(|f| sub(f) == Some(14) && progress(f).local)
        .expect("a final local 33/14");
    // The seven AI rows at the local crossing precede the local row.
    let rows: Vec<Progress> = race.after_green[end - 7..=end]
        .iter()
        .inspect(|f| assert_eq!(sub(f), Some(14)))
        .map(|f| progress(f))
        .collect();
    assert!(rows[..7].iter().all(|r| !r.local));
    rows
}

#[test]
fn seven_racers_join_the_grid_after_the_kart_and_the_client_waits_for_them() {
    let mut kart = shipped();
    kart.choose_row(&[], Some(28));
    kart.begin(&character()).unwrap();
    kart.refresh_look().unwrap();
    assert_eq!(kart.entry_content().unwrap().npc_count, 7);
    let mut register = vec![33, 0, 9, 0];
    register.extend(PLAYER.to_le_bytes());
    register.extend([0; 8]);
    let replies = kart.handle(&register, 1_500).unwrap();
    let vehicles: Vec<&Vec<u8>> = replies.iter().filter(|f| sub(f) == Some(11)).collect();
    assert_eq!(vehicles.len(), 8, "the kart and seven AI karts");
    let npcs = replies.iter().filter(|f| f.starts_with(&[35, 0, 2, 0])).count();
    assert_eq!(npcs, 7, "one AddNpc per AI driver");
    // The capture's order per racer: 35/2, 33/11, 33/5, 33/14.
    let first_npc = replies.iter().position(|f| f.starts_with(&[35, 0, 2, 0])).unwrap();
    for racer in 0..7 {
        let at = first_npc + racer * 4;
        assert!(replies[at].starts_with(&[35, 0, 2, 0]));
        assert_eq!(sub(&replies[at + 1]), Some(11));
        assert_eq!(sub(&replies[at + 2]), Some(5));
        assert_eq!(sub(&replies[at + 3]), Some(14));
    }
    let cfg = race_of("sg_kt_track");
    // The captured 35/2 bodies (frames 16794-17349), by slot: driver name id, model id and the grid.
    // Every other field is the captured template's.
    let roster = [
        (1u8, 19358, 871, [805.0, 365.0]),
        (2, 19359, 872, [785.0, 365.0]),
        (3, 19363, 891, [800.0, 390.0]),
        (4, 19361, 888, [790.0, 390.0]),
        (5, 19362, 888, [795.0, 415.0]),
        (6, 19364, 869, [805.0, 415.0]),
        (7, 19344, 891, [785.0, 415.0]),
    ];
    let drivers: Vec<&Vec<u8>> = replies.iter().filter(|f| f.starts_with(&[35, 0, 2, 0])).collect();
    for (frame, (slot, name, model, grid)) in drivers.iter().zip(roster) {
        assert_eq!(frame.len(), 334, "the captured body width");
        assert_eq!(u64_at(frame, 4), kart_ai::racer_guid(slot));
        assert_eq!(u32_at(frame, 12) as i32, name, "slot {slot} name");
        assert_eq!(u32_at(frame, 16) as i32, model, "slot {slot} model");
        assert_eq!(u32_at(frame, 21) as i32, 408_679, "chat foreground");
        assert_eq!(u32_at(frame, 25) as i32, 13_951_728, "chat background");
        assert_eq!(u32_at(frame, 29) as i32, 1, "chat size");
        let at = |i: usize| f32_at(frame, 37 + i * 4);
        assert_eq!([at(0), at(2)], grid, "slot {slot} stands on its captured grid spot");
        assert_eq!(at(1), cfg.start_position[1], "at the start height");
        assert_eq!([f32_at(frame, 53), f32_at(frame, 57), f32_at(frame, 61), f32_at(frame, 65)], [0.0, 0.0, 1.0, 0.0], "captured rotation");
    }
    let mut slots = BTreeSet::new();
    for vehicle in &vehicles[1..] {
        let payload = &vehicle[4..];
        let name = u32_at(payload, 0) as usize;
        let block = &payload[4 + name + 4..];
        let at = block.len() - 58;
        let guid = u64_at(block, at);
        let slot = block[block.len() - 1];
        assert_eq!(guid, kart_ai::racer_guid(slot), "the block's guid names its slot");
        assert_eq!(block[block.len() - 2], 0, "an AI racer is not the local one");
        assert!(slots.insert(slot));
        // The captured grid: ahead of the kart by 0, 25 or 50 m, 5 or 10 m across.
        let z = f32_at(block, at + 8 + 36 + 8);
        assert_eq!(f32_at(block, at + 8 + 36 + 4), cfg.start_position[1], "slot {slot} at the start height");
        let ahead = z - cfg.start_position[2];
        assert!(
            [0.0, 25.0, 50.0].iter().any(|a| (ahead - a).abs() < 0.01),
            "slot {slot} stands {ahead} m ahead"
        );
    }
    assert_eq!(slots, (1..=7).collect());
    // The register frames' racers are the AI's, with no duplicate guid.
    let guids: BTreeSet<u64> = replies
        .iter()
        .filter(|f| sub(f) == Some(14))
        .map(|f| progress(f).guid)
        .collect();
    assert_eq!(guids.len(), 8);
    // `33/4` names exactly the AI racers created, in the entry bundle and in the schedule.
    let mut join = vec![33, 0, 2, 0];
    join.extend(PLAYER.to_le_bytes());
    join.extend(2u32.to_le_bytes());
    kart.handle(&join, 1_600).unwrap();
    let ready = kart.race_ready().unwrap();
    let npc_count = ready.iter().find(|f| sub(f) == Some(4)).unwrap();
    assert_eq!(u32_at(npc_count, 4), 7);
}

#[test]
fn the_schedule_announces_the_seven_racers_not_zero() {
    let race = drive(28, 40.0);
    let counts: Vec<u32> = race
        .before_green
        .iter()
        .chain(&race.after_green)
        .filter(|f| sub(f) == Some(4))
        .map(|f| u32_at(f, 4))
        .collect();
    // The count is announced during preparation; no later step may reset it to zero.
    assert!(!counts.is_empty() && counts.iter().all(|c| *c == 7), "{counts:?}");
    let ready = race.register.iter().filter(|f| sub(f) == Some(4)).count();
    assert_eq!(ready, 0, "33/4 follows the client's join, not the register");
}

#[test]
fn poses_name_their_slot_and_the_board_orders_the_whole_field() {
    let race = drive(28, 40.0);
    let poses: Vec<&Vec<u8>> = race.after_green.iter().filter(|f| sub(f) == Some(5)).collect();
    let slots: BTreeSet<u8> = poses.iter().map(|f| (f[4 + 76] >> 3) & 7).collect();
    assert_eq!(slots, (1..=7).collect(), "every AI racer is posed");
    for pose in &poses {
        assert_eq!(pose.len(), 4 + 85);
        assert!((0..18).all(|i| f32_at(pose, 4 + i * 4).is_finite()));
        assert_eq!(u32_at(pose, 4 + 81), 1);
        assert_eq!(pose[4 + 76] & 0x40, 0x40, "moving");
    }
    // An AI racer moves along the loop: its first and last pose are far apart.
    let of_slot = |slot: u8| -> Vec<[f32; 3]> {
        poses
            .iter()
            .filter(|f| (f[4 + 76] >> 3) & 7 == slot)
            .map(|f| [f32_at(f, 4 + 36), f32_at(f, 4 + 40), f32_at(f, 4 + 44)])
            .collect()
    };
    let line = of_slot(6);
    let moved = line
        .first()
        .zip(line.last())
        .map(|(a, b)| ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt())
        .unwrap();
    assert!(moved > 100.0, "slot 6 drove {moved} m");
    // Boards: places are a set 0..8, led by the leaders list, with the AI rows' distance to run
    // shrinking.
    let boards: Vec<Progress> = race
        .after_green
        .iter()
        .filter(|f| sub(f) == Some(14))
        .map(|f| progress(f))
        .collect();
    assert!(boards.len() >= 16, "several board updates");
    assert!(boards.iter().any(|p| p.local), "the local row rides the board");
    let ai_rows: Vec<&Progress> = boards.iter().filter(|p| !p.local).collect();
    let first: Vec<&Progress> = ai_rows.iter().copied().take(7).collect();
    let places: BTreeSet<i32> = first.iter().map(|p| p.place).collect();
    assert_eq!(places.len(), 7, "seven distinct places among the AI");
    assert!(places.iter().all(|p| (0..8).contains(p)));
    for p in &first {
        assert!(!p.local);
        assert!(p.leaders.iter().all(|g| *g != 0));
    }
}

#[test]
fn wildwood_podium_is_contested_by_the_recorded_three_lap_finish() {
    let ai = KartAi::load(&content()).unwrap().unwrap();
    let race = race_of("sg_kt_track");
    let mut previous = f32::INFINITY;
    for row in [28, 283, 284] {
        let mut field = ai.field(Some(row), "sg_kt_track", &race, [1., 0., 0., 0., 1., 0., 0., 0., 1.]).unwrap();
        field.start(0);
        if row == 28 {
            // 33/14 reports 53.49 s for the first AI lap, including the launch.
            let (opening, _) = field.tick(60_000, PLAYER, true);
            let first = f32_at(leader_board(&opening), 4 + 37);
            assert!((first - 53.49).abs() < 0.5, "first lap {first}");
        }
        let (board, _) = field.tick(174_000, PLAYER, true);
        let leader = progress(leader_board(&board));
        assert_eq!(leader.laps, 3);
        assert!(leader.clock < previous, "faster field expected on {row}");
        previous = leader.clock;
        if row == 28 {
            // The filmed 2:54 finish misses the podium but beats the rest of the field.
            assert_eq!(field.finish(174_000, PLAYER).1, 4);
        }
    }
}

#[test]
fn a_fast_driver_wins_and_a_slow_one_comes_last_and_the_board_says_so() {
    for (speed, place) in [(40.0, 0), (20.0, 7)] {
        let mut race = drive(28, speed);
        let rows = finals(&race);
        let local = rows.last().unwrap();
        assert!(local.local);
        assert_eq!(local.place, place, "{speed} m/s");
        assert_eq!(local.remaining, 0.0);
        assert_eq!(local.laps, 3);
        assert_eq!(rows.len(), 8, "seven AI rows and the local row");
        let mut places: Vec<i32> = rows.iter().map(|r| r.place).collect();
        places.sort_unstable();
        assert_eq!(places, (0..8).collect::<Vec<_>>(), "{speed} m/s: every place once");
        let at = race.kart.state().race.as_ref().unwrap().last_claim_ms;
        let close_at = at + osfr_tools::kart_service::RESULTS_HOLD_MS;
        let waiting = race.kart.tick(close_at - 1).unwrap();
        assert!(!waiting.iter().any(|f| sub(f) == Some(1)));
        let closed = race.kart.tick(close_at).unwrap();
        assert_eq!(closed.last().unwrap().as_slice(), &[33, 0, 1, 0, 11, 0, 0, 0]);
        let updates: Vec<_> = closed.iter().filter(|f| sub(f) == Some(14)).map(|f| progress(f)).collect();
        let mut by_place: Vec<&Progress> = rows.iter().collect();
        for ai in &rows[..7] {
            let update = updates.iter().find(|u| u.guid == ai.guid);
            let result = if ai.place > place {
                assert!(ai.laps < local.laps && ai.remaining > 0.0);
                update.expect("an unfinished racer gets a time before Close")
            } else {
                assert!(update.is_none(), "an earlier finisher keeps its time");
                ai
            };
            assert_eq!((result.laps, result.remaining, result.local), (3, 0.0, false));
            assert!((20.0..120.0).contains(&result.clock), "lap clock {}", result.clock);
        }
        // The leaders list names the first four places at the crossing, not projected places.
        by_place.sort_by_key(|r| r.place);
        let top: Vec<u64> = by_place.iter().take(4).map(|r| r.guid).collect();
        assert_eq!(local.leaders.to_vec(), top);
    }
}

#[test]
fn a_rival_row_names_its_rival_and_the_local_racer_is_placed_against_it() {
    let rival_slot = 4u8;
    let rival_guid = kart_ai::racer_guid(rival_slot);
    let verve = 101_902i32.to_le_bytes();
    for (speed, beats) in [(40.0, true), (20.0, false)] {
        let race = drive(628, speed);
        assert!(
            race.register
                .iter()
                .any(|f| f.starts_with(&[35, 0, 2, 0]) && f.windows(4).any(|w| w == verve)),
            "Verve McNichols is one of the drivers"
        );
        let rows = finals(&race);
        let local = rows.iter().find(|r| r.local).unwrap().place;
        let rival = rows.iter().find(|r| r.guid == rival_guid).unwrap().place;
        assert_eq!(local < rival, beats, "{speed} m/s: local {local}, rival {rival}");
    }
}

#[test]
fn frost_racers_keep_distinct_lines_through_the_uphill_crate() {
    let scene = "sh_kt_track";
    let ai = KartAi::load(&content()).unwrap().unwrap();
    let tracks = kart_tracks::load(&content()).unwrap();
    let track = &tracks[scene];
    let mut field = ai.field(Some(37), scene, &track.race, track.start_basis()).unwrap();
    field.start(0);
    let mut lines = [None; 7];
    let mut last = [None; 7];
    for now in (6_000..=16_000).step_by(50) {
        let (frames, _) = field.tick(now, PLAYER, false);
        for p in frames.iter().filter(|p| sub(p) == Some(5)) {
            let i = usize::from((p[80] >> 3) & 7) - 1;
            let (x, z) = (f32_at(p, 40), f32_at(p, 48));
            if !(390.0..435.0).contains(&z) || !(405.0..425.0).contains(&x) {
                continue;
            }
            let Some((previous_x, previous_z)) = last[i].replace((x, z)) else { continue };
            assert!((x - previous_x).abs() < 0.6 && (previous_z - z).abs() < 2.5,
                "slot {} snapped at ({x}, {z})", i + 1);
            // Compare at the same station, not at the same second of a staggered race.
            if previous_z > 420.0 && z <= 420.0 {
                let u = (previous_z - 420.0) / (previous_z - z);
                lines[i] = Some(previous_x + u * (x - previous_x));
            }
        }
    }
    let mut lines = lines.map(|x| x.expect("every driver climbs the straight"));
    lines.sort_by(f32::total_cmp);
    assert!(lines[6] - lines[0] > 2.1, "single-file field: {lines:?}");
    assert!(lines.windows(2).filter(|p| p[1] - p[0] > 0.2).count() >= 3, "{lines:?}");
}

#[test]
fn a_frost_ridge_coverage_race_has_the_same_field_and_places() {
    let race = drive(37, 36.0);
    let rows = finals(&race);
    assert_eq!(rows.len(), 8);
    assert_eq!(rows.last().unwrap().laps, 5);
    let mut places: Vec<i32> = rows.iter().map(|r| r.place).collect();
    places.sort_unstable();
    assert_eq!(places, (0..8).collect::<Vec<_>>());
}

/// The quest side: the race result carries the place and, on a rival row, whether the rival was
/// beaten, and a `require` matches against both.
#[test]
fn the_result_credits_a_place_goal_only_for_a_place_that_meets_it() {
    let claim = |placement, beat_rival| KartRewardClaim {
        placement,
        beat_rival,
        elapsed_seconds: Some(120),
        ..Default::default()
    };
    let top3 = MinigameRequirement {
        max_placement: Some(3),
        ..Default::default()
    };
    for (place, credited) in [(1, true), (2, true), (3, true), (4, false), (8, false)] {
        assert_eq!(claim(Some(place), None).result().meets(&top3), credited, "place {place}");
    }
    assert!(
        !claim(None, None).result().meets(&top3),
        "a race with no field reports no place, so a place goal cannot be met"
    );
    let rival = MinigameRequirement {
        max_placement: Some(8),
        ..Default::default()
    };
    assert!(claim(Some(5), Some(true)).result().meets(&rival));
    assert!(!claim(Some(1), Some(false)).result().meets(&rival), "ahead of all but the rival");
}

/// The shipped quests: every race goal that names a place carries the bound, and every rival the
/// quests name is a rival of the row's field.
#[test]
fn the_shipped_place_goals_carry_a_placement_requirement() {
    let quests: serde_json::Value =
        serde_json::from_slice(&fs::read(content().join("quests/kart_driver.json")).unwrap()).unwrap();
    let ai: serde_json::Value =
        serde_json::from_slice(&fs::read(content().join("kart_ai.json")).unwrap()).unwrap();
    let rivals: BTreeSet<u64> = ai["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r.get("rival").is_some())
        .map(|r| r["game_id"].as_u64().unwrap())
        .collect();
    let wins: BTreeSet<u64> = [633, 634, 640, 641, 647, 648, 654, 655].into();
    let mut checked = BTreeSet::new();
    for record in quests["records"].as_array().unwrap() {
        for objective in record["objectives"].as_array().into_iter().flatten() {
            if objective["kind"] != "finish_minigame" {
                continue;
            }
            let row = objective["minigame_id"].as_u64().unwrap();
            let placement = objective["require"]["max_placement"].as_u64();
            if wins.contains(&row) {
                assert_eq!(placement, Some(1), "row {row}: win the race");
                checked.insert(row);
            } else if rivals.contains(&row) {
                assert_eq!(placement, Some(8), "row {row}: place higher than the rival");
                checked.insert(row);
            }
        }
    }
    for row in wins.into_iter().chain(rivals) {
        assert!(checked.contains(&row), "row {row} has a gated goal");
    }
}

#[test]
fn every_track_with_a_pace_builds_a_field_and_the_rows_agree_with_the_rival_table() {
    let ai = KartAi::load(&content()).unwrap().expect("kart_ai.json ships");
    let tracks = kart_tracks::load(&content()).unwrap();
    for scene in ["sg_kt_track", "sh_kt_track", "sg_kt_track2", "bw_kt_track", "ss_kt_track"] {
        let (race, basis) = match tracks.get(scene) {
            Some(track) => (track.race.clone(), track.start_basis()),
            None => (race_of(scene), [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]),
        };
        let field = ai
            .field(None, scene, &race, basis)
            .unwrap_or_else(|| panic!("{scene} has a field"));
        assert_eq!(field.count(), 7);
        assert_eq!(field.intro_frames().len(), 28);
    }
    assert!(
        ai.field(None, "no_such_track", &race_of("sg_kt_track"), [1.0; 9]).is_none(),
        "a track the file does not name races solo"
    );
}

#[test]
fn closed_tutorials_and_solo_time_trials_do_not_get_a_wildwood_field() {
    // The formerly closed lessons have a filmed, reduced Wildwood field. Trials stay solo.
    let kart = shipped();
    for row in 277..=282 {
        assert!(kart.minigame_ids().contains(&row));
        assert!(kart.reports_placement(row));
    }
    for row in [631, 632, 638, 639, 645, 646, 652, 653] {
        assert!(!kart.reports_placement(row));
    }
}

fn leader_pose(frames: &[Vec<u8>]) -> &[u8] {
    frames.iter().find(|p| sub(p) == Some(5) && (p[80] >> 3) & 7 == 6).unwrap()
}

fn leader_board(frames: &[Vec<u8>]) -> &[u8] {
    frames.iter().find(|p| sub(p) == Some(14) && u64_at(p, 4) == kart_ai::racer_guid(6)).unwrap()
}

#[test]
fn a_blocked_line_costs_time_then_a_clear_pass_allows_bounded_recovery_on_each_track() {
    let ai = KartAi::load(&content()).unwrap().unwrap();
    let tracks = kart_tracks::load(&content()).unwrap();
    // Slot 6 on a surveyed straight after the grid merge, including after the
    // Thunder Falls entrance chute. Place the player half a second up the road.
    for (scene, start) in [
        ("sg_kt_track", 10_400),
        ("sh_kt_track", 26_500),
        ("sg_kt_track2", 10_000),
        ("bw_kt_track", 42_800),
        ("ss_kt_track", 23_400),
    ] {
        let race = race_of(scene);
        let basis = tracks.get(scene).map_or(
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            |track| track.start_basis(),
        );
        let mut field = ai.field(None, scene, &race, basis).unwrap();
        field.start(0);
        let (initial, _) = field.tick(start, PLAYER, true);
        let mut clear = field.clone();
        let (ahead, _) = field.clone().tick(start + 500, PLAYER, false);
        let road = leader_pose(&ahead);
        let speed = |p: &[u8]| f32_at(p, 52).hypot(f32_at(p, 60));
        let cruise = speed(leader_pose(&initial));
        let mut obstacle = [
            f32_at(road, 40) + 0.5 * f32_at(road, 4),
            f32_at(road, 44),
            f32_at(road, 48) + 0.5 * f32_at(road, 12),
        ];
        let laps = progress(leader_board(&initial)).laps as u32;
        field.observe_local(obstacle, laps, start);
        // The same XZ on a different level must not cause a traffic reaction.
        clear.observe_local([obstacle[0], obstacle[1] + 20.0, obstacle[2]], laps, start);
        let (open, _) = clear.tick(start + 50, PLAYER, true);
        assert!((speed(leader_pose(&open)) - cruise).abs() < 0.01, "{scene}");
        let mut passed = false;
        let mut boosted = false;
        let mut boosted_ms = 0;
        let mut previous = progress(leader_board(&initial));
        for i in 1..=1_600 {
            let now = start + i * 50;
            let (frames, _) = field.tick(now, PLAYER, true);
            let pose = leader_pose(&frames);
            let row = progress(leader_board(&frames));
            assert!(row.remaining <= previous.remaining && row.laps >= previous.laps, "{scene}");
            if i == 1 {
                assert!(speed(pose) < cruise, "{scene} did not anticipate the blocker");
                assert!(row.remaining > progress(leader_board(&open)).remaining);
            }
            previous = row;
            if !passed {
                let dx = f32_at(pose, 40) - obstacle[0];
                let dz = f32_at(pose, 48) - obstacle[2];
                let along = dx * f32_at(road, 28) + dz * f32_at(road, 36);
                assert_eq!(pose[80] & 4, 0, "{scene} boosted into traffic");
                if along >= 0.0 {
                    let across = dx * f32_at(road, 4) + dz * f32_at(road, 12);
                    assert!(across < -2.1, "{scene} cut through the occupied side: {across}");
                    assert!((f32_at(pose, 44) - obstacle[1]).abs() < 0.4, "{scene} left the road");
                    passed = true;
                } else {
                    assert!(i < 60, "{scene} failed to get around slow traffic");
                    obstacle[0] += f32_at(road, 28) * 0.01;
                    obstacle[2] += f32_at(road, 36) * 0.01;
                    field.observe_local(obstacle, laps, now);
                }
            }
            if pose[80] & 4 != 0 {
                assert!(passed && speed(pose) > cruise, "{scene} boost without acceleration");
                assert!(speed(pose) <= cruise + 2.51);
                if !boosted {
                    // A new obstruction during the burst must interrupt it immediately.
                    let mut interrupted = field.clone();
                    let (ahead, _) = field.clone().tick(now + 100, PLAYER, false);
                    let p = leader_pose(&ahead);
                    interrupted.observe_local(
                        [f32_at(p, 40), f32_at(p, 44), f32_at(p, 48)],
                        previous.laps as u32,
                        now,
                    );
                    let (braking, _) = interrupted.tick(now + 50, PLAYER, false);
                    assert_eq!(leader_pose(&braking)[80] & 4, 0, "{scene}");
                    assert!(speed(leader_pose(&braking)) < cruise, "{scene}");
                    boosted = true;
                }
                boosted_ms += 50;
            } else if boosted {
                assert!(boosted_ms <= 2_500 && speed(pose) <= cruise + 0.01, "{scene}");
                break;
            }
        }
        assert!(passed && boosted, "{scene}: pass={passed}, boost={boosted}");
    }
}

#[test]
fn a_delayed_lap_crossing_survives_the_results_hold_and_a_new_heat_resets_it() {
    let ai = KartAi::load(&content()).unwrap().unwrap();
    let mut race = race_of("sg_kt_track");
    race.laps = 1;
    let mut field = ai.field(None, "sg_kt_track", &race, [1., 0., 0., 0., 1., 0., 0., 0., 1.]).unwrap();
    field.start(0);
    let (ahead, _) = field.clone().tick(10_900, PLAYER, false);
    let pose = leader_pose(&ahead);
    let obstacle = [f32_at(pose, 40), f32_at(pose, 44), f32_at(pose, 48)];
    field.observe_local(obstacle, 0, 10_400);
    // No further motion packets. Repeated cached positions cannot hold up a race indefinitely.
    for now in (10_450..=14_000).step_by(50) {
        field.observe_local(obstacle, 0, now);
    }
    let (arrived, _) = field.tick(100_000, PLAYER, true);
    let row = leader_board(&arrived);
    let elapsed = f32_at(row, 4 + 37);
    assert_eq!(progress(row).laps, 1);
    assert_eq!(progress(row).remaining, 0.0);
    assert_eq!(progress(row).clock, elapsed);
    assert_eq!(f32_at(row, 4 + 33), elapsed);
    let (later, _) = field.tick(101_000, PLAYER, true);
    assert_eq!(&leader_pose(&arrived)[40..64], &leader_pose(&later)[40..64]);
    assert_eq!(&leader_pose(&later)[52..64], &[0; 12]);
    let (rows, place, rival) = field.finish(101_000, PLAYER);
    assert_eq!(f32_at(leader_board(&rows), 4 + 37), elapsed);
    assert_eq!(field.finish(101_500, PLAYER), (Vec::new(), place, rival));
    field.start(102_000);
    assert_eq!(field.placement(), None);
    let (clean, _) = field.tick(202_000, PLAYER, true);
    let free = f32_at(leader_board(&clean), 4 + 37);
    assert!(elapsed > free && free > 0.0, "blocked {elapsed}, free {free}");
}

fn banks() -> (Inventory, Profiles) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let profiles = Profiles::load(&dir, None).unwrap();
    let mut state = profiles.state().clone();
    state.active = 48;
    state.unlocked.insert(48);
    (
        Inventory::load(&dir, None).unwrap(),
        Profiles::load(&dir, Some(state)).unwrap(),
    )
}

#[test]
fn every_race_pays_its_own_row_once_with_the_advertised_field_and_laps() {
    let rows: serde_json::Value = serde_json::from_slice(&fs::read(content().join("kart_rows.json")).unwrap()).unwrap();
    let (mut inventory, mut profiles) = banks();
    for spec in rows["rows"].as_array().unwrap() {
        let row: osfr_tools::kart_rows::KartRow = serde_json::from_value(spec.clone()).unwrap();
        let id = row.game_id;
        let Race { mut kart, race, register, .. } = drive(id, 40.0);
        assert_eq!(kart.scene().unwrap().scene, row.track.as_deref().unwrap(), "row {id}");
        let opponents = match id {
            631 | 632 | 638 | 639 | 645 | 646 | 652 | 653 => 0,
            277..=282 => 5,
            _ => 7,
        };
        assert_eq!(register.iter().filter(|f| sub(f) == Some(11)).count(), opponents + 1, "row {id} vehicles");
        let mut drivers = BTreeSet::new();
        for frame in register.iter().filter(|f| f.starts_with(&[35, 0, 2, 0])) {
            let name = u32_at(frame, 12);
            let model = u32_at(frame, 16);
            assert!(drivers.insert(name), "row {id}: duplicate racer {name}");
            assert!(matches!(model, 864..=874 | 888 | 890..=892 | 1301 | 1318),
                "row {id}: driver {name} needs a seated model, got {model}");
            if name == 101924 {
                assert_eq!(model, 874, "Kade's in-car model");
            }
        }
        let tour = matches!(id, 634 | 641 | 648 | 655);
        assert_eq!(drivers.contains(&101924), tour, "row {id}: Kade races the SG Tour");
        if id == 634 {
            assert_eq!(drivers, [19358, 19359, 19361, 19363, 101920, 101923, 101924].into());
        } else if id == 655 {
            assert_eq!(drivers, [19333, 19334, 19335, 19336, 101920, 101923, 101924].into());
        }
        let laps = row.laps.unwrap_or(race.laps);
        let grid = register.iter().find(|f| sub(f) == Some(14) && progress(f).local).unwrap();
        assert_eq!(u32_at(grid, 4 + 0x19), laps, "row {id} HUD");
        assert_eq!(kart.state().race.as_ref().unwrap().session.laps_completed, laps, "row {id}");
        let claim = kart.claim_reward_with_event(&mut inventory, &mut profiles, Default::default()).unwrap();
        assert!(claim.paid && claim.elapsed_seconds.is_some(), "row {id}: {claim:?}");
        assert_eq!(claim.minigame_id, Some(id), "row {id} credit");
        assert_eq!(claim.placement.is_some(), opponents != 0, "row {id} placement");
        if tour {
            assert_eq!(claim.beat_rival, None, "SG Tour ranks against the whole field");
        }
        assert_eq!(kart.reports_placement(id), claim.placement.is_some(), "row {id} capability");
        let repeat = kart.claim_reward_with_event(&mut inventory, &mut profiles, Default::default()).unwrap();
        assert!(!repeat.paid && repeat.minigame_id.is_none() && repeat.replies.is_empty(), "row {id} replay");
        assert_eq!(kart.exit(), Some(character()), "row {id} return");
    }
}

/// Drives `row` and claims the paid finish the way the gameplay tick does.
fn claim(row: u32, speed: f32) -> KartRewardClaim {
    let mut race = drive(row, speed);
    let (mut inventory, mut profiles) = banks();
    let claim = race
        .kart
        .claim_reward_with_event(&mut inventory, &mut profiles, Default::default())
        .unwrap();
    assert_eq!(claim.minigame_id, Some(row), "the claim credits the row it ran as");
    claim
}

/// The link that credits a quest: a driven race's claim carries the place, and the result the quest
/// engine matches a `require` against meets "win" only for a first place.
#[test]
fn a_driven_races_claim_carries_the_place_a_win_goal_is_matched_against() {
    let win = MinigameRequirement {
        max_placement: Some(1),
        ..Default::default()
    };
    let (fast, slow) = (claim(633, 40.0), claim(633, 20.0));
    assert_eq!(fast.placement, Some(1));
    assert_eq!(slow.placement, Some(8));
    assert_eq!(fast.beat_rival, None, "a win row names no rival");
    assert!(fast.result().meets(&win));
    assert!(!slow.result().meets(&win), "last place does not win the race");
}

#[test]
fn a_rival_rows_claim_says_whether_the_rival_was_beaten() {
    let any_place = MinigameRequirement {
        max_placement: Some(8),
        ..Default::default()
    };
    let (fast, slow) = (claim(628, 40.0), claim(628, 20.0));
    assert_eq!(fast.beat_rival, Some(true));
    assert_eq!(slow.beat_rival, Some(false));
    assert!(fast.result().meets(&any_place));
    assert!(!slow.result().meets(&any_place), "behind Verve McNichols the goal stays open");
}
