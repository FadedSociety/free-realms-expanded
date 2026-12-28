#[path = "common/crafting_results.rs"]
mod crafting_results;
use osfr_tools::cooking::{self, Cooking, CookingPhase, CookingState, payload_packet};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);
const STAGES: [i32; 6] = [1, 2, 3, 6, 17, 7];
const STEW: [i32; 7] = [2, 3, 1, 8, 6, 17, 7];

struct Fixture {
    path: PathBuf,
    content: Value,
}
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "osfr-cooking-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let data = [
            [10, 8, 15, 2, 50, 1, 0, 0, 0, 0, 0],
            [24, 15, 1, 1, 100, 0, 0, 0, 0, 0, 0],
            [40, 2, 2, 0, 20, 20, 2, 3, 100, 200, 400],
            [49, 8, 3, 100, 500, 0, 0, 0, 0, 0, 0],
            [46, 0, 500, 0, 0, 0, 0, 0, 0, 0, 0],
            [46, 10, 0, 100, 0, 0, 0, 0, 0, 0, 0],
        ];
        let content = json!({"schema_version":1,"game_id":46,"profile_id":45,
            "name_id":501,"description_id":502,"icon_id":503,
            "reconstructed_phase_values":true,"phase_notice":"Synthetic explicitly reconstructed configuration",
            "phases":data.iter().enumerate().map(|(i,d)| json!({"id":i+1,"sequence":i+1,"duration":90,
                "objective_id":0,"start_id":0,"end_id":0,"stage_type":STAGES[i],"data":d})).collect::<Vec<_>>(),
            "recipe":{"key":"chef.strong_arm_stew.sample"}});
        let f = Self { path, content };
        f.write();
        f
    }
    fn write(&self) {
        fs::write(
            self.path.join("cooking.json"),
            serde_json::to_vec(&self.content).unwrap(),
        )
        .unwrap();
        fs::write(
            self.path.join("recipes.json"),
            include_str!("../data/content/recipes.json"),
        )
        .unwrap();
    }
    fn load(&self, state: Option<CookingState>) -> Cooking {
        Cooking::load(&self.path, state).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.path.join("cooking.json"));
        let _ = fs::remove_file(self.path.join("recipes.json"));
        let _ = fs::remove_file(self.path.join("minigame_rewards.json"));
        let _ = fs::remove_dir(&self.path);
    }
}
fn id(g: &Cooking) -> i32 {
    g.state().active.as_ref().unwrap().instance_id
}
/// A movie payload as the native client sends it after launch: GameId -1 (`SendPayload
/// 009be6b0`), bound by the active instance, so any recipe's game accepts it (L099).
fn send(g: &mut Cooking, text: &str) -> cooking::CookingOutcome {
    let mut packet = payload_packet(id(g), text).unwrap();
    packet[11..15].copy_from_slice(&(-1_i32).to_le_bytes());
    g.handle(&packet).unwrap()
}
fn start(g: &mut Cooking) -> cooking::CookingOutcome {
    let mut b = vec![39, 0, 5];
    for n in [id(g), -1, 46] {
        b.extend(n.to_le_bytes());
    }
    g.handle(&b).unwrap()
}

#[test]
fn captured_native_go_sentinel_starts_only_the_matching_offered_instance() {
    let fixture = Fixture::new();
    let mut game = fixture.load(None);
    game.begin(45).unwrap();
    // Exact reassembled native run154503 frame4726 / app2558,39/5.
    let captured = [
        0x27, 0, 5, 0x81, 0xe7, 0xbd, 2, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    ];
    assert_eq!(captured.as_slice(), native_vector("cooking_start"));
    assert_eq!(id(&game), 46_000_001);
    let offered = game.state().clone();
    for (offset, value) in [
        (3, id(&game) + 1),
        (7, 0),
        (11, 0),
        (11, 77),
        (11, 560),
        (11, -2),
    ] {
        let mut wrong = captured;
        wrong[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(game.handle(&wrong).unwrap().replies.is_empty());
        assert_eq!(game.state(), &offered);
    }
    let mut sentinel_payload = payload_packet(id(&game), "FRServer_ReadyForGameData").unwrap();
    sentinel_payload[11..15].copy_from_slice(&(-1i32).to_le_bytes());
    assert_eq!(sentinel_payload, native_vector("cooking_ready"));
    assert!(game.handle(&sentinel_payload).unwrap().replies.is_empty());
    assert_eq!(game.state(), &offered);
    let launched = game.handle(&captured).unwrap();
    assert_eq!(launched.replies, vec![vector("start"), vector("launch")]);
    assert_eq!(
        game.state().active.as_ref().unwrap().phase,
        CookingPhase::Playing
    );
    let playing = game.state().clone();
    assert!(game.handle(&captured).unwrap().replies.is_empty());
    assert_eq!(game.state(), &playing);
    for (offset, value) in [(3, id(&game) + 1), (7, 0), (11, 0), (11, 77), (11, -2)] {
        let mut wrong = sentinel_payload.clone();
        wrong[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(game.handle(&wrong).unwrap().replies.is_empty());
        assert_eq!(game.state(), &playing);
    }
    let mut malformed = sentinel_payload.clone();
    malformed.pop();
    assert!(game.handle(&malformed).is_err());
    assert_eq!(game.state(), &playing);
    assert_eq!(game.handle(&sentinel_payload).unwrap().replies.len(), STEW.len() + 2);
    let supplied = game.state().clone();
    assert!(game.handle(&sentinel_payload).unwrap().replies.is_empty());
    assert_eq!(game.state(), &supplied);
    game.cancel();
    assert!(game.handle(&captured).unwrap().replies.is_empty());
    game.begin(45).unwrap();
    let next_offer = game.state().clone();
    assert!(game.handle(&captured).unwrap().replies.is_empty());
    assert_eq!(game.state(), &next_offer);
}
fn ready(g: &mut Cooking) {
    g.begin(45).unwrap();
    start(g);
    send(g, "FRServer_ReadyForGameData");
}

// Recreate the old serialized shape, not just a new run with its version changed.
fn legacy_run(f: &Fixture, g: &Cooking, version: u32) -> Cooking {
    let mut saved = serde_json::to_value(g.state()).unwrap();
    saved["version"] = json!(version);
    saved["active"]["round_stats"] = serde_json::to_value([[None::<u32>; 4]; 6]).unwrap();
    f.load(Some(serde_json::from_value(saved).unwrap()))
}

#[test]
fn actual_native_stat_suffix_is_numeric_only_and_preserves_order_and_economy() {
    let f = Fixture::new();
    let mut g = f.load(None);
    // Native162238 restored/canceled instance46000001 before this offer.
    g.begin(45).unwrap();
    g.cancel();
    g.begin(45).unwrap();
    let mut g = legacy_run(&f, &g, 2);
    start(&mut g);
    send(&mut g, "FRServer_ReadyForGameData");
    assert_eq!(id(&g), 46_000_002);
    let captured = [
        "27000e82e7bd02ffffffffffffffff1c00000046525365727665725f53746174557064617465093109300933332900",
        "27000e82e7bd02ffffffffffffffff1b00000046525365727665725f537461745570646174650931093109382900",
        "27000e82e7bd02ffffffffffffffff1b00000046525365727665725f537461745570646174650931093209302900",
        "27000e82e7bd02ffffffffffffffff1c00000046525365727665725f53746174557064617465093109330939392900",
    ];
    for hex in captured {
        let packet: Vec<u8> = hex
            .as_bytes()
            .chunks_exact(2)
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
            .collect();
        let out = g.handle(&packet).unwrap();
        assert!(out.transaction.is_none());
        assert!(!out.completed);
    }
    assert_eq!(
        g.state().active.as_ref().unwrap().round_stats[0],
        [Some(33.0), Some(8.0), Some(0.0), Some(99.0)]
    );
    let before = g.state().clone();
    for message in [
        "FRServer_StatUpdate\t1\t0\t33))",
        "FRServer_StatUpdate\t1\t0\t)",
        "FRServer_StatUpdate\t1\t0\t(33)",
        "FRServer_StatUpdate\t1\t0\t33)junk",
        "FRServer_StatUpdate\t1)\t0\t33)",
        "FRServer_StatUpdate\t1\t0)\t33)",
        "FRServer_StatUpdate\t1\t0\t34)",
        "FRServer_StatUpdate\t2\t0\t0.5)",
        "FRServer_StatUpdate\t2\t3\t3601)",
        "FRServer_StatUpdate\t2\t0\tNaN)",
        "FRServer_StatUpdate\t2\t0\tinf)",
        "FRServer_StatUpdate\t3\t0\t1)",
        "FRServer_StatUpdate\t-1\t4\t99)",
        "FRServer_StopLevel\t6\t1))",
        "FRServer_StopLevel\t6)\t1)",
        "FRServer_StopLevel\t7\t1)",
        "FRServer_StopLevel\t6\t2)",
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
    assert!(!send(&mut g, "FRServer_StatUpdate\t1\t0\t33)").changed);
    for message in ["FRServer_StopLevel\t6\t1)", "FRServer_StopLevel\t6\t0"] {
        let out = send(&mut g, message);
        assert!(!out.changed && out.transaction.is_none() && !out.completed);
    }
    let score = send(&mut g, "FRServer_ScoreSet\t800");
    assert!(score.changed && score.transaction.is_none() && !score.completed);
    assert_eq!(g.state().active.as_ref().unwrap().score, 800);
    assert_eq!(g.state().completed, 0);
    let before = g.state().clone();
    assert!(
        g.handle(&payload_packet(id(&g), "FRServer_GameWon\t800\t0").unwrap())
            .is_err()
    );
    assert_eq!(g.state(), &before);
}
fn rounds(g: &mut Cooking) {
    let stages: &[i32] = if g.state().version < 3 { &STAGES } else { &STEW };
    for stage in stages {
        for kind in 0..4 {
            send(g, &format!("FRServer_StatUpdate\t{stage}\t{kind}\t1"));
        }
    }
}
fn totals(g: &mut Cooking) {
    let count = if g.state().version < 3 { STAGES.len() } else { STEW.len() };
    for kind in 4..8 {
        send(g, &format!("FRServer_StatUpdate\t-1\t{kind}\t{count}"));
    }
}
fn vector(name: &str) -> Vec<u8> {
    let v: Value =
        serde_json::from_str(include_str!("fixtures/cooking-community-vectors.json")).unwrap();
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
fn native_protocol_matches_compiled_community_vectors() {
    let f = Fixture::new();
    let mut g = f.load(None);
    // The community vector sends the job id; the client filters on the job's type (`00c8ff30`).
    let mut info = vector("info");
    info[31..35].copy_from_slice(&10_i32.to_le_bytes());
    assert_eq!(g.begin(45).unwrap().replies[0], info);
    let mut g = legacy_run(&f, &g, 2);
    let launched = start(&mut g);
    assert_eq!(launched.replies[0], vector("start"));
    assert_eq!(launched.replies[1], vector("launch"));
    assert_eq!(start(&mut g).replies.len(), 1);
    assert_eq!(
        payload_packet(id(&g), "FRServer_ReadyForGameData").unwrap(),
        vector("payload")
    );
    let data = send(&mut g, "FRServer_ReadyForGameData");
    assert_eq!(data.replies.len(), 8);
    for (i, b) in data.replies[1..7].iter().enumerate() {
        let s = std::str::from_utf8(&b[19..b.len() - 1]).unwrap();
        let row: Vec<_> = s
            .split('\t')
            .nth(1)
            .unwrap()
            .trim_end_matches('^')
            .split('^')
            .collect();
        assert_eq!(row.len(), 19);
        assert_eq!(row[2], (i + 1).to_string());
        assert_eq!(row[7], STAGES[i].to_string());
    }
    assert!(send(&mut g, "FRServer_ReadyForGameData").replies.is_empty());
    rounds(&mut g);
    totals(&mut g);
    let won = send(&mut g, "FRServer_GameWon\t900\t0");
    assert_eq!(
        &won.replies[1..],
        &[
            crafting_results::vector("cooking_won"),
            crafting_results::vector("cooking_scores"),
            crafting_results::vector("cooking_remove")
        ]
    );
    assert!(g.cancel().replies.is_empty());
}

#[test]
fn six_ordered_rounds_create_fixed_recipe_intent_once_and_restore() {
    let f = Fixture::new();
    let mut g = f.load(None);
    assert!(g.begin(43).is_err());
    g.begin(45).unwrap();
    let mut g = legacy_run(&f, &g, 2);
    start(&mut g);
    send(&mut g, "FRServer_ReadyForGameData");
    assert!(g.begin(45).is_err());
    assert_eq!(
        g.requirements(),
        &[(2862, 4), (2875, 4), (2884, 4), (2900, 4)]
    );
    rounds(&mut g);
    totals(&mut g);
    let won = send(&mut g, "FRServer_GameWon\t900\t0");
    assert!(won.completed);
    let t = won.transaction.unwrap();
    assert_eq!(t.consumes, g.requirements());
    assert_eq!(t.grants, vec![(35, 1)]);
    let saved: CookingState =
        serde_json::from_slice(&serde_json::to_vec(g.state()).unwrap()).unwrap();
    let mut restored = f.load(Some(saved));
    assert_eq!(restored.state().completed, 1);
    assert!(
        send(&mut restored, "FRServer_GameWon\t900\t0")
            .transaction
            .is_none()
    );
    let old = id(&restored);
    restored.cancel();
    restored.begin(45).unwrap();
    assert_ne!(id(&restored), old);
    start(&mut restored);
    assert_eq!(send(&mut restored, "FRServer_ReadyForGameData").replies.len(), STEW.len() + 2);
    rounds(&mut restored);
    totals(&mut restored);
    assert!(send(&mut restored, "FRServer_GameWon\t900\t0").completed);
    assert_eq!(restored.state().completed, 2);
}

#[test]
fn malformed_unordered_early_or_forged_reports_do_not_commit() {
    let f = Fixture::new();
    let mut g = f.load(None);
    ready(&mut g);
    for text in [
        "FRServer_StatUpdate\t1\t0\t1",
        "FRServer_StatUpdate\t2\t0\tNaN",
        "FRServer_StatUpdate\t2\t1\t1.2",
        "FRServer_StatUpdate\t2\t3\t3601",
        "FRServer_StatUpdate\t-1\t4\t1",
        "FRServer_GameWon\t900\t0",
        "FRServer_GameWon\t900\t999",
    ] {
        let before = g.state().clone();
        assert!(
            g.handle(&payload_packet(id(&g), text).unwrap()).is_err(),
            "{text}"
        );
        assert_eq!(&before, g.state());
    }
    let mut stale = payload_packet(id(&g) - 1, "FRServer_ReadyForGameData").unwrap();
    assert!(!g.handle(&stale).unwrap().changed);
    stale.pop();
    assert!(g.handle(&stale).is_err());
    rounds(&mut g);
    let before = g.state().clone();
    assert!(
        g.handle(&payload_packet(id(&g), "FRServer_StatUpdate\t1\t0\t2").unwrap())
            .is_err()
    );
    assert_eq!(&before, g.state());
    assert!(!send(&mut g, "FRServer_StatUpdate\t1\t0\t1").changed);
    totals(&mut g); // Mutating even a completed statistic cannot alter the totals.
    assert!(
        g.handle(&payload_packet(id(&g), "FRServer_StatUpdate\t-1\t5\t999").unwrap())
            .is_err()
    );
}

#[test]
fn final_totals_and_all_six_rounds_are_required_for_reward() {
    let f = Fixture::new();
    let mut g = f.load(None);
    g.begin(45).unwrap();
    let mut g = legacy_run(&f, &g, 2);
    start(&mut g);
    send(&mut g, "FRServer_ReadyForGameData");
    rounds(&mut g);
    assert!(
        g.handle(&payload_packet(id(&g), "FRServer_GameWon\t900\t0").unwrap())
            .is_err()
    );
    for kind in 4..8 {
        send(&mut g, &format!("FRServer_StatUpdate\t-1\t{kind}\t7"));
    }
    let before = g.state().clone();
    assert!(
        g.handle(&payload_packet(id(&g), "FRServer_GameWon\t900\t0").unwrap())
            .is_err()
    );
    assert_eq!(&before, g.state());
    assert_eq!(g.state().completed, 0);
}

/// A failed round and the time between rounds put the stopwatch well past the rounds' own
/// seconds, and that is still a win (native run 20261009T013155Z).
#[test]
fn a_slow_real_win_is_still_a_win() {
    let f = Fixture::new();
    f.write();
    let mut g = f.load(None);
    ready(&mut g);
    rounds(&mut g);
    send(&mut g, "FRServer_StatUpdate	-1	4	36");
    for kind in 5..8 {
        send(&mut g, &format!("FRServer_StatUpdate	-1	{kind}	7"));
    }
    assert!(send(&mut g, "FRServer_GameWon	900	0").changed);
}

#[test]
fn stew_needs_the_final_stir_and_a_retry_starts_from_chopping() {
    let f = Fixture::new();
    let mut g = f.load(None);
    g.begin(45).unwrap();
    let old = id(&g);
    let lost = payload_packet(old, "FRServer_GameLost\tundefined").unwrap();
    assert!(g.handle(&lost).unwrap().replies.is_empty());
    start(&mut g);
    assert!(g.handle(&lost).unwrap().replies.is_empty());
    send(&mut g, "FRServer_ReadyForGameData");
    for stage in &STEW[..6] {
        for kind in 0..4 {
            send(&mut g, &format!("FRServer_StatUpdate\t{stage}\t{kind}\t1)"));
        }
    }
    let before = g.state().clone();
    let mut truncated = before.clone();
    truncated.active.as_mut().unwrap().round_stats = Box::new([[Some(1.0); 4]; 6]);
    assert!(Cooking::load(&f.path, Some(truncated)).is_err());
    for message in ["FRServer_StatUpdate\t-1\t5\t6)", "FRServer_GameWon\t900\t0"] {
        assert!(g.handle(&payload_packet(old, message).unwrap()).is_err());
        assert_eq!(g.state(), &before);
    }
    let quit = g.cancel();
    assert!(quit.transaction.is_none() && quit.payout.is_none());
    ready(&mut g);
    assert_ne!(id(&g), old);
    assert!(!g.handle(&lost).unwrap().changed);
    assert!(g.handle(&payload_packet(id(&g), "FRServer_StatUpdate\t7\t0\t1)").unwrap()).is_err());
    rounds(&mut g);
    totals(&mut g);
    assert!(send(&mut g, "FRServer_GameWon\t900\t0").completed);
    assert_eq!(g.state().completed, 1);
}

#[test]
fn loss_close_and_stale_attempt_never_grant() {
    let f = Fixture::new();
    let mut g = f.load(None);
    ready(&mut g);
    let old = id(&g);
    let lost = send(&mut g, "FRServer_GameLost\tundefined");
    assert!(start(&mut g).replies.is_empty());
    assert!(send(&mut g, "FRServer_GameLost\tundefined").replies.is_empty());
    assert!(lost.transaction.is_none());
    assert_eq!(g.state().active.as_ref().unwrap().phase, CookingPhase::Lost);
    assert!(
        g.handle(&payload_packet(old, "FRServer_GameWon\t900\t0").unwrap())
            .is_err()
    );
    assert!(send(&mut g, "FRServer_GameClose").changed);
    assert!(!g.active());
    assert_eq!(g.state().completed, 0);
    ready(&mut g);
    assert!(
        !g.handle(&payload_packet(old, "FRServer_GameWon\t900\t0").unwrap())
            .unwrap()
            .changed
    );
}

#[test]
fn native_results_wait_for_actual_close_ack_and_replays_preserve_recipe() {
    let f = Fixture::new();
    let mut g = f.load(None);
    ready(&mut g);
    let active = id(&g);
    let ack = crafting_results::ack(active);
    let before = g.state().clone();
    assert!(!g.handle(&ack).unwrap().changed);
    assert_eq!(g.state(), &before);
    rounds(&mut g);
    totals(&mut g);
    let won = send(&mut g, "FRServer_GameWon\t5199\t0");
    assert_eq!(
        won.replies.iter().map(|p| p[2]).collect::<Vec<_>>(),
        [14, 18, 47, 19]
    );
    let terminal = g.state().clone();
    assert!(start(&mut g).replies.is_empty());
    for (offset, value) in [(3, active), (3, active - 1), (7, 0), (11, 46), (11, 77)] {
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
        "FRServer_GameWon\t5199\t0",
        "FRServer_GameLost\tundefined",
    ] {
        let out = send(&mut g, text);
        assert!(out.replies.is_empty() && out.transaction.is_none());
        assert_eq!(g.state(), &terminal);
    }
    let mut restored = f.load(Some(terminal));
    assert!(!restored.handle(&ack).unwrap().changed);
    assert!(
        send(&mut restored, "FRServer_GameWon\t5199\t0")
            .transaction
            .is_none()
    );
    let close = send(&mut g, "FRServer_GameClose");
    assert!(close.changed && close.replies.is_empty() && close.transaction.is_none());
    assert!(!g.active());
    assert_eq!(g.state().completed, 1);
    assert!(!g.handle(&ack).unwrap().changed);
}

#[test]
fn content_and_saved_state_reject_unlabelled_or_inconsistent_recipe() {
    let mut f = Fixture::new();
    f.content["reconstructed_phase_values"] = json!(false);
    f.write();
    assert!(Cooking::load(&f.path, None).is_err());
    f.content["reconstructed_phase_values"] = json!(true);
    f.content["recipe"]["key"] = json!("chef.unknown");
    f.write();
    assert!(Cooking::load(&f.path, None).is_err());
    f.content["recipe"]["key"] = json!("chef.strong_arm_stew.sample");
    f.write();
    let mut g = f.load(None);
    ready(&mut g);
    rounds(&mut g);
    totals(&mut g);
    send(&mut g, "FRServer_GameWon\t900\t0");
    let mut state = g.state().clone();
    state.active.as_mut().unwrap().game_stats[1] = Some(900.0);
    assert!(Cooking::load(&f.path, Some(state)).is_err());
    let mut state = g.state().clone();
    state.active.as_mut().unwrap().round_stats[3][3] = None;
    assert!(Cooking::load(&f.path, Some(state)).is_err());
}

#[test]
#[ignore = "requires private original movie and prepared cooking content"]
fn private_original_movie_phase_configuration_loads() {
    let path = std::env::var_os("OSFR_COOKING_REFERENCE").expect("set OSFR_COOKING_REFERENCE");
    let mut g = Cooking::load(std::path::Path::new(&path), None).unwrap();
    ready(&mut g);
    rounds(&mut g);
    totals(&mut g);
    assert_eq!(
        send(&mut g, "FRServer_GameWon\t900\t0")
            .transaction
            .unwrap()
            .grants,
        vec![(35, 1)]
    );
}

#[test]
fn every_cooking_catalog_recipe_uses_exact_transaction_once() {
    let catalog: Value =
        serde_json::from_str(include_str!("../data/content/recipes.json")).unwrap();
    let recipes = catalog["records"].as_array().unwrap();
    let fixture = Fixture::new();
    fs::write(
        fixture.path.join("minigame_rewards.json"),
        include_str!("../data/content/minigame_rewards.json"),
    ).unwrap();
    let mut game = fixture.load(None);
    for row in recipes.iter().filter(|row| row["job"] == "chef") {
        let key = row["key"].as_str().unwrap();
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
        let offered = game.begin_recipe(45, key, 20, true, &available).unwrap();
        let instance = id(&game);
        let expected_game = row["minigame_id"].as_i64().unwrap_or(46) as i32;
        assert_eq!(
            i32::from_le_bytes(offered.replies[0][11..15].try_into().unwrap()),
            expected_game,
            "{key}"
        );
        let mut start_request = vec![39, 0, 5];
        for value in [instance, -1, expected_game] {
            start_request.extend(value.to_le_bytes());
        }
        game.handle(&start_request).unwrap();
        let data = send(&mut game, "FRServer_ReadyForGameData");
        let (stages, ingredients): (&[i32], &[i32]) = match key {
            "chef.strong_arm_stew.sample" => (&STEW, &[24, 40, 10, 10, 50, 46, 46]),
            "chef.spiralmint_steak" => (&[2, 3, 1, 8, 17, 11], &[26, 39, 10, 10, 42, 42]),
            "chef.savory_spiralmint_soup" => (&[2, 3, 3, 6, 17, 7], &[26, 39, 40, 49, 46, 46]),
            "chef.mystery_pot_roast" => (&[1, 8, 3, 3, 17, 11], &[8, 8, 41, 40, 42, 42]),
            "chef.glerga_s_gourmet_goulash" => (&[3, 2, 2, 6, 17, 7], &[41, 24, 26, 49, 46, 46]),
            "chef.gummyfruit_topped_sundae" => (&[3, 3, 13, 17], &[40, 34, 21, 44]),
            "chef.briarmelon_surprise" => (&[3, 10, 13, 17], &[37, 13, 22, 44]),
            "chef.burnetta_s_curious_creation" => (&[3, 10, 1, 8, 17, 11], &[36, 12, 8, 8, 42, 42]),
            "chef.candied_briarmelon" => (&[3, 3, 2, 17, 11], &[37, 40, 24, 42, 42]),
            "chef.crispy_choychoy_delight" => (&[10, 9, 2, 17, 11], &[14, 31, 24, 42, 42]),
            "chef.de_flor_family_fried_dumplings" => (&[2, 3, 3, 4, 17], &[24, 35, 41, 23, 45]),
            "chef.fried_starnut_stick" => (&[3, 3, 2, 17, 11], &[34, 38, 26, 42, 42]),
            "chef.gummyfruit_gumbo" => (&[10, 9, 3, 6, 17, 7], &[12, 33, 40, 49, 46, 46]),
            "chef.honey_roasted_moonbean" => (&[10, 3, 3, 17, 11], &[13, 37, 40, 42, 42]),
            "chef.merri_s_marinated_mystery_meat" => (&[1, 8, 3, 2, 17, 11], &[8, 8, 35, 26, 42, 42]),
            "chef.moonbean_mousse" => (&[10, 3, 13, 17], &[13, 41, 22, 44]),
            "chef.moonbean_sundae_sweettreat" => (&[10, 3, 13, 17], &[13, 41, 21, 44]),
            "chef.oddly_colored_omelette" => (&[2, 1, 4, 17, 11], &[25, 11, 23, 45, 42]),
            "chef.rainleaf_wrapped_dumplings" => (&[2, 2, 1, 4, 17, 11], &[24, 26, 11, 23, 45, 42]),
            "chef.royal_stew_du_jour" => (&[1, 8, 1, 8, 3, 6, 17, 7], &[10, 10, 9, 9, 40, 49, 46, 46]),
            "chef.seared_stainberry" => (&[3, 2, 2, 17, 11], &[41, 24, 25, 42, 42]),
            "chef.sizzling_snowberry_saute" => (&[3, 2, 1, 8, 17, 11], &[38, 24, 9, 9, 42, 42]),
            "chef.slugmud_surprise" => (&[9, 10, 6, 17, 7], &[31, 14, 49, 46, 46]),
            "chef.spicy_vegetable_stirfry" => (&[3, 2, 2, 17, 11], &[35, 25, 24, 42, 42]),
            "chef.stainberry_chocolate_gumdrop" => (&[3, 3, 9, 13, 17], &[40, 41, 32, 22, 44]),
            "chef.starnut_sundae" => (&[3, 3, 13, 17], &[34, 41, 22, 44]),
            _ => (&STAGES, &[10, 24, 40, 49, 46, 46]),
        };
        assert_eq!(data.replies.len(), stages.len() + 2, "{key}");
        for (i, stage) in stages.iter().enumerate() {
            let row = osfr_tools::minigame::movie_text(&data.replies[i + 1]).unwrap();
            let columns: Vec<_> = row.split('^').collect();
            assert_eq!(columns[1], expected_game.to_string());
            assert_eq!(columns[2], (i + 1).to_string());
            assert_eq!(columns[7], stage.to_string(), "{key}");
            assert_eq!(columns[8], ingredients[i].to_string(), "{key}");
            match (expected_game, *stage, ingredients[i]) {
                (46 | 173, 1, 10) if stages != STAGES => {
                    assert_eq!((columns[9], columns[14]), ("8", "250"));
                }
                (178 | 180, 1, 8) => assert_eq!((columns[9], columns[14]), ("12", "250")),
                (194, 4, 23) => assert_eq!(columns[10], "5"), // IT3hnZ3ZtOE 38 s
                (_, 8, 10) => assert_eq!((columns[9], columns[11]), ("4", "500")),
                (_, 8, 8) => assert_eq!((columns[9], columns[11]), ("6", "500")),
                (180 | 182, 3, 41) | (183, 3, 40) => assert_eq!(columns[10], "5"),
                (46 | 173 | 180 | 183, 3, _) if stages != STAGES => assert_eq!(columns[10], "6"),
                (46, 7, _) if stages == STEW => assert_eq!(columns[9], "6"),
                (174, 7, _) => assert_eq!(columns[9], "8"),
                (182, 7, _) => assert_eq!(columns[9], "10"),
                _ => {}
            }
            if i > 0 && stages[i - 1] == *stage {
                game = fixture.load(Some(game.state().clone()));
                assert!(!send(&mut game, &format!("FRServer_StatUpdate\t{stage}\t3\t{i}")).changed);
                let mut skip = payload_packet(instance, &format!("FRServer_StatUpdate\t{}\t0\t1", stages[i + 1])).unwrap();
                skip[11..15].copy_from_slice(&(-1i32).to_le_bytes());
                assert!(game.handle(&skip).is_err(), "{key}");
            }
            for kind in 0..4 {
                send(&mut game, &format!("FRServer_StatUpdate\t{stage}\t{kind}\t{}", i + 1));
            }
        }
        let total = stages.len() * (stages.len() + 1) / 2;
        for kind in 4..8 {
            send(&mut game, &format!("FRServer_StatUpdate\t-1\t{kind}\t{total}"));
        }
        game = fixture.load(Some(game.state().clone()));
        let won = send(&mut game, "FRServer_GameWon\t900\t0");
        assert!(won.payout.is_some(), "{key}");
        let transaction = won.transaction.unwrap();
        assert_eq!(transaction.consumes, available, "{key}");
        assert_eq!(
            transaction.grants,
            vec![(
                row["output"]["definition_id"].as_i64().unwrap() as i32,
                row["output"]["count"].as_u64().unwrap() as u32,
            )],
            "{key}"
        );
        assert_eq!(
            transaction.experience_points,
            row["experience_points"].as_u64().unwrap() as u32,
            "{key}"
        );
        assert!(
            send(&mut game, "FRServer_GameWon\t900\t0")
                .transaction
                .is_none(),
            "{key}"
        );
        send(&mut game, "FRServer_GameClose");
        game.begin_recipe(45, key, 20, true, &available).unwrap();
        let replay = id(&game);
        start_request[2] = 6;
        start_request[11..15].copy_from_slice(&(-1_i32).to_le_bytes());
        assert!(!game.handle(&start_request).unwrap().changed, "late quit: {key}");
        start_request[3..7].copy_from_slice(&replay.to_le_bytes());
        let quit = game.handle(&start_request).unwrap();
        assert!(!game.active() && quit.transaction.is_none() && quit.payout.is_none(), "{key}");
        assert_eq!(game.state().completed, previous + 1, "{key}");
    }
    assert!(game.state().completed > 0);
}

#[test]
fn previously_offered_dumplings_finish_the_old_movie_before_replaying_with_eggs() {
    let mut f = Fixture::new();
    f.content["recipe"]["key"] = json!("chef.de_flor_family_fried_dumplings");
    f.write();
    let mut g = f.load(None);
    g.begin(45).unwrap();
    let mut old = legacy_run(&f, &g, 3);
    let start_movie = |g: &mut Cooking| {
        let mut go = vec![39, 0, 5];
        for n in [id(g), -1, -1] {
            go.extend(n.to_le_bytes());
        }
        g.handle(&go).unwrap();
        send(g, "FRServer_ReadyForGameData")
    };
    start_movie(&mut old);
    for stage in STAGES {
        for kind in 0..4 {
            send(&mut old, &format!("FRServer_StatUpdate\t{stage}\t{kind}\t1)"));
        }
    }
    for kind in 4..8 {
        send(&mut old, &format!("FRServer_StatUpdate\t-1\t{kind}\t6)"));
    }
    assert!(send(&mut old, "FRServer_GameWon\t900\t0").completed);
    send(&mut old, "FRServer_GameClose");
    old.begin(45).unwrap();
    let movie = start_movie(&mut old);
    let eggs = osfr_tools::minigame::movie_text(&movie.replies[4]).unwrap();
    assert_eq!(eggs.split('^').nth(7), Some("4"));
    assert!(send(&mut old, "FRServer_GameClose").transaction.is_none());
    assert!(!old.active());
    assert_eq!(old.state().completed, 1);
}

#[test]
fn soup_rejects_unoffered_and_out_of_order_rounds_but_preserves_old_runs() {
    let mut f = Fixture::new();
    f.content["recipe"]["key"] = json!("chef.savory_spiralmint_soup");
    f.write();
    let mut g = f.load(None);
    g.begin(45).unwrap();
    let mut go = vec![39, 0, 5];
    for n in [id(&g), -1, -1] {
        go.extend(n.to_le_bytes());
    }
    g.handle(&go).unwrap();
    let mut old = legacy_run(&f, &g, 1);
    assert_eq!(send(&mut old, "FRServer_ReadyForGameData").replies.len(), 8);
    rounds(&mut old);
    totals(&mut old);
    assert!(send(&mut old, "FRServer_GameWon\t900\t0").completed);

    let mut g = legacy_run(&f, &g, 2);
    assert_eq!(send(&mut g, "FRServer_ReadyForGameData").replies.len(), 7);
    let before = g.state().clone();
    for message in [
        "FRServer_StatUpdate\t1\t0\t1)",
        "FRServer_StatUpdate\t3\t0\t1)",
        "FRServer_StopLevel\t6\t1)",
        "FRServer_GameWon\t900\t0",
    ] {
        let mut packet = payload_packet(id(&g), message).unwrap();
        packet[11..15].copy_from_slice(&(-1i32).to_le_bytes());
        assert!(g.handle(&packet).is_err(), "{message}");
        assert_eq!(g.state(), &before);
    }
    let mut corrupt = before;
    corrupt.active.as_mut().unwrap().round_stats[5][0] = Some(1.0);
    assert!(Cooking::load(&f.path, Some(corrupt)).is_err());
    assert!(send(&mut g, "FRServer_StatUpdate\t2\t0\t1)").changed);
    assert!(send(&mut g, "FRServer_GameLost\tundefined").transaction.is_none());
    assert_eq!(g.state().completed, 0);
}

#[test]
fn cooking_recipe_rejections_leave_state_unchanged() {
    let fixture = Fixture::new();
    let mut game = fixture.load(None);
    let state = game.state().clone();
    let key = "chef.strong_arm_stew.sample";
    let available = game.requirements().to_vec();
    let mut missing = available.clone();
    missing[0].1 -= 1;
    assert!(game.begin_recipe(45, key, 1, true, &missing).is_err());
    assert_eq!(game.state(), &state);
    assert!(game.begin_recipe(45, key, 0, true, &available).is_err());
    assert_eq!(game.state(), &state);
    assert!(game.begin_recipe(45, key, 1, false, &available).is_err());
    assert_eq!(game.state(), &state);
    assert!(
        game.begin_recipe(45, "chef.unknown", 20, true, &available)
            .is_err()
    );
    assert_eq!(game.state(), &state);
}

/// The card reads the recipe's own Games window row: name, text and dots at 15, 23 and 27. The
/// sample game has no row and keeps its content's words.
#[test]
fn a_recipe_offer_shows_its_own_row() {
    let field = |packet: &[u8], at: usize| {
        i32::from_le_bytes(packet[at..at + 4].try_into().unwrap())
    };
    let catalog: Value =
        serde_json::from_str(include_str!("../data/content/recipes.json")).unwrap();
    let recipes = catalog["records"].as_array().unwrap();
    for (minigame, name, dots) in [(173, 386_024, 1), (190, 386_054, 3)] {
        let row = (recipes.iter())
            .find(|row| row["minigame_id"] == minigame)
            .unwrap();
        let key = row["key"].as_str().unwrap();
        let available: Vec<_> = (row["ingredients"].as_array().unwrap().iter())
            .map(|item| {
                (
                    item["definition_id"].as_i64().unwrap() as i32,
                    item["count"].as_u64().unwrap() as u32,
                )
            })
            .collect();
        let mut fixture = Fixture::new();
        fixture.content["recipe"] = json!({"key": key});
        fixture.write();
        let mut game = fixture.load(None);
        let offered = game.begin_recipe(45, key, 20, true, &available).unwrap();
        let card = &offered.replies[0];
        assert_eq!(
            (field(card, 15), field(card, 23), field(card, 27)),
            (name, 20_520, dots)
        );
    }
    let offered = Fixture::new().load(None).begin(45).unwrap();
    let card = &offered.replies[0];
    assert_eq!((field(card, 15), field(card, 23), field(card, 27)), (501, 502, 1));
}
