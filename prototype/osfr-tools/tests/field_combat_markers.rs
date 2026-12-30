//! T879: field enemies and battle spawners show a kind-3 "Combat" marker (35/10), sent right
//! after the actor's 35/2. Fighting actors send a compact row (guid, kind); battle starters,
//! including linked field actors, send the full, named row. The rows are content (`combat_marker` in `field_enemies.json` and
//! `field_battles.json`, per-actor override or `"off"`), so every expectation is read from the
//! shipped files. Every path that spawns a field enemy is driven through the production engine:
//! the zone-ready batch, a quest unlock, a respawn, and the shared-field `initialization`; the
//! battle spawners go through the visibility view and the shared view.
//!
//! Client rules: the 35/10 handler skips a guid the client has not spawned (`00984960`), a full
//! record needs an image key that resolves to a minimap image (`01025670`), and the marker dies
//! with the actor (so no 35/11). The decoder is `support/quest_marker_packets.rs`.
use osfr_tools::{encounter::EncounterEngine, startup_world::parse_add_npc, world::NpcVisibility};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};

#[path = "common/field_enemy_fixture.rs"]
mod field_enemy_fixture;
#[path = "support/json.rs"]
mod json_support;
#[path = "support/quest_marker_packets.rs"]
mod quest_marker_packets;

use field_enemy_fixture::{Fixture, content_dir, spawned};
use quest_marker_packets::{Marker, compact_rows, cursors, markers, spawn_index};

/// The shipped battle whose spawner the battle tests use.
const BATTLE: u32 = 96;

fn field_file() -> Value {
    json_support::read(&content_dir().join("field_enemies.json"))
}

/// The first shipped enemy that is always present (not gated on a quest).
fn always_on_row() -> Value {
    field_file()["enemies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["quest_ids"] == json!([]))
        .unwrap()
        .clone()
}

fn battle_file() -> Value {
    json_support::read(&content_dir().join("field_battles.json"))
}

/// What a row of the shared `combat_marker` object should put on the wire for an actor whose
/// own name id is `own_name`.
fn expected(shared: &Value, guid: u64, own_name: i64) -> Marker {
    let name = shared["name_id"].as_i64().filter(|id| *id != 0);
    Marker {
        index: 0,
        guid,
        kind: shared["kind"].as_i64().unwrap() as i32,
        state: shared["state"].as_i64().unwrap_or(0) as i32,
        image: shared["image_id"].as_i64().unwrap() as i32,
        name: name.unwrap_or(own_name) as i32,
        subtext: shared["subtext_id"].as_i64().unwrap_or(0) as i32,
    }
}

/// The compact row a field enemy sends for the `combat_marker` row `shared`: its kind only.
fn enemy_marker(shared: &Value, guid: u64) -> Marker {
    Marker {
        index: 0,
        guid,
        kind: shared["kind"].as_i64().unwrap() as i32,
        state: 0,
        image: 0,
        name: 0,
        subtext: 0,
    }
}

/// `packets` has `guid`'s 35/2 and, immediately after it, exactly one 35/10 row for it.
fn marker_after_spawn(packets: &[Vec<u8>], guid: u64) -> Option<Marker> {
    let spawn = spawn_index(packets, guid)?;
    let mine: Vec<_> = markers(packets)
        .0
        .into_iter()
        .filter(|marker| marker.guid == guid)
        .collect();
    assert!(mine.len() <= 1, "one marker per spawn");
    mine.first().map(|marker| {
        assert_eq!(marker.index, spawn + 1, "the marker follows the spawn");
        Marker {
            index: 0,
            ..*marker
        }
    })
}

fn assert_starter(packets: &[Vec<u8>], row: &Value, shared: &Value) -> [f32; 3] {
    let guid = row["guid"].as_u64().unwrap();
    let mine = |p: &&Vec<u8>| p.starts_with(&[35, 0, 2, 0]) && p[4..12] == guid.to_le_bytes();
    let mut adds = packets.iter().filter(mine);
    let npc = parse_add_npc(adds.next().expect("starter spawn")).unwrap();
    assert!(adds.next().is_none(), "one body per starter");
    assert_eq!(npc.npc_name, row["name"].as_str().unwrap());
    assert_eq!(npc.name_string_id, row["name_id"].as_i64().unwrap() as i32);
    assert_eq!(npc.model_id, row["model_id"].as_i64().unwrap() as i32);
    assert_eq!(npc.texture_alias, row["texture_alias"].as_str().unwrap());
    assert_eq!((npc.disposition, npc.is_interactable, npc.interact_range), (1, 1, 100));
    assert_eq!((npc.active_profile, npc.nameplate_image_id), (0, 11970));
    assert_eq!((npc.hide_nameplate, npc.unknown_flag_41, npc.name_scale), (0, 0, 0.0));
    assert_eq!(
        marker_after_spawn(packets, guid),
        Some(expected(shared, guid, i64::from(npc.name_string_id)))
    );
    let hover: Vec<_> = cursors(packets).into_iter().filter(|row| row.0 == guid).collect();
    assert_eq!(hover, [(guid, Some(1), false)], "one starter cursor");
    assert!(!packets.iter().any(|p| {
        (p.starts_with(&[35, 0, 5, 0]) && p[4..12] == guid.to_le_bytes())
            || (p.starts_with(&[35, 0, 35, 0]) && p[12..20] == guid.to_le_bytes())
    }), "no HP bar or HP statement for a starter");
    [npc.position[0], npc.position[1], npc.position[2]]
}

fn rewrite(fixture: &Fixture, edit: impl FnOnce(&mut Value)) {
    let mut file: Value = json_support::read(fixture.field_path());
    edit(&mut file);
    fs::write(fixture.field_path(), file.to_string()).unwrap();
}

#[test]
fn shipped_content_marks_every_always_on_enemy_as_combat() {
    let file = field_file();
    let shared = &file["combat_marker"];
    assert_eq!(shared["kind"], 3, "kind 3 is the client's Combat category");
    assert!(shared["image_id"].as_i64().unwrap() > 0);
    let mut engine = Fixture::shipped().load();
    let packets = engine.on_zone_ready(11, 0).unwrap().replies;
    let always_on: Vec<_> = file["enemies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["quest_ids"] == json!([]))
        .collect();
    assert!(!always_on.is_empty());
    for row in &always_on {
        let guid = row["guid"].as_u64().unwrap();
        let npc = parse_add_npc(&packets[spawn_index(&packets, guid).unwrap()]).unwrap();
        assert!(npc.name_string_id > 0 || !npc.npc_name.is_empty(), "enemy {guid}");
        assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (0, 1), "enemy {guid}");
        assert_eq!(
            marker_after_spawn(&packets, guid),
            Some(enemy_marker(shared, guid)),
            "enemy {guid}"
        );
    }
    assert_eq!(markers(&packets).0.len(), always_on.len());
    assert_eq!(compact_rows(&packets).len(), always_on.len(), "every one compact");
    assert!(
        markers(&packets).1.is_empty(),
        "no 35/11: the marker dies with the actor"
    );
}

#[test]
fn hostile_field_spawns_carry_numbered_plates_and_localized_titles() {
    // Use the real template: the fixture's zeroed profile would mask a missing
    // bypass on Jintaka. Exercise all three variable strings before the title.
    let fixture = Fixture::copied();
    rewrite(&fixture, |file| {
        let row = file["enemies"].as_array_mut().unwrap().iter_mut()
            .find(|row| row["guid"] == 9_500_000_321_u64).unwrap();
        row["texture_alias"] = json!("armor");
        row["tint_alias"] = json!("red");
    });
    let dir = content_dir();
    let mut engine = EncounterEngine::load(&dir, None).unwrap();
    engine.load_behaviours(&dir.join("behaviours.json")).unwrap();
    engine.load_field_enemies(fixture.field_path()).unwrap();
    engine.load_field_camps(&dir).unwrap();
    let mut field = engine.take_shared_fields().unwrap();
    assert!(field.initialization(9_500_000_508).unwrap().is_empty());
    field.set_active_quests(&BTreeSet::from([3_000_086]), &BTreeSet::new());
    let spawn = |guid| {
        let packets = field.initialization(guid).unwrap();
        assert_eq!(cursors(&packets), [(guid, Some(11), false)], "one fight cursor");
        parse_add_npc(&packets[spawn_index(&packets, guid).unwrap()]).unwrap()
    };

    for (guid, name, title, profile, image) in [
        (131_000_103_001, 440711, 0, 2001, 45719),
        (131_000_103_010, 440712, 0, 2003, 45718),
        (100_000_003_525, 440717, 0, 2007, 45722),
        (100_000_003_524, 440718, 0, 2006, 45721),
        (100_000_004_128, 440724, 440725, 0, 45720),
        (9_500_000_321, 440719, 440720, 8, 0),
        (9_500_000_508, 440729, 440730, 0, 45724),
    ] {
        let npc = spawn(guid);
        assert_eq!((npc.name_string_id, npc.sub_text_name_string_id), (name, title), "{guid}");
        assert_eq!((npc.active_profile, npc.nameplate_image_id), (profile, image), "{guid}");
        assert_eq!((npc.disposition, npc.interact_range, npc.name_color), (0, 100, -65536));
        assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (0, 1));
        assert_eq!(npc.name_scale, engine.wire_data().enemy_name_scale, "{guid}");
        assert!(npc.unknown_float_51 > 0.0 && npc.unknown_float_51 < 0.1,
            "zero would restore the session’s seven-metre X prompt");
        assert_eq!((npc.image_set_id, npc.notification_image_set_id), (0, 0));
        if guid == 9_500_000_321 {
            assert_eq!(npc.npc_name, "Stompenmugg");
            assert_eq!(npc.texture_alias, "armor");
            assert_eq!(npc.tint_alias, "red");
        }
    }

    // No inferred badge from a neighbouring Bixie's level or weapon.
    let other = spawn(131_000_103_015);
    assert_eq!(other.name_string_id, 440713);
    assert_eq!((other.sub_text_name_string_id, other.name_color), (-1, 0));
    assert_eq!((other.active_profile, other.nameplate_image_id), (8, 0));
}

#[test]
fn a_quest_unlocked_enemy_is_marked_when_it_appears() {
    let file = field_file();
    let row = file["enemies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["quest_ids"] != json!([])
                && row["instance_enemy"] == true
                && row["attacks_in_overworld"] == false
        })
        .expect("the shipped content has a quest-gated starter");
    let guid = row["guid"].as_u64().unwrap();
    let quest = row["quest_ids"][0].as_u64().unwrap() as u32;
    let mut engine = Fixture::shipped().load();
    engine.load_field_battles(&content_dir().join("field_battles.json")).unwrap();
    engine.on_zone_ready(11, 0).unwrap();
    let quests = BTreeSet::from([quest]);
    let packets = engine.set_active_quests(&quests).replies;
    let at = assert_starter(&packets, row, &file["combat_marker"]);
    let mut field = engine.take_shared_fields().unwrap();
    field.set_active_quests(&BTreeSet::new(), &BTreeSet::new());
    assert!(field.initialization(guid).unwrap().is_empty());
    field.set_active_quests(&quests, &BTreeSet::new());
    let packets = field.initialization(guid).unwrap();
    assert_eq!(assert_starter(&packets, row, &file["combat_marker"]), at);
}

#[test]
fn a_walking_starter_keeps_its_pose_and_position_for_a_late_observer() {
    let fixture = Fixture::copied();
    let file = field_file();
    let mut row = file["enemies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["instance_enemy"] == true && r["attacks_in_overworld"] == false)
        .unwrap()
        .clone();
    let guid = row["guid"].as_u64().unwrap();
    row["quest_ids"] = json!([]);
    row["spawn_area"] = json!({
        "id": "starter-walk", "centre": row["position"], "radius": 5.0, "count": 1
    });
    rewrite(&fixture, |file| {
        let rows = file["enemies"].as_array_mut().unwrap();
        *rows.iter_mut().find(|r| r["guid"] == guid).unwrap() = row.clone();
    });
    let marker = &file["combat_marker"];
    let mut engine = fixture.load();
    engine.load_field_battles(&content_dir().join("field_battles.json")).unwrap();
    let ready = engine.on_zone_ready(11, 0).unwrap();
    let home = assert_starter(&ready.replies, &row, marker);
    let mut field = engine.take_shared_fields().unwrap();
    let observer = engine.field_participant(8, [home[0] + 20., home[1], home[2]], true);
    let (motion, _) = engine.shared_motion(&mut field, &[observer], 1000, 100).unwrap();
    let walking = |packets: &[Vec<u8>]| packets.iter().any(|p| {
        p.starts_with(&[35, 0, 8, 0])
            && p[4..12] == guid.to_le_bytes()
            && p[12..16] == 2_i32.to_le_bytes()
    });
    assert!(walking(&motion.replies), "the existing observer gets loc_walk");
    let joined = field.initialization(guid).unwrap();
    let now = assert_starter(&joined, &row, marker);
    assert_ne!(now, home);
    assert_eq!(Some(now), field.position(guid));
    assert!(walking(&joined), "the late observer gets the same loc_walk");
}

#[test]
fn a_respawned_enemy_gets_its_marker_again() {
    // Exercise a real outdoor combat spawn on the synthetic map. The shipped
    // Farnum wolves start an instance instead of dying in the overworld.
    const WOLF: u64 = 100;
    let file = field_file();
    let fixture = Fixture::copied();
    rewrite(&fixture, |data| {
        data["spawn_groups"] = json!([]);
        data["enemies"] = json!([{
            "guid": WOLF, "definition_id": 400, "name": "Synthetic wolf",
            "model_id": 3, "name_id": 100, "texture_alias": "", "position": [0, 0, 0],
            "max_health": 100, "damage": 7, "boss": false, "aggro_range": 8,
            "respawn_seconds": 30, "attacks_in_overworld": true
        }]);
    });
    let mut engine = fixture.load();
    engine.on_zone_ready(11, 0).unwrap();
    let home = engine
        .field_teleport_targets()
        .into_iter()
        .find(|target| target.guid == WOLF)
        .unwrap()
        .position;
    let near = [home[0] + 1.0, home[1], home[2]];
    let mut now = 20_000;
    while engine.is_field_enemy(WOLF) && now < 40_000 {
        engine.attack(WOLF, near, 11, 0, now).unwrap();
        now += 700;
    }
    assert!(
        !engine
            .field_teleport_targets()
            .iter()
            .any(|t| t.guid == WOLF),
        "killed"
    );
    // The marker is not re-sent while the wolf is dead; the respawn spawns it and marks it.
    let mut back = None;
    for second in 1..=120 {
        let out = engine.tick(near, 11, now + second * 1000).unwrap();
        if spawned(&out).contains(&WOLF) {
            back = Some(out.replies);
            break;
        }
    }
    let packets = back.expect("the wolf respawns");
    assert_eq!(cursors(&packets), [(WOLF, Some(11), false)]);
    assert_eq!(
        marker_after_spawn(&packets, WOLF),
        Some(enemy_marker(&file["combat_marker"], WOLF))
    );
    let npc = parse_add_npc(&packets[spawn_index(&packets, WOLF).unwrap()]).unwrap();
    assert_eq!((npc.disposition, npc.unknown_flag_41), (0, 1));
    assert!(packets.iter().any(|p| p.starts_with(&[35, 0, 5, 0]) && p[4..12] == WOLF.to_le_bytes()));
    assert!(packets.iter().any(|p| p.starts_with(&[35, 0, 35, 0]) && p[12..20] == WOLF.to_le_bytes()));
}

#[test]
fn the_shared_field_view_sends_the_marker_after_the_spawn() {
    let file = field_file();
    let row = &always_on_row();
    let guid = row["guid"].as_u64().unwrap();
    let mut engine = Fixture::shipped().load();
    let field = engine.take_shared_fields().unwrap();
    let packets = field.initialization(guid).unwrap();
    assert_eq!(
        marker_after_spawn(&packets, guid),
        Some(enemy_marker(&file["combat_marker"], guid))
    );
}

#[test]
fn content_edits_change_the_packet_with_no_code_change() {
    let fixture = Fixture::copied();
    let file = field_file();
    let rows = file["enemies"].as_array().unwrap();
    let always_on: Vec<u64> = rows
        .iter()
        .filter(|row| row["quest_ids"] == json!([]))
        .map(|row| row["guid"].as_u64().unwrap())
        .collect();
    let [off, own, plain] = [always_on[0], always_on[1], always_on[2]];
    let own_row =
        json!({"kind": 8, "image_id": 25, "name_id": 77, "subtext_id": 55, "hide_overhead": true});
    rewrite(&fixture, |file| {
        file["combat_marker"]["image_id"] = json!(26);
        for enemy in file["enemies"].as_array_mut().unwrap() {
            match enemy["guid"].as_u64().unwrap() {
                guid if guid == off => enemy["combat_marker"] = json!("off"),
                guid if guid == own => enemy["combat_marker"] = own_row.clone(),
                _ => {}
            }
        }
    });
    let mut engine = fixture.load();
    let packets = engine.on_zone_ready(11, 0).unwrap().replies;
    // Switched off: still spawned, no 35/10.
    assert!(spawn_index(&packets, off).is_some());
    assert_eq!(marker_after_spawn(&packets, off), None);
    // Its own row wins over the shared one (the compact row carries the kind).
    assert_eq!(
        marker_after_spawn(&packets, own),
        Some(enemy_marker(&own_row, own))
    );
    // Everyone else follows the edited shared row; the image is not on a compact row.
    assert!(rows.iter().any(|row| row["guid"] == plain));
    assert_eq!(
        marker_after_spawn(&packets, plain),
        Some(enemy_marker(&file["combat_marker"], plain))
    );
}

#[test]
fn a_file_with_no_shared_row_marks_nothing() {
    let fixture = Fixture::copied();
    rewrite(&fixture, |file| {
        file.as_object_mut().unwrap().remove("combat_marker");
    });
    let mut engine = fixture.load();
    let packets = engine.on_zone_ready(11, 0).unwrap().replies;
    assert!(spawn_index(&packets, always_on_row()["guid"].as_u64().unwrap()).is_some());
    assert!(markers(&packets).0.is_empty());
}

#[test]
fn a_bad_marker_row_is_refused_and_a_refused_reload_changes_nothing() {
    let fixture = Fixture::copied();
    let mut engine = fixture.load();
    let before = engine.on_zone_ready(11, 0).unwrap().replies;
    assert!(!markers(&before).0.is_empty());
    // An image key of 0 is a row the client would drop whole; the loader refuses it.
    rewrite(&fixture, |file| {
        file["combat_marker"]["image_id"] = json!(0)
    });
    let error = engine
        .reload_field_enemies(fixture.field_path())
        .unwrap_err();
    assert!(error.to_string().contains("image id"), "{error}");
    let after = engine.on_zone_ready(11, 0).unwrap().replies;
    assert_eq!(after, before, "the refused reload kept the old rows");
}

#[test]
fn battle_spawners_are_marked_in_both_views() {
    let file = battle_file();
    let shared = &file["combat_marker"];
    let battle = file["battles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == BATTLE)
        .expect("the shipped content has the battle");
    let guid = battle["spawner"]["guid"].as_u64().unwrap();
    let position = battle["spawner"]["position"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as f32)
        .collect::<Vec<_>>();
    let position = [position[0], position[1], position[2]];
    let mut engine = Fixture::shipped().load();
    engine
        .load_field_battles(&content_dir().join("field_battles.json"))
        .unwrap();
    let want = Some(expected(
        shared,
        guid,
        battle["spawner"]["name_id"].as_i64().unwrap(),
    ));

    // The per-player view: the spawner is a static actor with a notification.
    let mut visibility = NpcVisibility::default();
    visibility.add_battle_spawners(&engine);
    let packets = visibility.update(0, position).unwrap();
    assert_eq!(marker_after_spawn(&packets, guid), want);

    // The shared view: the field owns the spawner and sends it from `initialization`.
    let field = engine.take_shared_fields().unwrap();
    assert_eq!(
        marker_after_spawn(&field.initialization(guid).unwrap(), guid),
        want
    );
}

#[test]
fn a_battle_with_its_marker_off_sends_none() {
    let mut file = battle_file();
    for battle in file["battles"].as_array_mut().unwrap() {
        if battle["id"] == BATTLE {
            battle["combat_marker"] = json!("off");
        }
    }
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("t879-battles-{}.json", std::process::id()));
    fs::write(&path, file.to_string()).unwrap();
    let mut engine = Fixture::shipped().load();
    let loaded = engine.load_field_battles(&path);
    fs::remove_file(&path).unwrap();
    loaded.unwrap();
    let kept = battle_file();
    let guid_of = |id: u32| {
        kept["battles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == id)
            .unwrap()["spawner"]["guid"]
            .as_u64()
            .unwrap()
    };
    let marked: BTreeSet<u64> = engine
        .battle_markers()
        .into_iter()
        .map(|(guid, _)| guid)
        .collect();
    assert!(
        !marked.contains(&guid_of(BATTLE)),
        "the battle with its marker off"
    );
    assert!(
        !marked.is_empty(),
        "the other battles follow the shared row"
    );
}
