use osfr_tools::opening::{
    JOB_CENTER, JobCenterDialogue, OpeningEngine, OpeningEvent, OpeningProgress, OpeningState,
    OpeningTrigger,
};
use osfr_tools::opening_journal::OpeningJournal;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Reference {
    directory: PathBuf,
    content: Value,
}

impl Reference {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!(
            "osfr-opening-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        let actor = |guid, position, action: Value, profile: Value| json!({"guid":guid,"definition_id":20,"name_id":0,"name":"Synthetic guide","model_id":1,"model_file_name":"synthetic.adr","zone_id":5,"position":position,"heading":0.0,"interaction_radius":12.0,"kind":"guide","action":action,"required_profile":profile,"provenance":"synthetic"});
        let goal = |id, required, trigger: Value| json!({"id":id,"name_id":0,"description_id":0,"description":"Synthetic objective","required":required,"trigger":trigger,"recovery":"synthetic"});
        let content = json!({"schema_version":1,"scope":"synthetic","reconstruction_notice":"synthetic fixture","initial_profiles":[1,43],
          "actors":[actor(1,[0.0,0.0,0.0],Value::Null,Value::Null),actor(2,[5.0,0.0,0.0],json!({"kind":"gather","resource_id":7}),json!(45)),actor(3,[20.0,0.0,0.0],Value::Null,Value::Null),actor(4,[2.0,0.0,0.0],json!({"kind":"craft","recipe_id":9}),json!(45))],
          "discoveries":[{"id":1,"name_id":0,"name":"Synthetic location","zone_id":5,"position":[0.0,0.0,0.0],"radius":1.0,"reward":{"stage_id":99,"coins":5,"items":[]},"provenance":"synthetic"}],
          "stages":[
           {"id":10,"original_quest_id":null,"title_id":0,"description_id":0,"title":"Synthetic preparation","description":"Synthetic sequence","giver_guid":1,"turnin_guid":1,"ordered":true,
            "objectives":[goal(100,1,json!({"kind":"class_selected","profile_id":45})),goal(101,2,json!({"kind":"gather","resource_id":7})),goal(102,1,json!({"kind":"craft","recipe_id":9})),goal(103,1,json!({"kind":"cosmetic_equipped","definition_id":44})),goal(104,2,json!({"kind":"defeat","definition_id":9})),goal(105,1,json!({"kind":"visit","zone_id":5,"position":[20.0,0.0,0.0],"radius":2.0}))],
            "reward":{"stage_id":10,"coins":25,"items":[[44,1]]},"unlock_profiles":[45],"provenance":"synthetic"},
           {"id":11,"original_quest_id":null,"title_id":0,"description_id":0,"title":"Synthetic dungeon","description":"Synthetic ending","giver_guid":3,"turnin_guid":3,"ordered":true,"objectives":[goal(110,1,json!({"kind":"dungeon_completed","encounter_id":411})),goal(111,1,json!({"kind":"talk","actor_guid":3}))],"reward":{"stage_id":11,"coins":10,"items":[]},"unlock_profiles":[],"provenance":"synthetic"}],"provenance":{}});
        let value = Self { directory, content };
        value.write();
        value
    }
    fn write(&self) {
        fs::write(
            self.directory.join("opening.json"),
            serde_json::to_vec(&self.content).unwrap(),
        )
        .unwrap();
    }
    fn engine(&self) -> OpeningEngine {
        OpeningEngine::load(&self.directory, None).unwrap()
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        if self.directory.parent() == Some(std::env::temp_dir().as_path()) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }
}

fn accept(engine: &mut OpeningEngine) {
    engine.on_position(5, [0.0, 0.0, 0.0]).unwrap();
    let accepted = engine.on_interaction(1).unwrap();
    assert_eq!(accepted.unlock_profiles, vec![45]);
    assert!(accepted.rewards.is_empty());
}

#[test]
fn ordered_progress_survives_reload_and_turnin_rewards_only_once() {
    let reference = Reference::new();
    let mut engine = reference.engine();
    assert!(
        !engine
            .on_event(OpeningEvent::Defeat { definition_id: 9 })
            .unwrap()
            .changed
    );
    accept(&mut engine);
    assert!(
        !engine
            .on_event(OpeningEvent::Gather {
                resource_id: 7,
                quantity: 2
            })
            .unwrap()
            .changed
    );
    engine
        .on_event(OpeningEvent::ClassSelected { profile_id: 45 })
        .unwrap();
    engine.on_interaction(2).unwrap();
    let state: OpeningState =
        serde_json::from_slice(&serde_json::to_vec(engine.state()).unwrap()).unwrap();
    let mut engine = OpeningEngine::load(&reference.directory, Some(state)).unwrap();
    assert!(!engine.on_interaction(1).unwrap().changed);
    engine.on_position(5, [0.0, 0.0, 0.0]).unwrap();
    engine
        .on_event(OpeningEvent::ClassSelected { profile_id: 45 })
        .unwrap();
    engine.on_interaction(2).unwrap();
    engine.on_interaction(4).unwrap();
    engine
        .on_event(OpeningEvent::CosmeticEquipped { definition_id: 44 })
        .unwrap();
    engine
        .on_event(OpeningEvent::Defeat { definition_id: 9 })
        .unwrap();
    engine
        .on_event(OpeningEvent::Defeat { definition_id: 9 })
        .unwrap();
    engine.on_position(5, [20.0, 0.0, 0.0]).unwrap();
    assert!(!engine.handle_command("opening turnin").changed);
    engine.on_position(5, [0.0, 0.0, 0.0]).unwrap();
    let result = engine.on_interaction(1).unwrap();
    assert_eq!(result.rewards.len(), 1);
    assert_eq!(result.rewards[0].coins, 25);
    assert_eq!(result.rewards[0].items, vec![(44, 1)]);
    assert_eq!(engine.active_stage().unwrap().id, 11);
    let state = engine.state().clone();
    let mut engine = OpeningEngine::load(&reference.directory, Some(state)).unwrap();
    engine.on_position(5, [0.0, 0.0, 0.0]).unwrap();
    assert!(engine.on_interaction(1).unwrap().rewards.is_empty());
    engine.on_position(5, [20.0, 0.0, 0.0]).unwrap();
    engine.on_interaction(3).unwrap();
    assert!(
        !engine
            .on_event(OpeningEvent::DungeonCompleted { encounter_id: 412 })
            .unwrap()
            .changed
    );
    engine
        .on_event(OpeningEvent::DungeonCompleted { encounter_id: 411 })
        .unwrap();
    let result = engine.on_interaction(3).unwrap();
    assert_eq!(result.rewards[0].coins, 10);
    assert!(result.completed_opening);
    assert!(engine.complete());
    assert!(engine.on_interaction(3).unwrap().rewards.is_empty());
}

#[test]
fn only_unordered_checkpoints_can_credit_a_goal_past_a_partial_count() {
    let mut reference = Reference::new();
    for ordered in [true, false] {
        reference.content["stages"][0]["ordered"] = json!(ordered);
        reference.write();
        let mut engine = reference.engine();
        accept(&mut engine);
        engine
            .on_event(OpeningEvent::ClassSelected { profile_id: 45 })
            .unwrap();
        engine.on_interaction(2).unwrap();
        let mut state = engine.state().clone();
        state.stages.get_mut(&10).unwrap().counts[2] = 1;
        let resumed = OpeningEngine::load(&reference.directory, Some(state));
        if ordered {
            assert_eq!(resumed.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        } else {
            assert_eq!(resumed.unwrap().state().stages[&10].counts, [1, 1, 1, 0, 0, 0]);
        }
    }
}

fn release() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release")
}

fn through(last: u32) -> OpeningState {
    let opening = OpeningEngine::load(&release(), None).unwrap();
    let mut save = opening.state().clone();
    for stage in opening.stages().iter().take_while(|stage| stage.id <= last) {
        let p = save.stages.get_mut(&stage.id).unwrap();
        p.accepted = true;
        p.counts = stage.objectives.iter().map(|g| g.required).collect();
        p.completed = true;
        p.rewarded = true;
    }
    save
}

fn split_save() -> OpeningState {
    let mut save = through(910015);
    save.content_sha256 =
        "c1f5ed3b124bdc35a5b51f56cbe596f83c88efa577242495b02b0421832a4470".into();
    save.discoveries.insert(2);
    save.stages.get_mut(&JOB_CENTER).unwrap().counts.truncate(4);
    save.stages.insert(910017, OpeningProgress {
        accepted: false, counts: vec![0; 5], completed: false, rewarded: false,
    });
    save
}

#[test]
fn split_job_center_only_inherits_proven_actions_or_a_finished_epilogue() {
    let original = split_save();
    for (talks, paid, jobs, finished) in [
        (0, false, None, false), (2, false, None, false), (4, false, None, false),
        (4, true, None, false), (4, true, Some(0), false), (4, true, Some(1), false),
        (4, true, Some(5), false), (4, true, Some(5), true),
    ] {
        let mut save = original.clone();
        let job = save.stages.get_mut(&JOB_CENTER).unwrap();
        job.accepted = talks > 0;
        job.counts[..talks].fill(1);
        job.completed = paid;
        job.rewarded = paid;
        let tail = save.stages.get_mut(&910017).unwrap();
        tail.accepted = jobs.is_some();
        tail.counts[..jobs.unwrap_or(0)].fill(1);
        tail.completed = finished;
        tail.rewarded = finished;

        let migrated = OpeningEngine::load(&release(), Some(save.clone())).unwrap();
        assert_eq!(migrated.state().discoveries, save.discoveries);
        assert!(!migrated.state().stages.contains_key(&910017));
        for (id, old) in save.stages.range(..JOB_CENTER) {
            assert_eq!(&migrated.state().stages[id], old);
        }
        let p = &migrated.state().stages[&JOB_CENTER];
        assert_eq!(p.accepted, talks > 0);
        assert_eq!(&p.counts[..4], &save.stages[&JOB_CENTER].counts);
        assert_eq!(p.counts[4], u32::from(jobs.unwrap_or(0) > 0));
        assert_eq!(&p.counts[5..], &[u32::from(finished); 2]);
        assert_eq!((p.completed, p.rewarded), (finished, finished));
        assert_eq!(migrated.job_center_complete(), finished);
        let reloaded = OpeningEngine::load(&release(), Some(migrated.state().clone())).unwrap();
        assert_eq!(reloaded.state(), migrated.state());
        assert!(reloaded.initialization(false).rewards.is_empty());
    }
}

#[test]
fn split_migration_refuses_unknown_releases_and_impossible_old_prefixes() {
    let mut old = split_save();
    let job = old.stages.get_mut(&JOB_CENTER).unwrap();
    job.accepted = true;
    job.counts.fill(1);
    job.completed = true;
    job.rewarded = true;
    old.stages.get_mut(&910017).unwrap().accepted = true;
    let reject = |change: fn(&mut OpeningState)| {
        let mut broken = old.clone();
        change(&mut broken);
        assert_eq!(OpeningEngine::load(&release(), Some(broken)).unwrap_err().kind(),
                   std::io::ErrorKind::InvalidData);
    };
    reject(|s| s.version = 2);
    reject(|s| s.content_sha256.push('0'));
    reject(|s| { s.discoveries.insert(999); });
    reject(|s| { s.stages.remove(&910017); });
    reject(|s| { s.stages.get_mut(&JOB_CENTER).unwrap().counts.pop(); });
    reject(|s| s.stages.get_mut(&910017).unwrap().counts.push(0));
    reject(|s| s.stages.get_mut(&910017).unwrap().counts[0] = 2);
    reject(|s| s.stages.get_mut(&910017).unwrap().counts[1] = 1);
    reject(|s| s.stages.get_mut(&910017).unwrap().rewarded = true);
    reject(|s| s.stages.get_mut(&JOB_CENTER).unwrap().rewarded = false);
    reject(|s| {
        // The same unfinished farm bonus would be legal only after migration.
        let p = s.stages.get_mut(&910015).unwrap();
        p.completed = false;
        p.rewarded = false;
    });
    reject(|s| {
        let p = s.stages.get_mut(&JOB_CENTER).unwrap();
        p.completed = false;
        p.rewarded = false;
    });
    let other = Reference::new();
    let mut edited = fs::read(release().join("opening.json")).unwrap();
    edited.push(b' ');
    fs::write(other.directory.join("opening.json"), edited).unwrap();
    assert!(OpeningEngine::load(&other.directory, Some(old)).is_err());
    let mut prior = through(910010);
    prior.content_sha256 = "c658e1658d98ef49568a54276a52aef6f03c1a58a956337ccec54175faa33110".into();
    assert!(OpeningEngine::load(&other.directory, Some(prior.clone())).is_err());
    prior.stages.get_mut(&910011).unwrap().counts[0] = 1;
    assert!(OpeningEngine::load(&release(), Some(prior)).is_err(), "unaccepted rescue");
}

fn speak(opening: &mut OpeningEngine, guid: u64) -> osfr_tools::opening::OpeningOutcome {
    let actor = opening.actors().iter().find(|a| a.guid == guid).unwrap();
    opening.set_location_without_events(actor.zone_id, actor.position).unwrap();
    opening.on_interaction(guid).unwrap()
}

#[test]
fn queen_to_sunspark_is_one_journal_entry_with_hide_then_a_distinct_turn_in() {
    let mut opening = OpeningEngine::load(&release(), Some(through(910012))).unwrap();
    let journal = OpeningJournal::load(&release()).unwrap();
    let stage = opening.active_stage().unwrap();
    assert_eq!(stage.id, JOB_CENTER);
    let (queen, captain) = (stage.giver_guid, stage.turnin_guid);
    assert_eq!(opening.job_center_dialogue(queen), Some(JobCenterDialogue::Offer));
    assert!(opening.wants_actor(queen));
    let before = opening.journal_entries();
    let accepted = speak(&mut opening, queen);
    assert!(accepted.changed && accepted.unlock_profiles.is_empty() && accepted.rewards.is_empty());
    let add = journal.updates(&before, &opening.journal_entries()).unwrap();
    assert_eq!(add.len(), 1);
    assert_eq!(&add[0][..6], &[49, 0, 3, 0, 0, 0]);
    assert_eq!(&add[0][6..10], &JOB_CENTER.to_le_bytes());
    let hide = OpeningEvent::AbilityUsed { ability_id: 442283 };
    assert!(!speak(&mut opening, captain).changed);
    assert!(!opening.on_event(hide).unwrap().changed);
    const LINES: [&[u32]; 4] = [
        &[5100564, 5100566], &[5100568, 5100574], &[5100576, 5100578], &[5100617],
    ];
    for (index, lines) in LINES.into_iter().enumerate() {
        let OpeningTrigger::Talk { actor_guid } = opening.objectives()[index].trigger else {
            panic!("expected a Job Center conversation");
        };
        assert_eq!(opening.job_center_dialogue(actor_guid), Some(JobCenterDialogue::Talk(lines)));
        assert!(speak(&mut opening, actor_guid).changed);
    }
    assert!(!opening.sync_profile(1).unwrap().changed);
    assert!(!opening.on_event(hide).unwrap().changed);
    assert!(opening.on_event(OpeningEvent::ClassSelected { profile_id: 1 }).unwrap().changed);
    assert!(!opening.on_event(OpeningEvent::AbilityUsed { ability_id: 5100613 }).unwrap().changed);
    assert!(!speak(&mut opening, captain).changed);
    let mut opening = OpeningEngine::load(&release(), Some(opening.state().clone())).unwrap();
    opening.sync_profile(45).unwrap();
    assert!(!opening.on_event(hide).unwrap().changed);
    opening.sync_profile(1).unwrap();
    assert!(opening.on_event(hide).unwrap().changed);
    assert!(!opening.on_event(hide).unwrap().changed);
    assert_eq!(opening.job_center_dialogue(captain), Some(JobCenterDialogue::Talk(&[5100619])));
    let before = opening.journal_entries();
    let second = speak(&mut opening, captain);
    assert!(second.changed && second.completed_title_ids.is_empty() && second.rewards.is_empty());
    assert!(second.messages.is_empty(), "the native goal update already supplies the count");
    let pending = opening.journal_entries();
    let updates = journal.updates(&before, &pending).unwrap();
    assert_eq!(updates.iter().map(|p| p[2]).collect::<Vec<_>>(), [9, 10]);
    assert_eq!(&updates[1][10..14], &91001607_u32.to_le_bytes());
    assert_eq!(opening.state().stages[&JOB_CENTER].counts, [1; 7]);
    assert!(!opening.job_center_complete());
    let mut opening = OpeningEngine::load(&release(), Some(opening.state().clone())).unwrap();
    assert_eq!(opening.job_center_dialogue(captain), Some(JobCenterDialogue::TurnIn));
    assert!(opening.wants_actor(captain));
    assert!(!opening.handle_command("opening turnin").changed);
    let third = speak(&mut opening, captain);
    assert_eq!(third.completed_title_ids, [5100581]);
    assert!(third.messages.is_empty(), "no optional detour alongside the Wilds referral");
    assert!(third.rewards.is_empty());
    let updates = journal.updates(&pending, &opening.journal_entries()).unwrap();
    assert_eq!(updates.iter().map(|p| p[2]).collect::<Vec<_>>(), [4, 12]);
    assert!(opening.job_center_complete() && opening.story_complete());
    assert!(!speak(&mut opening, captain).changed);
    assert_eq!(opening.active_stage().unwrap().id, 910013);
    assert!(!opening.state().stages[&910013].accepted);
    let mae = opening.active_stage().unwrap().giver_guid;
    assert!(speak(&mut opening, mae).changed);
    let resumed = OpeningEngine::load(&release(), Some(opening.state().clone())).unwrap();
    assert!(resumed.job_center_complete() && resumed.state().stages[&910013].accepted);
}

#[test]
fn old_active_farm_contract_can_progress_alongside_the_queen_route() {
    let mut old = split_save();
    let contract = old.stages.get_mut(&910015).unwrap();
    contract.completed = false;
    contract.rewarded = false;
    contract.counts.fill(0);
    let mut opening = OpeningEngine::load(&release(), Some(old)).unwrap();
    assert_eq!(opening.active_stage().unwrap().id, 910015);
    let job = opening.stages().iter().find(|s| s.id == JOB_CENTER).unwrap();
    let queen = job.giver_guid;
    let OpeningTrigger::Talk { actor_guid } = job.objectives[0].trigger else { unreachable!() };
    assert!(opening.wants_actor(queen));
    assert!(speak(&mut opening, queen).changed);
    assert!(opening.sync_profile(14).unwrap().changed);
    assert!(opening.wants_actor(actor_guid));
    assert!(speak(&mut opening, actor_guid).changed);
    let resumed = OpeningEngine::load(&release(), Some(opening.state().clone())).unwrap();
    assert_eq!(resumed.state().stages[&910015].counts, [1, 0, 0, 0]);
    assert_eq!(resumed.state().stages[&JOB_CENTER].counts, [1, 0, 0, 0, 0, 0, 0]);
    let mut skipped = through(910011);
    skipped.stages.get_mut(&JOB_CENTER).unwrap().accepted = true;
    assert!(OpeningEngine::load(&release(), Some(skipped)).is_err());
    let mut skipped = through(910012);
    skipped.stages.get_mut(&910014).unwrap().accepted = true;
    assert!(OpeningEngine::load(&release(), Some(skipped)).is_err());
}

#[test]
fn shipped_cave_resume_points_to_the_next_guide_and_pays_only_at_turnin() {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut engine = OpeningEngine::load(&directory, None).unwrap();
    let intro = &engine.stages()[0];
    let giver = intro.giver_guid;
    let OpeningTrigger::Interact { actor_guid: book } = intro.objectives[1].trigger else {
        panic!("expected the journal interaction");
    };
    let approach = |engine: &mut OpeningEngine, guid| {
        let actor = engine.actors().iter().find(|a| a.guid == guid).unwrap();
        engine.on_position(actor.zone_id, actor.position).unwrap();
    };
    approach(&mut engine, giver);
    engine.on_interaction(giver).unwrap();
    engine
        .on_event(OpeningEvent::ClassSelected { profile_id: 43 })
        .unwrap();
    approach(&mut engine, book);
    engine.on_interaction(book).unwrap();
    approach(&mut engine, giver);
    engine.on_interaction(giver).unwrap();
    engine.on_interaction(giver).unwrap();
    let cave = engine.active_stage().unwrap();
    assert_eq!(cave.id, 910002);
    let turnin = cave.turnin_guid;
    let reward = cave.reward.clone();
    let clear = OpeningEvent::DungeonCompleted { encounter_id: 411 };
    assert!(!engine.handle_command("opening skip").changed);
    let cleared = engine.on_event(clear).unwrap();
    assert!(cleared.changed && cleared.rewards.is_empty());

    let mut resumed = OpeningEngine::load(&directory, Some(engine.state().clone())).unwrap();
    let guide = resumed.actors().iter().find(|a| a.guid == turnin).unwrap();
    let expected = format!("Guide: {} at ", guide.name);
    assert!(resumed.status().messages.iter().any(|m| m.starts_with(&expected)));
    assert!(!resumed.on_event(clear).unwrap().changed);
    assert!(!resumed.on_interaction(turnin).unwrap().changed);
    approach(&mut resumed, turnin);
    let paid = resumed.on_interaction(turnin).unwrap();
    assert_eq!(paid.rewards, [reward]);
    assert!(!paid.completed_opening);

    let mut next = OpeningEngine::load(&directory, Some(resumed.state().clone())).unwrap();
    assert_eq!(next.active_stage().unwrap().id, 910003);
    approach(&mut next, turnin);
    let accepted = next.on_interaction(turnin).unwrap();
    assert!(accepted.changed && accepted.rewards.is_empty());
    assert!(next.state().stages[&910003].accepted);
}

#[test]
fn gathering_requires_correct_job_zone_and_proximity() {
    let reference = Reference::new();
    let mut engine = reference.engine();
    accept(&mut engine);
    engine
        .on_event(OpeningEvent::ClassSelected { profile_id: 45 })
        .unwrap();
    engine.on_position(6, [0.0, 0.0, 0.0]).unwrap();
    assert!(
        !engine
            .on_event(OpeningEvent::Gather {
                resource_id: 7,
                quantity: 1
            })
            .unwrap()
            .changed
    );
    engine.on_position(5, [100.0, 0.0, 0.0]).unwrap();
    assert!(!engine.on_interaction(2).unwrap().changed);
    engine.on_position(5, [0.0, 0.0, 0.0]).unwrap();
    engine
        .on_event(OpeningEvent::ClassSelected { profile_id: 43 })
        .unwrap();
    assert!(!engine.on_interaction(2).unwrap().changed);
    assert!(
        !engine
            .on_event(OpeningEvent::Gather {
                resource_id: 7,
                quantity: 1
            })
            .unwrap()
            .changed
    );
    engine
        .on_event(OpeningEvent::ClassSelected { profile_id: 45 })
        .unwrap();
    assert!(engine.on_interaction(2).unwrap().changed);
    assert_eq!(engine.state().stages[&10].counts, vec![1, 1, 0, 0, 0, 0]);
}

#[test]
fn discoveries_have_zone_identity_and_persistent_reward_once() {
    let reference = Reference::new();
    let mut engine = reference.engine();
    assert!(
        engine
            .on_position(6, [0.0, 0.0, 0.0])
            .unwrap()
            .rewards
            .is_empty()
    );
    assert_eq!(
        engine.on_position(5, [0.0, 0.0, 0.0]).unwrap().rewards[0].coins,
        5
    );
    assert!(
        engine
            .on_position(5, [0.0, 0.0, 0.0])
            .unwrap()
            .rewards
            .is_empty()
    );
    let mut engine =
        OpeningEngine::load(&reference.directory, Some(engine.state().clone())).unwrap();
    assert!(
        engine
            .on_position(5, [0.0, 0.0, 0.0])
            .unwrap()
            .rewards
            .is_empty()
    );
    assert!(!engine.complete());
}

/// L917: the place a session starts in counts as found, without a message or reward.
#[test]
fn arriving_inside_a_discovery_finds_it_without_a_reward() {
    let reference = Reference::new();
    let mut engine = reference.engine();
    let arrival = engine.on_position(5, [0.0, 0.0, 0.0]).unwrap();
    assert!(arrival.changed && arrival.rewards.is_empty());
    assert!(!arrival.messages.iter().any(|m| m.starts_with("Discovered")));
    assert!(engine.state().discoveries.contains(&1));
    let mut engine =
        OpeningEngine::load(&reference.directory, Some(engine.state().clone())).unwrap();
    assert!(!engine.on_position(5, [0.0, 0.0, 0.0]).unwrap().changed);
}

#[test]
fn chat_cannot_complete_skip_or_accept_a_remote_step() {
    let reference = Reference::new();
    let mut engine = reference.engine();
    let before = engine.state().clone();
    for command in [
        "opening complete10",
        "opening accept",
        "opening turnin",
        "opening accept999999",
    ] {
        assert!(!engine.handle_command(command).changed);
    }
    assert_eq!(engine.state(), &before);
    accept(&mut engine);
    let before = engine.state().clone();
    assert!(!engine.handle_command("opening accept").changed);
    assert!(!engine.handle_command("opening complete").changed);
    assert_eq!(engine.state(), &before);
}

#[test]
fn invalid_events_reject_before_mutating_persisted_state() {
    let reference = Reference::new();
    let mut engine = reference.engine();
    accept(&mut engine);
    let before = engine.state().clone();
    for event in [
        OpeningEvent::Gather {
            resource_id: 7,
            quantity: 0,
        },
        OpeningEvent::Gather {
            resource_id: 7,
            quantity: u32::MAX,
        },
        OpeningEvent::Craft {
            recipe_id: 0,
            quantity: 1,
        },
        OpeningEvent::ClassSelected { profile_id: -1 },
        OpeningEvent::Visit {
            zone_id: 5,
            position: [f32::NAN, 0.0, 0.0],
        },
    ] {
        assert!(engine.on_event(event).is_err());
        assert_eq!(engine.state(), &before);
    }
}

#[test]
fn corrupted_future_progress_reward_flags_and_content_change_are_rejected() {
    let mut reference = Reference::new();
    let engine = reference.engine();
    let mut state = engine.state().clone();
    state.stages.get_mut(&11).unwrap().accepted = true;
    assert!(OpeningEngine::load(&reference.directory, Some(state)).is_err());
    let mut state = engine.state().clone();
    state.stages.get_mut(&10).unwrap().rewarded = true;
    assert!(OpeningEngine::load(&reference.directory, Some(state)).is_err());
    let mut state = engine.state().clone();
    state.stages.get_mut(&10).unwrap().counts[0] = 2;
    assert!(OpeningEngine::load(&reference.directory, Some(state)).is_err());
    reference.content["scope"] = json!("changed");
    reference.write();
    assert!(OpeningEngine::load(&reference.directory, Some(engine.state().clone())).is_err());
}

#[test]
fn journal_exposes_only_saved_counters_and_session_reset_removes_remote_authority() {
    let reference = Reference::new();
    let mut engine = reference.engine();
    accept(&mut engine);
    engine
        .on_event(OpeningEvent::ClassSelected { profile_id: 45 })
        .unwrap();
    engine.on_interaction(2).unwrap();
    let journal = engine.journal_entries();
    assert!(journal[0].accepted);
    assert!(!journal[0].completed);
    assert_eq!(journal[0].objectives[1].count, 1);
    assert!(!journal[1].accepted);
    engine.reset_session();
    assert!(!engine.on_interaction(2).unwrap().changed);
    assert!(
        !engine
            .on_event(OpeningEvent::Gather {
                resource_id: 7,
                quantity: 1
            })
            .unwrap()
            .changed
    );
    assert_eq!(engine.journal_entries()[0].objectives[1].count, 1);
}

#[test]
#[ignore = "requires private recovered opening content"]
fn private_opening_content_loads_with_all_objectives_and_verified_actor_references() {
    let directory = PathBuf::from(
        std::env::var_os("OSFR_OPENING_REFERENCE").expect("OSFR_OPENING_REFERENCE is required"),
    );
    let engine = OpeningEngine::load(&directory, None).unwrap();
    let center = engine.stages().iter().find(|s| s.id == JOB_CENTER).unwrap();
    let queen = engine.stages().iter().find(|s| s.id == 910012).unwrap();
    assert_eq!(center.giver_guid, queen.turnin_guid);
    assert_eq!(engine.actors().len(), 27);
    assert_eq!(engine.discoveries().len(), 4);
    assert_eq!(engine.initial_profiles(), &[1, 43]);
    let content: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("opening.json")).unwrap()).unwrap();
    let stages = content["stages"].as_array().unwrap();
    let weapon = stages.iter().find(|s| s["id"] == 910006).unwrap();
    let wolves = stages.iter().find(|s| s["id"] == 910007).unwrap();
    assert_eq!(weapon["reward"]["coins"], 16);
    // The basic hammer is already in the Brawler kit, not a second turn-in reward.
    let inventory: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("inventory.json")).unwrap()).unwrap();
    let hammers: u64 = inventory["initial_state"]["items"]
        .as_array().unwrap().iter().filter(|item| item["definition_id"] == 75030)
        .map(|item| item["count"].as_u64().unwrap()).sum();
    assert_eq!(hammers, 1);
    assert_eq!(weapon["reward"]["items"], serde_json::json!([]));
    assert_eq!(wolves["objectives"][1]["trigger"]["definition_id"], 30280);
    assert_eq!(wolves["title"], "Fighting off the Pack");
    assert_eq!(wolves["reward"]["coins"], 18);
    assert_eq!(wolves["objectives"][2]["required"], 5);
    assert_eq!(
        content["provenance"]["wiki_farnum"]["original_material_grant"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["quantity"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        vec![10, 5, 5, 5]
    );
    let encounters: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.join("encounters.json")).unwrap()).unwrap();
    let wolves: Vec<_> = encounters["world_enemies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["definition_id"] == 3156)
        .collect();
    assert_eq!(wolves.len(), 5);
    assert_eq!(
        wolves
            .iter()
            .map(|e| e["guid"].as_u64().unwrap())
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        5
    );
}

#[test]
#[ignore = "requires private recovered opening content; synthetic event traversal is not native gameplay proof"]
fn private_opening_every_stage_is_completable_through_typed_events_and_reward_once_after_reload() {
    let directory = PathBuf::from(
        std::env::var_os("OSFR_OPENING_REFERENCE").expect("OSFR_OPENING_REFERENCE is required"),
    );
    let mut engine = OpeningEngine::load(&directory, None).unwrap();
    let mut rewarded = std::collections::BTreeSet::new();
    for _ in 0..engine.stages().len() {
        let stage = engine.active_stage().unwrap().clone();
        let guide = engine
            .actors()
            .iter()
            .find(|a| a.guid == stage.giver_guid)
            .unwrap()
            .clone();
        engine.on_position(guide.zone_id, guide.position).unwrap();
        assert!(engine.on_interaction(guide.guid).unwrap().changed);
        for goal in &stage.objectives {
            for _ in 0..goal.required {
                if engine.state().stages[&stage.id].counts[stage
                    .objectives
                    .iter()
                    .position(|g| g.id == goal.id)
                    .unwrap()]
                    >= goal.required
                {
                    break;
                }
                let event = match goal.trigger {
                    OpeningTrigger::Talk { actor_guid }
                    | OpeningTrigger::Interact { actor_guid } => {
                        let actor = engine
                            .actors()
                            .iter()
                            .find(|a| a.guid == actor_guid)
                            .unwrap()
                            .clone();
                        engine.on_position(actor.zone_id, actor.position).unwrap();
                        if let Some(profile_id) = actor.required_profile {
                            engine
                                .on_event(OpeningEvent::ClassSelected { profile_id })
                                .unwrap();
                        }
                        match goal.trigger {
                            OpeningTrigger::Talk { .. } => OpeningEvent::Talk {
                                actor_id: actor_guid,
                            },
                            _ => OpeningEvent::Interact {
                                actor_id: actor_guid,
                            },
                        }
                    }
                    OpeningTrigger::Gather { resource_id }
                    | OpeningTrigger::Craft {
                        recipe_id: resource_id,
                    } => {
                        let actor = engine.actors().iter().find(|a|matches!((&a.action,&goal.trigger),(Some(OpeningTrigger::Gather { resource_id:a }),OpeningTrigger::Gather { resource_id:b })|(Some(OpeningTrigger::Craft { recipe_id:a }),OpeningTrigger::Craft { recipe_id:b }) if a==b)).unwrap().clone();
                        engine.on_position(actor.zone_id, actor.position).unwrap();
                        if let Some(profile_id) = actor.required_profile {
                            engine
                                .on_event(OpeningEvent::ClassSelected { profile_id })
                                .unwrap();
                        }
                        match goal.trigger {
                            OpeningTrigger::Gather { .. } => OpeningEvent::Gather {
                                resource_id,
                                quantity: 1,
                            },
                            _ => OpeningEvent::Craft {
                                recipe_id: resource_id,
                                quantity: 1,
                            },
                        }
                    }
                    OpeningTrigger::Visit {
                        zone_id, position, ..
                    } => OpeningEvent::Visit { zone_id, position },
                    OpeningTrigger::Defeat { definition_id } => {
                        OpeningEvent::Defeat { definition_id }
                    }
                    OpeningTrigger::ClassSelected { profile_id } => {
                        OpeningEvent::ClassSelected { profile_id }
                    }
                    OpeningTrigger::CosmeticEquipped { definition_id } => {
                        OpeningEvent::CosmeticEquipped { definition_id }
                    }
                    OpeningTrigger::DungeonCompleted { encounter_id } => {
                        OpeningEvent::DungeonCompleted { encounter_id }
                    }
                    OpeningTrigger::AbilityUsed { ability_id } => {
                        OpeningEvent::AbilityUsed { ability_id }
                    }
                };
                for reward in engine.on_event(event).unwrap().rewards {
                    assert!(rewarded.insert(reward.stage_id));
                }
            }
        }
        if !engine.state().stages[&stage.id].completed {
            let actor = engine
                .actors()
                .iter()
                .find(|a| a.guid == stage.turnin_guid)
                .unwrap()
                .clone();
            engine.on_position(actor.zone_id, actor.position).unwrap();
            for reward in engine.on_interaction(actor.guid).unwrap().rewards {
                assert!(rewarded.insert(reward.stage_id));
            }
        }
        assert!(
            engine.state().stages[&stage.id].completed,
            "stage{} failed",
            stage.id
        );
        engine = OpeningEngine::load(&directory, Some(engine.state().clone())).unwrap();
    }
    for discovery in engine.discoveries().to_vec() {
        engine
            .on_position(discovery.zone_id, discovery.position)
            .unwrap();
    }
    assert!(engine.complete());
    assert_eq!(
        engine
            .state()
            .stages
            .values()
            .filter(|p| p.completed && p.rewarded)
            .count(),
        engine.stages().len()
    );
    let mut reloaded = OpeningEngine::load(&directory, Some(engine.state().clone())).unwrap();
    assert!(reloaded.handle_command("opening turnin").rewards.is_empty());
}

/// KNOWN-BUGS A30 (native run, 2026-11-13): every login printed the reconstruction notice, the
/// step counter and the guide's coordinates in red chat. They are lab scaffolding: only a session
/// with dev tools reads them, and the login batch changes nothing else.
#[test]
fn the_login_batch_is_lab_text_for_dev_tools_only() {
    let reference = Reference::new();
    let engine = reference.engine();
    let player = engine.initialization(false);
    assert!(player.messages.is_empty(), "a player sees none: {:?}", player.messages);
    let dev = engine.initialization(true);
    assert_eq!(dev.messages.first().map(String::as_str), Some("synthetic fixture"));
    assert!(dev.messages.iter().any(|m| m.starts_with("Opening: ")), "{:?}", dev.messages);
    assert_eq!(
        (player.changed, player.rewards.len(), player.unlock_profiles.clone()),
        (dev.changed, dev.rewards.len(), dev.unlock_profiles.clone())
    );
}
