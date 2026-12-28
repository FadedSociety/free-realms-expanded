//! Nameplates piece: AddNpc (35/2) `hide_nameplate` as the 2014 servers set it
//! (`src/nameplate.rs`, `data/content/nameplate_rules.json`).
//!
//! Every check reads the 35/2 the production path sends (reader `0x00921a10`, the switch is the
//! byte after the literal name): `NpcVisibility::load` for content rows, `apply_node_changes`
//! for nodes, and `Gameplay::update_npc_visibility` for coins, which keep their names (2014).
//! A hidden name keeps the actor clickable (`is_interactable`) and its 35/12 hover cursor.
//!
//! The coin test loads the private opening package (`support/pickup_fixture.rs`): run it on
//! this PC (`BUILD_SLOT_LOCAL=1`).
#[path = "support/npc_visibility.rs"]
mod npc_visibility;
#[path = "support/pickup_fixture.rs"]
mod pickup_fixture;

use npc_visibility::{content_dir, seen_from};
use osfr_tools::{
    harvest_nodes::{NodeChange, apply_node_changes},
    nameplate::{self, Kind, Rules},
    startup_world::{NpcSpawn, parse_add_npc},
    world::NpcVisibility,
};
use pickup_fixture::{PickupFixture, at, shipped_nodes};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};


const RABBIT: (u64, [f32; 3]) = (100_000_033_100, [-1430.057, -31.778555, 217.45319]);
/// Seaside Rare Exploration coin 1946 (`collection_coins.json`).
const COIN: (u64, [f32; 3]) = (100_000_001_946, [-507.1435, -27.20111, -1201.367]);
const QUEEN_VALERIAN: (u64, [f32; 3]) = (9_500_000_519, [-1054.135, 4.629629, 305.7209]);
/// A Blackspore quest giver on a model every 2014 row hid (3295).
const LON_BLACKFOREST: (u64, [f32; 3]) = (9_500_000_038, [-2449.0, -31.7, 1188.0]);
/// Roscoe's four obsolete training quests must not reveal his hidden plate.
const ROSCOE: u64 = 9_000_000_184;
/// Boddington, a placed Blackspore vendor (`npcs/`, `vendors.json`).
const BODDINGTON: (u64, [f32; 3]) = (9_500_000_007, [-2496.12, -23.96224, 1084.769]);
/// Cragara, the Seaside pet shop seller (`npc_spawns_extra.json`, content key 9500000569).
const CRAGARA_SEASIDE: [f32; 3] = [-631.06, 9.61, -1037.52];

fn spawn_of(spawns: &[NpcSpawn], guid: u64) -> &NpcSpawn {
    spawns
        .iter()
        .find(|npc| npc.actor_id == guid)
        .unwrap_or_else(|| panic!("{guid}: no 35/2 in the view"))
}

/// The 35/12 hover cursor id the view sends for `guid` (count, then guid, has-cursor, id, flag).
fn cursor_of(packets: &[Vec<u8>], guid: u64) -> Option<u8> {
    packets
        .iter()
        .filter(|packet| packet.starts_with(&[35, 0, 12, 0]))
        .flat_map(|packet| packet[8..].chunks(11))
        .find(|entry| entry[..8] == guid.to_le_bytes())
        .map(|entry| entry[9])
}

#[test]
fn the_rules_file_loads_and_every_block_cites_its_source() {
    Rules::parse(nameplate::SHIPPED).expect("the shipped rules parse");
    let file: Value = serde_json::from_str(nameplate::SHIPPED).unwrap();
    let blocks: Vec<_> = file
        .as_object()
        .unwrap()
        .iter()
        .filter(|(key, value)| value.is_object() && *key != "provenance")
        .collect();
    assert_eq!(blocks.len(), 7);
    for (key, block) in &blocks {
        let source = block["source"].as_str().unwrap_or_default();
        assert!(!source.trim().is_empty(), "{key} has no source");
        let mut blank = file.clone();
        blank[key.as_str()]["source"] = Value::from(" ");
        assert!(
            Rules::parse(&blank.to_string()).is_err(),
            "{key} without a source loads"
        );
    }
    // The spec's 2014 evidence: Sanctuary@10f129e Npcs.json, 140 names and 85 models always hidden.
    assert_eq!(file["hidden_names"]["names"].as_array().unwrap().len(), 140);
    assert_eq!(
        file["hidden_models"]["model_ids"].as_array().unwrap().len(),
        85
    );
    let mut extra = file.clone();
    extra["surprise"] = Value::from(1);
    assert!(
        Rules::parse(&extra.to_string()).is_err(),
        "an unknown block loads"
    );
}

#[test]
fn unmarked_pickups_are_hidden_but_stay_clickable() {
    let table = NpcVisibility::load(&content_dir()).unwrap();
    let packets = view(&table, RABBIT.1);
    let spawns: Vec<_> = packets.iter()
        .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
        .map(|packet| parse_add_npc(packet).unwrap())
        .collect();
    let rabbit = spawn_of(&spawns, RABBIT.0);
    assert_eq!((rabbit.hide_nameplate, rabbit.is_interactable), (1, 1));

    // Quest pick-up nodes: the Butterflies and the Snowberry (`quest_nodes.json`).
    let nodes = shipped_nodes();
    for name in ["Butterflies", "Snowberry", "Rabbit"] {
        let node = nodes
            .actors()
            .find(|actor| actor.name == name)
            .unwrap_or_else(|| panic!("no {name} node"))
            .clone();
        let mut visibility = NpcVisibility::default();
        apply_node_changes(&mut visibility, vec![NodeChange::Show(node.clone())]);
        let spawns: Vec<_> = (visibility.update(0, node.position).unwrap().iter())
            .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
            .map(|packet| parse_add_npc(packet).unwrap())
            .collect();
        let npc = spawn_of(&spawns, node.guid);
        assert_eq!((npc.hide_nameplate, npc.is_interactable), (1, 1), "{name}");
    }
}

#[test]
fn a_coin_keeps_its_name_through_the_live_session_as_2014_did() {
    // The 2014 table hides none of its 121 Exploration Coin rows (lead, 2026-11-11).
    let fixture = PickupFixture::new("nameplate-coin");
    let mut game = fixture.load(None);
    let packets = game.update_npc_visibility(&at(COIN.1)).unwrap();
    let spawns: Vec<_> = packets
        .iter()
        .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
        .map(|packet| parse_add_npc(packet).unwrap())
        .collect();
    let coin = spawn_of(&spawns, COIN.0);
    assert_eq!((coin.hide_nameplate, coin.is_interactable), (0, 1));
    // The same row through the bare NPC table keeps the 2014 table's answer for its name.
    let bare = seen_from(&NpcVisibility::load(&content_dir()).unwrap(), COIN.1);
    assert_eq!(spawn_of(&bare, COIN.0).hide_nameplate, 0);
}

#[test]
fn queen_valerian_quest_givers_a_vendor_and_a_player_keep_their_names() {
    let table = NpcVisibility::load(&content_dir()).unwrap();
    for (guid, here) in [QUEEN_VALERIAN, LON_BLACKFOREST, BODDINGTON] {
        let npc = spawn_of(&seen_from(&table, here), guid).clone();
        assert_eq!(npc.hide_nameplate, 0, "{guid}");
    }
    let roscoe = table
        .teleport_targets(0)
        .into_iter()
        .find(|target| target.guid == ROSCOE)
        .expect("Roscoe is drawn");
    assert_eq!(
        spawn_of(&seen_from(&table, roscoe.position), ROSCOE).hide_nameplate,
        1
    );
    // Without the quest, the same model and name would be hidden.
    assert!(nameplate::hidden(3295, "Lon Blackforest", Kind::Npc, None));
    assert!(nameplate::hidden(184, "Roscoe", Kind::Npc, None));
    // A player rides AddPc (35/1), which this rule never writes; as a character it is never
    // hidden, even named like a critter and flagged.
    assert!(!nameplate::hidden(1, "Rabbit", Kind::Character, Some(true)));
    assert!(nameplate::hidden(1, "Rabbit", Kind::Npc, None));
    // A row's own flag wins over the rules, and a pick-up hides unless its row says otherwise.
    assert!(!nameplate::hidden(403, "Rabbit", Kind::Npc, Some(false)));
    assert!(nameplate::hidden(
        1,
        "Queen Valerian",
        Kind::Npc,
        Some(true)
    ));
    assert!(!nameplate::hidden(
        342,
        "Butterflies",
        Kind::Pickup,
        Some(false)
    ));
}

/// Every giver and talk or delivery NPC of a live quest, read straight from
/// `quests/*.json` (an `any_of` names its leaves).
fn quest_npcs() -> BTreeSet<u64> {
    let mut ids = BTreeSet::new();
    for entry in fs::read_dir(content_dir().join("quests")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let file: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        for quest in file["records"].as_array().unwrap() {
            if quest["enabled"].as_bool() == Some(false) {
                continue;
            }
            let Some(goals) = quest["objectives"].as_array().filter(|goals| !goals.is_empty()) else {
                continue;
            };
            ids.insert(quest["giver_npc_id"].as_u64().unwrap());
            for goal in goals {
                let leaves = goal["alternatives"]
                    .as_array()
                    .map_or(vec![goal], |alternatives| alternatives.iter().collect());
                for leaf in leaves {
                    let talk =
                        matches!(leaf["kind"].as_str(), Some("talk_to_npc" | "deliver_item"));
                    ids.extend(leaf["npc_id"].as_u64().filter(|_| talk));
                }
            }
        }
    }
    ids
}

#[test]
fn every_live_quests_giver_and_talk_targets_keep_their_names() {
    let quest_npcs = quest_npcs();
    let mut table = NpcVisibility::load(&content_dir()).unwrap();
    // Walk the open world from every drawn actor, keeping each 35/2 the walk is sent.
    let mut seen = BTreeMap::new();
    for target in table.teleport_targets(0) {
        for packet in table.update(0, target.position).unwrap() {
            if packet.starts_with(&[35, 0, 2, 0]) {
                let npc = parse_add_npc(&packet).unwrap();
                seen.insert(npc.actor_id, npc);
            }
        }
    }
    let mut checked = 0;
    for (guid, npc) in &seen {
        let key = table.content_key(*guid).unwrap_or(*guid);
        if quest_npcs.contains(&key) {
            assert_eq!(
                npc.hide_nameplate, 0,
                "quest NPC {key} (actor {guid}) is hidden"
            );
            checked += 1;
        }
    }
    let hidden = seen.values().filter(|npc| npc.hide_nameplate == 1).count();
    println!(
        "open world: {} actors drawn, {hidden} hidden, {checked} quest NPCs all named",
        seen.len()
    );
    assert!(checked > 500, "only {checked} quest NPCs drawn");
}

/// The 35/10 overhead image keys the view sends for `guid` (entry: guid, compact byte, kind,
/// state, then the image key, `npc_notifications.rs`).
fn icons_of(packets: &[Vec<u8>], guid: u64) -> Vec<i32> {
    packets
        .iter()
        .filter(|packet| packet.starts_with(&[35, 0, 10, 0]))
        .flat_map(|packet| packet[8..].chunks(39))
        .filter(|entry| entry.len() == 39 && entry[..8] == guid.to_le_bytes())
        .map(|entry| i32::from_le_bytes(entry[17..21].try_into().unwrap()))
        .collect()
}

#[test]
fn winter_party_displays_hold_their_pose_and_show_one_station_cash_label_each() {
    let party = NpcVisibility::load_in_season_at(&content_dir(), 1_798_200_000_000).unwrap();
    let packets = view(&party, [309.25, 27.30, 464.98]);
    let spawns: Vec<_> = packets.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap()).collect();
    for (id, name, label) in [
        (100_000_033_791, 134483, 5102215), (100_000_033_792, 134488, 5102215),
        (100_000_033_793, 134486, 5102215), (100_000_033_797, 134489, 5102214),
        (100_000_033_798, 134486, 5102214), (100_000_033_799, 134478, 5102214),
    ] {
        let mannequin = spawn_of(&spawns, id);
        assert_eq!((mannequin.name_string_id, mannequin.sub_text_name_string_id), (name, label));
        assert_eq!((mannequin.hide_nameplate, mannequin.is_interactable, mannequin.movement_type), (0, 1, 0));
        assert_eq!(icons_of(&packets, id), [171]);
    }
    assert!(!icons_of(&packets, 9_500_000_774).contains(&12), "Tiger has no coin counter");
}
fn view(visibility: &NpcVisibility, at: [f32; 3]) -> Vec<Vec<u8>> {
    visibility.clone().update(0, at).unwrap()
}

#[test]
fn junction_shows_the_farmer_and_plant_separately_without_a_second_bear_or_vale_teacher() {
    let table = NpcVisibility::load(&content_dir()).unwrap();
    let packets = view(&table, [-480.5, -6.74, 181.8]);
    for actor in [9_500_000_332, 100_000_095_465] {
        assert_eq!(icons_of(&packets, actor), [171]);
    }
    let actors: std::collections::HashMap<_, _> = table.drawn_spawns()
        .filter(|(zone, _)| *zone == 0)
        .map(|(_, actor)| (actor.actor_id, actor)).collect();
    assert!(!actors.contains_key(&9_500_000_325), "Alena is in the earlier Vale scene");
    assert!(!actors.contains_key(&9_500_000_334), "Hewey is the encounter boss");
    assert_eq!(actors[&9_000_000_145].model_id, 878, "Mercy in the pet trainer outfit");
    let bear = actors[&100_000_003_753];
    assert_eq!(bear.hide_nameplate, 1);
    assert_eq!((bear.texture_alias.as_str(), bear.tint_alias.as_str()), ("normal", "brownbear"));
    assert!(bear.rotation[0] > 0. && bear.rotation[2] > 0., "face the baskets, not the rope");
    let robbie = actors[&9_500_000_318];
    assert!(robbie.rotation[0] > 0. && robbie.rotation[2] > 0., "face the arch, not the tents");
}

#[test]
fn stable_guide_and_combiner_prize_do_not_wear_the_ride_sale_tag() {
    let table = NpcVisibility::load(&content_dir()).unwrap();
    let near = |actor| view(&table, table.actor_position(actor).unwrap());
    for actor in [9_500_000_471, 9_500_000_391, 9_500_000_628, 100_000_033_567] {
        let packets = near(actor);
        assert_eq!(icons_of(&packets, actor), [246], "saddle guide {actor}");
        assert_eq!(cursor_of(&packets, actor), Some(5));
    }
    for id in [1736, 1739, 1740, 4663, 4770, 4772, 4773, 4774, 33450,
        33322, 33323, 33324, 33329, 33564, 33565, 33566, 33569, 33570] {
        let actor = 100_000_000_000 + id;
        let packets = near(actor);
        assert_eq!(icons_of(&packets, actor), [171], "one SC marker on {id}");
        assert_eq!(cursor_of(&packets, actor), Some(17));
    }
    let combo = 100_000_004_771;
    assert!(icons_of(&near(combo), combo).is_empty(), "the combined mount is free");
}
#[test]
fn adoption_collars_belong_to_the_local_displays_not_companions_or_merchants() {
    let table = NpcVisibility::load(&content_dir()).unwrap();
    for (at, pets) in [
        ([-1404., -29., 279.], [33_163, 33_164, 33_305, 33_308]),
        ([38., 39., 1014.], [1389, 1392, 1393, 1397]),
        ([-1838., -41., 478.], [2060, 2061, 2062, 2063]),
        ([-346., -17., -1165.], [1973, 1974, 1975, 1976]),
        ([-1307., -56., 825.], [2972, 2973, 2974, 2975]),
        ([-2152., -33., 1120.], [4130, 4131, 4132, 4133]),
    ] {
        let packets = view(&table, at);
        let spawns: Vec<_> = packets.iter()
            .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
            .map(|packet| parse_add_npc(packet).unwrap())
            .collect();
        for key in pets {
            let guid = 100_000_000_000u64 + key;
            let npc = spawn_of(&spawns, guid);
            assert_eq!(npc.hide_nameplate, 0, "hidden collar on {guid}");
            if key == 2974 { assert_eq!(npc.sub_text_name_string_id, 46374, "Pavel is the Lazy Dog"); }
            assert_eq!(icons_of(&packets, guid), [189], "display {guid}");
        }
        if pets.contains(&1974) {
            assert_eq!(spawn_of(&spawns, 100_000_001_974).animation_id, 1);
            assert!(icons_of(&packets, 100_000_095_464).is_empty(), "Maxine");
            assert_eq!(icons_of(&packets, 100_000_001_774), [12], "Aimee");
            assert_eq!(icons_of(&packets, 100_000_001_773), [12], "Raith");
        }
    }
    // Snowhill's Iggy shares a name and model with three adoption displays.
    let snowhill = view(&table, [210., 23., 380.]);
    assert!(snowhill.iter().any(|packet| packet.starts_with(&[35, 0, 2, 0])
        && parse_add_npc(packet).unwrap().actor_id == 100_000_033_644));
    assert!(icons_of(&snowhill, 100_000_033_644).is_empty());
}

/// rc-0136 F4 (q-mining, the vendor and SC tags): an actor that carries an overhead icon keeps
/// its nameplate shown, or the client drops the icon with the name. A copper vein shows its
/// mining activity, a wild plant its fruit. The Striped
/// and Armored T-Rex displays now get the SC tag (171) every other SC display has, and each
/// vendor icon's NPC is sent shown.
#[test]
fn actors_with_an_overhead_icon_keep_their_nameplate() {
    // Every placed vein: the W171 copper veins beside Therin (model 259, which had no pick
    // before rc-0136), the Snowhill world veins and the rich veins.
    let nodes = shipped_nodes();
    let veins: Vec<_> = nodes
        .actors()
        .filter(|actor| actor.name.ends_with(" Vein"))
        .cloned()
        .collect();
    assert!(veins.iter().any(|vein| vein.model_id == 259), "the Therin veins are placed");
    for vein in veins {
        let mut visibility = NpcVisibility::default();
        apply_node_changes(&mut visibility, vec![NodeChange::Show(vein.clone())]);
        let packets = view(&visibility, vein.position);
        let spawns: Vec<_> = (packets.iter())
            .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
            .map(|packet| parse_add_npc(packet).unwrap())
            .collect();
        let drawn = spawn_of(&spawns, vein.guid);
        let shown = (drawn.hide_nameplate, drawn.is_interactable);
        assert_eq!(shown, (0, 1), "{}: the vein's icon needs its plate", vein.guid);
        assert_eq!(icons_of(&packets, vein.guid), [161], "{} shows Mining", vein.guid);
        let ore = vein.presentation.notifications[0].name_id;
        assert!(ore > 0);
        assert_eq!(drawn.name_string_id, ore, "{} shows its ore", vein.guid);
    }
    // Harvestable world plants (not quest-only pickup nodes): the client has
    // separate minimap-enabled images, unlike the private farm's crop badges.
    let table = NpcVisibility::load(&content_dir()).unwrap();
    for (guid, image) in [
        (100_000_004_145, 317), (100_000_095_500, 318), (100_000_033_088, 319),
        (100_000_001_688, 320), (100_000_001_701, 321), (100_000_033_861, 322),
        (100_000_003_174, 323), (100_000_001_714, 324), (100_000_002_596, 325),
        (100_000_002_592, 326), (100_000_033_495, 327), (100_000_095_510, 328),
        (100_000_002_601, 329),
    ] {
        let packets = view(&table, table.actor_position(guid).unwrap());
        let plant = packets.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
            .map(|p| parse_add_npc(p).unwrap()).find(|p| p.actor_id == guid).unwrap();
        assert_eq!((plant.hide_nameplate, plant.is_interactable), (0, 1), "plant {guid}");
        assert_eq!(icons_of(&packets, guid), [image], "plant {guid}");
        assert_eq!(cursor_of(&packets, guid), Some(17));
    }
    // SC displays and the pet shop seller: each has its tag and is sent shown.
    for (guid, at, image) in [
        (100_000_004_661, [-908.5041, -34.22184, -380.331], 171),
        (100_000_004_662, [-894.3927, -33.65656, -385.3986], 171),
        (100_000_001_738, [-586.6817, 19.42487, -1049.762], 171),
        (9_500_000_569, CRAGARA_SEASIDE, 381),
    ] {
        let packets = view(&table, at);
        assert_eq!(icons_of(&packets, guid), [image], "{guid}");
        let spawns: Vec<_> = (packets.iter())
            .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
            .map(|packet| parse_add_npc(packet).unwrap())
            .collect();
        assert_eq!(spawn_of(&spawns, guid).hide_nameplate, 0, "{guid}");
    }
}
