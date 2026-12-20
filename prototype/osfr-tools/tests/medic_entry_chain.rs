//! F236/T197: the Medic entry chapter — So You Want to be a Medic? (3090001),
//! Operation: Revival (3090002), House Call (3090003) and Take Your Vitamins (3090005).
//!
//! These tests drive the production in-world router
//! (`Gameplay::handle_in_world` -> `gameplay/npc.rs` -> `QuestEngine`), the same
//! path the gateway calls for every in-world request, instead of engine internals.
//! Medic is learned through Nurse Naia's ordinary trainer menu and activated with
//! an ordinary 26/13 selection.
//!
//! Client request/reply layouts used here (verified in the client):
//! - 26/8 NPC interact: constructor `008b6bc0`; u64 target + u8 [0].
//! - 26/10 menu select: constructor `00a36f80`; u64 target + i32 choice.
//! - 26/6 dialogue response: constructor `009f5890`, sender `009f6740`; i32 row
//!   (301 is the quest row).
//! - 49/2 quest reply: constructor `00a86400`, sender `00a97d70`; u32 quest + u8 accept.
//! - 49/14 end reply: constructor `00a864c0`, sender `00a97ef0`; u32 quest.
//! 49/1 offers are read for their quest id at 6..10 and the intro locale id at
//! 10..14 (`QuestOffer` reader `00c7bb60`); 49/13 end screens name the speaker at
//! 6..14, the quest at 14..18 and the end-text locale id at 18..22
//! (`QuestEndPacket::ReadFields` `00c7b990`, resolved by `00984960` in
//! `ShowQuestEndScreen` `00a95420`).
//!
//! Giver reachability matters here: Naia (9000000161) and Greyli Dustywings
//! (9500000488) are legacy_data spawns. Doctor Gordon (9000000073) was an
//! unanchored row that `NpcVisibility` never spawned, so T197 corrected it
//! to its Legacy built-content spawn (FabledRealms.lua:1083, Npcs.json Id=2339);
//! the content test pins that.
//!
//! The 49/13 speaker is the final Talk target: Naia after the Hive, Gordon
//! after the visit to Greyli, and Greyli for Take Your Vitamins.
//!
//! The shared fixture and packet helpers live in `tests/support/npc_quest_chain.rs`.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;

#[path = "support/medic_entry.rs"]
mod medic_entry;

use medic_entry::*;
use npc_quest_chain::*;
use osfr_tools::{
    character_store::CharacterState,
    game_rules::{GameRuleSet, MembershipState},
    game_store,
    gameplay::Gameplay,
    quest_engine::QuestStatus,
};

fn npc_character(npc_id: u64) -> CharacterState {
    npc_character_for(CHARACTER, npc_id)
}

fn npc_character_for(guid: u64, npc_id: u64) -> CharacterState {
    character_at_for(guid, SANCTUARY, content_position("sanctuary.json", npc_id))
}

/// T542: Naia's menu also offers the ungated Become a Medic (3090034); complete it in the
/// saved state so the chapter's Talks at Naia offer only the chapter quests.
fn chapter_game(fixture: &Fixture) -> Gameplay {
    let mut state = fixture.game(None).state();
    seed_quest(&mut state, BECOME_A_MEDIC, QuestStatus::Completed, &[1]);
    fixture.game(Some(state))
}

fn send_error(
    game: &mut Gameplay,
    character: &CharacterState,
    packet: &[u8],
    now: u64,
    label: &str,
) {
    let before = saved(game);
    let refused = game.handle_in_world(packet, character, now);
    // T836/F843: a refused NPC click must stay `Ok`; an `Err` here ends the client's session
    // when the same request rides a combined `[0,25]` datagram, so it is not a refusal.
    assert!(
        refused.is_ok_and(|out| out.replies.is_empty() && !out.changed),
        "{label}: the request must be refused"
    );
    assert_eq!(saved(game), before, "{label}: a refusal changed the save");
}

/// Wire dword 3 of a 49/13 end screen: the NPC end-text locale id.
fn end_text_id(packet: &[u8]) -> u32 {
    u32::from_le_bytes(packet[18..22].try_into().unwrap())
}

fn assert_member_gate(game: &mut Gameplay, naia: &CharacterState, quest: u32, now: &mut u64) {
    game.set_game_rules(GameRuleSet::new(MembershipState::new(false, None), Default::default()));
    assert_no_offer(game, naia, NAIA, now, "nonmember Medic at Naia");
    *now += 10;
    assert_packet_changes_nothing(
        game,
        naia,
        &quest_reply(quest, true),
        *now,
        "nonmember accept",
    );
    game.set_game_rules(GameRuleSet::new(MembershipState::new(true, None), Default::default()));
}

fn reward_counts(game: &Gameplay, items: [i32; 2]) -> [u32; 2] {
    items.map(|id| {
        game.inventory_state()
            .items
            .iter()
            .filter(|item| item.definition_id == id)
            .map(|item| item.count)
            .sum()
    })
}

fn learn_medic(game: &mut Gameplay, character: &CharacterState, now: &mut u64) {
    *now += 10;
    let active_before = active_job(game);
    let menu = interact(game, character, NAIA, *now);
    let learn = menu_option(&menu, LEARN_LABEL);
    *now += 10;
    let learned = send(game, character, &npc_select(NAIA, learn), *now);
    assert!(learned.changed, "Naia's Learn choice must commit");
    assert!(
        game.state()
            .profiles
            .as_ref()
            .unwrap()
            .unlocked
            .contains(&MEDIC),
        "Naia's trainer row must unlock Medic"
    );
    assert_eq!(
        active_job(game),
        active_before,
        "learning a job must not switch to it"
    );
    *now += 10;
    let switched = send(game, character, &select_job(MEDIC), *now);
    assert!(
        switched.changed,
        "Medic selection must activate; its starter outfit has Chest and Legs"
    );
    assert_eq!(active_job(game), MEDIC, "the job gate needs Medic active");
}

fn start_exam(game: &mut Gameplay, character: &CharacterState, now: &mut u64) {
    *now += 10;
    offer_checked(game, character, NAIA, EXAM, *now);
    *now += 10;
    accept(game, character, EXAM, *now);
}

fn complete_exam(game: &mut Gameplay, character: &CharacterState, now: &mut u64) {
    start_exam(game, character, now);
    assert_eq!(medic_xp(game), 0);
    *now += 10;
    let talked = talk(game, character, NAIA, *now);
    assert!(talked.changed, "the exam talk must complete the objective");
    assert_eq!(counts(game, EXAM), vec![1]);
    assert_eq!(pending_turnin(game), Some(EXAM));
    assert!(
        !talked
            .replies
            .iter()
            .any(|packet| packet.starts_with(&[49, 0, 13, 0])),
        "the end screen is held for the 26/6 dialogue choice"
    );
    *now += 10;
    release_end_screen(game, character, EXAM, NAIA, EXAM_END_TEXT, *now);
    *now += 10;
    finish_quest(game, character, EXAM, MEDIC, EXAM_COINS, EXAM_XP, *now);
}

fn complete_vitamins(game: &mut Gameplay, now: &mut u64) {
    let gordon = npc_character(GORDON);
    let greyli = npc_character(GREYLI);
    // T278 enables Palatable Pills (3090004), which Gordon offers before the
    // vitamins. Take that branch out of the offer queue; it stays active so this
    // helper does not pay its reward.
    *now += 10;
    offer(game, &gordon, GORDON, PILLS, *now);
    *now += 10;
    accept(game, &gordon, PILLS, *now);
    *now += 10;
    offer_checked(game, &gordon, GORDON, VITAMINS, *now);
    *now += 10;
    accept(game, &gordon, VITAMINS, *now);
    assert_eq!(medic_xp(game), EXAM_XP + REVIVAL_XP + HOUSE_XP);

    *now += 10;
    let talked = talk(game, &greyli, GREYLI, *now);
    assert!(
        talked.changed,
        "the vitamins talk must complete the objective"
    );
    assert_eq!(counts(game, VITAMINS), vec![1]);
    assert_eq!(pending_turnin(game), Some(VITAMINS));
    *now += 10;
    // A23 (L1190): this quest now says the stock turn-in line 416261 (R).
    release_end_screen(game, &greyli, VITAMINS, GREYLI, 416_261, *now);
    *now += 10;
    finish_quest(
        game,
        &greyli,
        VITAMINS,
        MEDIC,
        VITAMIN_COINS,
        VITAMIN_XP,
        *now,
    );
}

fn medic_xp(game: &Gameplay) -> u32 {
    profile_xp(game, MEDIC)
}

#[test]
fn naia_offers_the_medic_exam_only_to_medics() {
    let fixture = Fixture::new();
    let mut game = chapter_game(&fixture);
    let mut now = 1_000;
    let naia = npc_character(NAIA);

    // Brawler active: the job 11 gate must hide the exam.
    assert_ne!(active_job(&game), BRAWLER);
    let switched = send(&mut game, &naia, &select_job(BRAWLER), now);
    assert!(switched.changed, "Brawler must be selectable");
    assert_eq!(active_job(&game), BRAWLER);
    assert_no_offer(&mut game, &naia, NAIA, &mut now, "Brawler at Naia");
    assert!(
        !game
            .state()
            .npc_quests
            .as_ref()
            .unwrap()
            .quests
            .contains_key(&EXAM),
        "a Brawler must not receive the Medic exam"
    );

    // A forged 49/2 accept for an offer the client never received changes nothing.
    let forged = send(&mut game, &naia, &quest_reply(EXAM, true), now + 1);
    assert!(!forged.changed);
    assert!(
        forged
            .replies
            .iter()
            .all(|packet| !has_family(packet, 49, 3, Some(EXAM)))
    );
    assert!(
        !game
            .state()
            .npc_quests
            .as_ref()
            .unwrap()
            .quests
            .contains_key(&EXAM)
    );

    // The ordinary NPC menu teaches and activates Medic.
    now += 10;
    learn_medic(&mut game, &naia, &mut now);
    offer_checked(&mut game, &naia, NAIA, EXAM, now + 10);

    let quests = game.state().npc_quests.unwrap().quests;
    assert!(!quests.contains_key(&REVIVAL), "Revival must wait for the exam");
    assert!(!quests.contains_key(&HOUSE_CALL), "House Call must wait for Revival");
}

#[test]
fn exam_and_house_call_complete_in_order() {
    let fixture = Fixture::new();
    let mut game = chapter_game(&fixture);
    let mut now = 2_000;
    let naia = npc_character(NAIA);
    let gordon = npc_character(GORDON);
    let greyli = npc_character(GREYLI);
    learn_medic(&mut game, &naia, &mut now);
    let coins_before = coins(&game);

    start_exam(&mut game, &naia, &mut now);
    assert_eq!(counts(&game, EXAM), vec![0]);
    assert_eq!(pending_turnin(&game), None);
    assert!(
        !game
            .state()
            .npc_quests
            .as_ref()
            .unwrap()
            .quests
            .contains_key(&HOUSE_CALL),
        "House Call must not be offered while the exam runs"
    );
    assert_eq!(coins(&game), coins_before, "no reward before the turn-in");

    // The exam talk then turn-in.
    now += 10;
    let talked = talk(&mut game, &naia, NAIA, now);
    assert!(talked.changed);
    assert_eq!(counts(&game, EXAM), vec![1]);
    assert_eq!(pending_turnin(&game), Some(EXAM));
    assert_eq!(coins(&game), coins_before);
    now += 10;
    release_end_screen(&mut game, &naia, EXAM, NAIA, EXAM_END_TEXT, now);
    now += 10;
    finish_quest(&mut game, &naia, EXAM, MEDIC, EXAM_COINS, EXAM_XP, now);
    assert_eq!(coins(&game), coins_before + EXAM_COINS);
    assert_eq!(medic_xp(&game), EXAM_XP);

    assert_member_gate(&mut game, &naia, REVIVAL, &mut now);
    let revival_items = [18_902, 18_696];
    let before = reward_counts(&game, revival_items);
    complete_revival(&fixture, &mut game, &naia, &mut now);
    assert_eq!(reward_counts(&game, revival_items), before.map(|n| n + 1));
    assert_eq!(coins(&game), coins_before + EXAM_COINS);
    assert_eq!(medic_xp(&game), EXAM_XP + REVIVAL_XP);
    now += 10;
    assert_packet_changes_nothing(
        &mut game,
        &naia,
        &quest_end_reply(REVIVAL),
        now,
        "duplicate Revival turn-in",
    );

    assert_member_gate(&mut game, &naia, HOUSE_CALL, &mut now);
    let house_items = [2_239, 18_754];
    let before = reward_counts(&game, house_items);
    complete_house_call(&mut game, &naia, &gordon, &greyli, &mut now);
    assert_eq!(reward_counts(&game, house_items), before.map(|n| n + 1));
    assert_eq!(coins(&game), coins_before + EXAM_COINS + HOUSE_COINS);
    assert_eq!(medic_xp(&game), EXAM_XP + REVIVAL_XP + HOUSE_XP);

    now += 10;
    assert_packet_changes_nothing(
        &mut game,
        &gordon,
        &quest_end_reply(HOUSE_CALL),
        now,
        "duplicate House Call turn-in",
    );
    assert_eq!(coins(&game), coins_before + EXAM_COINS + HOUSE_COINS);
    assert_eq!(medic_xp(&game), EXAM_XP + REVIVAL_XP + HOUSE_XP);
}

#[test]
fn take_your_vitamins_requires_house_call() {
    let fixture = Fixture::new();
    let mut game = chapter_game(&fixture);
    let mut now = 3_000;
    let naia = npc_character(NAIA);
    let gordon = npc_character(GORDON);
    let greyli = npc_character(GREYLI);
    learn_medic(&mut game, &naia, &mut now);
    let coins_before = coins(&game);

    complete_exam(&mut game, &naia, &mut now);
    complete_revival(&fixture, &mut game, &naia, &mut now);
    assert_eq!(coins(&game), coins_before + EXAM_COINS);

    // The prerequisite is missing: Gordon offers nothing.
    assert_no_offer(
        &mut game,
        &gordon,
        GORDON,
        &mut now,
        "Take Your Vitamins before House Call",
    );
    assert!(
        !game
            .state()
            .npc_quests
            .as_ref()
            .unwrap()
            .quests
            .contains_key(&VITAMINS)
    );

    complete_house_call(&mut game, &naia, &gordon, &greyli, &mut now);
    let coins_after_house = coins(&game);
    let xp_after_house = medic_xp(&game);
    assert_eq!(coins_after_house, coins_before + EXAM_COINS + HOUSE_COINS);

    // Naia is not the vitamins giver: her menu offers nothing for the chapter.
    assert_no_offer(
        &mut game,
        &naia,
        NAIA,
        &mut now,
        "Take Your Vitamins at the wrong giver",
    );

    // T278 enables 3090004, offered first at Gordon; accepting it exposes the
    // vitamins branch without paying the pills reward.
    now += 10;
    offer(&mut game, &gordon, GORDON, PILLS, now);
    now += 10;
    accept(&mut game, &gordon, PILLS, now);

    // The completed House Call unlocks the vitamins at Doctor Gordon.
    now += 10;
    offer_checked(&mut game, &gordon, GORDON, VITAMINS, now);
    now += 10;
    accept(&mut game, &gordon, VITAMINS, now);

    // The client's only recovered step is the talk at Greyli; that Talk opens the
    // end screen there and the 49/14 settles the Gordon-issued quest.
    now += 10;
    let talked = talk(&mut game, &greyli, GREYLI, now);
    assert!(talked.changed);
    assert_eq!(counts(&game, VITAMINS), vec![1]);
    assert_eq!(pending_turnin(&game), Some(VITAMINS));
    assert_eq!(
        coins(&game),
        coins_after_house,
        "no reward before the turn-in"
    );
    now += 10;
    // A23 (L1190): this quest now says the stock turn-in line 416261 (R).
    release_end_screen(&mut game, &greyli, VITAMINS, GREYLI, 416_261, now);
    now += 10;
    finish_quest(
        &mut game,
        &greyli,
        VITAMINS,
        MEDIC,
        VITAMIN_COINS,
        VITAMIN_XP,
        now,
    );

    assert_eq!(
        coins(&game),
        coins_before + EXAM_COINS + HOUSE_COINS + VITAMIN_COINS
    );
    assert_eq!(medic_xp(&game), xp_after_house + VITAMIN_XP);

    // Paid exactly once: a replayed 49/14 changes nothing.
    now += 10;
    assert_packet_changes_nothing(
        &mut game,
        &greyli,
        &quest_end_reply(VITAMINS),
        now,
        "duplicate Take Your Vitamins turn-in",
    );
    assert_eq!(
        coins(&game),
        coins_before + EXAM_COINS + HOUSE_COINS + VITAMIN_COINS
    );
    assert_eq!(medic_xp(&game), xp_after_house + VITAMIN_XP);
}

#[test]
fn medic_xp_goes_to_medic_not_the_active_job() {
    let fixture = Fixture::new();
    let mut game = fixture.game(None);
    let mut now = 4_000;
    let naia = npc_character(NAIA);
    let gordon = npc_character(GORDON);
    let greyli = npc_character(GREYLI);
    learn_medic(&mut game, &naia, &mut now);
    complete_exam(&mut game, &naia, &mut now);
    complete_revival(&fixture, &mut game, &naia, &mut now);
    complete_house_call(&mut game, &naia, &gordon, &greyli, &mut now);
    let medic_before = medic_xp(&game);
    assert_eq!(medic_before, EXAM_XP + REVIVAL_XP + HOUSE_XP);

    // T278 enables 3090004, offered first at Gordon; accepting it exposes the
    // vitamins branch without paying the pills reward.
    now += 10;
    offer(&mut game, &gordon, GORDON, PILLS, now);
    now += 10;
    accept(&mut game, &gordon, PILLS, now);

    now += 10;
    offer_checked(&mut game, &gordon, GORDON, VITAMINS, now);
    now += 10;
    accept(&mut game, &gordon, VITAMINS, now);

    // Switch away before the turn-in: the accepted quest keeps its own reward map.
    now += 10;
    let brawler_xp_before = profile_xp(&game, BRAWLER);
    let switched = send(&mut game, &greyli, &select_job(BRAWLER), now);
    assert!(switched.changed, "Brawler must be selectable again");
    assert_eq!(active_job(&game), BRAWLER);

    now += 10;
    let talked = talk(&mut game, &greyli, GREYLI, now);
    assert!(talked.changed);
    now += 10;
    // A23 (L1190): this quest now says the stock turn-in line 416261 (R).
    release_end_screen(&mut game, &greyli, VITAMINS, GREYLI, 416_261, now);
    now += 10;
    finish_quest(
        &mut game,
        &greyli,
        VITAMINS,
        MEDIC,
        VITAMIN_COINS,
        VITAMIN_XP,
        now,
    );

    assert_eq!(
        active_job(&game),
        BRAWLER,
        "the turn-in must not switch jobs"
    );
    assert_eq!(
        medic_xp(&game),
        medic_before + VITAMIN_XP,
        "profile 11 must receive the Medic XP"
    );
    assert_eq!(
        profile_xp(&game, BRAWLER),
        brawler_xp_before,
        "the active job must not receive the Medic XP"
    );
}

#[test]
fn refusals_and_replay_change_nothing() {
    let fixture = Fixture::new();
    let mut game = fixture.game(None);
    let mut now = 5_000;
    let naia = npc_character(NAIA);
    let greyli = npc_character(GREYLI);
    learn_medic(&mut game, &naia, &mut now);

    // Wrong talk target: Greyli cannot advance the Naia exam objective.
    start_exam(&mut game, &naia, &mut now);
    let before = saved(&game);
    let wrong_npc = talk(&mut game, &greyli, GREYLI, now + 1);
    assert!(!wrong_npc.changed, "a wrong NPC must not advance the exam");
    assert_eq!(counts(&game, EXAM), vec![0]);
    assert_eq!(saved(&game), before, "the wrong NPC changed the save");

    // Neither a later step nor a quest from another giver can be accepted.
    assert_packet_changes_nothing(
        &mut game,
        &naia,
        &quest_reply(REVIVAL, true),
        now + 1,
        "forged Revival accept",
    );
    assert_packet_changes_nothing(
        &mut game,
        &naia,
        &quest_reply(HOUSE_CALL, true),
        now + 2,
        "forged House Call accept",
    );
    assert_packet_changes_nothing(
        &mut game,
        &naia,
        &quest_reply(VITAMINS, true),
        now + 3,
        "forged Take Your Vitamins accept",
    );

    // Out of range: the menu and a formerly offered choice are both refused.
    let far = character_at(
        SANCTUARY,
        [naia.position[0] + 400.0, naia.position[1], naia.position[2]],
    );
    send_error(
        &mut game,
        &far,
        &npc_interact(NAIA),
        now + 4,
        "far interact",
    );
    now += 10;
    let menu = interact(&mut game, &naia, NAIA, now);
    let talk_choice = menu_option(&menu, TALK_LABEL);
    let offered = send(&mut game, &naia, &npc_select(NAIA, talk_choice), now + 1);
    assert!(
        offered.changed,
        "the exam objective is completed by the Naia talk"
    );
    assert_eq!(pending_turnin(&game), Some(EXAM));
    let held_bytes = saved(&game);
    send_error(
        &mut game,
        &far,
        &npc_select(NAIA, talk_choice),
        now + 2,
        "far menu select",
    );
    assert_eq!(
        saved(&game),
        held_bytes,
        "the refused choice changed the save"
    );

    // A replayed Talk at the same actor only re-sends the end screen.
    let replayed = send(&mut game, &naia, &npc_select(NAIA, talk_choice), now + 3);
    assert!(!replayed.changed, "a replayed Talk changed gameplay");
    assert_eq!(saved(&game), held_bytes, "a replayed Talk changed the save");
    assert_eq!(pending_turnin(&game), Some(EXAM));
    assert_eq!(counts(&game, EXAM), vec![1]);

    // Release and finish, then refuse every old packet again.
    now += 10;
    release_end_screen(&mut game, &naia, EXAM, NAIA, EXAM_END_TEXT, now);
    now += 10;
    finish_quest(&mut game, &naia, EXAM, MEDIC, EXAM_COINS, EXAM_XP, now);
    let finished = saved(&game);
    let finished_coins = coins(&game);
    let finished_xp = medic_xp(&game);
    for (label, packet) in [
        ("replayed exam end reply", quest_end_reply(EXAM)),
        ("replayed exam accept", quest_reply(EXAM, true)),
    ] {
        let outcome = send(&mut game, &naia, &packet, now + 10);
        assert!(!outcome.changed, "{label} changed gameplay");
        assert!(
            !outcome
                .replies
                .iter()
                .any(|reply| has_family(reply, 49, 3, None) || has_family(reply, 49, 4, None)),
            "{label} added or completed a quest"
        );
    }
    assert_eq!(saved(&game), finished, "old packets changed the save");
    assert_eq!(coins(&game), finished_coins);
    assert_eq!(medic_xp(&game), finished_xp);

    // A Talk at an unrelated NPC offers nothing and changes nothing.
    assert_no_offer(
        &mut game,
        &greyli,
        GREYLI,
        &mut now,
        "exam after completion",
    );

    // Naia's next chapter step is offered; the completed exam never is.
    now += 10;
    let menu = interact(&mut game, &naia, NAIA, now);
    let choice = menu_option(&menu, TALK_LABEL);
    let dialogue = send(&mut game, &naia, &npc_select(NAIA, choice), now + 1);
    assert!(
        dialogue
            .replies
            .iter()
            .any(|packet| packet.starts_with(&[26, 0, 3, 0])),
        "Naia must open a dialogue for the next chapter step"
    );
    let offered = send(&mut game, &naia, &dialogue_choice(QUEST_CHOICE), now + 2);
    assert!(
        !offered
            .replies
            .iter()
            .any(|packet| has_family(packet, 49, 1, Some(EXAM))),
        "the completed exam must not be offered again"
    );
    assert!(
        offered
            .replies
            .iter()
            .any(|packet| has_family(packet, 49, 1, Some(REVIVAL))),
        "Operation: Revival must follow the completed exam"
    );
    assert_packet_changes_nothing(
        &mut game,
        &naia,
        &quest_reply(HOUSE_CALL, true),
        now + 3,
        "cannot accept House Call in place of Revival",
    );
}

/// A real reconnect goes through the `CharacterStore`/`game_store` envelope, not
/// an in-memory clone: a save-envelope change that drops `npc_quests` or the held
/// turn-in must fail here. The first reload happens with House Call active and
/// its 49/13 held for the 26/6 choice; the second happens after the whole chapter.
#[test]
fn relog_preserves_completed_history() {
    let fixture = Fixture::new();
    let mut game = chapter_game(&fixture);
    let mut now = 6_000;
    let naia = npc_character(NAIA);
    let greyli = npc_character(GREYLI);
    learn_medic(&mut game, &naia, &mut now);
    complete_exam(&mut game, &naia, &mut now);

    complete_revival(&fixture, &mut game, &naia, &mut now);
    let gordon = npc_character(GORDON);
    hold_house_call(&mut game, &naia, &gordon, &greyli, &mut now);

    let save_path = fixture.path().join("gameplay-save.json");
    let character = gordon;
    let held = game.state();
    let snapshot = game_store::Snapshot {
        character: character.clone(),
        gameplay: Some(held.clone()),
        pets: None,
    };
    game_store::save(&save_path, &snapshot).unwrap();
    let loaded = game_store::load_or_create(&save_path, character).unwrap();
    assert_eq!(
        loaded.gameplay.as_ref(),
        Some(&held),
        "the save envelope changed the held turn-in state"
    );
    game = fixture.game(loaded.gameplay);
    assert_eq!(quest_status(&game, HOUSE_CALL), QuestStatus::Active);
    assert_eq!(counts(&game, REVIVAL), [10, 1]);
    assert_eq!(counts(&game, HOUSE_CALL), [1, 1, 1]);
    assert_eq!(pending_turnin(&game), Some(HOUSE_CALL));
    assert_eq!(
        game.state()
            .npc_quests
            .as_ref()
            .unwrap()
            .pending_turnin_actor,
        Some(GORDON),
        "the held end-screen speaker survives the envelope"
    );

    // Resume: the reconnect visibility batch re-sends the held 49/13 with the
    // speaker's 35/2, then the 49/14 settles the saved pending turn-in. The open
    // dialogue itself is session state and is correctly gone after a reconnect.
    let visibility_character = character_at(0, content_position("sanctuary.json", GORDON));
    let packets = game
        .update_npc_visibility(&visibility_character)
        .expect("relog NPC visibility");
    let end = packets
        .iter()
        .find(|packet| has_family(packet, 49, 13, Some(HOUSE_CALL)))
        .expect("the held end screen is re-sent after relog");
    assert_eq!(
        u64::from_le_bytes(end[6..14].try_into().unwrap()),
        GORDON,
        "the re-sent end screen must name Gordon"
    );
    assert_eq!(
        end_text_id(end),
        HOUSE_END_TEXT,
        "the re-sent end screen keeps its recovered completion text"
    );
    now += 10;
    finish_quest(
        &mut game,
        &visibility_character,
        HOUSE_CALL,
        MEDIC,
        HOUSE_COINS,
        HOUSE_XP,
        now,
    );
    complete_vitamins(&mut game, &mut now);

    let final_bytes = saved(&game);
    let final_coins = coins(&game);
    let final_xp = medic_xp(&game);
    assert_eq!(
        final_coins,
        EXAM_COINS + HOUSE_COINS + VITAMIN_COINS,
        "Revival grants no coins"
    );
    assert_eq!(final_xp, EXAM_XP + REVIVAL_XP + HOUSE_XP + VITAMIN_XP);

    // Reconnect with the finished chapter: history and balances survive.
    let expected = game.state();
    let snapshot = game_store::Snapshot {
        character: naia.clone(),
        gameplay: Some(expected.clone()),
        pets: None,
    };
    game_store::save(&save_path, &snapshot).unwrap();
    let loaded = game_store::load_or_create(&save_path, naia.clone()).unwrap();
    assert_eq!(loaded.gameplay.as_ref(), Some(&expected));
    game = fixture.game(loaded.gameplay);
    assert_eq!(saved(&game), final_bytes, "reload changed the save bytes");
    for quest_id in [EXAM, REVIVAL, HOUSE_CALL, VITAMINS] {
        assert_eq!(
            quest_status(&game, quest_id),
            QuestStatus::Completed,
            "quest {quest_id} history"
        );
    }
    assert_eq!(pending_turnin(&game), None);
    assert_eq!(coins(&game), final_coins);
    assert_eq!(medic_xp(&game), final_xp);

    // None is offered again.
    assert_no_offer(
        &mut game,
        &naia,
        NAIA,
        &mut now,
        "completed exam after relog",
    );
    assert_no_offer(
        &mut game,
        &npc_character(GORDON),
        GORDON,
        &mut now,
        "completed vitamins after relog",
    );

    // Old packets pay nothing after the reload.
    for (quest_id, actor) in [(EXAM, NAIA), (REVIVAL, NAIA), (HOUSE_CALL, GORDON), (VITAMINS, GREYLI)] {
        let character = npc_character(actor);
        assert_packet_changes_nothing(
            &mut game,
            &character,
            &quest_end_reply(quest_id),
            now + 1,
            "replayed turn-in after relog",
        );
        assert_packet_changes_nothing(
            &mut game,
            &character,
            &quest_reply(quest_id, true),
            now + 2,
            "replayed accept after relog",
        );
        now += 10;
    }
    assert_eq!(coins(&game), final_coins);
    assert_eq!(medic_xp(&game), final_xp);
}

#[test]
fn two_medics_progress_independently() {
    let fixture = Fixture::new();
    let first_character = npc_character(NAIA);
    let second_character = npc_character_for(SECOND_CHARACTER, NAIA);
    let mut first = chapter_game(&fixture);
    let mut second = fixture.game_as(SECOND_CHARACTER, None);
    let mut now = 7_000;
    learn_medic(&mut first, &first_character, &mut now);
    learn_medic(&mut second, &second_character, &mut now);
    start_exam(&mut first, &first_character, &mut now);
    start_exam(&mut second, &second_character, &mut now);

    for (game, character) in [
        (&mut first, &first_character),
        (&mut second, &second_character),
    ] {
        let talked = talk(game, character, NAIA, now);
        assert!(talked.changed);
        assert_eq!(counts(game, EXAM), vec![1]);
        assert_eq!(pending_turnin(game), Some(EXAM));
        release_end_screen(game, character, EXAM, NAIA, EXAM_END_TEXT, now + 10);
        finish_quest(game, character, EXAM, MEDIC, EXAM_COINS, EXAM_XP, now + 20);
    }
    assert_eq!(counts(&first, EXAM), vec![1]);
    assert_eq!(counts(&second, EXAM), vec![1]);
    assert_eq!(
        coins(&first),
        EXAM_COINS,
        "the first character's exam pays once"
    );
    assert_eq!(
        coins(&second),
        EXAM_COINS,
        "the second character's exam pays once"
    );
    assert_eq!(medic_xp(&first), EXAM_XP);
    assert_eq!(medic_xp(&second), EXAM_XP);

    now += 30;
    offer_checked(&mut first, &first_character, NAIA, REVIVAL, now);
    now += 10;
    accept(&mut first, &first_character, REVIVAL, now);
    let mut state = first.state();
    seed_quest(&mut state, REVIVAL, QuestStatus::Active, &[9, 0]);
    first = fixture.game(Some(state));
    let before = saved(&first);
    complete_revival(&fixture, &mut second, &second_character, &mut now);
    assert_eq!(saved(&first), before, "another Medic's payout changed this save");
    assert_eq!(counts(&first, REVIVAL), [9, 0]);
    assert_eq!(counts(&second, REVIVAL), [10, 1]);
    assert_eq!(medic_xp(&second), EXAM_XP + REVIVAL_XP);
    assert_no_offer(&mut first, &first_character, NAIA, &mut now, "only nine patients");
    assert_eq!(pending_turnin(&first), None);
    assert_packet_changes_nothing(
        &mut first,
        &first_character,
        &quest_end_reply(REVIVAL),
        now + 1,
        "premature Revival turn-in",
    );
    assert_eq!(medic_xp(&first), EXAM_XP);
}

#[test]
fn enabled_medic_chapter_records_are_complete_and_others_stay_disabled() {
    assert_enabled_medic_chapter_records();
}
