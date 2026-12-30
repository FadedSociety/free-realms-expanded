//! T459: the boombox catalogue. The shipped `boomboxes.json` is gated against the client's own
//! tables, the loader keeps rows inside their bounds, and through the real `Gameplay` route an
//! owned box binds to the item bar and a press spends nothing (T461 places the box; see its
//! gateway tests for the world side).
#[path = "support/client_assets.rs"]
mod client_assets;
#[path = "support/models.rs"]
mod models;
#[allow(dead_code)]
#[path = "support/packets.rs"]
mod packets;
#[allow(dead_code)]
#[path = "../src/restoration/piece_096.rs"]
mod piece_096;
#[path = "common/round70_content.rs"]
#[allow(dead_code)]
mod round70_content;
#[path = "support/xml.rs"]
mod xml;

use osfr_tools::{
    boombox::{Boomboxes, Catalogue},
    character_store::CharacterState,
    gameplay::{Gameplay, Outcome},
    inventory::{Inventory, InventoryItem, InventoryState, RentalState},
    inventory_v2_fixes::encode_definition_batch_v2,
    item_bar::{ItemBar, Player, use_wire},
    players::{InterestPolicy, PlayerRegistry, SessionId, ZoneInstance},
    startup_world,
};
use piece_096::{InitMessage, ItemDefinition, TypedWriter, decode_payload};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

const JINGLE: i32 = 878;
const JINGLE_ALT: i32 = 76641; // in the release table, not the Legacy catalogue
const TOTEM: i32 = 8185; // owned outright in the tests below
const REALMS_ROLL: i32 = 1180; // a rental in the captured inventory
const CLOCKWORK: i32 = 35759;
const CAMPFIRE: i32 = 9114; // Class 171 in the captured definitions, but not a boombox
const CHICKEN: i32 = 76877; // Sanctuary bundle 4859, absent from Legacy
const PLANTS_DANCE: i32 = 78_075;
const SANCTUARY_ONLY: [i32; 4] = [900059, 900060, 900061, 900063];

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn crate_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn content() -> PathBuf {
    crate_root().join("data/content")
}
fn lab(path: &str) -> PathBuf {
    crate_root().join("../../../lab").join(path)
}
/// The captured opening content: its inventory defines the captured boombox rows.
fn reference() -> PathBuf {
    lab("references/rust-opening-cooking-original-assets")
}
fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}
fn rows() -> Vec<Value> {
    let file: Value = serde_json::from_str(&read(&content().join("boomboxes.json"))).unwrap();
    file["boomboxes"].as_array().unwrap().clone()
}
fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}
fn ints(value: &Value) -> Vec<i32> {
    value.as_array().unwrap().iter().map(int).collect()
}
fn resources() -> PathBuf {
    lab("working/OSFR.Client/OSFR Client/Resources")
}
/// The texture and tint alias names of one actor definition (`.adr`). A record is
/// `03 04 <hash> 04 <len> <alias> 00`, then `05 04 <r> 06 04 <g> 07 04 <b> 08 01 <flag>` for a
/// tint alias, or `05 <len> <texture>.dds 00` for a texture alias (the client's
/// `TintAliasesRead` / `TextureAliasesRead`).
fn adr_look(bytes: &[u8]) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut textures, mut tints) = (BTreeSet::new(), BTreeSet::new());
    let mut i = 0;
    while i + 8 < bytes.len() {
        if bytes[i] != 3 || bytes[i + 1] != 4 || bytes[i + 6] != 4 {
            i += 1;
            continue;
        }
        let start = i + 8;
        let Some(end) = bytes[start..].iter().position(|byte| *byte == 0) else {
            break;
        };
        let end = start + end;
        let alias = String::from_utf8_lossy(&bytes[start..end]).into_owned();
        let after = end + 1;
        if bytes.get(after) == Some(&5) {
            if bytes.get(after + 1) == Some(&4) {
                tints.insert(alias);
            } else {
                let texture_start = after + 2;
                if let Some(tail) = bytes.get(texture_start..) {
                    if let Some(length) = tail.iter().position(|byte| *byte == 0) {
                        let texture = &tail[..length];
                        if texture.to_ascii_lowercase().ends_with(b".dds") {
                            textures.insert(alias);
                        }
                    }
                }
            }
        }
        i = end;
    }
    (textures, tints)
}
/// The client effect id of each `PFX_music_boombox_<colour>` definition.
fn music_effect_colours() -> BTreeSet<(i32, String)> {
    let text = read(&resources().join("ActorCompositeEffectDefinitions.xml"));
    let mut found = BTreeSet::new();
    for line in text
        .lines()
        .filter(|line| line.contains("PFX_music_boombox_"))
    {
        let name = line
            .split("name=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let id = line
            .split("id=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        found.insert((
            id.parse().unwrap(),
            name.trim_start_matches("PFX_music_boombox_").to_owned(),
        ));
    }
    found
}
fn temp_dir() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "osfr-boombox-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn every_model_is_a_client_model() {
    let models = models::read_models();
    for row in rows() {
        let mut ids = vec![int(&row["model_id"])];
        ids.extend(
            [int(&row["transform_model_id"])]
                .into_iter()
                .filter(|id| *id != 0),
        );
        // clip_ms and clips are keyed by the dancer's player model.
        for field in ["clip_ms", "clips"] {
            ids.extend(
                row[field]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(k, _)| k.parse::<i32>().unwrap()),
            );
        }
        for id in ids {
            assert!(
                models.contains_key(&i64::from(id)),
                "{}: model {id}",
                row["item_id"]
            );
        }
    }
    assert!(models[&1941].contains("human_m_realmsroll.adr"));
    assert!(models[&1973].contains("mkt_boombox_realmsroll_01.adr"));
}

#[test]
fn every_dance_is_a_client_animation_slot_or_group() {
    let slots = xml::ids(&resources().join("AnimationTypes.xml"), "AnimationSlot");
    let groups = xml::ids(&resources().join("AnimationGroups.xml"), "AnimationGroup");
    assert!(
        slots.contains(&3531) && groups.contains(&3200),
        "the parser reads both tables"
    );
    for row in rows() {
        let standing = int(&row["standing_animation_id"]);
        // One source per kind: a synchronized row's sequence is the steps it plays, a transform
        // row's one entry is its base dance, and an independent row's dance ids are its `clips`.
        let dances = row.get("dance_sequence").map_or_else(Vec::new, ints);
        assert_eq!(
            !dances.is_empty(),
            row["kind"] != "independent",
            "{}: only a dance row has a dance_sequence",
            row["item_id"]
        );
        if row["kind"] == "transform" {
            assert_eq!(dances.len(), 1, "{}: one transform dance", row["item_id"]);
        }
        for id in dances
            .into_iter()
            .chain([standing].into_iter().filter(|id| *id != 0))
        {
            assert!(
                slots.contains(&id) || groups.contains(&id),
                "{}: {id}",
                row["item_id"]
            );
        }
    }
}

#[test]
fn every_song_is_a_client_effect_definition_named_for_its_colour() {
    let effects = xml::ids(
        &resources().join("ActorCompositeEffectDefinitions.xml"),
        "EffectDefinition",
    );
    let colours: Vec<(String, i32)> = music_effect_colours()
        .into_iter()
        .map(|(id, colour)| (colour, id))
        .collect();
    let mut songs = 0;
    for row in rows() {
        for tint in row["tints"].as_array().unwrap() {
            let id = int(&tint["song_effect_id"]);
            if id == 0 {
                continue;
            }
            assert!(effects.contains(&id), "{}: effect {id}", row["item_id"]);
            let colour = tint["alias"].as_str().unwrap().to_ascii_lowercase();
            let (client_colour, _) = colours
                .iter()
                .find(|(_, effect)| *effect == id)
                .unwrap_or_else(|| panic!("{}: effect {id}", row["item_id"]));
            assert_eq!(
                colour, *client_colour,
                "{}: tint {} and effect {id}",
                row["item_id"], tint["alias"]
            );
            songs += 1;
        }
    }
    assert_eq!(songs, 6, "PFX_music_boombox_red.._yellow (16448-16453)");
}

/// Every `<AnimationSlot name="..." id="N">` of `AnimationTypes.xml`.
fn animation_slot_ids() -> std::collections::HashMap<String, i32> {
    let text = read(&lab(
        "working/OSFR.Client/OSFR Client/Resources/AnimationTypes.xml",
    ));
    text.split("<AnimationSlot")
        .skip(1)
        .filter_map(|slot| {
            let tag = &slot[..slot.find('>')? + 1];
            let name = tag.split("name=\"").nth(1)?.split('"').next()?.to_string();
            let at = tag.find(" id=\"")? + 5;
            let id = tag[at..].split('"').next()?.parse().ok()?;
            Some((name, id))
        })
        .collect()
}

/// The slot names of one `<AnimationGroup ... id="N">`.
fn animation_group_slots(group: i32) -> Vec<String> {
    let text = read(&lab(
        "working/OSFR.Client/OSFR Client/Resources/AnimationGroups.xml",
    ));
    let element = text
        .split("<AnimationGroup")
        .skip(1)
        .find(|element| {
            element
                .split('>')
                .next()
                .is_some_and(|tag| tag.contains(&format!("id=\"{group}\"")))
        })
        .unwrap_or_else(|| panic!("group {group}"));
    let body = &element[..element.find("</AnimationGroup>").unwrap()];
    body.split("<AnimationSlot")
        .skip(1)
        .filter_map(|slot| {
            let tag = &slot[..slot.find('>')? + 1];
            let at = tag.find("name=\"")? + 6;
            Some(tag[at..].split('"').next()?.to_string())
        })
        .collect()
}

/// Whether `adr` maps `slot` to one of the model's own `_emo_dance_` clips. The actor definition
/// stores each mapping as `[len]slot\0\x02[len]file\0`; the length counts the trailing NUL.
fn adr_plays(adr: &[u8], model: &str, slot: &str) -> bool {
    let needle = format!("{slot}\0\u{2}").into_bytes();
    let prefix = format!("{model}_emo_dance_").into_bytes();
    let mut from = 0;
    while let Some(found) = adr[from..]
        .windows(needle.len())
        .position(|window| window == needle)
    {
        let rest = &adr[from + found + needle.len()..];
        if let Some((&length, tail)) = rest.split_first() {
            let end = usize::from(length).min(tail.len());
            let name = tail[..end].strip_suffix(&[0]).unwrap_or(&tail[..end]);
            if name.starts_with(&prefix) && name.ends_with(b".gr2") {
                return true;
            }
        }
        from += found + 1;
    }
    false
}

/// T494: for each independent row and the four player models, the client data alone rebuilds the
/// clip set, and it is exactly Sanctuary's measured list with the measured lengths.
#[test]
fn the_independent_clip_sets_are_rebuilt_from_the_client() {
    let ids = animation_slot_ids();
    let models = models::read_models();
    let assets =
        client_assets::Assets::open().expect("the private extracted client assets are present");
    let sanctuary: Value = serde_json::from_str(&read(&lab(
        "references/Sanctuary-main-20261019/src/Resources/Consumables.json",
    )))
    .unwrap();
    let mut independent = 0;
    for row in rows() {
        if row["kind"] != "independent" {
            continue;
        }
        independent += 1;
        let item = int(&row["item_id"]);
        let slots = animation_group_slots(int(&row["standing_animation_id"]));
        assert!(slots.len() >= 5, "{item}: the item's dance group has slots");
        let shaped = row["clips"].as_object().unwrap();
        assert_eq!(shaped.len(), 4, "{item}: the four player models");
        let measured = sanctuary["Boomboxes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|measured| measured["ItemId"] == item)
            .unwrap_or_else(|| panic!("{item} in Sanctuary's Consumables.json"));
        for (model, clips) in shaped {
            let model: i32 = model.parse().unwrap();
            let name = models[&i64::from(model)]
                .iter()
                .find_map(|file| file.strip_suffix(".adr"))
                .unwrap_or_else(|| panic!("{item}: model {model} has no .adr"));
            let adr = assets.read(&format!("{name}.adr"));
            let mut rebuilt: Vec<i32> = slots
                .iter()
                .filter(|slot| adr_plays(&adr, name, slot))
                .map(|slot| ids[slot])
                .collect();
            rebuilt.sort_unstable();
            let mut ids_shipped = clips
                .as_array()
                .unwrap()
                .iter()
                .map(|clip| int(&clip["animation_id"]))
                .collect::<Vec<_>>();
            ids_shipped.sort_unstable();
            assert_eq!(ids_shipped, rebuilt, "{item} model {model}: rebuilt ids");
            let durations = &measured["IndependentDanceDurationsMs"][model.to_string()];
            let mut want: Vec<i32> = durations
                .as_object()
                .unwrap()
                .keys()
                .map(|key| key.parse().unwrap())
                .collect();
            want.sort_unstable();
            assert_eq!(rebuilt, want, "{item} model {model}: Sanctuary's list");
            for clip in clips.as_array().unwrap() {
                let animation = int(&clip["animation_id"]);
                let key = animation.to_string();
                assert_eq!(
                    durations[key.as_str()].as_u64(),
                    Some(u64::from(int(&clip["ms"]) as u32)),
                    "{item} model {model}: clip {animation}"
                );
            }
        }
    }
    assert_eq!(independent, 3, "Randomizer, Realmshake and XVD-S");
}

/// One row of the reference item definitions (W84's item catalogue source).
#[derive(Deserialize)]
struct ItemRow {
    #[serde(rename = "Id")]
    id: i32,
    #[serde(rename = "Class", default)]
    class: i32,
    #[serde(rename = "ModelName", default)]
    model: String,
    #[serde(rename = "TextureAlias", default)]
    texture: String,
    #[serde(rename = "TintAlias", default)]
    tint: String,
}

#[test]
fn the_catalogue_is_exactly_the_client_boombox_items_with_their_model_and_item_provenance() {
    let path = lab("references/FreeRealms-Legacy/src/Resources/ClientItemDefinitions.json");
    let mut items: Vec<ItemRow> = serde_json::from_str(read(&path).trim_start_matches('\u{feff}'))
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let chicken = typed_row(
        &Inventory::load(&crate_root().join("data/release"), None).unwrap(),
        CHICKEN,
    );
    items.push(ItemRow {
        id: chicken.id,
        class: chicken.class,
        model: chicken.model_name,
        texture: chicken.texture_alias,
        tint: chicken.tint_alias,
    });
    let mut boxes: Vec<_> = items
        .iter()
        .filter(|i| i.class == 171)
        .map(|i| i.id)
        .collect();
    boxes.extend([JINGLE_ALT, PLANTS_DANCE]);
    boxes.sort_unstable();
    let rows = rows();
    let mut listed: Vec<_> = rows.iter().map(|row| int(&row["item_id"])).collect();
    listed.sort_unstable();
    assert_eq!(
        listed, boxes,
        "the Legacy Class 171 items, Chicken, the release Jingle Bell variant and Plants Dance"
    );
    assert!(SANCTUARY_ONLY.iter().all(|id| !listed.contains(id)));
    let models = models::read_models();
    for row in &rows {
        let id = int(&row["item_id"]);
        if id == PLANTS_DANCE {
            let measured = lab("references/Sanctuary-main-20261019/src/Resources/Consumables.json");
            let data: Value = serde_json::from_str(read(&measured).trim_start_matches('\u{feff}')).unwrap();
            let source = data["Boomboxes"].as_array().unwrap().iter()
                .find(|entry| entry["ItemId"] == id).unwrap();
            assert_eq!(row["model_id"], source["ModelId"]);
            assert_eq!(row["dance_sequence"], source["DanceSequence"]);
            assert_eq!(row["clip_ms"], source["DanceDurationsMs"]);
            assert_eq!(row["blend_ms"], source["DanceBlendMs"]);
            assert_eq!(row["kind"], "synchronized");
            continue;
        }
        let legacy_id = if id == JINGLE_ALT { JINGLE } else { id };
        let item = items.iter().find(|i| i.id == legacy_id).unwrap();
        // Legacy points Chiller at Realmshake and Pop-Dance at Chiller. The
        // PC image sets and the measured animation rows identify their actors.
        let file = match id {
            69_825 => "bw_boombox_01.adr",
            76_927 => "mkt_boombox_kpop_01.adr",
            _ => item.model.as_str(),
        };
        if !file.is_empty() {
            let shown = &models[&row["model_id"].as_i64().unwrap()];
            assert!(shown.contains(&file.to_ascii_lowercase()), "{}", item.id);
        }
        // The item's own aliases are provenance only: an actor's alias must name an alias the
        // model `.adr` defines (the look test below), so the item row stays in `source` instead.
        let source = serde_json::to_string(&row["source"]).unwrap();
        if !item.texture.is_empty() {
            assert!(source.contains(&item.texture), "{}: item texture", item.id);
        }
        assert!(source.contains(&item.tint), "{}: item tint", item.id);
    }
}

/// T712: every placed box's AddNpc must carry aliases the actor's own `.adr` defines. The client
/// resolves `texture_alias`/`tint_alias` against that definition (`TextureAliasesRead`
/// `007e2500`, `TintAliasesRead` `007e2940`) and falls back to the default skin for an unknown
/// alias (T508); the Rainbow Randomizer's six random tints are that model's own six colours.
#[test]
fn every_boombox_wears_an_alias_its_client_model_defines() {
    let models = models::read_models();
    let assets =
        client_assets::Assets::open().expect("the private extracted client assets are present");
    for row in rows() {
        let model = row["model_id"].as_i64().unwrap();
        let file = models[&model]
            .iter()
            .find(|name| name.ends_with(".adr"))
            .unwrap_or_else(|| panic!("{}: model {model} has no .adr", row["item_id"]));
        let (textures, tints) = adr_look(&assets.read(file));
        let texture = row["texture_alias"].as_str().unwrap();
        assert!(
            texture.is_empty() || textures.contains(texture),
            "{}: texture {texture:?} is not one of {file}'s {textures:?}",
            row["item_id"]
        );
        for tint in row["tints"].as_array().unwrap() {
            let alias = tint["alias"].as_str().unwrap();
            assert!(
                alias.is_empty() || tints.contains(alias),
                "{}: tint {alias:?} is not one of {file}'s {tints:?}",
                row["item_id"]
            );
        }
    }
    // The randomizer's six colours, paired with the six colour songs in the data.
    let rainbow = rows()
        .into_iter()
        .find(|row| int(&row["item_id"]) == 1913)
        .unwrap();
    let aliases: Vec<_> = rainbow["tints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tint| tint["alias"].as_str().unwrap())
        .collect();
    assert_eq!(
        aliases,
        ["Red", "Blue", "Green", "Orange", "Purple", "Yellow"]
    );
}

/// The shipped file with one edit, loaded from a scratch content directory.
fn load_with(edit: fn(&mut Value)) -> io::Result<Catalogue> {
    let mut file: Value = serde_json::from_str(&read(&content().join("boomboxes.json"))).unwrap();
    edit(&mut file);
    let dir = temp_dir();
    fs::write(
        dir.join("boomboxes.json"),
        serde_json::to_vec(&file).unwrap(),
    )
    .unwrap();
    let loaded = Catalogue::load(&dir);
    let _ = fs::remove_dir_all(&dir);
    loaded
}

#[test]
fn the_loader_refuses_rows_out_of_bounds_and_a_missing_file_is_empty() {
    // Canary: the shipped file loads as is, and so does an untouched copy.
    let shipped = Catalogue::load(&content()).unwrap();
    assert!(shipped.get(TOTEM).is_some() && shipped.get(CAMPFIRE).is_none());
    assert_eq!(load_with(|_| {}).unwrap(), shipped);
    let cases: [(&str, fn(&mut Value)); 47] = [
        ("range 0", |f| f["boomboxes"][0]["range_m"] = json!(0)),
        ("range 51", |f| f["boomboxes"][0]["range_m"] = json!(51)),
        ("spawn offset 11", |f| {
            f["boomboxes"][0]["spawn_offset_m"] = json!(11)
        }),
        ("recast 2999", |f| {
            f["boomboxes"][0]["recast_ms"] = json!(2999)
        }),
        ("duration 0", |f| {
            f["boomboxes"][0]["duration_ms"] = json!(0)
        }),
        ("duration 600001", |f| {
            f["boomboxes"][0]["duration_ms"] = json!(600_001)
        }),
        ("clip 0", |f| {
            f["boomboxes"][0]["clip_ms"]["1"][0] = json!(0)
        }),
        ("clip per step missing", |f| {
            f["boomboxes"][0]["clip_ms"]["1"] = json!([4834])
        }),
        ("item id 0", |f| f["boomboxes"][0]["item_id"] = json!(0)),
        ("model id 0", |f| f["boomboxes"][0]["model_id"] = json!(0)),
        ("dance id 0", |f| {
            f["boomboxes"][0]["dance_sequence"][0] = json!(0)
        }),
        ("synchronized without a dance sequence", |f| {
            f["boomboxes"][0]
                .as_object_mut()
                .unwrap()
                .remove("dance_sequence");
        }),
        ("independent with a dance sequence", |f| {
            f["boomboxes"][2]["dance_sequence"] = json!([3201, 3211])
        }),
        ("no tints", |f| f["boomboxes"][0]["tints"] = json!([])),
        ("duplicate tint alias", |f| {
            let first = f["boomboxes"][2]["tints"][0]["alias"].clone();
            f["boomboxes"][2]["tints"][1]["alias"] = first;
        }),
        ("negative song effect", |f| {
            f["boomboxes"][2]["tints"][0]["song_effect_id"] = json!(-1)
        }),
        ("unknown tint field", |f| {
            f["boomboxes"][2]["tints"][0]["colour"] = json!(1)
        }),
        ("texture alias over 4096", |f| {
            f["boomboxes"][0]["texture_alias"] = json!("x".repeat(4097))
        }),
        ("transform without a model", |f| {
            f["boomboxes"][1]["transform_model_id"] = json!(0)
        }),
        ("transform without a dance sequence", |f| {
            f["boomboxes"][1]
                .as_object_mut()
                .unwrap()
                .remove("dance_sequence");
        }),
        ("transform with two dances", |f| {
            f["boomboxes"][1]["dance_sequence"] = json!([3541, 3542])
        }),
        ("transform with clip lengths", |f| {
            f["boomboxes"][1]["clip_ms"]["1941"] = json!([12667])
        }),
        ("no provenance", |f| f["boomboxes"][0]["source"] = json!([])),
        ("unknown field", |f| f["boomboxes"][0]["price"] = json!(1)),
        ("duplicate item id", |f| {
            let copy = f["boomboxes"][0].clone();
            f["boomboxes"].as_array_mut().unwrap().push(copy);
        }),
        ("65 rows", |f| {
            let rows = f["boomboxes"].as_array_mut().unwrap();
            let template = rows[0].clone();
            for n in rows.len()..65 {
                let mut row = template.clone();
                row["item_id"] = json!(100_000 + n);
                rows.push(row);
            }
        }),
        ("over 256 KiB", |f| {
            f["boomboxes"][0]["source"][0]["evidence"] = json!("x".repeat(256 * 1024));
        }),
        ("independent without clips", |f| {
            f["boomboxes"][2]["clips"] = json!({})
        }),
        ("independent without the field", |f| {
            f["boomboxes"][2].as_object_mut().unwrap().remove("clips");
        }),
        ("clips on a synchronized row", |f| {
            f["boomboxes"][0]["clips"] = f["boomboxes"][2]["clips"].clone()
        }),
        ("clip ms 0", |f| {
            f["boomboxes"][2]["clips"]["1"][0]["ms"] = json!(0)
        }),
        ("clip ms 600001", |f| {
            f["boomboxes"][2]["clips"]["1"][0]["ms"] = json!(600_001)
        }),
        ("clip animation 0", |f| {
            f["boomboxes"][2]["clips"]["1"][0]["animation_id"] = json!(0)
        }),
        ("duplicate clip id", |f| {
            let first = f["boomboxes"][2]["clips"]["1"][0]["animation_id"].clone();
            f["boomboxes"][2]["clips"]["1"][1]["animation_id"] = first;
        }),
        ("empty clip table", |f| {
            f["boomboxes"][2]["clips"]["1"] = json!([])
        }),
        ("clip model 0", |f| {
            f["boomboxes"][2]["clips"]["0"] = f["boomboxes"][2]["clips"]["1"].clone()
        }),
        ("independent standing 0", |f| {
            f["boomboxes"][2]["standing_animation_id"] = json!(0)
        }),
        ("unknown clip field", |f| {
            f["boomboxes"][2]["clips"]["1"][0]["loop"] = json!(true)
        }),
        ("257 clips", |f| {
            let clips: Vec<Value> = (1..=257)
                .map(|id| json!({"animation_id": id, "ms": 1_000}))
                .collect();
            f["boomboxes"][2]["clips"]["1"] = Value::Array(clips);
        }),
        // T537: the top-level `pets` block.
        ("pet animation 0", |f| {
            f["pets"]["pet_dance_animation_id"] = json!(0)
        }),
        ("pet dance 0", |f| f["pets"]["pet_dance_ms"] = json!(0)),
        ("pet dance 600001", |f| {
            f["pets"]["pet_dance_ms"] = json!(600_001)
        }),
        ("pet gap inverted", |f| {
            f["pets"]["pet_gap_ms"]["min_ms"] = json!(2_001)
        }),
        ("pet gap 600001", |f| {
            f["pets"]["pet_gap_ms"]["max_ms"] = json!(600_001)
        }),
        ("pet block without provenance", |f| {
            f["pets"]["source"] = json!([])
        }),
        ("unknown pet field", |f| f["pets"]["gap_ms"] = json!(1)),
        ("pets not an object", |f| f["pets"] = json!(1)),
    ];
    for (why, edit) in cases {
        assert!(load_with(edit).is_err(), "{why}");
    }
    let empty = temp_dir();
    assert_eq!(Catalogue::load(&empty).unwrap(), Catalogue::default());
    let _ = fs::remove_dir_all(&empty);
}

/// T537: the `pets` block is the client's own dance on Sanctuary's measured clock; a file without
/// it keeps the pet dance off, and the boxes still load.
#[test]
fn the_pets_block_is_the_client_dance_and_absent_means_off() {
    let shipped = Catalogue::load(&content()).unwrap();
    let pets = shipped.pet_dance().expect("the shipped file has the block");
    assert_eq!(
        (
            pets.pet_dance_animation_id,
            pets.pet_dance_ms,
            pets.pet_gap_ms.min_ms,
            pets.pet_gap_ms.max_ms,
        ),
        (3_201, 4_000, 500, 2_000)
    );
    assert!(!pets.source.is_empty(), "provenance rides with the values");
    // 3201 is a client animation slot and a group whose one member slot carries that same name, so
    // the client resolves it whichever table it looks in.
    assert_eq!(animation_slot_ids()["emo_dance_basic"], 3_201);
    assert_eq!(
        animation_group_slots(3_201),
        [String::from("emo_dance_basic")]
    );
    // Without the block the feature is off and the rows still load.
    let absent = load_with(|file| {
        file.as_object_mut().unwrap().remove("pets");
    })
    .unwrap();
    assert!(absent.pet_dance().is_none());
    assert_eq!(absent.get(TOTEM).map(|row| row.item_id), Some(TOTEM));
}

fn who() -> CharacterState {
    CharacterState {
        guid: 1,
        zone_id: 0,
        position: [-440.0, 0.8, 1292.0],
        rotation: [1.0, 0.0, 0.0],
    }
}
fn msg(main: u16, sub: u16, fields: &[i32]) -> Vec<u8> {
    let mut bytes = [main.to_le_bytes(), sub.to_le_bytes()].concat();
    for field in fields {
        bytes.extend(field.to_le_bytes());
    }
    bytes
}
fn assign(slot: i32, instance: i32) -> Vec<u8> {
    msg(42, 6, &[slot, instance])
}
/// 36/10 on the item bar, aimed at the player (guid 1).
fn cast(slot: i32) -> Vec<u8> {
    let mut bytes = msg(36, 10, &[2, slot, 0]);
    bytes.extend(1u64.to_le_bytes());
    bytes
}
fn owned(id: i32, definition_id: i32, consumed_count: u32, rented: bool) -> InventoryItem {
    InventoryItem {
        definition_id,
        tint: 0,
        id,
        count: 1,
        consumed_count,
        stored_count: 0,
        last_cast_time: i64::from(i32::MAX),
        rental: rented.then_some(RentalState {
            expiration: 0,
            upsells: 0,
            bundle_id: 3761,
        }),
        ability_count: 0,
        activate_enabled: false,
    }
}
/// The captured opening inventory plus `items` as (definition, consumed, rented), with fresh ids.
fn inventory_with(items: &[(i32, u32, bool)]) -> (InventoryState, Vec<i32>) {
    let mut state = Inventory::load(&reference(), None).unwrap().state().clone();
    let first = state.items.iter().map(|i| i.id).max().unwrap_or(0) + 1000;
    let ids: Vec<i32> = (first..).take(items.len()).collect();
    for (&(definition, consumed, rented), &id) in items.iter().zip(&ids) {
        state.items.push(owned(id, definition, consumed, rented));
    }
    (state, ids)
}
fn slots(replies: &[Vec<u8>]) -> Vec<use_wire::ActionBarSlotUpdate> {
    replies
        .iter()
        .filter(|r| r.starts_with(&[38, 0, 25, 0]))
        .filter_map(|r| use_wire::decode_slot_update(r))
        .filter(|s| s.bar == 2)
        .collect()
}
fn failed(out: &Outcome) -> bool {
    out.replies.len() == 1 && out.replies[0].starts_with(&[36, 0, 1, 0])
}

/// The server's definition row for `id` read back with the typed 35/37 reader (`piece_096`), so
/// the picker fields come from the one canonical layout and move with it.
fn typed_row(inventory: &Inventory, id: i32) -> ItemDefinition {
    let record = inventory
        .definition_record(id)
        .expect("a catalogue definition");
    let batch = encode_definition_batch_v2(&[record.to_vec()], &[]).expect("the row encodes");
    let Ok(InitMessage::ItemDefinitions(rows)) =
        decode_payload(TypedWriter::ItemDefinitions.slot(), &batch)
    else {
        panic!("{id}: the row must match the reader layout");
    };
    rows.items.into_iter().next().expect("one row")
}
/// The picker's gates on a definition (`ConsumablesDataSourceHasRows` `00c31de0`): type
/// (`+0x6c`) 1, activatable ability (`+0x8c`) positive, gender usage (`+0x68`) 0 = any
/// (`00bae6a0`), and no equipment slot (`+0x30`, which `008e3760` fills from wire word 10).
fn picker_fields(row: &ItemDefinition) -> (i32, bool, i32, i32) {
    (
        row.item_type,
        row.activatable_ability_id > 0,
        row.gender_usage,
        row.slot,
    )
}

/// T702: the client's bar picker (`ConsumablesDataSourceHasRows` `00c31de0`) keeps a row when the
/// definition's type (`+0x6c`) is 1, its activatable ability (`+0x8c`) is positive, its gender
/// usage (`+0x68`) fits (`00bae6a0`) and a unit is left; the equipment window's Consumables tab
/// reads the same ability as column 10, named `isConsumable` (`00cb1500` case 10), and its row
/// click sends 42/6. Pin those fields on the definition the server sends for every catalogue
/// boombox, using the release table for items absent from the merged catalogue.
#[test]
fn every_shipped_boombox_definition_keeps_the_client_picker_fields() {
    let mut merged = Inventory::load(&round70_content::source(), None).unwrap();
    let mut release = Inventory::load(&crate_root().join("data/release"), None).unwrap();
    for row in rows() {
        let id = int(&row["item_id"]);
        let inventory = if matches!(id, JINGLE_ALT | CHICKEN | PLANTS_DANCE) {
            &mut release
        } else {
            &mut merged
        };
        let granted = inventory.grant(0, id, 1).unwrap();
        // The 38/2 ItemAdd carries the definition record itself, so the typed row below is the
        // definition the client reads for the new instance.
        let record = inventory.definition_record(id).unwrap();
        assert!(
            packets::packet(&granted.replies, 38, 2).ends_with(record),
            "{id}: the 38/2 inline definition is the catalogue record"
        );
        // Lead decision: keep slot 0. It leaves the Stuff pane's equip state at 0, so that pane
        // shows no action; the Consumables tab is the binding route.
        let definition = typed_row(inventory, id);
        assert!(
            picker_fields(&definition) == (1, true, 0, 0),
            "{id}: type 1, ability > 0, gender any, slot 0"
        );
        if id == PLANTS_DANCE {
            assert!(definition.no_trade && !definition.single_use);
            assert_eq!((definition.class, definition.category_id), (171, 3));
        }
        // The picker's fourth gate: a unit must be left (`00c31de0`).
        let item = inventory
            .state()
            .items
            .iter()
            .find(|item| item.definition_id == id)
            .unwrap();
        assert!(
            i64::from(item.count) - i64::from(item.stored_count) - i64::from(item.consumed_count)
                > 0,
            "{id}: count - stored - consumed"
        );
    }
}

#[test]
fn release_jingle_bell_variant_and_chicken_place_their_own_boxes_without_spending_them() {
    let mut inventory = Inventory::load(&crate_root().join("data/release"), None).unwrap();
    let identity = |id| {
        let item = typed_row(&inventory, id);
        (
            item.name_id,
            item.description_id,
            item.icon_id,
            item.class,
            picker_fields(&item),
            item.activatable_ability_id,
            item.single_use,
        )
    };
    assert_eq!(identity(JINGLE_ALT), identity(JINGLE));

    let boxes = Catalogue::load(&content()).unwrap();
    let original = boxes.get(JINGLE).unwrap();
    let alternate = boxes.get(JINGLE_ALT).unwrap();
    assert_eq!(alternate.model_id, original.model_id);
    assert_eq!(alternate.kind, original.kind);
    assert_eq!(alternate.dance_sequence, original.dance_sequence);
    assert_eq!(alternate.clip_ms, original.clip_ms);
    assert_eq!(alternate.blend_ms, original.blend_ms);
    assert_eq!(alternate.tints, original.tints);

    let chicken = typed_row(&inventory, CHICKEN);
    assert_eq!(
        (chicken.name_id, chicken.description_id, chicken.icon_id),
        (29788, 29793, 6822)
    );
    assert_eq!(chicken.activatable_ability_id, 5934);
    assert!(!chicken.single_use);
    let dance = boxes.get(CHICKEN).unwrap();
    assert_eq!(dance.model_id, 3408);
    assert_eq!(dance.dance_sequence, [35010, 35020, 35030, 35040, 35050]);

    let mut bar = ItemBar::load(&content(), Arc::new(boxes), None).unwrap();
    for (slot, id) in [(0, JINGLE_ALT), (1, CHICKEN)] {
        let instance = inventory.grant(0, id, 1).unwrap().granted[0].0;
        bar.handle(&assign(slot, instance), &mut inventory, &ME, 0)
            .unwrap();
        let used = bar
            .handle(&cast(slot), &mut inventory, &ME, 1_000)
            .unwrap()
            .unwrap();
        assert_eq!(used.boombox, Some(id));
        assert!(!used.changed);
        assert_eq!(slots(&used.replies)[0].quantity, 1);
    }
}

/// T702: the granted instance binds through 42/6, its 38/25 shows it, and 36/10 on that slot
/// reaches the T461 placement path. The Small Health Potion is the other type-1, slot-0 item that
/// already binds and uses, so its definition keeps the same picker fields.
#[test]
fn a_granted_boombox_binds_and_presses_through_t461() {
    let mut inventory = Inventory::load(&reference(), None).unwrap();
    let potion = typed_row(&inventory, 11002);
    assert_eq!(
        picker_fields(&potion),
        (1, true, 0, 0),
        "the potion picker fields"
    );
    assert_eq!(potion.activatable_ability_id, 4696, "the potion's ability");
    let outcome = inventory.grant(0, 1913, 1).unwrap();
    packets::packet(&outcome.replies, 38, 2);
    let item = inventory
        .state()
        .items
        .iter()
        .find(|item| item.definition_id == 1913)
        .unwrap();
    assert_eq!(
        (item.count, item.consumed_count, item.stored_count),
        (1, 0, 0),
        "the picker's count - stored - consumed"
    );
    let instance = item.id;

    let mut saved = Gameplay::load(&reference(), None).unwrap().state();
    saved.inventory = inventory.state().clone();
    let mut game = Gameplay::load(&reference(), Some(saved)).unwrap();
    game.initialize_world(&who(), 0).unwrap();
    let bound = game
        .handle_in_world(&assign(0, instance), &who(), 1_000)
        .unwrap();
    let slot = slots(&bound.replies)[0];
    assert!(
        !slot.is_empty && slot.server_enabled && slot.quantity == 1,
        "the bar shows the granted box"
    );
    let pressed = game.handle_in_world(&cast(0), &who(), 2_000).unwrap();
    assert_eq!(pressed.boombox, Some(1913), "36/10 places the box");

    // T712: the row the press lookup returns places a box whose AddNpc carries the row's look.
    // A colour's song and tint are one pick, so the tune always matches the box's tint.
    let zone = ZoneInstance {
        zone_id: 0,
        instance_id: 0,
    };
    let at = [-440.0, 0.8, 1292.0];
    let mut players = PlayerRegistry::new(InterestPolicy::new(100.0, 16).unwrap());
    players.join(SessionId(1), 1, 600, zone, at, 0.0).unwrap();
    for row in rows() {
        let item = int(&row["item_id"]);
        let row = game.boombox_row(item).expect("the pressed row");
        let (texture, tint_id, tints) = (row.texture_alias.clone(), row.tint_id, row.tints.clone());
        let mut live = Boomboxes::default();
        let duration = u64::from(row.duration_ms);
        let sends = live.spawn(row, 600, zone, at, 0.0, 0, &players);
        let packets: Vec<_> = sends
            .iter()
            .filter(|(who, _)| *who == SessionId(1))
            .map(|(_, packet)| packet)
            .collect();
        let npc = startup_world::parse_add_npc(packets[0]).unwrap();
        if let Some(model) = match item {
            69_825 => Some(1062),
            76_927 => Some(4076),
            76_935 => Some(4428),
            _ => None,
        } {
            assert_eq!((npc.model_id, npc.animation_id), (model, 2100));
            assert!(!packets.iter().any(|p| p.starts_with(&[35, 0, 41, 0])));
            let ended = live.tick(duration, &mut players);
            let remove = osfr_tools::encounter::SharedFieldState::removal(npc.actor_id);
            assert!(ended.contains(&(SessionId(1), remove)));
            assert!(live.tick(duration + 1, &mut players).is_empty());
        }
        assert_eq!(
            (npc.texture_alias.as_str(), npc.tint_id),
            (texture.as_str(), tint_id),
            "{item}: the row's texture and tint id"
        );
        let tint = tints
            .iter()
            .find(|tint| tint.alias == npc.tint_alias)
            .unwrap_or_else(|| panic!("{item}: tint {:?} is not one of the row's", npc.tint_alias));
        if tint.song_effect_id > 0 {
            let song = packets
                .iter()
                .find(|packet| packet.starts_with(&[35, 0, 41, 0]))
                .expect("the colour's song");
            assert_eq!(
                i32::from_le_bytes(song[16..20].try_into().unwrap()),
                tint.song_effect_id,
                "{item}: the song belongs to the tint"
            );
        }
    }
}

#[test]
fn an_owned_boombox_binds_and_a_press_spends_nothing() {
    let (state, ids) = inventory_with(&[
        (TOTEM, 0, false),
        (REALMS_ROLL, 0, true),
        (CLOCKWORK, 1, false),
        (CAMPFIRE, 0, false),
    ]);
    let mut saved = Gameplay::load(&reference(), None).unwrap().state();
    saved.inventory = state;
    let mut game = Gameplay::load(&reference(), Some(saved)).unwrap();
    game.initialize_world(&who(), 0).unwrap();

    // A rented or used-up box is refused, and the bar stays byte-identical.
    for (why, id) in [("rental", ids[1]), ("none left", ids[2])] {
        let before = game.state().item_bar;
        let out = game.handle_in_world(&assign(0, id), &who(), 500).unwrap();
        assert!(!out.changed, "{why}");
        assert!(
            out.replies[0].starts_with(&[15, 0, 3, 0]),
            "{why}: chat line first"
        );
        assert!(slots(&out.replies).iter().all(|s| s.is_empty), "{why}");
        let after = game.state().item_bar;
        assert_eq!(after, before, "{why}");
        assert_eq!(
            serde_json::to_vec(&after).unwrap(),
            serde_json::to_vec(&before).unwrap()
        );
    }

    // The Class 171 campfire now binds as a pet trial, not a music box.
    let camp = game.handle_in_world(&assign(0, ids[3]), &who(), 750).unwrap();
    assert!(camp.changed && slots(&camp.replies)[0].server_enabled);
    assert!(game.boombox_row(CAMPFIRE).is_none());

    // The owned box binds, shown enabled with its count and no recast yet.
    let bound = game
        .handle_in_world(&assign(0, ids[0]), &who(), 1_000)
        .unwrap();
    assert!(bound.changed && bound.boombox.is_none());
    let slot = slots(&bound.replies)[0];
    assert!(!slot.is_empty && slot.server_enabled);
    assert_eq!(slot.quantity, 1);

    // A press hands the definition to the host and spends nothing: the inventory and the saved
    // bar are byte-identical, the box is still counted, and the slot shows the row's recast.
    let before = game.state();
    let used = game.handle_in_world(&cast(0), &who(), 2_000).unwrap();
    assert_eq!(used.boombox, Some(TOTEM));
    assert!(!used.changed && !failed(&used));
    let slot = slots(&used.replies)[0];
    assert_eq!((slot.quantity, slot.server_enabled), (1, true));
    assert_eq!(slot.total_refresh_time, 180_000, "the row's recast_ms");
    let after = game.state();
    assert_eq!(after.inventory, before.inventory);
    // The recast lives in memory only: the saved bar is byte-identical.
    assert_eq!(
        serde_json::to_vec(&after.item_bar).unwrap(),
        serde_json::to_vec(&before.item_bar).unwrap()
    );
    // The recast is session-only: a save and reload shows the slot ready, and a press works.
    let saved = serde_json::from_slice(&serde_json::to_vec(&after).unwrap()).unwrap();
    let mut game = Gameplay::load(&reference(), Some(saved)).unwrap();
    let login = game.initialize_world(&who(), 0).unwrap();
    let slot = slots(&login.replies)[0];
    assert!(slot.slot == 0 && !slot.is_empty && slot.server_enabled);
    assert_eq!(slot.total_refresh_time, 180_000);
    let again = game.handle_in_world(&cast(0), &who(), 2_100).unwrap();
    assert_eq!(again.boombox, Some(TOTEM));
    // 42/16 on a box stays outside the item bar: no confirm dialog.
    let check = game
        .handle_in_world(&msg(42, 16, &[ids[0]]), &who(), 3_000)
        .unwrap();
    assert!(!check.replies.iter().any(|r| r.starts_with(&[38, 0, 30, 0])));
}

/// The real item bar with the real inventory, against `boomboxes` as the content.
fn bar_and_inventory(boomboxes: Catalogue, state: InventoryState) -> (ItemBar, Inventory) {
    let bar = ItemBar::load(&reference(), Arc::new(boomboxes), None).unwrap();
    (bar, Inventory::load(&reference(), Some(state)).unwrap())
}
const ME: Player = Player {
    guid: 1,
    alive: true,
    can_place_box: true,
    can_heal: true,
    transformed: false,
    can_strike: false,
};

#[test]
fn without_boomboxes_json_no_class_171_item_can_bind_or_be_used() {
    // Every Class 171 definition the captured content loads, plus the catalogued boxes it defines.
    let probe = Inventory::load(&reference(), None).unwrap();
    let shipped = Catalogue::load(&content()).unwrap();
    let candidates: Vec<i32> = probe
        .definition_ids()
        .filter(|id| {
            let class = probe.definition_record(*id).and_then(|row| row.get(32..36));
            class == Some(&171i32.to_le_bytes()[..]) || shipped.get(*id).is_some()
        })
        .collect();
    assert!(candidates.len() >= 7, "{candidates:?}");
    let items: Vec<_> = candidates.iter().map(|id| (*id, 0, false)).collect();
    let (state, ids) = inventory_with(&items);

    let (mut bar, mut inventory) = bar_and_inventory(Catalogue::default(), state.clone());
    for id in &ids {
        let out = bar
            .handle(&assign(0, *id), &mut inventory, &ME, 0)
            .unwrap()
            .unwrap();
        assert!(!out.changed && bar.is_empty(), "{id}");
        let used = bar
            .handle(&cast(0), &mut inventory, &ME, 0)
            .unwrap()
            .unwrap();
        assert!(used.replies[0].starts_with(&[36, 0, 1, 0]) && !used.changed);
    }
    assert_eq!(inventory.state(), &state);

    // Canary: with the shipped catalogue the catalogued boxes bind.
    let (mut bar, mut inventory) = bar_and_inventory(shipped.clone(), state);
    for (id, definition) in ids.iter().zip(&candidates) {
        let out = bar
            .handle(&assign(0, *id), &mut inventory, &ME, 0)
            .unwrap()
            .unwrap();
        assert_eq!(
            out.changed,
            shipped.get(*definition).is_some(),
            "{definition}"
        );
    }
}

#[test]
fn a_saved_binding_whose_row_left_the_content_is_dropped_at_load() {
    let (state, ids) = inventory_with(&[(TOTEM, 0, false)]);
    let (mut bar, mut inventory) = bar_and_inventory(Catalogue::load(&content()).unwrap(), state);
    assert!(
        bar.handle(&assign(2, ids[0]), &mut inventory, &ME, 0)
            .unwrap()
            .unwrap()
            .changed
    );
    let saved = serde_json::from_slice(&serde_json::to_vec(&bar).unwrap()).unwrap();

    let mut reloaded = ItemBar::load(&reference(), Arc::default(), Some(saved)).unwrap();
    assert!(!reloaded.is_empty(), "the binding is restored as saved");
    let updates = slots(&reloaded.refresh(&inventory, 0).unwrap());
    assert_eq!(updates.len(), 4);
    assert!(updates.iter().all(|s| s.is_empty) && reloaded.is_empty());
}

#[test]
fn a_box_press_runs_the_item_checks_and_only_a_ready_valid_press_stamps_the_recast() {
    let (state, ids) = inventory_with(&[(TOTEM, 0, false), (REALMS_ROLL, 0, true)]);
    let (mut bar, mut inventory) = bar_and_inventory(Catalogue::load(&content()).unwrap(), state);
    bar.handle(&assign(0, ids[0]), &mut inventory, &ME, 0)
        .unwrap();
    let recast = Catalogue::load(&content())
        .unwrap()
        .get(TOTEM)
        .unwrap()
        .recast_ms;
    let press = |bar: &mut ItemBar, inventory: &mut Inventory, player: &Player, now: u64| {
        bar.handle(&cast(0), inventory, player, now)
            .unwrap()
            .unwrap()
    };
    // Each refusal is one 36/1 and stamps nothing: the press right after still works.
    let away = Player {
        can_place_box: false,
        ..ME
    };
    let knocked_out = Player { alive: false, ..ME };
    for (why, player) in [("away or busy", away), ("knocked out", knocked_out)] {
        let before = inventory.state().clone();
        let out = press(&mut bar, &mut inventory, &player, 1_000);
        assert!(failed_reply(&out) && out.boombox.is_none(), "{why}");
        assert_eq!(inventory.state(), &before, "{why}");
    }
    let out = press(&mut bar, &mut inventory, &ME, 1_000);
    assert_eq!(out.boombox, Some(TOTEM));
    assert!(!out.changed, "nothing is saved");
    // Inside the recast: refused. Exactly at it: ready again.
    let inside = press(&mut bar, &mut inventory, &ME, 1_000 + u64::from(recast) - 1);
    assert!(failed_reply(&inside) && inside.boombox.is_none());
    let ready = press(&mut bar, &mut inventory, &ME, 1_000 + u64::from(recast));
    assert_eq!(ready.boombox, Some(TOTEM));
    // A rented box cannot be bound, so a rental never reaches a press.
    let out = bar
        .handle(&assign(1, ids[1]), &mut inventory, &ME, 0)
        .unwrap()
        .unwrap();
    assert!(!out.changed && out.boombox.is_none());
}

fn failed_reply(reply: &osfr_tools::item_bar::Reply) -> bool {
    reply.replies.len() == 1 && reply.replies[0].starts_with(&[36, 0, 1, 0])
}
