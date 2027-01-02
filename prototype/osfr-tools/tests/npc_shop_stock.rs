//! T774: an NPC shop only opens when it has stock to list.
//!
//! A vendor-role NPC with no priced `vendors.json` stock used to offer the Shop
//! choice, and the client opened an empty merchant window (native 2026-10-26, Mr.
//! Twinkle). `npc_interaction::build_options` now offers Shop only when the
//! merchant window has a priced row, so the 165/10 list the client receives is
//! never empty. This suite is the content gate:
//!
//! - every vendor-role NPC in `npcs/*.json` has a priced coin shop, opens a
//!   direct Station Cash window, or has a recorded reason for offering no shop.
//!   The coin windows are checked through the real in-world dispatch;
//! - Mr. Twinkle (9_500_000_758) offers no Shop because no item-level stock is
//!   recovered for him (see `notes/Autopilot/T774.md`), a choice the menu does not
//!   offer is refused without consuming the menu, and his Talk choice still opens
//!   the dialogue through the real gateway.
//!
//! Client evidence: the 26/9 menu reader chain `00aa2360 -> 00aa2220 -> 00aa1600`
//! with the option reader `00a9dca0`; the 26/8/26/10 constructors `008b6bc0` /
//! `00a36f80`; the 165/10 coin merchant list `00c78fb0`, whose record/row readers
//! `00b33020`/`00b29cd0` `decode_coin_merchant_list_165_10` mirrors.

#[path = "common/adventurer.rs"]
mod adventurer;
#[path = "common/content_copy.rs"]
mod content_copy;
#[path = "common/luau_content.rs"]
mod luau_content;
#[path = "support/scratch.rs"]
mod scratch;
#[path = "common/gateway_vendor.rs"]
mod gateway_vendor;
#[path = "common/npc_greetings.rs"]
mod npc_greetings;
#[path = "common/round70_content.rs"]
mod round70_content;
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[allow(dead_code)]
#[path = "../src/restoration/piece_096.rs"]
mod piece_096;

use gateway_vendor::{NOW, coin_buy_packet, completions, connect_with, count_definition, send};
use npc_greetings::{content_dir, interact, npc_position, npc_record, read_json, select, service};
use osfr_tools::{
    character_store::CharacterState,
    game_rules::{GameRuleSet, MembershipState, RulePolicy},
    gameplay::Gameplay,
    gateway::Gateway,
    inventory::Inventory,
    npc_interaction::{
        MerchantBuyRequestV2, MerchantGroupV2, NpcAction, decode_coin_merchant_list_165_10,
        decode_merchant_list_66_42, encode_merchant_buy_66_43,
    },
    station_cash::Wallet,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

/// The vendor the owner found with an empty window (native 2026-10-26).
const MR_TWINKLE: u64 = 9_500_000_758;
const THERIN: u64 = 9_000_000_217;
const CALLAHAN: u64 = 9_000_000_072;
const DIPLOMA: i32 = 77;
const SMITTY: u64 = 9_000_000_206;
const LAVARIUS: u64 = 9_000_000_376;
const ORB: i32 = 49_605;
const BULLSEYE: u64 = 9_600_000_003;
const BLUE: i32 = 45_090;
const RED: i32 = 45_091;
/// The NPC file that carries Mr. Twinkle's row.
const MR_TWINKLE_FILE: &str = "snowhill.json";
/// Cragara's six stops in first-circuit order; each is the first UTC hour of
/// that town's visit. These open timed SC windows, not coin menus.
const TRAVELLER: [u64; 6] = [
    9_500_000_569, 9_500_000_739, 9_500_000_113, 9_500_000_014, 9_500_000_376, 9_500_000_811,
];
/// Vendor-role NPCs with no priced stock: no Shop choice, so no empty window.
const NO_SHOP_VENDORS: usize = NO_SHOP.len();
/// The vendor-role NPCs that offer no Shop, pinned so a stock change or a new
/// vendor without stock has to be a deliberate content edit. Each is listed with
/// its reason in `vendors.json` `unstocked_vendors`: no trade (camp guards,
/// recruits, trainers, the camp cook), aggregate records with no single NPC
/// name, Station Cash Marketplace openers, the banker, the skate-minigame host,
/// goods the coin store refuses (deeds, T871 housing fixtures), Muglap, whose
/// only client name id reads "Coin Farmer Muglap", the duplicate Seaside Chip Numbwing record, and
/// the owner's two calls (no ore and bars at Flashbang, no pets at Saffron).
const NO_SHOP: &[u64] = &[
    9_000_000_106,
    9_000_000_196,
    9_000_000_334,
    9_000_000_387,
    9_500_000_005,
    9_500_000_283,
    9_500_000_284,
    9_500_000_285,
    9_500_000_288,
    9_500_000_289,
    9_500_000_290,
    9_500_000_291,
    9_500_000_309,
    9_500_000_313,
    9_500_000_463,
    9_500_000_492,
    9_500_000_529,
    9_500_000_549,
    9_500_000_563,
    9_500_000_566,
    9_500_000_593,
    9_500_000_601,
    9_500_000_653, // Baily still appears; his Smasher is trade-only.
    9_500_000_748,
    9_500_000_758,
    9_500_000_852,
    9_500_000_936,
    9_600_000_324, // Frostwing: a visible merchant, but no established sale list.
];

/// Every vendor-role NPC row, keyed by id, with its name for failure messages.
/// There is no shared enumerator: `vendor_stock_coverage` scopes itself to six
/// hubs, and the content gate needs every file.
fn vendor_npcs(content: &Path) -> BTreeMap<u64, String> {
    let mut npcs = BTreeMap::new();
    for entry in fs::read_dir(content.join("npcs")).expect("NPC content directory reads") {
        let path = entry.expect("NPC directory entry reads").path();
        if !path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            continue;
        }
        for record in read_json(&path)["records"]
            .as_array()
            .expect("NPC records are an array")
        {
            let vendor = record["roles"]
                .as_array()
                .is_some_and(|roles| roles.iter().any(|role| role.as_str() == Some("vendor")));
            if !vendor || record["presence"] == "retired" {
                continue;
            }
            npcs.insert(
                record["npc_id"].as_u64().expect("NPC id is an integer"),
                record["name"]
                    .as_str()
                    .expect("NPC name is a string")
                    .into(),
            );
        }
    }
    npcs
}

/// The mapped stock the window must list, with the server's store price checked:
/// a row without a positive purchase price is not stock.
fn priced_stock(vendors: &Value, prices: &BTreeMap<i32, &Value>, npc_id: u64) -> BTreeSet<i32> {
    vendors["vendors"]
        .as_array()
        .expect("vendor records are an array")
        .iter()
        .find(|row| row["npc_id"].as_u64() == Some(npc_id))
        .into_iter()
        .flat_map(|row| {
            row["item_ids"]
                .as_array()
                .expect("runtime item_ids are an array")
        })
        .map(|value| {
            let item_id = i32::try_from(value.as_i64().expect("item ID is an integer"))
                .expect("item ID fits i32");
            let price = prices
                .get(&item_id)
                .unwrap_or_else(|| panic!("NPC {npc_id} item {item_id} has no store row"));
            assert!(
                price["purchase_price_coins"]
                    .as_u64()
                    .is_some_and(|price| price > 0),
                "NPC {npc_id} item {item_id} has no positive purchase price"
            );
            item_id
        })
        .collect()
}

/// The gateway reference character at `position` in the open world. The vendor
/// fixture cannot host a stockless vendor (`VendorFixture::for_vendor` requires a
/// Shop option), so this suite places the reference character itself.
fn reference_character_at(position: [f32; 3]) -> CharacterState {
    let mut character = Gateway::reference_state(&round70_content::reference())
        .expect("the gateway reference character loads");
    character.zone_id = 0;
    character.position = position;
    character.rotation = [1.0, 0.0, 0.0];
    character
}

/// Use the same job ranks for the coin window and both checkout paths.
fn buyer_at_rank(source: &Path, rank: u32) -> Gameplay {
    let mut state = Gameplay::load(source, None).unwrap().state();
    let jobs = state.profiles.as_mut().unwrap();
    let profiles = osfr_tools::profiles::Profiles::load(source, None).unwrap();
    for row in read_json(&source.join("profiles.json"))["profiles"].as_array().unwrap() {
        let job = i32::try_from(row["id"].as_i64().unwrap()).unwrap();
        jobs.unlocked.insert(job);
        jobs.experience.insert(job, profiles.curve(job).xp_for(rank));
    }
    state.inventory.coins = 2_000_000;
    let mut game = Gameplay::load(source, Some(state)).unwrap();
    game.set_game_rules(GameRuleSet::default());
    game
}

/// Every vendor-role NPC: check the menu and the actual 26/8 -> 26/10 -> 165/10
/// window. Direct Station Cash counters must never offer an alternative coin
/// checkout; the timed SC merchant takes a separate direct-click path in
/// f3_station_cash.
#[test]
fn every_vendor_shop_the_menu_offers_lists_its_priced_stock() {
    let content = content_dir();
    let vendors = read_json(&content.join("vendors.json"));
    let stores = read_json(&content.join("stores.json"));
    let prices = stores["items"].as_array().unwrap().iter()
        .map(|row| (i32::try_from(row["item_id"].as_i64().unwrap()).unwrap(), row))
        .collect::<BTreeMap<_, _>>();
    let npcs = vendor_npcs(&content);
    let mut declared: BTreeSet<_> = vendors["vendors"].as_array().unwrap().iter()
        .map(|vendor| vendor["npc_id"].as_u64().unwrap())
        .collect();
    let fixed_sc: BTreeSet<_> = vendors["sc_merchants"].as_array().unwrap().iter()
        .map(|vendor| vendor["npc_id"].as_u64().unwrap())
        .collect();
    assert_eq!(npcs.get(&9_500_000_473).map(String::as_str), Some("Edwin"));
    assert!(fixed_sc.contains(&9_500_000_473));
    assert!(declared.is_disjoint(&fixed_sc), "fixed SC merchants cannot sell for coins");
    for stop in TRAVELLER {
        assert_eq!(npcs.get(&stop).map(String::as_str), Some("Cragara"));
        assert!(!declared.contains(&stop), "Cragara cannot sell coins' worth of SC stock");
        assert!(!fixed_sc.contains(&stop), "Cragara's stock must rotate");
    }
    assert_eq!(npcs.len(), declared.len() + NO_SHOP_VENDORS + TRAVELLER.len() + fixed_sc.len());
    // No quest engine is attached in this pass. The quest window is exercised below.
    assert!(declared.remove(&THERIN));
    assert!(declared.remove(&CALLAHAN));
    assert!(declared.remove(&SMITTY));
    assert!(declared.remove(&LAVARIUS));
    assert_eq!(priced_stock(&vendors, &prices, LAVARIUS), BTreeSet::from([ORB]));
    assert!(declared.remove(&BULLSEYE));
    assert_eq!(priced_stock(&vendors, &prices, BULLSEYE), BTreeSet::from([45_094]));
    assert_eq!(priced_stock(&vendors, &prices, CALLAHAN), BTreeSet::from([DIPLOMA]));
    assert_eq!(priced_stock(&vendors, &prices, SMITTY), BTreeSet::from([48_327]));
    assert_eq!(priced_stock(&vendors, &prices, THERIN), BTreeSet::from([BLUE, RED]));
    let mut service = service();
    let package = luau_content::Package::new("stock-luau");
    let source = package.0.clone();
    let inventory = Inventory::load(&source, None).expect("the runtime item catalogue loads");
    let mut game = buyer_at_rank(&source, 20);
    let mut purchases = 0;

    let mut shops = BTreeSet::new();
    let mut no_shop = BTreeSet::new();
    let now = NOW;
    for (npc_id, name) in &npcs {
        let (zone, position) = service
            .location(*npc_id)
            .unwrap_or_else(|| panic!("NPC {npc_id} ({name}) has a location"));
        let menu = service
            .interact(*npc_id, zone, position, None)
            .unwrap_or_else(|error| panic!("NPC {npc_id} ({name}) interaction: {error:?}"));
        let shop = menu.options.iter().find(|option| option.action == NpcAction::Shop);
        if fixed_sc.contains(npc_id) || TRAVELLER.contains(npc_id) {
            assert!(shop.is_none(), "{name} offers a coin checkout for Station Cash stock");
            continue;
        }
        let Some(shop) = shop else {
            no_shop.insert(*npc_id);
            continue;
        };
        let expected = priced_stock(&vendors, &prices, *npc_id);
        assert!(
            !expected.is_empty(),
            "NPC {npc_id} ({name}) offers Shop without priced stock"
        );
        for item_id in &expected {
            assert!(
                inventory.has_definition(*item_id),
                "NPC {npc_id} ({name}) item {item_id} has no runtime definition"
            );
        }

        let mut character = npc_greetings::character_at(position);
        character.zone_id = if expected.contains(&910_231) { 0 } else { zone };
        let window = open_stock(&mut game, *npc_id, name, &character, shop.id as u32, now);
        let items = stock_ids(&window);
        assert_eq!(items.len(), window.entries.len(), "duplicate stock at {name}");
        // The Sells lists use “Talen I” and “Wrist Guards”; display the actual client items.
        match *npc_id {
            9_500_000_269 => assert!(items.contains(&75_618) && items.contains(&75_628)),
            9_500_000_691 => assert!(items.contains(&76_258)),
            _ => {}
        }
        assert_eq!(items, expected, "NPC {npc_id} ({name}) missing eligible stock");
        for row in &window.entries {
            let id = row.item_id as i32;
            let p = inventory.presentation(id).unwrap();
            assert_eq!((row.name_id, row.description_id, row.icon_id, row.tint_value),
                (p.name_id as u32, p.description_id as u32, p.icon_id as u32, p.icon_tint as u32),
                "{name} item {id}: window and bag disagree");
            assert_ne!(row.icon_id, 0, "{name} item {id}: no icon");
            assert_eq!(row.members_only, matches!(id, 7885 | 10387 | 17554), "{name} item {id}");
            // The item table itself assigns apple art to several unrelated ingredients.
            if matches!(id, 2871..=2874 | 2891 | 2892 | 2901 | 2903 | 2905 | 2907) {
                assert!(!matches!(row.icon_id, 195 | 196), "{name} item {id}: apple art");
            }
            assert!(!matches!(id, 2591..=2593), "{name} advertises a Marketplace potion");
        }
        for member in [false, true] {
            // Keep each buyer below the normal bag and pet limits even at large shops.
            for batch in window.entries.chunks(32) {
                let mut buyer = game.clone();
                buyer.set_game_rules(GameRuleSet::new(MembershipState::new(member, None), RulePolicy::default()));
                buyer.handle_in_world(&[165, 0, 8, 0], &character, now).unwrap();
                for entry in batch {
                    let item = entry.item_id as i32;
                    let row = prices[&item];
                    // Gloria's three Pet Pals are sold exclusively to members.
                    if !member && matches!(item, 7885 | 10387 | 17554) {
                        let before = buyer.inventory_state().clone();
                        let pets = buyer.pets_document();
                        let packet = coin_buy_packet(*npc_id, window.fields[0], item, 1);
                        let denied = buyer.handle_in_world(&packet, &character, now + 1).unwrap();
                        assert_eq!(completions(&denied.replies)[0].result, osfr_tools::coin_shop::RESULT_NOT_A_MEMBER);
                        assert_eq!(buyer.inventory_state(), &before);
                        assert_eq!(buyer.pets_document(), pets);
                        continue;
                    }
                    let price = row["member_price_coins"].as_u64().filter(|_| member)
                        .unwrap_or_else(|| row["purchase_price_coins"].as_u64().unwrap()) as u32;
                    check_sale(&mut buyer, &character, &window, item, price, row["category_id"] == 200, now);
                    purchases += 1;
                }
            }
        }
        shops.insert(*npc_id);
    }
    assert_eq!(shops, declared, "every eligible shop must open on its own NPC");
    println!("{} shops, {purchases} verified regular and member purchases", shops.len());
    let pinned: BTreeSet<_> = NO_SHOP.iter().copied()
        .chain([THERIN, CALLAHAN, SMITTY, LAVARIUS, BULLSEYE]).collect();
    assert_eq!(no_shop, pinned, "the set of vendors without sellable stock changed");
}

const WINTER_NOON: u64 = 1_798_200_000_000; // 25 December 2026, 12 UTC
const TIGER_WINTER: u64 = 9_500_000_774;

#[test]
fn winter_party_fence_quotes_one_outfit_per_display_and_rechecks_availability() {
    use osfr_tools::npc_interaction::{MerchantBuyRequestV2, decode_merchant_list_66_42, encode_merchant_buy_66_43};
    let package = luau_content::Package::new("winter-fence");
    let mut state = Gameplay::load(&package.0, None).unwrap().state();
    let wallet = state.sc_wallet.get_or_insert_with(Default::default);
    wallet.welcomed = true;
    wallet.balance = 500;
    let mut base = Gameplay::load(&package.0, Some(state)).unwrap();
    let at = npc_quest_chain::character_at(0, npc_quest_chain::content_position("snowhill.json", TIGER_WINTER));
    base.set_event_clock(Some(WINTER_NOON));
    base.bind_npc_quest_catalogue(&content_dir(), at.guid).unwrap();
    base.set_world_dir(Some(package.0.clone())).unwrap();
    base.initialize_world(&at, NOW).unwrap();
    for gender in [1, 2] {
        let mut game = base.clone();
        let mut identity = adventurer::identity(&package.0);
        identity.gender = gender;
        game.apply_identity(&identity).unwrap();
        game.set_game_rules(GameRuleSet::new(MembershipState::new(gender == 2, None), RulePolicy::default()));
        for (guid, sku, fits, icon) in [
            (100_000_033_791u64, 76542, 2, 5677), (100_000_033_792, 76545, 2, 5680),
            (100_000_033_793, 76546, 2, 5681), (100_000_033_797, 76548, 1, 5703),
            (100_000_033_798, 76607, 1, 5781), (100_000_033_799, 76552, 0, 5839),
        ] {
            let mut buyer = game.clone();
            let mut click = vec![26, 0, 8, 0];
            click.extend(guid.to_le_bytes());
            click.push(0);
            let opened = buyer.handle_in_world(&click, &at, NOW + 100).unwrap();
            let packet = opened.replies.iter().find(|p| p.starts_with(&[66, 0, 42, 0]))
                .unwrap_or_else(|| panic!("no winter display {guid}"));
            let list = decode_merchant_list_66_42(packet).unwrap();
            let [row] = list.group.entries.as_slice() else { panic!("ambiguous display {guid}"); };
            assert_eq!((row.first_item_id, row.icon_id), (sku, icon));
            assert_eq!(row.can_buy, fits == 0 || fits == gender, "{sku}");
            let buy = encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
                initial_dwords: [row.item_id, 1],
                context_dwords: [guid as u32, (guid >> 32) as u32, (NOW + 100) as u32],
                context_bytes: b"en_US".to_vec(),
                trailing_dwords: [0, 0, 77],
            }).unwrap();
            if fits == 0 {
                let mut far = at.clone();
                far.position[0] += 100.0;
                let mut away = buyer.clone();
                away.handle_in_world(&buy, &far, NOW + 200).unwrap();
                assert_eq!(away.state().sc_wallet.unwrap().balance, 500);
                let mut late = buyer.clone();
                late.set_event_clock(Some(WINTER_NOON + 86_400_000)); // still Snow Days
                late.handle_in_world(&buy, &at, NOW + 200).unwrap();
                assert_eq!(late.state().sc_wallet.unwrap().balance, 500);
                let reply = late.handle_in_world(&click, &at, NOW + 300).unwrap();
                assert!(!reply.replies.iter().any(|p| p.starts_with(&[66, 0, 42, 0])));
            }
            buyer.handle_in_world(&buy, &at, NOW + 200).unwrap();
            buyer.handle_in_world(&buy, &at, NOW + 300).unwrap();
            let paid = if !row.can_buy { 0 } else if gender == 2 { 45 } else { 50 };
            assert_eq!(buyer.state().sc_wallet.unwrap().balance, 500 - paid, "{sku}");
            assert_eq!(count_definition(buyer.inventory_state(), sku as i32) as u32, u32::from(row.can_buy));
        }
    }
}

#[test]
fn winter_party_is_not_a_luau_and_rewards_only_worn_holiday_gear_once_per_run() {
    use npc_quest_chain as q;
    use osfr_tools::quest_engine::QuestStatus;
    let package = luau_content::Package::new("winter-gift");
    let (host, id) = (TIGER_WINTER, 3_958_672);
    let at = q::character_at(0, q::content_position("snowhill.json", host));
    let load = |state, date| {
        let mut game = Gameplay::load(&package.0, state).unwrap();
        game.set_event_clock(Some(date));
        game.bind_npc_quest_catalogue(&content_dir(), at.guid).unwrap();
        game.set_world_dir(Some(package.0.clone())).unwrap();
        game.open_quests_directly();
        game
    };
    let mut game = load(None, WINTER_NOON);
    q::offer(&mut game, &at, host, id, NOW);
    q::accept(&mut game, &at, id, NOW + 10);
    let profile = game.active_profile().unwrap();
    let mut bag = Inventory::load(&package.0, Some(game.inventory_state().clone())).unwrap();
    bag.grant(0, 76541, 1).unwrap(); // a free tacky sweater in the bag is not worn
    bag.grant(0, 15714, 1).unwrap();
    bag.equip_owned_definition(15714, profile).unwrap();
    game.adopt_trade_inventory(bag.state().clone()).unwrap();
    let reminder = q::talk(&mut game, &at, host, NOW + 20);
    assert!(reminder.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0]) && p[4..8] == 424752u32.to_le_bytes()));
    assert_eq!(q::pending_turnin(&game), None);
    let wrong = game.inventory_state().clone();
    for piece in [76578, 76607, 76541] {
        let mut worn = game.clone();
        if piece != 76541 { bag.grant(0, piece, 1).unwrap(); }
        bag.equip_owned_definition(piece, profile).unwrap();
        worn.adopt_trade_inventory(bag.state().clone()).unwrap();
        q::talk(&mut worn, &at, host, NOW + 30);
        assert_eq!(q::pending_turnin(&worn), Some(id), "{piece}");
        if piece == 76541 { game = worn; }
    }
    let end = q::quest_end_reply(id);
    let prizes = |game: &Gameplay| {
        let bag = game.inventory_state();
        bag.coins + 15 * [76621, 76624, 76627].into_iter().map(|item| count_definition(bag, item) as u32).sum::<u32>()
    };
    let before = prizes(&game);
    let mut expired = game.clone();
    expired.set_event_clock(Some(WINTER_NOON + 86_400_000));
    expired.tick(&at, NOW + 2000).unwrap();
    q::send(&mut expired, &at, &end, NOW + 2100);
    assert_eq!(q::pending_turnin(&expired), None);
    assert_eq!(prizes(&expired), before);
    let mut changed = game.clone();
    changed.adopt_trade_inventory(wrong).unwrap();
    q::send(&mut changed, &at, &end, NOW + 40);
    assert_eq!(prizes(&changed), before);
    assert_eq!(q::pending_turnin(&changed), Some(id));
    q::send(&mut game, &at, &end, NOW + 50);
    assert_eq!(q::quest_status(&game, id), QuestStatus::Completed);
    assert_eq!(prizes(&game), before + 15);
    assert_eq!(count_definition(game.inventory_state(), 76630), 0);
    let saved = serde_json::to_value(game.state()).unwrap();
    let mut same = load(Some(serde_json::from_value(saved.clone()).unwrap()), WINTER_NOON);
    q::talk(&mut same, &at, host, NOW + 60);
    assert_eq!(q::pending_offer(&same), None);
    assert_eq!(prizes(&same), before + 15);
    let mut next = load(Some(serde_json::from_value(saved).unwrap()), WINTER_NOON + 365 * 86_400_000);
    q::offer(&mut next, &at, host, id, NOW + 70);
    q::accept(&mut next, &at, id, NOW + 80);
    assert_eq!(next.state().npc_quests.unwrap().quests[&id].counts, [1, 0]);
}

#[test]
fn luau_requires_current_clothing_and_pays_once_per_local_party_across_reconnects() {
    use npc_quest_chain as q;
    use osfr_tools::{players::SessionId, quest_engine::QuestStatus,
        world_events::{WorldEvents, luau::{PUBLIC, SITES}}};
    let package = luau_content::Package::new("luau-favor");
    let site = SITES[2];
    let (host, id) = (site.host(), site.quest());
    let player = q::character_at(0, q::content_position("seaside.json", host));
    let load = |state| {
        let mut game = Gameplay::load(&package.0, state).unwrap();
        game.bind_npc_quest_catalogue(&content_dir(), player.guid).unwrap();
        game.open_quests_directly();
        game
    };
    let mut game = load(None);
    let mut world = WorldEvents::default();
    let lend = |game: &mut Gameplay, world: &WorldEvents| {
        game.lend_luaus(world.parties(), world.luau_access(SessionId(1), PUBLIC, NOW));
    };
    world.start_luau(SITES[1], NOW);
    lend(&mut game, &world);
    q::talk(&mut game, &player, host, NOW);
    assert_eq!(q::pending_offer(&game), None, "the Sanctuary party is not Seaside's");
    world.start_luau(site, NOW);
    lend(&mut game, &world);
    q::offer(&mut game, &player, host, id, NOW + 10);
    q::accept(&mut game, &player, id, NOW + 20);
    let profile = game.active_profile().unwrap();
    let mut bag = Inventory::load(&package.0, Some(game.inventory_state().clone())).unwrap();
    bag.grant(0, 15714, 1).unwrap();
    let unworn = bag.state().clone();
    game.adopt_trade_inventory(unworn.clone()).unwrap();
    let reminder = q::talk(&mut game, &player, host, NOW + 30);
    assert!(reminder.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])
        && p[4..8] == 422851u32.to_le_bytes()));
    assert_eq!(q::pending_turnin(&game), None);
    bag.equip_owned_definition(15714, profile).unwrap();
    game.adopt_trade_inventory(bag.state().clone()).unwrap();
    q::talk(&mut game, &player, host, NOW + 40);
    assert_eq!(q::pending_turnin(&game), Some(id));
    let mut expired = game.clone();
    let end = q::quest_end_reply(id);
    expired.lend_luaus(Default::default(), Default::default());
    q::send(&mut expired, &player, &end, NOW + 50);
    assert_eq!(q::quest_status(&expired, id), QuestStatus::Abandoned);
    assert_eq!(q::pending_turnin(&expired), None);
    game.adopt_trade_inventory(unworn).unwrap();
    q::send(&mut game, &player, &end, NOW + 51);
    assert_eq!(q::pending_turnin(&game), Some(id));
    game.adopt_trade_inventory(bag.state().clone()).unwrap();
    let mut away = player.clone();
    away.position[0] += 80.0;
    q::send(&mut game, &away, &end, NOW + 52);
    assert_eq!(q::pending_turnin(&game), Some(id));
    let prizes = |game: &Gameplay| {
        let bag = game.inventory_state();
        bag.coins + 15 * [57023, 57024, 57026].into_iter().map(|item| count_definition(bag, item) as u32).sum::<u32>()
    };
    let before = prizes(&game);
    q::send(&mut game, &player, &end, NOW + 60);
    assert_eq!(q::quest_status(&game, id), QuestStatus::Completed);
    assert_eq!(prizes(&game), before + 15);
    assert_eq!(count_definition(game.inventory_state(), 450), 0);
    let mut game = load(Some(serde_json::from_value(serde_json::to_value(game.state()).unwrap()).unwrap()));
    lend(&mut game, &world);
    q::send(&mut game, &player, &end, NOW + 70);
    q::talk(&mut game, &player, host, NOW + 80);
    assert_eq!(q::pending_offer(&game), None);
    assert_eq!(prizes(&game), before + 15);
    let mut next = WorldEvents::default();
    next.start_luau(site, NOW);
    lend(&mut game, &next);
    q::offer(&mut game, &player, host, id, NOW + 90);
    q::accept(&mut game, &player, id, NOW + 100);
    assert_eq!(game.state().npc_quests.unwrap().quests[&id].counts, [1, 0]);
}
fn check_sale(
    buyer: &mut Gameplay,
    character: &CharacterState,
    window: &MerchantGroupV2,
    item: i32,
    price: u32,
    pet: bool,
    now: u64,
) {
    let merchant = u64::from(window.fields[3]) | (u64::from(window.fields[4]) << 32);
    let old = buyer.inventory_state();
    let coins = old.coins;
    let count = count_definition(old, item);
    let adoptions = |game: &Gameplay| {
        game.pets_document().iter().flat_map(|r| r["pets"].as_array()).flatten()
            .filter(|p| p["adoption_item_definition_id"] == item).count()
    };
    let pets = pet.then(|| adoptions(buyer));
    let packet = coin_buy_packet(merchant, window.fields[0], item, 1);
    if item == 910_231 {
        use osfr_tools::{players::SessionId, world_events::{WorldEvents, luau::PUBLIC}};
        let world = WorldEvents::default();
        let denied = buyer.handle_in_world(&packet, character, now).unwrap();
        assert_ne!(completions(&denied.replies)[0].result, 1, "no payment without a host");
        assert_eq!(buyer.inventory_state().coins, coins);
        buyer.lend_luaus(world.parties(), world.luau_access(SessionId(1), PUBLIC, now));
    }
    let sale = buyer.handle_in_world(&packet, character, now + 1).unwrap();
    let receipts = completions(&sale.replies);
    assert_eq!(receipts.len(), 1, "{merchant} item {item}");
    let receipt = &receipts[0];
    assert_eq!((receipt.result, receipt.kind, receipt.definition, receipt.quantity, receipt.price),
        (1, 1, item, 1, price), "{merchant} item {item}");
    let after = buyer.inventory_state();
    assert!(sale.changed);
    assert_eq!(after.coins, coins - price, "{merchant} item {item}: wrong debit");
    if item == 910_231 {
        assert_eq!(count_definition(after, item), 0);
        assert_eq!(buyer.take_luau().unwrap().host(), merchant);
    } else if let Some(before) = pets {
        assert_eq!(adoptions(buyer), before + 1, "{merchant}: adoption {item}");
        assert_eq!(count_definition(after, item), count, "unconsumed adoption {item}");
    } else {
        assert_eq!(count_definition(after, item), count + 1, "{merchant} item {item}: delivery");
    }
}

fn open_stock(
    game: &mut Gameplay,
    npc_id: u64,
    name: &str,
    character: &CharacterState,
    choice: u32,
    now: u64,
) -> MerchantGroupV2 {
    let group = read_stock(game, npc_id, name, character, choice, now);
    for entry in &group.entries {
        assert!(entry.can_buy, "NPC {npc_id} ({name}) row {} unexpectedly locked", entry.item_id);
    }
    group
}

fn read_stock(
    game: &mut Gameplay,
    npc_id: u64,
    name: &str,
    character: &CharacterState,
    choice: u32,
    now: u64,
) -> MerchantGroupV2 {
    game.handle_in_world(&interact(npc_id), character, now)
        .unwrap_or_else(|error| panic!("NPC {npc_id} ({name}) 26/8 through gameplay: {error}"));
    let outcome = game
        .handle_in_world(&select(npc_id, choice), character, now)
        .unwrap_or_else(|error| panic!("NPC {npc_id} ({name}) 26/10 through gameplay: {error}"));
    let packet = outcome.replies.iter()
        .find(|packet| packet.starts_with(&[165, 0, 10, 0]))
        .unwrap_or_else(|| panic!("NPC {npc_id} ({name}) answered no 165/10 window"));
    let group = decode_coin_merchant_list_165_10(packet)
        .unwrap_or_else(|error| panic!("NPC {npc_id} ({name}) 165/10 layout: {error:?}"));
    assert!(!group.entries.is_empty(), "NPC {npc_id} ({name}) opened an empty 165/10 window");
    assert_eq!(u64::from(group.fields[3]) | (u64::from(group.fields[4]) << 32), npc_id);
    for entry in &group.entries {
        assert_ne!(entry.name_id, 0, "NPC {npc_id} ({name}) row {} has no name", entry.item_id);
    }
    group
}

fn stock_ids(group: &MerchantGroupV2) -> BTreeSet<i32> {
    group.entries.iter().map(|e| i32::try_from(e.item_id).unwrap()).collect()
}

fn counter_window(game: &mut Gameplay, guid: u64, player: &CharacterState, now: u64) -> MerchantGroupV2 {
    let menu = npc_quest_chain::interact(game, player, guid, now);
    let choice = npc_quest_chain::menu_option(&menu, 30_139);
    let packet = menu.replies.iter().find(|p| p.starts_with(&[26, 0, 9, 0])).unwrap();
    assert_eq!(packet[12], 1, "single Coin Shop action should auto-select for {guid}");
    let opened = game.handle_in_world(&select(guid, choice as u32), player, now + 1).unwrap();
    let window = opened.replies.iter().find(|p| p.starts_with(&[165, 0, 10, 0]))
        .unwrap_or_else(|| panic!("no merchant window for {guid}"));
    let group = decode_coin_merchant_list_165_10(window).unwrap();
    assert_eq!(u64::from(group.fields[3]) | (u64::from(group.fields[4]) << 32), guid);
    group
}

#[test]
fn seaside_coin_counters_route_the_drawn_actor_and_sell_only_their_own_stock() {
    const PINKY: u64 = 100_000_001_793;
    const MYSTIC: u64 = 100_000_001_797;
    let release = content_dir().with_file_name("release");
    let mut state = Gameplay::load(&release, None).unwrap().state();
    state.inventory.coins = 1_000;
    let mut base = Gameplay::load(&release, Some(state)).unwrap();
    base.set_game_rules(GameRuleSet::new(MembershipState::new(false, None), RulePolicy::default()));
    let mut identity = adventurer::identity(&release);
    identity.attachments.clear();
    for (gender, first, other) in [(2, 36_030, 36_036), (1, 36_036, 36_030)] {
        let mut game = base.clone();
        identity.gender = gender;
        game.apply_identity(&identity).unwrap();
        for (guid, name_id, item, price, foreign, now) in [
            (PINKY, 116_039, 175, 5, first, NOW),
            (MYSTIC, 45_796, first, 270, other, NOW + 10),
        ] {
            let (shown, position) = game.npc_table().unwrap().actor_name_at(guid).unwrap();
            assert_eq!(shown, name_id);
            let player = npc_greetings::character_at(position);
            let group = counter_window(&mut game, guid, &player, now);
            let expected = if guid == PINKY {
                BTreeSet::from([175, 176, 2173])
            } else {
                (first..first + 6).collect()
            };
            assert_eq!(stock_ids(&group), expected);
            assert!(group.entries.iter().all(|row| row.can_buy));

            // Neither a different shop's stock nor a hidden wing card can be ordered by ID.
            let before = game.inventory_state().clone();
            for forged in [
                coin_buy_packet(guid, group.fields[0], foreign, 1),
                gateway_vendor::vendor_buy_packet(123, foreign, 1),
            ] {
                game.handle_in_world(&forged, &player, now + 2).unwrap();
                assert_eq!(game.inventory_state(), &before);
            }
            check_sale(&mut game, &player, &group, item, price, false, now + 3);
        }
    }
}

#[test]
fn named_coin_counters_open_nonempty_windows_at_their_own_world_positions() {
    let mut game = buyer_at_rank(&content_dir().with_file_name("release"), 20);
    let vendors = read_json(&content_dir().join("vendors.json"));
    for shelf in vendors["counter_stock"].as_array().unwrap() {
        for actor in shelf["actors"].as_array().unwrap() {
            let guid = actor["spawn_guid"].as_u64().unwrap();
            let position = game.npc_table().unwrap().actor_position(guid).unwrap();
            let player = npc_greetings::character_at(position);
            let group = counter_window(&mut game, guid, &player, NOW);
            assert!(group.entries.iter().any(|row| row.can_buy), "no eligible stock for {guid}");
        }
    }
}

#[test]
fn callahan_sells_the_diploma_only_while_the_debt_is_unpaid() {
    use npc_quest_chain as q;
    use osfr_tools::quest_engine::QuestStatus;
    const DEBT: u32 = 3_090_033;
    const SHOP: u32 = 30_139;
    let fixture = q::Fixture::new().with_bulk_quests();
    let mut state = fixture.game(None).state();
    q::seed_active_profile(&mut state, 11, &[1]);
    state.profiles.as_mut().unwrap().experience.insert(11, 1900);
    for id in [3_090_027, 3_090_029, 3_090_030, 3_090_031, 3_090_032] {
        q::seed_quest(&mut state, id, QuestStatus::Completed, &[]);
    }
    state.inventory.coins = 200;
    let mut game = fixture.game(Some(state));
    let member = GameRuleSet::new(MembershipState::new(true, None), RulePolicy::default());
    game.set_game_rules(member.clone());
    let player = q::character_at(0, q::content_position("seaside.json", CALLAHAN));
    assert_eq!(q::find_menu_option(&q::interact(&mut game, &player, CALLAHAN, NOW), SHOP), None);
    q::offer(&mut game, &player, CALLAHAN, DEBT, NOW + 10);
    q::accept(&mut game, &player, DEBT, NOW + 20);
    let menu = q::interact(&mut game, &player, CALLAHAN, NOW + 30);
    let window = open_stock(&mut game, CALLAHAN, "Doctor Callahan", &player,
        q::menu_option(&menu, SHOP) as u32, NOW + 31);
    assert_eq!(stock_ids(&window), BTreeSet::from([DIPLOMA]));
    let order = coin_buy_packet(CALLAHAN, window.fields[0], DIPLOMA, 1);
    let mut stale = game.clone();
    q::send(&mut stale, &player, &q::quest_abandon(DEBT), NOW + 33);
    q::send(&mut stale, &player, &order, NOW + 34);
    assert_eq!(stale.inventory_state(), game.inventory_state());

    check_sale(&mut game, &player, &window, DIPLOMA, 100, false, NOW + 40);
    assert_eq!(q::counts(&game, DEBT), [1, 0]);
    // There is enough money for another copy; only the journal gate rejects this.
    q::send(&mut game, &player, &order, NOW + 42);
    assert_eq!(game.inventory_state().coins, 100);
    assert_eq!(count_definition(game.inventory_state(), DIPLOMA), 1);
    let mut game = fixture.reload_serialized(&game);
    game.set_game_rules(member);
    assert_eq!(q::find_menu_option(&q::interact(&mut game, &player, CALLAHAN, NOW + 50), SHOP), None);
    // An already-paid student must not pay again after dropping the quest.
    q::send(&mut game, &player, &q::quest_abandon(DEBT), NOW + 51);
    q::offer(&mut game, &player, CALLAHAN, DEBT, NOW + 52);
    q::accept(&mut game, &player, DEBT, NOW + 54);
    assert_eq!(q::counts(&game, DEBT), [1, 0]);
    let cutters = count_definition(game.inventory_state(), 48_323);
    q::talk(&mut game, &player, CALLAHAN, NOW + 60);
    q::release_end_screen(&mut game, &player, DEBT, CALLAHAN, 76_267, NOW + 62);
    q::send(&mut game, &player, &q::quest_end_reply(DEBT), NOW + 63);
    assert_eq!(q::quest_status(&game, DEBT), QuestStatus::Completed);
    fixture.paid_save(&game, &player, DEBT, 1, "shop");
    assert_eq!(count_definition(game.inventory_state(), DIPLOMA), 1);
    assert_eq!(count_definition(game.inventory_state(), 48_323), cutters + 1);
}

#[test]
fn smitty_sells_one_polished_handle_only_after_the_brawler_briefing() {
    use npc_quest_chain as q;
    use osfr_tools::quest_engine::QuestStatus;
    const DUES: u32 = 3_030_043;
    const SHOP: u32 = 30_139;
    const HANDLE: i32 = 48_327;
    let fixture = q::Fixture::new().with_bulk_quests();
    let mut state = fixture.game(None).state();
    q::seed_active_profile(&mut state, 43, &[1]);
    state.profiles.as_mut().unwrap().experience.insert(43, 1900);
    q::seed_quest(&mut state, 3_030_041, QuestStatus::Completed, &[1, 1, 1]);
    q::seed_quest(&mut state, DUES, QuestStatus::Active, &[10, 10, 0, 0, 0]);
    state.inventory.coins = 24_000;
    let mut game = fixture.game(Some(state));
    game.set_game_rules(GameRuleSet::new(MembershipState::new(true, None), RulePolicy::default()));
    let player = q::character_at(0, q::content_position("snowhill.json", SMITTY));
    assert_eq!(q::find_menu_option(&q::interact(&mut game, &player, SMITTY, NOW), SHOP), None);
    let briefing = q::talk(&mut game, &player, SMITTY, NOW + 10);
    assert_eq!(q::dialogue_body(&briefing), 130_867);
    q::send(&mut game, &player, &q::dialogue_choice(1), NOW + 12);
    assert_eq!(q::counts(&game, DUES), [10, 10, 1, 0, 0]);
    let menu = q::interact(&mut game, &player, SMITTY, NOW + 20);
    let window = open_stock(&mut game, SMITTY, "Smitty", &player,
        q::menu_option(&menu, SHOP) as u32, NOW + 21);
    assert_eq!(stock_ids(&window), BTreeSet::from([HANDLE]));
    let order = coin_buy_packet(SMITTY, window.fields[0], HANDLE, 1);
    let mut abandoned = game.clone();
    q::send(&mut abandoned, &player, &q::quest_abandon(DUES), NOW + 23);
    q::send(&mut abandoned, &player, &order, NOW + 24);
    assert_eq!(abandoned.inventory_state(), game.inventory_state());

    check_sale(&mut game, &player, &window, HANDLE, 12_000, false, NOW + 30);
    assert_eq!(q::counts(&game, DUES), [10, 10, 1, 1, 0]);
    q::send(&mut game, &player, &order, NOW + 32);
    assert_eq!(game.inventory_state().coins, 12_000);
    assert_eq!(count_definition(game.inventory_state(), HANDLE), 1);
    assert_eq!(q::find_menu_option(&q::interact(&mut game, &player, SMITTY, NOW + 40), SHOP), None);
}

fn quote(packets: &[Vec<u8>], id: i32) -> piece_096::ItemDefinition {
    use piece_096::{InitMessage, TypedWriter, decode_payload};
    packets.iter().filter(|p| p.starts_with(&[35, 0, 37, 0])).find_map(|p| {
        let InitMessage::ItemDefinitions(batch) = decode_payload(TypedWriter::ItemDefinitions.slot(), p).unwrap()
            else { panic!("wrong 35/37 layout") };
        batch.items.into_iter().find(|row| row.id == id)
    }).unwrap()
}

#[test]
fn pc_icons_repair_silver_ore_and_identified_fixtures_only() {
    let release = content_dir().with_file_name("release");
    let mut inventory = Inventory::load(&release, None).unwrap();
    let grant = inventory.grant(0, 2742, 1).unwrap();
    let ore = quote(&grant.replies, 2742);
    assert_eq!((ore.name_id, ore.icon_id), (21941, 686));
    for id in 23627..=23634 {
        let row = inventory.presentation(id).unwrap();
        assert_eq!((row.icon_id, row.icon_tint), (686, 118), "silver collection {id}");
    }
    let flakes = inventory.presentation(2725).unwrap();
    assert_eq!((flakes.name_id, flakes.icon_id), (23237, 686)); // Frosted Snow Flakes
    for (id, icon) in [
        (16024, 6837), (16843, 6830), (16844, 6831), (16873, 6664),
        (18162, 6445), (18163, 6814), (18165, 6815), (18166, 6816), (18170, 6786),
    ] {
        assert_eq!(inventory.presentation(id).unwrap().icon_id, icon, "fixture {id}");
    }
    for id in 825..=829 {
        assert_eq!(inventory.presentation(id).unwrap().icon_id, 189, "no model for {id}");
    }
}

#[test]
fn coin_shop_wind_wheels_keep_their_model_art_and_tint() {
    let release = content_dir().with_file_name("release");
    let mut game = Gameplay::load(&release, None).unwrap();
    let mut lists = osfr_tools::startup_snapshot::StartupSnapshot::load(
        &content_dir().join("startup/snapshot.json"),
    ).unwrap().catalogues.coin_store;
    game.adopt_coin_store_lists(&mut lists);
    let player = reference_character_at([0.; 3]);
    let before = game.inventory_state().clone();
    let redraw = game.handle_in_world(&[165, 0, 8, 0], &player, NOW).unwrap();
    assert!(!redraw.changed);
    let stock = redraw.replies.iter().find(|p| p.starts_with(&[165, 0, 9, 0])).unwrap();
    let mut request = vec![165, 0, 2, 0, 3, 0, 0, 0];
    for id in 18117i32..=18119 {
        let mut offers = stock[8..].chunks_exact(19).filter(|r| r[..4] == id.to_le_bytes());
        let offer = offers.next().unwrap();
        assert_eq!(&offer[16..], &[0, 0, 0], "unavailable Wind Wheel {id}");
        assert!(offers.next().is_none(), "duplicate Wind Wheel {id}");
        request.extend(id.to_le_bytes());
    }
    let response = game.handle_in_world(&request, &player, NOW + 1).unwrap();
    assert!(!response.changed);
    let ack = response.replies.iter().position(|p| p.starts_with(&[165, 0, 3, 0, 1])).unwrap();
    for (id, icon, model) in [
        (18117, 6765, "hsg_deco_wheel_01.adr"),
        (18118, 6766, "hsg_deco_wheel_02.adr"),
        (18119, 6766, "hsg_deco_wheel_02.adr"),
    ] {
        let row = quote(&response.replies[..ack], id);
        assert_eq!((row.name_id, row.icon_id, row.category_id), (147946, icon, 57));
        assert_eq!((row.cost, row.member_discount), (750, 10));
        assert_eq!(row.model_name, model);
        assert_eq!(row.is_tintable, id == 18119);
        let texture = if id == 18119 { "fun-windwheeltint-L1" } else { "fun-windwheel-L1" };
        assert_eq!(row.texture_alias, texture);
    }
    assert_eq!(game.inventory_state(), &before);

    // A pack with its own valid image must keep it even on the exact tintable model.
    let scratch = scratch::Scratch::new("wind-wheel-art");
    fs::copy(release.join("inventory.json"), scratch.path().join("inventory.json")).unwrap();
    let mut table = read_json(&release.join("item-table-supplement.json"));
    table["resell_values"] = serde_json::json!({});
    table["pc_name_ids"] = serde_json::json!({});
    table["rows"] = serde_json::json!([[
        18119, [147946, 1114, 6765, 0, 750, 0, 0, 0, 0, 1, 57, 0, 0, 0, 1, 0, 0, 0, -1, 10, 0, 0, 96],
        "hsg_deco_wheel_02.adr", "fun-windwheeltint-L1", "dyetint"
    ]]);
    fs::write(scratch.path().join("item-table-supplement.json"), serde_json::to_vec(&table).unwrap()).unwrap();
    let custom = Inventory::load(scratch.path(), None).unwrap();
    assert_eq!(custom.presentation(18119).unwrap().icon_id, 6765);
    eprintln!("wind-wheel: 18117/18118/18119 stock, definitions, tint and alternate art verified");
}

#[test]
fn wind_wheel_capture_stays_intact_while_editor_repairs_its_copy() {
    use osfr_tools::housing_native::FixtureItemList;
    use sha2::{Digest, Sha256};

    let scratch = scratch::Scratch::new("wind-wheel-capture");
    let release = content_dir().with_file_name("release");
    let dir = scratch.path();
    for name in ["profiles.json", "job_xp_curve.json", "item-table.json", "item-table-supplement.json"] {
        fs::copy(release.join(name), dir.join(name)).unwrap();
    }
    for name in ["houses.json", "housing_settings.json", "housing_fixtures.json"] {
        fs::copy(content_dir().join(name), dir.join(name)).unwrap();
    }
    // Simulate an authoritative login row with the error tile, not an alternate catalogue.
    let inventory = Inventory::load(&release, None).unwrap();
    let mut record = inventory.definition_record(18119).unwrap().to_vec();
    record[12..16].copy_from_slice(&189i32.to_le_bytes());
    let mut manifest = read_json(&release.join("inventory.json"));
    manifest["definitions"].as_array_mut().unwrap().push(serde_json::json!({
        "id": 18119, "slot": 0, "class_id": 0, "default_tint": 0, "max_stack": -1,
        "model": "hsg_deco_wheel_02.adr", "texture": "fun-windwheeltint-L1",
        "tint_alias": "dyetint", "effect": 0, "wield_type": 0,
        "serialized_hex": record.iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
        "sha256": format!("{:x}", Sha256::digest(&record))
    }));
    fs::write(dir.join("inventory.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();

    let mut game = Gameplay::load(dir, None).unwrap();
    let player = reference_character_at([0.; 3]);
    game.handle_in_world(&[127, 0, 23, 0], &player, NOW).unwrap();
    let lot = game.own_house_lots().into_iter().find(|lot| lot.name_id == 296).unwrap();
    let mut enter = vec![127, 0, 19, 0];
    enter.extend(lot.lot_guid.to_le_bytes());
    enter.extend([0; 5]);
    game.handle_in_world(&enter, &player, NOW + 1000).unwrap();
    let loaded = game.initialize_world(&player, NOW + 2000).unwrap();
    let packet = loaded.replies.iter().find(|p| p.starts_with(&[127, 0, 43, 0])).unwrap();
    let list = FixtureItemList::decode(&packet[2..]).unwrap();
    let wheel = list.items.iter().find(|r| r.item_definition_id == 18119).unwrap();
    let selector = i32::try_from(wheel.fixture_guid).unwrap();
    assert_ne!(selector, 18119);
    let before = game.inventory_state().clone();
    let edit = game.handle_in_world(&[127, 0, 6, 0, 1], &player, NOW + 3000).unwrap();
    let tray = quote(&edit.replies, selector);
    assert_eq!((tray.name_id, tray.icon_id), (147946, 6766));
    assert!(tray.no_trade && tray.no_sale);
    assert_eq!(game.inventory_state(), &before);
    assert_eq!(quote(&[game.definitions_packet().unwrap()], 18119).icon_id, 189);
    eprintln!("wind-wheel: captured 189 preserved, editor copy 6766 verified");
}

#[test]
fn wind_wheel_grant_and_owned_relog_keep_the_shop_image() {
    let release = content_dir().with_file_name("release");
    let mut inventory = Inventory::load(&release, None).unwrap();
    let coins = inventory.state().coins;
    let grant = inventory.grant(0, 18119, 1).unwrap();
    let received = quote(&grant.replies, 18119);
    assert_eq!((received.icon_id, received.cost, received.member_discount), (6766, 750, 10));
    assert!(received.is_tintable);
    let restored = Inventory::load(&release, Some(inventory.state().clone())).unwrap();
    assert_eq!(restored.state().coins, coins);
    assert_eq!(count_definition(restored.state(), 18119), 1);
    assert_eq!(quote(&[restored.definitions_packet()], 18119), received);
    eprintln!("wind-wheel: grant and owned login definition verified");
}

#[test]
fn farm_coin_shop_quotes_single_topsoil_with_the_same_art_as_the_soil_bags() {
    let mut game = Gameplay::load(&content_dir().with_file_name("release"), None).unwrap();
    let mut request = vec![165, 0, 2, 0, 4, 0, 0, 0];
    let offers = [(77_745i32, 8070, 100), (78_660, 5_103_094, 6),
        (78_661, 5_103_096, 23), (78_662, 5_103_098, 39)];
    for (id, ..) in offers { request.extend(id.to_le_bytes()); }
    let player = reference_character_at([0.; 3]);
    let preview = game.handle_in_world(&request, &player, NOW).unwrap();
    assert!(!preview.changed);
    for (id, name, price) in offers {
        let row = quote(&preview.replies, id);
        assert_eq!((row.name_id, row.icon_id, row.category_id), (name, 7143, 301));
        assert_eq!((row.cost, row.member_discount), (price, 10));
    }
}

fn check_dynamic_stock(game: &mut Gameplay, player: &CharacterState, now: u64, ids: &[i32], wanted: &[i32]) {
    let out = npc_quest_chain::send(game, player, &[165, 0, 8, 0], now);
    let update = out.replies.iter().find(|p| p.starts_with(&[165, 0, 9, 0])).unwrap();
    for &id in ids {
        let row = update[8..].chunks_exact(19).find(|r| r[..4] == id.to_le_bytes()).unwrap();
        assert_eq!(row[16], u8::from(!wanted.contains(&id)), "BuyDisabled {id}");
        assert_eq!(row[18], 1, "the gamedock must never offer {id}");
    }
}

#[test]
fn lavarius_sells_one_orb_after_osgoods_briefing_and_osgood_exchanges_it_once() {
    use npc_quest_chain as q;
    use osfr_tools::{
        coin_shop::{RESULT_INSUFFICIENT_COINS, RESULT_SERVICE_UNAVAILABLE, RESULT_SUCCESS},
        quest_engine::QuestStatus,
        startup_snapshot::StartupSnapshot,
    };

    const PARTS: u32 = 3_160_034;
    const KARIN: u64 = 9_000_000_126;
    const OSGOOD: u64 = 9_000_000_164;
    const WAND: i32 = 48_319;
    const SHOP: u32 = 30_139;
    let fixture = q::Fixture::new().with_bulk_quests();
    let mut state = fixture.game(None).state();
    q::seed_active_profile(&mut state, 12, &[1]);
    state.profiles.as_mut().unwrap().experience.insert(12, 1900);
    for id in [3_160_017, 3_160_019, 3_160_024, 3_160_026, 3_160_029, 3_160_030, 3_160_032, 3_160_033] {
        q::seed_quest(&mut state, id, QuestStatus::Completed, &[]);
    }
    state.inventory.coins = 24_000; // A duplicate would be affordable.
    let mut game = fixture.game(Some(state));
    let member = GameRuleSet::new(MembershipState::new(true, None), RulePolicy::default());
    game.set_game_rules(member.clone());
    let mut lists = StartupSnapshot::load(&content_dir().join("startup/snapshot.json"))
        .unwrap().catalogues.coin_store;
    game.adopt_coin_store_lists(&mut lists);
    let at = |npc| q::character_at(0, q::content_position("sanctuary.json", npc));
    let (karin, osgood, player) = (at(KARIN), at(OSGOOD), at(LAVARIUS));
    let shop_option = |game: &mut Gameplay, now| {
        q::find_menu_option(&q::interact(game, &player, LAVARIUS, now), SHOP)
    };
    let brief = |game: &mut Gameplay, now: u64| {
        q::offer(game, &karin, KARIN, PARTS, now);
        q::accept(game, &karin, PARTS, now + 3);
        assert_eq!(q::counts(game, PARTS), [0, 0, 0]);
        assert_eq!(shop_option(game, now + 4), None);
        let page = q::talk(game, &osgood, OSGOOD, now + 5);
        assert_eq!(q::dialogue_body(&page), 116_591);
        assert_eq!(q::counts(game, PARTS), [0, 0, 0]);
        q::send(game, &osgood, &q::dialogue_choice(1), now + 7);
    };
    check_dynamic_stock(&mut game, &player, NOW, &[ORB], &[]);
    brief(&mut game, NOW + 1);
    assert_eq!(q::counts(&game, PARTS), [1, 0, 0]);
    let choice = shop_option(&mut game, NOW + 10).unwrap();
    let open = q::send(&mut game, &player, &q::npc_select(LAVARIUS, choice), NOW + 11);
    let list = open.replies.iter().find(|p| p.starts_with(&[165, 0, 10, 0])).unwrap();
    let window = decode_coin_merchant_list_165_10(list).unwrap();
    assert_eq!(stock_ids(&window), BTreeSet::from([ORB]));
    assert!(window.entries[0].can_buy);
    let price = quote(&open.replies, ORB);
    assert_eq!((price.name_id, price.description_id, price.cost, price.member_discount),
        (384_721, 384_722, 12_000, 0));
    assert!(price.no_sale && price.no_trade);
    check_dynamic_stock(&mut game, &player, NOW + 12, &[ORB], &[ORB]);

    let context = window.fields[0];
    let buy = coin_buy_packet(LAVARIUS, context, ORB, 1);
    let before = game.inventory_state().clone();
    for packet in [
        coin_buy_packet(0, u32::MAX, ORB, 1),
        coin_buy_packet(OSGOOD, context, ORB, 1),
        coin_buy_packet(LAVARIUS, context, ORB, 2),
        coin_buy_packet(LAVARIUS, context, WAND, 1),
    ] {
        let denied = q::send(&mut game, &player, &packet, NOW + 13);
        assert_ne!(completions(&denied.replies)[0].result, RESULT_SUCCESS);
        assert_eq!(game.inventory_state(), &before);
    }
    for expired in [true, false] {
        let mut stale = game.clone();
        if expired {
            stale.set_game_rules(GameRuleSet::new(MembershipState::new(true, Some(0)), RulePolicy::default()));
        } else {
            q::send(&mut stale, &player, &q::quest_abandon(PARTS), NOW + 14);
        }
        let denied = q::send(&mut stale, &player, &buy, NOW + 15);
        assert_ne!(completions(&denied.replies)[0].result, RESULT_SUCCESS);
        assert_eq!(stale.inventory_state(), &before);
        assert_eq!(shop_option(&mut stale, NOW + 16), None);
    }
    for (coins, result) in [(11_999, RESULT_INSUFFICIENT_COINS), (12_000, RESULT_SERVICE_UNAVAILABLE)] {
        let mut blocked = game.state();
        blocked.inventory.coins = coins;
        if coins == 12_000 {
            q::fill_bag(&mut blocked);
        }
        let mut blocked = fixture.game(Some(blocked));
        blocked.set_game_rules(member.clone());
        let window = open_stock(&mut blocked, LAVARIUS, "Lavarius", &player, choice as u32, NOW + 17);
        let bag = blocked.inventory_state().clone();
        let order = coin_buy_packet(LAVARIUS, window.fields[0], ORB, 1);
        let denied = q::send(&mut blocked, &player, &order, NOW + 18);
        assert_eq!(completions(&denied.replies)[0].result, result);
        assert_eq!(blocked.inventory_state(), &bag);
        assert_eq!(q::counts(&blocked, PARTS), [1, 0, 0]);
    }

    let mut exact = game.state();
    exact.inventory.coins = 12_000;
    let mut exact = fixture.game(Some(exact));
    exact.set_game_rules(member.clone());
    open_stock(&mut exact, LAVARIUS, "Lavarius", &player, choice as u32, NOW + 19);
    let alternate = gateway_vendor::vendor_buy_packet(123, ORB, 1);
    q::send(&mut exact, &player, &alternate, NOW + 20);
    assert_eq!(exact.inventory_state().coins, 0);
    assert_eq!(count_definition(exact.inventory_state(), ORB), 1);
    assert_eq!(q::counts(&exact, PARTS), [1, 1, 0]);
    // An old journal counter cannot stand in for a missing orb after reconnect.
    let mut missing = exact.state();
    missing.inventory.items.retain(|item| item.definition_id != ORB);
    let mut missing = fixture.game(Some(missing));
    missing.set_game_rules(member.clone());
    assert_eq!(q::counts(&missing, PARTS), [1, 0, 0]);
    q::talk(&mut missing, &osgood, OSGOOD, NOW + 21);
    assert_eq!(q::pending_turnin(&missing), None);
    q::send(&mut missing, &osgood, &q::quest_end_reply(PARTS), NOW + 23);
    assert_eq!(q::quest_status(&missing, PARTS), QuestStatus::Active);
    assert_eq!(count_definition(missing.inventory_state(), WAND), count_definition(&before, WAND));

    check_sale(&mut game, &player, &window, ORB, 12_000, false, NOW + 21);
    assert_eq!(q::counts(&game, PARTS), [1, 1, 0]);
    let paid = game.inventory_state().clone();
    let orb = paid.items.iter().find(|i| i.definition_id == ORB).unwrap();
    for packet in [buy, alternate, gateway_vendor::sell_packet(LAVARIUS, orb.id, 1)] {
        q::send(&mut game, &player, &packet, NOW + 23);
        assert_eq!(game.inventory_state(), &paid);
    }
    check_dynamic_stock(&mut game, &player, NOW + 24, &[ORB], &[]);
    let mut game = fixture.reload_serialized(&game);
    game.set_game_rules(member);
    assert_eq!(q::counts(&game, PARTS), [1, 1, 0]);
    assert_eq!(shop_option(&mut game, NOW + 25), None);
    // A retained orb satisfies only the collection objective, not a fresh briefing.
    q::send(&mut game, &player, &q::quest_abandon(PARTS), NOW + 26);
    brief(&mut game, NOW + 27);
    assert_eq!(q::counts(&game, PARTS), [1, 1, 0]);
    assert_eq!(shop_option(&mut game, NOW + 35), None);
    assert_eq!(game.inventory_state(), &paid);

    q::talk(&mut game, &osgood, OSGOOD, NOW + 36);
    q::release_end_screen(&mut game, &osgood, PARTS, OSGOOD, 103_658, NOW + 38);
    assert_eq!(game.inventory_state(), &paid);
    q::send(&mut game, &osgood, &q::quest_end_reply(PARTS), NOW + 39);
    assert_eq!(q::quest_status(&game, PARTS), QuestStatus::Completed);
    fixture.paid_save(&game, &osgood, PARTS, 1, "shop");
    let done = game.inventory_state().clone();
    assert_eq!(done.coins, 12_000);
    assert_eq!(count_definition(&done, ORB), 0);
    assert_eq!(count_definition(&done, WAND), count_definition(&before, WAND) + 1);
    q::send(&mut game, &osgood, &q::quest_end_reply(PARTS), NOW + 40);
    assert_eq!(game.inventory_state(), &done);
}

#[test]
fn therin_sells_only_the_missing_crystals_and_fastvi_takes_both_once() {
    use npc_quest_chain as q;
    use osfr_tools::{
        coin_shop::{RESULT_INSUFFICIENT_COINS, RESULT_SUCCESS},
        inventory_v2_fixes::encode_definition_batch_v2,
        quest_engine::QuestStatus,
        startup_snapshot::StartupSnapshot,
    };

    const HERO: u32 = 3_150_021;
    const FASTVI: u64 = 9_000_000_085;
    const SHOP: u32 = 30_139;
    let fixture = q::Fixture::new();
    let mut state = fixture.game(None).state();
    q::seed_active_profile(&mut state, 32, &[1]);
    state.profiles.as_mut().unwrap().experience.insert(32, 1400);
    for id in [3_150_016, 3_150_019, 3_150_020] {
        q::seed_quest(&mut state, id, QuestStatus::Completed, &[]);
    }
    state.inventory.coins = 12_000;
    let mut game = fixture.game(Some(state));
    let member = GameRuleSet::new(MembershipState::new(true, None), RulePolicy::default());
    game.set_game_rules(member.clone());
    let mut lists = StartupSnapshot::load(&content_dir().join("startup/snapshot.json"))
        .unwrap().catalogues.coin_store;
    game.adopt_coin_store_lists(&mut lists);
    let player = q::character_at(0, q::content_position("snowhill.json", THERIN));
    let fastvi = q::character_at(0, q::content_position("snowhill.json", FASTVI));
    let dynamic = |game: &mut Gameplay, now, wanted: &[i32]| {
        check_dynamic_stock(game, &player, now, &[BLUE, RED], wanted);
    };
    dynamic(&mut game, NOW, &[]);
    assert_eq!(q::find_menu_option(&q::interact(&mut game, &player, THERIN, NOW), SHOP), None);
    q::offer(&mut game, &fastvi, FASTVI, HERO, NOW + 10);
    q::accept(&mut game, &fastvi, HERO, NOW + 20);
    let menu = q::interact(&mut game, &player, THERIN, NOW + 30);
    let open = q::send(&mut game, &player, &q::npc_select(THERIN, q::menu_option(&menu, SHOP)), NOW + 31);
    let list = open.replies.iter().find(|p| p.starts_with(&[165, 0, 10, 0])).unwrap();
    let window = decode_coin_merchant_list_165_10(list).unwrap();
    assert_eq!(stock_ids(&window), BTreeSet::from([BLUE, RED]));
    assert!(window.entries.iter().all(|e| e.can_buy));
    dynamic(&mut game, NOW + 32, &[BLUE, RED]);

    // Check the actual definition layout, including unchanged adjacent fields,
    // rather than inspecting the same byte offset as the writer.
    let mut request = vec![165, 0, 2, 0, 2, 0, 0, 0];
    request.extend(BLUE.to_le_bytes());
    request.extend(RED.to_le_bytes());
    let refresh = q::send(&mut game, &player, &request, NOW + 33);
    let inventory = Inventory::load(fixture.path(), None).unwrap();
    for id in [BLUE, RED] {
        let original = inventory.definition_record(id).unwrap().to_vec();
        let mut expected = quote(&[encode_definition_batch_v2(&[original], &[]).unwrap()], id);
        assert_eq!((expected.cost, expected.member_discount, expected.max_stack_size), (6000, 10, 1));
        assert!(expected.no_sale && expected.no_trade);
        expected.member_discount = 0;
        assert_eq!(quote(&open.replies, id), expected);
        assert_eq!(quote(&refresh.replies, id), expected);
    }

    let context = window.fields[0];
    let buy = |id| coin_buy_packet(THERIN, context, id, 1);
    let before = game.inventory_state().clone();
    for packet in [
        coin_buy_packet(0, u32::MAX, BLUE, 1),
        coin_buy_packet(FASTVI, context, RED, 1),
        coin_buy_packet(THERIN, context, RED, 2),
        buy(37_001), buy(37_002),
    ] {
        let out = q::send(&mut game, &player, &packet, NOW + 34);
        assert_ne!(completions(&out.replies)[0].result, RESULT_SUCCESS);
        assert_eq!(game.inventory_state(), &before);
    }
    let mut short = game.state();
    short.inventory.coins = 5_999;
    let mut poor = fixture.game(Some(short));
    poor.set_game_rules(member.clone());
    let window = open_stock(&mut poor, THERIN, "Therin", &player, q::menu_option(&menu, SHOP) as u32, NOW + 35);
    let order = coin_buy_packet(THERIN, window.fields[0], RED, 1);
    let denied = q::send(&mut poor, &player, &order, NOW + 36);
    assert_eq!(completions(&denied.replies)[0].result, RESULT_INSUFFICIENT_COINS);
    assert_eq!(poor.inventory_state().coins, 5_999);
    assert_eq!(count_definition(poor.inventory_state(), RED), 0);
    assert_eq!(q::counts(&poor, HERO), [0, 0, 0]);

    let mut stale = game.clone();
    q::send(&mut stale, &player, &q::quest_abandon(HERO), NOW + 35);
    let denied = q::send(&mut stale, &player, &buy(BLUE), NOW + 36);
    assert_ne!(completions(&denied.replies)[0].result, RESULT_SUCCESS);
    assert_eq!(stale.inventory_state(), &before);

    // The second objective can be bought first. A duplicate has enough cash
    // to succeed and so must fail on the live quest gate, not the wallet.
    let red = q::send(&mut game, &player, &buy(RED), NOW + 40);
    let sale = &completions(&red.replies)[0];
    assert_eq!((sale.result, sale.price, sale.quantity), (RESULT_SUCCESS, 6000, 1));
    assert_eq!(quote(&red.replies, RED), quote(&open.replies, RED));
    assert_eq!(game.inventory_state().coins, 6000);
    assert_eq!(q::counts(&game, HERO), [0, 1, 0]);
    let duplicate = q::send(&mut game, &player, &gateway_vendor::vendor_buy_packet(123, RED, 1), NOW + 41);
    let reply = duplicate.replies.iter().find(|p| p.starts_with(&[66, 0, 44, 0])).unwrap();
    assert_eq!(gateway_vendor::merchant_status(reply), 0);
    assert_eq!(game.inventory_state().coins, 6000);
    dynamic(&mut game, NOW + 42, &[BLUE]);

    let mut game = fixture.reload_serialized(&game);
    game.set_game_rules(member);
    assert_eq!(q::counts(&game, HERO), [0, 1, 0]);
    let menu = q::interact(&mut game, &player, THERIN, NOW + 50);
    let window = open_stock(&mut game, THERIN, "Therin", &player, q::menu_option(&menu, SHOP) as u32, NOW + 51);
    assert_eq!(stock_ids(&window), BTreeSet::from([BLUE]));
    let blue = q::send(&mut game, &player, &gateway_vendor::vendor_buy_packet(124, BLUE, 1), NOW + 52);
    let reply = blue.replies.iter().find(|p| p.starts_with(&[66, 0, 44, 0])).unwrap();
    assert_eq!(gateway_vendor::merchant_status(reply), 1);
    assert_eq!(game.inventory_state().coins, 0);
    assert_eq!(q::counts(&game, HERO), [1, 1, 0]);
    assert_eq!(q::find_menu_option(&q::interact(&mut game, &player, THERIN, NOW + 53), SHOP), None);

    q::talk(&mut game, &fastvi, FASTVI, NOW + 60);
    q::release_end_screen(&mut game, &fastvi, HERO, FASTVI, 71_506, NOW + 62);
    for id in [BLUE, RED] {
        assert_eq!(count_definition(game.inventory_state(), id), 1);
    }
    let xp = q::profile_xp(&game, 32);
    q::send(&mut game, &fastvi, &q::quest_end_reply(HERO), NOW + 63);
    assert_eq!(q::quest_status(&game, HERO), QuestStatus::Completed);
    fixture.paid_save(&game, &fastvi, HERO, 1, "shop");
    assert_eq!(q::profile_xp(&game, 32), xp + 360);
    for id in [BLUE, RED] {
        assert_eq!(count_definition(game.inventory_state(), id), 0);
    }
    let paid = game.inventory_state().clone();
    assert_eq!(count_definition(&paid, 46_493), count_definition(&before, 46_493) + 1);
    q::send(&mut game, &fastvi, &q::quest_end_reply(HERO), NOW + 64);
    assert_eq!(game.inventory_state(), &paid);
}

#[test]
fn a_visit_ending_keeps_ordinary_gear_and_its_rank_gate_on_both_purchase_paths() {
    const APRON: i32 = 75_831;
    let source = round70_content::source();
    let mut service = service();
    let id = 9_500_000_034;
    let (zone, position) = service.location(id).unwrap();
    let player = npc_greetings::character_at(position);
    let choice = service.interact(id, zone, position, None).unwrap().options
        .into_iter().find(|o| o.action == NpcAction::Shop).unwrap().id as u32;
    for rank in [13, 14] {
        let mut game = buyer_at_rank(&source, rank);
        game.set_event_clock(Some(7_199_999));
        game.tick(&player, NOW).unwrap();
        let window = read_stock(&mut game, id, "Hess", &player, choice, NOW);
        let apron = window.entries.iter().find(|row| row.item_id == APRON as u32).unwrap();
        assert_eq!(apron.can_buy, rank == 14);
        let dynamic = |game: &mut Gameplay, time| {
            game.handle_in_world(&[165, 0, 8, 0], &player, time).unwrap().replies
                .into_iter().find(|p| p.starts_with(&[165, 0, 9, 0])).unwrap()
        };
        let open = dynamic(&mut game, NOW);
        game.set_event_clock(Some(7_200_000));
        let tick = game.tick(&player, NOW + 2_000).unwrap();
        assert!(!tick.replies.iter().any(|p| p.starts_with(&[66, 0, 46, 0]) || p.starts_with(&[165, 0, 9, 0])));
        assert_eq!(dynamic(&mut game, NOW + 2_001), open);
        let before = game.inventory_state().clone();
        let mut legacy = game.clone();
        let direct = coin_buy_packet(id, window.fields[0], APRON, 1);
        let sale = game.handle_in_world(&direct, &player, NOW + 2_002).unwrap();
        let receipt = completions(&sale.replies).remove(0);
        let request = gateway_vendor::vendor_buy_packet(123, APRON, 1);
        let other = legacy.handle_in_world(&request, &player, NOW + 2_002).unwrap();
        let reply = other.replies.iter().find(|p| p.starts_with(&[66, 0, 44, 0])).unwrap();
        assert_eq!(gateway_vendor::merchant_status(reply), u32::from(rank == 14));
        assert_eq!(legacy.inventory_state(), game.inventory_state());
        if rank == 13 {
            assert_eq!(receipt.result, osfr_tools::coin_shop::RESULT_FAILURE);
            assert_eq!(game.inventory_state(), &before);
        } else {
            assert_eq!(receipt.result, osfr_tools::coin_shop::RESULT_SUCCESS);
            assert_eq!(game.inventory_state().coins, before.coins - receipt.price);
            assert!(receipt.price > 0);
            assert_eq!(count_definition(game.inventory_state(), APRON), count_definition(&before, APRON) + 1);
        }
    }
}

#[test]
fn cragara_returns_to_seaside_with_new_stock_and_rejects_the_previous_visit() {
    let scratch = scratch::Scratch::new("cragara-return");
    let release = content_dir().with_file_name("release");
    for name in ["inventory.json", "item-table.json", "item-table-supplement.json"] {
        content_copy::hard_link_or_copy(&release.join(name), &scratch.path().join(name));
    }
    let mut saved = Gameplay::load(scratch.path(), None).unwrap().state();
    saved.sc_wallet = Some(Wallet { balance: 1_000, welcomed: true, ..Wallet::default() });
    let mut game = Gameplay::load(scratch.path(), Some(saved)).unwrap();
    let mut reconnect = game.clone();
    let id = TRAVELLER[0];
    let player = npc_greetings::character_at(service().location(id).unwrap().1);
    let open = |game: &mut Gameplay, now| {
        let click = game.handle_in_world(&interact(id), &player, now).unwrap();
        assert!(!click.replies.iter().any(|p| p.starts_with(&[165, 0, 10, 0])));
        let window = click.replies.iter().find(|p| p.starts_with(&[66, 0, 42, 0])).unwrap();
        decode_merchant_list_66_42(window).unwrap().group
    };
    // This bundle is for sale on both visits: a stale order must not fail merely
    // because the returning merchant no longer carries the requested item.
    let buy = |group: &MerchantGroupV2| {
        assert!(group.entries.iter().any(|row| row.item_id == 50111 && row.can_buy));
        encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
            initial_dwords: [50111, 1],
            context_dwords: [id as u32, (id >> 32) as u32, group.fields[0]],
            context_bytes: b"en_US".to_vec(),
            trailing_dwords: [0, 0, 42],
        }).unwrap()
    };
    game.set_event_clock(Some(0));
    game.tick(&player, NOW).unwrap();
    let first = open(&mut game, NOW + 1);
    let old = buy(&first);
    let before = game.state();
    let refused = |game: &mut Gameplay, now| {
        let denied = game.handle_in_world(&old, &player, now).unwrap();
        assert!(!denied.changed);
        assert_eq!(game.state().sc_wallet, before.sc_wallet);
        assert_eq!(game.inventory_state(), &before.inventory);
    };

    // No intervening poll: same actor and town, but a different visit.
    // Seaside's shelf wraps back through 50111 on visit 70, not its first return.
    let seaside_again = 70 * 10_800_000;
    game.set_event_clock(Some(seaside_again));
    refused(&mut game, NOW + 2);
    let tick = game.tick(&player, NOW + 2_000).unwrap();
    assert!(tick.replies.iter().any(|p| p == &[66, 0, 46, 0]));
    refused(&mut game, NOW + 2_001);
    let second = open(&mut game, NOW + 2_002);
    assert_eq!(stock_ids(&first).len(), 5);
    assert_eq!(stock_ids(&second).len(), 5);
    assert_ne!(stock_ids(&first), stock_ids(&second));
    refused(&mut game, NOW + 2_003);

    // A new session may open at the same uptime as the first window.
    reconnect.set_event_clock(Some(seaside_again));
    reconnect.tick(&player, NOW).unwrap();
    let reopened = open(&mut reconnect, NOW + 1);
    assert_eq!(reopened.entries, second.entries);
    refused(&mut reconnect, NOW + 2);
    let paid = reconnect.handle_in_world(&buy(&reopened), &player, NOW + 3).unwrap();
    assert!(paid.changed);
    assert!(reconnect.state().sc_wallet.unwrap().balance < before.sc_wallet.unwrap().balance);
}

#[test]
fn a_visit_ending_does_not_retire_an_ordinary_coin_shop() {
    let source = round70_content::source();
    let mut game = Gameplay::load(&source, None).unwrap();
    let mut service = service();
    let id = 9_000_000_028;
    let (zone, position) = service.location(id).unwrap();
    let player = npc_greetings::character_at(position);
    let choice = service.interact(id, zone, position, None).unwrap().options
        .into_iter().find(|o| o.action == NpcAction::Shop).unwrap().id as u32;
    game.set_event_clock(Some(7_199_999));
    game.tick(&player, NOW).unwrap();
    open_stock(&mut game, id, "Bordon Cloo", &player, choice, NOW);
    let dynamic = |game: &mut Gameplay, time| {
        game.handle_in_world(&[165, 0, 8, 0], &player, time).unwrap().replies
            .into_iter().find(|p| p.starts_with(&[165, 0, 9, 0])).unwrap()
    };
    let before = dynamic(&mut game, NOW);
    game.set_event_clock(Some(7_200_000));
    let tick = game.tick(&player, NOW + 2_000).unwrap();
    assert!(!tick.replies.iter().any(|p| p.starts_with(&[66, 0, 46, 0])));
    assert_eq!(dynamic(&mut game, NOW + 2_001), before);
}

/// Mr. Twinkle through the real gateway: no Shop choice (he has no recovered
/// stock), a choice the menu does not offer is refused without consuming the
/// menu, and Talk still opens his dialogue.
#[test]
fn the_gateway_offers_mr_twinkle_no_empty_shop_and_keeps_his_dialogue() {
    let content = content_dir();
    let reference = round70_content::reference();
    let gameplay = round70_content::source();
    let position = npc_position(&npc_record(MR_TWINKLE_FILE, MR_TWINKLE), MR_TWINKLE);
    let state = Gameplay::load(&gameplay, None)
        .expect("the prepared gameplay content loads")
        .state()
        .clone();
    let mut gateway = connect_with(
        &reference,
        reference_character_at(position),
        &gameplay,
        state,
    );

    let menu = send(&mut gateway, &interact(MR_TWINKLE));
    assert!(
        menu.iter().any(|packet| packet.starts_with(&[26, 0, 9, 0])),
        "Mr. Twinkle answered no 26/9 menu"
    );
    assert!(
        !menu
            .iter()
            .any(|packet| packet.starts_with(&[165, 0, 10, 0])),
        "Mr. Twinkle advertised a merchant window on interact"
    );

    // Shop used to be choice 2 (Talk is 1); it no longer exists, so the gateway
    // rejects the choice and the open menu survives for the Talk that follows.
    let before = gateway.snapshot();
    let refused = send(&mut gateway, &select(MR_TWINKLE, 2));
    assert!(
        refused.is_empty(),
        "a choice the menu does not offer sent a reply"
    );
    assert_eq!(
        gateway.snapshot(),
        before,
        "a refused menu choice changed the saved state"
    );

    let talk = send(&mut gateway, &select(MR_TWINKLE, 1));
    assert!(
        talk.iter().any(|packet| packet.starts_with(&[26, 0, 3, 0])),
        "Talk no longer opens Mr. Twinkle's dialogue after the refusal"
    );
    assert!(
        !talk
            .iter()
            .any(|packet| packet.starts_with(&[165, 0, 10, 0])),
        "Talk answered with a merchant window"
    );
}
