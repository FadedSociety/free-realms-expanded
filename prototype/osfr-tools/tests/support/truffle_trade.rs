//! Use the ordinary trade lock, timer and dual accept. Only the partner's initial
//! stock is supplied; the quest owner has to get the other flavors by trading.
use super::*;
use npc_quest_chain as q;
use osfr_tools::{
    event_calendar::{Mode, write_override},
    gameplay::Gameplay,
    quest_engine::QuestStatus,
};

const QUEST: u32 = 3_958_181;
const FENWINK: u64 = 9_500_000_385;
const NOW: u64 = 1_798_200_000_000;
const DAY: u64 = 86_400_000;
const BOX: [i32; 5] = [77324, 77325, 77328, 77327, 77326];

fn stock(game: &Gameplay, definition: i32) -> u32 {
    game.inventory_state().items.iter().filter(|row| row.definition_id == definition)
        .map(|row| row.spendable()).sum()
}

fn swap(world: &mut World, game: &mut Gameplay, give: i32, get: i32) {
    let id = world.open();
    for (player, def) in [(A, give), (B, get)] {
        let stack = world.inv(player).items.into_iter().find(|row| row.definition_id == def).unwrap();
        world.send(player, &offer_item(id, stack.id, 1)).unwrap();
    }
    let agreed = world.lock_and_accept(id).settlement.unwrap();
    let side = agreed.sides.iter().find(|s| s.guid == A).unwrap();
    assert_eq!(game.inventory_state(), &side.before);
    let updates = game.adopt_trade_inventory(side.after.clone()).unwrap();
    assert!(updates.iter().any(|p| q::has_family(p, 49, 9, Some(QUEST))));
    world.trades.settled(id, true).unwrap();
    assert_eq!(game.inventory_state(), &world.inv(A));
    // The host refreshes definition flags between trades, including new flavors.
    world.trades.sync_inventory(A, game.trade_inventory().unwrap()).unwrap();
    let counters = q::counts(game, QUEST);
    assert_eq!(counters[..5], BOX.map(|item| u32::from(stock(game, item) != 0)));
}

#[test]
fn fenwink_does_not_spend_the_batch_or_lock_the_journal_on_a_full_bag() {
    let fixture = q::Fixture::minimal(A).with_bulk_quests();
    let live = fixture.open_live_events([]);
    write_override(&live, "festival_of_hearts", Some(Mode::On)).unwrap();
    let at = q::character_at_for(A, 0, q::content_position("merry_vale.json", FENWINK));
    let mut full = fixture.game(None).state();
    q::fill_bag(&mut full);
    let mut game = fixture.game(Some(full));
    game.set_event_clock(Some(NOW));
    game.set_world_dir(Some(live)).unwrap();
    q::offer(&mut game, &at, FENWINK, QUEST, 100);
    let before = game.inventory_state().clone();
    q::send(&mut game, &at, &q::quest_reply(QUEST, true), 110);
    assert_eq!(game.inventory_state(), &before);
    assert_eq!(game.state().truffle_batch_ms, None);
    assert_eq!(q::pending_offer(&game), None);
    let mut freed = before;
    freed.items.pop();
    game.adopt_trade_inventory(freed).unwrap();
    q::offer(&mut game, &at, FENWINK, QUEST, 120);
    q::accept(&mut game, &at, QUEST, 130);
    assert_eq!(game.inventory_state().items.len(), osfr_tools::inventory::MAX_ITEMS);
    assert_eq!(BOX.map(|id| stock(&game, id)).iter().sum::<u32>(), 5);
}

#[test]
fn fenwink_rechecks_the_actual_box_after_trades_relog_abandon_and_daily_reset() {
    let fixture = q::Fixture::minimal(A).with_bulk_quests();
    let live = fixture.open_live_events([]);
    write_override(&live, "festival_of_hearts", Some(Mode::On)).unwrap();
    let at = q::character_at_for(A, 0, q::content_position("merry_vale.json", FENWINK));
    let open = |game: &mut Gameplay, when| {
        game.set_event_clock(Some(when));
        game.set_world_dir(Some(live.clone())).unwrap();
    };
    let mut game = fixture.game(None);
    open(&mut game, NOW);
    q::offer(&mut game, &at, FENWINK, QUEST, 100);
    q::send(&mut game, &at, &q::quest_reply(QUEST, false), 110);
    assert!(BOX.iter().all(|&id| stock(&game, id) == 0));
    for run in 1..=2 {
        let t = run * 10_000;
        q::offer(&mut game, &at, FENWINK, QUEST, t);
        q::accept(&mut game, &at, QUEST, t + 10);
        let starter = BOX.into_iter().find(|&id| stock(&game, id) == 5).unwrap();
        assert_eq!(q::counts(&game, QUEST)[..5], BOX.map(|id| u32::from(id == starter)));
        assert_eq!(BOX.map(|id| stock(&game, id)).iter().sum::<u32>(), 5);
        if run == 1 {
            q::send(&mut game, &at, &q::quest_abandon(QUEST), t + 20);
            game = fixture.save_and_reload(&game, &at);
            open(&mut game, NOW);
            q::offer(&mut game, &at, FENWINK, QUEST, t + 30);
            q::accept(&mut game, &at, QUEST, t + 40);
            q::send(&mut game, &at, &q::quest_reply(QUEST, true), t + 50);
            assert_eq!(BOX.map(|id| stock(&game, id)).iter().sum::<u32>(), 5);
        }
        let mut partner = fixture.game_as(B, None);
        let mut supply = partner.inventory_state().clone();
        let first_id = supply.items.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        supply.items.extend(BOX.into_iter().enumerate().map(|(i, id)| item(first_id + i as i32, id, 5)));
        supply.next_instance_id = Some(i64::from(first_id) + BOX.len() as i64);
        partner.adopt_trade_inventory(supply).unwrap();
        let mut world = World::new(game.trade_inventory().unwrap(), partner.trade_inventory().unwrap());
        let mut other = BOX.into_iter().rev().filter(|&id| id != starter);
        let first = other.next().unwrap();
        swap(&mut world, &mut game, starter, first);
        q::talk(&mut game, &at, FENWINK, t + 60);
        assert_eq!(q::pending_turnin(&game), None);
        for def in other { swap(&mut world, &mut game, starter, def); }
        assert_eq!(BOX.map(|id| stock(&game, id)), [1; 5]);
        q::talk(&mut game, &at, FENWINK, t + 70);
        q::release_end_screen(&mut game, &at, QUEST, FENWINK, 427167, t + 72);
        // Trade away a needed unit while the card is open, then send the old OK.
        swap(&mut world, &mut game, first, starter);
        assert_eq!(q::pending_turnin(&game), None);
        q::send(&mut game, &at, &q::quest_end_reply(QUEST), t + 80);
        assert_eq!(q::quest_status(&game, QUEST), QuestStatus::Active);
        assert_eq!(stock(&game, 7892), (run - 1) as u32);
        swap(&mut world, &mut game, starter, first);
        q::talk(&mut game, &at, FENWINK, t + 90);
        q::release_end_screen(&mut game, &at, QUEST, FENWINK, 427167, t + 92);
        let paid = q::send(&mut game, &at, &q::quest_end_reply(QUEST), t + 100);
        assert!(paid.replies.iter().any(|p| q::has_family(p, 49, 4, Some(QUEST))));
        assert_eq!(BOX.map(|id| stock(&game, id)), [0; 5]);
        game = fixture.save_and_reload(&game, &at);
        open(&mut game, NOW + DAY * run - 1);
        q::send(&mut game, &at, &q::quest_end_reply(QUEST), t + 110);
        assert_eq!(stock(&game, 7892), run as u32);
        assert_eq!(game.state().npc_quests.unwrap().completions(QUEST), run as u32);
        println!("saved quest {QUEST} run {run}: {} objectives, balance {}, truffle trade", q::counts(&game, QUEST).len(), q::coins(&game));
        assert!(game.npc_offer_blocks(FENWINK).as_array().unwrap().iter()
            .any(|r| r["quest_id"] == QUEST && r["reason"] == "resting"));
        game.set_event_clock(Some(NOW + DAY * run));
        game.tick(&at, t + 2_000).unwrap();
    }
}
