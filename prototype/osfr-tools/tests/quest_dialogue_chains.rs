//! T543: multi-line quest talk conversations with player responses and quiz retries.
//! F810: the review blockers (range per answer, the end screen after a finished
//! conversation) and the gateway-level close, switch and abandon paths.
//!
//! Every test drives the real 26/8 -> 26/10 -> 26/3 -> 26/6 path through the shared
//! `tests/support/npc_quest_chain.rs` walkers (`ZoneQuests`, `Fixture::session`) and the real
//! split quest content. The full Seaside offer/visit/turn-in chain is pinned by
//! `zone_quests_seaside.rs`; these tests seed the quest at its conversation step instead of
//! replaying it. Client evidence: the 26/3 reader `0x00a9ef10` (`ShowDialogFromPacket`
//! `0x009f5ae0` copies each row's first dword into the open dialog's click list) and the 26/6
//! sender `ChoiceResponseByIndex` `0x009f6aa0` (constructor `0x009f5890`), which writes the
//! chosen row's first dword, the same id these tests send. The 49/13 reader `0x00c7b990`
//! reads the actor at `6..14`; `ShowQuestEndScreen` `0x00a95420` resolves it through
//! `0x00984960`.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;

use npc_quest_chain::{
    ADVENTURER, CHARACTER, Fixture, ZoneQuest, ZoneQuests, coins, counts, dialogue_body,
    dialogue_choice, dialogue_closed, dialogue_line, finish_quest, gateway_send, gateway_talk,
    has_family, npc_interact, objective_complete, pending_turnin, profile_xp, quest_abandon,
    quest_status, saved, seed_quest, send, zone_player,
};
use osfr_tools::{gameplay::Gameplay, quest_engine::QuestStatus};
use serde_json::json;
use std::fs;

const SPRITZY: u64 = 9_500_000_629;
const COLE: u64 = 9_500_000_567;
const BRENNA: u64 = 9_500_000_562;
const YANCY: u64 = 9_500_000_645;
const TAZINNA: u64 = 9_500_000_633;
const EMUZZ: u64 = 9_500_000_580;
const OTHER: u64 = CHARACTER + 1;

#[test]
fn easy_money_uses_the_current_merchants_in_order() {
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let zone = ZoneQuests { default_file: "blackspore_swamp.json", files: &[], runtime: &[] };
    let mut state = fixture.game(None).state();
    let mut progress = [1, 1, 1, 1, 0, 0, 0, 0];
    seed_quest(&mut state, 3_958_508, QuestStatus::Active, &progress);
    let mut game = fixture.game(Some(state));
    for (i, npc) in [9_500_000_032, 9_500_000_024].into_iter().enumerate() {
        zone.talk(&mut game, CHARACTER, npc, 1000 + 100 * i as u64);
        progress[4 + i] = 1;
        assert_eq!(counts(&game, 3_958_508), progress, "contact {npc}");
    }
}

#[test]
fn jet_retries_both_wrong_outfits_and_waits_for_the_necklace_reply() {
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut state = fixture.game(None).state();
    let quest = 3_955_224;
    let jet = 9_500_000_590;
    seed_quest(&mut state, quest, QuestStatus::Active, &[0, 0]);
    let mut game = fixture.game(Some(state));
    let mut ask = SEASIDE.talk(&mut game, CHARACTER, jet, 1000);
    let before = saved(&game);
    for (row, response, now) in [(1, 101723, 1010), (2, 101725, 1020)] {
        let (text, rows) = dialogue_line(&ask.replies);
        assert_eq!((text, answer_labels(&rows)), (101719, vec![101720, 101721, 101722]));
        let wrong = SEASIDE.answer(&mut game, CHARACTER, jet, row, now);
        let (text, rows) = dialogue_line(&wrong.replies);
        assert_eq!((text, answer_labels(&rows)), (response, vec![101724]));
        ask = SEASIDE.answer(&mut game, CHARACTER, jet, 1, now + 1);
        assert_eq!(saved(&game), before);
    }
    assert_eq!(dialogue_body(&ask), 101719);
    let right = SEASIDE.answer(&mut game, CHARACTER, jet, 3, 1030);
    let (text, rows) = dialogue_line(&right.replies);
    assert_eq!((text, answer_labels(&rows)), (101727, vec![101728]));
    assert_eq!(counts(&game, quest), [0, 0]);
    SEASIDE.answer(&mut game, CHARACTER, jet, 1, 1031);
    assert_eq!(counts(&game, quest), [1, 0]);
    let ashby = 9_500_000_550;
    let at = SEASIDE.at(CHARACTER, ashby);
    SEASIDE.talk(&mut game, CHARACTER, ashby, 1040);
    npc_quest_chain::release_end_screen(&mut game, &at, quest, ashby, 101732, 1042);
    finish_quest(&mut game, &at, quest, ADVENTURER, 30, 0, 1044);
}

#[test]
fn seaside_recipients_show_their_own_thanks_before_the_claim() {
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    for (quest, prior, npc, thanks, pay) in [
        (3950210, 0, 9_000_000_080, 103046, 30),
        (3950216, 0, 9_500_000_552, 101264, 30),
        (3953159, 1, 9_500_000_579, 101946, 31),
        (3953188, 1, 9_500_000_603, 102009, 13),
        (3953277, 1, 9_500_000_615, 101477, 61),
        (3953304, 0, 9_500_000_561, 101978, 30),
        (3953369, 2, 9_500_000_627, 101381, 30),
    ] {
        let mut state = fixture.game(None).state();
        let mut progress = vec![1; prior + 1];
        progress[prior] = 0;
        if quest == 3950216 { progress.resize(4, 0); }
        seed_quest(&mut state, quest, QuestStatus::Active, &progress);
        let mut game = fixture.game(Some(state));
        if quest == 3950216 {
            for (speaker, line, now) in [(9_500_000_588, 101278, 100), (9_500_000_636, 101284, 200), (9_500_000_588, 101291, 300)] {
                let reply = SEASIDE.talk(&mut game, CHARACTER, speaker, now);
                assert_eq!(dialogue_body(&reply), line);
            }
            assert_eq!(counts(&game, quest), [1, 1, 1, 0]);
        }
        let at = SEASIDE.at(CHARACTER, npc);
        SEASIDE.talk(&mut game, CHARACTER, npc, 1000);
        npc_quest_chain::release_end_screen(&mut game, &at, quest, npc, thanks, 1002);
        finish_quest(&mut game, &at, quest, ADVENTURER, pay, 0, 1004);
    }
}

#[test]
fn petra_pays_gear_and_stars_once_with_a_large_bag_after_reconnect() {
    use npc_quest_chain::{fill_inventory_to, quest_end_reply, talk, zone_player_unlocked};
    const PETRA: u64 = 9_000_000_428;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let zone = ZoneQuests { default_file: "blackspore_swamp.json", files: &[], runtime: &[] };
    let who = zone.at(CHARACTER, PETRA);
    for (quest, items, stars, slots) in [
        (3_030_020, &[75032, 75862, 75859][..], 63, 100),
        (3_030_023, &[9568][..], 125, 125),
        (3_030_023, &[9568][..], 125, osfr_tools::inventory::MAX_ITEMS - 1),
    ] {
        let mut state = zone_player_unlocked(&fixture, CHARACTER, 43, &[ADVENTURER, 43]).state();
        seed_quest(&mut state, quest, QuestStatus::Active, &[12, 0]);
        fill_inventory_to(&mut state, slots);
        let mut game = fixture.game(Some(state));
        game.open_quests_directly();
        talk(&mut game, &who, PETRA, 1_000);
        assert_eq!(pending_turnin(&game), Some(quest));
        let mut game = fixture.save_and_reload(&game, &who);
        game.open_quests_directly();
        let xp = profile_xp(&game, 43);
        let held = |game: &Gameplay, id| game.inventory_state().items.iter()
            .filter(|row| row.definition_id == id).map(|row| row.count).sum::<u32>();
        let before: Vec<_> = items.iter().map(|&id| held(&game, id)).collect();
        for now in [2_000, 2_100] {
            send(&mut game, &who, &quest_end_reply(quest), now);
            assert_eq!(quest_status(&game, quest), QuestStatus::Completed);
            assert_eq!(profile_xp(&game, 43), xp + stars);
            for (&id, &count) in items.iter().zip(&before) {
                assert_eq!(held(&game, id), count + 1, "item {id}");
            }
        }
    }
}

#[test]
fn petra_turns_the_referral_into_one_offer_then_asks_for_the_gems() {
    use npc_quest_chain::{TALK_LABEL, accept, interact, menu_option, npc_select, quest_end_reply, zone_player_unlocked};
    const PETRA: u64 = 9_000_000_428;
    const PREY: u32 = 3_030_020;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let zone = ZoneQuests { default_file: "blackspore_swamp.json", files: &[], runtime: &[] };
    let who = zone.at(CHARACTER, PETRA);
    let talk = |game: &mut Gameplay, now| {
        let page = interact(game, &who, PETRA, now);
        if page.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])) {
            let option = menu_option(&page, TALK_LABEL);
            send(game, &who, &npc_select(PETRA, option), now + 1)
        } else {
            page
        }
    };
    for (referral, progress) in [(3_030_009, &[0][..]), (3_030_014, &[1, 0]), (3_030_019, &[0])] {
        let mut state = zone_player_unlocked(&fixture, CHARACTER, 43, &[ADVENTURER, 43]).state();
        seed_quest(&mut state, referral, QuestStatus::Active, progress);
        let mut game = fixture.game(Some(state));
        game.open_quests_directly();
        let before = coins(&game);
        let end = talk(&mut game, 1_000);
        assert_eq!(pending_turnin(&game), Some(referral));
        assert!(end.replies.iter().any(|p| has_family(p, 49, 13, Some(referral))));
        let next = send(&mut game, &who, &quest_end_reply(referral), 1_100);
        if referral == 3_030_009 {
            assert_eq!(coins(&game), before + 30);
        }
        let offers = next.replies.iter().filter(|p| has_family(p, 49, 1, Some(PREY)));
        assert_eq!(offers.count(), 1, "referral {referral}");
        accept(&mut game, &who, PREY, 1_200);
        assert_eq!(dialogue_body(&talk(&mut game, 1_300)), 72491);
        assert_eq!(counts(&game, PREY), [0, 0]);
    }
}

#[test]
fn bubaba_offers_the_stock_sweetwater_shipment_before_the_barrel_search() {
    use npc_quest_chain::{accept, offer};
    use osfr_tools::npc_interaction::decode_quest_offer_49_1;

    const BUBABA: u64 = 9_500_000_096;
    const BARRELS: u32 = 3_951_126;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let woods = ZoneQuests { default_file: "briarwood.json", files: &[], runtime: &[] };
    let at = woods.at(CHARACTER, BUBABA);
    let offered = offer(&mut game, &at, BUBABA, BARRELS, 1_000);
    let card = offered.replies.iter().find(|p| has_family(p, 49, 1, Some(BARRELS))).unwrap();
    assert_eq!(decode_quest_offer_49_1(card).unwrap().intro_text_string_id, 24_901);
    accept(&mut game, &at, BARRELS, 1_010);
    let reminder = woods.talk(&mut game, CHARACTER, BUBABA, 1_020);
    assert_eq!(dialogue_body(&reminder), 101_807);
    woods.answer(&mut game, CHARACTER, BUBABA, 1, 1_030);
    assert_eq!(counts(&game, BARRELS), [0, 0]);
}

#[test]
fn andante_and_each_lost_pixie_wait_for_the_last_reply_before_credit() {
    use npc_quest_chain::{accept, offer, release_end_screen, zone_player_with_quests};

    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let woods = ZoneQuests { default_file: "briarwood.json", files: &[], runtime: &[] };
    let mut game = zone_player_with_quests(
        &fixture, CHARACTER, ADVENTURER, &[ADVENTURER],
        &[(3_951_407, &[6, 1]), (3_951_302, &[1])],
    );
    let mut now = 1_000;
    let pixies = [9_500_000_232, 9_500_000_119, 9_500_000_200];
    for (quest, giver, speakers, opening, reply, closing) in [
        (3_951_491, 9_500_000_111, &[9_500_000_085][..], 73_930, 73_944, 72_072),
        (3_951_494, 9_500_000_138, &pixies[..], 38_628, 38_631, 416_261),
    ] {
        let at = woods.at(CHARACTER, giver);
        offer(&mut game, &at, giver, quest, now);
        accept(&mut game, &at, quest, now + 10);
        let mut progress = vec![0; speakers.len() + 1];
        if quest == 3_951_491 {
            let reminder = woods.talk(&mut game, CHARACTER, giver, now + 20);
            assert_eq!(dialogue_body(&reminder), 103_173);
            woods.answer(&mut game, CHARACTER, giver, 1, now + 30);
        }
        for (i, &npc) in speakers.iter().enumerate() {
            now += 100;
            let question = woods.talk(&mut game, CHARACTER, npc, now);
            let (text, rows) = dialogue_line(&question.replies);
            assert_eq!(text, opening, "speaker {npc}");
            if quest == 3_951_494 {
                assert_eq!(answer_labels(&rows), [7_276], "Yes. at {npc}");
            }
            assert_eq!(counts(&game, quest), progress);
            let second = woods.answer(&mut game, CHARACTER, npc, 1, now + 10);
            assert_eq!(dialogue_body(&second), reply);
            assert_eq!(counts(&game, quest), progress, "still reading {npc}'s reply");
            let done = woods.answer(&mut game, CHARACTER, npc, 1, now + 20);
            assert!(objective_complete(&done, quest, i as u32 + 1));
            progress[i] = 1;
            assert_eq!(counts(&game, quest), progress);
            assert_eq!(pending_turnin(&game), None);
        }
        woods.talk(&mut game, CHARACTER, giver, now + 30);
        release_end_screen(&mut game, &at, quest, giver, closing, now + 40);
        finish_quest(&mut game, &at, quest, ADVENTURER, COINS, 0, now + 50);
        now += 100;
    }
}

#[test]
fn lost_and_found_each_friend_answers_only_on_the_talk_that_finds_them() {
    use npc_quest_chain::{
        TALK_LABEL, accept, end_screen_from, interact, menu_option, npc_select, objective_activated,
        offer, talk,
    };

    const QUEST: u32 = 3_955_202;
    const FREIDI: u64 = 9_500_000_133;
    // Content key, clicked spawn, Global.Text. Speaker attribution is reconstructed.
    const FRIENDS: [(u64, u64, u32); 5] = [
        (9_500_000_141, 100_000_090_021, 73_617), // Glumleaf
        (9_500_000_140, 100_000_090_022, 73_620), // Glowlum
        (9_500_000_186, 100_000_090_023, 73_623), // Noctelun
        (9_500_000_167, 100_000_090_024, 73_625), // Lumfall
        (9_500_000_146, 100_000_090_025, 73_627), // Jellum
    ];
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let woods = ZoneQuests { default_file: "briarwood.json", files: &[], runtime: &[] };
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    game.open_quests_directly();
    let start = woods.at(CHARACTER, FREIDI);
    offer(&mut game, &start, FREIDI, QUEST, 1_000);
    let accepted = accept(&mut game, &start, QUEST, 1_010);
    assert!(objective_activated(&accepted, QUEST, 1));

    let out_of_turn = |game: &mut Gameplay, i: usize, now| {
        let (key, actor, _) = FRIENDS[i];
        let page = talk(game, &woods.at(CHARACTER, key), actor, now);
        let body = dialogue_body(&page);
        assert!(!FRIENDS.iter().any(|&(_, _, line)| line == body), "{actor} said {body}");
        assert!(!page.changed, "out-of-turn Talk at {actor}");
        assert!(!page.replies.iter().any(|p| has_family(p, 49, 10, Some(QUEST))));
    };
    let mut progress = [0; 6];
    for (i, (key, actor, line)) in FRIENDS.into_iter().enumerate() {
        let now = 1_100 + 100 * i as u64;
        if i + 1 < FRIENDS.len() {
            out_of_turn(&mut game, i + 1, now);
        }
        let at = woods.at(CHARACTER, key);
        let menu = interact(&mut game, &at, actor, now + 10);
        assert_eq!(counts(&game, QUEST), progress, "before selecting Talk at {actor}");
        let select = npc_select(actor, menu_option(&menu, TALK_LABEL));
        let found = send(&mut game, &at, &select, now + 20);
        let step = i as u32 + 1;
        assert!(objective_complete(&found, QUEST, step));
        assert!(objective_activated(&found, QUEST, step + 1));
        progress[i] = 1;
        assert_eq!(counts(&game, QUEST), progress);

        let mut pages = found.replies.iter().filter(|p| p.starts_with(&[26, 0, 3, 0]));
        let page = pages.next().expect("finding a friend opens their dialogue");
        assert_eq!(page[12..20], actor.to_le_bytes());
        assert!(pages.next().is_none(), "only one bubble at {actor}");
        let (body, rows) = dialogue_line(&found.replies);
        assert_eq!(body, line, "friend {actor}");
        assert_eq!(answer_labels(&rows), [4_826]);
        let exit = send(&mut game, &at, &dialogue_choice(rows[0][0] as i32), now + 30);
        assert!(dialogue_closed(&exit.replies));
        out_of_turn(&mut game, i, now + 40);
        assert_eq!(counts(&game, QUEST), progress, "repeat Talk at {actor}");
        assert_eq!(pending_turnin(&game), None);
    }
    let returned = talk(&mut game, &start, FREIDI, 1_600);
    end_screen_from(returned, QUEST, FREIDI, 72_899);
    assert_eq!(pending_turnin(&game), Some(QUEST));
}

#[test]
fn miss_artie_receives_each_survey_but_the_return_menu_cannot_skip_the_fieldwork() {
    use npc_quest_chain::{accept, interact, menu_option, npc_select, offer, quest_end_reply, release_end_screen};
    use osfr_tools::npc_interaction::decode_quest_offer_49_1;

    const ARTIE: u64 = 9_500_000_181;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let zone = ZoneQuests { default_file: "briarwood.json", files: &[], runtime: &[] };
    let woods = zone.at(CHARACTER, ARTIE);
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    for (id, title, intro, closing, surveyed) in [
        (3_956_011, 71392, 71387, 71394, &[1, 1, 1, 1, 1, 0][..]),
        (3_956_165, 71396, 71395, 71398, &[1, 1, 1, 1, 1, 0]),
        (3_958_591, 72015, 72014, 72017, &[1, 0]),
    ] {
        let offered = offer(&mut game, &woods, ARTIE, id, 1_000);
        let card = offered.replies.iter().find(|p| has_family(p, 49, 1, Some(id))).unwrap();
        assert_eq!(decode_quest_offer_49_1(card).unwrap().intro_text_string_id, intro);
        accept(&mut game, &woods, id, 1_010);
        let menu = interact(&mut game, &woods, ARTIE, 1_020);
        assert_eq!(npc_quest_chain::find_menu_option(&menu, title), None);
        let mut state = game.state();
        seed_quest(&mut state, id, QuestStatus::Active, surveyed);
        let mut ready = fixture.game(Some(state));
        let ready_menu = interact(&mut ready, &woods, ARTIE, 1_020);
        let forged = npc_select(ARTIE, menu_option(&ready_menu, title));
        npc_quest_chain::assert_packet_changes_nothing(&mut game, &woods, &forged, 1_030, "skip Artie’s survey");
        assert_eq!(pending_turnin(&game), None);

        game = ready;
        zone.talk(&mut game, CHARACTER, ARTIE, 1_040);
        assert_eq!(pending_turnin(&game), Some(id));
        release_end_screen(&mut game, &woods, id, ARTIE, closing, 1_050);
        send(&mut game, &woods, &quest_end_reply(id), 1_060);
        assert_eq!(quest_status(&game, id), QuestStatus::Completed);
    }
}

#[test]
fn toms_raven_and_sirius_are_separate_searches_with_one_animal_each() {
    use npc_quest_chain::{accept, offer, pick, pickups, quest_end_reply, release_end_screen};
    const TOM: u64 = 9_500_000_263;
    let zoo = ZoneQuests { default_file: "durango_zoo.json", files: &[], runtime: &[] };
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    fixture.copy_content("quest_nodes.json");
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let at = zoo.at(CHARACTER, TOM);
    let mut now = 1_000;
    for (quest, target, model, end) in [
        (3_953_111, "quest-somewhere", 198, 102_141),
        (3_953_039, "quest-animal", 403, 102_160),
    ] {
        let animals = pickups(target);
        let [animal] = animals.as_slice() else { panic!("Tom lost only one {target}") };
        assert_eq!(animal.model_id, model);
        offer(&mut game, &at, TOM, quest, now);
        accept(&mut game, &at, quest, now + 10);
        now += 20;
        if quest == 3_953_039 {
            let [x, _, z] = animal.position;
            assert!((x + 582.34).hypot(z - 513.27) < 15.0, "across from Zanna");
            pick(&mut game, CHARACTER, &pickups("quest-somewhere")[0], &mut now);
            assert_eq!(counts(&game, quest), [0, 0]);
        }
        pick(&mut game, CHARACTER, animal, &mut now);
        assert_eq!(counts(&game, quest), [1, 0]);
        zoo.talk(&mut game, CHARACTER, TOM, now + 10);
        release_end_screen(&mut game, &at, quest, TOM, end, now + 20);
        send(&mut game, &at, &quest_end_reply(quest), now + 30);
        assert_eq!(quest_status(&game, quest), QuestStatus::Completed);
        now += 50;
    }
}

#[test]
fn darrel_restarts_only_the_missed_round_and_the_last_tag_survives_an_extra_touch() {
    use npc_quest_chain::{accept, offer, quest_end_reply, release_end_screen};
    const DARREL: u64 = 9_500_000_118;
    const TED: u64 = 9_500_001_423;
    const ROBERTO: u64 = 9_500_001_352;
    const RUBERTO: u64 = 9_500_001_361;
    const RIBBERTO: u64 = 9_500_001_347;
    const FINAL: u32 = 3_950_438;
    let zone = ZoneQuests {
        default_file: "briarwood.json",
        files: &[(TED, "quest_spawned.json"), (ROBERTO, "quest_spawned.json"),
                 (RUBERTO, "quest_spawned.json"), (RIBBERTO, "quest_spawned.json")],
        runtime: &[(TED, 100_000_002_641), (ROBERTO, 100_000_002_642),
                   (RUBERTO, 100_000_002_640), (RIBBERTO, 100_000_002_643)],
    };
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let at = zone.at(CHARACTER, DARREL);
    let mut now = 1_000;
    for (id, first, line) in [(3_950_436, TED, 16096_i32), (3_950_437, RUBERTO, 16100), (FINAL, ROBERTO, 16098)] {
        offer(&mut game, &at, DARREL, id, now);
        accept(&mut game, &at, id, now + 10);
        let before = coins(&game);
        let hit = zone.talk(&mut game, CHARACTER, first, now + 20);
        assert!(hit.replies.iter().any(|p| p.starts_with(&[103, 0]) && p[2..6] == line.to_le_bytes()));
        assert!(!hit.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])));
        let miss = zone.talk(&mut game, CHARACTER, first, now + 30);
        assert!(miss.replies.iter().any(|p| p.starts_with(&[103, 0]) && p[2..6] == 427791_i32.to_le_bytes()));
        assert_eq!(pending_turnin(&game), None);
        assert_eq!(coins(&game), before);
        game = fixture.game(Some(game.state()));
        offer(&mut game, &at, DARREL, id, now + 40);
        accept(&mut game, &at, id, now + 50);
        assert!(counts(&game, id).iter().all(|n| *n == 0));
        let order: &[u64] = match id {
            3_950_436 => &[TED, ROBERTO, RUBERTO, RIBBERTO],
            3_950_437 => &[RUBERTO, TED, RIBBERTO, TED, ROBERTO, RUBERTO],
            _ => &[ROBERTO, RUBERTO, TED, ROBERTO, RIBBERTO, TED, RUBERTO, TED, RIBBERTO],
        };
        now += 100;
        for (index, &frog) in order.iter().enumerate() {
            zone.talk(&mut game, CHARACTER, frog, now);
            assert_eq!(counts(&game, id)[index], 1);
            now += 10;
        }
        zone.talk(&mut game, CHARACTER, first, now);
        zone.talk(&mut game, CHARACTER, DARREL, now + 10);
        assert_eq!(pending_turnin(&game), Some(id));
        let end = if id == FINAL { 9586 } else { 416261 };
        release_end_screen(&mut game, &at, id, DARREL, end, now + 20);
        send(&mut game, &at, &quest_end_reply(id), now + 30);
        assert_eq!(quest_status(&game, id), QuestStatus::Completed);
        now += 100;
    }
}

#[test]
fn the_shady_chugs_respond_in_the_field_and_irving_sends_you_to_hartley() {
    use npc_quest_chain::{accept, offer, release_end_screen};
    const IRVING: u64 = 9_000_000_225;
    const QUEST: u32 = 3_955_200;
    let zone = ZoneQuests {
        default_file: "farnum_farmstead.json",
        files: &[(9_500_003_929, "quest_spawned.json"), (9_500_003_931, "quest_spawned.json"),
                 (9_500_003_930, "quest_spawned.json")],
        runtime: &[(9_500_003_929, 100_000_090_035), (9_500_003_931, 100_000_090_036),
                   (9_500_003_930, 100_000_090_037)],
    };
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut state = zone_player(&fixture, CHARACTER, ADVENTURER).state();
    seed_quest(&mut state, 3_000_018, QuestStatus::Completed, &[1, 1]);
    let mut game = fixture.game(Some(state));
    let at = zone.at(CHARACTER, IRVING);
    offer(&mut game, &at, IRVING, QUEST, 1_000);
    accept(&mut game, &at, QUEST, 1_010);
    for (i, (key, line)) in [(9_500_000_282, 37721), (9_500_003_929, 37747),
                            (9_500_003_931, 37748), (9_500_003_930, 37749)].into_iter().enumerate() {
        let page = zone.talk(&mut game, CHARACTER, key, 1_020 + 10 * i as u64);
        assert_eq!(dialogue_body(&page), line);
        assert_eq!(pending_turnin(&game), None);
    }
    zone.talk(&mut game, CHARACTER, IRVING, 1_070);
    release_end_screen(&mut game, &at, QUEST, IRVING, 37724, 1_080);
}
#[test]
fn finding_mino_needs_one_silas_conversation_then_one_briarwood_visit() {
    use npc_quest_chain::{accept, offer, quest_end_reply, release_end_screen};
    const FIND: u32 = 3_955_821;
    const DORI: u64 = 9_500_000_343;
    const SILAS: u64 = 9_500_001_385;
    const MINO: u64 = 9_500_000_180;
    let zone = ZoneQuests {
        default_file: "lakeshore.json",
        files: &[(SILAS, "quest_spawned.json"), (MINO, "briarwood.json")],
        runtime: &[(SILAS, 100_000_003_069)],
    };
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let start = zone.at(CHARACTER, DORI);
    offer(&mut game, &start, DORI, FIND, 1_000);
    accept(&mut game, &start, FIND, 1_010);
    let speech = zone.talk(&mut game, CHARACTER, SILAS, 1_020);
    assert_eq!(dialogue_body(&speech), 36481);
    assert_eq!(counts(&game, FIND), [0, 0]);
    zone.answer(&mut game, CHARACTER, SILAS, 1, 1_030);
    assert_eq!(counts(&game, FIND), [1, 0]);
    let mut state = game.state();
    seed_quest(&mut state, FIND, QuestStatus::Active, &[1, 0, 0, 0]);
    game = fixture.game(Some(state));
    assert_eq!(counts(&game, FIND), [1, 0]);
    zone.talk(&mut game, CHARACTER, MINO, 1_040);
    assert_eq!(pending_turnin(&game), Some(FIND));
    let hedge = zone.at(CHARACTER, MINO);
    release_end_screen(&mut game, &hedge, FIND, MINO, 36482, 1_050);
    send(&mut game, &hedge, &quest_end_reply(FIND), 1_060);
    assert_eq!(quest_status(&game, FIND), QuestStatus::Completed);
}

#[test]
fn realmkeepers_leave_training_then_change_scenes_only_on_their_own_handoffs() {
    use npc_quest_chain::{accept, offer, quest_end_reply, quest_reply, visible_npcs, zone_player_unlocked};
    const DON: u64 = 9_000_000_186;
    const ZELDA: u64 = 9_000_000_136;
    const IRON: u32 = 3_040_062;
    const RETURN: u32 = 3_040_063;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    // The Skullz Chopper is a release ride, not in the base item table.
    fs::copy(
        npc_quest_chain::content_dir().with_file_name("release").join("item-table-supplement.json"),
        fixture.path().join("item-table-supplement.json"),
    ).unwrap();
    let black = ZoneQuests { default_file: "blackspore_swamp.json", files: &[], runtime: &[] };
    let ridge = ZoneQuests { default_file: "sunstone_valley.json", files: &[], runtime: &[] };
    let camp = black.at(CHARACTER, ZELDA);
    let hill = ridge.at(CHARACTER, DON);
    let mut training = zone_player_unlocked(&fixture, CHARACTER, 120, &[ADVENTURER, 120]);
    let mut state = training.state();
    let party = |game: &Gameplay| {
        game.npc_table().unwrap().visible().range(9_600_000_400..=9_600_000_443)
            .copied().collect::<Vec<_>>()
    };
    visible_npcs(&mut training, &camp);
    let trainers = [9_600_000_400, 9_600_000_401, 9_600_000_402, 9_600_000_403];
    assert_eq!(party(&training), trainers);
    for (actor, text) in trainers.into_iter().zip([439496, 439500, 439498, 439494]) {
        let page = black.talk(&mut training, CHARACTER, actor, 1_000 + actor % 100 * 100);
        assert_eq!(dialogue_body(&page), text);
    }
    seed_quest(&mut state, 3_040_057, QuestStatus::Completed, &[1; 7]);
    seed_quest(&mut state, IRON, QuestStatus::Active, &[1, 1, 1, 1, 1, 1, 0]);
    let mut game = fixture.game(Some(state));
    visible_npcs(&mut game, &camp);
    assert!(party(&game).is_empty());
    assert!(game.npc_table().unwrap().content_key(trainers[0]).is_none());
    visible_npcs(&mut game, &hill);
    assert!(party(&game).is_empty());
    let warning = ridge.talk(&mut game, CHARACTER, DON, 3_000);
    assert_eq!(dialogue_body(&warning), 5100302);
    assert!(party(&game).is_empty());
    ridge.answer(&mut game, CHARACTER, DON, 1, 3_010);
    let freed = [9_600_000_430, 9_600_000_431, 9_600_000_432, 9_600_000_433];
    assert_eq!(party(&game), freed);
    send(&mut game, &hill, &quest_end_reply(IRON), 3_020);
    assert_eq!(quest_status(&game, IRON), QuestStatus::Completed);
    assert_eq!(party(&game), freed);
    offer(&mut game, &hill, DON, RETURN, 3_030);
    send(&mut game, &hill, &quest_reply(RETURN, false), 3_040);
    assert_eq!(party(&game), freed);
    offer(&mut game, &hill, DON, RETURN, 3_050);
    accept(&mut game, &hill, RETURN, 3_060);
    assert!(party(&game).is_empty());
    let returned = [9_600_000_440, 9_600_000_441, 9_600_000_442, 9_600_000_443];
    visible_npcs(&mut game, &camp);
    assert_eq!(party(&game), returned);
    let mut abandoned = fixture.game(Some(game.state()));
    visible_npcs(&mut abandoned, &camp);
    send(&mut abandoned, &camp, &quest_abandon(RETURN), 3_065);
    assert!(party(&abandoned).is_empty());
    visible_npcs(&mut abandoned, &hill);
    assert_eq!(party(&abandoned), freed);
    black.talk(&mut game, CHARACTER, ZELDA, 3_070);
    assert_eq!(pending_turnin(&game), Some(RETURN));
    send(&mut game, &camp, &quest_end_reply(RETURN), 3_080);
    assert_eq!(quest_status(&game, RETURN), QuestStatus::Completed);
    send(&mut game, &camp, &quest_end_reply(RETURN), 3_090);
    let mut back = fixture.game(Some(game.state()));
    let rides: u32 = back.inventory_state().items.iter()
        .filter(|item| item.definition_id == 79_448).map(|item| item.count).sum();
    assert_eq!(rides, 1);
    visible_npcs(&mut back, &camp);
    assert_eq!(party(&back), returned);
    assert_eq!(party(&training), trainers);
}

#[test]
fn camp_and_rumbledome_handoffs_wait_for_the_players_reply() {
    use npc_quest_chain::{TALK_LABEL, interact, menu_option, npc_select, zone_player_unlocked};
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    for (quest, objective, actor, line, total) in [
        (3_957_927, 2, 9_500_000_297, 429083, 4),
        (3_957_927, 3, 9_500_000_294, 429087, 4),
        (3_958_510, 1, 9_500_000_298, 429221, 4),
        (3_958_510, 3, 9_500_000_318, 429227, 4),
        (3_950_395, 2, 9_500_000_324, 41416, 3),
        (3_950_399, 1, 9_500_000_318, 429552, 2),
        (3_040_060, 6, 9_000_000_408, 5100294, 7),
        (3_040_059, 6, 9_000_000_370, 5100296, 7),
        (3_040_061, 6, 9_000_000_176, 5100298, 7),
        (3_040_062, 6, 9_000_000_109, 5100300, 7),
        (3_040_062, 7, 9_000_000_186, 5100302, 7),
    ] {
        let file = if total == 7 { "sunstone_valley.json" } else { "greenwood_forest.json" };
        let zone = ZoneQuests { default_file: file, files: &[], runtime: &[] };
        let mut state = zone_player_unlocked(&fixture, CHARACTER, ADVENTURER, &[ADVENTURER, 120]).state();
        let mut before = vec![0; total];
        before[..objective - 1].fill(1);
        seed_quest(&mut state, quest, QuestStatus::Active, &before);
        let mut game = fixture.game(Some(state));
        game.set_event_clock(Some(1_782_907_200_000)); // July 1, summer camp
        let who = zone.at(CHARACTER, actor);
        let mut page = interact(&mut game, &who, actor, 1_000);
        if page.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])) {
            let option = menu_option(&page, TALK_LABEL);
            page = send(&mut game, &who, &npc_select(actor, option), 1_001);
        }
        assert_eq!(dialogue_body(&page), line, "{quest}/{objective}");
        assert_eq!(counts(&game, quest), before);
        assert_eq!(pending_turnin(&game), None);
        let reply = zone.answer(&mut game, CHARACTER, actor, 1, 1_010);
        before[objective - 1] = 1;
        assert_eq!(counts(&game, quest), before, "{quest}/{objective}");
        if objective == total {
            assert_eq!(pending_turnin(&game), Some(quest));
            assert!(reply.replies.iter().any(|p| has_family(p, 49, 13, Some(quest))));
        } else {
            assert_eq!(pending_turnin(&game), None);
            zone.answer(&mut game, CHARACTER, actor, 1, 1_020);
            assert_eq!(counts(&game, quest), before, "duplicate Okay");
        }
    }
}

#[test]
fn camp_treasure_accepts_either_hunt_only_once_and_preserves_the_return_to_robbie() {
    use osfr_tools::quest_engine::{CharacterEligibility, QuestEngine, QuestEvent};
    const TREASURE: u32 = 3_954_033;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut state = zone_player(&fixture, CHARACTER, ADVENTURER).state();
    seed_quest(&mut state, TREASURE, QuestStatus::Active, &[0, 0]);
    let win = |minigame_id| QuestEvent::FinishMinigame { minigame_id };
    for (first, second) in [(57, 1038), (1038, 57)] {
        let mut journal = QuestEngine::from_split_content(
            &fixture.quest_catalogue(), CHARACTER, CharacterEligibility::default(), state.npc_quests.clone(),
        ).unwrap();
        assert!(!journal.on_event(win(681)).unwrap().changed, "not a dig site");
        assert!(journal.on_event(win(first)).unwrap().changed);
        assert!(!journal.on_event(win(second)).unwrap().changed);
        assert_eq!(journal.progress(TREASURE).unwrap().counts, [1, 0]);
        assert!(journal.on_event(QuestEvent::TalkToNpc { npc_id: 9_500_000_318 }).unwrap().changed);
        assert_eq!(journal.progress(TREASURE).unwrap().counts, [1, 1]);
    }
}

#[test]
fn safries_birthday_visit_requires_the_filmed_thanks_reply() {
    const BAKE_OFF: u32 = 3_957_022;
    const SAFRIE: u64 = 9_000_000_045;
    let glade = ZoneQuests { default_file: "shrouded_glade.json", files: &[], runtime: &[] };
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut state = zone_player(&fixture, CHARACTER, ADVENTURER).state();
    let before = [1, 1, 1, 1, 1, 0, 0, 0, 0];
    seed_quest(&mut state, BAKE_OFF, QuestStatus::Active, &before);
    let mut game = fixture.game_as(CHARACTER, Some(state));
    let live = fixture.open_live_events([]);
    osfr_tools::event_calendar::write_override(
        &live,
        "birthday_bash",
        Some(osfr_tools::event_calendar::Mode::On),
    )
    .unwrap();
    game.set_world_dir(Some(live)).unwrap();
    let talk = glade.talk(&mut game, CHARACTER, SAFRIE, 1_000);
    let (text, rows) = dialogue_line(&talk.replies);
    assert_eq!(text, 428_457);
    assert_eq!(answer_labels(&rows), [407_512]);
    assert_eq!(counts(&game, BAKE_OFF), before);
    let reply = glade.answer(&mut game, CHARACTER, SAFRIE, 1, 1_001);
    assert!(objective_complete(&reply, BAKE_OFF, 6));
    assert_eq!(counts(&game, BAKE_OFF), [1, 1, 1, 1, 1, 1, 0, 0, 0]);
}

const NOMI: u64 = 9_500_000_509;
/// Hasti's content row and the extra spawn the client clicks (`npc_spawns_extra.json`).
const HASTI: u64 = 9_500_001_008;
const HASTI_SPAWN: u64 = 100_000_003_016;
/// Pux Frillwillow, quest 3000028's first Talk step (sanctuary.json).
const PUX: u64 = 9_500_000_517;

/// The fork's coin reward on every quest here (R).
const COINS: u32 = 30;

const SEASIDE: ZoneQuests = ZoneQuests {
    default_file: "seaside.json",
    files: &[],
    runtime: &[],
};
const SANCTUARY: ZoneQuests = ZoneQuests {
    default_file: "sanctuary.json",
    files: &[],
    runtime: &[(HASTI, HASTI_SPAWN)],
};

const WELCOME: ZoneQuest = ZoneQuest {
    id: 3_000_320,
    giver: SPRITZY,
    card: [93_283, 93_282, 93_284],
    steps: &[(SPRITZY, 93_316)],
    turnin: COLE,
    end_text: 93_335,
    coins: COINS,
    xp: 20,
    profile_xp: 20,
};
const TESTING: ZoneQuest = ZoneQuest {
    id: 3_000_323,
    giver: COLE,
    card: [93_447, 93_449, 93_454],
    steps: &[(BRENNA, 93_464)],
    turnin: COLE,
    end_text: 93_451,
    coins: COINS,
    xp: 30,
    profile_xp: 30,
};
const FEMININE: ZoneQuest = ZoneQuest {
    id: 3_000_360,
    giver: YANCY,
    card: [101_400, 101_408, 101_410],
    steps: &[(TAZINNA, 101_412), (EMUZZ, 101_414)],
    turnin: YANCY,
    end_text: 101_411,
    coins: COINS,
    xp: 20,
    profile_xp: 20,
};
const LITTLE_BROTHER: ZoneQuest = ZoneQuest {
    id: 3_000_301,
    giver: NOMI,
    card: [46_280, 46_279, 46_621],
    steps: &[(HASTI, 140_679)],
    turnin: NOMI,
    end_text: 73_239,
    // L1244: the wiki's 30, not the fork's 20.
    coins: 30,
    xp: 20,
    profile_xp: 20,
};

/// A player with `quest` active at `counts`, as its giver and earlier steps would have left it.
fn seeded(fixture: &Fixture, guid: u64, quest: &ZoneQuest, counts: &[u32]) -> Gameplay {
    let mut state = zone_player(fixture, guid, ADVENTURER).state();
    seed_quest(&mut state, quest.id, QuestStatus::Active, counts);
    fixture.game_as(guid, Some(state))
}

fn answer_labels(rows: &[[u32; 5]]) -> Vec<u32> {
    rows.iter().map(|row| row[2]).collect()
}

fn answer_rows(rows: &[[u32; 5]]) -> Vec<u32> {
    rows.iter().map(|row| row[0]).collect()
}

/// One Talk at Brenna opens the quiz; it does not complete the step.
fn start_quiz(game: &mut Gameplay, guid: u64, now: u64) {
    let talked = SEASIDE.talk(game, guid, BRENNA, now);
    assert_eq!(
        dialogue_body(&talked),
        93_464,
        "the quiz starts at its first line"
    );
    assert!(
        !talked.changed,
        "complete_after_dialogue must not complete on the Talk"
    );
    assert_eq!(counts(game, TESTING.id), [0, 0]);
}

#[test]
fn quartermaster_keeps_the_sword_and_map_quizzes_separate() {
    const SWORD: u32 = 3_955_917;
    const MAP: u32 = 3_955_941;
    const QUARTERMASTER: u64 = 9_500_000_201;
    let camp = ZoneQuests { default_file: "briarwood.json", files: &[], runtime: &[] };
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut state = zone_player(&fixture, CHARACTER, ADVENTURER).state();
    seed_quest(&mut state, SWORD, QuestStatus::Active, &[0, 0]);
    seed_quest(&mut state, MAP, QuestStatus::Active, &[1, 0, 0, 0, 0]);
    let mut game = fixture.game_as(CHARACTER, Some(state));
    let mut now = 1_000;
    let mut click = |game: &mut Gameplay, row| {
        now += 100;
        if row == 0 {
            camp.talk(game, CHARACTER, QUARTERMASTER, now)
        } else {
            camp.answer(game, CHARACTER, QUARTERMASTER, row, now)
        }
    };

    let start = click(&mut game, 0);
    assert_eq!(dialogue_body(&start), 73_510);
    assert_eq!(dialogue_body(&click(&mut game, 1)), 73_540); // Betsy
    assert_eq!(dialogue_body(&click(&mut game, 3)), 73_534); // Garish
    assert_eq!(dialogue_body(&click(&mut game, 1)), 73_540);
    assert_eq!(counts(&game, SWORD), [0, 0]);
    assert_eq!(dialogue_body(&click(&mut game, 2)), 73_548); // Garfablop
    click(&mut game, 1);
    assert_eq!(counts(&game, SWORD), [1, 0]);
    assert_eq!(counts(&game, MAP), [1, 0, 0, 0, 0]);

    assert_eq!(dialogue_body(&click(&mut game, 0)), 389_936);
    assert_eq!(dialogue_body(&click(&mut game, 1)), 389_983); // Warrior
    assert_eq!(dialogue_body(&click(&mut game, 1)), 389_936);
    assert_eq!(counts(&game, MAP), [1, 0, 0, 0, 0]);
    click(&mut game, 2); // Archer
    assert_eq!(counts(&game, MAP), [1, 1, 0, 0, 0]);
    let mut game = fixture.game_as(CHARACTER, Some(game.state()));
    assert_eq!(dialogue_body(&click(&mut game, 0)), 389_968);
    click(&mut game, 3); // Checkers
    assert_eq!(dialogue_body(&click(&mut game, 0)), 389_976);
    assert_eq!(dialogue_body(&click(&mut game, 2)), 389_998); // Four
    click(&mut game, 1);
    assert_eq!(counts(&game, MAP), [1, 1, 1, 1, 0]);
    assert_eq!(counts(&game, SWORD), [1, 0]);
    assert_eq!(pending_turnin(&game), None);
}
/// The right answers: continue, the Diggy question's row 2, its "correct" continue, then
/// the Seaspray question's row 3 (which ends the quiz).
const RIGHT: [(i32, u32); 3] = [(1, 93_466), (2, 93_470), (1, 93_474)];

#[test]
fn brennas_quiz_needs_the_right_answers() {
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = seeded(&fixture, CHARACTER, &TESTING, &[0, 0]);
    let now = 1_000;

    assert!(game.npc_ambient().is_some());
    let started = SEASIDE.talk(&mut game, CHARACTER, BRENNA, now);
    assert!(game.npc_ambient().is_none(), "no ambient interruptions during the quiz");
    let (text, rows) = dialogue_line(&started.replies);
    assert_eq!(text, 93_464);
    assert!(!started.changed, "the Talk does not complete the step");
    assert_eq!(answer_rows(&rows), [1]);
    assert_eq!(answer_labels(&rows), [93_465]);

    let question = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 1, now + 1);
    let (text, rows) = dialogue_line(&question.replies);
    assert_eq!(text, 93_466, "the first question");
    assert_eq!(answer_rows(&rows), [1, 2, 3]);
    assert_eq!(answer_labels(&rows), [21_311, 21_302, 93_337]);

    // A wrong answer plays the try-again line and changes no saved state.
    let before = saved(&game);
    let wrong = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 1, now + 2);
    let (text, rows) = dialogue_line(&wrong.replies);
    assert_eq!(text, 93_471, "the try-again line");
    assert_eq!(answer_labels(&rows), [93_472]);
    assert_eq!(saved(&game), before, "a wrong answer changed the save");

    // Its continue row re-asks the same question.
    let again = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 1, now + 3);
    assert_eq!(dialogue_body(&again), 93_466, "the retry re-asks");

    let correct = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 2, now + 4);
    assert_eq!(dialogue_body(&correct), 93_470, "the correct answer's line");
    assert_eq!(counts(&game, TESTING.id), [0, 0], "not the end yet");

    let next = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 1, now + 5);
    let (text, rows) = dialogue_line(&next.replies);
    assert_eq!(text, 93_474, "the second question");
    assert_eq!(answer_labels(&rows), [93_475, 93_476, 93_477]);

    let before = saved(&game);
    let wrong = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 2, now + 6);
    assert_eq!(dialogue_body(&wrong), 93_479, "the second try-again line");
    assert_eq!(saved(&game), before, "a wrong answer changed the save");
    let again = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 1, now + 7);
    assert_eq!(dialogue_body(&again), 93_474, "the retry re-asks");

    let before = saved(&game);
    let finished = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 3, now + 8);
    assert!(dialogue_closed(&finished.replies), "the last answer closes");
    assert!(game.npc_ambient().is_some(), "ambient turns resume after the last answer");
    assert!(
        objective_complete(&finished, TESTING.id, 1),
        "the step completes only after the last line"
    );
    assert_eq!(counts(&game, TESTING.id), [1, 0]);
    assert_ne!(saved(&game), before, "the finished quiz did not save");
    assert!(
        finished
            .replies
            .iter()
            .all(|packet| !has_family(packet, 49, 3, None) && !has_family(packet, 49, 4, None)),
        "a conversation adds and completes no quest"
    );

    // Cole's turn-in works after the quiz.
    let (coins_before, xp_before) = (coins(&game), profile_xp(&game, ADVENTURER));
    SEASIDE.turn_in(&mut game, CHARACTER, &TESTING, ADVENTURER, &mut (now + 20));
    assert_eq!(coins(&game), coins_before + COINS);
    assert_eq!(profile_xp(&game, ADVENTURER), xp_before + 30);
    assert_eq!(quest_status(&game, TESTING.id), QuestStatus::Completed);
}

#[test]
fn spritzy_lines_play_after_the_step_completes() {
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = seeded(&fixture, CHARACTER, &WELCOME, &[1, 0, 0]);
    let now = 1_000;

    let talked = SEASIDE.talk(&mut game, CHARACTER, SPRITZY, now);
    assert!(talked.changed, "the step completes on the first Talk");
    assert_eq!(counts(&game, WELCOME.id), [1, 1, 0]);
    assert!(
        objective_complete(&talked, WELCOME.id, 2),
        "the talk completes objective 2"
    );
    let (text, rows) = dialogue_line(&talked.replies);
    assert_eq!(text, 93_316, "her first line plays after the step");
    assert_eq!(answer_labels(&rows), [93_320, 93_322, 93_323]);

    let before = saved(&game);
    let answered = SEASIDE.answer(&mut game, CHARACTER, SPRITZY, 1, now + 1);
    let (text, rows) = dialogue_line(&answered.replies);
    assert_eq!(text, 93_324, "the chosen reply's follow-up line");
    assert_eq!(
        answer_labels(&rows),
        [103_085],
        "the last-line fallback label"
    );

    let finished = SEASIDE.answer(&mut game, CHARACTER, SPRITZY, 1, now + 2);
    assert!(dialogue_closed(&finished.replies), "the follow-up ends it");
    assert!(!finished.changed, "the step already completed on the Talk");
    assert_eq!(saved(&game), before, "the follow-up lines changed the save");
    assert!(
        finished
            .replies
            .iter()
            .all(|packet| !has_family(packet, 49, 3, None) && !has_family(packet, 49, 4, None)),
        "follow-up lines add and complete no quest"
    );

    // The dialog is gone; another 26/6 closes nothing and changes nothing.
    let after = SEASIDE.answer(&mut game, CHARACTER, SPRITZY, 300, now + 3);
    assert!(dialogue_closed(&after.replies));
    assert!(!after.changed);
    assert_eq!(saved(&game), before);
    assert_eq!(counts(&game, WELCOME.id), [1, 1, 0]);
}

#[test]
fn feminine_touch_replies_play_after_each_step() {
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = seeded(&fixture, CHARACTER, &FEMININE, &[0, 0, 0]);
    let now = 1_000;

    let tazinna = SEASIDE.talk(&mut game, CHARACTER, TAZINNA, now);
    assert!(tazinna.changed);
    let (text, rows) = dialogue_line(&tazinna.replies);
    assert_eq!((text, answer_labels(&rows)), (101_412, vec![101_413]));
    let before = saved(&game);
    let done = SEASIDE.answer(&mut game, CHARACTER, TAZINNA, 1, now + 1);
    assert!(dialogue_closed(&done.replies));
    assert_eq!(saved(&game), before, "her reply changed the save");
    assert_eq!(counts(&game, FEMININE.id), [1, 0, 0]);

    let emuzz = SEASIDE.talk(&mut game, CHARACTER, EMUZZ, now + 10);
    assert!(!emuzz.changed);
    let (text, rows) = dialogue_line(&emuzz.replies);
    assert_eq!((text, answer_labels(&rows)), (101_414, vec![101_415]));
    let before = saved(&game);
    let second = SEASIDE.answer(&mut game, CHARACTER, EMUZZ, 1, now + 11);
    let (text, rows) = dialogue_line(&second.replies);
    assert_eq!((text, answer_labels(&rows)), (101_416, vec![103_597]));
    assert_eq!(saved(&game), before, "credit before Emuzz’s last answer");
    let done = SEASIDE.answer(&mut game, CHARACTER, EMUZZ, 1, now + 12);
    assert!(dialogue_closed(&done.replies));
    assert_eq!(counts(&game, FEMININE.id), [1, 1, 0]);
}

#[test]
fn disconnect_mid_quiz_restarts_it() {
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = seeded(&fixture, CHARACTER, &TESTING, &[0, 0]);
    let now = 1_000;
    start_quiz(&mut game, CHARACTER, now);
    let question = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 1, now + 1);
    assert_eq!(dialogue_body(&question), 93_466);

    let mut back = fixture.reload_serialized(&game);
    assert_eq!(quest_status(&back, TESTING.id), QuestStatus::Active);
    assert_eq!(counts(&back, TESTING.id), [0, 0], "the step is still open");
    assert_eq!(pending_turnin(&back), None);
    let restarted = SEASIDE.talk(&mut back, CHARACTER, BRENNA, now + 20);
    let (text, rows) = dialogue_line(&restarted.replies);
    assert_eq!(text, 93_464, "the reconnect restarts at the first line");
    assert_eq!(answer_labels(&rows), [93_465]);

    // The quiz still needs its right answers after the restart.
    for (row, text) in RIGHT {
        let next = SEASIDE.answer(&mut back, CHARACTER, BRENNA, row, now + 21);
        assert_eq!(dialogue_body(&next), text);
    }
    let finished = SEASIDE.answer(&mut back, CHARACTER, BRENNA, 3, now + 24);
    assert!(objective_complete(&finished, TESTING.id, 1));
    assert_eq!(counts(&back, TESTING.id), [1, 0]);
}

#[test]
fn unknown_choice_closes_without_change() {
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = seeded(&fixture, CHARACTER, &TESTING, &[0, 0]);
    let now = 1_000;
    start_quiz(&mut game, CHARACTER, now);
    let question = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 1, now + 1);
    assert_eq!(dialogue_body(&question), 93_466);

    let before = saved(&game);
    let unknown = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 99, now + 2);
    assert!(
        dialogue_closed(&unknown.replies),
        "an unknown answer closes"
    );
    assert!(!unknown.changed, "an unknown answer changed gameplay");
    assert_eq!(saved(&game), before, "an unknown answer changed the save");
    assert!(
        unknown
            .replies
            .iter()
            .all(|packet| !has_family(packet, 49, 3, None)
                && !has_family(packet, 49, 4, None)
                && !has_family(packet, 49, 10, None)),
        "an unknown answer completes nothing"
    );

    // The conversation is closed; a later valid row does nothing either.
    let later = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 2, now + 3);
    assert!(dialogue_closed(&later.replies));
    assert!(!later.changed);
    assert_eq!(saved(&game), before);

    // The step is still open and a new Talk restarts the quiz.
    start_quiz(&mut game, CHARACTER, now + 4);
}

#[test]
fn quest_offer_choice_still_works() {
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let mut now = 1_000;
    let talked = SEASIDE.talk(&mut game, CHARACTER, SPRITZY, now);
    let (_, rows) = dialogue_line(&talked.replies);
    assert_eq!(
        answer_labels(&rows),
        [93_283, 8_075],
        "the quest row and Goodbye, unchanged"
    );
    assert_eq!(answer_rows(&rows), [301, 300]);
    assert!(game.npc_ambient().is_none(), "the active quest choice has the floor");
    SEASIDE.accept(&mut game, CHARACTER, &WELCOME, &mut now);
    assert!(game.npc_ambient().is_some(), "a quest in progress is not an open dialogue");
    assert_eq!(quest_status(&game, WELCOME.id), QuestStatus::Active);
    // A fresh Talk with no open step at Spritzy still builds the ordinary single
    // line dialog, not a conversation.
    let again = SEASIDE.talk(&mut game, CHARACTER, SPRITZY, now + 20);
    let (text, rows) = dialogue_line(&again.replies);
    assert_eq!(text, 93_282, "Spritzy's greeting body");
    assert_eq!(answer_rows(&rows), [300], "only the Goodbye row");
}

#[test]
fn bad_dialogue_data_is_refused() {
    let fixture = Fixture::minimal(CHARACTER);
    let catalogue = fixture.quest_catalogue();

    let bad = [
        (
            "six choices",
            json!([{
                "text_id": 93_316,
                "choices": (0..6)
                    .map(|_| json!({"response_text_id": 93_320}))
                    .collect::<Vec<_>>(),
            }]),
        ),
        (
            "seventeen lines",
            json!(
                (0..17)
                    .map(|index| json!({"text_id": 1000 + index}))
                    .collect::<Vec<_>>()
            ),
        ),
        (
            "then depth three",
            json!([{
                "text_id": 1,
                "choices": [{
                    "response_text_id": 2,
                    "then": [{
                        "text_id": 3,
                        "choices": [{
                            "response_text_id": 4,
                            "then": [{
                                "text_id": 5,
                                "choices": [{
                                    "response_text_id": 6,
                                    "then": [{"text_id": 7}],
                                }],
                            }],
                        }],
                    }],
                }],
            }]),
        ),
    ];
    for (label, lines) in bad {
        let original = fixture.patch_quest("zone_seaside.json", WELCOME.id, |record| {
            record["objectives"][1]["lines"] = lines;
        });
        let mut game = Gameplay::load(fixture.path(), None).expect("opening fixture loads");
        let error = game
            .bind_npc_quest_catalogue(&catalogue, CHARACTER)
            .expect_err(label);
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData, "{label}");
        fs::write(catalogue.join("quests/zone_seaside.json"), &original).unwrap();
    }

    // The restored file binds again, so the refusals were about the data.
    let mut game = Gameplay::load(fixture.path(), None).expect("opening fixture loads");
    game.bind_npc_quest_catalogue(&catalogue, CHARACTER)
        .expect("the restored quest content binds");
}

#[test]
fn two_players_quiz_independently() {
    let fixture = Fixture::minimal(CHARACTER);
    let mut a = seeded(&fixture, CHARACTER, &TESTING, &[0, 0]);
    let mut b = seeded(&fixture, OTHER, &TESTING, &[0, 0]);

    let b_before = saved(&b);
    start_quiz(&mut a, CHARACTER, 1_000);
    for (row, text) in RIGHT {
        let next = SEASIDE.answer(&mut a, CHARACTER, BRENNA, row, 1_001);
        assert_eq!(dialogue_body(&next), text);
    }
    assert_eq!(saved(&b), b_before, "A's quiz changed B");
    let finished = SEASIDE.answer(&mut a, CHARACTER, BRENNA, 3, 1_004);
    assert!(objective_complete(&finished, TESTING.id, 1));
    assert_eq!(counts(&a, TESTING.id), [1, 0]);
    assert_eq!(counts(&b, TESTING.id), [0, 0], "B did not answer A's quiz");

    // B's own quiz is untouched and still needs its right answers.
    start_quiz(&mut b, OTHER, 1_010);
    for (row, text) in RIGHT {
        let next = SEASIDE.answer(&mut b, OTHER, BRENNA, row, 1_011);
        assert_eq!(dialogue_body(&next), text);
    }
    let finished = SEASIDE.answer(&mut b, OTHER, BRENNA, 3, 1_014);
    assert!(objective_complete(&finished, TESTING.id, 1));
    assert_eq!(counts(&a, TESTING.id), [1, 0], "B's quiz changed A");
    let (a_coins, b_coins) = (coins(&a), coins(&b));
    SEASIDE.turn_in(&mut a, CHARACTER, &TESTING, ADVENTURER, &mut 2_000);
    SEASIDE.turn_in(&mut b, OTHER, &TESTING, ADVENTURER, &mut 2_000);
    assert_eq!(coins(&a), a_coins + COINS);
    assert_eq!(coins(&b), b_coins + COINS);
}

/// F810: the start gate checked range once; every later answer repeats it. A player who walked
/// or zoned away cannot keep answering, and the last answer from afar completes nothing.
#[test]
fn answers_from_out_of_reach_end_the_quiz() {
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = seeded(&fixture, CHARACTER, &TESTING, &[0, 0]);
    let brenna = SEASIDE.at(CHARACTER, BRENNA);
    let mut walked = brenna.clone();
    walked.position[0] += 40.0;
    let mut zoned = brenna.clone();
    zoned.zone_id = 5;

    for (label, away) in [("walked", walked), ("zoned", zoned)] {
        let mut now = 1_000;
        start_quiz(&mut game, CHARACTER, now);
        // Up to the last question, in reach.
        for (row, text) in RIGHT {
            now += 10;
            let next = SEASIDE.answer(&mut game, CHARACTER, BRENNA, row, now);
            assert_eq!(dialogue_body(&next), text, "{label}");
        }
        // The last, right answer from afar ends the quiz and completes nothing.
        let before = saved(&game);
        let far = send(&mut game, &away, &dialogue_choice(3), now + 10);
        assert!(dialogue_closed(&far.replies), "{label}: the dialog closes");
        assert!(!far.changed, "{label}");
        assert_eq!(saved(&game), before, "{label}: an away answer saved");
        assert_eq!(counts(&game, TESTING.id), [0, 0], "{label}");
        assert!(
            far.replies
                .iter()
                .all(|packet| !has_family(packet, 49, 4, None)
                    && !packet.starts_with(&[26, 0, 3, 0])),
            "{label}: nothing but the close"
        );

        // Back in reach the cursor is gone: the same answer closes and credits nothing.
        let later = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 3, now + 20);
        assert!(dialogue_closed(&later.replies), "{label}");
        assert_eq!(counts(&game, TESTING.id), [0, 0], "{label}");
        assert_eq!(saved(&game), before, "{label}");
    }

    // A fresh Talk in reach still works and finishes the quiz.
    start_quiz(&mut game, CHARACTER, 5_000);
    for (row, text) in RIGHT {
        let next = SEASIDE.answer(&mut game, CHARACTER, BRENNA, row, 5_010);
        assert_eq!(dialogue_body(&next), text);
    }
    let finished = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 3, 5_020);
    assert!(objective_complete(&finished, TESTING.id, 1));
}

/// F810: a `complete_after_dialogue` conversation on the last step opens the 49/13 end screen
/// when it finishes. Like the held Talk turn-in it names the actor the client clicked (an
/// extra spawn's runtime GUID, not the content key) and no 26/4 closes the dialog first.
/// Nomi's Little Brother is cut down to Hasti's conversation, so Hasti is its last step.
#[test]
fn a_finished_final_conversation_opens_the_end_screen_at_the_clicked_actor() {
    let fixture = Fixture::minimal(CHARACTER);
    fixture.patch_quest("zone_sanctuary.json", LITTLE_BROTHER.id, |record| {
        let objectives = record["objectives"].as_array_mut().unwrap();
        objectives.truncate(1);
        objectives[0]["complete_after_dialogue"] = json!(true);
        objectives[0]["lines"] = json!([{"text_id": 140_679}]);
    });
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let (coins_before, xp_before) = (coins(&game), profile_xp(&game, ADVENTURER));
    let mut now = 1_000;
    SANCTUARY.accept(&mut game, CHARACTER, &LITTLE_BROTHER, &mut now);

    let talked = SANCTUARY.talk(&mut game, CHARACTER, HASTI, now);
    assert_eq!(dialogue_body(&talked), 140_679, "the conversation starts");
    assert!(!talked.changed, "the Talk does not complete the step");
    assert_eq!(pending_turnin(&game), None);

    let finished = SANCTUARY.answer(&mut game, CHARACTER, HASTI, 1, now + 1);
    assert!(finished.changed);
    assert_eq!(pending_turnin(&game), Some(LITTLE_BROTHER.id));
    let end_screen = finished
        .replies
        .iter()
        .find(|packet| has_family(packet, 49, 13, Some(LITTLE_BROTHER.id)))
        .expect("the finished conversation opens the end screen");
    assert_eq!(
        end_screen[6..14],
        HASTI_SPAWN.to_le_bytes(),
        "the 49/13 names the clicked runtime actor, not the content key"
    );
    assert!(
        !dialogue_closed(&finished.replies),
        "the end screen opens over the dialog, as the held Talk path does"
    );

    finish_quest(
        &mut game,
        &SANCTUARY.at(CHARACTER, HASTI),
        LITTLE_BROTHER.id,
        ADVENTURER,
        LITTLE_BROTHER.coins,
        LITTLE_BROTHER.profile_xp,
        now + 4,
    );
    assert_eq!(coins(&game), coins_before + LITTLE_BROTHER.coins);
    assert_eq!(
        profile_xp(&game, ADVENTURER),
        xp_before + LITTLE_BROTHER.profile_xp
    );
}

/// F810: a real 26/23 of the conversation's own quest ends it; a refused one changes nothing.
#[test]
fn abandoning_the_quest_ends_its_conversation_only_when_it_abandons() {
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = seeded(&fixture, CHARACTER, &TESTING, &[0, 0]);
    let brenna = SEASIDE.at(CHARACTER, BRENNA);
    start_quiz(&mut game, CHARACTER, 1_000);
    let question = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 1, 1_001);
    assert_eq!(dialogue_body(&question), 93_466);

    // An abandon of a quest that is not active changes nothing, the quiz goes on.
    let before = saved(&game);
    let refused = send(&mut game, &brenna, &quest_abandon(WELCOME.id), 1_002);
    assert!(!refused.changed);
    assert_eq!(saved(&game), before, "a refused abandon changed the save");
    let still = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 2, 1_003);
    assert_eq!(dialogue_body(&still), 93_470, "the quiz survived");

    let abandoned = send(&mut game, &brenna, &quest_abandon(TESTING.id), 1_004);
    assert!(abandoned.changed, "the real abandon took");
    let dead = SEASIDE.answer(&mut game, CHARACTER, BRENNA, 1, 1_005);
    assert!(dialogue_closed(&dead.replies), "no quiz left to continue");
    assert!(
        dead.replies
            .iter()
            .all(|packet| !packet.starts_with(&[26, 0, 3, 0])),
        "an answer after the abandon shows no line"
    );
}

/// F810: the 26/4 close and another NPC's 26/8 each end the conversation, and the staged clone
/// that holds the cleared cursor is committed by the real `Gateway::handle_at` although the
/// outcome carries no change (a gateway that dropped it would let the next 26/6 continue).
#[test]
fn close_and_another_menu_end_the_conversation_through_the_gateway() {
    let fixture = Fixture::minimal(CHARACTER);
    let seed = seeded(&fixture, CHARACTER, &TESTING, &[0, 0]).state();
    let at = SEASIDE.at(CHARACTER, BRENNA).position;
    let quiz_right = |gateway: &mut osfr_tools::gateway::Gateway, now: u64| {
        let replies = gateway_talk(gateway, BRENNA, now);
        assert_eq!(dialogue_line(&replies).0, 93_464);
        let replies = gateway_send(gateway, &dialogue_choice(1), now + 2);
        assert_eq!(dialogue_line(&replies).0, 93_466, "the question is open");
    };

    // Control: without a close the same answer continues the quiz.
    let mut gateway = fixture.session(CHARACTER, at, Some(seed.clone()));
    quiz_right(&mut gateway, 1_000);
    let next = gateway_send(&mut gateway, &dialogue_choice(2), 1_010);
    assert_eq!(dialogue_line(&next).0, 93_470, "the cursor is live");

    // 26/4: the player closes the dialog; the next answer finds no conversation.
    let mut gateway = fixture.session(CHARACTER, at, Some(seed.clone()));
    quiz_right(&mut gateway, 1_000);
    gateway_send(&mut gateway, &[26, 0, 4, 0], 1_010);
    let dead = gateway_send(&mut gateway, &dialogue_choice(2), 1_020);
    assert!(dialogue_closed(&dead), "the close was committed");
    assert!(
        dead.iter()
            .all(|packet| !packet.starts_with(&[26, 0, 3, 0]))
    );

    // 26/8 at Cole (within reach of Brenna): his menu ends the conversation.
    let mut gateway = fixture.session(CHARACTER, at, Some(seed.clone()));
    quiz_right(&mut gateway, 1_000);
    let menu = gateway_send(&mut gateway, &npc_interact(COLE), 1_010);
    assert!(menu.iter().any(|packet| packet.starts_with(&[26, 0, 9, 0])));
    let dead = gateway_send(&mut gateway, &dialogue_choice(2), 1_020);
    assert!(
        dead.iter()
            .all(|packet| !packet.starts_with(&[26, 0, 3, 0]))
    );
    let last = gateway_send(&mut gateway, &dialogue_choice(3), 1_030);
    assert!(last.iter().all(|packet| !has_family(packet, 49, 10, None)));
    assert_eq!(
        counts(gateway.gameplay().unwrap(), TESTING.id),
        [0, 0],
        "answers after the switch completed nothing"
    );

    // 26/23 of the quest ends the conversation too.
    let mut gateway = fixture.session(CHARACTER, at, Some(seed));
    quiz_right(&mut gateway, 1_000);
    gateway_send(&mut gateway, &quest_abandon(TESTING.id), 1_010);
    let dead = gateway_send(&mut gateway, &dialogue_choice(2), 1_020);
    assert!(
        dead.iter()
            .all(|packet| !packet.starts_with(&[26, 0, 3, 0]))
    );
}

#[test]
fn take_a_number_pux_distinguishes_the_request_reminder_and_handoff() {
    let fixture = Fixture::minimal(CHARACTER);
    for (progress, line, after) in [
        ([0, 0, 0, 0, 0], 140_667, [1, 0, 0, 0, 0]),
        ([1, 0, 0, 0, 0], 395_252, [1, 0, 0, 0, 0]),
        ([1, 1, 0, 0, 0], 393_180, [1, 1, 1, 0, 0]),
    ] {
        let mut state = zone_player(&fixture, CHARACTER, ADVENTURER).state();
        seed_quest(&mut state, 3_000_028, QuestStatus::Active, &progress);
        let mut game = fixture.game_as(CHARACTER, Some(state));
        let talked = SANCTUARY.talk(&mut game, CHARACTER, PUX, 1_000);
        assert_eq!(dialogue_body(&talked), line);
        assert_eq!(counts(&game, 3_000_028), after);
    }
}
