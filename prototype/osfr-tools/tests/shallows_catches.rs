#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;

use npc_quest_chain::{CHARACTER, content_dir, seed_active_profile};
use osfr_tools::{
    gameplay::Gameplay,
    inventory::Inventory,
    profiles::load_curves,
    quest_engine::{CharacterEligibility, QuestDenial, QuestEngine, QuestEvent, QuestOutcome, QuestStatus},
    rewards::RewardState,
};

const CALLIE: u64 = 9_000_000_041;
const MELANIE: u64 = 9_500_000_792;
const FISH: u32 = 3_958_665;
const CLEAN: u32 = 3_954_466;
const FISHERMAN: i32 = 137;
const BAG: i32 = 68_105;
const CAN: i32 = 68_106;

// Exercise the quest boundary of a paid catch, without depending on the fishing roll.
fn catch(quests: &mut QuestEngine, inventory: &mut Inventory, item_id: i32) -> QuestOutcome {
    inventory.grant(0, item_id, 1).unwrap();
    quests.on_event(QuestEvent::CollectItem { item_id, quantity: 1 }).unwrap()
}

fn assert_no_claim(quests: &mut QuestEngine, id: u32, before: &RewardState) {
    let (reply, after) = quests.finish_turnin(id, before).unwrap();
    assert_eq!(reply.denial, Some(QuestDenial::NoPendingTurnin));
    assert_eq!(after.inventory.state(), before.inventory.state());
    assert_eq!(after.profiles, before.profiles);
    assert_eq!(after.applied_grant_keys, before.applied_grant_keys);
}

#[test]
fn interleaved_shallows_catches_survive_login_and_pay_once_after_each_report() {
    let content = content_dir();
    let release = content.with_file_name("release");
    let curves = load_curves(&release).unwrap();
    let mut save = Gameplay::load(&release, None).unwrap().state();
    seed_active_profile(&mut save, FISHERMAN, &[]);
    save.profiles.as_mut().unwrap().experience.insert(FISHERMAN, curves[&FISHERMAN].xp_for(14));
    let mut inventory = Inventory::load(&release, Some(save.inventory)).unwrap();
    // Already owned before accepting: an extra-large Flutterfish and a full quota of bags.
    inventory.grant_bundle(0, &[(68_044, 1), (BAG, 3)]).unwrap();
    let load = |state| {
        let eligibility = CharacterEligibility {
            player_level: 14,
            job_levels: [("fisherman".into(), 14)].into(),
            member: true,
            member_quest_limit: 10,
            ..Default::default()
        };
        QuestEngine::from_split_content(&content, CHARACTER, eligibility, state).unwrap()
    };
    let mut quests = load(None);
    for (id, npc) in [(FISH, CALLIE), (CLEAN, MELANIE)] {
        assert!(quests.offer(id, npc).changed);
        assert!(quests.accept(id).changed);
    }

    // Same five species, each one size below the requested grade in fishing_spots.json.
    for wrong_size in [68_043, 68_063, 68_054, 68_067, 68_048] {
        assert!(!catch(&mut quests, &mut inventory, wrong_size).changed);
    }
    for item in [CAN, 68_049, 68_068, CAN, 68_055] {
        let progress = catch(&mut quests, &mut inventory, item);
        assert!(progress.changed, "catch {item} should count immediately");
        assert!(!progress.activated_step(), "the report must wait");
    }
    assert!(!catch(&mut quests, &mut inventory, 68_049).changed);
    assert_eq!(quests.progress(FISH).unwrap().counts, [0, 0, 1, 1, 1, 0]);
    assert_eq!(quests.progress(CLEAN).unwrap().counts, [0, 2, 0]);

    // The login bind reconciles possession-based hand-ins. It must not turn old stock
    // into fresh catches or lose progress on a later objective in either group.
    save.inventory = inventory.state().clone();
    save.npc_quests = Some(quests.state().clone());
    let bytes = serde_json::to_vec(&save).unwrap();
    let mut game = Gameplay::load(&release, Some(serde_json::from_slice(&bytes).unwrap())).unwrap();
    game.bind_npc_quest_catalogue(&content, CHARACTER).unwrap();
    let restored = game.state();
    let mut quests = load(restored.npc_quests);
    assert_eq!(quests.progress(FISH).unwrap().counts, [0, 0, 1, 1, 1, 0]);
    assert_eq!(quests.progress(CLEAN).unwrap().counts, [0, 2, 0]);
    let capacity = restored.inventory.bag_capacity();
    let mut rewards = RewardState::new(
        Inventory::load(&release, Some(restored.inventory)).unwrap(),
        restored.profiles.unwrap(),
        capacity,
    ).with_curves(curves.into());
    for item in [BAG, 68_064, CAN, BAG] {
        assert!(catch(&mut quests, &mut rewards.inventory, item).changed);
    }
    assert_eq!(quests.progress(FISH).unwrap().counts, [0, 1, 1, 1, 1, 0]);
    assert_eq!(quests.progress(CLEAN).unwrap().counts, [2, 3, 0]);
    for (id, npc_id) in [(FISH, CALLIE), (CLEAN, MELANIE)] {
        assert!(!quests.on_event(QuestEvent::TalkToNpc { npc_id }).unwrap().changed);
        assert_no_claim(&mut quests, id, &rewards);
    }

    for (id, npc_id, last, coins, xp) in [(CLEAN, MELANIE, BAG, 12, 30), (FISH, CALLIE, 68_044, 40, 50)] {
        assert!(catch(&mut quests, &mut rewards.inventory, last).activated_step());
        assert_no_claim(&mut quests, id, &rewards);
        assert!(quests.on_event(QuestEvent::TalkToNpc { npc_id }).unwrap().changed);
        assert_eq!(quests.state().pending_turnin, Some(id));
        let (reply, paid) = quests.finish_turnin(id, &rewards).unwrap();
        assert!(reply.changed);
        assert_eq!(quests.progress(id).unwrap().status, QuestStatus::Completed);
        assert_eq!(paid.inventory.state().coins, rewards.inventory.state().coins + coins);
        assert_eq!(paid.profiles.experience[&FISHERMAN], rewards.profiles.experience[&FISHERMAN] + xp);
        assert_no_claim(&mut quests, id, &paid);
        rewards = paid;
    }
}
