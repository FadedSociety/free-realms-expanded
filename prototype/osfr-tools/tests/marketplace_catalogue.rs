//! Open the shipped Marketplace as a fresh character. Derive stock from the authored prices,
//! not from the inventory: a missing release definition must fail this test, not shrink its oracle.
use osfr_tools::{
    coin_shop::CoinShop,
    inventory::Inventory,
    station_cash::{Config, RIDE_ITEM_TYPE, RideCategory},
};
use serde::Deserialize;
use std::{collections::{BTreeMap, BTreeSet}, fs, path::Path};

#[path = "common/gateway_packets.rs"]
#[allow(dead_code)]
mod gateway_packets;
#[path = "support/marketplace_groups.rs"]
#[allow(dead_code)]
mod marketplace_groups;
#[path = "support/packets.rs"]
#[allow(dead_code)]
mod packets;

#[derive(Deserialize)]
struct Store {
    station_cash: Config,
    items: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    item_id: i32,
    sc_price: Option<u32>,
    sc_icon_id: Option<u32>,
    live_event: Option<String>,
    stock_per_event: Option<u32>,
    category_id: Option<u32>,
    ride_category: Option<RideCategory>,
    family: Option<String>,
    #[serde(default)]
    boombox: bool,
    #[serde(default)]
    earn_only: bool,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        self.0.split_off(..n).expect("truncated Marketplace packet")
    }

    fn word(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }

    fn text(&mut self) -> &'a [u8] {
        let n = self.word() as usize;
        self.take(n)
    }

    fn image_field(&mut self, id: u32) -> u32 {
        match self.text() {
            b"" => 0,
            bytes => std::str::from_utf8(bytes).unwrap().parse()
                .unwrap_or_else(|_| panic!("item {id}: invalid image field {bytes:?}")),
        }
    }
}

struct Shelf {
    parent: u32,
    advertised: u32,
    reachable: u32,
}

// StoreItems (0099f150, 0099d7e0) accepts a selected category if any category in the
// bundle's group is that category or a descendant. Multiple paths still show one tile.
fn navigation(replies: &[Vec<u8>]) -> (BTreeMap<u32, Shelf>, BTreeMap<u32, BTreeSet<u32>>) {
    let mut tree = BTreeMap::new();
    let mut r = Reader(&packets::packet(replies, 66, 7)[4..]);
    for _ in 0..r.word() {
        let id = r.word();
        assert!(id != 0 && r.word() == id, "invalid category key {id}");
        assert_ne!(r.word(), 0, "category {id} has no name");
        r.text();
        r.text();
        let shelf = Shelf { parent: r.word(), advertised: r.word(), reachable: 0 };
        r.word(); // display order
        assert!(tree.insert(id, shelf).is_none(), "duplicate category {id}");
    }
    assert_eq!(r.0.len(), 1, "66/7 ends with the sorted flag");
    let mut groups = BTreeMap::new();
    let mut r = Reader(&packets::packet(replies, 66, 6)[4..]);
    for _ in 0..r.word() {
        let group = r.word();
        assert!(group != 0 && r.word() == group, "invalid category group {group}");
        let mut reachable = BTreeSet::new();
        for _ in 0..r.word() {
            let mut id = r.word();
            assert_ne!(id, 0, "group {group} points to the root sentinel");
            let mut depth = 0;
            while id != 0 {
                depth += 1;
                assert!(depth <= tree.len(), "cycle at category {id} in group {group}");
                reachable.insert(id);
                id = tree.get(&id).unwrap_or_else(|| panic!("group {group}: missing category {id}")).parent;
            }
        }
        assert!(!reachable.is_empty(), "empty category group {group}");
        assert!(groups.insert(group, reachable).is_none(), "duplicate category group {group}");
    }
    assert!(r.0.is_empty(), "66/6 trailing bytes");
    (tree, groups)
}

fn check_shelf(row: &Row, kind: i32, config: &Config, path: &BTreeSet<u32>) {
    let require = |category| assert!(path.contains(&category),
        "item {} missing from category {category}; selectable under {path:?}", row.item_id);
    assert_eq!(path.contains(&115), row.live_event.is_some(), "Holiday: {}", row.item_id);
    assert_eq!(path.contains(&263), row.stock_per_event.is_some(), "Limited: {}", row.item_id);
    if row.boombox {
        require(config.boombox_shelf.unwrap().category_id);
    } else if row.ride_category.is_some() || kind == RIDE_ITEM_TYPE {
        require(config.category_id);
        if let Some(key) = row.ride_category {
            let ride = config.ride_categories.iter().find(|s| s.key == key).unwrap();
            require(ride.category_id);
        }
        if let Some(key) = &row.family {
            let family = config.ride_families.iter().find(|s| &s.key == key).unwrap();
            require(family.category_id);
        }
    } else {
        let shelf = config.item_shelves.iter()
            .find(|s| s.item_ids.contains(&row.item_id))
            .or_else(|| config.item_shelves.iter().find(|s|
                row.category_id.is_some_and(|id| s.item_category_ids.contains(&id))))
            .or_else(|| config.item_shelves.iter().find(|s| s.item_types.contains(&kind)))
            .unwrap_or_else(|| panic!("item {} has no configured shelf", row.item_id));
        require(shelf.category_id);
    }
}

// A cold client cannot finish loading a tile until its 35/37 definitions precede the
// pending-clear pair (66/28, 00b40050). A pack needs each piece, not just its shell.
fn check_content(shop: &mut CoinShop, store: u32, id: u32, pieces: &mut [u32]) {
    let request = gateway_packets::marketplace_content(&[(store, id, pieces)]);
    let replies = shop.handle(&request).unwrap().replies;
    let [batch, ready] = replies.as_slice() else { panic!("item {id}: incomplete content reply") };
    let (count, records) = gateway_packets::definition_batch(batch);
    pieces.sort_unstable();
    assert_eq!(count as usize, pieces.len(), "item {id}: definition count");
    let mut remaining = records.as_slice();
    for &piece in pieces.iter() {
        let definition = shop.inventory().definition_record(piece as i32)
            .unwrap_or_else(|| panic!("item {id}: missing piece {piece}"));
        remaining = remaining.strip_prefix(definition)
            .unwrap_or_else(|| panic!("item {id}: wrong definition for {piece}"));
    }
    assert!(remaining.is_empty(), "item {id}: extra definitions");
    let mut r = Reader(ready);
    assert_eq!(r.take(4), [66, 0, 28, 0], "item {id}: pending content");
    assert_eq!((r.word(), r.word(), r.word()), (1, store, id), "item {id}: pending pair");
    assert!(r.0.is_empty(), "item {id}: trailing 66/28 bytes");
}

fn check_view(shop: &mut CoinShop, store: &Store, all_open: bool) {
    let config = &store.station_cash;
    shop.follow_events(|_| all_open.then_some(1));
    let mut expected = BTreeMap::new();
    for row in &store.items {
        let Some(price) = row.sc_price else { continue };
        // Empty prize lists explicitly withhold unfinished packs. Missing definitions,
        // including a single missing piece of a populated pack, are NOT exceptions.
        if row.earn_only || (!all_open && row.live_event.is_some())
            || config.pack_contents.get(&row.item_id).is_some_and(Vec::is_empty)
        {
            continue;
        }
        let id = row.item_id as u32;
        let price = (f64::from(price) * config.sc_price_scale).round() as u32;
        assert!(expected.insert(id, (row, price)).is_none(), "duplicate SC item {id}");
    }
    assert!(!expected.is_empty(), "no eligible SC stock");
    // The same display names are used by other editions. These are the actual
    // StoreBundles marketing IDs, not vendor variants or the similarly named Wolf pet.
    for id in [76_716, 76_766, 76_772, 76_773, 9_041, 13_659, 13_660, 13_663] {
        assert!(expected.contains_key(&id), "missing SC equipment {id}");
    }
    for (offer, duplicate) in [(15_512, 16_891), (15_513, 16_892)] {
        assert!(expected.contains_key(&offer) && !expected.contains_key(&duplicate),
            "Cloud Bridge {offer} must have one listing for the same fixture");
    }
    let replies = shop.handle(&[66, 0, 10, 0]).unwrap().replies;
    let (mut tree, groups) = navigation(&replies);
    let opening = shop.handle(&[66, 0, 38, 0]).unwrap().replies;
    let mut flags = BTreeMap::new();
    let mut r = Reader(&packets::packet(&opening, 66, 39)[4..]);
    for _ in 0..r.word() {
        let id = r.word();
        assert!(flags.insert(id, r.take(1)[0]).is_none(), "duplicate owned flag {id}");
    }
    assert!(r.0.is_empty(), "66/39 trailing bytes");

    // 00b43170 -> 00b41860: walk the keyed bundle map, including variable-length
    // image strings and content lists. 009a56d0 reads the tile columns from these rows.
    let mut r = Reader(&packets::packet(&replies, 66, 5)[4..]);
    assert_eq!((r.word(), r.word(), r.word()), (1, config.store_id, config.store_id));
    assert_eq!((r.word(), r.word()), (140269, 140271), "Marketplace title and description");
    r.text();
    r.text();
    let mut seen = BTreeSet::new();
    let mut pieces = Vec::new();
    for _ in 0..r.word() {
        let id = r.word();
        assert!(seen.insert(id), "duplicate 66/5 item {id}");
        let &(row, price) = expected.get(&id).unwrap_or_else(|| panic!("ineligible SC item {id}"));
        let listing = shop.sc_catalogue().listing(id).unwrap_or_else(|| panic!("unorderable item {id}"));
        assert_eq!((listing.item_id, listing.price), (row.item_id, price), "item {id}: order quote");
        let p = shop.inventory().presentation(row.item_id).unwrap_or_else(|e| panic!("item {id}: {e}"));
        let description = if p.description_id > 0 { p.description_id } else { p.name_id };
        let icon = row.sc_icon_id.unwrap_or(p.icon_id as u32);
        assert!(p.name_id > 0 && icon > 0 && icon <= i32::MAX as u32, "item {id}: missing name or icon");
        assert_ne!(icon, 189, "item {id}: undefined.dds is not a portrait");
        let [name, description] = config.bundle_labels.get(&row.item_id).copied()
            .unwrap_or([p.name_id as u32, description as u32]);
        assert_eq!((r.word(), r.word(), r.word()), (id, name, description), "item {id}: text");
        match id {
            10_383 => assert_eq!(icon, 6819, "Icy, not Wooden"),
            10_393 => assert_eq!((icon, description), (7016, 6448), "Fairweather, not Rock Crawler"),
            14_289 => assert_eq!(icon, 7650, "Wolf mount, not pet"),
            17_192 => assert_eq!((icon, description), (6870, 69989), "Bog Shore Lot"),
            _ => {}
        }
        r.word();
        assert_eq!(r.image_field(id), icon, "item {id}: icon");
        let image_tint = match id {
            10_383 => 0,   // The Wooden portrait's green tint obscures the ice texture.
            14_289 => 249, // PC Wolf ride bundle 4989, not the pet icon's tint.
            // Bundle swatches, not the static pet model's default color.
            17_846 | 17_866 => 243,
            17_847 => 234,
            17_865 => 231,
            55_323 => 95, // StoreBundles 2757: Ruby shard offer, not inventory tint 228.
            _ => p.icon_tint.max(0) as u32,
        };
        assert_eq!(r.image_field(id), image_tint, "item {id}: image tint");
        let picker = r.take(1)[0];
        let palette = r.text();
        assert_eq!(picker != 0, !palette.is_empty(), "incomplete color control {id}");
        if matches!(id, 15_512 | 15_513 | 69_120..=69_122) {
            assert_eq!(picker, 0, "maskless skin {id} must not inherit a previous item's mask");
        }
        if matches!(id, 76_716 | 76_766 | 76_772 | 76_773 | 9_041 | 13_659 | 13_660 | 13_663
            | 3_018 | 18_096 | 18_146 | 18_159 | 36_102) {
            assert_eq!((picker, palette), (1, b"2".as_slice()), "SC, not coin palette for {id}");
        }
        if matches!(id, 79439 | 76856) {
            assert_eq!((picker, palette), (1, b"2".as_slice()), "dyeable ride {id}");
        }
        assert_eq!(r.word(), config.currency_type, "item {id}: currency");
        assert!(price > 0 && r.word() == price, "item {id}: expected {price} SC");
        r.take(3 * 4 + 2 * 8 + 4 + 1 + 2 * 8); // remaining marketing fields
        let single = [(row.item_id, 1)];
        let grants = config.pack_contents.get(&row.item_id).map_or(&single[..], Vec::as_slice);
        assert_eq!(r.word() as usize, grants.len(), "item {id}: contents");
        pieces.clear();
        for &(piece, quantity) in grants {
            let (units, game, marketing) = (r.word(), r.word(), r.word());
            assert_eq!((units, game, marketing), (quantity, piece as u32, piece as u32), "item {id}: piece {piece}");
            pieces.push(marketing);
            r.text();
        }
        assert_eq!(r.word(), config.store_id, "item {id}: store");
        let group = r.word();
        let path = groups.get(&group).unwrap_or_else(|| panic!("item {id}: missing group {group}"));
        check_shelf(row, p.item_type, config, path);
        for category in path {
            tree.get_mut(category).unwrap().reachable += 1;
        }
        assert_eq!(r.take(1), [0], "item {id}: spurious sale");
        r.word(); // terms
        let limit = config.max_per_order.get(&row.item_id).copied().unwrap_or(1);
        assert_eq!(r.word(), limit, "item {id}: MaxPerOrder");
        r.take(6 * 4 + 1);
        assert_eq!(r.take(1), [u8::from(config.new_item_ids.contains(&row.item_id))], "item {id}: Hot New Items");
        r.take(1 + 4 + 4 + 1);
        assert_eq!(r.word(), 0, "item {id}: hidden");
        assert_eq!(r.word(), price, "item {id}: member price");
        r.take(4 + 1 + 1 + 4 + 4);
        let owned = listing.owned_by(shop.inventory().state());
        assert_eq!(flags.remove(&id), Some(u8::from(!owned)), "item {id}: owned flag");
        if all_open {
            check_content(shop, config.store_id, id, &mut pieces);
        }
    }
    assert!(r.0.is_empty(), "66/5 trailing bytes");
    assert!(flags.is_empty(), "owned flags without tiles: {:?}", flags.keys());
    for listing in shop.sc_catalogue().listings() {
        assert!(seen.contains(&listing.bundle_id), "catalogue item {} absent from 66/5", listing.item_id);
    }
    for (id, shelf) in tree {
        assert_eq!(shelf.advertised, shelf.reachable, "category {id}: descendant count");
        // ScriptsBase.lua SerializeTreeItem omits zero-count nodes, e.g. the seasonal turkey family.
        assert!(!all_open || shelf.reachable > 0, "empty or orphan category {id}");
    }
    let mut promoted = BTreeSet::new();
    for (group, name, members) in marketplace_groups::bundle_groups(packets::packet(&replies, 66, 9)) {
        assert!(promoted.insert(group) && name != 0 && !members.is_empty(), "invalid promotion {group}");
        for id in members {
            assert!(seen.contains(&id), "promotion {group}: unreachable item {id}");
        }
    }
    assert!(promoted.contains(&4) && promoted.contains(&6), "missing Featured or Popular Items");
    let missing: Vec<_> = expected.keys().filter(|id| !seen.contains(*id)).collect();
    assert!(missing.is_empty(), "missing SC items (all events open: {all_open}): {missing:?}");
}

// PC TintGroupMappings, independent of the server palette validator. A new palette in
// the shipped stock requires its own swatches here. Test every color from a fresh bag:
// ownership of the first ride must not prevent us from checking its other variants.
#[path = "common/style_card_fixture.rs"]
#[allow(dead_code)]
mod style_fixture;

fn check_orders(shop: &CoinShop) {
    use osfr_tools::station_cash::{self, Checkout, ORDER_SUCCESS, Wallet};
    let catalogue = shop.sc_catalogue();
    let buyer = Checkout { bag_capacity: 100, member: true, pet_room: 50 };
    let tables = style_fixture::tables();
    let mut styles = shop.clone();
    let mut model = 0;
    let mut orders = 0;
    let mut pickers = 0;
    for row in catalogue.listings() {
        // Properties must go through the housing service (tested in lot_deeds).
        if row.deed { continue; }
        // Run each restricted card on a character who can preview and wear it.
        let catalogue = if let Some(&[(id @ 68_991..=69_036, _)]) =
            catalogue.config().pack_contents.get(&row.item_id).map(Vec::as_slice)
        {
            let required = match id {
                68_997..=69_002 => 61, // pixie girl
                69_003..=69_008 => 2,  // pixie boy
                69_010..=69_015 | 69_031..=69_036 => 60,
                _ => 1,
            };
            if required != model {
                model = required;
                let look = osfr_tools::style_cards::Look { model, ..Default::default() };
                styles.set_pack_look(Some(&look), Some(&tables));
            }
            styles.sc_catalogue()
        } else {
            catalogue
        };
        let swatches: &[i32] = match row.tint_group_id {
            0 => &[0],
            1 => &[228, 232, 233, 234, 235, 236, 242, 247, 250, 253, 254, 261],
            2 => &[227, 231, 232, 233, 234, 235, 237, 243, 245, 249, 256, 258, 260, 262],
            3 => &[96, 230, 241, 238, 239, 240, 244, 248, 246, 257, 259, 255, 251, 252, 263, 264],
            24 => &[227, 228, 229, 248, 255, 256, 257, 258, 259, 254],
            group => panic!("missing PC swatches for group {group}"),
        };
        pickers += usize::from(row.tint_group_id != 0);
        for &color in swatches {
            let mut inventory = shop.inventory().clone();
            let mut wallet = Wallet { balance: row.price, ..Wallet::default() };
            let wire = gateway_packets::marketplace_order(1, row.bundle_id, 1, &color.to_string());
            let request = station_cash::decode_order(&wire, false).unwrap();
            let mut not_a_deed = |_, _| panic!("non-deed reached housing");
            let preview = station_cash::preview(catalogue, &wallet, &inventory, &request, buyer, &mut not_a_deed);
            assert_eq!(preview.result_code, ORDER_SUCCESS, "quote {} tint {color}", row.item_id);
            let result = station_cash::place_order(catalogue, &mut wallet, &mut inventory,
                &request, buyer, false, &mut not_a_deed);
            assert_eq!(result.result_code, ORDER_SUCCESS, "purchase {} tint {color}", row.item_id);
            assert_eq!(wallet.balance, 0);
            let config = catalogue.config();
            let single = [(row.item_id, 1)];
            let pieces = config.pack_contents.get(&row.item_id).map_or(&single[..], Vec::as_slice);
            for &(id, units) in pieces {
                let tint = config.pack_tints.get(&row.item_id)
                    .and_then(|tints| tints.get(&id)).copied().unwrap_or(color);
                let mut delivered = 0;
                for &(instance, count) in &result.granted {
                    let item = inventory.state().items.iter().find(|item| item.id == instance).unwrap();
                    if item.definition_id == id {
                        assert_eq!(item.tint, tint, "order {} item {id}", row.item_id);
                        delivered += count;
                    }
                }
                assert_eq!(delivered, units, "order {} item {id}", row.item_id);
            }
            orders += 1;
        }
    }
    eprintln!("{pickers} pickers; {orders} successful non-deed product/color checkouts");
}

#[test]
fn shipped_sc_stock_is_selectable_with_its_quoted_price_and_contents() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    let release = data.join("release");
    let content = data.join("content");
    let store: Store = serde_json::from_slice(&fs::read(content.join("stores.json")).unwrap()).unwrap();
    let inventory = Inventory::load(&release, None).unwrap();
    let mut shop = CoinShop::load(&release, &content, true, inventory, None, None).unwrap().unwrap();
    shop.set_buyer(7);
    shop.set_pack_gender(1);
    shop.sync_pet_room(50);
    check_view(&mut shop, &store, true);
    check_orders(&shop);
    check_view(&mut shop, &store, false);
}
