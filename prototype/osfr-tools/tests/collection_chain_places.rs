//! Collections piece: chained sets, exploration spots, entry-only node rows and the reward
//! items the item table gained.
//!
//! - A finished set records its entry in the next set: the paid reward item (wiki: "The reward
//!   for this collection ... is used in the ... collection"), or the entry its captured Token
//!   row stands for (R, by name).
//! - Walking into an exploration spot (`collection_places.json`) records its entry once, through
//!   the real movement route `Gameplay::on_location`.
//! - A node row with no item (`collection_entry_id`, item 0) fills its entry through the real
//!   26/8 click and puts nothing in the bag.

#[path = "support/json.rs"]
mod json;
#[path = "support/pickup_fixture.rs"]
mod pickup_fixture;

use osfr_tools::{
    collection_catalogue::CollectionCatalogueContent, gameplay::Gameplay,
    harvest_nodes::collection_node_guid, npc_interaction::NpcInteractRequest,
};
use pickup_fixture::{PickupFixture, at, bundled, shipped_nodes};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};

const FORKS: i32 = 33;
const WOODEN_SPOON_ENTRY: i32 = 205;
const STILLWATER_CROSSING: i32 = 263;
const CURSED_GRAVEYARD: i32 = 1928;
const STILLWATER_NEWBIE: i32 = 1932;
const NEWBIE_EXPLORER: i32 = 264;
const NEWBIE_EXPLORER_COMPLETE: i32 = 1901;

fn catalogue() -> CollectionCatalogueContent {
    CollectionCatalogueContent::load(&bundled())
        .expect("catalogue load")
        .expect("the catalogue file")
}

fn ledger(game: &Gameplay) -> Value {
    let extras = game.state().progression_extras.expect("extras");
    serde_json::to_value(&extras.collections).unwrap()
}

fn collected(game: &Gameplay, entry: i32) -> bool {
    game.state()
        .progression_extras
        .is_some_and(|extras| extras.collections.is_collected(entry))
}

fn completed(game: &Gameplay, collection: i32) -> bool {
    ledger(game)["completed"]
        .as_array()
        .unwrap()
        .contains(&json!(collection))
}

fn place(entry: i32) -> [f32; 3] {
    let file = json::read(&bundled().join("collection_places.json"));
    let row = file["places"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["entry_id"] == entry)
        .expect("a place row");
    serde_json::from_value(row["position"].clone()).unwrap()
}

fn with_ledger(fixture: &PickupFixture, collected: &[i32]) -> Gameplay {
    let mut state = fixture.load(None).state();
    let mut extras = state.progression_extras.take().unwrap_or_default();
    extras.collections =
        serde_json::from_value(json!({"collected": collected, "completed": []})).unwrap();
    state.progression_extras = Some(extras);
    fixture.load(Some(state))
}

#[test]
fn a_reward_item_and_a_token_each_name_the_next_sets_entry() {
    let catalogue = catalogue();
    // Forks pays the Wooden Spoon, which is an entry of Spoons.
    assert_eq!(catalogue.chain_entries(FORKS), [WOODEN_SPOON_ENTRY]);
    assert_eq!(
        catalogue.chain_entries(STILLWATER_CROSSING),
        [STILLWATER_NEWBIE]
    );
    assert_eq!(
        catalogue.chain_entries(NEWBIE_EXPLORER),
        [NEWBIE_EXPLORER_COMPLETE]
    );
    let mut tokens = 0;
    for collection in catalogue.collections() {
        let chain = catalogue.chain_entries(collection.id);
        for entry in chain {
            let (_, owner) = catalogue.entry(*entry).expect("a chained entry exists");
            assert_ne!(owner.id, collection.id, "a set never chains into itself");
        }
        assert_eq!(
            chain.iter().collect::<BTreeSet<_>>().len(),
            chain.len(),
            "collection {} lists a chained entry twice",
            collection.id
        );
        if !collection.reward.tokens.is_empty() {
            tokens += 1;
            assert!(
                !chain.is_empty(),
                "token set {} chains nowhere",
                collection.id
            );
        }
    }
    assert!(tokens >= 40, "the captured token rows are still read");
}

#[test]
fn every_reward_item_has_a_definition_in_the_shipped_item_tables() {
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut defined = BTreeSet::new();
    for file in ["item-table.json", "item-table-supplement.json"] {
        for row in json::read(&release.join(file))["rows"].as_array().unwrap() {
            defined.insert(row[0].as_i64().unwrap() as i32);
        }
    }
    let unpayable = catalogue().unpayable_reward_items(|id| defined.contains(&id));
    assert!(unpayable.is_empty(), "undefined collection rewards: {unpayable:?}");
    // With no table at all, the rows that only carry a captured id are among the unpayable.
    let none = catalogue().unpayable_reward_items(|_| false);
    assert!(none.contains(&(311, 38817)) && none.contains(&(312, 38816)));
}

#[test]
fn walking_into_a_spot_records_it_once_and_a_finished_set_chains_on() {
    let fixture = PickupFixture::new("collect-place");
    // Everything but the graveyard, and the two other Newbie Explorer entries.
    let mut game = with_ledger(&fixture, &[1927, 1929, 1930, 1931]);
    let spot = place(CURSED_GRAVEYARD);

    let far = at([spot[0] + 500.0, spot[1], spot[2]]);
    let out = game.on_location(&far, 0).expect("movement is served");
    assert!(!collected(&game, CURSED_GRAVEYARD));
    assert!(!out.replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])));

    let here = at([spot[0] + 3.0, spot[1], spot[2] - 3.0]);
    let out = game.on_location(&here, 1_000).expect("movement is served");
    assert!(out.changed, "the save must be written");
    let adds = out
        .replies
        .iter()
        .filter(|p| p.starts_with(&[38, 0, 10, 0]))
        .count();
    assert_eq!(
        adds, 3,
        "the spot, its Newbie entry and the Wilds Explorer entry"
    );
    assert!(collected(&game, CURSED_GRAVEYARD) && completed(&game, STILLWATER_CROSSING));
    assert!(collected(&game, STILLWATER_NEWBIE) && completed(&game, NEWBIE_EXPLORER));
    assert!(collected(&game, NEWBIE_EXPLORER_COMPLETE));

    // Standing there again does nothing, and a relog keeps it.
    let before = ledger(&game);
    let again = game.on_location(&here, 2_000).expect("movement is served");
    assert!(!again.replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])));
    assert_eq!(ledger(&game), before);
    let mut relog = fixture.load(Some(game.state()));
    assert!(collected(&relog, CURSED_GRAVEYARD) && completed(&relog, NEWBIE_EXPLORER));
    let again = relog.on_location(&here, 3_000).expect("movement is served");
    assert!(!again.replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])));
}

#[test]
fn sanctuary_town_hall_and_the_two_quarries_credit_only_their_own_visits() {
    let fixture = PickupFixture::new("quarry-visits");
    let mut game = fixture.load(None);
    // The old Burgl marker was inside Sanctuary, over a kilometre from the foreman.
    game.on_location(&at([-991.93, -6.471, 438.372]), 0).unwrap();
    assert!(!collected(&game, 1852));
    game.on_location(&at([-975.5724, 6.277, 414.5226]), 1_000).unwrap(); // Quills
    assert!(collected(&game, 1856));
    assert!(!collected(&game, 1852));
    game.on_location(&at([-540.86, 0.089, 1358.897]), 2_000).unwrap(); // Burgl
    assert!(collected(&game, 1852));
    // The mine is below the ridge. Walking over its roof must not clear the entry.
    game.on_location(&at([-902.914, 111.1, 2525.526]), 3_000).unwrap();
    assert!(!collected(&game, 1848));
    let mine = at([-902.914, -79.115, 2525.526]); // Gub Cargil
    game.on_location(&mine, 4_000).unwrap();
    assert!(collected(&game, 1848));
    let before = ledger(&game);
    let mut relog = fixture.load(Some(game.state()));
    relog.on_location(&mine, 5_000).unwrap();
    assert_eq!(ledger(&relog), before);
}

#[test]
fn briarheart_requires_the_palace_door_not_just_the_warpstone() {
    let fixture = PickupFixture::new("palace-visit");
    let mut game = fixture.load(None);
    game.on_location(&at([44.487, -30.922, 2804.612]), 0).unwrap();
    assert!(collected(&game, 901));
    assert!(!collected(&game, 1837));
    game.on_location(&at([59.09, -30.5, 2829.46]), 1_000).unwrap();
    assert!(collected(&game, 1837));
    assert!(!completed(&game, 245));
    game.on_location(&at(place(1838)), 2_000).unwrap();
    assert!(completed(&game, 245));
    assert!(collected(&game, 1893));
}

#[test]
fn nearby_warps_do_not_replace_the_actual_regional_visits() {
    let fixture = PickupFixture::new("regional-visits");
    let mut game = fixture.load(None);
    for (stamp, (entry, point)) in [
        (1922, [-444.471, -3.885, 186.237]), // Highroad warp
        (1923, [-1264.574, -49.042, 784.906]), // Stillwater warp
        (1877, [-718.069, -6.887, 789.279]), // Rainbow Lake
        (1919, [58.901, 29.872, -345.668]), // Chugaroot Patch
    ].into_iter().enumerate() {
        game.on_location(&at(point), stamp as u64 * 1_000).unwrap();
        assert!(collected(&game, entry));
    }
    for entry in [1924, 1925, 1927, 1929, 1875, 1876, 1921] {
        assert!(!collected(&game, entry));
    }
    for (index, (entry, point)) in [
        (1924, [-410.2, 0.2, 180.2]), // pet park
        (1925, [-509.01, -5.47, 163.47]), // Auguste
        (1926, [-447.58, -0.68, 326.01]),
        (1927, [-1299.05, -56.62, 827.86]), // Kanan
        (1928, [-1160.37, -40.69, 744.35]),
        (1929, [-1254.75, -61.31, 1014.43]), // party cake
        (1875, [-775.1, -6.27, 787.9]),
        (1876, [-817.655, 1.859, 841.031]), // kitchen approach
        (1917, [51.49, 25.02, -444.02]), // Guard Thoomlug
        (1918, [119.15, 34.86, -428.01]), // Wugawump
        (1921, [20.4, 24.75, -387.93]), // Postchug Runalug
    ].into_iter().enumerate() {
        game.on_location(&at(point), 4_000 + index as u64 * 1_000).unwrap();
        assert!(collected(&game, entry), "missed {entry}");
    }
    let mut reloaded = fixture.load(Some(game.state()));
    for (set, token) in [(253, 1899), (261, 1902), (262, 1931), (263, 1932)] {
        assert!(completed(&reloaded, set) && collected(&reloaded, token));
    }
    assert!(!completed(&reloaded, NEWBIE_EXPLORER));
    reloaded.on_location(&at([-1904.46, -39.79, 413.316]), 15_000).unwrap();
    assert!(collected(&reloaded, 84));
    for entry in [1889, 1890, 1891] {
        assert!(!collected(&reloaded, entry));
    }
    reloaded.on_location(&at([-1909.51, -44.39, 462.83]), 16_000).unwrap(); // Ricky
    reloaded.on_location(&at([-1830.4, -42.2, 431.2]), 17_000).unwrap(); // cafe
    assert!(collected(&reloaded, 1889) && collected(&reloaded, 1890));
    assert!(!collected(&reloaded, 1930) && !collected(&reloaded, NEWBIE_EXPLORER_COMPLETE));
    let park = at([-1809.56, -38.27, 500.1]);
    reloaded.on_location(&park, 18_000).unwrap();
    assert!(completed(&reloaded, 256) && collected(&reloaded, 1930));
    assert!(completed(&reloaded, NEWBIE_EXPLORER));
    assert!(collected(&reloaded, NEWBIE_EXPLORER_COMPLETE));
    let before = ledger(&reloaded);
    let mut replay = fixture.load(Some(reloaded.state()));
    let again = replay.on_location(&park, 19_000).unwrap();
    assert!(!again.replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])));
    assert_eq!(ledger(&replay), before);
}

#[test]
fn arriving_at_each_crop_farm_discovers_its_journal_entry_once() {
    let fixture = PickupFixture::new("crop-farm-discovery");
    let travel = json::read(&bundled().join("travel.json"));
    let mut game = fixture.load(None);
    for (point, entry) in [(21, 1919), (25, 1844)] {
        let farm = travel["points"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == point)
            .unwrap();
        let [x, y, z] = serde_json::from_value::<[f32; 3]>(farm["spawn"].clone()).unwrap();
        let outside = at([x + 50.0, y, z]);
        game.on_location(&outside, 0).unwrap();
        assert!(!collected(&game, entry));
        let arrival = at([x, y, z]);
        let out = game.on_location(&arrival, 1_000).unwrap();
        assert!(collected(&game, entry));
        assert!(out.replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])));
        game.on_location(&outside, 2_000).unwrap();
        game = fixture.load(Some(game.state()));
        assert!(collected(&game, entry));
        let again = game.on_location(&arrival, 3_000).unwrap();
        assert!(!again.replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])));
    }
}

fn discover(game: &mut Gameplay, now: u64, position: [f32; 3], expected: &[i32]) {
    let out = game.on_location(&at(position), now).unwrap();
    let entries: Vec<_> = out.replies.iter()
        .filter(|p| p.starts_with(&[38, 0, 10, 0]))
        .map(|p| i32::from_le_bytes(p[4..8].try_into().unwrap()))
        .collect();
    assert_eq!(entries, expected, "discovery at {position:?}");
    assert!(expected.is_empty() || out.changed);
}

fn visit_briarwood(fixture: &PickupFixture, mut game: Gameplay) -> Gameplay {
    discover(&mut game, 0, [-860., -50., 1697.], &[1835]);
    discover(&mut game, 1_000, [-901.38, -49.96, 1835.92], &[1834]);
    discover(&mut game, 2_000, [-714.59, -49.96, 1749.88], &[1836, 1892]);
    discover(&mut game, 3_000, [-644., -70.6, 2283.], &[1843]);
    discover(&mut game, 4_000, [-708., -44.85, 2069.], &[1844]);
    discover(&mut game, 5_000, [-561., -68.7, 2042.], &[1845]);
    discover(&mut game, 6_000, [-471., -55.55, 2074.], &[1846]);
    discover(&mut game, 7_000, [-773., -69.9, 2361.], &[1847]);
    discover(&mut game, 8_000, [-868., 74.65, 2483.], &[]);
    assert!(!completed(&game, 247));
    discover(&mut game, 9_000, [-871., -82.61, 2480.], &[1848, 1895]);
    game = fixture.load(Some(game.state()));
    discover(&mut game, 10_000, [-447., -88.3, 2300.], &[1840]);
    discover(&mut game, 11_000, [-550., -79.4, 2407.], &[1841]);
    discover(&mut game, 12_000, [-567., -53.21, 2555.], &[1839]);
    discover(&mut game, 13_000, [-238.3, -89.82, 2412.7], &[1842, 1894]);
    discover(&mut game, 14_000, [-37.41, -0.51, 2902.98], &[]);
    discover(&mut game, 15_000, [-176., -90.62, 2586.], &[1838]);
    discover(&mut game, 16_000, [44.49, -30.92, 2804.61], &[901]);
    assert!(!completed(&game, 257));
    let doorstep = [54., -30.2, 2827.];
    discover(&mut game, 17_000, doorstep, &[1837, 1893, 1933]);
    game = fixture.load(Some(game.state()));
    assert!([244, 245, 246, 247, 257].into_iter().all(|id| completed(&game, id)));
    assert!(collected(&game, 1933) && !completed(&game, 259));
    discover(&mut game, 18_000, doorstep, &[]);
    game
}

fn visit_wilds(fixture: &PickupFixture, mut game: Gameplay) -> Gameplay {
    // OHuwchqU5V0 156-248s. The rider skirts both landmarks without crossing their pivots.
    discover(&mut game, 156_000, [27.4, 26.89, -365.], &[]);
    discover(&mut game, 158_000, [42.7, 29.07, -364.], &[1919]);
    discover(&mut game, 170_000, [127.4, 33.9, -391.2], &[]);
    discover(&mut game, 174_000, [142.1, 33.06, -419.3], &[1918]);
    discover(&mut game, 240_000, [87.7, 30.96, -455.1], &[]);
    discover(&mut game, 242_000, [74.3, 24.7, -447.4], &[1917]);
    assert!(!completed(&game, 261));
    game = fixture.load(Some(game.state()));
    discover(&mut game, 260_000, [20.4, 24.75, -387.93], &[1921, 1902]);
    game = fixture.load(Some(game.state()));
    assert!(completed(&game, 261) && collected(&game, 1902) && !completed(&game, 258));
    discover(&mut game, 261_000, [17.88, 24.75, -411.58], &[]);

    // Each village must pay its own token before Newbie Explorer contributes to Wilds.
    discover(&mut game, 262_000, [-1904.46, -39.79, 413.32], &[84]);
    discover(&mut game, 263_000, [-1871., -46.55, 454.], &[1889]);
    discover(&mut game, 264_000, [-1830., -41.35, 431.], &[1890]);
    discover(&mut game, 265_000, [-1812., -38.2, 497.], &[1891, 1930]);
    discover(&mut game, 266_000, [-444.47, -3.89, 186.24], &[1922]);
    discover(&mut game, 267_000, [-410., 1.7, 157.], &[1924]);
    discover(&mut game, 268_000, [-513., -5.33, 161.], &[1925]);
    discover(&mut game, 269_000, [-447.58, -0.68, 326.01], &[1926, 1931]);
    discover(&mut game, 270_000, [-1264.57, -49.04, 784.91], &[1923]);
    discover(&mut game, 271_000, [-1312., -56.35, 813.], &[1927]);
    discover(&mut game, 272_000, [-1160.37, -40.69, 744.35], &[1928]);
    discover(&mut game, 273_000, [-1218., -56.95, 939.], &[1929, 1932, 1901]);
    assert!(completed(&game, NEWBIE_EXPLORER));
    game = fixture.load(Some(game.state()));

    // A moved NPC is not a landmark. Neither the obsolete Burgl position nor
    // Merk's Sunstone posting should unlock the distant quarry or hut.
    discover(&mut game, 274_000, [-992., 5.51, 438.], &[]);
    discover(&mut game, 275_000, [482.15, 65.42, 1747.05], &[]);
    discover(&mut game, 276_000, [-496.79, 1.44, 1072.], &[1849]);
    discover(&mut game, 277_000, [-434., 0.4, 1316.], &[1850]);
    discover(&mut game, 278_000, [-601., 1.3, 1219.], &[1851]);
    discover(&mut game, 279_000, [-541., 0.05, 1359.], &[1852]);
    discover(&mut game, 280_000, [-560., 3.3, 1289.], &[1853, 1896]);
    discover(&mut game, 281_000, [-1396., -29.4, 280.], &[1860]);
    discover(&mut game, 282_000, [-1312., -32.9, 104.], &[1861]);
    discover(&mut game, 283_000, [-1359., -35.35, 552.], &[1862, 1897]);
    discover(&mut game, 284_000, [70.28, 40.28, 1048.47], &[1872]);
    discover(&mut game, 285_000, [126.08, 37.78, 1035.71], &[1870]);
    discover(&mut game, 286_000, [102., 36., 1009.], &[1874]);
    discover(&mut game, 287_000, [135., 69., 1212.], &[1871]);
    discover(&mut game, 288_000, [26.48, 61., 1250.6], &[1873, 1898]);
    discover(&mut game, 289_000, [-774., -6.17, 784.], &[1875]);
    discover(&mut game, 290_000, [-750., 0.8, 845.], &[1876]);
    discover(&mut game, 291_000, [-710., -6.28, 795.], &[1877, 1899]);
    discover(&mut game, 292_000, [-1080., -38.8, -431.], &[1888]);
    discover(&mut game, 293_000, [-1012., -39.25, -315.], &[1907]);
    assert!(!completed(&game, 258));
    let flowers = [-1065., -22., -271.];
    discover(&mut game, 294_000, flowers, &[1908, 1900, 1934]);
    game = fixture.load(Some(game.state()));
    assert!([248, 250, 252, 253, 255, 256, 258, 261, 262, 263, 264]
        .into_iter().all(|id| completed(&game, id)));
    assert!(collected(&game, 1934) && !completed(&game, 259));
    discover(&mut game, 295_000, flowers, &[]);
    game
}

#[test]
fn sacred_grove_explorer_requires_every_region_and_survives_reconnect() {
    let fixture = PickupFixture::new("sacred-grove-explorer");
    let game = visit_briarwood(&fixture, fixture.load(None));
    let mut game = visit_wilds(&fixture, game);

    discover(&mut game, 300_000, [-1414.64, -27.63, 351.57], &[82]);
    discover(&mut game, 301_000, [-1212.88, -13.96, 463.84], &[1854]);
    discover(&mut game, 302_000, [-1170., 6.6, 373.], &[1855]);
    discover(&mut game, 303_000, [-975., 6.25, 415.], &[1856]);
    discover(&mut game, 304_000, [-1155., 5.65, 224.], &[1859]);
    discover(&mut game, 305_000, [-1100., 5.2, 216.], &[1857]);
    // The palace garden above the Heartseed and the adjacent mural room VII.
    discover(&mut game, 306_000, [-986., 5.2, 284.], &[]);
    discover(&mut game, 307_000, [-1004., -28.98, 272.], &[]);
    assert!(!completed(&game, 249));
    discover(&mut game, 308_000, [-986., -28.75, 284.], &[1858, 1904]);

    // The previous ferry entry was at the warpstone, far from the actual pier.
    discover(&mut game, 310_000, [-2140.76, -32.95, 1041.53], &[1833]);
    discover(&mut game, 311_000, [-2133.31, -32.95, 1043.57], &[]);
    discover(&mut game, 312_000, [-1726.36, -30.61, 845.14], &[1863]);
    discover(&mut game, 313_000, [-1884., -32.54, 1042.], &[1864]);
    discover(&mut game, 314_000, [-2161., -32.8, 1120.], &[1866]);
    discover(&mut game, 315_000, [-2190.73, -28.38, 1075.75], &[1869]);
    discover(&mut game, 316_000, [-2329., -32.4, 1241.], &[1868]);
    discover(&mut game, 317_000, [-2436., -30.1, 1012.], &[1865]);
    discover(&mut game, 318_000, [-2502., -25.05, 1083.], &[1867, 1905]);
    game = fixture.load(Some(game.state()));

    discover(&mut game, 320_000, [-636.96, 9.31, -1041.62], &[904]);
    discover(&mut game, 321_000, [-789., 16.85, -1106.], &[1880]);
    discover(&mut game, 322_000, [-394., 10.8, -1140.], &[1879]);
    discover(&mut game, 323_000, [-424., -0.95, -1177.], &[1878]);
    discover(&mut game, 324_000, [-476., -45.01, -1298.], &[1883]);
    discover(&mut game, 325_000, [-381., -24.75, -1240.], &[1884]);
    discover(&mut game, 326_000, [-242., -29.25, -1165.], &[1881]);
    discover(&mut game, 327_000, [-269., -45.53, -1309.], &[1886]);
    discover(&mut game, 328_000, [-45.18, -31.05, -1172.11], &[1885, 1906]);

    discover(&mut game, 330_000, [51.39, 30.99, 363.16], &[83]);
    discover(&mut game, 331_000, [198., 28.85, 429.], &[1912]);
    discover(&mut game, 332_000, [319., 27.1, 504.], &[1909]);
    discover(&mut game, 333_000, [366., 54.73, 551.], &[1916]);
    discover(&mut game, 334_000, [407., 47.07, 346.], &[1910]);
    discover(&mut game, 335_000, [261., 22.29, 261.], &[1911]);
    discover(&mut game, 336_000, [316., 117.65, 137.], &[1915]);
    discover(&mut game, 337_000, [54., 125.6, 184.], &[1914]);
    assert!(!completed(&game, 260) && !completed(&game, 259));
    let overlook = [6., 105.2, 455.];
    discover(&mut game, 338_000, overlook, &[1913, 1903]);
    let saved = ledger(&game);
    game = fixture.load(Some(game.state()));
    assert!([249, 251, 254, 257, 258, 260, 259].into_iter().all(|id| completed(&game, id)));
    discover(&mut game, 339_000, overlook, &[]);
    assert_eq!(ledger(&game), saved);
}

#[test]
fn every_spot_names_a_catalogue_entry_on_the_exploration_tab() {
    let catalogue = catalogue();
    let file = json::read(&bundled().join("collection_places.json"));
    let mut seen = BTreeSet::new();
    for row in file["places"].as_array().unwrap() {
        let entry = row["entry_id"].as_i64().unwrap() as i32;
        let (_, owner) = catalogue.entry(entry).expect("a place names a real entry");
        assert_eq!(
            owner.category_id, 1,
            "entry {entry} is not an exploration entry"
        );
        assert!(seen.insert(entry), "entry {entry} has two spots");
        assert!(row["source"].as_str().is_some_and(|s| !s.is_empty()));
    }
    for row in file["gaps"].as_array().unwrap() {
        let entry = row["entry_id"].as_i64().unwrap() as i32;
        assert!(catalogue.entry(entry).is_some() && !seen.contains(&entry));
    }
}

#[test]
fn an_entry_only_row_fills_its_entry_and_leaves_the_bag_alone() {
    // A placed node whose table holds a row with no item, and a seed that draws that row.
    let probe = shipped_nodes();
    let nodes = json::read(&bundled().join("collection_nodes.json"));
    let pool = nodes["pools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|pool| {
            pool["drop_table"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["item_definition_id"] == 0)
        })
        .expect("a pool with an entry-only row");
    let spawn = nodes["spawns"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|spawn| spawn["pool_key"] == pool["key"])
        .map(|spawn| spawn["id"].as_u64().unwrap() as u32)
        .find(|id| probe.is_collect(collection_node_guid(*id)))
        .expect("a placed node of that pool");
    let guid = collection_node_guid(spawn);
    let (seed, entry) = (0..10_000u64)
        .find_map(|seed| {
            let mut nodes = shipped_nodes();
            nodes.seed_rolls(seed);
            match nodes.collect_drop(guid) {
                Some((0, Some(entry))) => Some((seed, entry)),
                _ => None,
            }
        })
        .expect("a seed that draws an entry-only row");
    let position = probe
        .actors()
        .find(|actor| actor.guid == guid)
        .unwrap()
        .position;

    let fixture = PickupFixture::new("collect-entry-only");
    let mut game = fixture.load(None);
    game.seed_collection_rolls(seed);
    let who = at(position);
    game.update_npc_visibility(&who)
        .expect("the view is served");
    let bag = game.state().inventory.items;
    let request = NpcInteractRequest {
        target: guid,
        trailing_flag: false,
    };
    let out = game
        .handle_in_world(&request.encode(), &who, 0)
        .expect("the 26/8 request is accepted");
    assert!(out.changed && collected(&game, entry));
    assert!(out.replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])));
    assert_eq!(
        game.state().inventory.items,
        bag,
        "no item for an entry-only row"
    );
    // The node is gone: a second click is refused and records nothing new.
    let before = ledger(&game);
    game.handle_in_world(&request.encode(), &who, 1)
        .expect("the 26/8 request is accepted");
    assert_eq!(ledger(&game), before);
}

#[test]
fn a_set_finished_before_chains_existed_pays_its_chain_on_the_next_movement() {
    // An older save: Stillwater Crossing finished (and the two other Newbie entries held), but
    // its Newbie Explorer entry was never recorded.
    let fixture = PickupFixture::new("collect-backfill");
    let mut state = fixture.load(None).state();
    let mut extras = state.progression_extras.take().unwrap_or_default();
    extras.collections = serde_json::from_value(json!({
        "collected": [1927, 1928, 1929, 1930, 1931],
        "completed": [STILLWATER_CROSSING],
    }))
    .unwrap();
    state.progression_extras = Some(extras);
    let mut game = fixture.load(Some(state));
    assert!(!collected(&game, STILLWATER_NEWBIE));

    // Anywhere in the world, far from every spot: one owed entry per movement.
    let who = at([5_000.0, 0.0, 5_000.0]);
    let first = game.on_location(&who, 0).expect("movement is served");
    assert!(first.changed && collected(&game, STILLWATER_NEWBIE));
    assert!(completed(&game, NEWBIE_EXPLORER) && collected(&game, NEWBIE_EXPLORER_COMPLETE));
    let before = ledger(&game);
    let again = game.on_location(&who, 1_000).expect("movement is served");
    assert!(!again.replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])));
    assert_eq!(ledger(&game), before, "the chain is paid once");
}

#[test]
fn an_entry_only_row_whose_entry_is_held_is_left_out_of_the_draw() {
    let nodes = json::read(&bundled().join("collection_nodes.json"));
    let probe = shipped_nodes();
    let guid = nodes["spawns"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|spawn| spawn["pool_key"] == "southern-wilds-robgoblin-junk")
        .map(|spawn| collection_node_guid(spawn["id"].as_u64().unwrap() as u32))
        .find(|guid| probe.is_collect(*guid))
        .expect("a placed junkpile");
    let mut entry_only = 0;
    for seed in 0..2_000u64 {
        let mut nodes = shipped_nodes();
        nodes.seed_rolls(seed);
        entry_only += usize::from(matches!(nodes.collect_drop(guid), Some((0, _))));
        let (item, _) = nodes
            .collect_drop_skipping(guid, |_| true)
            .expect("item rows remain");
        assert_ne!(item, 0, "seed {seed} drew a row that gives nothing");
    }
    assert!(entry_only > 0, "the pool no longer holds an entry-only row");
}
