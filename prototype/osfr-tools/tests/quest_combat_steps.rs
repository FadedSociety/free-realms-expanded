//! Combat quest steps (combat design section 12): defeat any of several kinds, defeat in a
//! place, conditional defeats, `any_of` over defeats, entering a fight, and the save shape.
//!
//! Every test here drives a real request path:
//!
//! * a field kill is the 26/8 menu and 26/10 Attack through `Gameplay::handle_in_world`
//!   (`kill_field_enemy`), or `Gameplay::handle_shared_field` and the shared tick for two
//!   players;
//! * a kill inside a fight is the 36/10 basic attack in the fixture's dungeon;
//! * entering a fight is the gate click, the 41/114 start screen, 41/108 Go and the arena's
//!   zone ready.
//!
//! The quest catalogue is the production split loader over a scratch copy of `data/content`
//! with a synthetic quest for isolated steps, plus the shipped quests below.
//! Facts the fight engine does not report yet (`ability`, `item`, `area`,
//! fight goals, freed captives) are covered next to their consumer, in
//! `src/gameplay/quest_combat.rs`.
#[path = "common/combat_scale.rs"]
mod combat_scale;
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/quest_battle.rs"]
mod quest_battle;
#[path = "support/quest_loadout.rs"]
mod quest_loadout;

use npc_quest_chain::{
    CHARACTER, Fixture, character_at_for, content_dir, counts, has_family, interact,
    kill_field_enemy, objective_complete, objective_update, quest_status, read_json, seed_quest,
    send,
};
use osfr_tools::{
    account_store::AccountRole,
    character_store::CharacterState,
    chat,
    encounter::{
        ActiveEncounter, EncounterPhase, EnemyState, KillFact, Rank, SharedFieldAction,
        SharedFieldState,
    },
    gameplay::{Gameplay, GameplayState, Outcome},
    item_bar::use_wire::{Target, encode_client_request_start_ability},
    quest_engine::{
        CharacterEligibility, ObjectiveKind, QuestEngine, QuestEvent, QuestProgress, QuestState,
        QuestStatus,
    },
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};

const A: u64 = CHARACTER;
const B: u64 = 702;
const BRAWLER: i32 = 43;
const ARCHER: i32 = 35;
const QUEST: u32 = 9_200_101;
const GIVER: u64 = 9_000_200_101;
/// Three synthetic enemy kinds. None is an opening-story target.
const BIXIE: u32 = 940_201;
const ROBGOBLIN: u32 = 940_202;
const TROLL: u32 = 940_203;
const FIRST_GUID: u64 = 1_790_001;
const OPEN_WORLD: u32 = 0;

fn source() -> Value {
    json!([{"kind": "reconstructed", "evidence": "(R) scratch combat step"}])
}

fn goal(id: u32, mut body: Value) -> Value {
    body["id"] = json!(id);
    body["source"] = source();
    body
}

/// A field enemy one Brawler swing kills.
fn enemy(index: u64, definition_id: u32, swings: u32) -> Value {
    json!({
        "guid": FIRST_GUID + index,
        "definition_id": definition_id,
        "model_id": 3,
        "name_id": 100,
        "name": "Synthetic target",
        "texture_alias": "",
        "position": spot(index),
        "max_health": combat_scale::authored_for(combat_scale::strike(BRAWLER, 1), swings),
        "damage": 1,
        "boss": false,
        "level": 1,
        "respawn_seconds": 600,
        "aggro_range": 8.0,
        "leash_radius": 12.0,
        "behaviour": {"mode":"stationary","reach":2.5,"attack_ms":1000},
        "quest_ids": []
    })
}

fn spot(index: u64) -> [f32; 3] {
    [index as f32 * 30.0, 0.0, 0.0]
}

/// Add the one synthetic quest to this fixture's narrowed catalogue. The split loader wants
/// every quest listed by a `jobs.json` record, so it is added there too.
fn write_quest(fixture: &Fixture, goals: Vec<Value>) {
    let catalogue = fixture.quest_catalogue();
    let record = json!({
        "id": QUEST,
        "title_string_id": 700_020,
        "giver_npc_id": GIVER,
        "prerequisite_quest_ids": [],
        "objectives": goals,
        "rewards": [{"coins": 5, "items": [], "job_xp": {}, "source": source()}],
        "source": source(),
    });
    fs::write(
        catalogue.join("quests/combat-steps.json"),
        serde_json::to_vec(&json!({"schema_version": 1, "records": [record]})).unwrap(),
    )
    .unwrap();
    let jobs_path = catalogue.join("jobs.json");
    let mut jobs = read_json(&jobs_path);
    jobs["records"][0]["quest_ids"]
        .as_array_mut()
        .expect("the fixture jobs list quest ids")
        .push(json!(QUEST));
    fs::write(&jobs_path, serde_json::to_vec(&jobs).unwrap()).unwrap();
}

fn eligibility() -> CharacterEligibility {
    CharacterEligibility {
        player_level: 20,
        nonmember_quest_limit: 30,
        member_quest_limit: 30,
        ..Default::default()
    }
}

/// The scratch quest accepted, as the saved `QuestState` the production bind restores.
fn accepted(fixture: &Fixture, guid: u64) -> QuestState {
    let mut engine =
        QuestEngine::from_split_content(&fixture.quest_catalogue(), guid, eligibility(), None)
            .expect("the scratch combat catalogue loads");
    assert!(engine.offer(QUEST, GIVER).changed, "the quest is offered");
    assert!(engine.accept(QUEST).changed, "the quest is accepted");
    engine.state().clone()
}

fn fixture(goals: Vec<Value>, enemies: &[Value]) -> Fixture {
    // No synthetic field: keep the shipped world (its battle gates) as the fixture has it.
    let fixture = if enemies.is_empty() {
        Fixture::for_character(A)
    } else {
        Fixture::for_character(A).with_field_enemies(enemies)
    };
    write_quest(&fixture, goals);
    fixture
}

fn state(fixture: &Fixture, guid: u64, profile: i32) -> GameplayState {
    let mut state = Gameplay::load(fixture.path(), None).unwrap().state();
    state.npc_quests = Some(accepted(fixture, guid));
    let profiles = state.profiles.as_mut().expect("the fixture has profiles");
    profiles.active = profile;
    profiles.unlocked.insert(profile);
    state
}

/// A player on `profile` with the scratch quest active, world-loaded at `at`.
fn player(fixture: &Fixture, guid: u64, profile: i32, at: [f32; 3]) -> Gameplay {
    let mut game = fixture.game_as(guid, Some(state(fixture, guid, profile)));
    game.initialize_world(&character_at_for(guid, OPEN_WORLD, at), 0)
        .unwrap();
    game
}

/// Kill field enemy `index` through the real menu path.
fn kill(game: &mut Gameplay, index: u64, now: &mut u64) {
    assert!(
        kill_field_enemy(game, spot(index), FIRST_GUID + index, now),
        "field enemy {index} dies"
    );
}

#[test]
fn named_defeat_pins_the_field_once_instead_of_an_enemy_home() {
    let fixture = fixture(
        vec![goal(1, json!({
            "kind": "defeat", "model_id": BIXIE, "count": 2,
            "field_location": {"name_id": 700_222, "position": [9.5, -2.25, 3.75]}
        }))],
        &[enemy(0, BIXIE, 1), enemy(1, BIXIE, 1)],
    );
    let mut game = player(&fixture, A, BRAWLER, spot(0));
    let at = character_at_for(A, OPEN_WORLD, spot(0));
    let select = [&[47, 0, 12][..], &QUEST.to_le_bytes()].concat();
    let selected = send(&mut game, &at, &select, 1);
    let mut pins = selected.replies.iter().filter(|p| p.starts_with(&[47, 0, 14]));
    let pin = pins.next().expect("selected hunt has a destination");
    assert!(pins.next().is_none());
    assert_eq!(pin.len(), 48);
    assert_eq!(pin[..4], [47, 0, 14, 1]);
    let word = |at: usize| u32::from_le_bytes(pin[at..at + 4].try_into().unwrap());
    assert_eq!([word(4), word(8), word(12)], [QUEST, 0, 1]);
    assert_eq!(&pin[16..24], &[0; 8], "no mortal indicator");
    assert_eq!(word(24), 700_222);
    assert_eq!([28, 32, 36, 40].map(|i| f32::from_bits(word(i))), [9.5, -2.25, 3.75, 1.0]);
    assert_eq!(word(44), OPEN_WORLD);

    let mut now = 100;
    kill(&mut game, 0, &mut now);
    assert_eq!(counts(&game, QUEST), [1]);
    let again = send(&mut game, &at, &select, now + 1);
    assert!(!again.replies.iter().any(|p| p.starts_with(&[47, 0, 14])));
}

#[test]
fn defeat_any_of_several_kinds_counts_only_the_listed_kinds() {
    let fixture = fixture(
        vec![goal(
            1,
            json!({"kind": "defeat", "kinds": [BIXIE, ROBGOBLIN], "count": 2}),
        )],
        &[
            enemy(0, TROLL, 1),
            enemy(1, BIXIE, 1),
            enemy(2, ROBGOBLIN, 1),
        ],
    );
    let mut game = player(&fixture, A, BRAWLER, spot(0));
    let mut now = 0;
    kill(&mut game, 0, &mut now);
    assert_eq!(
        counts(&game, QUEST),
        [0],
        "a kind off the list counts nothing"
    );
    kill(&mut game, 1, &mut now);
    assert_eq!(counts(&game, QUEST), [1]);
    kill(&mut game, 2, &mut now);
    assert_eq!(
        counts(&game, QUEST),
        [2],
        "each listed kind counts once per kill"
    );
}

#[test]
fn an_any_of_over_defeats_shares_one_counter() {
    let fixture = fixture(
        vec![goal(
            1,
            json!({"kind": "any_of", "count": 2, "alternatives": [
                {"kind": "defeat", "model_id": BIXIE},
                {"kind": "defeat", "model_id": ROBGOBLIN},
            ]}),
        )],
        &[
            enemy(0, TROLL, 1),
            enemy(1, BIXIE, 1),
            enemy(2, ROBGOBLIN, 1),
        ],
    );
    let mut game = player(&fixture, A, BRAWLER, spot(0));
    let mut now = 0;
    kill(&mut game, 0, &mut now);
    assert_eq!(counts(&game, QUEST), [0]);
    kill(&mut game, 1, &mut now);
    kill(&mut game, 2, &mut now);
    assert_eq!(counts(&game, QUEST), [2]);
}

#[test]
fn defeat_in_a_zone_counts_any_enemy_there_and_none_elsewhere() {
    // "Defeat enemies in <place> 0/2": no kind at all, the place decides.
    let here = fixture(
        vec![goal(
            1,
            json!({"kind": "defeat", "in_zone": OPEN_WORLD, "count": 2}),
        )],
        &[enemy(0, TROLL, 1), enemy(1, BIXIE, 1)],
    );
    let mut game = player(&here, A, BRAWLER, spot(0));
    let mut now = 0;
    kill(&mut game, 0, &mut now);
    kill(&mut game, 1, &mut now);
    assert_eq!(counts(&game, QUEST), [2], "every kind in the zone counts");

    let elsewhere = fixture(
        vec![goal(
            1,
            json!({"kind": "defeat", "model_id": TROLL, "in_zone": 9_600, "count": 1}),
        )],
        &[enemy(0, TROLL, 1)],
    );
    let mut game = player(&elsewhere, A, BRAWLER, spot(0));
    kill(&mut game, 0, &mut 0);
    assert_eq!(
        counts(&game, QUEST),
        [0],
        "the right kind in the wrong zone counts nothing"
    );
}

#[test]
fn a_conditional_defeat_checks_the_job_and_solo() {
    let with = |job: i32| {
        json!({"kind": "defeat", "model_id": TROLL, "count": 1,
            "with": {"solo": true, "job": job}})
    };
    let named = fixture(vec![goal(1, with(BRAWLER))], &[enemy(0, TROLL, 1)]);
    let mut game = player(&named, A, BRAWLER, spot(0));
    kill(&mut game, 0, &mut 0);
    assert_eq!(counts(&game, QUEST), [1], "alone and on the named job");

    // The same kill by the same Brawler is not "as an Archer".
    let other = fixture(vec![goal(1, with(ARCHER))], &[enemy(0, TROLL, 1)]);
    let mut game = player(&other, A, BRAWLER, spot(0));
    kill(&mut game, 0, &mut 0);
    assert_eq!(
        counts(&game, QUEST),
        [0],
        "another job's step is not counted"
    );
}

fn shared_attack(
    game: &mut Gameplay,
    field: &mut SharedFieldState,
    character: &CharacterState,
    target: u64,
    now_ms: u64,
) -> Outcome {
    game.handle_shared_field(
        &SharedFieldAction::Ability { slot: 0, target },
        field,
        &BTreeSet::from([target]),
        character,
        now_ms,
    )
    .unwrap()
}

/// B lands one hit, A the lethal one; B then claims its credit on its shared tick.
fn two_players_kill_one(fixture: &Fixture) -> (Gameplay, Gameplay) {
    let a_character = character_at_for(A, OPEN_WORLD, [1.0, 0.0, 0.0]);
    let b_character = character_at_for(B, OPEN_WORLD, [-1.0, 0.0, 0.0]);
    let mut a = player(fixture, A, BRAWLER, a_character.position);
    let mut b = player(fixture, B, BRAWLER, b_character.position);
    let mut field = a.take_shared_fields().unwrap();
    b.take_shared_fields();
    shared_attack(&mut b, &mut field, &b_character, FIRST_GUID, 0);
    shared_attack(&mut a, &mut field, &a_character, FIRST_GUID, 100);
    assert_eq!(
        field.health(FIRST_GUID),
        Some(0),
        "the shared enemy is dead"
    );
    b.tick_shared_effects(&mut field, &b_character, 150)
        .unwrap();
    (a, b)
}

#[test]
fn a_shared_field_kill_credits_both_players_a_rule_step() {
    // A two-swing enemy, so B's hit does not kill it.
    let fixture = fixture(
        vec![goal(
            1,
            json!({"kind": "defeat", "kinds": [TROLL, BIXIE], "count": 1}),
        )],
        &[enemy(0, TROLL, 2)],
    );
    let (a, b) = two_players_kill_one(&fixture);
    assert_eq!(counts(&a, QUEST), [1], "the killer gets a full count");
    assert_eq!(counts(&b, QUEST), [1], "so does the player who helped");
}

#[test]
fn a_solo_step_counts_for_nobody_when_two_players_share_the_kill() {
    let fixture = fixture(
        vec![goal(
            1,
            json!({"kind": "defeat", "model_id": TROLL, "count": 1, "with": {"solo": true}}),
        )],
        &[enemy(0, TROLL, 2)],
    );
    let (a, b) = two_players_kill_one(&fixture);
    assert_eq!(
        counts(&a, QUEST),
        [0],
        "two names on the credit list is not solo"
    );
    assert_eq!(counts(&b, QUEST), [0]);
}

/// Put the saved character inside the fixture's own dungeon, mid-fight.
fn enter_dungeon(
    state: &mut GameplayState,
    fixture: &Fixture,
    guid: u64,
) -> (u32, Vec<(u64, u32)>) {
    let content = read_json(&fixture.path().join("encounters.json"));
    let dungeon = &content["dungeons"][0];
    let dungeon_id = u32::try_from(dungeon["id"].as_u64().unwrap()).unwrap();
    let rows = dungeon["enemies"].as_array().unwrap();
    let encounter = state
        .encounter
        .as_mut()
        .expect("the fixture has encounters");
    encounter.next_instance_id = encounter.next_instance_id.max(2);
    encounter.active = Some(ActiveEncounter {
        encounter_id: dungeon_id,
        instance_id: 1,
        phase: EncounterPhase::Fighting,
        return_location: character_at_for(guid, OPEN_WORLD, [0.0, 0.0, 0.0]),
        enemies: rows
            .iter()
            .map(|actor| EnemyState {
                guid: actor["guid"].as_u64().unwrap(),
                health: u32::try_from(actor["max_health"].as_u64().unwrap()).unwrap(),
                position: serde_json::from_value(actor["position"].clone()).unwrap(),
                dormant: false,
            })
            .collect(),
        material_nodes: Default::default(),
        run_save: None,
    });
    let kinds = rows
        .iter()
        .map(|actor| {
            (
                actor["guid"].as_u64().unwrap(),
                u32::try_from(actor["definition_id"].as_u64().unwrap()).unwrap(),
            )
        })
        .collect();
    (dungeon_id, kinds)
}

/// Swing the 36/10 basic attack at `target` until the step moves or the swings run out.
fn fight_until_counted(game: &mut Gameplay, character: &CharacterState, target: u64) -> Vec<u32> {
    let mut now = 1_000;
    for _ in 0..200 {
        now += 700;
        let packet = encode_client_request_start_ability(1, 0, Target::Guid(target));
        let out = send(game, character, &packet, now);
        let gone = out.replies.iter().any(|packet| {
            has_family(packet, 35, 3, None) && packet.get(6..14) == Some(&target.to_le_bytes()[..])
        });
        if gone || counts(game, QUEST) != [0] {
            break;
        }
    }
    counts(game, QUEST)
}

/// Kill the first enemy of the fixture's dungeon with a quest whose step names fight
/// `in_fight(dungeon id)`; returns the step's count.
fn dungeon_kill(in_fight: impl Fn(u32) -> u32) -> Vec<u32> {
    let probe = Fixture::for_character(A);
    let dungeon_id = read_json(&probe.path().join("encounters.json"))["dungeons"][0]["id"]
        .as_u64()
        .unwrap() as u32;
    let fixture = fixture(
        vec![goal(
            1,
            json!({"kind": "defeat", "in_fight": in_fight(dungeon_id), "count": 1}),
        )],
        &[],
    );
    let mut saved = state(&fixture, A, BRAWLER);
    let (_, kinds) = enter_dungeon(&mut saved, &fixture, A);
    let mut game = fixture.game_as(A, Some(saved));
    let dungeon = read_json(&fixture.path().join("encounters.json"));
    let enemy = &dungeon["dungeons"][0]["enemies"][0];
    let position: [f32; 3] = serde_json::from_value(enemy["position"].clone()).unwrap();
    let zone = dungeon["dungeons"][0]["zone"]["zone_id"].as_u64().unwrap() as u32;
    let character = character_at_for(A, zone, position);
    game.initialize_world(&character, 0).unwrap();
    fight_until_counted(&mut game, &character, kinds[0].0)
}

#[test]
fn defeat_in_a_fight_counts_kills_inside_that_fight_only() {
    assert_eq!(
        dungeon_kill(|dungeon| dungeon),
        [1],
        "a kill inside the named fight counts"
    );
    assert_eq!(
        dungeon_kill(|dungeon| dungeon + 1),
        [0],
        "the same kill does not count for another fight"
    );
}

/// King of the Ring's gate at Cobblestone, its battle and arena (`field_battles.json` 12400).
const RING: u32 = 12_400;
const GATE: u64 = 100_000_124_000;
const ARENA_ZONE: u32 = 9_600;
const ARENA_ARRIVAL: [f32; 3] = [136.0, -0.5, 155.0];

#[test]
fn entering_a_fight_completes_the_enter_step_and_the_win_the_next() {
    let fixture = fixture(
        vec![
            goal(1, json!({"kind": "enter_fight", "fight_id": RING})),
            goal(2, json!({"kind": "complete_dungeon", "encounter_id": RING})),
        ],
        &[],
    );
    let mut at = character_at_for(A, OPEN_WORLD, npc_quest_chain::ring_gate_position());
    let mut game = fixture.game_as(A, Some(state(&fixture, A, BRAWLER)));
    game.initialize_world(&at, 0).unwrap();
    game.set_dev_tools(true);
    game.set_role(AccountRole::Admin);
    assert_eq!(
        counts(&game, QUEST),
        [0, 0],
        "standing at the gate is not entering"
    );

    // Gate -> 41/114 start screen -> 41/108 Go -> the arena's zone ready.
    let screen = interact(&mut game, &at, GATE, 1_100);
    let details = screen
        .replies
        .iter()
        .find(|packet| packet.starts_with(&[41, 0, 114, 0]))
        .cloned()
        .expect("the gate opens the 41/114 start screen");
    let mut go = vec![41, 0, 108, 0];
    go.extend(&details[4..12]);
    go.extend(0_u64.to_le_bytes());
    let zoned = send(&mut game, &at, &go, 1_200);
    assert_eq!(zoned.zoning.expect("Go zones").zone_id, ARENA_ZONE);
    assert_eq!(counts(&game, QUEST), [0, 0], "Go alone is not inside yet");
    at.zone_id = ARENA_ZONE;
    at.position = ARENA_ARRIVAL;
    let loaded = game.initialize_world(&at, 1_300).unwrap();
    assert_eq!(
        counts(&game, QUEST),
        [1, 0],
        "the loaded arena is the entry"
    );
    assert!(objective_complete(&loaded, QUEST, 1));

    // A reconnect into the running fight is not a second entry and not a win.
    game.initialize_world(&at, 1_350).unwrap();
    assert_eq!(counts(&game, QUEST), [1, 0]);

    let won = send(&mut game, &at, &chat::local_request("realm win"), 1_400);
    assert_eq!(
        counts(&game, QUEST),
        [1, 1],
        "the win is the fight's `Won` fact"
    );
    assert!(objective_update(&won, QUEST, 2, 1));
    assert_eq!(quest_status(&game, QUEST), QuestStatus::Active);
}

fn kill_of(kind: u32) -> QuestEvent {
    QuestEvent::Kill {
        fact: KillFact {
            kind,
            guid: 1,
            rank: Rank::Normal,
            tags: Vec::new(),
            zone: OPEN_WORLD,
            area: None,
            fight: None,
            solo: true,
            job: BRAWLER as u32,
            ability: None,
            item: None,
        },
    }
}

/// The shipped quests this piece must leave working: `defeat` steps and `complete_dungeon`
/// steps (`data/content/quests`), as (quest, step index, target). Slices, so a quest that
/// moves between them (L1193: Local Hero is won in fight 14080) changes no length pin.
const SHIPPED_DEFEATS: &[(u32, usize, u32)] = &[
    (3_000_009, 0, 3_156),
    (3_000_010, 0, 920_001),
    (3_000_029, 1, 3_156),
    (3_110_002, 0, 930_096),
];
const SHIPPED_DUNGEONS: &[(u32, usize, u32)] = &[
    (3_000_024, 0, 14_080),
    (3_000_032, 0, 12_340),
    (3_030_005, 1, RING), // Honor Lost: enter, win, return to Carlos.
];

/// The shipped catalogue with `quest` active and every step before `step` done.
fn shipped_engine_at(quest: u32, step: usize) -> QuestEngine {
    let engine = QuestEngine::from_split_content(&content_dir(), A, eligibility(), None).unwrap();
    let mut state = engine.state().clone();
    let required: Vec<u32> = engine_required(&engine, quest);
    let counts = required
        .iter()
        .enumerate()
        .map(|(index, required)| if index < step { *required } else { 0 })
        .collect();
    state.quests.insert(
        quest,
        QuestProgress {
            status: QuestStatus::Active,
            counts,
        },
    );
    QuestEngine::from_split_content(&content_dir(), A, eligibility(), Some(state)).unwrap()
}

fn hunt_kill(kind: u32, fight: u32, job: u32) -> QuestEvent {
    let QuestEvent::Kill { mut fact } = kill_of(kind) else { unreachable!() };
    fact.fight = Some(fight);
    fact.job = job;
    QuestEvent::Kill { fact }
}

#[test]
fn warrior_warm_up_needs_warrior_defeats_and_rites_wait_for_morninglory() {
    let mut warm = shipped_engine_at(3150002, 0);
    for (kind, fight, job) in [(3592, 14055, 32), (46032, 14013, 32), (46032, 14055, 35), (34050, 14055, 35)] {
        warm.on_event(hunt_kill(kind, fight, job)).unwrap();
    }
    assert_eq!(warm.progress(3150002).unwrap().counts, [0, 0]);
    for kind in [46032, 34050, 46032, 46032] {
        warm.on_event(hunt_kill(kind, 14055, 32)).unwrap();
    }
    assert_eq!(warm.progress(3150002).unwrap().counts, [3, 0]);

    let mut rites = shipped_engine_at(3150003, 0);
    rites.on_event(hunt_kill(950031, 14013, 32)).unwrap();
    assert_eq!(rites.progress(3150003).unwrap().counts, [0, 0, 0]);
    let mut rites = shipped_engine_at(3150003, 1);
    for (kind, fight, job) in [(930073, 14013, 32), (950032, 14013, 32), (950033, 14013, 32),
                               (950031, 14055, 32), (950031, 14013, 2)] {
        rites.on_event(hunt_kill(kind, fight, job)).unwrap();
    }
    assert_eq!(rites.progress(3150003).unwrap().counts, [1, 0, 0]);
    for _ in 0..7 { rites.on_event(hunt_kill(950031, 14013, 32)).unwrap(); }
    let saved = serde_json::from_slice(&serde_json::to_vec(rites.state()).unwrap()).unwrap();
    let mut rites = QuestEngine::from_split_content(&content_dir(), A, eligibility(), Some(saved)).unwrap();
    assert_eq!(rites.progress(3150003).unwrap().counts, [1, 7, 0]);
    rites.on_event(hunt_kill(950031, 14013, 32)).unwrap();
    assert_eq!(rites.progress(3150003).unwrap().counts, [1, 8, 0]);
}

#[test]
fn archer_hunts_require_the_right_job_target_and_instance() {
    for (id, step, fight, kind, other) in [
        (3010005, 0, 14076, 1638, 3491), // Fumblers, not the Bumbler boss.
        (3010007, 0, 14010, 1294, 950022), // Boomers share the model, not the credit.
        (3010008, 0, 14010, 1294, 950022),
        (3010011, 0, 14010, 1294, 950022),
        (3010026, 0, 14050, 3148, 1405098), // Sleepy Trainer is a separate side encounter.
        (3010027, 2, 14011, 950023, 930068), // not the boss
        (3010033, 0, 14119, 1411901, 425), // The outdoor model is not a duel victory.
        (3010034, 0, 14008, 1400807, 3115), // Not Roughguards.
    ] {
        let mut engine = shipped_engine_at(id, step);
        let QuestEvent::Kill { mut fact } = kill_of(kind) else { unreachable!() };
        fact.job = ARCHER as u32;
        for event in [
            QuestEvent::KillActorKind { actor_kind_id: kind, count: 1 },
            QuestEvent::Kill { fact },
            hunt_kill(kind, fight, 43),
            hunt_kill(kind, 14012, 35),
            hunt_kill(other, fight, 35),
        ] {
            assert!(!engine.on_event(event).unwrap().changed, "quest {id}");
        }
        engine.on_event(hunt_kill(kind, fight, 35)).unwrap();
        assert_eq!(engine.progress(id).unwrap().counts[step], 1, "quest {id}");
    }
}

#[test]
fn remain_vigilant_shows_one_tracker_but_needs_two_different_bosses() {
    use osfr_tools::quest_engine::{OutboundMessage::Quest, QuestMessage::*};
    const ID: u32 = 3010028;
    for (first, second) in [(1551, 2834), (2834, 1551)] {
        let mut engine = shipped_engine_at(ID, 0);
        assert!(!engine.on_event(hunt_kill(first, 14011, 35)).unwrap().changed);
        let out = engine.on_event(hunt_kill(first, 14012, 35)).unwrap();
        assert!(matches!(out.outbound.as_slice(), [Quest(ObjectiveUpdate { objective_id: 1, current: 1, .. })]));
        let saved = serde_json::from_slice(&serde_json::to_vec(engine.state()).unwrap()).unwrap();
        let mut engine = QuestEngine::from_split_content(&content_dir(), A, eligibility(), Some(saved)).unwrap();
        let mut journal = osfr_tools::startup_selfdata::QuestRecords::default();
        engine.restore_journal(&mut journal, &BTreeSet::new()).unwrap();
        let row = journal.first.iter().find(|r| r.quest_id() == ID).unwrap();
        assert_eq!(row.objectives.len(), 2, "one paired counter and the report");
        let goal = &row.objectives[0];
        assert_eq!(&goal.prefix[4..8], &20472u32.to_le_bytes());
        assert_eq!((goal.key, goal.tail[0], goal.tail[4], goal.tail[8]), (1, 1, 1, 2));
        assert_eq!(row.objectives[1].tail[0], 0, "report remains locked");
        assert!(!engine.on_event(hunt_kill(first, 14012, 35)).unwrap().changed);
        assert!(!engine.on_event(QuestEvent::TalkToNpc { npc_id: 9_000_000_163 }).unwrap().changed);
        let out = engine.on_event(hunt_kill(second, 14012, 35)).unwrap();
        assert!(matches!(out.outbound.as_slice(), [
            Quest(ObjectiveUpdate { objective_id: 1, current: 2, .. }),
            Quest(ObjectiveComplete { objective_id: 1, .. }),
            Quest(ObjectiveActivated { objective_id: 3, .. }),
        ]));
        assert_eq!(engine.progress(ID).unwrap().counts, [1, 1, 0]);
    }
}

#[test]
fn jarvies_blocker_is_the_local_geomancer_on_a_wizard_only() {
    let mut engine = shipped_engine_at(3160014, 2);
    for (fight, job, credit) in [(14078, 12, false), (14118, 43, false), (14118, 12, true)] {
        let QuestEvent::Kill { mut fact } = kill_of(950187) else { unreachable!() };
        fact.job = job;
        fact.fight = Some(fight);
        engine.on_event(QuestEvent::Kill { fact }).unwrap();
        assert_eq!(engine.progress(3160014).unwrap().counts[2], u32::from(credit));
    }
}

/// Every step's required count, read from the shipped record itself.
fn engine_required(engine: &QuestEngine, quest: u32) -> Vec<u32> {
    assert!(engine.is_enabled(quest), "shipped quest {quest} is enabled");
    for entry in fs::read_dir(content_dir().join("quests")).unwrap() {
        let document = read_json(&entry.unwrap().path());
        let Some(record) = document["records"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|record| record["id"] == quest)
        else {
            continue;
        };
        return record["objectives"]
            .as_array()
            .unwrap()
            .iter()
            .map(|goal| {
                ["count", "quantity"]
                    .iter()
                    .find_map(|key| goal[*key].as_u64())
                    .unwrap_or(1) as u32
            })
            .collect();
    }
    panic!("quest {quest} is not in data/content/quests");
}

#[test]
fn archer_departure_tracks_only_farm_vicki_not_the_zoo_or_bristlewood_contacts() {
    const ID: u32 = 3_010_012;
    let mut engine = shipped_engine_at(ID, 0);
    let mut journal = osfr_tools::startup_selfdata::QuestRecords::default();
    engine.restore_journal(&mut journal, &BTreeSet::new()).unwrap();
    let row = journal.first.iter().find(|row| row.quest_id() == ID).unwrap();
    assert_eq!(row.objectives.len(), 1);
    assert_eq!(&row.objectives[0].prefix[4..8], &77638u32.to_le_bytes());
    for npc_id in [9_500_002_005, 9_500_000_229] {
        assert!(!engine.on_event(QuestEvent::TalkToNpc { npc_id }).unwrap().changed);
    }
    assert_eq!(engine.state().pending_turnin, None);
    engine.on_event(QuestEvent::TalkToNpc { npc_id: 9_000_000_230 }).unwrap();
    assert_eq!(engine.state().pending_turnin, Some(ID));
}

#[test]
fn vickis_bow_can_be_recovered_before_the_last_archer_but_is_not_a_report() {
    let mut q = shipped_engine_at(3_010_014, 0);
    let node = "quest-vicki-bow-q3010014";
    assert!(q.wants_node(node));
    q.on_event(QuestEvent::CollectNode { node_type: node.into() }).unwrap();
    assert!(!q.wants_node(node));
    q.on_event(QuestEvent::TalkToNpc { npc_id: 9_000_000_230 }).unwrap();
    assert_eq!(q.progress(3_010_014).unwrap().counts, [0, 1, 0]);
    assert_eq!(q.state().pending_turnin, None);
}

#[test]
fn oakhearts_heart_keeps_four_shaman_kills_across_unfinished_trails_and_pays_once() {
    use npc_quest_chain::{
        ZoneQuest, ZoneQuests, assert_packet_changes_nothing, enemy_hp, offer, pending_turnin,
        profile_xp, quest_end_reply, seed_active_profile,
    };
    use osfr_tools::encounter::director;

    const HEART: u32 = 3_958_562;
    const OAKHEART: u64 = 9_500_000_188;
    let map = ZoneQuests { default_file: "briarwood.json", files: &[], runtime: &[] };
    let quest = ZoneQuest {
        id: HEART, giver: OAKHEART, card: [16593, 24803, 16671], steps: &[],
        turnin: OAKHEART, end_text: 16676, coins: 45, xp: 0, profile_xp: 0,
    };
    let fixture = Fixture::new().with_bulk_quests();
    quest_battle::add_battles(&fixture);
    for file in ["weapon_kits.json", "combat_wire.json", "power_ups.json"] {
        fixture.copy_content(file);
    }
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, BRAWLER, &[]);
    state.profiles.as_mut().unwrap().experience.insert(BRAWLER, 1_400);
    quest_loadout::equip_weapon(&mut state, BRAWLER);
    let mut game = fixture.game(Some(state));
    let oak = map.at(A, OAKHEART);
    let mut now = 1_000;
    game.initialize_world(&oak, now).unwrap();
    now += 10;
    map.accept(&mut game, A, &quest, &mut now);
    let fights = director::load_dir(&content_dir()).unwrap();
    let trail = fights.iter().find(|f| f.id == 13050).unwrap();
    let door = character_at_for(A, OPEN_WORLD, [-546.12, -39.05, 2591.94]);
    let shaman = trail.guid(Some(trail.roster.iter().position(|s| s.key == "ramp_1").unwrap()));
    let defeat = |game: &mut Gameplay, arena: &mut CharacterState, now: &mut u64, guid| {
        let enemy = game.state().encounter.unwrap().active.unwrap().enemies.into_iter()
            .find(|e| e.guid == guid && e.health > 0 && !e.dormant).unwrap();
        let lethal = quest_battle::kill_target(game, arena, now, &enemy);
        assert_eq!(enemy_hp(&lethal.replies, guid), Some(0));
    };
    for visit in 1..=4 {
        let mut arena = quest_battle::enter(&mut game, &door, 100_003_000_050, HEART, &mut now);
        if visit == 1 {
            // Summoners have the same model as the Shaman, not the same pouch.
            for key in ["south_1", "west_1", "spur_1", "ridge_1", "rise_1"] {
                let i = trail.roster.iter().position(|s| s.key == key).unwrap();
                defeat(&mut game, &mut arena, &mut now, trail.guid(Some(i)));
                assert_eq!(counts(&game, HEART), [0, 0], "{key} is a Summoner");
            }
        }
        defeat(&mut game, &mut arena, &mut now, shaman);
        assert_eq!(counts(&game, HEART), [visit, 0]);
        let run = game.state().encounter.unwrap().active.unwrap();
        assert_eq!(run.phase, EncounterPhase::Fighting);
        let balance = |game: &Gameplay| (game.inventory_state().coins, profile_xp(game, BRAWLER));
        let before = balance(&game);
        // LeaveMiniGameOrEncounter carries a zero encounter and the current instance.
        // A partial hunt retains the pouch, not a victory or a wheel spin.
        let mut leave = vec![41, 0, 109, 0, 0, 0, 0, 0];
        leave.extend(run.instance_id.to_le_bytes());
        now += 100;
        let left = send(&mut game, &arena, &leave, now);
        let over = left.replies.iter().position(|p| p.starts_with(&[39, 0, 18])).unwrap();
        let remove = left.replies.iter().position(|p| p.starts_with(&[39, 0, 19])).unwrap();
        let close = left.replies.iter().position(|p| p.starts_with(&[41, 0, 121, 0])).unwrap();
        assert!(over < remove && remove < close);
        assert_eq!(left.replies[over][15], 0);
        assert!(!left.replies.iter().any(|p| p.starts_with(&[39, 0, 45])));
        let back = left.zoning.unwrap();
        assert_eq!((back.zone_id, back.position), (OPEN_WORLD, door.position));
        assert!(game.state().encounter.unwrap().active.is_none());
        assert_eq!(balance(&game), before);
        now += 100;
        game.initialize_world(&door, now).unwrap();
        if visit == 3 {
            game = fixture.save_and_reload(&game, &door);
            now += 100;
            game.initialize_world(&door, now).unwrap();
            now += 10;
            map.talk(&mut game, A, OAKHEART, now);
            assert_eq!(pending_turnin(&game), None);
            now += 10;
            assert_packet_changes_nothing(&mut game, &oak, &quest_end_reply(HEART), now, "three pouches");
        }
        assert_eq!(counts(&game, HEART), [visit, 0]);
    }
    let potions = |game: &Gameplay, id| game.inventory_state().items.iter()
        .filter(|item| item.definition_id == id).map(|item| item.count).sum::<u32>();
    let before = potions(&game, 3084);
    now += 10;
    map.turn_in(&mut game, A, &quest, BRAWLER, &mut now);
    assert_eq!(potions(&game, 3084), before + 5);
    let paid = fixture.paid_save(&game, &oak, HEART, 1, "Oakheart");
    let mut game = fixture.game(Some(paid));
    game.initialize_world(&oak, now).unwrap();
    assert_packet_changes_nothing(&mut game, &oak, &quest_end_reply(HEART), now + 10, "paid heart");
    assert_eq!(potions(&game, 3084), before + 5);

    const CORES: u32 = 3_958_563;
    let cores = ZoneQuest {
        id: CORES, giver: OAKHEART, card: [16681, 24804, 16682], steps: &[],
        turnin: OAKHEART, end_text: 9607, coins: 45, xp: 0, profile_xp: 0,
    };
    now += 20;
    map.accept(&mut game, A, &cores, &mut now);
    let caverns = fights.iter().find(|f| f.id == 14003).unwrap();
    let guid = |key: &str| caverns.guid(Some(caverns.roster.iter().position(|s| s.key == key).unwrap()));
    let door = character_at_for(A, OPEN_WORLD, [-39.8, 0., 2904.15]);
    let mut expected = [0; 5];
    for stops in [3, 4] {
        let mut arena = quest_battle::enter(&mut game, &door, 100_003_000_006, CORES, &mut now);
        for (i, (retreat, elemental)) in [
            ("basin", "earth"), ("rise", "water"), ("fork", "fire"), ("bridge", "air"),
        ].into_iter().take(stops).enumerate() {
            let run = game.state().encounter.unwrap().active.unwrap();
            assert!(run.enemies.iter().any(|e| e.guid == guid(elemental) && e.dormant), "{elemental}");
            defeat(&mut game, &mut arena, &mut now, guid(retreat));
            assert_eq!(counts(&game, CORES), expected, "{retreat} is a retreat, not a core");
            defeat(&mut game, &mut arena, &mut now, guid(elemental));
            expected[i] = 1;
            assert_eq!(counts(&game, CORES), expected, "{elemental}");
        }
        // Even the fourth core is not the final Hailstorm or a dungeon victory.
        let run = game.state().encounter.unwrap().active.unwrap();
        assert_eq!(run.phase, EncounterPhase::Fighting);
        let boss = run.enemies.iter().find(|e| e.guid == guid("boss")).unwrap();
        assert_eq!(boss.dormant, stops == 3);
        assert!(boss.health > 0);
        let balance = (game.inventory_state().coins, profile_xp(&game, BRAWLER));
        quest_battle::leave(&mut game, &arena, &mut now);
        assert_eq!((game.inventory_state().coins, profile_xp(&game, BRAWLER)), balance);
        assert!(game.state().encounter.unwrap().active.is_none());
        if stops == 3 {
            game = fixture.save_and_reload(&game, &door);
            now += 100;
            game.initialize_world(&door, now).unwrap();
            now += 10;
            map.talk(&mut game, A, OAKHEART, now);
            assert_eq!(pending_turnin(&game), None);
            now += 10;
            assert_packet_changes_nothing(&mut game, &oak, &quest_end_reply(CORES), now, "three cores");
        }
        assert_eq!(counts(&game, CORES), expected);
    }
    let before = potions(&game, 3021);
    now += 10;
    map.turn_in(&mut game, A, &cores, BRAWLER, &mut now);
    assert_eq!(potions(&game, 3021), before + 5);
    let paid = fixture.paid_save(&game, &oak, CORES, 1, "Bigger, Better Heart");
    let mut game = fixture.game(Some(paid));
    game.initialize_world(&oak, now).unwrap();
    assert_packet_changes_nothing(&mut game, &oak, &quest_end_reply(CORES), now + 10, "paid cores");
    assert_eq!(potions(&game, 3021), before + 5);
    offer(&mut game, &oak, OAKHEART, 3_958_564, now + 20);
}

const CONTRACT: u32 = 3_090_028;
const TRAINING: u32 = 3_090_027;
const BETH: u64 = 9_000_000_023;
const MEDIC: u32 = 11;

fn cheap_clients_fixture() -> Fixture {
    let fixture = Fixture::new().with_bulk_quests();
    // Global.Text 388377–381, 388676–679, 388281; ZAM 5011ef2b and ae517db5.
    // The repeat interval isn't documented. Simulate a day here, not in shipped content.
    fixture.patch_quest("medic.json", CONTRACT, |q| {
        q["enabled"] = json!(true);
        q["title_string_id"] = json!(388677);
        q["intro_text_string_id"] = json!(388676);
        q["description_string_id"] = json!(388377);
        q["end_text_string_id"] = json!(388679);
        q["members_only"] = json!(true);
        q["job"] = json!(MEDIC);
        q["min_level"] = json!(15);
        q["repeatable"] = json!(true);
        q["repeat_hours"] = json!(24);
        q["rewards"][0]["coins"] = json!(30);
        q["objectives"] = json!([
            goal(1, json!({"kind":"defeat","text_string_id":388378,"model_id":930011,
                "in_fight":14026,"count":1,"with":{"job":MEDIC}})),
            goal(2, json!({"kind":"defeat","text_string_id":388380,"model_id":1407202,
                "in_fight":14072,"count":25,"with":{"job":MEDIC,"tag":"hatched"}})),
            goal(3, json!({"kind":"talk_to_npc","text_string_id":388281,"npc_id":BETH}))
        ]);
    });
    fixture
}

#[test]
fn cheap_clients_requires_the_referral_and_only_pays_for_hatched_spiders() {
    use osfr_tools::{inventory::Inventory, rewards::RewardState};

    let fixture = cheap_clients_fixture();
    let load = |state, member, level| {
        let mut who = eligibility();
        who.member = member;
        who.job_levels.insert("medic".into(), level);
        QuestEngine::from_split_content(&fixture.quest_catalogue(), A, who, Some(state)).unwrap()
    };
    let initial = QuestEngine::from_split_content(&fixture.quest_catalogue(), A, eligibility(), None).unwrap();
    let mut state = initial.state().clone();
    assert!(!load(state.clone(), true, 15).can_offer(CONTRACT, BETH));
    state.quests.insert(TRAINING, QuestProgress { status: QuestStatus::Completed, counts: vec![1, 1] });
    assert!(load(state.clone(), true, 20).can_offer(CONTRACT, BETH));
    state.quests.insert(TRAINING, QuestProgress { status: QuestStatus::Active, counts: vec![0, 0] });
    assert!(!load(state.clone(), false, 15).can_offer(CONTRACT, BETH));
    assert!(!load(state.clone(), true, 14).can_offer(CONTRACT, BETH));
    let mut q = load(state, true, 15);
    assert!(q.offer(CONTRACT, BETH).changed);
    assert!(q.accept(CONTRACT).denial.is_none());
    let spider = |id, job, tag: &str| {
        let QuestEvent::Kill { mut fact } = hunt_kill(1407202, 14072, job) else { unreachable!() };
        fact.guid = id;
        fact.tags.push(tag.into());
        QuestEvent::Kill { fact }
    };
    for wrong in [
        hunt_kill(930011, 13072, MEDIC), hunt_kill(930011, 14026, 43),
        spider(1, MEDIC, "actor:web_1"), spider(2, MEDIC, "unhatched"),
        spider(3, 43, "hatched"),
    ] {
        q.on_event(wrong).unwrap();
    }
    assert_eq!(q.progress(CONTRACT).unwrap().counts, [0, 0, 0]);
    for id in 10..34 {
        q.on_event(spider(id, MEDIC, "hatched")).unwrap();
    }
    q.on_event(QuestEvent::TalkToNpc { npc_id: BETH }).unwrap();
    assert_eq!(q.progress(CONTRACT).unwrap().counts, [0, 24, 0]);
    let bytes = serde_json::to_vec(q.state()).unwrap();
    let mut q = load(serde_json::from_slice(&bytes).unwrap(), true, 15);
    q.on_event(hunt_kill(930011, 14026, MEDIC)).unwrap();
    assert_eq!(q.progress(CONTRACT).unwrap().counts, [1, 24, 0]);
    assert!(!q.begin_turnin(CONTRACT, BETH).changed);
    q.on_event(spider(34, MEDIC, "hatched")).unwrap();
    assert_eq!(q.progress(CONTRACT).unwrap().counts, [1, 25, 0]);
    assert_eq!(q.state().pending_turnin, None);
    q.on_event(QuestEvent::TalkToNpc { npc_id: BETH }).unwrap();
    assert_eq!(q.state().pending_turnin, Some(CONTRACT));
    let mut profiles = Gameplay::load(fixture.path(), None).unwrap().state().profiles.unwrap();
    profiles.unlocked.insert(11);
    profiles.active = 11;
    let rewards = RewardState::new(Inventory::load(fixture.path(), None).unwrap(), profiles, 100);
    q.set_clock(Some(100_000));
    let (out, paid) = q.finish_turnin(CONTRACT, &rewards).unwrap();
    assert!(out.changed);
    assert_eq!(paid.inventory.state().coins, rewards.inventory.state().coins + 30);
    assert_eq!(paid.profiles.experience[&11], rewards.profiles.experience.get(&11).copied().unwrap_or(0) + 350);
    let (duplicate, after) = q.finish_turnin(CONTRACT, &paid).unwrap();
    assert!(!duplicate.changed);
    assert_eq!(after.inventory.state(), paid.inventory.state());
    assert_eq!(after.profiles, paid.profiles);
    q.set_clock(Some(186_399));
    assert!(!q.can_offer(CONTRACT, BETH));
    q.set_clock(Some(186_400));
    assert!(q.can_offer(CONTRACT, BETH));
}

#[test]
fn cheap_clients_from_callahan_through_both_fights_to_beths_paid_report() {
    use npc_quest_chain::{
        ZoneQuest, ZoneQuests, accept, assert_no_offer, assert_packet_changes_nothing,
        enemy_hp, npc_interact, npc_select, offer, pending_turnin, profile_xp, quest_end_reply,
        seed_active_profile,
    };
    use osfr_tools::{encounter::{director, wire}, game_rules::{GameRuleSet, MembershipState}};

    const CALLAHAN: u64 = 9_000_000_072;
    const BETHS_TASKS: u32 = 3_090_014;
    let map = ZoneQuests {
        default_file: "seaside.json", files: &[(BETH, "sanctuary.json")], runtime: &[],
    };
    let contract = ZoneQuest {
        id: CONTRACT, giver: BETH, card: [388677, 388676, 388377], steps: &[],
        turnin: BETH, end_text: 388679, coins: 30, xp: 350, profile_xp: 350,
    };
    let fixture = cheap_clients_fixture();
    quest_battle::add_battles(&fixture);
    for file in ["weapon_kits.json", "combat_wire.json", "power_ups.json"] {
        fixture.copy_content(file);
    }
    // A rank-15 save through Omitted Admission. Neither Beth contract has been taken.
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, 11, &[]);
    state.profiles.as_mut().unwrap().experience.insert(11, 1_400);
    quest_loadout::equip_weapon(&mut state, 11);
    seed_quest(&mut state, 3_090_013, QuestStatus::Completed, &[1, 1, 1]);
    seed_quest(&mut state, 3_090_026, QuestStatus::Completed, &[1, 1]);
    let doctor = map.at(A, CALLAHAN);
    let beth = map.at(A, BETH);
    let mut game = fixture.game(Some(state));
    let mut now = 1_000;
    game.initialize_world(&doctor, now).unwrap();
    offer(&mut game, &doctor, CALLAHAN, TRAINING, now + 10);
    accept(&mut game, &doctor, TRAINING, now + 20);
    // Two fresh contracts: Beth offers the earlier one first without taking the rank report.
    offer(&mut game, &beth, BETH, BETHS_TASKS, now + 30);
    accept(&mut game, &beth, BETHS_TASKS, now + 40);
    assert_eq!(counts(&game, TRAINING), [1, 0]);
    now += 50;
    game.set_game_rules(GameRuleSet::new(MembershipState::new(false, None), Default::default()));
    assert_no_offer(&mut game, &beth, BETH, &mut now, "members only");
    game.set_game_rules(GameRuleSet::default());
    now += 10;
    map.accept(&mut game, A, &contract, &mut now);
    assert_eq!(counts(&game, CONTRACT), [0, 0, 0]);

    let fights = director::load_dir(&content_dir()).unwrap();
    let mines = fights.iter().find(|f| f.id == 14072).unwrap();
    let door = character_at_for(A, OPEN_WORLD, [-2590.25, -15.13, 1031.75]);
    let mut arena = quest_battle::enter(&mut game, &door, 100_003_000_065, CONTRACT, &mut now);
    // Injure can kill several spiders per swing. Classify by the opening roster,
    // not the quest's tag, and reconcile every lethal HP packet with the arena.
    let brood: std::collections::HashMap<_, _> = mines.roster.iter().enumerate()
        .filter(|(_, s)| s.definition_id == 1407202)
        .map(|(i, s)| (mines.guid(Some(i)), s.start))
        .collect();
    let mut deaths = std::collections::HashSet::new();
    let mut hatched = 0u32;
    let eggs = mines.roster.iter().filter(|s| s.key.ends_with("_egg1")).map(|s| Some(s.spot));
    for spot in std::iter::once(None).chain(eggs) {
        if let Some(at) = spot {
            arena.position = at;
            for delay in [100, 1200, 600] {
                now += delay;
                game.tick(&arena, now).unwrap();
                assert_eq!(counts(&game, CONTRACT), [0, hatched.min(25), 0], "hatching is not a kill");
            }
        }
        let mut active = game.state().encounter.unwrap().active.unwrap();
        while let Some(target) = active.enemies.iter()
            .find(|e| !e.dormant && e.health > 0 && brood.contains_key(&e.guid))
        {
            let guid = target.guid;
            arena.position = target.position;
            now += 100;
            send(&mut game, &arena, &npc_interact(guid), now);
            let attack = npc_select(guid, 103);
            for _ in 0..100 {
                now += 700;
                let hit = send(&mut game, &arena, &attack, now);
                let after = game.state().encounter.unwrap().active.unwrap();
                for enemy in active.enemies.iter().filter(|e| !e.dormant && e.health > 0) {
                    let Some(&standing) = brood.get(&enemy.guid) else { continue };
                    let dead = after.enemies.iter().any(|e| e.guid == enemy.guid && e.health == 0);
                    assert_eq!(enemy_hp(&hit.replies, enemy.guid) == Some(0), dead, "{}", enemy.guid);
                    if dead {
                        assert!(deaths.insert(enemy.guid));
                        if !standing { hatched += 1; }
                    }
                }
                assert_eq!(counts(&game, CONTRACT), [0, hatched.min(25), 0], "swing at {guid}");
                active = after;
                if deaths.contains(&guid) { break; }
            }
            assert!(deaths.contains(&guid), "no lethal packet for {guid}");
            if hatched > 25 { break; }
        }
        if spot.is_none() {
            assert_eq!(deaths.len(), 4);
            assert_eq!(hatched, 0);
        }
        if hatched > 25 { break; }
    }
    assert!(hatched > 25, "a further kill must leave the counter capped");
    quest_battle::leave(&mut game, &arena, &mut now);
    game = fixture.reload_serialized(&game);
    now += 10;
    game.initialize_world(&beth, now).unwrap();
    assert_eq!(counts(&game, CONTRACT), [0, 25, 0]);
    now += 10;
    npc_quest_chain::talk(&mut game, &beth, BETH, now);
    assert_eq!(pending_turnin(&game), None);

    let grave = fights.iter().find(|f| f.id == 14026).unwrap();
    let gate = character_at_for(A, OPEN_WORLD, [-2337.7, -32.4, 1253.7]);
    let mut arena = quest_battle::enter(&mut game, &gate, 100_003_000_062, CONTRACT, &mut now);
    let lord = grave.guid(Some(grave.roster.iter().position(|s| s.key == "lord").unwrap()));
    let bones: Vec<_> = grave.roster.iter().enumerate()
        .filter(|(_, s)| s.definition_id == 1402601).map(|(i, _)| grave.guid(Some(i))).collect();
    assert_eq!(bones.len(), 9);
    let mut linked = std::collections::HashSet::new();
    for point in ["first", "second", "third"] {
        arena.position = grave.points[point][0];
        for delay in [100, 1800, 400] {
            now += delay;
            let tick = game.tick(&arena, now).unwrap();
            for &guid in &bones {
                if tick.replies.contains(&wire::attach(guid, 6, 15223, lord)) {
                    assert_eq!(point, "third");
                    assert!(linked.insert(guid));
                }
            }
        }
    }
    assert_eq!(linked.len(), 9, "each living pile has a beam from the lord");
    let actor = |game: &Gameplay, guid| {
        game.state().encounter.unwrap().active.unwrap().enemies.into_iter()
            .find(|e| e.guid == guid).unwrap()
    };
    let attack = npc_select(lord, 103);
    let hit_lord = |game: &mut Gameplay, arena: &mut CharacterState, now: &mut u64| {
        let boss = actor(game, lord);
        assert!(!boss.dormant && boss.health > 0);
        arena.position = boss.position;
        *now += 100;
        send(game, arena, &npc_interact(lord), *now);
        *now += 700;
        let hit = send(game, arena, &attack, *now);
        let remaining = actor(game, lord).health;
        assert_eq!(enemy_hp(&hit.replies, lord), Some(remaining));
        assert!(remaining < boss.health && remaining > 0);
        assert_eq!(counts(game, CONTRACT), [0, 25, 0]);
        boss.health - remaining
    };
    let full = actor(&game, lord).health;
    let shielded = hit_lord(&mut game, &mut arena, &mut now);
    // Observe the actual healing pulse. The same interval without bones must not restore HP.
    let watch_feed = |game: &mut Gameplay, arena: &CharacterState, now: &mut u64, expected| {
        let mut heals = Vec::new();
        for _ in 0..20 {
            *now += 250;
            let tick = game.tick(arena, *now).unwrap();
            if let Some(hp) = enemy_hp(&tick.replies, lord) {
                heals.push(hp);
            }
        }
        assert_eq!(actor(game, lord).health, expected);
        assert_eq!(counts(game, CONTRACT), [0, 25, 0]);
        heals
    };
    assert_eq!(watch_feed(&mut game, &arena, &mut now, full), [full]);
    for &guid in &bones {
        let bone = actor(&game, guid);
        assert!(!bone.dormant && bone.health > 0 && linked.remove(&guid));
        let lethal = quest_battle::kill_target(&mut game, &mut arena, &mut now, &bone);
        assert_eq!(enemy_hp(&lethal.replies, guid), Some(0));
        assert!(lethal.replies.contains(&wire::detach(guid, 6)), "beam remained on {guid}");
        assert_eq!(counts(&game, CONTRACT), [0, 25, 0], "bones are not the lord");
    }
    assert!(linked.is_empty() && bones.into_iter().all(|guid| actor(&game, guid).health == 0));
    let exposed = hit_lord(&mut game, &mut arena, &mut now);
    assert!(exposed > shielded, "the piles did not reduce damage: {shielded} vs {exposed}");
    assert!(watch_feed(&mut game, &arena, &mut now, full - exposed).is_empty());

    // No bone remains to shield or heal the elemental. A full boss can outlast
    // kill_target's 100 attacks; require measurable progress on every hit instead.
    let boss = actor(&game, lord);
    assert!(!boss.dormant && boss.health > 0);
    arena.position = boss.position;
    now += 100;
    send(&mut game, &arena, &npc_interact(lord), now);
    let mut hp = boss.health;
    while hp > 0 {
        now += 700;
        let hit = send(&mut game, &arena, &attack, now);
        let remaining = actor(&game, lord).health;
        assert_eq!(enemy_hp(&hit.replies, lord), Some(remaining), "lord at {hp} HP");
        assert!(remaining < hp, "lord did not lose HP: {hp} -> {remaining}");
        assert_eq!(counts(&game, CONTRACT), [u32::from(remaining == 0), 25, 0]);
        hp = remaining;
    }
    // Kill credit, the dungeon results and Beth's reward are three different events.
    assert_eq!(game.state().encounter.unwrap().active.unwrap().phase, EncounterPhase::Fighting);
    let payout = |game: &Gameplay| {
        let bag = game.inventory_state();
        let items = [3082, 75075, 75357, 75328].map(|id| {
            bag.items.iter().filter(|i| i.definition_id == id).map(|i| i.count).sum::<u32>()
        });
        (bag.coins, profile_xp(game, 11), items)
    };
    let mut expected = payout(&game);
    arena.position = grave.exit_spot();
    now += 500;
    let win = send(&mut game, &arena, &npc_interact(grave.guid(None)), now);
    assert_eq!(game.state().encounter.unwrap().active.unwrap().phase, EncounterPhase::Won);
    let result = |sub| win.replies.iter().find(|p| {
        p.starts_with(&[39, 0, sub]) && p[3..7] == 14026i32.to_le_bytes()
            && p[11..15] == 14026i32.to_le_bytes()
    }).unwrap();
    assert_eq!(result(18)[15], 1);
    assert!(result(45).len() > 15);
    expected.0 += 25;
    expected.1 += 32;
    match (now % 5) as usize {
        4 => expected.0 += 1,
        slot => expected.2[slot] += if slot == 0 { 3 } else { 1 },
    }
    assert_eq!(payout(&game), expected, "base battle reward and one Medic wheel slot");
    quest_battle::leave(&mut game, &arena, &mut now);
    assert_eq!(payout(&game), expected, "closing results cannot pay twice");
    assert_eq!(counts(&game, CONTRACT), [1, 25, 0], "exit cannot report to Beth");
    now += 10;
    map.turn_in(&mut game, A, &contract, 11, &mut now);
    let paid = fixture.paid_save(&game, &beth, CONTRACT, 1, "Medic");
    let mut game = fixture.game(Some(paid));
    game.initialize_world(&beth, now).unwrap();
    assert_packet_changes_nothing(&mut game, &beth, &quest_end_reply(CONTRACT), now + 10, "duplicate Beth report");
    assert_eq!(counts(&game, BETHS_TASKS), [0, 0, 0]);
    assert_eq!(quest_status(&game, TRAINING), QuestStatus::Active);
}

#[test]
fn contracts_credit_later_targets_first_but_do_not_open_the_report_early() {
    for (id, kind, fight, job, expected) in [
        (3_010_010, 1300352, 12370, 35, vec![0, 0, 0, 1, 0]),
        (3_010_031, 1401201, 14012, 35, vec![0, 1, 0]),
        (3_110_008, 2529, 12365, 2, vec![0, 1, 0]),
        (3_160_018, 1404503, 14045, 12, vec![0, 0, 1, 0]),
        (3_160_025, 1404702, 14047, 12, vec![0, 1, 0]),
    ] {
        let mut engine = shipped_engine_at(id, 0);
        let QuestEvent::Kill { mut fact } = kill_of(kind) else { unreachable!() };
        fact.fight = Some(fight);
        if matches!(job, 12 | 35) {
            assert!(!engine.on_event(QuestEvent::Kill { fact: fact.clone() }).unwrap().changed);
        }
        fact.job = job;
        engine.on_event(QuestEvent::Kill { fact }).unwrap();
        engine.on_event(QuestEvent::TalkToNpc { npc_id: 9_500_000_360 }).unwrap();
        assert_eq!(engine.progress(id).unwrap().counts, expected, "contract {id}");
        assert_eq!(engine.state().pending_turnin, None);
    }
}

#[test]
fn a_delinquent_credits_only_the_matching_job_inside_the_club() {
    let (jones, eddie) = (3_030_007, 3_010_010);
    let mut state = shipped_engine_at(jones, 0).state().clone();
    state.quests.insert(eddie, QuestProgress { status: QuestStatus::Active, counts: vec![0; 5] });
    let mut q = QuestEngine::from_split_content(&content_dir(), A, eligibility(), Some(state)).unwrap();
    let QuestEvent::Kill { mut fact } = kill_of(4154) else { unreachable!() };
    assert!(!q.on_event(QuestEvent::Kill { fact: fact.clone() }).unwrap().changed);
    fact.fight = Some(14017);
    q.on_event(QuestEvent::Kill { fact: fact.clone() }).unwrap();
    assert_eq!(q.progress(jones).unwrap().counts, [1, 0]);
    assert_eq!(q.progress(eddie).unwrap().counts, [0; 5]);
    fact.job = 35;
    fact.guid += 1;
    q.on_event(QuestEvent::Kill { fact }).unwrap();
    assert_eq!(q.progress(jones).unwrap().counts, [1, 0]);
    assert_eq!(q.progress(eddie).unwrap().counts, [1, 0, 0, 0, 0]);
}

#[test]
fn old_jones_and_hilforn_saves_keep_earned_steps_but_not_unmade_reports() {
    let (jones, rank) = (3_030_007, 3_010_009);
    let mut state = shipped_engine_at(jones, 0).state().clone();
    state.quests.get_mut(&jones).unwrap().counts = vec![9];
    state.quests.insert(rank, QuestProgress { status: QuestStatus::Active, counts: vec![1, 0] });
    let load = |state| QuestEngine::from_split_content(&content_dir(), A, eligibility(), Some(state)).unwrap();
    let active = load(state.clone());
    assert_eq!(active.progress(jones).unwrap().counts, [9, 0]);
    assert_eq!(active.progress(rank).unwrap().counts, [1, 0, 0]);
    state.quests.get_mut(&jones).unwrap().counts = vec![15];
    state.pending_turnin = Some(jones);
    state.pending_turnin_actor = Some(9_000_000_121);
    state.quests.insert(rank, QuestProgress { status: QuestStatus::Completed, counts: vec![1, 1] });
    let restored = load(state);
    assert_eq!(restored.progress(jones).unwrap().counts, [15, 1]);
    assert_eq!(restored.state().pending_turnin, Some(jones));
    assert_eq!(restored.progress(rank).unwrap().counts, [1; 3]);
    assert_eq!(restored.progress(rank).unwrap().status, QuestStatus::Completed);
}

#[test]
fn existing_yeti_credit_saturates_without_losing_the_other_hunts() {
    let mut state = shipped_engine_at(3_110_008, 0).state().clone();
    for yetis in [19, 25, 26, 36] {
        state.quests.get_mut(&3_110_008).unwrap().counts = vec![20, 11, yetis];
        let engine = QuestEngine::from_split_content(&content_dir(), A, eligibility(), Some(state)).unwrap();
        assert_eq!(engine.progress(3_110_008).unwrap().counts, [20, 11, yetis.min(25)]);
        state = engine.state().clone();
    }
}

#[test]
fn old_petra_rank_saves_keep_the_rank_but_only_prior_reports_cover_fernando() {
    const ID: u32 = 3030021;
    let mut save = shipped_engine_at(ID, 0).state().clone();
    let load = |s| QuestEngine::from_split_content(&content_dir(), A, eligibility(), Some(s)).unwrap();
    for (status, pending, report) in [
        (QuestStatus::Active, false, 0), (QuestStatus::Active, true, 1), (QuestStatus::Completed, false, 1),
    ] {
        save.quests.insert(ID, QuestProgress { status: status.clone(), counts: vec![1, report] });
        save.pending_turnin = pending.then_some(ID);
        save.pending_turnin_actor = pending.then_some(9_000_000_428);
        let restored = load(save.clone());
        let again = load(restored.state().clone());
        assert_eq!(again.progress(ID).unwrap().counts, [1, report, report]);
        assert_eq!(again.progress(ID).unwrap().status, status);
        assert_eq!(again.state().pending_turnin, save.pending_turnin);
    }
}

#[test]
fn hello_fernando_needs_real_brawler_hunts_not_the_gate_or_generic_snakes() {
    const ID: u32 = 3030022;
    let mut q = shipped_engine_at(ID, 0);
    for (kind, fight, job) in [
        (1401001, 14010, 43), (1294, 14010, 35), (4419, 14038, 43), (950100, 14038, 43),
        (950101, 14038, 43), (1403801, 14042, 43), (1403802, 14038, 32),
    ] {
        assert!(!q.on_event(hunt_kill(kind, fight, job)).unwrap().changed);
    }
    for _ in 0..5 { q.on_event(hunt_kill(1403802, 14038, 43)).unwrap(); }
    q.on_event(hunt_kill(1403801, 14038, 43)).unwrap();
    q.on_event(QuestEvent::TalkToNpc { npc_id: 9_500_000_785 }).unwrap();
    assert_eq!(q.progress(ID).unwrap().counts, [0, 1, 4, 0]);
    assert_eq!(q.state().pending_turnin, None);
}
#[test]
fn old_petra_referrals_keep_one_earned_handin_and_never_reopen_paid_history() {
    let (first, second) = (3_030_009, 3_030_019);
    let mut state = shipped_engine_at(first, 0).state().clone();
    state.quests.insert(second, QuestProgress { status: QuestStatus::Active, counts: vec![1] });
    state.selected_quest_id = Some(first);
    state.pending_turnin = Some(second);
    state.pending_turnin_actor = Some(9_000_000_428);
    let load = |s| QuestEngine::from_split_content(&content_dir(), A, eligibility(), Some(s)).unwrap();
    let q = load(state.clone());
    assert!(q.progress(first).is_none());
    assert_eq!(q.state().pending_turnin, Some(second));
    assert_eq!(q.state().selected_quest_id, None);
    state.selected_quest_id = Some(second);
    state.quests.insert(first, QuestProgress { status: QuestStatus::Completed, counts: vec![1] });
    let q = load(state);
    assert_eq!(q.progress(first).unwrap().status, QuestStatus::Completed);
    assert!(q.progress(second).is_none());
    assert_eq!(q.state().pending_turnin, None);
    assert_eq!(q.state().pending_turnin_actor, None);
}

#[test]
fn annes_old_clear_and_new_partial_progress_are_distinct_on_reload() {
    let quest = 3_000_061;
    let mut engine = shipped_engine_at(quest, 0);
    assert!(!engine.on_event(QuestEvent::CompleteDungeon { encounter_id: 12_350 }).unwrap().changed);
    assert!(!engine.on_event(kill_of(930_071)).unwrap().changed);
    for (old, expected) in [
        (vec![0], [0, 0]), (vec![1], [6, 0]), (vec![1, 0], [1, 0]), (vec![5, 0], [5, 0]),
    ] {
        let mut saved = engine.state().clone();
        saved.quests.get_mut(&quest).unwrap().counts = old;
        for _ in 0..2 {
            let restored = QuestEngine::from_split_content(&content_dir(), A, eligibility(), Some(saved)).unwrap();
            assert_eq!(restored.progress(quest).unwrap().counts, expected);
            saved = restored.state().clone();
        }
    }
    let mut saved = engine.state().clone();
    saved.quests.get_mut(&quest).unwrap().counts = vec![1];
    saved.pending_turnin = Some(quest);
    let restored = QuestEngine::from_split_content(&content_dir(), A, eligibility(), Some(saved)).unwrap();
    assert_eq!(restored.progress(quest).unwrap().counts, [6, 1]);
    assert_eq!(restored.state().pending_turnin, Some(quest));
}

#[test]
fn honor_lost_requires_entry_before_one_mongo_win() {
    const HONOR_LOST: u32 = 3_030_005;
    let mut engine = shipped_engine_at(HONOR_LOST, 0);
    let won = || QuestEvent::CompleteDungeon { encounter_id: RING };
    assert!(!engine.on_event(won()).unwrap().changed);
    assert!(!engine.on_event(QuestEvent::EnterFight { fight_id: 12_340 }).unwrap().changed);
    assert_eq!(engine.progress(HONOR_LOST).unwrap().counts, [0, 0, 0]);
    assert!(engine.on_event(QuestEvent::EnterFight { fight_id: RING }).unwrap().changed);
    assert_eq!(engine.progress(HONOR_LOST).unwrap().counts, [1, 0, 0]);
    assert!(engine.on_event(won()).unwrap().changed);
    assert!(!engine.on_event(won()).unwrap().changed);
    assert_eq!(engine.progress(HONOR_LOST).unwrap().counts, [1, 1, 0]);
}

#[test]
fn the_shipped_defeat_and_dungeon_quests_still_count_from_facts() {
    for &(quest, step, kind) in SHIPPED_DEFEATS {
        let mut engine = shipped_engine_at(quest, step);
        // A plain one-kind defeat keeps the kind every save was built on.
        assert_eq!(
            engine.current_objectives(quest)[0].kind,
            ObjectiveKind::KillActorKind {
                actor_kind_id: kind
            },
            "quest {quest}"
        );
        assert!(
            !engine.on_event(kill_of(kind + 1)).unwrap().changed,
            "quest {quest}: another kind counts nothing"
        );
        assert!(
            engine.on_event(kill_of(kind)).unwrap().changed,
            "quest {quest}: its own kind counts from a kill fact"
        );
        assert_eq!(engine.progress(quest).unwrap().counts[step], 1);
    }
    for &(quest, step, fight) in SHIPPED_DUNGEONS {
        let mut engine = shipped_engine_at(quest, step);
        let won = engine
            .on_event(QuestEvent::CompleteDungeon {
                encounter_id: fight,
            })
            .unwrap();
        assert!(won.changed, "quest {quest}: the win counts");
        assert_eq!(engine.progress(quest).unwrap().counts[step], 1);
    }
}

#[test]
fn a_save_with_defeat_progress_loads_and_keeps_counting() {
    // "Fighting the Pack": three of five wolves down, saved before this piece. The save holds
    // counts only, and the step is still a plain kind, so it loads as it was.
    const PACK: u32 = 3_000_009;
    const WOLF: u32 = 3_156;
    let fixture = Fixture::for_character(A).with_field_enemies(&[enemy(0, WOLF, 1)]);
    let mut saved = Gameplay::load(fixture.path(), None).unwrap().state();
    saved.npc_quests = Some(
        QuestEngine::from_split_content(&fixture.quest_catalogue(), A, eligibility(), None)
            .unwrap()
            .state()
            .clone(),
    );
    seed_quest(&mut saved, PACK, QuestStatus::Active, &[3, 0]);
    {
        let profiles = saved.profiles.as_mut().unwrap();
        profiles.active = BRAWLER;
        profiles.unlocked.insert(BRAWLER);
    }
    // Through the serialized form, exactly as a stored character comes back.
    let bytes = serde_json::to_vec(&saved).unwrap();
    let restored: GameplayState = serde_json::from_slice(&bytes).unwrap();
    let mut game = fixture.game_as(A, Some(restored));
    game.initialize_world(&character_at_for(A, OPEN_WORLD, spot(0)), 0)
        .unwrap();
    assert_eq!(
        counts(&game, PACK),
        [3, 0],
        "the saved progress loads unchanged"
    );
    kill(&mut game, 0, &mut 0);
    assert_eq!(counts(&game, PACK), [4, 0], "and the next kill counts");
}

#[test]
fn bad_combat_steps_are_refused_at_load() {
    let cases = [
        (
            json!({"kind": "defeat", "count": 1}),
            "no kind and no place",
        ),
        (
            json!({"kind": "defeat", "model_id": TROLL, "kinds": [BIXIE], "count": 1}),
            "model_id and kinds together",
        ),
        (
            json!({"kind": "defeat", "kinds": [BIXIE, BIXIE], "count": 1}),
            "a repeated kind",
        ),
        (
            json!({"kind": "defeat", "model_id": TROLL, "count": 1, "with": {}}),
            "an empty condition",
        ),
        (
            json!({"kind": "defeat", "model_id": TROLL, "count": 1, "with": {"tag": " "}}),
            "a blank actor tag",
        ),
        (
            json!({"kind": "defeat", "model_id": TROLL, "count": 1, "in_fight": 0}),
            "fight zero",
        ),
        (
            json!({"kind": "defeat", "model_id": BIXIE, "count": 1,
                "field_location": {"name_id": 0, "position": [1, 2, 3]}}),
            "a field with an empty locale id",
        ),
        (
            json!({"kind": "defeat", "model_id": BIXIE, "count": 1,
                "field_location": {"name_id": -1, "position": [1, 2, 3]}}),
            "a negative field locale id",
        ),
        (
            json!({"kind": "defeat", "model_id": BIXIE, "count": 1,
                "field_location": {"name_id": 700_222, "position": [1, 1e100, 3]}}),
            "a field coordinate that overflows f32",
        ),
        (
            json!({"kind": "defeat", "count": 1,
                "field_location": {"name_id": 700_222, "position": [1, 2, 3]}}),
            "a journal destination is not a kill condition",
        ),
        (
            json!({"kind": "use_ability", "ability_id": 441989, "count": 5,
                "field_location": {"name_id": 0, "position": [1, 2, 3]}}),
            "an unnamed ability destination",
        ),
        (json!({"kind": "enter_fight", "fight_id": 0}), "fight zero"),
        (
            json!({"kind": "fight_goal", "fight_id": RING, "goal": "", "count": 1}),
            "an unnamed goal",
        ),
        (
            json!({"kind": "fight_goal", "fight_id": RING, "goal": "hold", "count": 0}),
            "a zero count",
        ),
        (
            json!({"kind": "interact_actor", "actor_guid": 5, "actor_kind_id": TROLL}),
            "a kind on an unguarded click",
        ),
        (
            json!({"kind": "interact_actor", "guarded": true}),
            "a captive with no target",
        ),
        (
            json!({"kind": "interact_actor", "guarded": true, "actor_guid": 5, "count": 3}),
            "one captive freed three times",
        ),
    ];
    for (body, label) in cases {
        let fixture = Fixture::for_character(A);
        write_quest(&fixture, vec![goal(1, body)]);
        let loaded =
            QuestEngine::from_split_content(&fixture.quest_catalogue(), A, eligibility(), None);
        assert!(loaded.is_err(), "{label} must not load");
    }
    // The well-formed shapes do load, each as its own step kind.
    let fixture = Fixture::for_character(A);
    write_quest(
        &fixture,
        vec![
            goal(
                1,
                json!({"kind": "fight_goal", "fight_id": RING, "goal": "hold", "count": 3}),
            ),
            goal(
                2,
                json!({"kind": "interact_actor", "guarded": true, "actor_kind_id": TROLL, "count": 5}),
            ),
            goal(
                3,
                json!({"kind": "defeat", "model_id": TROLL, "count": 4,
                "with": {"ability_id": 62_019, "item_id": 11_002}}),
            ),
        ],
    );
    QuestEngine::from_split_content(&fixture.quest_catalogue(), A, eligibility(), None)
        .expect("the well-formed combat steps load");
}
