//! T377: "Chapter 1: Rumors of Briarwood" (`3000033`) and "Chapter 1: Shrouded
//! History" (`3000034`) are playable story beats after T330's Thugamug chapter.
//!
//! Geoffrey sends the player through three Hedge Maze openings, then to the
//! Academy historian. Grimple's drawn GUID is distinct from his quest key.
//!
//! These tests drive the production paths: `Gameplay::handle_in_world` (26/8 ->
//! 26/10 -> 26/6 -> 49/1/49/2), `Gameplay::on_location` (the server pose ->
//! VisitPosition -> 49/9/49/10), the ordinary 49/13 end screen released by 26/6,
//! the 49/14 turn-in through `rewards::apply_grant`, and a real `game_store`
//! save/reload. The shared fixture and packet builders live in
//! `tests/support/npc_quest_chain.rs`.
//!
//! Client layouts used here (IDA, 2014 client; no new shape):
//! - 26/8 interact `0x008b6bc0`, 26/10 select `0x00a36f80`, 26/6 dialogue
//!   `0x009f5890`.
//! - 49/1 offer reader `0x00c7bb60` / body `0x00c7b7a0` (six dwords, bool,
//!   reward bundle `0x008e7930`, 8 bytes, float, two bools).
//! - 49/2 reply `0x00a86400`; 49/13 end reader `0x00c7b990` (actor u64, quest,
//!   end text, animation dword, reward bundle, trailing float); 49/14 reply
//!   `0x00a864c0`.
//! - 49/9 objective update `0x00c7af60`; 49/10 objective complete `0x00c7b070`.
//!
//! The E2/E3 records (`3000030`/`3000031`) stay disabled and hollow: their
//! backfilled text describes gathering Ammi Lilies, and the shipped content has
//! no Ammi Lily item or resource. E5 therefore chains from the playable E4
//! (`3000032`), and E6 from E5.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;

use npc_quest_chain::{
    CHARACTER, Fixture, accept, active_job, assert_no_offer, assert_packet_changes_nothing,
    character_at_for, coins, content_dir, content_position, counts, end_screen_reward,
    finish_quest, has_family, objective_activated, objective_complete, objective_update, offer,
    pending_offer, pending_turnin, profile_xp, quest_end_reply, quest_reply, quest_status,
    read_json, release_end_screen, saved, select_job, send, talk,
};
use osfr_tools::{
    character_store::CharacterState,
    game_store::{self, Snapshot},
    gameplay::{Gameplay, GameplayState, Outcome},
    npc_interaction::{QuestOfferPacket49_1, decode_quest_offer_49_1},
    profiles::ProfileState,
    quest_engine::{QuestProgress, QuestState, QuestStatus},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const GEOFFREY: u64 = 9_000_000_330;
const CARGUG: u64 = 9_500_000_209;
const CAMELLIA: u64 = 9_500_000_650;
const OTHER: u64 = CHARACTER + 1;
/// T279's playable E1; the chapter entry already in the save.
const MISSING_SISTERS: u32 = 3_000_029;
/// T330's playable E4; E5's prerequisite.
const THIEVERY: u32 = 3_000_032;
const RUMORS: u32 = 3_000_033;
const SHROUDED: u32 = 3_000_034;
/// Camellia gives a different quest; talking to her cannot substitute for Arestol.
const AIDING: u32 = 3_000_380;
/// The hollow retail middle records this slice deliberately leaves disabled.
const SKIPPED: [u32; 2] = [3_000_030, 3_000_031];
const ADVENTURER: i32 = 1;
const MINER: i32 = 14;
const BRAWLER: i32 = 43;
const REWARD_COINS: u32 = 26; // the wiki's reward cell, both quests
const REWARD_XP: u32 = 225; // L926: wiki stars (3000033 and 3000034 both pay 225)
const RUMORS_INTRO: u32 = 90_725;
const RUMORS_TITLE: u32 = 90_726;
const RUMORS_DESCRIPTION: u32 = 90_727;
const RUMORS_END: u32 = 90_728;
const SHROUDED_INTRO: u32 = 90_770;
const SHROUDED_TITLE: u32 = 90_771;
const SHROUDED_DESCRIPTION: u32 = 90_772;
const SHROUDED_END: u32 = 90_773;
/// Sergeant Cargug's shipped `legacy_data` position in `npcs/briarwood.json`.
const CARGUG_POSITION: [f32; 3] = [-487.5454, -75.8251, 2242.396];
/// Arch Druid Camellia's shipped `legacy_data` position in `npcs/shrouded_glade.json`.
const CAMELLIA_POSITION: [f32; 3] = [103.6414, 69.12641, 1235.769];
const FREIDI: u64 = 9_500_000_133;
const SPANO: u64 = 9_500_000_199;
const GRIMPLE: u64 = 100_000_002_575; // drawn GUID, not the quest key
const ARESTOL: u64 = 9_500_000_651;
const SCOUTS: [[f32; 3]; 3] = [
    [-863.0691, -50.1183, 1693.511],
    [-817.5608, -52.5067, 1912.6678],
    [-671.2023, -51.3755, 1829.59],
];

fn character(guid: u64, position: [f32; 3]) -> CharacterState {
    character_at_for(guid, 0, position)
}

fn geoffrey_position() -> [f32; 3] {
    content_position("sanctuary.json", GEOFFREY)
}

fn quest_record(id: u32) -> Value {
    read_json(&content_dir().join("quests/adventurer.json"))["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["id"].as_u64() == Some(u64::from(id)))
        .cloned()
        .unwrap_or_else(|| panic!("quest {id} is authored"))
}

fn npc_row(file: &str, npc_id: u64) -> Value {
    read_json(&content_dir().join("npcs").join(file))["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["npc_id"].as_u64() == Some(npc_id))
        .cloned()
        .unwrap_or_else(|| panic!("NPC {npc_id} is authored in {file}"))
}

fn row_position(row: &Value) -> [f32; 3] {
    serde_json::from_value(row["position"].clone()).expect("finite NPC position")
}

/// The completed save state of the chapter's earlier playable records. Their own
/// runs (E1's wolf field, E4's T282 battle) are pinned by T279/T330; this slice
/// seeds only the prerequisite state and lets the production loader validate
/// every counter when the catalogue binds.
fn completed(character_id: u64, entries: &[(u32, Vec<u32>)]) -> QuestState {
    let quests = entries
        .iter()
        .map(|(id, counts)| {
            (
                *id,
                QuestProgress {
                    status: QuestStatus::Completed,
                    counts: counts.clone(),
                },
            )
        })
        .collect();
    QuestState {
        version: 1,
        character_id,
        quests,
        pending_offer: None,
        pending_turnin: None,
        pending_turnin_actor: None,
        selected_quest_id: None,
        auto_switch_selected: false,
        repeats: Default::default(),
        rescues: Vec::new(),
        provisioned: Default::default(),
        treats: None,
        party_runs: Default::default(),
    }
}

/// E1 and E4 completed, so Geoffrey's next eligible record is E5.
fn chapter_prerequisites(character_id: u64) -> QuestState {
    completed(
        character_id,
        &[(MISSING_SISTERS, vec![1, 3, 1]), (THIEVERY, vec![1, 1])],
    )
}

fn player(fixture: &Fixture, character_id: u64, npc_quests: QuestState) -> Gameplay {
    player_with_coins(fixture, character_id, npc_quests, None)
}

/// As [`player`], with an optional wallet override so a near-cap refusal can be
/// driven through the same production turn-in path.
fn player_with_coins(
    fixture: &Fixture,
    character_id: u64,
    npc_quests: QuestState,
    coins: Option<u32>,
) -> Gameplay {
    let base = Gameplay::load(fixture.path(), None).expect("the reference opening content loads");
    let mut state = base.state();
    state.npc_quests = Some(npc_quests);
    if let Some(coins) = coins {
        state.inventory.coins = coins;
    }
    state.profiles = Some(ProfileState {
        version: 1,
        active: ADVENTURER,
        unlocked: [ADVENTURER, MINER, BRAWLER].into_iter().collect(),
        experience: BTreeMap::new(),
    });
    fixture.game_as(character_id, Some(state))
}

/// The real save envelope: `game_store::save` -> `load_or_create` -> the same
/// split-catalogue bind a login performs.
fn save_and_reload(
    fixture: &Fixture,
    character_id: u64,
    game: &Gameplay,
    at: &CharacterState,
    name: &str,
) -> Gameplay {
    let path = fixture.path().join(name);
    game_store::save(
        &path,
        &Snapshot {
            character: at.clone(),
            gameplay: Some(game.state()),
            pets: None,
        },
    )
    .expect("the character save writes");
    let snapshot = game_store::load_or_create(&path, at.clone()).expect("the character save loads");
    let reloaded = fixture.game_as(character_id, snapshot.gameplay);
    assert_eq!(
        saved(&reloaded),
        saved(game),
        "the save round trip preserved the serialized state"
    );
    reloaded
}

fn offer_packet(outcome: &Outcome, quest: u32) -> &[u8] {
    outcome
        .replies
        .iter()
        .find(|packet| has_family(packet, 49, 1, Some(quest)))
        .map(Vec::as_slice)
        .unwrap_or_else(|| panic!("quest {quest} was not offered"))
}

fn decoded_offer(outcome: &Outcome, quest: u32) -> QuestOfferPacket49_1 {
    decode_quest_offer_49_1(offer_packet(outcome, quest)).expect("the 49/1 offer decodes")
}

/// A Talk to Geoffrey and the 26/6 that releases the held 49/13.
fn open_end_screen(
    game: &mut Gameplay,
    at: &CharacterState,
    quest: u32,
    end_text: u32,
    now: u64,
) -> Vec<u8> {
    let dialogue = talk(game, at, GEOFFREY, now);
    assert!(
        dialogue
            .replies
            .iter()
            .any(|packet| packet.starts_with(&[26, 0, 3, 0])),
        "Geoffrey opens the 26/3 dialogue"
    );
    assert!(
        !dialogue
            .replies
            .iter()
            .any(|packet| has_family(packet, 49, 13, None)),
        "the end screen waits for the client's 26/6 choice"
    );
    release_end_screen(game, at, quest, GEOFFREY, end_text, now + 2)
}

/// Walk each opening, then speak to its guard. Keep the packets for the no-dev-command check.
fn scout_route(game: &mut Gameplay, now: &mut u64) -> Vec<Vec<u8>> {
    let mut replies = Vec::new();
    for (i, (actor, body)) in [(FREIDI, 91225), (SPANO, 91229), (GRIMPLE, 91233)].into_iter().enumerate() {
        let id = i as u32 * 2 + 1;
        let at = character(CHARACTER, SCOUTS[i]);
        *now += 100;
        let visit = game.on_location(&at, *now).unwrap();
        assert!(objective_update(&visit, RUMORS, id, 1));
        assert!(objective_complete(&visit, RUMORS, id));
        assert!(objective_activated(&visit, RUMORS, id + 1));
        replies.extend(visit.replies);
        assert!(!game.on_location(&at, *now + 1).unwrap().changed, "duplicate scout");
        let position = if actor == GRIMPLE {
            [-666.5224, -50.62776, 1828.201]
        } else {
            content_position("briarwood.json", actor)
        };
        let at_guard = character(CHARACTER, position);
        let page = talk(game, &at_guard, actor, *now + 10);
        assert_eq!(npc_quest_chain::dialogue_body(&page), body);
        assert_eq!(counts(game, RUMORS)[id as usize], 0, "wait for the answer");
        replies.extend(page.replies);
        let answer = send(game, &at_guard, &npc_quest_chain::dialogue_choice(1), *now + 20);
        assert!(objective_complete(&answer, RUMORS, id + 1));
        assert!(objective_activated(&answer, RUMORS, id + 2));
        replies.extend(answer.replies);
    }
    assert_eq!(counts(game, RUMORS), [1, 1, 1, 1, 1, 1, 0]);
    replies
}

/// Accept, scout and turn in E5, collecting every production reply the path sent.
fn complete_rumors(
    game: &mut Gameplay,
    at_geoffrey: &CharacterState,
    now: &mut u64,
) -> Vec<Vec<u8>> {
    let mut replies = Vec::new();
    let offered = offer(game, at_geoffrey, GEOFFREY, RUMORS, *now);
    replies.extend(offered.replies);
    *now += 2;
    let accepted = accept(game, at_geoffrey, RUMORS, *now);
    replies.extend(accepted.replies);
    replies.extend(scout_route(game, now));
    *now += 100;
    let end = open_end_screen(game, at_geoffrey, RUMORS, RUMORS_END, *now);
    assert_eq!(end_screen_reward(&end), (REWARD_COINS, REWARD_XP));
    replies.push(end);
    *now += 100;
    let paid = finish_quest(
        game,
        at_geoffrey,
        RUMORS,
        ADVENTURER,
        REWARD_COINS,
        REWARD_XP,
        *now,
    );
    replies.extend(paid.replies);
    *now += 100;
    replies
}

fn capture(game: &Gameplay) -> (GameplayState, Vec<u8>) {
    (game.state(), saved(game))
}

fn assert_unchanged(game: &Gameplay, before: &(GameplayState, Vec<u8>), label: &str) {
    assert_eq!(
        &game.state(),
        &before.0,
        "{label} changed the gameplay state"
    );
    assert_eq!(&saved(game), &before.1, "{label} changed the save bytes");
}

#[test]
fn rumors_of_briarwood_is_offered_after_thugamugs_thievery() {
    let record = quest_record(RUMORS);
    assert_eq!(record["enabled"], json!(true));
    assert_eq!(record["title_string_id"], json!(RUMORS_TITLE));
    assert_eq!(record["description_string_id"], json!(RUMORS_DESCRIPTION));
    assert_eq!(record["intro_text_string_id"], json!(RUMORS_INTRO));
    assert_eq!(record["end_text_string_id"], json!(RUMORS_END));
    assert_eq!(record["giver_npc_id"], json!(GEOFFREY));
    assert_eq!(record["prerequisite_quest_ids"], json!([THIEVERY]));
    let objectives = record["objectives"].as_array().unwrap();
    assert_eq!(objectives.len(), 7);
    assert_eq!(objectives[6]["npc_id"], json!(GEOFFREY));
    for objective in objectives {
        assert!(
            objective["source"]
                .as_array()
                .is_some_and(|source| !source.is_empty()),
            "every objective carries provenance"
        );
    }
    let rewards = record["rewards"].as_array().unwrap();
    assert_eq!(rewards.len(), 1);
    assert_eq!(rewards[0]["coins"], json!(REWARD_COINS));
    assert_eq!(rewards[0]["items"], json!([]));
    assert_eq!(rewards[0]["job_xp"], json!({"1": REWARD_XP}));
    assert!(
        rewards[0]["source"]
            .as_array()
            .is_some_and(|source| !source.is_empty()),
        "the reward row carries provenance"
    );

    // E4 stays enabled; E2/E3 stay disabled and hollow, so the chain can only be
    // E4 -> E5 rather than E2/E3 -> E5.
    assert_eq!(quest_record(THIEVERY)["enabled"], json!(true));
    for skipped in SKIPPED {
        let row = quest_record(skipped);
        assert_eq!(row["enabled"], json!(false), "{skipped} must stay disabled");
        assert_eq!(row["objectives"], json!([]));
        // L926: wiki stars. A hollow stub gains only its star reward: 225 Adventurer XP, no
        // coins or items.
        let rewards = row["rewards"].as_array().unwrap();
        assert_eq!(rewards.len(), 1);
        assert_eq!(rewards[0]["coins"], json!(0));
        assert_eq!(rewards[0]["items"], json!([]));
        assert_eq!(rewards[0]["job_xp"], json!({"1": 225}));
    }

    // Before E4 completes, Geoffrey's next tell is E4 itself, never E5.
    let fixture = Fixture::minimal(CHARACTER);
    let at = character(CHARACTER, geoffrey_position());
    let mut game = player(
        &fixture,
        CHARACTER,
        completed(CHARACTER, &[(MISSING_SISTERS, vec![1, 3, 1])]),
    );
    let mut now = 1_000;
    let offered = offer(&mut game, &at, GEOFFREY, THIEVERY, now);
    assert!(
        !offered
            .replies
            .iter()
            .any(|packet| has_family(packet, 49, 1, Some(RUMORS))),
        "E5 must not be offered before E4 completes"
    );

    // After E4 completes, one 26/8 -> 26/10 -> 26/6 opens the 49/1 for E5 and not E6.
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = player(&fixture, CHARACTER, chapter_prerequisites(CHARACTER));
    now = 1_000;
    let offered = offer(&mut game, &at, GEOFFREY, RUMORS, now);
    let decoded = decoded_offer(&offered, RUMORS);
    assert_eq!(decoded.intro_text_string_id, RUMORS_INTRO);
    assert_eq!(decoded.name_string_id, RUMORS_TITLE);
    assert_eq!(decoded.description_string_id, RUMORS_DESCRIPTION);
    assert!(
        !offered
            .replies
            .iter()
            .any(|packet| has_family(packet, 49, 1, Some(SHROUDED))),
        "E6 must wait for E5 to complete"
    );
    assert_eq!(pending_offer(&game), Some(RUMORS));
    assert_eq!(quest_status(&game, RUMORS), QuestStatus::Offered);
    assert!(
        game.state()
            .npc_quests
            .as_ref()
            .unwrap()
            .quests
            .get(&SHROUDED)
            .is_none(),
        "E6 has no progress before E5 completes"
    );
}

#[test]
fn two_counter_scout_saves_keep_their_report_and_never_reopen_a_paid_reward() {
    let fixture = Fixture::minimal(CHARACTER);
    for (old, status, pending, expected) in [
        ([0, 0], QuestStatus::Active, false, [0; 7]),
        ([1, 0], QuestStatus::Active, false, [1, 1, 1, 1, 1, 1, 0]),
        ([1, 1], QuestStatus::Active, true, [1; 7]),
        ([1, 1], QuestStatus::Completed, false, [1; 7]),
    ] {
        let mut state = chapter_prerequisites(CHARACTER);
        state.quests.insert(RUMORS, QuestProgress { status: status.clone(), counts: old.to_vec() });
        state.pending_turnin = pending.then_some(RUMORS);
        state.pending_turnin_actor = pending.then_some(GEOFFREY);
        let mut game = player(&fixture, CHARACTER, state);
        assert_eq!(counts(&game, RUMORS), expected);
        assert_eq!(pending_turnin(&game), pending.then_some(RUMORS));
        assert_eq!(quest_status(&game, RUMORS), status);
        let at = character(CHARACTER, geoffrey_position());
        if pending {
            let card = open_end_screen(&mut game, &at, RUMORS, RUMORS_END, 1000);
            assert_eq!(end_screen_reward(&card), (REWARD_COINS, REWARD_XP));
        } else {
            assert_packet_changes_nothing(&mut game, &at, &quest_end_reply(RUMORS), 1000, "not payable");
        }
    }
}

#[test]
fn the_briarwood_scout_and_return_pay_once_and_survive_reload() {
    let fixture = Fixture::minimal(CHARACTER);
    let at_geoffrey = character(CHARACTER, geoffrey_position());
    let mut game = player(&fixture, CHARACTER, chapter_prerequisites(CHARACTER));
    let mut now = 1_000;

    offer(&mut game, &at_geoffrey, GEOFFREY, RUMORS, now);
    accept(&mut game, &at_geoffrey, RUMORS, now + 2);
    assert_eq!(counts(&game, RUMORS), [0; 7]);

    // Mid-quest reconnect: the accepted quest and its zero counters survive.
    let mut game = save_and_reload(
        &fixture,
        CHARACTER,
        &game,
        &at_geoffrey,
        "rumors-mid-quest.json",
    );
    assert_eq!(quest_status(&game, RUMORS), QuestStatus::Active);
    assert_eq!(counts(&game, RUMORS), [0; 7]);

    let reminder = talk(&mut game, &at_geoffrey, GEOFFREY, now + 10);
    assert_eq!(npc_quest_chain::dialogue_body(&reminder), 390503);
    scout_route(&mut game, &mut now);

    // Geoffrey completes the report and holds 49/13 until the player's reply.
    now += 100;
    let talked = talk(&mut game, &at_geoffrey, GEOFFREY, now);
    assert!(talked.changed, "the return Talk advances E5");
    assert_eq!(counts(&game, RUMORS), [1; 7]);
    assert_eq!(pending_turnin(&game), Some(RUMORS));
    assert!(
        !talked
            .replies
            .iter()
            .any(|packet| has_family(packet, 49, 13, None)),
        "the end screen waits for the client's 26/6"
    );
    let coins_before_pay = coins(&game);

    // Pending turn-in reconnect: the saved pending screen reopens at Geoffrey.
    let mut game = save_and_reload(
        &fixture,
        CHARACTER,
        &game,
        &at_geoffrey,
        "rumors-pending.json",
    );
    assert_eq!(pending_turnin(&game), Some(RUMORS));
    assert_eq!(counts(&game, RUMORS), [1; 7]);
    now += 100;
    let end = open_end_screen(&mut game, &at_geoffrey, RUMORS, RUMORS_END, now);
    assert_eq!(end_screen_reward(&end), (REWARD_COINS, REWARD_XP));
    assert_eq!(
        coins(&game),
        coins_before_pay,
        "the end screen alone pays nothing"
    );

    // A job switch before 49/14 must not move the configured profile-1 XP.
    now += 100;
    let switched = send(&mut game, &at_geoffrey, &select_job(MINER), now);
    assert!(switched.changed, "the Miner outfit is selectable");
    assert_eq!(active_job(&game), MINER);
    let adventurer_before = profile_xp(&game, ADVENTURER);
    let miner_before = profile_xp(&game, MINER);
    let brawler_before = profile_xp(&game, BRAWLER);
    let coins_before = coins(&game);
    let items_before = game.state().inventory.items.clone();
    finish_quest(
        &mut game,
        &at_geoffrey,
        RUMORS,
        ADVENTURER,
        REWARD_COINS,
        REWARD_XP,
        now + 100,
    );
    assert_eq!(profile_xp(&game, ADVENTURER), adventurer_before + REWARD_XP);
    assert_eq!(profile_xp(&game, MINER), miner_before);
    assert_eq!(profile_xp(&game, BRAWLER), brawler_before);
    assert_eq!(coins(&game), coins_before + REWARD_COINS);
    assert_eq!(
        game.state().inventory.items,
        items_before,
        "the chapter grants no item"
    );
    assert_eq!(quest_status(&game, RUMORS), QuestStatus::Completed);
    assert_eq!(pending_turnin(&game), None);

    // The completed payout survives the save, and a replayed 49/14 pays nothing.
    let mut reloaded = save_and_reload(
        &fixture,
        CHARACTER,
        &game,
        &at_geoffrey,
        "rumors-completed.json",
    );
    assert_eq!(quest_status(&reloaded, RUMORS), QuestStatus::Completed);
    assert_eq!(coins(&reloaded), coins_before + REWARD_COINS);
    assert_eq!(
        profile_xp(&reloaded, ADVENTURER),
        adventurer_before + REWARD_XP
    );
    let before = capture(&reloaded);
    assert_packet_changes_nothing(
        &mut reloaded,
        &at_geoffrey,
        &quest_end_reply(RUMORS),
        now + 200,
        "a replayed 49/14 after the payout",
    );
    assert_unchanged(&reloaded, &before, "a replayed 49/14 after the payout");
    assert_eq!(pending_turnin(&reloaded), None);
}

#[test]
fn shrouded_history_is_offered_after_the_briarwood_scout() {
    let record = quest_record(SHROUDED);
    assert_eq!(record["enabled"], json!(true));
    assert_eq!(record["title_string_id"], json!(SHROUDED_TITLE));
    assert_eq!(record["description_string_id"], json!(SHROUDED_DESCRIPTION));
    assert_eq!(record["intro_text_string_id"], json!(SHROUDED_INTRO));
    assert_eq!(record["end_text_string_id"], json!(SHROUDED_END));
    assert_eq!(record["giver_npc_id"], json!(GEOFFREY));
    assert_eq!(record["prerequisite_quest_ids"], json!([RUMORS]));
    let objectives = record["objectives"].as_array().unwrap();
    assert_eq!(objectives.len(), 2);
    assert_eq!(objectives[0]["kind"], json!("talk_to_npc"));
    assert_eq!(objectives[0]["npc_id"], json!(ARESTOL));
    assert_eq!(objectives[0]["text_string_id"], json!(90778));
    assert_eq!(objectives[1]["kind"], json!("talk_to_npc"));
    assert_eq!(objectives[1]["npc_id"], json!(GEOFFREY));
    for objective in objectives {
        assert!(
            objective["source"]
                .as_array()
                .is_some_and(|source| !source.is_empty()),
            "every objective carries provenance"
        );
    }
    let rewards = record["rewards"].as_array().unwrap();
    assert_eq!(rewards.len(), 1);
    assert_eq!(rewards[0]["coins"], json!(REWARD_COINS));
    assert_eq!(rewards[0]["items"], json!([]));
    assert_eq!(rewards[0]["job_xp"], json!({"1": REWARD_XP}));

    let camellia = npc_row("shrouded_glade.json", CAMELLIA);
    assert_eq!(camellia["name"], json!("Arch Druid Camellia"));
    assert_eq!(camellia["placement"], json!("legacy_data"));
    assert_eq!(row_position(&camellia), CAMELLIA_POSITION);

    let fixture = Fixture::minimal(CHARACTER);
    let at_geoffrey = character(CHARACTER, geoffrey_position());
    let at_camellia = character(CHARACTER, CAMELLIA_POSITION);
    let mut game = player(&fixture, CHARACTER, chapter_prerequisites(CHARACTER));
    let mut now = 1_000;

    // Before E5 completes, Geoffrey's next tell is E5; E6 is not offered.
    let offered = offer(&mut game, &at_geoffrey, GEOFFREY, RUMORS, now);
    assert!(
        !offered
            .replies
            .iter()
            .any(|packet| has_family(packet, 49, 1, Some(SHROUDED))),
        "E6 must not be offered before E5 completes"
    );
    accept(&mut game, &at_geoffrey, RUMORS, now + 2);

    // Complete E5 through its real scout and turn-in.
    scout_route(&mut game, &mut now);
    now += 100;
    let end = open_end_screen(&mut game, &at_geoffrey, RUMORS, RUMORS_END, now);
    assert_eq!(end_screen_reward(&end), (REWARD_COINS, REWARD_XP));
    now += 100;
    finish_quest(
        &mut game,
        &at_geoffrey,
        RUMORS,
        ADVENTURER,
        REWARD_COINS,
        REWARD_XP,
        now,
    );
    assert_eq!(quest_status(&game, RUMORS), QuestStatus::Completed);

    // Now E6 is the next eligible tell at Geoffrey.
    now += 100;
    let offered = offer(&mut game, &at_geoffrey, GEOFFREY, SHROUDED, now);
    let decoded = decoded_offer(&offered, SHROUDED);
    assert_eq!(decoded.intro_text_string_id, SHROUDED_INTRO);
    assert_eq!(decoded.name_string_id, SHROUDED_TITLE);
    assert_eq!(decoded.description_string_id, SHROUDED_DESCRIPTION);
    accept(&mut game, &at_geoffrey, SHROUDED, now + 2);
    assert_eq!(counts(&game, SHROUDED), [0, 0]);

    // Mid-quest reconnect: the druid step is still waiting.
    let mut game = save_and_reload(
        &fixture,
        CHARACTER,
        &game,
        &at_geoffrey,
        "shrouded-mid-quest.json",
    );
    assert_eq!(quest_status(&game, SHROUDED), QuestStatus::Active);
    assert_eq!(counts(&game, SHROUDED), [0, 0]);

    let reminder = talk(&mut game, &at_geoffrey, GEOFFREY, now + 10);
    assert_eq!(npc_quest_chain::dialogue_body(&reminder), 390507);
    // Camellia still offers Aiding our Allies but cannot advance the historian step.
    now += 100;
    offer(&mut game, &at_camellia, CAMELLIA, AIDING, now);
    accept(&mut game, &at_camellia, AIDING, now + 2);
    assert_eq!(counts(&game, SHROUDED), [0, 0]);
    let at_arestol = character(CHARACTER, content_position("shrouded_glade.json", ARESTOL));
    let first = talk(&mut game, &at_arestol, ARESTOL, now + 10);
    assert_eq!(npc_quest_chain::dialogue_body(&first), 91245);
    let next = npc_quest_chain::dialogue_choice(1);
    let second = send(&mut game, &at_arestol, &next, now + 20);
    assert_eq!(npc_quest_chain::dialogue_body(&second), 91247);
    assert_eq!(counts(&game, SHROUDED), [0, 0]);
    let talked = send(&mut game, &at_arestol, &next, now + 30);
    assert_eq!(counts(&game, SHROUDED), [1, 0]);
    assert!(objective_update(&talked, SHROUDED, 1, 1));
    assert!(objective_complete(&talked, SHROUDED, 1));
    assert!(objective_activated(&talked, SHROUDED, 2));
    let mut repeat_now = now + 40;
    assert_no_offer(&mut game, &at_arestol, ARESTOL, &mut repeat_now, "repeat historian Talk");
    assert_eq!(counts(&game, SHROUDED), [1, 0]);

    // Return Talk to Geoffrey completes objective 2 and holds the 49/13.
    now += 100;
    let talked = talk(&mut game, &at_geoffrey, GEOFFREY, now);
    assert!(talked.changed, "the return Talk advances E6");
    assert_eq!(counts(&game, SHROUDED), [1, 1]);
    assert_eq!(pending_turnin(&game), Some(SHROUDED));

    // Pending turn-in reconnect: the screen reopens at Geoffrey and pays once.
    let mut game = save_and_reload(
        &fixture,
        CHARACTER,
        &game,
        &at_geoffrey,
        "shrouded-pending.json",
    );
    assert_eq!(pending_turnin(&game), Some(SHROUDED));
    now += 100;
    let end = open_end_screen(&mut game, &at_geoffrey, SHROUDED, SHROUDED_END, now);
    assert_eq!(end_screen_reward(&end), (REWARD_COINS, REWARD_XP));
    let coins_before = coins(&game);
    let xp_before = profile_xp(&game, ADVENTURER);
    let items_before = game.state().inventory.items.clone();
    now += 100;
    finish_quest(
        &mut game,
        &at_geoffrey,
        SHROUDED,
        ADVENTURER,
        REWARD_COINS,
        REWARD_XP,
        now,
    );
    assert_eq!(coins(&game), coins_before + REWARD_COINS);
    assert_eq!(profile_xp(&game, ADVENTURER), xp_before + REWARD_XP);
    assert_eq!(game.state().inventory.items, items_before);
    assert_eq!(quest_status(&game, SHROUDED), QuestStatus::Completed);
    assert_eq!(pending_turnin(&game), None);

    // The completed chapter survives a real save; replaying 49/14 pays nothing.
    let mut reloaded = save_and_reload(
        &fixture,
        CHARACTER,
        &game,
        &at_geoffrey,
        "shrouded-completed.json",
    );
    assert_eq!(quest_status(&reloaded, SHROUDED), QuestStatus::Completed);
    assert_eq!(coins(&reloaded), coins_before + REWARD_COINS);
    assert_eq!(profile_xp(&reloaded, ADVENTURER), xp_before + REWARD_XP);
    let before = capture(&reloaded);
    assert_packet_changes_nothing(
        &mut reloaded,
        &at_geoffrey,
        &quest_end_reply(SHROUDED),
        now + 200,
        "a replayed 49/14 after the payout",
    );
    assert_unchanged(&reloaded, &before, "a replayed 49/14 after the payout");
}

#[test]
fn a_wrong_position_or_npc_or_forged_turn_in_changes_nothing() {
    let fixture = Fixture::minimal(CHARACTER);
    let at_geoffrey = character(CHARACTER, geoffrey_position());
    let at_cargug = character(CHARACTER, CARGUG_POSITION);
    let mut game = player(&fixture, CHARACTER, chapter_prerequisites(CHARACTER));
    let mut now = 1_000;
    offer(&mut game, &at_geoffrey, GEOFFREY, RUMORS, now);
    accept(&mut game, &at_geoffrey, RUMORS, now + 2);

    let mut outside = SCOUTS[0];
    outside[0] += 4.0;
    let outside = character(CHARACTER, outside);
    let before = capture(&game);
    let moved = game
        .on_location(&outside, now + 10)
        .expect("the outside position is accepted");
    assert!(!moved.changed, "a position outside 8 m is not the scout");
    assert_unchanged(&game, &before, "outside the entrance radius");
    assert_eq!(counts(&game, RUMORS), [0; 7]);

    // The same point in the NPC row's authored regional zone is not the open-world
    // anchor. (The visit objective is authored in local zone 0.)
    let mut wrong_zone = character(CHARACTER, SCOUTS[0]);
    wrong_zone.zone_id = 2;
    let before = capture(&game);
    let moved = game
        .on_location(&wrong_zone, now + 20)
        .expect("the regional-zone position is accepted");
    assert!(!moved.changed, "another zone is not the scout anchor");
    assert_unchanged(&game, &before, "a visit in another zone");
    assert_eq!(counts(&game, RUMORS), [0; 7]);

    // Neither the old shortcut nor a later opening is the entrance.
    for wrong in [at_cargug.clone(), character(CHARACTER, SCOUTS[2])] {
        assert!(!game.on_location(&wrong, now + 3).unwrap().changed);
    }
    let before = capture(&game);
    assert_no_offer(
        &mut game,
        &at_cargug,
        CARGUG,
        &mut now,
        "a nearby non-target NPC",
    );
    assert_unchanged(&game, &before, "a nearby non-target NPC");
    assert_eq!(counts(&game, RUMORS), [0; 7]);

    // Forged accepts and premature turn-ins are clean refusals.
    let before = capture(&game);
    assert_packet_changes_nothing(
        &mut game,
        &at_geoffrey,
        &quest_reply(RUMORS, true),
        now + 30,
        "a forged 49/2",
    );
    assert_unchanged(&game, &before, "a forged 49/2");

    let before = capture(&game);
    assert_packet_changes_nothing(
        &mut game,
        &at_geoffrey,
        &quest_end_reply(RUMORS),
        now + 40,
        "a 49/14 before the scout",
    );
    assert_unchanged(&game, &before, "a 49/14 before the scout");

    let before = capture(&game);
    assert_packet_changes_nothing(
        &mut game,
        &at_geoffrey,
        &quest_end_reply(SHROUDED),
        now + 50,
        "a 49/14 for an unstarted quest",
    );
    assert_unchanged(&game, &before, "a 49/14 for an unstarted quest");

    // After the scout but before the return Talk the quest is not ready yet.
    scout_route(&mut game, &mut now);
    let before = capture(&game);
    assert_packet_changes_nothing(
        &mut game,
        &at_geoffrey,
        &quest_end_reply(RUMORS),
        now + 10,
        "a premature 49/14",
    );
    assert_unchanged(&game, &before, "a premature 49/14");
    assert_eq!(counts(&game, RUMORS), [1, 1, 1, 1, 1, 1, 0]);

    // A near-cap wallet makes the content's 26-coin grant overflow the client's
    // i32 coin field. The refusal must not pay XP or an item, must leave the
    // pending screen retryable, and must not change one serialized byte. (No
    // reward row has an item, so bag capacity is not consulted by this grant.)
    let near_cap = i32::MAX as u32 - (REWARD_COINS - 1);
    let mut capped = player_with_coins(
        &fixture,
        CHARACTER,
        chapter_prerequisites(CHARACTER),
        Some(near_cap),
    );
    let mut capped_now = 1_000;
    offer(&mut capped, &at_geoffrey, GEOFFREY, RUMORS, capped_now);
    accept(&mut capped, &at_geoffrey, RUMORS, capped_now + 2);
    scout_route(&mut capped, &mut capped_now);
    let talked = talk(&mut capped, &at_geoffrey, GEOFFREY, capped_now + 200);
    assert!(talked.changed);
    assert_eq!(pending_turnin(&capped), Some(RUMORS));
    let items_before = capped.state().inventory.items.clone();
    let before = capture(&capped);
    let _ = capped.handle_in_world(&quest_end_reply(RUMORS), &at_geoffrey, capped_now + 300);
    assert_eq!(coins(&capped), near_cap, "a refused grant pays no coins");
    assert_eq!(
        profile_xp(&capped, ADVENTURER),
        0,
        "a refused grant pays no XP"
    );
    assert_eq!(
        capped.state().inventory.items,
        items_before,
        "a refused grant pays no item"
    );
    assert_eq!(quest_status(&capped, RUMORS), QuestStatus::Active);
    assert_eq!(
        pending_turnin(&capped),
        Some(RUMORS),
        "the pending screen stays retryable"
    );
    assert_unchanged(&capped, &before, "an overflowing reward grant");
}

#[test]
fn two_players_each_own_the_chain() {
    let fixture = Fixture::minimal(CHARACTER);
    let a_at = character(CHARACTER, geoffrey_position());
    let b_at = character(OTHER, geoffrey_position());
    let mut a = player(&fixture, CHARACTER, chapter_prerequisites(CHARACTER));
    let mut b = player(&fixture, OTHER, completed(OTHER, &[]));

    // B is a fresh Adventurer: E5 is neither offered nor paid to B by A's run.
    let b_before = capture(&b);
    let mut now = 1_000;
    complete_rumors(&mut a, &a_at, &mut now);
    assert_eq!(quest_status(&a, RUMORS), QuestStatus::Completed);
    assert_unchanged(&b, &b_before, "A's chapter");
    assert!(
        b.state()
            .npc_quests
            .as_ref()
            .unwrap()
            .quests
            .get(&RUMORS)
            .is_none(),
        "A's accepted chain is not B's"
    );
    let b_coins = coins(&b);
    let b_xp = profile_xp(&b, ADVENTURER);

    // B's own first tell is E1; A's completed E5 is not offered.
    let offered = offer(&mut b, &b_at, GEOFFREY, MISSING_SISTERS, now + 100);
    assert!(
        !offered
            .replies
            .iter()
            .any(|packet| has_family(packet, 49, 1, Some(RUMORS))),
        "A's completion must not open E5 for B"
    );
    assert_eq!(coins(&b), b_coins, "A's payout did not pay B");
    assert_eq!(profile_xp(&b, ADVENTURER), b_xp);
}

#[test]
fn the_chapter_uses_no_dev_commands_and_leaves_the_character_free() {
    let fixture = Fixture::minimal(CHARACTER);
    let at_geoffrey = character(CHARACTER, geoffrey_position());
    let mut game = player(&fixture, CHARACTER, chapter_prerequisites(CHARACTER));
    let mut now = 1_000;
    let coins_before = coins(&game);
    let xp_before = profile_xp(&game, ADVENTURER);
    let items_before = game.state().inventory.items.clone();

    // Only the production quest/menu packets drive the chapter: no realm chat
    // command, no dev teleport, no `realm level`/`realm coins`.
    let replies = complete_rumors(&mut game, &at_geoffrey, &mut now);
    for packet in &replies {
        assert!(
            !packet.starts_with(&[38, 0, 12, 0]),
            "the chapter must not send a teleport/update-location packet"
        );
    }

    // The turn-in paid exactly its content reward and left nothing open.
    assert_eq!(coins(&game), coins_before + REWARD_COINS);
    assert_eq!(profile_xp(&game, ADVENTURER), xp_before + REWARD_XP);
    assert_eq!(game.state().inventory.items, items_before);
    assert_eq!(quest_status(&game, RUMORS), QuestStatus::Completed);
    assert_eq!(pending_offer(&game), None);
    assert_eq!(pending_turnin(&game), None);
    assert!(
        game.state().encounter.is_none(),
        "the chapter leaves no encounter or battle open"
    );

    // Nothing is pending: an unrelated location event changes nothing.
    let far = character(CHARACTER, [10_000.0, 0.0, 10_000.0]);
    let moved = game
        .on_location(&far, now + 10)
        .expect("an unrelated location is accepted");
    assert!(
        !moved.changed,
        "the finished chapter leaves no pending goal"
    );

    // The character is free to start the next chapter beat.
    let offered = offer(&mut game, &at_geoffrey, GEOFFREY, SHROUDED, now + 100);
    assert_eq!(pending_offer(&game), Some(SHROUDED));
    assert!(
        !offered
            .replies
            .iter()
            .any(|packet| packet.starts_with(&[38, 0, 12, 0])),
        "the next offer is not a teleport"
    );
}
