use super::*;
use gateway_vendor::{coin_buy_packet, count_definition, sell_completion};
use osfr_tools::{
    coin_shop::RESULT_SUCCESS,
    game_rules::{GameRuleSet, MembershipState},
    housing_native::FixtureUpdate,
    npc_interaction::{MerchantGroupV2, decode_coin_merchant_list_165_10},
};

const RIDE: i32 = 910_380;

fn owner(fixture: &Fixture, xp: u32, girl: bool) -> (Client, Outcome) {
    let mut base = fixture.game(None).state();
    seed_active_profile(&mut base, ADVENTURER, &[]);
    let mut state = ranked_farms(fixture, &base);
    for lot in &mut state.housing.as_mut().unwrap().lots {
        if let Some(farm) = &mut lot.farm {
            farm.xp = if lot.property_id == 34 { xp } else { 0 };
        }
    }
    state.inventory.coins = 400_000;
    let mut game = fixture.game(Some(state));
    let identity = if girl { style_card_fixture::girl() } else { style_card_fixture::boy() };
    game.apply_identity(&identity).unwrap();
    let (at, _) = shipped().giver(CHARACTER, CHUG).unwrap();
    let wilds = game.own_house_lots().into_iter().find(|l| l.property_id == 34).unwrap();
    let mut enter = vec![127, 0, 19, 0];
    enter.extend(wilds.lot_guid.to_le_bytes());
    enter.extend([0; 5]);
    game.handle_in_world(&enter, &character_at_for(CHARACTER, 0, [0.; 3]), 100).unwrap();
    let load = game.initialize_world(&at, 500).unwrap();
    (Client::new(game, at), load)
}

fn approach(c: &mut Client, machine: &NpcSpawn) -> MerchantGroupV2 {
    c.at.position = machine.position[..3].try_into().unwrap();
    c.game.on_location(&c.at, c.now).unwrap();
    let menu = c.send(npc_interact(machine.actor_id)).unwrap();
    let list = menu.replies.iter().find(|p| p.starts_with(&[165, 0, 10, 0])).unwrap();
    let refresh = c.send(vec![165, 0, 8, 0]).unwrap();
    assert!(refresh.replies.iter().any(|p| p.starts_with(&[165, 0, 9, 0])));
    decode_coin_merchant_list_165_10(list).unwrap()
}

fn refuse(c: &mut Client, packet: Vec<u8>) {
    let before = c.game.inventory_state().clone();
    let out = c.send(packet).unwrap();
    let result = out.replies.iter().find(|p| p.starts_with(&[165, 0, 6, 0])).unwrap();
    assert_ne!(sell_completion(result).result, RESULT_SUCCESS);
    assert_eq!(c.game.inventory_state(), &before);
}

#[test]
fn moving_the_machine_changes_buy_range_and_early_ranks_cannot_bypass_its_locks() {
    let fixture = gathering::fixture().with_bulk_quests();
    let (mut c, loaded) = owner(&fixture, 179, false);
    c.game.set_game_rules(GameRuleSet::new(MembershipState::new(false, None), Default::default()));
    let before = spawns(&loaded).find(|npc| npc.model_id == 3924).unwrap();
    let id = loaded.replies.iter().filter(|p| p.starts_with(&[127, 0, 40, 0]))
        .map(|p| FixtureUpdate::decode(&p[2..]).unwrap().instance)
        .find(|f| f.npc_guid == before.actor_id).unwrap().guid;
    c.send(vec![127, 0, 6, 0, 1]).unwrap();
    let mut movement = vec![127, 0, 5, 0];
    movement.extend(id.to_le_bytes());
    for pos in [1396f32, 0.07196, 751., 1.] { movement.extend(pos.to_le_bytes()); }
    movement.extend([0; 40]);
    let moved = c.send(movement).unwrap();
    c.send(vec![127, 0, 6, 0, 0]).unwrap();
    let machine = spawns(&moved).find(|npc| npc.model_id == 3924).unwrap();
    assert_eq!(machine.actor_id, before.actor_id);
    let window = approach(&mut c, &machine);
    let stock = |id| window.entries.iter().find(|e| e.item_id == id).unwrap();
    assert!(!stock(910_350).can_buy && !stock(910_380).can_buy);
    assert!(stock(910_370).can_buy && stock(910_371).can_buy);
    assert!(window.entries.iter().all(|e| e.item_id != 910_354));
    assert_eq!(stock(910_353).icon_id, 7509);
    let buy = |id| coin_buy_packet(machine.actor_id, window.fields[0], id, 1);
    refuse(&mut c, buy(910_350));
    refuse(&mut c, buy(RIDE));
    let balance = coins(&c.game);
    c.send(buy(910_370)).unwrap();
    assert_eq!(coins(&c.game), balance - 2_000);
    c.at.position = before.position[..3].try_into().unwrap();
    c.game.on_location(&c.at, c.now).unwrap();
    refuse(&mut c, buy(910_371));
    let stale = c.send(npc_interact(before.actor_id)).unwrap();
    assert!(!stale.replies.iter().any(|p| p.starts_with(&[165, 0, 10, 0])));

    // Rank is property XP, not Adventurer level. The 180th point opens
    // the boots on the existing machine without requiring a relog.
    let weed = spawns(&loaded).find(|npc| npc.model_id == 3424).unwrap();
    c.at.position = weed.position[..3].try_into().unwrap();
    c.game.on_location(&c.at, c.now).unwrap();
    c.send(npc_interact(weed.actor_id)).unwrap();
    c.now += 10_000;
    let promoted = c.game.tick(&c.at, c.now).unwrap();
    assert!(promoted.replies.iter().any(|p| p.starts_with(&[188, 0, 29, 0])));
    let shared = &promoted.house_broadcast.as_ref().unwrap().packets;
    assert!(shared.iter().any(|p| p.starts_with(&[188, 0, 1, 0])));
    assert!(!shared.iter().any(|p| p.starts_with(&[188, 0, 29, 0])));
    let next = approach(&mut c, &machine);
    let eligible = |id| next.entries.iter().find(|e| e.item_id == id).unwrap().can_buy;
    assert!(eligible(910_350));
    assert!(!eligible(910_351));
    let coins_before = coins(&c.game);
    c.send(coin_buy_packet(machine.actor_id, next.fields[0], 910_350, 1)).unwrap();
    assert_eq!(coins(&c.game), coins_before - 1_000);
    assert_eq!(count_definition(c.game.inventory_state(), 910_350), 1);
}

#[test]
fn recorded_member_prices_buy_a_wearable_outfit_and_a_single_ride_on_the_lot() {
    let fixture = gathering::fixture().with_bulk_quests();
    fixture.copy_content("mounts.json");
    let (mut c, loaded) = owner(&fixture, 90_000, true);
    c.game.set_game_rules(GameRuleSet::new(MembershipState::new(true, None), Default::default()));
    let machine = spawns(&loaded).find(|npc| npc.model_id == 3924).unwrap();
    let window = approach(&mut c, &machine);
    // Vending Machine video 860b848d, 0–12s, scroll order and prices.
    let mut wearable = vec![];
    let buy = |id, n| coin_buy_packet(machine.actor_id, window.fields[0], id, n);
    refuse(&mut c, buy(910_353, 1));
    refuse(&mut c, buy(RIDE, 2));
    refuse(&mut c, coin_buy_packet(0, 0, RIDE, 1));
    let rows = [
        (RIDE, 7605, 225000, 0), (910356, 7507, 22500, 6), (910355, 7512, 22500, 3),
        (910376, 7603, 14400, 0), (910354, 7505, 14400, 1), (910375, 7604, 14400, 0),
        (910352, 7513, 8100, 2), (910374, 7602, 8100, 0), (910373, 7523, 7200, 7),
        (910372, 7531, 7200, 7), (910351, 7514, 900, 4), (910350, 7506, 900, 5),
        (910371, 7541, 1800, 7), (910370, 7534, 1800, 7),
    ];
    for (n, (item, icon, price, slot)) in rows.into_iter().enumerate() {
        let row = &window.entries[n];
        assert_eq!((row.item_id, row.icon_id), (item as u32, icon));
        assert!(row.can_buy);
        let mut p = buy(item, 1);
        if (1..=6).contains(&slot) {
            assert_eq!(row.available_tint_group_id, 1);
            p[20..24].copy_from_slice(&232i32.to_le_bytes());
        }
        let balance = coins(&c.game);
        let tx = c.send(p).unwrap();
        let paid = tx.replies.iter().find(|p| p.starts_with(&[165, 0, 6, 0])).unwrap();
        assert_eq!(sell_completion(paid).result, RESULT_SUCCESS, "item {item}");
        assert_eq!(coins(&c.game), balance - price);
        let instance = c.game.inventory_state().items.iter().find(|i| i.definition_id == item).unwrap();
        if (1..=6).contains(&slot) { assert_eq!(instance.tint, 232); }
        if slot > 0 { wearable.push((instance.id, slot)); }
    }
    refuse(&mut c, buy(RIDE, 1));
    assert_eq!(count_definition(c.game.inventory_state(), RIDE), 1);
    let refreshed = approach(&mut c, &machine);
    assert!(!refreshed.entries.iter().find(|e| e.item_id == RIDE as u32).unwrap().can_buy);
    for (instance, slot) in wearable {
        let mut equip = vec![42, 0, 3, 0];
        for value in [instance, ADVENTURER, slot] { equip.extend(value.to_le_bytes()); }
        c.send(equip).unwrap();
        assert!(c.game.inventory_state().equipment.iter().any(|e|
            e.profile_id == ADVENTURER && e.slot == slot && e.item_id == instance), "slot {slot} instance {instance}");
    }
    let mut summon = vec![168, 0, 8];
    summon.extend(RIDE.to_le_bytes());
    summon.push(1);
    let ride = c.send(summon).unwrap();
    let tractor = spawns(&ride).find(|s| s.model_id == 568).expect("Wilds Tractor actor");
    let mut board = vec![168, 0, 1];
    board.extend(tractor.actor_id.to_le_bytes());
    board.extend([1, 0, 0, 0, 0, 0]);
    c.send(board).unwrap();
    c.game.settle_mounts(&c.at, false);
    assert!(c.game.is_mounted());
    let restored = fixture.reload_serialized(&c.game);
    assert_eq!(count_definition(restored.inventory_state(), RIDE), 1);
}
