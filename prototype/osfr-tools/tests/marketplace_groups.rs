//! P-shops-marketplace: the welcome splash's Popular Items and the Marketplace's Hot New Items.
//!
//! Client path: `WelcomeHandler:Show` (ScriptsBase.lua) requests the wallet (66/10, `00b43bc0`),
//! then `InGamePurchaseStoreScreen.SelectStoreBundleGroup(6)`; `StoreBundleGroupContents__Refresh`
//! (`009a3a50`) looks group 6 up in the store's 66/9 group map and lists its bundles, and the
//! `StoreItemGroupContents` data-source update calls `WelcomeHandler:AddHotNewItems`, which fills
//! the panel from each bundle's name, description, price and image. Before this piece the 66/9
//! packet carried one group keyed 1 (the client's Miniclip affiliate group), so group 6 was empty
//! and the panel showed "undefined" (ROADMAP item 3, owner 2026-10-26). The Marketplace's own
//! "Hot New Items!" category (`MarketplaceCategoryIds.NEW_ITEMS`, `EnableNewStoreBundleFilter`)
//! lists the bundles whose IsNewItem byte (+241, `009a56d0` case 26) is set.

use osfr_tools::{
    coin_shop::{CoinShop, StoreCatalogue},
    inventory::Inventory,
    station_cash::{BundleGroup, Config, Wallet},
};
use std::path::PathBuf;

#[path = "common/gateway_packets.rs"]
mod gateway_packets;
#[path = "support/marketplace_groups.rs"]
mod marketplace_groups;
#[path = "support/scratch.rs"]
mod scratch;
use marketplace_groups::{bundle_groups, group};

fn inventory_content() -> PathBuf {
    std::env::var_os("OSFR_STATION_CASH_CONTENT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../lab/reports/round70-native-20261016T061000Z/content")
        })
}

fn shipped_shop() -> CoinShop {
    let directory = inventory_content();
    let inventory = Inventory::load(&directory, None).expect("item content loads");
    let stores = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content/stores.json");
    let catalogue = StoreCatalogue::load(&stores).expect("store catalogue loads");
    CoinShop::new(&directory, inventory, catalogue, usize::MAX, None, Wallet::default())
        .expect("shop loads")
}

#[test]
fn the_welcome_splash_wallet_request_brings_the_popular_items_group() {
    let mut shop = shipped_shop();
    let outcome = shop.handle(&[66, 0, 10, 0]).expect("wallet request");
    let packet = outcome
        .replies
        .iter()
        .find(|packet| packet.starts_with(&[66, 0, 9, 0]))
        .expect("the 66/10 reply carries the 66/9 bundle groups");
    let groups = bundle_groups(packet);
    let (_, name_id, bundles) = groups
        .iter()
        .find(|(id, _, _)| *id == 6)
        .expect("group 6, the one WelcomeHandler:Show selects");
    assert_eq!(*name_id, 156_763, "Legacy StoreBundleGroups.json Top Sellers");
    assert!(bundles.len() >= 4, "enough tiles for the carousel: {bundles:?}");
    for bundle in bundles {
        let listing = shop
            .sc_catalogue()
            .listing(*bundle)
            .expect("a popular item is a listed bundle");
        assert!(listing.price > 0 && listing.name_id > 0 && listing.description_id > 0);
    }
    assert!(
        groups.iter().all(|(id, _, _)| !(1..=3).contains(id)),
        "no group uses the client's Miniclip/Bigpoint/Members-Only ids: {groups:?}"
    );
}

/// Native 2026-11-12: with no event running, the event-gated Top Sellers dropped out and the
/// welcome panel read "undefined". The year-round members alone must fill the carousel.
#[test]
fn popular_items_stay_filled_when_no_event_is_running() {
    let mut shop = shipped_shop();
    shop.follow_events(|_| None);
    let outcome = shop.handle(&[66, 0, 10, 0]).expect("wallet request");
    let packet = outcome
        .replies
        .iter()
        .find(|packet| packet.starts_with(&[66, 0, 9, 0]))
        .expect("66/9 bundle groups");
    let groups = bundle_groups(packet);
    let (_, _, bundles) = groups
        .iter()
        .find(|(id, _, _)| *id == 6)
        .expect("group 6 is sent out of season");
    assert!(bundles.len() >= 6, "a full carousel out of season: {bundles:?}");
    for bundle in bundles {
        assert!(shop.sc_catalogue().listing(*bundle).is_some(), "{bundle} is listed");
    }
}

#[test]
fn sold_out_owned_and_out_of_season_offers_leave_promotions_not_the_catalogue() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data");
    let release = dir.join("release");
    let mut shop = CoinShop::new(
        &release,
        Inventory::load(&release, None).unwrap(),
        StoreCatalogue::load(&dir.join("content/stores.json")).unwrap(),
        usize::MAX,
        None,
        Wallet { balance: 2_000, ..Wallet::default() },
    ).unwrap();
    let scratch = scratch::Scratch::new("promotions");
    let path = scratch.path().join("shop-stock.json");
    shop.set_stock_file(path.clone());
    shop.set_buyer(7);
    shop.follow_events(|key| (key == "halloween").then_some(1));
    let top = |shop: &mut CoinShop| group(&shop.handle(&[66, 0, 10, 0]).unwrap().replies, 6);
    let offer = group(&shop.marketplace_packets(), 4);
    let featured = shop.sc_catalogue().listing(offer[0]).unwrap();
    assert!(featured.price != 0 && featured.icon_id != 0 && !featured.ride && !featured.deed);
    assert_eq!(shop.inventory().presentation(featured.item_id).unwrap().item_type, 1);

    let ride = 76_855;
    assert!(top(&mut shop).contains(&ride));
    for (tracking, item) in [(1, 78), (2, ride), (3, 69_193), (4, 69_193)] {
        assert!(shop.handle(&gateway_packets::marketplace_order(tracking, item, 1, "0")).unwrap().changed);
    }
    assert_eq!(top(&mut shop), [69_193, 78], "owned ride is view-only");
    assert!(shop.sc_catalogue().listing(ride).is_some());
    let mut ledger = osfr_tools::shop_stock::Ledger::load(&path).unwrap();
    ledger.counters.get_mut("limited_edition_werewolf_outfit").unwrap().sold = 200;
    ledger.save(&path).unwrap();
    assert_eq!(top(&mut shop), [78], "another buyer exhausted the shared outfit");
    assert!(shop.sc_catalogue().listing(69_193).is_some(), "sales projection did not delist stock");
    shop.follow_events(|key| (key == "halloween").then_some(2));
    assert_eq!(top(&mut shop), [69_193, 78], "new run, fresh stock");
    std::fs::write(&path, b"broken").unwrap();
    assert_eq!(top(&mut shop), [78], "unreadable stock affects only limited offers");
    std::fs::remove_file(&path).unwrap();
    shop.follow_events(|_| None);
    assert_eq!(top(&mut shop), [78], "closed season");
}

#[test]
fn new_items_are_flagged_and_everything_else_is_not() {
    let shop = shipped_shop();
    let config = shop.sc_catalogue().config();
    assert!(!config.new_item_ids.is_empty(), "shipped data names new items");
    let flagged: Vec<i32> = shop
        .sc_catalogue()
        .listings()
        .iter()
        .filter(|listing| listing.new_item)
        .map(|listing| listing.item_id)
        .collect();
    let mut expected = config.new_item_ids.clone();
    expected.sort_unstable();
    assert_eq!(flagged, expected, "every new row is listed and flagged, nothing else is");
}

#[test]
fn bundle_group_data_is_refused_when_malformed() {
    let base = shipped_shop().sc_catalogue().config().clone();
    let group = |id: u32, name_id: u32, item_ids: Vec<i32>| BundleGroup {
        id,
        name_id,
        description_id: 0,
        item_ids,
    };
    let cases: [(&str, Vec<BundleGroup>, Vec<i32>); 5] = [
        ("duplicate id", vec![group(6, 1, vec![1]), group(6, 2, vec![2])], vec![]),
        ("zero id", vec![group(0, 1, vec![1])], vec![]),
        ("no name", vec![group(6, 0, vec![1])], vec![]),
        ("empty group", vec![group(6, 1, vec![])], vec![]),
        ("bad new item", vec![], vec![0]),
    ];
    for (what, bundle_groups, new_item_ids) in cases {
        let config = Config {
            bundle_groups,
            new_item_ids,
            ..base.clone()
        };
        assert!(config.validate().is_err(), "{what} must be refused");
    }
    assert!(base.validate().is_ok(), "the shipped policy loads");
}
