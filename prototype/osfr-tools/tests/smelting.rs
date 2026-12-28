#[path = "common/crafting_results.rs"]
mod crafting_results;
use osfr_tools::smelting::{self, payload_packet, Smelting, SmeltingPhase, SmeltingState};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture {
    path: PathBuf,
    content: Value,
}
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "osfr-smelting-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let data = [
            [1, 5, 1, 1, 0, 20, 2, 3, 50, 100, 200],
            [65, 8, 3, 100, 100, 0, 0, 0, 0, 0, 0],
            [100, 1, 500, 0, 0, 0, 0, 0, 0, 0, 0],
            [2, 500, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ];
        let content = json!({"schema_version":1,"game_id":77,"profile_id":14,
            "name_id":501,"description_id":502,"icon_id":503,
            "reconstructed_phase_values":true,"phase_notice":"synthetic explicitly reconstructed test configuration",
            "phases":data.iter().enumerate().map(|(i,d)| json!({"id":i+1,"sequence":i+1,"duration":90,
                "objective_id":0,"start_id":0,"end_id":0,"stage_type":101+i,"data":d})).collect::<Vec<_>>(),
            "recipe":{"key":"miner.copper_bar.sample"}});
        let f = Self { path, content };
        f.write();
        f
    }
    fn write(&self) {
        fs::write(
            self.path.join("smelting.json"),
            serde_json::to_vec(&self.content).unwrap(),
        )
        .unwrap();
        fs::write(
            self.path.join("recipes.json"),
            include_str!("../data/content/recipes.json"),
        )
        .unwrap();
    }
    fn load(&self, state: Option<SmeltingState>) -> Smelting {
        Smelting::load(&self.path, state).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.path.join("smelting.json"));
        let _ = fs::remove_file(self.path.join("recipes.json"));
        let _ = fs::remove_file(self.path.join("minigame_rewards.json"));
        let _ = fs::remove_dir(&self.path);
    }
}
fn id(g: &Smelting) -> i32 {
    g.state().active.as_ref().unwrap().instance_id
}
fn send(g: &mut Smelting, text: &str) -> smelting::SmeltingOutcome {
    let mut packet = payload_packet(id(g), text).unwrap();
    packet[11..15].copy_from_slice(&(-1_i32).to_le_bytes());
    g.handle(&packet).unwrap()
}

#[test]
fn shared_native_go_sentinel_is_bound_to_offered_smelting_instance() {
    let fixture = Fixture::new();
    let mut game = fixture.load(None);
    game.begin(14).unwrap();
    let mut native = vec![39, 0, 5];
    for value in [id(&game), -1, -1] {
        native.extend(value.to_le_bytes());
    }
    assert_eq!(native, native_vector("smelting_start"));
    let offered = game.state().clone();
    for (offset, value) in [(3, id(&game) + 1), (7, 0), (11, 0), (11, 46), (11, -2)] {
        let mut wrong = native.clone();
        wrong[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(game.handle(&wrong).unwrap().replies.is_empty());
        assert_eq!(game.state(), &offered);
    }
    let mut payload = payload_packet(id(&game), "FRServer_ReadyForGameData").unwrap();
    payload[11..15].copy_from_slice(&(-1i32).to_le_bytes());
    assert_eq!(payload, native_vector("smelting_ready"));
    assert!(game.handle(&payload).unwrap().replies.is_empty());
    assert_eq!(game.state(), &offered);
    let launched = game.handle(&native).unwrap();
    assert_eq!(launched.replies, vec![vector("start"), vector("launch")]);
    assert_eq!(
        game.state().active.as_ref().unwrap().phase,
        SmeltingPhase::Playing
    );
    let playing = game.state().clone();
    assert!(game.handle(&native).unwrap().replies.is_empty());
    assert_eq!(game.state(), &playing);
    for (offset, value) in [(3, id(&game) + 1), (7, 0), (11, 0), (11, 46), (11, -2)] {
        let mut wrong = payload.clone();
        wrong[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(game.handle(&wrong).unwrap().replies.is_empty());
        assert_eq!(game.state(), &playing);
    }
    let mut malformed = payload.clone();
    malformed.pop();
    assert!(game.handle(&malformed).is_err());
    assert_eq!(game.state(), &playing);
    assert_eq!(game.handle(&payload).unwrap().replies.len(), 6);
    let supplied = game.state().clone();
    assert!(game.handle(&payload).unwrap().replies.is_empty());
    assert_eq!(game.state(), &supplied);
    game.cancel();
    game.begin(14).unwrap();
    let next = game.state().clone();
    assert!(game.handle(&native).unwrap().replies.is_empty());
    assert_eq!(game.state(), &next);
}
fn start_and_ready(g: &mut Smelting) -> smelting::SmeltingOutcome {
    let mut start = vec![39, 0, 5];
    for n in [id(g), -1, -1] {
        start.extend(n.to_le_bytes());
    }
    g.handle(&start).unwrap();
    send(g, "FRServer_ReadyForGameData")
}

fn round(g: &mut Smelting, stage: i32, seconds: u32) {
    for (kind, value) in [0, 0, 1, seconds].into_iter().enumerate() {
        send(g, &format!("FRServer_StatUpdate\t{stage}\t{kind}\t{value}"));
    }
}

fn rounds(g: &mut Smelting) {
    for stage in 101..=104 {
        round(g, stage, 1);
    }
    send(g, "FRServer_StatUpdate\t-1\t8\t1)");
}

fn refuse(g: &mut Smelting, message: &str) {
    let before = g.state().clone();
    let packet = payload_packet(id(g), message).unwrap();
    assert!(g.handle(&packet).is_err(), "{message}");
    assert_eq!(g.state(), &before);
}

#[test]
fn smelting_offer_cannot_skip_start_or_change_reported_rounds() {
    let f = Fixture::new();
    let mut g = f.load(None);
    g.begin(14).unwrap();
    let offered = g.state().clone();
    let premature = payload_packet(id(&g), "FRServer_GameLost\tundefined").unwrap();
    assert!(g.handle(&premature).unwrap().replies.is_empty());
    let ready = payload_packet(id(&g), "FRServer_ReadyForGameData").unwrap();
    assert!(g.handle(&ready).unwrap().replies.is_empty());
    assert_eq!(g.state(), &offered);
    refuse(&mut g, "FRServer_ScoreSet\t100");
    start_and_ready(&mut g);
    round(&mut g, 101, 1);
    assert!(!send(&mut g, "FRServer_StatUpdate\t101\t3\t1)").changed);
    refuse(&mut g, "FRServer_StatUpdate\t101\t3\t2)");
    refuse(&mut g, "FRServer_StatUpdate\t-1\t8\t1)");
}

#[test]
fn failed_measurement_reopens_only_the_unscored_pour_and_keeps_the_stopwatch() {
    let f = Fixture::new();
    let mut g = f.load(None);
    g.begin(14).unwrap();
    start_and_ready(&mut g);
    // Original movie wire, 20261008T173814Z frames 4373..8848. The first
    // measurement failed at 122s; the second earned 100 points in 4s.
    for (stage, stats, score) in [
        (101, [17, 40, 28, 152], Some(3897)),
        (102, [0, 0, 0, 122], None),
        (102, [0, 1, 0, 4], Some(3997)),
        (103, [0, 0, 0, 157], Some(4497)),
        (104, [0, 0, 0, 11], Some(5497)),
    ] {
        send(&mut g, "FRServer_RoundTransitionPause\tfalse");
        send(&mut g, "FRServer_RoundTransitionPause\ttrue");
        for (kind, value) in stats.into_iter().enumerate() {
            send(&mut g, &format!("FRServer_StatUpdate\t{stage}\t{kind}\t{value})"));
        }
        if let Some(score) = score {
            send(&mut g, &format!("FRServer_ScoreSet\t{score}"));
        }
        if stage == 102 {
            refuse(&mut g, "FRServer_StatUpdate\t102\t3\t99)");
            g = f.load(Some(g.state().clone()));
        }
    }
    refuse(&mut g, "FRServer_StatUpdate\t102\t1\t0)");
    send(&mut g, "FRServer_StopLevel\t4\t1)");
    for (kind, value) in [(5, 17), (6, 41), (7, 28), (4, 448), (8, 2)] {
        send(&mut g, &format!("FRServer_StatUpdate\t-1\t{kind}\t{value})"));
    }
    let win = send(&mut g, "FRServer_GameWon\t5497\t10");
    assert_eq!(win.transaction.unwrap().grants, [(21785, 5)]);
    assert_eq!(&win.replies[1][20..24], &448_i32.to_le_bytes());
    assert_eq!(&win.replies[1][24..28], &5497_i32.to_le_bytes());
    assert_eq!(g.state().active.as_ref().unwrap().round_stats[1][3], Some(4.0));
    assert!(!send(&mut g, "FRServer_GameWon\t5497\t10").changed);
}

#[test]
fn mold_retry_keeps_furnace_score_and_counts_failed_attempts_on_loss() {
    let f = Fixture::new();
    let mut g = f.load(None);
    g.begin(14).unwrap();
    start_and_ready(&mut g);
    for stage in 101..=103 {
        round(&mut g, stage, 1);
    }
    send(&mut g, "FRServer_ScoreSet\t2500");
    round(&mut g, 104, 8);
    send(&mut g, "FRServer_RoundTransitionPause\tfalse");
    assert!(!send(&mut g, "FRServer_RoundTransitionPause\tfalse").changed);
    refuse(&mut g, "FRServer_StatUpdate\t-1\t8\t1)");
    round(&mut g, 104, 3);
    refuse(&mut g, "FRServer_ScoreSet\t3001");
    let lost = send(&mut g, "FRServer_GameLost\tundefined");
    assert_eq!(&lost.replies[1][15..16], &[0]);
    assert_eq!(&lost.replies[1][20..24], &14_i32.to_le_bytes());
    assert_eq!(&lost.replies[1][24..28], &2500_i32.to_le_bytes());
    assert!(lost.transaction.is_none() && lost.payout.is_none());
    assert!(!send(&mut g, "FRServer_RoundTransitionPause\tfalse").changed);
    assert!(!send(&mut g, "FRServer_GameLost\tundefined").changed);
}

#[test]
fn smelting_mold_count_must_match_configured_score_increment_and_survive_reload() {
    let mut f = Fixture::new();
    f.content["phases"][3]["data"][1] = json!(750);
    f.write();
    let mut g = f.load(None);
    g.begin(14).unwrap();
    start_and_ready(&mut g);
    for stage in 101..=103 {
        round(&mut g, stage, 1);
    }
    send(&mut g, "FRServer_ScoreSet\t2500");
    round(&mut g, 104, 1);
    refuse(&mut g, "FRServer_ScoreSet\t2500");
    refuse(&mut g, "FRServer_ScoreSet\t3251");
    refuse(&mut g, "FRServer_ScoreSet\t7000");
    send(&mut g, "FRServer_ScoreSet\t4000");
    let mut g = f.load(Some(g.state().clone()));
    refuse(&mut g, "FRServer_GameWon\t4000\t10");
    for bars in ["0", "1.5", "3", "6", "10"] {
        refuse(&mut g, &format!("FRServer_StatUpdate\t-1\t8\t{bars})"));
    }
    send(&mut g, "FRServer_StatUpdate\t-1\t8\t2)");
    assert!(!send(&mut g, "FRServer_StatUpdate\t-1\t8\t2)").changed);
    refuse(&mut g, "FRServer_StatUpdate\t-1\t8\t1)");
    refuse(&mut g, "FRServer_GameWon\t4000\t2");
    refuse(&mut g, "FRServer_GameWon\t4001\t10");
    let mut corrupt = g.state().clone();
    corrupt.active.as_mut().unwrap().game_stats[4] = Some(3.0);
    assert!(Smelting::load(&f.path, Some(corrupt)).is_err());
    let win = send(&mut g, "FRServer_GameWon\t4000\t10");
    let tx = win.transaction.unwrap();
    assert_eq!(tx.consumes, [(2739, 5), (879, 3)]);
    assert_eq!(tx.grants, [(21785, 5)]);
    assert!(!send(&mut g, "FRServer_GameWon\t4000\t10").changed);
}

#[test]
fn smelting_mold_is_bounded_by_the_offered_ore_even_without_score_updates() {
    let mut f = Fixture::new();
    f.content["phases"][0]["data"][1] = json!(3);
    f.write();
    let mut g = f.load(None);
    g.begin(14).unwrap();
    start_and_ready(&mut g);
    for stage in 101..=104 {
        round(&mut g, stage, 1);
    }
    refuse(&mut g, "FRServer_StatUpdate\t-1\t8\t4");
    refuse(&mut g, "FRServer_StatUpdate\t-1\t8\t0");
    send(&mut g, "FRServer_StatUpdate\t-1\t8\t3");
    refuse(&mut g, "FRServer_GameWon\t1499\t10");
    assert!(send(&mut g, "FRServer_GameWon\t3000\t10").completed);
}

#[test]
fn native_results_ack_never_closes_or_repeats_recipe() {
    let f = Fixture::new();
    let mut g = f.load(None);
    g.begin(14).unwrap();
    g.handle(&native_vector("smelting_start")).unwrap();
    send(&mut g, "FRServer_ReadyForGameData");
    let active = id(&g);
    let ack = crafting_results::ack(active);
    let playing = g.state().clone();
    assert!(!g.handle(&ack).unwrap().changed);
    assert_eq!(g.state(), &playing);
    rounds(&mut g);
    let won = send(&mut g, "FRServer_GameWon\t900\t10");
    assert_eq!(
        won.replies.iter().map(|p| p[2]).collect::<Vec<_>>(),
        [14, 18, 47, 19]
    );
    let terminal = g.state().clone();
    for (offset, value) in [(3, active), (3, active - 1), (7, 0), (11, 77), (11, 46)] {
        let mut altered = ack.clone();
        altered[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        let out = g.handle(&altered).unwrap();
        assert!(!out.changed && out.replies.is_empty() && out.transaction.is_none());
        assert_eq!(g.state(), &terminal);
    }
    for bad in [&ack[..14], &[ack.as_slice(), &[0]].concat()] {
        assert!(g.handle(bad).is_err());
    }
    for text in [
        "FRServer_GameOver",
        "FRServer_GameWon\t900\t10",
        "FRServer_GameLost\tundefined",
        "FRServer_ScoreSet\t901",
    ] {
        let out = send(&mut g, text);
        assert!(out.replies.is_empty() && out.transaction.is_none());
        assert_eq!(g.state(), &terminal);
    }
    let mut restored = f.load(Some(terminal));
    assert!(!restored.handle(&ack).unwrap().changed);
    assert!(send(&mut restored, "FRServer_GameWon\t900\t10")
        .transaction
        .is_none());
    let close = send(&mut g, "FRServer_GameClose");
    assert!(close.changed && close.replies.is_empty() && close.transaction.is_none());
    assert!(!g.active());
    assert_eq!(g.state().completed, 1);
}

#[test]
fn shared_original_stat_suffix_is_narrow_and_never_completes_a_recipe() {
    let f = Fixture::new();
    let mut g = f.load(None);
    g.begin(14).unwrap();
    g.handle(&native_vector("smelting_start")).unwrap();
    send(&mut g, "FRServer_ReadyForGameData");
    let out = send(&mut g, "FRServer_StatUpdate\t101\t0\t33)");
    assert!(out.changed && out.transaction.is_none() && !out.completed);
    assert_eq!(
        g.state().active.as_ref().unwrap().round_stats[0][0],
        Some(33.0)
    );
    let before = g.state().clone();
    for message in [
        "FRServer_StatUpdate\t101\t0\t33))",
        "FRServer_StatUpdate\t101\t0\t)",
        "FRServer_StatUpdate\t101\t0\t(33)",
        "FRServer_StatUpdate\t101\t0\t33)junk",
        "FRServer_StatUpdate\t101)\t0\t33)",
        "FRServer_StatUpdate\t101\t0)\t33)",
        "FRServer_StatUpdate\t101\t0\t0.5)",
        "FRServer_StatUpdate\t101\t3\t3601)",
        "FRServer_StatUpdate\t101\t0\tNaN)",
        "FRServer_StatUpdate\t101\t0\tinf)",
        "FRServer_StatUpdate\t102\t0\t1)",
        "FRServer_StatUpdate\t-1\t4\t99)",
        "FRServer_StopLevel\t4\t1))",
        "FRServer_StopLevel\t4)\t1)",
        "FRServer_StopLevel\t3\t1)",
        "FRServer_StopLevel\t4\t2)",
        "FRServer_ScoreSet\t800)",
        "FRServer_ScoreSet\t1000000001",
        "FRServer_GameWon\t800\t0)",
    ] {
        assert!(
            g.handle(&payload_packet(id(&g), message).unwrap()).is_err(),
            "{message}"
        );
        assert_eq!(g.state(), &before, "{message}");
    }
    for message in ["FRServer_StopLevel\t4\t1)", "FRServer_StopLevel\t4\t0"] {
        let out = send(&mut g, message);
        assert!(!out.changed && out.transaction.is_none() && !out.completed);
    }
    assert!(send(&mut g, "FRServer_ScoreSet\t800").transaction.is_none());
    assert_eq!(g.state().completed, 0);
}
fn vector(name: &str) -> Vec<u8> {
    let v: Value =
        serde_json::from_str(include_str!("fixtures/smelting-community-vectors.json")).unwrap();
    v["vectors"][name]
        .as_str()
        .unwrap()
        .as_bytes()
        .chunks_exact(2)
        .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
        .collect()
}

fn native_vector(name: &str) -> Vec<u8> {
    let value: Value =
        serde_json::from_str(include_str!("fixtures/native-crafting-client-vectors.json")).unwrap();
    value["vectors"][name]
        .as_str()
        .unwrap()
        .as_bytes()
        .chunks_exact(2)
        .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
        .collect()
}

#[test]
fn native_payload_info_and_game_over_equal_compiled_community_vectors() {
    let f = Fixture::new();
    let mut g = f.load(None);
    // The community vector sends the job id; the client filters on the job's type (`00c8ff30`).
    let mut info = vector("info");
    info[31..35].copy_from_slice(&9_i32.to_le_bytes());
    // The card reads game 77's own Games window row, not the fixture's words.
    info[15..19].copy_from_slice(&386068_i32.to_le_bytes());
    info[23..27].copy_from_slice(&37273_i32.to_le_bytes());
    info[27..31].copy_from_slice(&1_i32.to_le_bytes());
    assert_eq!(g.begin(14).unwrap().replies[0], info);
    let mut start = vec![39, 0, 5];
    for n in [id(&g), -1, 77] {
        start.extend(n.to_le_bytes());
    }
    let started = g.handle(&start).unwrap();
    assert_eq!(started.replies[0], vector("start"));
    assert_eq!(started.replies[1], vector("launch"));
    assert_eq!(g.handle(&start).unwrap().replies.len(), 1);
    assert_eq!(
        payload_packet(id(&g), "FRServer_ReadyForGameData").unwrap(),
        vector("payload")
    );
    send(&mut g, "FRServer_ReadyForGameData");
    rounds(&mut g);
    let won = send(&mut g, "FRServer_GameWon\t900\t10");
    assert_eq!(
        &won.replies[1..],
        &[
            crafting_results::vector("smelting_won"),
            crafting_results::vector("smelting_scores"),
            crafting_results::vector("smelting_remove")
        ]
    );
    assert!(g.cancel().replies.is_empty());
}

#[test]
fn four_round_win_is_single_server_recipe_intent_and_survives_restart() {
    let f = Fixture::new();
    let mut g = f.load(None);
    assert!(g.begin(43).is_err());
    assert!(g.state().active.is_none());
    g.begin(14).unwrap();
    assert!(g.begin(14).is_err());
    assert_eq!(g.requirements(), &[(2739, 5), (879, 3)]);
    let data = start_and_ready(&mut g);
    assert_eq!(data.replies.len(), 6);
    for (i, b) in data.replies[1..5].iter().enumerate() {
        let s = std::str::from_utf8(&b[19..b.len() - 1]).unwrap();
        assert!(s.starts_with("OnPhaseDataMsg\t"));
        let cells: Vec<_> = s
            .split('\t')
            .nth(1)
            .unwrap()
            .trim_end_matches('^')
            .split('^')
            .collect();
        assert_eq!(cells.len(), 19);
        assert_eq!(cells[2], (i + 1).to_string());
    }
    rounds(&mut g);
    // Client quantity is deliberately NOT the granted quantity.
    let won = send(&mut g, "FRServer_GameWon\t900\t10");
    let transaction = won.transaction.unwrap();
    // Client tutorial locale 1772250646 says five Copper Bars, superseding the old local ten-bar value.
    assert_eq!(transaction.grants, vec![(21785, 5)]);
    assert_eq!(transaction.consumes, vec![(2739, 5), (879, 3)]);
    assert!(won.completed);
    let saved: SmeltingState =
        serde_json::from_slice(&serde_json::to_vec(g.state()).unwrap()).unwrap();
    let mut restored = f.load(Some(saved));
    assert_eq!(restored.state().completed, 1);
    assert!(send(&mut restored, "FRServer_GameWon\t900\t10")
        .transaction
        .is_none());
    assert_eq!(restored.state().completed, 1);
    let previous = id(&restored);
    restored.cancel();
    restored.begin(14).unwrap();
    assert_ne!(previous, id(&restored));
}

#[test]
fn malformed_stale_and_early_victory_do_not_commit() {
    let f = Fixture::new();
    let mut g = f.load(None);
    g.begin(14).unwrap();
    start_and_ready(&mut g);
    let old = g.state().clone();
    for text in [
        "FRServer_GameWon\t1\t10",
        "FRServer_StatUpdate\t104\t0\t1",
        "FRServer_StatUpdate\t101\t0\tNaN",
        "FRServer_StatUpdate\t101\t0\t1.5",
        "FRServer_StatUpdate\t101\t3\t3601",
        "FRServer_Pause\tmaybe",
        "FRServer_GameWon\t1\t11",
    ] {
        assert!(
            g.handle(&payload_packet(id(&g), text).unwrap()).is_err(),
            "{text}"
        );
        assert_eq!(g.state(), &old);
    }
    let valid = payload_packet(id(&g), "FRServer_ReadyForGameData").unwrap();
    for end in 2..valid.len() {
        assert!(g.handle(&valid[..end]).is_err());
        assert_eq!(g.state(), &old);
    }
    let mut bad = valid.clone();
    bad.push(0);
    assert!(g.handle(&bad).is_err());
    let mut bad = valid.clone();
    bad[19] = 0;
    assert!(g.handle(&bad).is_err());
    let stale = payload_packet(id(&g) - 1, "FRServer_GameWon\t1\t10").unwrap();
    assert!(!g.handle(&stale).unwrap().changed);
    assert_eq!(g.state(), &old);
    assert!(payload_packet(id(&g), "x".repeat(4096).as_str()).is_err());
}

#[test]
fn cancelling_or_losing_never_grants_and_does_not_reuse_instance() {
    let f = Fixture::new();
    let mut g = f.load(None);
    g.begin(14).unwrap();
    let previous = id(&g);
    start_and_ready(&mut g);
    assert!(send(&mut g, "FRServer_GameLost\tundefined")
        .transaction
        .is_none());
    assert_eq!(
        g.state().active.as_ref().unwrap().phase,
        SmeltingPhase::Lost
    );
    let mut late_start = vec![39, 0, 5];
    for value in [previous, -1, 77] {
        late_start.extend(value.to_le_bytes());
    }
    assert!(g.handle(&late_start).unwrap().replies.is_empty());
    send(&mut g, "FRServer_GameClose");
    assert!(!g.active());
    assert_eq!(g.state().completed, 0);
    g.begin(14).unwrap();
    assert_ne!(previous, id(&g));
    assert!(g.cancel().changed);
    assert!(!g.cancel().changed);
}

#[test]
fn staged_completion_can_roll_back_and_duplicate_data_does_not_reset_stopwatch() {
    let f = Fixture::new();
    let mut committed = f.load(None);
    committed.begin(14).unwrap();
    start_and_ready(&mut committed);
    // The original timer counts up; the row's nominal90 is not a deadline.
    send(&mut committed, "FRServer_StatUpdate\t101\t3\t120");
    let before = committed.state().clone();
    let duplicate = send(&mut committed, "FRServer_ReadyForGameData");
    assert!(duplicate.replies.is_empty());
    assert!(!duplicate.changed);
    assert_eq!(committed.state(), &before);

    // Dropping a staged service models failed inventory/persistence commit.
    let mut staged = committed.clone();
    round(&mut staged, 101, 120);
    for stage in 102..=104 {
        round(&mut staged, stage, 1);
    }
    send(&mut staged, "FRServer_StatUpdate\t-1\t8\t5");
    assert!(send(&mut staged, "FRServer_GameWon\t3100\t10")
        .transaction
        .is_some());
    assert_eq!(committed.state(), &before);
    assert_eq!(committed.state().completed, 0);
}

#[test]
fn unsafe_content_and_corrupt_state_are_rejected_without_reset() {
    let mut f = Fixture::new();
    let original = f.content.clone();
    for (key, value) in [
        ("schema_version", json!(2)),
        ("reconstructed_phase_values", json!(false)),
        ("phase_notice", json!("")),
    ] {
        f.content = original.clone();
        f.content[key] = value;
        f.write();
        assert!(Smelting::load(&f.path, None).is_err());
    }
    for (stage, field, value) in [
        (0, "duration", json!(0)),
        (0, "stage_type", json!(104)),
        (2, "data", json!([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
    ] {
        f.content = original.clone();
        f.content["phases"][stage][field] = value;
        f.write();
        assert!(Smelting::load(&f.path, None).is_err());
    }
    f.content = original;
    f.write();
    let mut g = f.load(None);
    g.begin(14).unwrap();
    let mut s = g.state().clone();
    s.active.as_mut().unwrap().phase = SmeltingPhase::Won;
    assert!(Smelting::load(&f.path, Some(s)).is_err());
    let mut s = g.state().clone();
    s.active.as_mut().unwrap().round_stats[0][0] = Some(f64::INFINITY);
    assert!(Smelting::validate_state(&s).is_err());
    start_and_ready(&mut g);
    for (kind, value) in [(0, 1.5), (3, 3601.0)] {
        let mut s = g.state().clone();
        s.active.as_mut().unwrap().round_stats[0][kind] = Some(value);
        assert!(Smelting::validate_state(&s).is_err());
    }
    let mut s = g.state().clone();
    s.active.as_mut().unwrap().game_stats[4] = Some(1.0);
    assert!(Smelting::validate_state(&s).is_err());
    let mut s = g.state().clone();
    s.next_instance_id = i32::MAX;
    let mut exhausted = f.load(Some(s));
    exhausted.cancel();
    assert!(exhausted.begin(14).is_err());
    fs::write(f.path.join("smelting.json"), vec![b' '; 32769]).unwrap();
    assert!(Smelting::load(&f.path, None).is_err());
}

#[test]
#[ignore = "requires opt-in private prepared Smelting77 config, no client launch"]
fn private_original_movie_metadata_and_recipe_load() {
    let path = std::env::var_os("OSFR_SMELTING_CONTENT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../lab/references/rust-opening")
        });
    let mut g = Smelting::load(&path, None).unwrap();
    let init = g.begin(14).unwrap();
    assert!(init.replies[0].starts_with(&[39, 0, 16]));
    assert_eq!(
        i32::from_le_bytes(init.replies[0][15..19].try_into().unwrap()),
        386068
    );
    start_and_ready(&mut g);
    rounds(&mut g);
    let win = send(&mut g, "FRServer_GameWon\t1000\t10");
    assert!(win.completed);
    assert_eq!(win.transaction.unwrap().grants, [(21785, 5)]);
}

#[test]
fn every_miner_catalog_recipe_uses_exact_transaction_once() {
    let catalog: Value =
        serde_json::from_str(include_str!("../data/content/recipes.json")).unwrap();
    let recipes = catalog["records"].as_array().unwrap();
    let fixture = Fixture::new();
    fs::write(
        fixture.path.join("minigame_rewards.json"),
        include_str!("../data/content/minigame_rewards.json"),
    ).unwrap();
    let mut game = fixture.load(None);
    for row in recipes.iter().filter(|row| row["job"] == "miner") {
        let key = row["key"].as_str().unwrap();
        let game_id = row["minigame_id"].as_i64().unwrap() as i32;
        let available: Vec<_> = row["ingredients"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                (
                    item["definition_id"].as_i64().unwrap() as i32,
                    item["count"].as_u64().unwrap() as u32,
                )
            })
            .collect();
        let previous = game.state().completed;
        let offered = game.begin_recipe(14, key, 20, true, &available).unwrap();
        let instance = id(&game);
        assert_eq!(
            i32::from_le_bytes(offered.replies[0][11..15].try_into().unwrap()),
            game_id
        );
        let mut start_request = vec![39, 0, 5];
        for value in [instance, -1, -1] {
            start_request.extend(value.to_le_bytes());
        }
        game.handle(&start_request).unwrap();
        let data = send(&mut game, "FRServer_ReadyForGameData");
        assert_eq!(
            i32::from_le_bytes(data.replies[0][11..15].try_into().unwrap()),
            game_id
        );
        let phase = |i: usize| {
            osfr_tools::minigame::movie_text(&data.replies[i])
                .unwrap()
                .split('^')
                .skip(8)
                .take(4)
                .map(|v| v.parse::<i32>().unwrap())
                .collect::<Vec<_>>()
        };
        let (ore, large, medium, measure) = match game_id {
            77 => (1, 1, 1, 65),
            134 => (2, 1, 1, 70),
            135 => (3, 2, 1, 75),
            136 => (4, 2, 2, 80),
            137 => (5, 3, 2, 85),
            _ => panic!("unmapped metal {key}"),
        };
        assert_eq!(phase(1), [ore, 5, large, medium], "{key}");
        assert_eq!(phase(2)[0], measure, "{key}");
        rounds(&mut game);
        let won = send(&mut game, "FRServer_GameWon\t900\t10");
        assert!(won.payout.is_some(), "{key}");
        let transaction = won.transaction.unwrap();
        assert_eq!(transaction.consumes, available, "{key}");
        assert_eq!(
            transaction.grants,
            // The five original recipe pages all give five bars, even
            // though this movie report claims just one.
            vec![(row["output"]["definition_id"].as_i64().unwrap() as i32, 5)],
            "{key}"
        );
        assert_eq!(
            transaction.experience_points,
            row["experience_points"].as_u64().unwrap() as u32,
            "{key}"
        );
        assert!(
            send(&mut game, "FRServer_GameWon\t900\t10")
                .transaction
                .is_none(),
            "{key}"
        );
        send(&mut game, "FRServer_GameClose");
        game.begin_recipe(14, key, 20, true, &available).unwrap();
        let replay = id(&game);
        start_request[2] = 6;
        assert!(!game.handle(&start_request).unwrap().changed, "late quit: {key}");
        start_request[3..7].copy_from_slice(&replay.to_le_bytes());
        let quit = game.handle(&start_request).unwrap();
        assert!(!game.active() && quit.transaction.is_none() && quit.payout.is_none(), "{key}");
        assert_eq!(game.state().completed, previous + 1, "{key}");
    }
    assert!(game.state().completed > 0);
}

#[test]
fn smelting_recipe_rejections_leave_state_unchanged() {
    let fixture = Fixture::new();
    let mut game = fixture.load(None);
    let state = game.state().clone();
    let key = "miner.copper_bar.sample";
    let available = game.requirements().to_vec();
    let mut missing = available.clone();
    missing[0].1 -= 1;
    assert!(game.begin_recipe(14, key, 1, true, &missing).is_err());
    assert_eq!(game.state(), &state);
    assert!(game.begin_recipe(14, key, 1, false, &available).is_err());
    assert_eq!(game.state(), &state);
    assert!(game
        .begin_recipe(14, "miner.unknown", 20, true, &available)
        .is_err());
    assert_eq!(game.state(), &state);
}
