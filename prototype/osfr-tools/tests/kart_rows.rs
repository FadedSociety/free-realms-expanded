//! L930: the shipped kart row table (`data/content/kart_rows.json`).
//!
//! Client facts: every row here is a TYPE 10 row of `Resources/MiniGameData.txt` (28 Wildwood Kart
//! Racing, 37 Frost Ridge, 38 Tangletrack, 567 Thunder Falls, 578 Sandstorm, 277 the Racing
//! Tutorial, 628-655 the speedway challenges, 1103 Margin of Victory, 579/580 the Sandstorm
//! circuits). The shipped Wildwood package (`kart_entry.json`) and the four track packages
//! (`kart_tracks/*.json`, P-kart-racing) serve every speedway, so every row with a track runs;
//! the tutorials use the filmed one-lap Wildwood layout. The tests load the real
//! files and drive all five courses; geometry is checked in `tests/kart_tracks.rs`,
//! and the per-row bookkeeping (choice, credit, save) with synthetic packages in
//! `tests/kart_npc_entry.rs` and `src/gameplay/t013_objective_events.rs`.
use osfr_tools::{
    activity_portal::{self, Catalogue, Kind, Viewer, game_row},
    character_store::CharacterState,
    kart_gateway::{KartGateway, KartGatewayContent},
    kart_progress_native::{NonFinitePolicy, ProgressPayload, decode_progress},
    kart_service::{RESULTS_HOLD_MS, RacePhase},
};
use std::{collections::BTreeSet, fs, path::PathBuf};

const PLAYER: u64 = 1;
/// Every Wildwood row that runs on the shipped package's track.
const WILDWOOD: [u32; 28] = [
    277, 278, 279, 280, 281, 282, // racing lessons
    28, 628, 629, 630, 631, 632, 633, 634, 1103, // the free race and the Wildwood quest rows
    283, 284, 310, 561, 562, 565, 569, // C6: difficulty variants and copies (icon 9870 or the Wildwood text)
    1076, 1077, 1078, 1079, 1080, 1081, // C6: the Wildwood races of difficulty 1-4
];
/// The other speedways' free rows and the Sandstorm circuits (their quest rows are 635-655), and the
/// C6 difficulty variants the client's icons put on them.
const OTHER_TRACKS: [u32; 16] = [
    37, 38, 567, 578, 579, 580, 285, 286, 287, 288, 1105, 1106, 1107, 1108, 1110, 1112,
];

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
    KartGateway::load(&content(), None)
        .expect("the shipped kart package loads")
        .expect("the shipped kart package is present")
}

#[test]
fn the_table_lists_every_client_kart_row_and_only_wildwood_runs() {
    let text = fs::read(content().join("kart_rows.json")).unwrap();
    let table: serde_json::Value = serde_json::from_slice(&text).unwrap();
    let listed: BTreeSet<u64> = table["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["game_id"].as_u64().unwrap())
        .collect();
    let expected: BTreeSet<u64> = WILDWOOD
        .iter()
        .chain(&OTHER_TRACKS)
        .copied()
        .chain(635..=655)
        .map(u64::from)
        .collect();
    assert_eq!(
        listed, expected,
        "28, 277/278, 37/38/567/578/579/580, 628-655 and 1103"
    );
    for row in table["rows"].as_array().unwrap() {
        assert!(
            row["source"]
                .as_array()
                .is_some_and(|source| !source.is_empty()),
            "row {} carries its evidence",
            row["game_id"]
        );
    }
    // All five courses and both lessons run through the same race service.
    let kart = shipped();
    let mut runs: Vec<u32> = WILDWOOD
        .into_iter()
        .chain(OTHER_TRACKS)
        .chain(635..=655)
        .collect();
    runs.sort_unstable();
    assert_eq!(kart.minigame_ids(), runs);
    assert_eq!(kart.minigame_id(), Some(28));
    assert_eq!(
        kart.scenes(),
        [
            "sg_kt_track",
            "bw_kt_track",
            "sg_kt_track2",
            "sh_kt_track",
            "ss_kt_track"
        ]
    );
}

/// Every speedway and the Racing Tutorial open from their own Games window cards.
#[test]
fn games_window_rows_open_only_for_tracks_that_run() {
    let live = activity_portal::load_live(&content()).unwrap();
    let games: Vec<_> = shipped()
        .minigame_ids()
        .into_iter()
        .map(|id| game_row(id, Kind::Kart))
        .collect();
    let catalogue = Catalogue::new(Vec::new())
        .unwrap()
        .with_live(live, None, games)
        .unwrap();
    let viewer = Viewer {
        combat_job: false,
        level: 1,
        crafts: [0; 3],
        postman: 0,
        jobs: &std::collections::BTreeSet::new(),
        learned: &std::collections::BTreeSet::new(),
    };
    for (games_row, row) in [(62, 28), (63, 37), (64, 38), (228, 567), (231, 578), (1048, 277)] {
        let opened = catalogue.admit(games_row, viewer, false).unwrap();
        assert_eq!((opened.id, opened.kind), (row, Kind::Kart));
    }
    let mut kart = shipped();
    kart.choose_row(&[628], Some(277));
    start(&mut kart, 277);
}

fn gate_hit(position: [f32; 3]) -> Vec<u8> {
    let mut packet = vec![33, 0, 7, 0];
    packet.extend(PLAYER.to_le_bytes());
    for value in position.into_iter().chain([1.0]) {
        packet.extend(value.to_le_bytes());
    }
    packet
}

fn start(kart: &mut KartGateway, row: u32) {
    kart.begin(&character()).unwrap();
    assert_eq!(kart.row(), Some(row));
    let active = kart.state().active.clone().unwrap();
    let mut register = vec![33, 0, 9, 0];
    register.extend(PLAYER.to_le_bytes());
    register.extend([0; 8]);
    let registered = kart.handle(&register, 1_500).unwrap();
    assert!(!registered.is_empty());
    let mut go = vec![41, 0, 108, 0];
    go.extend(active.context.encounter_id.to_le_bytes());
    go.extend(active.context.instance_id.to_le_bytes());
    go.extend(PLAYER.to_le_bytes());
    let started = kart.handle(&go, 2_000).unwrap();
    if (277..=282).contains(&row) {
        let script = if row % 2 == 1 { "RacingTutorial.StartRacingBasics" }
                     else { "RacingTutorial.StartRacingAdvanced" };
        let lesson = osfr_tools::base_ui::execute_script(script, &[]).unwrap();
        assert!(!registered.contains(&lesson));
        assert_eq!(started.last(), Some(&lesson));
        assert!(kart.handle(&register, 2_001).unwrap().is_empty());
        assert!(kart.handle(&go, 2_002).unwrap().is_empty());
    }
}

/// Drive the ordered Wildwood gates at `speed` m/s with the gateway clock running.
fn drive(row: u32, speed: f32) -> RacePhase {
    let cfg: KartGatewayContent =
        serde_json::from_slice(&fs::read(content().join("kart_entry.json")).unwrap()).unwrap();
    let race = cfg.race.unwrap();
    let mut kart = shipped();
    kart.choose_row(&[row], None);
    start(&mut kart, row);
    let mut now = 2_000 + race.schedule.last().unwrap().at_ms;
    kart.tick(now).unwrap();
    let phase = |kart: &KartGateway| kart.state().race.as_ref().unwrap().phase;
    assert_eq!(phase(&kart), RacePhase::Racing, "{row}: the light is green");
    let mut last = race.start_position;
    for gate in race.gates.iter().cycle().take(race.gates.len() * 4) {
        let meters = last
            .iter()
            .zip(gate.position)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f32>();
        now += (meters.sqrt() / speed * 1_000.0) as u64 + 1;
        kart.tick(now).unwrap();
        if phase(&kart) != RacePhase::Racing {
            break;
        }
        kart.handle(&gate_hit(gate.position), now).unwrap();
        last = gate.position;
        if phase(&kart) != RacePhase::Racing {
            break;
        }
    }
    phase(&kart)
}

fn progress(frame: &[u8]) -> Option<ProgressPayload> {
    frame.starts_with(&[33, 0, 14, 0])
        .then(|| decode_progress(&frame[4..], NonFinitePolicy::RefuseNaN).unwrap())
}

#[test]
fn each_speedway_settles_laps_standings_and_one_boosted_payout() {
    use osfr_tools::{consumable_effects::Boost, inventory::Inventory, kart_tracks, profiles::Profiles};
    let dir = content().with_file_name("release");
    let mut jobs = Profiles::load(&dir, None).unwrap().state().clone();
    jobs.active = 48;
    jobs.unlocked.insert(48);
    let mut profiles = Profiles::load(&dir, Some(jobs)).unwrap();
    let mut inventory = Inventory::load(&dir, None).unwrap();
    let boost = Boost { coins: 50, stars: 25 };
    let tracks = kart_tracks::load(&content()).unwrap();
    let base: KartGatewayContent =
        serde_json::from_slice(&fs::read(content().join("kart_entry.json")).unwrap()).unwrap();
    let routes: serde_json::Value =
        serde_json::from_slice(&fs::read(content().join("kart_ai.json")).unwrap()).unwrap();
    let mut kart = shipped();
    // Alternate full fields with solo clock challenges: a replay starts with
    // fresh standings and uses the row's lap count, not the prior driver's.
    for (row, laps, opponents) in [
        (277, 1, 5), (278, 1, 5), (279, 1, 5), (280, 1, 5), (281, 1, 5), (282, 1, 5),
        (28, 3, 7), (631, 1, 0), (37, 5, 7), (639, 5, 0),
        (38, 2, 7), (653, 2, 0), (567, 3, 7), (646, 4, 0), (578, 3, 7),
    ] {
        kart.choose_row(&[], Some(row));
        start(&mut kart, row);
        let scene = &kart.scene().unwrap().scene;
        let race = tracks.get(scene).map_or_else(|| base.race.as_ref().unwrap(), |t| &t.race);
        let order: Vec<usize> = if race.gate_rule.is_none() {
            (1..=race.gates.len()).collect()
        } else {
            routes["tracks"][scene.as_str()]["drive_gates"].as_array().unwrap()
                .iter().map(|v| v.as_u64().unwrap() as usize).collect()
        };
        let setup = kart.tick(2_000).unwrap();
        assert!(setup.contains(&vec![33, 0, 4, 0, opponents, 0, 0, 0]), "{row}");
        let mut now = 8_000;
        let green = kart.tick(now).unwrap();
        assert!(green.contains(&vec![33, 0, 1, 0, 9, 0, 0, 0]));
        let mut report = vec![33, 0, 2, 0];
        report.extend(PLAYER.to_le_bytes());
        report.extend(9u32.to_le_bytes());
        assert!(kart.handle(&report, now).unwrap().is_empty(), "{row}: no second grid");

        let mut position = race.start_position;
        let mut completed = 0;
        let mut board = std::collections::BTreeMap::new();
        for &gate in order.iter().cycle().take(order.len() * laps) {
            let next = race.gates[gate - 1].position;
            let meters = position.iter().zip(next).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt();
            now += (meters * 1_000.0 / 35.0) as u64 + 1;
            kart.tick(now).unwrap();
            let frames = kart.handle(&gate_hit(next), now).unwrap();
            position = next;
            for p in frames.iter().filter_map(|frame| progress(frame)) {
                assert_eq!(p.lap_limit, laps as i32, "row {row}");
                if p.racer_guid == PLAYER {
                    assert!((completed..=completed + 1).contains(&p.laps_completed));
                    if p.laps_completed > completed {
                        assert!(p.best_lap_time() > 0.0 && p.total_time() >= p.best_lap_time());
                        completed += 1;
                    }
                }
                board.insert(p.racer_guid, p);
            }
            if completed == laps as i32 {
                assert_eq!(frames.last().unwrap().as_slice(), &[33, 0, 1, 0, 10, 0, 0, 0]);
                break;
            }
        }
        assert_eq!(completed, laps as i32, "row {row}");
        assert_eq!(board.len(), usize::from(opponents) + 1);
        let price = kart.state().race.as_ref().unwrap().session.reward.unwrap();
        let coins = inventory.state().coins + boost.coins(price.coins);
        let xp = profiles.state().experience.get(&48).copied().unwrap_or(0) + boost.stars(price.xp);
        let claim = kart.claim_reward_with_event(&mut inventory, &mut profiles, boost).unwrap();
        assert!(claim.paid);
        assert_eq!(claim.minigame_id, Some(row));
        let toast = claim.replies.iter().find(|p| p.starts_with(&[50, 0, 1])).unwrap();
        assert_eq!(toast[4..8], boost.coins(price.coins).to_le_bytes());
        assert_eq!(toast[8..12], boost.stars(price.xp).to_le_bytes());

        let close = kart.tick(now + RESULTS_HOLD_MS).unwrap();
        assert_eq!(close.last().unwrap().as_slice(), &[33, 0, 1, 0, 11, 0, 0, 0]);
        for p in close.iter().filter_map(|frame| progress(frame)) {
            board.insert(p.racer_guid, p);
        }
        let place = (board[&PLAYER].slot + 1) as u8;
        let mut results = board.into_values().collect::<Vec<_>>();
        results.sort_by_key(|p| p.slot);
        for (index, p) in results.iter().enumerate() {
            assert_eq!(p.slot, index as i32, "row {row}");
            assert_eq!(p.laps_completed, completed);
            assert!(p.best_lap_time() > 0.0 && p.total_time() >= p.best_lap_time());
        }
        assert!(results.windows(2).all(|pair| pair[0].total_time() <= pair[1].total_time()));

        assert_eq!(claim.placement, (opponents > 0).then_some(place));
        let again = kart.claim_reward_with_event(&mut inventory, &mut profiles, boost).unwrap();
        assert!(!again.paid && again.replies.is_empty());
        assert_eq!(inventory.state().coins, coins);
        assert_eq!(profiles.state().experience[&48], xp);
        assert_eq!(kart.exit().unwrap(), character());
    }
}

/// No Wildwood row cuts a race short any more (sheet C13): a challenge's clock is its quest goal,
/// so a slow driver (20 m/s, about 90 s a lap, past every Sprint and Endurance par) still finishes
/// and sees the board, and a fast one (40 m/s) does too. The 600 s race window alone ends a race.
#[test]
fn wildwood_rows_finish_for_a_fast_driver_and_the_challenges_end_for_a_slow_one() {
    for row in WILDWOOD {
        assert_eq!(drive(row, 40.0), RacePhase::Finished, "row {row}, fast");
        assert_eq!(drive(row, 20.0), RacePhase::Finished, "row {row}, slow");
    }
}
