//! FRX-224: the bonus can replace the tier item, not its coins. Only a new entry
//! can complete an album, and the completion shares the chest's transaction.
use super::*;

// Seed 37 rolls a rare chest and a bonus. Its unfiltered roll is the last
// piece of set 179, not the first piece of 178 left missing here.
const SPRING_SEED: u64 = 37;
const LAST_ITEM: i32 = 23_427;
const LAST_ENTRY: i32 = 1_302;

fn almost_full(fixture: &Fixture) -> GameplayState {
    let mut state = Gameplay::load(fixture.path(), None).unwrap().state();
    let mut extras = state.progression_extras.take().unwrap_or_default();
    extras.collections = serde_json::from_value(json!({
        "collected": (LAST_ENTRY + 1..=1_333).collect::<Vec<_>>(),
        "completed": [179, 180, 181],
    }))
    .unwrap();
    state.progression_extras = Some(extras);
    state
}

#[test]
fn the_last_spring_pays_once_and_a_full_album_keeps_the_tier_prize_after_reload() {
    let fixture = fixture();
    let owner = who();
    let (mut game, _) = session(&fixture, Some(almost_full(&fixture)));
    game.seed_collection_rolls(SPRING_SEED);
    let (at, _, spawn) = dig_up(&mut game, &owner, START);
    let before = game.state();
    let request = click(spawn.actor_id);
    let opened = game.handle_in_world(&request, &owner, at + 1).unwrap();
    assert!(opened.changed);
    assert_eq!(removals(&opened.replies, spawn.actor_id), 1);
    assert_eq!(opened.replies.iter().filter(|p| p.starts_with(&[38, 0, 10, 0])).count(), 1);
    let paid = game.state();
    let ledger = &paid.progression_extras.as_ref().unwrap().collections;
    assert!(ledger.is_collected(LAST_ENTRY) && ledger.is_completed(178));
    assert_eq!(held(&paid)[&LAST_ITEM], held(&before).get(&LAST_ITEM).copied().unwrap_or(0) + 1);
    assert_eq!(paid.inventory.coins, before.inventory.coins + 250 + 4);
    assert!(!game.handle_in_world(&request, &owner, at + 2).unwrap().changed);
    assert_eq!(game.state(), paid);

    // A fresh hunt with the saved character ledger, not a replay of the first chest.
    let saved = serde_json::from_slice(&serde_json::to_vec(&paid).unwrap()).unwrap();
    let (mut next, _) = session(&fixture, Some(saved));
    next.seed_collection_rolls(SPRING_SEED);
    let (at, _, spawn) = dig_up(&mut next, &owner, START);
    let opened = next.handle_in_world(&click(spawn.actor_id), &owner, at + 1).unwrap();
    assert!(opened.changed);
    assert!(!opened.replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])));
    let full = next.state();
    assert_eq!(&full.progression_extras.as_ref().unwrap().collections, ledger);
    assert_eq!(full.inventory.coins, paid.inventory.coins + 250);
    let mut expected = held(&paid);
    *expected.entry(17_107).or_default() += 1;
    assert_eq!(held(&full), expected, "the original weighted rare-tier item");
}

#[test]
fn a_refused_completion_keeps_the_chest_item_coins_and_ledger_uncommitted() {
    let fixture = fixture();
    let mut state = almost_full(&fixture);
    // The tier's coins fit; it is the subsequent album payout that overflows.
    state.inventory.coins = i32::MAX as u32 - 250;
    let (mut game, _) = session(&fixture, Some(state));
    game.seed_collection_rolls(SPRING_SEED);
    let owner = who();
    let (at, _, spawn) = dig_up(&mut game, &owner, START);
    let before = game.state();
    for now in [at + 1, at + 2] {
        let refused = game.handle_in_world(&click(spawn.actor_id), &owner, now).unwrap();
        assert!(!refused.changed);
        assert_eq!(refused.replies, [chat::system("You cannot open that treasure right now.")]);
        assert_eq!(game.state(), before);
    }
}

#[test]
fn a_repeat_tier_item_still_stacks_but_never_pays_its_set_twice() {
    let fixture = fixture();
    let mut state = Gameplay::load(fixture.path(), None).unwrap().state();
    let mut extras = state.progression_extras.take().unwrap_or_default();
    // The common chest's 3149 fills entry 68 of set 13.
    extras.collections = serde_json::from_value(json!({
        "collected": [65, 66, 67, 69, 70, 71, 72],
    }))
    .unwrap();
    state.progression_extras = Some(extras);
    let owner = who();
    for completion_coins in [6, 0] {
        let coins = state.inventory.coins;
        let count = held(&state).get(&3149).copied().unwrap_or(0);
        let (mut game, _) = session(&fixture, Some(state));
        game.seed_collection_rolls(0);
        let (at, _, spawn) = dig_up(&mut game, &owner, START);
        let out = game.handle_in_world(&click(spawn.actor_id), &owner, at + 1).unwrap();
        assert!(out.changed);
        assert_eq!(
            out.replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])),
            completion_coins != 0
        );
        state = game.state();
        assert_eq!(held(&state)[&3149], count + 1);
        assert_eq!(state.inventory.coins, coins + 15 + completion_coins);
        assert!(state.progression_extras.as_ref().unwrap().collections.is_completed(13));
    }
}

#[test]
fn a_bonus_draw_uses_each_eligible_piece_and_never_rerolls_on_retry() {
    for (seed, expected) in [(3, 23_427), (5, 23_458)] {
        let mut dig = Dig::dog(seed);
        let chest = dig.until_chest(120_000).unwrap().chest().unwrap();
        for _ in 0..2 {
            let grant = dig.service.open_treasure(chest.actor_id, OWNER, dig.owner, dig.at, |id| {
                matches!(id, 23_427 | 23_458)
            }).unwrap();
            assert_eq!(grant.items.len(), 1);
            assert_eq!(grant.items[0].definition_id, expected);
        }
    }
}
