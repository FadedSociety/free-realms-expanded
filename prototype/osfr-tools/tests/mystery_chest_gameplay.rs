//! Shipped inventory and private content integration; no game assets or donor code embedded here.
use osfr_tools::{
    character_store::CharacterState,
    game_store,
    gameplay::Gameplay,
    inventory::{Inventory, MAX_ITEMS},
    mystery_chest::Request::{Check, Use},
    mystery_chest_loot::MysteryChests,
};
use std::{fs, path::PathBuf};

fn release() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release")
}

fn chest_and_key() -> (MysteryChests, Inventory, i32, i32) {
    let dir = release();
    let mut bag = Inventory::load(&dir, None).unwrap();
    let chests = MysteryChests::load(&dir, &bag).unwrap().unwrap();
    let chest = bag.grant(0, 910100, 2).unwrap().granted[0].0;
    let key = bag.grant(0, 78137, 2).unwrap().granted[0].0;
    (chests, bag, chest, key)
}

#[test]
fn confirmation_cannot_spend_a_replacement_key_or_a_changed_stack() {
    let (chests, mut bag, chest, key) = chest_and_key();
    let mut pending = None;
    let mut refuse = |bag: &mut Inventory, player, change: &dyn Fn(&mut Inventory)| {
        let check = chests.handle(bag, &mut pending, Check(chest), 1, false, 1).unwrap();
        assert_eq!(check.replies[0].last(), Some(&1));
        change(bag);
        let before = bag.state().clone();
        let denied = chests.handle(bag, &mut pending, Use(chest), player, false, 1).unwrap();
        assert!(!denied.changed);
        assert_eq!(bag.state(), &before);
    };
    refuse(&mut bag, 1, &|bag| {
        bag.consume(key, 2).unwrap();
        bag.grant(0, 78137, 2).unwrap();
    });
    refuse(&mut bag, 1, &|bag| {
        bag.grant(0, 910100, 1).unwrap();
    });
    refuse(&mut bag, 1, &|bag| {
        bag.grant(0, 78137, 1).unwrap();
    });
    refuse(&mut bag, 2, &|_| {});

    chests.handle(&mut bag, &mut pending, Check(chest), 1, false, 1).unwrap();
    assert!(chests.handle(&mut bag, &mut pending, Use(chest), 1, false, 1).unwrap().changed);
    let after = bag.state().clone();
    assert!(!chests.handle(&mut bag, &mut pending, Use(chest), 1, false, 1).unwrap().changed);
    assert_eq!(bag.state(), &after, "replay must not spend the remaining pair");
}

#[test]
fn banked_chests_and_keys_cannot_be_confirmed_or_spent() {
    let (chests, mut bag, chest, key) = chest_and_key();
    for banked in [chest, key] {
        let mut pending = None;
        chests.handle(&mut bag, &mut pending, Check(chest), 1, false, 1).unwrap();
        let mut state = bag.state().clone();
        state.items.iter_mut().find(|item| item.id == banked).unwrap().stored_count = 2;
        let mut stored = Inventory::load(&release(), Some(state.clone())).unwrap();
        let denied = chests.handle(&mut stored, &mut pending, Use(chest), 1, false, 1).unwrap();
        assert!(!denied.changed, "banked after confirmation");
        let check = chests.handle(&mut stored, &mut pending, Check(chest), 1, false, 1).unwrap();
        assert_eq!(check.replies[0].last(), Some(&0));
        assert_eq!(stored.state(), &state);
        assert!(!chests.handle(&mut bag, &mut pending, Use(chest), 1, false, 1).unwrap().changed);
    }
}

fn fill_records(bag: &mut Inventory) {
    let id = bag.grant(0, 60920, 1).unwrap().granted[0].0;
    let mut state = bag.state().clone();
    let filler = state.items.iter().find(|item| item.id == id).unwrap().clone();
    let mut next = state.next_instance_id.unwrap();
    while state.items.len() < MAX_ITEMS {
        state.items.push(osfr_tools::inventory::InventoryItem {
            id: i32::try_from(next).unwrap(),
            ..filler.clone()
        });
        next += 1;
    }
    state.next_instance_id = Some(next);
    *bag = Inventory::load(&release(), Some(state)).unwrap();
}

#[test]
fn full_bag_rejects_only_net_growth() {
    let (chests, mut bag, chest, key) = chest_and_key();
    fill_records(&mut bag);
    let before = bag.state().clone();
    let mut pending = None;
    chests.handle(&mut bag, &mut pending, Check(chest), 1, false, 1).unwrap();
    let denied = chests.handle(&mut bag, &mut pending, Use(chest), 1, false, 1).unwrap();
    assert!(!denied.changed);
    assert!(denied.granted.is_empty());
    assert!(!denied.replies.iter().any(|p| p.starts_with(&[38, 0]) || p.starts_with(&[50, 0])));
    assert_eq!(bag.state(), &before, "both items and the allocator survive");

    // One free record suffices even when both input stacks survive.
    let mut roomy = bag.clone();
    roomy.consume_definition(60920, 1).unwrap();
    chests.handle(&mut roomy, &mut pending, Check(chest), 1, false, 1).unwrap();
    let paid = chests.handle(&mut roomy, &mut pending, Use(chest), 1, false, 1).unwrap();
    assert!(paid.changed && !paid.granted.is_empty());
    assert_eq!(roomy.state().items.len(), MAX_ITEMS);
    for id in [chest, key] {
        assert!(roomy.state().items.iter().any(|row| row.id == id && row.count == 1));
    }

    // With one key left the grant can use the stack that opening frees.
    bag.consume(key, 1).unwrap();
    chests.handle(&mut bag, &mut pending, Check(chest), 1, false, 1).unwrap();
    let opened = chests.handle(&mut bag, &mut pending, Use(chest), 1, false, 1).unwrap();
    assert!(opened.changed);
    assert_eq!(bag.state().items.len(), MAX_ITEMS);
    assert!(!bag.state().items.iter().any(|item| item.id == key));
    assert!(bag.state().items.iter().any(|item| item.id == chest && item.count == 1));
    let panel = opened.replies.iter().find(|p| p.starts_with(&[50, 0, 1])).unwrap();
    let reward = i32::from_le_bytes(panel[106..110].try_into().unwrap());
    assert!(bag.state().items.iter().any(|row| row.id == reward && row.count == 1));
}

#[test]
fn a_quest_gift_needs_no_key_and_does_not_spend_a_chest() {
    let (chests, mut bag, chest, key) = chest_and_key();
    bag.consume(key, 2).unwrap();
    bag.grant(0, 9099, 1).unwrap();
    let (replies, _) = chests.open_gifts(&mut bag, 1, false, 1, &|_, _| 0);
    let panel = replies.iter().find(|p| p.starts_with(&[50, 0, 1])).unwrap();
    let reward = i32::from_le_bytes(panel[106..110].try_into().unwrap());
    assert!(!bag.state().items.iter().any(|row| row.definition_id == 9099));
    assert!(bag.state().items.iter().any(|row| row.id == chest && row.count == 2));
    assert!(bag.state().items.iter().any(|row| row.id == reward && row.id != chest));
}

#[test]
fn luau_party_favor_survives_a_full_bag_or_coin_overflow() {
    let dir = release();
    let mut bag = Inventory::load(&dir, None).unwrap();
    let table = MysteryChests::load(&dir, &bag).unwrap().unwrap();
    // A firework would grow the bag: opening one unit leaves the other in its stack.
    bag.grant(0, 450, 2).unwrap();
    fill_records(&mut bag);
    bag.grant_coins(i32::MAX as u32 - 14 - bag.state().coins).unwrap();
    let before = bag.state().clone();
    for draw in [1, 0] {
        let (replies, lines) = table.open_gifts(&mut bag, 77, false, 0, &|_, _| draw);
        assert!(replies.is_empty(), "no consumption, balance update or prize panel");
        assert!(!lines.is_empty());
        assert_eq!(bag.state(), &before, "both favors, coins and allocator survive");
    }

    bag.consume_definition(60920, 1).unwrap();
    let (replies, _) = table.open_gifts(&mut bag, 77, false, 0, &|_, _| 1);
    assert_eq!(replies.iter().filter(|p| p.starts_with(&[50, 0, 1])).count(), 2);
    assert!(!bag.state().items.iter().any(|row| row.definition_id == 450));
    assert_eq!(bag.state().coins, before.coins);
}

fn content() -> PathBuf {
    PathBuf::from(std::env::var_os("OSFR_CHEST_CONTENT").expect("private chest test package"))
}
fn character() -> CharacterState {
    serde_json::from_value(
        serde_json::json!({"guid":1,"zone_id":1,"position":[0.0,0.0,0.0],"rotation":[0.0,0.0,1.0]}),
    )
    .unwrap()
}
fn request(sub: u16, id: i32) -> Vec<u8> {
    [
        42u16.to_le_bytes().as_slice(),
        sub.to_le_bytes().as_slice(),
        id.to_le_bytes().as_slice(),
    ]
    .concat()
}
fn ids(game: &Gameplay) -> (i32, i32) {
    let s = game.state();
    (
        s.inventory
            .items
            .iter()
            .find(|i| i.definition_id == 910100)
            .unwrap()
            .id,
        s.inventory
            .items
            .iter()
            .find(|i| i.definition_id == 78137)
            .unwrap()
            .id,
    )
}
fn count(game: &Gameplay, definition: i32) -> u32 {
    game.state()
        .inventory
        .items
        .iter()
        .filter(|i| i.definition_id == definition)
        .map(|i| i.count)
        .sum()
}

#[test]
#[ignore = "requires private reconstructed Mystery Chest test package"]
fn private_confirmation_atomic_grant_replay_and_disk_restore() {
    let dir = content();
    let mut game = Gameplay::load(&dir, None).unwrap();
    let ch = character();
    let (chest, key) = ids(&game);
    let before = game.state();
    let check = game.handle_in_world(&request(16, chest), &ch, 0).unwrap();
    assert_eq!(
        check.replies.len(),
        1,
        "normal check must produce confirmation packet"
    );
    assert_eq!(&check.replies[0][..4], &[38, 0, 30, 0]);
    assert!(!check.changed);
    assert_eq!(game.state(), before);
    let won = game.handle_in_world(&request(15, chest), &ch, 1).unwrap();
    if let Some(dir) = std::env::var_os("OSFR_CHEST_EVIDENCE") {
        let dir = PathBuf::from(dir);
        fs::write(dir.join("check-reply.bin"), &check.replies[0]).unwrap();
        for (index, packet) in won.replies.iter().enumerate() {
            fs::write(dir.join(format!("grant-reply-{index}.bin")), packet).unwrap();
        }
    }
    assert!(won.changed);
    assert_eq!(count(&game, 910100), 1);
    assert_eq!(count(&game, 78137), 1);
    assert_eq!(count(&game, 11584), 1);
    assert!(won.replies.iter().any(|p| p.starts_with(&[50, 0, 1])));
    let after = game.state();
    let repeat = game.handle_in_world(&request(15, chest), &ch, 2).unwrap();
    assert!(!repeat.changed);
    assert_eq!(
        game.state(),
        after,
        "replayed confirm must not open remaining stack"
    );
    let save = dir
        .parent()
        .unwrap()
        .join(format!("chest-save-{}.json", std::process::id()));
    let snap = game_store::Snapshot {
        character: ch.clone(),
        gameplay: Some(after.clone()),
        pets: None,
    };
    game_store::save(&save, &snap).unwrap();
    let restored = game_store::load_or_create(&save, ch.clone()).unwrap();
    let mut fresh = Gameplay::load(&dir, restored.gameplay).unwrap();
    assert_eq!(fresh.state(), after);
    assert!(
        !fresh
            .handle_in_world(&request(15, chest), &ch, 3)
            .unwrap()
            .changed
    );
    assert_eq!(fresh.state(), after);
    fresh.handle_in_world(&request(16, chest), &ch, 4).unwrap();
    assert!(
        fresh
            .handle_in_world(&request(15, chest), &ch, 5)
            .unwrap()
            .changed
    );
    assert_eq!(count(&fresh, 910100), 0);
    assert_eq!(count(&fresh, 78137), 0);
    assert_eq!(count(&fresh, 11584), 2);
    let final_state = fresh.state();
    assert!(
        !fresh
            .handle_in_world(&request(15, chest), &ch, 6)
            .unwrap()
            .changed
    );
    assert_eq!(fresh.state(), final_state);
    assert!(!final_state.inventory.items.iter().any(|i| i.id == key));
    fs::remove_file(save).unwrap();
}

#[test]
#[ignore = "requires private reconstructed Mystery Chest test package"]
fn private_missing_key_forged_item_and_malformed_requests_conserve_everything() {
    let dir = content();
    let base = Gameplay::load(&dir, None).unwrap();
    let ch = character();
    let (chest, _) = ids(&base);
    let mut state = base.state();
    state.inventory.items.retain(|i| i.definition_id != 78137);
    let mut game = Gameplay::load(&dir, Some(state)).unwrap();
    let before = game.state();
    let check = game.handle_in_world(&request(16, chest), &ch, 0).unwrap();
    assert_eq!(check.replies[0].last(), Some(&0));
    assert!(
        !game
            .handle_in_world(&request(15, chest), &ch, 1)
            .unwrap()
            .changed
    );
    assert_eq!(game.state(), before);
    let normal_item = before
        .inventory
        .items
        .iter()
        .find(|i| i.definition_id != 910100)
        .unwrap()
        .id;
    for item in [normal_item, i32::MAX] {
        assert_eq!(
            game.handle_in_world(&request(16, item), &ch, 2)
                .unwrap()
                .replies[0]
                .last(),
            Some(&0)
        );
        assert!(
            !game
                .handle_in_world(&request(15, item), &ch, 3)
                .unwrap()
                .changed
        );
        assert_eq!(game.state(), before);
    }
    for sub in [16, 15] {
        let mut malformed = request(sub, chest);
        malformed.push(0);
        assert!(game.handle_in_world(&malformed, &ch, 4).is_err());
        assert_eq!(game.state(), before);
    }
}

#[test]
#[ignore = "requires private reconstructed Mystery Chest test package"]
fn private_failed_reward_allocation_rolls_back_both_consumptions() {
    let dir = content();
    let base = Gameplay::load(&dir, None).unwrap();
    let ch = character();
    let (chest, _) = ids(&base);
    let mut state = base.state();
    state.inventory.next_instance_id = Some(i64::from(i32::MAX) + 1);
    let mut game = Gameplay::load(&dir, Some(state)).unwrap();
    let before = game.state();
    game.handle_in_world(&request(16, chest), &ch, 0).unwrap();
    assert!(game.handle_in_world(&request(15, chest), &ch, 1).is_err());
    assert_eq!(
        game.state(),
        before,
        "chest and key must survive failed grant"
    );
}

#[test]
#[ignore = "requires private reconstructed Mystery Chest test package"]
fn private_confirmation_is_cleared_on_session_reset() {
    let mut game = Gameplay::load(&content(), None).unwrap();
    let ch = character();
    let (chest, _) = ids(&game);
    game.handle_in_world(&request(16, chest), &ch, 0).unwrap();
    let before = game.state();
    game.reset_session();
    assert!(
        !game
            .handle_in_world(&request(15, chest), &ch, 1)
            .unwrap()
            .changed
    );
    assert_eq!(game.state(), before);
}
