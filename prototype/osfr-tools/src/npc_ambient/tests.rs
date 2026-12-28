use super::*;
use serde_json::json;

const GUID: u64 = 100_000_001_631;
const MODEL: u32 = 1;

fn row(
    model_ids: serde_json::Value,
    ids: serde_json::Value,
    min: u64,
    max: u64,
) -> serde_json::Value {
    json!({
        "model_ids": model_ids,
        "model_file_name": "test.adr",
        "animation_ids": ids,
        "min_interval_ms": min,
        "max_interval_ms": max,
        "source": "test (R)",
    })
}

fn with_extra(mut row: serde_json::Value, extra: serde_json::Value) -> serde_json::Value {
    let object = row.as_object_mut().unwrap();
    for (key, value) in extra.as_object().unwrap() {
        object.insert(key.clone(), value.clone());
    }
    row
}

fn content(rows: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "schema_version": 1,
        "source": "test content",
        "max_packets_per_viewer_per_tick": 4,
        "rows": rows,
    }))
    .unwrap()
}

fn table(rows: serde_json::Value) -> NpcAmbient {
    NpcAmbient::from_json(&content(rows)).unwrap()
}

fn one_row(ids: serde_json::Value, min: u64, max: u64) -> NpcAmbient {
    table(json!([row(json!([1]), ids, min, max)]))
}

fn guids(updates: &[AmbientUpdate]) -> Vec<u64> {
    updates
        .iter()
        .map(|update| match update {
            AmbientUpdate::Animation { guid, .. }
            | AmbientUpdate::Idle { guid, .. }
            | AmbientUpdate::Conversation { guid, .. }
            | AmbientUpdate::LookAt { guid, .. }
            | AmbientUpdate::Bubble { guid, .. }
            | AmbientUpdate::Exchange { guid, .. }
            | AmbientUpdate::Effect { guid, .. }
            | AmbientUpdate::Say { guid, .. } => *guid,
        })
        .collect()
}

#[test]
fn the_same_guid_and_window_are_deterministic() {
    let ambient = one_row(json!([3302, 3306]), 500, 5000);
    for from in [0, 1, 999, 4_000] {
        let first = ambient.due(GUID, 1, from, from + 6_000);
        let second = ambient.due(GUID, 1, from, from + 6_000);
        assert_eq!(first, second);
        assert!(first.is_some(), "a six-period window holds a firing");
    }
}

#[test]
fn ten_periods_fire_ten_times_and_never_twice_in_the_next_window() {
    let ambient = one_row(json!([3302]), 1_000, 1_000);
    let mut firings = 0;
    for t in 0..10_000 {
        if let Some(id) = ambient.due(GUID, 1, t, t + 1) {
            assert_eq!(id, 3302);
            firings += 1;
            assert!(
                ambient.due(GUID, 1, t + 1, t + 2).is_none(),
                "a firing must not repeat in the next window"
            );
        }
    }
    assert_eq!(firings, 10, "one firing per period");
}

#[test]
fn the_per_viewer_cap_keeps_the_lowest_guids() {
    let capped = NpcAmbient::from_json(
        &serde_json::to_vec(&json!({
            "schema_version": 1,
            "source": "test content",
            "max_packets_per_viewer_per_tick": 2,
            "rows": [row(json!([1]), json!([3302]), 1_000, 1_000)],
        }))
        .unwrap(),
    )
    .unwrap();
    let known: BTreeSet<u64> = [3, 1, 2].into_iter().collect();
    let due = capped.due_for_known(&known, |_| Some(1), 0, 3_000, |_, _, _, _| None);
    assert_eq!(guids(&due), [1, 2]);
}

#[test]
fn unknown_models_are_not_scheduled() {
    let ambient = one_row(json!([3302]), 1_000, 2_000);
    assert_eq!(ambient.due(GUID, 99, 0, 10_000), None);
    let known: BTreeSet<u64> = [GUID].into_iter().collect();
    assert!(
        ambient
            .due_for_known(&known, |_| None, 0, 10_000, |_, _, _, _| None)
            .is_empty()
    );
}

/// A pair within 6 m XZ alternates speakers; a third talker 15 m past the
/// second stays a singleton, and a stalled window never replays a backlog.
#[test]
fn conversation_groups_take_turns_within_six_metres() {
    let mut ambient = table(json!([with_extra(
        row(json!([MODEL]), json!([1_000]), 1_000, 1_000),
        json!({
            "conversation_animation_ids": [3302, 3306],
            "conversation_min_gap_ms": 100,
            "conversation_max_gap_ms": 100,
        }),
    )]));
    ambient.place_actors(&[
        (10, MODEL, [0.0, 0.0, 0.0]),
        (20, MODEL, [5.0, 0.0, 0.0]),
        (30, MODEL, [20.0, 0.0, 0.0]),
    ]);
    let known: BTreeSet<u64> = [10, 20, 30].into_iter().collect();
    let mut speakers = Vec::new();
    for t in 1..=10_000 {
        for update in ambient.due_for_known(&known, |_| Some(MODEL), t - 1, t, |_, _, _, _| None) {
            if let AmbientUpdate::Conversation { guid, .. } = update {
                speakers.push(guid);
            }
        }
    }
    assert!(speakers.len() >= 6);
    assert!(
        speakers.windows(2).all(|pair| pair[0] != pair[1]),
        "a group of two must take turns: {speakers:?}"
    );
    assert!(
        !speakers.contains(&30),
        "a chained radius keeps the third talker a singleton"
    );
    // Only the latest firing in a long stall is reported.
    let updates = ambient.due_for_known(&known, |_| Some(MODEL), 0, 10_000, |_, _, _, _| None);
    assert_eq!(
        updates
            .iter()
            .filter(|update| matches!(update, AmbientUpdate::Conversation { .. }))
            .count(),
        1
    );
}

/// An idle row cycles its ids at the fixed interval and queues 35/26 plus
/// the base 35/8 (flags bit 0).
#[test]
fn idle_rows_cycle_and_send_the_base_flag() {
    let mut ambient = table(json!([with_extra(
        row(json!([MODEL]), json!([]), 0, 0),
        json!({
            "idle_animation_ids": [2100, 2101],
            "idle_interval_ms": 1000,
        }),
    )]));
    ambient.place_actors(&[(GUID, MODEL, [0.0, 0.0, 0.0])]);
    let known: BTreeSet<u64> = [GUID].into_iter().collect();
    let mut ids = Vec::new();
    for t in 1..=4_000 {
        for update in ambient.due_for_known(&known, |_| Some(MODEL), t - 1, t, |_, _, _, _| None) {
            if let AmbientUpdate::Idle { animation_id, .. } = update {
                ids.push(animation_id);
            }
        }
    }
    assert_eq!(ids, [2100, 2101, 2100, 2101]);
    let packets = AmbientUpdate::Idle {
        guid: GUID,
        animation_id: 2100,
    }
    .packets(0);
    assert_eq!(packets.len(), 2);
    let mut idle = vec![35, 0, 26, 0];
    idle.extend(GUID.to_le_bytes());
    idle.extend(2100_i32.to_le_bytes());
    assert_eq!(packets[0], idle);
    let mut base = vec![35, 0, 8, 0];
    base.extend(GUID.to_le_bytes());
    base.extend(2100_i32.to_le_bytes());
    base.extend([0; 4]);
    base.push(1);
    assert_eq!(packets[1], base);
}

#[test]
fn invalid_rows_are_a_load_error() {
    let cases = [
        row(json!([1]), json!([3302]), 2_000, 1_000),
        row(json!([1]), json!([]), 1_000, 1_000),
        row(json!([1]), json!([0]), 1_000, 1_000),
        row(json!([1]), json!([3302, 3302]), 1_000, 1_000),
        row(json!([1]), json!([3302]), 499, 1_000),
        row(json!([1]), json!([3302]), 1_000, 600_001),
        {
            let mut too_many = Vec::new();
            for id in 1..=17 {
                too_many.push(id);
            }
            json!({
                "model_ids": [1],
                "model_file_name": "test.adr",
                "animation_ids": too_many,
                "min_interval_ms": 1_000,
                "max_interval_ms": 1_000,
                "source": "test (R)",
            })
        },
        json!({
            "model_ids": [],
            "model_file_name": "test.adr",
            "animation_ids": [3302],
            "min_interval_ms": 1_000,
            "max_interval_ms": 1_000,
            "source": "test (R)",
        }),
        with_extra(
            row(json!([1]), json!([3302]), 1_000, 1_000),
            json!({
                "conversation_animation_ids": [3302],
                "conversation_min_gap_ms": 100,
                "conversation_max_gap_ms": 60_001,
            }),
        ),
        with_extra(
            row(json!([1]), json!([3302]), 1_000, 1_000),
            json!({
                "conversation_animation_ids": [3302],
                "conversation_min_gap_ms": 200,
                "conversation_max_gap_ms": 100,
            }),
        ),
        with_extra(
            row(json!([1]), json!([3302]), 1_000, 1_000),
            json!({
                "conversation_animation_ids": [3302, 3302],
                "conversation_min_gap_ms": 100,
                "conversation_max_gap_ms": 100,
            }),
        ),
        with_extra(
            row(json!([1]), json!([3302]), 1_000, 1_000),
            json!({
                "idle_animation_ids": [2100],
                "idle_interval_ms": 499,
            }),
        ),
        with_extra(
            row(json!([1]), json!([3302]), 1_000, 1_000),
            json!({
                "look_at_radius": 0.5,
                "look_at_interval_ms": 1_000,
            }),
        ),
        with_extra(
            row(json!([1]), json!([3302]), 1_000, 1_000),
            json!({
                "look_at_radius": 30.5,
                "look_at_interval_ms": 1_000,
            }),
        ),
        with_extra(
            row(json!([1]), json!([3302]), 1_000, 1_000),
            json!({
                "look_at_radius": 10.0,
                "look_at_interval_ms": 499,
            }),
        ),
        row(json!([1]), json!([]), 0, 0),
    ];
    for case in cases {
        let bytes = content(json!([case]));
        assert!(NpcAmbient::from_json(&bytes).is_err(), "{case}");
    }
    // Two rows binding the same client model are ambiguous.
    let duplicate = content(json!([
        row(json!([1]), json!([3302]), 1_000, 1_000),
        row(json!([1]), json!([3306]), 1_000, 1_000),
    ]));
    assert!(NpcAmbient::from_json(&duplicate).is_err());
    // The per-viewer cap is bounded too.
    for cap in [0, 17] {
        let bytes = serde_json::to_vec(&json!({
            "schema_version": 1,
            "source": "test content",
            "max_packets_per_viewer_per_tick": cap,
            "rows": [row(json!([1]), json!([3302]), 1_000, 1_000)],
        }))
        .unwrap();
        assert!(NpcAmbient::from_json(&bytes).is_err());
    }
    for radius in [0.5_f64, 30.5] {
        let bytes = serde_json::to_vec(&json!({
            "schema_version": 1,
            "source": "test content",
            "max_packets_per_viewer_per_tick": 4,
            "conversation_radius_m": radius,
            "rows": [row(json!([1]), json!([3302]), 1_000, 1_000)],
        }))
        .unwrap();
        assert!(NpcAmbient::from_json(&bytes).is_err());
    }
}

/// The client reads 35/8 as a 4-byte header (`0x008d6830`: u16 opcode, u16
/// subtype), u64 GUID, i32 animation, i32 zero, u8 flags (`0x008e5dd0`);
/// 35/26 is the header, u64 GUID, i32 id (`0x008d77a0`); 35/17 is the header
/// and two u64 GUIDs (`0x008d75d0`).
#[test]
fn ambient_packets_match_the_client_reader_layout() {
    let packet = crate::encounter::animation(GUID, 3302, false);
    let mut expected = vec![35, 0, 8, 0];
    expected.extend(GUID.to_le_bytes());
    expected.extend(3302_i32.to_le_bytes());
    expected.extend([0; 4]);
    expected.push(0);
    assert_eq!(packet, expected);

    let idle = idle_animation(GUID, 2100);
    let mut expected = vec![35, 0, 26, 0];
    expected.extend(GUID.to_le_bytes());
    expected.extend(2100_i32.to_le_bytes());
    assert_eq!(idle, expected);

    let target = 100_000_001_632_u64;
    let looked = look_at(GUID, target);
    let mut expected = vec![35, 0, 17, 0];
    expected.extend(GUID.to_le_bytes());
    expected.extend(target.to_le_bytes());
    assert_eq!(looked, expected);
    assert_eq!(look_at(GUID, 0).len(), 20, "target 0 is the clear sentinel");
}

/// One model with an emote row and a conversation row (100 ms gaps).
fn talking_table() -> NpcAmbient {
    table(json!([with_extra(
        row(json!([MODEL]), json!([3302]), 1_000, 1_000),
        json!({
            "conversation_animation_ids": [3306],
            "conversation_min_gap_ms": 100,
            "conversation_max_gap_ms": 100,
        }),
    )]))
}

/// A talker joins a group through any chain of neighbours within 6 m XZ: 10, 20
/// and 30 stand 5 m apart (the ends are 10 m apart, and height is ignored), 40
/// and 50 are a separate pair, and 60 is alone and in no group.
#[test]
fn conversation_groups_are_the_chains_of_six_metre_neighbours() {
    let mut ambient = talking_table();
    ambient.place_actors(&[
        (50, MODEL, [105.0, 0.0, 2.0]),
        (30, MODEL, [10.0, 0.0, 0.0]),
        (60, MODEL, [300.0, 0.0, 0.0]),
        (10, MODEL, [0.0, 0.0, 0.0]),
        (40, MODEL, [100.0, 0.0, 0.0]),
        (20, MODEL, [5.0, 100.0, 0.0]),
    ]);
    let mut groups: Vec<Vec<u64>> = ambient
        .conversation_groups
        .iter()
        .map(|group| group.members.iter().map(|member| member.guid).collect())
        .collect();
    groups.sort();
    assert_eq!(groups, [vec![10, 20, 30], vec![40, 50]]);
}

/// A conversation member's turns are its animation: it does not also play the
/// random emote of its row, while a lone actor of the same model still does.
#[test]
fn conversation_members_do_not_also_play_the_random_emote() {
    let mut ambient = talking_table();
    ambient.place_actors(&[
        (10, MODEL, [0.0, 0.0, 0.0]),
        (20, MODEL, [5.0, 0.0, 0.0]),
        (30, MODEL, [100.0, 0.0, 0.0]),
    ]);
    let known: BTreeSet<u64> = [10, 20, 30].into_iter().collect();
    let mut emoting = BTreeSet::new();
    let mut talking = BTreeSet::new();
    for t in 1..=10_000 {
        for update in ambient.due_for_known(&known, |_| Some(MODEL), t - 1, t, |_, _, _, _| None) {
            match update {
                AmbientUpdate::Animation { guid, .. } => emoting.insert(guid),
                AmbientUpdate::Conversation { guid, .. } => talking.insert(guid),
                other => unreachable!("{other:?}"),
            };
        }
    }
    assert_eq!(emoting, BTreeSet::from([30]));
    assert_eq!(talking, BTreeSet::from([10, 20]));
}

/// PL-A npc-placement-a: an actor with its own pose row (a child with no seat stands) leaves the
/// idle-loop schedule, which would push the sit loop, but keeps its conversation turns.
#[test]
fn a_pose_row_actor_leaves_the_idle_schedule_but_keeps_its_conversation() {
    let mut ambient = table(json!([with_extra(
        row(json!([MODEL]), json!([3101]), 1000, 1000),
        json!({
            "idle_animation_ids": [2100],
            "idle_interval_ms": 1000,
            "conversation_animation_ids": [3101],
            "conversation_min_gap_ms": 500,
            "conversation_max_gap_ms": 500,
        }),
    )]));
    ambient.place_actors(&[(GUID, MODEL, [0.0, 0.0, 0.0]), (GUID + 1, MODEL, [1.0, 0.0, 0.0])]);
    assert!(ambient.idles.contains_key(&GUID));
    ambient.clear_idles([GUID].into_iter());
    assert!(!ambient.idles.contains_key(&GUID));
    assert!(ambient.idles.contains_key(&(GUID + 1)));
    assert!(ambient.talking.contains_key(&GUID), "its conversation turns stay");
}

fn with_lines(lines: serde_json::Value) -> io::Result<NpcAmbient> {
    NpcAmbient::from_json(
        &serde_json::to_vec(&json!({
            "schema_version": 1,
            "source": "test content",
            "max_packets_per_viewer_per_tick": 4,
            "rows": [row(json!([MODEL]), json!([3302]), 500, 500)],
            "lines": lines,
        }))
        .unwrap(),
    )
}

fn line_row(text_ids: serde_json::Value, radius: f32) -> serde_json::Value {
    json!({
        "actor_ids": [GUID],
        "name": "Samantha",
        "text_ids": text_ids,
        "radius_m": radius,
        "min_interval_ms": 10_000,
        "max_interval_ms": 20_000,
        "source": "welcomer.lua (test)",
    })
}

/// Owner 2026-11-12: a shown speaker says one of its own lines once per 10-20 s firing, the
/// same line for every viewer in the same window; an actor the world does not show never
/// speaks, and the line costs two packets (the turn to the viewer, then the 15/4).
#[test]
fn a_shown_speaker_says_one_of_its_lines_every_firing() {
    let mut ambient = with_lines(json!([line_row(json!([8130, 37163]), 50.0)])).unwrap();
    let known = BTreeSet::from([GUID]);
    assert!(
        ambient.due_for_known(&known, |_| Some(99), 0, 60_000, |_, _, _, _| Some(0)).is_empty(),
        "an actor the world does not show has no position and never speaks"
    );
    ambient.place_actors(&[(GUID, MODEL, [1.0, 2.0, 3.0])]);
    let mut said = Vec::new();
    for t in (1_000..=120_000).step_by(1_000) {
        for update in ambient.due_for_known(&known, |_| Some(MODEL), t - 1_000, t, |guid, position, radius, cooldown| {
            assert_eq!((guid, position, radius, cooldown), (GUID, [1.0, 2.0, 3.0], 50.0, None));
            Some(t)
        }) {
            if let AmbientUpdate::Say { guid, text_id, .. } = update {
                assert_eq!(guid, GUID);
                said.push((t, text_id));
            }
        }
    }
    assert!((6..=12).contains(&said.len()), "a 10-20 s period over two minutes: {said:?}");
    assert!(said.iter().all(|(_, id)| [8130, 37163].contains(id)));
    assert_eq!(
        ambient.due_for_known(&known, |_| Some(MODEL), 0, 120_000, |_, _, _, _| Some(0))
            .iter().filter(|update| matches!(update, AmbientUpdate::Say { .. })).count(),
        1,
        "a long stall replays only the latest line"
    );
    let unknown = BTreeSet::new();
    assert!(ambient.due_for_known(&unknown, |_| Some(MODEL), 0, 120_000, |_, _, _, _| Some(0)).is_empty());
    assert!(ambient.due_for_known(&known, |_| None, 0, 120_000, |_, _, _, _| Some(0)).is_empty());

    let packets = AmbientUpdate::Say {
        guid: GUID,
        text_id: 8130,
        address_viewer: false,
    }
    .packets(7);
    assert_eq!(packets, vec![look_at(GUID, 7), crate::chat::string_say(GUID, 8130)]);
}

#[test]
fn paired_turns_require_both_live_models_and_do_not_replay_a_stall() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let (green, pink) = (100_000_033_637, 100_000_033_638);
    let table = NpcAmbient::load(&content, &[(green, 826, [0.0; 3]), (pink, 826, [1.0; 3])])
        .unwrap().unwrap();
    let both = BTreeSet::from([green, pink]);
    let due = |from, to| table.due_for_known(&both, |_| Some(826), from, to, |_, _, _, _| Some(0));
    let turn = |guid, text_id| AmbientUpdate::Exchange { guid, text_id, animation_id: 3101 };
    assert_eq!(due(0, 1_000), [turn(green, 36741)]);
    assert_eq!(due(1_000, 16_000), [turn(pink, 36744)]);
    assert_eq!(due(16_000, 21_000), [turn(pink, 36745)]);
    assert!(due(21_000, 200_999).is_empty(), "wait after the last line");
    assert_eq!(due(200_999, 201_000), [turn(green, 36741)]);
    assert!(table.due_for_known(&BTreeSet::from([green]), |_| Some(826), 0, 1_000, |_, _, _, _| Some(0)).is_empty());
    assert!(table.due_for_known(&both, |id| (id == green).then_some(826), 0, 1_000, |_, _, _, _| Some(0)).is_empty());
    assert!(table.due_for_known(&both, |_| Some(826), 0, 1_000, |_, _, _, _| None).is_empty());
}

#[test]
fn the_password_exchange_finishes_with_grimples_apology_and_resets_the_gesture() {
    let (yorble, grimple) = (100_000_002_574, 100_000_002_575);
    let actors = [(yorble, 64, [0.0; 3]), (grimple, 64, [1.0; 3])];
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let table = NpcAmbient::load(&content, &actors).unwrap().unwrap();
    let known = BTreeSet::from([yorble, grimple]);
    let mut from = 0;
    for (to, guid, text_id, animation_id) in [
        (1_000, yorble, 4795, 2003),
        (5_000, grimple, 4796, 3307),
        (7_000, yorble, 4797, 3101),
        (11_000, grimple, 4798, 3326),
        (41_000, yorble, 4795, 2003),
    ] {
        let due = table.due_for_known(&known, |_| Some(64), from, to, |_, _, _, _| Some(0));
        assert_eq!(due, [AmbientUpdate::Exchange { guid, text_id, animation_id }]);
        from = to;
    }
}

#[test]
fn the_seated_listener_answers_the_pirate_without_standing_or_speaking_for_the_diners() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let pirate = 100_000_001_825;
    let listener = 100_000_001_823;
    let actors = [(pirate, 2118, [0.; 3]), (listener, 690, [2.; 3])];
    let table = NpcAmbient::load(&content, &actors).unwrap().unwrap();
    let model = |g| actors.iter().find(|a| a.0 == g).map(|a| a.1);
    let mut visits = Greetings::default();
    let mut tick = |known: &BTreeSet<u64>, from, to| {
        table.due_for_known(known, model, from, to, |id, _, _, delay| match delay {
            Some(ms) => visits.enter(id, true, to, ms),
            None => Some(to),
        })
    };
    let alone = BTreeSet::from([pirate]);
    let both = BTreeSet::from([pirate, listener]);
    assert!(tick(&alone, 500, 1000).is_empty());
    for (elapsed, guid, text_id) in [
        (0, pirate, 427951), (24000, pirate, 427957),
        (36000, listener, 427959), (42000, pirate, 427960),
    ] {
        let updates = tick(&both, 1000 + elapsed, 1500 + elapsed);
        assert_eq!(updates, [AmbientUpdate::Bubble { guid, text_id }]);
    }
}
#[test]
fn sign_and_shore_children_keep_their_own_speakers_and_visit_clocks() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let boy = 100_000_003_545;
    let pixie = 100_000_003_546;
    let girl = 100_000_004_216;
    let friend = 100_000_004_217;
    let actors = [(boy, 9, [0.; 3]), (pixie, 12, [1.; 3]),
                  (girl, 241, [100.; 3]), (friend, 12, [101.; 3])];
    let table = NpcAmbient::load(&content, &actors).unwrap().unwrap();
    let model = |g| actors.iter().find(|a| a.0 == g).map(|a| a.1);
    let known = BTreeSet::from([boy, pixie, girl, friend]);
    let mut visits = Greetings::default();
    let mut tick = |from, to, here: f32| {
        table.due_for_known(&known, model, from, to, |id, at, radius, delay| {
            let near = (here - at[0]).abs() <= radius;
            match delay {
                Some(ms) => visits.enter(id, near, to, ms),
                None => near.then_some(to),
            }
        })
    };
    assert_eq!(tick(4000, 4500, 0.), [AmbientUpdate::Bubble { guid: boy, text_id: 76001 }]);
    assert_eq!(tick(4500, 6500, 0.), [AmbientUpdate::Bubble { guid: pixie, text_id: 76005 }]);
    assert_eq!(tick(6500, 14500, 0.), [AmbientUpdate::Exchange { guid: boy, text_id: 76010, animation_id: 3101 }]);
    assert_eq!(tick(14500, 16500, 100.), [AmbientUpdate::Exchange { guid: girl, text_id: 94155, animation_id: 3101 }]);
    assert_eq!(tick(16500, 20500, 100.), [AmbientUpdate::Bubble { guid: friend, text_id: 94161 }]);
}
#[test]
fn uneven_dialogue_preserves_pauses_and_restarts_without_replaying_missed_lines() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let mechanic = 100_000_002_048;
    let table = NpcAmbient::load(&content, &[(mechanic, 968, [0.; 3])]).unwrap().unwrap();
    let known = BTreeSet::from([mechanic]);
    let due = |from, to| table.due_for_known(&known, |_| Some(968), from, to, |_, _, _, _| Some(to));
    let line = |text_id| AmbientUpdate::Bubble { guid: mechanic, text_id };
    assert_eq!(due(0, 1_000), [line(94013)]);
    assert!(due(1_000, 10_999).is_empty());
    assert_eq!(due(10_999, 11_000), [line(94026)]);
    assert_eq!(due(0, 17_000), [line(94028)]);
    assert!(due(17_000, 46_999).is_empty());
    assert_eq!(due(46_999, 47_000), [line(94013)]);
}

#[test]
fn invalid_turn_offsets_cannot_schedule_a_partial_or_backwards_exchange() {
    let mut doc: serde_json::Value =
        serde_json::from_slice(&content(json!([row(json!([MODEL]), json!([3302]), 500, 500)]))).unwrap();
    doc["pairs"] = json!([{
        "actors": [{"guid": GUID, "model_id": MODEL}],
        "turns": [[0, 12], [0, 13], [0, 14]],
        "radius_m": 12, "repeat_delay_ms": 30000, "source": "test"
    }]);
    for offsets in [json!([]), json!([0, 500]), json!([1, 1000, 2000]),
                    json!([0, 1000, 900]), json!([0, 500, 500]), json!([0, 500, u64::MAX])] {
        doc["pairs"][0]["offsets_ms"] = offsets;
        assert!(NpcAmbient::from_json(&serde_json::to_vec(&doc).unwrap()).is_err());
    }
    doc["pairs"][0]["offsets_ms"] = json!([0, 500, 2000]);
    NpcAmbient::from_json(&serde_json::to_vec(&doc).unwrap()).unwrap();
    doc["pairs"][0]["turns"][1] = json!([0, 13, 0]);
    assert!(NpcAmbient::from_json(&serde_json::to_vec(&doc).unwrap()).is_err());
    doc["pairs"][0]["turns"][1] = json!([0, 13]);
    doc["pairs"][0]["interval_ms"] = json!(500);
    assert!(NpcAmbient::from_json(&serde_json::to_vec(&doc).unwrap()).is_err());
}

#[test]
fn group_opening_never_animates_a_partial_formation() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let actors = [
        (9_500_000_209, 338, [0.; 3]),
        (100_000_002_800, 65, [1.; 3]),
        (9_500_000_198, 64, [2.; 3]),
    ];
    let mut table = NpcAmbient::load(&content, &actors).unwrap().unwrap();
    let model = |g| actors.iter().find(|a| a.0 == g).map(|a| a.1);
    let mut known = BTreeSet::from([actors[0].0, actors[1].0]);
    assert!(table.due_for_known(&known, model, 0, 1000, |_, _, _, _| Some(0)).is_empty());
    known.insert(actors[2].0);
    let opening = table.due_for_known(&known, model, 0, 1000, |_, _, _, _| Some(0));
    assert_eq!(opening.len(), 4);
    for (guid, _, _) in actors {
        assert!(opening.contains(&AmbientUpdate::Animation { guid, animation_id: 2002 }));
    }
    assert!(opening.contains(&AmbientUpdate::Bubble { guid: actors[0].0, text_id: 4792 }));
    table.max_packets_per_viewer_per_tick = 3;
    assert!(table.due_for_known(&known, model, 0, 1000, |_, _, _, _| Some(0)).is_empty());
    assert_eq!(table.due_for_known(&known, model, 0, 11_000, |_, _, _, _| Some(0)),
               [AmbientUpdate::Bubble { guid: actors[2].0, text_id: 4794 }]);
}

#[test]
fn danger_peaks_opens_on_approach_once_per_visit_and_needs_both_displays() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let left = 100_000_003_508;
    let right = 100_000_095_466;
    let actors = [(left, 395, [0.; 3]), (right, 395, [1.; 3])];
    let table = NpcAmbient::load(&content, &actors).unwrap().unwrap();
    let known = BTreeSet::from([left, right]);
    let mut visit = Greetings::default();
    let mut tick = |from, to, near, both| {
        table.due_for_known(&known, |id| (both || id == left).then_some(395), from, to,
            |id, _, _, delay| match delay {
                Some(ms) => visit.enter(id, near, to, ms),
                None => near.then_some(to),
            })
    };
    assert!(tick(12000, 12500, true, false).is_empty());
    assert_eq!(tick(12500, 13000, true, true), [AmbientUpdate::Bubble { guid: left, text_id: 36383 }]);
    assert_eq!(tick(13000, 18000, true, true), [AmbientUpdate::Bubble { guid: right, text_id: 36394 }]);
    assert_eq!(tick(18000, 30500, true, true), [AmbientUpdate::Bubble { guid: right, text_id: 36397 }]);
    assert!(tick(30500, 31000, false, true).is_empty());
    assert!(tick(31000, 32000, true, true).is_empty());
    assert!(tick(32000, 220000, true, true).is_empty());
    assert!(tick(220000, 221000, false, true).is_empty());
    assert_eq!(tick(221000, 222000, true, true), [AmbientUpdate::Bubble { guid: left, text_id: 36383 }]);
}
#[test]
fn pirate_vote_needs_all_three_visible_and_never_turns_toward_the_viewer() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let actors = [
        (100_000_001_917, 2119, [0.; 3]),
        (100_000_001_918, 2117, [1.; 3]),
        (100_000_001_916, 2120, [2.; 3]),
    ];
    let table = NpcAmbient::load(&content, &actors).unwrap().unwrap();
    let model = |g| actors.iter().find(|a| a.0 == g).map(|a| a.1);
    let mut known = BTreeSet::from([actors[0].0, actors[1].0]);
    assert!(table.due_for_known(&known, model, 0, 1000, |_, _, _, _| Some(0)).is_empty());
    known.insert(actors[2].0);
    for (i, (guid, _, _)) in actors.into_iter().enumerate() {
        let t = 1000 + i as u64 * 4000;
        let updates = table.due_for_known(&known, model, t - 1, t, |_, _, _, _| Some(0));
        assert_eq!(updates, [AmbientUpdate::Bubble { guid, text_id: 427942 + i as i32 }]);
    }
}

#[test]
fn placement_specific_dog_idles_survive_generic_emote_ticks() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let table = NpcAmbient::load(&content, &[]).unwrap().unwrap();
    for (guid, model) in [(100_000_001_845, 170), (100_000_095_464, 172)] {
        assert_eq!(table.due(guid, model, 0, 600_000), None);
        assert!(table.due(GUID, model, 0, 600_000).is_some());
    }
}

#[test]
fn sleep_talk_keeps_the_pose_and_never_turns_toward_the_viewer() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let guid = 100_000_001_863;
    let table = NpcAmbient::load(&content, &[(guid, 221, [0.; 3]), (7, 221, [1.; 3])])
        .unwrap().unwrap();
    let known = BTreeSet::from([guid]);
    let due = |from, to| table.due_for_known(&known, |_| Some(221), from, to, |_, _, _, _| Some(0));
    for (from, to, text) in [(0, 1000, 45337), (1000, 11000, 45334), (11000, 23000, 45337)] {
        let updates = due(from, to);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].packets(77), [crate::chat::string_say(guid, text)]);
    }
    assert!(due(23000, 32000).is_empty());
}

#[test]
fn inaudible_lines_leave_budget_for_a_nearby_greeting_and_its_gesture() {
    let mut table = with_lines(json!([
        line_row(json!([8130]), 50.0),
        with_extra(line_row(json!([5650]), 30.0), json!({
            "actor_ids": [GUID + 1], "on_approach": true, "animation_id": 3101
        }))
    ])).unwrap();
    table.place_actors(&[(GUID, 99, [50.0; 3]), (GUID + 1, 99, [0.0; 3])]);
    let known = BTreeSet::from([GUID, GUID + 1]);
    let updates = table.due_for_known(&known, |_| Some(99), 0, 60_000, |_, position, _, _| {
        (position == [0.0; 3]).then_some(60_000)
    });
    let packets: Vec<_> = updates.iter().flat_map(|update| update.packets(42)).collect();
    assert_eq!(packets, [
        crate::encounter::animation(GUID + 1, 3101, false),
        look_at(GUID + 1, 42),
        crate::chat::string_say(GUID + 1, 5650),
    ]);
}

#[test]
fn sizzlebottom_lights_one_delayed_show_on_himself_only_for_the_invitation() {
    let guid = 9_500_000_625;
    let at = [-474.2243, -1.513627, -1167.455];
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let table = NpcAmbient::load(&content, &[(guid, 191, at)]).unwrap().unwrap();
    let known = BTreeSet::from([guid]);
    let hear = |from, to, entry, used| {
        let mut due = Vec::new();
        let total = table.speech_for_known(&known, |_| true, used, (from, to),
            |_, _, _, _| entry, &mut due);
        let packets = due.iter().flat_map(|u| u.packets(42)).collect::<Vec<_>>();
        assert_eq!(used + packets.len(), total);
        packets
    };
    assert!(hear(99, 100, None, 0).is_empty());
    assert!(hear(99, 100, Some(100), 2).is_empty());
    assert_eq!(hear(99, 100, Some(100), 1), [
        look_at(guid, 42), crate::chat::string_say(guid, 141058),
        crate::abilities::effect_packets::encode_delayed_composite_effect(guid, 5354, at, 3000),
    ]);
    assert!(hear(100, 3100, Some(100), 0).is_empty());
    assert_eq!(hear(3100, 10100, Some(100), 0), [
        look_at(guid, 42), crate::chat::string_say(guid, 141059),
    ]);
}

#[test]
fn a_late_arrival_hears_leo_from_the_start_and_leaving_cancels_the_rest() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let guid = 9_000_000_479;
    let table = NpcAmbient::load(&content, &[(guid, 438, [0.; 3])]).unwrap().unwrap();
    let known = BTreeSet::from([guid]);
    let heard = |from, to, entered| {
        table.due_for_known(&known, |_| Some(438), from, to, |_, _, _, _| entered)
            .into_iter().filter_map(|update| match update {
                AmbientUpdate::Say { text_id, .. } => Some(text_id),
                _ => None,
            }).collect::<Vec<_>>()
    };
    assert_eq!(heard(59_900, 60_000, Some(60_000)), [75410]);
    assert!(heard(60_000, 63_999, Some(60_000)).is_empty());
    assert_eq!(heard(63_999, 64_000, Some(60_000)), [75411]);
    assert_eq!(heard(63_999, 64_000, Some(64_000)), [75410]);
    assert!(heard(64_000, 68_000, None).is_empty());
    assert_eq!(heard(60_000, 68_000, Some(60_000)), [75412]);
    assert!(heard(68_000, 120_000, Some(60_000)).is_empty());
}

#[test]
fn a_line_row_outside_its_bounds_is_refused() {
    assert!(with_lines(json!([line_row(json!([]), 50.0)])).is_err(), "no text ids");
    assert!(with_lines(json!([line_row(json!([8130, 8130]), 50.0)])).is_err(), "a repeat");
    assert!(with_lines(json!([line_row(json!([8130]), 61.0)])).is_err(), "too far");
    assert!(
        with_lines(json!([line_row(json!([8130]), 50.0), line_row(json!([1]), 5.0)])).is_err(),
        "one actor bound twice"
    );
    assert!(with_lines(json!([line_row(json!([8130]), 50.0)])).is_ok());
}
