use super::*;
use crate::{encounter::FightFact, quest_engine::QuestEvent};

mod candi;
mod raid;
mod snowfight;
const DEC_13: u64 = 1_797_163_200_000; // 2026-12-13 12:00 UTC
const DAY: u64 = 86_400_000;
const OPEN: u64 = DEC_13 + 12 * DAY;
const COOKIES: [i32; 5] = [76_625, 76_620, 76_634, 76_622, 76_626];

fn load(now: u64, state: Option<GameplayState>) -> Gameplay {
    load_as(now, state, 1)
}

fn load_as(now: u64, state: Option<GameplayState>, guid: u64) -> Gameplay {
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut game = Gameplay::load(&release, state).unwrap();
    game.set_event_clock(Some(now));
    game.bind_npc_quest_catalogue(&crate::content::bundled_content(), guid).unwrap();
    game.tick_live_events(1_500, Some((0, &mut Outcome::default())));
    game
}

fn at_npc(game: &Gameplay, target: u64) -> CharacterState {
    // Snowhill's region is 13, but player interactions take place in the shared world.
    let (_, position) = game.npc_interaction.as_ref().unwrap().location(target).unwrap();
    let guid = game.npc_quests.as_ref().unwrap().state().character_id;
    CharacterState { guid, zone_id: crate::world::OPEN_WORLD_ZONE, position, rotation: [0.0, 0.0, 1.0] }
}

fn at_trina(game: &Gameplay) -> CharacterState {
    at_npc(game, TRINA)
}

fn visit(game: &mut Gameplay) -> Outcome {
    talk_to(game, TRINA, 9_000)
}

fn talk_to(game: &mut Gameplay, target: u64, now: u64) -> Outcome {
    let player = at_npc(game, target);
    game.update_npc_visibility(&player).unwrap();
    snow_click(game, &player, target, now);
    select_at(game, &player, target, 1, now + 10)
}

fn select_at(game: &mut Gameplay, player: &CharacterState, target: u64, option: i32, now: u64) -> Outcome {
    let mut packet = vec![26, 0, 10, 0];
    packet.extend(target.to_le_bytes());
    packet.extend(option.to_le_bytes());
    game.handle_in_world(&packet, player, now).unwrap()
}

fn reply(game: &mut Gameplay, id: u32, sub: u8) -> Outcome {
    reply_at(game, &at_trina(game), id, sub, 5_000)
}

fn reply_at(game: &mut Gameplay, player: &CharacterState, id: u32, sub: u8, now: u64) -> Outcome {
    let mut packet = vec![49, 0, sub, 0, 0, 0];
    packet.extend(id.to_le_bytes());
    if sub == 2 {
        packet.push(1);
    }
    game.handle_in_world(&packet, player, now).unwrap()
}

fn start(game: &mut Gameplay, n: usize) {
    let id = QUESTS[n - 1];
    let engine = game.npc_quests.as_mut().unwrap();
    let offer = engine.offer(id, TRINA);
    assert!(offer.changed, "Day {n}: {:?}", offer.denial);
    reply(game, id, 2);
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(id).unwrap().status, QuestStatus::Active);
}

fn count(game: &Gameplay, id: i32) -> u32 {
    game.inventory.state().items.iter().filter(|i| i.definition_id == id).map(|i| i.count).sum()
}

fn wallet(game: &Gameplay) -> &station_cash::Wallet {
    game.npc_coin_shop.as_ref().unwrap().sc_wallet()
}

const PILE: u64 = 100_000_095_450;
const INVADER: u64 = 100_000_031_443;

fn snow_click(game: &mut Gameplay, player: &CharacterState, target: u64, now: u64) -> Outcome {
    let packet = npc_interaction::NpcInteractRequest { target, trailing_flag: false }.encode();
    game.handle_in_world(&packet, player, now).unwrap()
}

fn at_tree(game: &Gameplay) -> CharacterState {
    CharacterState { position: [225.0, 23.4, 397.0], ..at_trina(game) }
}

#[test]
fn a_gift_thief_is_hit_at_the_present_ring_not_its_spawn_and_stops_when_hit() {
    let mut game = load(DEC_13, None);
    let mut player = at_tree(&game);
    game.update_npc_visibility(&player).unwrap();
    snow_click(&mut game, &player, PILE, 2_000);
    let before = count(&game, 70454);
    game.sample_procession(0, player.position, 6_000);
    let (_, at, _, _) = game.npc_table().unwrap().dressing(INVADER).unwrap();
    assert_eq!(at, [243., 26.45, 407.]);
    snow_click(&mut game, &player, INVADER, 6_001);
    assert_eq!(count(&game, 70454), before, "old position is not a valid hit");
    player.position = at;
    let hit = snow_click(&mut game, &player, INVADER, 7_610);
    assert!(hit.replies.contains(&crate::abilities::effect_packets::encode_play_composite_effect(
        INVADER, 5236, at,
    )));
    assert!(hit.replies.contains(&crate::chat::string_say(INVADER, 421169)));
    let known = std::collections::BTreeSet::from([INVADER]);
    game.sample_procession(0, at, 7_900);
    assert!(game.npc_table().unwrap().procession_steps(&known, &known).next().is_none());
    game.tick(&player, 8_310).unwrap();
    assert_eq!(game.npc_model(INVADER), None);
    game.tick(&player, 12_310).unwrap();
    game.sample_procession(0, at, 12_400);
    let (_, returned, _, _) = game.npc_table().unwrap().dressing(INVADER).unwrap();
    assert!(returned[0] < 234. && returned[2] > 404., "rejoins the moving file");
    assert_eq!(game.npc_model(INVADER), Some(1907));
}

#[test]
fn snowballs_are_seasonal_and_per_player_not_per_quest() {
    let mut game = load(DEC_13, None);
    let mut player = at_tree(&game);
    game.update_npc_visibility(&player).unwrap();
    let before = count(&game, 70454);
    snow_click(&mut game, &player, INVADER, 2_000);
    assert_eq!(count(&game, 70454), before, "no bare-hand coal");
    snow_click(&mut game, &player, PILE, 2_100);
    player.position[0] -= 50.0;
    snow_click(&mut game, &player, INVADER, 2_200);
    assert_eq!(count(&game, 70454), before, "range");
    player = at_tree(&game);
    snow_click(&mut game, &player, INVADER, 32_100);
    assert_eq!(count(&game, 70454), before, "expired snowballs");
    snow_click(&mut game, &player, PILE, 33_000);
    let hit = snow_click(&mut game, &player, INVADER, 33_100);
    assert!(hit.replies.contains(&crate::encounter::animation(INVADER, 1151, false)));
    let after = count(&game, 70454);
    assert!((1..=2).contains(&(after - before)));
    snow_click(&mut game, &player, INVADER, 33_101);
    game.tick(&player, 33_800).unwrap();
    assert_eq!(game.npc_model(INVADER), None);
    snow_click(&mut game, &player, INVADER, 34_000);
    assert_eq!(count(&game, 70454), after, "no duplicate from a falling or hidden target");
    game.tick(&player, 37_800).unwrap();
    assert_eq!(game.npc_model(INVADER), Some(1907));
    let mut again = load(DEC_13, Some(game.state()));
    again.update_npc_visibility(&player).unwrap();
    snow_click(&mut again, &player, INVADER, 2_000);
    assert_eq!(count(&again, 70454), after, "only the coal survives reconnect");
    let id = 3_954_720;
    assert!(again.npc_quests.as_mut().unwrap().offer(id, 9_500_000_745).changed);
    reply(&mut again, id, 2);
    assert_eq!(again.npc_quests.as_ref().unwrap().progress(id).unwrap().counts[0], after.min(50));
    game.set_event_clock(Some(DEC_13 + 90 * DAY));
    game.tick(&player, 40_000).unwrap();
    for target in [PILE, INVADER] {
        assert!(game.npc_table().unwrap().dressing(target).is_none());
        snow_click(&mut game, &player, target, 40_100);
    }
    assert_eq!(count(&game, 70454), after);
}

#[test]
fn everett_reopens_for_fresh_coal_without_resetting_trades_or_other_dailies() {
    const TRADE: u32 = 3_954_720;
    const EVERETT: u64 = 9_500_000_745;
    let mut game = load(DEC_13, None);
    game.open_quests_directly();
    let offer = |game: &mut Gameplay, now| {
        if game.npc_quests.as_ref().unwrap().state().pending_offer != Some(TRADE) {
            talk_to(game, EVERETT, now);
        }
        assert_eq!(game.npc_quests.as_ref().unwrap().state().pending_offer, Some(TRADE));
        reply(game, TRADE, 2);
    };
    assert_eq!(game.npc_quests.as_ref().unwrap().repeat_hours(3_951_040), Some(24));
    for n in 1u32..=20 {
        let now = 10_000 + u64::from(n) * 1_000;
        if n == 6 {
            let saved = serde_json::from_slice(&serde_json::to_vec(&game.state()).unwrap()).unwrap();
            game = load(DEC_13, Some(saved));
            game.open_quests_directly();
        }
        // Banked before talking, as in the public event. No calendar advances.
        game.inventory.grant(0, 70454, 50).unwrap();
        offer(&mut game, now);
        assert_eq!(game.npc_quests.as_ref().unwrap().progress(TRADE).unwrap().counts[0], 50);
        talk_to(&mut game, EVERETT, now + 100);
        assert_eq!(count(&game, 70454), 0);
        assert_eq!(game.npc_quests.as_ref().unwrap().state().pending_turnin, Some(TRADE));
        reply(&mut game, TRADE, 14);
        reply(&mut game, TRADE, 14);
        assert_eq!(count(&game, 76634), n);
        assert_eq!(game.npc_quests.as_ref().unwrap().state().completions(TRADE), n);
        let done = &game.progression_extras.achievement_state_ref().completed;
        assert_eq!(done.contains("wiki:achievement:312:coal-carrier"), n >= 5);
        assert_eq!(done.contains("wiki:achievement:313:coal-train"), n == 20);
    }
    game.inventory.grant(0, 70454, 49).unwrap();
    offer(&mut game, 31_000);
    talk_to(&mut game, EVERETT, 31_100);
    reply(&mut game, TRADE, 14);
    assert_eq!((count(&game, 70454), count(&game, 76634)), (49, 20));
    game.set_event_clock(Some(DEC_13 + 90 * DAY));
    game.tick_live_events(33_000, Some((0, &mut Outcome::default())));
    let journal = game.npc_quests.as_ref().unwrap();
    assert!(!journal.can_offer(TRADE, EVERETT));
    assert_eq!(journal.state().completions(TRADE), 20);
}

fn everett_quest(game: &mut Gameplay, now: u64) -> Outcome {
    let actor = 9_500_000_745;
    let shown = talk_to(game, actor, now);
    let response = npc_interaction::QUEST_CHOICE_RESPONSE;
    if !shown.replies.iter().any(|packet| packet.starts_with(&[26, 0, 3, 0])
        && npc_interaction::decode_dialogue_26_3(packet).unwrap().choices.iter()
            .any(|row| row[0] == response as u32))
    {
        return shown;
    }
    let mut choose = vec![26, 0, 6, 0];
    choose.extend(response.to_le_bytes());
    let (_, position) = game.npc_interaction.as_ref().unwrap().location(actor).unwrap();
    let player = CharacterState { position, ..at_trina(game) };
    game.handle_in_world(&choose, &player, now + 20).unwrap()
}

/// Everett supplies the one cookie not dropped by Crafty Robgoblins.
fn earn_penguin_cookie(game: &mut Gameplay) {
    let id = 3_954_720;
    let cookies = count(game, 76_634);
    let offer = everett_quest(game, 2_000);
    assert!(offer.replies.iter().any(|packet| packet.starts_with(&[49, 0, 1, 0])));
    assert_eq!(game.npc_quests.as_ref().unwrap().state().pending_offer, Some(id));
    reply(game, id, 2);
    let player = at_tree(game);
    game.update_npc_visibility(&player).unwrap();
    for round in 0..50 {
        let before = count(game, 70454);
        if before >= 50 { break; }
        let now = 40_000 + 6_000 * round;
        snow_click(game, &player, PILE, now);
        snow_click(game, &player, INVADER, now + 100);
        let after = count(game, 70454);
        assert!((1..=2).contains(&(after - before)), "throw {round}");
        assert_eq!(game.npc_quests.as_ref().unwrap().progress(id).unwrap().counts[0], after.min(50));
        game.tick(&player, now + 800).unwrap();
        game.tick(&player, now + 5_000).unwrap();
    }
    let coal = count(game, 70454);
    let turn_in = everett_quest(game, 350_000);
    assert!(turn_in.replies.iter().any(|packet| packet.starts_with(&[49, 0, 13, 0])));
    assert_eq!(count(game, 70454), coal - 50);
    assert_eq!(game.npc_quests.as_ref().unwrap().state().pending_turnin, Some(id));
    reply(game, id, 14);
    assert_eq!(count(game, 76_634), cookies + 1);
}

/// Drive the production event consumer and 49/14. Day 2 requires a finished
/// match (Global.Text 441133), not a win or a particular team score.
fn earn(game: &mut Gameplay, n: usize) {
    start(game, n);
    let id = QUESTS[n - 1];
    let mut out = Outcome::default();
    match n {
        3 | 10 => {
            let fight = if n == 3 { 14_028 } else { 14_045 };
            game.credit_combat(vec![], vec![], None, vec![], vec![FightFact::Won { fight }], &mut out).unwrap();
        }
        4 => {
            for cookie in COOKIES {
                game.inventory.consume_definition(cookie, 1).unwrap();
                game.emit_item_use(Some(cookie), &mut out).unwrap();
            }
        }
        8 => {
            game.emit_item_use(Some(76_624), &mut out).unwrap();
            assert_eq!(game.npc_quests.as_ref().unwrap().progress(id).unwrap().counts, [1]);
            game.emit_item_use(Some(76_624), &mut out).unwrap();
        }
        6 => {
            let player = at_tree(game);
            game.update_npc_visibility(&player).unwrap();
            for round in 0..15 {
                let now = 350_000 + 6_000 * round;
                snow_click(game, &player, PILE, now);
                snow_click(game, &player, INVADER, now + 100);
                assert_eq!(u64::from(game.npc_quests.as_ref().unwrap().progress(id).unwrap().counts[0]), round + 1);
                game.tick(&player, now + 800).unwrap();
                game.tick(&player, now + 5_000).unwrap();
            }
        }
        12 => raid::ten_hits(game),
        _ => {
            let minigame_id = [351, crate::snowfight::GAME, 0, 0, 600, 0, 37, 0, 43, 0, 40][n - 1];
            for _ in 0..if n == 5 { 10 } else { 1 } {
                game.npc_quest_event(QuestEvent::FinishMinigame { minigame_id }, &mut out).unwrap();
            }
        }
    }
    game.npc_quest_event(QuestEvent::TalkToNpc { npc_id: TRINA }, &mut out).unwrap();
    assert_eq!(game.npc_quests.as_ref().unwrap().state().pending_turnin, Some(id));
    let present = 911_101 + n as i32;
    let before = count(game, present);
    let paid = reply(game, id, 14);
    assert!(paid.changed && count(game, present) == before + 1, "Day {n} present");
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(id).unwrap().status, QuestStatus::Completed);
    if n == 3 || n == 8 {
        for cookie in COOKIES {
            let expected = u32::from(n == 8 || cookie != 76_634);
            assert_eq!(count(game, cookie), expected, "Day {n} cookie {cookie}");
        }
        assert_eq!(count(game, 911_134), 0, "no inert box");
        if n == 3 {
            earn_penguin_cookie(game);
        }
    }
}

#[test]
fn all_twelve_earned_days_open_at_trina_once_even_after_trade_and_relog() {
    let mut game = load(DEC_13, None);
    assert!(!game.npc_quests.as_mut().unwrap().offer(QUESTS[1], TRINA).changed);
    earn(&mut game, 1);
    assert_eq!(count(&game, FIRST_BOW), 1, "first-day bow");
    reply(&mut game, QUESTS[0], 14);
    assert_eq!(count(&game, FIRST_BOW), 1, "49/14 replay");
    game.set_event_clock(Some(DEC_13 + 11 * DAY));
    game.tick_live_events(30_000, Some((0, &mut Outcome::default())));
    // The previously playable three and bought bows cannot replace the other days.
    for n in [7, 9, 11] {
        earn(&mut game, n);
    }
    assert_eq!(count(&game, FIRST_BOW + 6), 0, "no late free bow");
    let mut partial = game.clone();
    partial.inventory.grant(0, FIRST_BOW + 6, 1).unwrap();
    partial.set_event_clock(Some(OPEN));
    partial.open_big_present(TRINA, &mut Outcome::default());
    assert_eq!(count(&partial, BEAR), 0);
    for n in [2, 3, 4, 5, 6, 8, 10, 12] {
        earn(&mut game, n);
    }
    assert_eq!(count(&game, FIRST_BOW + 11), 1);
    assert_eq!(game.twelve_days.unwrap().earned, ALL);
    assert_eq!(count(&game, BEAR), 0, "not before opening day");
    let save: GameplayState = serde_json::from_slice(&serde_json::to_vec(&game.state()).unwrap()).unwrap();
    let cookie = 3_954_720;
    let journal = save.npc_quests.as_ref().unwrap();
    assert_eq!(journal.completions(cookie), 1);
    assert_eq!(journal.pending_turnin, None);
    assert_eq!(save.inventory.coins, game.inventory_state().coins);
    println!("saved quest {cookie} run 1: {} objectives, balance {}, snowballs",
        journal.quests[&cookie].counts.len(), save.inventory.coins);
    let mut early = load(OPEN - 1, Some(save.clone()));
    everett_quest(&mut early, 2_000);
    // The coal trade is continuously repeatable (repeat_hours 0, Fanbyte Snow Days), so
    // Everett offers it again at once; nothing is granted until the trade is completed.
    assert_eq!(early.npc_quests.as_ref().unwrap().state().pending_offer, Some(cookie));
    assert_eq!(early.inventory_state(), &save.inventory);
    let mut game = load(OPEN, Some(save));
    let coins = game.inventory_state().coins;
    earn_penguin_cookie(&mut game);
    let second: GameplayState = serde_json::from_slice(&serde_json::to_vec(&game.state()).unwrap()).unwrap();
    let journal = second.npc_quests.as_ref().unwrap();
    assert_eq!(journal.completions(cookie), 2);
    assert_eq!(journal.pending_turnin, None);
    assert_eq!(second.inventory.coins, coins + 5);
    println!("saved quest {cookie} run 2: {} objectives, balance {}, snowballs",
        journal.quests[&cookie].counts.len(), second.inventory.coins);
    let mut game = load(OPEN, Some(second));
    let mut owned = game.clone();
    owned.inventory.grant(0, BEAR, 1).unwrap();
    let sc = wallet(&owned).balance;
    visit(&mut owned);
    assert_eq!(count(&owned, BEAR), 1);
    assert_eq!(wallet(&owned).balance, sc);
    assert!(wallet(&owned).earned_rides.contains(&(BEAR as u32)));

    let mut full = game.clone();
    for tint in 1..=crate::inventory::BAG_STACKS as i32 {
        if full.inventory.state().bag_stacks() == crate::inventory::BAG_STACKS { break; }
        full.inventory.grant_with_tint(0, 76_624, 1, tint).unwrap();
    }
    let refused = visit(&mut full);
    assert!(refused.replies.iter().any(|p| String::from_utf8_lossy(p).contains("Make room")));
    assert_eq!(count(&full, BEAR), 0);
    assert!(!wallet(&full).earned_rides.contains(&(BEAR as u32)));
    full.inventory.consume_definition(76_624, 1).unwrap();
    visit(&mut full);
    assert_eq!(count(&full, BEAR), 1);

    let sc = wallet(&game).balance;
    assert!(visit(&mut game).changed);
    assert_eq!(count(&game, BEAR), 1);
    assert_eq!(wallet(&game).balance, sc, "no purchase or SC substitute");
    game.inventory.consume_definition(BEAR, 1).unwrap(); // no longer in this bag
    let mut again = load(OPEN, Some(game.state()));
    visit(&mut again);
    assert_eq!(count(&again, BEAR), 0, "durable proof, not just current ownership");
    assert!(wallet(&again).earned_rides.contains(&(BEAR as u32)));
}

#[test]
fn legacy_pending_present_survives_upgrade_but_only_settlement_earns_credit() {
    let mut game = load(OPEN, None);
    start(&mut game, 7);
    let id = QUESTS[6];
    let engine = game.npc_quests.as_mut().unwrap();
    // Day 7 requires the normal Frost Ridge race, not the SG Tour 400 challenge.
    engine.on_event(QuestEvent::FinishMinigame { minigame_id: 641 }).unwrap();
    assert_eq!(engine.progress(id).unwrap().counts, [0]);
    engine.on_event(QuestEvent::FinishMinigame { minigame_id: 37 }).unwrap();
    assert!(engine.begin_turnin(id, TRINA).changed);
    let mut legacy = game.state();
    legacy.twelve_days = None;
    let mut upgraded = load(OPEN, Some(legacy));
    assert_eq!(upgraded.npc_quests.as_ref().unwrap().state().pending_turnin, Some(id));
    assert_eq!(upgraded.twelve_days.unwrap().earned, 0);
    reply(&mut upgraded, id, 14);
    reply(&mut upgraded, id, 14);
    assert_eq!(upgraded.twelve_days.unwrap().earned, 1 << 6);
    assert_eq!(count(&upgraded, 911_108), 1);
}

#[test]
fn late_last_day_awards_only_after_turnin_and_a_new_run_cannot_mix_receipts() {
    let mut game = load(OPEN, None);
    for n in 1..12 {
        earn(&mut game, n);
    }
    assert_eq!(count(&game, BEAR), 0);
    let next = OPEN + 365 * DAY;
    let mut new_run = load(next, Some(game.state()));
    earn(&mut new_run, 12);
    assert_eq!(new_run.twelve_days.unwrap().earned, 1 << 11);
    assert_eq!(count(&new_run, BEAR), 0);
    assert!(new_run.npc_quests.as_mut().unwrap().offer(QUESTS[0], TRINA).changed);

    let id = QUESTS[11];
    start(&mut game, 12);
    raid::ten_hits(&mut game);
    let engine = game.npc_quests.as_mut().unwrap();
    assert!(engine.begin_turnin(id, TRINA).changed);
    assert_eq!(count(&game, BEAR), 0, "ready is not turned in");
    let mut blocked = game.clone();
    blocked.event_watch.seasons.as_mut().unwrap().set_hand_modes(BTreeMap::from([(EVENT.to_owned(), Mode::Off)]));
    reply(&mut blocked, id, 14);
    assert_eq!(count(&blocked, BEAR), 0, "a late reply cannot override a closure");
    assert_eq!(count(&blocked, 911_113), 0);
    reply(&mut game, id, 14);
    reply(&mut game, id, 14);
    assert_eq!(count(&game, BEAR), 1);
    assert_eq!(count(&game, 911_113), 1);
    assert_eq!(count(&game, FIRST_BOW + 11), 0, "late even for Day 12");
}

#[test]
fn manual_window_allows_catch_up_but_requires_one_of_the_six_actual_snowhill_wins() {
    let july = 1_784_116_800_000;
    let mut game = load(july, None);
    assert!(!game.npc_quests.as_mut().unwrap().offer(QUESTS[9], TRINA).changed);
    game.event_watch.seasons.as_mut().unwrap().set_hand_modes(BTreeMap::from([(EVENT.to_owned(), Mode::On)]));
    game.apply_events(july, Some(&mut Outcome::default()));
    start(&mut game, 10);
    let id = QUESTS[9];
    let engine = game.npc_quests.as_ref().unwrap();
    for fight in [14_013, 14_044, 14_045, 14_016, 14_027, 14_034] {
        let mut copy = engine.clone();
        for outside in [14_028, 13_015] {
            copy.on_event(QuestEvent::CompleteDungeon { encounter_id: outside }).unwrap();
        }
        assert_eq!(copy.progress(id).unwrap().counts, [0]);
        copy.on_event(QuestEvent::CompleteDungeon { encounter_id: fight }).unwrap();
        assert_eq!(copy.progress(id).unwrap().counts, [1], "fight {fight}");
    }
}
