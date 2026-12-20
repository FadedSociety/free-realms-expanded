//! Shared Medic content vocabulary and checks.
//!
//! The entry and level-five suites share the route through Nurse Naia and Doctor Gordon.
#![allow(dead_code)]

use super::npc_quest_chain::*;
use osfr_tools::{
    character_store::CharacterState,
    gameplay::{Gameplay, Outcome},
    quest_engine::QuestStatus,
};
use serde_json::Value;
use std::fs;

/// A second character id for the per-character ledger test.
pub const SECOND_CHARACTER: u64 = 194_018;
pub const NAIA: u64 = 9_000_000_161;
pub const GORDON: u64 = 9_000_000_073;
pub const GREYLI: u64 = 9_500_000_488;
pub const MEDIC: i32 = 11;
pub const BRAWLER: i32 = 43;
pub const EXAM: u32 = 3_090_001;
pub const REVIVAL: u32 = 3_090_002;
pub const HOUSE_CALL: u32 = 3_090_003;
pub const PILLS: u32 = 3_090_004;
pub const VITAMINS: u32 = 3_090_005;
pub const LEVEL_FIVE: u32 = 3_090_006;
/// Doctor Callahan's Seaside level-20 gate and the subsequent school quests.
pub const LEVEL_TWENTY: u32 = 3_090_027;
pub const RISKY_RESEARCH: u32 = 3_090_030;
pub const FROSTY_REMEDY: u32 = 3_090_031;
pub const DOCTOR_ORDERED: u32 = 3_090_032;
pub const STUDENT_DEBTS: u32 = 3_090_033;
pub const AFTER_LEVEL_TWENTY: std::ops::RangeInclusive<u64> = 3_090_029..=STUDENT_DEBTS as u64;
pub const PATROL_CHAPTERS: [u64; 11] = [
    3_090_015, 3_090_016, 3_090_017,
    3_090_018, 3_090_019, 3_090_020, 3_090_021, 3_090_023, 3_090_024, 3_090_025, 3_090_026,
];
pub const SURGICAL_PRECISION: u32 = 3_090_008;
pub const CLOVERS_CRISIS: u32 = 3_090_012;
pub const MEDIC_LEVEL_TEN: u32 = 3_090_013;
/// The optional contract Beth's Tasks follows the level-10 gate.
pub const LAST_LIVE_AFTER_SURGICAL: u32 = 3_090_014;
/// T542's Jobs-window record: Nurse Naia is its giver, its one talk target and the turn-in.
pub const BECOME_A_MEDIC: u32 = 3_090_034;
pub const SUNFLOWER: u64 = 9_500_000_536;
pub const EXAM_COINS: u32 = 5;
pub const EXAM_XP: u32 = 15;
pub const REVIVAL_XP: u32 = 47;
pub const REVIVAL_END_TEXT: u32 = 9_859;
pub const HOUSE_COINS: u32 = 10;
pub const HOUSE_XP: u32 = 47; // L926: wiki stars
pub const PILL_COINS: u32 = 5;
pub const PILL_XP: u32 = 31; // L926: wiki stars
pub const VITAMIN_COINS: u32 = 15;
pub const VITAMIN_XP: u32 = 47; // L926: wiki stars
pub const LEVEL_COINS: u32 = 6; // the wiki's reward cell
pub const LEVEL_XP: u32 = 25;
/// Client title and text ids for the two level-five records; every value resolves
/// in the client locale table (77437/387463 are the titles the guide names).
pub const PILL_TITLE: u32 = 77_437;
pub const PILL_INTRO_TEXT: u32 = 77_436;
pub const PILL_DESCRIPTION: u32 = 77_438;
pub const PILL_END_TEXT: u32 = 77_439;
pub const LEVEL_TITLE: u32 = 387_463;
pub const LEVEL_INTRO_TEXT: u32 = 387_462;
pub const LEVEL_DESCRIPTION: u32 = 387_464;
pub const LEVEL_END_TEXT: u32 = 387_465;
pub const SANCTUARY: u32 = 10;
/// `job_trainers.json` row for Nurse Naia (profile 11).
pub const LEARN_LABEL: u32 = 412_422;
/// Client completion line for 3090001 ("...has shown Nurse Naia..."):
/// raw locale hash 219584158 = Global.Text 24259.
pub const EXAM_END_TEXT: u32 = 24_259;
/// Client completion line for 3090003 ("By helping out with Doctor Gordon's
/// workload..."): raw locale hash 1171210927 = Global.Text 24266.
pub const HOUSE_END_TEXT: u32 = 24_266;

/// Wire dword 1 of a 49/1 offer: the quest-start intro locale id.
pub fn offer_intro_text_id(outcome: &Outcome, quest_id: u32) -> u32 {
    let offer = outcome
        .replies
        .iter()
        .find(|packet| has_family(packet, 49, 1, Some(quest_id)))
        .expect("49/1 offer");
    u32::from_le_bytes(offer[10..14].try_into().unwrap())
}

pub fn offer_checked(
    game: &mut Gameplay,
    character: &CharacterState,
    target: u64,
    quest_id: u32,
    now: u64,
) -> Outcome {
    let offered = offer(game, character, target, quest_id, now);
    let expected = match quest_id {
        EXAM => 23_049, // (R) The exam uses its description; no intro was recovered.
        REVIVAL => 24_852,
        HOUSE_CALL => 24_853,
        VITAMINS => 24_855,
        _ => panic!("unexpected Medic entry offer {quest_id}"),
    };
    assert_eq!(offer_intro_text_id(&offered, quest_id), expected);
    offered
}

pub fn complete_revival(
    fixture: &Fixture,
    game: &mut Gameplay,
    naia: &CharacterState,
    now: &mut u64,
) {
    *now += 10;
    offer_checked(game, naia, NAIA, REVIVAL, *now);
    *now += 10;
    let accepted = accept(game, naia, REVIVAL, *now);
    assert!(accepted.replies.contains(&objective_activated_packet(REVIVAL, 1, 10)));
    assert_eq!(counts(game, REVIVAL), [0, 0]);

    // The Hive interaction suite exercises the patients. Resume here after the tenth
    // revival, with the return conversation and the payout still outstanding.
    let mut state = game.state();
    seed_quest(&mut state, REVIVAL, QuestStatus::Active, &[10, 0]);
    *game = fixture.game_as(naia.guid, Some(state));
    assert_eq!(pending_turnin(game), None);
    *now += 10;
    talk_step(game, naia, NAIA, *now, "return to Naia after ten patients");
    assert_eq!(counts(game, REVIVAL), [10, 1]);
    assert_eq!(pending_turnin(game), Some(REVIVAL));
    *now += 10;
    let end = release_end_screen(game, naia, REVIVAL, NAIA, REVIVAL_END_TEXT, *now);
    assert_eq!(end_screen_reward(&end), (0, REVIVAL_XP));
    assert_eq!(profile_xp(game, MEDIC), EXAM_XP);
    *now += 10;
    finish_quest(game, naia, REVIVAL, MEDIC, 0, REVIVAL_XP, *now);
}

/// Leave the final 49/13 held at Gordon for either a dialogue choice or a reconnect.
pub fn hold_house_call(
    game: &mut Gameplay,
    naia: &CharacterState,
    gordon: &CharacterState,
    greyli: &CharacterState,
    now: &mut u64,
) {
    *now += 10;
    offer_checked(game, naia, NAIA, HOUSE_CALL, *now);
    *now += 10;
    accept(game, naia, HOUSE_CALL, *now);
    assert_eq!(counts(game, HOUSE_CALL), [0, 0, 0]);
    *now += 10;
    let early = talk(game, greyli, GREYLI, *now);
    assert!(!early.changed, "Greyli must wait for Gordon's briefing");
    assert_eq!(counts(game, HOUSE_CALL), [0, 0, 0]);

    *now += 10;
    talk_step(game, gordon, GORDON, *now, "Gordon's briefing");
    assert_eq!(counts(game, HOUSE_CALL), [1, 0, 0]);
    assert_eq!(pending_turnin(game), None);
    *now += 10;
    talk_step(game, greyli, GREYLI, *now, "visit Greyli");
    assert_eq!(counts(game, HOUSE_CALL), [1, 1, 0]);
    assert_eq!(pending_turnin(game), None);
    *now += 10;
    talk_step(game, gordon, GORDON, *now, "report back to Gordon");
    assert_eq!(counts(game, HOUSE_CALL), [1, 1, 1]);
    assert_eq!(pending_turnin(game), Some(HOUSE_CALL));
    assert_eq!(profile_xp(game, MEDIC), EXAM_XP + REVIVAL_XP);
}

pub fn complete_house_call(
    game: &mut Gameplay,
    naia: &CharacterState,
    gordon: &CharacterState,
    greyli: &CharacterState,
    now: &mut u64,
) {
    let before = coins(game);
    hold_house_call(game, naia, gordon, greyli, now);
    *now += 10;
    let end = release_end_screen(game, gordon, HOUSE_CALL, GORDON, HOUSE_END_TEXT, *now);
    assert_eq!(end_screen_reward(&end), (HOUSE_COINS, HOUSE_XP));
    assert_eq!(coins(game), before, "no coins before the report is settled");
    *now += 10;
    finish_quest(game, gordon, HOUSE_CALL, MEDIC, HOUSE_COINS, HOUSE_XP, *now);
}

/// The chapter content check; the protected chain test calls it (the integrator pins that name).
pub fn assert_enabled_medic_chapter_records() {
    let document = read_json(&content_dir().join("quests/medic.json"));
    let records = document["records"].as_array().unwrap();
    let enabled: Vec<&Value> = records
        .iter()
        .filter(|record| record["enabled"].as_bool().unwrap_or(false))
        // T542 enables the ungated Become a Medic (3090034): the Jobs-window record, not
        // part of the chapter shape these checks pin.
        .filter(|record| record["id"].as_u64() != Some(u64::from(BECOME_A_MEDIC)))
        .collect();
    let enabled_ids: Vec<u64> = enabled
        .iter()
        .map(|record| record["id"].as_u64().unwrap())
        .collect();
    // The chapter quests stay on; more medic quests may join them (L1202: 3090029),
    // so this checks the chapter, not the total (DONT-DO 4). Every enabled record, new ones
    // included, still has to pass the giver binding below.
    for id in [
        EXAM, REVIVAL, HOUSE_CALL, PILLS, VITAMINS, LEVEL_FIVE, CLOVERS_CRISIS, MEDIC_LEVEL_TEN,
        LAST_LIVE_AFTER_SURGICAL, LEVEL_TWENTY, RISKY_RESEARCH, FROSTY_REMEDY,
        3_090_015, 3_090_016, 3_090_017,
        3_090_018, 3_090_019, 3_090_020, 3_090_021, 3_090_023, 3_090_024, 3_090_025, 3_090_026,
        DOCTOR_ORDERED, STUDENT_DEBTS,
    ] {
        assert!(
            enabled_ids.contains(&u64::from(id)),
            "medic chapter quest {id} is off: {enabled_ids:?}"
        );
    }

    // Every enabled record has a spawned giver whose authored NPC row names the
    // quest in both arrays and carries the record's client title id, the value
    // the dialogue title and turn-in option are built from.
    let mut bindings = std::collections::BTreeMap::new();
    for entry in fs::read_dir(content_dir().join("npcs")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let npcs = read_json(&path);
        for row in npcs["records"].as_array().unwrap() {
            let id = row["npc_id"].as_u64().unwrap();
            let quest_ids_given: Vec<u64> = row["quest_ids_given"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_u64())
                .collect();
            let quests_given: Vec<(u64, Option<u64>)> = row["quests_given"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    row["quest_id"]
                        .as_u64()
                        .map(|id| (id, row["title_string_id"].as_u64()))
                })
                .collect();
            bindings.insert(id, (quest_ids_given, quests_given));
            if [NAIA, GORDON, GREYLI].contains(&id) {
                assert_eq!(
                    row["placement"].as_str(),
                    Some("legacy_data"),
                    "NPC {id} must be a spawned Legacy row"
                );
                assert_eq!(row["zone_id"].as_u64(), Some(u64::from(SANCTUARY)));
                assert!(row["position"].is_array());
                assert!(
                    row["roles"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|role| role == "quest_giver"),
                    "NPC {id} must be a quest giver"
                );
                assert!(
                    row["model_id"].as_u64().is_some_and(|model| model > 0),
                    "NPC {id} must have a renderable Legacy model"
                );
                assert!(
                    row["heading"].as_f64().is_some_and(f64::is_finite),
                    "NPC {id} must have a Legacy heading"
                );
                if id == GORDON {
                    assert_eq!(
                        row["model_file_name"].as_str(),
                        Some("human_m_doctor_gordon.agr")
                    );
                    assert_eq!(row["name_string_id"].as_u64(), Some(7_610));
                }
            }
        }
    }
    for record in &enabled {
        let quest_id = record["id"].as_u64().unwrap();
        let giver = record["giver_npc_id"].as_u64().unwrap();
        let (quest_ids_given, quests_given) = bindings
            .get(&giver)
            .unwrap_or_else(|| panic!("quest {quest_id}: giver {giver} is not a spawned NPC"));
        assert!(
            quest_ids_given.contains(&quest_id),
            "quest {quest_id}: giver {giver} omits it from quest_ids_given"
        );
        let title_string_id = quests_given
            .iter()
            .find_map(|(id, title)| (*id == quest_id).then_some(*title))
            .unwrap_or_else(|| {
                panic!("quest {quest_id}: giver {giver} omits it from quests_given")
            });
        assert_eq!(
            title_string_id,
            record["title_string_id"].as_u64(),
            "quest {quest_id}: giver {giver}'s quests_given title must match the quest record"
        );
        assert_eq!(record["job"].as_i64(), Some(i64::from(MEDIC)));
        let objectives = record["objectives"].as_array().unwrap();
        assert!(!objectives.is_empty(), "quest {quest_id} needs objectives");
        assert!(
            objectives.iter().all(|goal| goal["source"]
                .as_array()
                .is_some_and(|source| !source.is_empty())),
            "quest {quest_id}: every objective needs provenance"
        );
        let rewards = record["rewards"].as_array().unwrap();
        assert!(!rewards.is_empty(), "quest {quest_id} must pay");
        assert!(
            rewards.iter().all(|reward| reward["source"]
                .as_array()
                .is_some_and(|source| !source.is_empty())),
            "quest {quest_id}: every reward needs provenance"
        );
        assert_eq!(rewards.len(), 1, "quest {quest_id}: one reward bundle");
        match quest_id as u32 {
            MEDIC_LEVEL_TEN | RISKY_RESEARCH | FROSTY_REMEDY | DOCTOR_ORDERED | STUDENT_DEBTS => {
                // The level gate lists coins only; the school quests list equipment only.
                let coins = if quest_id == u64::from(MEDIC_LEVEL_TEN) { 5 } else { 0 };
                assert_eq!(rewards[0]["coins"], coins, "quest {quest_id}");
                assert_eq!(rewards[0]["job_xp"], serde_json::json!({}), "quest {quest_id}");
            }
            _ => assert!(
                rewards[0]["job_xp"]["11"].as_u64().is_some_and(|xp| xp > 0),
                "quest {quest_id}: the reward must name Medic (profile 11) XP"
            ),
        }
        // Exactly the wiki's reward cells.
        let expected_items: Vec<(i64, u64)> = match quest_id as u32 {
            REVIVAL => vec![(18_902, 1), (18_696, 1)],
            HOUSE_CALL => vec![(2_239, 1), (18_754, 1)],
            PILLS => vec![(10_823, 1), (10_826, 1)],
            VITAMINS => vec![(4_613, 1), (524, 1)],
            // L1202: No Pain, No Gain, the All-Star Medic Square Shard (the wiki's cell).
            3_090_029 => vec![(10_828, 1)],
            RISKY_RESEARCH => vec![(18_437, 1)],
            FROSTY_REMEDY => vec![(18_852, 1)],
            3_090_015 => vec![(18_719, 1)],
            3_090_019 => vec![(10_824, 1)],
            3_090_020 => vec![(7_122, 1), (18_338, 1)],
            3_090_023 => vec![(18_652, 1)],
            3_090_024 => vec![(7_060, 1)],
            3_090_025 => vec![(18_287, 1)],
            DOCTOR_ORDERED => vec![(10_825, 1), (19_024, 1)],
            STUDENT_DEBTS => vec![(48_323, 1)],
            // L1222: Surgical Precision's Pro Medic Boots, Supply Recovery's Urgent Care Medic
            // Gloves and Medic on a Mission's Power Shard of Vitality II (the wiki's cells).
            3_090_008 => vec![(18_470, 1)],
            3_090_009 => vec![(76_086, 1)],
            3_090_010 => vec![(75_355, 1)],
            CLOVERS_CRISIS => vec![(76_094, 1)],
            _ => vec![],
        };
        assert_eq!(
            rewards[0]["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| {
                    (
                        item["definition_id"].as_i64().unwrap(),
                        item["count"].as_u64().unwrap(),
                    )
                })
                .collect::<Vec<_>>(),
            expected_items,
            "quest {quest_id}: exactly the wiki's reward items are granted"
        );
    }

    let exam = records
        .iter()
        .find(|record| record["id"].as_u64() == Some(u64::from(EXAM)))
        .unwrap();
    assert_eq!(exam["title_string_id"].as_u64(), Some(23_048));
    assert_eq!(exam["giver_npc_id"].as_u64(), Some(NAIA));
    assert_eq!(exam["prerequisite_quest_ids"], serde_json::json!([]));
    assert_eq!(exam["objectives"][0]["kind"], "talk_to_npc");
    assert_eq!(exam["objectives"][0]["npc_id"].as_u64(), Some(NAIA));
    assert_eq!(
        exam["rewards"][0]["coins"].as_u64(),
        Some(u64::from(EXAM_COINS))
    );
    assert_eq!(
        exam["rewards"][0]["job_xp"]["11"].as_u64(),
        Some(u64::from(EXAM_XP))
    );

    let revival = records
        .iter()
        .find(|record| record["id"].as_u64() == Some(u64::from(REVIVAL)))
        .unwrap();
    assert_eq!(revival["title_string_id"], 10_164);
    assert_eq!(revival["giver_npc_id"], NAIA);
    assert_eq!(revival["members_only"], true);
    assert_eq!(revival["prerequisite_quest_ids"], serde_json::json!([EXAM]));
    let goals = revival["objectives"].as_array().unwrap();
    assert_eq!(goals.len(), 2);
    assert_eq!(goals[0]["kind"], "collect_node");
    assert_eq!(goals[0]["node_type"], "quest-injured-bixie-q3090002");
    assert_eq!(goals[0]["quantity"], 10);
    assert_eq!(goals[1]["kind"], "talk_to_npc");
    assert_eq!(goals[1]["npc_id"], NAIA);
    assert_eq!(goals[1]["text_string_id"], 387_980);
    assert_eq!(revival["intro_text_string_id"], 24_852);
    assert_eq!(revival["end_text_string_id"], REVIVAL_END_TEXT);
    assert_eq!(revival["rewards"][0]["coins"], 0);
    assert_eq!(revival["rewards"][0]["job_xp"]["11"], REVIVAL_XP);

    let house = records
        .iter()
        .find(|record| record["id"].as_u64() == Some(u64::from(HOUSE_CALL)))
        .unwrap();
    assert_eq!(house["title_string_id"].as_u64(), Some(22_989));
    assert_eq!(
        house["giver_npc_id"].as_u64(),
        Some(NAIA),
        "House Call's giver is Nurse Naia, not the unspawned 9000000419"
    );
    assert_eq!(house["members_only"], true);
    assert_eq!(house["prerequisite_quest_ids"], serde_json::json!([REVIVAL]));
    let goals = house["objectives"].as_array().unwrap();
    assert_eq!(goals.len(), 3);
    for (goal, target) in goals.iter().zip([GORDON, GREYLI, GORDON]) {
        assert_eq!(goal["kind"], "talk_to_npc");
        assert_eq!(goal["npc_id"], target);
    }
    assert_eq!(house["rewards"][0]["coins"], HOUSE_COINS);
    assert_eq!(house["rewards"][0]["job_xp"]["11"], HOUSE_XP);

    let vitamins = records
        .iter()
        .find(|record| record["id"].as_u64() == Some(u64::from(VITAMINS)))
        .unwrap();
    assert_eq!(vitamins["title_string_id"].as_u64(), Some(23_019));
    assert_eq!(vitamins["giver_npc_id"].as_u64(), Some(GORDON));
    assert_eq!(
        vitamins["prerequisite_quest_ids"],
        serde_json::json!([HOUSE_CALL])
    );
    assert_eq!(vitamins["objectives"][0]["npc_id"].as_u64(), Some(GREYLI));
    assert_eq!(
        vitamins["rewards"][0]["coins"].as_u64(),
        Some(u64::from(VITAMIN_COINS))
    );
    assert_eq!(
        vitamins["rewards"][0]["job_xp"]["11"].as_u64(),
        Some(u64::from(VITAMIN_XP))
    );

    // The exam has no intro; its offer uses the description instead.
    assert_eq!(
        exam["end_text_string_id"].as_u64(),
        Some(u64::from(EXAM_END_TEXT))
    );
    assert_eq!(
        house["end_text_string_id"].as_u64(),
        Some(u64::from(HOUSE_END_TEXT))
    );
    // A23 (L1190): Vitamins now says the stock turn-in line 416261 (R).
    assert_eq!(vitamins["end_text_string_id"].as_u64(), Some(416_261));
    assert!(exam.get("intro_text_string_id").is_none());
    assert_eq!(house["intro_text_string_id"].as_u64(), Some(24_853));
    assert_eq!(vitamins["intro_text_string_id"].as_u64(), Some(24_855));

    // T278: the pick-up trip is a server-side position check at Sunflower's row,
    // followed by the recovered hand-off to Nurse Naia. No gather/collect goal is
    // authored because harvesting is Chef-only and a Medic cannot perform it.
    let pills = records
        .iter()
        .find(|record| record["id"].as_u64() == Some(u64::from(PILLS)))
        .unwrap();
    assert_eq!(
        pills["title_string_id"].as_u64(),
        Some(u64::from(PILL_TITLE))
    );
    assert_eq!(pills["giver_npc_id"].as_u64(), Some(GORDON));
    assert_eq!(pills["job"].as_i64(), Some(i64::from(MEDIC)));
    assert!(
        pills.get("min_level").is_none(),
        "Palatable Pills has no level gate"
    );
    assert_eq!(
        pills["prerequisite_quest_ids"],
        serde_json::json!([HOUSE_CALL])
    );
    let pills_goals = pills["objectives"].as_array().unwrap();
    assert_eq!(pills_goals.len(), 2);
    assert_eq!(pills_goals[0]["kind"], "visit_position");
    assert_eq!(pills_goals[0]["zone_id"].as_u64(), Some(0));
    assert_eq!(pills_goals[0]["radius"].as_f64(), Some(8.0));
    assert_eq!(
        serde_json::from_value::<[f32; 3]>(pills_goals[0]["position"].clone()).unwrap(),
        content_position("sanctuary.json", SUNFLOWER),
        "the visit must use Sunflower's actual NPC row position, not a guessed centroid"
    );
    assert_eq!(pills_goals[1]["kind"], "talk_to_npc");
    assert_eq!(pills_goals[1]["npc_id"].as_u64(), Some(NAIA));
    assert!(
        pills_goals.iter().all(|goal| !matches!(
            goal["kind"].as_str(),
            Some("gather_resource" | "collect_item")
        )),
        "a Medic cannot harvest; the literal collection stays an explicit visit abstraction"
    );
    assert_eq!(
        pills["rewards"][0]["coins"].as_u64(),
        Some(u64::from(PILL_COINS))
    );
    assert_eq!(
        pills["rewards"][0]["job_xp"]["11"].as_u64(),
        Some(u64::from(PILL_XP))
    );
    assert_eq!(
        pills["intro_text_string_id"].as_u64(),
        Some(u64::from(PILL_INTRO_TEXT))
    );
    assert_eq!(
        pills["description_string_id"].as_u64(),
        Some(u64::from(PILL_DESCRIPTION))
    );
    assert_eq!(
        pills["end_text_string_id"].as_u64(),
        Some(u64::from(PILL_END_TEXT))
    );

    // T278: the level-five record is a real Medic rank-5 offer gate, not a client
    // claim; its only step is the recovered report back to Gordon.
    let level_five = records
        .iter()
        .find(|record| record["id"].as_u64() == Some(u64::from(LEVEL_FIVE)))
        .unwrap();
    assert_eq!(
        level_five["title_string_id"].as_u64(),
        Some(u64::from(LEVEL_TITLE))
    );
    assert_eq!(level_five["giver_npc_id"].as_u64(), Some(GORDON));
    assert_eq!(level_five["job"].as_i64(), Some(i64::from(MEDIC)));
    assert_eq!(level_five["min_level"].as_u64(), Some(5));
    assert_eq!(
        level_five["prerequisite_quest_ids"],
        serde_json::json!([PILLS, VITAMINS])
    );
    let level_goals = level_five["objectives"].as_array().unwrap();
    assert_eq!(level_goals.len(), 1);
    assert_eq!(level_goals[0]["kind"], "talk_to_npc");
    assert_eq!(level_goals[0]["npc_id"].as_u64(), Some(GORDON));
    assert_eq!(
        level_five["rewards"][0]["coins"].as_u64(),
        Some(u64::from(LEVEL_COINS))
    );
    assert_eq!(
        level_five["rewards"][0]["job_xp"]["11"].as_u64(),
        Some(u64::from(LEVEL_XP))
    );
    assert_eq!(
        level_five["intro_text_string_id"].as_u64(),
        Some(u64::from(LEVEL_INTRO_TEXT))
    );
    assert_eq!(
        level_five["description_string_id"].as_u64(),
        Some(u64::from(LEVEL_DESCRIPTION))
    );
    assert_eq!(
        level_five["end_text_string_id"].as_u64(),
        Some(u64::from(LEVEL_END_TEXT))
    );

    // The repeatable contract and the unimplemented chapters stay closed.
    for record in records {
        let id = record["id"].as_u64().unwrap();
        // T743 enables Callahan's Seaside level-20 gate (3090027); its own suite covers it.
        // T542 enables the Jobs-window Become a Medic (3090034).
        // Callahan's school runs from No Pain, No Gain through Paying Your Student Debts.
        // The chain from Surgical Precision reaches Beth's Tasks through Clover's level gate.
        if id >= 3_090_007
            && !(u64::from(SURGICAL_PRECISION)..=u64::from(LAST_LIVE_AFTER_SURGICAL)).contains(&id)
            && id != u64::from(LEVEL_TWENTY)
            && id != u64::from(BECOME_A_MEDIC)
            && !PATROL_CHAPTERS.contains(&id)
            && !AFTER_LEVEL_TWENTY.contains(&id)
        {
            assert_eq!(
                record["enabled"].as_bool(),
                Some(false),
                "quest {id} must stay disabled"
            );
        }
    }

    // Naia's trainer row teaches profile 11 through the ordinary menu.
    let trainers = read_json(&content_dir().join("job_trainers.json"));
    assert!(
        trainers["trainers"].as_array().unwrap().iter().any(|row| {
            row["npc"].as_u64() == Some(NAIA)
                && row["profile"].as_i64() == Some(i64::from(MEDIC))
                && row["label_string_id"].as_u64() == Some(u64::from(LEARN_LABEL))
        }),
        "Naia's trainer row drives the Learn menu option"
    );
}
