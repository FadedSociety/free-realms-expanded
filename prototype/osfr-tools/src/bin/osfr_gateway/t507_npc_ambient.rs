//! T507: passive content NPCs play the per-model ambient animation row, and
//! every viewer that knows the actor receives the same 35/8 (client header
//! reader `0x008d6830`, SetAnimation reader `0x008e5dd0`). Field actors are
//! excluded from the passive visibility table, so their model row never fires.
use super::*;
use osfr_tools::npc_ambient::{AmbientUpdate, NpcAmbient};
use serde_json::Value;

#[path = "../../../tests/support/json.rs"]
mod json;
#[path = "luau_tests.rs"]
mod luau_tests;

const CHUGAWUG_MODEL: u64 = 13;
const FIELD_ENEMY_MODEL: u64 = 203;

#[test]
fn t552_walking_files_share_one_clock_and_cross_a_stationary_view() {
    if !super::tests::test_support::bin_test_target("t552")
        || !super::t020_group_routing::fixtures_present()
    {
        return;
    }
    let (mut server, keys, scratch) = super::t020_group_routing::server_rig("t552-march");
    let manifest = json::read(&server.options.reference.join("manifest.json"));
    let file = [100_000_003_454, 100_000_003_455, 100_000_003_456];
    let near = [-1947., -39., -470.];
    let edge = [-1947., -39., -571.5];
    let slope = [-565., -28., -1212.];
    for (&key, at) in keys.iter().zip([near, edge, slope]) {
        load_world_view(&mut server, key, at, manifest["client_version"].as_str().unwrap());
        register_pose(&mut server, key, at);
    }
    let step = |server: &mut Server, now| {
        for key in &keys {
            server.sessions.get_mut(key).unwrap().sender = sender(32 * 1024 * 1024);
        }
        server.tick_shared_fields(now);
        assert!(server.faulted_fields.is_empty());
        [0, 1, 2].map(|i| bodies(server, keys[i], now))
    };
    // Draw distance uses the gateway character; hearing uses the player registry.
    let arrive = |server: &mut Server, key, position, now| {
        server.sessions.get_mut(&key).unwrap().gateway
            .stage_staff_pose(position, [0., 0., 1.], None, now).unwrap();
        register_pose(server, key, position);
    };
    let spawn = |seen: &[Vec<u8>], guid| {
        seen.iter().filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok())
            .find(|row| row.actor_id == guid).unwrap_or_else(|| panic!("missing AddNpc {guid}"))
    };
    let moves = |seen: &[Vec<u8>], guid: u64| {
        seen.iter().filter(|p| p.starts_with(&[125, 0]) && p[2..10] == guid.to_le_bytes())
            .map(|p| [10, 14, 18].map(|i| f32::from_le_bytes(p[i..i+4].try_into().unwrap())))
            .collect::<Vec<_>>()
    };
    let [first, outer, _] = step(&mut server, 53_600);
    let [front, middle, rear] = file.map(|id| spawn(&first, id));
    assert!(front.position[2] > -473. && front.rotation[2] > 0.9);
    for gap in [front.position[2] - middle.position[2], middle.position[2] - rear.position[2]] {
        assert!((3.0..3.4).contains(&gap));
    }
    assert_eq!(spawn(&outer, file[0]).position, front.position);
    assert_eq!(ambient_for(&first, file[0]), [(file[0], 2)]);
    let [next, distant, _] = step(&mut server, 53_700);
    let left = osfr_tools::chat::string_say(file[0], 72789);
    assert!(next.contains(&left) && !distant.contains(&left));
    for id in file {
        let positions = moves(&next, id);
        assert_eq!(positions.len(), 1);
        assert_eq!(moves(&distant, id), positions);
        let view = server.sessions[&keys[0]].gateway.gameplay().unwrap().npc_table().unwrap();
        assert_eq!(view.actor_position(id), Some(positions[0]));
    }
    let [still, _, _] = step(&mut server, 53_750);
    assert!(moves(&still, file[0]).is_empty() && !still.contains(&left));

    let (human, pixie) = (100_000_001_941, 100_000_001_942);
    arrive(&mut server, keys[2], [-534., -45., -1261.], 55_000);
    let [_, _, lookout] = step(&mut server, 55_000);
    assert!(lookout.contains(&osfr_tools::chat::string_say(pixie, 100332)));
    assert!(moves(&lookout, human)[0][0] < moves(&lookout, pixie)[0][0]);
    arrive(&mut server, keys[2], slope, 57_700);
    let [reply, gone, _] = step(&mut server, 57_700);
    assert!(reply.contains(&osfr_tools::chat::string_say(file[2], 72790)));
    assert!(!server.sessions[&keys[1]].known_npcs.contains(&file[0]));
    assert!(moves(&gone, file[0]).is_empty());
    let [kept, again, _] = step(&mut server, 84_700);
    let reentry = spawn(&again, file[0]);
    assert_eq!(reentry.position[..3], moves(&kept, file[0])[0]);
    assert!(moves(&again, file[0]).is_empty() && !again.contains(&left));

    let [_, _, waves] = step(&mut server, 115_000);
    assert!(waves.contains(&osfr_tools::chat::string_say(human, 100326)));
    let [_, _, downhill] = step(&mut server, 143_220);
    assert!(moves(&downhill, human)[0][1] < moves(&downhill, pixie)[0][1]);
    let [_, _, away] = step(&mut server, 169_000);
    assert!(!away.contains(&osfr_tools::chat::string_say(pixie, 100332)));
    arrive(&mut server, keys[2], [-521., -44., -1258.], 189_000);
    let [_, _, beach] = step(&mut server, 189_000);
    assert!(beach.contains(&osfr_tools::chat::string_say(human, 100337)));
    assert!(ambient_for(&beach, human).is_empty());

    // A fresh view across the net and an arriving listener see the same encounter.
    arrive(&mut server, keys[0], [-564., -46., -1263.], 191_000);
    arrive(&mut server, keys[2], [-550., -46., -1268.], 191_000);
    let man = 100_000_001_844;
    let [sand, _, trick] = step(&mut server, 191_000);
    let trainer = spawn(&sand, man);
    let dog = spawn(&sand, 100_000_001_845);
    assert_eq!((trainer.model_id, dog.model_id, dog.animation_id), (735, 973, 5401));
    assert!(trainer.position[0] < dog.position[0]);
    assert!(trainer.rotation[0] > 0.9 && dog.rotation[0] < -0.9);
    assert_eq!(spawn(&sand, 100_000_001_846).model_id, 1667);
    let beebee = spawn(&sand, 100_000_001_850);
    assert_eq!((beebee.name_string_id, beebee.model_id), (101207, 401));
    assert!(beebee.position[2] > -1258. && dog.position[2] < -1258.);
    assert!(!sand.iter().filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok())
        .any(|body| matches!(body.model_id, 1400 | 3781 | 1939)));
    assert!(!sand.contains(&osfr_tools::chat::string_say(man, 93342)));
    assert!(trick.contains(&osfr_tools::chat::string_say(man, 93342)));
    let [_, _, today] = step(&mut server, 207_000);
    assert!(today.contains(&osfr_tools::chat::string_say(man, 93345)));
    assert!(ambient_for(&today, 100_000_001_845).is_empty());

    // The Sweetwater gate display moves together, not once per arrival.
    let gate = [146., 38., -477.];
    let (bear, rabbit) = (100_000_003_778, 100_000_001_664);
    arrive(&mut server, keys[0], gate, 215_900);
    let [home, _, _] = step(&mut server, 215_900);
    let (big, small) = (spawn(&home, bear), spawn(&home, rabbit));
    assert!(big.rotation[2] > 0.8 && small.rotation[2] < -0.7);
    arrive(&mut server, keys[1], gate, 216_700);
    let [stride, late, _] = step(&mut server, 216_700);
    for guid in [bear, rabbit] {
        assert_eq!(moves(&stride, guid)[0], spawn(&late, guid).position[..3]);
        assert_eq!(ambient_for(&late, guid), [(guid, 3)]);
    }
    assert!(moves(&stride, bear)[0][1] < big.position[1] - 0.4);
    assert!(moves(&stride, rabbit)[0][0] < small.position[0] - 0.1);
    let [pause, _, _] = step(&mut server, 217_000);
    let [rest, _, _] = step(&mut server, 220_000);
    let [quiet, _, _] = step(&mut server, 220_200);
    for body in [big, small] {
        let guid = body.actor_id;
        assert_eq!(ambient_for(&pause, guid), [(guid, 1)]);
        assert_eq!(moves(&rest, guid)[0], body.position[..3], "missed return");
        assert!(moves(&quiet, guid).is_empty());
    }
    let _ = fs::remove_dir_all(scratch);
}

/// Scripted conversations own their actors' animation instead of the model-wide schedule.
fn spawn_of_model(content: &Path, model: u64) -> (u64, [f32; 3]) {
    let document = json::read(&content.join("npc_spawns_extra.json"));
    let ambient = json::read(&content.join("npc_ambient.json"));
    let pairs = ambient["pairs"].as_array().expect("scripted pairs");
    let row = document["records"]
        .as_array()
        .expect("extra rows")
        .iter()
        .find(|row| {
            row["model_id"].as_u64() == Some(model)
                && !pairs.iter().any(|pair| {
                    pair["actors"].as_array().unwrap().iter()
                        .any(|actor| actor["guid"] == row["spawn_guid"])
                })
        })
        .unwrap_or_else(|| panic!("content has an unscripted model {model} extra spawn"));
    (
        row["spawn_guid"].as_u64().expect("a spawn GUID"),
        serde_json::from_value(row["position"].clone()).expect("an XYZ position"),
    )
}

/// A field enemy whose client model has an ambient row, so the exclusion is
/// observable: without the visibility exclusion it would fire.
fn field_enemy_with_ambient_model(document: &Value) -> (u64, [f32; 3]) {
    let row = document["enemies"]
        .as_array()
        .expect("field enemies")
        .iter()
        .find(|row| row["model_id"].as_u64() == Some(FIELD_ENEMY_MODEL))
        .expect("a field enemy uses an ambient model");
    (
        row["guid"].as_u64().expect("an enemy GUID"),
        serde_json::from_value(row["position"].clone()).expect("an XYZ position"),
    )
}

/// A viewer sender that never retries inside one test run: no client ACKs the
/// frames, so the shared tick's own retry window would otherwise exhaust them.
/// `max_queued_bytes` is the reliable queue's size; 1 refuses every frame.
fn sender(max_queued_bytes: usize) -> ReliableSender {
    ReliableSender::new(
        Codec::new(CRC_SEED, 3, true, MAX_MESSAGE).unwrap(),
        SenderConfig {
            datagram_limit: 60_000,
            window: 4_096,
            max_message: MAX_MESSAGE,
            max_queued_bytes,
            retry_ms: 1_000_000,
            max_retries: 40,
        },
    )
    .unwrap()
}

/// Load a real gameplay gateway, enter the world, and put the session in the
/// open-world instance at `position`, ready. The registry, AddPc and saved gameplay
/// must all name the same character when a purchase refreshes the public look.
fn load_world_view(server: &mut Server, key: SessionKey, position: [f32; 3], version: &str) {
    let content = server
        .options
        .content
        .clone()
        .expect("the field rig loads gameplay content");
    let mut character = server.sessions[&key].gateway.state().clone();
    character.guid = server.sessions[&key].character_guid;
    character.zone_id = 0; // World::OPEN_WORLD_ZONE (crate-private).
    character.position = position;
    character.rotation = [0.0, 0.0, 1.0];
    let login_guid = character.guid;
    let mut gateway = Gateway::load_gameplay(&server.options.reference, character, &content, None)
        .expect("the open-world gameplay loads");
    gateway.take_shared_fields();
    let now = 1_000;
    gateway
        .handle_at(
            &super::f160_field_views::f213_login(login_guid, version, "t507-ambient"),
            now,
        )
        .unwrap();
    gateway
        .handle_at(&wrap_application(&[13, 0]), now + 1)
        .unwrap();
    gateway
        .handle_at(&wrap_application(&[10, 0]), now + 2)
        .expect("the world entry reaches the loaded event");
    let guid = server.sessions[&key].character_guid;
    let session = server.sessions.get_mut(&key).unwrap();
    session.gateway = Box::new(gateway);
    session.sender = sender(32 * 1024 * 1024);
    let pose = WorldPose {
        position: [position[0], position[1], position[2], 1.0],
        rotation: [0.0, 0.0, 1.0, 0.0],
    };
    let change = server
        .membership
        .prepare_membership(guid, 0, Some(0), pose, true, now + 3)
        .expect("the open world accepts the viewer");
    server.membership.commit_membership(change);
}

/// Every 35/8 body for `guid`, as `(guid, animation id)`.
fn ambient_for(bodies: &[Vec<u8>], guid: u64) -> Vec<(u64, i32)> {
    bodies
        .iter()
        .filter(|body| body.starts_with(&[35, 0, 8, 0]) && body.len() == 21)
        .filter_map(|body| {
            let actor = u64::from_le_bytes(body[4..12].try_into().unwrap());
            (actor == guid).then(|| (actor, i32::from_le_bytes(body[12..16].try_into().unwrap())))
        })
        .collect()
}

fn bodies(server: &mut Server, key: SessionKey, now: u64) -> Vec<Vec<u8>> {
    super::f160_field_views::f213_bodies(&mut server.sessions.get_mut(&key).unwrap().sender, now)
}

#[test]
fn t507_ambient_animations_follow_the_model_table_for_every_viewer() {
    if !super::tests::test_support::bin_test_target("t507") {
        return;
    }
    if !super::t020_group_routing::fixtures_present() {
        eprintln!("skip t507-ambient: the private lab fixtures are absent");
        return;
    }
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let enemies = json::read(&content.join("field_enemies.json"));
    let (actor, actor_at) = spawn_of_model(&content, CHUGAWUG_MODEL);
    let (field_enemy, field_at) = field_enemy_with_ambient_model(&enemies);
    let (mut server, keys, scratch) = super::t020_group_routing::server_rig("t507-ambient");
    let manifest: Value =
        serde_json::from_slice(&fs::read(server.options.reference.join("manifest.json")).unwrap())
            .unwrap();
    let version = manifest["client_version"].as_str().unwrap().to_owned();

    // Two viewers next to the chugawug row; the third stands beside a field
    // enemy whose model has an ambient row but is excluded from visibility.
    load_world_view(&mut server, keys[0], actor_at, &version);
    load_world_view(&mut server, keys[1], actor_at, &version);
    load_world_view(&mut server, keys[2], field_at, &version);

    let table = {
        let game = server.sessions[&keys[0]].gateway.gameplay().unwrap();
        assert!(game.npc_ambient().is_some(), "the ambient table loads");
        assert_eq!(game.npc_model(actor), Some(CHUGAWUG_MODEL as u32));
        assert_eq!(
            game.npc_model(field_enemy),
            None,
            "a field enemy is excluded from the passive visibility table"
        );
        game.npc_ambient().unwrap().clone()
    };

    // First shared tick reconciles every viewer's known set.
    server.tick_shared_fields(2_000);
    assert!(
        server.sessions[&keys[0]].known_npcs.contains(&actor)
            && server.sessions[&keys[1]].known_npcs.contains(&actor),
        "both viewers know the chugawug"
    );
    assert!(
        !server.sessions[&keys[2]].known_npcs.contains(&actor),
        "the distant viewer does not know the chugawug"
    );
    for key in keys {
        let _ = bodies(&mut server, key, 2_000);
    }

    let mut first = Vec::new();
    let mut second = Vec::new();
    let mut first_packet = None;
    for now in (2_050..=15_000).step_by(50) {
        server.tick_shared_fields(now);
        let seen = bodies(&mut server, keys[0], now);
        first.extend(ambient_for(&seen, actor));
        let packet = seen.iter().find(|body| {
            body.starts_with(&[35, 0, 8, 0])
                && body.len() == 21
                && u64::from_le_bytes(body[4..12].try_into().unwrap()) == actor
        });
        if first_packet.is_none() {
            first_packet = packet.cloned();
        }
        second.extend(ambient_for(&bodies(&mut server, keys[1], now), actor));
        assert!(
            ambient_for(&bodies(&mut server, keys[2], now), actor).is_empty(),
            "a viewer that does not know the actor receives none"
        );
    }
    assert!(
        !first.is_empty(),
        "the chugawug fires within two of its periods"
    );
    assert_eq!(first, second, "every viewer sees the same guid and id");

    // The wire body is the reader-derived 21 bytes: header (0x008d6830), GUID,
    // animation id, unknown zero and flags (0x008e5dd0).
    let packet = first_packet.expect("one ambient packet");
    let mut expected = vec![35, 0, 8, 0];
    expected.extend(actor.to_le_bytes());
    expected.extend(first[0].1.to_le_bytes());
    expected.extend([0; 4]);
    expected.push(0);
    assert_eq!(packet, expected);

    // A full reliable queue refuses only that viewer: its known set and saved
    // state stay put, the other viewer still gets the same firing, and the
    // shared tick finishes with no fault.
    let refused_firing = (15_001..=30_000)
        .find(|now| {
            table
                .due(actor, CHUGAWUG_MODEL as u32, now - 1, *now)
                .is_some()
        })
        .expect("the chugawug row fires again");
    let before_known = server.sessions[&keys[0]].known_npcs.clone();
    let before_state = server.sessions[&keys[0]].gateway.snapshot();
    {
        let refused = server.sessions.get_mut(&keys[0]).unwrap();
        refused.sender = sender(1);
        // The Studio inspector records a shared message before the reliable
        // queue decides, so a refused attempt stays observable; without it this
        // test cannot tell a refusal from the hook skipping the viewer.
        refused.recent_on = true;
        refused.recent.clear();
    }
    server.npc_ambient_ms = refused_firing - 1;
    server.tick_shared_fields(refused_firing);
    let actor_hex: String = actor
        .to_le_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let refused_attempts = server.sessions[&keys[0]]
        .recent
        .iter()
        .filter(|message| {
            // `hex` is the whole inner packet: the 35/8 header, then the GUID.
            message["dir"] == "out"
                && message["family"] == 35
                && message["sub"] == 8
                && message["hex"].as_str().is_some_and(|body| {
                    body.starts_with("23000800")
                        && body
                            .get(8..)
                            .is_some_and(|body| body.starts_with(&actor_hex))
                })
        })
        .count();
    assert_eq!(
        refused_attempts, 1,
        "the due firing reached the 1-byte queue once and was refused"
    );
    assert_eq!(
        server.sessions[&keys[0]].sender.pending_packets(),
        0,
        "the full queue accepted nothing"
    );
    assert_eq!(
        server.sessions[&keys[0]].known_npcs, before_known,
        "a refused ambient packet changes nothing"
    );
    assert_eq!(
        server.sessions[&keys[0]].gateway.snapshot(),
        before_state,
        "a refused ambient packet changes no saved state"
    );
    assert!(
        server.faulted_fields.is_empty(),
        "one full queue must not fault the shared field"
    );
    assert!(
        !ambient_for(&bodies(&mut server, keys[1], refused_firing), actor).is_empty(),
        "the other viewer still receives the firing"
    );

    // A field enemy at a real firing time of its model's row: the GUID is in
    // the known set, the row would animate it, and visibility still refuses.
    let ambient = &table;
    let firing = (refused_firing + 1..=refused_firing + 120_000)
        .find(|now| {
            ambient
                .due(field_enemy, FIELD_ENEMY_MODEL as u32, now - 1, *now)
                .is_some()
        })
        .expect("the field enemy's model row has a firing");
    server
        .sessions
        .get_mut(&keys[2])
        .unwrap()
        .known_npcs
        .insert(field_enemy);
    server.npc_ambient_ms = firing - 1;
    server.tick_shared_fields(firing);
    let seen = bodies(&mut server, keys[2], firing);
    assert!(
        ambient_for(&seen, field_enemy).is_empty(),
        "a field enemy receives no ambient 35/8"
    );

    // Regression (T507 review): a fired window queues once even when its tick
    // takes the resync branch. `tick_shared_instance` replays
    // `sync_field_views(..., false, now)` after a committed change, so queue a
    // committed lethal HP packet (35/5 with hp 0) to force that branch; the
    // ambient `hold_deaths` gate is what stops the window firing twice. Then
    // repeat the same `sync_field_views(false)` call with the tick's own
    // window, which is deterministic even if the field has no due simulation.
    server.sessions.get_mut(&keys[0]).unwrap().sender = sender(32 * 1024 * 1024);
    let resync_firing = (firing + 1..=firing + 120_000)
        .find(|now| {
            ambient
                .due(actor, CHUGAWUG_MODEL as u32, now - 1, *now)
                .is_some()
        })
        .expect("the chugawug row fires again");
    let mut lethal = vec![35, 0, 5, 0];
    lethal.extend(actor.to_le_bytes());
    lethal.extend(0_i32.to_le_bytes()); // percent
    lethal.extend(1000_i32.to_le_bytes()); // max
    lethal.extend(0_i32.to_le_bytes()); // current zero: the held-corpse resync trigger
    server.membership.queue_field_packets(0, vec![lethal]);
    server.npc_ambient_ms = resync_firing - 1;
    server.tick_shared_fields(resync_firing);
    assert!(
        !server.faulted_fields.contains(&0),
        "the resync tick must finish, or its second view pass never runs"
    );
    let seen = bodies(&mut server, keys[0], resync_firing);
    assert!(
        seen.iter()
            .any(|body| body.starts_with(&[35, 0, 5, 0]) && body[4..12] == actor.to_le_bytes()),
        "the committed lethal HP packet reaches the viewer and forces the resync"
    );
    assert_eq!(
        ambient_for(&seen, actor).len(),
        1,
        "one 35/8 for a firing whose tick also resyncs the field"
    );
    let field = server
        .membership
        .field(0)
        .cloned()
        .expect("the open-world shared field");
    server.npc_ambient_ms = resync_firing - 1;
    server
        .sync_field_views(0, &field, false, resync_firing)
        .expect("the resync pass reconciles");
    let seen = bodies(&mut server, keys[0], resync_firing);
    assert!(
        seen.is_empty(),
        "a resync pass must not replay the ambient window: {seen:?}"
    );

    let _ = fs::remove_dir_all(scratch);
}

const CHILD_F_MODEL: u64 = 7;
const CHILD_M_MODEL: u64 = 9;
const DALMATION_MODEL: u64 = 514;

/// Two placed child models whose ambient rows have conversation and idle
/// fields, within the 6 m XZ grouping radius.
fn conversation_pair(document: &Value) -> ((u64, u32, [f32; 3]), (u64, u32, [f32; 3])) {
    let actors: Vec<_> = document["records"]
        .as_array()
        .expect("extra rows")
        .iter()
        .filter_map(|row| {
            let model_id = row["model_id"].as_u64()?;
            if model_id != CHILD_F_MODEL && model_id != CHILD_M_MODEL {
                return None;
            }
            Some((
                row["spawn_guid"].as_u64().expect("a spawn GUID"),
                u32::try_from(model_id).ok()?,
                serde_json::from_value::<[f32; 3]>(row["position"].clone())
                    .expect("an XYZ position"),
            ))
        })
        .collect();
    for first in &actors {
        for second in &actors {
            if first.0 == second.0 {
                continue;
            }
            let dx = first.2[0] - second.2[0];
            let dz = first.2[2] - second.2[2];
            if dx * dx + dz * dz <= 36.0 {
                return (*first, *second);
            }
        }
    }
    panic!("content has a child conversation pair");
}

/// `(at, update)` for the first window in `[start, start + limit)` that
/// contains an update the predicate accepts. The real hook calls the same
/// `due_for_known` with the same known set and window.
fn find_due(
    table: &NpcAmbient,
    known: &BTreeSet<u64>,
    models: &BTreeMap<u64, u32>,
    want: impl Fn(&AmbientUpdate) -> bool,
    start: u64,
    limit: u64,
) -> Option<(u64, AmbientUpdate)> {
    for at in start..start.saturating_add(limit) {
        let updates = table.due_for_known(
            known, |guid| models.get(&guid).copied(), at - 1, at, |_, _, _, _| None,
        );
        if let Some(update) = updates.into_iter().find(|update| want(update)) {
            return Some((at, update));
        }
    }
    None
}

/// Put the session in the player registry at the open-world position, as
/// `Session::advance` does on world entry and movement.
fn register_pose(server: &mut Server, key: SessionKey, position: [f32; 3]) {
    let id = server.sessions[&key].id;
    server
        .world
        .players
        .update_pose_with_state(
            id,
            ZoneInstance {
                zone_id: 0,
                instance_id: 0,
            },
            position,
            0.0,
            0,
            0,
        )
        .expect("the player registry accepts the test pose");
}

/// Tick the shared field with this viewer's known set pinned, so the ambient
/// pass sees exactly the actors under test.
fn tick_window(
    server: &mut Server,
    keys: [SessionKey; 2],
    known: &BTreeSet<u64>,
    from: u64,
    to: u64,
) {
    for key in keys {
        server.sessions.get_mut(&key).unwrap().known_npcs = known.clone();
    }
    server.npc_ambient_ms = from;
    server.tick_shared_fields(to);
}

fn tick_with_known(server: &mut Server, keys: [SessionKey; 2], known: &BTreeSet<u64>, at: u64) {
    tick_window(server, keys, known, at - 1, at);
}

fn assert_packets(server: &mut Server, key: SessionKey, at: u64, packets: &[Vec<u8>], why: &str) {
    let seen = bodies(server, key, at);
    for packet in packets {
        assert!(
            seen.iter().any(|body| body == packet),
            "{why}: expected {packet:?} in {seen:?}"
        );
    }
}

fn look_at_for(bodies: &[Vec<u8>], guid: u64) -> Vec<u64> {
    bodies
        .iter()
        .filter(|body| body.starts_with(&[35, 0, 17, 0]) && body.len() == 20)
        .filter_map(|body| {
            let actor = u64::from_le_bytes(body[4..12].try_into().unwrap());
            (actor == guid).then(|| u64::from_le_bytes(body[12..20].try_into().unwrap()))
        })
        .collect()
}

#[test]
fn t552_conversation_turns_and_idle_rows_reach_every_viewer() {
    if !super::tests::test_support::bin_test_target("t552") {
        return;
    }
    if !super::t020_group_routing::fixtures_present() {
        eprintln!("skip t552-conversation: the private lab fixtures are absent");
        return;
    }
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let extras = json::read(&content.join("npc_spawns_extra.json"));
    let (first, second) = conversation_pair(&extras);
    let (mut server, keys, scratch) = super::t020_group_routing::server_rig("t552-conversation");
    let manifest: Value =
        serde_json::from_slice(&fs::read(server.options.reference.join("manifest.json")).unwrap())
            .unwrap();
    let version = manifest["client_version"].as_str().unwrap().to_owned();
    load_world_view(&mut server, keys[0], first.2, &version);
    load_world_view(&mut server, keys[1], second.2, &version);

    let (table, models) = {
        let game = server.sessions[&keys[0]].gateway.gameplay().unwrap();
        let table = game.npc_ambient().expect("the ambient table loads").clone();
        let models = BTreeMap::from([
            (
                first.0,
                game.npc_model(first.0).expect("the first child is visible"),
            ),
            (
                second.0,
                game.npc_model(second.0)
                    .expect("the second child is visible"),
            ),
        ]);
        (table, models)
    };
    let known: BTreeSet<u64> = [first.0, second.0].into_iter().collect();

    let (first_at, first_update) = find_due(
        &table,
        &known,
        &models,
        |update| matches!(update, AmbientUpdate::Conversation { .. }),
        2_000,
        60_000,
    )
    .expect("the child pair has a conversation firing");
    let AmbientUpdate::Conversation {
        guid: first_speaker,
        ..
    } = &first_update
    else {
        unreachable!("the predicate selected a conversation");
    };
    let first_speaker = *first_speaker;
    tick_with_known(&mut server, [keys[0], keys[1]], &known, first_at);
    let expected = first_update.packets(0);
    assert_eq!(expected.len(), 1);
    for key in [keys[0], keys[1]] {
        assert_packets(
            &mut server,
            key,
            first_at,
            &expected,
            "conversation reaches both viewers",
        );
    }

    let (second_at, second_update) = find_due(
        &table,
        &known,
        &models,
        |update| matches!(update, AmbientUpdate::Conversation { .. }),
        first_at + 1,
        60_000,
    )
    .expect("the child pair speaks again");
    let AmbientUpdate::Conversation {
        guid: second_speaker,
        ..
    } = &second_update
    else {
        unreachable!("the predicate selected a conversation");
    };
    assert_ne!(
        first_speaker, *second_speaker,
        "a group of two takes turns: {first_speaker} then {second_speaker}"
    );
    tick_with_known(&mut server, [keys[0], keys[1]], &known, second_at);
    for key in [keys[0], keys[1]] {
        assert_packets(
            &mut server,
            key,
            second_at,
            &second_update.packets(0),
            "the second speaker reaches both viewers",
        );
    }

    // L1182 (lead): PL-A's rule (`NpcAmbient::clear_idles`): an actor with a pose row keeps its
    // pose, so its idle loop is cleared while its conversation turns still play (above). These
    // Sanctuary children stand posed, so no idle row fires for them.
    let idle = find_due(
        &table,
        &known,
        &models,
        |update| matches!(update, AmbientUpdate::Idle { .. }),
        second_at + 1,
        60_000,
    );
    assert!(idle.is_none(), "a posed child keeps its pose: no idle loop");

    let _ = fs::remove_dir_all(scratch);
}

#[test]
fn t552_scouting_the_robgoblins_hears_both_sides_of_the_plot() {
    if !super::tests::test_support::bin_test_target("t552")
        || !super::t020_group_routing::fixtures_present()
    {
        return;
    }
    let (mut server, keys, scratch) = super::t020_group_routing::server_rig("t552-camp");
    let version = json::read(&server.options.reference.join("manifest.json"));
    let key = keys[0];
    let at = [28.078, 22.614, 352.842];
    let builder = 100_000_033_603;
    let crafty = 100_003_000_063;
    let snowman = 100_000_033_599;
    load_world_view(&mut server, key, at, version["client_version"].as_str().unwrap());
    register_pose(&mut server, key, at);
    let december = 1_797_163_200_000;
    let season = |server: &mut Server, date| {
        server.sessions.get_mut(&key).unwrap().gateway.gameplay_mut().unwrap()
            .set_event_clock(Some(date));
    };
    season(&mut server, december);
    // The field has its own calendar. Its first interest diff introduces both
    // speakers; only the following ambient window can start their exchange.
    server.world.client_areas = osfr_tools::client_areas::ClientAreas::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content"),
    ).unwrap();
    server.world.client_areas.set_hand_modes([("snow_days".to_owned(), osfr_tools::event_calendar::Mode::On)].into());
    server.tick_shared_fields(9_900);
    bodies(&mut server, key, 9_900);
    for (index, speaker) in [builder, crafty, crafty, builder, crafty].into_iter().enumerate() {
        let now = 10_000 + index as u64 * 5_000;
        server.tick_shared_fields(now);
        let packets = bodies(&mut server, key, now);
        let session = &server.sessions[&key];
        assert!(server.faulted_fields.is_empty());
        for actor in [builder, crafty, snowman] {
            assert!(session.known_npcs.contains(&actor), "missing {actor}");
        }
        let game = session.gateway.gameplay().unwrap();
        assert_eq!(game.npc_model(crafty), None, "still a shared battle starter");
        assert_eq!(game.npc_ambient_model(crafty), Some(1935));
        let call = osfr_tools::chat::string_say(speaker, 420589 + index as i32);
        assert_eq!(packets.iter().filter(|p| **p == call).count(), 1, "line {index}");
    }
    season(&mut server, december + 90 * 86_400_000);
    server.tick_shared_fields(31_000);
    let game = server.sessions[&key].gateway.gameplay().unwrap();
    for actor in [builder, crafty, snowman] {
        assert_eq!(game.npc_ambient_model(actor), None);
    }
    let _ = fs::remove_dir_all(scratch);
}

#[test]
fn t552_pond_snowball_flies_only_to_a_known_player_and_recovers_without_combat() {
    if !super::tests::test_support::bin_test_target("t552")
        || !super::t020_group_routing::fixtures_present() { return; }
    let (mut server, [one, two, three], scratch) = super::t020_group_routing::server_rig("t552-pond");
    let version = json::read(&server.options.reference.join("manifest.json"));
    let pile = 100_000_033_613;
    let at = [103., 22., 376.];
    for (key, dx) in [(one, 0.), (two, 20.), (three, 20.5)] {
        let point = [at[0] + dx, at[1], at[2]];
        load_world_view(&mut server, key, point, version["client_version"].as_str().unwrap());
        register_pose(&mut server, key, point);
        server.sessions.get_mut(&key).unwrap().gateway.gameplay_mut().unwrap()
            .set_event_clock(Some(1_797_163_500_000));
    }
    server.tick_shared_fields(2_000);
    let drain = |server: &mut Server, now| [one, two, three].map(|key| bodies(server, key, now));
    let first = drain(&mut server, 2_000);
    let prop = first[0].iter().filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok())
        .find(|s| s.actor_id == pile).unwrap();
    assert_eq!(prop.composite_effect_id, 15197);
    let [caster, target, far] = [one, two, three].map(|key| server.sessions[&key].character_guid);
    let send = |server: &mut Server, packet: &[u8], now| {
        let mut owner = server.sessions.remove(&one).unwrap();
        owner.dispatch_message(&wrap_application(packet), &server.options, now,
            &mut server.world, &mut server.membership, &mut server.sessions, None).unwrap();
        server.sessions.insert(one, owner);
        drain(server, now)
    };
    let click = osfr_tools::npc_interaction::NpcInteractRequest { target: pile, trailing_flag: false }.encode();
    let pickup = send(&mut server, &click, 2_100);
    assert!(pickup[0].iter().any(|p| p.starts_with(&[38, 0, 16, 0])));
    let key = |id: u64| {
        let mut request = vec![36, 0, 10, 0];
        for word in [1_i32, 2, 0] { request.extend(word.to_le_bytes()); }
        request.extend(id.to_le_bytes());
        request
    };
    let denied = osfr_tools::abilities::unsupported_cast_failure();
    for (i, who) in [caster, pile, far, u64::MAX].into_iter().enumerate() {
        let refused = send(&mut server, &key(who), 2_200 + i as u64);
        assert!(refused[0].contains(&denied), "accepted invalid target {who}");
        assert!(!refused.iter().flatten().any(|p| p.starts_with(&[36, 0, 4, 0])));
    }
    let launch = send(&mut server, &key(target), 2_300);
    for replies in &launch {
        assert!(replies.contains(&osfr_tools::encounter::wire::cast(caster, caster, 4656)));
        let shot = replies.iter().find(|p| p.starts_with(&[36, 0, 4, 0])).unwrap();
        assert_eq!(shot.len(), 288);
        assert_eq!(shot[36..44], target.to_le_bytes());
        assert_eq!(&shot[191..203], b"snowball.adr");
        assert_eq!(shot[240..244], 15329_i32.to_le_bytes());
        assert_eq!(shot[244..248], 5236_i32.to_le_bytes());
        assert!(ambient_for(replies, target).is_empty());
    }
    assert!(send(&mut server, &key(target), 2_799)[0].contains(&denied));
    let tick = |server: &mut Server, now| {
        let mut peer = server.sessions.remove(&two).unwrap();
        peer.tick(&server.options, now, &mut server.world, &mut server.membership, &mut server.sessions).unwrap();
        server.sessions.insert(two, peer);
        drain(server, now)
    };
    for (now, clip) in [(2_799, None), (2_800, Some(1402)), (3_799, None), (3_800, Some(1403)), (3_801, None)] {
        for replies in tick(&mut server, now) {
            assert_eq!(ambient_for(&replies, target), clip.map(|id| (target, id)).as_slice(), "tick {now}");
            assert!(!replies.iter().any(|p| p.starts_with(&[32, 0, 4, 0])));
        }
    }
    let second = send(&mut server, &key(target), 4_000);
    assert!(second[1].iter().any(|p| p.starts_with(&[36, 0, 4, 0])));
    let _ = fs::remove_dir_all(scratch);
}
#[test]
fn t552_abominable_is_one_public_target_and_only_a_win_leaves_treasure() {
    use osfr_tools::world_events::snowfall::{BOSS, CHEST, MAX_HP};
    if !super::tests::test_support::bin_test_target("t552")
        || !super::t020_group_routing::fixtures_present() { return; }
    let (mut server, [one, two, _], scratch) = super::t020_group_routing::server_rig("t552-abominable");
    let version = json::read(&server.options.reference.join("manifest.json"));
    let at = [220., 23.1, 393.];
    let start = 1_797_163_200_000;
    let pile = 100_000_095_450;
    let invader = 100_000_031_443;
    server.world.client_areas = osfr_tools::client_areas::ClientAreas::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content"),
    ).unwrap();
    for key in [one, two] {
        load_world_view(&mut server, key, at, version["client_version"].as_str().unwrap());
        register_pose(&mut server, key, at);
    }
    let step = |server: &mut Server, date, now| {
        for key in [one, two] {
            server.sessions.get_mut(&key).unwrap().gateway.gameplay_mut().unwrap().set_event_clock(Some(date));
        }
        server.tick_shared_fields(now);
        assert!(server.faulted_fields.is_empty());
        world_event_routing::tick(&mut server.world, &mut server.sessions, now, date);
        [one, two].map(|key| bodies(server, key, now))
    };
    let line = |messages: &[Vec<u8>], id: i32, color: i32| messages.iter().filter(|p| {
        p.starts_with(&[15, 0, 4, 0]) && p[12..16] == id.to_le_bytes() && p[18] == 1
            && p[19..23] == color.to_le_bytes()
    }).count();
    step(&mut server, start - 1, 9_900);
    assert!(!server.sessions[&one].known_npcs.contains(&pile));
    for packets in step(&mut server, start, 10_000) {
        assert_eq!(line(&packets, 423066, 0), 1);
    }
    for packets in step(&mut server, start + 155_999, 165_999) {
        assert_eq!(line(&packets, 423066, 0), 0);
    }
    assert!(server.sessions[&one].known_npcs.contains(&pile));
    assert!(!server.sessions[&one].known_npcs.contains(&BOSS));
    for packets in step(&mut server, start + 156_000, 166_000) {
        assert_eq!(line(&packets, 421212, 1), 1);
        assert_eq!(ambient_for(&packets, BOSS), [(BOSS, 1404)]);
        assert!(packets.contains(&osfr_tools::encounter::wire::enemy_hp(BOSS, MAX_HP, MAX_HP)));
    }
    for packets in step(&mut server, start + 210_000, 220_000) {
        assert_eq!(ambient_for(&packets, BOSS), [(BOSS, 2)]);
        assert!(packets.iter().any(|p| p.starts_with(&[125, 0]) && p[2..10] == BOSS.to_le_bytes()));
    }
    for key in [one, two] {
        let mut session = server.sessions.remove(&key).unwrap();
        for (n, target) in [pile, BOSS, BOSS].into_iter().enumerate() {
            let click = if key == two && n == 1 {
                let mut cast = vec![36, 0, 10, 0];
                for word in [1_i32, 2, 0] { cast.extend(word.to_le_bytes()); }
                cast.extend(target.to_le_bytes());
                cast
            } else {
                osfr_tools::npc_interaction::NpcInteractRequest { target, trailing_flag: false }.encode()
            };
            session.dispatch_message(&wrap_application(&click), &server.options, 220_010 + n as u64,
                &mut server.world, &mut server.membership, &mut server.sessions, None).unwrap();
        }
        server.sessions.insert(key, session);
    }
    for packets in step(&mut server, start + 210_100, 220_100) {
        assert!(packets.contains(&osfr_tools::encounter::wire::enemy_hp(BOSS, MAX_HP - 2, MAX_HP)));
        assert!(ambient_for(&packets, BOSS).contains(&(BOSS, 1121)));
    }
    step(&mut server, start + 299_999, 309_999);
    assert!(server.sessions[&one].known_npcs.contains(&invader));
    for packets in step(&mut server, start + 300_000, 310_000) {
        assert_eq!(line(&packets, 421103, 1), 1);
        assert_eq!(ambient_for(&packets, BOSS), [(BOSS, 2003)]);
    }
    for packets in step(&mut server, start + 304_000, 314_000) {
        assert_eq!(ambient_for(&packets, BOSS), [(BOSS, 2001)]);
        assert_eq!(line(&packets, 421103, 1), 0);
    }
    step(&mut server, start + 307_000, 317_000);
    for key in [one, two] {
        let visible = &server.sessions[&key].known_npcs;
        for gone in [BOSS, CHEST, invader, pile] { assert!(!visible.contains(&gone)); }
        assert!(visible.contains(&9_500_000_733), "Candi stays between raids");
    }
    for packets in step(&mut server, start + 900_000, 910_000) {
        assert_eq!(line(&packets, 423066, 0), 1);
    }
    assert!(server.sessions[&one].known_npcs.contains(&invader));
    let _ = fs::remove_dir_all(scratch);
}
#[test]
fn t552_gifting_tree_raid_changes_clips_and_restores_residents_on_the_same_view() {
    if !super::tests::test_support::bin_test_target("t552")
        || !super::t020_group_routing::fixtures_present()
    {
        return;
    }
    let (mut server, keys, scratch) = super::t020_group_routing::server_rig("t552-snow-days");
    let version = json::read(&server.options.reference.join("manifest.json"));
    let [near, later] = [keys[0], keys[1]];
    let at = [237., 25.5, 407.];
    let invader = 100_000_031_443;
    let pixie = 100_000_033_689;
    let partner = 100_000_033_697;
    let december = 1_797_163_200_000;
    let march = december + 90 * 86_400_000;
    let season = |server: &mut Server, key, date| {
        server.sessions.get_mut(&key).unwrap().gateway.gameplay_mut().unwrap()
            .set_event_clock(Some(date));
    };
    for (key, date) in [(near, december), (later, march)] {
        load_world_view(&mut server, key, at, version["client_version"].as_str().unwrap());
        register_pose(&mut server, key, at);
        season(&mut server, key, date);
    }
    let step = |server: &mut Server, now| {
        server.tick_shared_fields(now);
        assert!(server.faulted_fields.is_empty());
        [near, later].map(|key| bodies(server, key, now))
    };
    let spawn = |packets: &[Vec<u8>], guid| {
        packets.iter().filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok())
            .find(|s| s.actor_id == guid).unwrap_or_else(|| panic!("missing {guid}"))
    };
    let [active, ordinary] = step(&mut server, 24_900);
    let home = spawn(&ordinary, pixie);
    assert_ne!(home.position, spawn(&active, pixie).position);
    assert_eq!(spawn(&ordinary, partner).tint_alias, "chugawug_f_02_teal");
    assert_eq!(ambient_for(&active, invader), [(invader, 2100)]);
    assert!(!server.sessions[&later].known_npcs.contains(&invader));
    for (now, line) in [(25_000, 37390), (27_000, 37391), (29_000, 37392)] {
        let [active, ordinary] = step(&mut server, now);
        let call = osfr_tools::chat::string_say(pixie, line);
        assert!(active.contains(&call), "defender at {now}");
        assert!(!ordinary.contains(&call));
        assert!(look_at_for(&active, pixie).is_empty());
    }
    let [inbound, _] = step(&mut server, 30_000);
    assert_eq!(ambient_for(&inbound, invader), [(invader, 3)]);
    let [arrival, _] = step(&mut server, 36_000);
    assert_eq!(ambient_for(&arrival, invader), [(invader, 2001)]);
    assert!(arrival.contains(&osfr_tools::chat::string_say(invader, 421101)));
    season(&mut server, later, december);
    let [hold, join] = step(&mut server, 36_100);
    assert!(ambient_for(&hold, invader).is_empty());
    let taking = spawn(&join, invader);
    assert_eq!(taking.position[..3], [243., 26.45, 407.]);
    assert!(taking.rotation.iter().all(|x| x.is_finite()));
    assert_eq!(ambient_for(&join, invader), [(invader, 2001)]);
    for retreat in step(&mut server, 37_800) {
        assert_eq!(ambient_for(&retreat, invader), [(invader, 2100)]);
    }
    season(&mut server, near, march);
    let [ended, continuing] = step(&mut server, 38_000);
    assert_eq!(spawn(&ended, pixie).position, home.position);
    assert!(!server.sessions[&near].known_npcs.contains(&invader));
    let moving = |packets: &[Vec<u8>]| packets.iter().any(|p| {
        p.starts_with(&[125, 0]) && p[2..10] == invader.to_le_bytes()
    });
    assert!(!moving(&ended));
    assert!(moving(&continuing));
    let _ = fs::remove_dir_all(scratch);
}
#[test]
fn t552_snowhill_boys_warn_only_during_the_attack_and_stop_at_the_bank() {
    if !super::tests::test_support::bin_test_target("t552")
        || !super::t020_group_routing::fixtures_present()
    {
        return;
    }
    let (mut server, keys, scratch) = super::t020_group_routing::server_rig("t552-hill");
    let version = json::read(&server.options.reference.join("manifest.json"));
    let [near, late, far] = [keys[0], keys[1], keys[2]];
    let at = [271., 28.5, 437.];
    let joel = 100_000_033_733;
    let brian = 100_000_033_734;
    let december = 1_797_163_200_000;
    let clock = |server: &mut Server, key, date| {
        server.sessions.get_mut(&key).unwrap().gateway.gameplay_mut().unwrap()
            .set_event_clock(Some(date));
    };
    for (key, position) in [(near, at), (late, at), (far, [237., 25.5, 407.])] {
        load_world_view(&mut server, key, position, version["client_version"].as_str().unwrap());
        register_pose(&mut server, key, position);
        clock(&mut server, key, if key == late { december + 300_000 } else { december });
    }
    let step = |server: &mut Server, now| {
        server.tick_shared_fields(now);
        assert!(server.faulted_fields.is_empty());
        [near, late, far].map(|key| bodies(server, key, now))
    };
    let spawn = |packets: &[Vec<u8>], guid| {
        packets.iter().filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok())
            .find(|s| s.actor_id == guid).unwrap_or_else(|| panic!("missing {guid}"))
    };
    let stride = |packets: &[Vec<u8>], guid: u64| {
        packets.iter().find(|p| p.starts_with(&[125, 0]) && p[2..10] == guid.to_le_bytes())
            .map(|p| [10, 14, 18].map(|i| f32::from_le_bytes(p[i..i+4].try_into().unwrap())))
    };
    let [active, quiet, _] = step(&mut server, 24_900);
    for id in [joel, brian] {
        assert_ne!(spawn(&quiet, id).position, spawn(&active, id).position);
        assert_eq!(ambient_for(&active, id), [(id, 3)]);
    }
    let warning = osfr_tools::chat::string_say(joel, 424572);
    let [call, off, distant] = step(&mut server, 25_000);
    assert!(call.contains(&warning) && !off.contains(&warning) && !distant.contains(&warning));
    assert!(stride(&off, joel).is_none());
    let [pause, _, _] = step(&mut server, 25_100);
    assert_eq!(ambient_for(&pause, brian), [(brian, 1)]);
    assert_eq!(stride(&pause, brian), Some([272., 28.7, 434.]));
    clock(&mut server, late, december);
    let [still, joined, _] = step(&mut server, 25_600);
    assert!(stride(&still, brian).is_none() && !joined.contains(&warning));
    assert_eq!(spawn(&joined, brian).position[..3], [272., 28.7, 434.]);
    assert_eq!(spawn(&joined, joel).position[..3], stride(&still, joel).unwrap());
    let [moving, same, _] = step(&mut server, 26_400);
    assert_eq!(ambient_for(&moving, brian), [(brian, 3)]);
    assert_eq!(stride(&moving, brian).unwrap(), stride(&same, brian).unwrap());
    let answer = osfr_tools::chat::string_say(brian, 424535);
    let [call, second, distant] = step(&mut server, 37_500);
    assert!(call.contains(&answer) && second.contains(&answer) && !distant.contains(&answer));
    clock(&mut server, near, december + 300_000);
    let [ended, continuing, _] = step(&mut server, 38_500);
    for id in [joel, brian] {
        assert_eq!(spawn(&ended, id).position, spawn(&quiet, id).position);
        assert!(stride(&ended, id).is_none() && stride(&continuing, id).is_some());
    }
    let _ = fs::remove_dir_all(scratch);
}
#[test]
fn t552_snowhill_news_is_personal_but_the_stadium_score_is_shared() {
    if !super::tests::test_support::bin_test_target("t552")
        || !super::t020_group_routing::fixtures_present()
    {
        return;
    }
    let (mut server, keys, scratch) = super::t020_group_routing::server_rig("t552-news");
    let version = json::read(&server.options.reference.join("manifest.json"));
    let keys = [keys[0], keys[1]];
    let hill = [51.0, 32.0, 370.0];
    let road = [-155.0, -5.4, 255.0];
    let nikki = 100_000_033_605;
    let news = BTreeSet::from([nikki]);
    for (key, spot) in keys.into_iter().zip([hill, road]) {
        load_world_view(&mut server, key, spot, version["client_version"].as_str().unwrap());
        register_pose(&mut server, key, spot);
    }
    for (at, expected) in [(1_000, [true, false]), (2_000, [false, true]), (125_000, [false; 2])] {
        if at == 2_000 {
            register_pose(&mut server, keys[1], hill);
        }
        tick_with_known(&mut server, keys, &news, at);
        for (key, greet) in keys.into_iter().zip(expected) {
            let viewer = server.sessions[&key].character_guid;
            let packets = bodies(&mut server, key, at);
            let mut line = osfr_tools::chat::string_say(nikki, 429536);
            line[23..31].copy_from_slice(&viewer.to_le_bytes());
            assert_eq!(packets.contains(&line), greet, "personalized greeting at {at}");
            assert_eq!(ambient_for(&packets, nikki).contains(&(nikki, 3333)), greet);
            if greet {
                assert_eq!(look_at_for(&packets, nikki), [viewer]);
            }
        }
    }
    let red = 100_000_033_961;
    let blue = 100_000_033_962;
    let pair = BTreeSet::from([red, blue]);
    register_pose(&mut server, keys[0], road);
    for (turn, guid) in [red, blue, red, blue, red].into_iter().enumerate() {
        let at = 151_000 + turn as u64 * 4_000;
        if turn == 2 {
            register_pose(&mut server, keys[1], road);
        }
        tick_with_known(&mut server, keys, &pair, at);
        for (key, hearing) in keys.into_iter().zip([true, turn >= 2]) {
            let packets = bodies(&mut server, key, at);
            let line = osfr_tools::chat::string_say(guid, 407510 + turn as i32);
            assert_eq!(packets.contains(&line), hearing, "turn {turn}");
            assert!(look_at_for(&packets, guid).is_empty());
        }
    }
    tick_with_known(&mut server, keys, &BTreeSet::from([red]), 201_000);
    let first = osfr_tools::chat::string_say(red, 407510);
    assert!(!bodies(&mut server, keys[0], 201_000).contains(&first));
    tick_with_known(&mut server, keys, &pair, 251_000);
    assert!(bodies(&mut server, keys[0], 251_000).contains(&first));
    let _ = fs::remove_dir_all(scratch);
}

#[test]
fn t552_snowhill_pairs_and_approach_greetings_are_local_to_each_viewer() {
    if !super::tests::test_support::bin_test_target("t552")
        || !super::t020_group_routing::fixtures_present()
    {
        return;
    }
    let (mut server, keys, scratch) = super::t020_group_routing::server_rig("t552-snowhill");
    let version = json::read(&server.options.reference.join("manifest.json"));
    let keys = [keys[0], keys[1]];
    let ice = [119.2, 22.0, 385.0];
    let above = [119.2, 36.0, 385.0];
    for (key, at) in keys.into_iter().zip([ice, above]) {
        load_world_view(&mut server, key, at, version["client_version"].as_str().unwrap());
        register_pose(&mut server, key, at);
    }
    let (boy, skater) = (100_000_033_619, 100_000_033_618);
    let known = BTreeSet::from([boy, skater]);
    tick_window(&mut server, keys, &known, 5_950, 6_000);
    let question = osfr_tools::chat::string_say(skater, 36758);
    let near = bodies(&mut server, keys[0], 6_000);
    let far = bodies(&mut server, keys[1], 6_000);
    assert!(near.contains(&question));
    assert_eq!(ambient_for(&near, skater), [(skater, 3106)]);
    assert!(look_at_for(&near, skater).is_empty(), "not addressed to the viewer");
    assert!(!far.contains(&question));
    assert!(ambient_for(&far, skater).is_empty());

    register_pose(&mut server, keys[1], ice);
    tick_window(&mut server, keys, &known, 6_000, 11_000);
    for key in keys {
        let next = bodies(&mut server, key, 11_000);
        assert!(!next.contains(&question), "late arrival must not restart the pair");
        assert!(next.contains(&osfr_tools::chat::string_say(boy, 36759)));
        assert_eq!(ambient_for(&next, boy), [(boy, 3101)]);
    }

    let frostpetal = 9_000_000_093;
    let welcome = osfr_tools::chat::string_say(frostpetal, 5650);
    let hill = [72.9, 20.6, 331.2];
    let known = BTreeSet::from([frostpetal]);
    let mut greet = |at, positions: [[f32; 3]; 2], expected: [bool; 2]| {
        for (key, position) in keys.into_iter().zip(positions) {
            register_pose(&mut server, key, position);
        }
        tick_with_known(&mut server, keys, &known, at);
        for (key, greeted) in keys.into_iter().zip(expected) {
            let seen = bodies(&mut server, key, at);
            assert_eq!(seen.contains(&welcome), greeted, "at {at}");
            assert_eq!(ambient_for(&seen, frostpetal).contains(&(frostpetal, 3101)), greeted);
        }
    };
    greet(12_000, [hill, ice], [true, false]);
    greet(13_000, [hill, hill], [false, true]);
    greet(131_999, [ice, hill], [false, false]);
    greet(132_000, [hill, hill], [true, false]);
    greet(255_000, [hill, hill], [false, false]);
    let _ = fs::remove_dir_all(scratch);
}

#[test]
fn t552_briarwood_drill_and_cart_comment_stay_with_their_speakers() {
    if !super::tests::test_support::bin_test_target("t552")
        || !super::t020_group_routing::fixtures_present()
    {
        return;
    }
    let (mut server, keys, scratch) = super::t020_group_routing::server_rig("t552-drill");
    let version = json::read(&server.options.reference.join("manifest.json"));
    let keys = [keys[0], keys[1]];
    let road = [-488., -76., 2242.];
    let cart = [-446., -82., 2266.];
    for (key, at) in keys.into_iter().zip([road, cart]) {
        load_world_view(&mut server, key, at, version["client_version"].as_str().unwrap());
        register_pose(&mut server, key, at);
    }
    let (cargug, humplewug, shumple, burgo) =
        (9_500_000_209, 100_000_002_800, 9_500_000_198, 9_500_000_097);
    let known = BTreeSet::from([cargug, humplewug, shumple, burgo]);
    let comment = osfr_tools::chat::string_say(burgo, 117201);
    for (at, speaker, text) in [(131_000, cargug, 4792), (133_000, humplewug, 4793),
                                (141_000, shumple, 4794)] {
        tick_with_known(&mut server, keys, &known, at);
        let line = osfr_tools::chat::string_say(speaker, text);
        let drill = bodies(&mut server, keys[0], at);
        let unloading = bodies(&mut server, keys[1], at);
        assert!(drill.contains(&line) && !unloading.contains(&line), "{speaker}");
        assert!(!drill.contains(&comment));
        assert_eq!(unloading.contains(&comment), speaker == cargug);
        assert!(look_at_for(&drill, speaker).is_empty());
        for soldier in [cargug, humplewug, shumple] {
            let poses = ambient_for(&drill, soldier);
            if speaker == cargug {
                assert_eq!(poses, [(soldier, 2002)]);
            } else {
                assert!(poses.is_empty(), "do not restart the march on a reply");
            }
            assert!(ambient_for(&unloading, soldier).is_empty());
        }
    }
    let _ = fs::remove_dir_all(scratch);
}

#[test]
fn t552_gulsh_warns_each_arrival_but_not_the_bridge_or_a_lingering_player() {
    if !super::tests::test_support::bin_test_target("t552")
        || !super::t020_group_routing::fixtures_present()
    {
        return;
    }
    let (mut server, keys, scratch) = super::t020_group_routing::server_rig("t552-gulsh");
    let version = json::read(&server.options.reference.join("manifest.json"));
    let near = [-1321.0, -38.0, 309.3];
    let bridge = [-1321.0, -17.0, 309.3];
    let keys = [keys[0], keys[1]];
    for (key, at) in keys.into_iter().zip([near, bridge]) {
        load_world_view(&mut server, key, at, version["client_version"].as_str().unwrap());
        register_pose(&mut server, key, at);
    }
    let gulsh = 9_500_000_492;
    let chest = 9_500_001_012;
    let known = BTreeSet::from([gulsh, chest]);
    let warning = osfr_tools::chat::string_say(gulsh, 141706);
    let mut check = |at: u64, positions: [[f32; 3]; 2], expected: [bool; 2]| {
        for (key, position) in keys.into_iter().zip(positions) {
            register_pose(&mut server, key, position);
        }
        tick_window(&mut server, keys, &known, at - 3_000, at);
        let heard = keys.map(|key| {
            let packets = bodies(&mut server, key, at);
            assert!(ambient_for(&packets, chest).is_empty(), "the closed vault chest opened");
            packets.contains(&warning)
        });
        assert_eq!(heard, expected, "at {at}");
    };
    check(5_000, [near, bridge], [true, false]);
    check(9_000, [near, near], [false, true]);
    check(13_000, [bridge, near], [false, false]);
    check(17_000, [near, near], [false, false]);
    check(140_000, [bridge, near], [false, false]);
    check(144_000, [near, near], [true, false]);
    let _ = fs::remove_dir_all(scratch);
}

#[test]
fn t552_look_at_target_is_shared_and_clears_out_of_range() {
    if !super::tests::test_support::bin_test_target("t552") {
        return;
    }
    if !super::t020_group_routing::fixtures_present() {
        eprintln!("skip t552-look-at: the private lab fixtures are absent");
        return;
    }
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let (dog, dog_at) = spawn_of_model(&content, DALMATION_MODEL);
    let (mut server, keys, scratch) = super::t020_group_routing::server_rig("t552-look-at");
    let manifest: Value =
        serde_json::from_slice(&fs::read(server.options.reference.join("manifest.json")).unwrap())
            .unwrap();
    let version = manifest["client_version"].as_str().unwrap().to_owned();
    let near = [dog_at[0] + 1.0, dog_at[1], dog_at[2]];
    let farther = [dog_at[0] + 2.0, dog_at[1], dog_at[2]];
    load_world_view(&mut server, keys[0], near, &version);
    load_world_view(&mut server, keys[1], farther, &version);
    register_pose(&mut server, keys[0], near);
    register_pose(&mut server, keys[1], farther);
    let viewer_guids = [
        server.sessions[&keys[0]].character_guid,
        server.sessions[&keys[1]].character_guid,
    ];
    let known: BTreeSet<u64> = [dog].into_iter().collect();

    let mut first_at = None;
    for now in (2_050..=30_000).step_by(50) {
        tick_window(&mut server, [keys[0], keys[1]], &known, now - 50, now);
        let first = look_at_for(&bodies(&mut server, keys[0], now), dog);
        let second = look_at_for(&bodies(&mut server, keys[1], now), dog);
        if let (Some(&first_target), Some(&second_target)) = (first.last(), second.last()) {
            assert_eq!(
                first_target, second_target,
                "every viewer resolves the same look-at target"
            );
            assert_ne!(first_target, 0, "a nearby player is the target");
            first_at = Some((now, first_target));
            break;
        }
    }
    let (target_at, target) = first_at.expect("the dog looks at a nearby player");
    assert_eq!(
        target, viewer_guids[0],
        "the nearest ready player is the target"
    );

    let far = [dog_at[0] + 50.0, dog_at[1], dog_at[2]];
    register_pose(&mut server, keys[0], far);
    register_pose(&mut server, keys[1], [far[0] + 1.0, far[1], far[2]]);
    let mut cleared = false;
    for now in (target_at + 50..=target_at + 30_000).step_by(50) {
        tick_window(&mut server, [keys[0], keys[1]], &known, now - 50, now);
        let first = look_at_for(&bodies(&mut server, keys[0], now), dog);
        let second = look_at_for(&bodies(&mut server, keys[1], now), dog);
        if let (Some(&first_target), Some(&second_target)) = (first.last(), second.last()) {
            assert_eq!(first_target, second_target);
            if first_target == 0 {
                cleared = true;
                break;
            }
        }
    }
    assert!(
        cleared,
        "the dog clears its look-at when no player is in range"
    );

    let _ = fs::remove_dir_all(scratch);
}
