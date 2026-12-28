//! Frost Ridge and Tangletrack race handoffs. After Icy Perfection,
//! Amber Violet offers the Seaside sponsorship and Petal Oceanmist pays it.
//! The wire
//! readers are the ones `tests/support/npc_quest_chain.rs` cites: 49/1
//! `0x00c7bb60`, 49/2 `0x00a86400`, 49/13 `QuestEndPacket::ReadFields`
//! `0x00c7b990`, 49/14 `0x00a864c0`, AddNpc `0x00921a10`. The 49/3 goal row's name
//! and description locale ids are resolved by the journal (`0x00cf7fd0` case 0 =
//! name, case 1 = description), which is why the objective text is the client's
//! direct Talk line 394910, not the narrative hint 394664.
//!
//! The rival handoffs use the full quest catalogue. Resume after each minigame
//! and exercise the public-track contacts, pickups, offers and payouts in game.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/quest_records.rs"]
mod quest_records;

use npc_quest_chain::{
    ADVENTURER, CHARACTER, Fixture, TALK_LABEL, ZoneQuest, ZoneQuests, assert_no_offer,
    assert_packet_changes_nothing, coins, content_dir, content_position, counts, finish_quest,
    has_family, interact, menu_option, npc_select, pending_offer, pending_turnin, profile_xp,
    quest_end_reply, quest_reply, quest_status, read_json, release_end_screen, saved, send, talk,
    zone_player,
};
use osfr_tools::{quest_engine::QuestStatus, startup_world::parse_add_npc, world::NpcVisibility};
use quest_records::read_quests;

const PETAL: u64 = 9_500_000_613;
/// QF: the giver, the Frost Ridge rival whose offer line sends the player to Petal.
const AMBER: u64 = 9_500_000_868;
/// The POI-anchored Wilds row for the same Petal at the Frost Ridge Speedway POI
/// (`placement_candidates`: poi_id 33); the seaside row is the legacy Snowhill spawn.
const SPEEDWAY_POI: u64 = 9_500_000_930;
const QUEST: u32 = 3_080_019;
const KART_DRIVER: i32 = 48;
/// Title, intro (Amber's offer line) and description (the objective hint) the 49/1 card carries.
const CARD: [u32; 3] = [394_663, 394_662, 394_664];
/// Petal's pitch on the turn-in Talk (QF: the closing line of the client's block for this
/// quest, offer 394662, title 394663, description 394664, then 394665; 394666 opens 3080020).
const END_TEXT: u32 = 394_665;
/// The client's direct objective line ("Talk to Petal Oceanmist at Frost Ridge
/// Speedway to see if she will offer you a sponsorship."); 394911 is its short form.
const OBJECTIVE_TEXT: u32 = 394_910;

const MAP: ZoneQuests = ZoneQuests {
    default_file: "seaside.json",
    files: &[(AMBER, "wilds.json")],
    runtime: &[],
};

/// The quest with its reward read from the shipped record. The grant is the named
/// Kart Driver profile, not the sum of every profile's XP (the 49/13 star total is
/// that sum, which is why the one-profile shape is asserted first).
fn sponsorship() -> ZoneQuest {
    let record = read_quests(&content_dir())
        .into_iter()
        .find(|quest| quest.id == QUEST)
        .expect("the record ships");
    assert!(record.enabled, "the sponsorship quest is enabled");
    assert_eq!(record.rewards.len(), 1, "the quest pays one reward row");
    assert_eq!(
        record.rewards[0]["job_xp"]
            .as_object()
            .expect("job XP map")
            .len(),
        1,
        "one profile pays, so the 49/13 star total is that profile's grant"
    );
    let (coins, xp) = record.reward_totals(KART_DRIVER);
    assert!(coins > 0 && xp > 0, "the quest pays coins and job XP");
    assert_eq!(
        record.objectives[0]["text_string_id"].as_u64(),
        Some(u64::from(OBJECTIVE_TEXT)),
        "the tracker goal is the client's Talk line, not the narrative hint 394664"
    );
    ZoneQuest {
        id: QUEST,
        giver: AMBER,
        card: CARD,
        steps: &[],
        turnin: PETAL,
        end_text: END_TEXT,
        coins,
        xp: record.reward_stars(),
        profile_xp: xp,
    }
}

#[test]
fn linx_handoffs_stay_at_frost_ridge_and_tangletrack_through_declines_and_reloads() {
    use npc_quest_chain::{
        dialogue_body, end_screen_from, offer, pick, pickups, seed_quest, visible_npcs,
    };
    use osfr_tools::gameplay::Gameplay;
    use quest_records::shipped_quest;

    const WILDWOOD: u64 = 9_500_000_164;
    const THUNDER: u64 = 9_500_000_916;
    const FROST: u64 = 9_600_000_500;
    const TANGLE: u64 = 9_600_000_501;
    const SPARKS: u64 = 9_500_000_948;
    const ANTONIO: u64 = 9_500_000_086;
    const CRANKLE: u64 = 9_500_000_114;
    const MIRANA: u64 = 9_000_000_409;
    let track = ZoneQuests {
        default_file: "briarwood.json",
        files: &[
            (FROST, "wilds.json"), (SPARKS, "wilds.json"),
            (AMBER, "wilds.json"), (THUNDER, "wilds.json"),
        ],
        runtime: &[],
    };
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    fixture.copy_content("quest_nodes.json");
    let resume = |game: &Gameplay, quest, progress: &[u32]| {
        let mut state = game.state();
        seed_quest(&mut state, quest, QuestStatus::Active, progress);
        let mut game = fixture.game_as(CHARACTER, Some(state));
        game.open_quests_directly();
        game
    };
    let pay = |game: &mut Gameplay, quest: &ZoneQuest, now: &mut u64| {
        let at = track.at(CHARACTER, quest.turnin);
        let end = talk(game, &at, quest.turnin, *now);
        end_screen_from(end, quest.id, quest.turnin, quest.end_text);
        let before = (coins(game), profile_xp(game, KART_DRIVER));
        let paid = send(game, &at, &quest_end_reply(quest.id), *now + 2);
        assert!(paid.replies.iter().any(|p| has_family(p, 49, 4, Some(quest.id))));
        assert_eq!(quest_status(game, quest.id), QuestStatus::Completed);
        assert_eq!(coins(game), before.0 + quest.coins);
        assert_eq!(profile_xp(game, KART_DRIVER), before.1 + quest.profile_xp);
        assert_eq!(pending_turnin(game), None);
        // Direct mode chains the next card on this actor. Decline it before
        // checking which contacts offer it again after leaving the dialogue.
        assert_eq!(pending_offer(game), Some(quest.id + 1));
        send(game, &at, &quest_reply(quest.id + 1, false), *now + 4);
        assert_eq!(pending_offer(game), None);
        *now += 10;
    };
    let line = |game: &mut Gameplay, npc, text, now: &mut u64| {
        assert_eq!(dialogue_body(&track.talk(game, CHARACTER, npc, *now)), text);
        *now += 10;
    };
    let base = zone_player(&fixture, CHARACTER, KART_DRIVER);
    for (id, host, linx, rival) in [
        (3_080_015, SPARKS, FROST, AMBER),
        (3_080_036, ANTONIO, TANGLE, MIRANA),
    ] {
        let frost = linx == FROST;
        let mut now = 1_000;
        let previous = ZoneQuest::from_record(shipped_quest(id - 1), host, host, KART_DRIVER);
        let errand = ZoneQuest::from_record(shipped_quest(id), host, linx, KART_DRIVER);
        let race = ZoneQuest::from_record(shipped_quest(id + 1), linx, linx, KART_DRIVER);
        let referral = ZoneQuest::from_record(shipped_quest(id + 2), linx, rival, KART_DRIVER);
        let next = ZoneQuest::from_record(shipped_quest(id + 3), rival, rival, KART_DRIVER);
        let mut game = resume(&base, previous.id, &[1, 0]);
        assert_eq!(game.npc_model(linx), None);
        pay(&mut game, &previous, &mut now);
        assert_eq!(game.npc_model(linx), Some(1300));
        let mut game = fixture.reload_serialized(&game);
        game.open_quests_directly();
        let drawn = visible_npcs(&mut game, &track.at(CHARACTER, host));
        let mut local = drawn.iter().filter(|npc| npc.name_string_id == 394_366);
        let contact = local.next().expect("Linx at the track entrance");
        assert_eq!((contact.actor_id, contact.model_id), (linx, 1300));
        assert!(local.next().is_none(), "two Linx bodies at the same track");
        assert_eq!(game.npc_model(if frost { TANGLE } else { FROST }), None);

        track.accept(&mut game, CHARACTER, &errand, &mut now);
        if frost {
            line(&mut game, SPARKS, 394_729, &mut now);
            track.talk(&mut game, CHARACTER, WILDWOOD, now);
            assert_eq!(counts(&game, id), [0; 5]);
            now += 10;
            line(&mut game, linx, 394_733, &mut now);
            assert_eq!(dialogue_body(&track.answer(&mut game, CHARACTER, linx, 1, now)), 394_735);
            now += 10;
            line(&mut game, SPARKS, 394_744, &mut now);
            pick(&mut game, CHARACTER, &pickups("quest-toolbox-3")[0], &mut now);
            assert_eq!(counts(&game, id), [1, 1, 1, 0, 0]);
            game = resume(&game, id, &[1, 1, 1, 1, 0]);
            assert_eq!(errand.end_text, 394_649);
            assert_eq!(race.card, [3521, 394_650, 394_652]);
            assert_eq!(race.end_text, 394_653);
        } else {
            line(&mut game, ANTONIO, 395_404, &mut now);
            line(&mut game, CRANKLE, 395_406, &mut now);
            pick(&mut game, CHARACTER, &pickups("quest-antonio-taurino-s-kart-q3080036")[0], &mut now);
            assert_eq!(counts(&game, id), [1, 1, 0, 0, 0, 0]);
            game = resume(&game, id, &[1, 1, 1, 0, 0, 0]);
            line(&mut game, CRANKLE, 395_410, &mut now);
            line(&mut game, ANTONIO, 395_414, &mut now);
            assert_eq!(dialogue_body(&track.answer(&mut game, CHARACTER, ANTONIO, 1, now)), 395_413);
            now += 10;
            line(&mut game, ANTONIO, 395_416, &mut now);
            assert_eq!(errand.end_text, 395_295);
            assert_eq!(race.card, [3582, 395_296, 395_298]);
            assert_eq!(race.end_text, 395_299);
        }
        for wrong in [WILDWOOD, THUNDER] {
            track.talk(&mut game, CHARACTER, wrong, now);
            assert_eq!(pending_turnin(&game), None);
            assert_eq!(counts(&game, id).last(), Some(&0));
            now += 10;
        }
        pay(&mut game, &errand, &mut now);
        track.talk(&mut game, CHARACTER, WILDWOOD, now);
        assert_eq!(pending_offer(&game), None);
        now += 10;
        track.accept(&mut game, CHARACTER, &race, &mut now);
        line(&mut game, linx, if frost { 394_799 } else { 395_418 }, &mut now);
        assert_eq!(counts(&game, race.id), [0, 0]);
        game = resume(&game, race.id, &[1, 0]);
        track.talk(&mut game, CHARACTER, WILDWOOD, now);
        assert_eq!(counts(&game, race.id), [1, 0]);
        now += 10;
        pay(&mut game, &race, &mut now);

        let at = track.at(CHARACTER, linx);
        offer(&mut game, &at, linx, referral.id, now);
        send(&mut game, &at, &quest_reply(referral.id, false), now + 3);
        assert_eq!(pending_offer(&game), None);
        now += 10;
        game = fixture.reload_serialized(&game);
        game.open_quests_directly();
        assert_eq!(referral.card[1], if frost { 394_654 } else { 395_300 });
        track.accept(&mut game, CHARACTER, &referral, &mut now);
        line(&mut game, linx, if frost { 394_817 } else { 395_441 }, &mut now);
        line(&mut game, rival, if frost { 394_823 } else { 395_443 }, &mut now);
        if !frost {
            assert_eq!(dialogue_body(&track.answer(&mut game, CHARACTER, rival, 1, now)), 395_445);
            now += 10;
        }
        let props = pickups(if frost { "quest-barrel-2-3" } else { "quest-key-2-q3080038" });
        let [x, _, z] = track.at(CHARACTER, rival).position;
        for prop in &props {
            assert!((prop.position[0] - x).hypot(prop.position[2] - z) < 12.0);
        }
        pick(&mut game, CHARACTER, &props[0], &mut now);
        assert_eq!(&counts(&game, referral.id)[..3], &[1, 1, 0]);
        game = resume(&game, referral.id, if frost { &[1, 1, 1, 0] } else { &[1, 1, 1] });
        track.talk(&mut game, CHARACTER, linx, now);
        assert_eq!(pending_turnin(&game), None, "the next racer owns the reward");
        now += 10;
        assert_eq!(referral.end_text, if frost { 394_657 } else { 395_303 });
        pay(&mut game, &referral, &mut now);
        assert_eq!(next.card[1..], if frost { [394_658, 394_660] } else { [395_304, 395_306] });
        assert_eq!(next.end_text, if frost { 394_661 } else { 395_307 });
        track.accept(&mut game, CHARACTER, &next, &mut now);
        assert_eq!(game.npc_model(linx), None);
        track.talk(&mut game, CHARACTER, rival, now);
        assert_eq!(pending_offer(&game), None, "no referral before beating the rival");
        assert_eq!(counts(&game, next.id), [0, 0]);
        now += 10;
        game = resume(&game, next.id, &[1, 0]);
        pay(&mut game, &next, &mut now);
    }
}

#[test]
fn thunder_falls_linx_takes_the_parts_and_sends_the_driver_to_chase() {
    use npc_quest_chain::{dialogue_body, seed_quest, zone_player_with_quests};
    use quest_records::shipped_quest;

    const ACE: u64 = 9_500_000_867;
    const LINX: u64 = 9_500_000_916;
    const BRIARWOOD_LINX: u64 = 9_500_000_164;
    const CHASE: u64 = 9_000_000_273;
    let track = ZoneQuests {
        default_file: "wilds.json",
        files: &[(BRIARWOOD_LINX, "briarwood.json")],
        runtime: &[],
    };
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut game = zone_player_with_quests(
        &fixture, CHARACTER, KART_DRIVER, &[], &[(3_080_024, &[1, 1])],
    );
    let mut now = 1_000;
    let help = ZoneQuest::from_record(shipped_quest(3_080_025), ACE, LINX, KART_DRIVER);
    track.accept(&mut game, CHARACTER, &help, &mut now);
    track.talk(&mut game, CHARACTER, BRIARWOOD_LINX, now);
    assert_eq!(counts(&game, help.id), [0; 4]);
    let apology = track.talk(&mut game, CHARACTER, LINX, now + 10);
    assert_eq!(dialogue_body(&apology), 395_171);
    let request = track.answer(&mut game, CHARACTER, LINX, 1, now + 12);
    assert_eq!(dialogue_body(&request), 395_174);
    assert_eq!(counts(&game, help.id), [1, 0, 0, 0]);

    // Resume after the kart interaction and Helping Hand, then after the race.
    let mut state = game.state();
    seed_quest(&mut state, help.id, QuestStatus::Active, &[1, 1, 1, 0]);
    let mut game = fixture.game_as(CHARACTER, Some(state));
    now += 20;
    track.turn_in(&mut game, CHARACTER, &help, KART_DRIVER, &mut now);
    let race = ZoneQuest::from_record(shipped_quest(3_080_026), LINX, CHASE, KART_DRIVER);
    assert_eq!(race.card, [3528, 394_697, 394_699]);
    track.accept(&mut game, CHARACTER, &race, &mut now);
    let mut state = game.state();
    seed_quest(&mut state, race.id, QuestStatus::Active, &[1, 0, 0]);
    let mut game = fixture.game_as(CHARACTER, Some(state));
    let refusal = track.talk(&mut game, CHARACTER, LINX, now);
    assert_eq!(dialogue_body(&refusal), 395_216);
    assert_eq!(counts(&game, race.id), [1, 1, 0]);
    assert_eq!(pending_turnin(&game), None);
    assert_eq!(race.end_text, 394_700);
    now += 10;
    track.turn_in(&mut game, CHARACTER, &race, KART_DRIVER, &mut now);
}

fn after_icy_perfection(fixture: &Fixture, job: i32) -> osfr_tools::gameplay::Gameplay {
    npc_quest_chain::zone_player_with_quests(fixture, CHARACTER, job, &[], &[(3_080_018, &[1, 1])])
}

#[test]
fn amber_offers_the_sponsorship_after_icy_perfection_and_petal_pays_once() {
    let quest = sponsorship();
    let fixture = Fixture::new().with_bulk_quests();
    let mut game = after_icy_perfection(&fixture, KART_DRIVER);
    let petal = MAP.at(CHARACTER, PETAL);
    let mut now = 1_000;
    let (coins_before, xp_before) = (coins(&game), profile_xp(&game, KART_DRIVER));

    MAP.accept(&mut game, CHARACTER, &quest, &mut now);
    assert_eq!(counts(&game, QUEST), [0]);
    MAP.turn_in(&mut game, CHARACTER, &quest, KART_DRIVER, &mut now);
    assert_eq!(coins(&game), coins_before + quest.coins);
    assert_eq!(profile_xp(&game, KART_DRIVER), xp_before + quest.profile_xp);

    // Petal offers the Sprint Challenge, never a second sponsorship.
    npc_quest_chain::offer(&mut game, &petal, PETAL, 3_080_020, now);
    send(&mut game, &petal, &quest_reply(3_080_020, false), now + 3);
    assert_eq!(pending_offer(&game), None);
    now += 10;
    assert_packet_changes_nothing(
        &mut game,
        &petal,
        &quest_end_reply(QUEST),
        now,
        "a replayed 49/14",
    );
    assert_packet_changes_nothing(
        &mut game,
        &petal,
        &quest_reply(QUEST, true),
        now,
        "a replayed 49/2",
    );
    assert_eq!(coins(&game), coins_before + quest.coins);
}

#[test]
fn a_player_without_the_kart_job_is_not_offered_the_sponsorship() {
    let fixture = Fixture::new().with_bulk_quests();
    let mut game = after_icy_perfection(&fixture, ADVENTURER);
    let petal = MAP.at(CHARACTER, PETAL);
    let mut now = 1_000;
    assert_no_offer(
        &mut game,
        &petal,
        PETAL,
        &mut now,
        "Petal for an Adventurer",
    );
    let amber = MAP.at(CHARACTER, AMBER);
    assert_no_offer(
        &mut game,
        &amber,
        AMBER,
        &mut now,
        "Amber for an Adventurer",
    );
    let before = saved(&game);
    assert_packet_changes_nothing(
        &mut game,
        &petal,
        &quest_reply(QUEST, true),
        now,
        "a forged 49/2",
    );
    assert_eq!(saved(&game), before);
}

#[test]
fn petal_row_binds_the_sponsorship_as_given_and_accepted() {
    // The NPC row is the loader's explicit giver/turn-in mapping. Both lists name
    // the quest with its title and provenance so a content audit (and the 26/9
    // turn-in option) sees the hand-in instead of a stale "no hand-in" note.
    let document = read_json(&content_dir().join("npcs/seaside.json"));
    let row = document["records"]
        .as_array()
        .expect("records")
        .iter()
        .find(|row| row["npc_id"].as_u64() == Some(PETAL))
        .expect("Petal's row ships");
    // Lead 2026-11-10: P-kart-racing gives the three Frost Ridge challenges from Petal too
    // (3080020 Sprint, 3080021 Endurance, 3080022 Dominating).
    // Combat quests wave 2 (quest_wire.py): The Price of Fame (3080023) after Dominating.
    // QF: the sponsorship itself is given by Amber Violet, the wiki's giver; Petal takes it.
    assert_eq!(
        row["quest_ids_given"],
        serde_json::json!([3_080_020, 3_080_021, 3_080_022, 3_080_023])
    );
    let wilds = read_json(&content_dir().join("npcs/wilds.json"));
    let amber = wilds["records"]
        .as_array()
        .expect("records")
        .iter()
        .find(|row| row["npc_id"].as_u64() == Some(AMBER))
        .expect("Amber's row ships");
    assert!(
        amber["quest_ids_given"]
            .as_array()
            .is_some_and(|ids| ids.contains(&serde_json::json!(QUEST))),
        "Amber gives the sponsorship"
    );
    for (row, list) in [(amber, "quests_given"), (row, "quests_accepted")] {
        let entries = row[list].as_array().expect(list);
        let entry = entries
            .iter()
            .find(|entry| entry["quest_id"].as_u64() == Some(u64::from(QUEST)))
            .unwrap_or_else(|| panic!("{list} binds the sponsorship"));
        assert_eq!(
            entry["title_string_id"].as_u64(),
            Some(394_663),
            "{list}: the quest title id"
        );
        assert!(
            entry["source"]
                .as_array()
                .is_some_and(|source| !source.is_empty()),
            "{list}: the binding carries its provenance"
        );
    }
}

#[test]
fn a_kart_driver_accept_without_an_offer_changes_nothing() {
    // The accept gate is the engine's pending offer, not the job: a Kart Driver
    // who never talked to Petal cannot jump the 49/1 offer with a bare 49/2.
    let fixture = Fixture::new().with_bulk_quests();
    let mut game = after_icy_perfection(&fixture, KART_DRIVER);
    let petal = MAP.at(CHARACTER, PETAL);
    assert_packet_changes_nothing(
        &mut game,
        &petal,
        &quest_reply(QUEST, true),
        1_000,
        "a 49/2 accept with no offer",
    );
    assert_eq!(pending_offer(&game), None);
    assert_eq!(pending_turnin(&game), None);
}

#[test]
fn a_turn_in_menu_option_cannot_skip_the_talk_objective() {
    // The row's `quests_accepted` binding (the explicit hand-in) puts a 26/9
    // TurnInQuest option, labelled with the quest title, on Petal's menu while the
    // quest is active. Selecting it before the Talk objective is complete must be
    // refused, leave the save untouched, and keep the open menu usable.
    let quest = sponsorship();
    let fixture = Fixture::new().with_bulk_quests();
    let mut game = after_icy_perfection(&fixture, KART_DRIVER);
    let petal = MAP.at(CHARACTER, PETAL);
    let mut now = 1_000;
    MAP.accept(&mut game, CHARACTER, &quest, &mut now);
    let menu = interact(&mut game, &petal, PETAL, now);
    let turn_in = menu_option(&menu, CARD[0]);
    let talk = menu_option(&menu, TALK_LABEL);
    let before = saved(&game);
    let refused = send(&mut game, &petal, &npc_select(PETAL, turn_in), now + 1);
    assert!(!refused.changed, "an incomplete turn-in changed gameplay");
    assert!(
        !refused
            .replies
            .iter()
            .any(|reply| has_family(reply, 49, 13, None)),
        "an incomplete turn-in opened the 49/13 end screen"
    );
    assert_eq!(
        saved(&game),
        before,
        "the incomplete turn-in changed the serialized state"
    );
    assert_eq!(quest_status(&game, QUEST), QuestStatus::Active);
    assert_eq!(pending_turnin(&game), None);
    // The rejected selection did not consume the menu: its Talk option still runs.
    let talked = send(&mut game, &petal, &npc_select(PETAL, talk), now + 2);
    assert!(
        talked.changed,
        "the refused turn-in option consumed the open NPC menu"
    );
    assert_eq!(pending_turnin(&game), Some(QUEST));
}

#[test]
fn an_early_turn_in_changes_nothing_until_petal_is_talked_to() {
    let quest = sponsorship();
    let fixture = Fixture::new().with_bulk_quests();
    let mut game = after_icy_perfection(&fixture, KART_DRIVER);
    let petal = MAP.at(CHARACTER, PETAL);
    let mut now = 1_000;
    MAP.accept(&mut game, CHARACTER, &quest, &mut now);

    // Accepted, not yet talked to: nothing is held for a turn-in, so a forged
    // 49/14 and a repeated 49/2 are refused without touching the save.
    assert_eq!(pending_turnin(&game), None);
    assert_packet_changes_nothing(
        &mut game,
        &petal,
        &quest_end_reply(QUEST),
        now,
        "an early 49/14",
    );
    assert_packet_changes_nothing(
        &mut game,
        &petal,
        &quest_reply(QUEST, true),
        now,
        "a second 49/2",
    );
    assert_eq!(quest_status(&game, QUEST), QuestStatus::Active);
    assert_eq!(counts(&game, QUEST), [0]);
    assert_eq!(pending_offer(&game), None);

    // With the end screen held, a stray 49/2 neither drops it nor starts anything.
    now += 10;
    talk(&mut game, &petal, PETAL, now);
    assert_eq!(pending_turnin(&game), Some(QUEST));
    assert_packet_changes_nothing(
        &mut game,
        &petal,
        &quest_reply(QUEST, true),
        now + 1,
        "a 49/2 mid turn-in",
    );
    assert_eq!(pending_turnin(&game), Some(QUEST));
    release_end_screen(&mut game, &petal, QUEST, PETAL, END_TEXT, now + 2);
}

#[test]
fn the_sponsorship_survives_a_reconnect() {
    let quest = sponsorship();
    let fixture = Fixture::new().with_bulk_quests();
    let mut game = after_icy_perfection(&fixture, KART_DRIVER);
    let petal = MAP.at(CHARACTER, PETAL);
    let mut now = 1_000;
    MAP.accept(&mut game, CHARACTER, &quest, &mut now);

    // The real character save envelope, not a `GameplayState` serde round trip.
    let mut game = fixture.save_and_reload(&game, &petal);
    assert_eq!(quest_status(&game, QUEST), QuestStatus::Active);
    // The held end screen (Talk done, 49/14 not yet sent) also survives a save.
    talk(&mut game, &petal, PETAL, now);
    let mut game = fixture.save_and_reload(&game, &petal);
    assert_eq!(pending_turnin(&game), Some(QUEST));
    finish_quest(
        &mut game,
        &petal,
        QUEST,
        KART_DRIVER,
        quest.coins,
        quest.profile_xp,
        now + 4,
    );
}

#[test]
fn petal_is_drawn_with_her_client_name_at_the_frost_ridge_gates() {
    let mut visibility = NpcVisibility::load(&content_dir()).expect("NPC visibility loads");
    let position = content_position("seaside.json", PETAL);
    // The seaside row is the legacy Snowhill spawn T698 kept. The POI-anchored
    // Wilds row for the same Petal sits on the Frost Ridge Speedway POI (its
    // `placement_candidates` name poi_id 33), so a bounded distance proves the
    // draw is at the speedway rather than trusting the row's own position.
    let poi = content_position("wilds.json", SPEEDWAY_POI);
    let (dx, dz) = (
        f64::from(position[0]) - f64::from(poi[0]),
        f64::from(position[2]) - f64::from(poi[2]),
    );
    let distance = (dx * dx + dz * dz).sqrt();
    assert!(
        distance < 40.0,
        "Petal's row is {distance:.1} m from the Frost Ridge Speedway POI row {SPEEDWAY_POI}"
    );
    assert_eq!(visibility.content_key(PETAL), Some(PETAL));
    let added = visibility
        .update(0, position)
        .expect("a player at the spawn gets the draw set")
        .iter()
        .filter_map(|packet| parse_add_npc(packet).ok())
        .find(|npc| npc.actor_id == PETAL)
        .expect("AddNpc for Petal");
    assert_eq!(added.position[..3], position);
    // fairy_f_valinda.adr (model 36) and the client locale name 'Petal Oceanmist' (394904).
    assert_eq!((added.model_id, added.name_string_id), (36, 394_904));
}
