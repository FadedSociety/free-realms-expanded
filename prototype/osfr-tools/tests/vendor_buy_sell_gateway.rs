//! T374: the vendor round trip through the real gateway. A player opens the shipped
//! representative vendor, buys one stock row (66/43), the canonical save holds the new
//! wallet/bag, a relog reads it back, and the same item sells once through 165/5 — with every
//! refusal asserted to change neither `Gateway::snapshot()` nor the serialized save.
//!
//! Wire bodies are the shipped client's, re-checked in IDA:
//! - 26/8 interact constructor `0x008b6bc0` (u64 target + bool);
//! - 26/10 select constructor `0x00a36f80` (u64 target + i32 choice);
//! - 165/10 coin merchant list: handler `0x00c78fb0` (header `0x00c71d90`, the shared record
//!   `0x00b33020` and row `0x00b29cd0` readers) raises `HandlerMerchant:Show("CoinStore")`
//!   (`0x00c78c10`); the row's displayed coin price is the item definition `+0x24`
//!   (`0x00cff140` case 27), not a row field;
//! - 66/43 buy serializer `0x00b3ab20`; its request constructor is `0x00b43310`;
//! - 66/44 result reader `0x00b32430`; `0x00b48a10` tests field `+0x58` (wire offset 48)
//!   against 1;
//! - 165/5 sell writer `0x00c75a70`, fields set by `0x00c76dd0`, Lua entry `0x00c77030`
//!   (which passes the null merchant GUIDs `0x01beea08`);
//! - 165/6 completion reader `0x00c74ef0` -> `0x00c71f30`; `0x00c78220` compares the first
//!   record dword (wire offset 4) with 1.
//!
//! No new wire shape is introduced: every request comes from the shared
//! `tests/common/gateway_vendor.rs` helpers, priced stock comes from the shared
//! `tests/common/vendor_fixture.rs`, and the save/relog is the real `game_store` envelope plus
//! the shared `connect_with` helper.

#[path = "common/gateway_vendor.rs"]
mod gateway_vendor;
#[path = "common/vendor_fixture.rs"]
mod vendor_fixture;
// Keep the shared module's canonical test running in this target: the integration suite treats
// a test that disappears from a target as a regression. This suite itself uses only the shared
// helpers above (the module's representative buy/refusal proof still runs in
// `vendor_stock_coverage`).
#[path = "common/vendor_purchase.rs"]
#[allow(dead_code)]
mod vendor_purchase;

use gateway_vendor::{
    NOW, completions, connect_with, count_definition, fixture_root, inner_packets, interact,
    inventory_of, merchant_status, select, sell_packet, send, vendor_buy_packet, wrap,
};
use osfr_tools::{
    account_store::AccountRole,
    character_store::CharacterState,
    coin_shop,
    game_store::{self, Snapshot},
    gameplay::GameplayState,
    gateway::{Gateway, GatewayOutcome},
    inventory::{InventoryState, MAX_ITEMS},
    npc_interaction::{
        MerchantBuyRequestV2, decode_coin_merchant_list_165_10, encode_merchant_buy_66_43,
    },
    world::NpcVisibility,
};
use std::{fs, path::PathBuf};
use vendor_fixture::{REPRESENTATIVE_ITEM, REPRESENTATIVE_VENDOR, SEEDED_ITEM, VendorFixture};

const RESULT_SUCCESS: u32 = coin_shop::RESULT_SUCCESS;

fn reconnect(fixture: &VendorFixture, character: CharacterState, state: GameplayState) -> Gateway {
    connect_with(fixture.reference(), character, fixture.content(), state)
}

fn connect(fixture: &VendorFixture, state: GameplayState) -> Gateway {
    reconnect(fixture, fixture.character(), state)
}

/// Open the representative vendor's 165/10 coin window and return the merchant record.
fn open_shop(fixture: &VendorFixture, gateway: &mut Gateway) -> Vec<u8> {
    send(gateway, &interact(REPRESENTATIVE_VENDOR));
    let replies = send(gateway, &select(REPRESENTATIVE_VENDOR, fixture.option()));
    replies
        .into_iter()
        .find(|packet| packet.starts_with(&[165, 0, 10, 0]))
        .expect("the representative vendor opens its 165/10 coin shop")
}

fn buy(gateway: &mut Gateway, transaction: u32, item: i32, quantity: u32) -> Vec<Vec<u8>> {
    send(gateway, &vendor_buy_packet(transaction, item, quantity))
}

fn buy_status(replies: &[Vec<u8>]) -> u32 {
    merchant_status(replies.last().expect("a 66/43 buy always answers 66/44"))
}

/// The one stack the purchase granted (the fixture seeds only `SEEDED_ITEM`).
fn bought_instance(state: &InventoryState) -> (i32, u32) {
    let mut matches = state
        .items
        .iter()
        .filter(|item| item.definition_id == REPRESENTATIVE_ITEM)
        .map(|item| (item.id, item.count));
    let first = matches.next().expect("the purchase granted the item");
    assert!(
        matches.next().is_none(),
        "the purchase granted more than one stack"
    );
    first
}

fn assert_unique_instance_ids(label: &str, state: &InventoryState) {
    let mut ids: Vec<i32> = state.items.iter().map(|item| item.id).collect();
    ids.sort_unstable();
    let total = ids.len();
    ids.dedup();
    assert_eq!(
        ids.len(),
        total,
        "{label}: inventory instance ids are not unique"
    );
}

/// Save files go into the private build output, never `%TEMP%`: no other local user can
/// pre-create the path and each file is removed as soon as it is read back.
fn save_path(label: &str) -> PathBuf {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vendor-buy-sell-gateway");
    fs::create_dir_all(&directory).expect("the test save directory creates");
    directory.join(format!("{label}.json"))
}

/// Serialize the whole gateway snapshot through the real save envelope and return its bytes.
fn saved_bytes(label: &str, snapshot: &Snapshot) -> Vec<u8> {
    let path = save_path(label);
    game_store::save(&path, snapshot).expect("the canonical game save writes");
    let bytes = fs::read(&path).expect("the canonical game save reads");
    let _ = fs::remove_file(&path);
    bytes
}

fn read_save(label: &str, snapshot: &Snapshot) -> Snapshot {
    let path = save_path(label);
    game_store::save(&path, snapshot).expect("the canonical game save writes");
    let loaded = game_store::load_or_create(&path, snapshot.character.clone())
        .expect("the canonical save loads");
    let _ = fs::remove_file(&path);
    loaded
}

/// Send one request through the real gateway and keep both the inner replies and the
/// outcome, so a refusal can assert that it requested no save at all.
fn handled(gateway: &mut Gateway, packet: &[u8]) -> (Vec<Vec<u8>>, GatewayOutcome) {
    let outcome = gateway
        .handle_at(&wrap(packet), NOW)
        .expect("gateway handles the request");
    let replies = inner_packets(&outcome);
    (replies, outcome)
}

/// A refused buy answers exactly one 66/44 status 0, requests no save and changes neither the
/// snapshot nor the save bytes.
fn refused_buy(gateway: &mut Gateway, label: &str, packet: &[u8]) {
    let before = gateway.snapshot();
    let before_save = saved_bytes(&format!("{label}-before"), &before);
    let (replies, outcome) = handled(gateway, packet);
    assert!(
        !outcome.gameplay_changed,
        "{label}: a refused buy requested a save"
    );
    assert!(
        !outcome.state_changed,
        "{label}: a refused buy changed the character state"
    );
    assert_eq!(
        replies.len(),
        1,
        "{label}: a refused buy answers exactly one 66/44"
    );
    assert_eq!(merchant_status(&replies[0]), 0, "{label}: not refused");
    assert_eq!(
        gateway.snapshot(),
        before,
        "{label}: the refused buy changed the snapshot"
    );
    assert_eq!(
        saved_bytes(&format!("{label}-after"), &gateway.snapshot()),
        before_save,
        "{label}: the refused buy changed the save bytes"
    );
}

/// A refused sell answers one 165/6 with the production result code, requests no save and
/// changes nothing.
fn refused_sell(gateway: &mut Gateway, label: &str, packet: &[u8], code: u32) {
    let before = gateway.snapshot();
    let before_save = saved_bytes(&format!("{label}-before"), &before);
    let (replies, outcome) = handled(gateway, packet);
    assert!(
        !outcome.gameplay_changed,
        "{label}: a refused sell requested a save"
    );
    assert!(
        !outcome.state_changed,
        "{label}: a refused sell changed the character state"
    );
    let done = completions(&replies);
    assert_eq!(done.len(), 1, "{label}: exactly one 165/6 completion");
    assert_eq!(done[0].result, code, "{label}: result code");
    assert_eq!(done[0].kind, 2, "{label}: completion kind is sell");
    assert_eq!(done[0].remaining, 0, "{label}: nothing to buy back");
    assert_eq!(
        gateway.snapshot(),
        before,
        "{label}: the refused sell changed the snapshot"
    );
    assert_eq!(
        saved_bytes(&format!("{label}-after"), &gateway.snapshot()),
        before_save,
        "{label}: the refused sell changed the save bytes"
    );
}

/// Byte-level pins for the request bodies this suite sends, derived from the client writers:
/// 26/8 `008b6bc0` (u64 target + bool), 26/10 `00a36f80` (u64 target + i32 choice), and 165/5
/// `00c75a70` with `00c76dd0`'s field order (u64 merchant, item instance, quantity). The 66/43
/// body is pinned by `vendor_stock_coverage::vendor_buy_wire_matches_the_client_reader_layout`.
#[test]
fn request_bodies_match_the_client_writers() {
    let interact_body = interact(REPRESENTATIVE_VENDOR);
    assert_eq!(interact_body.len(), 13, "26/8 is a target and one bool");
    assert_eq!(&interact_body[..4], &[26, 0, 8, 0]);
    assert_eq!(&interact_body[4..12], &REPRESENTATIVE_VENDOR.to_le_bytes());
    assert_eq!(interact_body[12], 0);

    let select_body = select(REPRESENTATIVE_VENDOR, 7);
    assert_eq!(
        select_body.len(),
        16,
        "26/10 is a target and one i32 choice"
    );
    assert_eq!(&select_body[..4], &[26, 0, 10, 0]);
    assert_eq!(&select_body[4..12], &REPRESENTATIVE_VENDOR.to_le_bytes());
    assert_eq!(&select_body[12..16], &7u32.to_le_bytes());

    let merchant = 0x0102_0304_0506_0708u64;
    let instance = 0x090A_0B0Ci32;
    let quantity = 0x0D0E_0F10u32;
    let sell_body = sell_packet(merchant, instance, quantity);
    assert_eq!(sell_body.len(), 20, "165/5 is a merchant and two dwords");
    assert_eq!(&sell_body[..4], &[165, 0, 5, 0]);
    assert_eq!(&sell_body[4..12], &merchant.to_le_bytes());
    assert_eq!(&sell_body[12..16], &instance.to_le_bytes());
    assert_eq!(&sell_body[16..20], &quantity.to_le_bytes());
}

#[test]
fn a_player_buys_a_stock_item_and_the_save_holds_the_new_wallet() {
    let fixture = VendorFixture::new(&fixture_root(), "t374-buy");
    let price = fixture.price();
    let mut gateway = connect(&fixture, fixture.state(price + 1_000, false));

    let list = decode_coin_merchant_list_165_10(&open_shop(&fixture, &mut gateway))
        .expect("the 165/10 window matches the shared client row reader");
    let entry = list
        .entries
        .iter()
        .find(|entry| entry.item_id == REPRESENTATIVE_ITEM as u32)
        .expect("the representative stock row is in the window");
    // The window shows the item definition's coin purchase price (client column `00cff140`
    // case 27); the row itself carries no price. The server value from stores.json, never a
    // client field, decides the debit asserted below.
    assert!(entry.can_buy, "the representative row is not buyable");

    let before = gateway.snapshot();
    let before_inventory = inventory_of(&gateway);
    assert_eq!(
        count_definition(&before_inventory, REPRESENTATIVE_ITEM),
        0,
        "fixture: the bought item is not owned yet"
    );
    assert_eq!(count_definition(&before_inventory, SEEDED_ITEM), 1);

    let replies = buy(&mut gateway, 101, REPRESENTATIVE_ITEM, 1);
    assert_eq!(buy_status(&replies), 1, "the buy was refused");
    let after = gateway.snapshot();
    let after_inventory = inventory_of(&gateway);
    assert_eq!(
        after_inventory.coins,
        before_inventory.coins - price,
        "the debit is not the stores.json purchase price"
    );
    assert_eq!(
        count_definition(&after_inventory, REPRESENTATIVE_ITEM),
        1,
        "the purchase did not grant exactly one item"
    );
    assert_eq!(
        count_definition(&after_inventory, SEEDED_ITEM),
        1,
        "the pre-existing stack did not survive the purchase"
    );
    assert_eq!(
        after.character, before.character,
        "a vendor purchase moved the character"
    );
    let (instance, count) = bought_instance(&after_inventory);
    assert_eq!(count, 1);
    assert_ne!(instance, 1, "the purchase aliased the seeded instance");
    assert_unique_instance_ids("buy", &after_inventory);

    // The authored stock is not decremented by a purchase: reopening the window lists the same
    // vendor state (there is no per-row stock counter in the production path).
    let relisted = decode_coin_merchant_list_165_10(&open_shop(&fixture, &mut gateway))
        .expect("the reopened 165/10 window matches the client reader");
    assert_eq!(relisted, list, "the vendor stock changed after a purchase");

    // The canonical save holds the same wallet and bag.
    let loaded = read_save("buy", &after);
    assert_eq!(loaded, after, "the save envelope lost the purchase");
    let saved_inventory = loaded
        .gameplay
        .as_ref()
        .expect("the save carries gameplay state")
        .inventory
        .clone();
    assert_eq!(saved_inventory.coins, after_inventory.coins);
    assert_eq!(
        count_definition(&saved_inventory, REPRESENTATIVE_ITEM),
        count_definition(&after_inventory, REPRESENTATIVE_ITEM)
    );
}

#[test]
fn the_purchase_survives_a_real_relog() {
    let fixture = VendorFixture::new(&fixture_root(), "t374-relog");
    let price = fixture.price();
    let mut gateway = connect(&fixture, fixture.state(price + 1_000, false));
    open_shop(&fixture, &mut gateway);
    assert_eq!(
        buy_status(&buy(&mut gateway, 201, REPRESENTATIVE_ITEM, 1)),
        1
    );

    let committed = gateway.snapshot();
    let loaded = read_save("relog", &committed);
    assert_eq!(loaded, committed, "the save envelope lost the purchase");
    let saved_inventory = loaded
        .gameplay
        .as_ref()
        .expect("the save carries gameplay state")
        .inventory
        .clone();
    assert_eq!(saved_inventory.coins, 1_000);
    assert_eq!(count_definition(&saved_inventory, REPRESENTATIVE_ITEM), 1);

    let mut relogged = reconnect(
        &fixture,
        loaded.character.clone(),
        loaded.gameplay.clone().expect("the save carries gameplay"),
    );
    assert_eq!(
        inventory_of(&relogged),
        saved_inventory,
        "the relog did not read the saved wallet and bag"
    );

    // An open shop is session state: the relog starts with none, and the buy is refused without
    // changing the restored character.
    let closed = relogged.snapshot();
    let replies = buy(&mut relogged, 202, REPRESENTATIVE_ITEM, 1);
    assert_eq!(replies.len(), 1, "closed shop answers one 66/44");
    assert_eq!(
        merchant_status(&replies[0]),
        0,
        "a relog kept the shop open"
    );
    assert_eq!(
        relogged.snapshot(),
        closed,
        "the closed-shop refusal changed state"
    );

    // A fresh 26/8 -> 26/10 window spends the saved wallet, not the fixture's entry value.
    open_shop(&fixture, &mut relogged);
    assert_eq!(
        buy_status(&buy(&mut relogged, 203, REPRESENTATIVE_ITEM, 1)),
        1,
        "a second buy after relog was refused"
    );
    assert_eq!(inventory_of(&relogged).coins, 1_000 - price);
    assert_eq!(
        count_definition(&inventory_of(&relogged), REPRESENTATIVE_ITEM),
        2,
        "the relog double-granted or lost the first item"
    );

    // The live balance (not the fixture entry balance) refuses the next buy.
    refused_buy(
        &mut relogged,
        "relog-poor",
        &vendor_buy_packet(204, REPRESENTATIVE_ITEM, 1),
    );
    assert_eq!(inventory_of(&relogged).coins, 1_000 - price);
    assert_eq!(
        count_definition(&inventory_of(&relogged), REPRESENTATIVE_ITEM),
        2
    );
}

#[test]
fn the_same_item_can_be_sold_once_through_165_5() {
    let fixture = VendorFixture::new(&fixture_root(), "t374-sell");
    let price = fixture.price();
    // F228 zeroes only free job-starter outfit rows; this stock row resells at its store value.
    let resale = fixture.sell_price_of(REPRESENTATIVE_ITEM);
    assert!(resale > 0);
    let mut gateway = connect(&fixture, fixture.state(price + 1_000, false));
    open_shop(&fixture, &mut gateway);
    assert_eq!(
        buy_status(&buy(&mut gateway, 301, REPRESENTATIVE_ITEM, 1)),
        1
    );

    let before = gateway.snapshot();
    let before_inventory = inventory_of(&gateway);
    let (instance, count) = bought_instance(&before_inventory);
    assert_eq!(count, 1);

    let replies = send(&mut gateway, &sell_packet(0, instance, 1));
    let done = completions(&replies);
    assert_eq!(done.len(), 1, "one 165/6 completion");
    assert_eq!(done[0].result, RESULT_SUCCESS);
    assert_eq!(done[0].kind, 2);
    assert_eq!(done[0].merchant, 0, "the native sell names the open shop");
    assert_eq!(done[0].definition, REPRESENTATIVE_ITEM);
    // The buy-back ledger entry the client reads: a successful one-unit sale leaves one unit
    // available (`00c71f30`'s last record dword, `this+13`).
    assert_eq!(
        done[0].remaining, 1,
        "the sale did not leave a buy-back entry for the sold unit"
    );
    assert_eq!((done[0].quantity, done[0].price), (1, resale));
    assert_ne!(
        done[0].transaction, 0,
        "the sale did not allocate a ledger transaction"
    );
    let after_sell = gateway.snapshot();
    let sold = inventory_of(&gateway);
    assert_eq!(
        sold.coins,
        before_inventory.coins + resale,
        "the sale did not pay the stores.json resale price"
    );
    assert_eq!(
        count_definition(&sold, REPRESENTATIVE_ITEM),
        0,
        "the sold item is still held"
    );
    assert!(
        sold.items.iter().all(|item| item.id != instance),
        "the sold instance is still in the bag"
    );
    assert!(
        sold.items
            .iter()
            .all(|item| item.count > 0 && item.count >= item.consumed_count + item.stored_count),
        "the sale left an invalid stack count"
    );
    assert_eq!(after_sell.character, before.character);

    // A replay finds no such owned instance: it pays nothing and changes neither state nor save.
    refused_sell(
        &mut gateway,
        "sell-replay",
        &sell_packet(0, instance, 1),
        coin_shop::RESULT_INVALID_ITEM,
    );

    // Interleaving: the second purchase and sale read the live wallet and a new instance, never
    // the fixture's entry snapshot.
    let live = inventory_of(&gateway);
    assert_eq!(
        buy_status(&buy(&mut gateway, 302, REPRESENTATIVE_ITEM, 1)),
        1
    );
    let (second, second_count) = bought_instance(&inventory_of(&gateway));
    assert_eq!(second_count, 1);
    assert_ne!(
        second, instance,
        "the second purchase reused the sold instance id"
    );
    let replies = send(&mut gateway, &sell_packet(0, second, 1));
    assert_eq!(completions(&replies)[0].result, RESULT_SUCCESS);
    let final_inventory = inventory_of(&gateway);
    assert_eq!(
        final_inventory.coins,
        live.coins - price + resale,
        "the live buy/sell interleaving did not apply deltas"
    );
    assert_eq!(
        count_definition(&final_inventory, REPRESENTATIVE_ITEM),
        0,
        "the second item was not sold"
    );

    // The vendor's authored stock is unaffected by either sale.
    let relisted = decode_coin_merchant_list_165_10(&open_shop(&fixture, &mut gateway))
        .expect("the reopened 165/10 window matches the client reader");
    assert!(
        relisted
            .entries
            .iter()
            .any(|entry| entry.item_id == REPRESENTATIVE_ITEM as u32),
        "a sale removed the vendor's authored stock row"
    );
}

#[test]
fn buy_and_sell_refusals_change_nothing() {
    let fixture = VendorFixture::new(&fixture_root(), "t374-refusals");
    let price = fixture.price();

    // Not enough coins: a distinct wallet, refused, then the shop tops itself up through a real
    // sale and the same buy lands.
    let mut poor = connect(&fixture, fixture.state(price - 1, false));
    open_shop(&fixture, &mut poor);
    refused_buy(
        &mut poor,
        "poor",
        &vendor_buy_packet(401, REPRESENTATIVE_ITEM, 1),
    );
    let sold = completions(&send(&mut poor, &sell_packet(0, 1, 1)));
    assert_eq!(
        sold[0].result, RESULT_SUCCESS,
        "the poor refusal closed the shop"
    );
    assert_eq!(inventory_of(&poor).coins, price - 1 + fixture.sell_price());
    assert_eq!(
        buy_status(&buy(&mut poor, 402, REPRESENTATIVE_ITEM, 1)),
        1,
        "the same open shop did not serve the topped-up buy"
    );
    assert_eq!(
        inventory_of(&poor).coins,
        price - 1 + fixture.sell_price() - price
    );

    // A full bag refuses the purchase whole; freeing one slot through the real 165/5 route lets
    // the same open shop buy.
    let mut full = connect(&fixture, fixture.state(price + 1_000, true));
    open_shop(&fixture, &mut full);
    assert_eq!(
        inventory_of(&full)
            .items
            .iter()
            .filter(|item| item.count > 0)
            .count(),
        MAX_ITEMS
    );
    refused_buy(
        &mut full,
        "full-bag",
        &vendor_buy_packet(403, REPRESENTATIVE_ITEM, 1),
    );
    let freed = completions(&send(&mut full, &sell_packet(0, 100_000, 1)));
    assert_eq!(
        freed[0].result, RESULT_SUCCESS,
        "the full-bag refusal closed the shop"
    );
    assert_eq!(
        buy_status(&buy(&mut full, 404, REPRESENTATIVE_ITEM, 1)),
        1,
        "the full-bag retry was refused"
    );
    let filled = inventory_of(&full);
    assert_eq!(filled.items.len(), MAX_ITEMS);
    assert_eq!(count_definition(&filled, REPRESENTATIVE_ITEM), 1);
    assert_eq!(filled.coins, price + 1_000 + fixture.sell_price() - price);

    // One well-funded, open shop serves every remaining refusal; the specific 165/6 codes prove
    // the coin-store admission checks ran, and the final sale proves the shop stayed usable.
    let mut gateway = connect(&fixture, fixture.state(price + 1_000, false));
    open_shop(&fixture, &mut gateway);
    refused_buy(
        &mut gateway,
        "unknown-item",
        &vendor_buy_packet(405, i32::MAX, 1),
    );
    refused_buy(
        &mut gateway,
        "unbounded-quantity",
        // The authored stock has no per-row count; the server's quantity bound is the real gate.
        &vendor_buy_packet(406, REPRESENTATIVE_ITEM, u32::MAX),
    );
    refused_sell(
        &mut gateway,
        "foreign-merchant",
        &sell_packet(REPRESENTATIVE_VENDOR + 1, 1, 1),
        coin_shop::RESULT_INVALID_MERCHANT,
    );
    refused_sell(
        &mut gateway,
        "unowned-instance",
        &sell_packet(0, 999_999, 1),
        coin_shop::RESULT_INVALID_ITEM,
    );
    refused_sell(
        &mut gateway,
        "over-owned-quantity",
        &sell_packet(0, 1, 2),
        coin_shop::RESULT_INVALID_QUANTITY,
    );
    let sold = completions(&send(&mut gateway, &sell_packet(0, 1, 1)));
    assert_eq!(
        sold[0].result, RESULT_SUCCESS,
        "a refusal consumed the open shop"
    );
    assert_eq!(sold[0].price, fixture.sell_price());
    assert_eq!(
        inventory_of(&gateway).coins,
        price + 1_000 + fixture.sell_price()
    );

    // Near the coin cap the sale credit cannot be added: the production gate refuses it whole,
    // keeps the item and requests no save (the wire coin field is i32).
    let cap = i32::MAX as u32;
    let resale = fixture.sell_price();
    let mut capped = connect(&fixture, fixture.state(cap - resale + 1, false));
    open_shop(&fixture, &mut capped);
    refused_sell(
        &mut capped,
        "coin-cap",
        &sell_packet(0, 1, 1),
        coin_shop::RESULT_SERVICE_UNAVAILABLE,
    );
    assert_eq!(inventory_of(&capped).coins, cap - resale + 1);
    assert_eq!(
        count_definition(&inventory_of(&capped), SEEDED_ITEM),
        1,
        "the refused coin-cap sale consumed the item"
    );

    // Out of range: the entry path is gated before a shop exists. A single (non-bundled) request
    // whose gameplay handler refuses is dropped by the gateway with no reply, and it must change
    // nothing.
    let mut far = fixture.character();
    far.position = [1_000.0, 0.0, 0.0];
    let mut far_gateway = reconnect(&fixture, far, fixture.state(price + 1_000, false));
    let far_before = far_gateway.snapshot();
    let refused = far_gateway
        .handle_at(&wrap(&interact(REPRESENTATIVE_VENDOR)), NOW)
        .expect("a single refused interaction is not a session fault");
    assert!(
        refused.replies.is_empty() && !refused.gameplay_changed,
        "the out-of-range interaction answered {refused:?}"
    );
    assert_eq!(
        far_gateway.snapshot(),
        far_before,
        "the out-of-range refusal changed the snapshot"
    );
    let replies = buy(&mut far_gateway, 407, REPRESENTATIVE_ITEM, 1);
    assert_eq!(replies.len(), 1);
    assert_eq!(
        merchant_status(&replies[0]),
        0,
        "a shop opened out of range"
    );
}

#[test]
fn the_round_trip_uses_no_dev_commands() {
    let fixture = VendorFixture::new(&fixture_root(), "t374-ordinary");
    let price = fixture.price();
    let mut gateway = connect(&fixture, fixture.state(price + 1_000, false));
    // The shared `connect_with` helper sets no role: this is the production default a loaded
    // session gets, so the round trip really runs as an ordinary player.
    assert_eq!(
        gateway.role(),
        AccountRole::Player,
        "a production session starts with a non-player role"
    );

    struct Flow<'a> {
        gateway: &'a mut Gateway,
        requests: Vec<Vec<u8>>,
        replies: Vec<Vec<u8>>,
    }
    impl Flow<'_> {
        fn request(&mut self, packet: Vec<u8>) -> Vec<Vec<u8>> {
            self.requests.push(packet.clone());
            let replies = send(self.gateway, &packet);
            self.replies.extend(replies.clone());
            replies
        }
    }
    let mut flow = Flow {
        gateway: &mut gateway,
        requests: Vec::new(),
        replies: Vec::new(),
    };
    flow.request(interact(REPRESENTATIVE_VENDOR));
    let shop = flow.request(select(REPRESENTATIVE_VENDOR, fixture.option()));
    assert!(
        shop.iter()
            .any(|packet| packet.starts_with(&[165, 0, 10, 0])),
        "the ordinary interaction did not open the coin shop"
    );
    assert_eq!(
        buy_status(&flow.request(vendor_buy_packet(501, REPRESENTATIVE_ITEM, 1))),
        1
    );
    let (instance, count) = bought_instance(&inventory_of(flow.gateway));
    assert_eq!(count, 1);
    let sold = flow.request(sell_packet(0, instance, 1));
    assert_eq!(completions(&sold)[0].result, RESULT_SUCCESS);

    let headers: Vec<[u8; 4]> = flow
        .requests
        .iter()
        .map(|packet| packet[..4].try_into().unwrap())
        .collect();
    assert_eq!(
        headers,
        vec![
            [26, 0, 8, 0],
            [26, 0, 10, 0],
            [66, 0, 43, 0],
            [165, 0, 5, 0],
        ],
        "the round trip sent a packet outside the ordinary interaction/buy/sell set"
    );
    assert!(
        flow.requests
            .iter()
            .all(|packet| packet[0] != 15 && !packet.windows(5).any(|window| window == b"realm")),
        "a chat or realm command entered the round trip"
    );
    assert!(
        flow.replies.iter().all(|packet| packet[0] != 15),
        "a chat/dev reply entered the ordinary round trip"
    );
    for expected in [[165u8, 0, 10, 0], [66, 0, 44, 0], [165, 0, 6, 0]] {
        assert!(
            flow.replies
                .iter()
                .any(|packet| packet.starts_with(&expected)),
            "the ordinary flow did not answer {expected:?}"
        );
    }
    assert_eq!(
        flow.gateway.role(),
        AccountRole::Player,
        "the ordinary round trip changed the session role"
    );

    // The vendor is spawned from the fixture content by the same visibility loader the world
    // entry uses; no admin spawn or realm command is needed.
    let visibility = NpcVisibility::load(fixture.content()).expect("the fixture NPC content loads");
    assert_eq!(
        visibility.content_key(REPRESENTATIVE_VENDOR),
        Some(REPRESENTATIVE_VENDOR)
    );
    assert!(
        visibility
            .teleport_targets(0)
            .iter()
            .any(|target| target.guid == REPRESENTATIVE_VENDOR),
        "the representative vendor is not in the zone-0 spawn list"
    );
}

#[test]
fn a_client_supplied_price_field_cannot_change_the_server_price() {
    let fixture = VendorFixture::new(&fixture_root(), "t374-forged");
    let price = fixture.price();
    let mut gateway = connect(&fixture, fixture.state(price + 1_000, false));
    open_shop(&fixture, &mut gateway);
    let before = inventory_of(&gateway);

    // Same 40-byte shape as the shared builder, but every field the server does not read
    // (the second initial dword, the context dwords and the second trailing dword) forges a
    // 1-coin price. Item, quantity and transaction stay the real fields.
    let forged = encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
        initial_dwords: [REPRESENTATIVE_ITEM as u32, 1],
        context_dwords: [1, 1, 1],
        context_bytes: Vec::new(),
        trailing_dwords: [1, 1, 601],
    })
    .expect("the forged 66/43 encodes");
    assert_eq!(forged.len(), 40);
    assert_ne!(
        forged,
        vendor_buy_packet(601, REPRESENTATIVE_ITEM, 1),
        "the forged price fields did not change the body"
    );

    let replies = send(&mut gateway, &forged);
    assert_eq!(
        buy_status(&replies),
        1,
        "the item/quantity fields did not drive a valid purchase"
    );
    let after = inventory_of(&gateway);
    assert_eq!(
        after.coins,
        before.coins - price,
        "the server used a client-supplied price"
    );
    assert_eq!(count_definition(&after, REPRESENTATIVE_ITEM), 1);
    assert_eq!(
        count_definition(&after, SEEDED_ITEM),
        1,
        "the forged request disturbed the existing bag"
    );
}

#[test]
fn two_players_at_the_same_vendor_keep_independent_wallets_and_shops() {
    let fixture = VendorFixture::new(&fixture_root(), "t374-two");
    let price = fixture.price();
    let first_character = fixture.character();
    let mut second_character = first_character.clone();
    second_character.guid = first_character.guid + 1;
    let mut first = connect(&fixture, fixture.state(price + 1_000, false));
    let mut second = reconnect(
        &fixture,
        second_character,
        fixture.state(price + 1_000, false),
    );
    assert_ne!(
        first.state().guid,
        second.state().guid,
        "the two gateways are the same character"
    );
    let first_list = decode_coin_merchant_list_165_10(&open_shop(&fixture, &mut first))
        .expect("first shop matches the client reader");
    let second_list = decode_coin_merchant_list_165_10(&open_shop(&fixture, &mut second))
        .expect("second shop matches the client reader");
    assert_eq!(
        first_list, second_list,
        "the same content priced the shops differently"
    );

    let second_before = second.snapshot();
    assert_eq!(buy_status(&buy(&mut first, 701, REPRESENTATIVE_ITEM, 1)), 1);
    assert_eq!(
        second.snapshot(),
        second_before,
        "one player's purchase changed the other player's session"
    );
    assert_eq!(inventory_of(&second).coins, price + 1_000);
    assert_eq!(
        count_definition(&inventory_of(&second), REPRESENTATIVE_ITEM),
        0
    );

    // The other player's already-open shop and own wallet still serve its own purchase.
    assert_eq!(
        buy_status(&buy(&mut second, 702, REPRESENTATIVE_ITEM, 1)),
        1
    );
    assert_eq!(inventory_of(&second).coins, price + 1_000 - price);
    assert_eq!(inventory_of(&first).coins, price + 1_000 - price);
    assert_eq!(
        count_definition(&inventory_of(&first), REPRESENTATIVE_ITEM),
        1
    );
    assert_eq!(
        count_definition(&inventory_of(&second), REPRESENTATIVE_ITEM),
        1
    );
    let (first_instance, _) = bought_instance(&inventory_of(&first));
    let (second_instance, _) = bought_instance(&inventory_of(&second));
    // Instance ids are per-character namespaces; each purchase still allocated a fresh id in its
    // own bag (never the seeded instance 1) and never introduced a duplicate there.
    assert_ne!(first_instance, 1);
    assert_ne!(second_instance, 1);
    assert_unique_instance_ids("first", &inventory_of(&first));
    assert_unique_instance_ids("second", &inventory_of(&second));
}
