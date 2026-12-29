//! L1208: an opening stage and a regional quest record can be the same client quest (one
//! title id: Fighting off the Pack 910007 = Fighting the Pack 3000009). Finishing the stage
//! settles the record so Cleetus and Pappy Farnum never offer it again; a save that finished
//! stages before this settles them at login. Built on the shipped content: `data/content`
//! (quest records) and `data/release/opening.json` (the stages the release ships).
use super::*;
use crate::opening::OpeningStage;
use crate::quest_engine::{QuestProgress, QuestState, QuestStatus};
#[path = "../../tests/common/content_copy.rs"]
mod content_copy;

fn shipped() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content")
}

fn release() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release")
}

/// The shipped opening with every stage before `stage_id` finished.
fn opening_through(stage_id: u32) -> OpeningEngine {
    let fresh = OpeningEngine::load(&release(), None).unwrap();
    let mut state = fresh.state().clone();
    for stage in fresh.stages().iter().filter(|s| s.id < stage_id) {
        let progress = state.stages.get_mut(&stage.id).unwrap();
        progress.accepted = true;
        progress.completed = true;
        progress.rewarded = true;
        progress.counts = stage.objectives.iter().map(|g| g.required).collect();
    }
    OpeningEngine::load(&release(), Some(state)).unwrap()
}

#[test]
fn showdown_returns_sheila_only_to_the_rescuer_before_bartle_pays_once() {
    use crate::startup_world::parse_add_npc;
    use std::collections::BTreeSet;
    const SHEILA: u64 = 100_000_002_088;
    const BARTLE: u64 = 9_000_000_021;
    const PRIOR: &str = "c658e1658d98ef49568a54276a52aef6f03c1a58a956337ccec54175faa33110";
    // The campaign needs the base encounter and ability files as well as the overlay.
    let content = std::env::temp_dir().join(format!("osfr-sheila-{}", std::process::id()));
    std::fs::create_dir(&content).unwrap();
    content_copy::copy_release(&content);
    let mut save = Gameplay::load(&content, None).unwrap().state();
    save.opening = Some(opening_through(910011).state().clone());
    let load = |state| Gameplay::load(&content, Some(state)).unwrap();
    let mut game = load(save);
    let at = CharacterState {
        guid: 1, zone_id: 0, rotation: [0., 0., 1.],
        position: game.npc_table().unwrap().actor_position(BARTLE).unwrap(),
    };
    let view = |game: &Gameplay| game.shared_npc_view(&at, &[], &BTreeSet::new()).unwrap().0;
    let talk = |game: &mut Gameplay| {
        let engine = game.opening_mut().unwrap();
        engine.set_location_without_events(at.zone_id, at.position).unwrap();
        let result = engine.on_interaction(BARTLE).unwrap();
        game.apply_opening(result, &mut Outcome::default()).unwrap();
    };
    let before = view(&game);
    assert!(before.contains(&BARTLE));
    assert!(!before.contains(&SHEILA));
    let balance = game.inventory.state().coins;
    talk(&mut game);
    assert!(game.opening().unwrap().state().stages[&910011].accepted);
    let other = game.clone();
    assert!(!view(&game).contains(&SHEILA));
    let revision = game.npc_visibility_revision();
    let kill = game.opening_mut().unwrap().on_event(OpeningEvent::Defeat { definition_id: 920002 }).unwrap();
    game.apply_opening(kill, &mut Outcome::default()).unwrap();
    assert_ne!(game.npc_visibility_revision(), revision);
    let (returned, packets) = game.shared_npc_view(&at, &[], &before).unwrap();
    assert!(returned.contains(&SHEILA) && !view(&other).contains(&SHEILA));
    let mut horses = packets.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap()).filter(|p| p.actor_id == SHEILA);
    let horse = horses.next().unwrap();
    assert!(horses.next().is_none());
    assert_eq!((horse.model_id, horse.texture_alias.as_str(), horse.tint_alias.as_str()),
               (2098, "palomino", "bubblegum"));
    assert_eq!(game.inventory.state().coins, balance);

    // Old clients may have logged out either side of the report. Do not top up a paid save.
    assert!(!game.opening_mut().unwrap().handle_command("turnin").changed);
    let mut pending = game.state();
    pending.opening.as_mut().unwrap().content_sha256 = PRIOR.into();
    let mut resumed = load(pending);
    assert!(view(&resumed).contains(&SHEILA));
    assert_eq!(resumed.inventory.state().coins, balance);
    let select = crate::encounter::SharedFieldAction::Select { target: BARTLE, choice: 1 }.request();
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(910011u32.to_le_bytes());
    let report = |game: &mut Gameplay, now| {
        game.opening_mut().unwrap().set_location_without_events(at.zone_id, at.position).unwrap();
        let out = game.handle_in_world(&select, &at, now).unwrap();
        let card = out.replies.iter().find(|p| p.starts_with(&[49, 0, 13, 0])).unwrap();
        assert_eq!(le::u64(card, 6), Some(BARTLE));
        assert_eq!(le::u32(card, 14), Some(910011));
        assert_eq!(le::u32(card, 18), Some(4420108));
        assert_eq!(game.inventory.state().coins, balance);
        assert!(!game.opening().unwrap().state().stages[&910011].rewarded);
    };
    report(&mut resumed, 100);
    resumed.handle_in_world(&[26, 0, 4, 0], &at, 200).unwrap();
    resumed.handle_in_world(&thanks, &at, 300).unwrap();
    report(&mut resumed, 400);
    let far = CharacterState { position: [0.; 3], ..at.clone() };
    let denied = resumed.handle_in_world(&thanks, &far, 500).unwrap();
    assert!(denied.replies.ends_with(&[END_DIALOG_26_4.to_vec(), npc::DISMISS_QUEST_26_29.to_vec()]));
    resumed.handle_in_world(&thanks, &at, 600).unwrap();
    report(&mut resumed, 700);
    resumed = load(resumed.state());
    resumed.handle_in_world(&thanks, &at, 800).unwrap();
    report(&mut resumed, 900);
    let mut wrong = thanks.clone();
    wrong[6..].copy_from_slice(&910016u32.to_le_bytes());
    resumed.handle_in_world(&wrong, &at, 1000).unwrap();
    assert_eq!(resumed.inventory.state().coins, balance);
    let settled = resumed.handle_in_world(&thanks, &at, 1100).unwrap();
    let receipt = |p: &[u8]| p.starts_with(&[50, 0, 1, 1]) && le::u32(p, 4) == Some(28);
    assert_eq!(settled.replies.iter().filter(|p| receipt(p)).count(), 1);
    let end = settled.replies.iter().position(|p| p == &END_DIALOG_26_4).unwrap();
    let offer = |out: &Outcome| {
        let i = out.replies.iter().position(|p| p.starts_with(&[49, 0, 1, 0])).unwrap();
        let card = npc_interaction::decode_quest_offer_49_1(&out.replies[i]).unwrap();
        assert_eq!((card.quest_id, card.intro_text_string_id, card.name_string_id), (910012, 4420113, 4420114));
        assert_eq!(card.trailing_dwords, [BARTLE as u32, (BARTLE >> 32) as u32]);
        i
    };
    let next = offer(&settled);
    assert!(end < next && settled.replies[..next].iter().any(|p| receipt(p)));
    assert!(!settled.replies.contains(&npc::DISMISS_QUEST_26_29.to_vec()));
    let replay = resumed.handle_in_world(&thanks, &at, 1200).unwrap();
    assert!(!replay.replies.iter().any(|p| receipt(p)));
    assert_eq!(resumed.inventory.state().coins, balance + 28);
    let mut answer = vec![49, 0, 2, 0, 0, 0];
    answer.extend(910012u32.to_le_bytes());
    answer.push(0);
    let declined = resumed.handle_in_world(&answer, &at, 1300).unwrap();
    assert!(declined.replies.contains(&npc::DISMISS_QUEST_26_29.to_vec()));
    *answer.last_mut().unwrap() = 1;
    resumed.handle_in_world(&answer, &at, 1400).unwrap();
    let mut paid = resumed.state();
    assert!(!paid.opening.as_ref().unwrap().stages[&910012].accepted);
    assert!(paid.opening.as_ref().unwrap().stages[&910011].rewarded);
    assert_ne!(paid.opening.as_ref().unwrap().content_sha256, PRIOR);
    let mut current = load(paid.clone());
    assert!(view(&current).contains(&SHEILA));
    current.opening_mut().unwrap().set_location_without_events(at.zone_id, at.position).unwrap();
    offer(&current.handle_in_world(&select, &at, 1500).unwrap());
    assert!(!current.opening().unwrap().state().stages[&910012].accepted);
    let accepted = current.handle_in_world(&answer, &at, 1600).unwrap();
    let add = accepted.replies.iter().position(|p| p.starts_with(&[49, 0, 3, 0])).unwrap();
    let dismiss = accepted.replies.iter().position(|p| p == &npc::DISMISS_QUEST_26_29).unwrap();
    assert!(add < dismiss);
    assert!(current.opening().unwrap().state().stages[&910012].accepted);
    current.handle_in_world(&answer, &at, 1700).unwrap();
    assert_eq!(current.inventory.state().coins, balance + 28);
    paid.opening.as_mut().unwrap().content_sha256 = PRIOR.into();
    paid.inventory.coins = balance + 25;
    let mut grandfathered = load(paid);
    assert!(view(&grandfathered).contains(&SHEILA));
    talk(&mut grandfathered);
    assert_eq!(grandfathered.inventory.state().coins, balance + 25);
    std::fs::remove_dir_all(content).unwrap();
}

#[test]
fn queen_report_preserves_pending_and_paid_saves_without_replaying_discovery() {
    const QUEEN: u64 = 9_500_000_519;
    const PREVIOUS: &str = "215bbb1a528d7d9d46eb6f4283d05e6ab0c2ed19e1459b7213bf9d8f5ba1af33";
    let content = std::env::temp_dir().join(format!("osfr-queen-{}", std::process::id()));
    std::fs::create_dir(&content).unwrap();
    content_copy::copy_release(&content);
    let load = |state| Gameplay::load(&content, Some(state)).unwrap();
    let mut pending = Gameplay::load(&content, None).unwrap().state();
    let mut story = opening_through(910012).state().clone();
    story.content_sha256 = PREVIOUS.into();
    story.discoveries.insert(4);
    let stage = story.stages.get_mut(&910012).unwrap();
    stage.accepted = true;
    stage.counts[0] = 1;
    pending.opening = Some(story);
    pending.inventory.coins = 1606;
    let mut game = load(pending);
    let at = CharacterState {
        guid: 1, zone_id: 0, rotation: [0., 0., 1.],
        position: game.npc_table().unwrap().actor_position(QUEEN).unwrap(),
    };
    let talk = crate::encounter::SharedFieldAction::Select { target: QUEEN, choice: 1 }.request();
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(910012u32.to_le_bytes());
    let approach = |g: &mut Gameplay| {
        let opening = g.opening_mut().unwrap();
        assert!(opening.on_position(at.zone_id, at.position).unwrap().rewards.is_empty());
        assert!(opening.state().discoveries.contains(&4));
        assert!(!opening.handle_command("turnin").changed);
    };
    approach(&mut game);
    game.handle_in_world(&talk, &at, 100).unwrap();
    game = load(game.state());
    approach(&mut game);
    game.handle_in_world(&thanks, &at, 200).unwrap(); // no active panel after login
    game.handle_in_world(&talk, &at, 300).unwrap();
    let away = CharacterState { position: [0.; 3], ..at.clone() };
    game.handle_in_world(&thanks, &away, 400).unwrap();
    game.handle_in_world(&thanks, &at, 500).unwrap();
    game.handle_in_world(&talk, &at, 600).unwrap();
    assert_eq!(game.inventory_state().coins, 1606);
    assert_eq!(game.opening().unwrap().state().stages[&910012].counts, [1, 0]);
    let out = game.handle_in_world(&thanks, &at, 700).unwrap();
    let receipt = out.replies.iter().position(|p| p.starts_with(&[50, 0, 1, 1]) && le::u32(p, 4) == Some(30)).unwrap();
    let offer = out.replies.iter().position(|p| p.starts_with(&[49, 0, 1, 0])).unwrap();
    assert!(receipt < offer);
    game.handle_in_world(&thanks, &at, 800).unwrap();
    assert_eq!(game.inventory_state().coins, 1636);
    let mut paid = game.state();
    assert_ne!(paid.opening.as_ref().unwrap().content_sha256, PREVIOUS);
    for expected in [1636, 1631] {
        if expected == 1631 {
            paid.opening.as_mut().unwrap().content_sha256 = PREVIOUS.into();
            paid.inventory.coins = expected;
        }
        let mut resumed = load(paid.clone());
        approach(&mut resumed);
        let next = resumed.handle_in_world(&talk, &at, 900).unwrap();
        let card = next.replies.iter().find_map(|p| npc_interaction::decode_quest_offer_49_1(p).ok()).unwrap();
        assert_eq!(card.quest_id, 910016);
        resumed.handle_in_world(&thanks, &at, 1000).unwrap();
        let stages = &resumed.opening().unwrap().state().stages;
        assert!(stages[&910012].rewarded && !stages[&910016].accepted);
        assert_eq!(resumed.inventory_state().coins, expected);
    }
    std::fs::remove_dir_all(content).unwrap();
}

#[test]
fn bartle_greets_each_player_for_their_own_rescue_without_reopening_the_reward() {
    use crate::encounter::SharedFieldAction;
    const BARTLE: u64 = 9_000_000_021;
    let content = std::env::temp_dir().join(format!("osfr-bartle-{}", std::process::id()));
    std::fs::create_dir(&content).unwrap();
    content_copy::copy_release(&content);
    let mut fresh = Gameplay::load_session(&content, None).unwrap();
    let mut save = fresh.state();
    let mut story = opening_through(910012).state().clone();
    story.stages.get_mut(&910012).unwrap().accepted = true;
    save.opening = Some(story);
    let mut paid = Gameplay::load_session(&content, Some(save)).unwrap();
    for (game, line) in [(&mut paid, 4420108), (&mut fresh, 4420092)] {
        game.bind_npc_quest_catalogue(&content, 1).unwrap();
        let at = CharacterState {
            guid: 1, zone_id: 0, rotation: [0., 0., 1.],
            position: game.npc_table().unwrap().actor_position(BARTLE).unwrap(),
        };
        game.update_npc_visibility(&at).unwrap();
        let coins = game.inventory_state().coins;
        let click = SharedFieldAction::Interact { target: BARTLE, flag: 0 }.request();
        let talk = SharedFieldAction::Select { target: BARTLE, choice: 1 }.request();
        game.handle_in_world(&click, &at, 100).unwrap();
        let out = game.handle_in_world(&talk, &at, 200).unwrap();
        let bubble = out.replies.iter().find_map(|p| npc_interaction::decode_dialogue_26_3(p).ok()).unwrap();
        assert_eq!(bubble.initial_dwords[0], line);
        assert!(!out.replies.iter().any(|p| matches!(p.as_slice(), [49, 0, 1 | 13, ..] | [50, 0, 1, ..])));
        assert_eq!(game.inventory_state().coins, coins);
    }
    std::fs::remove_dir_all(content).unwrap();
}
/// Every shipped quest record id whose client title is `title_id` (read from the data).
fn records_titled(title_id: u32) -> Vec<u32> {
    let mut ids = Vec::new();
    for entry in std::fs::read_dir(shipped().join("quests")).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let file: serde_json::Value = serde_json::from_str(&text).unwrap();
        let records = file["records"].as_array().into_iter().flatten();
        ids.extend(
            records
                .filter(|r| r["title_string_id"].as_u64() == Some(u64::from(title_id)))
                .filter_map(|r| r["id"].as_u64().and_then(|id| u32::try_from(id).ok())),
        );
    }
    ids
}

fn game_with(opening: OpeningEngine, saved: Option<QuestState>) -> Gameplay {
    let mut game = Gameplay::load(&shipped(), None).unwrap();
    game.opening = Some(opening);
    game.saved_npc_quests = saved;
    game.bind_npc_quest_catalogue(&shipped(), 1).unwrap();
    game
}

fn status(game: &Gameplay, quest_id: u32) -> Option<QuestStatus> {
    let engine = game.npc_quests.as_ref().unwrap();
    engine.progress(quest_id).map(|p| p.status.clone())
}

/// The first shipped stage that has an enabled regional twin, and that twin.
fn first_twinned_stage(game: &Gameplay) -> (OpeningStage, u32) {
    let engine = game.npc_quests.as_ref().unwrap();
    let opening = OpeningEngine::load(&release(), None).unwrap();
    (opening.stages().iter())
        .find_map(|stage| {
            let mut twins = records_titled(stage.title_id).into_iter();
            let twin = twins.find(|id| engine.is_enabled(*id))?;
            Some((stage.clone(), twin))
        })
        .expect("the shipped opening has a stage with an enabled regional twin")
}

#[test]
fn a_finished_stage_settles_its_regional_twin_once_without_paying() {
    let mut game = game_with(OpeningEngine::load(&release(), None).unwrap(), None);
    let (stage, twin) = first_twinned_stage(&game);
    assert_eq!(status(&game, twin), None, "a fresh character has not met the twin");
    // The stage's goals are met; the Talk to its turn-in guide completes it.
    let mut opening = opening_through(stage.id);
    let mut state = opening.state().clone();
    let progress = state.stages.get_mut(&stage.id).unwrap();
    progress.accepted = true;
    progress.counts = stage.objectives.iter().map(|g| g.required).collect();
    opening = OpeningEngine::load(&release(), Some(state)).unwrap();
    let guide = (opening.actors().iter()).find(|a| a.guid == stage.turnin_guid).unwrap();
    opening.set_location_without_events(guide.zone_id, guide.position).unwrap();
    let result = opening.on_event(OpeningEvent::Talk { actor_id: stage.turnin_guid }).unwrap();
    assert_eq!(result.completed_title_ids, [stage.title_id], "{:?}", result.messages);
    // Only the settle part of the outcome: the stage's own reward is not under test here.
    let completed_title_ids = result.completed_title_ids;
    let settle = OpeningOutcome { completed_title_ids, ..Default::default() };
    let mut out = Outcome::default();
    game.apply_opening(settle.clone(), &mut out).unwrap();
    assert!(out.changed);
    assert_eq!(status(&game, twin), Some(QuestStatus::Completed));
    assert!(out.replies.is_empty(), "the twin pays and says nothing; the stage paid");
    // The settled record is a valid completion: a reload of the saved state accepts it.
    let fresh = OpeningEngine::load(&release(), None).unwrap();
    let reloaded = game_with(fresh, game.npc_quest_state());
    assert_eq!(status(&reloaded, twin), Some(QuestStatus::Completed));
    // A second report changes nothing.
    let mut again = Outcome::default();
    game.apply_opening(settle, &mut again).unwrap();
    assert!(!again.changed);
}

#[test]
fn a_save_that_finished_the_opening_settles_every_enabled_twin_at_login() {
    let game = game_with(opening_through(u32::MAX), None);
    let engine = game.npc_quests.as_ref().unwrap();
    let opening = OpeningEngine::load(&release(), None).unwrap();
    let mut settled = 0;
    for stage in opening.stages() {
        for id in records_titled(stage.title_id) {
            if engine.is_enabled(id) {
                let done = Some(QuestStatus::Completed);
                assert_eq!(status(&game, id), done, "{id} twins {}", stage.id);
                settled += 1;
            } else {
                assert_eq!(status(&game, id), None, "disabled twin {id} stays untouched");
            }
        }
    }
    assert!(settled > 0, "the shipped content has enabled twins");
    let completed = (engine.state().quests.values())
        .filter(|p| p.status == QuestStatus::Completed)
        .count();
    assert_eq!(completed, settled, "only twins were settled");
}

#[test]
fn a_twin_the_player_already_took_stays_in_the_journal() {
    let probe = game_with(OpeningEngine::load(&release(), None).unwrap(), None);
    let (stage, twin) = first_twinned_stage(&probe);
    // The record's goal count, from the copy a finished stage settles.
    let settled = game_with(opening_through(stage.id + 1), None);
    let goals = settled.npc_quests.as_ref().unwrap().progress(twin).unwrap().counts.len();
    let mut quests = BTreeMap::new();
    let active = QuestProgress { status: QuestStatus::Active, counts: vec![0; goals] };
    quests.insert(twin, active.clone());
    let saved = QuestState {
        version: 1,
        character_id: 1,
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
    };
    let game = game_with(opening_through(stage.id + 1), Some(saved));
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(twin), Some(&active));
}

#[test]
fn southern_wilds_requires_real_training_then_resumes_three_distinct_crates_and_pays_each_report_once() {
    use crate::opening::JOB_CENTER;
    use crate::quest_engine::QuestEvent::*;
    const CAPTAIN: u64 = 9_500_000_565;
    const LARKSPUR: u64 = 9_500_000_532;
    const STRANGER: u64 = 100_000_060_037;
    const JOJO: u64 = 9_500_000_312;
    const CARGO: &str = "quest-caravan-cargo-q3000066";
    const GLUGMORT: u64 = 9_000_000_334;
    let before = game_with(opening_through(JOB_CENTER), None);
    assert!(!before.npc_quests.unwrap().can_offer(3_000_064, CAPTAIN));
    let game = game_with(opening_through(JOB_CENTER + 1), None);
    let mut bag = RewardState::new(Inventory::load(&release(), None).unwrap(), game.reward_profiles(), 500);
    let mut engine = game.npc_quests.unwrap();
    let reports = [2, 44, 98, 52, 98, 258, 58, 152, 58, 118, 324, 122, 52, 112, 104, 424, 104, 24, 41, 25, 60, 25, 80, 100];
    for (i, coins) in reports.into_iter().enumerate() {
        let id = 3_000_064 + i as u32;
        let giver = match id {
            3_000_064 => CAPTAIN,
            3_000_065..=3_000_070 => LARKSPUR,
            3_000_082..=3_000_085 | 3_000_087 => 9_500_000_424,
            3_000_086 => 9_500_000_405,
            3_000_077.. => JOJO,
            _ => GLUGMORT,
        };
        let report = match id {
            3_000_081..=3_000_084 | 3_000_086 => 9_500_000_424,
            3_000_085 => 9_500_000_405,
            3_000_087 => CAPTAIN,
            3_000_076.. => JOJO,
            3_000_070.. => GLUGMORT,
            _ => LARKSPUR,
        };
        assert!(engine.offer(id, giver).changed, "offer {id}");
        assert!(engine.accept(id).changed, "accept {id}");
        let kill = |actor_kind_id, count| KillActorKind { actor_kind_id, count };
        match id {
            3_000_065 => {
                engine.on_event(kill(944712, 9)).unwrap();
                assert_eq!(engine.progress(id).unwrap().counts, [0, 0]);
                engine.on_event(kill(944711, 9)).unwrap();
            }
            3_000_066 => {
                assert!(!engine.claim_pickup(CARGO, 100883));
                engine.on_event(VisitPosition { zone_id: 0, position: [-1581.3, -29.86475, 121.7] }).unwrap();
                engine.on_event(TalkToNpc { npc_id: STRANGER }).unwrap();
                assert!(!engine.wants_node(CARGO));
                engine.on_event(DialogueFinished { quest_id: id, objective_id: 2, npc_id: STRANGER }).unwrap();
                for actor in 100883..=100885 {
                    assert!(engine.claim_pickup(CARGO, actor));
                    engine.on_event(CollectNode { node_type: CARGO.into() }).unwrap();
                    if actor == 100883 {
                        let saved = serde_json::from_slice(&serde_json::to_vec(engine.state()).unwrap()).unwrap();
                        engine = game_with(opening_through(JOB_CENTER + 1), Some(saved)).npc_quests.unwrap();
                        assert!(!engine.claim_pickup(CARGO, actor), "cannot reuse one crate on login");
                    }
                }
                assert_eq!(engine.progress(id).unwrap().counts, [1, 1, 3, 0]);
            }
            3_000_067 => {
                let spray = |target| UseAbility { ability_id: 441989, target_actor_kind_id: Some(target) };
                assert!(engine.needs_bixie_spray());
                for _ in 0..5 { engine.on_event(spray(944712)).unwrap(); }
                engine.on_event(spray(944713)).unwrap();
                assert_eq!(engine.progress(id).unwrap().counts, [0, 5, 0]);
                assert!(engine.needs_bixie_spray());
                for _ in 0..5 { engine.on_event(spray(944711)).unwrap(); }
                assert!(!engine.needs_bixie_spray());
            }
            3_000_068 => {
                engine.on_event(kill(944714, 1)).unwrap();
                assert_eq!(engine.progress(id).unwrap().counts, [0, 1, 0]);
                engine.on_event(kill(944713, 4)).unwrap();
            }
            3_000_069 => {
                engine.on_event(EnterFight { fight_id: 13003 }).unwrap();
                engine.on_event(CompleteDungeon { encounter_id: 13003 }).unwrap();
                assert_eq!(engine.progress(id).unwrap().counts, [0, 0, 0]);
                engine.on_event(FightGoal { fight_id: 13003, goal: "queen_rescued".into(), done: 1, of: 1 }).unwrap();
                engine.on_event(CompleteDungeon { encounter_id: 13003 }).unwrap();
            }
            3_000_071 => {
                // Route in the reverse of the filmed order; the report stays locked
                // until both scouts answered, and cannot be satisfied by a repeat.
                for scout in [100_000_060_040, 100_000_060_040] {
                    engine.on_event(TalkToNpc { npc_id: scout }).unwrap();
                    engine.on_event(TalkToNpc { npc_id: GLUGMORT }).unwrap();
                    assert_eq!(engine.progress(id).unwrap().counts, [0, 1, 0]);
                    assert!(engine.state().pending_turnin.is_none());
                }
                engine.on_event(TalkToNpc { npc_id: 100_000_060_039 }).unwrap();
            }
            3_000_072 => {
                engine.on_event(kill(3460, 8)).unwrap(); // other Bandit Patrolman encounters
                engine.on_event(kill(944715, 7)).unwrap();
                assert_eq!(engine.progress(id).unwrap().counts, [7, 0]);
                engine.on_event(kill(944715, 1)).unwrap();
            }
            3_000_073 => {
                const NOTE: &str = "quest-scouting-note-q3000073";
                for site in 100886..=100889 {
                    assert!(engine.claim_pickup(NOTE, site));
                    engine.on_event(CollectNode { node_type: NOTE.into() }).unwrap();
                    assert!(!engine.claim_pickup(NOTE, site));
                }
                assert_eq!(engine.progress(id).unwrap().counts, [4, 0]);
            }
            3_000_074 | 3_000_079 => {
                use crate::encounter::{KillFact, Rank};
                let (kind, room, zone) = if id == 3_000_074 { (1300219, 12360, 1201) } else { (930047, 14001, 1235) };
                let boss = |kind, fight| Kill { fact: KillFact {
                    kind, guid: 1, rank: Rank::Elite, tags: Vec::new(), zone, area: None,
                    fight, solo: false, job: 35, ability: None, item: None,
                }};
                engine.on_event(EnterFight { fight_id: room }).unwrap();
                engine.on_event(boss(kind, None)).unwrap();
                engine.on_event(boss(kind, Some(13003))).unwrap();
                engine.on_event(boss(1300220, Some(room))).unwrap();
                assert_eq!(engine.progress(id).unwrap().counts, [0, 0]);
                engine.on_event(boss(kind, Some(room))).unwrap();
                assert_eq!(engine.progress(id).unwrap().counts, [1, 0]);
            }
            3_000_075 => {
                for other in [944718, 950013, 1300219] { engine.on_event(kill(other, 1)).unwrap(); }
                assert_eq!(engine.progress(id).unwrap().counts, [0, 0]);
                engine.on_event(kill(930043, 1)).unwrap();
            }
            3_000_076 => {
                for npc_id in [JOJO, 9_500_000_295, 9_500_000_318] {
                    engine.on_event(TalkToNpc { npc_id }).unwrap();
                }
                assert_eq!(engine.progress(id).unwrap().counts, [0, 0, 0, 0]);
                for (objective_id, npc_id) in [(1, 9_500_000_294), (2, 9_500_000_318), (3, 9_500_000_295)] {
                    engine.on_event(DialogueFinished { quest_id: id, objective_id, npc_id }).unwrap();
                }
                assert_eq!(engine.progress(id).unwrap().counts, [1, 1, 1, 0]);
            }
            3_000_077 => {
                engine.on_event(kill(944721, 9)).unwrap();
                engine.on_event(kill(944722, 4)).unwrap();
                assert_eq!(engine.progress(id).unwrap().counts, [9, 0]);
                engine.on_event(kill(944721, 2)).unwrap();
            }
            3_000_078 => {
                const SCRAP: &str = "quest-obstacle-course-q3000078";
                for site in (100894..=100898).rev() {
                    assert!(engine.claim_pickup(SCRAP, site));
                    engine.on_event(CollectNode { node_type: SCRAP.into() }).unwrap();
                    assert!(!engine.claim_pickup(SCRAP, site));
                }
            }
            3_000_080 => {
                engine.on_event(kill(944722, 4)).unwrap();
                engine.on_event(kill(944724, 1)).unwrap();
                engine.on_event(TalkToNpc { npc_id: JOJO }).unwrap();
                assert_eq!(engine.progress(id).unwrap().counts, [0, 1, 0]);
                engine.on_event(kill(944723, 4)).unwrap();
            }
            3_000_082 => {
                engine.on_event(VisitPosition { zone_id: 0, position: [-917.7, -37.3, -680.38] }).unwrap();
            }
            3_000_083 => {
                engine.on_event(kill(944726, 6)).unwrap();
                engine.on_event(kill(944725, 5)).unwrap();
                engine.on_event(TalkToNpc { npc_id: report }).unwrap();
                assert_eq!(engine.progress(id).unwrap().counts, [5, 0]);
                engine.on_event(kill(944725, 1)).unwrap();
            }
            3_000_084 => {
                use crate::encounter::{KillFact, Rank};
                let den = |kind, fight| Kill { fact: KillFact {
                    kind, guid: 1, rank: Rank::Normal, tags: Vec::new(), zone: 1205, area: None,
                    fight: Some(fight), solo: true, job: 35, ability: None, item: None,
                }};
                engine.on_event(den(1301618, 13016)).unwrap();
                engine.on_event(den(1301619, 13003)).unwrap();
                engine.on_event(CompleteDungeon { encounter_id: 13016 }).unwrap();
                assert_eq!(engine.progress(id).unwrap().counts, [0; 4]);
                for kind in [1301619, 1301614, 1301613] { engine.on_event(den(kind, 13016)).unwrap(); }
            }
            3_000_085 => {
                engine.on_event(DialogueFinished { quest_id: id, objective_id: 1, npc_id: report }).unwrap();
                for _ in 0..3 {
                    engine.on_event(CollectNode { node_type: "quest-mysterious-artifact-q3000085".into() }).unwrap();
                }
            }
            3_000_086 => {
                engine.on_event(VisitPosition { zone_id: 0, position: [-808., -48.7685, -708.] }).unwrap();
                engine.on_event(Kill { fact: crate::encounter::KillFact {
                    guid: 9_500_000_508, kind: 930014, rank: crate::encounter::Rank::Normal,
                    tags: Vec::new(), zone: 0, area: None, fight: None, solo: true,
                    job: 35, ability: None, item: None,
                }}).unwrap();
            }
            _ => {}
        }
        engine.on_event(TalkToNpc { npc_id: report }).unwrap();
        if engine.state().pending_turnin.is_none() {
            assert!(engine.begin_named_target_turnin(id, report).changed, "report {id}");
        }
        let (paid, next) = engine.finish_turnin(id, &bag).unwrap();
        assert_eq!(paid.denial, None, "reward {id}");
        assert_eq!(paid.rewards[0].coins, coins);
        assert_eq!(engine.progress(id).unwrap().status, QuestStatus::Completed);
        bag = next;
        assert!(!engine.finish_turnin(id, &bag).unwrap().0.changed);
        assert!(!engine.can_offer(id, giver));
    }
    assert_eq!(bag.inventory.state().items.iter().filter(|i| (911317..=911322).contains(&i.definition_id))
        .map(|i| i.count).sum::<u32>(), 1, "one pair across the whole Wilds book");
    assert_eq!(bag.inventory.state().items.iter().filter(|i| i.definition_id == 911314)
        .map(|i| i.count).sum::<u32>(), 3);
    assert_eq!(bag.inventory.state().items.iter().filter(|i| i.definition_id == 911315)
        .map(|i| i.count).sum::<u32>(), 3);
    assert_eq!(bag.inventory.state().items.iter().filter(|i| i.definition_id == 911316)
        .map(|i| i.count).sum::<u32>(), 3);
}
