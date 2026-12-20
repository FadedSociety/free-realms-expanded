//! T449: gates on the committed coin -> collection entry map and authored overrides.

use osfr_tools::collection_catalogue::CollectionCatalogueContent;
use osfr_tools::collection_coins::{
    CoinEdit, CoinsFile, CollectionCoins, EDIT_GUID_BASE, FILE_NAME, Pairing, SCHEMA_VERSION, Tier,
};
use osfr_tools::{startup_world::parse_add_npc, world::NpcVisibility};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

fn content_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content")
}

fn catalogue() -> CollectionCatalogueContent {
    CollectionCatalogueContent::load(&content_dir())
        .unwrap()
        .expect("committed catalogue")
}

fn committed_text() -> String {
    fs::read_to_string(content_dir().join(FILE_NAME)).unwrap()
}

fn committed() -> CollectionCoins {
    CollectionCoins::load(&content_dir(), &catalogue())
        .unwrap()
        .expect("committed coins")
}

/// Loads `text` from a private temp directory (or an empty one when `None`).
fn load_text(name: &str, text: Option<&str>) -> io::Result<Option<CollectionCoins>> {
    let dir = std::env::temp_dir().join(format!("osfr-t449-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    if let Some(text) = text {
        fs::write(dir.join(FILE_NAME), text).unwrap();
    }
    let result = CollectionCoins::load(&dir, &catalogue());
    fs::remove_dir_all(&dir).unwrap();
    result
}

/// Edits a copy of the committed file and returns the loader's refusal.
fn refusal(name: &str, edit: impl FnOnce(&mut Value)) -> String {
    let mut document: Value = serde_json::from_str(&committed_text()).unwrap();
    edit(&mut document);
    match load_text(name, Some(&serde_json::to_string(&document).unwrap())) {
        Ok(_) => panic!("{name}: the loader accepted it"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn every_placed_coin_is_bound_once_with_its_own_tier() {
    let coins = committed();
    let spawns: Value = serde_json::from_str(
        &fs::read_to_string(content_dir().join("npc_spawns_extra.json")).unwrap(),
    )
    .unwrap();
    let rows: BTreeMap<u64, &Value> = spawns["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["name_string_id"] == 386170 || row["name_string_id"] == 4412)
        .map(|row| (row["spawn_guid"].as_u64().unwrap(), row))
        .collect();
    assert_eq!(
        rows.keys().copied().collect::<Vec<_>>(),
        coins.iter().map(|(guid, _)| guid).collect::<Vec<_>>(),
        "every coin row is bound, and nothing else"
    );
    let mut entries = BTreeSet::new();
    for (guid, coin) in coins.iter() {
        let row = rows[&guid];
        assert_eq!(row["legacy_npc_id"], json!(coin.legacy_npc_id), "{guid}");
        let tier = if row["name_string_id"] == 386170 {
            Tier::Rare
        } else {
            Tier::Elite
        };
        assert_eq!(coin.tier, tier, "{guid}");
        assert!(
            entries.insert(coin.entry_id),
            "entry {} twice",
            coin.entry_id
        );
        if let Some(id) = coin.legacy_npc_id {
            let id = format!("Id={id}");
            assert!(coin.source[0].evidence.contains(&id), "{guid}: {coin:?}");
        }
        let checked = coin.source.iter().any(|source| source.kind == "playtest");
        assert_eq!(checked, coin.pairing == Pairing::Playtest, "{guid}");
    }
    // Tunable (R): a sanity bound only, so retuning the reach stays a one-value data edit.
    assert!((1.0..=50.0).contains(&coins.pickup_range()));
}

#[test]
fn canary_pairs_hold() {
    let coins = committed();
    for (guid, legacy, collection, entry, pairing) in [
        (100_000_001_946, Some(1946), 267, 1937, Pairing::Playtest),
        (100_000_002_097, Some(2097), 267, 1958, Pairing::Playtest), // re-paired in Lxzxrus 301380a
        (100_000_002_112, Some(2112), 288, 2041, Pairing::Playtest), // Lxzxrus 65ec688 override
        (100_000_004_421, Some(4421), 269, 1966, Pairing::Playtest), // Lxzxrus 65ec688 override
        (100_000_004_438, Some(4438), 284, 2016, Pairing::Playtest), // Hot Hangout, not Leafy Retreat
        (100_000_004_445, Some(4445), 311, 2189, Pairing::Landmark), // Abandoned Mine
        (100_000_004_447, Some(4447), 312, 2202, Pairing::Landmark), // Vulture Alley
        (9_700_004_493, None, 288, 2038, Pairing::Playtest),
        (100_000_036_196, Some(36196), 311, 2195, Pairing::IdOrder),
        (100_000_036_199, Some(36199), 312, 2198, Pairing::Landmark), // Drake Boneyard
    ] {
        let coin = coins.by_guid(guid).expect("coin");
        assert_eq!(
            (
                coin.legacy_npc_id,
                coin.collection_id,
                coin.entry_id,
                coin.pairing
            ),
            (legacy, collection, entry, pairing)
        );
    }
}

/// T479's coins reach a player standing on them as one 35/2 AddNpc (client reader 0x00921a10)
/// carrying their row's model, name and position, through the production loader.
#[test]
fn added_coins_are_drawn_at_their_spots() {
    let spawns: Value = serde_json::from_str(
        &fs::read_to_string(content_dir().join("npc_spawns_extra.json")).unwrap(),
    )
    .unwrap();
    for guid in [9_700_004_493_u64, 100_000_036_196, 100_000_036_199,
        100_000_004_435, 100_000_095_452, 100_000_095_453,
        9_700_004_496, 9_700_004_497, 9_700_004_498] {
        let row = spawns["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["spawn_guid"] == guid)
            .expect("spawn row");
        let at = [0, 1, 2].map(|axis| row["position"][axis].as_f64().unwrap() as f32);
        let mut visibility = NpcVisibility::load(&content_dir()).unwrap();
        let packets = visibility.update(0, at).unwrap();
        let drawn: Vec<_> = packets
            .iter()
            .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
            .map(|packet| parse_add_npc(packet).unwrap())
            .filter(|npc| npc.actor_id == guid)
            .collect();
        let [npc] = drawn.as_slice() else {
            panic!("{guid}: {} AddNpc packets", drawn.len())
        };
        assert_eq!(
            (i64::from(npc.model_id), i64::from(npc.name_string_id)),
            (
                row["model_id"].as_i64().unwrap(),
                row["name_string_id"].as_i64().unwrap()
            ),
            "{guid}"
        );
        assert_eq!(npc.position[..3], at, "{guid}");
    }
}

#[test]
fn gaps_are_every_unbound_exploration_entry() {
    let catalogue = catalogue();
    let coins = committed();
    let bound: BTreeSet<i32> = coins.iter().map(|(_, coin)| coin.entry_id).collect();
    let unbound: Vec<(i32, i32)> = catalogue
        .collections()
        .iter()
        .filter(|collection| Tier::of_collection(collection.id).is_some())
        .flat_map(|collection| collection.entries.iter().map(|e| (collection.id, e.id)))
        .filter(|(_, entry)| !bound.contains(entry))
        .collect();
    let file: CoinsFile = serde_json::from_str(&committed_text()).unwrap();
    assert_eq!(file.schema_version, SCHEMA_VERSION);
    let gaps: Vec<(i32, i32)> = file
        .gaps
        .entries_without_coin
        .iter()
        .map(|gap| (gap.collection_id, gap.entry_id))
        .collect();
    assert_eq!(gaps, unbound);
    assert!(unbound.is_empty(), "missing exploration entries: {unbound:?}");
    let [note] = file.gaps.notes.as_slice() else {
        panic!("one note: {:?}", file.gaps.notes)
    };
    assert_eq!((note.entry_id, note.spawn_guid), (2039, 100_000_002_115));
    assert!(note.note.contains("cannot be reached on foot"), "{note:?}");
}

#[test]
fn existing_world_moves_follow_the_entry_not_the_reassigned_actor() {
    let edit = |guid: u64, collection: i32, entry: i32, replaces: Option<u64>| -> CoinEdit {
        serde_json::from_value(json!({
            "spawn_guid": guid, "model_id": 815, "name_string_id": 386170,
            "position": [12.0, 7.0, 20.0], "tier": "rare", "pairing": "live",
            "collection_id": collection, "entry_id": entry, "replaces": replaces,
            "source": {"kind": "reconstructed", "recorded_ms": 1, "character_guid": 2}
        })).unwrap()
    };
    // Before the correction, Bridge View was on 4467 and Swimmer's Haven had no actor.
    let old = 100_000_004_467;
    let edits = vec![
        edit(EDIT_GUID_BASE, 276, 1986, Some(old)),
        edit(EDIT_GUID_BASE + 1, 275, 1985, None),
    ];
    let catalogue = catalogue();
    let merged = CollectionCoins::merge(committed(), &catalogue, edits).unwrap();
    assert_eq!(merged.by_guid(old).unwrap().entry_id, 1978);
    for (live, entry, shipped) in [
        (EDIT_GUID_BASE, 1986, 9_700_004_498),
        (EDIT_GUID_BASE + 1, 1985, 100_000_004_488),
    ] {
        assert_eq!(merged.coin_for_entry(entry).unwrap().0, live);
        assert!(merged.by_guid(shipped).is_none());
        assert!(merged.replaced().any(|guid| guid == shipped));
        assert_eq!(merged.edit(live).unwrap().replaces, Some(shipped));
    }
    // An unrelated GUID or an omitted replacement for a previously bound entry is still wrong.
    for wrong in [Some(100_000_004_488), None] {
        let row = edit(EDIT_GUID_BASE, 276, 1986, wrong);
        assert!(CollectionCoins::merge(committed(), &catalogue, vec![row]).is_err());
    }
}

#[test]
fn loader_refuses_bad_files() {
    assert!(load_text("absent", None).unwrap().is_none());
    assert!(
        load_text("control", Some(&committed_text()))
            .unwrap()
            .is_some()
    );
    for guid in [0, EDIT_GUID_BASE] {
        let error = refusal("reserved-guid", |doc| {
            doc["records"][0]["spawn_guid"] = json!(guid);
        });
        assert!(error.contains("spawn_guid"), "{error}");
    }
    let duplicate_guid = refusal("duplicate-guid", |doc| {
        doc["records"][1]["spawn_guid"] = doc["records"][0]["spawn_guid"].clone();
    });
    assert!(duplicate_guid.contains("listed twice"), "{duplicate_guid}");
    let duplicate_entry = refusal("duplicate-entry", |doc| {
        let first = doc["records"][0].clone();
        for key in ["tier", "collection_id", "entry_id"] {
            doc["records"][1][key] = first[key].clone();
        }
    });
    assert!(duplicate_entry.contains("is bound to"), "{duplicate_entry}");
    let unknown = refusal("unknown-entry", |doc| {
        doc["records"][0]["entry_id"] = json!(999_999)
    });
    assert!(unknown.contains("not in the catalogue"), "{unknown}");
    let owner = refusal("wrong-owner", |doc| {
        doc["records"][0]["collection_id"] = json!(268)
    });
    assert!(owner.contains("belongs to"), "{owner}");
    let tier = refusal("tier-mismatch", |doc| {
        let flipped = if doc["records"][0]["tier"] == "rare" {
            "elite"
        } else {
            "rare"
        };
        doc["records"][0]["tier"] = json!(flipped);
    });
    assert!(tier.contains("coin in collection"), "{tier}");
    let field = refusal("unknown-field", |doc| doc["records"][0]["extra"] = json!(1));
    assert!(field.contains("unknown field"), "{field}");
    // 1e39 overflows f32 to infinity.
    for (name, range) in [
        ("range-0", json!(0.0)),
        ("range-negative", json!(-1.0)),
        ("range-inf", json!(1e39)),
    ] {
        let error = refusal(name, |doc| doc["pickup_range"] = range);
        assert!(error.contains("pickup_range"), "{name}: {error}");
    }
    // JSON has no NaN: json! writes it as null, which fails to parse before the bound check.
    let nan = refusal("range-nan", |doc| doc["pickup_range"] = json!(f64::NAN));
    assert!(nan.contains("null"), "{nan}");
}
