//! Blackspore rank gates: Silverray's Blacksmith (3020024) and Miner (3100023, R) require
//! level 20. Petra's Brawler (3030021) needs rank five and a visit to Fernando in either
//! order before the return to Petra. Chloe's Ninja trial requires her bags and a visit to Ree.
//!
//! Every test drives the production in-world router through `tests/support/npc_quest_chain.rs`:
//! the 26/8 -> 26/10 -> 26/6 offer (49/1, decoded with the production reader), the 49/2 accept,
//! the `job_level` goal (T361, completed by a real `realm level`), the Talk that holds the 49/13,
//! the 26/6 that releases it and the 49/14 turn-in. Cards, end texts, gates and payouts are read
//! from the shipped records through `ZoneQuest::from_record`; no reward is pinned here.
//!
//! Client readers (IDA, 2014 client; no new wire): 49/1 `0x00c7b7a0`, 49/2 `0x00a86400`,
//! 49/13 `QuestEndPacket::ReadFields` `0x00c7b990`, 49/14 `0x00a864c0`.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/quest_records.rs"]
mod quest_records;

use npc_quest_chain::{
    ADVENTURER, CHARACTER, Fixture, ZoneQuest, ZoneQuests, assert_no_offer,
    assert_packet_changes_nothing, coins, counts, objective_activated, objective_complete, offer,
    pending_turnin, profile_xp, quest_end_reply, quest_reply, quest_status, realm_level, talk,
    zone_player, zone_player_with_quests,
};
use osfr_tools::{gameplay::Gameplay, quest_engine::QuestStatus};
use quest_records::{RawQuest, as_u32, shipped_quest};

const SILVERRAY: u64 = 9_000_000_203;
const PETRA: u64 = 9_000_000_428;
const FERNANDO: u64 = 9_500_000_785;
const CHLOE: u64 = 9_000_000_047;
const BLACKSMITH: i32 = 16;
const MINER: i32 = 14;
const BRAWLER: i32 = 43;
const NINJA: i32 = 2;
const BLACKSMITH_20: u32 = 3_020_024;
const MINER_20: u32 = 3_100_023;
const BRAWLER_5: u32 = 3_030_021;
const NINJA_5: u32 = 3_110_007;
/// Quest, giver (also the hand-in) and the job whose active rank it gates.
const GATES: [(u32, u64, i32); 4] = [
    (BLACKSMITH_20, SILVERRAY, BLACKSMITH),
    (MINER_20, SILVERRAY, MINER),
    (BRAWLER_5, PETRA, BRAWLER),
    (NINJA_5, CHLOE, NINJA),
];
/// The same giver's first follow-up after the rank hand-in.
const FOLLOW_UPS: [(u32, u32); 4] = [
    (MINER_20, 3_100_024),
    (BRAWLER_5, 3_030_023),
    (NINJA_5, 3_110_009),
    (BLACKSMITH_20, 3_020_025),
];
/// Petra's `npc_spawns_extra.json` runtime guid is her content key.
const MAP: ZoneQuests = ZoneQuests {
    default_file: "blackspore_swamp.json",
    files: &[
        (9_000_000_180, "snowhill.json"),
        (FERNANDO, "stillwater_crossing.json"),
    ],
    runtime: &[],
};
const OTHER: u64 = CHARACTER + 1;

/// A player on `job` who finished the record's shipped prerequisites, so its offer gate is open.
fn player(fixture: &Fixture, guid: u64, job: i32, id: u32) -> Gameplay {
    let done: Vec<(u32, Vec<u32>)> = shipped_quest(id)
        .prerequisite_quest_ids
        .iter().copied()
        // Keep Chloe's unrelated Foul Foes off this rank-only menu.
        .chain((id == NINJA_5).then_some(3_958_618))
        .map(|pre| (pre, shipped_quest(pre).objectives.iter()
            .map(|goal| goal["count"].as_u64().unwrap_or(1) as u32).collect()))
        .collect();
    let done: Vec<(u32, &[u32])> = done.iter().map(|(id, n)| (*id, n.as_slice())).collect();
    zone_player_with_quests(fixture, guid, job, &[ADVENTURER], &done)
}

/// The rank the record's first goal asks for, from the data.
fn gate(record: &RawQuest) -> u32 {
    let goal = record.objectives.iter().find(|g| g["kind"] == "job_level").unwrap();
    let level = as_u32(&goal["level"]).unwrap();
    assert!((1..=20).contains(&level), "quest {}: rank gate", record.id);
    level
}

fn walk_record(id: u32, giver: u64, job: i32) -> ZoneQuest {
    let record = shipped_quest(id);
    assert_eq!(record.job, Some(job), "quest {id}: offered to its job only");
    assert!(record.enabled, "quest {id} ships enabled");
    let turnin = record.objectives.last().map_or(giver, |goal| {
        goal["npc_id"]
            .as_u64()
            .filter(|_| goal["kind"] == "talk_to_npc")
            .unwrap_or(giver)
    });
    let quest = ZoneQuest::from_record(record, giver, turnin, job);
    assert!(quest.coins > 0, "quest {id} pays a reward");
    quest
}

#[test]
fn donovan_requires_callies_referral_and_rumor_only_pays_after_the_full_round() {
    const CALLIE: u64 = 9_600_000_011;
    const DONOVAN: u64 = 9_500_000_019;
    const RUMOR: u64 = 9_500_000_061;
    let road = ZoneQuest::from_record(shipped_quest(3_952_076), CALLIE, DONOVAN, ADVENTURER);
    let money = ZoneQuest::from_record(shipped_quest(3_958_508), DONOVAN, RUMOR, ADVENTURER);
    let fixture = Fixture::new().with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let mut now = 1_000;
    let before = coins(&game);
    let donovan = MAP.at(CHARACTER, DONOVAN);
    assert_no_offer(&mut game, &donovan, DONOVAN, &mut now, "no referral");
    MAP.run(&mut game, CHARACTER, &road, ADVENTURER, &mut now);
    MAP.accept(&mut game, CHARACTER, &money, &mut now);
    // Rumor is both the first stop and the final hand-in. A second click
    // before visiting all six workers must not complete both steps.
    let mut expected = [0; 8];
    let workers = [
        RUMOR, 9_500_000_033, 9_500_000_079, 9_500_000_056,
        9_500_000_032, 9_500_000_024, 9_000_000_505,
    ];
    for (i, npc) in workers.into_iter().enumerate() {
        MAP.talk(&mut game, CHARACTER, npc, now);
        now += 10;
        expected[i] = 1;
        if i == 0 {
            MAP.talk(&mut game, CHARACTER, RUMOR, now);
            now += 10;
        }
        if i == 3 {
            // Virgil cannot skip the two merchants, even after a reconnect.
            MAP.talk(&mut game, CHARACTER, 9_000_000_505, now);
            now += 10;
            game = fixture.reload_serialized(&game);
        }
        assert_eq!(counts(&game, money.id), expected, "after {npc}");
        assert_eq!(pending_turnin(&game), None);
        assert_eq!(coins(&game), before + 30);
    }
    MAP.turn_in(&mut game, CHARACTER, &money, ADVENTURER, &mut now);
    let rumor = MAP.at(CHARACTER, RUMOR);
    assert_packet_changes_nothing(
        &mut game, &rumor, &quest_end_reply(money.id), now, "second Easy Money turn-in",
    );
    assert_eq!(coins(&game), before + 60);
}

#[test]
fn each_gate_is_offered_waits_for_the_rank_and_is_paid_once() {
    for (id, giver, job) in GATES {
        let fixture = Fixture::new();
        let mut game = player(&fixture, CHARACTER, job, id);
        let quest = walk_record(id, giver, job);
        let level = gate(shipped_quest(id));
        let (at_giver, at_turnin) = (MAP.at(CHARACTER, giver), MAP.at(CHARACTER, quest.turnin));
        let mut now = 1_000;

        MAP.accept(&mut game, CHARACTER, &quest, &mut now);
        assert!(counts(&game, id).iter().all(|&count| count == 0));
        let rank_index = usize::from(id == NINJA_5);
        if id == NINJA_5 {
            now += 100;
            MAP.talk(&mut game, CHARACTER, 9_000_000_180, now);
            assert_eq!(counts(&game, id), [1, 0]);
        }

        // Short of the gate nothing completes, hands in or pays, and a forged 49/14 is refused.
        assert_no_offer(&mut game, &at_turnin, quest.turnin, &mut now, "the hand-in");
        assert_eq!(pending_turnin(&game), None);
        assert_packet_changes_nothing(
            &mut game,
            &at_turnin,
            &quest_end_reply(id),
            now,
            "an early 49/14",
        );
        now += 100;
        realm_level(&mut game, &at_giver, level - 1, now);
        assert_eq!(counts(&game, id)[rank_index], 0, "quest {id}: one rank short");
        assert_eq!(quest_status(&game, id), QuestStatus::Active);

        if id == BRAWLER_5 {
            // d4T0WsyhoOc 00:36: Fernando is checked while Brawler is still rank four.
            now += 100;
            let contact = MAP.talk(&mut game, CHARACTER, FERNANDO, now);
            assert!(objective_complete(&contact, id, 2));
            assert!(!objective_activated(&contact, id, 3));
            assert_eq!(counts(&game, id), [0, 1, 0]);
            game = fixture.save_and_reload(&game, &MAP.at(CHARACTER, FERNANDO));
            assert_eq!(counts(&game, id), [0, 1, 0]);
            assert_no_offer(&mut game, &at_turnin, PETRA, &mut now, "Fernando alone");
            assert_eq!(pending_turnin(&game), None);
        }

        now += 100;
        let reached = realm_level(&mut game, &at_giver, level, now);
        assert!(
            objective_complete(&reached, id, 1 + rank_index as u32),
            "quest {id}: reaching the rank sends the existing 49/10"
        );
        assert_eq!(counts(&game, id)[rank_index], 1);
        if id == BRAWLER_5 {
            assert!(objective_activated(&reached, id, 3));
            assert_eq!(counts(&game, id), [1, 1, 0]);
            assert_eq!(pending_turnin(&game), None);
        }

        now += 100;
        let (coins_before, xp_before) = (coins(&game), profile_xp(&game, job));
        MAP.turn_in(&mut game, CHARACTER, &quest, job, &mut now);
        assert_eq!(coins(&game), coins_before + quest.coins, "quest {id}");
        assert_eq!(profile_xp(&game, job), xp_before + quest.profile_xp);
        assert_eq!(quest_status(&game, id), QuestStatus::Completed);

        // A replayed hand-in, a replayed accept and a second offer change nothing.
        now += 100;
        assert_packet_changes_nothing(
            &mut game,
            &at_turnin,
            &quest_end_reply(id),
            now,
            "a duplicate 49/14",
        );
        assert_packet_changes_nothing(
            &mut game,
            &at_giver,
            &quest_reply(id, true),
            now + 5,
            "a replayed 49/2",
        );
        match FOLLOW_UPS.iter().find(|(gate, _)| *gate == id) {
            Some(&(_, next)) => {
                offer(&mut game, &at_giver, giver, next, now);
            }
            None => assert_no_offer(&mut game, &at_giver, giver, &mut now, "the giver after"),
        }
    }
}

#[test]
fn only_the_active_job_is_offered_and_forged_accepts_change_nothing() {
    for (id, giver, job) in GATES {
        let fixture = Fixture::minimal(CHARACTER);
        // rc-0136: a learned job counts though inactive, so this Adventurer has not learned the
        // gate's job (the opening's save knows Brawler).
        let mut state = zone_player(&fixture, CHARACTER, ADVENTURER).state();
        let profiles = state.profiles.as_mut().unwrap();
        profiles.unlocked.remove(&job);
        profiles.experience.remove(&job);
        let mut game = fixture.game_as(CHARACTER, Some(state));
        let at_giver = MAP.at(CHARACTER, giver);
        let mut now = 1_000;
        assert_no_offer(&mut game, &at_giver, giver, &mut now, "another job");
        assert_packet_changes_nothing(
            &mut game,
            &at_giver,
            &quest_reply(id, true),
            now,
            "a forged 49/2 with another job active",
        );
    }
}

#[test]
fn silverray_offers_each_active_job_only_its_own_gate() {
    for (id, other, job) in [
        (BLACKSMITH_20, MINER_20, BLACKSMITH),
        (MINER_20, BLACKSMITH_20, MINER),
    ] {
        let fixture = Fixture::new();
        let mut game = zone_player(&fixture, CHARACTER, job);
        let quest = walk_record(id, SILVERRAY, job);
        let at_giver = MAP.at(CHARACTER, SILVERRAY);
        let mut now = 1_000;
        // The sibling gate's forged accept is refused while this job's gate is the offered one.
        assert_packet_changes_nothing(
            &mut game,
            &at_giver,
            &quest_reply(other, true),
            now,
            "the other job's gate",
        );
        MAP.accept(&mut game, CHARACTER, &quest, &mut now);
        assert_eq!(quest_status(&game, id), QuestStatus::Active);
        assert!(
            game.state()
                .npc_quests
                .unwrap()
                .quests
                .get(&other)
                .is_none(),
            "the other job's gate never started"
        );
    }
}

#[test]
fn petra_holds_the_rank_goal_before_her_talk_and_progress_survives_a_reconnect() {
    let fixture = Fixture::new();
    let mut game = player(&fixture, CHARACTER, BRAWLER, BRAWLER_5);
    let mut other = player(&fixture, OTHER, BRAWLER, BRAWLER_5);
    let quest = walk_record(BRAWLER_5, PETRA, BRAWLER);
    let level = gate(shipped_quest(BRAWLER_5));
    let petra = MAP.at(CHARACTER, PETRA);
    let mut now = 1_000;
    MAP.accept(&mut game, CHARACTER, &quest, &mut now);
    MAP.accept(&mut other, OTHER, &quest, &mut now);

    // Petra cannot count as Fernando or take the final report early.
    let early = talk(&mut game, &petra, PETRA, now + 10);
    assert!(
        !early.changed,
        "Petra's Talk before the rank advanced the quest"
    );
    assert_eq!(counts(&game, BRAWLER_5), [0, 0, 0]);

    now += 100;
    let reached = realm_level(&mut game, &petra, level, now);
    assert!(objective_complete(&reached, BRAWLER_5, 1));
    assert!(!objective_activated(&reached, BRAWLER_5, 3));
    assert_eq!(counts(&game, BRAWLER_5), [1, 0, 0]);
    let mut game = fixture.save_and_reload(&game, &petra);
    assert_eq!(quest_status(&game, BRAWLER_5), QuestStatus::Active);
    assert_eq!(counts(&game, BRAWLER_5), [1, 0, 0]);
    assert_no_offer(&mut game, &petra, PETRA, &mut now, "rank five alone");
    assert_eq!(pending_turnin(&game), None);

    now += 100;
    let contact = MAP.talk(&mut game, CHARACTER, FERNANDO, now);
    assert!(objective_complete(&contact, BRAWLER_5, 2));
    assert!(objective_activated(&contact, BRAWLER_5, 3));
    assert_eq!(counts(&game, BRAWLER_5), [1, 1, 0]);
    assert_eq!(pending_turnin(&game), None);

    // The held end screen (shown, 49/14 not yet sent) also survives a save.
    now += 100;
    assert!(talk(&mut game, &petra, PETRA, now).changed);
    assert_eq!(counts(&game, BRAWLER_5), [1, 1, 1]);
    let mut game = fixture.save_and_reload(&game, &petra);
    assert_eq!(pending_turnin(&game), Some(BRAWLER_5));
    now += 100;
    talk(&mut game, &petra, PETRA, now);
    MAP.pay_held_turnin(&mut game, CHARACTER, &quest, BRAWLER, &mut now);
    assert_eq!(quest_status(&game, BRAWLER_5), QuestStatus::Completed);

    // The second player shares nothing with the first one's progress.
    assert_eq!(quest_status(&other, BRAWLER_5), QuestStatus::Active);
    assert_eq!(counts(&other, BRAWLER_5), [0, 0, 0]);
}

#[test]
fn chloes_level_five_gate_waits_for_the_bag_challenge() {
    let fixture = Fixture::new();
    let chloe = MAP.at(CHARACTER, CHLOE);
    let mut now = 1_000;
    // A Ninja who has not finished the entry line is offered nothing and cannot forge the accept.
    let mut early = zone_player_with_quests(&fixture, CHARACTER, NINJA, &[], &[(3_958_618, &[3, 1, 1])]);
    assert_no_offer(
        &mut early,
        &chloe,
        CHLOE,
        &mut now,
        "Chloe before the referral",
    );
    assert_packet_changes_nothing(
        &mut early,
        &chloe,
        &quest_reply(NINJA_5, true),
        now,
        "a forged 49/2 before the referral",
    );
    // Once the six-bag return is done she offers the gate.
    let mut ready = player(&fixture, CHARACTER, NINJA, NINJA_5);
    let quest = walk_record(NINJA_5, CHLOE, NINJA);
    MAP.accept(&mut ready, CHARACTER, &quest, &mut now);
    assert_eq!(quest_status(&ready, NINJA_5), QuestStatus::Active);
}
