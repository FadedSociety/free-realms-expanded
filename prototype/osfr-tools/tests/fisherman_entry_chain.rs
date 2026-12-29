//! F287: Reed Stillwater's Fisherman entry chapter ("Learn to Fish!" 3070003 and
//! "Testing the Waters" 3070004) driven through the real NPC -> quest -> fishing path.
//!
//! T244 gated both records on the *active* Fisherman profile 137. F270 removed the gate
//! on a false premise: the active play package
//! (`lab/bundles/playtest-20261016T115811Z/content/profiles.json`) grants
//! `starter_items.137 = [68430, 68360, 68465, 68395]`. Learning 137 at Reed therefore
//! equips the Chest (68360) and Legs (68465), the 26/13 switch succeeds, and the chapter
//! is offered only while Fisherman is active. F287 restores the gate; the fixture starts
//! from the reviewed opening `initial_state` (active Adventurer 1, unlocked {1,43}) and
//! replaces only the stale opening `profiles.json` with the active package's starter
//! tables, so no test seeds `active` or `unlocked`.
//!
//! Client evidence (2014 client, IDA database `lab/working/ida/FreeRealms.exe.i64`):
//! - 26/8 interact constructor `008b6bc0`: u64 actor + one flag byte.
//! - 26/10 selection writer `00a36f80`: u64 actor + i32 option id.
//! - 26/6 dialogue reply stores one i32 (constructor `009f5890`).
//! - 49/1 QuestInfo reader `00c7bb60` -> `00c7b7a0`: qid, five screen dwords (the
//!   third is the card title, the fourth the description), flag, reward bundle.
//! - 49/2 accept constructor `00a86400`: quest id + accept byte.
//! - 49/3 QuestAdd is emitted by the existing engine; 49/14 end reply constructor
//!   `00a864c0`: one quest id.
//! - 49/13 QuestEnd reader `00c7b990`: 8-byte actor, qid, end text, then bundle.
//! - Opcode 138 fishing requests: cast writer `00b6a460` (handle + vector + flag),
//!   reel writer `00b6a4d0` (handle + flag); result reader `00b66be0` carries no
//!   coin or XP field, so the quest count cannot come from a client result.
//! - Family 39 base `008a4420`: family, subtype, then id, `-1`, game id.
//! - 39/5 start `009be7d0` and 39/6 quit `009be8e0` both call `009bdc60(sub, -1, -1)`.
//! - 39/16 offer constructor `009b9c70`; body reader `009bfc50` / record `009bdd70`.
//! - 39/18 game-over reader `009b7ec0`, handler `009ad480`: won byte + three i32.
//! - 39/14 payload reader `009b89e0`: a length-prefixed NUL-terminated string passed to
//!   `MiniGameFlash:OnMessage`. The server's `OnGameWonMsg` payload is `(R)`: no client
//!   `OnGameWonMsg` literal exists, and the test only proves the server ignores it.
//!
//! The forged 39/18 and 39/14 forms are built byte-for-byte from the server's own
//! writers (`mining::game_over`, `mining::payload_packet_for`): a client cannot reach
//! `npc_minigame_win`, which only inspects server-generated replies after a paid catch.
//!
//! Only a paid Flutterfish advances the chapter, not the generic minigame win
//! emitted alongside every catch. Reed starts the quest; Jonah finishes it.

#[path = "support/fishing_packets.rs"]
mod fishing_packets;
#[path = "support/pickup_packets.rs"]
mod pickup_packets;
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/quest_marker_packets.rs"]
mod quest_marker_packets;

use fishing_packets::{
    bite_ms, fight_ms, hook_ms, landed_ms,
    add_fish_definitions, cast_at, fish_item_ids, handle_bytes, lifecycle, reel, register, request,
};
use npc_quest_chain::*;
use osfr_tools::{
    character_store::CharacterState,
    fishing::Handle,
    gameplay::Outcome,
    npc_interaction::{decode_dialogue_26_3, decode_quest_offer_49_1},
    quest_engine::{QuestProgress, QuestStatus},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

// A23 (L1190): Learn to Fish has no closing line in the wiki or its client block, so it says
// the stock turn-in line 416261 (R).
const LEARN_TO_FISH_END: u32 = 416_261;
const REED: u64 = 9_000_000_181;
const JONAH: u64 = 9_000_000_117;
/// An ordinary spawned Stillwater Crossing vendor near Reed: a real in-range
/// NPC that must not advance Reed's quest.
const NEWMAN: u64 = 9_500_000_793;
const DEFAULT_PROFILE: i32 = 1;
const BRAWLER_PROFILE: i32 = 43;
const FISHERMAN_PROFILE: i32 = 137;
/// T542's Jobs-window record: Reed is its giver, its one talk target and the turn-in.
const BECOME_A_FISHERMAN: u32 = 3_070_001;
const LEARN_TO_FISH: u32 = 3_070_003;
const TESTING_THE_WATERS: u32 = 3_070_004;
const SACRED_GROVE_GAME_ID: i32 = 599;
const STILLWATER_ZONE: u32 = 14;
const ACTOR: Handle = Handle {
    id: 0x1122_3344,
    seq: 0x5566_7788,
};
/// The fishing service's timer base (the timing itself is `fishing.json`'s, see `fishing_packets`).
const FISH_T0: u64 = 1_000_000;

// ---- content lookups ----------------------------------------------------------------------

/// Reed's trainer row in `job_trainers.json` (profile 137): the production label the
/// test selects, never a hand-copied string id.
fn fisherman_trainer_label() -> u32 {
    read_json(&content_dir().join("job_trainers.json"))["trainers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["profile"] == json!(FISHERMAN_PROFILE))
        .expect("Reed teaches Fisherman")["label_string_id"]
        .as_u64()
        .unwrap() as u32
}

/// The fishing menu label is content (`fishing_spots.json`), as the service reads it.
fn fish_menu_label() -> u32 {
    read_json(&content_dir().join("fishing_spots.json"))["menu_string_id"]
        .as_u64()
        .unwrap() as u32
}

fn reed_position() -> [f32; 3] {
    content_position("stillwater_crossing.json", REED)
}

fn newman_position() -> [f32; 3] {
    content_position("stillwater_crossing.json", NEWMAN)
}

/// The active play package named by the F270 review. Only its `profiles.json` is used:
/// the reviewed opening fixture supplies the inventory, opening and campaign content.
fn active_play_profiles() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../lab/bundles/playtest-20261016T115811Z/content/profiles.json")
}

/// Replace the stale opening starter table with the active package's. The stale fixture
/// has only six starter tables and no 137, which is what made F270 remove the gate.
fn use_active_starter_tables(fixture: &Fixture) {
    let source = active_play_profiles();
    let profiles = read_json(&source);
    assert_eq!(
        profiles["starter_items"]["137"],
        json!([68_430, 68_360, 68_465, 68_395]),
        "the active package dresses Fisherman (137)"
    );
    fs::copy(&source, fixture.path().join("profiles.json")).unwrap();
}

/// L933: the released starter table instead (`data/release/profiles.json`: hat, shirt, waders,
/// boots and the Simple Bamboo rod for 137), with the release item table that defines the rod.
fn use_release_starter_tables(fixture: &Fixture) {
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    fs::copy(
        release.join("profiles.json"),
        fixture.path().join("profiles.json"),
    )
    .unwrap();
    fs::copy(
        release.join("item-table.json"),
        fixture.path().join("item-table.json"),
    )
    .unwrap();
}

/// The item behind `profile`'s `slot`, by definition id; `None` when the slot is empty.
fn equipped_definition(
    game: &osfr_tools::gameplay::Gameplay,
    profile: i32,
    slot: i32,
) -> Option<i32> {
    let state = game.state();
    let entry =
        state.inventory.equipment.iter().find(|entry| {
            entry.profile_id == profile && entry.slot == slot && entry.item_id != 0
        })?;
    state
        .inventory
        .items
        .iter()
        .find(|item| item.id == entry.item_id)
        .map(|item| item.definition_id)
}

// ---- forged / server-shaped completion frames ---------------------------------------------

/// A forged framework game-over, the full server writer shape (39/18): instance, -1,
/// the real 599 game id, won byte, then `0`, elapsed, score. Client reader `009b7ec0`
/// (shared record reader) and handler `009ad480` read a won byte plus three i32.
fn forged_game_over(instance: i32) -> Vec<u8> {
    let mut packet = vec![39, 0, 18];
    for value in [instance, -1, SACRED_GROVE_GAME_ID] {
        packet.extend(value.to_le_bytes());
    }
    packet.push(1);
    for value in [0_i32, 0, 0] {
        packet.extend(value.to_le_bytes());
    }
    packet
}

/// A forged 39/14 `OnGameWonMsg`, the full server writer shape
/// (`mining::payload_packet_for`): instance, -1, the real 599 game id, length, text,
/// terminator. Client reader `009b89e0` passes the string to
/// `MiniGameFlash:OnMessage`; `OnGameWonMsg` is the movie's own event name, so this
/// server payload form is `(R)`. The test only proves the server ignores the frame.
fn forged_game_won(instance: i32) -> Vec<u8> {
    let text = b"OnGameWonMsg";
    let mut packet = vec![39, 0, 14];
    for value in [instance, -1, SACRED_GROVE_GAME_ID] {
        packet.extend(value.to_le_bytes());
    }
    packet.extend(((text.len() + 1) as i32).to_le_bytes());
    packet.extend(text);
    packet.push(0);
    packet
}

// ---- assertions on the server's own packets ----------------------------------------------

fn find<'a>(packets: &'a [Vec<u8>], prefix: &[u8]) -> Option<&'a Vec<u8>> {
    packets.iter().find(|packet| packet.starts_with(prefix))
}

fn offer_fields(packet: &[u8]) -> (u32, u32, u32, u32, u32) {
    // 49/1 body reader 0x00c7b7a0, decoded by the production decoder. Wire dword 2
    // (`field_2`) is not shown by the client; the third is the card name.
    let offer = decode_quest_offer_49_1(packet).expect("49/1 decodes");
    (
        offer.quest_id,
        offer.intro_text_string_id,
        offer.name_string_id,
        offer.description_string_id,
        offer.field_2,
    )
}

fn quest_choice_title(rows: &[[u32; 5]]) -> Option<u32> {
    rows.iter()
        .find(|row| row[0] == QUEST_CHOICE as u32)
        .map(|row| row[2])
}

fn dialogue_rows(packet: &[u8]) -> Vec<[u32; 5]> {
    decode_dialogue_26_3(packet).expect("26/3 decodes").choices
}

// ---- the rig ------------------------------------------------------------------------------

struct Rig {
    game: osfr_tools::gameplay::Gameplay,
    character: CharacterState,
    fixture: Fixture,
    now: u64,
}

impl Rig {
    fn new() -> Self {
        Self::for_character(CHARACTER)
    }

    /// The reviewed opening fixture plus the active package's starter tables, the real
    /// fishing spot file and fish definitions; the profile/inventory `initial_state` is
    /// the reviewed opening snapshot.
    fn for_character(guid: u64) -> Self {
        Self::build(guid, use_active_starter_tables)
    }

    /// L933: the rig on the released Fisherman kit, the one players get.
    fn release_kit() -> Self {
        Self::build(CHARACTER, use_release_starter_tables)
    }

    fn build(guid: u64, starter_tables: fn(&Fixture)) -> Self {
        let fixture = Fixture::for_character(guid);
        starter_tables(&fixture);
        // L923: every shipped hole zones into its scene (`tests/fishing_scene.rs`). This chain
        // drives Reed's round in place, so the copy marks his hole (562) not cached.
        let spots_path = fixture.path().join("fishing_spots.json");
        let mut spots = read_json(&content_dir().join("fishing_spots.json"));
        spots["spots"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|spot| spot["npc"] == json!(REED))
            .expect("Reed has a fishing spot")["scene"]["client_scene_cached"] = json!(false);
        fs::write(&spots_path, serde_json::to_vec(&spots).unwrap()).unwrap();
        add_fish_definitions(fixture.path());
        // T542: Reed's menu also offers the ungated Become a Fisherman (3070001);
        // complete it in the fixture state so each Talk sees only the chapter quests.
        let mut state = fixture.game_as(guid, None).state();
        seed_quest(&mut state, BECOME_A_FISHERMAN, QuestStatus::Completed, &[1]);
        let game = fixture.game_as(guid, Some(state));
        Self {
            game,
            character: character_at_for(guid, STILLWATER_ZONE, reed_position()),
            fixture,
            now: 10_000,
        }
    }

    fn stamp(&mut self) -> u64 {
        self.now += 1_000;
        self.now
    }

    fn send_at(&mut self, packet: &[u8], now: u64) -> io::Result<Outcome> {
        self.game.handle_in_world(packet, &self.character, now)
    }

    fn send(&mut self, packet: &[u8]) -> Outcome {
        let now = self.stamp();
        self.send_at(packet, now).expect("in-world request")
    }

    fn tick(&mut self, now: u64) -> Vec<Vec<u8>> {
        self.game
            .tick(&self.character, now)
            .expect("world tick")
            .replies
    }

    fn tick_as(&mut self, character: &CharacterState, now: u64) {
        self.game.tick(character, now).expect("world tick");
    }

    /// L950: reel in, then let the catch show (its fight, then the reel-up) and gather what went out.
    fn reel_landed(&mut self, at: u64) -> Outcome {
        let mut caught = self.send_at(&reel(ACTOR), at).expect("reel accepted");
        for later in [at + fight_ms(), at + landed_ms()] {
            caught.replies.extend(self.tick(later));
        }
        caught
    }

    fn interact_at(&mut self, target: u64) -> Outcome {
        let now = self.stamp();
        interact(&mut self.game, &self.character, target, now)
    }

    /// Select the generic Talk option (option id 1) and return the 26/3 dialogue rows.
    fn talk_at(&mut self, target: u64) -> Vec<[u32; 5]> {
        let now = self.stamp();
        let outcome = talk(&mut self.game, &self.character, target, now);
        let dialogue =
            find(&outcome.replies, &[26, 0, 3, 0]).expect("26/10 Talk opens the 26/3 dialogue");
        dialogue_rows(dialogue)
    }

    /// Learn Fisherman through Reed's production trainer menu, then activate it with the
    /// real 26/13 switch. The active package dresses 137, so the switch succeeds; F270's
    /// "outfit is unavailable" refusal was a stale-fixture artefact.
    fn learn_fisherman(&mut self) {
        assert_eq!(
            active_job(&self.game),
            DEFAULT_PROFILE,
            "the real initial_state is active Adventurer"
        );
        let menu = self.interact_at(REED);
        let learn = menu_option(&menu, fisherman_trainer_label());
        let learned = self.send(&npc_select(REED, learn));
        assert!(learned.changed, "Reed's trainer choice must commit");
        let text = String::from_utf8_lossy(&learned.replies.concat()).into_owned();
        assert!(
            text.contains("You learned the Fisherman job"),
            "Reed must confirm the trainer unlock: {text}"
        );
        assert!(
            !text.contains("cannot be selected yet"),
            "the active package dresses 137, so the trainer must not report a missing outfit: {text}"
        );
        let state = self.game.state();
        let profiles = state.profiles.as_ref().unwrap();
        assert!(
            profiles.unlocked.contains(&FISHERMAN_PROFILE),
            "Reed must unlock Fisherman"
        );
        assert_eq!(
            profiles.active, DEFAULT_PROFILE,
            "learning a job must not activate it"
        );
        for slot in [3, 4] {
            assert!(
                state
                    .inventory
                    .equipment
                    .iter()
                    .any(|entry| entry.profile_id == FISHERMAN_PROFILE
                        && entry.slot == slot
                        && entry.item_id != 0),
                "the learned job must equip starter slot {slot}"
            );
        }

        // The 26/13 switch now succeeds and sends the 38/21 activation.
        let switched = self.send(&select_job(FISHERMAN_PROFILE));
        assert!(
            switched.changed,
            "a dressed, unlocked Fisherman must activate"
        );
        assert!(
            switched
                .replies
                .iter()
                .any(|packet| packet.starts_with(&[38, 0, 21, 0])),
            "the switch must send the 38/21 activation"
        );
        assert_eq!(active_job(&self.game), FISHERMAN_PROFILE);
    }

    /// A real 26/13 switch to the Brawler (its starter outfit is complete).
    fn switch_to_brawler(&mut self) {
        let switched = self.send(&select_job(BRAWLER_PROFILE));
        assert!(switched.changed, "Brawler must activate");
        assert_eq!(active_job(&self.game), BRAWLER_PROFILE);
    }

    fn offer(&mut self, quest_id: u32) -> Outcome {
        let now = self.stamp();
        offer(&mut self.game, &self.character, REED, quest_id, now)
    }

    fn accept_offer(&mut self, quest_id: u32) -> Outcome {
        let now = self.stamp();
        accept(&mut self.game, &self.character, quest_id, now)
    }

    fn take_end(&mut self, actor: u64, quest_id: u32, end_text: u32) -> Vec<u8> {
        let _ = self.talk_at(actor);
        assert_eq!(
            pending_turnin(&self.game),
            Some(quest_id),
            "the final Talk must hold the 49/13 end screen"
        );
        let now = self.stamp();
        release_end_screen(
            &mut self.game,
            &self.character,
            quest_id,
            actor,
            end_text,
            now,
        )
    }

    fn turn_in(&mut self, quest_id: u32, coins_award: u32, xp_award: u32) {
        let now = self.stamp();
        finish_quest(
            &mut self.game,
            &self.character,
            quest_id,
            FISHERMAN_PROFILE,
            coins_award,
            xp_award,
            now,
        );
    }

    fn progress(&self, quest_id: u32) -> Option<QuestProgress> {
        self.game
            .state()
            .npc_quests
            .and_then(|state| state.quests.get(&quest_id).cloned())
    }

    fn status(&self, quest_id: u32) -> QuestStatus {
        self.progress(quest_id)
            .unwrap_or_else(|| panic!("quest {quest_id} is known"))
            .status
    }

    fn coins(&self) -> u32 {
        coins(&self.game)
    }

    fn fisherman_xp(&self) -> u32 {
        profile_xp(&self.game, FISHERMAN_PROFILE)
    }

    fn save(&self) -> Vec<u8> {
        saved(&self.game)
    }

    /// The saved state a refused fishing frame must not touch.
    fn subject_state(&self) -> (Option<QuestProgress>, u32, u32, u32) {
        (
            self.progress(TESTING_THE_WATERS),
            self.coins(),
            self.fisherman_xp(),
            self.fishing_items(),
        )
    }

    fn fishing_items(&self) -> u32 {
        let ids = fish_item_ids();
        self.game
            .state()
            .inventory
            .items
            .iter()
            .filter(|item| ids.contains(&item.definition_id) && item.rental.is_none())
            .map(|item| item.count)
            .sum()
    }

    /// Reconnect: reload the typed save into a fresh Gameplay and rebind quests.
    fn reconnect(self) -> Self {
        let save = self.game.state();
        let Rig {
            game,
            character,
            fixture,
            now,
        } = self;
        drop(game);
        let game = fixture.game_as(character.guid, Some(save));
        Self {
            game,
            character,
            fixture,
            now,
        }
    }
}

/// Accept 3070003 and complete it with Reed's own Talk step.
fn finish_learn_to_fish(rig: &mut Rig) {
    let offer = rig.offer(LEARN_TO_FISH);
    assert_eq!(
        offer_fields(find(&offer.replies, &[49, 0, 1, 0]).unwrap()).0,
        LEARN_TO_FISH
    );
    rig.accept_offer(LEARN_TO_FISH);
    rig.take_end(REED, LEARN_TO_FISH, LEARN_TO_FISH_END);
    rig.turn_in(LEARN_TO_FISH, 10, 25);
    assert_eq!(rig.status(LEARN_TO_FISH), QuestStatus::Completed);
}

/// Accept 3070004 (after 3070003) so its catch objective is active.
fn accept_testing_the_waters(rig: &mut Rig) {
    let offer = rig.offer(TESTING_THE_WATERS);
    assert_eq!(
        offer_fields(find(&offer.replies, &[49, 0, 1, 0]).unwrap()),
        (TESTING_THE_WATERS, 408_258, 408_259, 408_260, 408_259)
    );
    rig.accept_offer(TESTING_THE_WATERS);
    assert_eq!(rig.status(TESTING_THE_WATERS), QuestStatus::Active);
    assert_eq!(counts(&rig.game, TESTING_THE_WATERS), vec![0, 0]);
}

/// Open Reed's menu, take the fishing trip, and return (39/16 offer, instance id).
fn enter_fishing(rig: &mut Rig) -> (Vec<u8>, i32) {
    let menu = rig.interact_at(REED);
    let fish = menu_option(&menu, fish_menu_label());
    let replies = rig.send(&npc_select(REED, fish)).replies;
    let offer = find(&replies, &[39, 0, 16])
        .expect("the guide's Fish option returns the 39/16 offer")
        .clone();
    let instance = i32::from_le_bytes(offer[3..7].try_into().unwrap());
    assert_eq!(
        i32::from_le_bytes(offer[11..15].try_into().unwrap()),
        SACRED_GROVE_GAME_ID,
        "the offer names Reed's real spot, not framework type 21"
    );
    (offer, instance)
}

/// Start the round and register the actor; ready to cast.
fn start_round(rig: &mut Rig) -> i32 {
    let (_, instance) = enter_fishing(rig);
    let go = rig.send(&lifecycle(5, instance));
    assert!(
        find(&go.replies, &[39, 0, 17]).is_some(),
        "39/5 starts the round (39/17), not an empty run: {:?}",
        go.replies
    );
    let registered = rig.send(&register(ACTOR));
    assert!(
        find(&registered.replies, &[138, 0, 3, 0]).is_some(),
        "138/2 registration is acknowledged"
    );
    instance
}

fn cast_and_hook(rig: &mut Rig) {
    cast_and_hook_at(rig, FISH_T0 + 10);
}

fn cast_and_hook_at(rig: &mut Rig, now: u64) {
    rig.send_at(&cast_at(ACTOR, reed_position(), 10.0), now)
        .expect("cast accepted");
    rig.tick(now + bite_ms());
    rig.tick(now + hook_ms());
}

fn check_catch(rig: &Rig) -> bool {
    let flutterfish = rig.game.inventory_state().items.iter().any(|item| {
        (68_041..=68_044).contains(&item.definition_id) && item.count > 0
    });
    assert_eq!(
        counts(&rig.game, TESTING_THE_WATERS),
        [u32::from(flutterfish), 0],
        "a different fish in the same hole must not count"
    );
    flutterfish
}

fn leave_round(rig: &mut Rig, instance: i32) -> Outcome {
    rig.send(&lifecycle(6, instance))
}

// ---- gates --------------------------------------------------------------------------------

/// L102: the Games window's Sacred Grove Shallows row (live row 563, game 599) starts Reed's
/// round 500 m from Reed with no menu: the same 39/16 offer the guide's Fish option returns. A
/// second Play while the round is open meets the window's own busy refusal and changes nothing.
/// L933: the released kit. Reed's trainer choice equips the hat, shirt, waders, boots and the
/// Simple Bamboo rod on the Fisherman, so the 26/13 switch succeeds (Chest and Legs) and the
/// client has something in slot 7, the only state in which its fishing aim runs.
#[test]
fn reeds_trainer_choice_hands_over_the_released_kit_with_a_rod() {
    let mut rig = Rig::release_kit();
    rig.learn_fisherman();
    for (slot, definition) in [
        (1, 68_430),
        (3, 68_360),
        (4, 68_465),
        (5, 68_395),
        (7, 68_185),
    ] {
        assert_eq!(
            equipped_definition(&rig.game, FISHERMAN_PROFILE, slot),
            Some(definition),
            "slot {slot}"
        );
    }
}

/// L933: the trip itself arms a Fisherman who lost the rod (sold, or a save from before the rod
/// was in the kit): entering puts the starter rod back in slot 7 and grants no second one.
#[test]
fn the_trip_hands_a_fisherman_without_a_rod_the_starter_rod() {
    let mut rig = Rig::release_kit();
    rig.learn_fisherman();
    let mut state = rig.game.state();
    let rod = state
        .inventory
        .equipment
        .iter_mut()
        .find(|entry| entry.profile_id == FISHERMAN_PROFILE && entry.slot == 7)
        .unwrap();
    let rod_item = std::mem::replace(&mut rod.item_id, 0);
    state.inventory.items.retain(|item| item.id != rod_item);
    rig.game = rig.fixture.game_as(CHARACTER, Some(state));
    assert_eq!(equipped_definition(&rig.game, FISHERMAN_PROFILE, 7), None);

    enter_fishing(&mut rig);
    assert_eq!(
        equipped_definition(&rig.game, FISHERMAN_PROFILE, 7),
        Some(68_185),
        "the starter rod is in hand"
    );
    let state = rig.game.state();
    let rods = state
        .inventory
        .items
        .iter()
        .filter(|item| item.definition_id == 68_185)
        .count();
    assert_eq!(rods, 1, "one rod, not one per trip");
}

#[test]
fn a_cast_uses_the_live_rod_not_the_gear_at_entry() {
    let mut rig = Rig::release_kit();
    let instance = start_round(&mut rig);
    let rod = rig.game.inventory_state().equipped_weapon_item(FISHERMAN_PROFILE);
    assert_ne!(rod, 0);
    let mut unequip = vec![42, 0, 2, 0];
    unequip.extend(7i32.to_le_bytes());
    unequip.extend(FISHERMAN_PROFILE.to_le_bytes());
    assert!(rig.send(&unequip).changed);
    let cast = cast_at(ACTOR, reed_position(), 10.0);
    let refused = rig.send(&cast);
    assert!(find(&refused.replies, &[138, 0, 8, 0]).is_none());
    assert!(find(&refused.replies, &[138, 0, 18, 0]).is_none());
    let mut equip = vec![42, 0, 3, 0];
    equip.extend(rod.to_le_bytes());
    equip.extend(FISHERMAN_PROFILE.to_le_bytes());
    equip.extend(7i32.to_le_bytes());
    assert!(rig.send(&equip).changed);
    let accepted = rig.send(&cast);
    assert!(find(&accepted.replies, &[138, 0, 8, 0]).is_some());
    leave_round(&mut rig, instance);
}

/// L933: a first trip without the trainer unlocks the job (existing policy) and dresses and arms
/// it, so the job switch the activity rule makes can succeed: after the round, 26/13 activates
/// the Fisherman.
#[test]
fn a_first_trip_without_the_trainer_leaves_the_job_dressed_and_switchable() {
    let mut rig = Rig::release_kit();
    assert_eq!(equipped_definition(&rig.game, FISHERMAN_PROFILE, 7), None);
    let (_, instance) = enter_fishing(&mut rig);
    for (slot, definition) in [
        (1, 68_430),
        (3, 68_360),
        (4, 68_465),
        (5, 68_395),
        (7, 68_185),
    ] {
        assert_eq!(
            equipped_definition(&rig.game, FISHERMAN_PROFILE, slot),
            Some(definition),
            "slot {slot}"
        );
    }
    leave_round(&mut rig, instance);
    rig.send(&select_job(FISHERMAN_PROFILE));
    assert_eq!(active_job(&rig.game), FISHERMAN_PROFILE);
}

/// L933: a bag with no room for the gear refuses the trip whole: one chat line, no round, no
/// unlock, nothing equipped or granted.
#[test]
fn a_full_bag_refuses_the_trip_and_changes_nothing() {
    let mut rig = Rig::release_kit();
    let mut state = rig.game.state();
    let first = state
        .inventory
        .items
        .iter()
        .map(|item| item.id)
        .max()
        .unwrap_or(0)
        + 1;
    let room = osfr_tools::inventory::MAX_ITEMS - state.inventory.items.len();
    for id in first..first + room as i32 {
        state
            .inventory
            .items
            .push(osfr_tools::inventory::InventoryItem {
                definition_id: 68_185,
                tint: 0,
                id,
                count: 1,
                consumed_count: 0,
                stored_count: 0,
                last_cast_time: 0,
                rental: None,
                ability_count: 0,
                activate_enabled: false,
            });
    }
    rig.game = rig.fixture.game_as(CHARACTER, Some(state));
    let before = rig.game.state();

    let menu = rig.interact_at(REED);
    let fish = menu_option(&menu, fish_menu_label());
    let refused = rig.send(&npc_select(REED, fish));
    let text = String::from_utf8_lossy(&refused.replies.concat()).into_owned();
    assert!(text.contains("Make room in your bag"), "{text}");
    assert!(
        find(&refused.replies, &[39, 0, 16]).is_none(),
        "no round offered"
    );
    let after = rig.game.state();
    assert_eq!(after.inventory, before.inventory);
    assert_eq!(after.profiles, before.profiles);
    assert!(
        !after
            .profiles
            .unwrap()
            .unlocked
            .contains(&FISHERMAN_PROFILE)
    );
}

#[test]
fn the_games_window_row_starts_the_holes_round_without_the_guide() {
    let mut rig = Rig::new();
    rig.character.position[0] += 500.0;
    let mut play = vec![167, 0, 1, 2];
    play.extend(563_u32.to_le_bytes());
    play.extend(0_u32.to_le_bytes());
    let started = rig.send(&play);
    assert!(started.changed);
    let offer = find(&started.replies, &[39, 0, 16]).expect("the row's Play offers the round");
    assert_eq!(
        i32::from_le_bytes(offer[11..15].try_into().unwrap()),
        SACRED_GROVE_GAME_ID
    );

    let before = rig.game.state();
    let again = rig.send(&play);
    let text = String::from_utf8_lossy(&again.replies.concat()).into_owned();
    assert!(text.contains("Finish what you are doing"), "{text}");
    assert!(!again.changed);
    assert_eq!(rig.game.state(), before);
}

#[test]
fn a_normal_character_learns_fisherman_and_reaches_the_chapter() {
    let mut rig = Rig::new();
    {
        let state = rig.game.state();
        let profiles = state.profiles.as_ref().unwrap();
        assert_eq!(
            profiles.active, DEFAULT_PROFILE,
            "the real initial_state is active Adventurer"
        );
        assert_eq!(
            profiles.unlocked,
            BTreeSet::from([DEFAULT_PROFILE, BRAWLER_PROFILE]),
            "the fixture must not seed Fisherman"
        );
    }

    // The active-job gate is the only way in: before Reed's trainer, a Talk has
    // nothing eligible and changes nothing.
    let mut now = rig.stamp();
    assert_no_offer(
        &mut rig.game,
        &rig.character,
        REED,
        &mut now,
        "before learning Fisherman",
    );
    rig.now = now;

    rig.learn_fisherman();

    let coins = rig.coins();
    let xp = rig.fisherman_xp();
    let rows = rig.talk_at(REED);
    assert_eq!(
        quest_choice_title(&rows),
        Some(417_055),
        "Learn to Fish! is offered after the real trainer and job switch"
    );
    let offer = rig.offer(LEARN_TO_FISH);
    assert_eq!(
        offer_fields(find(&offer.replies, &[49, 0, 1, 0]).unwrap()),
        (LEARN_TO_FISH, 417_054, 417_055, 417_056, 417_055),
        "49/1 quest id, intro, card title, description"
    );
    rig.accept_offer(LEARN_TO_FISH);
    assert_eq!(rig.status(LEARN_TO_FISH), QuestStatus::Active);
    rig.take_end(REED, LEARN_TO_FISH, LEARN_TO_FISH_END);
    rig.turn_in(LEARN_TO_FISH, 10, 25);
    assert_eq!(rig.coins(), coins + 10);
    assert_eq!(rig.fisherman_xp(), xp + 25);
    assert_eq!(rig.status(LEARN_TO_FISH), QuestStatus::Completed);
}

#[test]
fn the_chapter_is_gated_on_the_active_fisherman() {
    let mut rig = Rig::new();
    rig.learn_fisherman();
    rig.switch_to_brawler();
    let xp = rig.fisherman_xp();
    let brawler_xp = profile_xp(&rig.game, BRAWLER_PROFILE);

    // rc-0136: the gate is the learned Fisherman, not the active job. Fisherman is learned
    // but Brawler is active, and the chapter is still offered: the original offered a job's
    // quests to a player who knew the job and switched them into it on accept (wiki "Brawler:
    // Restless Rumors"; `switch_to_quest_job`). A job never learned still refuses its quests
    // (`rc0136_quest_offers::a_job_never_learned_still_blocks_its_quests_and_the_log_says_so`).
    let rows = rig.talk_at(REED);
    assert_eq!(quest_choice_title(&rows), Some(417_055));
    rig.offer(LEARN_TO_FISH);
    rig.accept_offer(LEARN_TO_FISH);
    assert_eq!(
        active_job(&rig.game),
        FISHERMAN_PROFILE,
        "accepting switches into Fisherman"
    );

    // Back on Brawler, the reward pays the explicit 137 profile, never the active Brawler.
    rig.switch_to_brawler();
    rig.take_end(REED, LEARN_TO_FISH, LEARN_TO_FISH_END);
    rig.turn_in(LEARN_TO_FISH, 10, 25);
    assert_eq!(rig.fisherman_xp(), xp + 25);
    assert_eq!(
        profile_xp(&rig.game, BRAWLER_PROFILE),
        brawler_xp,
        "the Brawler must not gain Fisherman quest XP"
    );
}

#[test]
fn reed_offers_the_two_fisherman_quests_in_order() {
    let mut rig = Rig::new();
    rig.learn_fisherman();

    // The guide menu already exposes the fishing trip; the quest itself opens from Talk.
    let menu = rig.interact_at(REED);
    assert_eq!(
        menu_option(&menu, TALK_LABEL),
        1,
        "Talk is the first option"
    );
    let _fish = menu_option(&menu, fish_menu_label());

    let rows = rig.talk_at(REED);
    assert_eq!(quest_choice_title(&rows), Some(417_055));
    rig.offer(LEARN_TO_FISH);
    rig.accept_offer(LEARN_TO_FISH);
    assert_eq!(rig.status(LEARN_TO_FISH), QuestStatus::Active);
    assert_eq!(rig.progress(LEARN_TO_FISH).unwrap().counts, [0]);
    assert!(
        rig.progress(TESTING_THE_WATERS).is_none(),
        "3070004 is not even offered before 3070003 completes"
    );

    // A forged 49/2 for the follow-up is refused without changing the save.
    let now = rig.stamp();
    assert_packet_changes_nothing(
        &mut rig.game,
        &rig.character,
        &quest_reply(TESTING_THE_WATERS, true),
        now,
        "forged 49/2 before 3070003 completes",
    );

    // 3070003 has no end-text id, so its 49/13 end text is 0.
    rig.take_end(REED, LEARN_TO_FISH, LEARN_TO_FISH_END);
    rig.turn_in(LEARN_TO_FISH, 10, 25);
    assert_eq!(rig.status(LEARN_TO_FISH), QuestStatus::Completed);

    let rows = rig.talk_at(REED);
    assert_eq!(quest_choice_title(&rows), Some(408_259));
    let offer = rig.offer(TESTING_THE_WATERS);
    assert_eq!(
        offer_fields(find(&offer.replies, &[49, 0, 1, 0]).unwrap()),
        (TESTING_THE_WATERS, 408_258, 408_259, 408_260, 408_259)
    );
    rig.accept_offer(TESTING_THE_WATERS);
    assert_eq!(rig.status(TESTING_THE_WATERS), QuestStatus::Active);
}

// Real cached scene and full quest catalogue, unlike the in-place trainer chapter.
fn fishing_rig(level: u32) -> Rig {
    fishing_rig_for(CHARACTER, level)
}

fn fishing_rig_for(guid: u64, level: u32) -> Rig {
    let fixture = Fixture::for_character(guid).with_bulk_quests();
    fixture.copy_content("npc_presentation.json");
    use_release_starter_tables(&fixture);
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release/job_xp_curve.json"),
        fixture.path().join("job_xp_curve.json"),
    ).unwrap();
    fs::copy(content_dir().join("fishing_spots.json"), fixture.path().join("fishing_spots.json")).unwrap();
    add_fish_definitions(fixture.path());
    let mut rig = Rig {
        game: fixture.game_as(guid, None),
        character: character_at_for(guid, STILLWATER_ZONE, reed_position()),
        fixture,
        now: 10_000,
    };
    rig.learn_fisherman();
    let curves = osfr_tools::profiles::load_curves(rig.fixture.path()).unwrap();
    let mut state = rig.game.state();
    state.profiles.as_mut().unwrap().experience.insert(FISHERMAN_PROFILE, curves[&FISHERMAN_PROFILE].xp_for(level));
    rig.game = rig.fixture.game_as(guid, Some(state));
    rig
}

fn enter_hole(rig: &mut Rig, guide: u64, zone: u32) -> i32 {
    let option = menu_option(&rig.interact_at(guide), fish_menu_label());
    let scene = rig.send(&npc_select(guide, option)).scene_zoning.unwrap();
    assert_eq!(scene.id, zone as i32);
    rig.character.zone_id = zone;
    rig.character.position = scene.position[..3].try_into().unwrap();
    let now = rig.stamp();
    let loaded = rig.game.initialize_world(&rig.character, now).unwrap();
    let card = find(&loaded.replies, &[39, 0, 16]).unwrap();
    let visit = i32::from_le_bytes(card[3..7].try_into().unwrap());
    rig.send(&lifecycle(5, visit));
    rig.send(&register(ACTOR));
    visit
}

fn shallows_trip(level: u32, tournament: bool) -> (Rig, i32) {
    let mut rig = fishing_rig(level);
    if tournament {
        let mut state = rig.game.state();
        seed_quest(&mut state, 3_070_034, QuestStatus::Completed, &[1, 1, 1, 1]);
        seed_quest(&mut state, 3_070_035, QuestStatus::Active, &[0; 4]);
        rig.game = rig.fixture.game_as(CHARACTER, Some(state));
    }
    let visit = enter_hole(&mut rig, REED, 562);
    (rig, visit)
}

fn cast_from_bank(rig: &mut Rig) -> u64 {
    let cast = rig.stamp();
    // Supervision records the new cast origin after walking away from the guide.
    rig.tick(cast - 100);
    let bobber = rig.send_at(&cast_at(ACTOR, rig.character.position, 10.0), cast).unwrap();
    assert!(find(&bobber.replies, &[138, 0, 8, 0]).is_some());
    cast
}

fn land_one(rig: &mut Rig) {
    let cast = cast_from_bank(rig);
    rig.tick(cast + bite_ms());
    rig.tick(cast + hook_ms());
    let reel = cast + hook_ms() + 10;
    rig.reel_landed(reel);
    rig.now = reel + landed_ms();
}

const CAPTAIN: u64 = 100_000_003_697;
const ERNEST: u64 = 9_500_005_645;

fn basin_trip(rig: &mut Rig) -> i32 {
    rig.character = character_at_for(rig.character.guid, 0, content_position("quest_spawned.json", 9_500_005_569));
    rig.game.update_npc_visibility(&rig.character).unwrap();
    enter_hole(rig, CAPTAIN, 564)
}

fn basin_talk(rig: &mut Rig, speaker: u64) -> Outcome {
    rig.character.position = rig.game.npc_table().unwrap().actor_position(speaker).unwrap();
    rig.game.update_npc_visibility(&rig.character).unwrap();
    let now = rig.stamp();
    talk(&mut rig.game, &rig.character, speaker, now)
}

#[test]
fn basin_rescue_directions_do_not_complete_ernests_step_or_hide_the_quota_offer() {
    const HELENA: u64 = 9_600_000_318;
    const BAIT: u32 = 3_070_027;
    const RESCUE: u32 = 3_070_043;
    const QUOTA: u32 = 3_953_730;
    for (quest, caught, expected) in [
        (BAIT, 0, 412_259), (RESCUE, 0, 412_274), (RESCUE, 1, 412_276),
    ] {
        let mut rig = fishing_rig(20);
        let mut state = rig.game.state();
        if quest == RESCUE {
            seed_quest(&mut state, BAIT, QuestStatus::Completed, &[1, 1]);
        }
        seed_quest(&mut state, quest, QuestStatus::Active, &[caught, 0]);
        rig.game = rig.fixture.game_as(CHARACTER, Some(state));
        basin_trip(&mut rig);
        rig.game.open_quests_directly();
        let heard = basin_talk(&mut rig, HELENA);
        let (body, rows) = dialogue_line(&heard.replies);
        assert_eq!(body, expected);
        assert_eq!(quest_choice_title(&rows), Some(410_067));
        assert_eq!(rows.last().unwrap()[2], 4826);
        assert_eq!(counts(&rig.game, quest), [caught, 0]);
        assert_eq!(pending_turnin(&rig.game), None);
        let selected = rig.send(&dialogue_choice(QUEST_CHOICE));
        let card = selected.replies.iter().find_map(|p| decode_quest_offer_49_1(p).ok()).unwrap();
        assert_eq!(card.quest_id, QUOTA);
        rig.accept_offer(QUOTA);
        assert_eq!(counts(&rig.game, QUOTA), [0; 6]);
        if caught == 1 {
            let end = basin_talk(&mut rig, ERNEST);
            end_screen_from(end, RESCUE, ERNEST, 412_264);
            // A direct session immediately offers Ernest's independent repeatable.
            let before = (rig.coins(), profile_xp(&rig.game, FISHERMAN_PROFILE));
            let paid = rig.send(&quest_end_reply(RESCUE));
            assert!(paid.replies.iter().any(|p| has_family(p, 49, 4, Some(RESCUE))));
            assert_eq!(rig.status(RESCUE), QuestStatus::Completed);
            assert_eq!((rig.coins(), profile_xp(&rig.game, FISHERMAN_PROFILE)), (before.0 + 5, before.1));
            assert_eq!(pending_turnin(&rig.game), None);
            let next = paid.replies.iter().find_map(|p| decode_quest_offer_49_1(p).ok()).unwrap();
            assert_eq!(next.quest_id, 3_958_668);
            rig.send(&quest_reply(next.quest_id, false));
            assert_eq!(pending_offer(&rig.game), None);
            assert_eq!(dialogue_body(&basin_talk(&mut rig, HELENA)), 410_096);
        }
    }
}

#[test]
fn basin_partner_gives_instructions_once_then_recalls_the_sore_arm() {
    const PARTNER: u32 = 3_070_039;
    const HILBERT: u64 = 100_000_090_004;
    let mut rig = fishing_rig(20);
    let mut state = rig.game.state();
    seed_quest(&mut state, 3_070_038, QuestStatus::Completed, &[1, 6, 1, 6, 1]);
    seed_quest(&mut state, PARTNER, QuestStatus::Active, &[0; 3]);
    rig.game = rig.fixture.game_as(CHARACTER, Some(state));
    basin_trip(&mut rig);
    assert_eq!(dialogue_body(&basin_talk(&mut rig, ERNEST)), 412_175);
    assert_eq!(counts(&rig.game, PARTNER), [0; 3]);
    assert_eq!(dialogue_body(&basin_talk(&mut rig, HILBERT)), 412_167);
    assert_eq!(dialogue_body(&basin_talk(&mut rig, HILBERT)), 412_177);
    assert_eq!(counts(&rig.game, PARTNER), [1, 0, 0]);
}

#[test]
fn basin_bears_require_six_separate_feedings_and_pay_tads_reward_once() {
    const TAD: u64 = 9_600_000_008;
    const BEARS: u32 = 3_954_631;
    let mut rig = fishing_rig(15);
    let mut state = rig.game.state();
    seed_quest(&mut state, BEARS, QuestStatus::Active, &[6, 0, 0]);
    rig.game = rig.fixture.game_as(CHARACTER, Some(state));
    basin_trip(&mut rig);
    assert_eq!(dialogue_body(&basin_talk(&mut rig, TAD)), 410_137);
    for (i, bear) in pickups("quest-bear-2").iter().take(6).enumerate() {
        rig.character.position = bear.position;
        rig.game.update_npc_visibility(&rig.character).unwrap();
        rig.interact_at(bear.guid);
        rig.interact_at(bear.guid);
        assert_eq!(counts(&rig.game, BEARS), [6, i as u32 + 1, 0]);
    }
    rig.character.position = content_position("snowhill.json", TAD);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.take_end(TAD, BEARS, 410_106);
    rig.turn_in(BEARS, 17, 30);
    let paid = rig.game.state();
    rig.send(&quest_end_reply(BEARS));
    assert_eq!(rig.game.state().inventory.coins, paid.inventory.coins);
    assert_eq!(rig.game.state().profiles.unwrap().experience, paid.profiles.unwrap().experience);
}

#[test]
fn breaking_the_ice_starts_at_fisherman_eighteen_without_joining_the_crew() {
    const ICE: u32 = 3_958_668;
    for level in [17, 18] {
        let mut rig = fishing_rig(level);
        basin_trip(&mut rig);
        let offer = basin_talk(&mut rig, ERNEST);
        let (body, rows) = dialogue_line(&offer.replies);
        assert_ne!(body, 411_088, "not a greeting");
        if level == 17 {
            assert_eq!(quest_choice_title(&rows), None);
            continue;
        }
        assert_eq!(quest_choice_title(&rows), Some(410_100));
        let offered = rig.send(&dialogue_choice(QUEST_CHOICE));
        let card = offered.replies.iter().find_map(|p| decode_quest_offer_49_1(p).ok()).unwrap();
        assert_eq!((card.quest_id, card.description_string_id), (ICE, 410_101));
        rig.accept_offer(ICE);
        assert_eq!(dialogue_body(&basin_talk(&mut rig, ERNEST)), 411_088);
        let patch = pickups("quest-ice-hole-q3070038").remove(0);
        rig.character.position = patch.position;
        rig.game.update_npc_visibility(&rig.character).unwrap();
        assert!(!rig.interact_at(patch.guid).changed);
        assert_eq!(counts(&rig.game, ICE), [0; 3]);
    }
}

#[test]
fn breaking_the_ice_keeps_its_spent_holes_after_abandoning_the_crew_and_rejoining() {
    const CREW: u32 = 3_070_038;
    const ICE: u32 = 3_958_668;
    let enter = |guid| {
        let mut rig = fishing_rig_for(guid, 18);
        let mut state = rig.game.state();
        seed_quest(&mut state, CREW, QuestStatus::Active, &[1, 6, 1, 0, 0]);
        seed_quest(&mut state, ICE, QuestStatus::Active, &[6, 0, 0]);
        rig.game = rig.fixture.game_as(guid, Some(state));
        let visit = basin_trip(&mut rig);
        (rig, visit)
    };
    let (mut rig, visit) = enter(CHARACTER);
    let (mut other, _) = enter(CHARACTER + 1);
    let holes = pickups("quest-ice-hole-q3070038");
    assert_eq!(holes.len(), 6);
    let blast = |rig: &mut Rig, index: usize| {
        rig.character.position = holes[index].position;
        rig.game.update_npc_visibility(&rig.character).unwrap();
        rig.interact_at(holes[index].guid)
    };
    let first = blast(&mut rig, 0);
    assert!(objective_update(&first, CREW, 4, 1));
    assert!(objective_update(&first, ICE, 2, 1));
    assert!(pickup_packets::removed(&first.replies, holes[0].guid));
    assert!(!blast(&mut rig, 0).changed);
    assert_eq!(counts(&rig.game, CREW), [1, 6, 1, 1, 0]);
    assert_eq!(counts(&rig.game, ICE), [6, 1, 0]);

    // The two journals share credit, not the two players or their spent patches.
    assert_eq!(counts(&other.game, CREW), [1, 6, 1, 0, 0]);
    assert_eq!(counts(&other.game, ICE), [6, 0, 0]);
    assert!(blast(&mut other, 0).changed);
    assert_eq!(counts(&other.game, CREW), [1, 6, 1, 1, 0]);
    assert_eq!(counts(&other.game, ICE), [6, 1, 0]);
    rig.send(&quest_abandon(CREW));
    assert_eq!(rig.status(CREW), QuestStatus::Abandoned);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
    rig = rig.reconnect();
    basin_trip(&mut rig);
    assert!(!blast(&mut rig, 0).changed);
    assert_eq!(counts(&rig.game, ICE), [6, 1, 0]);
    assert_eq!(dialogue_body(&basin_talk(&mut rig, ERNEST)), 411_088);
    for i in 1..6 { blast(&mut rig, i); }
    assert_eq!(counts(&rig.game, ICE), [6, 6, 0]);
    rig.character.position = content_position("snowhill.json", ERNEST);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.take_end(ERNEST, ICE, 410_102);
    rig.turn_in(ICE, 14, 30);
    assert_eq!(rig.status(ICE), QuestStatus::Completed);
    assert_eq!(rig.status(CREW), QuestStatus::Abandoned);
    assert_eq!(counts(&other.game, ICE), [6, 1, 0]);
    assert_eq!(quest_choice_title(&rig.talk_at(ERNEST)), None, "cooldown");
}

#[test]
fn only_the_captain_boards_the_crew_and_the_basin_ice_blasts_once_per_patch() {
    const CREW: u32 = 3_070_038;
    const BIG_J: u64 = 9_000_000_024;
    let mut rig = fishing_rig(20);
    rig.character = character_at_for(CHARACTER, 0, content_position("snowhill.json", BIG_J));
    assert_eq!(find_menu_option(&rig.interact_at(BIG_J), fish_menu_label()), None);
    let now = rig.stamp();
    offer(&mut rig.game, &rig.character, BIG_J, CREW, now);
    rig.accept_offer(CREW);
    rig.character.position = content_position("quest_spawned.json", 9_500_005_569);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.talk_at(CAPTAIN);
    assert_eq!(counts(&rig.game, CREW), [1, 0, 0, 0, 0]);
    let visit = enter_hole(&mut rig, CAPTAIN, 564);
    let dock = rig.character.position;
    assert_eq!(dialogue_body(&basin_talk(&mut rig, ERNEST)), 410_530);
    rig.character.position = dock;
    for _ in 0..600 {
        if counts(&rig.game, CREW)[1] == 6 { break; }
        land_one(&mut rig);
    }
    assert_eq!(counts(&rig.game, CREW), [1, 6, 0, 0, 0]);
    let lodge = content_position("snowhill.json", ERNEST);
    rig.character.position = lodge;
    rig.game.update_npc_visibility(&rig.character).unwrap();
    let now = rig.stamp();
    let delivered = talk(&mut rig.game, &rig.character, ERNEST, now);
    assert_eq!(dialogue_body(&delivered), 410_532);
    assert_eq!(counts(&rig.game, CREW), [1, 6, 1, 0, 0]);
    let patches = pickups("quest-ice-hole-q3070038");
    assert_eq!(patches.len(), 6);
    for (index, node) in patches.iter().enumerate() {
        rig.character.position = node.position;
        rig.character.position[0] += 2.0;
        rig.game.update_npc_visibility(&rig.character).unwrap();
        let plays = |p: &Vec<u8>| p.starts_with(&[35, 0, 16, 0]) && p[4..12] == node.guid.to_le_bytes();
        let picked = rig.interact_at(node.guid);
        let mut effects = picked.replies.iter().enumerate().filter(|(_, p)| plays(p));
        let (i, packet) = effects.next().expect("personal blast");
        assert!(effects.next().is_none());
        assert_eq!(packet[20..24], 5244_i32.to_le_bytes());
        for (bytes, value) in packet[32..44].chunks_exact(4).zip(node.position) {
            assert_eq!(bytes, value.to_le_bytes());
        }
        assert!(pickup_packets::removed(&picked.replies[i + 1..], node.guid));
        let credit = index as u32 + 1;
        assert!(objective_update(&picked, CREW, 4, credit));
        assert!(!rig.interact_at(node.guid).replies.iter().any(plays));
        assert_eq!(counts(&rig.game, CREW), [1, 6, 1, credit, 0]);
    }
    rig.character.position = lodge;
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.take_end(ERNEST, CREW, 410_502);
    rig.turn_in(CREW, 5, 0);
    assert_eq!(rig.status(CREW), QuestStatus::Completed);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
}

#[test]
fn fishing_coins_belong_to_the_actors_and_leave_quest_markers_and_travel_intact() {
    use quest_marker_packets::{cursors, markers, spawn_index};

    fn check(rig: &mut Rig, actor: u64, name: i32, title: i32, quest: Option<i32>) {
        let packets = rig.game.update_npc_visibility(&rig.character).unwrap();
        let at = spawn_index(&packets, actor).expect("fishing NPC in view");
        let npc = osfr_tools::startup_world::parse_add_npc(&packets[at]).unwrap();
        assert_eq!((npc.name_string_id, npc.sub_text_name_string_id), (name, title));
        assert!(cursors(&packets).contains(&(actor, Some(5), false)));
        let (rows, _) = markers(&packets);
        let mut icons = rows.iter().filter(|m| m.guid == actor);
        let coin = icons.next().expect("merchant notification");
        assert!(coin.index > at);
        assert_eq!((coin.kind, coin.state, coin.image, coin.name, coin.subtext), (1, 1, 12, name, title));
        assert_eq!(icons.next().map(|m| m.image), quest, "quest takes precedence on {actor}");
        assert!(icons.next().is_none());
    }

    const LILA: u64 = 9_000_000_377;
    let mut rig = fishing_rig(20);
    rig.character = character_at_for(CHARACTER, 0, content_position("briarwood.json", LILA));
    check(&mut rig, LILA, 408_600, 5_102_733, None);
    let visit = enter_hole(&mut rig, LILA, 560);
    rig.character.position = content_position("quest_spawned.json", 9_500_003_148);
    check(&mut rig, 100_000_090_002, 409_224, 231, Some(2));
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());

    let mut state = rig.game.state();
    seed_quest(&mut state, 3_070_038, QuestStatus::Active, &[0; 5]);
    rig.game = rig.fixture.game_as(CHARACTER, Some(state));
    rig.character = character_at_for(CHARACTER, 0, content_position("quest_spawned.json", 9_500_005_569));
    check(&mut rig, CAPTAIN, 408_621, 5_102_733, Some(6));
    rig.talk_at(CAPTAIN);
    let visit = enter_hole(&mut rig, CAPTAIN, 564);
    rig.character.position = content_position("snowhill.json", 9_600_000_324);
    check(&mut rig, 9_600_000_324, 412_522, 231, None);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
}

#[test]
fn basin_frostwing_is_a_private_ice_shelf_merchant_not_the_crew_contact() {
    const FROSTWING: u64 = 9_600_000_324;
    let mut rig = fishing_rig(18);
    let shelf = content_position("snowhill.json", FROSTWING);
    rig.character.position = shelf;
    let public = visible_npcs(&mut rig.game, &rig.character);
    assert!(!public.iter().any(|s| s.name_string_id == 412_522));
    let visit = basin_trip(&mut rig);
    rig.character.position = shelf;
    let ice = visible_npcs(&mut rig.game, &rig.character);
    let mut sellers = ice.iter().filter(|s| s.name_string_id == 412_522);
    let seller = sellers.next().expect("Frostwing above the fork in the ice");
    assert_eq!(seller.actor_id, FROSTWING);
    assert_eq!((seller.model_id, seller.sub_text_name_string_id), (1587, 231));
    assert!(sellers.next().is_none());
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
    rig.character.position = shelf;
    let shore = visible_npcs(&mut rig.game, &rig.character);
    assert!(!shore.iter().any(|s| s.name_string_id == 412_522));
}

#[test]
fn snowhill_shores_keep_the_fishing_crew_out_of_the_public_entrances() {
    const TAD: u64 = 9_600_000_008;
    const HELENA: u64 = 9_600_000_318;
    const HILBERT: u64 = 100_000_090_004;
    const CHIP: u64 = 9_500_000_736;
    const LENORE: u64 = 9_000_000_131;
    const MELVIN: u64 = 100_000_090_003;
    let mut rig = fishing_rig(20);
    rig.character = character_at_for(CHARACTER, 0, content_position("quest_spawned.json", 9_500_005_569));
    let shore = visible_npcs(&mut rig.game, &rig.character);
    assert!(!shore.iter().any(|s| [TAD, HELENA, HILBERT, ERNEST].contains(&s.actor_id)));
    let visit = basin_trip(&mut rig);
    rig.character.position = content_position("snowhill.json", TAD);
    let porch = visible_npcs(&mut rig.game, &rig.character);
    for (id, model) in [(TAD, 1587), (HELENA, 1588)] {
        assert_eq!(porch.iter().find(|s| s.actor_id == id).unwrap().model_id, model);
    }
    rig.character.position = content_position("quest_spawned.json", 9_500_005_644);
    assert!(visible_npcs(&mut rig.game, &rig.character).iter().any(|s| s.actor_id == HILBERT));
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
    rig.character = character_at_for(CHARACTER, 0, content_position("snowhill.json", CHIP));
    let shore = visible_npcs(&mut rig.game, &rig.character);
    assert!(!shore.iter().any(|s| [LENORE, MELVIN].contains(&s.actor_id)));
    let visit = enter_hole(&mut rig, CHIP, 565);
    let bank = rig.character.position;
    rig.character.position = content_position("snowhill.json", LENORE);
    // The second bridge is already in range of the cabin. Capture the first add.
    let actors = visible_npcs(&mut rig.game, &rig.character);
    let now = rig.stamp();
    const Q: u32 = 3_070_041;
    offer(&mut rig.game, &rig.character, LENORE, Q, now);
    rig.accept_offer(Q);
    let now = rig.stamp();
    assert_eq!(dialogue_body(&talk(&mut rig.game, &rig.character, LENORE, now)), 410_260);
    let boy = actors.iter().find(|s| s.actor_id == MELVIN).unwrap();
    assert_eq!(boy.model_id, 8);
    assert_eq!(boy.texture_alias, "caucasianblue");
    rig.character.position = bank;
    for _ in 0..100 {
        if counts(&rig.game, Q)[0] == 1 { break; }
        land_one(&mut rig);
    }
    assert_eq!(counts(&rig.game, Q), [1, 0]);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
    const VALINDA: u64 = 9_500_000_779;
    rig.character = character_at_for(CHARACTER, 0, content_position("snowhill.json", VALINDA));
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.take_end(VALINDA, Q, 410_253);
    rig.turn_in(Q, 5, 0);
    assert_eq!(rig.status(Q), QuestStatus::Completed);
}

#[test]
fn feed_each_training_penguin_once_then_report_to_valinda_and_lucca() {
    const FOOD: u32 = 3_070_041;
    const FEED: u32 = 3_070_048;
    const VALINDA: u64 = 9_500_000_779;
    const LUCCA: u64 = 9_000_000_133;
    const PENGU: u64 = 100_000_090_046;
    let mut rig = fishing_rig(20);
    let yard = character_at_for(CHARACTER, 0, content_position("snowhill.json", VALINDA));
    rig.character = yard.clone();
    let birds = visible_npcs(&mut rig.game, &rig.character);
    let spot = |guid| -> [f32; 3] {
        birds.iter().find(|s| s.actor_id == guid && s.model_id == 16)
            .expect("bird on training shelf").position[..3].try_into().unwrap()
    };
    assert_ne!(quest_choice_title(&rig.talk_at(VALINDA)), Some(410_274));
    let mut state = rig.game.state();
    seed_quest(&mut state, FOOD, QuestStatus::Completed, &[1, 1]);
    rig.game = rig.fixture.game_as(CHARACTER, Some(state));
    rig.game.update_npc_visibility(&rig.character).unwrap();
    for accept in [false, true] {
        let now = rig.stamp();
        offer(&mut rig.game, &rig.character, VALINDA, FEED, now);
        if accept {
            rig.accept_offer(FEED);
        } else {
            rig.send(&quest_reply(FEED, false));
            assert!(!rig.interact_at(PENGU).changed);
        }
    }
    // Wrong shelf, a distant bird and an ordinary penguin never feed a target.
    rig.character.position = spot(PENGU);
    rig.character.zone_id = 565;
    assert!(!rig.interact_at(PENGU).changed);
    rig.character = yard.clone();
    assert!(!rig.interact_at(PENGU + 4).changed);
    rig.character.position = spot(100_000_002_318);
    rig.interact_at(100_000_002_318);
    assert_eq!(counts(&rig.game, FEED), [0; 7]);

    let mut progress = [0; 7];
    for index in [4, 1, 0, 3, 2] {
        let guid = PENGU + index as u64;
        rig.character.position = spot(guid);
        assert!(rig.interact_at(guid).changed);
        progress[index] = 1;
        assert!(!rig.interact_at(guid).changed);
        assert_eq!(counts(&rig.game, FEED), progress);
        if index == 1 {
            rig.game = rig.fixture.game_as(CHARACTER, Some(rig.game.state()));
            rig.character = yard.clone();
            rig.game.update_npc_visibility(&rig.character).unwrap();
            let now = rig.stamp();
            assert_eq!(dialogue_body(&talk(&mut rig.game, &rig.character, VALINDA, now)), 410_300);
            assert_eq!(counts(&rig.game, FEED), progress);
        }
    }
    rig.character = yard;
    let now = rig.stamp();
    assert_eq!(dialogue_body(&talk(&mut rig.game, &rig.character, VALINDA, now)), 410_302);
    assert_eq!(counts(&rig.game, FEED), progress);
    rig.send(&dialogue_choice(1));
    assert_eq!(counts(&rig.game, FEED), [1, 1, 1, 1, 1, 1, 0]);
    let now = rig.stamp();
    assert_eq!(dialogue_body(&talk(&mut rig.game, &rig.character, VALINDA, now)), 410_304);
    assert_eq!(pending_turnin(&rig.game), None);
    rig.character.position = content_position("snowhill.json", LUCCA);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.take_end(LUCCA, FEED, 410_276);
    rig.turn_in(FEED, 5, 0);
    let coins = rig.coins();
    let state = rig.fixture.paid_save(&rig.game, &rig.character, FEED, 1, "penguin training");
    rig.game = rig.fixture.game(Some(state));
    rig.send(&quest_end_reply(FEED));
    assert_eq!(rig.coins(), coins);
    assert_eq!(rig.status(FEED), QuestStatus::Completed);
}

#[test]
fn calvin_codscale_is_the_frostbitten_cart_pixie_and_requires_fisherman_five() {
    const CHIP: u64 = 9_500_000_736;
    const CALVIN: u64 = 9_600_000_320;
    const DEAL: u32 = 3_958_667;
    for level in [4, 5] {
        let mut rig = fishing_rig(level);
        rig.character = character_at_for(CHARACTER, 0, content_position("snowhill.json", CHIP));
        let visit = enter_hole(&mut rig, CHIP, 565);
        rig.character.position = content_position("snowhill.json", CALVIN);
        let actors = visible_npcs(&mut rig.game, &rig.character);
        let pixie = actors.iter().find(|s| s.actor_id == CALVIN).unwrap();
        assert_eq!((pixie.model_id, pixie.name_string_id), (659, 410_039));
        assert_eq!(pixie.sub_text_name_string_id, 231);
        if level == 4 {
            assert_eq!(quest_choice_title(&rig.talk_at(CALVIN)), None);
        } else {
            let now = rig.stamp();
            let card = offer(&mut rig.game, &rig.character, CALVIN, DEAL, now);
            assert_eq!(offer_fields(find(&card.replies, &[49, 0, 1, 0]).unwrap()).2, 410_048);
            rig.accept_offer(DEAL);
            let now = rig.stamp();
            let reminder = talk(&mut rig.game, &rig.character, CALVIN, now);
            assert_eq!(dialogue_body(&reminder), 410_059);
            assert_eq!(pending_turnin(&rig.game), None);
            assert_eq!(counts(&rig.game, DEAL), [0, 0]);
        }
        assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
    }
}

#[test]
fn darklit_challenges_use_the_lagoon_rival_and_the_right_judge() {
    const LILA: u64 = 9_000_000_377;
    const RIVAL: u64 = 9_000_000_319;
    const KARL: u64 = 100_000_090_002;
    const BETA: u32 = 3_070_007;
    const COD: u32 = 3_070_011;
    for (quest, reply, amount, end) in [(BETA, 409_222, 3, 409_215), (COD, 419_165, 1, 419_158)] {
        let mut rig = fishing_rig(20);
        let mut state = rig.game.state();
        if quest == COD {
            seed_quest(&mut state, 3_070_009, QuestStatus::Completed, &[4, 1]);
            seed_quest(&mut state, BETA, QuestStatus::Completed, &[3, 1]);
        }
        rig.game = rig.fixture.game_as(CHARACTER, Some(state));
        rig.character = character_at_for(CHARACTER, 0, content_position("briarwood.json", LILA));
        let shore = visible_npcs(&mut rig.game, &rig.character);
        assert!(!shore.iter().any(|s| [RIVAL, ERNEST].contains(&s.actor_id)));
        let visit = enter_hole(&mut rig, LILA, 560);
        let bank = content_position("lakeshore.json", RIVAL);
        rig.character.position = bank;
        rig.game.update_npc_visibility(&rig.character).unwrap();
        let visible = rig.game.npc_table().unwrap().visible();
        assert!(visible.contains(&RIVAL));
        assert!(!visible.contains(&ERNEST), "Wintery Basin actor in Lagoon");
        let now = rig.stamp();
        offer(&mut rig.game, &rig.character, RIVAL, quest, now);
        rig.accept_offer(quest);
        let now = rig.stamp();
        let reminder = talk(&mut rig.game, &rig.character, RIVAL, now);
        assert_eq!(dialogue_body(&reminder), reply);
        assert_eq!(counts(&rig.game, quest), [0, 0]);
        assert!(leave_round(&mut rig, visit).scene_zoning.is_some());

        let mut saved = rig.game.state();
        seed_quest(&mut saved, quest, QuestStatus::Active, &[amount, 0]);
        rig.game = rig.fixture.game_as(CHARACTER, Some(saved));
        rig.character = character_at_for(CHARACTER, 0, content_position("briarwood.json", LILA));
        enter_hole(&mut rig, LILA, 560);
        rig.character.position = bank;
        rig.game.update_npc_visibility(&rig.character).unwrap();
        if quest == COD {
            rig.talk_at(RIVAL);
            assert_eq!(pending_turnin(&rig.game), None);
            rig.character.position = content_position("quest_spawned.json", 9_500_003_148);
            rig.game.update_npc_visibility(&rig.character).unwrap();
            rig.take_end(KARL, quest, end);
        } else {
            rig.take_end(RIVAL, quest, end);
        }
        rig.turn_in(quest, 5, 0);
        assert_eq!(rig.status(quest), QuestStatus::Completed);
    }
}
#[test]
fn jonah_recalls_the_current_bait_after_reloading_partial_catches() {
    for (quest, reply) in [(3_070_009, 409_827), (3_070_010, 409_883), (3_070_013, 409_896)] {
        let mut rig = fishing_rig(20);
        let mut state = rig.game.state();
        if quest != 3_070_009 {
            seed_quest(&mut state, 3_070_009, QuestStatus::Completed, &[4, 1]);
        }
        if quest == 3_070_013 {
            seed_quest(&mut state, 3_070_010, QuestStatus::Completed, &[6, 1]);
            seed_quest(&mut state, 3_070_011, QuestStatus::Completed, &[1, 1]);
        }
        seed_quest(&mut state, quest, QuestStatus::Active, &[2, 0]);
        rig.game = rig.fixture.game_as(CHARACTER, Some(state));
        enter_hole(&mut rig, REED, 562);
        rig.character.position = content_position("stillwater_crossing.json", JONAH);
        rig.game.update_npc_visibility(&rig.character).unwrap();
        let now = rig.stamp();
        let line = talk(&mut rig.game, &rig.character, JONAH, now);
        assert_eq!(dialogue_body(&line), reply, "quest {quest}");
        assert_eq!(counts(&rig.game, quest), [2, 0]);
        assert_eq!(pending_turnin(&rig.game), None);
    }
}

#[test]
fn returning_with_pacu_pacu_opens_the_reward_instead_of_the_empty_cart_reply() {
    const CHIP: u64 = 9_500_000_736;
    const CALVIN: u64 = 9_600_000_320;
    const DEAL: u32 = 3_958_667;
    let mut rig = fishing_rig(5);
    let mut state = rig.game.state();
    seed_quest(&mut state, DEAL, QuestStatus::Active, &[8, 0]);
    rig.game = rig.fixture.game_as(CHARACTER, Some(state));
    rig.character = character_at_for(CHARACTER, 0, content_position("snowhill.json", CHIP));
    enter_hole(&mut rig, CHIP, 565);
    rig.character.position = content_position("snowhill.json", CALVIN);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.take_end(CALVIN, DEAL, 410_050);
    rig.turn_in(DEAL, 34, 0);
    assert_eq!(rig.status(DEAL), QuestStatus::Completed);
}

const SELVI: u64 = 9_000_000_194;
const KIM: u64 = 9_500_000_347;

const CLARK: u64 = 9_500_000_342;
const NEWS_BOY: u64 = 100_000_033_315;
const FIRE: u32 = 3_958_666;

#[test]
fn the_two_clarks_have_different_clothes_roles_and_visits() {
    let mut rig = fishing_rig(10);
    rig.character = character_at_for(CHARACTER, 0, [-1372.66, -27.37, 302.53]);
    let actors = visible_npcs(&mut rig.game, &rig.character);
    let boy = actors.iter().find(|s| s.actor_id == NEWS_BOY).unwrap();
    assert_eq!((boy.model_id, boy.sub_text_name_string_id), (558, 429_561));
    assert!(!actors.iter().any(|s| s.actor_id == CLARK));
    let visit = enter_rainbow(&mut rig);
    rig.character.position = content_position("lakeshore.json", CLARK);
    let actors = visible_npcs(&mut rig.game, &rig.character);
    let camper = actors.iter().find(|s| s.actor_id == CLARK).unwrap();
    assert_eq!((camper.model_id, camper.sub_text_name_string_id), (557, -1));
    assert!(!actors.iter().any(|s| s.actor_id == NEWS_BOY));
    let now = rig.stamp();
    offer(&mut rig.game, &rig.character, CLARK, FIRE, now);
    rig.accept_offer(FIRE);
    let now = rig.stamp();
    let reminder = talk(&mut rig.game, &rig.character, CLARK, now);
    assert_eq!(dialogue_body(&reminder), 409_973);
    assert_eq!(pending_turnin(&rig.game), None);
    assert_eq!(counts(&rig.game, FIRE), [0, 0]);
    rig.character.position = [543.0, -64.01, 379.0];
    for _ in 0..128 {
        land_one(&mut rig);
        let perch: u32 = rig.game.state().inventory.items.iter()
            .filter(|item| (68_050..=68_052).contains(&item.definition_id))
            .map(|item| item.count)
            .sum();
        assert_eq!(counts(&rig.game, FIRE), [perch.min(6), 0]);
        if perch >= 6 {
            break;
        }
    }
    assert_eq!(counts(&rig.game, FIRE), [6, 0]);
    rig.character.position = content_position("lakeshore.json", CLARK);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.take_end(CLARK, FIRE, 409_955);
    rig.turn_in(FIRE, 15, 34);
    assert_eq!(rig.status(FIRE), QuestStatus::Completed);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
}

#[test]
fn the_camper_does_not_offer_fish_for_the_fire_below_fisherman_ten() {
    let mut rig = fishing_rig(9);
    enter_rainbow(&mut rig);
    rig.character.position = content_position("lakeshore.json", CLARK);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    let now = rig.stamp();
    let before = talk(&mut rig.game, &rig.character, CLARK, now);
    assert_ne!(dialogue_body(&before), 409_973);
    let rows = dialogue_rows(find(&before.replies, &[26, 0, 3, 0]).unwrap());
    assert_eq!(quest_choice_title(&rows), None);
}

#[test]
fn the_garden_worker_speaks_only_on_a_nearby_private_visit() {
    const WORKER: u64 = 9_600_000_317;
    let mut rig = fishing_rig(10);
    let line = osfr_tools::chat::string_say(WORKER, 413_607);
    let at = content_position("lakeshore.json", WORKER);
    let visit = enter_rainbow(&mut rig);
    rig.character.position = at;
    let actors = visible_npcs(&mut rig.game, &rig.character);
    let worker = actors.iter().find(|s| s.actor_id == WORKER).unwrap();
    assert_eq!((worker.model_id, worker.hide_nameplate), (784, 1));
    rig.character.position[0] -= 18.0;
    let now = rig.stamp();
    assert!(!rig.tick(now).contains(&line));
    rig.character.position = at;
    assert!(rig.tick(now + 50).contains(&line));
    assert!(!rig.tick(now + 100).contains(&line));
    rig.character.position[0] -= 18.0;
    rig.tick(now + 150);
    rig.character.position = at;
    assert!(!rig.tick(now + 200).contains(&line));
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
    rig.character = character_at_for(CHARACTER, 0, at);
    assert!(!visible_npcs(&mut rig.game, &rig.character).iter().any(|s| s.actor_id == WORKER));
    assert!(!rig.tick(now + 130_000).contains(&line));
}

fn enter_rainbow(rig: &mut Rig) -> i32 {
    rig.character = character_at_for(CHARACTER, 0, content_position("lakeshore.json", SELVI));
    enter_hole(rig, SELVI, 563)
}

#[test]
fn the_barn_not_the_dock_leads_to_katie_then_the_tournament() {
    const FARM: u32 = 3_070_034;
    const KATIE: u64 = 100_000_090_001;
    let mut rig = fishing_rig(14);
    let mut state = rig.game.state();
    seed_quest(&mut state, 3_070_032, QuestStatus::Completed, &[1; 3]);
    seed_quest(&mut state, FARM, QuestStatus::Active, &[0; 4]);
    rig.game = rig.fixture.game_as(CHARACTER, Some(state));
    rig.character.position = content_position("lakeshore.json", SELVI);
    let now = rig.stamp();
    rig.game.on_location(&rig.character, now).unwrap();
    assert!(!visible_npcs(&mut rig.game, &rig.character).iter().any(|s| s.actor_id == KATIE));
    let visit = enter_rainbow(&mut rig);
    assert_eq!(counts(&rig.game, FARM), [0; 4], "arrival is not farm discovery");
    let barn = content_position("quest_spawned.json", 9_500_002_816);
    rig.character.position = barn;
    let now = rig.stamp();
    rig.game.on_location(&rig.character, now).unwrap();
    assert_eq!(counts(&rig.game, FARM), [1, 0, 0, 0]);
    rig.character.position = [543.0, -64.01, 379.0];
    for _ in 0..128 {
        land_one(&mut rig);
        if counts(&rig.game, FARM) == [1, 1, 1, 0] {
            break;
        }
    }
    assert_eq!(counts(&rig.game, FARM), [1, 1, 1, 0]);
    rig.character.position = barn;
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.take_end(KATIE, FARM, 409_999);
    rig.turn_in(FARM, 5, 0);
    let now = rig.stamp();
    offer(&mut rig.game, &rig.character, KATIE, 3_070_035, now);
    rig.accept_offer(3_070_035);
    assert_eq!(rig.status(3_070_035), QuestStatus::Active);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
}

#[test]
fn bouquet_delivery_at_the_farm_and_payment_back_in_the_shallows() {
    const FLOWERS: u32 = 3_957_090;
    const DEREK: u64 = 9_500_000_783;
    let mut rig = fishing_rig(10);
    let mut state = rig.game.state();
    seed_quest(&mut state, FLOWERS, QuestStatus::Active, &[12, 0, 0]);
    rig.game = rig.fixture.game_as(CHARACTER, Some(state));
    let visit = enter_rainbow(&mut rig);
    rig.character.position = content_position("lakeshore.json", KIM);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    let now = rig.stamp();
    let delivered = talk(&mut rig.game, &rig.character, KIM, now);
    let packet = find(&delivered.replies, &[26, 0, 3, 0]).unwrap();
    assert_eq!(decode_dialogue_26_3(packet).unwrap().initial_dwords[0], 411_973);
    assert_eq!(counts(&rig.game, FLOWERS), [12, 1, 0]);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
    rig.character = character_at_for(CHARACTER, 0, reed_position());
    let visit = enter_hole(&mut rig, REED, 562);
    rig.character.position = content_position("stillwater_crossing.json", DEREK);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.take_end(DEREK, FLOWERS, 411_964);
    rig.turn_in(FLOWERS, 36, 120);
    assert_eq!(rig.status(FLOWERS), QuestStatus::Completed);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
}

#[test]
fn rainbow_shore_has_archie_and_lizzie_only_during_the_visit() {
    let mut rig = fishing_rig(1);
    for (actor, model) in [(9_500_000_340, 527), (9_500_000_353, 962)] {
        let at = content_position("lakeshore.json", actor);
        rig.character = character_at_for(CHARACTER, 563, at);
        assert!(visible_npcs(&mut rig.game, &rig.character).is_empty());
        let visit = enter_rainbow(&mut rig);
        rig.character.position = at;
        let actors = visible_npcs(&mut rig.game, &rig.character);
        let spawn = actors.iter().find(|s| s.actor_id == actor).unwrap();
        assert_eq!(spawn.model_id, model);
        assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
    }
}

#[test]
fn finicky_felines_requires_membership_and_fisherman_five() {
    for (level, member) in [(4, true), (5, false), (5, true)] {
        let mut rig = fishing_rig(level);
        let mut rules = osfr_tools::game_rules::GameRuleSet::default();
        rules.membership.is_member = member;
        rig.game.set_game_rules(rules);
        enter_rainbow(&mut rig);
        rig.character.position = content_position("lakeshore.json", KIM);
        rig.game.update_npc_visibility(&rig.character).unwrap();
        if level == 5 && member {
            let now = rig.stamp();
            offer(&mut rig.game, &rig.character, KIM, 3_954_580, now);
            rig.accept_offer(3_954_580);
            assert_eq!(rig.status(3_954_580), QuestStatus::Active);
        } else {
            assert_eq!(quest_choice_title(&rig.talk_at(KIM)), None);
        }
    }
}

#[test]
fn finicky_felines_needs_six_distinct_cats_even_after_rejoining() {
    const CATS: u32 = 3_954_580;
    let mut rig = fishing_rig(5);
    let mut state = rig.game.state();
    seed_quest(&mut state, CATS, QuestStatus::Active, &[6, 0, 0]);
    rig.game = rig.fixture.game_as(CHARACTER, Some(state));
    let cats = pickups("quest-cat-2");
    let cat = &cats[0];
    let visit = enter_rainbow(&mut rig);
    assert!(!rig.interact_at(cat.guid).changed, "distant cat");
    rig.character.position = cat.position;
    let drawn = visible_npcs(&mut rig.game, &rig.character);
    let white = drawn.iter().find(|s| s.actor_id == cat.guid).unwrap();
    assert_eq!(white.texture_alias, "plain");
    assert_eq!(white.tint_alias, "plain_white");
    let cast = cast_from_bank(&mut rig);
    assert!(!rig.interact_at(cat.guid).changed, "cannot feed while casting");
    assert_eq!(counts(&rig.game, CATS), [6, 0, 0]);
    rig.tick(cast + bite_ms());
    rig.tick(cast + hook_ms());
    let reel = cast + hook_ms() + 10;
    rig.reel_landed(reel);
    rig.now = reel + landed_ms();
    rig.interact_at(cat.guid);
    assert_eq!(counts(&rig.game, CATS), [6, 1, 0]);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
    rig.game = rig.fixture.game_as(CHARACTER, Some(rig.game.state()));
    let visit = enter_rainbow(&mut rig);
    rig.character.position = cat.position;
    assert!(!visible_npcs(&mut rig.game, &rig.character).iter().any(|s| s.actor_id == cat.guid));
    assert!(!rig.interact_at(cat.guid).changed, "already fed before reconnect");
    for cat in &cats[1..] {
        rig.character.position = cat.position;
        rig.game.update_npc_visibility(&rig.character).unwrap();
        rig.interact_at(cat.guid);
    }
    assert_eq!(counts(&rig.game, CATS), [6, 6, 0]);
    rig.character.position = content_position("lakeshore.json", KIM);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.take_end(KIM, CATS, 409_950);
    rig.turn_in(CATS, 36, 60);
    assert_eq!(rig.status(CATS), QuestStatus::Completed);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
}

#[test]
fn callie_asks_for_fresh_fish_only_after_acceptance() {
    const CALLIE: u64 = 9_000_000_041;
    const CATCH: u32 = 3_958_665;
    let (mut rig, _) = shallows_trip(14, false);
    rig.character.position = content_position("stillwater_crossing.json", CALLIE);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    let now = rig.stamp();
    let first = talk(&mut rig.game, &rig.character, CALLIE, now);
    assert_ne!(dialogue_body(&first), 409_798);
    let now = rig.stamp();
    offer(&mut rig.game, &rig.character, CALLIE, CATCH, now);
    rig.accept_offer(CATCH);
    let now = rig.stamp();
    let reminder = talk(&mut rig.game, &rig.character, CALLIE, now);
    assert_eq!(dialogue_body(&reminder), 409_798);
    assert_eq!(counts(&rig.game, CATCH), [0; 6]);
    assert_eq!(pending_turnin(&rig.game), None);
}

#[test]
fn shallows_offers_use_the_fisherman_rank_at_the_cabin_and_dock() {
    for (giver, quest, level, title) in [
        (9_500_000_792, 3_954_466, 5, 409_693),
        (9_500_000_783, 3_957_090, 10, 411_962),
        (9_000_000_041, 3_958_665, 14, 409_716),
    ] {
        let at = content_position("stillwater_crossing.json", giver);
        let (mut low, _) = shallows_trip(level - 1, false);
        low.character.position = at;
        low.game.update_npc_visibility(&low.character).unwrap();
        let rows = low.talk_at(giver);
        assert_eq!(quest_choice_title(&rows), None, "premature offer from {giver}");
        drop(low);
        let (mut ready, _) = shallows_trip(level, false);
        ready.character.position = at;
        ready.game.update_npc_visibility(&ready.character).unwrap();
        let now = ready.stamp();
        let card = offer(&mut ready.game, &ready.character, giver, quest, now);
        assert_eq!(offer_fields(find(&card.replies, &[49, 0, 1, 0]).unwrap()).2, title);
        ready.accept_offer(quest);
        assert_eq!(ready.status(quest), QuestStatus::Active);
    }
}

#[test]
fn setting_ernest_straight_visits_the_pond_catches_a_trout_and_reports_without_leaving() {
    const QUEST: u32 = 3_070_035;
    const DWIGHT: u64 = 9_500_000_784;
    let (mut rig, visit) = shallows_trip(14, true);
    assert_eq!(counts(&rig.game, QUEST), [1, 0, 0, 0], "arrival, no catch yet");
    rig.character.position = [569.0, -39.74, 274.0];
    let now = rig.stamp();
    rig.game.on_location(&rig.character, now).unwrap();
    assert_eq!(counts(&rig.game, QUEST), [1, 1, 0, 0], "upper pond");
    for _ in 0..64 {
        land_one(&mut rig);
        if counts(&rig.game, QUEST)[2] == 1 {
            break;
        }
    }
    assert_eq!(counts(&rig.game, QUEST), [1, 1, 1, 0]);
    assert!(rig.game.inventory_state().items.iter().any(|i| i.definition_id == 68_001 && i.count > 0));
    rig.character.position = content_position("stillwater_crossing.json", DWIGHT);
    rig.game.update_npc_visibility(&rig.character).unwrap();
    rig.take_end(DWIGHT, QUEST, 410_034);
    rig.turn_in(QUEST, 5, 0);
    assert_eq!(rig.status(QUEST), QuestStatus::Completed);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
}

#[test]
fn learning_then_catching_and_turning_in_pays_once() {
    let mut rig = Rig::new();
    rig.learn_fisherman();
    let coins = rig.coins();
    let xp = rig.fisherman_xp();
    finish_learn_to_fish(&mut rig);
    assert_eq!(rig.coins(), coins + 10);
    assert_eq!(rig.fisherman_xp(), xp + 25);
    assert_eq!(rig.progress(LEARN_TO_FISH).unwrap().counts, [1]);
    accept_testing_the_waters(&mut rig);

    let instance = start_round(&mut rig);
    rig.now = FISH_T0;
    let mut catches = 0;
    loop {
        let cast = rig.stamp();
        cast_and_hook_at(&mut rig, cast);
        let reel = cast + hook_ms() + 10;
        let caught = rig.reel_landed(reel);
        rig.now = reel + landed_ms();
        assert!(find(&caught.replies, &[138, 0, 14, 0]).is_some());
        catches += 1;
        assert_eq!(rig.fishing_items(), catches);
        if check_catch(&rig) {
            break;
        }
        assert!(catches < 100, "no Flutterfish from the starter hole");
    }
    assert_eq!(rig.fisherman_xp(), xp + 25 + 10 * catches);
    assert_eq!(rig.coins(), coins + 10, "the catch pays no coins");
    let progress = rig.progress(TESTING_THE_WATERS).unwrap();
    assert_eq!(progress.counts, [1, 0], "catch step complete, return open");
    assert_eq!(progress.status, QuestStatus::Active);
    leave_round(&mut rig, instance);

    // Reconnect with the shipped hole available. The prior in-place catch must count here too.
    fs::copy(content_dir().join("fishing_spots.json"), rig.fixture.path().join("fishing_spots.json")).unwrap();
    let mut rig = rig.reconnect();
    assert_eq!(rig.progress(TESTING_THE_WATERS).unwrap().counts, [1, 0]);
    assert_eq!(rig.fishing_items(), catches);
    assert_eq!(rig.coins(), coins + 10);

    rig.talk_at(REED);
    assert_eq!(pending_turnin(&rig.game), None);
    assert_eq!(counts(&rig.game, TESTING_THE_WATERS), [1, 0]);
    let world = rig.character.clone();
    let option = menu_option(&rig.interact_at(REED), fish_menu_label());
    let scene = rig.send(&npc_select(REED, option)).scene_zoning.unwrap();
    assert_eq!(scene.id, 562);
    rig.character.zone_id = 562;
    rig.character.position = scene.position[..3].try_into().unwrap();
    let now = rig.stamp();
    let loaded = rig.game.initialize_world(&rig.character, now).unwrap();
    let offer = find(&loaded.replies, &[39, 0, 16]).unwrap();
    let visit = i32::from_le_bytes(offer[3..7].try_into().unwrap());
    rig.send(&lifecycle(5, visit));
    rig.send(&register(ACTOR));
    rig.character.position = content_position("stillwater_crossing.json", JONAH);
    rig.take_end(JONAH, TESTING_THE_WATERS, 408_261);
    // Wiki reward: 3070004 pays 3 coins and 10 stars (3070003 still 10 coins, 25 stars).
    rig.turn_in(TESTING_THE_WATERS, 3, 10);
    assert_eq!(rig.coins(), coins + 13);
    assert_eq!(rig.fisherman_xp(), xp + 35 + 10 * catches);
    assert_eq!(rig.status(TESTING_THE_WATERS), QuestStatus::Completed);
    assert_eq!(rig.game.state().npc_quests.unwrap().pending_turnin, None);

    // Replays pay nothing and the completed chapter is not offered again.
    let before = rig.save();
    let replayed = rig.send(&quest_end_reply(TESTING_THE_WATERS));
    assert!(find(&replayed.replies, &[49, 0, 4, 0]).is_none());
    assert_eq!(rig.save(), before);
    assert!(leave_round(&mut rig, visit).scene_zoning.is_some());
    rig.character = world;
    let rows = rig.talk_at(REED);
    assert!(
        rows.iter().all(|row| row[0] != QUEST_CHOICE as u32),
        "a completed chapter is not re-offered: {rows:?}"
    );
    assert_eq!(rig.coins(), coins + 13);
    assert_eq!(rig.fisherman_xp(), xp + 35 + 10 * catches);
    assert_eq!(rig.fishing_items(), catches);
}

#[test]
fn a_quit_escape_or_disconnect_does_not_count_the_catch() {
    let mut rig = Rig::new();
    rig.learn_fisherman();
    finish_learn_to_fish(&mut rig);
    accept_testing_the_waters(&mut rig);
    let before = rig.subject_state();

    // Quit: the client leaves the run (39/6) after the hook but before the reel.
    let instance = start_round(&mut rig);
    cast_and_hook(&mut rig);
    leave_round(&mut rig, instance);
    assert_eq!(
        rig.subject_state(),
        before,
        "quit changes no saved subject state"
    );

    // Expiry: the hooked fish waits past the reel window. The round stays open
    // until the client leaves, so prove the leave path too.
    let instance = start_round(&mut rig);
    cast_and_hook(&mut rig);
    rig.tick(FISH_T0 + 10 + hook_ms() + fishing_packets::window_ms());
    assert_eq!(
        rig.subject_state(),
        before,
        "expiry changes no saved subject state"
    );
    assert_eq!(rig.status(TESTING_THE_WATERS), QuestStatus::Active);
    leave_round(&mut rig, instance);
    assert_eq!(rig.subject_state(), before);

    // Zone change: the spot's leash supervision ends the run for free.
    let _ = start_round(&mut rig);
    cast_and_hook(&mut rig);
    let away = CharacterState {
        zone_id: 0,
        ..rig.character.clone()
    };
    rig.tick_as(&away, FISH_T0 + 5_000);
    assert_eq!(
        rig.subject_state(),
        before,
        "leaving the zone changes no saved subject state"
    );

    // Disconnect: the round is dropped with no award; the active quest survives.
    let _ = start_round(&mut rig);
    cast_and_hook(&mut rig);
    rig.game.reset_session();
    let mut rig = rig.reconnect();
    assert_eq!(
        rig.subject_state(),
        before,
        "disconnect changes no saved subject state"
    );
    assert_eq!(rig.status(TESTING_THE_WATERS), QuestStatus::Active);

    // The chapter is still playable after every failure.
    let instance = start_round(&mut rig);
    cast_and_hook(&mut rig);
    let caught = rig.reel_landed(FISH_T0 + 20 + hook_ms());
    assert!(find(&caught.replies, &[138, 0, 14, 0]).is_some());
    assert_eq!(rig.fishing_items(), 1);
    check_catch(&rig);
    leave_round(&mut rig, instance);
}

#[test]
fn a_forged_or_missing_completion_changes_nothing() {
    let mut rig = Rig::new();
    rig.learn_fisherman();
    finish_learn_to_fish(&mut rig);
    accept_testing_the_waters(&mut rig);
    let coins = rig.coins();
    let xp = rig.fisherman_xp();

    // A real, in-range NPC that is not Jonah cannot advance the return step: the refusal
    // keeps the menu usable and the save bytes equal.
    rig.character.position = newman_position();
    let mut now = rig.stamp();
    assert_no_offer(
        &mut rig.game,
        &rig.character,
        NEWMAN,
        &mut now,
        "wrong in-range NPC",
    );
    rig.character.position = reed_position();
    rig.now = now;

    // A replayed 49/14 with no open end screen is refused.
    let now = rig.stamp();
    assert_packet_changes_nothing(
        &mut rig.game,
        &rig.character,
        &quest_end_reply(TESTING_THE_WATERS),
        now,
        "replayed 49/14",
    );

    // A character who never learned Fisherman has no pending end screen to settle.
    let mut stranger = Rig::new();
    let stranger_coins = stranger.coins();
    let now = stranger.stamp();
    assert_packet_changes_nothing(
        &mut stranger.game,
        &stranger.character,
        &quest_end_reply(LEARN_TO_FISH),
        now,
        "a stranger's 49/14",
    );
    assert_eq!(stranger.coins(), stranger_coins);
    assert_eq!(stranger.fisherman_xp(), 0);

    // A live round: forged completion frames are refused and leave it intact.
    let instance = start_round(&mut rig);
    cast_and_hook(&mut rig);
    // The shared busy table: an active fishing round closes ordinary NPC interaction,
    // so the quest cannot be advanced while the minigame owns the player.
    let before_busy = rig.save();
    let busy = rig.interact_at(REED);
    assert!(
        find(&busy.replies, &[26, 0, 9, 0]).is_none(),
        "a fishing round refuses the Reed menu"
    );
    assert_eq!(
        rig.save(),
        before_busy,
        "a refused Reed menu changes nothing"
    );

    // A client-sent fishing result is server-to-client only; 138/14 must be refused.
    let mut body = handle_bytes(ACTOR);
    body.extend(5u32.to_le_bytes());
    let now = rig.stamp();
    assert_packet_changes_nothing(
        &mut rig.game,
        &rig.character,
        &request(14, &body),
        now,
        "forged 138/14",
    );

    // The forged 39 frames carry the real 599 game id in both server-written forms, so
    // they would match a 599 objective if any client frame reached `npc_minigame_win`.
    let now = rig.stamp();
    assert_packet_changes_nothing(
        &mut rig.game,
        &rig.character,
        &forged_game_over(1),
        now,
        "forged 39/18 (game 599)",
    );
    assert_eq!(rig.progress(TESTING_THE_WATERS).unwrap().counts, [0, 0]);
    let now = rig.stamp();
    assert_packet_changes_nothing(
        &mut rig.game,
        &rig.character,
        &forged_game_won(1),
        now,
        "forged 39/14 OnGameWonMsg (game 599)",
    );
    assert_eq!(rig.progress(TESTING_THE_WATERS).unwrap().counts, [0, 0]);

    // The real catch still pays, but only a Flutterfish advances the quest.
    let caught = rig.reel_landed(FISH_T0 + 40 + hook_ms());
    assert!(find(&caught.replies, &[138, 0, 14, 0]).is_some());
    check_catch(&rig);
    assert_eq!(rig.coins(), coins, "the catch pays no coins");
    assert_eq!(rig.fisherman_xp(), xp + 10);
    leave_round(&mut rig, instance);
}

#[test]
fn the_two_records_load_with_the_real_game_id_and_giver() {
    let document = read_json(&content_dir().join("quests/fisherman.json"));
    let records = document["records"].as_array().unwrap();
    let find_record = |id: u32| {
        records
            .iter()
            .find(|record| record["id"] == id)
            .unwrap_or_else(|| panic!("fisherman record {id} exists"))
    };

    let learn = find_record(LEARN_TO_FISH);
    assert_eq!(learn["enabled"], json!(true));
    assert_eq!(
        learn["job"],
        json!(FISHERMAN_PROFILE),
        "the chapter is gated on the active Fisherman profile"
    );
    assert_eq!(learn["giver_npc_id"], json!(REED));
    assert_eq!(learn["prerequisite_quest_ids"], json!([]));
    let objectives = learn["objectives"].as_array().unwrap();
    assert_eq!(objectives.len(), 1);
    assert_eq!(objectives[0]["kind"], json!("talk_to_npc"));
    assert_eq!(objectives[0]["id"], json!(1));
    assert_eq!(objectives[0]["npc_id"], json!(REED));
    assert_objective_sources(objectives);
    assert_reward_shape(learn, 10, 25);

    let testing = find_record(TESTING_THE_WATERS);
    assert_eq!(testing["enabled"], json!(true));
    assert_eq!(
        testing["job"],
        json!(FISHERMAN_PROFILE),
        "the follow-up carries the same active-job gate"
    );
    assert_eq!(testing["giver_npc_id"], json!(REED));
    assert_eq!(testing["prerequisite_quest_ids"], json!([LEARN_TO_FISH]));
    let objectives = testing["objectives"].as_array().unwrap();
    assert_eq!(objectives.len(), 2);
    assert_eq!(objectives[0]["text_string_id"], 408_266);
    assert_eq!(objectives[0]["id"], json!(1));
    assert_eq!(objectives[0]["count"], json!(1));
    assert_objective_sources(objectives);
    assert_eq!(objectives[1]["kind"], json!("talk_to_npc"));
    assert_eq!(objectives[1]["id"], json!(2));
    assert_eq!(objectives[1]["npc_id"], json!(JONAH));
    assert_eq!(objectives[1]["text_string_id"], 408_269);
    assert_reward_shape(testing, 3, 10); // wiki coins; L926: wiki stars

    // T542 enables the Jobs-window record 3070001 (Reed, one Talk, five coins); the
    // job guide 3070002 followed in the round-4 batch, offered by the Message Board beside Reed.
    assert_eq!(find_record(BECOME_A_FISHERMAN)["enabled"], json!(true));
    assert_eq!(find_record(3_070_002)["enabled"], json!(true));

    // Reed's fishing spot is the real game id 599, not the framework type 21.
    let spots = read_json(&content_dir().join("fishing_spots.json"));
    let reed_spot = spots["spots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|spot| spot["npc"] == json!(REED))
        .expect("Reed is a fishing-spot guide");
    assert_eq!(reed_spot["area"], json!("sacred_grove_shallows"));
    assert_eq!(reed_spot["game_id"], json!(SACRED_GROVE_GAME_ID));
    assert_ne!(reed_spot["game_id"], json!(21));
    let grades: Vec<_> = objectives[0]["alternatives"].as_array().unwrap().iter()
        .map(|target| &target["item_id"]).collect();
    assert_eq!(json!(grades), spots["items"]["flutterfish"]);

    // The same NPC is the Fisherman trainer and gives both records.
    let trainers = read_json(&content_dir().join("job_trainers.json"));
    assert!(
        trainers["trainers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| { row["npc"] == json!(REED) && row["profile"] == json!(FISHERMAN_PROFILE) })
    );

    let npcs = read_json(&content_dir().join("npcs/stillwater_crossing.json"));
    let reed = npcs["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["npc_id"] == json!(REED))
        .expect("Reed is NPC content");
    assert_eq!(reed["name"], json!("Reed Stillwater"));
    assert_eq!(reed["zone_id"], json!(STILLWATER_ZONE));
    assert_eq!(reed["placement"], json!("legacy_data"), "a drawable spawn");
    assert!(reed["position"].as_array().is_some_and(|p| p.len() == 3));
    assert!(
        reed["roles"]
            .as_array()
            .unwrap()
            .contains(&json!("quest_giver"))
    );
    assert!(
        reed["quest_ids_given"]
            .as_array()
            .unwrap()
            .contains(&json!(LEARN_TO_FISH))
    );
    assert!(
        reed["quest_ids_given"]
            .as_array()
            .unwrap()
            .contains(&json!(TESTING_THE_WATERS))
    );
}

fn assert_objective_sources(objectives: &[Value]) {
    for objective in objectives {
        assert!(
            objective["source"]
                .as_array()
                .is_some_and(|source| !source.is_empty()),
            "objective {objective} has provenance"
        );
    }
}

fn assert_reward_shape(record: &Value, coins: u32, xp: u32) {
    let rewards = record["rewards"].as_array().unwrap();
    assert_eq!(rewards.len(), 1);
    assert_eq!(rewards[0]["coins"], json!(coins));
    assert_eq!(rewards[0]["items"], json!([]));
    assert_eq!(rewards[0]["job_xp"], json!({"137": xp}));
    assert!(
        rewards[0]["source"]
            .as_array()
            .is_some_and(|source| !source.is_empty())
    );
}

#[test]
fn two_independent_sessions_fish_the_same_spot() {
    let mut first = Rig::for_character(CHARACTER);
    let mut second = Rig::for_character(CHARACTER + 1);
    for rig in [&mut first, &mut second] {
        rig.learn_fisherman();
    }
    let first_coins = first.coins();
    let second_coins = second.coins();
    let first_xp = first.fisherman_xp();
    let second_xp = second.fisherman_xp();
    for rig in [&mut first, &mut second] {
        finish_learn_to_fish(rig);
        accept_testing_the_waters(rig);
    }

    // Both rounds are live at Reed's spot at the same time.
    let first_instance = start_round(&mut first);
    let second_instance = start_round(&mut second);
    cast_and_hook(&mut first);
    cast_and_hook(&mut second);
    assert!(
        first.fishing_items() == 0 && second.fishing_items() == 0,
        "no catch yet"
    );

    // The first player quits; the second still lands the same round.
    leave_round(&mut first, first_instance);
    assert_eq!(first.fishing_items(), 0);
    let caught = second.reel_landed(FISH_T0 + 20 + hook_ms());
    assert!(find(&caught.replies, &[138, 0, 14, 0]).is_some());
    assert_eq!(second.fishing_items(), 1);
    leave_round(&mut second, second_instance);
    assert_eq!(first.progress(TESTING_THE_WATERS).unwrap().counts, [0, 0]);
    check_catch(&second);
    assert_eq!(first.coins(), first_coins + 10);
    assert_eq!(second.coins(), second_coins + 10);
    assert_eq!(first.fisherman_xp(), first_xp + 25);
    assert_eq!(second.fisherman_xp(), second_xp + 35);
}
