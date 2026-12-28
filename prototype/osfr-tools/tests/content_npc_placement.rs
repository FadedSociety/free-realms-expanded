#![allow(dead_code)]

use osfr_tools::content;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(
        &fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display())),
    )
    .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn number(value: &Value, owner: &str) -> f64 {
    let number = value
        .as_f64()
        .unwrap_or_else(|| panic!("{owner}: expected a numeric transform component"));
    assert!(
        number.is_finite(),
        "{owner}: transform component is not finite"
    );
    number
}

#[test]
fn regional_npcs_have_unique_sourced_placements_and_captures_match_exactly() {
    assert_eq!(content::SCHEMA_VERSION, 1);
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let data_root = crate_root.join("data/content/npcs");
    let project_root = crate_root.parent().unwrap().parent().unwrap();
    let lab_root = project_root.parent().unwrap().join("lab");
    let capture = read_json(&lab_root.join("content/startup-snapshot/startup.json"));
    let captures = capture["world"]["npc_spawns"].as_array().unwrap();

    let mut files: Vec<PathBuf> = fs::read_dir(&data_root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .collect();
    files.sort();

    // T470: a `reference_data` row is drawn by the extras row that shares its position.
    let extras = read_json(&data_root.parent().unwrap().join("npc_spawns_extra.json"));
    let extras = extras["records"].as_array().unwrap();
    let world = osfr_tools::world::NpcVisibility::load(data_root.parent().unwrap()).unwrap();

    let mut positions = HashSet::new();
    let mut counts = BTreeMap::<String, usize>::new();
    let mut npc_count = 0usize;
    for file in files {
        let document = read_json(&file);
        for npc in document["records"].as_array().unwrap() {
            npc_count += 1;
            let name = npc["name"].as_str().unwrap_or("unnamed");
            let owner = format!("{} ({name})", npc["npc_id"]);
            let placement = npc["placement"]
                .as_str()
                .unwrap_or_else(|| panic!("{owner}: missing placement classification"));
            let source = npc["placement_source"]
                .as_str()
                .unwrap_or_else(|| panic!("{owner}: missing placement source"));
            assert!(!source.trim().is_empty(), "{owner}: empty placement source");
            assert!(
                npc["placement_confidence"]
                    .as_str()
                    .is_some_and(|confidence| !confidence.trim().is_empty()),
                "{owner}: missing placement confidence"
            );
            assert!(
                matches!(
                    placement,
                    "captured"
                        | "live_capture"
                        | "legacy_data"
                        | "reference_data"
                        | "client_object"
                        | "video_index"
                        | "poi_anchor"
                        | "unanchored"
                        | "house_lot"
                        | "instance"
                ),
                "{owner}: unknown placement class {placement:?}"
            );
            if placement == "instance" {
                // L1237: inside a dungeon by the row's own evidence, never drawn in the world.
                assert_eq!(source, "instance_interior", "{owner}: unexpected source");
                assert!(
                    (npc["location_evidence"].as_array()).is_some_and(|rows| !rows.is_empty()),
                    "{owner}: an instance row cites where it lives"
                );
            }
            if placement == "house_lot" {
                // P-housing: an NPC inside a player's lot (Farmer Chug on the Wilds Farm). It is
                // drawn only in that lot's scene, so it must name an enterable lot and stand in
                // the lot's build box, where the client lets a player walk.
                assert_eq!(
                    source, "reconstructed_house_lot_spawn",
                    "{owner}: unexpected source"
                );
                let zone = npc["house_zone_id"]
                    .as_u64()
                    .unwrap_or_else(|| panic!("{owner}: house_lot row needs house_zone_id"));
                let houses = read_json(&data_root.parent().unwrap().join("houses.json"));
                let lot = (houses["lots"].as_array().unwrap().iter())
                    .find(|lot| lot["zone_id"].as_u64() == Some(zone))
                    .unwrap_or_else(|| panic!("{owner}: no lot has zone {zone}"));
                assert_eq!(
                    lot["enabled"].as_bool(),
                    Some(true),
                    "{owner}: lot {zone} is not enterable"
                );
                let xyz: Vec<f64> = (npc["position"].as_array().unwrap().iter())
                    .map(|value| value.as_f64().unwrap())
                    .collect();
                let inside = (lot["build_areas"].as_array().unwrap().iter()).any(|area| {
                    let b: Vec<f64> = (area.as_array().unwrap().iter())
                        .map(|value| value.as_f64().unwrap())
                        .collect();
                    (0..3).all(|axis| b[axis] <= xyz[axis] && xyz[axis] <= b[axis + 3])
                });
                assert!(inside, "{owner}: stands outside lot {zone}'s build box");
            }
            if placement == "video_index" {
                // T878: a position solved from the video archive; the tag carries the counts.
                assert_eq!(source, "video_archive_index", "{owner}: unexpected source");
                assert!(
                    npc["placement_candidates"]
                        .as_array()
                        .is_some_and(Vec::is_empty),
                    "{owner}: video row has POI candidates"
                );
                assert!(
                    npc["field_sources"]["position"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|tag| tag["kind"] == "video"
                            && tag["evidence"]
                                .as_str()
                                .is_some_and(|text| text.contains("placement index (2026-10-29)"))),
                    "{owner}: position lacks the video index tag"
                );
                // T883: a moved NPC the client draws keeps its extras body on the row's spot,
                // because clicks are range-checked against the row.
                for body in extras
                    .iter()
                    .filter(|row| row["content_key"] == npc["npc_id"])
                {
                    assert_eq!(
                        body["position"], npc["position"],
                        "{owner}: extras body is not at the video-index position"
                    );
                }
            }
            if placement == "live_capture" {
                // L096: a spot the live server's own spawn stood at (the community captures); its
                // extras body stands there too, since clicks are range-checked against the row.
                assert_eq!(source, "live_capture_spawn", "{owner}: unexpected source");
                assert!(
                    npc["placement_candidates"]
                        .as_array()
                        .is_some_and(Vec::is_empty),
                    "{owner}: live capture row has candidates"
                );
                assert!(
                    npc["field_sources"]["position"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|tag| tag["kind"] == "client"
                            && tag["evidence"]
                                .as_str()
                                .is_some_and(|text| text.contains("community captures"))),
                    "{owner}: position lacks the live capture tag"
                );
                let bodies: Vec<_> = extras
                    .iter()
                    .filter(|row| row["content_key"] == npc["npc_id"])
                    .collect();
                assert_eq!(bodies.len(), 1, "{owner}: needs exactly one extras body");
                assert_eq!(
                    bodies[0]["position"], npc["position"],
                    "{owner}: body moved"
                );
            }
            if placement == "unanchored" {
                assert!(
                    matches!(
                        source,
                        "reconstructed_zone_center" | "reconstructed_unanchored_default"
                    ),
                    "{owner}: unanchored placement has unexpected source {source:?}"
                );
            }
            let confidence = npc["placement_confidence"].as_str().unwrap();
            let candidates = npc["placement_candidates"]
                .as_array()
                .unwrap_or_else(|| panic!("{owner}: missing placement candidates"));
            if placement == "poi_anchor" {
                assert!(
                    !candidates.is_empty(),
                    "{owner}: POI anchor has no candidates"
                );
                if candidates.len() > 1 {
                    assert_eq!(
                        confidence, "low",
                        "{owner}: ambiguous POI match must be low confidence"
                    );
                }
                assert_eq!(source, "reconstructed_poi_name_match");
                for pair in candidates.windows(2) {
                    let left_score = pair[0]["match_score"].as_u64().unwrap();
                    let right_score = pair[1]["match_score"].as_u64().unwrap();
                    let left_id = pair[0]["poi_id"].as_u64().unwrap();
                    let right_id = pair[1]["poi_id"].as_u64().unwrap();
                    assert!(
                        left_score > right_score
                            || (left_score == right_score && left_id < right_id),
                        "{owner}: POI candidates are not sorted by score then id"
                    );
                }
            }
            if placement == "legacy_data" {
                assert_eq!(
                    source, "legacy_data_spawn",
                    "{owner}: unexpected Legacy source"
                );
                assert!(
                    candidates.is_empty(),
                    "{owner}: Legacy placement has POI candidates"
                );
                assert!(
                    npc["model_id"].as_u64().is_some(),
                    "{owner}: missing Legacy model id"
                );
                assert!(
                    npc["heading"].as_f64().is_some(),
                    "{owner}: missing Legacy heading"
                );
            }

            let position = npc["position"]
                .as_array()
                .unwrap_or_else(|| panic!("{owner}: missing xyz position"));
            assert_eq!(position.len(), 3, "{owner}: expected xyz position");
            let xyz = [
                number(&position[0], &owner),
                number(&position[1], &owner),
                number(&position[2], &owner),
            ];
            // L932: a `client_object` row stands on a client terrain object (the Snowhill soccer
            // gates); it cites that object instead of a Sanctuary-main spawn.
            let (spawn_source, tag_kind, tag_text) = match placement {
                "client_object" => ("client_terrain_object", "client", "terrain object"),
                _ => ("reference_spawn", "reference", "Sanctuary-main-20261019@10f129e"),
            };
            if placement == "reference_data" || placement == "client_object" {
                // Compare interaction range with the actual drawn body, whether
                // the model is on this row or bound through an extra.
                assert_eq!(source, spawn_source, "{owner}: unexpected source");
                assert!(
                    candidates.is_empty(),
                    "{owner}: reference row has candidates"
                );
                assert!(
                    npc["heading"].as_f64().is_some_and(f64::is_finite),
                    "{owner}: reference row needs a finite heading"
                );
                assert!(
                    npc["field_sources"]["position"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|tag| tag["kind"] == tag_kind
                            && tag["evidence"]
                                .as_str()
                                .is_some_and(|text| text.contains(tag_text))),
                    "{owner}: position lacks its {tag_kind} tag naming {tag_text}"
                );
                let bodies: Vec<_> = extras
                    .iter()
                    .filter(|row| row["content_key"] == npc["npc_id"])
                    .collect();
                let key = npc["npc_id"].as_u64().unwrap();
                let guid = match bodies.as_slice() {
                    [] if placement == "client_object" => key,
                    [body] => body["spawn_guid"].as_u64().unwrap(),
                    _ => panic!("{owner}: ambiguous or missing body"),
                };
                let mut drawn = world.drawn_spawns().filter(|(_, s)| s.actor_id == guid);
                let (zone, spawn) = drawn.next().unwrap_or_else(|| panic!("{owner}: missing {guid}"));
                if let Some(hole) = npc["fishing_zone_id"].as_u64() {
                    let spots = read_json(&data_root.parent().unwrap().join("fishing_spots.json"));
                    assert_eq!(u64::from(zone), hole, "{owner}: body in wrong scene");
                    assert!(spots["spots"].as_array().unwrap().iter().any(|s| {
                        s["scene"]["zone_id"] == hole && s["scene"]["client_scene_cached"] == true
                    }), "{owner}: no accessible fishing scene");
                }
                assert!(drawn.next().is_none(), "{owner}: duplicate {guid}");
                assert_eq!(world.content_key(guid), Some(key), "{owner}: wrong click target");
                for axis in 0..3 {
                    assert!(
                        (f64::from(spawn.position[axis]) - xyz[axis]).abs() <= 1e-3,
                        "{owner}: drawn body differs from the interaction row on axis {axis}"
                    );
                }
            }
            if source.starts_with("reconstructed_") {
                let key = xyz.map(|value| if value == 0.0 { 0 } else { value.to_bits() });
                assert!(
                    positions.insert(key),
                    "{owner}: reconstructed position duplicates another NPC"
                );
            }
            *counts.entry(source.to_owned()).or_default() += 1;

            if let Some(capture_match) = npc["capture_match"].as_object() {
                let actor_id = capture_match["actor_id"].as_u64().unwrap();
                let captured = captures
                    .iter()
                    .find(|captured| captured["actor_id"].as_u64() == Some(actor_id))
                    .unwrap_or_else(|| panic!("{owner}: capture actor {actor_id} is absent"));
                assert_eq!(placement, "captured", "{owner}: capture not marked exact");
                let captured_position = captured["position"].as_array().unwrap();
                for axis in 0..3 {
                    assert_eq!(
                        number(&position[axis], &owner),
                        number(&captured_position[axis], &owner),
                        "{owner}: captured position axis {axis} differs"
                    );
                }
                assert_eq!(
                    npc["position_w"].as_f64(),
                    captured_position[3].as_f64(),
                    "{owner}: captured position W differs"
                );
                let rotation = npc["rotation"]
                    .as_array()
                    .unwrap_or_else(|| panic!("{owner}: captured rotation missing"));
                assert_eq!(
                    rotation.len(),
                    4,
                    "{owner}: expected captured float4 rotation"
                );
                for index in 0..4 {
                    assert_eq!(
                        number(&rotation[index], &owner),
                        number(&captured["rotation"][index], &owner),
                        "{owner}: captured rotation component {index} differs"
                    );
                }
                assert_eq!(
                    npc["capture_match"]["actor_id"].as_u64(),
                    captured["actor_id"].as_u64()
                );
            } else {
                assert_ne!(placement, "captured", "{owner}: no matching client capture");
                assert!(
                    npc["capture_match"].is_null(),
                    "{owner}: unmatched NPC has a capture match"
                );
                let rotation = npc["rotation"]
                    .as_array()
                    .unwrap_or_else(|| panic!("{owner}: reconstructed rotation missing"));
                assert_eq!(
                    rotation.len(),
                    4,
                    "{owner}: expected reconstructed quaternion"
                );
                let norm = rotation
                    .iter()
                    .map(|component| number(component, &owner).powi(2))
                    .sum::<f64>();
                assert!(
                    (norm - 1.0).abs() < 0.00001,
                    "{owner}: reconstructed rotation is not normalized"
                );
            }
        }
    }

    // T379 appended two unanchored repair-guy binding rows.
    // T498 appended the Burglz row (1,202); T500 appended Hasti (1,203); T501 Shannon and Sugaboo (1,205).
    // T739 appended four clickable quest props (Planter, Treasure Chest, Sanctuary Postboxes, 1 Way Back Way).
    // L096 appended the two Wildwood turnstile actors (live_capture).
    // L925 appended twelve fanbyte-wiki quest givers (poi_anchor, 1,223).
    // L932 appended the two Snowhill soccer gates (client_object, 1,225).
    // P-housing appended Farmer Chug on the Wilds Farm lot (house_lot, 1,299).
    // Lead 2026-11-10: kart racing on the quest stack (L1123, L1126, L1127): its counts plus kart's.
    // Lead 2026-11-10: counts combine P-quest-npcs with the 35-quest batch (L1123).
    // P-quest-npcs appended seven quest people bound to spawns the world already drew (unanchored, 1,306).
    // Combat quests wave 2: Roxy's Barrel, bound to its drawn spawn (1,313).
    // P-banking: Yoink (reference_data, bound to his body) in npcs/bankers.json (1,314).
    // QF: the listed-only Burgl row folds into the placed Burglz row, one quarry troll (1,313).
    // L1188: the duplicate Ceard Bauchlog (9500000012) folds into his Legacy spawn (1,312).
    // TEST DIET (L1195): no total; the per-row checks above hold for any number of rows.
    assert!(npc_count >= 1312, "NPC rows: {npc_count}");
    println!("NPC placement sources: {counts:?}");
}
