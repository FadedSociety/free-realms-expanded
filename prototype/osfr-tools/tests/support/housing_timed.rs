use super::*;

const DAY: u64 = 86_400;
const START: u64 = 1_700_000_000;

fn content() -> Content {
    let content = Content::with_catalog(true);
    let ids = [KIT_BLOCK, TABLE_CHAIR, 3067, 3068, 3069, 4977,15914, 911081,36209, 911277,911278, 911272,911273,
        76536,76825,77457];
    let rows = ids.map(|n| item_catalogue::sized_row(n as u32, 64));
    item_catalogue::write(&content.0, &rows);
    content
}

fn at() -> CharacterState {
    CharacterState { zone_id: 25, position: [100., 0., -30.], ..character() }
}

fn now(game: &mut Gameplay, age: u64) { game.set_event_clock(Some((START + age) * 1000)); }

fn click(id: u64) -> Vec<u8> {
    let mut request = vec![26, 0, 8, 0];
    request.extend(fixture_actor_guid(id).to_le_bytes());
    request.push(0);
    request
}

fn install(content: &Content, item: i32) -> (Gameplay, u64, u64) {
    let mut game = owning(content, &[item]);
    now(&mut game, 0);
    let (house, list) = decorating_with_list(&mut game);
    let id = selector_of(&list, item);
    assert_eq!(id, owned(&game, item)[0].0 as u32);
    let fixture = place_item(&mut game, id);
    assert!(owned(&game, item).is_empty());
    (game, house, fixture)
}

#[test]
fn three_gift_types_lock_the_real_item_and_resume_without_duplicate_claims() {
    let content = content();
    for (item, souvenir) in [(911081,36209), (911277,911278), (911272,911273)] {
        let (mut game, house, id) = install(&content, item);
        let placed = game.state();
        for request in [pickup(id), PICKUP_ALL.to_vec(), click(id)] {
            let refused = game.handle_in_world(&request, &at(), 6_500).unwrap();
            assert!(!refused.changed && !housing(&refused.replies).contains(&53));
            assert_eq!(game.state().housing, placed.housing);
            assert_eq!(game.state().inventory, placed.inventory);
        }
        game.handle_in_world(&edit(false), &at(), 7_000).unwrap();
        let first = game.handle_in_world(&click(id), &at(), 8_000).unwrap();
        assert_eq!(first.granted_items.len(), 1, "gift {item}");
        let saved = serde_json::to_vec(&game.state()).unwrap();
        assert_eq!(game.state().housing.unwrap().schema_version, 4);
        let mut game = Gameplay::load(&content.0, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
        now(&mut game, DAY - 1);
        game.handle_in_world(&enter(house), &character(), 9_000).unwrap();
        game.initialize_world(&character(), 10_000).unwrap();
        let early = game.handle_in_world(&click(id), &at(), 11_000).unwrap();
        assert!(!early.changed && early.granted_items.is_empty());
        now(&mut game, DAY);
        assert_eq!(game.handle_in_world(&click(id), &at(), 12_000).unwrap().granted_items.len(), 1);
        now(&mut game, DAY * 30);
        let last = game.handle_in_world(&click(id), &at(), 13_000).unwrap();
        assert!(last.changed && last.granted_items.is_empty());
        assert_eq!(owned(&game, souvenir).len(), 1);
        assert!(owned(&game, item).is_empty());
        assert!(!standing(&game).iter().any(|f| f.fixture_guid == id));
        assert!(game.state().housing.unwrap().timed.is_empty());
        assert!(!game.handle_in_world(&click(id), &at(), 14_000).unwrap().changed);
        assert_eq!(owned(&game, souvenir).len(), 1);
    }
}

fn fill_bag(bag: &mut osfr_tools::inventory::InventoryState) -> u32 {
    let first = bag.next_instance_id.unwrap();
    let mut next = first;
    for _ in bag.bag_stacks()..osfr_tools::inventory::BAG_STACKS {
        bag.items.push(single(next as i32, TABLE_CHAIR));
        next += 1;
    }
    assert!(next > first);
    bag.next_instance_id = Some(next);
    first as u32
}

#[test]
fn full_bag_refuses_without_spending_the_claim_then_retries_after_freeing_a_stack() {
    check_full_bag_retry(&content(), 911081);
}

#[test]
fn owned_pinata_can_retry_after_freeing_a_stack_for_a_new_shirt() {
    check_full_bag_retry(&release_catalog(), 911272);
}

const BIRTHDAY_SHIRTS: [i32; 9] = [9092, 9093, 9094, 9095, 9096, 9097, 9098, 77456, 77457];

fn check_full_bag_retry(content: &Content, item: i32) {
    let (game, house, id) = install(content, item);
    let mut state = game.state();
    let first = fill_bag(&mut state.inventory);
    let mut game = Gameplay::load(&content.0, Some(state)).unwrap();
    now(&mut game, 500);
    game.handle_in_world(&enter(house), &character(), 8_000).unwrap();
    game.initialize_world(&character(), 9_000).unwrap();
    let initial = game.state();
    let refused = game.handle_in_world(&click(id), &at(), 10_000).unwrap();
    assert!(!refused.changed && refused.granted_items.is_empty());
    assert_eq!(game.state().housing, initial.housing);
    assert_eq!(game.state().inventory, initial.inventory);
    game.handle_in_world(&edit(true), &at(), 11_000).unwrap();
    place_item(&mut game, first);
    game.handle_in_world(&edit(false), &at(), 12_000).unwrap();
    let gift = game.handle_in_world(&click(id), &at(), 13_000).unwrap();
    assert_eq!(gift.granted_items.len(), 1);
    if item == 911272 {
        let (instance, count) = gift.granted_items[0];
        assert_eq!(count, 1);
        assert!(game.inventory_state().items.iter().any(|row|
            row.id == instance && row.count == 1 && BIRTHDAY_SHIRTS.contains(&row.definition_id)));
    }
}

#[test]
fn only_the_pinata_owner_can_stack_a_release_shirt_in_a_full_bag() {
    use osfr_tools::inventory::{BAG_STACKS, Inventory};

    let content = release_catalog();
    let (host, house, id) = install(&content, 911272);
    let mut guest = content.game();
    assert!(guest.admit_foreign_lot(host.own_house_lot(house).unwrap(), VISITOR));
    guest.handle_in_world(&enter(house), &visitor(), 6_000).unwrap();
    let visitor_at = CharacterState { guid: VISITOR, ..at() };
    guest.initialize_world(&visitor_at, 7_000).unwrap();
    let before = guest.state();
    let denied = guest.handle_in_world(&click(id), &visitor_at, 8_000).unwrap();
    assert!(!denied.changed && denied.granted_items.is_empty());
    assert_eq!(guest.inventory_state(), &before.inventory);
    assert_eq!(guest.state().housing, before.housing);

    // Every possible draw must fit an existing stack, even with no empty slot.
    let mut state = host.state();
    let mut bag = Inventory::load(&content.0, Some(state.inventory)).unwrap();
    let initial = bag.grant_bundle(0, &BIRTHDAY_SHIRTS.map(|item| (item, 1))).unwrap();
    assert_eq!(initial.granted.len(), BIRTHDAY_SHIRTS.len());
    state.inventory = bag.state().clone();
    fill_bag(&mut state.inventory);
    let mut owner = Gameplay::load(&content.0, Some(state)).unwrap();
    now(&mut owner, 0);
    owner.handle_in_world(&enter(house), &character(), 9_000).unwrap();
    owner.initialize_world(&character(), 10_000).unwrap();
    let gift = owner.handle_in_world(&click(id), &at(), 11_000).unwrap();
    assert_eq!(gift.granted_items.len(), 1);
    let (instance, count) = gift.granted_items[0];
    assert_eq!(count, 1);
    assert!(initial.granted.contains(&(instance, 1)));
    let stack = owner.inventory_state().items.iter().find(|i| i.id == instance).unwrap();
    assert!(BIRTHDAY_SHIRTS.contains(&stack.definition_id));
    assert_eq!(stack.count, 2);
    assert_eq!(owner.inventory_state().bag_stacks(), BAG_STACKS);
}

#[test]
fn creative_copies_never_make_real_prizes_or_clocks() {
    let content = content();
    let mut game = content.game();
    now(&mut game, 0);
    let (_, list) = decorating_with_list(&mut game);
    let before = game.state().inventory;
    let mut clicks = Vec::new();
    for item in [3067, 3068, 3069, 4977, 911081, 911272, 911277] {
        let placed = game.handle_in_world(&place(selector_of(&list, item)), &at(), 5_000).unwrap();
        clicks.push(click(updates(&placed.replies)[0].instance.guid));
    }
    game.handle_in_world(&edit(false), &at(), 6_000).unwrap();
    for age in [0, DAY, 31 * DAY] {
        now(&mut game, age);
        for click in &clicks {
            let denied = game.handle_in_world(click, &at(), 7_000).unwrap();
            assert!(!denied.changed && denied.granted_items.is_empty());
        }
    }
    assert_eq!(game.state().inventory, before);
    assert_eq!(game.state().housing.unwrap().schema_version, 3);
}

#[test]
fn cashberry_and_cashnut_require_a_day_per_harvest_and_do_not_bank_missed_days() {
    let content = content();
    for item in [3067, 3068, 3069] {
        let (mut game, house, id) = install(&content, item);
        game.handle_in_world(&edit(false), &at(), 7_000).unwrap();
        let initial = game.state().inventory.coins;
        for (days, earned) in [(0, 0), (1, 500), (1, 500), (6, 1200), (7, 2200), (50, 2200)] {
            now(&mut game, DAY * days);
            game.handle_in_world(&click(id), &at(), 8_000).unwrap();
            assert_eq!(game.state().inventory.coins, initial + earned);
            game = Gameplay::load(&content.0, Some(game.state())).unwrap();
            now(&mut game, DAY * days);
            game.handle_in_world(&enter(house), &character(), 9_000).unwrap();
            game.initialize_world(&character(), 10_000).unwrap();
        }
        game.handle_in_world(&edit(true), &at(), 11_000).unwrap();
        game.handle_in_world(&pickup(id), &at(), 12_000).unwrap();
        assert_eq!(owned(&game, item).len(), 1);
        assert!(game.state().housing.unwrap().timed.is_empty());
    }
}
#[test]
fn jackpot_water_bloom_wither_harvest_and_exchange_use_elapsed_time() {
    let content = content();
    let (mut game, _, id) = install(&content, 4977);
    game.handle_in_world(&edit(false), &at(), 7_000).unwrap();
    let mut coins = game.state().inventory.coins;
    for (hours, gain) in [(12,0), (24,500), (24,0), (36,0), (48,700), (60,0), (72,1000),
        (120,0), (132,0), (144,500), (720,0)] {
        now(&mut game, hours * 3600);
        game.handle_in_world(&click(id), &at(), 8_000).unwrap();
        coins += gain;
        assert_eq!(game.state().inventory.coins, coins, "hour {hours}");
    }
    assert_eq!(owned(&game, 15914).len(), 1);
    assert!(owned(&game, 4977).is_empty());
}

#[test]
fn stale_timers_cannot_be_rebound_to_other_fixtures_and_legacy_saves_still_open() {
    let content = content();
    let (game, _, _) = install(&content, 4977);
    let mut stale = game.state();
    let housing = stale.housing.as_mut().unwrap();
    for lot in &mut housing.lots {
        lot.fixtures.retain(|f| f.fixture_definition_id != 4977);
        lot.count = lot.fixtures.len() as u32;
    }
    assert!(Gameplay::load(&content.0, Some(stale.clone())).is_err());
    stale.housing.as_mut().unwrap().timed = Default::default();
    assert!(Gameplay::load(&content.0, Some(stale)).is_ok());
    let mut old = game.state();
    let h = old.housing.as_mut().unwrap();
    h.schema_version = 3;
    assert!(Gameplay::load(&content.0, Some(old.clone())).is_err());
    old.housing.as_mut().unwrap().timed = Default::default();
    let old = serde_json::to_vec(&old).unwrap();
    let legacy = Gameplay::load(&content.0, Some(serde_json::from_slice(&old).unwrap())).unwrap();
    assert!(standing(&legacy).iter().any(|f| f.fixture_definition_id == 4977));
}

#[test]
fn watering_visitors_save_only_their_cooldown_and_only_distinct_friends_boost_harvest() {
    let content = content();
    let (mut owner, house, id) = install(&content, 4977);
    owner.handle_in_world(&edit(false), &at(), 7_000).unwrap();
    let mut source = owner.state().housing.unwrap();
    let mut guest = content.game();
    let visitor = CharacterState { guid: VISITOR, ..at() };
    let enter_guest = |guest: &mut Gameplay| {
        assert!(guest.admit_foreign_lot(owner.own_house_lot(house).unwrap(), VISITOR));
        guest.handle_in_world(&enter(house), &super::visitor(), 8_000).unwrap();
        guest.initialize_world(&super::visitor(), 9_000).unwrap();
    };
    enter_guest(&mut guest);
    let coins = guest.state().inventory.coins;
    let player = character().guid;
    assert_eq!(guest.jackpot_visit(&click(id), &visitor), Some((player, id)));
    let mut far = visitor.clone();
    far.position[0] += 75.;
    assert!(guest.jackpot_visit(&click(id), &far).is_none());
    now(&mut guest, DAY / 2);
    let mut stale = source.clone();
    for lot in &mut stale.lots { lot.fixtures.retain(|f| f.fixture_guid != id); }
    assert!(guest.water_jackpot(&mut stale, &visitor, player, id).is_err());
    guest.water_jackpot(&mut source, &visitor, player, id).unwrap();
    let interim = guest.state();
    assert_eq!(interim.inventory.coins, coins + 50);
    assert!(interim.housing.as_ref().unwrap().lots.is_empty());
    let mut guest = Gameplay::load(&content.0, Some(interim)).unwrap();
    enter_guest(&mut guest);
    now(&mut guest, DAY / 2 + 899);
    assert!(guest.water_jackpot(&mut source, &visitor, player, id).is_err());
    now(&mut guest, DAY / 2 + 900);
    guest.water_jackpot(&mut source, &visitor, player, id).unwrap();
    assert_eq!(guest.state().inventory.coins, coins + 100);
    owner.install_watered_plants(&source);
    let balance = owner.state().inventory.coins;
    now(&mut owner, DAY);
    owner.handle_in_world(&click(id), &at(), 10_000).unwrap();
    assert_eq!(owner.state().inventory.coins, balance + 505);
}
