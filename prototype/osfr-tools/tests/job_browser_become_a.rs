//! T542: each trained job's original Become-a quest now exists as one enabled regional
//! quest, mapped from the 147/1 Jobs-window row so the client's Start quest (49/15) works.
//!
//! Data-only slice. The shipped `job_browser.json` maps every row's original quest id to a
//! regional record; the trainer in `job_trainers.json` is the giver, the one talk target and
//! the turn-in (the original was started from the Jobs window, and the 49/15 offer path needs
//! a giver: `gameplay/npc_quests.rs::register_breadcrumb_quests`). A finished quest pays its
//! listed coins (none for Archer, six for Miner; W110 five-coin fallback where unknown)
//! and no job XP, so a locked profile can never refuse the turn-in
//! (`tests/quest_job_xp.rs::locked_profile_turnin_is_refused_cleanly`).
//!
//! Every request here runs the production path in `tests/support/npc_quest_chain.rs`: the
//! 49/15 breadcrumb start (`quest_journal`), the 49/1 offer decoded with the production
//! reader, 49/2 accept, the Talk that credits the step and holds the 49/13, the 26/6 that
//! releases it, and the 49/14 turn-in. Rows are read only through the shipped records
//! (`tests/support/quest_records.rs`) and `data/content`.
//!
//! Client readers (2014 client, no new wire): the 147/1 ActivityProfileList reader
//! `0x00be6f20` (Jobs window sender `0x00c18aa0`) builds the row whose QuestId is the
//! original id; 49/15 `QuestStartBreadcrumbPacket` writer `0x00a91730`; 49/1
//! `QuestInfoPacket` `0x00c7b7a0`; 49/13 `QuestEndPacket::ReadFields` `0x00c7b990`.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;

#[path = "support/quest_records.rs"]
mod quest_records;

use npc_quest_chain::{
    ADVENTURER, CHARACTER, Fixture, ZoneQuest, ZoneQuests, accept, breadcrumb_start, coins,
    content_dir, counts, interact, menu_option, npc_select, pending_offer, pending_turnin,
    profile_xp, quest_status, read_json, saved, send, zone_player,
};
use osfr_tools::{
    chat,
    gameplay::Gameplay,
    npc_interaction::decode_quest_offer_49_1,
    quest_engine::{CharacterEligibility, QuestEngine, QuestStatus},
    quest_journal::BREADCRUMB_REFUSED,
};
use quest_records::{RawQuest, read_quests, shipped_quest};
use serde_json::Value;
use std::collections::BTreeMap;

/// One mapped Jobs-window row: profile, original id, regional Become-a record, the
/// trainer the regional quest names (`job_trainers.json`) and the coins its turn-in pays.
struct Mapped {
    profile: i32,
    original: i32,
    regional: u32,
    trainer: u64,
    coins: u32,
}

/// The W110 five-coin fallback every row paid until a wiki reward cell was found.
const FALLBACK_COINS: u32 = 5;

/// The rows in `job_browser.json` order.
const MAPPED: [Mapped; 13] = [
    Mapped {
        profile: 137,
        original: 1968,
        regional: 3_070_001,
        trainer: 9_000_000_181,
        coins: FALLBACK_COINS,
    },
    Mapped {
        profile: 52,
        original: 1965,
        regional: 3_140_001,
        trainer: 9_000_000_140,
        coins: FALLBACK_COINS,
    },
    Mapped {
        profile: 49,
        original: 1960,
        regional: 3_060_047,
        trainer: 9_000_000_391,
        coins: FALLBACK_COINS,
    },
    Mapped {
        profile: 48,
        original: 1961,
        regional: 3_080_050,
        trainer: 9_000_000_039,
        coins: FALLBACK_COINS,
    },
    Mapped {
        profile: 45,
        original: 1978,
        regional: 3_050_034,
        trainer: 9_000_000_467,
        coins: FALLBACK_COINS,
    },
    Mapped {
        profile: 35,
        original: 1952,
        regional: 3_010_035,
        trainer: 9_000_000_387,
        coins: 0,
    },
    Mapped {
        profile: 32,
        original: 1966,
        regional: 3_150_025,
        trainer: 9_000_000_076,
        coins: FALLBACK_COINS,
    },
    // Become a Miner: the wiki's reward cell is 6 coins.
    Mapped {
        profile: 14,
        original: 1979,
        regional: 3_100_001,
        trainer: 9_000_000_405,
        coins: 6,
    },
    Mapped {
        profile: 12,
        original: 1967,
        regional: 3_160_035,
        trainer: 9_000_000_324,
        coins: FALLBACK_COINS,
    },
    Mapped {
        profile: 11,
        original: 1962,
        regional: 3_090_034,
        trainer: 9_000_000_161,
        coins: FALLBACK_COINS,
    },
    Mapped {
        profile: 4,
        original: 1964,
        regional: 3_130_001,
        trainer: 9_000_000_086,
        coins: FALLBACK_COINS,
    },
    Mapped {
        profile: 2,
        original: 1963,
        regional: 3_110_026,
        trainer: 9_000_000_223,
        coins: FALLBACK_COINS,
    },
    Mapped {
        profile: 13,
        original: 63190,
        regional: 3_190_001,
        trainer: 9_500_000_864,
        coins: FALLBACK_COINS,
    },
];

/// The Fisherman row: the walk this suite drives end to end.
const FISHERMAN: usize = 0;

/// Every trainer row these tests click, and where it lives. Every trainer spawns as its own
/// content key (nine `legacy_data` rows; Dewey's and Landon's `npc_spawns_extra` rows use the
/// same guid), so the client's clicked actor is the content id.
const MAP: ZoneQuests = ZoneQuests {
    default_file: "stillwater_crossing.json",
    files: &[
        (9_000_000_181, "stillwater_crossing.json"),
        (9_000_000_140, "snowhill.json"),
        (9_000_000_391, "wilds.json"),
        (9_500_000_911, "wilds.json"),
        (9_000_000_039, "briarwood.json"),
        (9_000_000_467, "sanctuary.json"),
        (9_000_000_387, "greenwood_forest.json"),
        (9_000_000_076, "snowhill.json"),
        (9_000_000_405, "greenwood_forest.json"),
        (9_000_000_324, "wilds.json"),
        (9_000_000_161, "sanctuary.json"),
        (9_000_000_086, "sanctuary.json"),
        (9_000_000_223, "lakeshore.json"),
        (9_500_000_864, "sunstone_valley.json"),
    ],
    runtime: &[],
};

const OTHER: u64 = CHARACTER + 1;

fn eligibility() -> CharacterEligibility {
    CharacterEligibility {
        player_level: 20,
        job_levels: BTreeMap::new(),
        member: true,
        nonmember_quest_limit: 20,
        member_quest_limit: 20,
    }
}

/// The record as the shared harness walks it: giver, turn-in and the one talk target are the
/// trainer; the card ids and the payout come from the shipped record.
fn quest(mapped: &Mapped) -> ZoneQuest {
    let shipped = shipped_quest(mapped.regional);
    ZoneQuest::from_record(shipped, mapped.trainer, mapped.trainer, ADVENTURER)
}

/// The 49/15 Start quest for `mapped`, then the 49/2 accept.
fn start(fixture: &Fixture, mapped: &Mapped) -> Gameplay {
    let mut game = zone_player(fixture, CHARACTER, ADVENTURER);
    let trainer = MAP.at(CHARACTER, mapped.trainer);
    let started = send(
        &mut game,
        &trainer,
        &breadcrumb_start(mapped.original),
        1_000,
    );
    assert!(
        started.changed,
        "quest {}: the 49/15 must offer",
        mapped.regional
    );
    let offers: Vec<Vec<u8>> = started
        .replies
        .iter()
        .filter(|packet| packet.starts_with(&[49, 0, 1, 0]))
        .cloned()
        .collect();
    assert_eq!(
        offers.len(),
        1,
        "quest {}: one 49/1 for the mapped id",
        mapped.regional
    );
    let offer = decode_quest_offer_49_1(&offers[0]).expect("the 49/1 decodes");
    assert_eq!(offer.quest_id, mapped.regional);
    assert_eq!(
        offer.name_string_id,
        u32::try_from(shipped_quest(mapped.regional).title_string_id).expect("title id fits u32"),
        "quest {}: the 49/1 title is the record's",
        mapped.regional
    );
    assert_eq!(pending_offer(&game), Some(mapped.regional));
    accept(&mut game, &trainer, mapped.regional, 1_010);
    game
}

#[test]
fn start_quest_offers_and_completes_become_a() {
    let fixture = Fixture::minimal(CHARACTER);
    for mapped in MAPPED.iter().filter(|m| matches!(m.profile, 35 | 137)) {
        let mut game = start(&fixture, mapped);
        let quest = quest(mapped);
        assert_eq!(quest_status(&game, mapped.regional), QuestStatus::Active);

        // Walk to the trainer and talk: the step completes, the held 49/13 shows the row's coin
        // bundle and the 49/14 turn-in pays it once, with no job XP.
        let xp_before = profile_xp(&game, ADVENTURER);
        let coins_before = coins(&game);
        let mut now = 2_000;
        MAP.turn_in(&mut game, CHARACTER, &quest, ADVENTURER, &mut now);
        assert_eq!(coins(&game), coins_before + mapped.coins, "the row's coins");
        assert_eq!(profile_xp(&game, ADVENTURER), xp_before, "no job XP");
        assert_eq!(quest_status(&game, mapped.regional), QuestStatus::Completed);
        assert_eq!(pending_offer(&game), None);
        assert_eq!(pending_turnin(&game), None);
    }
}

#[test]
fn druid_referral_grants_a_wearable_job_and_keeps_it_across_relogin() {
    use npc_quest_chain::{finish_quest, release_end_screen, select_job, talk};
    let fixture = Fixture::minimal(CHARACTER);
    for file in ["profiles.json", "item-table.json", "item-table-supplement.json", "job_xp_curve.json"] {
        std::fs::copy(content_dir().with_file_name("release").join(file), fixture.path().join(file)).unwrap();
    }
    let druid = MAPPED.iter().find(|m| m.profile == 13).unwrap();
    let here = MAP.at(CHARACTER, druid.trainer);
    let mut game = start(&fixture, druid);
    assert!(!game.state().profiles.unwrap().unlocked.contains(&13));
    talk(&mut game, &here, druid.trainer, 2_000);
    release_end_screen(&mut game, &here, druid.regional, druid.trainer, quest(druid).end_text, 2_002);
    let paid = finish_quest(&mut game, &here, druid.regional, ADVENTURER, druid.coins, 0, 2_004);
    assert!(paid.replies.iter().any(|p| p.starts_with(&[38, 0, 15, 0])));
    send(&mut game, &here, &select_job(13), 3_000);
    let resumed = fixture.reload_serialized(&game);
    assert_eq!(resumed.state().profiles.unwrap().active, 13);
    assert_eq!(resumed.state().inventory, game.state().inventory);
}

#[test]
fn wizard_turnin_teaches_once_and_repairs_a_paid_referral_without_repaying_it() {
    use npc_quest_chain::{finish_quest, quest_end_reply, release_end_screen, talk};
    let fixture = Fixture::minimal(CHARACTER);
    let release = content_dir().with_file_name("release");
    for file in ["profiles.json", "item-table.json", "job_xp_curve.json"] {
        std::fs::copy(release.join(file), fixture.path().join(file)).unwrap();
    }
    let wizard = MAPPED.iter().find(|m| m.profile == 12).unwrap();
    let here = MAP.at(CHARACTER, wizard.trainer);
    let medic = osfr_tools::profiles::load_curves(fixture.path()).unwrap()[&11].xp_for(5);
    let mut state = start(&fixture, wizard).state();
    let profiles = state.profiles.as_mut().unwrap();
    profiles.unlocked.insert(11);
    profiles.experience.insert(11, medic);
    let mut game = fixture.game(Some(state));
    talk(&mut game, &here, wizard.trainer, 2_000);
    release_end_screen(&mut game, &here, wizard.regional, wizard.trainer, quest(wizard).end_text, 2_002);
    assert!(!game.state().profiles.unwrap().unlocked.contains(&12));
    let paid = finish_quest(&mut game, &here, wizard.regional, ADVENTURER, wizard.coins, 0, 2_004);
    assert!(paid.replies.iter().any(|p| p.starts_with(&[38, 0, 15, 0])));
    let learned = game.state().profiles.unwrap();
    assert!(learned.unlocked.contains(&12));
    assert_eq!(learned.active, ADVENTURER);
    let before = saved(&game);
    send(&mut game, &here, &quest_end_reply(wizard.regional), 2_006);
    assert_eq!(saved(&game), before);
    let mut reloaded = fixture.reload_serialized(&game);
    assert_eq!(reloaded.state().inventory, game.state().inventory);
    send(&mut reloaded, &here, &[26, 0, 13, 0, 12, 0, 0, 0], 3_000);
    assert_eq!(reloaded.state().profiles.unwrap().active, 12, "wearable Wizard kit");

    // A pre-fix save has the completed quest and the coins, but no kit or Wizard profile.
    let mut old = start(&fixture, wizard);
    MAP.turn_in(&mut old, CHARACTER, &quest(wizard), ADVENTURER, &mut 2_000);
    assert!(!old.state().profiles.unwrap().unlocked.contains(&12));
    let mut state = old.state();
    let profiles = state.profiles.as_mut().unwrap();
    profiles.unlocked.insert(11);
    profiles.experience.insert(11, medic);
    let repaired = fixture.game(Some(state));
    assert!(repaired.state().profiles.unwrap().unlocked.contains(&12));
    assert_eq!(coins(&repaired), coins(&old));
    assert_eq!(repaired.state().inventory, game.state().inventory);
}

#[test]
fn wizard_referral_waits_for_medic_rank_and_explains_the_missing_requirement() {
    use npc_quest_chain::{finish_quest, realm_level, release_end_screen, talk};
    let fixture = Fixture::minimal(CHARACTER);
    let wizard = MAPPED.iter().find(|m| m.profile == 12).unwrap();
    let here = MAP.at(CHARACTER, wizard.trainer);
    let mut state = start(&fixture, wizard).state();
    npc_quest_chain::seed_active_profile(&mut state, 11, &[]);
    let mut game = fixture.game(Some(state));
    realm_level(&mut game, &here, 4, 1_500);
    talk(&mut game, &here, wizard.trainer, 2_000);
    release_end_screen(&mut game, &here, wizard.regional, wizard.trainer, quest(wizard).end_text, 2_002);
    let paid = finish_quest(&mut game, &here, wizard.regional, 11, wizard.coins, 0, 2_004);
    assert!(paid.replies.contains(&chat::system(
        "Wizard will unlock automatically when you reach level 5 as a Medic."
    )));
    let mut resumed = fixture.reload_serialized(&game);
    assert!(!resumed.state().profiles.unwrap().unlocked.contains(&12));
    let level = realm_level(&mut resumed, &here, 5, 3_000);
    assert!(level.replies.iter().any(|p| p.starts_with(&[38, 0, 15, 0])));
    assert!(resumed.state().profiles.unwrap().unlocked.contains(&12));
    assert_eq!(coins(&resumed), coins(&game));
}

#[test]
fn each_mapped_row_reaches_an_enabled_quest() {
    let root = content_dir();
    let engine = QuestEngine::from_split_content(&root, CHARACTER, eligibility(), None)
        .expect("the shipped split catalogue loads");
    let browser = read_json(&root.join("job_browser.json"));
    let trainers = read_json(&root.join("job_trainers.json"));
    // The first row of a job is its original trainer: later rows are extra trainers (T893).
    let mut trainer_by_profile: BTreeMap<i64, u64> = BTreeMap::new();
    for row in trainers["trainers"]
        .as_array()
        .expect("job_trainers.json trainers")
    {
        if let (Some(profile), Some(npc)) = (row["profile"].as_i64(), row["npc"].as_u64()) {
            trainer_by_profile.entry(profile).or_insert(npc);
        }
    }
    let records: BTreeMap<u32, RawQuest> = read_quests(&root)
        .into_iter()
        .map(|row| (row.id, row))
        .collect();
    let mut mapped = 0usize;
    for row in browser["records"]
        .as_array()
        .expect("job_browser.json records")
    {
        let profile = row["profile_id"].as_i64().expect("a profile id");
        let trainer = *trainer_by_profile.get(&profile).unwrap_or_else(|| {
            panic!("profile {profile}: the Jobs window row has no job_trainers.json trainer")
        });
        let regional = u32::try_from(row["regional_quest_id"].as_u64().unwrap_or_else(|| {
            panic!("profile {profile}: the Jobs window row maps no regional quest")
        }))
        .expect("a u32 quest id");
        assert!(
            engine.is_enabled(regional),
            "profile {profile}: quest {regional} is not offered by the engine"
        );
        assert_eq!(
            engine.giver_npc_id(regional),
            Some(trainer),
            "profile {profile}: quest {regional} giver"
        );
        assert_eq!(
            engine.turnin_npc_id(regional),
            Some(trainer),
            "profile {profile}: quest {regional} turn-in"
        );
        let shipped = records
            .get(&regional)
            .unwrap_or_else(|| panic!("profile {profile}: quest {regional} has no shipped record"));
        assert_eq!(shipped.giver_npc_id, trainer);
        assert!(shipped.enabled, "quest {regional} is enabled");
        assert!(
            shipped.prerequisite_quest_ids.is_empty(),
            "quest {regional}: no prerequisite"
        );
        assert_eq!(shipped.job, None, "quest {regional}: no job gate");
        assert_eq!(shipped.min_level, None, "quest {regional}: no level gate");
        assert_eq!(
            shipped.objectives.len(),
            1,
            "quest {regional}: one objective"
        );
        let goal = &shipped.objectives[0];
        let alternatives: &[u64] = match profile {
            45 => &[9_000_000_019, 9_000_000_103],
            48 => &[9_500_000_911],
            14 => &[9_000_000_217],
            _ => &[],
        };
        if !alternatives.is_empty() {
            assert_eq!(goal["kind"], "any_of");
            assert_eq!(goal["count"], 1);
            let targets: Vec<_> = goal["alternatives"].as_array().unwrap().iter().map(|leaf| {
                assert_eq!(leaf["kind"], "talk_to_npc");
                leaf["npc_id"].as_u64().unwrap()
            }).collect();
            assert_eq!(targets[0], trainer);
            assert_eq!(&targets[1..], alternatives);
        } else {
            assert_eq!(goal["kind"], Value::from("talk_to_npc"));
            assert_eq!(goal["npc_id"].as_u64(), Some(trainer));
        }
        assert!(
            shipped.objectives[0].get("dialogue_string_id").is_none(),
            "quest {regional}: no dialogue line"
        );
        let expected = MAPPED
            .iter()
            .find(|row| row.regional == regional)
            .unwrap_or_else(|| panic!("quest {regional}: not a row this suite maps"));
        let (rewards, xp) = shipped.reward_totals(profile as i32);
        assert_eq!(rewards, expected.coins, "quest {regional}: its own coin reward");
        assert_eq!(xp, 0, "quest {regional}: no job XP");
        assert!(
            shipped
                .rewards
                .iter()
                .all(|row| row["job_xp"].as_object().is_some_and(|map| map.is_empty()))
        );
        mapped += 1;
    }
    assert_eq!(mapped, MAPPED.len(), "one enabled Become-a quest per row");
    // Every row this suite walks is the mapping the shipped table carries.
    for expected in &MAPPED {
        let row = records
            .get(&expected.regional)
            .unwrap_or_else(|| panic!("quest {} has no record", expected.regional));
        assert_eq!(
            row.giver_npc_id, expected.trainer,
            "profile {}",
            expected.profile
        );
        let goal = &row.objectives[0];
        let primary = goal.get("npc_id").unwrap_or_else(|| &goal["alternatives"][0]["npc_id"]);
        assert_eq!(primary.as_u64(), Some(expected.trainer));
    }
}

#[test]
fn the_named_alternate_trainers_open_the_hand_in_without_unlocking_the_job() {
    use npc_quest_chain::{character_at_for, content_position, talk};
    let fixture = Fixture::minimal(CHARACTER);
    for (profile, npc, file) in [
        (45, 9_000_000_019, "highroad_junction.json"),
        (48, 9_500_000_911, "wilds.json"),
        (14, 9_000_000_217, "snowhill.json"),
    ] {
        let mapped = MAPPED.iter().find(|row| row.profile == profile).unwrap();
        let mut game = start(&fixture, mapped);
        let here = character_at_for(CHARACTER, 0, content_position(file, npc));
        talk(&mut game, &here, npc, 2_000);
        assert_eq!(counts(&game, mapped.regional), [1]);
        assert_eq!(pending_turnin(&game), Some(mapped.regional));
        let state = game.state();
        assert_eq!(state.npc_quests.unwrap().pending_turnin_actor, Some(npc));
        assert!(!state.profiles.unwrap().unlocked.contains(&profile));
    }
}

#[test]
fn completed_become_a_is_refused_again() {
    let fixture = Fixture::minimal(CHARACTER);
    let mapped = &MAPPED[FISHERMAN];
    let mut game = start(&fixture, mapped);
    let quest = quest(mapped);
    let mut now = 3_000;
    MAP.turn_in(&mut game, CHARACTER, &quest, ADVENTURER, &mut now);
    assert_eq!(quest_status(&game, mapped.regional), QuestStatus::Completed);

    // A second Start quest for the same original id: the refusal line, no state at all.
    let trainer = MAP.at(CHARACTER, mapped.trainer);
    let before = saved(&game);
    let refused = send(
        &mut game,
        &trainer,
        &breadcrumb_start(mapped.original),
        now + 10,
    );
    assert!(!refused.changed, "a completed quest was started again");
    assert_eq!(refused.replies, vec![chat::system(BREADCRUMB_REFUSED)]);
    assert_eq!(saved(&game), before, "the refused 49/15 changed the save");
    assert_eq!(pending_offer(&game), None);
    assert_eq!(quest_status(&game, mapped.regional), QuestStatus::Completed);
}

#[test]
fn the_trainer_still_teaches_the_job() {
    // Fisherman still has a separate trainer choice.
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let mapped = &MAPPED[FISHERMAN];
    assert!(
        !game
            .state()
            .profiles
            .as_ref()
            .expect("the fixture has profiles")
            .unlocked
            .contains(&mapped.profile),
        "the fixture starts without Fisherman"
    );
    let trainer = MAP.at(CHARACTER, mapped.trainer);
    let menu = interact(&mut game, &trainer, mapped.trainer, 4_000);
    // `job_trainers.json` label for Reed's row: the same client id as the quest title.
    let learn = menu_option(&menu, 412_490);
    let learned = send(
        &mut game,
        &trainer,
        &npc_select(mapped.trainer, learn),
        4_001,
    );
    assert!(
        learned.changed,
        "the trainer's Become a Fisherman must commit"
    );
    assert!(
        game.state()
            .profiles
            .as_ref()
            .expect("the fixture has profiles")
            .unlocked
            .contains(&mapped.profile),
        "the trainer menu unlocked Fisherman"
    );
    // Learning directly neither grants the referral's payout nor leaves it available.
    let before = saved(&game);
    let replay = send(&mut game, &trainer, &breadcrumb_start(mapped.original), 4_002);
    assert_eq!(replay.replies, vec![chat::system(BREADCRUMB_REFUSED)]);
    assert!(!replay.changed);
    assert_eq!(saved(&game), before);
    assert!(
        !game
            .state()
            .npc_quests
            .as_ref()
            .expect("the fixture bound the quest catalogue")
            .quests
            .contains_key(&mapped.regional),
        "the trainer menu must not start the Become-a quest"
    );
}

const CREW: u32 = 3_000_059;
const JOHNNY: u64 = 9_500_000_911;
const JACK: u64 = 9_000_000_391;
const CALE: u64 = 9_000_000_039;

#[test]
fn call_the_crew_bare_talk_credits_both_without_teaching_either_job() {
    use npc_quest_chain::{objective_activated, objective_complete, seed_quest, talk};
    use osfr_tools::npc_interaction::decode_dialogue_26_3;

    let fixture = Fixture::minimal(CHARACTER);
    let mut state = zone_player(&fixture, CHARACTER, ADVENTURER).state();
    seed_quest(&mut state, CREW, QuestStatus::Active, &[1, 0, 0, 0]);
    let mut game = fixture.game(Some(state));
    let owned = game.state().profiles.unwrap().unlocked;
    assert!(!owned.contains(&48) && !owned.contains(&49));

    for (npc, goal, now) in [(JACK, 3, 2000), (JOHNNY, 2, 3000)] {
        let visit = talk(&mut game, &MAP.at(CHARACTER, npc), npc, now);
        assert!(objective_complete(&visit, CREW, goal));
        assert_eq!(objective_activated(&visit, CREW, 4), npc == JOHNNY);
        for packet in visit.replies.iter().filter(|p| p.starts_with(&[26, 0, 3, 0])) {
            let body = decode_dialogue_26_3(packet).unwrap().initial_dwords[0];
            assert!(!matches!(body, 100870 | 20125), "Talk must not claim a lesson");
        }
        assert_eq!(game.state().profiles.unwrap().unlocked, owned);
    }
    assert_eq!(counts(&game, CREW), [1, 1, 1, 0]);
    assert_eq!(pending_turnin(&game), None);
}

#[test]
fn call_the_crew_wrong_profile_at_the_named_speaker_does_not_credit_a_lesson() {
    let fixture = Fixture::minimal(CHARACTER);
    // In this private catalogue Johnny's objective requires the other job.
    // His real Kart Driver lesson still works, but it cannot stand in for that job.
    fixture.patch_quest("adventurer.json", CREW, |record| {
        record["objectives"][1]["learn_profile"] = Value::from(49);
    });
    let mut state = zone_player(&fixture, CHARACTER, ADVENTURER).state();
    npc_quest_chain::seed_quest(&mut state, CREW, QuestStatus::Active, &[1, 0, 0, 0]);
    let mut game = fixture.game(Some(state));
    let here = MAP.at(CHARACTER, JOHNNY);
    let menu = interact(&mut game, &here, JOHNNY, 2000);
    let learn = menu_option(&menu, 407752);
    let learned = send(&mut game, &here, &npc_select(JOHNNY, learn), 2001);
    assert!(game.state().profiles.unwrap().unlocked.contains(&48));
    assert_eq!(counts(&game, CREW), [1, 0, 0, 0]);
    assert!(!learned.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])));
}

#[test]
fn call_the_crew_invalid_lesson_bindings_are_rejected() {
    let fixture = Fixture::minimal(CHARACTER);
    let catalogue = fixture.quest_catalogue();
    for (field, value) in [
        ("learn_profile", Value::from(999_999)),
        ("lines", serde_json::json!([])),
        ("lines", serde_json::json!([{"text_id": 100870}])),
        ("complete_after_dialogue", Value::Bool(true)),
    ] {
        let original = fixture.patch_quest("adventurer.json", CREW, |record| {
            record["objectives"][1][field] = value;
        });
        let error = QuestEngine::from_split_content(&catalogue, CHARACTER, eligibility(), None)
            .err().expect("invalid lesson must not bind");
        assert!(error.to_string().contains("learn_profile"), "{error}");
        std::fs::write(catalogue.join("quests/adventurer.json"), original).unwrap();
    }
}

#[test]
fn call_the_crew_named_lessons_credit_both_visits_and_open_ricky() {
    use npc_quest_chain::{dialogue_line, objective_activated, objective_complete, seed_quest};

    let fixture = Fixture::minimal(CHARACTER);
    let mut state = zone_player(&fixture, CHARACTER, ADVENTURER).state();
    seed_quest(&mut state, CREW, QuestStatus::Active, &[1, 0]);
    let mut game = fixture.game(Some(state));
    for (npc, profile, label, goal, lesson, now) in [
        (JOHNNY, 48, 407752, 2, 100870, 2000),
        (JACK, 49, 412342, 3, 20125, 3000),
    ] {
        let here = MAP.at(CHARACTER, npc);
        let menu = interact(&mut game, &here, npc, now);
        let learn = menu_option(&menu, label);
        let learned = send(&mut game, &here, &npc_select(npc, learn), now + 1);
        assert!(game.state().profiles.unwrap().unlocked.contains(&profile));
        assert!(objective_complete(&learned, CREW, goal));
        assert_eq!(objective_activated(&learned, CREW, 4), npc == JACK);
        let (body, replies) = dialogue_line(&learned.replies);
        assert_eq!(body, lesson);
        let page = learned.replies.iter().find(|p| p.starts_with(&[26, 0, 3, 0])).unwrap();
        assert_eq!(&page[12..20], &npc.to_le_bytes(), "the clicked trainer speaks");
        if npc == JOHNNY {
            assert_eq!(replies[0][2], 1911);
            game = fixture.reload_serialized(&game);
            assert_eq!(counts(&game, CREW), [1, 1, 0, 0]);
        }
    }
    assert_eq!(counts(&game, CREW), [1, 1, 1, 0]);
    assert_eq!(pending_turnin(&game), None);
}

#[test]
fn call_the_crew_and_jobs_referrals_credit_only_their_own_trainers() {
    use npc_quest_chain::{find_menu_option, finish_quest, objective_complete, seed_quest, talk};

    let fixture = Fixture::minimal(CHARACTER);
    for (npc, profile, label, expected) in [
        (JOHNNY, 48, 407752, [1, 1, 0, 0]),
        (JACK, 49, 412342, [1, 0, 1, 0]),
        (CALE, 48, 407752, [1, 0, 0, 0]),
    ] {
        let referral = MAPPED.iter().find(|row| row.profile == profile).unwrap();
        let mut state = start(&fixture, referral).state();
        seed_quest(&mut state, CREW, QuestStatus::Active, &[1, 0, 0, 0]);
        let mut game = fixture.game(Some(state));
        let here = MAP.at(CHARACTER, npc);
        let menu = interact(&mut game, &here, npc, 2000);
        let learn = menu_option(&menu, label);
        let learned = send(&mut game, &here, &npc_select(npc, learn), 2001);
        assert!(game.state().profiles.unwrap().unlocked.contains(&profile));
        assert!(objective_complete(&learned, referral.regional, 1));
        assert_eq!(counts(&game, CREW), expected);
        assert!(!learned.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])));
        let card = learned.replies.iter().find(|p| p.starts_with(&[49, 0, 13, 0])).unwrap();
        assert_eq!(&card[6..14], &npc.to_le_bytes());
        assert_eq!(&card[14..18], &referral.regional.to_le_bytes());
        assert_eq!(pending_turnin(&game), Some(referral.regional));
        assert_eq!(game.state().npc_quests.unwrap().pending_turnin_actor, Some(npc));

        // Learn sends the Jobs end screen directly, not a second Talk dialogue.
        let card = quest(referral);
        finish_quest(&mut game, &here, card.id, ADVENTURER, card.coins, card.profile_xp, 3000);
        assert_eq!(counts(&game, CREW), expected);

        if npc == CALE {
            let johnny = MAP.at(CHARACTER, JOHNNY);
            let menu = interact(&mut game, &johnny, JOHNNY, 3100);
            assert_eq!(find_menu_option(&menu, label), None);
            assert_eq!(counts(&game, CREW), [1, 0, 0, 0]);
            let visit = talk(&mut game, &johnny, JOHNNY, 3110);
            assert!(objective_complete(&visit, CREW, 2));
        }
    }
}

#[test]
fn two_players_are_independent() {
    let first = Fixture::minimal(CHARACTER);
    let second = Fixture::minimal(OTHER);
    let mapped = &MAPPED[FISHERMAN];
    let quest = quest(mapped);

    let mut one = start(&first, mapped);
    let mut now = 5_000;
    MAP.turn_in(&mut one, CHARACTER, &quest, ADVENTURER, &mut now);
    assert_eq!(quest_status(&one, mapped.regional), QuestStatus::Completed);

    // The other character never saw the first one's start or completion.
    let mut two = zone_player(&second, OTHER, ADVENTURER);
    assert!(
        !two.state()
            .npc_quests
            .as_ref()
            .expect("the fixture bound the quest catalogue")
            .quests
            .contains_key(&mapped.regional)
    );
    let trainer = MAP.at(OTHER, mapped.trainer);
    let started = send(
        &mut two,
        &trainer,
        &breadcrumb_start(mapped.original),
        5_100,
    );
    assert!(started.changed, "the second player's 49/15 must offer");
    assert_eq!(pending_offer(&two), Some(mapped.regional));
    accept(&mut two, &trainer, mapped.regional, 5_110);
    assert_eq!(quest_status(&two, mapped.regional), QuestStatus::Active);
    assert_eq!(quest_status(&one, mapped.regional), QuestStatus::Completed);
}

#[test]
fn progress_survives_a_reconnect() {
    let fixture = Fixture::minimal(CHARACTER);
    let mapped = &MAPPED[FISHERMAN];
    let game = start(&fixture, mapped);
    let quest = quest(mapped);

    // Reconnect mid-quest: the accepted state and its empty counter reload as saved.
    let mut game = fixture.reload_serialized(&game);
    assert_eq!(quest_status(&game, mapped.regional), QuestStatus::Active);
    assert_eq!(counts(&game, mapped.regional), [0]);
    assert_eq!(coins(&game), 0);

    let mut now = 6_000;
    MAP.turn_in(&mut game, CHARACTER, &quest, ADVENTURER, &mut now);
    assert_eq!(coins(&game), mapped.coins);
    assert_eq!(quest_status(&game, mapped.regional), QuestStatus::Completed);

    // The completion is durable: another reconnect keeps it and pays nothing more.
    let game = fixture.reload_serialized(&game);
    assert_eq!(quest_status(&game, mapped.regional), QuestStatus::Completed);
    assert_eq!(coins(&game), mapped.coins);
}
