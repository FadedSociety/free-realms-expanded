//! L093: the shipped Mystery Chests. The five chests (reconstructed Type 28 definitions in
//! `data/release/item-table-supplement.json`) and their bindings (`data/release/mystery_chests.json`) load with their wiki prizes through the real
//! loaders, from the release's content (`data/content` with `data/release` laid over it).
#[path = "common/content_copy.rs"]
mod content_copy;

use osfr_tools::{inventory::Inventory, mystery_chest_loot::MysteryChests};
use serde_json::Value;
use std::{fs, path::PathBuf};

fn merged() -> PathBuf {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data");
    let root = std::env::temp_dir().join(format!("osfr-chests-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    content_copy::copy_tree(&data.join("content"), &root);
    content_copy::copy_tree(&data.join("release"), &root);
    root
}

#[test]
fn the_five_chests_load_with_their_prizes() {
    let dir = merged();
    let inventory = Inventory::load(&dir, None).unwrap();
    assert!(MysteryChests::load(&dir, &inventory).unwrap().is_some());
    let chests: Value =
        serde_json::from_slice(&fs::read(dir.join("mystery_chests.json")).unwrap()).unwrap();
    let chests = chests["chests"].as_array().unwrap();
    let icons = [7666, 7723, 7777, 8134, 8500];
    assert_eq!(
        chests.len(),
        5,
        "Original, Sci-Fi, Clockwork, Snow Days, Chest of Wonders"
    );
    for (chest, icon) in chests.iter().zip(icons) {
        let id = chest["definition_id"].as_i64().unwrap() as i32;
        let shown = inventory.presentation(id).unwrap();
        assert_eq!((shown.item_type, shown.icon_id), (28, icon), "chest {id}");
    }
    let rule = |chest: &Value, key: &str| {
        chest["rewards"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p.get(key).is_some())
            .count()
    };
    assert_eq!(
        rule(&chests[1], "members"),
        1,
        "the Flying Saucer is the members' prize"
    );
    assert_eq!(
        rule(&chests[3], "members"),
        1,
        "Santa's Sleigh-mobile is the members' prize"
    );
    assert_eq!(
        rule(&chests[4], "gender"),
        10,
        "the Desert Traveler and Elegant Desert sets"
    );
    let _ = fs::remove_dir_all(&dir);
}

fn units(bag: &Inventory, id: i32) -> u32 {
    bag.state().items.iter()
        .filter(|item| item.definition_id == id && item.rental.is_none())
        .map(|item| item.spendable().saturating_sub(item.consumed_count))
        .sum()
}

#[test]
fn luau_party_favor_pays_one_coin_or_pinwheel_prize_without_a_key() {
    party_prizes(450, [57023, 57026, 57024]);
}

#[test]
fn winter_party_gift_pays_one_coin_or_holiday_treat_prize_without_a_key() {
    party_prizes(76630, [76621, 76624, 76627]);
}

fn party_prizes(gift: i32, prizes: [i32; 3]) {
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut bag = Inventory::load(&release, None).unwrap();
    let table = MysteryChests::load(&release, &bag).unwrap().unwrap();
    assert_eq!(units(&bag, 78137), 0);
    for draw in 0..4 {
        let instance = bag.grant(0, gift, 1).unwrap().granted[0].0;
        let before = prizes.map(|id| units(&bag, id));
        let coins = bag.state().coins;
        let (replies, _) = table.open_gifts(&mut bag, 77, false, 0, &|_, _| draw);
        assert_eq!(units(&bag, gift), 0);
        let mut panels = replies.iter().filter(|p| p.starts_with(&[50, 0, 1]));
        let panel = panels.next().expect("favor prize");
        assert!(panels.next().is_none());
        assert_eq!(panel[40..48], (instance as u64).to_le_bytes());
        assert_eq!(panel[48..56], 77u64.to_le_bytes());
        let award = if draw == 0 { 15u32 } else { 0 };
        assert_eq!(bag.state().coins, coins + award);
        assert_eq!(panel[4..8], award.to_le_bytes());
        let balance = replies.iter().find(|p| p.starts_with(&[38, 0, 19, 0]));
        if draw == 0 {
            assert_eq!(balance.unwrap()[4..8], (coins + 15).to_le_bytes());
            assert_eq!(panel[64..68], 0i32.to_le_bytes());
        } else {
            assert!(balance.is_none());
            assert_eq!(panel[85..89], 1i32.to_le_bytes());
            assert_eq!(panel[89..93], prizes[draw as usize - 1].to_le_bytes());
        }
        for (index, id) in prizes.into_iter().enumerate() {
            assert_eq!(units(&bag, id), before[index] + u32::from(draw == index as u64 + 1));
        }
    }
}

#[test]
fn the_gifting_tree_draws_one_daily_prize_but_the_named_present_always_pays_reindeer() {
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut bag = Inventory::load(&release, None).unwrap();
    let table = MysteryChests::load(&release, &bag).unwrap().unwrap();
    let daily = [76620, 76621, 76622, 76624, 76625, 76626, 76627, 76536, 76537, 76538];
    for draw in 0u64..73 {
        let prize = daily[if draw < 70 { draw / 10 } else { draw - 63 } as usize];
        let before = units(&bag, prize);
        let sweater = units(&bag, 76539);
        bag.grant(0, 1912, 1).unwrap();
        bag.grant(0, 76633, 1).unwrap();
        table.open_gifts(&mut bag, 77, true, 1 + (draw % 2) as i32, &|_, _| draw);
        assert_eq!(units(&bag, prize), before + 1);
        assert_eq!(units(&bag, 76539), sweater + 1);
        assert_eq!(units(&bag, 1912) + units(&bag, 76633), 0);
    }
}

#[test]
fn battle_item_mystery_pack_gives_three_of_one_kind_per_draw() {
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut bag = Inventory::load(&release, None).unwrap();
    let table = MysteryChests::load(&release, &bag).unwrap().unwrap();
    let pack = bag.presentation(10482).unwrap();
    assert_eq!((pack.item_type, pack.name_id, pack.description_id), (6, 6666, 6667));
    let prizes = [3015, 3025, 3084, 3011, 3013];
    for (draw, prize) in prizes.into_iter().enumerate() {
        let before = prizes.map(|id| units(&bag, id));
        bag.grant(0, 10482, 1).unwrap();
        table.open_gifts(&mut bag, 77, false, 0, &|_, index| {
            assert_eq!(index, 0, "one roll per pack");
            draw as u64
        });
        assert_eq!(units(&bag, 10482), 0);
        for (id, count) in prizes.into_iter().zip(before) {
            assert_eq!(units(&bag, id), count + if id == prize { 3 } else { 0 });
        }
    }
}

/// L094: the Mystery Key sells in the Marketplace at the wiki's 180 SC on the client's own
/// "Mystery Chests" category shelf (408, name 436411).
#[test]
fn the_mystery_key_has_its_marketplace_shelf() {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content/stores.json");
    let stores: Value = serde_json::from_slice(&fs::read(data).unwrap()).unwrap();
    let key = stores["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["item_id"] == 78137)
        .expect("the key row");
    assert_eq!(
        (key["sc_price"].as_u64(), key["category_id"].as_u64()),
        (Some(180), Some(408))
    );
    let shelves = stores["station_cash"]["item_shelves"].as_array().unwrap();
    assert!(shelves.iter().any(|shelf| {
        shelf["category_id"] == 408
            && shelf["category_name_id"] == 436411
            && shelf["item_category_ids"]
                .as_array()
                .unwrap()
                .contains(&Value::from(408))
    }));
}
