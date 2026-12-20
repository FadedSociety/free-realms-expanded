//! T407: Postman (profile 4) is learnable from a drawn trainer, and every job an
//! enabled quest pays or gates has a learn path.
//!
//! Before T407 the only enabled Postman quest, "Postman: Trail of Mail" (3130032),
//! paid 5 Postman XP no player could receive: `job_trainers.json` had no profile-4
//! row, so the locked-profile reward gate (`rewards::locked_job_profile`) refused
//! every turn-in. The fix is one content row (Flitter in Sanctuary, menu label
//! 412445 "Become a Postman"); no production Rust changed.
//!
//! Every packet goes through `Gameplay::handle_in_world`, the router the gateway
//! session calls. Client wire evidence, unchanged by this slice: 26/8 interact
//! `0x008b6bc0`; 26/9 menu `0x00aa2360 -> 0x00aa2220 -> 0x00aa1600 -> 0x00aa04d0`
//! (option count, then seven dwords per option read by `0x00a9dca0`, the label
//! third); 26/10 select `0x00a36f80`; 26/13 job select, applied by
//! `ProcessProfileSwap` `0x00bfb620` only with Chest and Legs; 26/6 `0x009f5890`;
//! 49/1 `0x00c7bb60`; 49/2 `0x00a86400`; 49/13 `0x00c7b990`; 49/14 `0x00a864c0`.

#[path = "common/job_playtest.rs"]
mod job_playtest;
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;

use npc_quest_chain::{
    CHARACTER, Fixture, accept, active_job, assert_packet_changes_nothing, character_at_for,
    content_dir, content_position, end_screen_reward, finish_quest, interact, menu_option,
    npc_interact, npc_select, offer, profile_xp, quest_end_reply, read_json, release_end_screen,
    saved, select_job, send, talk_step,
};
use osfr_tools::{
    character_store::CharacterState,
    gameplay::{Gameplay, Outcome},
    profiles::Profiles,
    quest_engine::{CharacterEligibility, QuestEngine},
};
use std::{collections::BTreeSet, fs};

/// Flitter, `sanctuary.json`: the profile-4 row of `job_trainers.json`.
const TRAINER: u64 = 9_000_000_091;
const BECOME_A_POSTMAN: u32 = 412_445;
const POSTMAN: i32 = 4;
const ADVENTURER: i32 = 1;
/// The opening save's other job; unlike Adventurer it wears a Chest/Legs outfit.
const BRAWLER: i32 = 43;
const QUEST: u32 = 3_130_032;
const GIVER: u64 = 9_000_000_173;
const POSTCHUG: u64 = 9_000_000_172;
const TARGET: u64 = 9_000_000_317;
const END_TEXT: u32 = 141_831;
/// The play package's Postman Chest and Legs starter pieces.
const CHEST_AND_LEGS: [i32; 2] = [12_827, 13_197];

fn at(npc: u64, file: &str) -> CharacterState {
    character_at_for(CHARACTER, 0, content_position(file, npc))
}

fn unlocked(game: &Gameplay) -> BTreeSet<i32> {
    game.state().profiles.expect("profiles").unlocked
}

fn owned(game: &Gameplay, definition: i32) -> u32 {
    let items = game.state().inventory.items;
    items
        .iter()
        .filter(|item| item.definition_id == definition)
        .map(|item| item.count)
        .sum()
}

fn said(outcome: &Outcome, text: &str) -> bool {
    outcome
        .replies
        .iter()
        .any(|reply| String::from_utf8_lossy(reply).contains(text))
}

/// A refusal may answer with a chat line or an error; either way the save is unchanged.
fn assert_refused(game: &mut Gameplay, who: &CharacterState, packet: &[u8], now: u64, label: &str) {
    let before = saved(game);
    let outcome = game.handle_in_world(packet, who, now);
    assert!(!outcome.is_ok_and(|outcome| outcome.changed), "{label}");
    assert_eq!(saved(game), before, "{label} changed the save");
}

#[test]
fn a_new_player_learns_postman_at_flitter_and_is_paid_for_trail_of_mail() {
    let fixture = Fixture::new();
    job_playtest::install_starter_outfits(fixture.path());
    let mut game = fixture.game(None);
    assert!(
        !unlocked(&game).contains(&POSTMAN),
        "the opening save lacks Postman"
    );
    let trainer = at(TRAINER, "sanctuary.json");
    let [x, y, z] = trainer.position;
    let far = character_at_for(CHARACTER, 0, [x + 500.0, y, z]);
    let mut now = 1_000;

    assert_refused(&mut game, &far, &npc_interact(TRAINER), now, "far 26/8");
    assert_refused(
        &mut game,
        &trainer,
        &npc_select(TRAINER, 1),
        now,
        "26/10, no menu",
    );
    let menu = interact(&mut game, &trainer, TRAINER, now);
    let choice = menu_option(&menu, BECOME_A_POSTMAN);
    let forged = npc_select(TRAINER, choice + 50);
    assert_refused(&mut game, &trainer, &forged, now + 1, "unoffered 26/10");
    assert_refused(&mut game, &trainer, &forged[..12], now + 1, "short 26/10");
    assert!(!unlocked(&game).contains(&POSTMAN));

    // The refusals left the open menu usable: its Learn choice unlocks Postman.
    let learned = send(&mut game, &trainer, &npc_select(TRAINER, choice), now + 2);
    assert!(learned.changed && said(&learned, "You learned the Postman job"));
    assert!(unlocked(&game).contains(&POSTMAN));
    assert_eq!(
        active_job(&game),
        ADVENTURER,
        "learning does not switch jobs"
    );
    for piece in CHEST_AND_LEGS {
        assert_eq!(owned(&game, piece), 1, "starter piece {piece} granted once");
    }

    // The starter outfit passes the client's Chest/Legs gate, so 26/13 activates
    // Postman. Switching back proves the reward follows the quest's job map.
    now += 10;
    let switched = send(&mut game, &trainer, &select_job(POSTMAN), now);
    assert!(
        switched
            .replies
            .iter()
            .any(|r| r.starts_with(&[38, 0, 21, 0]))
    );
    assert_eq!(active_job(&game), POSTMAN);
    send(&mut game, &trainer, &select_job(BRAWLER), now + 1);
    assert_eq!(active_job(&game), BRAWLER);

    let giver = at(GIVER, "shrouded_glade.json");
    let postchug = at(POSTCHUG, "wugachug.json");
    let target = at(TARGET, "wilds.json");
    now += 10;
    offer(&mut game, &giver, GIVER, QUEST, now);
    accept(&mut game, &giver, QUEST, now + 10);
    talk_step(&mut game, &postchug, POSTCHUG, now + 20, "Trail of Mail: Postchug");
    talk_step(&mut game, &target, TARGET, now + 25, "Trail of Mail: Emahl");
    let end = release_end_screen(&mut game, &target, QUEST, TARGET, END_TEXT, now + 30);
    assert_eq!(end_screen_reward(&end), (5, 5));
    let items = game.state().inventory.items;
    finish_quest(&mut game, &target, QUEST, POSTMAN, 5, 5, now + 40);
    assert_eq!(
        game.state().inventory.items,
        items,
        "the quest grants no item"
    );
    assert_eq!(profile_xp(&game, POSTMAN), 5);
    let replay = quest_end_reply(QUEST);
    assert_packet_changes_nothing(&mut game, &target, &replay, now + 50, "replayed 49/14");

    // Relog keeps the job, outfit, wallet and completed quest; the trainer then
    // refuses a second lesson without granting the outfit again.
    let paid = saved(&game);
    let mut game = fixture.reload_serialized(&game);
    assert_eq!(saved(&game), paid, "relog changed the save");
    let menu = interact(&mut game, &trainer, TRAINER, now + 60);
    assert!(npc_quest_chain::find_menu_option(&menu, BECOME_A_POSTMAN).is_none());
    assert_refused(&mut game, &trainer, &npc_select(TRAINER, choice), now + 61, "retired lesson");
    assert_eq!(saved(&game), paid, "a second lesson changed the save");
}

#[test]
fn blacksmith_rank_recipes_arrive_with_the_lesson_not_the_postman_quest() {
    use npc_quest_chain::{breadcrumb_start, find_menu_option, pending_turnin};

    const FELIPE: u64 = 9_000_000_086;
    const SMITTY: u64 = 9_000_000_206;
    const REFERRAL: u32 = 3_130_001;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    fixture.copy_content("recipes.json");
    job_playtest::install_starter_outfits(fixture.path());
    let felipe = at(FELIPE, "sanctuary.json");
    let smitty = at(SMITTY, "snowhill.json");
    let updates = |out: &Outcome, op| out.replies.iter().filter(|p| p.starts_with(&[63, 0, op])).count();

    for order in [[SMITTY, FELIPE], [FELIPE, SMITTY]] {
        let mut game = fixture.game(None);
        let initial = game.state().learned_recipes;
        let mut now = 1_000;
        for trainer in order {
            let before = game.state().learned_recipes;
            if trainer == SMITTY {
                let menu = interact(&mut game, &smitty, SMITTY, now);
                let smith = menu_option(&menu, 412_314);
                let miner = menu_option(&menu, 139_748);
                let lesson = send(&mut game, &smitty, &npc_select(SMITTY, smith), now + 1);
                assert!(lesson.changed && unlocked(&game).contains(&16));
                assert_eq!(updates(&lesson, 5), 1, "one complete recipe book");
                assert_eq!(updates(&lesson, 1), 0, "no individual recipe popups");
                let learned = game.state().learned_recipes;
                for recipe in [194, 195, 197, 199, 203] {
                    assert!(!before.contains(&recipe) && learned.contains(&recipe));
                }
                assert!(!learned.contains(&187), "Motorsmith Gloves require their quest");
                let menu = interact(&mut game, &smitty, SMITTY, now + 2);
                assert_eq!(find_menu_option(&menu, 412_314), None);
                assert_eq!(menu_option(&menu, 139_748), miner, "Miner keeps its own option");
                assert_refused(&mut game, &smitty, &npc_select(SMITTY, smith), now + 3, "old lesson");
                assert!(!unlocked(&game).contains(&14));
            } else {
                send(&mut game, &felipe, &breadcrumb_start(1964), now);
                let accepted = accept(&mut game, &felipe, REFERRAL, now + 1);
                let menu = interact(&mut game, &felipe, FELIPE, now + 2);
                let choice = menu_option(&menu, BECOME_A_POSTMAN);
                let lesson = send(&mut game, &felipe, &npc_select(FELIPE, choice), now + 3);
                assert!(lesson.changed && unlocked(&game).contains(&POSTMAN));
                assert_eq!(pending_turnin(&game), Some(REFERRAL));
                let paid = finish_quest(&mut game, &felipe, REFERRAL, ADVENTURER, 5, 0, now + 4);
                let switched = send(&mut game, &felipe, &select_job(POSTMAN), now + 5);
                assert_eq!(active_job(&game), POSTMAN);
                for out in [&accepted, &lesson, &paid, &switched] {
                    assert_eq!(updates(out, 1) + updates(out, 5), 0, "not a recipe source");
                }
                assert_eq!(game.state().learned_recipes, before);
            }
            now += 100;
        }
        let saved_book = game.state().learned_recipes;
        assert!(initial.is_subset(&saved_book));
        let mut back = fixture.reload_serialized(&game);
        assert_eq!(back.state().learned_recipes, saved_book);
        let menu = interact(&mut back, &felipe, FELIPE, now);
        assert_eq!(find_menu_option(&menu, BECOME_A_POSTMAN), None);
        for piece in CHEST_AND_LEGS {
            assert_eq!(owned(&back, piece), 1);
        }
    }
}

/// A quest that pays (`rewards[].job_xp`) or gates (`job`) a profile no player can
/// unlock is dead content: the reward gate refuses its turn-in forever. A profile
/// is learnable when the opening save unlocks it or a trainer row teaches it after
/// a learnable prerequisite.
#[test]
fn every_job_paid_or_gated_by_an_enabled_quest_has_a_learn_path() {
    let fixture = Fixture::new();
    let profiles = Profiles::load(fixture.path(), None).unwrap();
    let trainers = profiles.load_trainers(&content_dir()).unwrap();
    let mut learnable = profiles.state().unlocked.clone();
    while let Some(row) = trainers.iter().find(|row| {
        !learnable.contains(&row.profile)
            && row
                .requires
                .as_ref()
                .is_none_or(|need| learnable.contains(&need.profile))
    }) {
        learnable.insert(row.profile);
    }

    let engine = QuestEngine::from_split_content(
        &content_dir(),
        CHARACTER,
        CharacterEligibility::default(),
        None,
    )
    .unwrap();
    let mut needed = BTreeSet::new();
    for entry in fs::read_dir(content_dir().join("quests")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        for quest in read_json(&path)["records"].as_array().unwrap() {
            let id = quest["id"].as_u64().unwrap();
            if !engine.is_enabled(u32::try_from(id).unwrap()) {
                continue;
            }
            let paid = quest["rewards"].as_array().unwrap().iter();
            let paid = paid.flat_map(|reward| reward["job_xp"].as_object().into_iter().flatten());
            let paid = paid.map(|(profile, _)| profile.parse::<i64>().unwrap());
            for profile in quest["job"].as_i64().into_iter().chain(paid) {
                needed.insert((i32::try_from(profile).unwrap(), id));
            }
        }
    }
    assert!(
        needed.contains(&(POSTMAN, u64::from(QUEST))),
        "the audit must see Trail of Mail paying Postman"
    );
    let dead: Vec<_> = needed
        .iter()
        .filter(|(profile, _)| !learnable.contains(profile))
        .collect();
    assert!(
        dead.is_empty(),
        "(profile, quest) with no learn path: {dead:?}"
    );
}
