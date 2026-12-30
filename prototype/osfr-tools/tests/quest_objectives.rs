use osfr_tools::quest_engine::{
    CharacterEligibility, ObjectiveKind, OutboundMessage, QuestDefinition, QuestEngine, QuestEvent,
    QuestMessage, QuestObjective, QuestRequirements,
};
use osfr_tools::rewards::{RewardDisplay, RewardGrant};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

fn engine(kind: ObjectiveKind, required: u32) -> QuestEngine {
    let definitions = (1..=3)
        .map(|id| QuestDefinition {
            id,
            title: "Synthetic objective (R)".into(),
            description: String::new(),
            giver_npc_id: 1,
            turnin_npc_id: 1,
            prerequisite_quest_ids: vec![],
            requirements: QuestRequirements::default(),
            ordered: true,
            objectives: vec![QuestObjective {
                id: 1,
                required,
                description: "Synthetic (R)".into(),
                kind: kind.clone(),
            }],
            reward: RewardGrant {
                coins: 0,
                items: vec![],
                job_xp: BTreeMap::new(),
                sc: 0,
                display: RewardDisplay {
                    source_guid: 1,
                    player_guid: 1,
                    reward_kind: 0,
                    icon_id: 0,
                    name_id: 0,
                    rows: vec![],
                },
            },
        })
        .collect();
    let mut engine = QuestEngine::new(
        1,
        definitions,
        CharacterEligibility {
            member: true,
            member_quest_limit: 10,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert!(engine.offer(1, 1).changed);
    assert!(engine.accept(1).changed);
    assert!(engine.offer(2, 1).changed); // Offered, never active.
    engine
}

fn advances(kind: ObjectiveKind, wrong: QuestEvent, right: QuestEvent) {
    let mut engine = engine(kind, 2);
    assert!(!engine.on_event(wrong).unwrap().changed);
    assert!(engine.on_event(right.clone()).unwrap().changed);
    assert_eq!(engine.progress(1).unwrap().counts, [1]);
    let done = engine.on_event(right.clone()).unwrap();
    assert!(done.outbound.iter().any(|m| matches!(
        m,
        OutboundMessage::Quest(QuestMessage::ObjectiveComplete { quest_id: 1, .. })
    )));
    assert_eq!(engine.progress(1).unwrap().counts, [2]);
    assert!(!engine.on_event(right).unwrap().changed);
    assert_eq!(engine.progress(2).unwrap().counts, [0]);
    assert!(engine.progress(3).is_none());
}

#[test]
fn collect() {
    advances(
        ObjectiveKind::CollectItem { item_id: 8 },
        QuestEvent::CollectItem {
            item_id: 9,
            quantity: 1,
        },
        QuestEvent::CollectItem {
            item_id: 8,
            quantity: 1,
        },
    );
}
#[test]
fn equip() {
    advances(
        ObjectiveKind::EquipItem { definition_id: 8 },
        QuestEvent::EquipItem { definition_id: 9 },
        QuestEvent::EquipItem { definition_id: 8 },
    );
}
#[test]
fn gather() {
    advances(
        ObjectiveKind::GatherResource { resource_id: 8 },
        QuestEvent::GatherResource {
            resource_id: 9,
            quantity: 1,
            game_id: None,
        },
        QuestEvent::GatherResource {
            resource_id: 8,
            quantity: 1,
            game_id: None,
        },
    );
}
#[test]
fn craft() {
    advances(
        ObjectiveKind::CraftRecipe { recipe_id: 8 },
        QuestEvent::CraftRecipe {
            recipe_id: 9,
            quantity: 1,
        },
        QuestEvent::CraftRecipe {
            recipe_id: 8,
            quantity: 1,
        },
    );
}
#[test]
fn minigame() {
    advances(
        ObjectiveKind::FinishMinigame { minigame_id: 8 },
        QuestEvent::FinishMinigame { minigame_id: 9 },
        QuestEvent::FinishMinigame { minigame_id: 8 },
    );
}
#[test]
fn booby_trapped_starts_once_and_only_needs_one_successful_inspection() {
    use osfr_tools::quest_engine::{QuestProgress, QuestStatus};
    const QUEST: u32 = 3_060_041;
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let load = |save| QuestEngine::from_split_content(
        &content, 1, CharacterEligibility::default(), save,
    ).unwrap();
    let mut save = load(None).state().clone();
    save.quests.insert(QUEST, QuestProgress { status: QuestStatus::Active, counts: vec![0; 3] });
    let mut game = load(Some(save));
    let win = QuestEvent::FinishMinigame { minigame_id: 658 };
    let talk = QuestEvent::TalkToNpc { npc_id: 9_000_000_111 };
    assert!(!game.on_event(win.clone()).unwrap().changed);
    assert!(!game.on_event(talk.clone()).unwrap().changed);
    game.on_event(QuestEvent::CarInspectionStarted).unwrap();
    assert_eq!(game.progress(QUEST).unwrap().counts, [1, 0, 0]);
    // A timeout or quit has no win. Reload the same counters an older save can carry.
    let mut game = load(Some(game.state().clone()));
    assert!(!game.on_event(QuestEvent::CarInspectionStarted).unwrap().changed);
    assert!(!game.on_event(QuestEvent::FinishMinigame { minigame_id: 659 }).unwrap().changed);
    assert!(!game.on_event(talk.clone()).unwrap().changed);
    game.on_event(win.clone()).unwrap();
    assert_eq!(game.progress(QUEST).unwrap().counts, [1, 1, 0]);
    assert!(!game.on_event(win).unwrap().changed);
    assert_eq!(game.state().pending_turnin, None);
    game.on_event(talk).unwrap();
    assert_eq!(game.progress(QUEST).unwrap().counts, [1, 1, 1]);
    assert_eq!(game.state().pending_turnin, Some(QUEST));
}

#[test]
fn noglash_retains_a_saved_delivery_and_needs_only_the_local_barrel_then_nog() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let eligibility = CharacterEligibility { member: true, member_quest_limit: 30, ..Default::default() };
    let id = 3_954_177;
    let nog = 9_500_000_925;
    let mut engine = QuestEngine::from_split_content(&content, 1, eligibility.clone(), None).unwrap();
    assert!(engine.offer(id, nog).changed);
    assert!(engine.accept(id).changed);
    let mut save = engine.state().clone();
    // Old active saves can have a paid delivery with no Wugachug visit.
    save.quests.get_mut(&id).unwrap().counts = vec![1, 0, 0];
    let mut engine = QuestEngine::from_split_content(&content, 1, eligibility, Some(save)).unwrap();
    let barrel = QuestEvent::InteractNpc { npc_id: 100_000_003_110 };
    assert!(!engine.on_event(QuestEvent::TalkToNpc { npc_id: nog }).unwrap().changed);
    assert!(!engine.on_event(QuestEvent::InteractNpc { npc_id: 100_000_001_647 }).unwrap().changed);
    assert!(engine.on_event(barrel.clone()).unwrap().changed);
    assert!(!engine.on_event(barrel).unwrap().changed);
    assert_eq!(engine.progress(id).unwrap().counts, [1, 1, 0]);
    assert!(engine.on_event(QuestEvent::TalkToNpc { npc_id: nog }).unwrap().changed);
    assert_eq!(engine.progress(id).unwrap().counts, [1, 1, 1]);
}

#[test]
fn replaying_level_one_counts_for_ramirez_but_cannot_replace_cammys_second_level() {
    use osfr_tools::content::ArtifactCount;
    let mut total = engine(ObjectiveKind::Artifact(ArtifactCount::Levels), 5);
    let mut best = engine(ObjectiveKind::Artifact(ArtifactCount::BestLevel), 3);
    for game in [&mut total, &mut best] {
        for level in [1, 1, 2] {
            game.on_event(QuestEvent::ArtifactProgress { started: false, cleared: level, bowls: 0 }).unwrap();
        }
        assert!(!game.on_event(QuestEvent::FinishMinigame { minigame_id: 57 }).unwrap().changed);
    }
    assert_eq!(total.progress(1).unwrap().counts, [3]);
    assert_eq!(best.progress(1).unwrap().counts, [2]);
}

#[test]
fn missing_soccer_balls_requires_a_win_then_eddie_and_keeps_earned_rewards() {
    use osfr_tools::quest_engine::{QuestProgress, QuestStatus};
    const QUEST: u32 = 3_140_017;
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let load = |save| QuestEngine::from_split_content(
        &content, 1, CharacterEligibility::default(), save,
    ).unwrap();
    let mut old = load(None).state().clone();
    old.quests.insert(QUEST, QuestProgress { status: QuestStatus::Active, counts: vec![1] });
    let mut game = load(Some(old.clone()));
    assert_eq!(game.progress(QUEST).unwrap().counts, [0, 0]);
    let eddie = QuestEvent::TalkToNpc { npc_id: 9_000_000_053 };
    for event in [
        QuestEvent::TalkToNpc { npc_id: 9_500_003_335 },
        QuestEvent::InteractNpc { npc_id: 100_000_004_281 },
        QuestEvent::FinishMinigame { minigame_id: 36 },
        eddie.clone(),
    ] {
        game.on_event(event).unwrap();
        assert_eq!(game.progress(QUEST).unwrap().counts, [0, 0]);
    }
    let win = QuestEvent::FinishMinigame { minigame_id: 334 };
    game.on_event(win.clone()).unwrap();
    let mut game = load(Some(game.state().clone()));
    game.on_event(win).unwrap();
    assert_eq!(game.progress(QUEST).unwrap().counts, [1, 0]);
    assert_eq!(game.state().pending_turnin, None);
    game.on_event(eddie).unwrap();
    assert_eq!(game.state().pending_turnin, Some(QUEST));
    old.pending_turnin = Some(QUEST);
    let pending = load(Some(old.clone()));
    assert_eq!(pending.progress(QUEST).unwrap().counts, [1, 1]);
    assert_eq!(pending.state().pending_turnin, Some(QUEST));
    old.pending_turnin = None;
    old.quests.get_mut(&QUEST).unwrap().status = QuestStatus::Completed;
    let paid = load(Some(old));
    assert_eq!(paid.progress(QUEST).unwrap().status, QuestStatus::Completed);
    assert_eq!(paid.state().pending_turnin, None);
}

#[test]
fn area() {
    advances(
        ObjectiveKind::EnterArea { area_id: 0 },
        QuestEvent::EnterArea { area_id: 1 },
        QuestEvent::EnterArea { area_id: 0 },
    );
}
#[test]
fn reach() {
    advances(
        ObjectiveKind::ReachPoi { poi_id: 8 },
        QuestEvent::ReachPoi { poi_id: 9 },
        QuestEvent::ReachPoi { poi_id: 8 },
    );
}
#[test]
fn ernest_needs_one_trout_after_reaching_the_tournament_not_a_catch_to_arrive() {
    use osfr_tools::quest_engine::{QuestProgress, QuestStatus};
    const QUEST: u32 = 3_070_035;
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let load = |save| QuestEngine::from_split_content(
        &content, 1, CharacterEligibility::default(), save,
    ).unwrap();
    let mut save = load(None).state().clone();
    save.quests.insert(3_070_034, QuestProgress { status: QuestStatus::Completed, counts: vec![1; 4] });
    save.quests.insert(QUEST, QuestProgress { status: QuestStatus::Active, counts: vec![0; 4] });
    let mut engine = load(Some(save));
    let visit = |zone_id, position| QuestEvent::VisitPosition { zone_id, position };
    let landing = [447.0, -64.68, 325.0];
    let trout = QuestEvent::CollectItem { item_id: 68001, quantity: 1 };
    let dwight = QuestEvent::TalkToNpc { npc_id: 9_500_000_784 };
    engine.on_event(visit(0, landing)).unwrap();
    engine.on_event(QuestEvent::ReachPoi { poi_id: 120 }).unwrap();
    engine.on_event(QuestEvent::FinishMinigame { minigame_id: 599 }).unwrap();
    assert_eq!(engine.progress(QUEST).unwrap().counts, [0, 0, 0, 0]);
    engine.on_event(visit(562, landing)).unwrap();
    engine.on_event(visit(562, landing)).unwrap();
    engine.on_event(trout.clone()).unwrap();
    assert_eq!(engine.progress(QUEST).unwrap().counts, [1, 0, 0, 0]);
    // Also the old save shape after one catch in the Shallows.
    let mut engine = load(Some(engine.state().clone()));
    engine.on_event(visit(562, [569.0, -39.74, 274.0])).unwrap();
    engine.on_event(QuestEvent::CollectItem { item_id: 68058, quantity: 1 }).unwrap();
    engine.on_event(dwight.clone()).unwrap();
    assert_eq!(engine.progress(QUEST).unwrap().counts, [1, 1, 0, 0]);
    engine.on_event(trout).unwrap();
    engine.on_event(QuestEvent::FinishMinigame { minigame_id: 599 }).unwrap();
    assert_eq!(engine.progress(QUEST).unwrap().counts, [1, 1, 1, 0]);
    assert_eq!(engine.state().pending_turnin, None);
    engine.on_event(dwight).unwrap();
    assert_eq!(engine.state().pending_turnin, Some(QUEST));
}

#[test]
fn position_radius_and_zone() {
    advances(
        ObjectiveKind::VisitPosition {
            zone_id: 0,
            position: [1., 0., 0.],
            radius: 1.,
        },
        QuestEvent::VisitPosition {
            zone_id: 1,
            position: [1., 0., 0.],
        },
        QuestEvent::VisitPosition {
            zone_id: 0,
            position: [0., 0., 0.],
        },
    );
    let mut engine = engine(
        ObjectiveKind::VisitPosition {
            zone_id: 0,
            position: [0.; 3],
            radius: 1.,
        },
        1,
    );
    assert!(
        !engine
            .on_event(QuestEvent::VisitPosition {
                zone_id: 0,
                position: [1.01, 0., 0.]
            })
            .unwrap()
            .changed
    );
    assert!(
        engine
            .on_event(QuestEvent::VisitPosition {
                zone_id: 0,
                position: [f32::NAN, 0., 0.]
            })
            .is_err()
    );
    assert_eq!(engine.progress(1).unwrap().counts, [0]);
}

#[test]
fn no_offered_content_quest_has_zero_objectives() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    for path in fs::read_dir(content.join("quests")).unwrap() {
        let value: serde_json::Value =
            serde_json::from_slice(&fs::read(path.unwrap().path()).unwrap()).unwrap();
        for quest in value["records"].as_array().unwrap() {
            if quest["enabled"].as_bool().unwrap_or(true) {
                assert!(
                    !quest["objectives"].as_array().unwrap().is_empty(),
                    "hollow quest {}",
                    quest["id"]
                );
            }
        }
    }
}

/// Per-run split-content copy; removed on drop, including while a test unwinds.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        Self(PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn split_fixture(goal: serde_json::Value, enabled: bool) -> Scratch {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let target = Scratch::new();
    fs::create_dir_all(target.join("quests")).unwrap();
    fs::create_dir_all(target.join("npcs")).unwrap();
    fs::copy(content.join("jobs.json"), target.join("jobs.json")).unwrap();
    for folder in ["quests", "npcs"] {
        for entry in fs::read_dir(content.join(folder)).unwrap() {
            let path = entry.unwrap().path();
            let mut value: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            if folder == "quests" {
                for quest in value["records"].as_array_mut().unwrap() {
                    if quest["id"] == 3_000_021 {
                        quest["objectives"] = serde_json::json!([goal.clone()]);
                        quest["enabled"] = enabled.into();
                    }
                }
            }
            fs::write(
                target.join(folder).join(path.file_name().unwrap()),
                serde_json::to_vec(&value).unwrap(),
            )
            .unwrap();
        }
    }
    target
}

#[test]
fn split_json_kinds_reach_active_engine_and_disabled_flag_blocks_offers() {
    use serde_json::json;
    let pairs = [
        (
            json!({"kind":"collect_item","item_id":8,"quantity":2}),
            QuestEvent::CollectItem {
                item_id: 8,
                quantity: 2,
            },
        ),
        (
            json!({"kind":"gather_resource","resource_id":1001,"quantity":2}),
            QuestEvent::GatherResource {
                resource_id: 1001,
                quantity: 2,
                game_id: None,
            },
        ),
        (
            json!({"kind":"craft_recipe","recipe_id":2001,"quantity":2}),
            QuestEvent::CraftRecipe {
                recipe_id: 2001,
                quantity: 2,
            },
        ),
        (
            json!({"kind":"finish_minigame","minigame_id":111,"count":1}),
            QuestEvent::FinishMinigame { minigame_id: 111 },
        ),
        (
            json!({"kind":"equip_item","definition_id":8}),
            QuestEvent::EquipItem { definition_id: 8 },
        ),
        (
            json!({"kind":"visit_zone","zone_id":0}),
            QuestEvent::VisitPosition {
                zone_id: 0,
                position: [2., 0., 0.],
            },
        ),
        (
            json!({"kind":"visit_position","zone_id":0,"position":[1.,0.,0.],"radius":1.}),
            QuestEvent::VisitPosition {
                zone_id: 0,
                position: [2., 0., 0.],
            },
        ),
        (
            json!({"kind":"reach_poi","poi_id":7,"zone_id":0,"position":[1.,0.,0.],"radius":1.}),
            QuestEvent::VisitPosition {
                zone_id: 0,
                position: [2., 0., 0.],
            },
        ),
    ];
    for (mut goal, event) in pairs {
        goal["id"] = 1.into();
        goal["source"] =
            json!([{"kind":"reconstructed","evidence":"(R) synthetic quest event test"}]);
        let path = split_fixture(goal.clone(), true);
        let eligibility = CharacterEligibility {
            member: true,
            member_quest_limit: 30,
            ..Default::default()
        };
        let mut engine =
            QuestEngine::from_split_content(&path, 1, eligibility.clone(), None).unwrap();
        assert!(!engine.on_event(event.clone()).unwrap().changed);
        assert!(engine.offer(3_000_021, 9_000_000_189).changed);
        assert!(engine.accept(3_000_021).changed);
        if matches!(event, QuestEvent::VisitPosition { .. }) {
            assert!(
                !engine
                    .on_event(QuestEvent::VisitPosition {
                        zone_id: 1,
                        position: [1., 0., 0.]
                    })
                    .unwrap()
                    .changed
            );
            if goal["kind"] != "visit_zone" {
                assert!(
                    !engine
                        .on_event(QuestEvent::VisitPosition {
                            zone_id: 0,
                            position: [2.01, 0., 0.]
                        })
                        .unwrap()
                        .changed
                );
            }
        }
        assert!(engine.on_event(event.clone()).unwrap().changed, "{goal}");
        assert!(!engine.on_event(event).unwrap().changed);
        let state = engine.state().clone();
        let restored =
            QuestEngine::from_split_content(&path, 1, eligibility.clone(), Some(state.clone()))
                .unwrap();
        assert_eq!(restored.state(), &state);
        let disabled = split_fixture(goal, false);
        let mut engine = QuestEngine::from_split_content(&disabled, 1, eligibility, None).unwrap();
        assert!(!engine.is_enabled(3_000_021));
        assert!(!engine.offer(3_000_021, 9_000_000_189).changed);
        assert!(!engine.dev_mark_offered(3_000_021));
    }
}

#[test]
fn invalid_runtime_json_is_rejected() {
    use serde_json::json;
    for mut goal in [
        json!({"kind":"gather_resource","resource_id":1,"quantity":0}),
        json!({"kind":"craft_recipe","recipe_id":0,"quantity":1}),
        json!({"kind":"finish_minigame","minigame_id":1,"count":1_000_001}),
        json!({"kind":"finish_minigame","minigame_id":682,"count":5,"artifact_count":"levels"}),
        json!({"kind":"finish_minigame","minigame_id":188,"count":1,"perfect_smash":true}),
        json!({"kind":"finish_minigame","minigame_id":185,"count":1,"perfect_smash":true,"require":{"min_score":1}}),
        json!({"kind":"finish_minigame","minigame_id":188,"count":1,"min_movie_score":1000000001}),
        json!({"kind":"finish_minigame","minigame_id":180,"count":1,"min_movie_score":18000,"require":{"min_score":18000}}),
        json!({"kind":"finish_minigame","minigame_id":79,"count":1,"min_movie_score":0}),
        json!({"kind":"finish_minigame","minigame_id":57,"count":1,"min_movie_score":12000}),
        json!({"kind":"finish_minigame","minigame_id":79,"count":1,"min_movie_score":12000,"require":{"min_score":12000}}),
        json!({"kind":"finish_minigame","minigame_id":57,"count":1,"artifact_count":"bowls","require":{"min_score":20}}),
        json!({"kind":"equip_item","definition_id":-1}),
        json!({"kind":"visit_position","zone_id":0,"position":[0.,0.,0.],"radius":0.}),
        json!({"kind":"visit_position","zone_id":0,"position":[0.,0.,0.],"radius":8.,"marker_name_id":0}),
        json!({"kind":"visit_position","zone_id":2,"position":[0.,0.,0.],"radius":8.,"marker_name_id":441918}),
        json!({"kind":"reach_poi","poi_id":1,"zone_id":0,"position":[0.,0.,0.],"radius":1001.}),
    ] {
        goal["id"] = 1.into();
        goal["source"] = json!([{"kind":"reconstructed","evidence":"(R) invalid test"}]);
        let path = split_fixture(goal, true);
        assert!(
            QuestEngine::from_split_content(&path, 1, CharacterEligibility::default(), None)
                .is_err()
        );
    }
}

#[test]
fn former_hollow_save_preserves_completion_and_resets_only_unearned_progress() {
    use osfr_tools::quest_engine::QuestStatus;
    use serde_json::json;
    let path = split_fixture(
        json!({"kind":"collect_item","id":1,"item_id":1195,"quantity":2,
        "source":[{"kind":"reconstructed","evidence":"(R) rollout test"}]}),
        true,
    );
    let eligibility = CharacterEligibility {
        member: true,
        member_quest_limit: 30,
        ..Default::default()
    };
    let mut engine = QuestEngine::from_split_content(&path, 1, eligibility.clone(), None).unwrap();
    assert!(engine.offer(3_000_021, 9_000_000_189).changed);
    assert!(engine.accept(3_000_021).changed);
    let mut old = engine.state().clone();
    old.quests.get_mut(&3_000_021).unwrap().counts.clear();
    old.pending_turnin = Some(3_000_021);
    let migrated =
        QuestEngine::from_split_content(&path, 1, eligibility.clone(), Some(old.clone())).unwrap();
    assert_eq!(migrated.progress(3_000_021).unwrap().counts, [0]);
    assert_eq!(migrated.state().pending_turnin, None);
    old.pending_turnin = None;
    old.quests.get_mut(&3_000_021).unwrap().status = QuestStatus::Completed;
    let completed =
        QuestEngine::from_split_content(&path, 1, eligibility.clone(), Some(old.clone())).unwrap();
    assert_eq!(completed.progress(3_000_021).unwrap().counts, [2]);
    assert_eq!(
        completed.progress(3_000_021).unwrap().status,
        QuestStatus::Completed
    );
    old.quests.get_mut(&3_000_021).unwrap().counts = vec![1, 1];
    let repaired = QuestEngine::from_split_content(&path, 1, eligibility, Some(old)).unwrap();
    assert_eq!(repaired.progress(3_000_021).unwrap().counts, [2]);
    assert_eq!(
        repaired.progress(3_000_021).unwrap().status,
        QuestStatus::Completed
    );
}

#[test]
fn disabling_a_pending_offer_clears_it_before_reload_acceptance() {
    use serde_json::json;
    let goal = json!({"kind":"collect_item","id":1,"item_id":1195,"quantity":2,
        "source":[{"kind":"reconstructed","evidence":"(R) disabled offer test"}]});
    let path = split_fixture(goal.clone(), true);
    let eligibility = CharacterEligibility {
        member: true,
        member_quest_limit: 30,
        ..Default::default()
    };
    let mut engine = QuestEngine::from_split_content(&path, 1, eligibility.clone(), None).unwrap();
    assert!(engine.offer(3_000_021, 9_000_000_189).changed);
    let disabled = split_fixture(goal, false);
    let mut restored =
        QuestEngine::from_split_content(&disabled, 1, eligibility, Some(engine.state().clone()))
            .unwrap();
    assert_eq!(restored.state().pending_offer, None);
    assert!(!restored.accept(3_000_021).changed);
    assert!(restored.progress(3_000_021).is_none());
}
