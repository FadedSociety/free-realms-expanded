use super::*;
use crate::{account_store::AccountRole, encounter::director::Life};
use serde_json::{Value, json};
use std::fs;

const FIGHT: u32 = 13003;
const COMMAND: &str = "realm rehearsal 13003 145 81 425";

// The public checkout ships the opening and combat portions of a session separately.
fn session() -> (Gameplay, CharacterState) {
    let content = crate::content::bundled_content();
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut game = Gameplay::load(&content, None).unwrap();
    game.opening = Some(OpeningEngine::load(&release, None).unwrap());
    // Use the portable journal packet, not the separately hash-bound locale overlay.
    let journal = std::env::temp_dir().join(format!("osfr-rehearsal-journal-{}-{:?}",
        std::process::id(), std::thread::current().id()));
    fs::create_dir_all(&journal).unwrap();
    fs::copy(release.join("quests.json"), journal.join("quests.json")).unwrap();
    game.journal = Some(OpeningJournal::load(&journal).unwrap());
    fs::remove_dir_all(journal).unwrap();
    game.profiles = Some(Profiles::load(&release, None).unwrap());
    game.profiles_mut().unwrap().activate(43).unwrap();
    game.abilities = Some(OpeningAbilities::load(&content).unwrap());
    let mut engine = EncounterEngine::load(&content, None).unwrap();
    engine.load_field_battles(&content.join("field_battles.json")).unwrap();
    game.encounter = Some(engine);
    game.set_dev_tools(true);
    game.set_role(AccountRole::Admin);
    let home = CharacterState {
        guid: 1,
        zone_id: 0,
        position: [17., 13., -25.],
        rotation: [1., 0., 0.],
    };
    (game, home)
}

fn command(game: &mut Gameplay, player: &CharacterState, line: &str) -> Outcome {
    game.handle_in_world(&chat::local_request(line), player, 1000).unwrap()
}

#[test]
fn rehearsal_requires_dev_authority_and_never_replaces_a_shared_run() {
    let (mut game, mut player) = session();
    game.set_role_commands(true);
    game.set_dev_tools(false);
    assert!(command(&mut game, &player, COMMAND).dev_command_denied);
    game.set_dev_tools(true);
    game.set_role(AccountRole::Player);
    assert!(command(&mut game, &player, COMMAND).dev_command_denied);
    game.set_role(AccountRole::Admin);
    let engine = game.encounter_mut().unwrap();
    let zone = engine.begin(FIGHT, player.clone(), 43).unwrap().zoning.unwrap();
    player.zone_id = zone.zone_id;
    player.position = zone.position;
    engine.on_zone_ready(43, 500).unwrap();
    let arena = game.open_arena(1).unwrap();
    assert!(game.enter_arena(&arena, 1));
    let before = game.state();
    let result = command(&mut game, &player, COMMAND);
    assert!(result.zoning.is_none() && !result.changed);
    assert_eq!(game.state(), before);
    assert_eq!(game.rehearsal_generation(), 0);
}

#[test]
fn rehearsal_keeps_injured_world_state_through_autosave_restart_exit_and_disconnect() {
    let (mut game, home) = session();
    let engine = game.encounter_mut().unwrap();
    engine.receive_field_damage(31, 200, false);
    let (entry, max) = engine.player_health();
    assert!(entry > 0 && entry < max);
    let zone = command(&mut game, &home, COMMAND).zoning.unwrap();
    let player = CharacterState { zone_id: zone.zone_id, position: zone.position, ..home.clone() };
    for time in [1100, 2100] {
        let engine = game.encounter_mut().unwrap();
        engine.on_zone_ready(43, time).unwrap();
        engine.receive_arena_damage(67, time + 100);
        assert!(engine.active() && engine.player_health().0 != entry);
        let save = game.state().encounter.unwrap();
        assert!(save.active.is_none());
        assert_eq!(save.player_health, entry);
        let pose = game.scene_return().unwrap();
        assert_eq!((pose.zone_id, pose.position, pose.rotation), (home.zone_id, home.position, home.rotation));
        if time == 1100 {
            assert!(command(&mut game, &player, COMMAND).zoning.is_some());
        }
    }
    let mut disconnected = game.clone();
    let returned = disconnected.abandon_scene_for_reconnect().unwrap();
    disconnected.reset_session();
    assert_eq!((returned.zone_id, returned.position), (home.zone_id, home.position));
    assert!(!disconnected.in_rehearsal() && !disconnected.encounter().unwrap().active());
    assert_eq!(disconnected.encounter().unwrap().player_health().0, entry);
    let exit = command(&mut game, &player, "realm exit");
    assert!(exit.zoning.is_some());
    assert_eq!(game.encounter().unwrap().player_health().0, entry);
    assert!(game.scene_return().is_none());
}

#[test]
fn rehearsal_reloads_the_same_guids_wakes_the_boss_and_exits_without_credit() {
    let (mut game, home) = session();
    let original = game.state();
    let start = command(&mut game, &home, COMMAND).zoning.unwrap();
    assert_eq!(start.position, [145., 81., 425.]);
    assert_eq!(game.rehearsal_generation(), 1);
    assert!(game.joinable_run().is_none());
    let player = CharacterState { zone_id: start.zone_id, position: start.position, ..home.clone() };
    let engine = game.encounter_mut().unwrap();
    engine.on_zone_ready(43, 1100).unwrap();
    let run = engine.fight_run().unwrap();
    let def = run.definition();
    let boss = def.guid(def.roster.iter().position(|s| s.key == "boss"));
    assert_eq!(run.life(boss), Some(Life::Alive));
    assert_eq!(run.alive("fauzz_party"), 3);
    assert_eq!(run.kills, 0, "a checkpoint is not a sequence of fake kills");

    let relative = format!("fights/{FIGHT}.json");
    let mut edited: Value = serde_json::from_slice(&fs::read(game.content_dir.join(&relative)).unwrap()).unwrap();
    game.content_dir = std::env::temp_dir().join(format!("osfr-rehearsal-{}", std::process::id()));
    fs::create_dir_all(game.content_dir.join("fights")).unwrap();
    let path = game.content_dir.join(relative);
    edited["actors"]["boss"]["behaviour"]["move_speed"] = json!(-1);
    fs::write(&path, edited.to_string()).unwrap();
    let before = game.state();
    for line in [
        COMMAND,
        "realm rehearsal 13003 NaN 81 425",
        "realm rehearsal 13003 145 81 425 extra",
    ] {
        let refused = command(&mut game, &player, line);
        assert!(refused.zoning.is_none() && !refused.changed);
        assert_eq!(game.state(), before);
        assert_eq!(game.rehearsal_generation(), 1);
    }
    // Change one live body without resetting its current HP, queue, or scene. A change to
    // combat rules, on the other hand, must require an explicit restart.
    let hp = |game: &Gameplay| {
        game.encounter().unwrap().state().active.as_ref().unwrap().enemies.iter()
            .find(|s| s.guid == boss).unwrap().health
    };
    let full = hp(&game);
    game.encounter_mut().unwrap().attack(boss, start.position, 43, 0, 1500).unwrap();
    let hurt = hp(&game);
    assert!(hurt > 0 && hurt < full);
    let refresh = "realm rehearsal refresh 13003";
    edited["actors"]["boss"]["behaviour"]["move_speed"] = json!(5);
    edited["actors"]["boss"]["at"] = json!([145.5, 81, 426]);
    edited["kinds"]["drone_fauzz"]["model_id"] = json!(997);
    edited["kinds"]["drone_fauzz"]["wake_effect_id"] = json!(5195);
    fs::write(&path, edited.to_string()).unwrap();
    let live = command(&mut game, &player, refresh);
    assert!(live.zoning.is_none());
    assert_eq!(game.rehearsal_generation(), 2);
    assert_eq!(hp(&game), hurt);
    assert!(live.replies.iter().any(|p| p.starts_with(&[35, 0, 2, 0])
        && le::u64(p, 4) == Some(boss) && le::i32(p, 16) == Some(997)));
    assert!(live.replies.contains(&crate::encounter::wire::attach(boss, 4, 5195, 0)));
    assert!(game.encounter().unwrap().standing_enemies().iter().any(|(id, pos, _)|
        *id == boss && *pos == [145.5, 81., 426.]));
    // Turning a live actor in Studio must change its actual AddNpc rotation.
    edited["actors"]["boss"]["heading"] = json!(std::f32::consts::FRAC_PI_2);
    fs::write(&path, edited.to_string()).unwrap();
    let turn = command(&mut game, &player, refresh);
    let packet = turn.replies.iter().find(|p| p.starts_with(&[35, 0, 2, 0])
        && le::u64(p, 4) == Some(boss)).unwrap();
    let [x, y, z, w] = crate::startup_world::parse_add_npc(packet).unwrap().rotation;
    assert!((x - 1.).abs() < 1e-6 && z.abs() < 1e-6 && y == 0. && w == 0.);
    assert_eq!(hp(&game), hurt);
    assert_eq!(game.rehearsal_generation(), 3);
    // Consecutive effect-only previews must not remove the actor or replay the other tag.
    let preview = |game: &mut Gameplay, draft: &Value| {
        fs::write(&path, draft.to_string()).unwrap();
        let update = command(game, &player, refresh);
        assert!(update.zoning.is_none());
        assert_eq!(hp(game), hurt);
        assert!(!update.replies.iter().any(|p| p.starts_with(&[35, 0, 2, 0])
            || p.starts_with(&[35, 0, 3, 0])));
        update.replies
    };
    use crate::encounter::wire::{attach, detach};
    edited["kinds"]["drone_fauzz"]["wake_effect_id"] = json!(5332);
    let glow = preview(&mut game, &edited);
    assert!(glow.windows(2).any(|pair| pair == [detach(boss, 4), attach(boss, 4, 5332, 0)]));
    edited["kinds"]["drone_fauzz"]["overhead_effect_id"] = json!(16391);
    let marker = preview(&mut game, &edited);
    assert!(marker.contains(&attach(boss, 3, 16391, 0)));
    assert!(!marker.contains(&attach(boss, 4, 5332, 0)));
    edited["kinds"]["drone_fauzz"]["overhead_effect_id"] = Value::Null;
    edited["kinds"]["drone_fauzz"]["wake_effect_id"] = json!(5195);
    let reset = preview(&mut game, &edited);
    assert!(reset.contains(&detach(boss, 3)) && reset.contains(&attach(boss, 4, 5195, 0)));
    let generation = game.rehearsal_generation();
    edited["actors"]["boss"]["behaviour"]["move_speed"] = json!(7.5);
    edited["actors"]["boss"]["at"] = json!([146, 81, 426]);
    fs::write(&path, edited.to_string()).unwrap();
    let before = game.state();
    command(&mut game, &player, refresh);
    assert_eq!(game.state(), before);
    assert_eq!(game.rehearsal_generation(), generation);
    assert!(command(&mut game, &player, "realm rehearsal 13003 0 0 0").zoning.is_none());
    let restart = command(&mut game, &player, COMMAND);
    fs::remove_dir_all(&game.content_dir).unwrap();
    assert_eq!(restart.zoning.unwrap(), start);
    assert_eq!(game.rehearsal_generation(), generation + 1);
    let engine = game.encounter_mut().unwrap();
    let ready = engine.on_zone_ready(43, 2000).unwrap();
    assert!(ready.replies.iter().any(|p| p.starts_with(&[35, 0, 2, 0])
        && le::u64(p, 4) == Some(boss) && le::i32(p, 16) == Some(997)));
    assert!(ready.replies.contains(&crate::encounter::wire::attach(boss, 4, 5195, 0)));
    assert_eq!(engine.behaviour(boss).unwrap().move_speed, 7.5);
    assert!(engine.standing_enemies().iter().any(|(id, pos, _)| *id == boss && *pos == [146., 81., 426.]));
    game.apply_encounter(ready, &mut Outcome::default()).unwrap();
    game.finish_arena_win(2100).unwrap();
    let exit = command(&mut game, &player, "realm exit").zoning.unwrap();
    assert_eq!((exit.zone_id, exit.position, exit.rotation), (home.zone_id, home.position, home.rotation));
    assert!(!game.in_rehearsal());
    assert_eq!(game.rehearsal_generation(), generation + 1);
    let after = game.state();
    assert_eq!(after.inventory, original.inventory);
    assert_eq!(after.profiles, original.profiles);
    assert_eq!(after.opening, original.opening);
    assert_eq!(after.npc_quests, original.npc_quests);
    assert_eq!(after.encounter.unwrap().rewarded, original.encounter.unwrap().rewarded);
    let restored = game.encounter().unwrap().behaviour(boss).unwrap();
    assert_eq!(restored.move_speed, 5.0);
}
