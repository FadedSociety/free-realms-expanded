use super::*;
use crate::encounter::{KillFact, Rank};
use crate::game_rules::MembershipState;
use crate::quest_engine::{QuestProgress, QuestRepeat};

const CANDI: u64 = 9_500_000_733;
const RING: u32 = 3_958_673;
const SNOWMEN: u32 = 3_958_674;
const GIFT: u32 = 3_958_675;
const DAILY: u32 = 3_958_676;
const PRESENT: u64 = 0x4e4f_4403_0000_0000 | 100882;

fn enter(saved: GameplayState, gender: i32, member: bool) -> Gameplay {
    let mut game = load(DEC_13, Some(saved));
    game.gender = gender;
    let mut rules = game.game_rules.clone();
    rules.membership = MembershipState::new(member, None);
    game.set_game_rules(rules);
    game.open_quests_directly();
    game
}

fn after_disguise() -> GameplayState {
    let mut state = load(DEC_13, None).state();
    let journal = state.npc_quests.as_mut().unwrap();
    for id in [3951040, 3951995, 3956060, 3956123, 3956055, 3956145] {
        journal.quests.insert(id, QuestProgress { status: QuestStatus::Completed, counts: vec![] });
    }
    journal.repeats.insert(3951040, QuestRepeat { last: DEC_13 / 1000, times: 1 });
    state
}


fn accept(game: &mut Gameplay, id: u32, offered: &Outcome) {
    assert!(offered.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0])), "no offer {id}");
    assert_eq!(game.npc_quests.as_ref().unwrap().state().pending_offer, Some(id));
    reply(game, id, 2);
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(id).unwrap().status, QuestStatus::Active);
}

fn turn_in(game: &mut Gameplay, id: u32, now: u64) -> Outcome {
    let end = talk_to(game, CANDI, now);
    assert!(end.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0])), "end screen {id}");
    assert_eq!(game.npc_quests.as_ref().unwrap().state().pending_turnin, Some(id));
    let result = reply(game, id, 14);
    assert!(game.npc_quests.as_ref().unwrap().state().is_done(id));
    result
}

fn progress(game: &Gameplay, id: u32) -> u32 {
    game.npc_quests.as_ref().unwrap().progress(id).unwrap().counts[0]
}

// The menu battle test drives the actual 14028 selector, fight, kills and exit.
// Split the same objective across visits here and include unrelated kills in one cast.
fn supplies(game: &mut Gameplay, fight: u32, count: u64) {
    for fact in (0..=count).map(|index| KillFact {
        kind: if index == 0 { 1402801 } else { 1402803 },
        guid: 500 + index,
        rank: if index == 0 { Rank::Normal } else { Rank::Object },
        tags: Vec::new(), zone: 1240, area: None, fight: Some(fight), solo: true,
        job: 43, ability: None, item: None,
    }) {
        game.npc_quest_event(QuestEvent::Kill { fact }, &mut Outcome::default()).unwrap();
    }
}

#[test]
fn candi_member_gate_partial_battle_and_expiry() {
    let save = after_disguise();
    let mut free = enter(save.clone(), 2, false);
    talk_to(&mut free, CANDI, 2_000);
    assert_ne!(free.npc_quests.as_ref().unwrap().state().pending_offer, Some(RING));
    reply(&mut free, RING, 2);
    assert!(free.npc_quests.as_ref().unwrap().progress(RING).is_none());
    let mut game = enter(save, 2, true);
    let offer = talk_to(&mut game, CANDI, 2_000);
    accept(&mut game, RING, &offer);
    supplies(&mut game, 14013, 18);
    assert_eq!(progress(&game, RING), 0);
    supplies(&mut game, 14028, 9);
    assert_eq!(progress(&game, RING), 9);
    let mut again = enter(game.state(), 2, true);
    assert_eq!(progress(&again, RING), 9);
    supplies(&mut again, 14028, 12);
    assert_eq!(progress(&again, RING), 18);
    let offer = turn_in(&mut again, RING, 10_000);
    assert_eq!((count(&again, 76602), count(&again, 76587)), (1, 0));
    accept(&mut again, SNOWMEN, &offer);
    again.set_event_clock(Some(DEC_13 + 90 * DAY));
    again.tick_live_events(15_000, Some((0, &mut Outcome::default())));
    let journal = again.npc_quests.as_ref().unwrap();
    assert!(journal.state().is_done(RING));
    assert!(!journal.progress(SNOWMEN).is_some_and(|p| p.status == QuestStatus::Active));
    assert!(!journal.can_offer(SNOWMEN, CANDI));
}

#[test]
fn candi_full_bag_defers_the_trophy_to_one_real_claim() {
    let mut saved = after_disguise();
    for id in [RING, SNOWMEN, GIFT] {
        saved.npc_quests.as_mut().unwrap().quests.insert(id, QuestProgress {
            status: QuestStatus::Completed, counts: vec![],
        });
    }
    let mut game = enter(saved, 2, true);
    for tint in 1..=crate::inventory::BAG_STACKS as i32 {
        if game.inventory.state().bag_stacks() == crate::inventory::BAG_STACKS { break; }
        game.inventory.grant_with_tint(0, 76_624, 1, tint).unwrap();
    }
    game.sync_achievement_at_login(&mut Outcome::default()).unwrap();
    assert_eq!(count(&game, 911083), 0);
    let claim = game.achievement_bindings.claim_bindings().iter()
        .find(|row| row.achievement_key == "wiki:achievement:309:o-gifting-tree").unwrap().claim_id;
    let mut again = enter(game.state(), 2, true);
    again.inventory.consume_definition(76_624, 1).unwrap();
    let player = at_tree(&again);
    for tracker in [12, 13] {
        let request = crate::progression_extras::claim_request(tracker, &[claim]).unwrap();
        again.handle_in_world(&request, &player, 10_000).unwrap();
        assert_eq!(count(&again, 911083), 1);
    }
}
#[test]
fn candi_ordinary_knockouts_then_named_present_trophy_and_daily_reset() {
    let mut game = enter(after_disguise(), 1, true);
    let offer = talk_to(&mut game, CANDI, 2_000);
    accept(&mut game, RING, &offer);
    supplies(&mut game, 14028, 18);
    let offer = turn_in(&mut game, RING, 9_000);
    assert_eq!((count(&game, 76587), count(&game, 76602)), (1, 0));
    accept(&mut game, SNOWMEN, &offer);
    let player = at_tree(&game);
    game.update_npc_visibility(&player).unwrap();
    game.inventory.grant(0, 70454, 50).unwrap();
    snow_click(&mut game, &player, INVADER, 10_000);
    assert_eq!(progress(&game, SNOWMEN), 0, "coal is not a knockout");
    for round in 0..100 {
        let now = 11_000 + u64::from(round) * 6_000;
        if round == 47 {
            let save = serde_json::from_slice(&serde_json::to_vec(&game.state()).unwrap()).unwrap();
            game = enter(save, 1, true);
            game.update_npc_visibility(&player).unwrap();
            snow_click(&mut game, &player, INVADER, now - 1);
            assert_eq!(progress(&game, SNOWMEN), round, "progress, not ammunition, persists");
        }
        snow_click(&mut game, &player, PILE, now);
        snow_click(&mut game, &player, INVADER, now + 100);
        snow_click(&mut game, &player, INVADER, now + 101);
        game.tick(&player, now + 800).unwrap();
        snow_click(&mut game, &player, INVADER, now + 900);
        assert_eq!(progress(&game, SNOWMEN), round + 1);
        game.tick(&player, now + 5_000).unwrap();
    }
    let offer = turn_in(&mut game, SNOWMEN, 620_000);
    assert_eq!((count(&game, 76588), count(&game, 76603)), (1, 0));
    accept(&mut game, GIFT, &offer);
    let at = CharacterState { position: [239.9, 25.88, 401.8], ..player };
    game.update_npc_visibility(&at).unwrap();
    assert_eq!(game.npc_table().unwrap().actor_name_at(PRESENT).unwrap().0, 420675);
    snow_click(&mut game, &at, PRESENT, 621_000);
    assert_eq!(progress(&game, GIFT), 1);
    let offer = turn_in(&mut game, GIFT, 622_000);
    assert!(game.progression_extras.achievement_state_ref().completed.contains("wiki:achievement:309:o-gifting-tree"));
    reply(&mut game, GIFT, 14);
    assert_eq!((count(&game, 76633), count(&game, 76539), count(&game, 911083)), (0, 1, 1));
    let claim = game.achievement_bindings.claim_bindings().iter()
        .find(|row| row.achievement_key == "wiki:achievement:309:o-gifting-tree").unwrap().claim_id;
    assert!(game.progression_extras.state().claimed_ids.contains(&claim));
    let mut returned = enter(game.state(), 1, true);
    let replay = crate::progression_extras::claim_request(317, &[claim]).unwrap();
    returned.handle_in_world(&replay, &player, 623_000).unwrap();
    assert_eq!(count(&returned, 911083), 1, "no second trophy item from the claim window");
    accept(&mut game, DAILY, &offer);
    supplies(&mut game, 14028, 18);
    let prizes = |game: &Gameplay| [76620,76621,76622,76624,76625,76626,76627,76536,76537,76538]
        .iter().map(|&id| count(game, id)).sum::<u32>();
    let before = prizes(&game);
    turn_in(&mut game, DAILY, 623_000);
    assert_eq!((prizes(&game), count(&game, 1912)), (before + 1, 0));
    game.set_event_clock(Some(DEC_13 + DAY - 1));
    assert!(!game.npc_quests.as_ref().unwrap().can_offer(DAILY, CANDI));
    game.set_event_clock(Some(DEC_13 + DAY));
    assert!(game.npc_quests.as_ref().unwrap().can_offer(DAILY, CANDI));
    assert!(!game.npc_quests.as_ref().unwrap().can_offer(GIFT, CANDI));
}
