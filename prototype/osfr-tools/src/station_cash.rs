//! Station Cash wallet, Marketplace catalogue and ride orders (T230).
//!
//! Client evidence for every field this module writes (read from the 2014 client with IDA; all
//! addresses are in the shipped `FreeRealms.exe`):
//!
//! * Wallet request 66/10 is the bare header. Wallet response 66/11 is read by `00b3e120` through
//!   `00b3a6e0`/`00b2b450`: a u32 status, then a record of a bool, a u32 balance, a u32
//!   credit-card id, two length-prefixed strings and a bool. The balance (`00b3e120` at
//!   `00b3e1c3`-`00b3e1ca`) goes through `00d5c770` to wallet field +0x1f0 and is passed to the
//!   Lua `OnWalletInfo` event as its third argument, so it is the Station Cash shown to the
//!   player. The record's first u32 after the status is therefore the balance, not a credit-card
//!   id as the community reference names the fields; the client reader wins.
//! * Place-order 66/3 is an order object serialized by `00b3fc60`: two length-prefixed strings, a
//!   u32 order-tracking id, four more strings, a u32 detail count, then per detail a u32
//!   store-bundle id, a u32 store id, a u32 quantity, a tint string and a second string
//!   (`00b3af80`, shared with the preview request). Preview 66/1 is the same order followed by one
//!   extra string.
//! * Place-order response 66/4 is read by `00b3b6d0`/`00b2ded0` (T453): a u32 order-tracking id
//!   (obj+0x18), a u32 result (obj+0x1C, 1 is success), a length-prefixed order id string, then
//!   two u32s (discount and total). The order completes only when the tracking id equals the
//!   pending order's (`00b3b6d0`, manager+0x3E8E8 -> +0x44), so every reply echoes it.
//! * Preview response 66/2 is read by `00b3b450`/`00b2de20`: four u32s, the tracking id (obj+0x18,
//!   unused by the handler), the result (obj+0x1C, 1 is success), discount and total.
//! * The catalogue is the 66/5 full-store message: a u32 inner type 1, a u32 store id, then the
//!   store (three u32 ids, two image strings and a keyed bundle map). The bundle record is read by
//!   `00b48700` -> `00b2dfd0`/`00b45340`/`00b43170`/`00b41860`/`00b3da50`/`00b370d0`; the field
//!   order below follows that reader. `00b43170` reads one map key then `00b41860` per entry;
//!   `00b41860` calls `00b3fa00` and then reads ten more fields (u32, u32, u8, u32, u32, u32, u8,
//!   u8, u32, u32), which are written as zeros (R). An earlier T230 writer stopped after the
//!   `00b3fa00` tail and was 31 bytes short per bundle. The field *names* (price, currency type,
//!   limits) are reconstructed from the community packet catalogue and the client's data-source
//!   column table `00997840` and are labelled (R).
//! * Category tree 66/7 (`00b48040`/`00b43090`), category groups 66/6 (`00b44d70`/`00b3ad20`) and
//!   bundle groups 66/9 (`00b45560`/`00b3d770`/`00b36bb0`) make the store navigable; the store
//!   screen sends 66/12 (server status), so the catalogue is pushed after the 66/13 status reply
//!   instead of at login.
//! * T526: a 66/7 node's parent id is record dword 3, the first `00b3b080` field; `00b43090`
//!   re-keys every node by it, `009a67c0`/`009a5eb0` build the tree from it and `0099d7e0` walks
//!   it, so a selected category lists its own bundles and its descendants'. The four ride
//!   sub-categories therefore name the Rides category as their parent.
//! * T657: the store-bundle data source `009a56d0` names each tile field: case 4 is the description
//!   id (bundle +164, the third dword `00b3da50` reads), case 5 the price (+176), cases 6-7 the
//!   image set and tint (`00b2ea50` stores the two strings at the image object +0x18 and the
//!   getters `atoi` them), case 9 IsOnSale (`00997300`: +243 != 0 or +228 != 0), case 10 SalePrice
//!   (+272), case 14/15 terms (+208) and case 2 the category group (+204). +243 is not a
//!   visibility byte; `0099f150` reads +243 as the sale filter and +264 as the hidden flag. The
//!   old writer sent 1 at +243, so every tile was on sale with SalePrice 0, and sent 0 at +164,
//!   so every tile showed `<STRING 0 NOT FOUND>`.
//! * T657: the client recomputes a 66/7 node's count from the bundles and adds one to every parent
//!   (`00c37e70`); the server writes that same descendant total. `0099f150` filters a bundle by its
//!   +204 group's 66/6 category, and `0099d7e0` accepts the selected category or any descendant.
//! * T744: `009a56d0` case 32 reads the members-only price from bundle +268; the client's
//!   `getMOItemPrice` uses it for a member (`MarketplaceDataSource.as`), so 0 is a 100% discount,
//!   not "no discount". A row without a member price writes its regular price there. The tile also
//!   stays on its loading placeholder while the bundle's item definitions are missing: the client
//!   asks for them with 66/27 (serializer `00b41a30`/`00b3dd80`; `00b47b20`/`00b48120`), and the
//!   66/28 reply (`00b40050`, reader `00b2e2d0`) clears the pending bundle only after the item
//!   definitions (35/37) arrived, so the reply sends the 35/37 batch first.
//!
//! Reconstructed policy (R): Station Cash is a per-character balance (the original wallet was an
//! account wallet funded by real money; this revival has no payment path, so the save file is the
//! atomic unit). The balance is never negative, is capped by data, and only an order debits it.
//! An order is validated, priced and granted on clones and commits both the wallet and the
//! inventory together. Replays are keyed by the full order (tracking id, store, bundle, quantity,
//! tint) in a bounded persisted history, so a duplicated packet is paid at most once. The ceiling
//! is the data-configured `order_history`; a packet older than that window is outside this slice's
//! proof. Rides marked `earn_only` are never listed and can never be ordered here.
//!
//! L046 (R): a listed lot deed (item Type 16) is paid like a ride but delivers the lot itself
//! through the caller's [`LotGrant`]; the deed item is never granted.
//!
//! T486: a paid order reports the stacks it granted (`OrderOutcome::granted`); the gameplay layer
//! turns a bought pet bundle into a pet through the same settlement the coin store uses.
//!
//! Slice 2 adds the earned source: `sc_rewards.json` names one verified completion's payout (kart
//! race, derby match, soccer match, chess game, quest turn-in, dungeon clear and the first
//! completed activity of the UTC day). `EarnTable` only decides an amount; the completion hook
//! spends it through the single reward applier (`rewards::apply_grant`, Station Cash as a reward
//! kind). Nothing here creates coins and no client value reaches an amount.

use crate::content::SourceTag;
use crate::inventory::{Inventory, InventoryState};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};

/// `PacketBaseInGamePurchase` family.
const MARKETPLACE_FAMILY: u16 = 66;
const OP_PREVIEW: u16 = 1;
const OP_PREVIEW_RESPONSE: u16 = 2;
const OP_ORDER: u16 = 3;
const OP_ORDER_RESPONSE: u16 = 4;
const OP_STORE: u16 = 5;
const OP_CATEGORY_GROUPS: u16 = 6;
const OP_CATEGORIES: u16 = 7;
const OP_BUNDLE_GROUPS: u16 = 9;
const OP_ITEM_REQUIREMENTS: u16 = 39;
const OP_WALLET_RESPONSE: u16 = 11;
const OP_ENABLE_MARKETPLACE: u16 = 24;
const OP_CONTENT_REQUEST: u16 = 27;
const OP_CONTENT_RESPONSE: u16 = 28;
const OP_ENABLE_PAYMENT_SOURCES: u16 = 33;

/// Marketplace result 1 is success in the client reader `00b3b6d0`.
pub const ORDER_SUCCESS: u32 = 1;
/// `00cc5470` maps this to `marketplace_error_order_failure` (using it for every refusal is R).
pub const ORDER_FAILURE: u32 = 2;
/// `00cc5470` maps this to `marketplace_error_balance_not_enough`.
pub const ORDER_INSUFFICIENT_SC: u32 = 5;

/// A client order is tiny: six small strings, one detail and the preview's extra string.
pub const MAX_ORDER_PACKET: usize = 4096;
const MAX_ORDER_STRING: usize = 256;
const MAX_LOCALE_STRING: usize = 32;
const MAX_DETAIL_STRING: usize = 64;
const MAX_ORDER_DETAILS: usize = 16;
/// T744: the client streams two bundles per 66/27 request (`00b48120`); this bounds the entry
/// vector a hostile body can ask for.
const MAX_CONTENT_REQUESTS: usize = 8;
/// Sanity bounds for the data-configured values.
pub const MAX_PRICE_SC: u32 = 10_000_000;
const MAX_ORDER_QUANTITY: u32 = 99;
const MAX_WALLET_BALANCE: u32 = i32::MAX as u32;
const MAX_ORDER_HISTORY: usize = 4096;
/// (R) Bounds for the T657 category table; the values themselves are content.
const MAX_ITEM_SHELVES: usize = 64;
const MAX_ITEM_SHELF_KEYS: usize = 256;
/// (R) Bounds for the bundle groups and the new-item list; the ids themselves are content.
const MAX_BUNDLE_GROUPS: usize = 32;
const MAX_BUNDLE_GROUP_ITEMS: usize = 256;
/// (R) Bound for the B2 ride families; the families themselves are content.
const MAX_RIDE_FAMILIES: usize = 128;

/// (R) Sanity bounds for `sc_rewards.json`; every amount is content, these only bound it.
pub const MAX_EARN_SC: u32 = 10_000;
const MAX_EARN_OVERRIDES: usize = 512;
const MAX_EARN_RIDES: usize = 64;
/// (R) Sanity bound for `chess_min_plies` (not a game-length limit).
const MAX_CHESS_MIN_PLIES: u32 = 400;
const MAX_EARN_FILE_BYTES: u64 = 65_536;
/// (R) The Station Cash "day" is the UTC day, like the chess ledger.
const ACTIVITY_DAY_SECONDS: u64 = 86_400;

/// One Marketplace category: its 66/7 node, the 66/6 group that holds it and the group key a
/// bundle's record names (`0099f150` matches a bundle to a category through that group).
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shelf {
    pub category_id: u32,
    pub category_name_id: u32,
    pub category_group_id: u32,
}

/// The four standard ride branches plus the optional Balls shelf in the late PC client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RideCategory {
    Winged,
    NonWinged,
    Exotic,
    Mechanical,
    Balls,
}

/// T526: one ride sub-category tree node. `category_id` doubles as the 66/6 group key of the
/// bundles it holds, the way Legacy gives groups 266-269 the category's own id.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RideCategoryShelf {
    pub key: RideCategory,
    pub category_id: u32,
    pub category_name_id: u32,
    pub display_order: u32,
}

/// B2 (owner: "mounts grouped with their colours"): one ride family, a category under its ride
/// sub-category that lists the family's rides together (the stock client offers no choice
/// between item definitions inside one bundle: its colour picker is a dye tint of one item, see
/// `stores.json` notes). `category_id` doubles as the 66/6 group key, as the ride children's do.
/// A row joins the family its `family` key names; every family row must be a ride of `parent`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RideFamilyShelf {
    pub key: String,
    pub category_id: u32,
    pub category_name_id: u32,
    pub display_order: u32,
    pub parent: RideCategory,
}

/// An item category. A parent precedes its children in the table; zero means top level.
/// `category_id` doubles as the 66/6 group key of the bundles it holds (the convention T526 uses
/// for the ride children). A row lists here when its `stores.json` item category is in
/// `item_category_ids`, or else when its item definition type is in `item_types`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemShelf {
    pub category_id: u32,
    pub category_name_id: u32,
    pub display_order: u32,
    #[serde(default)]
    pub parent_id: u32,
    /// Specific marketing placements take precedence over inventory category and type.
    #[serde(default)]
    pub item_ids: Vec<i32>,
    #[serde(default)]
    pub item_category_ids: Vec<u32>,
    #[serde(default)]
    pub item_types: Vec<i32>,
}

/// P-shops-marketplace: one 66/9 bundle group (`00b45560`). The client selects a group by its id
/// (`InGamePurchaseStoreScreen.SelectStoreBundleGroup`, `StoreBundleGroupContents__Refresh`
/// `009a3a50` looks the id up in the store's group map and lists its bundles). The ids are the
/// client's own: `ScriptsBase.lua` `WelcomeHandler:Show` selects group 6 for the welcome splash's
/// Popular Items panel, the marketplace treats 1 (Miniclip), 2 (Bigpoint) and 3 (Members Only)
/// as affiliate groups, and Legacy `StoreBundleGroups.json` names 4 Featured Items (151325) and 6
/// Top Sellers (156763). `item_ids` are `stores.json` rows; an id with no listing is skipped.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BundleGroup {
    pub id: u32,
    pub name_id: u32,
    #[serde(default)]
    pub description_id: u32,
    pub item_ids: Vec<i32>,
}

/// `stores.json.station_cash`: the tunable Marketplace policy. A missing block keeps the feature
/// off, so older content sets and fixtures keep their payment-free behaviour.
#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    pub store_id: u32,
    pub store_name_id: u32,
    pub store_description_id: u32,
    pub category_id: u32,
    pub category_name_id: u32,
    pub category_group_id: u32,
    /// T495: the Boombox category beside Rides. Rows tagged `boombox` list there; none may be
    /// tagged while this is absent.
    pub boombox_shelf: Option<Shelf>,
    /// T526: the ride sub-categories under Rides. Empty keeps the pre-T526 single Rides category;
    /// non-empty must name all four, so every `ride_category` row has its child.
    pub ride_categories: Vec<RideCategoryShelf>,
    /// B2: the ride families under the ride sub-categories (see [`RideFamilyShelf`]). Empty lists
    /// every ride straight under its sub-category, as before.
    pub ride_families: Vec<RideFamilyShelf>,
    /// Categories for every other listing. A listed non-ride row that no shelf
    /// names is refused at load, so no non-ride row falls back to the Rides parent.
    pub item_shelves: Vec<ItemShelf>,
    /// PC ImageSet ids for the category tree, keyed by the selectable category.
    pub category_icons: BTreeMap<u32, u32>,
    pub category_icon_tints: BTreeMap<u32, u32>,
    /// Bundle labels differ from the underlying item for multi-unit offers.
    pub bundle_labels: BTreeMap<i32, [u32; 2]>,
    /// Marketing portraits can require a different tint from the inventory icon.
    pub bundle_image_tints: BTreeMap<i32, u32>,
    /// P-shops-marketplace: the 66/9 bundle groups (see [`BundleGroup`]). Empty keeps the older
    /// single all-listings group, so fixtures are unchanged.
    pub bundle_groups: Vec<BundleGroup>,
    /// P-shops-marketplace: rows whose bundle carries the client's IsNewItem flag (bundle +241,
    /// `009a56d0` case 26), the rows the Marketplace's own "Hot New Items!" category lists
    /// (`EnableNewStoreBundleFilter`). Which rows are "new" is content (R).
    pub new_item_ids: Vec<i32>,
    /// Marketing item -> (delivered item, quantity). An empty pack is held off sale.
    pub pack_contents: BTreeMap<i32, Vec<(i32, u32)>>,
    /// Opt-in number of packs, not pieces. Unspecified offers always sell one.
    pub max_per_order: BTreeMap<i32, u32>,
    /// Pack -> canonical piece -> fixed instance tint, shared by both outfit variants.
    pub pack_tints: BTreeMap<i32, BTreeMap<i32, i32>>,
    /// Pack -> boys' piece in `pack_contents` -> corresponding girls' piece.
    pub pack_female_items: BTreeMap<i32, BTreeMap<i32, i32>>,
    pub sc_price_scale: f64,
    pub min_price_sc: u32,
    pub max_price_sc: u32,
    pub max_balance: u32,
    pub order_history: usize,
    pub currency_type: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            store_id: 1,
            store_name_id: 0,
            store_description_id: 0,
            category_id: 1,
            category_name_id: 0,
            category_group_id: 1,
            boombox_shelf: None,
            ride_categories: Vec::new(),
            ride_families: Vec::new(),
            item_shelves: Vec::new(),
            category_icons: BTreeMap::new(),
            category_icon_tints: BTreeMap::new(),
            bundle_labels: BTreeMap::new(),
            bundle_image_tints: BTreeMap::new(),
            bundle_groups: Vec::new(),
            new_item_ids: Vec::new(),
            pack_contents: BTreeMap::new(),
            max_per_order: BTreeMap::new(),
            pack_tints: BTreeMap::new(),
            pack_female_items: BTreeMap::new(),
            sc_price_scale: 1.0,
            min_price_sc: 1,
            max_price_sc: 100_000,
            max_balance: 1_000_000,
            order_history: 256,
            currency_type: 0,
        }
    }
}

impl Config {
    pub fn validate(&self) -> io::Result<()> {
        if !self.enabled {
            return Ok(());
        }
        if self.store_id == 0
            || matches!(self.category_id, 0 | MERCHANT)
            || matches!(self.category_group_id, 0 | MERCHANT)
            || self.boombox_shelf.is_some_and(|shelf| {
                matches!(shelf.category_id, 0 | MERCHANT)
                    || matches!(shelf.category_group_id, 0 | MERCHANT)
                    || shelf.category_id == self.category_id
                    || shelf.category_group_id == self.category_group_id
            })
            || self.category_icons.values().any(|&image| image == 0 || image > i32::MAX as u32)
            || self.category_icon_tints.iter().any(|(id, &tint)| {
                !self.category_icons.contains_key(id) || tint == 0 || tint > i32::MAX as u32
            })
            || self.bundle_labels.iter().any(|(&id, pair)| id <= 0 || pair.contains(&0))
            || self.bundle_image_tints.iter().any(|(&id, &tint)| id <= 0 || tint > i32::MAX as u32)
            || !self.ride_categories_valid()
            || !self.ride_families_valid()
            || !self.item_shelves_valid()
            || !self.bundle_groups_valid()
            || self.pack_contents.iter().any(|(&pack, pieces)| {
                pack <= 0 || pieces.len() > MAX_ORDER_DETAILS || pieces.iter().enumerate().any(
                    |(i, &(id, count))| {
                        id <= 0 || count == 0 || count > i32::MAX as u32
                            // A single SKU can be sold by the stack. No nested bundles.
                            || (self.pack_contents.contains_key(&id)
                                && !(id == pack && pieces.len() == 1 && count > 1))
                            || pieces[..i].iter().any(|p| p.0 == id)
                    },
                )
            })
            || self.max_per_order.iter().any(|(&id, &limit)| {
                !(1..=MAX_ORDER_QUANTITY).contains(&limit)
                    || self.pack_contents.get(&id).is_none_or(|pieces| pieces.is_empty()
                        || pieces.iter().any(|&(_, count)| count > i32::MAX as u32 / limit))
            })
            || !self.pack_overrides_valid()
            || !self.sc_price_scale.is_finite()
            || self.sc_price_scale <= 0.0
            || self.sc_price_scale > 10.0
            || self.min_price_sc == 0
            || self.min_price_sc > self.max_price_sc
            || self.max_price_sc > MAX_PRICE_SC
            || self.max_balance == 0
            || self.max_balance > MAX_WALLET_BALANCE
            || self.order_history == 0
            || self.order_history > MAX_ORDER_HISTORY
        {
            return Err(invalid("invalid station_cash policy"));
        }
        Ok(())
    }

    fn pack_overrides_valid(&self) -> bool {
        let piece = |pack: &i32, id: i32| {
            self.pack_contents.get(pack).is_some_and(|rows| rows.iter().any(|row| row.0 == id))
        };
        self.pack_tints.iter().all(|(pack, tints)| {
            !tints.is_empty() && tints.iter().all(|(&id, &tint)| {
                // PC Resources/Tints.xml skips 411..422. Fixed skins need not be picker swatches.
                piece(pack, id) && matches!(tint, 1..=410 | 423..=558)
            })
        }) && self.pack_female_items.iter().all(|(pack, variants)| {
            !variants.is_empty() && variants.iter().all(|(&male, &female)| {
                piece(pack, male) && male != *pack && female > 0
                    && !piece(pack, female) && !self.pack_contents.contains_key(&female)
                    && !variants.range(..male).any(|(_, &other)| other == female)
            })
        })
    }

    /// A category id or group key owned by the Rides parent or the Boombox shelf. The ride
    /// children and the item shelves are checked against it and each other.
    fn base_reserved(&self, id: u32) -> bool {
        let boombox = self.boombox_shelf;
        id == MERCHANT
            || id == self.category_id
            || id == self.category_group_id
            || boombox.is_some_and(|shelf| id == shelf.category_id || id == shelf.category_group_id)
    }

    /// T526: no sub-categories (the pre-T526 single Rides category), or exactly the four, each
    /// with its own id, order and name. A child id is also its 66/6 group key, so it may not
    /// collide with another shelf's.
    fn ride_categories_valid(&self) -> bool {
        if self.ride_categories.is_empty() {
            return true;
        }
        let mut keys = BTreeSet::new();
        let mut ids = BTreeSet::new();
        let mut orders = BTreeSet::new();
        for shelf in &self.ride_categories {
            if !keys.insert(shelf.key)
                || !ids.insert(shelf.category_id)
                || !orders.insert(shelf.display_order)
                || shelf.category_id == 0
                || shelf.category_name_id == 0
                || shelf.display_order == 0
                || self.base_reserved(shelf.category_id)
                || self
                    .item_shelves
                    .iter()
                    .any(|item| item.category_id == shelf.category_id)
            {
                return false;
            }
        }
        [RideCategory::Winged, RideCategory::NonWinged, RideCategory::Exotic, RideCategory::Mechanical]
            .iter().all(|key| keys.contains(key))
    }

    /// B2: each family has a key (1-64 bytes), a name, its own id (also its group key, clear of
    /// every other shelf's) and an order unique under its parent, which must be configured.
    fn ride_families_valid(&self) -> bool {
        let mut keys = BTreeSet::new();
        let mut ids = BTreeSet::new();
        let mut orders = BTreeSet::new();
        self.ride_families.len() <= MAX_RIDE_FAMILIES
            && self.ride_families.iter().all(|family| {
                (1..=64).contains(&family.key.len())
                    && keys.insert(family.key.as_str())
                    && ids.insert(family.category_id)
                    && orders.insert((family.parent, family.display_order))
                    && family.category_id != 0
                    && family.category_name_id != 0
                    && family.display_order != 0
                    && !self.base_reserved(family.category_id)
                    && (self.ride_categories.iter()).any(|ride| ride.key == family.parent)
                    && !(self.ride_categories.iter())
                        .any(|ride| ride.category_id == family.category_id)
                    && !(self.item_shelves.iter())
                        .any(|shelf| shelf.category_id == family.category_id)
            })
    }

    /// B2: the index of the family `key` names, for a row's `family`.
    pub fn family_index(&self, key: &str) -> Option<u16> {
        let index = self
            .ride_families
            .iter()
            .position(|family| family.key == key)?;
        u16::try_from(index).ok()
    }

    /// T657: each item shelf needs its own id, order and name; every item category and item type
    /// names exactly one shelf, and no shelf reuses a ride/boombox/Rides id or group key.
    fn item_shelves_valid(&self) -> bool {
        if self.item_shelves.len() > MAX_ITEM_SHELVES {
            return false;
        }
        let mut ids = BTreeSet::from([self.category_id]);
        // The live Limited shelf and Rides reserve root orders 1 and 5.
        let mut orders = BTreeSet::from([(0, 1), (0, 5)]);
        orders.extend(self.ride_categories.iter().map(|s| (self.category_id, s.display_order)));
        let mut categories = BTreeSet::new();
        let mut types = BTreeSet::new();
        let mut items = BTreeSet::new();
        for shelf in &self.item_shelves {
            // Requiring an earlier parent also rules out cycles during count propagation.
            if (shelf.parent_id != 0 && !ids.contains(&shelf.parent_id))
                || !ids.insert(shelf.category_id)
                || !orders.insert((shelf.parent_id, shelf.display_order))
                || shelf.category_id == 0
                || shelf.category_name_id == 0
                || shelf.display_order == 0
                || (shelf.item_category_ids.is_empty() && shelf.item_types.is_empty()
                    && shelf.item_ids.is_empty()
                    && !self.item_shelves.iter().any(|child| child.parent_id == shelf.category_id))
                || shelf.item_category_ids.len() + shelf.item_types.len() + shelf.item_ids.len() > MAX_ITEM_SHELF_KEYS
                || shelf.item_ids.iter().any(|&id| id <= 0 || !items.insert(id))
                || self.base_reserved(shelf.category_id)
                || self
                    .ride_categories
                    .iter()
                    .any(|ride| ride.category_id == shelf.category_id)
            {
                return false;
            }
            for category in &shelf.item_category_ids {
                if *category == 0 || !categories.insert(*category) {
                    return false;
                }
            }
            for item_type in &shelf.item_types {
                if *item_type <= 0 || !types.insert(*item_type) {
                    return false;
                }
            }
        }
        true
    }

    /// P-shops-marketplace: each bundle group needs its own non-zero id and a name; its rows and
    /// the new-item rows are positive ids within a sanity bound.
    fn bundle_groups_valid(&self) -> bool {
        let mut ids = BTreeSet::new();
        self.bundle_groups.len() <= MAX_BUNDLE_GROUPS
            && self.new_item_ids.len() <= MAX_BUNDLE_GROUP_ITEMS
            && self.new_item_ids.iter().all(|id| *id > 0)
            && self.bundle_groups.iter().all(|group| {
                group.id != 0
                    && group.name_id != 0
                    && ids.insert(group.id)
                    && !group.item_ids.is_empty()
                    && group.item_ids.len() <= MAX_BUNDLE_GROUP_ITEMS
                    && group.item_ids.iter().all(|id| *id > 0)
            })
    }

    /// T526: the 66/6 group a ride row lists under: its sub-category, or the Rides parent.
    fn ride_group(&self, category: Option<RideCategory>) -> io::Result<u32> {
        let Some(category) = category else {
            return Ok(self.category_group_id);
        };
        self.ride_categories
            .iter()
            .find(|shelf| shelf.key == category)
            .map(|shelf| shelf.category_id)
            .ok_or_else(|| invalid("ride category is not configured"))
    }

    /// T657: the 66/6 group one row lists under. Boomboxes and tagged rides keep their T495/T526
    /// shelves; an untagged ride keeps the Rides parent so older content still lists it (checked
    /// before the item shelves, so a ride's own item category cannot move it); every other row
    /// takes the item shelf its category (then its item type) names, and one without a shelf is a
    /// content error, never a Rides fallback (the T657 bug).
    fn listing_group(&self, row: StoreRow, item_type: i32, ride: bool) -> io::Result<u32> {
        let StoreRow { kind, ride_category, family, category_id, .. } = row;
        // A missing/off block promises a payment-free older content set; no catalogue is sent, so
        // the category table is not required there. Enabling Station Cash requires it again.
        if !self.enabled {
            return Ok(self.category_group_id);
        }
        match kind {
            // Never sent; only its price is read.
            RowKind::EarnOnly => Ok(self.category_group_id),
            RowKind::Boombox => self
                .boombox_shelf
                .map(|shelf| shelf.category_group_id)
                .ok_or_else(|| invalid("boombox row without a shelf")),
            RowKind::Ride => {
                // B2: a family row of the family's own ride type lists in the family; one tagged
                // with another type keeps its type, so a stray tag never hides a ride.
                let family = family.and_then(|index| self.ride_families.get(usize::from(index)));
                if let Some(family) = family.filter(|family| ride_category == Some(family.parent)) {
                    return Ok(family.category_id);
                }
                if ride_category.is_some() {
                    return self.ride_group(ride_category);
                }
                // A ride keeps the Rides parent even when its row carries a shelved item category.
                if ride || item_type == RIDE_ITEM_TYPE {
                    return Ok(self.category_group_id);
                }
                if let Some(shelf) = self.item_shelves.iter().find(|s| s.item_ids.contains(&row.item_id))
                    .or_else(|| self.item_shelf(category_id, item_type))
                {
                    return Ok(shelf.category_id);
                }
                Err(invalid("station cash row has no Marketplace category"))
            }
        }
    }

    /// The first item shelf naming this item category, or else this item definition type.
    fn item_shelf(&self, category_id: Option<u32>, item_type: i32) -> Option<&ItemShelf> {
        let by_category = category_id.filter(|id| *id > 0).and_then(|id| {
            self.item_shelves
                .iter()
                .find(|shelf| shelf.item_category_ids.contains(&id))
        });
        by_category.or_else(|| {
            self.item_shelves
                .iter()
                .find(|shelf| shelf.item_types.contains(&item_type))
        })
    }

    /// `round(sc_price * sc_price_scale)`, refused outside the data bounds.
    fn scaled_price(&self, sc_price: u32) -> io::Result<u32> {
        let raw = f64::from(sc_price) * self.sc_price_scale;
        if !raw.is_finite() || raw < 0.0 || raw > f64::from(u32::MAX) {
            return Err(invalid("station cash price overflow"));
        }
        let rounded = raw.round() as u32;
        if rounded < self.min_price_sc || rounded > self.max_price_sc {
            return Err(invalid("station cash price outside bounds"));
        }
        Ok(rounded)
    }
}

/// One server-verified completion that can pay Station Cash (R). The completion itself is never
/// decoded from a client message: each variant is raised by the owning activity's own accepted
/// completion record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EarnSource {
    KartRace,
    DerbyMatch,
    SoccerMatch,
    /// A settled chess game. It pays only if it reached a result through play (R): a win or a
    /// draw, or a loss after `EarnTable::chess_min_plies` plies, so an instant resign pays nothing.
    ChessGame {
        won_or_drew: bool,
        plies: u32,
    },
    Quest {
        id: u32,
    },
    DungeonClear {
        id: u32,
    },
}

/// A first-clear ride resolved against the live inventory and the Marketplace price.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RideOffer {
    pub item_id: i32,
    /// The Marketplace Station Cash value paid when the ride is already owned.
    pub sc_equivalent: u32,
    pub owned: bool,
    pub room: bool,
}

/// What one completion earns after the daily bonus and the first-clear ride decision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Earned {
    pub sc: u32,
    /// The first-clear ride item to grant, when this completion wins it.
    pub ride: Option<i32>,
    /// The first-clear ride is still unearned but the bag has no room; the caller tells the
    /// player to make room, and a later clear grants it.
    pub bag_full: bool,
}

impl Earned {
    /// The one atomic reward for this completion: the Station Cash kind plus the first-clear ride
    /// item, for the single reward applier (`rewards::apply_grant`). The display stays empty; the
    /// applier sends no reward bundle for it (client reader `008e7930` has no SC field).
    pub fn grant(self) -> crate::rewards::RewardGrant {
        crate::rewards::RewardGrant {
            coins: 0,
            items: self
                .ride
                .map(|definition_id| {
                    vec![crate::rewards::ItemGrant {
                        definition_id,
                        count: 1,
                    }]
                })
                .unwrap_or_default(),
            job_xp: Default::default(),
            sc: self.sc,
            display: crate::rewards::RewardDisplay {
                source_guid: 0,
                player_guid: 0,
                reward_kind: 0,
                icon_id: 0,
                name_id: 0,
                rows: Vec::new(),
            },
        }
    }
}

/// The first clear of one dungeon grants one earn-only ride (R). It is granted once per character
/// save; an owned ride pays its Marketplace value instead, and a full bag defers it to a later
/// clear.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FirstClearRide {
    pub dungeon_id: u32,
    pub item_id: i32,
}

/// Historical event reservations only. No blanket seasonal Station Cash payout:
/// Trina's earned ride is a separate character quest receipt, not a Marketplace offer.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeasonalRide {
    pub item_id: i32,
    pub event: String,
    #[serde(default)]
    pub enabled: bool,
}

/// `data/content/sc_rewards.json`: the earn table. Missing keeps earning off, so a content set
/// without the file pays nothing (like the Marketplace policy). Every amount is (R) and tunable
/// without a rebuild; `MAX_EARN_SC` bounds a malicious or mistaken edit.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EarnTable {
    pub schema_version: u32,
    /// The whole table is off when false; a stored wallet is kept.
    pub enabled: bool,
    /// One completed race, match or game (the server-observed finish, win or loss).
    pub kart_race: u32,
    pub derby_match: u32,
    pub soccer_match: u32,
    pub chess_game: u32,
    /// (R) A lost chess game pays only after this many plies (half-moves); wins and draws always
    /// pay. Live-tunable; 0 pays every settled game. Sane bound 0..=400.
    #[serde(default = "default_chess_min_plies")]
    pub chess_min_plies: u32,
    /// One won combat run (the opening cave or any field battle), paid at the win transition;
    /// `hardest_dungeon_clear` replaces it for `hardest_dungeons`.
    pub dungeon_clear: u32,
    pub hardest_dungeon_clear: u32,
    /// Dungeon ids that pay `hardest_dungeon_clear` unless `dungeon_overrides` names them.
    pub hardest_dungeons: Vec<u32>,
    /// Per-dungeon amounts; a key here outranks the hardest/default tier.
    pub dungeon_overrides: BTreeMap<u32, u32>,
    /// One accepted NPC quest turn-in; `quest_overrides` replaces it per quest.
    pub quest_complete: u32,
    /// Per-quest amounts keyed by the quest's numeric id.
    pub quest_overrides: BTreeMap<u32, u32>,
    /// Added once per character per UTC day on the first qualifying completion.
    pub daily_first_activity: u32,
    /// F3 (R): paid once per character the first time the wallet is read (66/10), so a new
    /// player can buy a booster before earning any. 0 is off.
    #[serde(default)]
    pub welcome_grant: u32,
    pub first_clear_ride: Option<FirstClearRide>,
    /// Dormant event rides; every row must be disabled until a seasonal event trigger exists.
    pub seasonal_rides: Vec<SeasonalRide>,
    pub source: Vec<SourceTag>,
}

fn default_chess_min_plies() -> u32 {
    20
}

impl EarnTable {
    pub fn load(path: &Path) -> io::Result<Option<Self>> {
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if !metadata.is_file() || metadata.len() > MAX_EARN_FILE_BYTES {
            return Err(invalid("invalid Station Cash reward content"));
        }
        let bytes = fs::read(path)?;
        if bytes.len() as u64 > MAX_EARN_FILE_BYTES {
            return Err(invalid("invalid Station Cash reward content"));
        }
        let table: Self = serde_json::from_slice(&bytes)
            .map_err(|_| invalid("invalid Station Cash reward content"))?;
        table.validate()?;
        Ok(Some(table))
    }

    fn validate(&self) -> io::Result<()> {
        if self.schema_version != 1 {
            return Err(invalid("unsupported Station Cash reward schema"));
        }
        let amounts = [
            self.kart_race,
            self.derby_match,
            self.soccer_match,
            self.chess_game,
            self.dungeon_clear,
            self.hardest_dungeon_clear,
            self.quest_complete,
            self.daily_first_activity,
            self.welcome_grant,
        ];
        if amounts.iter().any(|amount| *amount > MAX_EARN_SC)
            || self.hardest_dungeons.len() > MAX_EARN_OVERRIDES
            || self.dungeon_overrides.len() > MAX_EARN_OVERRIDES
            || self.quest_overrides.len() > MAX_EARN_OVERRIDES
            || self.seasonal_rides.len() > MAX_EARN_RIDES
            || self.chess_min_plies > MAX_CHESS_MIN_PLIES
        {
            return Err(invalid("Station Cash reward value outside bounds"));
        }
        let dungeons: std::collections::BTreeSet<u32> =
            self.hardest_dungeons.iter().copied().collect();
        if dungeons.len() != self.hardest_dungeons.len()
            || dungeons.contains(&0)
            || self
                .dungeon_overrides
                .iter()
                .any(|(id, sc)| *id == 0 || *sc > MAX_EARN_SC)
            || self
                .quest_overrides
                .iter()
                .any(|(id, sc)| *id == 0 || *sc > MAX_EARN_SC)
        {
            return Err(invalid("Station Cash reward key outside bounds"));
        }
        if let Some(ride) = self.first_clear_ride {
            if ride.item_id <= 0 || ride.dungeon_id == 0 || !dungeons.contains(&ride.dungeon_id) {
                return Err(invalid("invalid Station Cash first-clear ride"));
            }
        }
        let mut rides = std::collections::BTreeSet::new();
        for ride in &self.seasonal_rides {
            if ride.item_id <= 0
                || ride.event.trim().is_empty()
                || ride.event.len() > 64
                || ride.enabled
                || !rides.insert(ride.item_id)
            {
                return Err(invalid("invalid or active Station Cash seasonal ride"));
            }
        }
        if self.source.is_empty() {
            return Err(invalid("Station Cash reward content has no provenance"));
        }
        for tag in &self.source {
            let evidence = tag.evidence().trim();
            if evidence.is_empty() || (tag.is_reconstructed() && !evidence.starts_with("(R)")) {
                return Err(invalid("invalid Station Cash reward provenance"));
            }
        }
        Ok(())
    }

    /// The Station Cash one completion pays before the daily bonus.
    pub fn amount(&self, source: EarnSource) -> u32 {
        match source {
            EarnSource::KartRace => self.kart_race,
            EarnSource::DerbyMatch => self.derby_match,
            EarnSource::SoccerMatch => self.soccer_match,
            EarnSource::ChessGame { .. } => self.chess_game,
            EarnSource::Quest { id } => self
                .quest_overrides
                .get(&id)
                .copied()
                .unwrap_or(self.quest_complete),
            EarnSource::DungeonClear { id } => {
                self.dungeon_overrides.get(&id).copied().unwrap_or_else(|| {
                    if self.hardest_dungeons.contains(&id) {
                        self.hardest_dungeon_clear
                    } else {
                        self.dungeon_clear
                    }
                })
            }
        }
    }

    /// Whether the completion counts at all (R): only a chess game that reached a result through
    /// play does. A refused completion pays nothing, not even the daily bonus.
    fn counts(&self, source: EarnSource) -> bool {
        match source {
            EarnSource::ChessGame { won_or_drew, plies } => {
                won_or_drew || plies >= self.chess_min_plies
            }
            _ => true,
        }
    }

    /// Decide one completion against the staged wallet. `day` is the character's server day; the
    /// first completion of a day adds the bonus once. The first-clear ride is recorded in the
    /// wallet in the same staged transaction, so a failed grant records nothing. The once-only
    /// proof is `earned_rides`, never current ownership: rides trade (T429), and trading the ride
    /// away must not re-arm the award. A ride the bag cannot hold is not recorded, so a later
    /// clear with room still grants it.
    pub fn earned(
        &self,
        wallet: &mut Wallet,
        source: EarnSource,
        day: u64,
        ride: Option<RideOffer>,
    ) -> Earned {
        if !self.counts(source) {
            return Earned::default();
        }
        let mut sc = self.amount(source);
        if wallet.last_activity_day != Some(day) {
            wallet.last_activity_day = Some(day);
            sc = sc.saturating_add(self.daily_first_activity);
        }
        let mut earned = Earned {
            sc,
            ..Earned::default()
        };
        let ride = ride.filter(|offer| {
            self.first_clear_ride.is_some_and(|first| {
                offer.item_id == first.item_id
                    && matches!(source, EarnSource::DungeonClear { id } if id == first.dungeon_id)
            })
        });
        if let Some(offer) = ride {
            let item = u32::try_from(offer.item_id).unwrap_or(0);
            if item != 0 && !wallet.earned_rides.contains(&item) {
                if !offer.owned && !offer.room {
                    earned.bag_full = true;
                } else {
                    wallet.record_earned_ride(item);
                    if offer.owned {
                        earned.sc = earned.sc.saturating_add(offer.sc_equivalent);
                    } else {
                        earned.ride = Some(offer.item_id);
                    }
                }
            }
        }
        earned
    }
}

/// (R) The wall-clock UTC day index used by the first-activity bonus; the gateway never reads a
/// client clock.
pub fn activity_day(now_seconds: u64) -> u64 {
    now_seconds / ACTIVITY_DAY_SECONDS
}

/// A saved wallet must have a Marketplace to spend it in; otherwise the next save would silently
/// drop it. Called while the character loads.
pub fn require_wallet_owner(wallet: &Option<Wallet>, shop_present: bool) -> io::Result<()> {
    if shop_present || wallet.as_ref().is_none_or(Wallet::is_empty) {
        Ok(())
    } else {
        Err(invalid(
            "saved Station Cash wallet requires Marketplace content",
        ))
    }
}

/// L046 (R): `ClientItemDefinition.Type` of a property deed. Every lot deed recorded in
/// `houses.json` has Type 16 in the item catalogue (the word `Inventory::presentation` reads after
/// the two strings); the client has no deed handling of its own (no `deed` string, none in
/// ScriptsBase.lua).
pub const DEED_ITEM_TYPE: i32 = 16;

/// T657 (R): `ClientItemDefinition.Type` of a ride, the client's ride-record action switch
/// (`00a1ec00` case 19, see `notes/Autopilot/T452.md`). An untagged ride row with this type still
/// lists under the Rides parent, so content without `mounts.json` keeps its rides.
pub const RIDE_ITEM_TYPE: i32 = 19;

/// Merchant bundle IDs are independent of inventory definitions.
/// Both prices are final SC amounts, not Marketplace scale inputs.
#[derive(Clone, Copy, Debug, Deserialize)]
pub(crate) struct VisitOffer {
    /// Bound by the enclosing seller, never by an order or individual product.
    #[serde(skip)]
    pub seller: Option<u64>,
    pub bundle_id: u32,
    pub item_id: i32,
    /// A preview override is not an item dye.
    pub icon_tint: Option<u32>,
    /// Set by the merchant bundle, not the regular listing for this item.
    #[serde(default)]
    pub tint_group_id: u32,
    pub price_sc: u32,
    pub member_sc: u32,
    #[serde(default)]
    pub available: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct VisitRow {
    pub seller: Option<u64>,
    pub listing: Listing,
    pub member_sc: u32,
    pub available: u32,
}

impl VisitOffer {
    pub(crate) fn resolve(self, inventory: &Inventory, known_pet: bool) -> Option<VisitRow> {
        let p = inventory.presentation(self.item_id).ok()?;
        // These cards each deliver one item or a recognized pet, never a pack, ride or lot.
        if !(p.item_type == 1 || (p.item_type == 2 && known_pet))
            || (self.tint_group_id != 0 && !(p.item_type == 1 && (p.is_tintable || p.has_dye_alias)))
            || !inventory.accepts_reward(self.item_id, 1)
            || crate::coin_shop::private_party_ticket(self.item_id)
            || self.bundle_id > i32::MAX as u32
            || self.icon_tint.is_some_and(|tint| tint > i32::MAX as u32)
        {
            return None;
        }
        let name_id = p.name_id.try_into().ok()?;
        let listing = Listing {
            bundle_id: self.bundle_id,
            item_id: self.item_id,
            name_id,
            description_id: if p.description_id > 0 { p.description_id as u32 } else { name_id },
            icon_id: p.icon_id.try_into().ok()?,
            icon_tint: self.icon_tint.unwrap_or_else(|| p.icon_tint.max(0) as u32),
            tint_group_id: self.tint_group_id,
            price: self.price_sc,
            group: MERCHANT,
            seasonal: false,
            limited: false,
            deed: false,
            ride: false,
            vehicle: None,
            new_item: false,
        };
        Some(VisitRow { seller: self.seller, listing, member_sc: self.member_sc, available: self.available })
    }
}

/// The tile and price belong to the listing, even when an order grants several items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listing {
    pub bundle_id: u32,
    pub item_id: i32,
    pub name_id: u32,
    /// T657: the item definition's description locale id, or its name id when it has none (R).
    /// The client's `Description` column is bundle +164 (`009a56d0` case 4); a 0 here is the
    /// `<STRING 0 NOT FOUND>` the native run showed.
    pub description_id: u32,
    /// T657: the Marketplace image set (by default the item's) and the item's tint, written as
    /// two strings. `00b2ea50` stores them and the client `atoi`s them for `ImageSetId` /
    /// `ImageTintValue` (`009a56d0` cases 6-7). 0 writes an empty string (no icon).
    pub icon_id: u32,
    pub icon_tint: u32,
    /// AvailableTintGroupId (009a56d0 case 29). Zero keeps the preset and hides the picker.
    pub tint_group_id: u32,
    /// Regular SC price (+176); only travelling cards have a separate member price (+268).
    pub price: u32,
    /// The category group the bundle belongs to: a ride child, Rides, Boombox, or the T657 item
    /// shelf whose id is also its group key.
    pub group: u32,
    /// The Holiday & Events portal also lists this bundle while its event is open.
    pub seasonal: bool,
    pub limited: bool,
    /// L046: the item is a lot deed. An order for it grants the lot through the caller's
    /// [`LotGrant`] and never puts the deed in the inventory.
    pub deed: bool,
    /// The item is a ride (`MountCatalog::mount_for_item` knows it, the rule the Rides roster
    /// uses).
    pub ride: bool,
    /// A single-copy garage unlock is owned by vehicle item, not its SC shell.
    pub(crate) vehicle: Option<i32>,
    /// P-shops-marketplace: the bundle carries the client's IsNewItem flag (+241), so the
    /// "Hot New Items!" category lists it and its tile wears the New! banner.
    pub new_item: bool,
}

/// T657: one `stores.json` row as the catalogue sees it. `category_id` is the row's item category
/// (the item definition's `CategoryId`), which the Marketplace category table maps to a shelf.
#[derive(Clone, Copy, Debug)]
pub struct StoreRow {
    pub item_id: i32,
    pub sc_price: u32,
    pub icon_id: Option<u32>,
    pub tint_group_id: u32,
    pub sc_picker: bool,
    pub seasonal: bool,
    pub limited: bool,
    pub kind: RowKind,
    pub ride_category: Option<RideCategory>,
    /// B2: the row's ride family (`Config::family_index`), or none.
    pub family: Option<u16>,
    pub category_id: Option<u32>,
}

// Portal shortcut 24 opens category 115. A second group per seasonal leaf lets
// that shortcut find the same bundle without duplicating the SKU or its price.
const HOLIDAY: u32 = 115;
const MERCHANT: u32 = 10_001;
const EVENT_GROUP: u32 = 1 << 30;
const LIMITED: u32 = 263;
const LIMITED_GROUP: u32 = 1 << 29;
const SUPPLIES: u32 = 41;

// z6seY4ZWU18 02:06–02:12. The two Toy Soldiers have the same name but different clothing.
pub(crate) const WINTER_DISPLAYS: [(u64, i32); 6] = [
    (100_000_033_791, 76542), (100_000_033_792, 76545), (100_000_033_793, 76546),
    (100_000_033_797, 76548), (100_000_033_798, 76607), (100_000_033_799, 76552),
];

impl Listing {
    // 009a56d0 case 30 returns the image tint for a picker, even when it is not
    // a swatch. The expanded pane replaces it with the selected TintGroups ID.
    fn accepts_tint(&self, tint: i32) -> bool {
        tint == 0
            || (self.tint_group_id != 0
                && (tint == self.icon_tint as i32
                    || crate::coin_shop::tint_palette(self.tint_group_id).contains(&tint)))
    }

    fn wire_group(&self) -> u32 {
        self.group | (u32::from(self.seasonal) * EVENT_GROUP) | (u32::from(self.limited) * LIMITED_GROUP)
    }

    /// The player already holds this ride, so a second order is refused and 66/39 marks it
    /// view-only. A deed is not a ride (it never enters the bag; its owner check is the lot
    /// grant), and a stackable listing such as a bag or a flair shard is never "owned".
    pub fn owned_by(&self, inventory: &InventoryState) -> bool {
        (self.ride && owns_item(inventory, self.item_id))
            || self.vehicle.is_some_and(|id| owns_item(inventory, id))
    }
}

/// L046: the caller's lot grant for a paid deed. It receives the deed's item id (always from the
/// server-side listing, never from the client) and `commit`. It returns the lot's replies, or
/// `None` with nothing changed (no lot for the deed, the owner already has it, or no housing).
/// With `commit` false it only answers whether the grant would succeed and changes nothing.
pub type LotGrant<'a> = &'a mut dyn FnMut(i32, bool) -> Option<Vec<Vec<u8>>>;

/// How a `stores.json` row with an `sc_price` is sold (T495).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// Listed under the Rides category (every priced row that is not one of the others).
    Ride,
    /// Listed under the Boombox category.
    Boombox,
    /// Slice 2 reward row: never listed, never ordered.
    EarnOnly,
}

/// The validated Station Cash catalogue built from `stores.json` rows and the live item catalogue.
#[derive(Clone, Debug)]
pub struct Catalogue {
    config: Config,
    listings: Vec<Listing>,
    /// The per-character view selects the same outfit for 66/5, 66/27, displays and grants.
    pub(crate) pack_gender: i32,
    pack_requirements: BTreeMap<i32, PackRequirements>,
    /// Party windows quote a member price; only winter outfits also sell in the Marketplace.
    party_offers: Vec<VisitRow>,
    /// Ride rows that must never be listed (slice 2 rewards).
    earn_only: Vec<Listing>,
}

/// Live facts supplied by the shop, never by the order packet.
#[derive(Clone, Copy)]
pub struct Checkout {
    pub bag_capacity: usize,
    pub pet_room: usize,
    pub member: bool,
}

#[derive(Clone, Debug, Default)]
struct PackRequirements {
    style: Option<crate::style_cards::StyleCard>,
    style_fits: bool,
    vehicle: Option<i32>,
    count: usize,
    members_only: bool,
}

impl Config {
    fn order_limit(&self, id: i32) -> u32 {
        if !self.enabled { return 1; }
        self.max_per_order.get(&id).copied().unwrap_or(1)
    }

    /// A reduced content set must never sell a partial pack. Check both variants even if
    /// only one is visible; adoption consumes the exact item ID, not just a species match.
    fn check_pack(
        &self,
        pack: i32,
        inventory: &Inventory,
        pets: &crate::pets::PetContent,
        is_ride: &impl Fn(i32) -> bool,
    ) -> Option<PackRequirements> {
        let mut required = PackRequirements::default();
        let variants = self.pack_female_items.get(&pack);
        let tints = self.pack_tints.get(&pack);
        // Luau display packs are gendered outfit sets sold as one bundle, not a
        // single piece with a female variant row.
        let luau_display = crate::world_events::luau::display_sku(pack);
        for &(id, count) in &self.pack_contents[&pack] {
            let piece = inventory.presentation(id).ok()?;
            let valid = |item: i32, p: &crate::inventory::ItemPresentation| {
                inventory.accepts_reward(item, count)
                    && !is_ride(item)
                    && !crate::coin_shop::private_party_ticket(item)
                    && tints.and_then(|rows| rows.get(&id)).is_none_or(|&tint| {
                        p.is_tintable || p.has_dye_alias || p.icon_tint == tint
                    })
            };
            if !valid(id, &piece) {
                return None;
            }
            match (piece.item_type, pets.definition_for_item(id)) {
                // A card is the whole offer, not a bonus piece of some other pack.
                // Its existing type-12 definition is the preview and the delivered item.
                (12, None) if self.pack_contents[&pack].len() == 1 && tints.is_none()
                    && variants.is_none() && self.order_limit(pack) == 1 => {
                    required.style = Some(crate::style_cards::StyleCard::from_row(
                        inventory.definition_record(id)?,
                    ).ok()?);
                    continue;
                }
                // Standalone racing or derby part (9/10), or a garage vehicle (11).
                // A chassis in a pack of other goods would bypass the kit reservation.
                (9..=11, None) if count == 1 && self.pack_contents[&pack].len() == 1
                    && tints.is_none() && variants.is_none() && self.order_limit(pack) == 1 => {
                    if piece.item_type == 11 {
                        required.vehicle = Some(id);
                    }
                }
                (1 | 29, None) => {}
                (2, Some(pet)) if pet.adoption_item_definition_id == Some(id) => {
                    required.count = required.count.checked_add(count as usize)?;
                    required.members_only |= pets.item(id).is_some_and(|item| item.requires_membership())
                        || inventory.bundle_members_only(id);
                }
                _ => return None,
            }
            if let Some(&female) = variants.and_then(|rows| rows.get(&id)) {
                let other = inventory.presentation(female).ok()?;
                if piece.item_type != 1 || other.item_type != 1 || !valid(female, &other)
                    || pets.definition_for_item(female).is_some()
                    || piece.name_id <= 0 || piece.name_id != other.name_id
                    || inventory.definition_gender(id)? != 1 || inventory.definition_gender(female)? != 2
                    || inventory.definition_slot(id)? <= 0
                    || inventory.definition_slot(id)? != inventory.definition_slot(female)?
                {
                    return None;
                }
            } else if !luau_display && inventory.definition_gender(id)? != 0 {
                return None;
            }
        }
        Some(required)
    }
}

/// One 66/7 category node: its 66/6 group, its parent category (0 at the top level) and its
/// display order (T526).
#[derive(Clone, Copy)]
struct TreeNode {
    shelf: Shelf,
    parent_id: u32,
    display_order: u32,
}

impl Catalogue {
    pub fn build(
        config: Config,
        inventory: &Inventory,
        pets: &crate::pets::PetContent,
        is_ride: impl Fn(i32) -> bool,
        rows: impl IntoIterator<Item = StoreRow>,
    ) -> io::Result<Self> {
        config.validate()?;
        let mut party_offers = Vec::new();
        let mut listings = Vec::new();
        let mut earn_only = Vec::new();
        let mut pack_requirements = BTreeMap::new();
        for row in rows {
            let StoreRow {
                item_id,
                sc_price,
                icon_id,
                tint_group_id,
                kind,
                seasonal,
                limited,
                ..
            } = row;
            if item_id <= 0 || sc_price == 0 || sc_price > MAX_PRICE_SC {
                return Err(invalid("invalid station cash row"));
            }
            // A reduced test inventory may not define every shipped ride. Such a row cannot be
            // granted, so it is not listed; the content gate (`tests/ride_sources.rs`) proves the
            // shipped catalogue's definitions instead of making every small fixture load every
            // ride.
            let Ok(presentation) = inventory.presentation(item_id) else {
                continue;
            };
            let ride = is_ride(item_id);
            let pack = config.pack_contents.get(&item_id);
            let mut pack_picker = false;
            let mut vehicle = None;
            if let Some(pieces) = pack {
                let stack = matches!(pieces.as_slice(), [(id, count)] if *id == item_id && *count > 1);
                // PC housing blocks can be Type 29 in the login capture even
                // when the same definition is Type 1 in the fallback table.
                let valid_type = if stack { matches!(presentation.item_type, 1 | 29) }
                    else { presentation.item_type == 6 };
                if ride || !valid_type || pieces.is_empty() {
                    continue;
                }
                let Some(required) = config.check_pack(item_id, inventory, pets, &is_ride) else {
                    continue;
                };
                let limit = config.order_limit(item_id);
                if limit > 1 && (limited || required.count != 0
                    || config.pack_female_items.contains_key(&item_id)
                    || pieces.iter().any(|&(id, count)| !inventory.accepts_reward(id, count * limit)))
                {
                    return Err(invalid("invalid Station Cash pack quantity limit"));
                }
                vehicle = required.vehicle;
                if required.count != 0 || required.style.is_some() {
                    pack_requirements.insert(item_id, required);
                }
                // The shell may be Type 6 even though the single item it
                // delivers has a dye material (e.g. Fall-away Block x3).
                if row.sc_picker {
                    pack_picker = matches!(pieces.as_slice(), [(piece, _)]
                        if !config.pack_tints.contains_key(&item_id)
                            && !config.pack_female_items.contains_key(&item_id)
                            && inventory.presentation(*piece).is_ok_and(|p|
                                matches!(p.item_type, 1 | 29) && (p.is_tintable || p.has_dye_alias)));
                    if !pack_picker {
                        return Err(invalid("invalid Station Cash pack color selection"));
                    }
                }
            }
            // (R) The picker belongs to the bundle. Ordinary gear and fixtures can expose a
            // dyetint material even when the item flag is clear. A pet or mount instead needs
            // explicit tint support: a store group alone must not recolor a fixed skin.
            let dyeable = presentation.is_tintable || (ride && row.sc_picker)
                || (!ride
                    && matches!(presentation.item_type, 1 | 3 | 29)
                    && presentation.has_dye_alias);
            let tint_group_id = if tint_group_id != 0
                && (pack_picker || (pack.is_none() && dyeable))
                && kind != RowKind::Boombox
                && presentation.item_type != DEED_ITEM_TYPE
            {
                if crate::coin_shop::tint_palette(tint_group_id).is_empty() {
                    return Err(invalid("unknown station cash tint group"));
                }
                tint_group_id
            } else {
                0
            };
            let name_id = u32::try_from(presentation.name_id).unwrap_or(0);
            let [name_id, description_id] = config.bundle_labels.get(&item_id).copied().unwrap_or([
                name_id, u32::try_from(presentation.description_id).unwrap_or(0),
            ]);
            let group = config.listing_group(row, presentation.item_type, ride)?;
            let listing = Listing {
                bundle_id: u32::try_from(item_id)
                    .map_err(|_| invalid("invalid station cash id"))?,
                item_id,
                name_id,
                // (R) An item with no description id shows its name there: the client prints
                // `<STRING 0 NOT FOUND>` for id 0 (native run, 2026-10-25).
                description_id: if description_id == 0 { name_id } else { description_id },
                icon_id: icon_id.unwrap_or_else(|| u32::try_from(presentation.icon_id).unwrap_or(0)),
                icon_tint: config.bundle_image_tints.get(&item_id).copied()
                    .unwrap_or_else(|| u32::try_from(presentation.icon_tint).unwrap_or(0)),
                tint_group_id,
                price: config.scaled_price(sc_price)?,
                group,
                seasonal,
                limited,
                deed: presentation.item_type == DEED_ITEM_TYPE,
                ride,
                vehicle,
                new_item: config.new_item_ids.contains(&item_id),
            };
            if listing.price > MAX_PRICE_SC / config.order_limit(item_id) {
                return Err(invalid("Station Cash pack total exceeds receipt limit"));
            }
            let merchant_only = crate::world_events::luau::display_sku(item_id);
            if merchant_only || WINTER_DISPLAYS.iter().any(|&(_, id)| id == item_id) {
                // Legacy merchant packs: apply 10% before realm scaling. Hula's 299/269
                // quote (wiki revision 31230) becomes 75/67, not 75/68.
                let discounted = ((u64::from(sc_price) * 9 + 5) / 10).max(1) as u32;
                party_offers.push(VisitRow {
                    seller: None,
                    listing: if merchant_only { Listing { group: MERCHANT, ..listing } } else { listing },
                    member_sc: config.scaled_price(discounted)?,
                    available: 0,
                });
                if merchant_only { continue; }
            }
            if kind == RowKind::EarnOnly {
                earn_only.push(listing);
            } else {
                listings.push(listing);
            }
        }
        if listings.iter().any(|row| row.seasonal || row.limited) && config.enabled {
            let available = |id: u32| id < LIMITED_GROUP && !matches!(id, HOLIDAY | LIMITED);
            if !available(config.category_id) || !available(config.category_group_id)
                || config.boombox_shelf.is_some_and(|s| !available(s.category_id) || !available(s.category_group_id))
                || config.item_shelves.iter().any(|s| !available(s.category_id))
                || config.ride_categories.iter().any(|s| !available(s.category_id))
                || config.ride_families.iter().any(|s| !available(s.category_id))
            {
                return Err(invalid("reserved Marketplace event category or group"));
            }
        }
        listings.sort_by_key(|listing| listing.bundle_id);
        earn_only.sort_by_key(|listing| listing.bundle_id);
        // A reward-only row with the same bundle id as a listed row would alias it.
        if listings.iter().any(|listing| {
            earn_only
                .iter()
                .any(|other| other.bundle_id == listing.bundle_id)
        }) {
            return Err(invalid("station cash bundle id aliases a reward row"));
        }
        Ok(Self {
            config,
            listings,
            party_offers,
            earn_only,
            pack_gender: 0,
            pack_requirements,
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub(crate) fn party_offer(&self, sku: i32) -> Option<VisitRow> {
        if !self.config.enabled { return None; }
        self.party_offers.iter().find(|row| row.listing.item_id == sku).copied()
    }

    /// Winter outfits already have regular seasonal listings. Luau packs only
    /// exist on the hidden merchant shelf, never in ordinary order lookup.
    pub(crate) fn luau_offers(&self) -> impl Iterator<Item = VisitRow> + '_ {
        self.party_offers.iter().copied().filter(|row| row.listing.group == MERCHANT)
    }

    pub fn listings(&self) -> &[Listing] {
        &self.listings
    }

    /// B2: this catalogue without the listings whose item `hide` names (event stock out of
    /// season). Earn-only rows stay: they are rewards, not stock.
    pub fn without(&self, hide: impl Fn(i32) -> bool) -> Self {
        let mut view = self.clone();
        view.listings.retain(|listing| !hide(listing.item_id));
        view
    }

    /// Parents precede their children. Event shortcuts vanish with the last eligible listing.
    fn tree_nodes(&self) -> Vec<TreeNode> {
        let config = &self.config;
        let rides = Shelf {
            category_id: config.category_id,
            category_name_id: config.category_name_id,
            category_group_id: config.category_group_id,
        };
        let item_shelves = config.item_shelves.iter().map(|shelf| TreeNode {
            shelf: Shelf {
                category_id: shelf.category_id,
                category_name_id: shelf.category_name_id,
                // T657: the shelf id is its own 66/6 group key, like the T526 ride children.
                category_group_id: shelf.category_id,
            },
            parent_id: shelf.parent_id,
            display_order: shelf.display_order,
        });
        let children = config.ride_categories.iter().map(|shelf| TreeNode {
            shelf: Shelf {
                category_id: shelf.category_id,
                category_name_id: shelf.category_name_id,
                // Legacy gives each ride group its category's own id (266-269).
                category_group_id: shelf.category_id,
            },
            parent_id: config.category_id,
            display_order: shelf.display_order,
        });
        // B2: each ride family under its ride sub-category (a third level; R until a native run).
        let families = config.ride_families.iter().filter_map(|family| {
            let parent = (config.ride_categories.iter()).find(|ride| ride.key == family.parent)?;
            Some(TreeNode {
                shelf: Shelf {
                    category_id: family.category_id,
                    category_name_id: family.category_name_id,
                    category_group_id: family.category_id,
                },
                parent_id: parent.category_id,
                display_order: family.display_order,
            })
        });
        std::iter::once(TreeNode {
            shelf: rides,
            parent_id: 0,
            display_order: 5,
        })
        .chain(item_shelves)
        .chain(config.boombox_shelf.map(|shelf| TreeNode {
            shelf,
            parent_id: if config.item_shelves.iter().any(|s| s.category_id == SUPPLIES) { SUPPLIES } else { 0 },
            display_order: 0,
        }))
        .chain(children)
        .chain(families)
        .chain(self.listings.iter().any(|row| row.seasonal).then_some(TreeNode {
            shelf: Shelf { category_id: HOLIDAY, category_name_id: 156827, category_group_id: HOLIDAY },
            parent_id: 0,
            display_order: 0,
        }))
        .chain(self.listings.iter().any(|row| row.limited).then_some(TreeNode {
            shelf: Shelf { category_id: LIMITED, category_name_id: 14143, category_group_id: LIMITED },
            parent_id: 0,
            display_order: 1,
        }))
        .collect()
    }

    /// T657: the 66/7 count written per node. The client zeroes every node's count (`00c402b0`)
    /// and recomputes it from the bundles, walking each match up the parent chain (`00c37e70`), so
    /// only the transient tree before the bundles arrive sees this number; it is the same value
    /// (a parent counts its descendants too) and is kept so that tree is not empty.
    fn category_counts(&self, nodes: &[TreeNode]) -> Vec<u32> {
        let mut counts = vec![0u32; nodes.len()];
        let group_index: BTreeMap<u32, usize> = nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.shelf.category_group_id, index))
            .collect();
        for listing in &self.listings {
            if listing.seasonal {
                counts[group_index[&HOLIDAY]] += 1;
            }
            if listing.limited {
                counts[group_index[&LIMITED]] += 1;
            }
            let Some(&leaf) = group_index.get(&listing.group) else {
                continue;
            };
            let mut at = Some(leaf);
            while let Some(index) = at {
                counts[index] = counts[index].saturating_add(1);
                let parent = nodes[index].parent_id;
                at = if parent == 0 {
                    None
                } else {
                    nodes
                        .iter()
                        .position(|node| node.shelf.category_id == parent)
                };
            }
        }
        counts
    }

    pub fn earn_only(&self) -> &[Listing] {
        &self.earn_only
    }

    pub fn listing(&self, bundle_id: u32) -> Option<&Listing> {
        self.listings.binary_search_by_key(&bundle_id, |listing| listing.bundle_id)
            .ok().map(|index| &self.listings[index])
    }

    pub(crate) fn inherit_buyer(&mut self, old: &Self) {
        self.pack_gender = old.pack_gender;
        self.pack_requirements.clone_from(&old.pack_requirements);
    }

    pub(crate) fn match_style_packs(
        &mut self,
        look: Option<&crate::style_cards::Look>,
        tables: Option<&crate::style_cards::ClientTables>,
    ) {
        for need in self.pack_requirements.values_mut() {
            if let Some(card) = need.style {
                need.style_fits = look.zip(tables)
                    .is_some_and(|(look, tables)| card.record(look, tables, 0).is_ok());
            }
        }
    }

    pub(crate) fn pack_eligible(&self, id: i32, buyer: Checkout) -> bool {
        (matches!(self.pack_gender, 1 | 2) || !self.config.pack_female_items.contains_key(&id))
            && self.pack_requirements.get(&id).is_none_or(|need| {
                need.count <= buyer.pet_room && (!need.members_only || buyer.member)
                    && (need.style.is_none() || need.style_fits)
            })
    }

    pub(crate) fn entries(&self, item_id: i32) -> impl ExactSizeIterator<Item = (i32, u32)> + '_ {
        self.deliveries(item_id, 0).map(|(id, count, _)| (id, count))
    }

    // Only called after price checks the quantity. Config validation bounds each product
    // to a signed protocol count, and catalogue construction checks the stack limits.
    fn order_items(&self, listing: &Listing, detail: OrderDetail) -> impl Iterator<Item = (i32, u32, i32)> + '_ {
        self.deliveries(listing.item_id, detail.tint)
            .map(move |(id, units, tint)| (id, units * detail.quantity, tint))
    }

    fn deliveries(&self, item_id: i32, tint: i32) -> impl ExactSizeIterator<Item = (i32, u32, i32)> + '_ {
        let pack = self.config.pack_contents.get(&item_id);
        let tints = pack.and_then(|_| self.config.pack_tints.get(&item_id));
        let variants = pack.filter(|_| self.pack_gender == 2)
            .and_then(|_| self.config.pack_female_items.get(&item_id));
        (0..pack.map_or(1, Vec::len)).map(move |i| {
            let Some(pieces) = pack else { return (item_id, 1, tint) };
            let (piece, count) = pieces[i];
            let id = variants.and_then(|rows| rows.get(&piece)).copied().unwrap_or(piece);
            let color = tints.and_then(|rows| rows.get(&piece)).copied().unwrap_or(tint);
            (id, count, color)
        })
    }

    /// The Marketplace Station Cash value of an earn-only ride (never listed). This is the
    /// "SC equivalent" a first-clear award pays when the ride is already owned.
    pub fn earn_only_price(&self, item_id: i32) -> Option<u32> {
        self.earn_only
            .iter()
            .find(|listing| listing.item_id == item_id)
            .map(|listing| listing.price)
    }
}

/// One successfully paid order, persisted with the wallet so a reconnect cannot pay it twice.
///
/// The client's tracking id comes from a process-global counter that starts at 1 each time the
/// client runs (`00b28360`); a restarted client can legitimately reuse an id, so the replay key is
/// the whole order (id, store, bundle, quantity, tint), never the id alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderRecord {
    pub tracking_id: u32,
    pub store_id: u32,
    pub bundle_id: u32,
    pub quantity: u32,
    pub tint: i32,
    pub total: u32,
}

impl OrderRecord {
    pub(crate) fn replay_key(&self) -> (u32, u32, u32, u32, i32) {
        (self.store_id, self.bundle_id, self.tracking_id, self.quantity, self.tint)
    }

    // Check what a paid order can encode, never today's catalogue, price or store id.
    pub(crate) fn is_valid(&self) -> bool {
        self.store_id != 0
            && (1..=i32::MAX as u32).contains(&self.bundle_id)
            && (1..=MAX_ORDER_QUANTITY).contains(&self.quantity)
            && self.total % self.quantity == 0
            && self.tint >= 0
            && (1..=MAX_PRICE_SC).contains(&self.total)
    }
}

// Count only distinct receipts against the replay window. Keep the newest copy of each
// key, then restore chronological order so the next purchase evicts the oldest one.
fn restore_history<T, K: Ord>(rows: &mut Vec<T>, limit: usize, key: impl Fn(&T) -> Option<K>) {
    let mut seen = BTreeSet::new();
    rows.reverse();
    rows.retain(|row| seen.len() < limit && key(row).is_some_and(|k| seen.insert(k)));
    rows.reverse();
}

/// The per-character Station Cash wallet. `orders` is the replay window; it is part of the save,
/// so a disconnected or replayed order packet cannot be paid again. `earned_rides` records the
/// first-clear rides already awarded and `last_activity_day` the last day the first-completion
/// bonus was paid; both are written only by the reward applier's staged transaction.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wallet {
    #[serde(default)]
    pub balance: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<OrderRecord>,
    /// Earn-only ride item ids whose award was already settled, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earned_rides: Vec<u32>,
    /// UTC day index (`activity_day`) of the last paid first-completion bonus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_activity_day: Option<u64>,
    /// F3: the one-time welcome grant (`EarnTable::welcome_grant`) was paid.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub welcomed: bool,
}

impl Wallet {
    pub(crate) fn record_earned_ride(&mut self, item: u32) {
        self.earned_rides.push(item);
        if self.earned_rides.len() > MAX_EARN_RIDES {
            let drop = self.earned_rides.len() - MAX_EARN_RIDES;
            self.earned_rides.drain(..drop);
        }
    }

    /// Restore a saved wallet under the current data ceiling, dropping corrupt replay rows. A
    /// package with the feature off keeps the saved wallet byte-for-byte: an unrelated content
    /// change must not clamp or prune a currency it does not currently serve.
    pub fn restore(saved: Option<Self>, config: &Config) -> Self {
        let mut wallet = saved.unwrap_or_default();
        if !config.enabled {
            return wallet;
        }
        wallet.balance = wallet.balance.min(config.max_balance);
        restore_history(&mut wallet.orders, config.order_history, |order| {
            order.is_valid().then(|| order.replay_key())
        });
        restore_history(&mut wallet.earned_rides, MAX_EARN_RIDES, |&item| {
            (item > 0).then_some(item)
        });
        wallet
    }

    pub fn is_empty(&self) -> bool {
        self.balance == 0
            && self.orders.is_empty()
            && self.earned_rides.is_empty()
            && self.last_activity_day.is_none()
            && !self.welcomed
    }

    fn already_paid(&self, order: &OrderDetail, tracking_id: u32) -> bool {
        let key = (order.store_id, order.bundle_id, tracking_id, order.quantity, order.tint);
        self.orders.iter().rev().any(|record| record.replay_key() == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderDetail {
    pub bundle_id: u32,
    pub store_id: u32,
    pub quantity: u32,
    pub tint: i32,
}

/// A decoded 66/1 or 66/3 request. Strings that can steer a grant are reduced to decisions here;
/// the rest are length-validated and discarded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderRequest {
    pub tracking_id: u32,
    pub details: Vec<OrderDetail>,
    pub coupon: bool,
    /// The recipient string names someone other than the customer (a gift order).
    pub gift: bool,
}

#[derive(Default)]
pub struct OrderOutcome {
    pub result_code: u32,
    pub replies: Vec<Vec<u8>>,
    pub changed: bool,
    /// T486: the inventory stacks a paid order added, as `(instance id, units)`, so the caller can
    /// adopt a bought pet item at once (`PetService::adopt_granted`). A preview, refusal, deed or
    /// replayed order adds none.
    pub granted: Vec<(i32, u32)>,
}

/// Read one Marketplace order. `preview` expects the extra trailing string of 66/1.
pub fn decode_order(inner: &[u8], preview: bool) -> io::Result<OrderRequest> {
    if inner.len() < 4 || inner.len() > MAX_ORDER_PACKET {
        return Err(invalid("invalid Marketplace order length"));
    }
    let opcode = u16::from_le_bytes([inner[2], inner[3]]);
    if inner[..2] != MARKETPLACE_FAMILY.to_le_bytes()
        || opcode != if preview { OP_PREVIEW } else { OP_ORDER }
    {
        return Err(invalid("not a Marketplace order"));
    }
    let mut reader = Reader {
        bytes: &inner[4..],
        at: 0,
    };
    let customer = reader.string(MAX_ORDER_STRING)?;
    let recipient = reader.string(MAX_ORDER_STRING)?;
    let tracking_id = reader.u32()?;
    reader.string(MAX_LOCALE_STRING)?;
    let coupon = reader.string(MAX_ORDER_STRING)?;
    reader.string(MAX_ORDER_STRING)?;
    reader.string(MAX_ORDER_STRING)?;
    let count = reader.u32()?;
    if count as usize > MAX_ORDER_DETAILS {
        return Err(invalid("too many Marketplace order details"));
    }
    let mut details = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let bundle_id = reader.u32()?;
        let store_id = reader.u32()?;
        let quantity = reader.u32()?;
        let tint = reader.string(MAX_DETAIL_STRING)?;
        reader.string(MAX_ORDER_STRING)?;
        // (R) Empty, -1 and 0 all mean no override, including for replay matching.
        let tint = if tint.is_empty() || tint == b"-1" {
            0
        } else {
            if !tint.iter().all(u8::is_ascii_digit) {
                return Err(invalid("invalid Marketplace order tint"));
            }
            std::str::from_utf8(tint)
                .ok()
                .and_then(|text| text.parse::<i32>().ok())
                .ok_or_else(|| invalid("invalid Marketplace order tint"))?
        };
        details.push(OrderDetail {
            bundle_id,
            store_id,
            quantity,
            tint,
        });
    }
    if preview && !reader.finished() {
        // The recovered preview template carries one extra string; tolerate its absence so a
        // client that sends the bare order still previews. Anything after that string is invalid.
        reader.string(MAX_ORDER_STRING)?;
    }
    reader.finish()?;
    Ok(OrderRequest {
        tracking_id,
        details,
        coupon: !coupon.is_empty(),
        gift: !recipient.is_empty() && recipient != customer,
    })
}

/// One 66/27 store-bundle content request entry: the store and the bundle whose content the
/// client asked for. The client also sends the marketing item ids it read from that bundle's
/// entry list (`00b3dd80`/`00b37140`); they are consumed and discarded, because the reply is
/// driven by the server's listing, never by a client id (T744).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentRequest {
    pub store_id: u32,
    pub bundle_id: u32,
}

/// Read a 66/27 content request: a count, then per entry a store id, a bundle id, an item-id
/// count and that many ids. The client's serializer is `00b41a30` -> `00b3dd80` -> `00b37140`;
/// the Legacy reference names the same three fields (behaviour reference only). A count above
/// the bound, an entry that runs past the body or any trailing byte is refused.
pub fn decode_content_request(inner: &[u8]) -> io::Result<Vec<ContentRequest>> {
    if inner.len() < 8
        || inner.len() > MAX_ORDER_PACKET
        || inner[..2] != MARKETPLACE_FAMILY.to_le_bytes()
        || inner[2..4] != OP_CONTENT_REQUEST.to_le_bytes()
    {
        return Err(invalid("not a Marketplace content request"));
    }
    let mut reader = Reader {
        bytes: &inner[4..],
        at: 0,
    };
    let count = reader.u32()? as usize;
    if count > MAX_CONTENT_REQUESTS {
        return Err(invalid("too many Marketplace content requests"));
    }
    let mut requests = Vec::with_capacity(count);
    for _ in 0..count {
        let store_id = reader.u32()?;
        let bundle_id = reader.u32()?;
        // The ids are a hint: consume them so the frame must end exactly, but never keep them.
        for _ in 0..reader.u32()? {
            reader.u32()?;
        }
        requests.push(ContentRequest {
            store_id,
            bundle_id,
        });
    }
    reader.finish()?;
    Ok(requests)
}

/// 66/28: the counted `(store id, bundle id)` pairs whose item definitions the reply carries.
/// Client reader `00b2e2d0` reads the count and the eight-byte records into the response
/// object; `00b40050` then clears each bundle's pending-content entry. Send it only for a
/// non-empty set: the handler's base parse (`00b40050` -> `sub_B2DFD0`: two u16 then two u32)
/// needs 12 bytes, so a count-zero 8-byte reply is logged as a bad
/// `InGamePurchaseStoreBundlesBasePacket` and ignored.
pub fn content_response_packet(entries: &[(u32, u32)]) -> Vec<u8> {
    let mut bytes = header(OP_CONTENT_RESPONSE);
    put_i32(&mut bytes, entries.len() as i32);
    for (store_id, bundle_id) in entries {
        put_u32(&mut bytes, *store_id);
        put_u32(&mut bytes, *bundle_id);
    }
    bytes
}

/// Price and validate an order without changing anything; 66/2 reply. A new deed order also asks
/// `grant_lot` without committing, so a lot the order would refuse is refused here too.
pub fn preview(
    catalogue: &Catalogue,
    wallet: &Wallet,
    inventory: &Inventory,
    order: &OrderRequest,
    buyer: Checkout,
    grant_lot: LotGrant,
) -> OrderOutcome {
    let (result, total) = match price(catalogue, wallet, inventory, order, buyer, None) {
        Ok((listing, detail, _, false)) if catalogue.config.pack_contents.contains_key(&listing.item_id)
            && !inventory.staged_tinted_bundle(0, catalogue.order_items(listing, detail))
                .is_ok_and(|(bag, _)| bag.state().fits_bag_limit(buyer.bag_capacity)) =>
        {
            (ORDER_FAILURE, 0)
        }
        Ok((listing, _, _, false))
            if listing.deed && grant_lot(listing.item_id, false).is_none() =>
        {
            (ORDER_FAILURE, 0)
        }
        Ok((_, _, total, _)) => (ORDER_SUCCESS, total),
        Err(result) => (result, 0),
    };
    OrderOutcome {
        result_code: result,
        replies: vec![preview_packet(order.tracking_id, result, total)],
        ..OrderOutcome::default()
    }
}

/// Debit Station Cash and grant the items (or, for a deed, the lot) in one staged commit; 66/4
/// reply. The grant is the last step that can fail; the debit after it cannot.
pub fn place_order(
    catalogue: &Catalogue,
    wallet: &mut Wallet,
    inventory: &mut Inventory,
    order: &OrderRequest,
    buyer: Checkout,
    busy: bool,
    grant_lot: LotGrant,
) -> OrderOutcome {
    place_offer(catalogue, wallet, inventory, order, buyer, busy, grant_lot, None)
}

/// Only an authenticated merchant window supplies an offer, priced for the live buyer.
/// The ordinary Marketplace cannot look up, preview or replay these bundle IDs.
pub(crate) fn place_offer(
    catalogue: &Catalogue,
    wallet: &mut Wallet,
    inventory: &mut Inventory,
    order: &OrderRequest,
    buyer: Checkout,
    busy: bool,
    grant_lot: LotGrant,
    offer: Option<&Listing>,
) -> OrderOutcome {
    if busy {
        return refusal(order, ORDER_FAILURE);
    }
    let (listing, detail, total, replay) = match price(catalogue, wallet, inventory, order, buyer, offer) {
        Ok(priced) => priced,
        Err(result) => return refusal(order, result),
    };
    // The client restarts tracking IDs at 1. A matching paid order grants nothing, so a
    // second success would wait forever for NewItemsData (ScriptsBase.lua:4996,19853).
    // Refuse this attempt with its own tracking ID and zero charge; keep the paid receipt.
    if replay {
        return OrderOutcome {
            result_code: ORDER_FAILURE,
            replies: vec![
                wallet_packet(wallet.balance),
                order_packet(order.tracking_id, ORDER_FAILURE, &order.tracking_id.to_string(), 0),
            ],
            ..OrderOutcome::default()
        };
    }
    let Some(balance) = wallet.balance.checked_sub(total) else {
        return refusal(order, ORDER_INSUFFICIENT_SC);
    };
    let (granted, added) = if listing.deed {
        // L046: a deed never enters the inventory; no lot for it means no sale.
        match grant_lot(listing.item_id, true) {
            Some(replies) => (replies, Vec::new()),
            None => return refusal(order, ORDER_FAILURE),
        }
    } else {
        let items = catalogue.order_items(listing, detail);
        let Ok((staged, granted)) = inventory.staged_tinted_bundle(0, items) else {
            return refusal(order, ORDER_FAILURE);
        };
        if !staged.state().fits_bag_limit(buyer.bag_capacity) {
            return refusal(order, ORDER_FAILURE);
        }
        *inventory = staged;
        (granted.replies, granted.granted)
    };
    wallet.balance = balance;
    wallet.orders.push(OrderRecord {
        tracking_id: order.tracking_id,
        store_id: detail.store_id,
        bundle_id: detail.bundle_id,
        quantity: detail.quantity,
        tint: detail.tint,
        total,
    });
    if wallet.orders.len() > catalogue.config.order_history {
        let drop = wallet.orders.len() - catalogue.config.order_history;
        wallet.orders.drain(..drop);
    }
    let mut replies = vec![wallet_packet(balance)];
    replies.extend(granted);
    replies.push(order_packet(
        order.tracking_id,
        ORDER_SUCCESS,
        &order.tracking_id.to_string(),
        total,
    ));
    OrderOutcome {
        result_code: ORDER_SUCCESS,
        replies,
        changed: true,
        granted: added,
    }
}

/// Whether the player owns the item: an instance of that exact item id (R; a colour variant is
/// its own item id, so another tint is a separate purchase, see `notes/Autopilot/T484.md`) with a
/// positive count. A rental, expired or not, is not owned (R). The one "already owned" rule for
/// the Marketplace order path, its 66/39 flags and the earn-only ride award.
pub fn owns_item(inventory: &InventoryState, item_id: i32) -> bool {
    inventory
        .items
        .iter()
        .any(|item| item.definition_id == item_id && item.count > 0 && item.rental.is_none())
}

/// Checks run in this order: the listing, the paid-order history (before any new charge),
/// ownership of a ride (a second copy would stack or duplicate it and waste the SC), the balance.
fn price<'a>(
    catalogue: &'a Catalogue,
    wallet: &Wallet,
    inventory: &Inventory,
    order: &OrderRequest,
    buyer: Checkout,
    offer: Option<&'a Listing>,
) -> Result<(&'a Listing, OrderDetail, u32, bool), u32> {
    if order.gift || order.coupon || order.details.len() != 1 {
        return Err(ORDER_FAILURE);
    }
    let mut detail = order.details[0];
    if detail.quantity == 0 || detail.store_id != catalogue.config.store_id {
        return Err(ORDER_FAILURE);
    }
    let listing = if let Some(row) = offer {
        // A winter outfit's party offer is the discounted view of its own Marketplace
        // listing; any other bundle that is already a listing takes the Marketplace path.
        let same_listing = catalogue.listing(row.bundle_id)
            .is_some_and(|listed| listed.item_id == row.item_id);
        if detail.quantity != 1 || row.bundle_id != detail.bundle_id
            || (catalogue.listing(row.bundle_id).is_some() && !same_listing)
            // Only live Luau displays sell multi-piece merchant packs. The
            // window has already authorized this SKU; still check the buyer.
            || (catalogue.config.pack_contents.contains_key(&row.item_id)
                && !(crate::world_events::luau::display_sku(row.item_id)
                    && catalogue.pack_eligible(row.item_id, buyer)))
            || row.deed
            || row.ride
            || !(1..=MAX_PRICE_SC).contains(&row.price)
        {
            return Err(ORDER_FAILURE);
        }
        let item = inventory.presentation(row.item_id).map_err(|_| ORDER_FAILURE)?;
        if item.item_type == 2
            && (buyer.pet_room == 0 || (!buyer.member && inventory.bundle_members_only(row.item_id)))
        {
            return Err(ORDER_FAILURE);
        }
        // A picker sends the selected swatch or the initial bundle image tint.
        // A fixed card may echo its image, but it cannot recolor the item.
        if row.tint_group_id != 0 && !row.accepts_tint(detail.tint) {
            return Err(ORDER_FAILURE);
        }
        if detail.tint == 0 || row.tint_group_id == 0 {
            let preset = inventory.vendor_gear(row.item_id).map_or(0, |(_, tint)| tint);
            if detail.tint != 0 && detail.tint != preset && detail.tint != row.icon_tint as i32 {
                return Err(ORDER_FAILURE);
            }
            detail.tint = preset;
        }
        row
    } else {
        let row = catalogue.listing(detail.bundle_id).ok_or(ORDER_FAILURE)?;
        if detail.quantity > catalogue.config.order_limit(row.item_id)
            || !row.accepts_tint(detail.tint) || !catalogue.pack_eligible(row.item_id, buyer)
        {
            return Err(ORDER_FAILURE);
        }
        row
    };
    let total = listing.price.checked_mul(detail.quantity).ok_or(ORDER_FAILURE)?;
    let replay = wallet.already_paid(&detail, order.tracking_id);
    if !replay {
        if listing.owned_by(inventory.state()) {
            return Err(ORDER_FAILURE);
        }
        if wallet.balance < total {
            return Err(ORDER_INSUFFICIENT_SC);
        }
    }
    Ok((listing, detail, total, replay))
}

fn refusal(order: &OrderRequest, result: u32) -> OrderOutcome {
    OrderOutcome {
        result_code: result,
        replies: vec![order_packet(
            order.tracking_id,
            result,
            &order.tracking_id.to_string(),
            0,
        )],
        ..OrderOutcome::default()
    }
}

/// 66/11. The client reader `00b3a6e0`/`00b2b450` consumes exactly this record.
///
/// rc-0137: the last byte is "state and zip on file". `HandleWalletInfoResponse` (`00b3e120`)
/// stores it at the purchase manager's `+0x3b3d4` (the setter `00d5c7a0`, sub-object `+0x230`),
/// and a Station Cash purchase asks for a billing state and zip unless it is set
/// (`PreviewSubscriptionPurchaseWithStationCash` `00b33a50` reads the same byte; the Marketplace
/// movie's `_executeOrder` goes to `STATE_ENTER_ZIP` when Lua `GetStateAndZipOnFile` says no). Our
/// Station Cash is free and never billed, so the wallet always has them on file.
pub fn wallet_packet(balance: u32) -> Vec<u8> {
    let mut bytes = header(OP_WALLET_RESPONSE);
    put_u32(&mut bytes, 1);
    bytes.push(0);
    put_u32(&mut bytes, balance);
    put_u32(&mut bytes, 0);
    put_string(&mut bytes, "");
    put_string(&mut bytes, "");
    bytes.push(1);
    bytes
}

/// 66/2 (T453). Reader `00b2de20` stores tracking id, result, discount and total at
/// obj+0x18..+0x24; handler `00b3b450` treats the second dword (obj+0x1C) 1 as success.
pub(crate) fn preview_packet(tracking_id: u32, result: u32, total: u32) -> Vec<u8> {
    let mut bytes = header(OP_PREVIEW_RESPONSE);
    put_u32(&mut bytes, tracking_id);
    put_u32(&mut bytes, result);
    put_u32(&mut bytes, 0);
    put_u32(&mut bytes, total);
    bytes
}

/// 66/4 (T453). Reader `00b2ded0` stores the tracking id at obj+0x18 and the result at obj+0x1C,
/// then the order id string, discount (+0x4C) and total (+0x50). Handler `00b3b6d0` treats the
/// second dword 1 as success and completes the pending order only when the first matches it.
/// The order id is the tracking id in decimal (R) and the disabled reply's message.
pub(crate) fn order_packet(tracking_id: u32, result: u32, order_id: &str, total: u32) -> Vec<u8> {
    let mut bytes = header(OP_ORDER_RESPONSE);
    put_u32(&mut bytes, tracking_id);
    put_u32(&mut bytes, result);
    put_string(&mut bytes, order_id);
    put_u32(&mut bytes, 0);
    put_u32(&mut bytes, total);
    bytes
}

/// 66/39 (T484). Reader `00b3e490` takes a counted list (`00b32d00`: i32 count, then per entry a
/// u32 bundle id and a u8 flag, `00b2b590`) and stores `flag == 0` in each found bundle's byte
/// +242, the `IsViewOnly` column (`009a56d0` case 27). So flag 0 marks an owned ride view-only
/// and flag 1 leaves a listing purchasable (including replacement parts). Every listing is
/// named, so a ride the player no longer owns is purchasable again at the next 66/38; the order
/// path (`price`) stays the authority.
pub fn requirements_packet(catalogue: &Catalogue, inventory: &InventoryState) -> Vec<u8> {
    let mut bytes = header(OP_ITEM_REQUIREMENTS);
    put_i32(&mut bytes, catalogue.listings.len() as i32);
    for listing in &catalogue.listings {
        put_u32(&mut bytes, listing.bundle_id);
        bytes.push(u8::from(!listing.owned_by(inventory)));
    }
    bytes
}

/// The catalogue packets the store screen needs, in the order it receives them.
pub fn catalogue_packets(catalogue: &Catalogue) -> Vec<Vec<u8>> {
    catalogue_packets_with_groups(catalogue, &catalogue.config.bundle_groups, &[])
}

pub(crate) fn catalogue_packets_with_groups(
    catalogue: &Catalogue,
    groups: &[BundleGroup],
    visit: &[VisitRow],
) -> Vec<Vec<u8>> {
    let mut nodes = catalogue.tree_nodes();
    // Marketplace.TreeRecursion skips 10001. MerchantSellBundles needs its definitions
    // before 66/42, and NpcMerchantV2:setMode immediately refreshes the store via 66/10.
    if !visit.is_empty() {
        nodes.push(TreeNode {
            shelf: Shelf { category_id: MERCHANT, category_name_id: 440942, category_group_id: MERCHANT },
            parent_id: 0,
            display_order: 100,
        });
    }
    vec![
        bool_packet(OP_ENABLE_MARKETPLACE, true),
        payment_sources_packet(),
        category_tree_packet(catalogue, &nodes, visit.len() as u32),
        category_groups_packet(catalogue, &nodes),
        bundle_groups_packet(catalogue, groups),
        store_packet(catalogue, visit),
    ]
}

fn payment_sources_packet() -> Vec<u8> {
    let mut bytes = header(OP_ENABLE_PAYMENT_SOURCES);
    bytes.extend_from_slice(&[0, 0]);
    bytes
}

pub(crate) fn bool_packet(opcode: u16, value: bool) -> Vec<u8> {
    let mut bytes = header(opcode);
    bytes.push(u8::from(value));
    bytes
}

/// 66/7 + category tree (`00b48040`/`00b43090`/`00b3fd70`/`00b3b080`): one node per shelf, each
/// counting its own bundles and its descendants' (the client walks the parent chain the same way,
/// `00c37e70`). `00b3b080` reads the parent as the first of its three record dwords and
/// `00b43090` re-keys every node by it, so a child must name the Rides category here.
fn category_tree_packet(catalogue: &Catalogue, nodes: &[TreeNode], merchant_count: u32) -> Vec<u8> {
    let counts = catalogue.category_counts(nodes);
    let mut bytes = header(OP_CATEGORIES);
    put_i32(&mut bytes, nodes.len() as i32);
    for (node, count) in nodes.iter().zip(counts) {
        put_u32(&mut bytes, node.shelf.category_id);
        put_u32(&mut bytes, node.shelf.category_id);
        put_u32(&mut bytes, node.shelf.category_name_id);
        let (image, count) = if node.shelf.category_id == MERCHANT {
            (95, merchant_count)
        } else {
            (catalogue.config.category_icons.get(&node.shelf.category_id).copied().unwrap_or(0), count)
        };
        put_string(&mut bytes, &decimal(image));
        let tint = catalogue.config.category_icon_tints.get(&node.shelf.category_id).copied().unwrap_or(0);
        put_string(&mut bytes, &decimal(tint));
        put_u32(&mut bytes, node.parent_id);
        put_u32(&mut bytes, count);
        put_u32(&mut bytes, node.display_order);
    }
    bytes.push(1);
    bytes
}

/// 66/6: a shared group for each combination of ordinary shelf and campaign shortcuts.
fn category_groups_packet(catalogue: &Catalogue, nodes: &[TreeNode]) -> Vec<u8> {
    let extras: BTreeSet<_> = catalogue.listings.iter().filter(|row| row.seasonal || row.limited)
        .map(|row| (row.group, row.wire_group())).collect();
    let mut bytes = header(OP_CATEGORY_GROUPS);
    put_i32(&mut bytes, (nodes.len() + extras.len()) as i32);
    for node in nodes {
        put_u32(&mut bytes, node.shelf.category_group_id);
        put_u32(&mut bytes, node.shelf.category_group_id);
        put_i32(&mut bytes, 1);
        put_u32(&mut bytes, node.shelf.category_id);
    }
    for (base, key) in extras {
        let leaf = nodes.iter().find(|node| node.shelf.category_group_id == base).expect("listed category");
        put_u32(&mut bytes, key);
        put_u32(&mut bytes, key);
        put_u32(&mut bytes, 1 + (base ^ key).count_ones());
        put_u32(&mut bytes, leaf.shelf.category_id);
        if key & EVENT_GROUP != 0 {
            put_u32(&mut bytes, HOLIDAY);
        }
        if key & LIMITED_GROUP != 0 {
            put_u32(&mut bytes, LIMITED);
        }
    }
    bytes
}

/// 66/9 + the bundle groups (`00b45560`/`00b3d770`/`00b36bb0`/`00b33350`/`00b2a090`): the
/// configured [`BundleGroup`]s, each holding its listed rows in data order; or, with none
/// configured, the older single group of every listing keyed by the Rides category group (that
/// key, 1, is the client's Miniclip affiliate group, which is why the shipped data configures its
/// own groups).
fn bundle_groups_packet(catalogue: &Catalogue, groups: &[BundleGroup]) -> Vec<u8> {
    let config = &catalogue.config;
    let groups: Vec<(u32, u32, u32, Vec<&Listing>)> = if config.bundle_groups.is_empty() {
        vec![(
            config.category_group_id,
            config.category_name_id,
            0,
            catalogue.listings.iter().collect(),
        )]
    } else {
        groups
            .iter()
            .map(|group| {
                let members: Vec<&Listing> = group
                    .item_ids
                    .iter()
                    .filter_map(|&item| catalogue.listing(item.cast_unsigned()))
                    .collect();
                (group.id, group.name_id, group.description_id, members)
            })
            // A group none of whose rows is listed (a reduced fixture inventory) is left out.
            .filter(|(_, _, _, members)| !members.is_empty())
            .collect()
    };
    let mut bytes = header(OP_BUNDLE_GROUPS);
    put_i32(&mut bytes, groups.len() as i32);
    for (id, name_id, description_id, members) in groups {
        put_u32(&mut bytes, id);
        put_u32(&mut bytes, id);
        put_u32(&mut bytes, name_id);
        put_u32(&mut bytes, description_id);
        put_string(&mut bytes, "");
        put_string(&mut bytes, "");
        bytes.push(0);
        put_u32(&mut bytes, 1);
        put_i32(&mut bytes, members.len() as i32);
        for (index, listing) in members.iter().enumerate() {
            // Keyed map entry: map key, the entry's own bundle id, then its display order
            // (client reader `00b33350` -> `00b2a090` reads both value words).
            put_u32(&mut bytes, listing.bundle_id);
            put_u32(&mut bytes, listing.bundle_id);
            put_u32(&mut bytes, index as u32 + 1);
        }
    }
    bytes
}

/// 66/5 full store (`00b48700` -> `00b45340`/`00b43170`/`00b41860`).
pub(crate) fn store_packet(catalogue: &Catalogue, visit: &[VisitRow]) -> Vec<u8> {
    let config = &catalogue.config;
    let mut bytes = header(OP_STORE);
    put_u32(&mut bytes, 1);
    put_u32(&mut bytes, config.store_id);
    put_u32(&mut bytes, config.store_id);
    put_u32(&mut bytes, config.store_name_id);
    put_u32(&mut bytes, config.store_description_id);
    put_string(&mut bytes, "");
    put_string(&mut bytes, "");
    // 66/5 replaces the store. The hidden merchant rows never enter ordinary order lookup.
    put_i32(&mut bytes, (catalogue.listings.len() + visit.len()) as i32);
    let regular = catalogue.listings.iter().map(|row| (row, row.price));
    let extra = visit.iter().map(|row| (&row.listing, row.member_sc));
    for (index, (listing, member_price)) in regular.chain(extra).enumerate() {
        put_u32(&mut bytes, listing.bundle_id);
        bundle_record(&mut bytes, catalogue, listing, member_price, index);
    }
    bytes
}

/// One bundle record in the reader's order (`00b3da50` then `00b3fa00` then `00b41860`). The
/// field positions are the client's; the values T657 sets from data are the description, the two
/// image strings, the price and the sale flag.
fn bundle_record(
    bytes: &mut Vec<u8>,
    catalogue: &Catalogue,
    listing: &Listing,
    member_price: u32,
    index: usize,
) {
    let config = &catalogue.config;
    put_u32(bytes, listing.bundle_id);
    put_u32(bytes, listing.name_id);
    // +164 Description (`009a56d0` case 4); never 0 (`Listing::description_id`).
    put_u32(bytes, listing.description_id);
    put_u32(bytes, 1);
    // The image object at +0x18 (`00b2ea50`): image set and tint strings, `atoi`'d by the client
    // for `ImageSetId`/`ImageTintValue` (`009a56d0` cases 6-7). An empty string means no icon.
    put_string(bytes, &decimal(listing.icon_id));
    put_string(bytes, &decimal(listing.icon_tint));
    // 00b3da50 reads +0xc5 then the decimal group. 009a56d0 cases 28-29
    // require both the flag and a positive group to show the color selector.
    bytes.push(u8::from(listing.tint_group_id != 0));
    put_string(bytes, &decimal(listing.tint_group_id));
    put_u32(bytes, config.currency_type);
    // +176 Price (`009a56d0` case 5).
    put_u32(bytes, listing.price);
    put_u32(bytes, 0);
    put_u32(bytes, 0);
    put_u32(bytes, 0);
    put_u64(bytes, 0);
    put_u64(bytes, 0);
    put_u32(bytes, 0);
    bytes.push(0);
    put_u64(bytes, 0);
    put_u64(bytes, 0);
    let entries = catalogue.deliveries(listing.item_id, 0);
    put_i32(bytes, entries.len() as i32);
    for (id, quantity, tint) in entries {
        put_u32(bytes, quantity);
        put_u32(bytes, id as u32);
        put_u32(bytes, id as u32);
        // MarketingBundleDefinition.Entry.ImageTintOverride (R).
        put_string(bytes, &decimal(tint as u32));
    }
    put_u32(bytes, config.store_id);
    put_u32(bytes, listing.wire_group());
    // +243 IsOnSale, or +228 non-zero (`00997300`, `009a56d0` case 9). No shipped row is on sale;
    // the old writer's 1 here is why every tile carried the SALE! badge and showed SalePrice 0
    // (`009a56d0` case 10) instead of Price.
    bytes.push(0);
    // +208 is the terms locale id, not a visibility byte: `009a56d0` cases 14-15 read it as
    // `HasTermsAndConditions`/`TermsAndConditions`. The old 1 named locale 1.
    put_u32(bytes, 0);
    // +212 MaxPerOrder (`009a56d0` case 16). Entry counts above describe one pack.
    put_u32(bytes, config.order_limit(listing.item_id));
    put_u32(bytes, index as u32 + 1);
    put_u32(bytes, 0);
    put_u32(bytes, 0);
    put_u32(bytes, 0);
    put_u32(bytes, 0);
    put_u32(bytes, 0);
    // `00b3fa00` ends with three bytes: +240, +241 IsNewItem (`009a56d0` case 26, the "Hot New
    // Items!" filter and the New! banner) and +242 IsViewOnly (overwritten by 66/39).
    bytes.push(0);
    bytes.push(u8::from(listing.new_item));
    bytes.push(0);
    // Client reader `00b41860` continues after the `00b3fa00` tail with ten more fields:
    // u32, u32, u8, u32, u32, u32, u8, u8, u32, u32 (31 bytes). Only the members-only price
    // (field 5, +268) and the sale price (field 6, +272) have recovered readers (`009a56d0`
    // cases 32 and 10); the rest stay zero (R). A short record makes the client consume the
    // next bundle's map key as these fields, misaligning every following entry.
    put_u32(bytes, 0);
    put_u32(bytes, 0);
    bytes.push(0);
    put_u32(bytes, 0);
    // +268 MembersOnlyPrice (`009a56d0` case 32). Zero means free, not "no discount".
    put_u32(bytes, member_price);
    // +272 SalePrice (`009a56d0` case 10); IsOnSale is 0, so this field is never read as the price.
    put_u32(bytes, 0);
    // AppStoreBundleDefinition: IsMerchantOnly, IsLimitedTime.
    bytes.push(u8::from(listing.group == MERCHANT));
    bytes.push(0);
    put_u32(bytes, 0);
    put_u32(bytes, 0);
}

/// The decimal image/tint string the client `atoi`s; 0 means no icon and writes an empty string.
fn decimal(value: u32) -> String {
    if value == 0 {
        String::new()
    } else {
        value.to_string()
    }
}

fn header(opcode: u16) -> Vec<u8> {
    let mut bytes = Vec::new();
    put_u16(&mut bytes, MARKETPLACE_FAMILY);
    put_u16(&mut bytes, opcode);
    bytes
}

fn put_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn put_i32(bytes: &mut Vec<u8>, value: i32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut Vec<u8>, value: u64) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn put_string(bytes: &mut Vec<u8>, value: &str) {
    put_i32(bytes, value.len() as i32);
    bytes.extend_from_slice(value.as_bytes());
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn u32(&mut self) -> io::Result<u32> {
        let end = self
            .at
            .checked_add(4)
            .ok_or_else(|| invalid("order overflow"))?;
        let bytes = self
            .bytes
            .get(self.at..end)
            .ok_or_else(|| invalid("truncated Marketplace order"))?;
        self.at = end;
        Ok(u32::from_le_bytes(
            bytes.try_into().map_err(|_| invalid("truncated order"))?,
        ))
    }

    fn string(&mut self, max: usize) -> io::Result<&'a [u8]> {
        let length = self.u32()? as usize;
        if length > max {
            return Err(invalid("oversized Marketplace order string"));
        }
        let end = self
            .at
            .checked_add(length)
            .ok_or_else(|| invalid("order overflow"))?;
        let bytes = self
            .bytes
            .get(self.at..end)
            .ok_or_else(|| invalid("truncated Marketplace order string"))?;
        self.at = end;
        Ok(bytes)
    }

    fn finished(&self) -> bool {
        self.at == self.bytes.len()
    }

    fn finish(&self) -> io::Result<()> {
        if self.finished() {
            Ok(())
        } else {
            Err(invalid("trailing Marketplace order bytes"))
        }
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
