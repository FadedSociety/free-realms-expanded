//! Farm-O-Matic chutes and the two farms' shopping lists, through the world router.
use super::*;
use gateway_vendor::count_definition;
use mining_quest_chain::{signed_word, type8_frame, word};
use osfr_tools::inventory::InventoryState;

#[path = "../../support/encounter_card.rs"]
mod encounter_card;

fn approach(run: &mut FarmRun, model: i32) -> Outcome {
    let fixture = run.fixture(model);
    let [x, y, z, _] = fixture.position;
    run.pose([x + 2., y, z]);
    run.click(fixture.actor_id)
}

pub(super) fn open_machine(run: &mut FarmRun) {
    let opened = approach(run, if run.client.at.zone_id == 33 { 3798 } else { 3412 });
    assert!(opened.replies.iter().any(|p| {
        p.starts_with(&[188, 0, 27, 0]) && &p[4..] == b"\x07\0\0\0FARMING"
    }));
}

// FarmOMatic:OnUserEvent -> 009e93e0/009e75b0/009e6960: sample definitions,
// not inventory instances, and a separate quantity in each occupied chute.
pub(super) fn mix(run: &mut FarmRun, samples: &[(i32, u32)], success: bool) {
    let before = run.client.game.inventory_state().clone();
    let mut packet = vec![188, 0, 8, 0];
    packet.extend((samples.len() as u32).to_le_bytes());
    for &(sample, quantity) in samples {
        packet.extend(sample.to_le_bytes());
        packet.extend(quantity.to_le_bytes());
    }
    let result = run.send(packet);
    assert!(result.replies.iter().any(|p| p == &[188, 0, 25, 0, u8::from(success)]));
    let mut notices = result.replies.iter().filter(|p| p.starts_with(&[50, 0, 1, 1]) && p.len() == 114);
    if !success {
        assert!(notices.next().is_none());
        assert_eq!(run.client.game.inventory_state(), &before, "refused {samples:?}");
        return;
    }
    let receipt = notices.next().expect("Farm-O-Matic seed receipt");
    assert!(notices.next().is_none());
    let machine = run.fixture(if run.client.at.zone_id == 33 { 3798 } else { 3412 });
    assert_eq!(&receipt[40..48], &machine.actor_id.to_le_bytes());
    assert_eq!(&receipt[48..56], &run.client.at.guid.to_le_bytes());
    let id = signed_word(receipt, 106);
    let item = run.client.game.inventory_state().items.iter().find(|i| i.id == id).unwrap();
    let previous = before.items.iter().find(|i| i.id == id).map_or(0, |i| i.count);
    assert_eq!(signed_word(receipt, 89), item.definition_id);
    assert_eq!(word(receipt, 85), item.count - previous);
}

#[test]
fn samples_to_seeds_credits_both_varieties_even_in_reverse_order() {
    let mut run = FarmRun::begin(3_960_007, &[(38_734, 1), (38_735, 1)]);
    mix(&mut run, &[(38_735, 1)], false);
    assert_eq!(run.progress(), [0, 0, 0, 0]);
    open_machine(&mut run);
    assert_eq!(run.progress(), [1, 0, 0, 0]);
    for (sample, seed, progress) in [
        (38_735, 38_716, [1, 0, 1, 0]),
        (38_734, 38_715, [1, 1, 1, 0]),
    ] {
        let seeds = run.held(seed);
        mix(&mut run, &[(sample, 1)], true);
        assert_eq!((run.held(sample), run.held(seed)), (0, seeds + 3));
        assert_eq!(run.progress(), progress);
    }
    run.finish();
}

#[test]
fn wild_mixtures_requires_another_species_and_credits_the_exchange_not_the_roll() {
    let mut run = FarmRun::begin(3_960_012, &[(38_736, 2), (38_734, 1)]);
    open_machine(&mut run);
    mix(&mut run, &[(38_736, 1), (38_736, 1)], false);
    assert_eq!(run.progress(), [0, 0]);
    // Count the output without betting on a particular seed (or even a seed rather than junk).
    let units = |bag: &InventoryState| bag.items.iter().map(|i| u64::from(i.count)).sum::<u64>();
    let before = units(run.client.game.inventory_state());
    mix(&mut run, &[(38_734, 1), (38_736, 1)], true);
    assert_eq!((run.held(38_734), run.held(38_736)), (0, 1));
    assert_eq!(units(run.client.game.inventory_state()), before - 2 + 1);
    assert_eq!(run.progress(), [1, 0]);
    run.finish();
}

#[test]
fn goody_goody_gumdrops_counts_seeds_not_chute_uses() {
    let mut run = FarmRun::begin(3_960_014, &[(38_738, 3), (38_739, 2)]);
    open_machine(&mut run);
    // One short on Gummyfruit must not burn the Rainleaf in the first chute.
    mix(&mut run, &[(38_738, 3), (38_739, 3)], false);
    assert_eq!(run.progress(), [0, 0]);
    let seeds = run.held(38_721);
    for (n, credit) in [(1, 2), (2, 3)] {
        mix(&mut run, &[(38_738, 1), (38_739, 1)], true);
        assert_eq!((run.held(38_738), run.held(38_739)), (3 - n, 2 - n));
        assert_eq!(run.held(38_721), seeds + 2 * n);
        assert_eq!(run.progress(), [credit, 0]);
    }
    run.finish();
}

// 00c8beb0 / 0090a720 / 008db930: find this customer in the cart's 26/25
// filter, skipping learned recipes. Ui.RecipeStart (00c21290) echoes the row ID.
fn order(cart: &Outcome, title: u32, bag: &InventoryState, ready: bool) -> Vec<u8> {
    let show = cart.replies.iter().find(|p| p.starts_with(&[26, 0, 25, 0])).unwrap();
    let table = cart.replies.iter().find(|p| p.starts_with(&[63, 0, 5])).unwrap();
    let mut row = &table[7..];
    for _ in 0..word(table, 3) {
        let count = word(row, 33) as usize;
        let components = &row[37..37 + 32 * count];
        if word(row, 29) == word(show, 4) && word(row, 8) == title {
            assert_eq!(word(row, 0), word(row, 4));
            // Both carts start with two level-one orders and one level-three
            // order. The fourth is the first one gated by farm membership.
            let index = word(row, 0) - word(show, 4);
            assert_eq!(row[28], u8::from(index >= 3), "recipe badge {title}");
            // 00c8b360 looks the component up by bag instance, not definition.
            let stocked = components.chunks_exact(32).all(|c| {
                bag.items.iter().any(|item| {
                    item.id == signed_word(c, 20)
                        && item.definition_id == signed_word(c, 28)
                        && item.spendable() - item.consumed_count >= word(c, 16)
                })
            });
            assert_eq!(stocked, ready, "shopping list {title}");
            return [&[26, 0, 24, 0][..], &row[4..8]].concat();
        }
        row = &row[37 + components.len() + 9..];
    }
    panic!("missing shopping list {title}");
}

fn checkout(out: &Outcome, paid: bool) {
    let completed = |p: &&Vec<u8>| p.starts_with(&[45, 0, 3]);
    assert_eq!(out.replies.iter().filter(completed).count(), usize::from(paid));
    assert_eq!(out.nearby.iter().filter(completed).count(), 0);
    for packets in [&out.replies, &out.nearby] {
        assert_eq!(packets.iter().filter(|p| p.starts_with(&[35, 0, 41, 0])
            && word(p, 16) == 16774 && p[4..12] == p[20..28]).count(), usize::from(paid));
    }
}

fn check_sale(card: &[u8], sale: &Outcome, before: &InventoryState, after: &InventoryState) {
    checkout(sale, true);
    let mut frames = sale.replies.iter().filter(|p| {
        p.starts_with(&[39, 0]) && p.get(3..15) == Some(&card[3..15])
    });
    let mut next = |sub| frames.find(|p| p[2] == sub).unwrap();
    next(17);
    assert_eq!(next(18)[15], 1, "shopping list won");
    let wheel = next(45);
    let landed = encounter_card::read_landing(wheel);
    next(19);

    // 009bdd70 / 008e7930: the first bundle quotes the sale price; the
    // third is the preview, after two empty-entry bundles of 69 bytes each.
    let price = word(card, 41);
    let preview = &card[40 + 2 * 69..];
    let goals = &preview[69 + word(preview, 61) as usize * 38..];
    assert_eq!(word(goals, 0), 1);
    let id = word(goals, 4);
    assert_eq!((word(goals, 8), word(goals, 12)), (word(card, 15), 435190));
    assert_eq!((word(goals, 18), word(goals, 94), word(goals, 103)), (price, 1, 1));
    let mut hud = sale.replies.iter();
    let mut expect = |op: &[u8]| hud.find(|p| p.starts_with(op)).unwrap();
    let row = expect(&[47, 0, 1]);
    assert_eq!((word(row, 3), word(row, 11), row[16]), (id, word(card, 15), card[39]));
    let active = expect(&[45, 0, 1]);
    assert_eq!((word(active, 3), word(active, 7)), (id, 1));
    expect(&[39, 0, 17]);
    for family in [47, 45] {
        let progress = expect(&[family, 0, 2]);
        assert_eq!((word(progress, 3), word(progress, 7)), (id, 1));
    }
    for family in [47, 45] {
        assert_eq!(word(expect(&[family, 0, 3]), 3), id);
    }
    expect(&[39, 0, 18]);
    expect(&[39, 0, 19]);
    expect(&[47, 0, 5]);
    let reset = expect(&[47, 0, 7]);
    assert_eq!(&reset[7..reset.len() - 4], b"ObjectiveWindow.Clear");
    assert!(price > 0);
    match landed.items.as_slice() {
        [] => {
            assert!(landed.coins > 0);
            assert_eq!(landed.coins, signed_word(preview, 1));
            assert!(sale.granted_items.is_empty());
        }
        &[(item, _, quantity)] => {
            assert_eq!(landed.coins, 0);
            assert!(quantity > 0);
            let slots = &preview[65..65 + word(preview, 61) as usize * 38];
            let winning_slot = &wheel[15 + 65..wheel.len() - 4];
            assert!(slots.chunks_exact(38).any(|slot| slot == winning_slot));
            assert_eq!(
                count_definition(after, item),
                count_definition(before, item) + quantity as u32
            );
        }
        other => panic!("unexpected market landing {other:?}"),
    }
    let paid = after.coins - before.coins;
    assert_eq!(paid, price + landed.coins as u32);
    let mut receipts = sale.replies.iter().filter(|p| p.starts_with(&[50, 0, 1, 1]));
    assert_eq!(word(receipts.next().unwrap(), 4), price);
    assert!(receipts.next().is_none());
}

pub(super) fn sell(run: &mut FarmRun, cart: i32, titles: [u32; 2], game: i32, waiting: &[u32]) {
    let before = run.client.game.inventory_state().clone();
    let selected = run.track();
    run.check_pin(&selected, 1, &run.fixture(cart));
    let opened = approach(run, cart);
    if cart == 3410 {
        run.check_pin(&opened, 2, &run.fixture(cart));
    }
    assert_eq!(run.progress(), waiting);
    let incomplete = order(&opened, titles[0], &before, false);
    let hover = [&[188, 0, 14, 0][..], &incomplete[4..]].concat();
    let tooltip = run.send(hover.clone());
    assert!(tooltip.replies.iter().any(|p| p.starts_with(&[39, 0, 68])));
    assert!(!tooltip.replies.iter().any(|p| matches!(p.as_slice(), [39, 0, 16, ..] | [63, 0, 3, ..])));
    assert_eq!(run.client.game.inventory_state(), &before);
    let refused = run.send(incomplete);
    assert!(npc_quest_chain::said(&refused, "more farm produce"));
    checkout(&refused, false);
    assert!(!refused.replies.iter().any(|p| p.starts_with(&[39, 0, 16])));
    assert_eq!(run.client.game.inventory_state(), &before);
    assert_eq!(run.progress(), waiting);

    let opened = approach(run, cart);
    let late = run.send(hover);
    assert!(!late.replies.iter().any(|p| p.starts_with(&[39, 0, 68])));
    let offer = run.send(order(&opened, titles[1], &before, true));
    let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
    assert_eq!((signed_word(card, 11), word(card, 15)), (game, titles[1]));
    assert_eq!(run.client.game.inventory_state(), &before);
    assert_eq!(run.progress(), waiting);
    let instance = signed_word(card, 3);
    let sale = run.send(type8_frame(5, instance));
    let paid = run.client.game.inventory_state().clone();
    check_sale(card, &sale, &before, &paid);
    assert!(npc_quest_chain::objective_complete(&sale, run.id, waiting.len() as u32 - 1));
    let giver = if cart == 3410 { CHUG } else { REGINALD };
    let npc = spawns(&run.loaded).find(|s| s.actor_id == giver).unwrap();
    run.check_pin(&sale, waiting.len() as u32, &npc);

    // Enough produce remains for another sale. Neither a duplicate Go nor
    // the automatic acknowledgement, wheel stop or Close can charge or pay again.
    for packet in [
        type8_frame(5, instance),
        type8_frame(7, instance),
        type8_frame(46, instance),
        vec![26, 0, 42, 0],
    ] {
        let reply = run.send(packet);
        checkout(&reply, false);
        assert!(!reply.replies.iter().any(|p| matches!(p.as_slice(), [39, 0, 45, ..] | [47, 0, 14, ..])));
        assert_eq!(run.client.game.inventory_state(), &paid);
    }
}

pub(super) fn load_wallet(run: &mut FarmRun, balance: u32) {
    use osfr_tools::station_cash::Wallet;
    use osfr_tools::startup_snapshot::StartupSnapshot;
    run._fixture.copy_content("offer_boosts.json");
    run._fixture.copy_content("consumables.json");
    let mut save = run.client.game.state();
    save.sc_wallet = Some(Wallet { balance, welcomed: true, ..Default::default() });
    run.client.game = run._fixture.game(Some(save));
    run.client.at.zone_id = 0;
    run.client.game.set_event_clock(Some(102_000));

    let mut lists = StartupSnapshot::load(&content_dir().join("startup/snapshot.json"))
        .unwrap().catalogues.coin_store;
    run.client.game.adopt_coin_store_lists(&mut lists);
}

fn market_with_wallet(produce: &[(i32, u32)], balance: u32) -> FarmRun {
    let mut run = FarmRun::begin(3_960_002, produce);
    load_wallet(&mut run, balance);
    run.loaded = run.visit(CHUG);
    run.tick(3_600_000); // quote the order without member Power Hour
    run
}

#[test]
fn the_two_rank_five_baskets_pay_880_unboosted_and_fertilizer_stays_in_the_bag() {
    use osfr_tools::station_cash::ORDER_SUCCESS;
    let mut run = market_with_wallet(&[(38753, 50), (38757, 50), (38755, 50)], 23);
    for (cart, title) in [(3410, 435195), (3796, 435191)] {
        if cart == 3796 {
            run.loaded = run.visit(REGINALD);
        }
        let board = approach(&mut run, cart);
        let mut offer = run.send(order(&board, title, run.client.game.inventory_state(), true));
        run.client.game.dress_offers(&mut offer.replies, 0, <[u8]>::to_vec, false);
        let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
        assert_eq!(word(card, 41), 880);
        if cart == 3410 {
            assert_eq!(word(card, 41 + 2 * 69), 241);
            let panel = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 44])).unwrap();
            assert_eq!(word(panel, 23), 910_247);
            let buy = gateway_packets::marketplace_order(9, 910_247, 1, "0");
            assert_eq!(gateway_packets::order_result(&run.send(buy.clone()).replies), ORDER_SUCCESS);
            assert!(!run.send(buy).changed);
            assert_eq!(run.client.game.state().sc_wallet.unwrap().balance, 0);
        }
        let before = run.client.game.inventory_state().clone();
        let sale = run.send(type8_frame(5, signed_word(card, 3)));
        check_sale(card, &sale, &before, run.client.game.inventory_state());
        assert_eq!(run.held(15_968), 10);
    }
}

#[test]
fn only_a_live_cart_can_sell_a_scroll_and_the_same_order_pays_the_raised_price_once() {
    use osfr_tools::station_cash::ORDER_SUCCESS;
    let mut run = market_with_wallet(&[(38753, 25), (38755, 25), (38757, 25)], 100);
    let before = run.client.game.inventory_state().clone();
    let open = |run: &mut FarmRun, title| {
        let cart = approach(run, 3410);
        let mut offer = run.send(order(&cart, title, &before, true));
        run.client.game.dress_offers(&mut offer.replies, 0, <[u8]>::to_vec, false);
        let card = offer.replies.into_iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
        signed_word(&card, 3)
    };
    let buy = |id| gateway_packets::marketplace_order(id, 81, 1, "0");
    let refused = |run: &mut FarmRun, id| {
        let denied = run.send(buy(id));
        assert_ne!(gateway_packets::order_result(&denied.replies), ORDER_SUCCESS);
        assert_eq!(run.client.game.state().sc_wallet.unwrap().balance, 100);
        assert_eq!(run.client.game.consumable_effects().boost().coins, 0);
        assert_eq!(run.client.game.inventory_state(), &before);
    };

    let left = open(&mut run, 435208);
    checkout(&run.send(type8_frame(6, left)), false);
    refused(&mut run, 1);
    let distant = open(&mut run, 435208);
    let [x, y, z] = run.client.at.position;
    run.pose([x + 30., y, z]);
    refused(&mut run, 2);
    checkout(&run.send(type8_frame(5, distant)), false);
    let editing = open(&mut run, 435208);
    run.send(vec![127, 0, 6, 0, 1]);
    refused(&mut run, 3);
    run.send(vec![127, 0, 6, 0, 0]);
    refused(&mut run, 4);
    checkout(&run.send(type8_frame(5, editing)), false);

    let ranked = open(&mut run, 435195);
    run.client.game.set_game_rules(osfr_tools::game_rules::GameRuleSet::new(
        osfr_tools::game_rules::MembershipState::new(false, None), Default::default(),
    ));
    refused(&mut run, 5);
    checkout(&run.send(type8_frame(5, ranked)), false);
    let previous = open(&mut run, 435208);
    run.loaded = run.visit(REGINALD);
    refused(&mut run, 6);
    run.loaded = run.visit(CHUG);
    let active = open(&mut run, 435208);
    for sub in [5, 6] {
        checkout(&run.send(type8_frame(sub, previous)), false);
        let mut wrong_game = type8_frame(sub, active);
        wrong_game[11..].copy_from_slice(&750_i32.to_le_bytes());
        checkout(&run.send(wrong_game), false);
    }
    let paid = run.send(buy(7));
    assert_eq!(gateway_packets::order_result(&paid.replies), ORDER_SUCCESS);
    assert_eq!(run.client.game.state().sc_wallet.unwrap().balance, 50);
    assert_eq!(run.client.game.consumable_effects().boost().coins, 50);
    assert_eq!(run.held(81), 0);
    let stocked = run.client.game.inventory_state().clone();
    let go = type8_frame(5, active);
    let sale = run.send(go.clone());
    let mut frames = sale.replies.iter().filter(|p| p.starts_with(&[39, 0]));
    let update = frames.next().unwrap();
    assert!(update.starts_with(&[39, 0, 68]));
    assert_eq!((signed_word(update, 3), word(update, 11)), (active, 750));
    assert_eq!((word(update, 41), word(update, 41 + 2 * 69)), (897, 150));
    let sold = run.client.game.inventory_state().clone();
    check_sale(update, &sale, &stocked, &sold);
    assert_eq!((run.held(38753), run.held(38755)), (0, 0));
    checkout(&run.send(go), false);
    assert_ne!(gateway_packets::order_result(&run.send(buy(8)).replies), ORDER_SUCCESS);
    assert_eq!(run.client.game.state().sc_wallet.unwrap().balance, 50);
    assert_eq!(run.client.game.inventory_state(), &sold);
}

// pjvw6oAT-zQ, 48–60s. The Marketplace flyout is a separate transaction:
// looking at or buying Miracle Grow must not surrender Elden's produce.
#[test]
fn eldens_wilds_offer_quotes_and_sells_the_recorded_order_separately_from_miracle_grow() {
    use osfr_tools::station_cash::ORDER_SUCCESS;
    let produce = [(38753, 125), (38763, 100), (38768, 75), (38762, 100), (38757, 100), (38759, 75)];
    let mut run = market_with_wallet(&produce, 23);
    let before = run.client.game.inventory_state().clone();
    let cart = approach(&mut run, 3410);
    let mut offer = run.send(order(&cart, 435202, &before, true));
    run.client.game.dress_offers(&mut offer.replies, 0, <[u8]>::to_vec, false);
    let idx = offer.replies.iter().position(|p| p.starts_with(&[39, 0, 16])).unwrap();
    let card = &offer.replies[idx];
    assert_eq!((word(card, 11), word(card, 41)), (768, 7_810));
    let wheel = &card[40 + 2 * 69..];
    let slots = &wheel[65..65 + word(wheel, 61) as usize * 38];
    assert!(slots.chunks_exact(38).any(|item| (word(item, 5), word(item, 13)) == (7283, 435069)));
    assert!(slots.chunks_exact(38).any(|item| word(item, 13) == 435104));
    let ad = &offer.replies[idx + 1];
    assert!(ad.starts_with(&[39, 0, 44]));
    assert_eq!(&ad[3..15], &card[3..15]);
    assert_eq!(word(ad, 23), 910262);
    assert!(offer.replies[..idx].iter().any(|p| p.starts_with(&[66, 0, 5, 0])));
    let buy = gateway_packets::marketplace_order(15, 910_262, 1, "0");
    let mut preview = buy.clone();
    preview[2] = 1;
    preview.extend(0u32.to_le_bytes());
    let quote = run.send(preview);
    let cost = quote.replies.iter().find(|p| p.starts_with(&[66, 0, 2, 0])).unwrap();
    assert_eq!(word(cost, 16), 23); // 90 SC listing at the shipped 0.25 scale
    assert_eq!(run.client.game.inventory_state(), &before);
    assert_eq!(run.client.game.state().sc_wallet.unwrap().balance, 23);
    let paid = run.send(buy.clone());
    assert_eq!(gateway_packets::order_result(&paid.replies), ORDER_SUCCESS);
    assert_eq!(run.client.game.state().sc_wallet.unwrap().balance, 0);
    assert_eq!(run.held(15_967), 10);
    assert!(!run.send(buy).changed);
    for (item, units) in produce { assert_eq!(run.held(item), units); }
    let stocked = run.client.game.inventory_state().clone();
    let go = type8_frame(5, signed_word(card, 3));
    let sale = run.send(go.clone());
    check_sale(card, &sale, &stocked, run.client.game.inventory_state());
    for (item, _) in produce { assert_eq!(run.held(item), 0); }
    let paid = run.client.game.inventory_state().clone();
    run.send(go);
    assert_eq!(run.client.game.inventory_state(), &paid);
    assert_eq!(run.held(15_967), 10);
}

// MiniGameData 750–789: precisely enough for both full boards (Fanbyte
// e496059f and 740cb8ca, with the recorded Wilds Honeytwig correction).
// An overcharge starves a later order; an undercharge leaves stock.
#[test]
fn both_markets_fill_every_list_once_and_cannot_replay_after_travel() {
    let titles = [
        208, 191, 200, 195, 197, 201, 193, 209, 206, 204,
        203, 194, 196, 198, 192, 205, 207, 199, 202, 210,
        199, 198, 204, 201, 191, 207, 206, 208, 205, 196,
        209, 197, 210, 195, 202, 193, 194, 200, 203, 192,
    ];
    let produce = [
        (14263, 75), (38753, 525), (38754, 425), (38755, 675), (38756, 300),
        (38757, 425), (38758, 500), (38759, 500), (38760, 225), (38761, 300),
        (38762, 550), (38763, 295), (38764, 300), (38765, 150), (38766, 250),
        (38767, 250), (38768, 275), (38769, 100), (38770, 100), (38771, 200),
    ];
    let mut run = FarmRun::begin(3_960_002, &produce);
    let mut previous = None;
    for (game, title) in (750..).zip(titles) {

        let title = 435_000 + title;
        let before = run.client.game.inventory_state().clone();
        let cart = if game < 770 { 3410 } else { 3796 };
        let opened = approach(&mut run, cart);
        let choose = order(&opened, title, &before, true);
        let hover = [&[188, 0, 14, 0][..], &choose[4..]].concat();
        let tooltip = run.send(hover.clone());
        let preview = tooltip.replies.iter().find(|p| p.starts_with(&[39, 0, 68])).unwrap();
        assert_eq!(signed_word(preview, 11), game);
        assert_eq!(word(preview, 40 + 2 * 69 + 61), 0, "random prizes aren't guaranteed");
        let offer = run.send(choose);
        let late = run.send(hover);
        assert!(!late.replies.iter().any(|p| p.starts_with(&[39, 0, 68])));
        let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16]))
            .unwrap_or_else(|| panic!("no offer for {game}"));
        assert_eq!((signed_word(card, 11), word(card, 15)), (game, title));
        // Briarwood game 771 is Jacque's level-20 order, not the second row.
        let trial = matches!(game, 750..=752 | 770 | 772 | 773);
        assert_eq!(card[39], u8::from(!trial), "offer badge {game}");
        // A fresh member is in Power Hour. Compare the filmed receipts, not
        // the already doubled amounts multiplied by a second 2x bonus.
        match game {
            753 => assert_eq!((word(card, 41), word(card, 41 + 2 * 69)), (1_760, 482)),
            764 => assert_eq!(word(card, 41), 10_436),
            765 => assert_eq!(word(card, 41), 13_156),
            774 => assert_eq!(word(card, 41), 1_760),
            _ => {}
        }
        let go = type8_frame(5, signed_word(card, 3));
        if let Some(stale) = previous.replace(go.clone()) {
            let reply = run.send(stale);
            checkout(&reply, false);
            assert!(!reply.replies.iter().any(|p| p.starts_with(&[39, 0, 45])));
            assert_eq!(run.client.game.inventory_state(), &before);
        }
        let sale = run.send(go);
        let paid = run.client.game.inventory_state().clone();
        check_sale(card, &sale, &before, &paid);
        let stop = type8_frame(46, signed_word(card, 3));
        if game == 769 {
            // Leave the results open and travel before stopping the wheel.
            run.loaded = run.visit(REGINALD);
        } else {
            let spin = run.send(stop.clone());
            let landed = paid.coins - before.coins - word(card, 41);
            let mut receipts = spin.replies.iter().filter(|p| p.starts_with(&[50, 0, 1, 1]));
            assert_eq!(receipts.next().map(|p| word(p, 4)), (landed > 0).then_some(landed));
            assert!(receipts.next().is_none());
            checkout(&spin, false);
            run.send(vec![26, 0, 42, 0]);
        }
        let late = run.send(stop);
        assert!(!late.replies.iter().any(|p| p.starts_with(&[50, 0, 1, 1])));
        assert_eq!(run.client.game.inventory_state(), &paid);
    }
    for (item, _) in produce { assert_eq!(run.held(item), 0, "unspent produce {item}"); }
    let paid = run.client.game.inventory_state().clone();
    run.client.game = run._fixture.reload_serialized(&run.client.game);
    run.client.at.zone_id = 0;
    run.loaded = run.visit(REGINALD);
    run.send(previous.unwrap());
    assert_eq!(run.client.game.inventory_state(), &paid);
}
fn power_hour(out: &Outcome) -> Option<u32> {
    // 38/16: outer id, blob length, instance, definition, duration and name.
    let is_timer = |p: &Vec<u8>| p.starts_with(&[38, 0, 16, 0]) && word(p, 89) == 4270;
    assert!(!out.nearby.iter().any(is_timer));
    assert!(!out.house_broadcast.as_ref().is_some_and(|b| b.packets.iter().any(is_timer)));
    let mut tags = out.replies.iter().filter(|p| is_timer(p));
    let row = tags.next()?;
    assert!(tags.next().is_none());
    assert_eq!((word(row, 4), word(row, 12), word(row, 16)), (2, 2, 495));
    Some(word(row, 36))
}

#[test]
fn member_power_hour_counts_online_time_across_farms_and_saves_not_time_away() {
    use osfr_tools::game_rules::{GameRuleSet, MembershipState};
    let mut r = FarmRun::begin(3_960_002, &[(38753, 75), (38755, 125), (14263, 50)]);
    let clear = vec![38, 0, 17, 0, 2, 0, 0, 0];
    assert_eq!(power_hour(&r.loaded), Some(3600));
    // Spend ten minutes outside the farm and save in the other plot.
    r.loaded = r.visit(collection::WUG);
    r.tick(600_000);
    r.loaded = r.visit(REGINALD);
    let left = power_hour(&r.loaded).unwrap();
    assert!((2996..=2998).contains(&left));
    r.client.game = r._fixture.reload_serialized(&r.client.game);
    r.client.at.zone_id = 0;
    r.client.now = 0;
    r.client.game.set_event_clock(Some(18_000_000)); // hours away, same UTC day
    r.loaded = r.visit(CHUG);
    assert_eq!(power_hour(&r.loaded), Some(left));
    let quote = |r: &mut FarmRun, cart, title, factor: u32| {
        let before = r.client.game.inventory_state().clone();
        let opened = approach(r, cart);
        let offer = r.send(order(&opened, title, &before, true));
        let card = offer.replies.into_iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
        assert_eq!((word(&card, 41), word(&card, 41 + 2 * 69)), (598 * factor, 100 * factor));
        (type8_frame(5, signed_word(&card, 3)), card, before)
    };
    let (go, _, before) = quote(&mut r, 3410, 435208, 2u32);
    // Cross the deadline between preview and Go, without a tick in between.
    r.client.now += u64::from(left) * 1000;
    let denied = r.send(go);
    assert!(npc_quest_chain::said(&denied, "coin bonus changed"));
    assert_eq!(r.client.game.inventory_state(), &before);
    assert!(r.tick(1).replies.contains(&clear));
    assert!(!r.tick(1).replies.contains(&clear));
    let (go, card, before) = quote(&mut r, 3410, 435208, 1);
    let sale = r.send(go);
    check_sale(&card, &sale, &before, r.client.game.inventory_state());
    r.loaded = r.visit(REGINALD);
    assert_eq!(power_hour(&r.loaded), None);
    r.client.game.set_event_clock(Some(86_400_000));
    assert_eq!(power_hour(&r.tick(100)), Some(3600));
    assert_eq!(power_hour(&r.tick(100)), None);
    let (go, card, before) = quote(&mut r, 3796, 435199, 2);
    let sale = r.send(go);
    check_sale(&card, &sale, &before, r.client.game.inventory_state());
    r.send(vec![26, 0, 42, 0]);
    // Losing membership immediately removes the bonus even though rank one is legal.
    let (go, _, before) = quote(&mut r, 3796, 435199, 2);
    r.client.game.set_game_rules(GameRuleSet::new(MembershipState::new(true, Some(86401)), Default::default()));
    r.client.game.set_event_clock(Some(86_401_000));
    assert!(r.tick(1000).replies.contains(&clear));
    assert!(npc_quest_chain::said(&r.send(go), "coin bonus changed"));
    assert_eq!(r.client.game.inventory_state(), &before);
    let (go, card, before) = quote(&mut r, 3796, 435199, 1);
    let sale = r.send(go);
    check_sale(&card, &sale, &before, r.client.game.inventory_state());
    r.client.game.set_game_rules(GameRuleSet::default());
    assert!(power_hour(&r.tick(1000)).is_some_and(|s| s < 3600));
}

#[test]
fn a_live_coin_scroll_changes_both_markets_but_an_expired_quote_never_spends_produce() {
    use osfr_tools::item_bar::use_wire::{ImmediateActivation, encode_immediate_activation};
    let mut r = FarmRun::begin(3_960_002, &[(81, 1), (38753, 25), (38755, 100), (14263, 75)]);
    r._fixture.copy_content("consumables.json");
    r.client.game = r._fixture.reload_serialized(&r.client.game);
    r.client.game.set_event_clock(Some(102_000));
    r.client.at.zone_id = 0;
    r.loaded = r.visit(CHUG);
    let scroll = r.client.game.inventory_state().items.iter().find(|i| i.definition_id == 81).unwrap().id;
    r.send(encode_immediate_activation(ImmediateActivation::Check, scroll).into());
    assert!(r.send(encode_immediate_activation(ImmediateActivation::Use, scroll).into()).changed);
    let deadline = r.client.now + 1_800_000;
    for step in 0..4 {
        if step == 1 { r.loaded = r.visit(REGINALD); }
        let (cart, title) = if step == 0 { (3410, 435208) } else { (3796, 435199) };
        let before = r.client.game.inventory_state().clone();
        let opened = approach(&mut r, cart);
        let offer = r.send(order(&opened, title, &before, true));
        let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
        assert_eq!((word(card, 41), word(card, 41 + 2 * 69)),
            if step == 3 { (1196, 200) } else { (1495, 250) });
        let go = type8_frame(5, signed_word(card, 3));
        if step == 2 {
            // This request reaches the session at expiry, before the next world tick.
            r.client.now = deadline - 10;
            let refused = r.send(go);
            assert!(npc_quest_chain::said(&refused, "coin bonus changed"));
            assert_eq!(r.client.game.inventory_state(), &before);
            checkout(&refused, false);
            continue;
        }
        let sale = r.send(go.clone());
        let paid = r.client.game.inventory_state().clone();
        check_sale(card, &sale, &before, &paid);
        let replay = r.send(go);
        assert!(!replay.replies.iter().any(|p| p.starts_with(&[50, 0, 1])));
        assert_eq!(r.client.game.inventory_state(), &paid);
        r.send(vec![26, 0, 42, 0]);
    }
    assert_eq!((r.held(81), r.held(14263), r.held(38755)), (0, 25, 25));
}

#[test]
fn expired_membership_closes_a_rank_five_offer_without_spending_or_saying_produce_is_short() {
    use osfr_tools::game_rules::{GameRuleSet, MembershipState};
    for (cart, title, game) in [(3410, 435195, 753), (3796, 435191, 774)] {
        let mut r = FarmRun::begin(3_960_002, &[(38753, 25), (38757, 25), (38755, 25)]);
        if game == 774 {
            r.loaded = r.visit(REGINALD);
        }
        let before = r.client.game.inventory_state().clone();
        for during_checkout in [false, true] {
            r.client.game.set_event_clock(Some(102_000));
            r.client.game.set_game_rules(GameRuleSet::new(
                MembershipState::new(true, Some(103)), Default::default(),
            ));
            let opened = approach(&mut r, cart);
            let choose = order(&opened, title, &before, true);
            let request = if during_checkout {
                let offer = r.send(choose);
                let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
                assert_eq!(signed_word(card, 11), game);
                type8_frame(5, signed_word(card, 3))
            } else {
                choose
            };
            r.client.game.set_event_clock(Some(103_000));
            let denied = r.send(request);
            checkout(&denied, false);
            assert!(npc_quest_chain::said(&denied, "current farm rank"));
            assert!(!denied.changed);
            assert_eq!(r.client.game.inventory_state(), &before);
        }
    }
}

#[test]
fn farmers_market_sells_wildroot_and_bumbleberry_to_edward_once() {
    let mut run = FarmRun::begin(3_960_009, &[(38_755, 50), (38_753, 50)]);
    sell(&mut run, 3410, [435_191, 435_208], 750, &[1, 0, 0]);
    assert_eq!((run.held(38_755), run.held(38_753)), (25, 25));
    assert_eq!(run.progress(), [1, 1, 0]);
    run.finish();
}

#[test]
fn convert_the_heathens_sells_briarapple_and_wildroot_to_simone_once() {
    let mut run = FarmRun::begin(3_960_104, &[(14_263, 50), (38_755, 50)]);
    sell(&mut run, 3796, [435_204, 435_199], 770, &[0, 0]);
    assert_eq!((run.held(14_263), run.held(38_755)), (25, 25));
    assert_eq!(run.progress(), [1, 0]);
    run.finish();
}
