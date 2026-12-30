#[path = "support/ninja_chloe.rs"]
mod chloe;

use chloe::npc_quest_chain::{dialogue_choice, dialogue_line};
use osfr_tools::{
    character_store::CharacterState,
    gameplay::{Gameplay, GameplayState, Outcome},
    npc_interaction::NpcInteraction,
    profiles::ProfileState,
    quest_engine::{QuestProgress, QuestState, QuestStatus},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const TY: u64 = 9_000_000_223;
const GROSH: u64 = 9_000_000_335;
const BRENDAN: u64 = 9_500_000_561;
const KOSHA: u64 = 9_500_000_697;
const CHLOE: u64 = 9_000_000_047;
const TANDA: u64 = 9_600_000_014;
const CYNDREELA: u64 = 9_500_000_304;
const NINJA_PATH: u32 = 3_110_001;
const STOLEN_AWAY: u32 = 3_110_002;
// Ninja: Super Star, live since L1221 (it was the disabled "halted" chapter before).
const SUPER_STAR: u32 = 3_110_003;
const STEALTH_REFERRAL: u32 = 3_110_004;
const STEALTH_REWARD_COINS: u32 = 5;
const TALK_MENU_STRING_ID: u32 = 3300;
const QUEST_CHOICE_RESPONSE: u32 = 301;
const NOW: u64 = 10_000;

fn content_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content")
}

fn gameplay_content() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../lab/references/rust-opening-cooking-original-assets")
}

fn completed_quest() -> QuestProgress {
    QuestProgress {
        status: QuestStatus::Completed,
        counts: vec![1],
    }
}

fn active_stealth(counts: Vec<u32>) -> QuestProgress {
    QuestProgress {
        status: QuestStatus::Active,
        counts,
    }
}

/// The saved chapter: Ninja Path and Stolen Away done, then Super Star (the referral's
/// prerequisite since L1221) when `super_star` is set, then the referral's own progress.
fn completed_chapter(
    character_id: u64,
    super_star: bool,
    stealth: Option<QuestProgress>,
) -> QuestState {
    let mut quests = BTreeMap::from([
        (NINJA_PATH, completed_quest()),
        (STOLEN_AWAY, completed_quest()),
    ]);
    if super_star {
        quests.insert(
            SUPER_STAR,
            QuestProgress {
                status: QuestStatus::Completed,
                counts: vec![8, 1, 8, 1],
            },
        );
    }
    if let Some(progress) = stealth {
        quests.insert(STEALTH_REFERRAL, progress);
    }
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

fn spawn_location(npc_id: u64) -> (u32, [f32; 3]) {
    let content = content_root();
    NpcInteraction::load(&content.join("npcs"), &content.join("stores.json"))
        .unwrap()
        .location(npc_id)
        .expect("spawned NPC")
}

struct Session {
    game: Gameplay,
    character: CharacterState,
}

impl Session {
    fn new(npc_id: u64, stealth: Option<QuestProgress>) -> Self {
        Self::at_chapter(npc_id, true, stealth)
    }

    fn at_chapter(npc_id: u64, super_star: bool, stealth: Option<QuestProgress>) -> Self {
        Self::with_quests(npc_id, completed_chapter(700_107, super_star, stealth))
    }

    fn with_quests(npc_id: u64, quests: QuestState) -> Self {
        let mut character = CharacterState {
            guid: quests.character_id,
            zone_id: 0,
            position: [0.0; 3],
            rotation: [1.0, 0.0, 0.0],
        };
        let (zone_id, position) = spawn_location(npc_id);
        character.zone_id = zone_id;
        character.position = position;

        let mut state = Gameplay::load(&gameplay_content(), None).unwrap().state();
        // T202: the Ninja entry line carries a job-2 offer gate; a Ninja save is the
        // production state that earned it, and it keeps profile 2 unlocked for the XP grant.
        state.profiles = Some(ProfileState {
            version: 1,
            active: 2,
            unlocked: BTreeSet::from([1, 2, 43]),
            experience: BTreeMap::new(),
        });
        state.npc_quests = Some(quests);
        let mut game = Gameplay::load(&gameplay_content(), Some(state)).unwrap();
        game.bind_npc_quest_catalogue(&content_root(), character.guid)
            .unwrap();
        Self { game, character }
    }

    fn reconnect_at(self, npc_id: u64) -> Self {
        let encoded = serde_json::to_vec(&self.game.state()).unwrap();
        let state: GameplayState = serde_json::from_slice(&encoded).unwrap();
        let mut game = Gameplay::load(&gameplay_content(), Some(state)).unwrap();
        game.bind_npc_quest_catalogue(&content_root(), self.character.guid)
            .unwrap();
        let mut character = self.character;
        let (zone_id, position) = spawn_location(npc_id);
        character.zone_id = zone_id;
        character.position = position;
        Self { game, character }
    }

    fn send(&mut self, inner: &[u8]) -> Outcome {
        self.game
            .handle_in_world(inner, &self.character, NOW)
            .unwrap()
    }

    fn talk_option(&mut self, npc_id: u64) -> i32 {
        let replies = self.send(&npc_interact(npc_id)).replies;
        let menu = replies
            .iter()
            .find(|body| body.starts_with(&[26, 0, 9, 0]))
            .expect("26/8 returns the 26/9 interaction menu");
        let count = i32::from_le_bytes(menu[13..17].try_into().unwrap());
        let mut offset = 17;
        for _ in 0..count {
            let option_id = i32::from_le_bytes(menu[offset..offset + 4].try_into().unwrap());
            let label = u32::from_le_bytes(menu[offset + 8..offset + 12].try_into().unwrap());
            if label == TALK_MENU_STRING_ID {
                return option_id;
            }
            offset += 28;
        }
        panic!("NPC menu has no Talk option");
    }

    fn talk(&mut self, npc_id: u64) -> Outcome {
        let option = self.talk_option(npc_id);
        let outcome = self.send(&npc_select(npc_id, option));
        assert!(
            outcome
                .replies
                .iter()
                .any(|body| body.starts_with(&[26, 0, 3, 0])),
            "Talk must open the dialogue packet"
        );
        outcome
    }

    fn lesson(&mut self, npc: u64, lines: &[(u32, u32)]) {
        let before = self.stealth_counts();
        let mut page = self.talk(npc);
        for &(text, label) in lines {
            let (body, choices) = dialogue_line(&page.replies);
            assert_eq!(body, text);
            assert_eq!(choices.len(), 1);
            assert_eq!(choices[0][2], label);
            assert_eq!(self.stealth_counts(), before);
            page = self.send(&dialogue_choice(1));
        }
        assert!(page.changed);
    }

    fn saved_quests(&self) -> QuestState {
        self.game.state().npc_quests.expect("saved regional quests")
    }

    fn stealth_counts(&self) -> Vec<u32> {
        self.saved_quests().quests[&STEALTH_REFERRAL].counts.clone()
    }
}

fn npc_interact(npc_id: u64) -> Vec<u8> {
    // Client 26/8 constructor 0x008b6bc0.
    let mut bytes = vec![26, 0, 8, 0];
    bytes.extend(npc_id.to_le_bytes());
    bytes.push(0);
    bytes
}

fn npc_select(npc_id: u64, option: i32) -> Vec<u8> {
    // Client 26/10 constructor 0x00a36f80: actor id, then menu entry.
    let mut bytes = vec![26, 0, 10, 0];
    bytes.extend(npc_id.to_le_bytes());
    bytes.extend(option.to_le_bytes());
    bytes
}

fn quest_choice() -> Vec<u8> {
    // Client 26/6 reader 0x009f5890 stores one dialogue-row i32; the row value is (R).
    let mut bytes = vec![26, 0, 6, 0];
    bytes.extend(QUEST_CHOICE_RESPONSE.to_le_bytes());
    bytes
}

fn quest_reply(quest_id: u32) -> Vec<u8> {
    // Client QuestReply constructor 0x00a86400, body writer 0x00a91630, sender 0x00a97d70.
    let mut bytes = vec![49, 0, 2, 0, 0, 0];
    bytes.extend(quest_id.to_le_bytes());
    bytes.push(1);
    bytes
}

fn quest_end_reply(quest_id: u32) -> Vec<u8> {
    // Client QuestEndReply constructor 0x00a864c0 and sender 0x00a97ef0.
    let mut bytes = vec![49, 0, 14, 0, 0, 0];
    bytes.extend(quest_id.to_le_bytes());
    bytes
}

fn quest_id(body: &[u8]) -> u32 {
    u32::from_le_bytes(body[6..10].try_into().unwrap())
}

fn super_star_is_enabled() -> bool {
    let document: serde_json::Value =
        serde_json::from_slice(&std::fs::read(content_root().join("quests/ninja.json")).unwrap())
            .unwrap();
    document["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["id"] == SUPER_STAR)
        .is_some_and(|record| record["enabled"] != false)
}

#[test]
fn stolen_away_kill_survives_reload_but_only_ty_pays_after_groshs_thanks() {
    let mut quests = completed_chapter(700_107, false, None);
    quests.quests.get_mut(&STOLEN_AWAY).unwrap().status = QuestStatus::Active;
    let mut session = Session::with_quests(TY, quests);
    let before = session.game.state().inventory.coins;
    session.talk(TY);
    assert_eq!(session.saved_quests().quests[&STOLEN_AWAY].counts, [1, 0, 0]);
    assert_eq!(session.saved_quests().pending_turnin, None);

    session = session.reconnect_at(GROSH);
    let page = session.talk(GROSH);
    assert_eq!(dialogue_line(&page.replies).0, 37673);
    assert_eq!(session.saved_quests().quests[&STOLEN_AWAY].counts, [1, 0, 0]);
    session.send(&dialogue_choice(1));
    assert_eq!(session.saved_quests().quests[&STOLEN_AWAY].counts, [1, 1, 0]);
    assert_eq!(session.saved_quests().pending_turnin, None);
    assert!(!session.send(&quest_end_reply(STOLEN_AWAY)).changed);

    session = session.reconnect_at(TY);
    session.talk(TY);
    assert_eq!(session.saved_quests().pending_turnin_actor, Some(TY));
    let end = session.send(&quest_choice());
    assert!(end.replies.iter().any(|p| {
        p.starts_with(&[49, 0, 13, 0])
            && p[6..14] == TY.to_le_bytes()
            && p[14..18] == STOLEN_AWAY.to_le_bytes()
    }));
    assert_eq!(session.game.state().inventory.coins, before);
    assert!(session.send(&quest_end_reply(STOLEN_AWAY)).changed);
    assert!(!session.send(&quest_end_reply(STOLEN_AWAY)).changed);
    assert_eq!(session.game.state().inventory.coins, before + 6);
    assert_eq!(session.game.state().profiles.unwrap().experience[&2], 25);
}

#[test]
fn stolen_away_moves_an_unpaid_grosh_card_to_ty_without_paying_on_load() {
    let mut quests = completed_chapter(700_107, false, None);
    quests.quests.get_mut(&STOLEN_AWAY).unwrap().status = QuestStatus::Active;
    quests.pending_turnin = Some(STOLEN_AWAY);
    quests.pending_turnin_actor = Some(GROSH);
    let mut session = Session::with_quests(TY, quests);
    let saved = session.saved_quests();
    assert_eq!(saved.quests[&STOLEN_AWAY].counts, [1; 3]);
    assert_eq!(saved.pending_turnin_actor, Some(TY));
    let coins = session.game.state().inventory.coins;
    assert!(session.send(&quest_end_reply(STOLEN_AWAY)).changed);
    let mut session = session.reconnect_at(TY);
    assert!(!session.send(&quest_end_reply(STOLEN_AWAY)).changed);
    assert_eq!(session.game.state().inventory.coins, coins + 6);
    assert_eq!(session.game.state().profiles.unwrap().experience[&2], 25);
}

#[test]
fn ty_offers_the_stealth_referral_after_stolen_away() {
    let mut session = Session::new(TY, None);
    let talk_option = session.talk_option(TY);

    // A forged menu entry and a forged accept cannot consume the open menu.
    let before = session.game.state();
    assert!(
        session
            .game
            .handle_in_world(&npc_select(TY, i32::MAX), &session.character, NOW)
            .is_ok_and(|out| out.replies.is_empty() && !out.changed)
    );
    assert_eq!(session.game.state(), before);

    let talked = session.send(&npc_select(TY, talk_option));
    assert!(
        talked
            .replies
            .iter()
            .any(|body| body.starts_with(&[26, 0, 3, 0]))
    );
    assert!(session.saved_quests().pending_offer.is_none());

    // A completed Super Star cannot be accepted again.
    let before = session.game.state();
    let refused = session.send(&quest_reply(SUPER_STAR));
    assert!(!refused.changed);
    assert_eq!(session.game.state(), before);

    let offered = session.send(&quest_choice());
    let offer = offered
        .replies
        .iter()
        .find(|body| body.starts_with(&[49, 0, 1, 0]))
        .expect("dialogue choice returns the 49/1 offer");
    assert_eq!(quest_id(offer), STEALTH_REFERRAL);
    assert_eq!(session.saved_quests().pending_offer, Some(STEALTH_REFERRAL));

    let accepted = session.send(&quest_reply(STEALTH_REFERRAL));
    assert!(accepted.changed);
    assert!(
        accepted
            .replies
            .iter()
            .any(|body| body.starts_with(&[49, 0, 3, 0]))
    );
    let saved = session.saved_quests();
    assert_eq!(saved.pending_offer, None);
    assert_eq!(saved.quests[&STEALTH_REFERRAL].status, QuestStatus::Active);
    assert_eq!(saved.quests[&STEALTH_REFERRAL].counts, [0; 5]);

    let before = session.game.state();
    let replay = session.send(&quest_reply(STEALTH_REFERRAL));
    assert!(!replay.changed);
    assert_eq!(session.game.state(), before);
}

#[test]
fn four_lessons_finish_on_the_last_answer_before_chloe() {
    let mut session = Session::new(KOSHA, Some(active_stealth(vec![0; 5])));
    session.lesson(KOSHA, &[(91631, 1911)]);
    assert_eq!(session.stealth_counts(), [1, 0, 0, 0, 0]);
    assert!(!session.send(&dialogue_choice(1)).changed);
    session = session.reconnect_at(TANDA);
    session.lesson(TANDA, &[(91633, 2045)]);
    session = session.reconnect_at(BRENDAN);
    session.lesson(BRENDAN, &[(91635, 1911)]);
    session = session.reconnect_at(CYNDREELA);
    session.talk(CYNDREELA);
    session.send(&dialogue_choice(1));
    for npc in [CHLOE, TY, BRENDAN] {
        session = session.reconnect_at(npc);
        session.talk(npc);
        assert_eq!(session.stealth_counts(), [1, 1, 1, 0, 0]);
        assert_eq!(session.saved_quests().pending_turnin, None);
    }
    session = session.reconnect_at(CYNDREELA);
    session.lesson(CYNDREELA, &[(91637, 40), (91639, 91640)]);
    assert_eq!(session.stealth_counts(), [1, 1, 1, 1, 0]);
}

#[test]
fn chloe_settles_once() {
    let mut session = Session::new(CHLOE, Some(active_stealth(vec![1, 1, 1, 1, 0])));
    let returned = session.talk(CHLOE);
    assert!(returned.changed);
    assert_eq!(session.stealth_counts(), [1; 5]);
    assert_eq!(
        session.saved_quests().pending_turnin,
        Some(STEALTH_REFERRAL)
    );
    assert!(
        !returned
            .replies
            .iter()
            .any(|body| body.starts_with(&[49, 0, 13, 0])),
        "the end screen opens only after the client chooses Talk"
    );

    let end = session.send(&quest_choice());
    let end = end
        .replies
        .iter()
        .find(|body| body.starts_with(&[49, 0, 13, 0]))
        .expect("Talk choice opens the 49/13 end screen");
    assert_eq!(
        u64::from_le_bytes(end[6..14].try_into().unwrap()),
        CHLOE,
        "the 49/13 names the NPC that opened the screen, not the quest id"
    );
    assert_eq!(
        u32::from_le_bytes(end[14..18].try_into().unwrap()),
        STEALTH_REFERRAL
    );

    let mut session = session.reconnect_at(CHLOE);
    assert_eq!(
        session.saved_quests().pending_turnin,
        Some(STEALTH_REFERRAL)
    );
    let coins_before = session.game.state().inventory.coins;
    let before = session.game.state();
    let forged = session.send(&quest_end_reply(SUPER_STAR));
    assert!(!forged.changed);
    assert_eq!(session.game.state(), before);

    let completed = session.send(&quest_end_reply(STEALTH_REFERRAL));
    assert!(completed.changed);
    assert!(
        completed
            .replies
            .iter()
            .any(|body| body.starts_with(&[49, 0, 4, 0]))
    );
    let after = session.game.state();
    assert_eq!(after.inventory.coins, coins_before + STEALTH_REWARD_COINS);
    assert_eq!(
        after.npc_quests.as_ref().unwrap().quests[&STEALTH_REFERRAL].status,
        QuestStatus::Completed
    );
    assert_eq!(after.npc_quests.as_ref().unwrap().pending_turnin, None);

    let before = session.game.state();
    let replay = session.send(&quest_end_reply(STEALTH_REFERRAL));
    assert!(!replay.changed);
    assert_eq!(session.game.state(), before);

    let session = session.reconnect_at(CHLOE);
    let saved = session.game.state();
    assert_eq!(saved.inventory.coins, coins_before + STEALTH_REWARD_COINS);
    assert_eq!(
        saved.npc_quests.unwrap().quests[&STEALTH_REFERRAL].status,
        QuestStatus::Completed
    );
}

#[test]
fn halted_mongo_chain_stays_hidden_and_save_reloads() {
    // L1221: the name is kept from when 3110003 was a disabled, hidden chapter. It is Ninja:
    // Super Star now, live, and the referral's prerequisite: after Stolen Away, Ty offers
    // Super Star first, and its accepted progress survives a reload.
    assert!(super_star_is_enabled());

    let mut session = Session::at_chapter(TY, false, None);
    session.talk(TY);
    let before = session.game.state();
    let refused = session.send(&quest_reply(STEALTH_REFERRAL));
    assert!(!refused.changed);
    assert_eq!(session.game.state(), before);

    let offered = session.send(&quest_choice());
    let offer = offered
        .replies
        .iter()
        .find(|body| body.starts_with(&[49, 0, 1, 0]))
        .expect("Ty offers Super Star before the referral");
    assert_eq!(quest_id(offer), SUPER_STAR);
    assert!(session.send(&quest_reply(SUPER_STAR)).changed);
    let reloaded = session.reconnect_at(TY);
    let quests = reloaded.saved_quests();
    assert_eq!(quests.quests[&SUPER_STAR].status, QuestStatus::Active);
    assert_eq!(quests.quests[&SUPER_STAR].counts, [0; 4]);
    assert!(!quests.quests.contains_key(&STEALTH_REFERRAL));

    // With Super Star done, the referral runs to its end and its save reloads.
    let mut session = Session::new(TY, None);
    session.talk(TY);
    let offered = session.send(&quest_choice());
    let offer = offered
        .replies
        .iter()
        .find(|body| body.starts_with(&[49, 0, 1, 0]))
        .expect("Ty offers the referral once Super Star is done");
    assert_eq!(quest_id(offer), STEALTH_REFERRAL);

    assert!(session.send(&quest_reply(STEALTH_REFERRAL)).changed);
    // A second route: neither the menu order nor the video's order is mandatory.
    session = session.reconnect_at(BRENDAN);
    session.lesson(BRENDAN, &[(91635, 1911)]);
    session = session.reconnect_at(CYNDREELA);
    session.lesson(CYNDREELA, &[(91637, 40), (91639, 91640)]);
    session = session.reconnect_at(KOSHA);
    session.lesson(KOSHA, &[(91631, 1911)]);
    session = session.reconnect_at(TANDA);
    session.lesson(TANDA, &[(91633, 2045)]);
    session = session.reconnect_at(CHLOE);
    assert!(session.talk(CHLOE).changed);
    let end = session.send(&quest_choice());
    assert!(
        end.replies
            .iter()
            .any(|body| body.starts_with(&[49, 0, 13, 0]))
    );

    session = session.reconnect_at(CHLOE);
    let coins_before = session.game.state().inventory.coins;
    let completed = session.send(&quest_end_reply(STEALTH_REFERRAL));
    assert!(completed.changed);
    assert_eq!(
        session.game.state().inventory.coins,
        coins_before + STEALTH_REWARD_COINS
    );

    let reloaded = session.reconnect_at(CHLOE);
    let saved = reloaded.game.state();
    let quests = saved.npc_quests.as_ref().unwrap();
    assert_eq!(
        quests.quests[&STEALTH_REFERRAL].status,
        QuestStatus::Completed
    );
    assert_eq!(quests.quests[&STEALTH_REFERRAL].counts, [1; 5]);
    assert_eq!(quests.quests[&SUPER_STAR].status, QuestStatus::Completed);
    assert_eq!(quests.pending_turnin, None);
    assert_eq!(saved.inventory.coins, coins_before + STEALTH_REWARD_COINS);
}
