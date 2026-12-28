use gateway_reference::{Reference, initial_state};
use osfr_tools::game_clock::GameClock;
use osfr_tools::gateway::Gateway;
use osfr_tools::startup_selfdata as typed_selfdata;
use osfr_tools::startup_snapshot::StartupSnapshot;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "common/gateway_reference.rs"]
mod gateway_reference;
#[path = "common/content_copy.rs"]
mod content_copy;

const VERSION: &str = "synthetic.1";

fn string(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend_from_slice(&(value.len() as u32).to_le_bytes());
    bytes.extend_from_slice(value.as_bytes());
}

fn wrapped(outer: u16, inner: &[u8]) -> Vec<u8> {
    let mut bytes = outer.to_le_bytes().to_vec();
    bytes.push(1);
    bytes.extend_from_slice(&(inner.len() as u32).to_le_bytes());
    bytes.extend_from_slice(inner);
    bytes
}

fn packet(opcode: u16, fields: &[u8]) -> Vec<u8> {
    let mut inner = opcode.to_le_bytes().to_vec();
    inner.extend_from_slice(fields);
    wrapped(5, &inner)
}

fn login(guid: u64, version: &str, ticket: &str) -> Vec<u8> {
    let mut bytes = 1u16.to_le_bytes().to_vec();
    string(&mut bytes, ticket);
    bytes.extend_from_slice(&guid.to_le_bytes());
    string(&mut bytes, version);
    string(&mut bytes, "");
    bytes
}

fn position(guid: u64, xyz: [f32; 3], rotation: [f32; 3]) -> Vec<u8> {
    let mut fields = guid.to_le_bytes().to_vec();
    for value in xyz.into_iter().chain(rotation) {
        fields.extend_from_slice(&value.to_le_bytes());
    }
    fields.extend_from_slice(&[2, 255]);
    packet(125, &fields)
}

fn jump(guid: u64, xyz: [f32; 3], velocity: f32) -> Vec<u8> {
    let mut fields = guid.to_le_bytes().to_vec();
    for value in xyz.into_iter().chain([0.0, 0.0, 1.0]) {
        fields.extend_from_slice(&value.to_le_bytes());
    }
    fields.extend_from_slice(&[4, 255]);
    fields.extend_from_slice(&velocity.to_le_bytes());
    packet(164, &fields)
}

/// Client Group writer: SendCoalesce `0x010e6910` prefixes each child with PutVariableValue
/// `0x010dae40` (one byte below 254, `FF hi lo` below 65535, else `FF FF FF` + u32).
fn bundle(messages: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = vec![0, 25];
    for message in messages {
        if message.len() < 254 {
            bytes.push(message.len() as u8);
        } else if message.len() < 65_535 {
            bytes.push(255);
            bytes.extend_from_slice(&(message.len() as u16).to_be_bytes());
        } else {
            bytes.extend_from_slice(&[255, 255, 255]);
            bytes.extend_from_slice(&(message.len() as u32).to_be_bytes());
        }
        bytes.extend_from_slice(message);
    }
    bytes
}

impl Reference {
    fn gateway(&self) -> Gateway {
        Gateway::load_with_startup_snapshot(
            &self.directory,
            initial_state(),
            StartupSnapshot::empty(),
        )
        .unwrap()
    }
    fn ready(&self) -> Gateway {
        let mut gateway = self.gateway();
        gateway.handle(&login(1, VERSION, "local-ticket")).unwrap();
        gateway.handle(&packet(13, &[])).unwrap();
        gateway
    }
}

#[test]
fn synthetic_startup_sequence_has_the_expected_phase_order_and_lengths() {
    let reference = Reference::new(VERSION, None);
    let mut gateway = reference.gateway();
    let login_replies = gateway
        .handle(&login(1, VERSION, "ticket"))
        .unwrap()
        .replies;
    let ready_replies = gateway.handle(&packet(13, &[])).unwrap().replies;

    let opcodes = |messages: &[Vec<u8>]| {
        messages
            .iter()
            .map(|message| {
                assert_eq!(&message[..3], &[5, 0, 1]);
                assert_eq!(
                    message.len(),
                    7 + u32::from_le_bytes(message[3..7].try_into().unwrap()) as usize
                );
                u16::from_le_bytes(message[7..9].try_into().unwrap())
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(opcodes(&login_replies), [41, 2, 166, 43, 144, 35, 193, 12]);
    assert_eq!(login_replies.len(), 8);
    assert_eq!(ready_replies.len(), 38);
    let expected_ready = [
        67, 57, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35,
        35, 35, 38, 38, 36, 38, 38, 209, 209, 165, 93, 14, 38, 38, 87,
    ];
    assert_eq!(opcodes(&ready_replies), expected_ready);
}

#[test]
#[ignore = "requires private startup reference and typed lab snapshot"]
fn built_startup_sequence_matches_the_captured_character_byte_for_byte() {
    let reference = PathBuf::from(
        std::env::var("OSFR_GATEWAY_REFERENCE").expect("private reference path required"),
    );
    let manifest: Value =
        serde_json::from_slice(&fs::read(reference.join("manifest.json")).unwrap()).unwrap();
    let version = manifest["client_version"].as_str().unwrap();
    let state = Gateway::reference_state(&reference).unwrap();
    let mut gateway = Gateway::load(&reference, state.clone()).unwrap();
    let mut actual = gateway
        .handle(&login(state.guid, version, "startup-oracle"))
        .unwrap()
        .replies;
    actual.extend(gateway.handle(&packet(13, &[])).unwrap().replies);
    assert_eq!(actual.len(), 46);
    for (index, message) in actual.iter().enumerate() {
        let phase = if index < 8 { "login" } else { "ready" };
        let expected = fs::read(reference.join(format!("{index:04}-{phase}.bin"))).unwrap();
        let mut expected = fresh_character(index, expected);
        if index == 6 {
            // T437 (R): the announcement row's action is 'closeWindow', not the captured 'Exit'.
            let action = &b"\x0b\x00\x00\x00closeWindow"[..];
            expected = [&expected[..38], action, &expected[46..]].concat();
            expected[3..7].copy_from_slice(&71u32.to_le_bytes());
        }
        assert_eq!(message, &expected, "startup message index {index:02}");
    }
}

/// T448: a fresh login sends none of the captured player's collected entries, so the
/// expected self-data (startup index 7) is the capture with every collected byte cleared.
/// T623: nor its quests: an empty list, nothing completed, nothing selected (-1).
fn fresh_character(index: usize, captured: Vec<u8>) -> Vec<u8> {
    if index != 7 {
        return captured;
    }
    let mut data = typed_selfdata::parse_self(&captured);
    for row in data.collections.iter_mut().flat_map(|c| &mut c.keyed_rows) {
        row.payload[28] = 0;
    }
    no_quests(&mut data);
    typed_selfdata::build_self(&data)
}

fn no_quests(data: &mut typed_selfdata::SelfData) {
    data.quest_bindings.clear(); // they index the captured list
    data.quest_records.first.clear();
    data.quest_records.first_tail[..9].copy_from_slice(&[0, 0, 0, 0, 255, 255, 255, 255, 0]);
}

#[test]
fn typed_startup_builder_serializes_session_position_and_preserves_tail() {
    let reference = Reference::new(VERSION, None);
    assert_eq!(
        Gateway::reference_state(&reference.directory).unwrap(),
        initial_state()
    );
    let mut state = initial_state();
    state.position = [-400.5, 30.0, 500.25];
    state.rotation = [0.8, 0.0, -0.4];
    let startup = StartupSnapshot::empty();
    let mut gateway =
        Gateway::load_with_startup_snapshot(&reference.directory, state.clone(), startup.clone())
            .unwrap();
    let result = gateway.handle(&login(1, VERSION, "local-ticket")).unwrap();
    assert_eq!(result.replies.len(), 8);
    assert!(!result.entered_world && !result.state_changed);
    for (index, reply) in result.replies.iter().enumerate() {
        let expected = if index == 3 {
            startup.build_zone(state.zone_id, None)
        } else if index == 7 {
            let original = fs::read(reference.directory.join(format!("{index:04}.bin"))).unwrap();
            let mut data = typed_selfdata::parse_self_with_quest_bindings(&original, &[]);
            no_quests(&mut data);
            data.identity.guid = state.guid;
            for component in 0..3 {
                data.transform.position[component] = state.position[component].to_bits();
                data.transform.rotation[component] = state.rotation[component].to_bits();
            }
            let built = typed_selfdata::build_self(&data);
            let decoded = typed_selfdata::parse_self_with_quest_bindings(&built, &[]);
            assert_eq!(
                decoded.transform.position[..3],
                state.position.map(f32::to_bits)
            );
            assert_eq!(
                decoded.transform.rotation[..3],
                state.rotation.map(f32::to_bits)
            );
            assert_eq!(decoded.post_effect_tail, [90, 91, 92]);
            built
        } else {
            startup.build_packet(index, state.guid).unwrap()
        };
        assert_eq!(*reply, expected);
    }
    assert_eq!(gateway.state(), &state);
}

#[test]
fn login_and_world_entry_are_validated_once_per_session() {
    let reference = Reference::new(VERSION, None);
    let mut gateway = reference.gateway();
    for bytes in [
        login(2, VERSION, "ticket"),
        login(1, "wrong-build", "ticket"),
        login(1, VERSION, ""),
        login(1, VERSION, &"a".repeat(257)),
    ] {
        assert!(gateway.handle(&bytes).is_err());
    }
    assert!(gateway.handle(&packet(13, &[])).is_err());
    assert!(gateway.handle(&packet(10, &[])).is_err());
    assert_eq!(
        gateway
            .handle(&login(1, VERSION, "ticket"))
            .unwrap()
            .replies
            .len(),
        8
    );
    assert!(
        gateway
            .handle(&login(1, VERSION, "ticket"))
            .unwrap()
            .replies
            .is_empty()
    );
    assert_eq!(gateway.handle(&packet(13, &[])).unwrap().replies.len(), 38);
    assert!(gateway.handle(&packet(13, &[])).unwrap().replies.is_empty());
    assert!(gateway.handle(&packet(10, &[])).unwrap().entered_world);
    assert!(!gateway.handle(&packet(10, &[])).unwrap().entered_world);
    gateway.reset_session();
    assert_eq!(
        gateway
            .handle(&login(1, VERSION, "ticket"))
            .unwrap()
            .replies
            .len(),
        8
    );
}

#[test]
fn position_updates_character_but_camera_does_not() {
    let reference = Reference::new(VERSION, None);
    let mut gateway = reference.ready();
    let xyz = [-100.0, 42.0, 30.0];
    let rotation = [0.8, 0.0, -0.4];
    assert!(
        gateway
            .handle(&position(1, xyz, rotation))
            .unwrap()
            .state_changed
    );
    assert_eq!(gateway.state().position, xyz);
    assert_eq!(gateway.state().rotation, [0.894_427_2, 0.0, -0.447_213_6]);
    assert!(
        !gateway
            .handle(&position(1, xyz, rotation))
            .unwrap()
            .state_changed
    );
    let mut camera = Vec::new();
    for value in [9.0f32; 6] {
        camera.extend_from_slice(&value.to_le_bytes());
    }
    assert!(!gateway.handle(&packet(126, &camera)).unwrap().state_changed);
    assert_eq!(gateway.state().position, xyz);
    gateway.reset_session();
    let replies = gateway
        .handle(&login(1, VERSION, "ticket"))
        .unwrap()
        .replies;
    let offset = reference.manifest["self_layout"]["position_offset"]
        .as_u64()
        .unwrap() as usize;
    assert_eq!(&replies[7][offset..offset + 4], &xyz[0].to_le_bytes());
}

#[test]
fn resetting_a_pending_transfer_returns_to_the_origin_unless_spectate_restored_it() {
    use osfr_tools::{encounter::ZoneTransition, players::ZoneInstance};

    let reference = Reference::new(VERSION, None);
    let mut gateway = reference.ready();
    gateway.handle(&packet(10, &[])).unwrap();
    let origin = gateway.state().clone();
    let scene = ZoneTransition {
        zone_id: origin.zone_id,
        name: "test zone".into(),
        sky: "sky".into(),
        geometry_id: 5,
        position: [20.0, 2.0, 30.0],
        rotation: [0.0, 0.0, 1.0],
        tutorial: false,
    };
    let target = ZoneInstance::from_world(origin.zone_id, 1).unwrap();
    gateway.stage_instance_transfer(target, scene, 100).unwrap();
    gateway.handle(&packet(13, &[])).unwrap();
    let mut spectator = gateway.clone();
    gateway.reset_session();
    assert_eq!(gateway.state(), &origin);
    assert_eq!(gateway.snapshot().character, origin);

    let back = [11.0, 2.0, 13.0];
    spectator
        .restore_saved_pose(origin.zone_id, back, origin.rotation)
        .unwrap();
    assert_eq!(spectator.snapshot().character.position, back);
}

#[test]
fn reset_session_drops_a_staged_jump_relay() {
    let reference = Reference::new(VERSION, None);
    let mut gateway = reference.ready();
    let xyz = [4.0, 2.0, 3.0];
    gateway.handle(&jump(1, xyz, 4.5)).unwrap();
    assert!(gateway.take_jump_relay().is_some());
    gateway.handle(&jump(1, xyz, 4.5)).unwrap();
    gateway.reset_session();
    assert!(
        gateway.take_jump_relay().is_none(),
        "a reset session must not keep a staged jump body"
    );
}

#[test]
fn an_application_child_after_a_jump_drops_the_staged_relay() {
    let reference = Reference::new(VERSION, None);
    let mut gateway = reference.ready();
    gateway.handle(&jump(1, [4.0, 2.0, 3.0], 4.5)).unwrap();
    assert!(gateway.take_jump_relay().is_some());
    // A later application child can relocate or zone the character (the
    // gameplay path returns `relocation`/`zoning` there); the impulse must not
    // survive it. Here gameplay is absent, so the child is forwarded instead.
    let out = gateway
        .handle(&bundle(&[
            jump(1, [5.0, 2.0, 3.0], 4.5),
            wrapped(5, &[16, 0]),
        ]))
        .unwrap();
    assert_eq!(out.applications, vec![vec![16, 0]]);
    assert_eq!(gateway.state().position, [5.0, 2.0, 3.0]);
    assert!(
        gateway.take_jump_relay().is_none(),
        "a later application child must drop the jump relay body"
    );
}

#[test]
fn raven_lift_requires_a_live_whirl_and_a_valid_jump_through_landing() {
    use osfr_tools::{gateway::GatewayOutcome, movement::StaffMotion};

    let content = std::env::temp_dir().join(format!("osfr-raven-lift-{}", std::process::id()));
    let _ = fs::remove_dir_all(&content);
    content_copy::copy_release(&content);
    let manifest: Value = serde_json::from_slice(
        &fs::read(content.join("startup/manifest.json")).unwrap(),
    ).unwrap();
    let guid = 71;
    let center = [-665., 2.405, 251.];
    let mut character = Gateway::content_state(&content).unwrap();
    character.guid = guid;
    character.position = center;
    let mut g = Gateway::load_gameplay_from_content(character, &content, None).unwrap();
    g.handle(&login(guid, manifest["client_version"].as_str().unwrap(), "local-ticket")).unwrap();
    g.handle(&packet(13, &[])).unwrap();

    let at = |p| position(guid, p, [0., 0., 1.]);
    let upward = jump(guid, center, 7.);
    let falling = at([center[0], center[1] + 1., center[2]]);
    let mut settled = at(center);
    settled[7 + 34] = 1; // 00934a20: stopped, no longer falling
    let back = bundle(&[falling.clone(), settled.clone()]);
    let step = |g: &mut Gateway, msg: &[u8], now| {
        g.handle_at_with_raven_lift(msg, now, Some(center)).unwrap()
    };
    let popup = |out: &GatewayOutcome| {
        assert!(!out.nearby.iter().any(|p| p.starts_with(&[35, 0, 70, 0])));
        let mut packets = out.replies.iter().filter(|p| p.get(7..11) == Some(&[35, 0, 70, 0][..]));
        let packet = packets.next()?;
        assert!(packets.next().is_none());
        assert_eq!(packet.len(), 7 + 16);
        assert_eq!(&packet[11..19], &guid.to_le_bytes());
        Some(f32::from_le_bytes(packet[19..23].try_into().unwrap()))
    };

    // Unloaded, walking, downward, overhead, beyond the radius and rejected
    // poses must not authorize an otherwise plausible return to the whirl.
    assert_eq!(popup(&step(&mut g, &upward, 50)), None);
    g.handle_at(&packet(10, &[]), 100).unwrap();
    assert_eq!(popup(&step(&mut g, &back, 900)), None);
    for input in [
        settled.clone(), jump(guid, center, -3.),
        jump(guid, [center[0], center[1] + 3., center[2]], 7.),
        jump(guid, [center[0] + 5., center[1], center[2]], 7.),
        jump(guid, [10_000., center[1], center[2]], 7.),
    ] {
        let mut other = g.clone();
        assert_eq!(popup(&step(&mut other, &input, 1_000)), None);
        assert_eq!(popup(&step(&mut other, &back, 1_900)), None);
    }
    // At the 50 ms floor a 25 m step is clamped to 20 m, inside
    // the whirl. A correction must not arm it.
    let mut clamped = g.clone();
    step(&mut clamped, &at([center[0] - 20., center[1], center[2]]), 1_000);
    let beyond = jump(guid, [center[0] + 5., center[1], center[2]], 7.);
    let correction = step(&mut clamped, &beyond, 1_000);
    assert_eq!(clamped.state().position, center);
    assert!(correction.replies.iter().any(|p| p.get(7..11) == Some(&[38, 0, 12, 0][..])));
    assert_eq!(popup(&step(&mut clamped, &back, 1_900)), None);

    let mut staff = g.clone();
    assert!(staff.set_staff_motion(Some(StaffMotion::Flight)));
    step(&mut staff, &upward, 1_000);
    assert!(staff.set_staff_motion(None));
    assert_eq!(popup(&step(&mut staff, &back, 1_900)), None);

    let start = bundle(&[upward.clone(), upward.clone(), settled.clone()]);
    let mut inactive = g.clone();
    inactive.handle_at(&start, 1_000).unwrap();
    assert_eq!(popup(&step(&mut inactive, &back, 1_900)), None);
    assert_eq!(popup(&step(&mut g, &start, 1_000)), None);
    let relay = g.take_jump_relay().unwrap();
    assert_eq!(relay[34], 4);
    assert_eq!(&relay[36..40], &7f32.to_le_bytes());

    let mut expired = g.clone();
    assert_eq!(popup(&step(&mut expired, &back, 5_000)), None);
    let mut transfer = g.clone();
    let scene = osfr_tools::encounter::ZoneTransition {
        zone_id: 0, name: "test zone".into(), sky: "sky".into(), geometry_id: 5,
        position: center, rotation: [0., 0., 1.], tutorial: false,
    };
    let target = osfr_tools::players::ZoneInstance::from_world(0, 1).unwrap();
    transfer.stage_instance_transfer(target, scene, 1_100).unwrap();
    transfer.handle_at(&packet(13, &[]), 1_200).unwrap();
    transfer.handle_at(&packet(10, &[]), 1_300).unwrap();
    step(&mut transfer, &settled, 1_400);
    assert_eq!(popup(&step(&mut transfer, &back, 1_900)), None);
    let mut defeated = g.clone();
    defeated.handle_at(&falling, 1_500).unwrap();
    assert_eq!(popup(&step(&mut defeated, &back, 1_900)), None);
    let mut leaving = g.clone();
    let exit = at([center[0] + 5., center[1], center[2]]);
    let exit = bundle(&[falling.clone(), settled.clone(), exit]);
    assert_eq!(popup(&step(&mut leaving, &exit, 1_800)), None);
    assert_eq!(popup(&step(&mut leaving, &back, 1_900)), None);

    assert_eq!(popup(&step(&mut g, &falling, 1_500)), None);
    let height = popup(&step(&mut g, &settled, 1_900)).unwrap();
    assert!(height > 0. && height.is_finite());
    // The popup's own jump update and retransmitted ground poses are not a second launch.
    assert_eq!(popup(&step(&mut g, &jump(guid, center, 37.), 1_950)), None);
    assert_eq!(popup(&step(&mut g, &back, 2_000)), None);
    fs::remove_dir_all(content).unwrap();
}

#[test]
fn rejected_position_snaps_back_with_the_server_location_message() {
    let reference = Reference::new(VERSION, None);
    let mut gateway = reference.ready();
    let original = gateway.state().clone();
    let outcome = gateway
        .handle(&position(1, [10_000.0, 2.0, 3.0], [1.0, 0.0, 0.0]))
        .unwrap();
    assert!(outcome.state_changed);
    assert_eq!(gateway.state().position, original.position);
    assert_eq!(outcome.replies.len(), 1);
    assert_eq!(&outcome.replies[0][7..11], &[38, 0, 12, 0]);
    assert_eq!(
        &outcome.replies[0][11..23],
        &original
            .position
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>()
    );
}

#[test]
fn malformed_movement_and_bundle_failure_cannot_partially_commit() {
    let reference = Reference::new(VERSION, None);
    let mut gateway = reference.ready();
    let original = gateway.state().clone();
    let good = position(1, [50.0, 60.0, 70.0], [0.0; 3]);
    for cut in 0..good.len() {
        assert!(gateway.handle(&good[..cut]).is_err(), "cut {cut}");
    }
    for bad in [
        position(2, [50.0; 3], [0.0; 3]),
        position(1, [f32::NAN; 3], [0.0; 3]),
        position(1, [f32::INFINITY; 3], [0.0; 3]),
        position(1, [1_000_001.0; 3], [0.0; 3]),
    ] {
        assert!(gateway.handle(&bundle(&[good.clone(), bad])).is_err());
        assert_eq!(gateway.state(), &original);
    }
    let mut trailing = good.clone();
    trailing.push(0);
    assert!(gateway.handle(&trailing).is_err());
    let mut fresh = reference.gateway();
    assert!(
        fresh
            .handle(&bundle(&[login(1, VERSION, "ticket"), good]))
            .is_err()
    );
    assert_eq!(
        fresh
            .handle(&login(1, VERSION, "ticket"))
            .unwrap()
            .replies
            .len(),
        8
    );
}

#[test]
fn real_bundle_prefix_variants_and_tunnel_lengths_are_bounded() {
    let reference = Reference::new(VERSION, None);
    let mut gateway = reference.gateway();
    let mut messages = vec![
        login(1, VERSION, "ticket"),
        packet(13, &[]),
        packet(10, &[]),
    ];
    // Two-byte-form children of 255 (`FF 00 FF`) and 300 bytes.
    messages.push(wrapped(6, &vec![0; 248]));
    messages.push(wrapped(6, &vec![0; 293]));
    let outcome = gateway.handle(&bundle(&messages)).unwrap();
    assert_eq!(outcome.replies.len(), 46);
    assert!(outcome.entered_world);
    for bad in [
        vec![0, 25],
        vec![0, 25, 255],
        vec![0, 25, 255, 0, 255, 0],
        bundle(&[vec![0, 25]]),
        bundle(&vec![packet(200, &[]); 129]),
    ] {
        assert!(gateway.handle(&bad).is_err());
    }
    let mut bad_bool = packet(200, &[]);
    bad_bool[2] = 2;
    assert!(gateway.handle(&bad_bool).is_err());
    let mut bad_size = packet(200, &[]);
    bad_size[3..7].copy_from_slice(&1u32.to_le_bytes());
    assert!(gateway.handle(&bad_size).is_err());
}

#[test]
fn group_child_lengths_follow_the_client_variable_length() {
    // Client reader GetVariableValue 0x010daea0 (Group case 25 at 0x010e46d9): `FF hi lo`, and
    // only `FF FF FF` selects a u32, so a 255-byte child is `FF 00 FF`, not an escape.
    let gateway = Reference::new(VERSION, None).gateway();
    let short = packet(13, &[]);
    for (prefix, size) in [
        (vec![255, 0, 255], 255),
        (vec![255, 0, 254], 254),
        (vec![255, 1, 44], 300),
        (vec![255, 255, 255, 0, 1, 17, 112], 70_000),
    ] {
        let child = wrapped(6, &vec![7; size - 7]);
        let group = [vec![0, 25], prefix, child.clone(), vec![9], short.clone()].concat();
        let children = gateway.ordered_messages(&group).unwrap();
        assert_eq!(children, vec![child, short.clone()], "{size}-byte child");
    }
    for bad in [
        vec![0, 25, 255],
        vec![0, 25, 255, 0],
        vec![0, 25, 255, 255, 255],
        vec![0, 25, 255, 255, 255, 0, 1, 17],
        [vec![0, 25, 255, 255, 255, 0, 1, 17, 112, 9], short.clone()].concat(),
        [vec![0, 25, 255, 0, 255], wrapped(6, &[7; 247])].concat(),
    ] {
        assert!(gateway.ordered_messages(&bad).is_err(), "{bad:?}");
    }
}

/// T469: the reply carries the running game clock (apply 0x00bd1830: ServerRate = scale, flag 0 =
/// client clock runs), not the frozen wall-clock copy (rate 0, flag 1) it sent before.
#[test]
fn time_response_runs_the_game_clock_in_the_original_packet_shape() {
    let reference = Reference::new(VERSION, None);
    let mut gateway = reference.ready();
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
    };
    let before = now();
    let outcome = gateway.handle(&packet(52, &[0; 13])).unwrap();
    let after = now();
    assert_eq!(outcome.replies.len(), 1);
    let bytes = &outcome.replies[0];
    assert_eq!(&bytes[..7], &[5, 0, 1, 15, 0, 0, 0]);
    assert!(
        (before..=after).any(|now| bytes[7..] == GameClock::default().sync_reply(now)),
        "{bytes:02x?}"
    );
    assert_eq!(
        &bytes[17..],
        &[8, 0, 0, 0, 0],
        "rate 8, UseClientTime false"
    );
}

#[test]
fn corrupt_or_unproven_reference_is_rejected() {
    let mut reference = Reference::new(VERSION, None);
    reference.manifest["templates"][0]["sha256"] = json!("00".repeat(32));
    reference.write_manifest();
    assert!(Gateway::reference_state(&reference.directory).is_err());
    let mut reference = Reference::new(VERSION, None);
    reference.manifest["templates"][0]["file"] = json!("../outside.bin");
    reference.write_manifest();
    assert!(Gateway::reference_state(&reference.directory).is_err());
    let mut reference = Reference::new(VERSION, None);
    reference.manifest["self_layout"]["position_offset"] = json!(21);
    reference.write_manifest();
    assert!(Gateway::reference_state(&reference.directory).is_err());
    let mut other = initial_state();
    other.guid = 3;
    let mut gateway = Gateway::load_with_startup_snapshot(
        &Reference::new(VERSION, None).directory,
        other,
        StartupSnapshot::empty(),
    )
    .unwrap();
    assert_eq!(
        gateway
            .handle(&login(3, VERSION, "ticket"))
            .unwrap()
            .replies
            .len(),
        8
    );
    let reference = Reference::new(VERSION, None);
    let mut other_zone = initial_state();
    other_zone.zone_id = 19;
    let error = Gateway::load_with_startup_snapshot(
        &reference.directory,
        other_zone,
        StartupSnapshot::empty(),
    )
    .err()
    .unwrap();
    assert!(error.to_string().contains("unsupported saved zone"));
}

/// Opt-in oracle: never embeds original game bytes in the repository.
/// Set OSFR_GATEWAY_REFERENCE and OSFR_GATEWAY_CAPTURE to the private lab paths.
#[test]
#[ignore = "requires private reference and original client capture"]
fn actual_original_client_capture_when_explicitly_configured() {
    let reference = std::env::var("OSFR_GATEWAY_REFERENCE")
        .expect("private reference path required for the original-client oracle");
    let capture = PathBuf::from(
        std::env::var("OSFR_GATEWAY_CAPTURE").expect("capture path required with reference"),
    );
    let analysis: Value =
        serde_json::from_slice(&fs::read(capture.join("analysis/packet-analysis.json")).unwrap())
            .unwrap();
    let state = Gateway::reference_state(reference.as_ref()).unwrap();
    let mut gateway = Gateway::load(reference.as_ref(), state).unwrap();
    let mut replies = Vec::new();
    let mut entered_world = 0;
    for message in analysis["directions"]["client-to-server"]["reliable_messages"]
        .as_array()
        .unwrap()
    {
        let bytes = fs::read(capture.join(message["path"].as_str().unwrap())).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            message["sha256"].as_str().unwrap()
        );
        let result = gateway.handle(&bytes).unwrap();
        replies.extend(result.replies);
        entered_world += usize::from(result.entered_world);
    }
    assert_eq!(entered_world, 1);
    // Initial 46 templates + seven time replies; legacy area-of-interest reply
    // 104 is beyond this one-character gateway slice.
    assert_eq!(replies.len(), 53);
    for (index, (reply, original)) in replies[..46]
        .iter()
        .zip(
            analysis["directions"]["server-to-client"]["messages"]
                .as_array()
                .unwrap(),
        )
        .enumerate()
    {
        let expected = fs::read(capture.join(original["path"].as_str().unwrap())).unwrap();
        assert_eq!(reply, &fresh_character(index, expected));
    }
}

/// W139 (brief #15): the gateway must hand the emote policy the startup rows'
/// animation ids and the last accepted movement time. Fails to compile before
/// `Gateway::emote_context` exists and fails the `13` assert with the old
/// `from_ids` catalog.
#[test]
fn quick_chat_catalog_carries_animation_ids_and_emote_context_follows_movement() {
    use osfr_tools::startup_world::QuickChatRow;
    let row = |id, animation_id| QuickChatRow {
        key: id,
        id,
        display_string_id: 0,
        say_string_id: 0,
        animation_id,
        parent_id: 0,
        admin_only: 0,
        menu_icon_id: 0,
        item_id: 0,
        item_category: 0,
    };
    let reference = Reference::new(VERSION, None);
    let mut snapshot = StartupSnapshot::empty();
    snapshot.world.quick_chat = vec![row(11, 0), row(12, 3306), row(13, 99_999), row(14, 3200)];
    let mut gateway =
        Gateway::load_with_startup_snapshot(&reference.directory, initial_state(), snapshot)
            .unwrap();
    let catalog = gateway.quick_chat_catalog();
    let standing = osfr_tools::social_chat::piece_093::EmoteContext::standing();
    assert!(catalog.authorize_emote(11, standing).is_ok());
    assert!(catalog.authorize_emote(12, standing).is_ok());
    assert!(catalog.authorize_emote(13, standing).is_err()); // outside the Emotes block
    assert!(catalog.authorize_emote(14, standing).is_ok()); // Dance, the emo_dance group

    gateway.handle(&login(1, VERSION, "ticket")).unwrap();
    gateway.handle(&packet(13, &[])).unwrap();
    assert!(!gateway.emote_context(1_000).moving); // nothing accepted yet
    gateway
        .handle_at(&position(1, [-100.0, 42.0, 30.0], [0.8, 0.0, -0.4]), 1_000)
        .unwrap();
    assert!(gateway.emote_context(1_200).moving);
    assert!(!gateway.emote_context(1_600).moving);
    assert!(!gateway.emote_context(1_200).mounted); // (R) no mount service routed yet
}
