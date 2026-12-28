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
    let buy = encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
        initial_dwords: [row.item_id, 0],
        context_dwords: [0; 3],
        context_bytes: Vec::new(),
        trailing_dwords: [1, 0, 77],
    })
    .unwrap();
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
            initial_dwords: [row.item_id, 0], context_dwords: [0; 3], context_bytes: Vec::new(),
            trailing_dwords: [1, 0, 77 + index as u32],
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

fn visit_buy(id: u32, tracking: u32) -> Vec<u8> {
    encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
        initial_dwords: [id, 0], context_dwords: [0; 3], context_bytes: Vec::new(),
        trailing_dwords: [1, 0, tracking],
    }).unwrap()
}

fn visit_shop(game: &mut Gameplay, at: &CharacterState, actor: u64, now: u64)
    -> osfr_tools::npc_interaction::MerchantListV2
{
    let opened = game.handle_in_world(&interact(actor), at, now).unwrap();
    assert!(!opened.changed);
    assert!(!opened.replies.iter().any(|p| p.starts_with(&[165, 0, 10, 0])));
    let store = opened.replies.iter().position(|p| p.starts_with(&[66, 0, 5, 0])).unwrap();
    let window = &opened.replies[store + 1];
    let list = decode_merchant_list_66_42(window).unwrap();
    assert_eq!(u64::from(list.group.fields[3]) | (u64::from(list.group.fields[4]) << 32), actor);
    list
}

#[test]
fn cragara_film_order_prices_and_grants_use_the_bundle_not_its_number_as_an_item() {
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};
    let scratch = release_scratch("cragara");
    let mut session = logged_in(&scratch, Some(Wallet { balance: 2_000, welcomed: true, ..Wallet::default() }));
    let at = character(session.npc_table().unwrap().actor_position(STOPS[0]).unwrap());
    session.set_event_clock(Some(2_221_000));
    session.tick(&at, 1_000).unwrap();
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
            let buy = visit_buy(bundle, bundle);
            let transaction = buyer.handle_in_world(&buy, &at, 1_200).unwrap();
            assert!(transaction.changed, "failed bundle {bundle}");
            left -= if member { discounted } else { price };
            assert_eq!(balance(&transaction.replies), left);
            assert_eq!(buyer.inventory_state().coins, p);
            if item == 24052 {
                let pets = buyer.pets_document().unwrap();
                assert_eq!(pets["pets"].as_array().unwrap().iter()
                    .filter(|pet| pet["adoption_item_definition_id"] == item).count(), 1);
            } else {
                assert!(owns(&buyer, item as i32));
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
    let at = character(buyer.npc_table().unwrap().actor_position(id).unwrap());
    buyer.set_event_clock(Some(7_199_999));
    buyer.tick(&at, 1_000).unwrap();
    let window = visit_shop(&mut buyer, &at, id, 1_100);
    assert_eq!(window.initial_dword, 1);
    let mut coin = vec![165, 0, 4, 0];
    coin.extend(id.to_le_bytes());
    for value in [window.group.fields[0], 76733, 0, 1] { coin.extend(value.to_le_bytes()); }
    let purchase = visit_buy(50111, 1);
    let far = character([0.; 3]);
    let initial = buyer.state();
    for (packet, who) in [(&coin, &at), (&purchase, &far), (&visit_buy(4113, 2), &at),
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
    assert!(!buyer.handle_in_world(&visit_buy(50051, 106), &at, 1_600).unwrap().changed);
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

#[test]
fn cragara_has_one_shared_shelf_at_each_stop_across_reconnect() {
    let scratch = release_scratch("cragara-circuit");
    let mut one = logged_in(&scratch, None);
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
            shared = Some(window.group.entries);
            buyer.set_event_clock(Some(stage as u64 * 10_800_000 + 7_200_000));
            assert!(buyer.tick(&at, now + 2_000).unwrap().replies.iter().any(|p| p == &[66, 0, 46, 0]));
        }
    }
    assert_eq!(sold, [24052, 76733, 67888, 76740, 22926, 76719, 76718].into_iter().collect());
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
        initial_dwords: [bundle, 0], context_dwords: [0; 3], context_bytes: Vec::new(),
        trailing_dwords: [1, 0, tracking],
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
        initial_dwords: [row.item_id, 0],
        context_dwords: [0; 3],
        context_bytes: Vec::new(),
        trailing_dwords: [1, 0, 78],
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
