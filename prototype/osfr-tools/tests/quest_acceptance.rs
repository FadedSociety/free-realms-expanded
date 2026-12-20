//! Lifetime provisions: the native accept is 49/2, not the offer, journal or 49/14 payout.
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
use npc_quest_chain::*;
use osfr_tools::{gameplay::{Gameplay, GameplayState, Outcome}, inventory::Inventory, quest_engine::QuestStatus};
use serde_json::json;
use std::collections::BTreeMap;

const LESSON: u32 = 3_050_015;
const STEAK: u32 = 33;
const GROCERIES: [i32; 4] = [2877, 2862, 2889, 2900];

fn fixture() -> Fixture {
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    fixture.copy_content("recipes.json");
    fixture
}

fn pending(state: &mut GameplayState, id: u32, steps: usize) {
    seed_quest(state, id, QuestStatus::Offered, &vec![0; steps]);
    state.npc_quests.as_mut().unwrap().pending_offer = Some(id);
}

fn offered(fixture: &Fixture) -> GameplayState {
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, 45, &[1, 45]);
    pending(&mut state, LESSON, 3);
    state
}

fn bag(game: &Gameplay) -> BTreeMap<i32, u32> {
    let mut totals = BTreeMap::new();
    for item in &game.inventory_state().items {
        *totals.entry(item.definition_id).or_default() += item.count;
    }
    totals
}

fn steak_add(packet: &[u8]) -> bool {
    packet.starts_with(&[0x3f, 0, 1]) && packet.get(3..7) == Some(STEAK.to_le_bytes().as_slice())
}

fn assert_delivery(game: &Gameplay, out: &Outcome, before: &GameplayState, mut expected: BTreeMap<i32, u32>) {
    for id in GROCERIES { *expected.entry(id).or_default() += 6; }
    assert_eq!(bag(game), expected, "two portions, no clothing or turn-in items");
    let saved = game.state();
    assert_eq!(saved.inventory.coins, before.inventory.coins);
    assert_eq!(saved.sc_wallet, before.sc_wallet);
    assert_eq!(saved.profiles, before.profiles);
    assert!(saved.learned_recipes.contains(&STEAK));
    assert!(!saved.learned_recipes.contains(&40), "another patterned recipe stays locked");
    assert!(out.changed && saved.npc_quests.unwrap().provisioned.contains(&LESSON));
    let rows: Vec<_> = out.replies.iter().filter(|p| steak_add(p)).collect();
    assert_eq!(rows.len(), 1, "the client gets one new steak row");
    // RecipeData reader 0090a720: four 32-byte components, each naming its actual bag instance.
    let row = rows[0];
    assert_eq!(u32::from_le_bytes(row[32..36].try_into().unwrap()), 4);
    for component in row[36..36 + 4 * 32].chunks_exact(32) {
        let key = i32::from_le_bytes(component[20..24].try_into().unwrap());
        let definition = i32::from_le_bytes(component[28..32].try_into().unwrap());
        assert!(GROCERIES.contains(&definition));
        assert!(saved.inventory.items.iter().any(|item| item.id == key && item.definition_id == definition));
    }
    let pos = out.replies.iter().position(|p| steak_add(p)).unwrap();
    assert_eq!(out.replies[..pos].iter().filter(|p| p.starts_with(&[38, 0, 2, 0]) || p.starts_with(&[38, 0, 3, 0])).count(), 4);
}

#[test]
fn acceptance_supplies_follow_only_the_matching_accept_and_survive_consumption() {
    let f = fixture();
    let before = offered(&f);
    let player = character_at(0, [0.0; 3]);
    let mut game = f.game(Some(before.clone()));
    let initial = bag(&game);
    assert!(!game.state().learned_recipes.contains(&STEAK));
    let stale = send(&mut game, &player, &quest_reply(LESSON + 1, true), 1_000);
    assert!(!stale.changed && !stale.replies.iter().any(|p| steak_add(p)));
    let out = accept(&mut game, &player, LESSON, 2_000);
    assert_delivery(&game, &out, &before, initial.clone());
    let after = game.state();
    let again = send(&mut game, &player, &quest_reply(LESSON, true), 2_001);
    assert!(!again.changed && !again.replies.iter().any(|p| steak_add(p)));
    let mut inventory = Inventory::load(f.path(), Some(after.inventory.clone())).unwrap();
    for row in &after.inventory.items {
        if GROCERIES.contains(&row.definition_id) {
            let old = before.inventory.items.iter().find(|old| old.id == row.id).map_or(0, |old| old.count);
            if row.count > old { inventory.consume(row.id, row.count - old).unwrap(); }
        }
    }
    game.adopt_trade_inventory(inventory.state().clone()).unwrap();
    assert_eq!(bag(&game), initial);
    let mut restored = f.save_and_reload(&game, &player);
    restored.initialize_world(&player, 3_000).unwrap();
    assert_eq!(bag(&restored), initial);
    assert!(send(&mut restored, &player, &quest_abandon(LESSON), 4_000).changed);
    let mut reoffered = restored.state();
    pending(&mut reoffered, LESSON, 3);
    let mut restored = f.game(Some(reoffered));
    let second = accept(&mut restored, &player, LESSON, 5_000);
    assert_eq!(bag(&restored), initial, "consumed supplies were not replaced");
    assert!(!second.replies.iter().any(|p| steak_add(p)));
}

#[test]
fn acceptance_supplies_recover_pre_change_active_save_but_not_an_unaccepted_offer() {
    let f = fixture();
    let mut before = offered(&f);
    let player = character_at(0, [0.0; 3]);
    let mut offered = f.game(Some(before.clone()));
    let original = bag(&offered);
    offered.initialize_world(&player, 1_000).unwrap();
    assert_eq!(bag(&offered), original);
    assert!(!offered.state().learned_recipes.contains(&STEAK));
    seed_quest(&mut before, LESSON, QuestStatus::Active, &[1, 0, 0]);
    before.npc_quests.as_mut().unwrap().pending_offer = None;
    let legacy = serde_json::to_value(&before).unwrap();
    assert!(legacy["npc_quests"].get("provisioned").is_none());
    let mut game = f.game(Some(serde_json::from_value(legacy).unwrap()));
    let out = game.initialize_world(&player, 2_000).unwrap();
    assert_delivery(&game, &out, &before, original);
    let delivered = bag(&game);
    let mut reloaded = f.save_and_reload(&game, &player);
    let login = reloaded.initialize_world(&player, 3_000).unwrap();
    assert!(!login.replies.iter().any(|p| steak_add(p)));
    assert_eq!(bag(&reloaded), delivered);
}

#[test]
fn acceptance_supplies_refuse_partial_items_or_recipes_and_another_quest_can_grant_items_alone() {
    const OTHER: u32 = 3_000_021;
    let f = fixture();
    let player = character_at(0, [0.0; 3]);
    let mut state = f.game(None).state();
    pending(&mut state, OTHER, 1);
    let item = json!({"definition_id":2900,"count":2,"source":[{"kind":"reconstructed","evidence":"(R) Synthetic lesson"}]});
    let mut missing_item = item.clone();
    missing_item["definition_id"] = json!(i32::MAX);
    for invalid in [json!({"items":[item, missing_item]}), json!({"items":[item],"recipe_ids":[33,u32::MAX]})] {
        f.patch_quest("adventurer.json", OTHER, |row| row["acceptance"] = invalid);
        let mut game = f.game(Some(state.clone()));
        let before = game.state();
        let reply = send(&mut game, &player, &quest_reply(OTHER, true), 1_000);
        assert!(said(&reply, "Quest supplies not delivered"));
        assert!(!reply.replies.iter().any(|p| p.starts_with(&[0x3f,0,1]) || p.starts_with(&[38,0,2,0]) || p.starts_with(&[38,0,3,0])));
        let refused = game.state();
        assert_eq!(refused.inventory, before.inventory);
        assert_eq!(refused.learned_recipes, before.learned_recipes);
        let journal = refused.npc_quests.unwrap();
        assert!(!journal.provisioned.contains(&OTHER) && !journal.quests.contains_key(&OTHER));
    }
    f.patch_quest("adventurer.json", OTHER, |row| row["acceptance"] = json!({"items":[item]}));
    let mut game = f.game(Some(state));
    let mut expected = bag(&game);
    *expected.entry(2900).or_default() += 2;
    accept(&mut game, &player, OTHER, 2_000);
    assert_eq!(bag(&game), expected);
    assert!(!game.state().learned_recipes.contains(&STEAK));
}

#[test]
fn acceptance_supplies_wait_for_bag_space_on_an_old_save_and_ignore_finished_quests() {
    let f = fixture();
    let player = character_at(0, [0.0; 3]);
    let mut state = offered(&f);
    state.npc_quests.as_mut().unwrap().pending_offer = None;
    seed_quest(&mut state, LESSON, QuestStatus::Completed, &[1, 2, 1]);
    let mut finished = f.game(Some(state.clone()));
    let initial = bag(&finished);
    finished.initialize_world(&player, 1_000).unwrap();
    assert_eq!(bag(&finished), initial);
    assert!(!finished.state().learned_recipes.contains(&STEAK));

    seed_quest(&mut state, LESSON, QuestStatus::Active, &[1, 0, 0]);
    // An old player has spent the ingredients and filled every shown slot.
    state.inventory.items.retain(|item| !GROCERIES.contains(&item.definition_id));
    fill_bag(&mut state);
    let mut next = state.inventory.next_instance_id.unwrap() as i32;
    while state.inventory.bag_stacks() < BAG_SLOTS {
        let mut filler = state.inventory.items.iter().find(|i| i.definition_id == FILLER_ITEM).unwrap().clone();
        filler.id = next;
        next += 1;
        state.inventory.items.push(filler);
    }
    state.inventory.next_instance_id = Some(i64::from(next));
    let mut full = f.game(Some(state.clone()));
    let refused = full.initialize_world(&player, 2_000).unwrap();
    assert!(said(&refused, "not enough room"));
    assert_eq!(full.inventory_state(), &state.inventory);
    let mut retry = full.state();
    assert!(!retry.learned_recipes.contains(&STEAK));
    assert!(!retry.npc_quests.as_ref().unwrap().provisioned.contains(&LESSON));
    retry.inventory.items.truncate(retry.inventory.items.len() - 4);
    let mut game = f.game(Some(retry));
    let out = game.initialize_world(&player, 3_000).unwrap();
    assert!(out.replies.iter().any(|p| steak_add(p)));
    assert!(GROCERIES.iter().all(|id| bag(&game).get(id) == Some(&6)));
}

#[test]
fn acceptance_content_rejects_repeatable_empty_duplicate_and_invalid_item_rows() {
    use osfr_tools::content::QuestAcceptance;
    let item = json!({"definition_id":2900,"count":2,"source":[{"kind":"reconstructed","evidence":"(R) Test ingredient"}]});
    let valid = |row, repeatable| serde_json::from_value::<QuestAcceptance>(row)
        .is_ok_and(|grant| grant.validate(71, repeatable).is_ok());
    assert!(valid(json!({"recipe_ids":[33]}), false));
    assert!(valid(json!({"items":[item]}), false));
    assert!(!valid(json!({"items":[item]}), true));
    for bad in [
        json!({}), json!({"recipe_ids":[0]}), json!({"recipe_ids":[33,33]}),
        json!({"items":[item,item]}), json!({"recipe_ids":[33],"coins":99}),
    ] {
        assert!(!valid(bad, false));
    }
    for (field, value) in [("count", json!(0)), ("count", json!(1_u64 << 31)),
        ("definition_id", json!(-1)), ("source", json!([]))] {
        let mut invalid = item.clone();
        invalid[field] = value;
        assert!(!valid(json!({"items":[invalid]}), false));
    }
}
