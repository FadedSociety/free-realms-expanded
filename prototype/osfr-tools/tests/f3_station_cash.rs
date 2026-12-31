//! F3 (rc-0136): Station Cash for a new player, and the Station Cash displays in the world.
//!
//! - m-booster ("No sc to buy a scroll"): Station Cash is earned from activities, so a new
//!   character had none. The shipped earn table's `welcome_grant` pays once, at the first wallet
//!   read (66/10, sent on every world entry; reply 66/11 read by `00b3e120`), and never again.
//! - SC displays ("sellable sc mounts and pets aren't clickable to open the shop menu"): a click
//!   on a display (here the Gold-Tipped Dragon at the Seaside stables, a Legacy extra spawn with no
//!   NPC record) opens the Station Cash merchant window (66/42) on its Marketplace bundle, and the
//!   window's buy (66/43) is a paid Station Cash order.
//!
//! Driven through `Gameplay::handle_in_world` on the shipped content.
use osfr_tools::{
    character_store::CharacterState,
    gameplay::{Gameplay, GameplayState},
    inventory::InventoryItem,
    npc_interaction::{MerchantBuyRequestV2, decode_merchant_list_66_42, encode_merchant_buy_66_43},
    station_cash::{EarnTable, Wallet},
};
use std::path::PathBuf;

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/scratch.rs"]
mod scratch;
use scratch::Scratch;

/// The Gold-Tipped Dragon display at the Seaside stables (`npc_spawns_extra.json`, Legacy 1738).
const DRAGON_DISPLAY: u64 = 100_000_001_738;
const DRAGON_AT: [f32; 3] = [-586.6817, 19.42487, -1049.762];
/// The ride it shows (mounts.json Gold-Tipped Dragon, 12671; its Marketplace item).
const DRAGON_RIDE: i32 = 76_855;

fn shipped_grant() -> u32 {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content/sc_rewards.json");
    EarnTable::load(&path).unwrap().unwrap().welcome_grant
}

fn character(position: [f32; 3]) -> CharacterState {
    CharacterState {
        guid: 1,
        zone_id: 0,
        position,
        rotation: [0.0, 0.0, 1.0],
    }
}

fn game(scratch: &Scratch, saved: Option<GameplayState>) -> Gameplay {
    Gameplay::load(scratch.path(), saved).unwrap()
}

/// The Station Cash balance a 66/11 shows (`00b3e120`: status, a bool, then the balance).
fn balance(replies: &[Vec<u8>]) -> u32 {
    let wallet = replies
        .iter()
        .find(|reply| reply.starts_with(&[66, 0, 11, 0]))
        .expect("the wallet answer");
    u32::from_le_bytes(wallet[9..13].try_into().unwrap())
}

#[test]
fn a_new_character_is_welcomed_with_station_cash_once() {
    let grant = shipped_grant();
    assert!(grant > 0, "the shipped table pays a welcome grant");
    let scratch = Scratch::new("f3-welcome");
    let mut game = game(&scratch, None);
    let at = character([0.0; 3]);
    let first = game.handle_in_world(&[66, 0, 10, 0], &at, 1_000).unwrap();
    assert_eq!(balance(&first.replies), grant, "the first wallet read pays it");
    assert!(first.changed, "and the save keeps it");
    let again = game.handle_in_world(&[66, 0, 10, 0], &at, 2_000).unwrap();
    assert_eq!(balance(&again.replies), grant, "never twice");
    assert!(!again.changed);

    // Spent to nothing and relogged: still welcomed, so nothing is paid again.
    let mut saved = game.state();
    let wallet = saved.sc_wallet.take().expect("the welcomed wallet is saved");
    assert!(wallet.welcomed);
    saved.sc_wallet = Some(Wallet { balance: 0, ..wallet });
    let mut relog = self::game(&scratch, Some(saved));
    let read = relog.handle_in_world(&[66, 0, 10, 0], &at, 3_000).unwrap();
    assert_eq!(balance(&read.replies), 0);
    assert!(!read.changed);
}

#[test]
fn a_station_cash_display_opens_its_shop_and_sells_its_ride_for_station_cash() {
    // The released item tables (`data/release`), so the Marketplace lists its rides as it ships.
    let scratch = Scratch::new("f3-display");
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    for file in ["inventory.json", "item-table.json", "item-table-supplement.json"] {
        std::fs::copy(release.join(file), scratch.path().join(file)).unwrap();
    }
    let mut saved = game(&scratch, None).state();
    saved.sc_wallet = Some(Wallet { balance: 1_000, welcomed: true, ..Wallet::default() });
    let mut game = game(&scratch, Some(saved));
    let near = character([DRAGON_AT[0] + 2.0, DRAGON_AT[1], DRAGON_AT[2]]);
    game.initialize_world(&near, 500).unwrap();

    // Too far: nothing opens.
    let far = character([DRAGON_AT[0] + 40.0, DRAGON_AT[1], DRAGON_AT[2]]);
    let mut click = vec![26, 0, 8, 0];
    click.extend(DRAGON_DISPLAY.to_le_bytes());
    click.push(0);
    let refused = game.handle_in_world(&click, &far, 1_000).unwrap();
    assert!(!refused.replies.iter().any(|reply| reply.starts_with(&[66, 0, 42, 0])));

    let opened = game.handle_in_world(&click, &near, 1_100).unwrap();
    let window = opened
        .replies
        .iter()
        .find(|reply| reply.starts_with(&[66, 0, 42, 0]))
        .expect("the display opens the Station Cash window");
    let list = decode_merchant_list_66_42(window).unwrap();
    assert_eq!(list.initial_dword, u32::MAX, "no sale timer");
    let row = list
        .group
        .entries
        .iter()
        .find(|row| row.first_item_id as i32 == DRAGON_RIDE)
        .expect("the window sells the ride the display shows");
    assert!(row.can_buy);
    let merchant = u64::from(list.group.fields[3]) | (u64::from(list.group.fields[4]) << 32);
    assert_eq!(merchant, DRAGON_DISPLAY);

    let before = game.state();
    // Native 063713Z: the second word is quantity; Lua's final argument is rental.
    let context = [list.group.fields[3], list.group.fields[4], list.group.fields[0]];
    let request = MerchantBuyRequestV2 {
        initial_dwords: [row.item_id, 1],
        context_dwords: context,
        context_bytes: b"en_US".to_vec(),
        trailing_dwords: [0, 245, 77],
    };
    let elsewhere = CharacterState { zone_id: 1, ..near.clone() };
    for (buyer, bundle, count, stamp, rental, tint) in [
        (&far, row.item_id, 1, context[2], 0, 245),
        (&elsewhere, row.item_id, 1, context[2], 0, 245),
        (&near, 78, 1, context[2], 0, 0),
        (&near, row.item_id, 1, context[2] - 1, 0, 245),
        (&near, row.item_id, 0, context[2], 0, 245),
        (&near, row.item_id, 2, context[2], 0, 245),
        (&near, row.item_id, 1, context[2], 1, 245),
        (&near, row.item_id, 1, context[2], 0, 999),
    ] {
        let invalid = encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
            initial_dwords: [bundle, count],
            context_dwords: [context[0], context[1], stamp],
            trailing_dwords: [rental, tint, 77],
            ..request.clone()
        }).unwrap();
        let refused = game.handle_in_world(&invalid, buyer, 1_150).unwrap();
        assert!(!refused.changed);
        assert!(refused.replies.iter().any(|p| p.starts_with(&[66, 0, 44, 0]) && p[48] == 0));
        assert_eq!(game.state().sc_wallet, before.sc_wallet);
        assert_eq!(game.inventory_state(), &before.inventory);
    }
    let buy = encode_merchant_buy_66_43(&request).unwrap();
    let bought = game.handle_in_world(&buy, &near, 1_200).unwrap();
    let result = bought
        .replies
        .iter()
        .find(|reply| reply.starts_with(&[66, 0, 44, 0]))
        .expect("the window's own result");
    assert_eq!(u32::from_le_bytes(result[48..52].try_into().unwrap()), 1, "success");
    let after = game.state();
    let spent = before.sc_wallet.as_ref().unwrap().balance - after.sc_wallet.as_ref().unwrap().balance;
    assert!(spent > 0, "paid in Station Cash");
    assert_eq!(balance(&bought.replies), 1_000 - spent, "the window's balance follows");
    assert!(bought.changed);
    assert!(bought.replies.iter().any(|p| p.starts_with(&[66, 0, 4, 0, 77, 0, 0, 0, 1, 0, 0, 0])));
    let receipt = after.sc_wallet.as_ref().unwrap().orders.last().unwrap();
    assert_eq!((receipt.bundle_id, receipt.quantity, receipt.tint, receipt.total), (row.item_id, 1, 245, spent));
    assert!(after.inventory.items.iter().any(|i| i.definition_id == DRAGON_RIDE && i.tint == 245 && i.count == 1));
    assert!(!game.handle_in_world(&buy, &near, 1_300).unwrap().changed);
    assert_eq!(game.state().sc_wallet, after.sc_wallet);
    assert_eq!(game.inventory_state(), &after.inventory);
}

/// The Camp Chatty Banner (release item table): an ordinary item won since login.
const BANNER: i32 = 14_299;

#[test]
fn world_props_never_open_a_shop_just_because_a_bundle_shares_their_name() {
    let scratch = release_scratch("sc-world-props");
    let mut game = logged_in(&scratch, None);
    let chest = 100_000_430_017;
    let summit = character([201.27, 151.44, 131.36]);
    game.initialize_world(&summit, 500).unwrap();
    for (now, guid) in [(1000, chest), (2000, chest), (3000, 100_000_001_629), (4000, 100_000_003_334)] {
        let at = character(game.npc_table().unwrap().actor_position(guid).unwrap());
        let result = game.handle_in_world(&interact(guid), &at, now).unwrap();
        assert!(!result.replies.iter().any(|p| p.starts_with(&[66, 0, 42, 0])), "{guid}");
        assert_eq!(game.inventory_state().coins, 200, "one daily prize; no sale at {guid}");
    }
    let saved = game.state();
    let mut rejoined = self::game(&scratch, Some(saved));
    rejoined.initialize_world(&summit, 5_000).unwrap();
    let replay = rejoined.handle_in_world(&interact(chest), &summit, 6_000).unwrap();
    assert!(!replay.changed);
    assert_eq!(rejoined.inventory_state().coins, 200);
}

#[test]
fn stables_and_vehicle_displays_show_only_the_matching_ride() {
    let scratch = release_scratch("sc-variants");
    let mut game = logged_in(&scratch, None);
    for (key, item) in [
        (1736, 14288), (1739, 76768), (1740, 38799), (2268, 76855),
        (4661, 76853), (4662, 76859), (4663, 76856), (33323, 17197),
        (4770, 78397), (4772, 78332), (4773, 78396), (4774, 78394),
        (33450, 78395), (33322, 76859), (33324, 76875), (33329, 76873),
        (33564, 76855), (33565, 76853), (33566, 76853), (33569, 76859), (33570, 76855),
    ] {
        let actor = 100_000_000_000 + key;
        let mut at = character(game.npc_table().unwrap().actor_position(actor).unwrap());
        at.zone_id = 1;
        let far = game.handle_in_world(&interact(actor), &at, actor).unwrap();
        assert!(!far.replies.iter().any(|p| p.starts_with(&[66, 0, 42, 0])));
        at.zone_id = 0;
        let shown = game.handle_in_world(&interact(actor), &at, actor + 1).unwrap();
        let packet = shown.replies.iter().find(|p| p.starts_with(&[66, 0, 42, 0]))
            .unwrap_or_else(|| panic!("missing shop {actor}"));
        let entries = decode_merchant_list_66_42(packet).unwrap().group.entries;
        assert_eq!(entries.len(), 1, "{actor}");
        assert_eq!(entries[0].first_item_id, item, "{actor}");
        assert!(!shown.changed);
    }
}
/// A scratch content folder with the released item tables, so every item below is defined.
#[test]
fn five_distinct_combiner_rides_earn_one_free_mech_without_consuming_the_parts() {
    use osfr_tools::progression_extras::{AchievementBindings, ProgressionExtras, claim_request};
    const GOAL: &str = "wiki:achievement:259:united-we-stand";
    const MECH: i32 = 78398;
    let scratch = release_scratch("sc-united");
    let bindings = AchievementBindings::load(scratch.path()).unwrap();
    let claim = bindings.claim_bindings().iter().find(|row| row.achievement_key == GOAL).unwrap();
    let mut buyer = logged_in(&scratch, Some(Wallet {
        balance: 2_000, welcomed: true, ..Wallet::default()
    }));
    let mut at = character(buyer.npc_table().unwrap().actor_position(100_000_004_770).unwrap());
    buyer.initialize_world(&at, 500).unwrap();
    let parts = [(4770, 78397), (4773, 78396), (4772, 78332), (4774, 78394), (33450, 78395)];
    for (index, (key, item)) in parts.into_iter().enumerate() {
        let actor = 100_000_000_000 + key;
        let now = 1000 + 500 * index as u64;
        at.position = buyer.npc_table().unwrap().actor_position(actor).unwrap();
        let list = buyer.handle_in_world(&interact(actor), &at, now).unwrap();
        let window = list.replies.iter().find(|p| p.starts_with(&[66, 0, 42, 0])).unwrap();
        let row = &decode_merchant_list_66_42(window).unwrap().group.entries[0];
        assert_eq!(row.first_item_id, item as u32);
        let buy = encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
            initial_dwords: [row.item_id, 1],
            context_dwords: [actor as u32, (actor >> 32) as u32, now as u32],
            context_bytes: b"en_US".to_vec(),
            trailing_dwords: [0, 0, 77 + index as u32],
        }).unwrap();
        buyer.handle_in_world(&buy, &at, now + 100).unwrap();
        assert!(owns(&buyer, item));
        let ledger = ProgressionExtras::load(buyer.state().progression_extras).unwrap();
        assert_eq!(ledger.achievement_state_ref().completed.contains(GOAL), index == 4);
        assert!(!owns(&buyer, MECH));
        if index == 3 {
            let early = claim_request(44, &[claim.claim_id]).unwrap();
            buyer.handle_in_world(&early, &at, now + 200).unwrap();
            assert!(!owns(&buyer, MECH));
        }
    }
    let mut returned = game(&scratch, Some(buyer.state()));
    returned.initialize_world(&at, 5000).unwrap();
    let wallet = returned.state().sc_wallet.unwrap().balance;
    let redeem = claim_request(45, &[claim.claim_id]).unwrap();
    returned.handle_in_world(&redeem, &at, 5100).unwrap();
    assert!(owns(&returned, MECH));
    for (_, item) in parts {
        assert!(owns(&returned, item), "component {item} was consumed");
    }
    let mut again = game(&scratch, Some(returned.state()));
    again.initialize_world(&at, 6000).unwrap();
    again.handle_in_world(&claim_request(46, &[claim.claim_id]).unwrap(), &at, 6100).unwrap();
    assert_eq!(again.state().sc_wallet.unwrap().balance, wallet);
    assert_eq!(again.inventory_state().items.iter().filter(|q| q.definition_id == MECH)
        .map(|q| q.count).sum::<u32>(), 1);
}
fn release_scratch(tag: &str) -> Scratch {
    let scratch = Scratch::new(tag);
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    for file in ["inventory.json", "item-table.json", "item-table-supplement.json"] {
        std::fs::copy(release.join(file), scratch.path().join(file)).unwrap();
    }
    scratch
}

/// A character that logged in with 100 coins and `wallet`.
fn logged_in(scratch: &Scratch, wallet: Option<Wallet>) -> Gameplay {
    let mut saved = game(scratch, None).state();
    saved.inventory.coins = 100;
    saved.sc_wallet = wallet;
    game(scratch, Some(saved))
}

/// Since login, a settled trade (no shop involved): 75 coins spent and the banner gained.
fn trade_since_login(game: &mut Gameplay) {
    let mut after = game.inventory_state().clone();
    let last = after.items.iter().map(|row| i64::from(row.id)).max().unwrap_or(0);
    let id = last.max(after.next_instance_id.unwrap_or(1) - 1) + 1;
    after.coins = 25;
    after.items.push(InventoryItem {
        definition_id: BANNER,
        tint: 0,
        id: i32::try_from(id).unwrap(),
        count: 1,
        consumed_count: 0,
        stored_count: 0,
        last_cast_time: 0,
        rental: None,
        ability_count: 0,
        activate_enabled: false,
    });
    after.next_instance_id = Some(id + 1);
    game.adopt_trade_inventory(after).unwrap();
}

fn owns(game: &Gameplay, item: i32) -> bool {
    game.inventory_state().items.iter().any(|row| row.definition_id == item)
}

#[path = "common/gateway_packets.rs"]
mod gateway_packets;
use gateway_packets::{interact, select};

const STOPS: [u64; 6] = [
    9_500_000_569, 9_500_000_739, 9_500_000_113, 9_500_000_014, 9_500_000_376, 9_500_000_811,
];

fn confirm(replies: &[Vec<u8>], tracking: u32, price: u32) {
    let mut orders = replies.iter().filter(|p| p.starts_with(&[66, 0, 4, 0]));
    let receipt = orders.next().expect("the pending merchant purchase must resolve");
    assert_eq!(&receipt[4..8], &tracking.to_le_bytes());
    assert_eq!(&receipt[8..12], &1u32.to_le_bytes());
    assert_eq!(&receipt[receipt.len() - 4..], &price.to_le_bytes());
    assert!(orders.next().is_none());
    assert_eq!(replies.iter().filter(|p| p.starts_with(&[66, 0, 11, 0])).count(), 1);
}

fn display_buy(actor: u64, stamp: u32, bundle: u32, tracking: u32) -> Vec<u8> {
    encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
        initial_dwords: [bundle, 1],
        context_dwords: [actor as u32, (actor >> 32) as u32, stamp],
        context_bytes: b"en_US".to_vec(), trailing_dwords: [0, 0, tracking],
    }).unwrap()
}

fn visit_shop(game: &mut Gameplay, at: &CharacterState, actor: u64, now: u64)
    -> osfr_tools::npc_interaction::MerchantListV2
{
    let opened = game.handle_in_world(&interact(actor), at, now).unwrap();
    assert!(!opened.changed);
    assert!(!opened.replies.iter().any(|p| p.starts_with(&[165, 0, 10, 0])));
    let window = opened.replies.iter().find(|p| p.starts_with(&[66, 0, 42, 0])).unwrap();
    let list = decode_merchant_list_66_42(window).unwrap();
    assert_eq!(u64::from(list.group.fields[3]) | (u64::from(list.group.fields[4]) << 32), actor);
    list
}

#[test]
fn merchant_definitions_survive_the_native_wallet_refresh_without_extending_buy_authority() {
    let scratch = release_scratch("cragara-refresh");
    let mut buyer = logged_in(&scratch, Some(Wallet { balance: 500, welcomed: true, ..Wallet::default() }));
    buyer.set_event_clock(Some(0));
    buyer.tick(&character([0.; 3]), 1_000).unwrap();
    let at = character(buyer.npc_table().unwrap().actor_position(STOPS[0]).unwrap());
    let startup = buyer.marketplace_startup_packets();
    let list = visit_shop(&mut buyer, &at, STOPS[0], 1_100);
    let refresh = buyer.handle_in_world(&[66, 0, 10, 0], &at, 1_101).unwrap();
    for packets in [&startup, &refresh.replies] {
        let packet = |op| packets.iter().find(|p| p.starts_with(&[66, 0, op, 0])).unwrap();
        let key = |id: u32| (u64::from(id) * 0x1_0000_0001).to_le_bytes();
        let merchant = key(10001);
        assert!(packet(6).windows(8).any(|w| w == merchant));
        let store = packet(5);
        for card in &list.group.entries {
            let entry = key(card.item_id);
            let start = store.windows(8).position(|w| w == entry).expect("missing merchant definition");
            assert_eq!(&store[start+8..start+12], &card.name_id.to_le_bytes());
        }
        let lamp = key(50091);
        let next = store.windows(8).position(|w| w == lamp).unwrap();
        // Tail of Cat Ears, the previous record: 45 member, 0 sale, merchant-only.
        assert_eq!(&store[next-18..next-8], &[45, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
    }
    let lamp = display_buy(STOPS[0], list.group.fields[0], 50091, 1);
    assert!(!buyer.handle_in_world(&lamp, &at, 1_102).unwrap().changed);
    assert_eq!(buyer.state().sc_wallet.unwrap().balance, 500);
}

#[test]
fn cragara_film_order_prices_and_grants_use_the_bundle_not_its_number_as_an_item() {
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};
    let scratch = release_scratch("cragara");
    let mut session = logged_in(&scratch, Some(Wallet { balance: 2_000, welcomed: true, ..Wallet::default() }));
    session.set_event_clock(Some(2_221_000));
    session.tick(&character([0.; 3]), 1_000).unwrap();
    let at = character(session.npc_table().unwrap().actor_position(STOPS[0]).unwrap());
    let cards = [
        (50124, 24052, 10, 225, 202), (50111, 76733, 13, 50, 45),
        (50051, 67888, 5, 350, 315), (50014, 76740, 35, 50, 45), (50002, 22926, 49, 50, 45),
    ];
    for member in [false, true] {
        let mut buyer = session.clone();
        buyer.set_game_rules(GameRuleSet::new(MembershipState::new(member, None), RulePolicy::default()));
        let window = visit_shop(&mut buyer, &at, STOPS[0], 1_100);
        assert_eq!(window.initial_dword, 4_979);
        assert_eq!(window.group.entries.len(), cards.len());
        let mut left = 2_000;
        for (row, (bundle, item, count, price, discounted)) in window.group.entries.iter().zip(cards) {
            assert_eq!((row.item_id, row.first_item_id, row.quantity_available), (bundle, item, count));
            assert!(row.can_buy && !row.members_only && row.icon_id > 0);
            if item == 22926 {
                assert_eq!((row.icon_id, row.tint_value), (7628, 235));
            }
            let p = buyer.inventory_state().coins;
            let mut buy = display_buy(STOPS[0], window.group.fields[0], bundle, bundle);
            if item == 22926 && member {
                let mut request = osfr_tools::npc_interaction::decode_merchant_buy_66_43(&buy).unwrap();
                request.trailing_dwords[1] = row.tint_value;
                buy = encode_merchant_buy_66_43(&request).unwrap();
            }
            let transaction = buyer.handle_in_world(&buy, &at, 1_200).unwrap();
            assert!(transaction.changed, "failed bundle {bundle}");
            let charged = if member { discounted } else { price };
            confirm(&transaction.replies, bundle, charged);
            left -= charged;
            assert_eq!(balance(&transaction.replies), left);
            assert_eq!(buyer.inventory_state().coins, p);
            if item == 24052 {
                let pets = buyer.pets_document().unwrap();
                assert_eq!(pets["pets"].as_array().unwrap().iter()
                    .filter(|pet| pet["adoption_item_definition_id"] == item).count(), 1);
            } else {
                assert!(owns(&buyer, item as i32));
            }
            if item == 22926 {
                let expected = if member { 235 } else { 228 };
                assert!(buyer.inventory_state().items.iter().any(|i| i.definition_id == 22926 && i.tint == expected));
            }
            assert!(!owns(&buyer, bundle as i32));
            assert!(!buyer.handle_in_world(&buy, &at, 1_201).unwrap().changed);
            assert_eq!(buyer.state().sc_wallet.unwrap().balance, left);
        }
        let again = visit_shop(&mut buyer, &at, STOPS[0], 1_300);
        for (row, original) in again.group.entries.iter().zip(cards) {
            assert_eq!(row.quantity_available, original.2 - 1, "replay consumed stock");
        }
    }
}

#[test]
fn cragara_rejects_expired_distant_and_wrong_currency_orders_and_exhausts_stock() {
    let scratch = release_scratch("cragara-stock");
    let mut buyer = logged_in(&scratch, Some(Wallet { balance: 3_000, welcomed: true, ..Wallet::default() }));
    let id = STOPS[0];
    buyer.set_event_clock(Some(7_199_999));
    buyer.tick(&character([0.; 3]), 1_000).unwrap();
    let at = character(buyer.npc_table().unwrap().actor_position(id).unwrap());
    let window = visit_shop(&mut buyer, &at, id, 1_100);
    assert_eq!(window.initial_dword, 1);
    let mut coin = vec![165, 0, 4, 0];
    coin.extend(id.to_le_bytes());
    for value in [window.group.fields[0], 76733, 0, 1] { coin.extend(value.to_le_bytes()); }
    let visit_buy = |bundle, tracking| display_buy(id, window.group.fields[0], bundle, tracking);
    let purchase = visit_buy(50111, 1);
    let mut wrong_tint = osfr_tools::npc_interaction::decode_merchant_buy_66_43(&visit_buy(50002, 3)).unwrap();
    // 232 is valid for ordinary Marketplace Cat Ears, but not in the merchant's group 13.
    wrong_tint.trailing_dwords[1] = 232;
    let mut preview = gateway_packets::marketplace_order(5, 50111, 1, "0");
    preview[2] = 1;
    let content = gateway_packets::marketplace_content(&[(1, 50111, &[78]), (1, 50091, &[76719])]);
    let lookup = buyer.handle_in_world(&content, &at, 1_150).unwrap();
    let batch = lookup.replies.iter().find(|p| p.starts_with(&[35, 0, 37, 0])).unwrap();
    let (count, records) = gateway_packets::definition_batch(batch);
    assert_eq!(count, 2);
    // 35/37 sorts by item ID, not request order. Ignore the injected item 78.
    let inventory = osfr_tools::inventory::Inventory::load(scratch.path(), None).unwrap();
    let turban = records.strip_prefix(inventory.definition_record(76719).unwrap()).unwrap();
    assert_eq!(turban, inventory.definition_record(76733).unwrap());
    assert!(lookup.replies.contains(&osfr_tools::station_cash::content_response_packet(&[(1, 50091), (1, 50111)])));
    let far = character([0.; 3]);
    let initial = buyer.state();
    let no_preview = buyer.handle_in_world(&preview, &at, 1_160).unwrap();
    let quote = no_preview.replies.iter().find(|p| p.starts_with(&[66, 0, 2, 0])).unwrap();
    assert_ne!(&quote[8..12], &1u32.to_le_bytes());
    for (packet, who) in [(&coin, &at), (&encode_merchant_buy_66_43(&wrong_tint).unwrap(), &at), (&purchase, &far), (&visit_buy(4113, 2), &at),
        (&visit_buy(76733, 3), &at), (&gateway_packets::marketplace_order(4, 50111, 1, "0"), &at)] {
        let no = buyer.handle_in_world(packet, who, 1_200).unwrap();
        assert!(!no.changed);
        assert_eq!(buyer.inventory_state(), &initial.inventory);
        assert_eq!(buyer.state().sc_wallet, initial.sc_wallet);
    }
    let mut control = buyer.clone();
    assert!(control.handle_in_world(&purchase, &at, 1_300).unwrap().changed);
    for t in 1..=5 {
        assert!(buyer.handle_in_world(&visit_buy(50051, 100 + t), &at, 1_400).unwrap().changed);
    }
    let spent = buyer.state();
    let sold = visit_shop(&mut buyer, &at, id, 1_500);
    let row = sold.group.entries.iter().find(|row| row.item_id == 50051).unwrap();
    assert_eq!((row.can_buy, row.quantity_available), (false, 0));
    let buy_again = |bundle, tracking| display_buy(id, sold.group.fields[0], bundle, tracking);
    assert!(!buyer.handle_in_world(&buy_again(50051, 106), &at, 1_600).unwrap().changed);
    assert!(!buyer.handle_in_world(&purchase, &at, 1_601).unwrap().changed, "stale stamp");
    let purchase = buy_again(50111, 1);
    for clock in [7_200_000, 10_800_000, 9 * 10_800_000] {
        buyer.set_event_clock(Some(clock));
        assert!(!buyer.handle_in_world(&purchase, &at, 1_700).unwrap().changed);
        assert_eq!(buyer.state().sc_wallet, spent.sc_wallet);
        assert_eq!(buyer.inventory_state(), &spent.inventory);
    }
    buyer.set_event_clock(Some(7_200_000));
    let closed = buyer.tick(&at, 3_000).unwrap();
    assert!(closed.replies.iter().any(|p| p == &[66, 0, 46, 0]));
    assert!(STOPS.iter().all(|&actor| buyer.npc_table().unwrap().actor_position(actor).is_none()));
    assert!(!buyer.handle_in_world(&purchase, &at, 3_100).unwrap().changed);
}

fn kart_buyer(tag: &str) -> (Scratch, Gameplay) {
    let scratch = release_scratch(tag);
    // KartGateway loads from the character's content directory, not the bundled NPC fallback.
    let content = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content");
    for file in ["kart_entry.json", "vehicles.json", "kart_garage.json"] {
        std::fs::copy(content.join(file), scratch.path().join(file)).unwrap();
    }
    let buyer = logged_in(&scratch, Some(Wallet { balance: 1_000, welcomed: true, ..Default::default() }));
    (scratch, buyer)
}

fn refuse_kart_order(buyer: &mut Gameplay, tracking: u32, bundle: u32) {
    let before = buyer.state();
    let mut order = gateway_packets::marketplace_order(tracking, bundle, 1, "0");
    order[2] = 1;
    let preview = buyer.handle_in_world(&order, &character([0.; 3]), 950).unwrap();
    let quote = preview.replies.iter().find(|p| p.starts_with(&[66, 0, 2, 0])).unwrap();
    assert_eq!(&quote[8..12], &osfr_tools::station_cash::ORDER_FAILURE.to_le_bytes());
    assert_eq!(&quote[16..20], &0u32.to_le_bytes());
    order[2] = 3;
    let refused = buyer.handle_in_world(&order, &character([0.; 3]), 1_000).unwrap();
    assert_eq!(gateway_packets::order_result(&refused.replies), osfr_tools::station_cash::ORDER_FAILURE);
    assert!(!refused.changed);
    let after = buyer.state();
    assert_eq!(after.sc_wallet, before.sc_wallet);
    assert_eq!(after.inventory, before.inventory);
    assert_eq!(after.kart_entry.unwrap().loadouts, before.kart_entry.unwrap().loadouts);
}

#[test]
fn station_cash_race_and_derby_karts_charge_once_and_keep_their_fitted_kits_on_relog() {
    let (scratch, mut buyer) = kart_buyer("sc-karts");
    let mut saved = buyer.state();
    npc_quest_chain::fill_inventory_to(&mut saved, 100);
    buyer.adopt_trade_inventory(saved.inventory).unwrap();
    let at = character([0.; 3]);
    // Arrow Runner and Cutlass Wrecker: the derby's fourth part fits slot 5, not slot 3.
    let race = [(0, 60974), (1, 61020), (2, 61032), (3, 61044), (4, 61056), (5, 61068)];
    let derby = [(0, 60663), (1, 60928), (2, 60929), (5, 60930)];
    let mut remaining = 1_000;
    for (kind, bundle, item, price, kit) in [
        (1, 911623, 61000, 100u32, &race[..]),
        (2, 911600, 56986, 175u32, &derby[..]),
    ] {
        let mut order = gateway_packets::marketplace_order(kind, bundle, 1, "0");
        order[2] = 1; // 66/1 previews the same order.
        let preview = buyer.handle_in_world(&order, &at, 100 * u64::from(kind)).unwrap();
        assert!(!preview.changed);
        let quote = preview.replies.iter().find(|p| p.starts_with(&[66, 0, 2, 0])).unwrap();
        assert_eq!(&quote[8..12], &1u32.to_le_bytes());
        assert_eq!(&quote[16..20], &price.to_le_bytes());

        order[2] = 3;
        let stacks = buyer.inventory_state().bag_stacks();
        let paid = buyer.handle_in_world(&order, &at, 100 * u64::from(kind) + 1).unwrap();
        assert!(paid.changed);
        confirm(&paid.replies, kind, price);
        remaining -= price;
        assert_eq!(balance(&paid.replies), remaining);
        assert!(paid.replies.iter().any(|p| p.starts_with(&[137, 0, 3])), "garage refresh");
        assert!(owns(&buyer, item) && !owns(&buyer, bundle as i32));
        let saved = buyer.state();
        let wallet = saved.sc_wallet.unwrap();
        assert_eq!((wallet.balance, wallet.orders.len()), (remaining, kind as usize));
        let receipt = wallet.orders.last().unwrap();
        assert_eq!((receipt.bundle_id, receipt.quantity, receipt.total), (bundle, 1, price));
        assert_eq!(saved.inventory.coins, 100);
        assert_eq!(saved.inventory.bag_stacks(), stacks + 1 + kit.len());
        let loadouts = saved.kart_entry.unwrap().loadouts;
        let car = loadouts.chosen(kind).expect("the first car of its type is selected");
        assert_eq!(car.item, item);
        assert_eq!(car.slots.iter().filter(|&&id| id != 0).count(), kit.len());
        for &(slot, part) in kit {
            assert!(saved.inventory.items.iter().any(|row| {
                row.id as u32 == car.slots[slot] && row.definition_id == part && row.count == 1
            }), "vehicle {item}, slot {slot} must hold part {part}");
        }
    }

    let paid = buyer.state();
    let mut again = game(&scratch, Some(paid.clone()));
    let restored = again.state();
    assert_eq!(restored.inventory, paid.inventory);
    assert_eq!(restored.sc_wallet, paid.sc_wallet);
    assert_eq!(restored.kart_entry.unwrap().loadouts, paid.kart_entry.unwrap().loadouts);
    refuse_kart_order(&mut again, 1, 911623); // replay
    refuse_kart_order(&mut again, 3, 911623); // fresh tracking IDs, same cars
    refuse_kart_order(&mut again, 4, 911600);
}

#[test]
fn kart_parts_are_independent_of_ownership_but_a_car_needs_a_working_garage() {
    let scratch = release_scratch("sc-parts");
    let mut buyer = logged_in(&scratch, Some(Wallet { balance: 1_000, welcomed: true, ..Default::default() }));
    let at = character([0.; 3]);
    let order = gateway_packets::marketplace_order(1, 911623, 1, "0");
    let refused = buyer.handle_in_world(&order, &at, 100).unwrap();
    assert_eq!(gateway_packets::order_result(&refused.replies), osfr_tools::station_cash::ORDER_FAILURE);
    assert!(!refused.changed && !owns(&buyer, 61000));
    for (tracking, bundle, item, price) in [(2, 911589, 59610, 68), (3, 911662, 9274, 11)] {
        let order = gateway_packets::marketplace_order(tracking, bundle, 1, "0");
        let paid = buyer.handle_in_world(&order, &at, 100 * u64::from(tracking)).unwrap();
        confirm(&paid.replies, tracking, price);
        assert!(owns(&buyer, item) && !owns(&buyer, bundle as i32));
    }
    assert_eq!(buyer.state().sc_wallet.unwrap().balance, 921);
}

#[test]
fn station_cash_karts_require_an_unowned_car_and_room_for_the_whole_kit() {
    use osfr_tools::inventory::{Inventory, MAX_ITEMS};
    let (scratch, mut buyer) = kart_buyer("sc-kart-refusals");
    let mut bag = Inventory::load(scratch.path(), Some(buyer.inventory_state().clone())).unwrap();
    // Splash Zipper acquired outside the store since login: no SC receipt or loadout yet.
    bag.grant(0, 61006, 1).unwrap();
    buyer.adopt_trade_inventory(bag.state().clone()).unwrap();
    refuse_kart_order(&mut buyer, 1, 911615);

    // Four free records fit the Cutlass itself, but not the car plus its four parts.
    let mut saved = buyer.state();
    npc_quest_chain::fill_inventory_to(&mut saved, MAX_ITEMS - 4);
    buyer.adopt_trade_inventory(saved.inventory).unwrap();
    refuse_kart_order(&mut buyer, 2, 911600);
}

#[path = "common/style_card_fixture.rs"]
#[allow(dead_code)]
mod style;

#[test]
fn style_checkout_checks_the_real_card_before_payment_and_spends_one_on_use() {
    let scratch = release_scratch("premium-cards");
    let mut buyer = logged_in(&scratch, Some(Wallet { balance: 26, welcomed: true, ..Default::default() }));
    let at = character([0.; 3]);
    let order = |id| gateway_packets::marketplace_order(id, id, 1, "0");
    let paint = order(911540); // Blue Mask, not its local marketing shell
    let look = style::girl();
    buyer.apply_identity(&look).unwrap();
    assert!(!buyer.handle_in_world(&paint, &at, 100).unwrap().changed, "no mappings");
    buyer.set_style_tables(Some(style::tables()));
    for (id, card) in [(911500, 68991), (911506, 68997), (911535, 69026)] {
        let try_on = buyer.handle_in_world(&style::request(11, card), &at, 150).unwrap();
        assert!(try_on.replies.is_empty());
        assert!(!buyer.handle_in_world(&order(id), &at, 200).unwrap().changed);
        assert!(!owns(&buyer, card));
    }
    assert_eq!(buyer.state().sc_wallet.unwrap().balance, 26);
    let preview = buyer.handle_in_world(&style::request(11, 69031), &at, 250).unwrap();
    assert!(preview.replies.iter().any(|p| p.starts_with(&[35, 0, 39, 0])));
    assert!(!preview.changed && !owns(&buyer, 69031));
    let paid = buyer.handle_in_world(&paint, &at, 300).unwrap();
    confirm(&paid.replies, 911540, 13);
    assert_eq!(balance(&paid.replies), 13);
    let count = |buyer: &Gameplay| buyer.inventory_state().items.iter()
        .filter(|i| i.definition_id == 69031).map(|i| i.count).sum::<u32>();
    assert_eq!(count(&buyer), 2);
    assert!(!owns(&buyer, 911540));
    assert_eq!(buyer.inventory_state().coins, 100);
    assert!(buyer.handle_in_world(&style::request(12, 69031), &at, 400).unwrap().changed);
    assert_eq!(count(&buyer), 1);
    let mut again = game(&scratch, Some(buyer.state()));
    again.set_style_tables(Some(style::tables()));
    again.apply_identity(&look).unwrap();
    assert_eq!(again.look().unwrap().face_paint, "bluemask");
    assert!(!again.handle_in_world(&paint, &at, 500).unwrap().changed);
    assert_eq!(count(&again), 1);
    assert_eq!(again.state().sc_wallet.unwrap().balance, 13);
}

#[path = "common/adventurer.rs"]
mod adventurer;

#[test]
fn edwins_paintings_use_his_open_window_and_real_grants_not_the_merchant_bundle_ids() {
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};
    const EDWIN: u64 = 9_500_000_473;
    let scratch = release_scratch("painting-merchant");
    let mut visitor = logged_in(&scratch, Some(Wallet { balance: 3000, welcomed: true, ..Default::default() }));
    visitor.set_event_clock(Some(7_200_000)); // Cragara is gone; Edwin is still here.
    visitor.tick(&character([0.; 3]), 10).unwrap();
    let at = character(visitor.npc_table().unwrap().actor_position(EDWIN).unwrap());
    let far = character([at.position[0] + 30., at.position[1], at.position[2]]);
    let missed = visitor.handle_in_world(&interact(EDWIN), &far, 100).unwrap();
    assert!(!missed.replies.iter().any(|p| p.starts_with(&[66, 0, 42, 0])));
    let ids: Vec<_> = (5742..=5771).rev().filter(|id| *id != 5753).collect();
    for (member, price) in [(false, 99), (true, 89)] {
        let mut game = visitor.clone();
        game.set_game_rules(GameRuleSet::new(MembershipState::new(member, None), RulePolicy::default()));
        let list = visit_shop(&mut game, &at, EDWIN, 200);
        assert_eq!(list.initial_dword, u32::MAX);
        assert!(list.group.entries.iter().map(|e| e.item_id).eq(ids.iter().copied()));
        let stamp = list.group.fields[0];
        for (request, pos) in [
            (display_buy(EDWIN, stamp, 5742, 1), &far),
            (display_buy(EDWIN, stamp + 1, 5742, 2), &at),
            (display_buy(EDWIN, stamp, 50079, 3), &at), // same painting, different merchant
            (display_buy(EDWIN, stamp, 5753, 4), &at), // Soaring Eagle isn't in his inventory
            (gateway_packets::marketplace_order(5, 5742, 1, "0"), &at),
        ] {
            assert!(!game.handle_in_world(&request, pos, 250).unwrap().changed);
        }
        let mut left = 3000;
        for row in &list.group.entries {
            let id = row.item_id;
            assert_eq!((row.first_item_id, row.name_id), (22968 + id - 5742, 13904 + 2 * (id - 5742)));
            assert!(row.can_buy && row.icon_id > 0 && row.available_tint_group_id == 0);
            let request = display_buy(EDWIN, stamp, id, id);
            let paid = game.handle_in_world(&request, &at, 300 + u64::from(id)).unwrap();
            confirm(&paid.replies, id, price);
            left -= price;
            assert_eq!(balance(&paid.replies), left);
            assert!(owns(&game, row.first_item_id as i32));
            assert!(!owns(&game, id as i32));
            assert!(!game.handle_in_world(&request, &at, 8000).unwrap().changed);
        }
        assert_eq!(game.inventory_state().coins, 100);
        assert_eq!(game.state().sc_wallet.unwrap().balance, left);
    }
}

fn furnishing_shop(tag: &str) -> (Scratch, Gameplay) {
    let scratch = release_scratch(tag);
    let content = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content");
    for file in ["houses.json", "housing_fixtures.json", "housing_settings.json"] {
        std::fs::copy(content.join(file), scratch.path().join(file)).unwrap();
    }
    let buyer = logged_in(&scratch, Some(Wallet { balance: 500, welcomed: true, ..Default::default() }));
    (scratch, buyer)
}

fn units(buyer: &Gameplay, item: i32) -> u32 {
    buyer.inventory_state().items.iter().filter(|r| r.definition_id == item).map(|r| r.count).sum()
}

#[test]
fn small_bridge_offers_charge_their_quotes_and_keep_the_paid_tint_after_reentry() {
    let (scratch, mut buyer) = furnishing_shop("small-bridge-offers");
    let at = character([0.; 3]);
    let opened = buyer.handle_in_world(&[66, 0, 38, 0], &at, 10).unwrap();
    let flags = opened.replies.iter().find(|p| p.starts_with(&[66, 0, 39, 0])).unwrap();
    let mut left = 500;
    // Both offers use PC palette 1. Use the same non-default swatch on each real purchase.
    let tint = 235;
    for (tracking, item) in [(1u32, 14302i32), (2, 16897)] {
        let bundle = item as u32;
        let flag = flags[8..].chunks_exact(5).find(|r| r[..4] == bundle.to_le_bytes()).unwrap();
        assert_eq!(flag[4], 1, "bridge {item} is orderable");
        assert_eq!(units(&buyer, item), 0);
        let now = u64::from(tracking) * 100;
        let mut order = gateway_packets::marketplace_order(tracking, bundle, 1, &tint.to_string());
        order[2] = 1;
        let preview = buyer.handle_in_world(&order, &at, now).unwrap();
        let quote = preview.replies.iter().find(|p| p.starts_with(&[66, 0, 2, 0])).unwrap();
        assert_eq!(&quote[8..12], &1u32.to_le_bytes());
        let price = u32::from_le_bytes(quote[16..20].try_into().unwrap());
        assert!(price > 0 && !preview.changed);
        order[2] = 3;
        let paid = buyer.handle_in_world(&order, &at, now + 1).unwrap();
        confirm(&paid.replies, tracking, price);
        left -= price;
        assert_eq!(balance(&paid.replies), left);
        assert!(!buyer.handle_in_world(&order, &at, now + 2).unwrap().changed);
        let wallet = buyer.state().sc_wallet.unwrap();
        assert_eq!((wallet.balance, wallet.orders.len()), (left, tracking as usize));
        let receipt = wallet.orders.last().unwrap();
        assert_eq!((receipt.bundle_id, receipt.quantity, receipt.tint, receipt.total), (bundle, 1, tint, price));
        assert_eq!(units(&buyer, item), 1);
        println!("bridge {item}: tint {tint}, quoted and paid {price} SC, remaining {left} SC");
    }
    check_paid_furnishings(&scratch, buyer, &at, 2192, tint, &[
        (14302, "human-bridgesmall-L1"), (16897, "human-bridgesmall-L1"),
    ]);
}

#[test]
fn frostfang_purchases_keep_their_own_art_after_reentry() {
    const EDWIN: u64 = 9_500_000_473;
    const CUB: i32 = 22971;
    const WOLF: i32 = 22989;
    let (scratch, mut buyer) = furnishing_shop("frostfang-art");
    buyer.set_event_clock(Some(10 * 10_800_000)); // Stop 10 reissues Edwin's Cub, not his Wolf.
    buyer.tick(&character([0.; 3]), 100).unwrap();
    let stop = character(buyer.npc_table().unwrap().actor_position(STOPS[1]).unwrap());
    let edwin = character(buyer.npc_table().unwrap().actor_position(EDWIN).unwrap());
    let timed = visit_shop(&mut buyer, &stop, STOPS[1], 200);
    let delayed = display_buy(STOPS[1], timed.group.fields[0], 50090, 41);
    let mut window = timed;
    for (now, actor, at, bundle, item, name, icon, left) in [
        (300, STOPS[1], &stop, 50090, CUB, 13910, 7768, 401),
        (600, EDWIN, &edwin, 5745, CUB, 13910, 7768, 302),
        (800, EDWIN, &edwin, 5763, WOLF, 13946, 7797, 203),
    ] {
        if bundle == 5745 {
            window = visit_shop(&mut buyer, &edwin, EDWIN, 400);
            // Fresh tracking and in range: the old merchant window alone is stale.
            assert!(!buyer.handle_in_world(&delayed, &stop, 450).unwrap().changed);
        }
        let card = window.group.entries.iter().find(|r| r.item_id == bundle).unwrap();
        assert_eq!((card.first_item_id, card.name_id, card.icon_id), (item as u32, name, icon));
        let stamp = window.group.fields[0];
        if item == CUB {
            let other = if actor == EDWIN { 50090 } else { 5745 };
            let wrong = display_buy(actor, stamp, other, bundle + 1);
            assert!(!buyer.handle_in_world(&wrong, at, now - 1).unwrap().changed);
        }
        let before = units(&buyer, item);
        let order = display_buy(actor, stamp, bundle, bundle);
        let paid = buyer.handle_in_world(&order, at, now).unwrap();
        confirm(&paid.replies, bundle, 99);
        assert_eq!(balance(&paid.replies), left);
        assert!(!buyer.handle_in_world(&order, at, now + 1).unwrap().changed);
        assert_eq!(units(&buyer, item), before + 1);
    }
    assert_eq!((units(&buyer, CUB), units(&buyer, WOLF)), (2, 1));

    let wallet = buyer.state().sc_wallet.unwrap();
    assert_eq!((wallet.balance, wallet.orders.len()), (203, 3));
    check_paid_furnishings(&scratch, buyer, &edwin, 3916, 0, &[
        (CUB, "nature-frostfangcub-M"), (WOLF, "nature-frostfangwolf-M"), (CUB, "nature-frostfangcub-M"),
    ]);
}

fn check_paid_furnishings(
    scratch: &Scratch, mut buyer: Gameplay, at: &CharacterState, model: i64, tint: i32, pieces: &[(i32, &str)],
) {
    use osfr_tools::{
        housing_native::{FixtureAsset, FixtureItemList, FixtureUpdate, InstanceList},
        startup_world::parse_add_npc,
    };
    fn reply(packets: &[Vec<u8>], sub: u8) -> &[u8] {
        &packets.iter().find(|p| p.starts_with(&[127, 0, sub, 0])).unwrap()[2..]
    }
    let check_art = |packets: &[Vec<u8>], guid: u64, texture: &str| {
        let piece = packets.iter().filter(|p| p.starts_with(&[127, 0, 40, 0]))
            .map(|p| FixtureUpdate::decode(&p[2..]).unwrap())
            .find(|u| u.instance.guid == guid).unwrap();
        let actor = packets.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
            .map(|p| parse_add_npc(p).unwrap())
            .find(|npc| npc.actor_id == piece.instance.npc_guid).unwrap();
        assert_eq!(i64::from(actor.model_id), model);
        assert_eq!(actor.texture_alias, texture);
        assert_eq!(i64::from(actor.tint_id), i64::from(tint));
    };
    let paid_wallet = buyer.state().sc_wallet;
    let granted = buyer.handle_in_world(&[127, 0, 23, 0], at, 1000).unwrap();
    let lots = InstanceList::decode(reply(&granted.replies, 39)).unwrap();
    let condo = lots.records.iter().find(|lot| lot.name_id == 296).unwrap();
    let mut enter = vec![127, 0, 19, 0];
    enter.extend(condo.instance_guid.to_le_bytes());
    enter.extend([0; 5]);
    buyer.handle_in_world(&enter, at, 2000).unwrap();
    let load = buyer.initialize_world(at, 3000).unwrap();
    let tray = FixtureItemList::decode(reply(&load.replies, 43)).unwrap();
    let edit = [127, 0, 6, 0, 1];
    buyer.handle_in_world(&edit, at, 4000).unwrap();
    let mut placed = Vec::with_capacity(pieces.len());
    for &(item, texture) in pieces {
        let x = 100.0f32 + 3.0 * placed.len() as f32;
        assert!(tray.items.iter().any(|r| r.item_definition_id == item));
        // With creative enabled the catalog selector would give a free copy. Spend the real GUID.
        let row = buyer.inventory_state().items.iter().find(|r| r.definition_id == item).unwrap();
        assert_eq!(row.tint, tint);
        let id = row.id.to_le_bytes();
        let op = if row.count > 1 { 3 } else { 4 };
        let mut ask = vec![127, 0, 1, 0];
        ask.extend(id);
        ask.extend([0xff; 8]);
        ask.push(0);
        let now = 5000 + placed.len() as u64 * 1000;
        let preview = buyer.handle_in_world(&ask, at, now).unwrap();
        assert_eq!(FixtureAsset::decode(reply(&preview.replies, 42)).unwrap().selection_id, u32::from_le_bytes(id));
        let mut place = vec![127, 0, 2, 0];
        place.extend(id);
        for value in [x, 0., -30., 1., 0., 0., 0., 0., 1.] {
            place.extend(value.to_le_bytes());
        }
        let result = buyer.handle_in_world(&place, at, now + 500).unwrap();
        assert!(result.replies.iter().any(|p| p.starts_with(&[38, 0, op, 0]) && p[4..8] == id));
        let guid = FixtureUpdate::decode(reply(&result.replies, 40)).unwrap().instance.guid;
        check_art(&result.replies, guid, texture);
        placed.push((guid, texture));
    }
    let mut again = game(scratch, Some(buyer.state()));
    assert_eq!(again.state().sc_wallet, paid_wallet);
    assert_eq!(again.inventory_state().coins, 100);
    again.handle_in_world(&enter, at, 8000).unwrap();
    let redraw = again.initialize_world(at, 9000).unwrap();
    for (&(guid, texture), &(item, _)) in placed.iter().zip(pieces) {
        assert_eq!(units(&again, item), 0);
        check_art(&redraw.replies, guid, texture);
    }
    again.handle_in_world(&edit, at, 10000).unwrap();
    for (index, (guid, _)) in placed.into_iter().enumerate() {
        let mut pickup = vec![127, 0, 3, 0];
        pickup.extend(guid.to_le_bytes());
        let returned = again.handle_in_world(&pickup, at, 11000 + index as u64 * 1000).unwrap();
        assert!(returned.changed);
        for &(item, _) in pieces {
            let expected = pieces[..=index].iter().filter(|p| p.0 == item).count() as u32;
            assert_eq!(units(&again, item), expected);
        }
    }
}

#[test]
fn every_cragara_swatch_reaches_the_bag_and_paid_receipt() {
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};
    // PC TintGroupMappings.txt and the merchant-only bundle -> marketing item
    // pairs. Group 13 is not the regular Marketplace swatch set for these hats.
    let two = [227, 231, 232, 233, 234, 235, 237, 243, 245, 249, 256, 258, 260, 262];
    let four = [1, 2, 3, 4, 5, 6];
    let thirteen = [228, 236, 242, 247, 250, 253, 254, 261, 263, 264];
    // Five cards at each stop. The second circuit reaches the last seven.
    let scratch = release_scratch("cragara-swatches");
    let mut session = logged_in(&scratch, Some(Wallet { balance: 500, welcomed: true, ..Wallet::default() }));
    let mut identity = adventurer::identity(scratch.path());
    identity.attachments.clear();
    let mut girl = session.clone();
    girl.apply_identity(&identity).unwrap();
    identity.gender = 1;
    session.apply_identity(&identity).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for (stage, id) in STOPS.into_iter().enumerate().chain([(9, STOPS[0]), (10, STOPS[1])]) {
        let now = (stage as u64 + 1) * 4_000;
        let clock = stage as u64 * 10_800_000;
        session.set_event_clock(Some(clock));
        session.tick(&character([0.; 3]), now).unwrap();
        let at = character(session.npc_table().unwrap().actor_position(id).unwrap());
        let window = visit_shop(&mut session, &at, id, now + 1);
        for card in window.group.entries {
            if !seen.insert(card.item_id) { continue; }
            let (item, group, regular, member) = match card.item_id {
                50002 => (22926, 13, 50, 45),
                50007 => (69515, 13, 99, 89),
                50011 => (76720, 13, 49, 44),
                50013 => (22923, 13, 49, 44),
                50014 => (76740, 13, 50, 45),
                50023 => (8166, 13, 75, 67),
                50024 => (76722, 13, 99, 89),
                50025 => (76721, 13, 49, 44),
                50029 => (76739, 13, 49, 44),
                50030 => (76723, 13, 99, 89),
                50051 => (67888, 0, 350, 315),
                50070 => (24060, 0, 225, 202),
                50072 => (23973, 0, 225, 202),
                50073 => (17203, 2, 199, 179),
                50078 => (24069, 0, 225, 202),
                50079 => (22968, 0, 99, 89),
                50085 => (22969, 0, 99, 89),
                50089 => (22970, 0, 99, 89),
                50090 => (22971, 0, 99, 89),
                50103 => (22975, 0, 99, 89),
                50081 => (24073, 0, 199, 179),
                50083 => (76737, 2, 349, 314),
                50088 => (76735, 2, 349, 314),
                50091 => (76719, 2, 225, 202),
                50098 => (24013, 0, 225, 202),
                50099 => (76738, 2, 225, 202),
                50100 => (24002, 0, 399, 359),
                50102 => (24018, 0, 225, 202),
                50105 => (22928, 4, 99, 89),
                50108 => (76718, 2, 225, 202),
                50109 => (24072, 0, 225, 202),
                50111 => (76733, 2, 50, 45),
                50112 => (23977, 0, 399, 359),
                50116 => (23986, 0, 225, 202),
                50120 => (22930, 2, 99, 89),
                50121 => (76734, 2, 199, 179),
                50124 => (24052, 0, 225, 202),
                other => panic!("unexpected merchant card {other}"),
            };
            assert_eq!((card.first_item_id, card.available_tint_group_id), (item, group));
            assert!(card.can_buy && card.icon_id > 0);
            let colors: &[u32] = match group {
                0 => &[0], 2 => &two, 4 => &four, 13 => &thirteen,
                _ => unreachable!(),
            };
            if item == 8166 {
                // Boys' Pirate Shirt: the price and count are shared, but a
                // shopper who cannot wear it must not lose SC on a forced buy.
                girl.set_event_clock(Some(clock));
                girl.tick(&at, now).unwrap();
                let other = visit_shop(&mut girl, &at, id, now + 1);
                let shirt = other.group.entries.iter().find(|row| row.item_id == card.item_id).unwrap();
                assert!(!shirt.can_buy);
                let request = display_buy(id, other.group.fields[0], card.item_id, 1);
                assert!(!girl.handle_in_world(&request, &at, now + 2).unwrap().changed);
                assert_eq!(girl.state().sc_wallet.unwrap().balance, 500);
            }
            let wire = display_buy(id, window.group.fields[0], card.item_id, 1);
            let mut req = osfr_tools::npc_interaction::decode_merchant_buy_66_43(&wire).unwrap();
            for (color, is_member) in colors.iter().map(|&c| (c, false)).chain([(colors[0], true)]) {
                let mut buyer = session.clone();
                buyer.set_game_rules(GameRuleSet::new(MembershipState::new(is_member, None), RulePolicy::default()));
                req.trailing_dwords[1] = color;
                let buy = encode_merchant_buy_66_43(&req).unwrap();
                let outcome = buyer.handle_in_world(&buy, &at, now + 2).unwrap();
                assert!(outcome.changed, "bundle {} color {color}", card.item_id);
                let price = if is_member { member } else { regular };
                confirm(&outcome.replies, 1, price);
                let state = buyer.state();
                if (23973..=24073).contains(&item) {
                    let pets = buyer.pets_document().unwrap();
                    assert_eq!(pets["pets"].as_array().unwrap().iter()
                        .filter(|pet| pet["adoption_item_definition_id"] == item).count(), 1);
                    assert!(!owns(&buyer, item as i32));
                } else {
                    assert!(state.inventory.items.iter().any(|i|
                        i.definition_id == item as i32 && i.tint == color as i32));
                }
                let wallet = state.sc_wallet.unwrap();
                assert_eq!(wallet.balance, 500 - price);
                let paid = wallet.orders.last().unwrap();
                assert_eq!((paid.bundle_id, paid.tint), (card.item_id, color as i32));
            }
        }
    }
    assert_eq!(seen.len(), 37, "an advertised bundle never rotates in");
}

#[test]
fn cragara_has_one_shared_shelf_at_each_stop_across_reconnect() {
    let scratch = release_scratch("cragara-circuit");
    let mut one = logged_in(&scratch, Some(Wallet { balance: 1_000, welcomed: true, ..Wallet::default() }));
    let mut two = logged_in(&scratch, None);
    let mut sold = std::collections::BTreeSet::new();
    for (stage, id) in STOPS.into_iter().enumerate() {
        let now = (stage as u64 + 1) * 4_000;
        let mut shared = None;
        for (idx, buyer) in [&mut one, &mut two].into_iter().enumerate() {
            if idx == 1 && stage == 3 { *buyer = game(&scratch, Some(buyer.state())); }
            buyer.set_event_clock(Some(stage as u64 * 10_800_000));
            buyer.tick(&character([0.; 3]), now).unwrap();
            let table = buyer.npc_table().unwrap();
            let mut at = character(table.actor_position(id).unwrap());
            at.guid = idx as u64 + 1;
            assert!(STOPS.iter().all(|&s| table.actor_position(s).is_some() == (s == id)));
            let window = visit_shop(buyer, &at, id, now + 1);
            assert_eq!(window.group.entries.len(), 5);
            sold.extend(window.group.entries.iter().map(|row| row.first_item_id));
            if let Some(previous) = shared { assert_eq!(window.group.entries, previous); }
            if idx == 0 && stage == 1 {
                for (bundle, item) in [(50091, 76719), (50108, 76718)] {
                    let buy = display_buy(id, window.group.fields[0], bundle, bundle);
                    let bought = buyer.handle_in_world(&buy, &at, now + 2).unwrap();
                    confirm(&bought.replies, bundle, 225);
                    assert!(owns(buyer, item));
                }
            }
            shared = Some(window.group.entries);
            buyer.set_event_clock(Some(stage as u64 * 10_800_000 + 7_200_000));
            assert!(buyer.tick(&at, now + 2_000).unwrap().replies.iter().any(|p| p == &[66, 0, 46, 0]));
        }
    }
    assert_eq!(sold.len(), 30, "no duplicate listings before exhausting a circuit");
}

fn pet_menu(game: &mut Gameplay, at: &CharacterState, actor: u64, now: u64) -> (u32, u32) {
    let clicked = game.handle_in_world(&interact(actor), at, now).unwrap();
    assert!(!clicked.replies.iter().any(|p| p.starts_with(&[66, 0, 42, 0])));
    let menu = clicked.replies.iter().find(|p| p.starts_with(&[26, 0, 9, 0]))
        .unwrap_or_else(|| panic!("no adoption choices at {actor}"));
    assert_eq!(&menu[4..12], actor.to_le_bytes());
    assert_eq!(&menu[12..17], [0, 2, 0, 0, 0]);
    let choice = |label: u32| menu[17..73].chunks_exact(28)
        .find(|row| row[8..12] == label.to_le_bytes())
        .map(|row| u32::from_le_bytes(row[..4].try_into().unwrap())).unwrap();
    (choice(45452), choice(45043))
}

#[test]
fn adoption_displays_offer_only_their_own_pet_and_require_a_nearby_selection() {
    let scratch = release_scratch("pen-menus");
    let mut game = logged_in(&scratch, None);
    for (key, item) in [
        (1389, 55839), (1392, 17866), (1393, 23931), (1397, 17867),
        (1973, 17846), (1974, 24021), (1975, 23982), (1976, 23995),
        (2060, 17867), (2061, 55839), (2062, 23931), (2063, 17866),
        (33163, 23931), (33164, 17866), (33305, 55839), (33308, 17867),
        (2972, 24062), (2973, 24001), (2974, 23913), (2975, 17859),
        (4130, 23982), (4131, 24001), (4132, 24062), (4133, 17859),
    ] {
        let actor = 100_000_000_000u64 + key;
        let at = character(game.npc_table().unwrap().actor_position(actor).unwrap());
        let (trial, buy) = pet_menu(&mut game, &at, actor, actor);
        if matches!(key, 2972..=2975 | 4130..=4133) {
            let mut trying = game.clone();
            trying.handle_in_world(&select(actor, trial), &at, actor + 1).unwrap();
            let pet = trying.pet_view(1).expect("the yard animal follows the player");
            let name = match item {
                24062 => "Minnie", 24001 => "Roxie", 23913 => "Pavel",
                23982 => "Nox", 17859 => "Spike", _ => unreachable!(),
            };
            assert_eq!(pet.name, name);
            assert_ne!(pet.actor_guid, actor, "the pen animal stays put");
            assert_eq!(trying.state().sc_wallet, game.state().sc_wallet);
        }
        let far = character([0.; 3]);
        for (who, target) in [(&far, actor), (&at, 100_000_033_644)] {
            let refused = game.handle_in_world(&select(target, trial), who, actor + 1).unwrap();
            assert!(!refused.changed && game.pet_view(1).is_none());
        }
        let opened = game.handle_in_world(&select(actor, buy), &at, actor + 2).unwrap();
        assert!(!opened.changed, "opening a purchase must not charge");
        let merchant = opened.replies.iter().find(|p| p.starts_with(&[66, 0, 42, 0]))
            .unwrap_or_else(|| panic!("missing shop for {actor} item {item}"));
        let list = decode_merchant_list_66_42(merchant).unwrap();
        assert_eq!(list.group.entries.len(), 1);
        assert_eq!(list.group.entries[0].first_item_id, item);
        let stale = game.handle_in_world(&select(actor, trial), &at, actor + 3).unwrap();
        assert!(!stale.changed && game.pet_view(1).is_none());
    }
}

#[test]
fn adoption_trial_keeps_the_display_and_the_clock_but_never_persists_a_follower() {
    use osfr_tools::{chat, pets::pet_removal_packet};
    const IGGY: u64 = 100_000_033_308;
    let scratch = release_scratch("pen-trial");
    let mut game = logged_in(&scratch, None);
    let at = character([-1399.4, -29.46, 278.93]);
    game.initialize_world(&at, 100).unwrap();
    let before = game.state();
    let (trial, _) = pet_menu(&mut game, &at, IGGY, 900);
    let start = game.handle_in_world(&select(IGGY, trial), &at, 1000).unwrap();
    let pet = game.pet_view(1).unwrap();
    assert_eq!((pet.name.as_str(), pet.model_id, pet.tint_alias.as_str()), ("Iggy", 1760, "triceratops-brown"));
    assert_ne!(pet.actor_guid, IGGY);
    assert!(start.nearby.contains(&pet.spawn_packet().unwrap()));
    assert!(!start.nearby.contains(&pet_removal_packet(IGGY)));
    assert!(start.replies.contains(&chat::system("Pet Trial will end in 10 minutes.")));
    assert_eq!(game.state().sc_wallet, before.sc_wallet);
    assert_eq!(game.state().inventory, before.inventory);
    let saved = game.pets_document().unwrap();
    assert_eq!(saved["pets"].as_array().unwrap().len(), 0);
    let (again, _) = pet_menu(&mut game, &at, IGGY, 1200);
    let refused = game.handle_in_world(&select(IGGY, again), &at, 1300).unwrap();
    assert!(refused.replies.contains(&chat::system("You are already trying out a pet!")));
    let removal = pet_removal_packet(pet.actor_guid);
    assert!(game.settle_pets(&at, true, 2000).unwrap().nearby.contains(&removal));
    assert!(game.pet_view(1).is_none());
    let back = game.pet_tick(&at, 301_000).unwrap();
    assert!(back.replies.contains(&chat::system("Pet Trial will end in 5 minutes.")));
    let away = character([-1388.4, -29.46, 278.93]);
    game.on_location(&away, 350_000).unwrap();
    game.on_location(&away, 351_000).unwrap();
    let followed = game.pet_view(1).unwrap();
    assert_eq!(followed.actor_guid, pet.actor_guid);
    assert!(followed.position[0] > pet.position[0], "trial follower moves toward the owner");
    let last = game.pet_tick(&at, 541_000).unwrap();
    assert!(last.replies.contains(&chat::system("Pet Trial will end in 60 seconds.")));
    assert!(game.pet_tick(&at, 600_999).is_none_or(|out|
        !out.replies.contains(&removal) && !out.nearby.contains(&removal)));
    assert_eq!(game.pet_view(1).unwrap().actor_guid, pet.actor_guid, "alive at 599.999 s");
    let end = game.pet_tick(&at, 601_000).unwrap();
    assert!(end.replies.contains(&removal) && end.nearby.contains(&removal));
    assert!(end.replies.contains(&chat::system("Pet Trial has ended.")));
    assert!(game.pet_view(1).is_none());
    game.adopt_pets(Some(saved)).unwrap();
    assert!(game.pet_view(1).is_none());
    let (retry, _) = pet_menu(&mut game, &at, IGGY, 602_000);
    let refused = game.handle_in_world(&select(IGGY, retry), &at, 603_000).unwrap();
    assert!(!refused.changed && game.pet_view(1).is_none());
    assert!(refused.replies.iter().any(|p| String::from_utf8_lossy(p).contains("before trying another pet")));
}

#[test]
fn adoption_trial_ends_only_on_confirmed_purchase_or_dismissal() {
    const NOX: u64 = 100_000_001_975;
    let scratch = release_scratch("pen-order");
    let mut game = logged_in(&scratch, Some(Wallet { balance: 1000, welcomed: true, ..Wallet::default() }));
    let at = character([-337., -17., -1158.]);
    let (trial, _) = pet_menu(&mut game, &at, NOX, 500);
    game.handle_in_world(&select(NOX, trial), &at, 600).unwrap();
    let pet = game.pet_view(1).unwrap();
    assert_eq!(pet.name, "Nox");
    assert_eq!(pet.texture_alias, "darkmark");
    let removal = osfr_tools::pets::pet_removal_packet(pet.actor_guid);
    let mut dismissed = game.clone();
    let closed = dismissed.handle_in_world(&[53, 0, 4, 42, 0, 0, 0, 0], &at, 700).unwrap();
    assert!(closed.nearby.contains(&removal));
    assert!(dismissed.pet_view(1).is_none());
    let (_, buy) = pet_menu(&mut game, &at, NOX, 800);
    game.handle_in_world(&select(NOX, buy), &at, 900).unwrap();
    let order = |bundle, tracking| encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
        initial_dwords: [bundle, 1],
        context_dwords: [NOX as u32, (NOX >> 32) as u32, 900],
        context_bytes: b"en_US".to_vec(),
        trailing_dwords: [0, 0, tracking],
    }).unwrap();
    let wrong = game.handle_in_world(&order(23995, 7), &at, 1000).unwrap();
    assert!(!wrong.changed && game.pet_view(1).is_some(), "Lake is not Nox");
    let paid = game.handle_in_world(&order(23982, 8), &at, 1100).unwrap();
    assert!(paid.changed && paid.nearby.contains(&removal));
    assert!(game.pet_view(1).is_none());
    let balance = game.state().sc_wallet.unwrap().balance;
    assert!(balance < 1000);
    game.handle_in_world(&order(23982, 8), &at, 1200).unwrap();
    assert_eq!(game.state().sc_wallet.unwrap().balance, balance);
    let saved = game.pets_document().unwrap();
    assert_eq!(saved["pets"].as_array().unwrap().len(), 1);
    assert_eq!(saved["pets"][0]["adoption_item_definition_id"], 23982);
}

/// rc-0137 review: the first wallet read (66/10) pays the welcome grant, and its changed outcome
/// adopted the shop's login-time bag, so 100 -> 25 coins came back as 100 and the banner was
/// gone. Every Marketplace message now starts the shop from the live bag.
#[test]
fn the_first_wallet_read_keeps_the_coins_and_items_changed_since_login() {
    let grant = shipped_grant();
    let scratch = release_scratch("f3-welcome-live");
    let mut game = logged_in(&scratch, None);
    trade_since_login(&mut game);
    let at = character([0.0; 3]);
    let first = game.handle_in_world(&[66, 0, 10, 0], &at, 1_000).unwrap();
    assert_eq!(balance(&first.replies), grant, "the first wallet read pays the grant");
    assert!(first.changed);
    assert_eq!(game.inventory_state().coins, 25, "the coins spent since login stay spent");
    assert!(owns(&game, BANNER), "the item won since login stays");
    let again = game.handle_in_world(&[66, 0, 10, 0], &at, 2_000).unwrap();
    assert_eq!(balance(&again.replies), grant, "the grant is paid once");
    assert!(!again.changed);
    let saved = game.state();
    assert_eq!(saved.inventory.coins, 25, "the save keeps the live coins");
    assert!(saved.inventory.items.iter().any(|row| row.definition_id == BANNER));
}

/// The sibling: a display's Station Cash buy (66/43) adopted the shop's login-time bag the same way.
#[test]
fn a_display_buy_keeps_the_coins_and_items_changed_since_login() {
    let scratch = release_scratch("f3-display-live");
    let wallet = Wallet { balance: 1_000, welcomed: true, ..Wallet::default() };
    let mut game = logged_in(&scratch, Some(wallet));
    let near = character([DRAGON_AT[0] + 2.0, DRAGON_AT[1], DRAGON_AT[2]]);
    game.initialize_world(&near, 500).unwrap();
    let mut click = vec![26, 0, 8, 0];
    click.extend(DRAGON_DISPLAY.to_le_bytes());
    click.push(0);
    let opened = game.handle_in_world(&click, &near, 1_000).unwrap();
    let window = (opened.replies.iter())
        .find(|reply| reply.starts_with(&[66, 0, 42, 0]))
        .expect("the display opens the Station Cash window");
    let list = decode_merchant_list_66_42(window).unwrap();
    let row = (list.group.entries.iter())
        .find(|row| row.first_item_id as i32 == DRAGON_RIDE)
        .expect("the ride's row");
    trade_since_login(&mut game);
    let buy = encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
        initial_dwords: [row.item_id, 1],
        context_dwords: [list.group.fields[3], list.group.fields[4], list.group.fields[0]],
        context_bytes: b"en_US".to_vec(),
        trailing_dwords: [0, 0, 78],
    })
    .unwrap();
    let bought = game.handle_in_world(&buy, &near, 1_200).unwrap();
    let result = (bought.replies.iter())
        .find(|reply| reply.starts_with(&[66, 0, 44, 0]))
        .expect("the window's own result");
    assert_eq!(u32::from_le_bytes(result[48..52].try_into().unwrap()), 1, "success");
    assert!(owns(&game, DRAGON_RIDE), "the ride is bought");
    assert_eq!(game.inventory_state().coins, 25, "the coins spent since login stay spent");
    assert!(owns(&game, BANNER), "the item won since login stays");
}
