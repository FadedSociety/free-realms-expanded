use osfr_tools::{
    character_store::CharacterState,
    game_store::{
        BASE_SCHEMA_VERSION, GAMEPLAY_SCHEMA_VERSION, MAX_SNAPSHOT_BYTES, PET_SCHEMA_VERSION,
        Snapshot, adopt_legacy, load_housing_state, load_or_create, save, save_housing_state,
    },
    social_lists::{CharacterIdentity, SocialLists, SocialName},
};
use std::fs;
use std::path::Path;

fn initial() -> CharacterState {
    CharacterState {
        guid: 1,
        zone_id: 0,
        position: [1.0, 2.0, 3.0],
        rotation: [0.0, 0.0, 1.0],
    }
}

/// File names in `dir` that look like a set-aside damaged copy of `state.json`.
fn corrupt_names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("state.json.corrupt-"))
        .collect()
}

#[test]
fn version_one_migrates_without_changing_coordinates_and_corruption_is_preserved() {
    let dir = std::env::temp_dir().join(format!("osfr-game-store-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("state.json");
    let legacy = serde_json::json!({
        "version": 1,
        "character": initial(),
    });
    fs::write(&path, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();
    let before = fs::read(&path).unwrap();
    let loaded = load_or_create(&path, initial()).unwrap();
    assert_eq!(
        loaded,
        Snapshot {
            character: initial(),
            gameplay: None,
            pets: None,
        }
    );
    assert_eq!(fs::read(&path).unwrap(), before); // Loading is not an implicit write.
    save(&path, &loaded).unwrap();
    let upgraded: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    // Saves without a pet payload retain the version-five envelope.
    assert_eq!(upgraded["schema_version"], BASE_SCHEMA_VERSION);
    assert!(upgraded.get("version").is_none());
    assert_eq!(load_or_create(&path, initial()).unwrap(), loaded);
    for bytes in [b"not-json".to_vec(), vec![b' ';MAX_SNAPSHOT_BYTES+1],br#"{"version":99,"character":{"guid":1,"zone_id":0,"position":[1,2,3],"rotation":[0,0,1]}}"#.to_vec()] {
        fs::write(&path,&bytes).unwrap();
        let names_before = corrupt_names(&dir);
        // The damaged file recovers from `.last-good` instead of locking the character out.
        assert_eq!(load_or_create(&path,initial()).unwrap(), loaded);
        assert_eq!(fs::read(&path).unwrap(), before); // The good save is restored byte for byte.
        let fresh: Vec<String> = corrupt_names(&dir)
            .into_iter()
            .filter(|name| !names_before.contains(name))
            .collect();
        assert_eq!(fresh.len(), 1, "exactly one damaged copy is set aside");
        assert_eq!(fs::read(dir.join(&fresh[0])).unwrap(), bytes);
    }
    fs::remove_file(path).unwrap();
    fs::remove_file(dir.join("state.json.last-good")).unwrap();
    for name in corrupt_names(&dir) {
        fs::remove_file(dir.join(name)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn interrupted_rollback_restores_the_full_character_before_legacy_adoption() {
    let dir = std::env::temp_dir().join(format!("osfr-store-rollback-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let legacy = dir.join("state.json");
    let path = dir.join("characters/123.json");
    let backup = path.with_extension("json.last-good");
    let mut source: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/save_schema/pets-save-with-pets.json")).unwrap();
    let mut progress: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/save_schema/current-v2.json")).unwrap();
    source["gameplay"] = progress["gameplay"].take();
    source["housing"] = serde_json::json!({"lots": [{"owner_guid": 123, "lot_guid": 456}]});
    let original = serde_json::to_vec(&source).unwrap();
    fs::write(&legacy, &original).unwrap();

    assert_eq!(adopt_legacy(&legacy, &path, 456).unwrap(), None);
    assert!(!path.exists());
    let character = adopt_legacy(&legacy, &path, 123).unwrap().unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(&legacy).unwrap(), original);
    let social_path = path.with_extension("social.json");
    let mut friends = SocialLists::new(CharacterIdentity {
        account_id: 42,
        character_guid: 123,
        name: SocialName::new("Fern", "").unwrap(),
    })
    .unwrap();
    friends.friends.insert(456, SocialName::new("Ash", "").unwrap());
    friends.save(&social_path).unwrap();

    let loaded = load_or_create(&path, character.clone()).unwrap();
    save(&path, &loaded).unwrap();
    let upgraded = fs::read(&path).unwrap();
    let current: serde_json::Value = serde_json::from_slice(&upgraded).unwrap();
    assert_eq!(current["schema_version"], GAMEPLAY_SCHEMA_VERSION);
    assert_eq!(current["housing"], source["housing"]);
    assert_eq!(load_or_create(&path, character.clone()).unwrap(), loaded);
    // Refusing a new payload must not lose the byte-exact pre-migration rollback point.
    assert!(save_housing_state(&path, &"x".repeat(MAX_SNAPSHOT_BYTES)).is_err());
    assert_eq!(fs::read(&path).unwrap(), upgraded);
    assert_eq!(fs::read(&backup).unwrap(), original);

    // A stale legacy file for the same GUID and an interrupted old-style recovery.
    fs::write(&legacy, serde_json::to_vec(&serde_json::json!({
        "version": 1, "character": {"guid": 123, "zone_id": 0,
            "position": [0, 0, 0], "rotation": [0, 0, 1]}
    })).unwrap()).unwrap();
    let damaged = path.with_extension("json.corrupt-1");
    fs::write(&damaged, b"truncated").unwrap();
    fs::remove_file(&path).unwrap();
    assert_eq!(adopt_legacy(&legacy, &path, 123).unwrap(), None);
    let restored = load_or_create(&path, character.clone()).unwrap();
    assert_eq!(restored, loaded); // Includes item and allocator IDs, coins, quest counters and pets.
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read(&backup).unwrap(), original);
    assert_eq!(fs::read(&damaged).unwrap(), b"truncated");
    assert_eq!(
        load_housing_state::<serde_json::Value>(&path).unwrap().as_ref(),
        Some(&source["housing"])
    );
    assert_eq!(SocialLists::load(&social_path, 42, 123).unwrap(), friends);
    assert_eq!(load_or_create(&path, character).unwrap(), restored);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unusable_recovery_copy_never_becomes_a_new_character() {
    let dir = std::env::temp_dir().join(format!("osfr-store-orphan-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("state.json");
    let backup = dir.join("state.json.last-good");
    let legacy = dir.join("legacy.json");
    let default = load_or_create(&legacy, initial()).unwrap();
    for damaged in [b"truncated".to_vec(), vec![b' '; MAX_SNAPSHOT_BYTES + 1]] {
        fs::write(&backup, &damaged).unwrap();
        assert_eq!(adopt_legacy(&legacy, &path, 1).unwrap(), None);
        let error = load_or_create(&path, initial()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(save(&path, &default).is_err());
        assert!(!path.exists());
        fs::write(&path, b"broken primary").unwrap();
        assert!(load_or_create(&path, initial()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"broken primary");
        assert_eq!(fs::read(&backup).unwrap(), damaged);
        assert!(corrupt_names(&dir).is_empty());
        fs::remove_file(&path).unwrap();
    }
    fs::remove_dir_all(dir).unwrap();
}

/// Lead (persistence), S17: a pet change that also changes the character (adoption consumes an
/// item) is written as one atomic document, keeps housing, a `None` roster keeps the one on disk,
/// and a refused write changes nothing. The production adoption path (session commit, restart,
/// refused replacement) is pinned by the gateway binary's `f161_pet_adoption_persist` tests;
/// this one covers the envelope itself.
#[test]
fn one_save_writes_character_and_roster_and_none_keeps_the_disk_roster() {
    let dir =
        std::env::temp_dir().join(format!("osfr-game-store-with-pets-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("state.json");
    load_or_create(&path, initial()).unwrap();
    save_housing_state(&path, &serde_json::json!({"rooms": 1})).unwrap();

    let roster = serde_json::json!({"roster": [{"id": 7}]});
    let moved = Snapshot {
        character: CharacterState {
            position: [9.0, 9.0, 9.0],
            ..initial()
        },
        gameplay: None,
        pets: Some(roster.clone()),
    };
    save(&path, &moved).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        saved["character"]["position"],
        serde_json::json!([9.0, 9.0, 9.0])
    );
    assert_eq!(saved["pets"], roster);
    assert_eq!(saved["housing"], serde_json::json!({"rooms": 1}));
    assert_eq!(saved["schema_version"], PET_SCHEMA_VERSION);

    // A later save without a roster (`None`, as an empty live roster sends) keeps it on disk.
    let moved = Snapshot {
        pets: None,
        ..moved
    };
    save(&path, &moved).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["pets"], roster);

    // A refused write leaves the file byte-identical: no half-applied character or roster.
    let before = fs::read(&path).unwrap();
    let invalid = Snapshot {
        character: CharacterState {
            position: [f32::NAN, 0.0, 0.0],
            ..initial()
        },
        gameplay: None,
        pets: Some(serde_json::json!({"roster": []})),
    };
    assert!(save(&path, &invalid).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);

    fs::remove_file(path).unwrap();
    // The backup sidecar exists here (an earlier save wrote it); remove it too or the
    // directory is not empty.
    fs::remove_file(dir.join("state.json.last-good")).unwrap();
    fs::remove_dir(dir).unwrap();
}

/// L043: an admin moving an offline character rewrites only its position and rotation; a save
/// in another zone or a missing save is refused and left exactly as it was.
#[test]
fn replace_pose_changes_only_the_pose_and_refusals_change_nothing() {
    let dir = std::env::temp_dir().join(format!("osfr-game-store-pose-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("state.json");
    load_or_create(&path, initial()).unwrap();
    save_housing_state(&path, &serde_json::json!({"rooms": [1, 2]})).unwrap();
    let with_pets = Snapshot {
        character: initial(),
        gameplay: None,
        pets: Some(serde_json::json!({"roster": [7]})),
    };
    save(&path, &with_pets).unwrap();
    let before: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let (from, to) = osfr_tools::game_store::replace_pose(
        &path,
        0,
        [-1904.46, -39.29, 413.316],
        Some([0.0, 0.0, -1.0]),
    )
    .unwrap();
    assert_eq!(from, initial());
    assert_eq!(to.position, [-1904.46, -39.29, 413.316]);
    let mut after: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        after["character"]["rotation"],
        serde_json::json!([0.0, 0.0, -1.0])
    );
    let mut expected = before.clone();
    for document in [&mut after, &mut expected] {
        let character = document["character"].as_object_mut().unwrap();
        character.remove("position");
        character.remove("rotation");
    }
    assert_eq!(after, expected, "only the pose may change");
    // `None` keeps the saved facing.
    let (_, kept) = osfr_tools::game_store::replace_pose(&path, 0, [1.0, 1.0, 1.0], None).unwrap();
    assert_eq!(kept.rotation, [0.0, 0.0, -1.0]);

    let saved = fs::read(&path).unwrap();
    let elsewhere = osfr_tools::game_store::replace_pose(&path, 411, [0.0; 3], None).unwrap_err();
    assert_eq!(elsewhere.kind(), std::io::ErrorKind::InvalidInput);
    let far = osfr_tools::game_store::replace_pose(&path, 0, [2_000_000.0, 0.0, 0.0], None);
    assert!(far.is_err());
    assert_eq!(
        fs::read(&path).unwrap(),
        saved,
        "a refusal rewrote the save"
    );
    let missing = dir.join("never-entered.json");
    let absent = osfr_tools::game_store::replace_pose(&missing, 0, [0.0; 3], None).unwrap_err();
    assert_eq!(absent.kind(), std::io::ErrorKind::NotFound);
    assert!(!missing.exists(), "a move must never create a save");
    fs::remove_dir_all(dir).unwrap();
}

/// A damaged save with no `.last-good` to fall back on still fails: the load errors with
/// `InvalidData`, the damaged bytes are left exactly as they were, and no other file appears.
#[test]
fn a_damaged_save_without_a_backup_still_errors_and_changes_nothing() {
    let dir =
        std::env::temp_dir().join(format!("osfr-game-store-no-backup-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("state.json");
    let damaged = b"not-json".to_vec();
    fs::write(&path, &damaged).unwrap();
    let error = load_or_create(&path, initial()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    let refused = save(
        &path,
        &Snapshot {
            character: initial(),
            gameplay: None,
            pets: None,
        },
    );
    assert!(refused.is_err());
    assert_eq!(fs::read(&path).unwrap(), damaged);
    let files: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files, vec!["state.json".to_string()]);
    fs::remove_dir_all(dir).unwrap();
}

/// `save` on top of a damaged file with a good `.last-good` recovers first, then saves: the
/// new document lands, the backup keeps its exact bytes, and the damaged bytes are set aside
/// rather than deleted.
#[test]
fn save_over_a_damaged_file_recovers_from_the_last_good_backup_first() {
    let dir = std::env::temp_dir().join(format!(
        "osfr-game-store-save-over-damaged-{}",
        std::process::id()
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("state.json");
    load_or_create(&path, initial()).unwrap();
    save_housing_state(&path, &serde_json::json!({"rooms": 2})).unwrap();
    let backup = fs::read(dir.join("state.json.last-good")).unwrap();
    let damaged = b"not-json".to_vec();
    fs::write(&path, &damaged).unwrap();
    let moved = Snapshot {
        character: CharacterState {
            position: [4.0, 5.0, 6.0],
            ..initial()
        },
        gameplay: None,
        pets: None,
    };
    save(&path, &moved).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        saved["character"]["position"],
        serde_json::json!([4.0, 5.0, 6.0])
    );
    assert_eq!(load_or_create(&path, initial()).unwrap(), moved);
    // The backup keeps its bytes and the damaged file was set aside, not deleted.
    assert_eq!(fs::read(dir.join("state.json.last-good")).unwrap(), backup);
    assert_eq!(corrupt_names(&dir).len(), 1);
    assert!(fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| fs::read(entry.path()).unwrap() == damaged));
    fs::remove_dir_all(dir).unwrap();
}
