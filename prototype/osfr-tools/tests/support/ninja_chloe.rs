#[path = "npc_quest_chain.rs"]
pub(super) mod npc_quest_chain;

use super::{CHLOE, active_stealth, completed_chapter, content_root};
use npc_quest_chain::{CHARACTER, reference_with_reward_items};
use osfr_tools::{
    encounter::{KillFact, Rank},
    inventory::Inventory,
    profiles::ProfileState,
    quest_engine::{CharacterEligibility, QuestEngine, QuestEvent, QuestProgress, QuestState, QuestStatus},
    rewards::RewardState,
};

const STRIKE: u32 = 3_110_005;
const BAGS: u32 = 3_110_006;
const FIVE: u32 = 3_110_007;
const POLLEN: u32 = 3_110_009;
const REE: u64 = 9_000_000_180;

fn after_stealth() -> QuestState {
    completed_chapter(CHARACTER, true, Some(QuestProgress {
        status: QuestStatus::Completed,
        counts: vec![1; 5],
    }))
}

fn load(save: QuestState) -> QuestEngine {
    let eligibility = CharacterEligibility {
        player_level: 5,
        job_levels: [("ninja".into(), 5)].into(),
        nonmember_quest_limit: 30,
        ..Default::default()
    };
    QuestEngine::from_split_content(&content_root(), CHARACTER, eligibility, Some(save)).unwrap()
}

fn accept(q: &mut QuestEngine, id: u32) {
    assert!(q.offer(id, CHLOE).changed, "offer {id}");
    assert!(q.accept(id).changed, "accept {id}");
}

fn kill(fight: u32, kind: u32, job: u32) -> QuestEvent {
    QuestEvent::Kill {
        fact: KillFact {
            kind,
            guid: 1,
            rank: Rank::Normal,
            tags: vec![],
            zone: 0,
            area: None,
            fight: Some(fight),
            solo: true,
            job,
            ability: None,
            item: None,
        },
    }
}

fn talk(npc_id: u64) -> QuestEvent {
    QuestEvent::TalkToNpc { npc_id }
}

fn rewards() -> RewardState {
    let profiles = ProfileState {
        version: 1,
        active: 2,
        unlocked: [2].into(),
        experience: Default::default(),
    };
    RewardState::new(Inventory::load(reference_with_reward_items(), None).unwrap(), profiles, 1000)
}

fn hand_in(q: &mut QuestEngine, id: u32, bag: &RewardState) -> RewardState {
    assert_eq!(q.state().pending_turnin, None);
    assert!(q.on_event(talk(CHLOE)).unwrap().changed);
    assert_eq!(q.state().pending_turnin, Some(id));
    let (out, paid) = q.finish_turnin(id, bag).unwrap();
    assert!(out.changed, "hand-in {id}: {:?}", out.denial);
    assert!(!q.finish_turnin(id, &paid).unwrap().0.changed);
    paid
}

#[test]
fn stealth_saves_keep_learned_lessons_and_paid_or_pending_reports() {
    use super::{STEALTH_REFERRAL, TY};
    for (old, expected) in [
        ([1, 0, 0, 0], [0, 0, 1, 0, 0]),
        ([1, 1, 1, 0], [1, 0, 1, 0, 0]),
    ] {
        let q = load(completed_chapter(CHARACTER, true, Some(active_stealth(old.to_vec()))));
        assert_eq!(q.progress(STEALTH_REFERRAL).unwrap().counts, expected);
        assert!(!q.can_offer(STRIKE, CHLOE));
    }
    let mut unpaid = completed_chapter(CHARACTER, true, Some(active_stealth(vec![1; 4])));
    unpaid.pending_turnin = Some(STEALTH_REFERRAL);
    unpaid.pending_turnin_actor = Some(TY);
    let q = load(unpaid);
    assert_eq!(q.pending_turnin_actor(), Some(CHLOE));
    assert_eq!(q.progress(STEALTH_REFERRAL).unwrap().counts, [1; 5]);
    let mut paid = after_stealth();
    paid.quests.get_mut(&STEALTH_REFERRAL).unwrap().counts = vec![1; 4];
    let q = load(paid);
    assert!(q.can_offer(STRIKE, CHLOE));
    assert_eq!(q.pending_turnin_actor(), None);
}

#[test]
fn strike_needs_chloes_hand_in_and_three_distinct_cray_quotas_before_the_boss() {
    let partial = completed_chapter(CHARACTER, true, Some(active_stealth(vec![1, 1, 1, 0])));
    assert!(!load(partial).can_offer(STRIKE, CHLOE));
    let mut q = load(after_stealth());
    assert!(!q.can_offer(BAGS, CHLOE));
    assert!(!q.can_offer(FIVE, CHLOE));
    accept(&mut q, STRIKE);
    for event in [
        kill(14007, 1400706, 43), kill(13003, 1400706, 2),
        kill(14007, 1400705, 2), kill(14007, 950016, 2),
        QuestEvent::CompleteDungeon { encounter_id: 14007 },
    ] {
        assert!(!q.on_event(event).unwrap().changed);
    }
    for (kind, count) in [(930075, 7), (930078, 1), (1400706, 4)] {
        for _ in 0..count {
            assert!(q.on_event(kill(14007, kind, 2)).unwrap().changed);
        }
    }
    assert_eq!(q.progress(STRIKE).unwrap().counts, [4, 7, 1, 0]);
    assert!(!q.on_event(talk(CHLOE)).unwrap().changed);
    let mut q = load(q.state().clone());
    assert!(q.on_event(kill(14007, 1400706, 2)).unwrap().activated_step());
    assert!(!q.can_offer(BAGS, CHLOE));
    let paid = hand_in(&mut q, STRIKE, &rewards());
    assert_eq!(paid.profiles.experience[&2], 125);
    assert!(q.can_offer(BAGS, CHLOE));
}

#[test]
fn the_right_challenge_then_ree_then_ninja_rank_unlock_pollen_without_a_contract() {
    let mut save = after_stealth();
    save.quests.insert(STRIKE, QuestProgress {
        status: QuestStatus::Completed,
        counts: vec![5, 7, 1, 1],
    });
    let mut q = load(save);
    let win = |minigame_id| QuestEvent::FinishMinigame { minigame_id };
    assert!(!q.on_event(win(234)).unwrap().changed);
    accept(&mut q, BAGS);
    assert!(!q.on_event(win(235)).unwrap().changed);
    assert!(!q.on_event(talk(CHLOE)).unwrap().changed);
    assert!(q.on_event(win(234)).unwrap().changed);
    assert_eq!(q.progress(BAGS).unwrap().counts, [1, 0]);
    assert!(!q.can_offer(FIVE, CHLOE));
    let bag = hand_in(&mut q, BAGS, &rewards());
    assert_eq!(bag.profiles.experience[&2], 125);
    accept(&mut q, FIVE);
    let rank = |profile_id, level| QuestEvent::JobLevel { profile_id, level };
    assert!(!q.on_event(rank(2, 5)).unwrap().changed);
    assert!(q.on_event(talk(REE)).unwrap().changed);
    assert!(!q.on_event(rank(43, 5)).unwrap().changed);
    assert!(!q.on_event(rank(2, 4)).unwrap().changed);
    assert!(!q.on_event(talk(CHLOE)).unwrap().changed);
    assert!(q.on_event(rank(2, 5)).unwrap().changed);
    assert!(!q.can_offer(POLLEN, CHLOE));
    let paid = hand_in(&mut q, FIVE, &bag);
    assert_eq!(paid.inventory.state().coins, bag.inventory.state().coins + 5);
    assert!(q.can_offer(POLLEN, CHLOE));
}

#[test]
fn pollen_counts_only_ninja_hive_bixies_and_pays_the_filmed_88_stars_once() {
    let mut save = after_stealth();
    for id in [BAGS, FIVE] {
        save.quests.insert(id, QuestProgress { status: QuestStatus::Completed, counts: vec![1, 1] });
    }
    let mut q = load(save);
    accept(&mut q, POLLEN);
    for event in [
        kill(12370, 930053, 43), kill(14007, 930053, 2),
        kill(12370, 1300353, 2), kill(12370, 1300351, 2), kill(12370, 1300350, 2),
        QuestEvent::CompleteDungeon { encounter_id: 12370 },
    ] {
        assert!(!q.on_event(event).unwrap().changed);
    }
    for kind in [930053, 930052, 1300352, 1300354].into_iter().cycle().take(14) {
        assert!(q.on_event(kill(12370, kind, 2)).unwrap().changed);
    }
    let mut q = load(q.state().clone());
    assert_eq!(q.progress(POLLEN).unwrap().counts, [14, 0]);
    assert!(!q.on_event(talk(CHLOE)).unwrap().changed);
    assert!(q.on_event(kill(12370, 1300319, 2)).unwrap().activated_step());
    let paid = hand_in(&mut q, POLLEN, &rewards());
    assert_eq!(paid.profiles.experience[&2], 88);
    assert!(!q.can_offer(POLLEN, CHLOE));
}

#[test]
fn tys_old_level_ten_turnin_survives_but_an_unfinished_referral_still_needs_ree() {
    let gate = 3_110_013;
    for (status, pending, expected) in [
        (QuestStatus::Active, false, [0, 0]),
        (QuestStatus::Active, true, [1, 1]),
        (QuestStatus::Completed, false, [1, 1]),
    ] {
        let mut save = after_stealth();
        save.quests.insert(gate, QuestProgress { status: status.clone(), counts: vec![1] });
        save.pending_turnin = pending.then_some(gate);
        save.pending_turnin_actor = pending.then_some(9_000_000_223);
        let q = load(save);
        assert_eq!(q.progress(gate).unwrap().counts, expected);
        assert_eq!(q.progress(gate).unwrap().status, status);
        assert_eq!(q.state().pending_turnin, pending.then_some(gate));
    }
}

#[test]
fn the_old_hills_poi_is_not_a_kill_or_medicine_but_paid_handins_stay_paid() {
    let quest = 3_110_023;
    for (status, pending, expected) in [
        (QuestStatus::Active, false, [0, 0, 0]),
        (QuestStatus::Active, true, [1, 1, 1]),
        (QuestStatus::Completed, false, [1, 1, 1]),
    ] {
        let mut save = after_stealth();
        save.quests.insert(quest, QuestProgress { status: status.clone(), counts: vec![1] });
        save.pending_turnin = pending.then_some(quest);
        save.pending_turnin_actor = pending.then_some(9_000_000_151);
        let q = load(save);
        assert_eq!(q.progress(quest).unwrap().counts, expected);
        assert_eq!(q.progress(quest).unwrap().status, status);
        assert_eq!(q.state().pending_turnin, pending.then_some(quest));
    }
}

#[test]
fn old_rank_only_saves_keep_earned_turnins_but_cannot_skip_the_bags() {
    for (status, rank, pending, expected) in [
        (QuestStatus::Active, 0, false, [0, 0]),
        (QuestStatus::Active, 1, false, [0, 0]),
        (QuestStatus::Active, 1, true, [1, 1]),
        (QuestStatus::Completed, 1, false, [1, 1]),
    ] {
        let mut save = after_stealth();
        save.quests.insert(FIVE, QuestProgress { status: status.clone(), counts: vec![rank] });
        save.pending_turnin = pending.then_some(FIVE);
        save.pending_turnin_actor = pending.then_some(CHLOE);
        let mut q = load(save);
        assert_eq!(q.progress(FIVE).unwrap().counts, expected);
        assert_eq!(q.progress(FIVE).unwrap().status, status);
        assert_eq!(q.state().pending_turnin, pending.then_some(FIVE));
        assert!(!q.can_offer(POLLEN, CHLOE));
        if pending {
            let bag = rewards();
            let (out, paid) = q.finish_turnin(FIVE, &bag).unwrap();
            assert!(out.changed);
            assert_eq!(paid.inventory.state().coins, bag.inventory.state().coins + 5);
            assert!(!q.finish_turnin(FIVE, &paid).unwrap().0.changed);
            assert!(!q.can_offer(POLLEN, CHLOE));
        }
    }
}
