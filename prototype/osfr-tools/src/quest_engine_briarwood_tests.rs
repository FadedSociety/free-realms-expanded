use super::*;
use crate::{inventory::Inventory, profiles::ProfileState, rewards::RewardState};

const LANDON: u64 = 9_500_000_037;
const FIRST: u32 = 3_960_101;
const LAST: u32 = 3_960_110;

fn book(save: Option<QuestState>) -> QuestEngine {
    let eligibility = CharacterEligibility {
        player_level: 20,
        member: true,
        member_quest_limit: 20,
        nonmember_quest_limit: 10,
        ..Default::default()
    };
    QuestEngine::from_split_content(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content"),
        17,
        eligibility,
        save,
    ).unwrap()
}

fn action(action: FarmAction, item_id: i32, quantity: u32) -> QuestEvent {
    QuestEvent::FarmAction { action, item_id, quantity, briarwood: true }
}

#[test]
fn briarwood_games_do_not_accept_item_or_batch_credit() {
    for kind in [FarmAction::Douse, FarmAction::Simone, FarmAction::Barrel, FarmAction::Cure] {
        assert!(validate_event(&action(kind, 38_715, 1)).is_err());
        for invalid in [0, 2, 8] {
            assert!(validate_event(&action(kind, 0, invalid)).is_err());
        }
    }
}

#[test]
fn briarwood_quest_chain_survives_the_landon_trip_and_pays_once() {
    use FarmAction::*;
    let mut engine = book(None);
    let mut rewards = RewardState::new(
        Inventory::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release"), None).unwrap(),
        ProfileState {
            version: 1,
            active: 1,
            unlocked: BTreeSet::from([1]),
            experience: BTreeMap::new(),
        },
        crate::inventory::MAX_ITEMS,
    ).with_gender(2);
    let talk = |npc_id| QuestEvent::TalkToNpc { npc_id };
    let herb = |node: &str| QuestEvent::CollectNode { node_type: node.to_owned() };
    assert!(!engine.can_offer(FIRST, 9_500_000_206), "not Nettleseed Reginald");
    for id in FIRST..=LAST {
        let giver = if matches!(id, 3_960_106 | 3_960_109) { LANDON } else { FARM_REGINALD };
        let target = if matches!(id, 3_960_105 | 3_960_108) { LANDON } else { FARM_REGINALD };
        assert_eq!(engine.turnin_npc_id(id), Some(target));
        if matches!(id, 3_960_102 | LAST) {
            let rank = if id == LAST { 19 } else { 15 };
            engine.set_farm_rank(20);
            engine.set_briar_rank(rank - 1);
            assert!(!engine.can_offer(id, giver), "Wilds and job rank must not unlock {id}");
            engine.set_farm_rank(1);
            engine.set_briar_rank(rank);
            let mut free = engine.eligibility().clone();
            free.member = false;
            engine.set_eligibility(free.clone());
            assert!(!engine.can_offer(id, giver));
            free.member = true;
            engine.set_eligibility(free);
        }
        if id == LAST {
            engine.set_farm_gender(1);
            assert!(engine.run_reward(&engine.definitions[&id]).items.is_empty());
        }
        engine.set_farm_gender(2);
        assert_eq!(engine.offer(id, giver).denial, None, "offer {id}");
        assert_eq!(engine.accept(id).denial, None);
        match id {
            FIRST | 3_960_102 | LAST => {
                let (kind, ids, quantity) = match id {
                    FIRST => (Sample, [38_747, 38_736, 38_734], 3),
                    LAST => (Harvest, [38_730, 14_261, 38_732], 1),
                    _ => (Harvest, [38_728, 38_717, 38_715], 1),
                };
                for item in ids {
                    assert!(engine.on_event(action(kind, item, quantity)).unwrap().changed);
                }
            }
            3_960_103 | 3_960_107 => {
                let hits = if id == 3_960_103 { 3 } else { 8 };
                for _ in 0..hits {
                    assert!(!engine.on_event(talk(target)).unwrap().changed);
                    assert!(engine.on_event(action(Douse, 0, 1)).unwrap().changed);
                }
            }
            3_960_104 => {
                assert!(!engine.on_event(action(Market, 0, 1)).unwrap().changed);
                engine.on_event(action(Simone, 0, 1)).unwrap();
            }
            3_960_105 | 3_960_106 => assert!(!engine.on_event(talk(giver)).unwrap().changed),
            3_960_108 => {
                let nodes = ["quest-blossom-q3960108", "quest-bogwart-q3960108", "quest-strangleroot-q3960108"];
                assert!(!engine.on_event(herb(nodes[0])).unwrap().changed);
                let start = engine.on_event(talk(LANDON)).unwrap();
                assert_eq!(engine.step_dialogue_for(&start, None), Some(435_834));
                for node in nodes {
                    assert!(engine.wants_node(node));
                    assert!(engine.on_event(herb(node)).unwrap().changed);
                }
                engine = book(Some(engine.state().clone()));
                for node in nodes {
                    assert!(!engine.on_event(talk(LANDON)).unwrap().changed);
                    for _ in 0..2 {
                        assert!(engine.on_event(herb(node)).unwrap().changed);
                    }
                    assert!(!engine.wants_node(node));
                }
            }
            3_960_109 => {
                assert!(!engine.on_event(action(Barrel, 0, 1)).unwrap().changed);
                let report = engine.on_event(talk(FARM_REGINALD)).unwrap();
                assert_eq!(engine.step_dialogue_for(&report, None), Some(435_897));
                assert!(!engine.on_event(action(Cure, 0, 1)).unwrap().changed);
                for step in [Barrel, Cure] {
                    let wilds = QuestEvent::FarmAction {
                        action: step, item_id: 0, quantity: 1, briarwood: false,
                    };
                    assert!(!engine.on_event(wilds).unwrap().changed);
                    assert!(!engine.on_event(talk(target)).unwrap().changed);
                    assert!(engine.on_event(action(step, 0, 1)).unwrap().changed);
                }
            }
            _ => unreachable!(),
        }
        assert_eq!(engine.state().pending_turnin, None);
        let report = engine.on_event(talk(target)).unwrap();
        assert_eq!(engine.step_dialogue_for(&report, None), engine.end_text_string_id(id));
        assert_eq!(engine.state().pending_turnin, Some(id));
        let (paid, after) = engine.finish_turnin(id, &rewards).unwrap();
        assert_eq!(paid.denial, None, "hand-in {id}");
        assert_eq!(after.profiles.experience[&1], (id - FIRST + 1) * 20);
        assert!(!engine.can_offer(id, giver));
        rewards = after;
    }
    let tint = engine.run_reward(&engine.definitions[&LAST]).items[0].definition_id;
    assert!((79_424..=79_426).contains(&tint));
    let (retry, unchanged) = engine.finish_turnin(LAST, &rewards).unwrap();
    assert_eq!(retry.denial, Some(QuestDenial::NoPendingTurnin));
    assert_eq!(unchanged.profiles.experience[&1], 200);
    assert_eq!(unchanged.inventory.state().items.iter().filter(|i| i.definition_id == tint).count(), 1);
}
