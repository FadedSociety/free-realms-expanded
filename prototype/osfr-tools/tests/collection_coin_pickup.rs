//! T450: exploration coins through the real 26/8 route (`Gameplay::handle_in_world`).
//!
//! The gameplay content is the private opening package the gathering suite uses, copied with the
//! shipped `mining.json` so a player can be busy; NPCs, coins and the collection catalogue are the
//! repository's `data/content`. Coin 1946 ticks Seaside Rare Exploration (267) entry 1937.
#[path = "support/pickup_fixture.rs"]
mod pickup_fixture;

use osfr_tools::{
    account_store::AccountRole,
    character_store::CharacterState,
    chat,
    gameplay::{Gameplay, Outcome},
    harvest_nodes::GatheringNodes,
    mining::MINER_PROFILE_ID,
    npc_interaction::NpcInteractRequest,
};
use pickup_fixture::{PickupFixture as Fixture, added, at, bundled, removed, snapshot};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path};

const COIN: u64 = 100_000_001_946;
const COIN_AT: [f32; 3] = [-507.1435, -27.20111, -1201.367];
const ENTRY: i32 = 1937;
const SEASIDE_RARE: i32 = 267;
/// Boddington, a placed Blackspore vendor (`npcs/`, `vendors.json`).
const VENDOR: u64 = 9_500_000_007;
const VENDOR_AT: [f32; 3] = [-2496.12, -23.96224, 1084.769];

fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

/// Every placed coin of a collection, as (guid, position) from the shipped coin map.
fn coins_of(collection: i32) -> Vec<(u64, [f32; 3])> {
    let spawns = json(&bundled().join("npc_spawns_extra.json"));
    let position = |guid: u64| {
        let row = spawns["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["spawn_guid"] == guid)
            .expect("coin spawn row");
        let p = &row["position"];
        [0, 1, 2].map(|i| p[i].as_f64().unwrap() as f32)
    };
    json(&bundled().join("collection_coins.json"))["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|coin| coin["collection_id"] == collection)
        .map(|coin| coin["spawn_guid"].as_u64().unwrap())
        .map(|guid| (guid, position(guid)))
        .collect()
}

fn click(game: &mut Gameplay, target: u64, who: &CharacterState) -> Outcome {
    let request = NpcInteractRequest {
        target,
        trailing_flag: false,
    };
    game.handle_in_world(&request.encode(), who, 1_000).unwrap()
}

fn ledger_holds(game: &Gameplay, entry: i32) -> bool {
    game.state()
        .progression_extras
        .is_some_and(|extras| extras.collections.is_collected(entry))
}

/// Standing on coin 1946, which the client has been sent.
fn at_coin(fixture: &Fixture) -> (Gameplay, CharacterState) {
    let mut game = fixture.load(None);
    let who = at(COIN_AT);
    assert!(added(&game.update_npc_visibility(&who).unwrap(), COIN));
    (game, who)
}

#[test]
fn click_in_range_collects_and_hides() {
    let fixture = Fixture::new("coin-pickup");
    let (mut game, who) = at_coin(&fixture);
    let out = click(&mut game, COIN, &who);
    // 38/10 AddEntry in reader `008d8570` order: entry, icon, tint, name, collection, index,
    // unknown, collected (catalogue row 1937 of collection 267).
    let mut add_entry = vec![38, 0, 10, 0];
    for value in [1937u32, 2237, 0, 386_338, 267, 1, 0] {
        add_entry.extend(value.to_le_bytes());
    }
    add_entry.push(1);
    assert_eq!(out.replies, vec![add_entry]);
    assert!(out.changed);
    assert!(ledger_holds(&game, ENTRY));
    let next = game.update_npc_visibility(&who).unwrap();
    assert!(
        removed(&next, COIN),
        "the next visibility update drops the coin"
    );
}

#[test]
fn second_click_does_nothing() {
    let fixture = Fixture::new("coin-pickup");
    let (mut game, who) = at_coin(&fixture);
    assert!(click(&mut game, COIN, &who).changed);
    let before = snapshot(&game);
    let replay = click(&mut game, COIN, &who);
    assert!(replay.replies.is_empty() && !replay.changed);
    assert_eq!(snapshot(&game), before);
}

#[test]
fn out_of_range_and_busy_refuse_without_change() {
    let fixture = Fixture::new("coin-pickup");
    let mut state = fixture.load(None).state();
    let profiles = state.profiles.as_mut().unwrap();
    profiles.unlocked.insert(MINER_PROFILE_ID);
    profiles.active = MINER_PROFILE_ID;
    let mut game = fixture.load(Some(state));
    let far = at([COIN_AT[0] + 12.5, COIN_AT[1], COIN_AT[2]]);
    let elsewhere = CharacterState {
        zone_id: 5,
        ..at(COIN_AT)
    };
    for who in [far, elsewhere] {
        let before = snapshot(&game);
        let out = click(&mut game, COIN, &who);
        assert_eq!(out.replies, vec![chat::system("Move closer to use that.")]);
        assert!(!out.changed);
        assert_eq!(snapshot(&game), before);
    }
    // Busy: a mining run is under way.
    let nodes = GatheringNodes::load(&bundled()).unwrap().unwrap();
    let vein = nodes
        .actors()
        .find(|node| node.name == "Copper Vein")
        .unwrap()
        .clone();
    assert!(click(&mut game, vein.guid, &at(vein.position)).changed);
    let before = snapshot(&game);
    let out = click(&mut game, COIN, &at(COIN_AT));
    assert_eq!(
        out.replies,
        vec![chat::system("Finish what you are doing first.")]
    );
    assert!(!out.changed);
    assert_eq!(snapshot(&game), before);
    assert!(!ledger_holds(&game, ENTRY));
}

#[test]
fn relog_keeps_coin_hidden() {
    let fixture = Fixture::new("coin-pickup");
    let (mut game, who) = at_coin(&fixture);
    let fresh = game.shared_npc_view(&who, &[], &BTreeSet::new()).unwrap();
    assert!(
        fresh.0.contains(&COIN),
        "the coin is in the shared view before"
    );
    assert!(click(&mut game, COIN, &who).changed);

    let mut relog = fixture.load(Some(game.state()));
    assert!(ledger_holds(&relog, ENTRY));
    let (visible, packets) = relog.shared_npc_view(&who, &[], &BTreeSet::new()).unwrap();
    assert!(!visible.contains(&COIN) && !added(&packets, COIN));
    assert!(!added(&relog.update_npc_visibility(&who).unwrap(), COIN));
    let again = click(&mut relog, COIN, &who);
    assert!(again.replies.is_empty() && !again.changed);
}

#[test]
fn content_reload_keeps_coin_hidden() {
    let fixture = Fixture::new("coin-pickup");
    let (mut game, who) = at_coin(&fixture);
    assert!(click(&mut game, COIN, &who).changed);
    assert!(removed(&game.update_npc_visibility(&who).unwrap(), COIN));
    let world = fixture.dir().join("live");
    fs::create_dir_all(&world).unwrap();
    game.set_dev_tools(true);
    game.set_role(AccountRole::Admin);
    game.set_world_dir(Some(world)).unwrap();
    let reload = game
        .handle_in_world(&chat::local_request("realm reload all"), &who, 2_000)
        .unwrap();
    let text: String = reload
        .replies
        .iter()
        .map(|p| String::from_utf8_lossy(p))
        .collect();
    assert!(text.contains("Reloaded:"), "{text}");
    assert!(!added(&reload.replies, COIN));
    assert!(!added(&game.update_npc_visibility(&who).unwrap(), COIN));
    let (visible, _) = game.shared_npc_view(&who, &[], &BTreeSet::new()).unwrap();
    assert!(!visible.contains(&COIN));
}

#[test]
fn other_player_still_sees_it() {
    let fixture = Fixture::new("coin-pickup");
    let (mut first, who) = at_coin(&fixture);
    assert!(click(&mut first, COIN, &who).changed);
    let (mut second, who) = at_coin(&fixture);
    assert!(!ledger_holds(&second, ENTRY));
    let out = click(&mut second, COIN, &who);
    assert!(out.changed && out.replies.len() == 1);
    assert!(ledger_holds(&second, ENTRY));
}

#[test]
fn non_coin_click_falls_through() {
    let fixture = Fixture::new("coin-pickup");
    let mut game = fixture.load(None);
    let who = at(VENDOR_AT);
    assert!(added(&game.update_npc_visibility(&who).unwrap(), VENDOR));
    let out = click(&mut game, VENDOR, &who);
    // The NPC router's 26/9 interaction list (reader `00aa2360`), and no collection entry.
    assert!(out.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])));
    assert!(out.replies.iter().all(|p| !p.starts_with(&[38, 0, 10, 0])));
    assert!(game.state().progression_extras.is_none());
}

#[test]
fn completing_a_set_records_completion_once() {
    let fixture = Fixture::new("coin-pickup");
    let mut game = fixture.load(None);
    let coins = coins_of(SEASIDE_RARE);
    assert_eq!(coins.len(), 5, "every Seaside Rare entry has a coin");
    for (i, (guid, position)) in coins.iter().enumerate() {
        let who = at(*position);
        game.update_npc_visibility(&who).unwrap();
        let out = click(&mut game, *guid, &who);
        assert!(out.replies[0].starts_with(&[38, 0, 10, 0]));
        // T480: only the completing click carries reward packets (`collection_rewards.rs`).
        assert_eq!(
            out.replies.len() == 1,
            i < 4,
            "reward only on the last coin"
        );
    }
    let ledger = game.state().progression_extras.unwrap().collections;
    assert!(ledger.is_completed(SEASIDE_RARE));
    assert_eq!(ledger.completed_count(), 1);
    let (guid, position) = coins[4];
    let replay = click(&mut game, guid, &at(position));
    assert!(replay.replies.is_empty() && !replay.changed);
}

#[test]
fn sunstone_explorer_pays_once_when_the_last_visit_follows_both_coin_sets() {
    // The opening-only fixture lacks the earned T-Rex. Load the shipped inventory.
    let release = bundled().with_file_name("release");
    let mut game = Gameplay::load(&release, None).unwrap();
    for (set, token) in [(311, 2205), (312, 2206)] {
        for (guid, position) in coins_of(set) {
            let who = at(position);
            game.update_npc_visibility(&who).unwrap();
            assert!(click(&mut game, guid, &who).changed);
            assert!(!click(&mut game, guid, &who).changed);
        }
        assert!(ledger_holds(&game, token));
    }
    // Approach ledge, start gate, and the five existing sites. These are world positions,
    // not positions looked up from the discovery table under test.
    for (index, (entry, position)) in [
        (2181, [516.38, 74.19, 1739.93]), // filmed Approach discovery
        (2180, [351.0, 71.575, 1737.0]),
        (2182, [428.5, 71.5, 1840.5]),
        (2183, [419.9, 8.1, 2223.0]),
        (2184, [579.0, 88.9, 1974.8]),
        (2185, [631.6, 81.4, 1760.9]),
        (2186, [892.4, -1.3, 1944.0]),
    ].into_iter().enumerate() {
        game.on_location(&at(position), 2_000 + index as u64 * 1_000).unwrap();
        assert!(ledger_holds(&game, entry));
    }
    game = Gameplay::load(&release, Some(game.state())).unwrap();
    // Beneath the dam is not the crossing, even at identical X/Z.
    game.on_location(&at([955., -136.7, 2310.]), 9_000).unwrap();
    assert!(!ledger_holds(&game, 2187));
    assert!(!ledger_holds(&game, 2204));
    let rides = |game: &Gameplay| -> u32 {
        game.inventory_state().items.iter()
            .filter(|item| item.definition_id == 79446)
            .map(|item| item.count - item.consumed_count)
            .sum()
    };
    let before = (game.inventory_state().coins, rides(&game));
    let deck = at([955., 17.3, 2310.]);
    let out = game.on_location(&deck, 10_000).unwrap();
    assert!(out.changed && ledger_holds(&game, 2187) && ledger_holds(&game, 2204));
    let ledger = game.state().progression_extras.unwrap().collections;
    assert!((310..=313).all(|set| ledger.is_completed(set)));
    assert_eq!(game.inventory_state().coins, before.0 + 32);
    assert_eq!(rides(&game), before.1 + 1);
    let mut reloaded = Gameplay::load(&release, Some(game.state())).unwrap();
    let again = reloaded.on_location(&deck, 11_000).unwrap();
    assert!(!again.replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])));
    assert_eq!(reloaded.inventory_state().coins, before.0 + 32);
    assert_eq!(rides(&reloaded), before.1 + 1);
}

#[test]
fn snowhill_pickups_credit_the_filmed_locations_and_complete_both_sets() {
    let fixture = Fixture::new("snowhill-coins");
    let mut game = fixture.load(None);
    for (collection, route) in [
        (265, &[(4439, 1935), (95452, 1947), (4435, 1948), (4443, 1949), (4436, 1950)][..]),
        (284, &[(95453, 2012), (4442, 2013), (4441, 2014), (4444, 2015),
                (4438, 2016), (4437, 2017), (4434, 2018), (4440, 2019)][..]),
    ] {
        let actors = coins_of(collection);
        for (index, &(actor, entry)) in route.iter().enumerate() {
            let guid = 100_000_000_000 + actor;
            let (_, spot) = actors.iter().find(|r| r.0 == guid).unwrap();
            let who = at(*spot);
            game.update_npc_visibility(&who).unwrap();
            let out = click(&mut game, guid, &who);
            assert!(out.changed && ledger_holds(&game, entry), "{guid} should grant {entry}");
            let ledger = game.state().progression_extras.unwrap().collections;
            assert_eq!(ledger.is_completed(collection), index + 1 == route.len());
            assert!(!click(&mut game, guid, &who).changed);
        }
    }
}

#[test]
fn corrected_sites_credit_the_named_album_slot_once_and_stay_hidden_on_reconnect() {
    // Existing legacy actors grouped by album, not by spawn order. The three additional
    // sites use the original players' positions, not the actor centres, for the click.
    let sites: &[(i32, &[(u64, i32)])] = &[
        (266, &[(2483, 1936), (2481, 1951), (2482, 1952), (2473, 1955)]),
        (268, &[(2114, 1938), (2113, 1960), (2111, 1961), (2117, 1962), (2122, 1963)]),
        (270, &[(2103, 1940), (2106, 1968), (2104, 1969)]),
        (271, &[(2304, 1941), (2306, 1970), (2303, 1971)]),
        (273, &[(4477, 1943), (4480, 1974), (4474, 1975), (4479, 1976), (4478, 1977)]),
        (274, &[(4473, 1944), (4467, 1978), (4465, 1979), (4471, 1980), (4470, 1981)]),
        (275, &[(4492, 1945), (4491, 1982), (4489, 1983), (4490, 1984), (4488, 1985)]),
        (276, &[(4481, 1946), (4485, 1987), (4482, 1988), (4484, 1989)]),
        (285, &[(2108, 2020), (2107, 2021), (2105, 2022), (2109, 2023), (2110, 2024)]),
        (289, &[(2096, 2046), (2101, 2047), (2090, 2048), (2091, 2049),
                (2093, 2050), (2095, 2051), (2094, 2052), (2092, 2053)]),
        (290, &[(2309, 2054), (2307, 2055), (2302, 2056), (2305, 2057), (2308, 2058)]),
        (291, &[(2475, 2059), (2474, 2060), (2479, 2061), (2476, 2062),
                (2477, 2063), (2478, 2064), (2480, 2065), (2484, 2066)]),
        (311, &[(4446, 2188), (4445, 2189), (4463, 2190), (4448, 2191),
                (4451, 2192), (4453, 2193), (4461, 2194), (36196, 2195)]),
        (312, &[(4450, 2196), (4452, 2197), (36199, 2198), (4455, 2199),
                (4462, 2200), (4449, 2201), (4447, 2202), (4454, 2203)]),
    ];
    let spawns = json(&bundled().join("npc_spawns_extra.json"));
    let mut route = vec![
        (9_700_004_496_u64, 266_i32, 1953_i32, [-1248.0, -38.58, 544.0]),
        (9_700_004_497, 266, 1954, [-1335.0, -38.58, 310.0]),
        (9_700_004_498, 276, 1986, [-135.0, 32.3, -485.0]),
        (100_000_002_115, 288, 2039, [-2484.18, -18.24, 1166.50]),
    ];
    let mut targets = std::collections::BTreeMap::new();
    for &(collection, entries) in sites {
        for &(actor, entry) in entries {
            targets.insert(100_000_000_000 + actor, (collection, entry));
        }
    }
    for row in spawns["records"].as_array().unwrap() {
        let guid = row["spawn_guid"].as_u64().unwrap();
        if let Some((collection, entry)) = targets.remove(&guid) {
            let spot = [0, 1, 2].map(|axis| row["position"][axis].as_f64().unwrap() as f32);
            route.push((guid, collection, entry, spot));
        }
    }
    assert!(targets.is_empty(), "missing coin actors: {targets:?}");
    let fixture = Fixture::new("coin-landmarks");
    let mut game = fixture.load(None);
    // The bridge deck must not collect the coin in the water below it.
    let deck = at([-1337.0, -22.3, 309.0]);
    game.update_npc_visibility(&deck).unwrap();
    assert!(!click(&mut game, 9_700_004_497, &deck).changed);
    let crest = at([-2519.431, -1.902856, 1201.663]);
    game.update_npc_visibility(&crest).unwrap();
    assert!(!click(&mut game, 100_000_002_115, &crest).changed);
    for &(guid, collection, entry, position) in &route {
        let who = at(position);
        game.update_npc_visibility(&who).unwrap();
        let out = click(&mut game, guid, &who);
        assert!(out.changed, "missed coin {guid}");
        let update = &out.replies[0];
        assert!(update.starts_with(&[38, 0, 10, 0]));
        assert_eq!(update[4..8], entry.to_le_bytes(), "wrong entry for {guid}");
        assert_eq!(update[20..24], collection.to_le_bytes(), "wrong set for {guid}");
        assert_eq!(update[32], 1);
        assert!(removed(&game.update_npc_visibility(&who).unwrap(), guid));
        assert!(!click(&mut game, guid, &who).changed);
    }

    let saved = serde_json::to_vec(&game.state()).unwrap();
    let mut relog = fixture.load(Some(serde_json::from_slice(&saved).unwrap()));
    let ledger = relog.state().progression_extras.unwrap().collections;
    for collection in [266, 268, 270, 271, 273, 274, 275, 276, 285, 289, 290, 291, 311, 312] {
        assert!(ledger.is_completed(collection), "incomplete set {collection}");
    }
    for (guid, _, entry, position) in route {
        let who = at(position);
        assert!(ledger.is_collected(entry));
        assert!(!added(&relog.update_npc_visibility(&who).unwrap(), guid));
        let replay = click(&mut relog, guid, &who);
        assert!(!replay.changed && replay.replies.is_empty(), "replayed {guid}");
    }
}

/// T479's coins, each standing on its own spot, record their entry through the same route.
#[test]
fn the_three_added_coins_record_their_entries() {
    let spawns = json(&bundled().join("npc_spawns_extra.json"));
    for (guid, entry) in [
        (9_700_004_493_u64, 2038), // Oberyn's Broken Home (Blackspore Elite)
        (100_000_036_196, 2195),   // Sunstone Valley Rare
        (100_000_036_199, 2198),   // Sunstone Valley Elite: Drake Boneyard
    ] {
        let row = spawns["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["spawn_guid"] == guid)
            .expect("coin spawn row");
        let position = [0, 1, 2].map(|i| row["position"][i].as_f64().unwrap() as f32);
        let fixture = Fixture::new("coin-pickup");
        let mut game = fixture.load(None);
        let who = at(position);
        assert!(added(&game.update_npc_visibility(&who).unwrap(), guid));
        let out = click(&mut game, guid, &who);
        assert!(out.changed, "{guid}");
        assert!(ledger_holds(&game, entry), "{guid} records {entry}");
    }
}
