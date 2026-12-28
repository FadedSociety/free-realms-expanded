//! T732: the Wildwood round-3 quests whose fixed objective specs the server can run.
//!
//! Two records in `data/content/quests/kart_driver.json` are enabled:
//! - `3080007` Kart Driver: Challenging T.R. (quest-lines/quests.json q3080007): giver
//!   Linx Redline 9500000164, T.R. Walker Jr.'s request, the bucket beside him,
//!   a Crystal Collection win and the return to T.R. for payment.
//! - `3080009` Kart Driver: Exploder's League Sponsorship (q3080009): only target and
//!   hand-in Blammo 9500000872. QF: its giver is T.R. Walker Jr., the wiki's (the
//!   description 394485 reads "T.R. suggested talking to Blammo"; T.R.'s offer is 394483),
//!   and Blammo's pitch 394486 is its closing line.
//!
//! P-kart-racing (lead 2026-11-10) since enabled `3080011` and `3080012`: the kart rows now
//! serve races 632 and 633, and the test below pins that each race objective names a served row.
//! The history: two other rows in `wiring/round3/wildwood.json` stayed disabled. `3080011` and `3080012`
//! wait on `finish_minigame` ids 632 and 633, which are client MiniGameData race rows; the
//! only kart producer credits the content speedway 31
//! (`KartGateway::claim_reward_with_event` -> `KartRewardClaim.minigame_id` ->
//! `Gameplay::tick_world`), so no server event can match those ids, and `3080011`'s Big
//! Paulie has no content row (only a reference spawn). The reasons are in
//! `notes/Autopilot/T732.md`. `3080004` went live in the round-4 batch once race 628 joined
//! the pinned producers and Verve McNichols became its giver.
//!
//! Every test drives the production paths in `tests/support/npc_quest_chain.rs`: the
//! 26/8 -> 26/10 -> 26/6 offer (49/1, decoded with the production reader), 49/2
//! accept, the Talk that holds the 49/13, the 26/6 that releases it and the 49/14
//! turn-in. Card ids, end text and rewards are read from the shipped record, never
//! pinned here.
//!
//! Client readers (IDA, 2014 client; no new wire): 49/1 `0x00c7b7a0`, 49/2
//! `0x00a86400`, 49/13 `QuestEndPacket::ReadFields` `0x00c7b990` (actor `6..14`, quest
//! `14..18`, end text `18..22`, one dword, then the reward bundle `0x008e7930`), 49/14
//! `0x00a864c0`, 26/3 body reader `0x00a9ef10`.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/quest_records.rs"]
mod quest_records;

use npc_quest_chain::{
    ADVENTURER, CHARACTER, Fixture, ZoneQuest, ZoneQuests, assert_no_offer,
    assert_packet_changes_nothing, coins, content_dir, counts, end_screen_reward, finish_quest,
    pending_turnin, profile_xp, quest_end_reply, quest_reply, quest_status, read_json,
    release_end_screen, saved, talk, zone_player,
};
use osfr_tools::quest_engine::QuestStatus;
use quest_records::shipped_quest;
use serde_json::json;

const KART: i32 = 48;
const TR: u32 = 3_080_007;
const LEAGUE: u32 = 3_080_009;
const LINX: u64 = 9_500_000_164;
const TR_WALKER: u64 = 9_500_000_950;
const BLAMMO: u64 = 9_500_000_872;
const VERVE: u64 = 9_500_000_956;
const OTHER: u64 = CHARACTER + 1;

/// Every NPC row is in `wilds.json` except Linx, whose row sits in Briarwood.
const MAP: ZoneQuests = ZoneQuests {
    default_file: "wilds.json",
    files: &[(LINX, "briarwood.json")],
    runtime: &[],
};

fn challenge() -> ZoneQuest {
    ZoneQuest::from_record(shipped_quest(TR), LINX, TR_WALKER, KART)
}

fn ready_driver(fixture: &Fixture) -> osfr_tools::gameplay::Gameplay {
    npc_quest_chain::zone_player_with_quests(
        fixture, CHARACTER, KART, &[], &[(3_080_006, &[1, 1])],
    )
}

fn sponsorship() -> ZoneQuest {
    ZoneQuest::from_record(shipped_quest(LEAGUE), TR_WALKER, BLAMMO, KART)
}

#[test]
fn verve_pays_the_challenge_and_reminds_the_driver_before_racing() {
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, KART);
    let mut now = 1_000;
    let challenge = ZoneQuest::from_record(shipped_quest(3_080_003), 9_500_000_911, VERVE, KART);
    assert_eq!(challenge.end_text, 101161);
    MAP.accept(&mut game, CHARACTER, &challenge, &mut now);
    MAP.turn_in(&mut game, CHARACTER, &challenge, KART, &mut now);
    let race = ZoneQuest::from_record(shipped_quest(3_080_004), VERVE, VERVE, KART);
    MAP.accept(&mut game, CHARACTER, &race, &mut now);
    let mut game = fixture.reload_serialized(&game);
    let reminder = MAP.talk(&mut game, CHARACTER, VERVE, now);
    let (body, choices) = npc_quest_chain::dialogue_line(&reminder.replies);
    assert_eq!(body, 394330);
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0][2], 4826);
    assert_eq!(counts(&game, race.id), [0, 0]);
}

#[test]
fn linx_requires_ready_to_redline_and_walkers_request_cannot_pay() {
    let quest = challenge();
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = zone_player(&fixture, CHARACTER, KART);
    let (linx, walker) = (MAP.at(CHARACTER, LINX), MAP.at(CHARACTER, TR_WALKER));
    let mut now = 1_000;
    assert_no_offer(&mut game, &linx, LINX, &mut now, "before Ready to Redline");
    assert_packet_changes_nothing(&mut game, &linx, &quest_reply(TR, true), now, "skipped Linx");
    let mut game = ready_driver(&fixture);
    let (coins_before, xp_before) = (coins(&game), profile_xp(&game, KART));
    MAP.accept(&mut game, CHARACTER, &quest, &mut now);
    assert_eq!(counts(&game, TR), [0; 4]);
    assert_eq!(
        shipped_quest(TR).objectives[0]["npc_id"].as_u64(),
        Some(TR_WALKER)
    );

    // T.R. has no hand-in before the challenge is spoken.
    assert_packet_changes_nothing(
        &mut game,
        &walker,
        &quest_end_reply(TR),
        now,
        "an early 49/14",
    );
    let request = talk(&mut game, &walker, TR_WALKER, now + 10);
    assert_eq!(npc_quest_chain::dialogue_body(&request), 394_413);
    assert_eq!(counts(&game, TR), [1, 0, 0, 0]);
    assert_eq!(pending_turnin(&game), None);
    assert_packet_changes_nothing(&mut game, &walker, &quest_end_reply(TR), now + 20, "skipped crystals");
    assert_packet_changes_nothing(&mut game, &walker, &quest_reply(3_080_008, true), now + 30, "skipped to race");
    assert_eq!(coins(&game), coins_before);
    assert_eq!(profile_xp(&game, KART), xp_before);
}

#[test]
fn exploders_league_sponsorship_is_offered_and_paid_once() {
    let quest = sponsorship();
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = zone_player(&fixture, CHARACTER, KART);
    let blammo = MAP.at(CHARACTER, BLAMMO);
    let mut now = 1_000;
    let (coins_before, xp_before) = (coins(&game), profile_xp(&game, KART));
    MAP.accept(&mut game, CHARACTER, &quest, &mut now);
    assert_eq!(counts(&game, LEAGUE), [0]);

    assert_packet_changes_nothing(
        &mut game,
        &blammo,
        &quest_end_reply(LEAGUE),
        now,
        "an early 49/14",
    );
    MAP.turn_in(&mut game, CHARACTER, &quest, KART, &mut now);
    assert_eq!(counts(&game, LEAGUE), [1]);
    assert_eq!(quest_status(&game, LEAGUE), QuestStatus::Completed);
    assert_eq!(coins(&game), coins_before + quest.coins);
    assert_eq!(profile_xp(&game, KART), xp_before + quest.profile_xp);

    assert_packet_changes_nothing(
        &mut game,
        &blammo,
        &quest_end_reply(LEAGUE),
        now,
        "a duplicate 49/14",
    );
    assert_no_offer(&mut game, &blammo, BLAMMO, &mut now, "Blammo after");
}

#[test]
fn only_the_active_kart_driver_is_offered_and_forged_packets_change_nothing() {
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let mut now = 1_000;
    // The line is Kart Driver only: neither giver offers while another job is active,
    // and a forged 49/2 is refused without touching the save.
    assert_no_offer(
        &mut game,
        &MAP.at(CHARACTER, LINX),
        LINX,
        &mut now,
        "Linx as Adventurer",
    );
    assert_no_offer(
        &mut game,
        &MAP.at(CHARACTER, BLAMMO),
        BLAMMO,
        &mut now,
        "Blammo as Adventurer",
    );
    assert_no_offer(
        &mut game,
        &MAP.at(CHARACTER, TR_WALKER),
        TR_WALKER,
        &mut now,
        "T.R. as Adventurer",
    );
    assert_packet_changes_nothing(
        &mut game,
        &MAP.at(CHARACTER, LINX),
        &quest_reply(TR, true),
        now,
        "a forged 49/2 for Challenging T.R.",
    );
    assert_packet_changes_nothing(
        &mut game,
        &MAP.at(CHARACTER, BLAMMO),
        &quest_reply(LEAGUE, true),
        now + 1,
        "a forged 49/2 for the sponsorship",
    );

    // The last accepted offer may be replayed, and the end screen cannot be forced.
    let mut game = ready_driver(&fixture);
    let walker = MAP.at(CHARACTER, TR_WALKER);
    now += 100;
    MAP.accept(&mut game, CHARACTER, &challenge(), &mut now);
    now += 100;
    assert_packet_changes_nothing(
        &mut game,
        &walker,
        &quest_reply(TR, true),
        now,
        "a replayed 49/2",
    );
    assert_packet_changes_nothing(
        &mut game,
        &walker,
        &quest_end_reply(TR),
        now + 1,
        "an early 49/14",
    );
    // Verve gives only a disabled quest, so this Talk advances nothing.
    assert_no_offer(
        &mut game,
        &MAP.at(CHARACTER, VERVE),
        VERVE,
        &mut now,
        "Verve while the challenge is open",
    );
}

#[test]
fn progress_survives_reconnect_and_players_are_independent() {
    let (challenge, sponsorship) = (challenge(), sponsorship());
    let fixture = Fixture::minimal(CHARACTER);
    let mut a = ready_driver(&fixture);
    let mut b = zone_player(&fixture, OTHER, KART);
    let mut now = 1_000;
    MAP.accept(&mut a, CHARACTER, &challenge, &mut now);
    MAP.accept(&mut b, OTHER, &sponsorship, &mut now);
    assert_eq!(counts(&a, TR), [0; 4]);
    let b_before = saved(&b);

    // A legacy acceptance is not a win, but an already open reward survives.
    let mut state = a.state();
    npc_quest_chain::seed_quest(&mut state, TR, QuestStatus::Active, &[0]);
    let a = fixture.game(Some(state));
    assert_eq!(quest_status(&a, TR), QuestStatus::Active);
    assert_eq!(counts(&a, TR), [0; 4]);
    let mut state = a.state();
    npc_quest_chain::seed_quest(&mut state, TR, QuestStatus::Active, &[1]);
    let journal = state.npc_quests.as_mut().unwrap();
    journal.pending_turnin = Some(TR);
    journal.pending_turnin_actor = Some(TR_WALKER);
    let a = fixture.game(Some(state));
    assert_eq!(counts(&a, TR), [1; 4]);
    let walker = MAP.at(CHARACTER, TR_WALKER);
    // The held end screen is save state: reconnect, reopen it at T.R. and pay. This is
    // `ZoneQuests::turn_in` minus its first Talk, which already happened before the drop.
    let mut a = fixture.reload_serialized(&a);
    assert_eq!(pending_turnin(&a), Some(TR));
    talk(&mut a, &walker, TR_WALKER, now);
    let end = release_end_screen(&mut a, &walker, TR, TR_WALKER, challenge.end_text, now + 2);
    assert_eq!(end_screen_reward(&end), (challenge.coins, challenge.xp));
    finish_quest(
        &mut a,
        &walker,
        TR,
        KART,
        challenge.coins,
        challenge.profile_xp,
        now + 4,
    );
    now += 10;
    let mut a = fixture.reload_serialized(&a);
    assert_eq!(quest_status(&a, TR), QuestStatus::Completed);
    assert_packet_changes_nothing(&mut a, &walker, &quest_end_reply(TR), now, "paid before reconnect");
    npc_quest_chain::offer(&mut a, &walker, TR_WALKER, 3_080_008, now + 1);
    now += 10;
    assert_no_offer(
        &mut a,
        &MAP.at(CHARACTER, LINX),
        LINX,
        &mut now,
        "Linx after",
    );

    // A's run never touched B, and B's own quest still pays once.
    assert_eq!(saved(&b), b_before, "A's run changed B");
    let paid = coins(&b);
    MAP.turn_in(&mut b, OTHER, &sponsorship, KART, &mut now);
    assert_eq!(quest_status(&b, LEAGUE), QuestStatus::Completed);
    assert_eq!(coins(&b), paid + sponsorship.coins);
}

/// The enabled records match the checked objective specs, the dialog ids and a
/// non-empty payout read from the same data the runtime loader reads. The three
/// rows whose `finish_minigame` race ids have no server producer stay disabled.
#[test]
fn shipped_records_keep_the_checked_objectives_and_payouts() {
    let checked: [(u32, u64, u64, u32, u32, u32); 2] = [
        (TR, LINX, TR_WALKER, 394_235, 101_170, 394_400),
        (LEAGUE, TR_WALKER, BLAMMO, 394_484, 394_483, 394_485),
    ];
    for (quest, giver, target, title, intro, description) in checked {
        let record = shipped_quest(quest);
        assert!(record.enabled, "quest {quest} is enabled");
        assert_eq!(record.job, Some(KART));
        assert_eq!(record.giver_npc_id, giver);
        assert_eq!(record.title_string_id, u64::from(title));
        assert_eq!(record.intro_text_string_id, intro);
        assert_eq!(record.description_string_id, description);
        if quest == TR {
            assert_eq!(record.prerequisite_quest_ids, [3_080_006]);
        } else {
            assert!(record.prerequisite_quest_ids.is_empty());
        }
        assert_eq!(record.objectives[0]["kind"], json!("talk_to_npc"));
        assert_eq!(record.objectives[0]["npc_id"].as_u64(), Some(target));
        let (coins, xp) = record.reward_totals(KART);
        assert!(coins > 0 && xp > 0, "quest {quest} has a real payout");
        let raw = read_json(&content_dir().join("quests/kart_driver.json"));
        let row = raw["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"].as_u64() == Some(u64::from(quest)))
            .expect("the raw quest row");
        assert!(
            row["rewards"][0]["items"]
                .as_array()
                .is_some_and(|items| items.is_empty()),
            "quest {quest} grants no item"
        );
        assert!(
            row["source"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tag| tag["evidence"].as_str().unwrap_or("").contains("(R) T732")),
            "quest {quest} cites T732"
        );
    }
    // Lead 2026-11-10: P-kart-racing serves every speedway's MiniGameData rows (`kart_rows.json`,
    // the row the race ran as is the credited `minigame_id`), so 3080011 and 3080012 went live;
    // each race objective must name a row the kart producer serves.
    let served: Vec<u64> = read_json(&content_dir().join("kart_rows.json"))["rows"]
        .as_array()
        .expect("kart rows")
        .iter()
        .filter_map(|row| row["game_id"].as_u64())
        .collect();
    for raced in [3_080_011, 3_080_012] {
        let record = shipped_quest(raced);
        assert!(record.enabled, "quest {raced} is enabled");
        let races: Vec<u64> = record
            .objectives
            .iter()
            .filter(|objective| objective["kind"] == json!("finish_minigame"))
            .filter_map(|objective| objective["minigame_id"].as_u64())
            .collect();
        assert!(!races.is_empty(), "quest {raced} has a race objective");
        assert!(
            races.iter().all(|race| served.contains(race)),
            "quest {raced} waits on a race id the kart rows do not serve: {races:?}"
        );
    }

    // The rows bind the giver and the T.R. end-screen actor; the loader reads both.
    let briarwood = read_json(&content_dir().join("npcs/briarwood.json"));
    let linx = briarwood["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["npc_id"].as_u64() == Some(LINX))
        .expect("Linx's placed row");
    assert!(
        linx["quest_ids_given"]
            .as_array()
            .unwrap()
            .contains(&json!(TR)),
        "Linx gives Challenging T.R."
    );
    let wilds = read_json(&content_dir().join("npcs/wilds.json"));
    let rows = wilds["records"].as_array().unwrap();
    let blammo = rows
        .iter()
        .find(|row| row["npc_id"].as_u64() == Some(BLAMMO))
        .expect("Blammo's placed row");
    assert!(
        blammo["quests_accepted"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["quest_id"].as_u64() == Some(u64::from(LEAGUE))),
        "Blammo takes the sponsorship's hand-in"
    );
    let walker = rows
        .iter()
        .find(|row| row["npc_id"].as_u64() == Some(TR_WALKER))
        .expect("T.R.'s placed row");
    assert!(
        walker["quest_ids_given"]
            .as_array()
            .unwrap()
            .contains(&json!(LEAGUE)),
        "T.R. gives the sponsorship"
    );
    assert!(
        walker["quests_accepted"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["quest_id"].as_u64() == Some(u64::from(TR))),
        "T.R. is the challenge's end-screen actor"
    );
}
