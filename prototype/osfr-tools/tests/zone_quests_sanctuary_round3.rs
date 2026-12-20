//! T723/F751: zone quests round 3, Sanctuary. Five of the twenty quests in
//! `lab/references/quest-lines/wiring/round3/sanctuary.json` run end to end on this tip and are
//! enabled in `data/content/quests/{chef,warrior,wizard}.json`: Chef: Reach Level 5, Warrior:
//! Achieve Level 15 and the Wizard line (Reach Level 10, Helping a Friend, Reach Level 15).
//! Become a Postman (3130001) is enabled by T542 as the Jobs window's Start quest: Felipe, the
//! drawn Postman trainer, is giver, one talk target and turn-in, and the turn-in pays five
//! coins; the Postman unlock itself stays the trainer menu's job, so completing it unlocks no
//! job (F751 finding 1 was about substituting a coin reward for the unlock).
//! The Pet Trainer gate still lacks a selectable profile.
//!
//! Every test drives the production paths in `tests/support/npc_quest_chain.rs`: the 26/8 ->
//! 26/10 -> 26/6 offer (49/1, decoded with the production reader), the 49/2 accept,
//! `realm level` for the job_level goals, the Talk that holds the 49/13, the 26/6 that
//! releases it and the 49/14 turn-in. The job gate, giver, card ids, objectives, named turn-in,
//! end text and payout are read from the shipped records through
//! `tests/support/quest_records.rs`, never pinned here.
//!
//! Client readers (IDA, 2014 client; no new wire): 49/1 `0x00c7b7a0`, 49/2 `0x00a86400`, 49/9
//! `0x00c7af60`, 49/13 `QuestEndPacket::ReadFields` `0x00c7b990` (actor `6..14`, quest
//! `14..18`, end text `18..22`, one dword, then the reward bundle `0x008e7930`), 49/14
//! `0x00a864c0`. The Jobs window's 147/1 list reader is `0x00be6f20`; its 49/15 request is
//! `Ui.StartBreadcrumbQuest` `0x00c18aa0` -> sender `0x00a97f90`, header writer `0x00a8f860`
//! (`u16 49`, `u32 15`), payload writer `0x00a91730` (the `i32` id), ctor `0x00a86580`
//! (family 49 at `+4`, subtype 15 at `+8`, the quest id at `+0xc`), built by
//! `npc_quest_chain::breadcrumb_start` and decoded by `quest_journal::decode`.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/quest_records.rs"]
mod quest_records;
#[path = "support/quest_target_sets.rs"]
mod quest_target_sets;

use npc_quest_chain::{
    accept, assert_no_offer, assert_packet_changes_nothing, breadcrumb_start, character_at_for,
    coins, content_dir, counts, finish_quest, objective_complete, offer, pending_offer,
    pending_turnin, quest_end_reply, quest_reply, quest_status, read_json, realm_level,
    reference_content, release_end_screen, saved, seed_active_profile, select_job, send, talk,
    zone_player, zone_player_with_quests, Fixture, ZoneQuest, ZoneQuests, ADVENTURER, CHARACTER,
};
use osfr_tools::{
    chat, gameplay::Gameplay, quest_engine::QuestStatus, quest_journal::BREADCRUMB_REFUSED,
};
use quest_records::{as_u32, read_quests, RawQuest};
use quest_target_sets::Targets;
use std::sync::OnceLock;

const CHEF: i32 = 45;
const WIZARD: i32 = 12;
const CHEF_5: u32 = 3_050_020;
const FINDING_FACTS: u32 = 3_150_015;
const WARRIOR_15: u32 = 3_150_016;
const FASTVI_LEGEND: u32 = 3_150_018;
const OSGOOD_REFERRAL: u32 = 3_160_016;
const WIZARD_10: u32 = 3_160_017;
const FRIEND: u32 = 3_160_019;
const WIZARD_15: u32 = 3_160_024;
const POSTMAN_QUEST: u32 = 3_130_001;
const POSTMAN_PROFILE: i32 = 4;
const SINGLES: [u32; 2] = [CHEF_5, WARRIOR_15];
const WIZARD_LINE: [u32; 2] = [WIZARD_10, FRIEND];
const MAP: ZoneQuests = ZoneQuests {
    default_file: "sanctuary.json",
    files: &[],
    runtime: &[],
};
const OTHER: u64 = CHARACTER + 1;

/// The shipped quest records, read once through the shared record reader.
fn shipped_quests() -> &'static [RawQuest] {
    static RECORDS: OnceLock<Vec<RawQuest>> = OnceLock::new();
    RECORDS.get_or_init(|| read_quests(&content_dir()))
}

fn record(id: u32) -> &'static RawQuest {
    shipped_quests()
        .iter()
        .find(|quest| quest.id == id)
        .unwrap_or_else(|| panic!("the shipped quest record {id}"))
}

/// The record's job gate; a player on the Adventurer ladder when the record is ungated.
fn job(id: u32) -> i32 {
    record(id).job.unwrap_or(ADVENTURER)
}

/// The profile the record's job-XP reward names (the Adventurer when it pays none).
fn reward_profile(record: &RawQuest) -> i32 {
    record
        .rewards
        .iter()
        .filter_map(|row| row["job_xp"].as_object())
        .flat_map(|xp| xp.keys())
        .find_map(|profile| profile.parse().ok())
        .unwrap_or(ADVENTURER)
}

/// The last named Talk objective, where the engine opens the 49/13 end screen; the giver
/// when the record's final step is not a Talk.
fn named_turnin(record: &RawQuest) -> u64 {
    record
        .objectives
        .last()
        .filter(|goal| goal["kind"] == "talk_to_npc")
        .and_then(|goal| goal["npc_id"].as_u64())
        .unwrap_or(record.giver_npc_id)
}

/// The quest as the shared harness walks it, every value from the shipped record.
fn quest(id: u32) -> ZoneQuest {
    let record = record(id);
    let (coins, xp) = record.reward_totals(reward_profile(record));
    ZoneQuest {
        id,
        giver: record.giver_npc_id,
        card: [
            u32::try_from(record.title_string_id).expect("quest title id fits the client's u32"),
            record.intro_text_string_id,
            record.description_string_id,
        ],
        steps: &[],
        turnin: named_turnin(record),
        end_text: record.end_text_string_id,
        coins,
        xp: record.reward_stars(),
        profile_xp: xp,
    }
}

/// Complete every objective but a final Talk, in record order: a rank goal through the
/// developer rank command, a Talk through the NPC menu.
fn walk(game: &mut Gameplay, guid: u64, id: u32, now: &mut u64) {
    let record = record(id);
    let goals = &record.objectives;
    for (index, goal) in goals.iter().enumerate() {
        let goal_id = as_u32(&goal["id"]).unwrap();
        match goal["kind"].as_str().unwrap() {
            "job_level" => {
                let level = as_u32(&goal["level"]).unwrap();
                let reached = realm_level(game, &MAP.at(guid, record.giver_npc_id), level, *now);
                assert!(
                    objective_complete(&reached, id, goal_id),
                    "quest {id}: reaching rank {level} sends the existing 49/10"
                );
            }
            "talk_to_npc" if index + 1 < goals.len() => {
                let npc = goal["npc_id"].as_u64().unwrap();
                assert!(
                    talk(game, &MAP.at(guid, npc), npc, *now).changed,
                    "quest {id}: step {index}"
                );
            }
            // The final Talk is the hand-in: `turn_in` sends it.
            "talk_to_npc" => {}
            other => panic!("quest {id}: unexpected objective kind {other}"),
        }
        *now += 10;
    }
}

fn after_referral(fixture: &Fixture, guid: u64, active: i32) -> Gameplay {
    zone_player_with_quests(fixture, guid, active, &[ADVENTURER], &[(OSGOOD_REFERRAL, &[1])])
}

fn gate_player(fixture: &Fixture, id: u32, active: i32) -> Gameplay {
    if id == WIZARD_10 {
        return after_referral(fixture, CHARACTER, active);
    }
    if id != WARRIOR_15 {
        return zone_player(fixture, CHARACTER, active);
    }
    // Keep Whittington's unrelated daily out of this fixture, but restore both bulk-wired
    // Warrior links on either side of the rank gate.
    let file = "quests/warrior.json";
    std::fs::copy(content_dir().join(file), fixture.quest_catalogue().join(file)).unwrap();
    zone_player_with_quests(fixture, CHARACTER, active, &[ADVENTURER], &[(FINDING_FACTS, &[1])])
}

#[test]
fn each_quest_is_offered_walked_and_paid_once() {
    for id in SINGLES {
        let fixture = Fixture::new();
        let mut game = gate_player(&fixture, id, job(id));
        let mut now = 1_000;
        MAP.accept(&mut game, CHARACTER, &quest(id), &mut now);
        walk(&mut game, CHARACTER, id, &mut now);
        MAP.turn_in(
            &mut game,
            CHARACTER,
            &quest(id),
            reward_profile(record(id)),
            &mut now,
        );

        // Replays cannot claim the reward again. The giver offers the next quest.
        let turnin = MAP.at(CHARACTER, named_turnin(record(id)));
        let duplicate = quest_end_reply(id);
        assert_packet_changes_nothing(&mut game, &turnin, &duplicate, now, "a duplicate 49/14");
        let replay = quest_reply(id, true);
        assert_packet_changes_nothing(&mut game, &turnin, &replay, now + 5, "a replayed 49/2");
        let giver = MAP.at(CHARACTER, record(id).giver_npc_id);
        let next = match id {
            CHEF_5 => 3_050_021,
            WARRIOR_15 => FASTVI_LEGEND,
            _ => unreachable!("unexpected level gate {id}"),
        };
        offer(&mut game, &giver, record(id).giver_npc_id, next, now);
    }
}

#[test]
fn the_wizard_line_stops_at_sandbur_until_the_research_is_done() {
    let fixture = Fixture::new();
    let mut game = after_referral(&fixture, CHARACTER, job(WIZARD_10));
    let mut now = 1_000;
    // The follow-ups wait for the level-10 gate: a forged accept before it changes nothing.
    let osgood = MAP.at(CHARACTER, record(WIZARD_10).giver_npc_id);
    for later in [FRIEND, WIZARD_15] {
        let forged = quest_reply(later, true);
        assert_packet_changes_nothing(&mut game, &osgood, &forged, now, "a forged 49/2");
    }
    for id in WIZARD_LINE {
        MAP.accept(&mut game, CHARACTER, &quest(id), &mut now);
        walk(&mut game, CHARACTER, id, &mut now);
        MAP.turn_in(
            &mut game,
            CHARACTER,
            &quest(id),
            reward_profile(record(id)),
            &mut now,
        );
    }
    // The full two-zone walk, including both hunts, continues in enabled_quest_menu_offers.
    assert_no_offer(&mut game, &osgood, record(WIZARD_15).giver_npc_id, &mut now,
        "Helping a Friend alone cannot unlock the level-15 gate");
}

#[test]
fn only_the_quests_job_is_offered_and_forged_packets_change_nothing() {
    let fixture = Fixture::minimal(CHARACTER);
    // Another job active: no giver offers its job's quest, and a forged accept is refused.
    for id in [WARRIOR_15, CHEF_5, WIZARD_10, FRIEND, WIZARD_15] {
        let wrong = if job(id) == WIZARD { CHEF } else { WIZARD };
        let mut game = gate_player(&fixture, id, wrong);
        let mut now = 1_000;
        let giver = MAP.at(CHARACTER, record(id).giver_npc_id);
        assert_no_offer(
            &mut game,
            &giver,
            record(id).giver_npc_id,
            &mut now,
            "another job",
        );
        let forged = quest_reply(id, true);
        assert_packet_changes_nothing(&mut game, &giver, &forged, now, "a forged 49/2");
        assert_eq!(pending_offer(&game), None);
    }
}

#[test]
fn short_of_the_gate_nothing_completes_or_pays() {
    for id in [CHEF_5, WARRIOR_15, WIZARD_10] {
        let fixture = Fixture::new();
        let mut game = gate_player(&fixture, id, job(id));
        let mut now = 1_000;
        MAP.accept(&mut game, CHARACTER, &quest(id), &mut now);
        assert!(counts(&game, id).iter().all(|&count| count == 0));

        // A Talk at the hand-in with the rank goal open neither ends the quest nor offers another.
        let turnin = MAP.at(CHARACTER, named_turnin(record(id)));
        assert_no_offer(
            &mut game,
            &turnin,
            named_turnin(record(id)),
            &mut now,
            "the hand-in",
        );
        assert_eq!(pending_turnin(&game), None);
        let early = quest_end_reply(id);
        assert_packet_changes_nothing(&mut game, &turnin, &early, now, "an early 49/14");
        assert_eq!(quest_status(&game, id), QuestStatus::Active);

        // One rank short of the gate never credits it.
        let gate = as_u32(&record(id).objectives[0]["level"]).unwrap();
        realm_level(&mut game, &turnin, gate - 1, now + 20);
        assert_eq!(counts(&game, id)[0], 0, "one rank short never credits");
        assert_no_offer(
            &mut game,
            &turnin,
            named_turnin(record(id)),
            &mut now,
            "the hand-in",
        );
    }
}

#[test]
fn progress_survives_a_reconnect_and_players_are_independent() {
    let fixture = Fixture::new();
    let mut game = after_referral(&fixture, CHARACTER, job(WIZARD_10));
    let mut other = after_referral(&fixture, OTHER, job(WIZARD_10));
    let mut now = 1_000;
    MAP.accept(&mut game, CHARACTER, &quest(WIZARD_10), &mut now);
    walk(&mut game, CHARACTER, WIZARD_10, &mut now);

    // The second player shares nothing with the first one's progress.
    MAP.accept(&mut other, OTHER, &quest(WIZARD_10), &mut now);
    assert!(counts(&other, WIZARD_10).iter().all(|&count| count == 0));

    let mut game = fixture.reload_serialized(&game);
    assert_eq!(quest_status(&game, WIZARD_10), QuestStatus::Active);
    assert_eq!(counts(&game, WIZARD_10), [1, 0]);

    // The held end screen (49/13 shown, 49/14 not yet sent) also survives a save.
    let osgood = MAP.at(CHARACTER, record(WIZARD_10).giver_npc_id);
    talk(&mut game, &osgood, record(WIZARD_10).giver_npc_id, now);
    release_end_screen(
        &mut game,
        &osgood,
        WIZARD_10,
        record(WIZARD_10).giver_npc_id,
        record(WIZARD_10).end_text_string_id,
        now + 2,
    );
    let mut game = fixture.reload_serialized(&game);
    assert_eq!(pending_turnin(&game), Some(WIZARD_10));
    let paid = quest(WIZARD_10).coins;
    finish_quest(
        &mut game,
        &osgood,
        WIZARD_10,
        reward_profile(record(WIZARD_10)),
        paid,
        0,
        now + 10,
    );

    assert_eq!(quest_status(&other, WIZARD_10), QuestStatus::Active);
    assert!(counts(&other, WIZARD_10).iter().all(|&count| count == 0));
}

/// The Jobs window's Start quest button (49/15) maps original 1964 to Become a Postman.
/// T542 enabled the record: Felipe, the drawn Postman trainer, is giver, one talk target
/// and turn-in, so the Start offers it and the turn-in pays five coins with no job XP. The
/// quest grants no job - the Postman unlock stays the trainer menu's (F751 finding 1 was
/// about substituting a coin reward for the unlock). The 49/1 intro and 49/13 end text stay
/// unbound. A second Start is refused, pays nothing and unlocks nothing.
#[test]
fn the_jobs_window_postman_start_is_refused_and_unlocks_no_job() {
    let browser = read_json(&content_dir().join("job_browser.json"));
    let original = browser["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["regional_quest_id"].as_u64() == Some(u64::from(POSTMAN_QUEST)))
        .map(|row| row["original_quest_id"].as_i64().unwrap() as i32)
        .expect("the Jobs window maps a Start quest id to Become a Postman");
    let postman = record(POSTMAN_QUEST);
    assert!(postman.enabled, "T542 enables Become a Postman");
    assert_eq!(postman.rewards.len(), 1, "one reward row");
    assert_eq!(
        postman.rewards[0]["coins"].as_u64(),
        Some(5),
        "the W110 five-coin fallback"
    );
    assert!(
        postman.rewards[0]["job_xp"]
            .as_object()
            .is_some_and(|xp| xp.is_empty()),
        "no job XP, so a locked profile cannot block the turn-in"
    );
    assert_eq!(
        postman.intro_text_string_id, 0,
        "3130001's 49/1 intro is unbound"
    );
    // A23 (L1190): every enabled quest has turn-in text; 3130001 says the stock line 416261 (R).
    assert_eq!(
        postman.end_text_string_id, 416_261,
        "3130001's 49/13 end text is the stock turn-in line"
    );

    let fixture = Fixture::new();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let felipe = MAP.at(CHARACTER, postman.giver_npc_id);
    let started = send(&mut game, &felipe, &breadcrumb_start(original), 1_000);
    assert!(
        started.changed,
        "the Jobs window Start must offer Become a Postman"
    );
    assert_eq!(pending_offer(&game), Some(POSTMAN_QUEST));
    let mut now = 1_010;
    accept(&mut game, &felipe, POSTMAN_QUEST, now);
    now += 10;
    MAP.turn_in(
        &mut game,
        CHARACTER,
        &quest(POSTMAN_QUEST),
        ADVENTURER,
        &mut now,
    );
    assert_eq!(quest_status(&game, POSTMAN_QUEST), QuestStatus::Completed);
    assert!(
        !game
            .state()
            .profiles
            .as_ref()
            .unwrap()
            .unlocked
            .contains(&POSTMAN_PROFILE),
        "the turn-in unlocked the Postman job; the trainer menu owns that"
    );

    // A second Start is refused, pays nothing and unlocks nothing.
    let before = saved(&game);
    let coins_before = coins(&game);
    let refused = send(&mut game, &felipe, &breadcrumb_start(original), now + 10);
    assert!(
        !refused.changed,
        "the completed quest was started from the Jobs window"
    );
    assert_eq!(refused.replies, vec![chat::system(BREADCRUMB_REFUSED)]);
    assert_eq!(saved(&game), before, "the refused 49/15 changed the save");
    assert_eq!(coins(&game), coins_before, "the refused 49/15 paid coins");
    assert!(
        !game
            .state()
            .profiles
            .as_ref()
            .unwrap()
            .unlocked
            .contains(&POSTMAN_PROFILE),
        "the refused 49/15 unlocked the Postman job"
    );
    assert_eq!(pending_offer(&game), None);
    assert_packet_changes_nothing(
        &mut game,
        &felipe,
        &quest_reply(POSTMAN_QUEST, true),
        now + 20,
        "a forged accept for the completed quest",
    );
}

/// T723: only the Pet Trainer profile is still missing from this group.
#[test]
fn the_other_fifteen_still_have_a_blocker() {
    let quest = record(3_120_010);
    let targets = Targets::load(&content_dir(), &reference_content()).unwrap();
    assert!(!quest.enabled);
    assert_ne!(quest.job, Some(121));
    assert!(!targets.profiles.contains(&121));
}

/// Job 120's starter outfit (`profiles.json` `card_duelist_kit`) is what lets the 26/13 switch go
/// through: the client's profile swap needs a Chest and Legs piece on every job.
#[test]
fn the_card_duelist_job_can_be_selected() {
    const CARD_DUELIST: i32 = 120;
    let fixture = Fixture::new();
    // The fixture's opening copy predates the job kits: this test is about the shipped one.
    let shipped = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release/profiles.json");
    std::fs::copy(shipped, fixture.path().join("profiles.json")).unwrap();
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, ADVENTURER, &[]);
    state.profiles.as_mut().unwrap().unlocked.insert(CARD_DUELIST);
    let mut game = fixture.game(Some(state));
    let at = character_at_for(CHARACTER, 0, [0.0; 3]);
    let switched = send(&mut game, &at, &select_job(CARD_DUELIST), 1_000);
    assert!(switched.changed, "job 120 switches");
    assert_eq!(game.state().profiles.unwrap().active, CARD_DUELIST);
}
