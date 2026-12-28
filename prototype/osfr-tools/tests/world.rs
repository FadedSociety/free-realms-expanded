use osfr_tools::{content, startup_world, world, zone_transition};

use content::ContentDb;
use std::path::Path;
use world::{InstanceKind, World, WorldError, WorldPose};

#[path = "support/json.rs"]
mod json;
#[path = "support/npc_visibility.rs"]
mod npc_visibility;
#[path = "support/quest_marker_packets.rs"]
mod quest_marker_packets;

fn content() -> ContentDb {
    ContentDb::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/world")).unwrap()
}

fn pose(x: f32) -> WorldPose {
    WorldPose {
        position: [x, 2.0, 3.0, 1.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
    }
}

fn inner(packet: &[u8]) -> &[u8] {
    assert_eq!(&packet[..3], &[5, 0, 1]);
    let length = u32::from_le_bytes(packet[3..7].try_into().unwrap()) as usize;
    assert_eq!(packet.len(), 7 + length);
    &packet[7..]
}

#[test]
fn enter_and_leave_public_zone_builds_content_spawn_set() {
    let mut world = World::new(content(), 1_000);
    let entered = world.enter_public(10, 7, pose(1.0), 5).unwrap();

    assert_eq!(entered.zone_id, 7);
    assert_eq!(entered.instance_id, 7);
    assert_eq!(
        u16::from_le_bytes(inner(&entered.packets[0])[..2].try_into().unwrap()),
        31
    );
    assert_eq!(
        u16::from_le_bytes(inner(&entered.packets[1])[..2].try_into().unwrap()),
        43
    );
    assert_eq!(
        u16::from_le_bytes(inner(&entered.packets[2])[..2].try_into().unwrap()),
        35
    );
    assert_eq!(
        u16::from_le_bytes(inner(&entered.packets[2])[2..4].try_into().unwrap()),
        2
    );
    let npc = startup_world::parse_add_npc(inner(&entered.packets[2])).unwrap();
    assert_eq!(npc.actor_id, 2732686529148769137);
    assert_eq!(npc.name_string_id, 432135);
    assert_eq!(npc.model_id, 3311);
    assert!(entered.awaits_client_ready);
    assert_eq!(world.instance(7).unwrap().npc_spawns.len(), 1);
    assert!(world.mark_zone_ready(10, 7).unwrap());

    assert!(world.leave(10, 20));
    assert!(world.player_location(10).is_none());
    assert!(world.instance(7).unwrap().members.is_empty());
    assert_eq!(world.public_instance(7), Some(7));
}

#[test]
fn transfer_orders_begin_zoning_before_zone_details_and_npcs() {
    let mut world = World::new(content(), 1_000);
    world.enter_public(10, 7, pose(1.0), 0).unwrap();
    let target = world
        .create_child_instance(7, 7, InstanceKind::House { house_guid: 10 }, 1)
        .unwrap();

    let moved = world.enter_instance(10, target, pose(8.0), 2).unwrap();

    assert_eq!(moved.packets.len(), 3);
    assert_eq!(
        u16::from_le_bytes(inner(&moved.packets[0])[..2].try_into().unwrap()),
        31
    );
    assert_eq!(zone_transition::decode(&moved.packets[0]).unwrap().id, 7);
    assert_ne!(moved.instance_id, moved.zone_id as i32);
    assert_eq!(
        u16::from_le_bytes(inner(&moved.packets[1])[..2].try_into().unwrap()),
        43
    );
    assert_eq!(
        u16::from_le_bytes(inner(&moved.packets[2])[..2].try_into().unwrap()),
        35
    );
    assert_eq!(world.player_location(10).unwrap().instance_id, target);
}

#[test]
fn two_players_share_one_public_instance_and_ready_barrier() {
    let mut world = World::new(content(), 1_000);
    let first = world.enter_public(10, 7, pose(1.0), 5).unwrap();
    let second = world.enter_public(11, 7, pose(2.0), 6).unwrap();

    assert_eq!(first.instance_id, second.instance_id);
    assert_eq!(world.instance(7).unwrap().members.len(), 2);
    assert!(!world.mark_zone_ready(10, 7).unwrap());
    assert!(world.mark_zone_ready(11, 7).unwrap());
}

#[test]
fn encounter_child_waits_for_zone_ready_callback() {
    let mut world = World::new(content(), 1_000);
    world.enter_public(10, 7, pose(1.0), 0).unwrap();
    let child = world
        .create_child_instance(7, 7, InstanceKind::Encounter { encounter_id: 501 }, 1)
        .unwrap();
    let entered = world.enter_instance(10, child, pose(2.0), 2).unwrap();

    assert_eq!(entered.instance_id, child);
    assert_eq!(entered.zone_id, 7);
    assert_eq!(
        world.instance(child).unwrap().kind,
        InstanceKind::Encounter { encounter_id: 501 }
    );
    assert!(world.mark_zone_ready(10, child).unwrap());
}

#[test]
fn dungeon_child_is_private_and_expires_after_empty_grace() {
    let mut world = World::new(content(), 100);
    world.enter_public(10, 7, pose(1.0), 0).unwrap();
    let entered = world
        .enter_dungeon(10, 7, "fixture-dungeon", pose(4.0), 10)
        .unwrap();
    let child = world.instance(entered.instance_id).unwrap();

    assert_ne!(child.id, 7);
    assert_eq!(child.parent, Some(7));
    assert_eq!(
        child.kind,
        InstanceKind::Dungeon {
            dungeon_id: "fixture-dungeon".into()
        }
    );
    assert_eq!(child.members.len(), 1);
    assert_eq!(child.npc_spawns.len(), 1);

    assert!(world.leave(10, 20));
    assert!(world.collect_empty_instances(119).is_empty());
    assert_eq!(
        world.collect_empty_instances(120),
        vec![entered.instance_id]
    );
    assert!(world.instance(entered.instance_id).is_none());
    assert!(world.instance(7).is_some());
}

#[test]
fn failed_transfer_keeps_previous_instance_pose_and_membership() {
    let mut world = World::new(content(), 100);
    world.enter_public(10, 7, pose(12.5), 1).unwrap();
    assert!(world.mark_zone_ready(10, 7).unwrap());
    let target = world
        .create_child_instance(7, 0, InstanceKind::House { house_guid: 10 }, 2)
        .unwrap();
    let invalid = WorldPose {
        position: [f32::NAN, 0.0, 0.0, 1.0],
        ..WorldPose::ORIGIN
    };

    assert_eq!(
        world.enter_instance(10, target, invalid, 3),
        Err(WorldError::InvalidPose)
    );
    let location = world.player_location(10).unwrap();
    assert_eq!(location.instance_id, 7);
    assert_eq!(location.pose, pose(12.5));
    assert!(location.ready);
    assert!(world.instance(7).unwrap().members.contains(&10));
    assert!(world.instance(target).unwrap().members.is_empty());
}

fn current_gateway_zone_details(name: &str, sky: &str, zone_id: u32, geometry_id: u32) -> Vec<u8> {
    // Exact current gateway::initial_zone field order, wrapped as an application frame.
    let mut inner = 43u16.to_le_bytes().to_vec();
    inner.extend((name.len() as u32).to_le_bytes());
    inner.extend(name.as_bytes());
    inner.extend(2_i32.to_le_bytes());
    inner.extend([0, 0]);
    inner.extend((sky.len() as u32).to_le_bytes());
    inner.extend(sky.as_bytes());
    inner.push(0);
    inner.extend(zone_id.to_le_bytes());
    inner.extend(geometry_id.to_le_bytes());
    inner.extend([0, 0]);
    let mut packet = vec![5, 0, 1];
    packet.extend((inner.len() as u32).to_le_bytes());
    packet.extend(inner);
    packet
}

#[test]
fn opening_zone_zero_entry_matches_current_zone_details_frame() {
    let mut world = World::new(content(), 1_000);
    let entered = world.enter_public(10, 0, WorldPose::ORIGIN, 0).unwrap();

    assert_eq!(entered.instance_id, 0);
    assert_eq!(
        entered.packets,
        vec![current_gateway_zone_details(
            "Synthetic Opening Zone",
            "",
            0,
            0,
        )]
    );
}

#[test]
fn npc_visibility_loads_content_caps_the_view_and_respects_startup_exclusions() {
    use std::{collections::BTreeMap, fs, path::PathBuf};

    let content_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let zones: serde_json::Value =
        serde_json::from_slice(&fs::read(content_dir.join("zones.json")).unwrap()).unwrap();
    let zone_ids: BTreeMap<_, _> = zones["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|zone| {
            Some((
                zone["name"].as_str()?.to_ascii_lowercase(),
                zone["id"].as_u64()? as u32,
            ))
        })
        .collect();
    let mut files: Vec<_> = fs::read_dir(content_dir.join("npcs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    files.sort();
    let regional_rows: Vec<_> = files
        .iter()
        .flat_map(|path| {
            let document: serde_json::Value =
                serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            document["records"].as_array().unwrap().clone()
        })
        .collect();
    let zone_and_position = |npc: &serde_json::Value| {
        let position: [f32; 3] = npc["position"]
            .as_array()?
            .iter()
            .map(|value| value.as_f64().map(|number| number as f32))
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        let zone_id = npc["zone_id"].as_u64().map(|id| id as u32).or_else(|| {
            npc["zone"]
                .as_str()
                .and_then(|name| zone_ids.get(&name.to_ascii_lowercase()).copied())
        })?;
        Some((zone_id, position))
    };
    let regional_anchors: Vec<_> = regional_rows
        .iter()
        .filter_map(|npc| zone_and_position(npc))
        .collect();
    // Regional actors can also be reconstructed from client bodies. Instance
    // roles, in contrast, never enter the passive open-world index.
    let zone_id = 0;
    let (runtime_guid, position) = regional_rows
        .iter()
        .filter(|npc| npc["placement"] == "legacy_data")
        .find_map(|npc| {
            let (_, position) = zone_and_position(npc)?;
            Some((npc["npc_id"].as_u64()?, position))
        })
        .unwrap();
    let instance_guid = regional_rows.iter()
        .find(|npc| npc["placement"] == "instance" && zone_and_position(npc).is_some())
        .and_then(|npc| npc["npc_id"].as_u64())
        .unwrap();
    let extras: serde_json::Value =
        serde_json::from_slice(&fs::read(content_dir.join("npc_spawns_extra.json")).unwrap())
            .unwrap();
    let (extra_guid, extra_position) = extras["records"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|npc| {
            if !npc["capture_match"].is_null() {
                return None;
            }
            let position: [f32; 3] = npc["position"]
                .as_array()?
                .iter()
                .map(|value| value.as_f64().map(|number| number as f32))
                .collect::<Option<Vec<_>>>()?
                .try_into()
                .ok()?;
            Some((npc["spawn_guid"].as_u64()?, position))
        })
        .unwrap();
    let extra_zone = zone_id;
    let _ = &regional_anchors;

    let mut visibility = world::NpcVisibility::load(&content_dir).unwrap();
    assert_eq!(visibility.content_key(runtime_guid), Some(runtime_guid));
    assert_eq!(visibility.content_key(instance_guid), None);
    // Magetech has an actual client body even though the position is reconstructed.
    assert_eq!(visibility.content_key(9_600_000_400), Some(9_600_000_400));
    let teleport_targets = visibility.teleport_targets(zone_id);
    assert!(
        teleport_targets
            .iter()
            .any(|target| { target.guid == 9000000189 && target.name == "Samantha" })
    );
    assert!(
        teleport_targets
            .iter()
            .any(|target| { target.guid == 100000001308 && target.name == "Gus Galewind" })
    );
    assert!(
        !teleport_targets
            .iter()
            .any(|target| target.guid == instance_guid)
    );
    let packets = visibility.update(zone_id, position).unwrap();
    let additions: Vec<_> = packets
        .iter()
        .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
        .map(|packet| startup_world::parse_add_npc(packet).unwrap())
        .collect();
    assert!(!additions.is_empty());
    assert!(additions.len() <= 64);
    assert!(additions.iter().any(|npc| npc.actor_id == runtime_guid));
    assert_eq!(
        additions
            .iter()
            .map(|npc| npc.actor_id)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        additions.len()
    );

    let extra_packets = visibility.update(extra_zone, extra_position).unwrap();
    assert!(extra_packets.iter().any(|packet| {
        packet.starts_with(&[35, 0, 2, 0])
            && startup_world::parse_add_npc(packet).is_ok_and(|npc| npc.actor_id == extra_guid)
    }));
    let unrenderable: Vec<_> = extras["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|npc| npc["model_file_name"].as_str().is_some_and(world::missing_npc_base))
        .map(|npc| {
            let position: [f32; 3] = npc["position"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_f64().unwrap() as f32)
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            (npc["spawn_guid"].as_u64().unwrap(), position)
        })
        .collect();
    for (guid, position) in unrenderable {
        assert!(visibility.authored_spawn(guid).is_none(), "missing base: {guid}");
        let nearby = visibility.update(zone_id, position).unwrap();
        assert!(!nearby.iter().any(|packet| {
            packet.starts_with(&[35, 0, 2, 0])
                && startup_world::parse_add_npc(packet).is_ok_and(|npc| npc.actor_id == guid)
        }));
    }

    visibility.exclude_actor_guids([runtime_guid]);
    assert_eq!(visibility.content_key(runtime_guid), None);
    assert!(
        !visibility
            .teleport_targets(zone_id)
            .iter()
            .any(|target| target.guid == runtime_guid)
    );
    let after_exclusion = visibility.update(zone_id, position).unwrap();
    assert!(!after_exclusion.iter().any(|packet| {
        packet.starts_with(&[35, 0, 2, 0])
            && startup_world::parse_add_npc(packet).is_ok_and(|npc| npc.actor_id == runtime_guid)
    }));
}

#[test]
fn zone_less_legacy_regional_npcs_spawn_in_the_open_world_and_teleport_index() {
    const ROOSEY_ID: u64 = 9_500_000_255;
    // T698 placed two more zone-less rows (Petal Oceanmist, Starlight) from
    // their reference spawns, so the open-world index grows from 50 to 52.
    const ZONE_LESS: usize = 52;
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let npc_dir = content_dir.join("npcs");
    let mut zone_less_ids = Vec::new();
    let mut roosey_position = None;
    for entry in std::fs::read_dir(&npc_dir).unwrap() {
        let file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(entry.unwrap().path()).unwrap()).unwrap();
        for npc in file["records"].as_array().unwrap() {
            if npc["placement"] == "legacy_data"
                && npc["zone"].is_null()
                && npc["zone_id"].is_null()
            {
                zone_less_ids.push(npc["npc_id"].as_u64().unwrap());
            }
            if npc["npc_id"].as_u64() == Some(ROOSEY_ID) {
                roosey_position =
                    Some(serde_json::from_value::<[f32; 3]>(npc["position"].clone()).unwrap());
            }
        }
    }
    assert_eq!(zone_less_ids.len(), ZONE_LESS);

    let mut visibility = world::NpcVisibility::load(&content_dir).unwrap();
    let targets = visibility.teleport_targets(0);
    assert_eq!(
        zone_less_ids
            .iter()
            .filter(|id| targets.iter().any(|target| target.guid == **id))
            .count(),
        ZONE_LESS
    );
    let roosey = targets
        .iter()
        .find(|target| target.guid == ROOSEY_ID)
        .unwrap();
    assert_eq!(Some(roosey.position), roosey_position);

    let packets = visibility.update(0, roosey.position).unwrap();
    assert!(packets.iter().any(|packet| {
        packet.starts_with(&[35, 0, 2, 0])
            && startup_world::parse_add_npc(packet).is_ok_and(|spawn| spawn.actor_id == ROOSEY_ID)
    }));
}

/// T508: a minimal content tree whose only extras rows are `rows` (one regional anchor).
fn extras_content(tag: &str, rows: serde_json::Value) -> std::path::PathBuf {
    use serde_json::json;
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("t508-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("npcs")).unwrap();
    let write = |name: &str, value: serde_json::Value| {
        std::fs::write(dir.join(name), serde_json::to_vec(&value).unwrap()).unwrap()
    };
    write("zones.json", json!({"records": []}));
    write(
        "npcs/anchor.json",
        json!({"records": [{"npc_id": 1, "position": [0.0, 0.0, 0.0]}]}),
    );
    write("npc_spawns_extra.json", json!({"records": rows}));
    dir
}

fn extra_row(guid: u64, fields: serde_json::Value) -> serde_json::Value {
    let mut row = serde_json::json!({
        "spawn_guid": guid, "model_id": 32, "position": [1.0, 0.0, 1.0], "heading": 0.5,
    });
    row.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    row
}

/// The AddNpc a loaded content dir sends for `guid` when a player stands at `position`.
fn add_npc_at(dir: &Path, guid: u64, position: [f32; 3]) -> startup_world::NpcSpawn {
    let mut visibility = world::NpcVisibility::load(dir).unwrap();
    visibility
        .update(0, position)
        .unwrap()
        .iter()
        .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
        .filter_map(|packet| startup_world::parse_add_npc(packet).ok())
        .find(|npc| npc.actor_id == guid)
        .unwrap_or_else(|| panic!("{guid} is not drawn"))
}

fn add_npc_of(dir: &Path, guid: u64) -> startup_world::NpcSpawn {
    add_npc_at(dir, guid, [1.0, 0.0, 1.0])
}

#[test]
fn quest_speakers_reject_ambiguous_or_reserved_bodies() {
    use serde_json::json;
    let speaker = extra_row(11, json!({"content_key": 1}));
    for (tag, other) in [
        ("two-speakers", extra_row(12, json!({"content_key": 1}))),
        ("two-keys", extra_row(11, json!({"content_key": 2}))),
        ("scenery", extra_row(11, json!({}))),
        ("shadow-key", extra_row(1, json!({}))),
        ("preview", extra_row(12, json!({"content_key": 2, "dungeon_preview": true}))),
        ("box", extra_row(12, json!({"content_key": 2, "boombox_item_id": 7}))),
    ] {
        let dir = extras_content(tag, json!([other, speaker]));
        let error = world::NpcVisibility::load(&dir).err().expect(tag);
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData, "{tag}");
    }
}

#[test]
fn only_a_drawn_extra_replaces_a_reconstructed_quest_speaker() {
    use serde_json::json;
    let speaker = extra_row(11, json!({"content_key": 1}));
    let captured = extra_row(12, json!({"content_key": 1, "capture_match": {}}));
    for (tag, placement, rows, expected) in [
        ("captured", "poi_anchor", json!([captured]), Some(1)),
        ("replacement", "poi_anchor", json!([captured, speaker]), Some(11)),
        ("legacy-conflict", "legacy_data", json!([speaker]), None),
    ] {
        let dir = extras_content(tag, rows);
        let anchor = json!({"records": [{
            "npc_id": 1, "placement": placement, "name_string_id": 77,
            "model_id": 32, "position": [0.0, 0.0, 0.0]
        }]});
        std::fs::write(dir.join("npcs/anchor.json"), anchor.to_string()).unwrap();
        let loaded = world::NpcVisibility::load(&dir);
        let Some(actor) = expected else {
            assert_eq!(loaded.err().unwrap().kind(), std::io::ErrorKind::InvalidData);
            continue;
        };
        let mut view = loaded.unwrap();
        let packets = view.update(0, [0.0; 3]).unwrap();
        let mut bodies = packets.iter().filter_map(|p| startup_world::parse_add_npc(p).ok());
        assert_eq!(bodies.next().unwrap().actor_id, actor);
        assert!(bodies.next().is_none());
        assert_eq!(view.content_key(actor), Some(1));
    }
}

#[test]
fn regional_tint_reaches_add_npc_and_rejects_invalid_aliases() {
    use serde_json::json;
    let dir = extras_content("regional-tint", json!([]));
    let write = |tint: &str| {
        let rows = json!({"records": [{
            "npc_id": 1, "placement": "poi_anchor", "name_string_id": 77,
            "model_id": 41, "position": [0.0, 0.0, 0.0],
            "texture_alias": "01", "tint_alias": tint
        }]});
        std::fs::write(dir.join("npcs/anchor.json"), rows.to_string()).unwrap();
    };
    write("mahogany");
    let shown = add_npc_of(&dir, 1);
    assert_eq!(shown.texture_alias, "01");
    assert_eq!(shown.tint_alias, "mahogany");
    for tint in ["bad\u{7}tint", &"a".repeat(121)] {
        write(tint);
        let error = world::NpcVisibility::load(&dir).err().unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }
}

#[test]
fn extra_spawn_display_fields_reach_add_npc_and_plain_rows_keep_the_template() {
    use serde_json::json;
    let dir = extras_content(
        "fields",
        json!([
            extra_row(
                11,
                json!({"texture_alias": "skullz_mohawkthug", "tint_alias": "mahogany",
                       "sub_text_name_string_id": 38093, "scale": 1.2})
            ),
            extra_row(12, json!({})),
        ]),
    );
    let shown = add_npc_of(&dir, 11);
    assert_eq!(shown.texture_alias, "skullz_mohawkthug");
    assert_eq!(shown.tint_alias, "mahogany");
    assert_eq!(shown.sub_text_name_string_id, 38093);
    assert_eq!(shown.scale, 1.2);

    // Regression canary: a row without the fields is the template, and the display row
    // differs from it in those four fields only.
    let mut plain = add_npc_of(&dir, 12);
    assert_eq!(plain.texture_alias, "");
    assert_eq!(plain.tint_alias, "");
    assert_eq!(plain.sub_text_name_string_id, -1);
    assert_eq!(plain.scale, 1.0);
    plain.actor_id = 11;
    plain.texture_alias = shown.texture_alias.clone();
    plain.tint_alias = shown.tint_alias.clone();
    plain.sub_text_name_string_id = shown.sub_text_name_string_id;
    plain.scale = shown.scale;
    assert_eq!(plain, shown);
}

#[test]
fn extra_spawn_display_fields_out_of_bounds_refuse_the_load() {
    use serde_json::json;
    let long = "a".repeat(121);
    let cases = [
        json!({"texture_alias": long}),
        json!({"tint_alias": "bad\u{7}tint"}),
        json!({"scale": 0.05}),
        json!({"scale": 10.5}),
        json!({"sub_text_name_string_id": 0}),
        json!({"composite_effect_id": -1}),
        json!({"sub_text_name_string_id": -3}),
        json!({"notifications": [{"image_id": 0, "name_id": 1}]}),
        json!({"notifications": [{"image_id": 3, "name_id": 1, "kind": 999}]}),
    ];
    for (index, fields) in cases.into_iter().enumerate() {
        let dir = extras_content(
            &format!("bad{index}"),
            json!([extra_row(21, json!({})), extra_row(22, fields)]),
        );
        let error = world::NpcVisibility::load(&dir).err().unwrap();
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::InvalidData,
            "case {index}"
        );
        assert!(error.to_string().contains("22"), "case {index}: {error}");
    }
    // The longest alias the rule allows still loads.
    let dir = extras_content(
        "edge",
        json!([extra_row(23, json!({"texture_alias": "a".repeat(120)}))]),
    );
    assert_eq!(add_npc_of(&dir, 23).texture_alias.len(), 120);
}

#[test]
fn briar_patch_approach_shows_sven_not_the_interior_escort() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let mut visibility = world::NpcVisibility::load(&dir).unwrap();
    let packets = visibility.update(0, [-407.6, -54.72, 2094.95]).unwrap();
    let actors: Vec<_> = packets.iter()
        .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
        .map(|packet| startup_world::parse_add_npc(packet).unwrap().actor_id)
        .collect();
    assert!(actors.contains(&9_000_000_209), "Sven is outside the gate");
    assert!(!actors.contains(&9_500_000_121), "Dewybloom intercepted the gate prompt");
}

#[test]
fn the_sealed_vault_has_one_gold_chest_and_non_interactive_mist() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let cave = [-1317.82, -38.8358, 309.27];
    let chest = add_npc_at(&dir, 9_500_001_012, cave);
    assert_eq!((chest.model_id, chest.name_string_id), (151, 5091));
    assert_eq!(chest.texture_alias, "Default3");
    assert_eq!(chest.is_interactable, 1);
    let mist = add_npc_at(&dir, 100_000_033_331, cave);
    assert_eq!((mist.model_id, mist.composite_effect_id), (271, 16564));
    assert_eq!((mist.hide_nameplate, mist.is_interactable, mist.interact_range), (1, 0, 0));
}

#[test]
fn shipped_extra_spawns_carry_legacy_skins_and_sanctuary_subtitles() {
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let extras = json::read(&content_dir.join("npc_spawns_extra.json"));
    let rows = extras["records"].as_array().unwrap();
    // The book is a single tinted body. Loading its empty equipment group fails on PC.
    let book = add_npc_at(&content_dir, 100_000_021_880, [-1378.988, -23.968, 398.86]);
    assert_eq!(book.model_id, 797);
    assert_eq!(book.texture_alias, "Default0");
    assert_eq!(book.tint_alias, "brown");

    // (spawn guid, texture alias, sub text id): a Legacy skullz thug (Npcs.json Id 3738),
    // Bezzle the banker and Felipe the postman (Sanctuary-main Ids 33349, 33390).
    for (guid, alias, sub_text) in [
        (100_000_003_965_u64, "skullz_mohawkthug", -1),
        (9_500_000_450, "Banker", 441_416),
        (9_000_000_086, "", 24_621),
    ] {
        let position: [f32; 3] = serde_json::from_value(
            rows.iter().find(|row| row["spawn_guid"] == guid).unwrap()["position"].clone(),
        )
        .unwrap();
        let npc = add_npc_at(&content_dir, guid, position);
        assert_eq!(npc.texture_alias, alias, "{guid}");
        assert_eq!(npc.sub_text_name_string_id, sub_text, "{guid}");
    }
    assert!(
        rows.iter()
            .filter(|row| row["texture_alias"] == "skullz_mohawkthug")
            .count()
            >= 58
    );
}

/// T899: the packets a player at the extras' shared spot is sent, with a presentation table.
fn drawn_with_presentation(
    tag: &str,
    table: serde_json::Value,
    rows: serde_json::Value,
) -> Vec<Vec<u8>> {
    let dir = extras_content(tag, rows);
    json::write_pretty(&dir.join("npc_presentation.json"), &table);
    world::NpcVisibility::load(&dir)
        .unwrap()
        .update(0, [1.0, 0.0, 1.0])
        .unwrap()
}

#[test]
fn presentation_rows_reach_the_draw_after_the_spawn_and_never_override_the_npc_row() {
    use quest_marker_packets::{cursors, markers};
    use serde_json::json;
    let table = json!({"records": [{
        "name_string_id": 7001, "cursor_id": 17, "sub_text_name_string_id": 36, "disposition": 0,
        "notifications": [{"kind": 1, "image_id": 12, "state": 1, "name_id": 7001, "subtext_id": 36}]
    }]});
    let packets = drawn_with_presentation(
        "presentation",
        table,
        json!([
            extra_row(31, json!({"name_string_id": 7001})),
            // The row's own line under the name and its own notification win.
            extra_row(
                32,
                json!({"name_string_id": 7001, "sub_text_name_string_id": 38093,
                       "notifications": [{"kind": 6, "image_id": 3, "name_id": 7001}]})
            ),
            extra_row(33, json!({"name_string_id": 7002})),
        ]),
    );
    let spawns: Vec<_> = packets
        .iter()
        .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
        .map(|packet| startup_world::parse_add_npc(packet).unwrap())
        .collect();
    let spawn = |guid| spawns.iter().find(|npc| npc.actor_id == guid).unwrap();
    assert_eq!(
        (spawn(31).sub_text_name_string_id, spawn(31).disposition),
        (36, 0)
    );
    assert_eq!(spawn(32).sub_text_name_string_id, 38093);
    assert_eq!(
        (spawn(33).sub_text_name_string_id, spawn(33).disposition),
        (-1, 1)
    );

    let (shown, _) = markers(&packets);
    let rows_of = |guid| {
        shown
            .iter()
            .filter(move |row| row.guid == guid)
            .collect::<Vec<_>>()
    };
    let shop = rows_of(31);
    assert_eq!((shop[0].kind, shop[0].image, shop[0].state), (1, 12, 1));
    assert_eq!(rows_of(32).len(), 1);
    assert_eq!(rows_of(32)[0].kind, 6);
    assert!(rows_of(33).is_empty());
    assert_eq!(
        cursors(&packets),
        [(31, Some(17), false), (32, Some(17), false)]
    );
    // The cursor follows its actor's spawn and notifications, never precedes them.
    let at = |prefix: &[u8], guid: u64| {
        packets.iter().position(|packet| {
            packet.starts_with(prefix) && packet.windows(8).any(|w| w == guid.to_le_bytes())
        })
    };
    assert!(at(&[35, 0, 2, 0], 31) < at(&[35, 0, 10, 0], 31));
    assert!(at(&[35, 0, 10, 0], 31) < at(&[35, 0, 12, 0], 31));
}

#[test]
fn an_absent_presentation_file_changes_nothing_and_a_bad_row_refuses_the_load() {
    use serde_json::json;
    let rows = json!([extra_row(41, json!({"name_string_id": 7001}))]);
    let dir = extras_content("presentation-absent", rows.clone());
    let packets = world::NpcVisibility::load(&dir)
        .unwrap()
        .update(0, [1.0, 0.0, 1.0])
        .unwrap();
    assert!(quest_marker_packets::cursors(&packets).is_empty());
    assert_eq!(
        add_npc_of(&dir, 41).sub_text_name_string_id,
        -1,
        "no table, no line"
    );

    for (index, bad) in [
        json!({"name_string_id": 7001, "cursor_id": 200}),
        // Image 0 is a row this table may hold (the original's warpstone row); below it is not.
        json!({"name_string_id": 7001, "notifications": [{"image_id": -1, "name_id": 1}]}),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = extras_content(&format!("presentation-bad{index}"), rows.clone());
        json::write_pretty(
            &dir.join("npc_presentation.json"),
            &json!({"records": [bad]}),
        );
        let error = world::NpcVisibility::load(&dir).err().unwrap();
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::InvalidData,
            "case {index}"
        );
        assert!(error.to_string().contains("7001"), "case {index}: {error}");
    }
}

#[test]
fn merchant_and_mechanic_signs_match_the_actor_and_do_not_stack() {
    use quest_marker_packets::{cursors, markers, spawn_index};
    let table = world::NpcVisibility::load(&npc_visibility::content_dir()).unwrap();
    for (guid, name, title, image, cursor) in [
        (9_500_000_700, 382907, 3227, 12, 17),    // Liza
        (100_000_001_783, 139449, 3227, 12, 17),  // Winnie
        (9_500_000_588, 45826, 15717, 12, 17),    // Heddy Heathcliff
        (9_500_000_660, 5102424, 2923, 12, 17),   // Clavin
        (9_500_000_653, 90246, 3227, 12, 17),     // Baily
        (9_500_000_708, 90244, 961, 12, 17),      // Perci beside Baily
        (100_000_002_392, 382926, 3227, 12, 17),  // Kenny
        (100_000_001_944, 116044, -1, 12, 17),    // Amai
        (9_500_000_638, 403366, 401095, 202, 17), // Trevor
        (9_000_000_008, 401325, 401095, 202, 17), // Andrea
        (100_000_003_022, 401323, 401095, 202, 5), // Big Paulie
        (100_000_003_006, 401324, 401095, 202, 5), // Bunsen at the tire stack
        (100_000_002_681, 5102702, 5102703, 12, 17), // Click
        (100_000_002_984, 5102702, 5102703, 12, 17),
        (100_000_003_023, 5102702, 5102703, 12, 17),
        (9_000_000_048, 5102704, 5102705, 12, 17), // Clack, not a repair guy
        (100_000_001_981, 5102704, 5102705, 12, 17),
        (100_000_003_008, 5102704, 5102705, 12, 17),
        (100_000_003_024, 5102704, 5102705, 12, 17),
        (100_000_003_040, 5102704, 5102705, 12, 17),
        (100_000_003_061, 401319, 401095, 202, 5), // Duncan
    ] {
        let (_, actor) = table.drawn_spawns()
            .find(|(zone, npc)| *zone == 0 && npc.actor_id == guid).unwrap();
        let packets = table.clone().update(0, actor.position[..3].try_into().unwrap()).unwrap();
        let index = spawn_index(&packets, guid).unwrap();
        let spawn = startup_world::parse_add_npc(&packets[index]).unwrap();
        assert_eq!((spawn.name_string_id, spawn.sub_text_name_string_id, spawn.hide_nameplate),
                   (name, title, 0), "{guid}");
        match name {
            5102702 => assert_eq!(spawn.model_id, 4614),
            5102704 => assert_eq!(spawn.model_id, 4615),
            _ => {}
        }
        let (shown, _) = markers(&packets);
        let mut mine = shown.iter().filter(|m| m.guid == guid);
        let sign = mine.next().unwrap();
        assert!(sign.index > index && mine.next().is_none(), "{guid}");
        assert_eq!((sign.kind, sign.image, sign.name, sign.subtext),
                   (1, image, name, title.max(0)), "{guid}");
        assert!(cursors(&packets).contains(&(guid, Some(cursor), false)), "{guid}");
    }
}

#[test]
fn shipped_npcs_with_a_presentation_row_are_drawn_with_it() {
    use quest_marker_packets::{cursors, markers};
    use serde_json::Value;
    let content_dir = npc_visibility::content_dir();
    let stocked = osfr_tools::npc_interaction::stocked_vendor_ids(&content_dir).unwrap();
    let table = json::read(&content_dir.join("npc_presentation.json"));
    let table = table["records"].as_array().unwrap();
    assert!(table.len() >= 100, "the Sanctuary rows for our name ids");
    let extras = json::read(&content_dir.join("npc_spawns_extra.json"));
    let extras = extras["records"].as_array().unwrap();
    // One drawn extra for each kind of row: a shop marker, a red name, a line under the name.
    let wanted: [(&str, fn(&Value) -> bool); 3] = [
        ("shop marker", |row| {
            row["notifications"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|n| n["kind"] == 1))
                && !row["cursor_id"].is_null()
        }),
        ("hostile name", |row| row["disposition"] == 0),
        ("line under the name", |row| {
            !row["sub_text_name_string_id"].is_null()
        }),
    ];
    for (what, pick) in wanted {
        let (row, extra) = table
            .iter()
            .filter(|row| pick(row))
            .find_map(|row| {
                let extra = extras.iter().find(|extra| {
                    extra["name_string_id"] == row["name_string_id"]
                        && extra["capture_match"].is_null()
                        && extra["notifications"].is_null()
                        && extra["sub_text_name_string_id"].is_null()
                })?;
                Some((row, extra))
            })
            .unwrap_or_else(|| panic!("no drawn extra for a {what} row"));
        let guid = extra["spawn_guid"].as_u64().unwrap();
        let position: [f32; 3] = serde_json::from_value(extra["position"].clone()).unwrap();
        let packets = world::NpcVisibility::load(&content_dir)
            .unwrap()
            .update(0, position)
            .unwrap();
        let spawn = packets
            .iter()
            .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
            .filter_map(|packet| startup_world::parse_add_npc(packet).ok())
            .find(|npc| npc.actor_id == guid)
            .unwrap_or_else(|| panic!("{what}: {guid} is not drawn"));
        if let Some(sub_text) = row["sub_text_name_string_id"].as_i64() {
            assert_eq!(i64::from(spawn.sub_text_name_string_id), sub_text, "{what}");
        }
        if let Some(disposition) = row["disposition"].as_i64() {
            assert_eq!(i64::from(spawn.disposition), disposition, "{what}");
        }
        let (shown, _) = markers(&packets);
        let mine: Vec<_> = shown.iter().filter(|marker| marker.guid == guid).collect();
        let expected = row["notifications"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        // Stocked shops can supply only a subtitle; the world fills the coin and use cursor.
        let shop = stocked.contains(&extra["content_key"].as_u64().unwrap_or(guid));
        if shop && expected.is_empty() {
            assert_eq!(mine.len(), 1, "{what}");
            let coin = mine[0];
            assert_eq!((coin.kind, coin.image), (1, 12), "{what}");
            assert_eq!(coin.name, spawn.name_string_id, "{what}");
            assert_eq!(coin.subtext, spawn.sub_text_name_string_id.max(0), "{what}");
        } else {
            assert_eq!(mine.len(), expected.len(), "{what}");
        }
        for (marker, row) in mine.iter().zip(expected) {
            assert_eq!(
                i64::from(marker.kind),
                row["kind"].as_i64().unwrap(),
                "{what}"
            );
            assert!(
                marker.image > 0,
                "{what}: the client skips an image key of 0"
            );
        }
        let cursor = cursors(&packets).into_iter().find(|entry| entry.0 == guid);
        assert_eq!(
            cursor.map(|entry| entry.1),
            row["cursor_id"].as_u64().or(shop.then_some(17)).map(|id| Some(id as u8)),
            "{what}"
        );
    }
}
