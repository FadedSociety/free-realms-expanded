//! The clicks that open dungeons and battles (`data/content/entrances.json`): a dungeon's door
//! at its point of interest, a wandering battle's starter, and the scene each one runs in.
//!
//! As captured (p12.pcap, 2014-03-31) a click went 26/8, 26/9 with one "Fight" entry (event
//! 4891, icon 1345, name 3301, type 2, the encounter), 26/10, 41/120 "Your job has been
//! switched because you are entering a combat area." (text 634), then the zone load. Client
//! readers: 41/4 `0x00a9ec30` and 41/120 `0x00a9cf90` (dispatcher `0x00aa36c0` cases 4 and
//! 0x78), 41/114 `0x00aa3430`, Go 41/108 constructor `0x008b6e70`.
//!
//! The first tests read the shipped table and walk every entrance in the engine. The last two
//! walk the real entry path through the gateway (they need the private fixture, like the other
//! field-battle suites).
use osfr_tools::{
    account_store::AccountRole,
    character_store::CharacterState,
    encounter::{
        EncounterEngine, EncounterPhase, FightFact,
        director::{
            self,
            entrances::{EntranceKind, Launch, Table},
        },
    },
    gateway::{Gateway, GatewayOutcome},
    quest_engine::{CharacterEligibility, QuestEngine},
    startup_world::parse_add_npc,
    terrain::Terrain,
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::PathBuf, sync::Arc};

#[path = "common/content_copy.rs"]
mod content_copy;
#[path = "common/field_battle_fixture.rs"]
mod field_battle_fixture;
#[path = "support/encounter_card.rs"]
mod encounter_card;
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/quest_records.rs"]
mod quest_records;
use field_battle_fixture::{
    Fixture, active_profile, arena_spawned, assert_returned, available, battle, battles, chat,
    chat_text, content_dir, details, go, i32_at, interact, melee, move_to, npc_select,
    quest_counts, send, unframe, won_flag,
};

const BRAWLER: i32 = 43;
const BIXIE_HIVE_BATTLE: u32 = 12370;

// Noon UTC inside each shipped season, independent of the host's clock.
const BIRTHDAY_MS: u64 = 1_777_636_800_000; // 2026-05-01
const SUMMER_CAMP_MS: u64 = 1_782_907_200_000; // 2026-07-01
const SNOW_DAYS_MS: u64 = 1_797_768_000_000; // 2026-12-20

fn table() -> Table {
    Table::load(&content_dir())
        .unwrap()
        .expect("entrances.json ships")
}

/// The shipped engine with the shipped battles, as `Gameplay::load` builds it.
fn engine_in(directory: &std::path::Path) -> EncounterEngine {
    let mut engine = EncounterEngine::load(directory, None).unwrap_or_else(|e| panic!("{e}"));
    engine
        .load_field_battles(&directory.join("field_battles.json"))
        .unwrap_or_else(|e| panic!("{e}"));
    engine
}

fn engine() -> EncounterEngine {
    engine_in(&content_dir())
}

fn at(position: [f32; 3]) -> CharacterState {
    CharacterState {
        guid: 77,
        zone_id: 0,
        position,
        rotation: [0.0, 0.0, 1.0],
    }
}

/// 26/8: the player clicks an actor.
fn click(guid: u64) -> Vec<u8> {
    let mut b = vec![26, 0, 8, 0];
    b.extend(guid.to_le_bytes());
    b.push(0);
    b
}

fn row<'a>(table: &'a Table, id: &str) -> &'a osfr_tools::encounter::director::entrances::Entrance {
    (table.entrances.iter().find(|row| row.id == id)).unwrap_or_else(|| panic!("no entrance {id}"))
}

/// The data test: every proven entrance has its actor or its reason, and every door its scene.
#[test]
fn every_proven_entrance_has_an_actor_and_every_door_a_scene_row() {
    let (table, engine) = (table(), engine());
    let spawners = engine.entrance_spawners();
    let doors = (table.entrances.iter())
        .filter(|row| row.kind == EntranceKind::Door)
        .count();
    // rc-0136: a Bone Bog snake and five Legacy spawner huts, two of them in scenes of their own;
    // rc-0137 holds the Troll Summoner starter, where battle 96's own marker now stands; L1192
    // places the Hooligan Brawling Club hut for fight 14017; L1193 the Thugawug Thug for fight
    // 14080; L1231 a closed door at each of the 8 held dungeons with a travel point; A72 places
    // six parked starters by inference. No total is pinned: every row has its actor (below).
    assert_eq!(
        spawners.len(),
        table.entrances.len(),
        "one actor per entrance ({doors} doors)"
    );
    for row in &table.entrances {
        let actor = spawners.iter().find(|actor| actor.0 == row.guid);
        let (_, name, name_id, model_id, position, _) =
            actor.unwrap_or_else(|| panic!("{} has no actor in the world", row.id));
        assert_eq!(
            (name.as_str(), *name_id, *model_id, *position),
            (row.name.as_str(), row.name_id, row.model_id, row.at),
            "{}",
            row.id
        );
        assert!(engine.entrance(row.guid).is_some(), "{}", row.id);
        assert_eq!(
            engine.entrance_pose(row.guid),
            Some((row.heading, row.scale)),
            "{} faces the way its point of interest does",
            row.id
        );
        let scene = row.scene.as_deref().and_then(|name| table.scene(name));
        // L1231: a closed door (no fight: a held dungeon's) never zones anywhere, so needs no scene.
        if row.kind == EntranceKind::Door && row.fight.is_some() {
            let scene = scene.unwrap_or_else(|| panic!("the door {} has no scene row", row.id));
            assert!(
                scene.zone_id != 0 && !scene.sky.is_empty() && scene.geometry_id != 0,
                "{}: its scene row is a whole zone row",
                row.id
            );
            assert_eq!(row.roam, 0.0, "{}: a door stands still", row.id);
        }
        assert!(
            (row.source.iter())
                .any(|s| s["evidence"].as_str().is_some_and(|e| e.starts_with("(R)"))),
            "{} marks what is reconstructed",
            row.id
        );
    }
    // Each entrance is placed, or held with its reason (rc-0136 placed Snakes in a Maze at a Bone
    // Bog snake, (R), proved the nine Legacy spawner huts the fork's Battles.json names as
    // starters, and holds the second Ice Troll Scout hut). A72 (2026-11-29) places parked rows by
    // inference as their fights are reached (the owner's 11-11 rule), so no total is pinned.
    let proven_held = (table.held.iter())
        .filter(|held| held.reason.starts_with("proven, held: "))
        .count();
    let parked = (table.held.iter())
        .filter(|held| held.reason.starts_with("parked: "))
        .count();
    assert_eq!(table.held.len(), proven_held + parked);
    let placed: BTreeSet<&str> = table.entrances.iter().map(|row| row.id.as_str()).collect();
    for held in &table.held {
        assert!(held.reason.len() > 20, "{} says why it is held", held.id);
        assert!(
            !placed.contains(held.id.as_str()),
            "{} is held, not placed",
            held.id
        );
    }
    // No source puts the Bixie Queen at the hive door: the entrance there is the door.
    let hive = row(&table, "bixie_hive");
    assert_eq!(
        (hive.name.as_str(), hive.at, hive.scene.as_deref()),
        (
            "Bixie Hive",
            [-1445.68, -38.34, 49.89],
            Some("sg_bixie_hive")
        )
    );
    assert!(!table.entrances.iter().any(|row| row.name.contains("Queen")));
    assert_eq!(table.launch, Launch::Offer, "the proven waiting card ships");
}

/// Every open entrance: the click opens the start card, Go's own steps begin the fight, and
/// the zone is the entrance's scene. Every closed one refuses and can begin nothing.
#[test]
fn an_open_entrance_zones_into_its_scene_and_a_closed_one_never_starts() {
    let (table, engine) = (table(), engine());
    let (mut open, mut closed) = (Vec::new(), 0);
    let hive = row(&table, "bixie_hive");
    for row in &table.entrances {
        let mut engine = engine.clone();
        let (encounter, is_open) = engine.entrance(row.guid).unwrap();
        let out = engine
            .handle(&click(row.guid), 77, row.at, BRAWLER, 1_000)
            .unwrap();
        if !is_open {
            closed += 1;
            // 41/4: the header, then the client's own text 139541.
            let refusal = [
                vec![41, 0, 4, 0],
                (encounter as i32).to_le_bytes().to_vec(),
                out.replies[0][8..12].to_vec(),
                table.closed_text_id.to_le_bytes().to_vec(),
            ]
            .concat();
            assert_eq!(out.replies, [refusal], "{} answers with 41/4 alone", row.id);
            assert_eq!(engine.take_pending_battle(row.at), None, "{}", row.id);
            assert!(
                engine.begin(encounter, at(row.at), BRAWLER).is_err(),
                "{}",
                row.id
            );
            assert!(!engine.active(), "{} never starts an empty fight", row.id);
            // A previous card cannot launch after the closed door dismissed it.
            engine.handle(&click(hive.guid), 77, hive.at, BRAWLER, 2_000).unwrap();
            assert!(engine.pending_battle_id().is_some());
            engine.handle(&click(row.guid), 77, row.at, BRAWLER, 3_000).unwrap();
            assert_eq!(engine.take_pending_battle(hive.at), None, "{}", row.id);
            continue;
        }
        open.push(row.id.as_str());
        let subs: Vec<u8> = out.replies.iter().map(|packet| packet[2]).collect();
        assert_eq!(
            subs,
            [114, 107],
            "{}: the waiting card, then zone-is-ready",
            row.id
        );
        assert_eq!(i32_at(&out.replies[0], 4), encounter as i32, "{}", row.id);
        // Out of reach the same click opens nothing.
        let far = [row.at[0] + 40.0, row.at[1], row.at[2]];
        assert!(
            (engine
                .clone()
                .handle(&click(row.guid), 77, far, BRAWLER, 1_000))
            .unwrap()
            .replies
            .is_empty()
        );
        assert_eq!(
            engine.take_pending_battle(row.at),
            Some(encounter),
            "{}",
            row.id
        );
        engine.set_player_job(BRAWLER, 20);
        let zone = (engine.begin(encounter, at(row.at), BRAWLER).unwrap().zoning).unwrap();
        // A fight with its own coordinates skips clearing translation, not scene validation.
        let scene = table.scene(row.scene.as_deref().unwrap()).unwrap();
        assert_eq!((zone.name.as_str(), zone.zone_id), (scene.scene.as_str(), scene.zone_id),
            "{} enters the instance its marker names", row.id);
        // An all-zero rotation leaves the avatar facing the previous zone's gate.
        let approach = match row.id.as_str() {
            "bixie_hive" => Some((354.6, 242.6)),
            "bristlewood_glade" => Some((185.66, 217.86)),
            "sheep_watch" => Some((379., 584.2)),
            "trail_of_betrayal" => Some((274., 228.)),
            "sweetwater_climb" => Some((320., 215.)),
            "misty_mountain" => Some((172.7, 360.)),
            _ => None,
        };
        if let Some((x, z)) = approach {
            let dx = x - zone.position[0];
            let dz = z - zone.position[2];
            assert!(dx * zone.rotation[0] + dz * zone.rotation[2] > 0.9 * dx.hypot(dz),
                "{} should face the opening approach", row.id);
        }
        if row.enter_scene {
            assert_eq!(
                (
                    zone.name.as_str(),
                    zone.zone_id,
                    zone.sky.as_str(),
                    zone.position
                ),
                (
                    scene.scene.as_str(),
                    scene.zone_id,
                    scene.sky.as_str(),
                    scene.arrive
                ),
                "{} zones into its own scene",
                row.id
            );
        }
        let ready = engine.on_zone_ready(BRAWLER, 2_000).unwrap();
        // A door that runs its dungeon's own fight still counts as the battle it ran before.
        let fight = row.counts_as.or(row.fight).unwrap();
        assert!(
            ready.facts.contains(&FightFact::Entered { fight }),
            "{} counts as fight {fight}: {:?}",
            row.id,
            ready.facts
        );
        let active = engine.state().active.clone().unwrap();
        assert_eq!(active.phase, EncounterPhase::Fighting, "{}", row.id);
        assert!(
            !active.enemies.is_empty(),
            "{} has enemies to fight",
            row.id
        );
        if row.enter_scene {
            // The battle written for the clearing stands around the scene's stage.
            let stage = table.scene(row.scene.as_deref().unwrap()).unwrap().stage;
            for enemy in &active.enemies {
                let far = (enemy.position[0] - stage[0]).hypot(enemy.position[2] - stage[2]);
                assert!(far <= 40.0, "{}: an enemy {far} m from the stage", row.id);
                assert!((enemy.position[1] - stage[1]).abs() <= 3.0, "{}", row.id);
            }
        }
    }
    open.sort_unstable();
    // An entrance opens exactly when the fight it names ships (a fights/ file or a
    // field_battles.json row): a new fight file opens its door by itself.
    let files: BTreeSet<u32> = (fs::read_dir(content_dir().join("fights")).unwrap())
        .filter_map(|e| e.ok()?.path().file_stem()?.to_str()?.parse().ok())
        .collect();
    let rows: BTreeSet<u64> = (battles()["battles"].as_array().unwrap().iter())
        .filter_map(|b| b["id"].as_u64())
        .collect();
    let mut shipped: Vec<&str> = (table.entrances.iter())
        .filter(|r| r.fight.is_some_and(|f| files.contains(&f) || rows.contains(&u64::from(f))))
        .map(|r| r.id.as_str())
        .collect();
    shipped.sort_unstable();
    assert_eq!(
        open, shipped,
        "the entrances whose fight exists today; a new fight file opens its door by itself"
    );
    assert!(open.len() > 1, "doors open");
    assert_eq!(closed, table.entrances.len() - open.len());
    // The quest keeps its credit id, but the pin must lead to a clickable
    // entrance rather than the old, suppressed field spawner.
    for (credit, name) in [(BIXIE_HIVE_BATTLE, "bixie_hive"), (12350, "sheep_watch")] {
        let door = row(&table, name);
        assert_eq!(engine.battle_marker(credit), Some((door.guid, door.at)));
    }
}

/// A door stands still while a starter may walk, and every entrance carries the combat marker.
/// (The name predates L1233: a closed door had none, and the client offered no click on it, so
/// its 41/4 answer never reached a player.)
#[test]
fn doors_stand_still_and_only_open_entrances_carry_the_marker() {
    let (table, mut engine) = (table(), engine());
    let marked: BTreeSet<u64> = engine.battle_markers().iter().map(|m| m.0).collect();
    for row in &table.entrances {
        assert!(marked.contains(&row.guid), "{} has no marker", row.id);
    }
    // A player in sight of the hive door for a minute: the door never moves.
    let hive = row(&table, "bixie_hive");
    let stand = [hive.at[0] + 20.0, hive.at[1], hive.at[2]];
    let mut moved = Vec::new();
    for second in 1..=60_u64 {
        let out = engine.tick(stand, BRAWLER, second * 1_000).unwrap();
        moved.extend(
            out.replies
                .into_iter()
                .filter(|packet| packet.len() >= 12 && packet[4..12] == hive.guid.to_le_bytes()),
        );
    }
    assert!(
        moved.is_empty(),
        "the door was sent {} packets",
        moved.len()
    );
    assert_eq!(engine.take_pending_battle(stand), None);
    let out = engine.handle(&click(hive.guid), 77, hive.at, BRAWLER, 61_000);
    assert_eq!(
        out.unwrap().replies.len(),
        2,
        "and still opens where it stands"
    );

    // A developer reload of the battle file places every entrance again, once. A row an
    // entrance runs or counts as stands only as that entrance (rc-0137: the Troll Summoner
    // stood twice).
    let (battles, taken) = (field_battle_fixture::battles(), field_battle_fixture::entrance_rows());
    let own = (battles["battles"].as_array().unwrap().iter())
        .filter(|b| !taken.contains(&b["id"].as_u64().unwrap()))
        .count();
    assert_eq!(
        engine.battle_spawners().len(),
        own,
        "the file's own markers stay apart"
    );
    assert_eq!(engine.entrance_spawners().len(), table.entrances.len());
    engine
        .reload_field_battles(&content_dir().join("field_battles.json"))
        .unwrap();
    assert_eq!(engine.battle_spawners().len(), own);
    assert_eq!(engine.entrance_spawners().len(), table.entrances.len());
    assert_eq!(engine.entrance(hive.guid), Some((hive.encounter_id, true)));
    let growler = row(&table, "frostfang_growler");
    assert_eq!(
        engine.entrance(growler.guid),
        Some((12365, true)),
        "a fight file's arena row outlives the reload"
    );
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("entrances-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("fights")).unwrap();
    for file in [
        "encounters.json",
        "encounter-template.bin",
        "field_battles.json",
        "enemies.json",
        "fights/12365.json",
        // The Bixie Hive door's own fight (fix F5): its door opens only with it.
        "behaviours.json",
        "attacks.json",
        "fights/13003.json",
    ] {
        fs::copy(content_dir().join(file), dir.join(file)).unwrap();
    }
    dir
}

fn shipped_json() -> Value {
    serde_json::from_slice(&fs::read(content_dir().join("entrances.json")).unwrap()).unwrap()
}

#[test]
fn floren_forest_gate_and_games_require_combat_level_five() {
    check_gate_and_games("floren_forest", 40, 14037, 5, "sg_floren_forest");
}

#[test]
fn cray_caves_gate_and_games_require_combat_level_thirteen() {
    check_gate_and_games("cray_caves", 115, 14064, 13, "ss_cray_caves");
}

#[test]
fn bandit_hideout_accepts_the_filmed_rank_three_brawler_in_games_and_at_the_gate() {
    check_gate_and_games("bandit_hideout", 29, 13002, 3, "sg_bandit_hideout");
}

fn check_gate_and_games(name: &str, activity: u32, encounter: u32, required: u32, scene: &str) {
    use osfr_tools::activity_portal::{Catalogue, Refusal, Viewer, load_live};

    let mut engine = engine();
    let table = table();
    let gate = row(&table, name);
    let portal = Catalogue::new(engine.portal_battles())
        .unwrap()
        .with_live(load_live(&content_dir()).unwrap(), None, vec![])
        .unwrap();
    let viewer = Viewer {
        combat_job: true,
        level: required - 1,
        crafts: [0; 3],
        postman: 0,
        jobs: &BTreeSet::new(),
        learned: &BTreeSet::new(),
    };
    assert_eq!(portal.admit(activity, viewer, false), Err(Refusal::LevelTooLow(required)));
    let allowed = portal.admit(activity, Viewer { level: required, ..viewer }, false).unwrap();
    assert_eq!(allowed.id, encounter);

    for level in [required - 1, required] {
        engine.set_player_job(BRAWLER, level);
        engine
            .handle(&click(gate.guid), 77, gate.at, BRAWLER, 1_000 * u64::from(level))
            .unwrap();
        let fight = engine.take_pending_battle(gate.at).unwrap();
        assert_eq!(fight, allowed.id);
        let start = engine.begin(fight, at(gate.at), BRAWLER);
        if level < required {
            assert!(start.unwrap_err().to_string().contains(&format!("combat level {required} required")));
            assert!(!engine.active());
            assert_eq!(engine.pending_battle_id(), None);
        } else {
            assert_eq!(start.unwrap().zoning.unwrap().name, scene);
        }
    }
}

/// The straight launch (`launch: direct`): the click answers the captured one-entry menu, and
/// the client's own pick of it is the Go.
#[test]
fn the_straight_launch_offers_the_captured_fight_menu() {
    let dir = scratch("direct");
    let mut file = shipped_json();
    file["launch"] = json!("direct");
    fs::write(dir.join("entrances.json"), file.to_string()).unwrap();
    let (table, mut engine) = (table(), engine_in(&dir));
    let hive = row(&table, "bixie_hive");
    let (encounter, _) = engine.entrance(hive.guid).unwrap();
    let pick = npc_select(hive.guid, 4891);
    assert!(!engine.entrance_picked(&pick), "no menu is open yet");
    let out = engine
        .handle(&click(hive.guid), 77, hive.at, BRAWLER, 1_000)
        .unwrap();
    // 26/9: guid, auto-select, one entry of seven ints, the name, two bytes.
    let mut menu = vec![26, 0, 9, 0];
    menu.extend(hive.guid.to_le_bytes());
    menu.push(1);
    menu.extend(1_i32.to_le_bytes());
    for v in [4891, 1345, 3301, 2, encounter as i32, 0, 0] {
        menu.extend(v.to_le_bytes());
    }
    menu.extend((hive.name.len() as u32).to_le_bytes());
    menu.extend(hive.name.bytes());
    menu.extend([1, 0]);
    assert_eq!(out.replies, [menu]);
    assert!(
        engine.entrance_picked(&pick),
        "the pick of the open menu is a Go"
    );
    assert!(
        !engine.entrance_picked(&npc_select(hive.guid, 103)),
        "another choice is not"
    );
    assert!(!engine.entrance_picked(&npc_select(hive.guid + 1, 4891)));
    assert_eq!(engine.take_pending_battle(hive.at), Some(encounter));
    assert!(!engine.entrance_picked(&pick), "Go consumed the menu");
    // The retired Bear Cave has no live fight. A direct click must not leave
    // the preceding gate's Fight selection armed.
    let cave = row(&table, "hewey_s_escape");
    engine.handle(&click(hive.guid), 77, hive.at, BRAWLER, 2_000).unwrap();
    assert!(engine.entrance_picked(&pick));
    let refused = engine.handle(&click(cave.guid), 77, cave.at, BRAWLER, 3_000).unwrap();
    assert_eq!(&refused.replies[0][..4], &[41, 0, 4, 0]);
    assert!(!engine.entrance_picked(&pick));
    assert!(!engine.entrance_picked(&npc_select(cave.guid, 4891)));
    // The shipped waiting form never treats a 26/10 as Go.
    let mut shipped = engine_in(&content_dir());
    shipped
        .handle(&click(hive.guid), 77, hive.at, BRAWLER, 1_000)
        .unwrap();
    assert!(!shipped.entrance_picked(&pick));
    let _ = fs::remove_dir_all(&dir);
}

/// The loader's refusals, a table with no file, and a fight file that lands later.
#[test]
fn the_table_is_checked_and_a_new_fight_file_opens_its_door() {
    let dir = scratch("checks");
    let engine = engine_in(&dir);
    assert!(engine.entrances().is_none(), "no file: no entrances");
    assert!(engine.entrance_spawners().is_empty());
    assert_eq!(
        engine.battle_spawners().len(),
        11,
        "only the file's own markers"
    );

    let refusal = |edit: &dyn Fn(&mut Value)| {
        let mut file = shipped_json();
        edit(&mut file);
        fs::write(dir.join("entrances.json"), file.to_string()).unwrap();
        let mut engine = EncounterEngine::load(&dir, None).unwrap();
        let error = engine.load_field_battles(&dir.join("field_battles.json"));
        error
            .expect_err("the loader accepted a broken table")
            .to_string()
    };
    let cases: [(&dyn Fn(&mut Value), &str); 6] = [
        (
            &|f| f["entrances"][0]["scene"] = json!("no_such_scene"),
            "its scene has no row",
        ),
        (
            &|f| f["entrances"][1]["guid"] = f["entrances"][0]["guid"].clone(),
            "not a valid, unique actor",
        ),
        (
            &|f| f["entrances"][0]["guid"] = json!(100001237000_u64),
            "its guid is taken",
        ),
        (
            &|f| f["entrances"][0]["encounter_id"] = json!(12370),
            "its encounter id is taken",
        ),
        (
            &|f| f["scenes"][0]["sky"] = json!("sky with spaces.xml"),
            "not a valid, unique zone row",
        ),
        (&|f| f["closed_text_id"] = json!(0), "must be positive"),
    ];
    for (edit, why) in cases {
        let error = refusal(edit);
        assert!(
            error.starts_with("entrances.json: ") && error.contains(why),
            "{error}"
        );
    }

    // A dungeon fight file under the id a closed door names: the door opens, the card and the
    // level are the fight's, and the scene row gives the arena its sky.
    let table = table();
    let lair = row(&table, "arachnia_s_lair");
    let (fight, scene) = (lair.fight.unwrap(), table.scene("bw_spider_lair").unwrap());
    let mut file: Value =
        serde_json::from_slice(&fs::read(dir.join("fights/12365.json")).unwrap()).unwrap();
    file["id"] = json!(fight);
    file["kind"] = json!("dungeon");
    file["place"] = json!({"zone": scene.zone_id, "arena": "bw_spider_lair",
                           "arrive": scene.arrive, "exit_door": scene.exit_door});
    file["entry"] = json!({"battle_row": false, "min_combat_level": 3});
    fs::write(dir.join(format!("fights/{fight}.json")), file.to_string()).unwrap();
    fs::write(dir.join("entrances.json"), shipped_json().to_string()).unwrap();
    let mut engine = engine_in(&dir);
    assert_eq!(engine.entrance(lair.guid), Some((fight, true)));
    let out = engine
        .handle(&click(lair.guid), 77, lair.at, BRAWLER, 1_000)
        .unwrap();
    assert_eq!(i32_at(&out.replies[0], 4), fight as i32);
    assert_eq!(engine.take_pending_battle(lair.at), Some(fight));
    let low = engine.begin(fight, at(lair.at), BRAWLER).unwrap_err();
    assert!(low.to_string().contains("combat level 3 required"), "{low}");
    engine.set_player_job(BRAWLER, 5);
    let zone = (engine.begin(fight, at(lair.at), BRAWLER).unwrap().zoning).unwrap();
    assert_eq!(
        (zone.name.as_str(), zone.sky.as_str(), zone.geometry_id),
        ("bw_spider_lair", scene.sky.as_str(), scene.geometry_id)
    );
    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// The real entry path, through the gateway.
// ---------------------------------------------------------------------------

fn packets<'a>(replies: &'a [Vec<u8>], head: [u8; 4]) -> Vec<&'a [u8]> {
    (replies.iter().map(|packet| unframe(packet)))
        .filter(|packet| packet.starts_with(&head))
        .collect()
}

const ROYAL_HONEY: u32 = 3_957_507;

/// The private fixture with the repository's fight files and kill rewards beside its content:
/// the engine reads `fights/` and `field_kill_rewards.json` (its quest drops) from the session's
/// content directory (production: `data/content`), while the doors come from the shipped
/// `entrances.json`, so a door that runs a fight file needs both.
fn fixture_with_fights() -> Fixture {
    let mut fixture = Fixture::new();
    let content = fixture.root.join("content");
    content_copy::copy_with_fights(&fixture.content, &content);
    fixture.content = content;
    fixture
}

#[test]
fn trail_of_betrayal_more_belongs_to_the_live_page_and_only_finishing_releases_the_captains() {
    use osfr_tools::npc_interaction::decode_dialogue_26_3;
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let table = table();
    let door = table.entrances.iter().find(|e| e.fight == Some(13050)).unwrap();
    let (mut player, loaded) = fixture.session(door.at, 2904);
    assert!(loaded.entered_world);
    send(&mut player, &field_battle_fixture::switch_job(BRAWLER), 210);
    send(&mut player, &chat("realm level 20"), 220);
    let offer = send(&mut player, &interact(door.guid), 400);
    assert!(send(&mut player, &client_go(details(&offer).unwrap()), 500).began_zoning);
    let ready = arena_spawned(&mut player, 600);
    let sentry = packets(&ready.replies, [35, 0, 2, 0]).into_iter()
        .map(|p| parse_add_npc(p).unwrap()).find(|npc| npc.name_string_id == 15523).unwrap();
    let guid = sentry.actor_id;
    let mut now = 1000;
    walk_to(&mut player, sentry.position[..3].try_into().unwrap(), &mut now);
    let page = |out: &GatewayOutcome, text: u32| {
        let packet = packets(&out.replies, [26, 0, 3, 0])[0];
        assert_eq!(&packet[12..20], &guid.to_le_bytes());
        let dialog = decode_dialogue_26_3(packet).unwrap();
        assert_eq!(dialog.initial_dwords[0], text);
        assert_eq!(dialog.choices, [[text, 17, 40, 303, 18]], "More... with the orange plus");
    };
    let more = |text: u32| [vec![26, 0, 6, 0], text.to_le_bytes().to_vec()].concat();
    let mut act = |packet: &[u8]| {
        now += 250;
        send(&mut player, packet, now)
    };
    page(&act(&interact(guid)), 15637);
    act(&[26, 0, 4, 0]);
    assert!(!said(&act(&more(15637)).replies, guid, 78535));
    page(&act(&interact(guid)), 15637);
    page(&act(&more(15637)), 15709);
    act(&[26, 0, 4, 0]);
    assert!(!said(&act(&more(15637)).replies, guid, 78535), "stale click");
    page(&act(&interact(guid)), 15637);
    page(&act(&more(15637)), 15709);
    act(&[26, 0, 4, 0]);
    let done = act(&more(15709));
    assert!(said(&done.replies, guid, 78535));
    assert!(!packets(&done.replies, [26, 0, 4, 0]).is_empty());
    assert!(packets(&act(&interact(guid)).replies, [26, 0, 3, 0]).is_empty());
}

#[test]
fn dungeon_go_enters_the_pve_scene_on_foot_and_mounted() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let table = table();
    for (name, arena, id, title) in [
        ("precursor_ruins", "gw_buried_temple", 13076, 402780),
        ("sandscale_oasis", "gw_monster_mesa", 13077, 407525),
        ("the_rumbledome", "gw_rumbledome", 13078, 410306),
        ("hewey_s_escape", "sg_bear_cave_combat", 13074, 102010),
        ("highroad_hijinx", "sg_highroad_hijinx", 13075, 5710),
    ] {
        check_dungeon_go(&fixture, row(&table, name), table.scene(arena).unwrap(), id, title);
    }
}

fn check_dungeon_go(
    fixture: &Fixture,
    door: &osfr_tools::encounter::director::entrances::Entrance,
    scene: &osfr_tools::encounter::director::entrances::Scene,
    id: i32,
    title: i32,
) {
    let guid = 2903;
    let seed = fixture.gateway(door.at, guid);
    let mut save = seed.snapshot().gameplay.unwrap();
    save.inventory.items.push(osfr_tools::inventory::InventoryItem {
        definition_id: 14289, tint: 0, id: 900_001, count: 1, consumed_count: 0, stored_count: 0,
        last_cast_time: i64::from(i32::MAX), rental: None, ability_count: 0, activate_enabled: false,
    });
    for mounted in [false, true] {
        let mut gateway = Gateway::load_gameplay(
            &fixture.reference, seed.state().clone(), &fixture.content, Some(save.clone()),
        ).unwrap();
        fixture.login(&mut gateway);
        send(&mut gateway, &[13, 0], 100);
        assert!(send(&mut gateway, &[10, 0], 200).entered_world);
        if id == 13076 {
            gateway.set_dev_tools(true);
            gateway.set_role(AccountRole::Admin);
            send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 210);
            send(&mut gateway, &chat("realm level 12"), 220);
            let offer = send(&mut gateway, &interact(door.guid), 230);
            let denied = send(&mut gateway, &client_go(details(&offer).unwrap()), 240);
            assert!(!denied.began_zoning && chat_text(&denied).contains("needs level 13"));
            send(&mut gateway, &chat("realm level 13"), 250);
        }
        if mounted {
            let ride = osfr_tools::mounts::MountService::ride_guid(guid);
            send(&mut gateway, &[vec![168, 0, 6], 900_001_i32.to_le_bytes().to_vec()].concat(), 300);
            let board = [vec![168, 0, 1], ride.to_le_bytes().to_vec(), vec![1, 0, 0, 0, 0, 0]].concat();
            send(&mut gateway, &board, 350);
        }
        assert_eq!(gateway.emote_context(390).mounted, mounted);
        let offer = send(&mut gateway, &interact(door.guid), 400);
        let card = details(&offer).expect("the PvE offer");
        let shown = encounter_card::read_card(card);
        assert_eq!((shown.id, shown.title), (id, title));
        let entered = send(&mut gateway, &client_go(card), 500);
        assert!(entered.began_zoning, "{}", chat_text(&entered));
        assert_eq!(gateway.state().zone_id, scene.zone_id);
        assert_eq!(gateway.state().position, scene.arrive);
        // The gateway driver settles companions after dispatch and before fanout.
        let settled = gateway.settle_rides(entered.began_zoning);
        assert_eq!(settled.replies.iter().any(|r| unframe(r).starts_with(&[168, 0, 4])), mounted);
        assert!(!gateway.emote_context(600).mounted);
    }
}

/// A world entry at `position` whose save holds "Royal Honey" (Yuri Petaldancer's "Recover some
/// Royal Honey from Fauzz") accepted, through the production bind a reconnect uses.
fn session_with_honey(fixture: &Fixture, position: [f32; 3], guid: u64) -> (Gateway, GatewayOutcome) {
    let seed = fixture.gateway(position, guid);
    let mut engine = QuestEngine::from_split_content(
        &content_dir(),
        guid,
        CharacterEligibility {
            player_level: 20,
            member: true,
            nonmember_quest_limit: 30,
            member_quest_limit: 30,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert!(engine.offer(ROYAL_HONEY, 9_500_000_544).changed);
    assert!(engine.accept(ROYAL_HONEY).changed);
    let mut snapshot = seed.snapshot();
    snapshot.gameplay.as_mut().unwrap().npc_quests = Some(engine.state().clone());
    let mut gateway = Gateway::load_gameplay(
        &fixture.reference,
        seed.state().clone(),
        &fixture.content,
        snapshot.gameplay,
    )
    .unwrap();
    gateway.set_dev_tools(true);
    gateway.set_role(AccountRole::Admin);
    fixture.login(&mut gateway);
    send(&mut gateway, &13_u16.to_le_bytes(), 100);
    let loaded = send(&mut gateway, &10_u16.to_le_bytes(), 200);
    assert_eq!(quest_counts(&gateway, ROYAL_HONEY), [0, 0]);
    (gateway, loaded)
}

/// Walk in 8 m steps with the server's tick between them, as a client would.
fn walk_to(gateway: &mut Gateway, to: [f32; 3], now: &mut u64) -> Vec<Vec<u8>> {
    let (guid, from) = (gateway.state().guid, gateway.state().position);
    let far = (to[0] - from[0]).hypot(to[2] - from[2]);
    let steps = (far / 8.0).ceil().max(1.0) as usize;
    let mut replies = Vec::new();
    for step in 1..=steps {
        let t = step as f32 / steps as f32;
        *now += 400;
        let p = [0, 1, 2].map(|a| from[a] + (to[a] - from[a]) * t);
        replies.extend(send(gateway, &move_to(guid, p), *now).replies);
        replies.extend(gateway.tick_at(*now).unwrap().replies);
    }
    replies
}

/// The run's enemies that stand now (alive and called in): guid and spot.
fn standing(gateway: &Gateway) -> Vec<(u64, [f32; 3])> {
    let state = gateway.snapshot().gameplay.unwrap().encounter.unwrap();
    (state.active.unwrap().enemies.iter())
        .filter(|e| e.health > 0 && !e.dormant)
        .map(|e| (e.guid, e.position))
        .collect()
}

/// A 15/4 line said by `speaker` with client text `text`.
fn said(replies: &[Vec<u8>], speaker: u64, text: i32) -> bool {
    packets(replies, [15, 0, 4, 0])
        .iter()
        .any(|p| p.len() >= 16 && p[4..12] == speaker.to_le_bytes() && p[12..16] == text.to_le_bytes())
}

struct StarterArena {
    g: Gateway,
    ready: GatewayOutcome,
    terrain: Arc<Terrain>,
    entry_rotation: [f32; 3],
    fixture: Fixture,
}

/// Ordinary job switch and door entry, with the installed zone's actual collision.
fn starter_brawler(door: &director::entrances::Entrance, zone: u32, assets: &[(&str, &str)]) -> Option<StarterArena> {
    use sha2::{Digest, Sha256};
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../lab/release/v0.1.54/assets");
    if !available() || !release.is_dir() {
        eprintln!("skipped: requires the private fixture and .54 zone {zone} collision");
        return None;
    }
    let fixture = Fixture::new();
    let room = fixture.root.join("terrain");
    fs::create_dir(&room).unwrap();
    for &(ext, digest) in assets {
        let name = format!("zone_{zone}.{ext}");
        let bytes = fs::read(release.join(format!("{}_terrain_{name}", &digest[..12]))).unwrap();
        assert_eq!(format!("{:x}", Sha256::digest(&bytes)), digest);
        fs::write(room.join(name), bytes).unwrap();
    }
    let terrain = Arc::new(Terrain::load(&room).unwrap());
    assert!(terrain.obstacles().has(zone));

    let content = fixture.root.join("content");
    content_copy::copy_release(&content);
    let mut player = Gateway::content_state(&content).unwrap();
    player.position = door.at;
    player.zone_id = 0;
    let mut g = Gateway::load_gameplay_from_content(player, &content, None).unwrap();
    g.set_dev_tools(false);
    assert_eq!(g.role(), AccountRole::Player);
    g.set_terrain(Some(terrain.clone()));
    fixture.login(&mut g);
    send(&mut g, &13_u16.to_le_bytes(), 100);
    assert!(send(&mut g, &10_u16.to_le_bytes(), 200).entered_world);
    send(&mut g, &field_battle_fixture::switch_job(BRAWLER), 300);
    assert_eq!(active_profile(&g), BRAWLER);
    let fresh = g.snapshot().gameplay.unwrap();
    assert_eq!(fresh.profiles.unwrap().experience.get(&BRAWLER).copied().unwrap_or(0), 0);
    let weapon = fresh.inventory.equipment.iter()
        .find(|e| e.profile_id == BRAWLER && e.slot == 7).unwrap();
    assert!(fresh.inventory.items.iter().any(|i| i.id == weapon.item_id && i.definition_id == 75030));

    let entry_rotation = g.state().rotation;
    let screen = send(&mut g, &interact(door.guid), 400);
    assert!(send(&mut g, &client_go(details(&screen).unwrap()), 500).began_zoning);
    let ready = arena_spawned(&mut g, 600);
    assert_eq!(g.state().zone_id, zone);
    assert_eq!(g.gameplay().unwrap().startup_health(), Some((500, 500)));
    assert_eq!(g.gameplay().unwrap().consumable_effects().combat_buff(), None);
    Some(StarterArena { g, ready, terrain, entry_rotation, fixture })
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2]).hypot(a[1] - b[1])
}

/// A single 100 ms player step. No jumps, teleports or cutting through walls.
fn walk_step(g: &mut Gateway, terrain: &Terrain, to: [f32; 3], now: u64) -> (Vec<Vec<u8>>, bool) {
    let from = g.state().position;
    let zone = g.state().zone_id;
    let me = g.state().guid;
    let remaining = (from[0] - to[0]).hypot(from[2] - to[2]);
    let t = (0.8 / remaining).min(1.);
    let mut step = [from[0] + (to[0]-from[0])*t, from[1], from[2] + (to[2]-from[2])*t];
    step[1] = terrain.floor_at(zone, step).unwrap_or_else(|| panic!("no floor at {step:?}"));
    assert!(!terrain.obstacles().segment_blocked(zone, from, step, 0.5, 1.8), "{from:?} → {step:?}");
    let replies = send(g, &move_to(me, step), now).replies;
    assert!(distance(g.state().position, step) < 0.01, "rejected {step:?} at {now}");
    (replies, t == 1.)
}

#[test]
fn danger_peaks_starter_brawler_frees_the_birds_and_defeats_taka() {
    let table = table();
    let door = row(&table, "danger_peaks");
    let Some(StarterArena { mut g, ready, terrain, entry_rotation, fixture }) = starter_brawler(door, 1235, &[
        ("obs", "e8d98183f374d4b232e8e05be76e28ee7916195cb3b24dfabc813079fe35cd5d"),
        ("hgt", "f5db24ec677f35ebfd4641c947a935f076524dc3fdc645a2f6734c270f3055ee"),
    ]) else { return };
    let fight = shipped_fight(14001);
    let actors: std::collections::BTreeMap<_, _> = fight.roster.iter().enumerate()
        .map(|(i, a)| (fight.guid(Some(i)), a)).collect();
    let boss = actors.iter().find(|(_, a)| a.boss).unwrap().0;
    let cages: Vec<_> = actors.iter().filter(|(_, a)| a.kind == "bird_cage")
        .map(|(&id, a)| (id, a.spot)).collect();
    let me = g.state().guid;
    // Walk the switchback down from the ledge. At each pull, double back along
    // the cleared part of the trail to dodge throws; never walk through a tent wall.
    let route: &[(&str, usize, &[[f32; 2]])] = &[
        ("fork", 1, &[[109., 225.6], [70., 189.], [60., 181.], [54., 181.]]),
        ("stockade", 0, &[[34., 174.], [24., 174.], [18., 173.]]),
        ("lower", 0, &[[2., 169.], [-8., 166.], [-9., 162.], [-8., 158.]]),
        ("outer", 5, &[
            [-12.8, 167.6], [-15.5, 159.8], [-1.6, 157.], [-4., 149.5], [-5., 143.1],
            [-8.5, 139.4], [-14., 137.], [-14., 129.], [-12., 125.], [-18.5, 141.],
            [-20.8, 134.2], [-20.5, 126.5], [-15.1, 118.],
        ]),
        ("master_1", 0, &[[14., 102.], [29., 92.]]),
        ("bend", 0, &[[35., 87.], [42., 82.], [49., 78.], [54., 72.]]),
        ("pass", 1, &[[57., 65.], [74., 56.], [89., 57.], [94., 56.]]),
        ("tent_1", 0, &[[93., 55.], [98., 58.]]),
        ("fire", 0, &[[117., 57.], [128., 57.], [132., 55.]]),
        // The throwers can hold their ground outside melee range. Sweep their
        // side of each pull before doubling back, including the far end of the ledge.
        ("ledge", 1, &[[134., 36.], [160., 35.], [166., 32.], [169., 31.], [172., 35.7]]),
        ("camp", 3, &[
            [134., 36.], [132., 55.], [154., 62.], [162., 53.], [171., 55.],
            [174., 56.], [181., 58.], [185., 63.], [171., 63.], [185., 63.],
        ]),
        ("tent_2", 0, &[[188., 63.], [195., 64.]]),
        ("junction", 5, &[
            [184., 63.], [163., 63.], [156., 66.], [155., 95.], [160., 113.], [160., 130.],
            [160., 136.], [156., 137.], [154., 141.], [158., 144.], [162., 144.],
            [168., 145.], [167., 138.], [164., 135.], [162., 138.],
        ]),
        ("climb", 0, &[[180., 142.], [190., 144.], [194., 148.], [194., 152.], [191., 153.]]),
        ("flags", 0, &[[226., 175.], [235., 178.], [241., 182.], [242., 188.]]),
        ("boss", 1, &[[262., 203.], [277., 210.], [285., 218.]]),
    ];
    let mut live = std::collections::BTreeMap::new();
    let mut fallen = BTreeSet::new();
    let mut freed = BTreeSet::new();
    let mut dialogue = Vec::new();
    let mut tents = BTreeSet::new();
    let mut sprays = 0;
    let mut throws = 0;
    let mut slashes = 0;
    let mut recoveries = 0;
    let mut now = 700;
    let mut next = now;
    let mut replies = ready.replies;
    for &(group, turn, path) in route {
        let mut leg = 0;
        let mut returning = false;
        let start = now;
        loop {
            for p in replies.iter().map(|p| unframe(p)) {
                let id = |at: usize| u64::from_le_bytes(p[at..at+8].try_into().unwrap());
                if p.starts_with(&[35, 0, 2, 0]) {
                    let guid = id(4);
                    if let Some(a) = actors.get(&guid)
                        && a.side == director::fight::Side::Enemy
                    {
                        let npc = parse_add_npc(p).unwrap();
                        let [x, y, z, _] = npc.position;
                        assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (0, 1), "{}", a.key);
                        assert!(live.insert(guid, [x, y, z]).is_none());
                    }
                } else if p.starts_with(&[125, 0]) {
                    if let Some(pos) = live.get_mut(&id(2)) {
                        *pos = [10, 14, 18].map(|i| f32::from_le_bytes(p[i..i+4].try_into().unwrap()));
                    }
                } else if p.starts_with(&[35, 0, 5, 0]) && i32_at(p, 20) == 0 {
                    if live.remove(&id(4)).is_some() { fallen.insert(id(4)); }
                } else if p.starts_with(&[15, 0, 4, 0]) && matches!(i32_at(p, 12), 39641 | 39642 | 39645 | 39647) {
                    dialogue.push(i32_at(p, 12));
                } else if p.starts_with(&[36, 0, 4, 0]) && actors.contains_key(&id(4)) {
                    assert_eq!((id(36), i32_at(p, 56), i32_at(p, 118)), (me, 1101, 15494));
                    throws += 1;
                } else if p.starts_with(&[35, 0, 16, 0]) {
                    match i32_at(p, 20) {
                        16332 => sprays += 1,
                        16296 => { assert!(tents.insert(id(4))); }
                        5591 => { assert_eq!(id(4), *boss); slashes += 1; }
                        _ => {}
                    }
                }
            }
            assert_eq!(won_flag(&replies), None);
            replies.clear();
            if leg == path.len() {
                let remaining = live.keys().filter(|guid| {
                    let key = &actors[*guid].key;
                    key.starts_with(group) || (group == "climb" && key == "master_2")
                });
                if remaining.clone().next().is_none() { break; }
                assert!(now - start < 180_000, "{group}: {:?}", remaining.map(|k| (&actors[k].key, live[k])).collect::<Vec<_>>());
                returning = true;
                leg -= 2;
            }
            now += 100;
            if g.gameplay().unwrap().startup_health().unwrap().0 == 0 {
                recoveries += 1;
                assert!(recoveries <= 5, "out of lives at {group} {now}ms");
                replies = recover_in_place(&mut g, now).replies;
            } else {
                let [x, z] = path[leg];
                let reached;
                (replies, reached) = walk_step(&mut g, &terrain, [x, 0., z], now);
                if reached {
                    if leg == turn { returning = false; }
                    if returning { leg -= 1; } else { leg += 1; }
                }
                let here = g.state().position;
                if now >= next && let Some((&guid, _)) = live.iter()
                    .filter(|(_, pos)| distance(here, **pos) <= 5.)
                    .min_by_key(|(id, pos)| (actors[*id].kind == "tent_guard", (distance(here, **pos) * 100.) as u32))
                {
                    replies.extend(send(&mut g, &melee(guid), now).replies);
                    next = now + 700;
                }
                for &(guid, spot) in &cages {
                    if distance(here, spot) < 2. && freed.insert(guid) {
                        let rescue = send(&mut g, &interact(guid), now);
                        assert!(packets(&rescue.replies, [35, 0, 8, 0]).iter()
                            .any(|p| p[4..12] == guid.to_le_bytes() && i32_at(p, 12) == 1402));
                        // Unlike the Hive, Peaks shows a single checkmark, not a fraction.
                        let complete = freed.len() == 10;
                        assert_eq!(panel_twins(&rescue.replies), if complete { 2 } else { 0 });
                        if complete {
                            let count = rows(&rescue.replies, 45, 2)[0];
                            assert_eq!((i32_at(count, 3), i32_at(count, 7)), (16026, 1));
                            assert_eq!(i32_at(rows(&rescue.replies, 45, 3)[0], 3), 16026);
                        }
                        replies.extend(rescue.replies);
                    }
                }
            }
            replies.extend(g.tick_at(now).unwrap().replies);
        }
        println!("Peaks {group} {now}ms: {} distinct kills, {} cages, {throws} throws, {recoveries} KO, HP {:?}",
            fallen.len(), freed.len(), g.gameplay().unwrap().startup_health());
    }
    assert!(live.is_empty());
    assert_eq!((fallen.len(), freed.len(), tents.len(), slashes), (83, 10, 2, 1));
    assert!(sprays >= 2 && throws > 0);
    assert_eq!(dialogue, [39641, 39642, 39645, 39647]);
    let saved = g.snapshot().gameplay.unwrap().encounter.unwrap().active.unwrap();
    let wire = serde_json::to_value(saved.run_save.unwrap()).unwrap();
    let run = director::Run::restore(&fight, &serde_json::from_value(wire).unwrap(), now).unwrap();
    assert!(run.exit_is_open());
    assert_eq!(run.goal("bonus").unwrap().1, 10);
    loop {
        now += 100;
        let reached = walk_step(&mut g, &terrain, fight.exit_spot(), now).1;
        g.tick_at(now).unwrap();
        if reached { break; }
    }
    let before = g.gameplay().unwrap().inventory_state().coins;
    let kill_stars = brawler_stars(&g);
    let exit = interact(fight.guid(None));
    now += 503; // Three Brawler prizes, then the one-coin landing.
    let result = send(&mut g, &exit, now);
    assert_eq!(won_flag(&result.replies), Some(1));
    let landing = rows(&result.replies, 39, 45);
    assert_eq!(landing.len(), 1);
    assert_eq!(encounter_card::read_landing(landing[0]).coins, 1);
    assert_eq!(won_flag(&send(&mut g, &exit, now + 500).replies), None);
    assert!(send(&mut g, &[26, 0, 42, 0], now + 1000).began_zoning);
    send(&mut g, &13_u16.to_le_bytes(), now + 1100);
    send(&mut g, &10_u16.to_le_bytes(), now + 1200);
    assert_eq!((g.state().zone_id, g.state().position, g.state().rotation), (0, door.at, entry_rotation));
    let after = g.snapshot().gameplay.unwrap();
    assert_eq!(after.inventory.coins, before + 26);
    assert_eq!(after.profiles.unwrap().experience[&BRAWLER], kill_stars + 50);
    assert!(after.encounter.unwrap().active.is_none());
    drop(g);
    drop(fixture);
}

#[test]
fn rumbledome_starter_brawler_survives_the_traps_and_goldcrusher() {
    let table = table();
    let door = row(&table, "the_rumbledome");
    let Some(StarterArena { mut g, ready, terrain, entry_rotation, fixture }) = starter_brawler(door, 256670, &[
        ("obs", "4d0beaa7a6577b504b56e5987721213a62a2c40f97227ae81a73ba7332f00dbd"),
        ("hgt", "cdb7e74691f70319335c7a134da76f8df00627bbfa7f640346065fa333146ea2"),
    ]) else { return };
    let fight = shipped_fight(13078);
    let me = g.state().guid;
    let actor = |key: &str| fight.guid(Some(fight.roster.iter().position(|a| a.key == key).unwrap()));
    let speaker = actor("speaker");
    let gold = actor("boss");
    let coins = |g: &Gateway| g.gameplay().unwrap().inventory_state().coins;
    let before = coins(&g);
    let mut now = 700;
    let mut replies = ready.replies;
    let mut live = std::collections::BTreeMap::new();
    let mut names = Vec::new();
    let mut announcements = Vec::new();
    let mut traps = BTreeSet::new();
    let mut piles = BTreeSet::new();
    let mut paid = Vec::new();
    let mut root_tag = None;
    let mut released = 0;
    let mut combo = false;
    let mut held = false;
    let mut slams = 0;
    let mut killed = 0;
    let mut recoveries = 0;
    let mut loot = None;
    let mut opened = false;
    let mut next_attack = now;
    let mut stunned_until = 0;
    let mut corner = 0;
    let corners = [[160., 72., 316.], [148., 72., 316.], [148., 72., 329.], [160., 72., 329.]];
    loop {
        for p in replies.iter().map(|r| unframe(r)) {
            let id = |at: usize| u64::from_le_bytes(p[at..at + 8].try_into().unwrap());
            if p.starts_with(&[35, 0, 2, 0]) {
                let guid = id(4);
                if guid == fight.guid(None) {
                    assert!(!opened && killed == 8);
                    opened = true;
                    continue;
                }
                let npc = parse_add_npc(p).unwrap();
                if npc.model_id == 4011 {
                    assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (0, 1));
                    names.push(npc.name_string_id);
                    let [x, y, z, _] = npc.position;
                    assert!(live.insert(guid, [x, y, z]).is_none());
                } else if matches!(npc.model_id, 1635 | 1637) {
                    assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (1, 0));
                } else if npc.model_id == 841 {
                    assert!(piles.insert(guid));
                }
            } else if p.starts_with(&[50, 0, 1, 1]) && i32_at(p, 4) > 0 {
                assert!(piles.remove(&id(40)), "unknown or already collected pile");
                assert_eq!(id(48), me);
                paid.push(i32_at(p, 4) as u32);
            } else if p.starts_with(&[125, 0]) {
                if let Some(at) = live.get_mut(&id(2)) {
                    *at = [10, 14, 18].map(|i| f32::from_le_bytes(p[i..i+4].try_into().unwrap()));
                }
            } else if p.starts_with(&[35, 0, 5, 0]) && i32_at(p, 20) == 0 {
                if let Some(at) = live.remove(&id(4)) {
                    killed += 1;
                    if killed == 1 || killed == 8 { loot = Some((at, now)); }
                    println!("Dome {now}ms: kill {killed}, HP {:?}, coins +{}", g.gameplay().unwrap().startup_health(), coins(&g)-before);
                }
            } else if p.starts_with(&[15, 0, 4, 0]) && id(4) == speaker {
                announcements.push(i32_at(p, 12));
            } else if p.starts_with(&[35, 0, 16, 0]) {
                let fx = i32_at(p, 20);
                match fx {
                    16893 | 16895 => assert!(killed >= 1),
                    16894 | 16896 => assert!(killed >= 4),
                    16981 => assert!(killed >= 7),
                    _ => continue,
                }
                traps.insert(fx);
            } else if p.starts_with(&[35, 0, 20, 0]) && id(4) == me {
                held = i32_at(p, 12) & 0x20 != 0;
            } else if p.starts_with(&[35, 0, 41, 0]) && id(4) == me && i32_at(p, 16) == 15 {
                assert!(held && killed == 7 && root_tag.is_none());
                root_tag = Some(i32_at(p, 12));
            } else if p.starts_with(&[35, 0, 42, 0]) && id(4) == me && root_tag == Some(i32_at(p, 12)) {
                root_tag = None;
                released += 1;
            } else if p.starts_with(&[35, 0, 8, 0]) && id(4) == me {
                match i32_at(p, 12) {
                    1401 => stunned_until = now + 1500,
                    1402 => stunned_until = now + if killed < 7 { 1200 } else { 2000 },
                    _ => {}
                }
            } else if p.starts_with(&[32, 0, 7, 0]) && id(4) == gold && id(20) == me {
                // Ordinary critical swings also use 5622, but set the special-hit flag.
                if i32_at(p, 36) == 5622 && p[40] == 0 {
                    slams += 1;
                    combo |= held && root_tag.is_some();
                }
                if !combo || slams == 1 {
                    println!("Gold {now}ms: damage {} effect {} held {held} tag {root_tag:?}", i32_at(p, 28), i32_at(p, 36));
                }
            }
        }
        assert_eq!(won_flag(&replies), None);
        assert!(now < 240_000, "stalled at {:?}, {killed} dead, live {live:?}", g.state().position);
        if opened && loot.is_none() && !held && root_tag.is_none() && now >= stunned_until {
            let exit = fight.exit_spot();
            if distance(g.state().position, exit) <= 1. { break; }
            now += 100;
            replies = walk_step(&mut g, &terrain, exit, now).0;
            replies.extend(g.tick_at(now).unwrap().replies);
            continue;
        }
        now += 100;
        replies.clear();
        let here = g.state().position;
        if g.gameplay().unwrap().startup_health().unwrap().0 == 0 {
            recoveries += 1;
            assert!(recoveries <= 3, "out of lives after {killed} kills, {slams} slams");
            replies.extend(recover_in_place(&mut g, now).replies);
        } else if now >= stunned_until {
            if let Some((at, when)) = loot {
                if !held && distance(here, at) > 0.8 {
                    replies = walk_step(&mut g, &terrain, at, now).0;
                } else if !held && now > when + 500 {
                    assert!(paid.contains(&if killed == 1 { 4 } else { 22 }));
                    loot = None;
                }
            } else if let Some((&guid, &at)) = live.iter()
                .min_by(|(_, a), (_, b)| distance(here, **a).total_cmp(&distance(here, **b)))
            {
                let range = distance(here, at);
                // Circle inside the rim at hammer reach. Let Goldcrusher land the
                // full combo once without interrupting his wind-up with Glancing Blow.
                let face_gold = guid == gold && !combo;
                if !held && !face_gold && range < 4.2 {
                    let reached;
                    (replies, reached) = walk_step(&mut g, &terrain, corners[corner], now);
                    if reached {
                        corner = (corner + 1) % corners.len();
                    }
                } else if !held && range > 5. {
                    replies = walk_step(&mut g, &terrain, at, now).0;
                }
                if !face_gold && distance(g.state().position, at) <= 5. && now >= next_attack {
                    replies.extend(send(&mut g, &melee(guid), now).replies);
                    next_attack = now + 700;
                }
            } else if !held && distance(here, corners[0]) > 1. {
                replies = walk_step(&mut g, &terrain, corners[0], now).0;
                corner = 1;
            }
        }
        replies.extend(g.tick_at(now).unwrap().replies);
    }
    assert_eq!(names, [410341, 412569, 412569, 410342, 412569, 412569, 412569, 410353]);
    assert_eq!(announcements, [438818, 438819, 438820, 438821, 438822, 438823, 438824, 438826]);
    assert_eq!(traps, BTreeSet::from([16893, 16894, 16895, 16896, 16981]));
    assert!(combo && released > 0 && live.is_empty(), "{released} roots, {slams} slams");
    assert_eq!(g.run_phase(), Some(EncounterPhase::Fighting));
    // Each of the five gladiators can also roll a small or large tier-one pile.
    let mut guaranteed: Vec<_> = paid.iter().copied().filter(|v| !matches!(v, 2 | 6)).collect();
    guaranteed.sort_unstable();
    assert_eq!(guaranteed, [4, 22]);
    assert!(paid.len() <= 7);
    let collected = paid.iter().sum::<u32>();
    assert_eq!(coins(&g), before + collected);
    let kill_stars = brawler_stars(&g);
    let results = send(&mut g, &interact(fight.guid(None)), now + 500);
    assert_eq!(won_flag(&results.replies), Some(1));
    assert!(said(&results.replies, speaker, 438828));
    assert!(send(&mut g, &[26, 0, 42, 0], now + 1500).began_zoning);
    send(&mut g, &13_u16.to_le_bytes(), now + 1600);
    send(&mut g, &10_u16.to_le_bytes(), now + 1700);
    assert_eq!((g.state().zone_id, g.state().position, g.state().rotation), (0, door.at, entry_rotation));
    assert_eq!(brawler_stars(&g), kill_stars + 50);
    assert_eq!(coins(&g), before + collected);
    println!("Dome clear {now}ms: 8 fighters, {released} roots, {slams} slams, {recoveries} recoveries, +{collected} coins {paid:?}, {kill_stars} kill XP +50 victory XP");
    drop(g);
    drop(fixture);
}

#[test]
fn sheep_watch_starter_brawler_herds_the_flock_and_faces_both_alphas() {
    let table = table();
    let door = row(&table, "sheep_watch");
    let Some(StarterArena { mut g, ready, terrain, entry_rotation, fixture }) = starter_brawler(door, 1238, &[
        ("obs", "7b979d8cf97a8bdabf5d1e6655ce29b02036b884d07a11f6d50e39b94044d0ab"),
        ("hgt", "d18360ac3721e35c60672864094d809133b66aec35236017170aa389d54870fb"),
    ]) else { return };
    let fight = shipped_fight(13041);
    let member = |key: &str| {
        let slot = fight.roster.iter().position(|a| a.key == key).unwrap();
        (fight.guid(Some(slot)), fight.roster[slot].spot)
    };
    let flock = [1, 2, 5, 4, 6, 3].map(|n| member(&format!("sheep_{n}")));
    let [female, male] = ["female", "boss"].map(|key| member(key).0);
    let coins = |g: &Gateway| g.gameplay().unwrap().inventory_state().coins;
    let potions = |g: &Gateway| g.gameplay().unwrap().inventory_state().items.iter()
        .filter(|item| item.definition_id == 3082).map(|item| item.count).sum::<u32>();
    let before = coins(&g);
    let starting_potions = potions(&g);
    let mut now = 700;
    let mut next = 0;
    let mut gathered = BTreeSet::new();
    let mut live = std::collections::BTreeMap::new();
    let mut spawned = BTreeSet::new();
    let mut dead = BTreeSet::new();
    let mut knockouts = 0;
    let mut notices = Vec::new();
    let mut howls = [0; 2];
    let mut opened = false;
    let mut next_attack = now;
    let mut replies = ready.replies;
    let mut loot = None;
    let center = [383., -57., 552.];
    loop {
        for p in replies.iter().map(|r| unframe(r)) {
            let id = |at: usize| u64::from_le_bytes(p[at..at + 8].try_into().unwrap());
            if p.starts_with(&[35, 0, 2, 0]) {
                let guid = id(4);
                if guid == fight.guid(None) {
                    assert!(!opened && dead.contains(&male));
                    opened = true;
                    continue;
                }
                let npc = parse_add_npc(p).unwrap();
                match npc.name_string_id {
                    92266 | 92276 | 92277 => {
                        assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (0, 1));
                        assert!(spawned.insert(guid), "duplicate wolf {guid}");
                        assert_eq!(guid == female, npc.name_string_id == 92276);
                        assert_eq!(guid == male, npc.name_string_id == 92277);
                        assert!(guid != male || dead.contains(&female));
                        let [x,y,z,_] = npc.position;
                        live.insert(guid, [x,y,z]);
                    }
                    2059 => assert_eq!(npc.unknown_flag_41, 0),
                    _ => {}
                }
            } else if p.starts_with(&[125, 0]) {
                let guid = id(2);
                let pos = [10,14,18].map(|i| f32::from_le_bytes(p[i..i+4].try_into().unwrap()));
                if let Some(at) = live.get_mut(&guid) {
                    *at = pos;
                } else if flock.iter().any(|a| a.0 == guid) && distance(pos, center) < 5.5 {
                    gathered.insert(guid);
                }
            } else if p.starts_with(&[35, 0, 5, 0]) && i32_at(p, 20) == 0 {
                let guid = id(4);
                assert!(!flock.iter().any(|a| a.0 == guid), "lost a sheep at {now}ms");
                if let Some(at) = live.remove(&guid) {
                    assert!(dead.insert(guid));
                    if guid == female || guid == male {
                        assert_eq!(dead.len(), if guid == female {29} else {51});
                        loot = Some((at, now));
                    }
                    if dead.len() % 7 == 0 || loot.is_some() {
                        println!("Sheep Watch {now}ms: {} dead, {} gathered, hp {:?}, coins +{}",
                            dead.len(), gathered.len(), g.gameplay().unwrap().startup_health(), coins(&g)-before);
                    }
                }
            } else if p.starts_with(&[35, 0, 8, 0]) && i32_at(p, 12) == 5021 {
                let leader = id(4);
                assert!(leader == female || leader == male);
                howls[usize::from(leader == male)] += 1;
            } else if p.starts_with(&[103, 0]) {
                notices.push(i32_at(p, 2));
            }
        }
        assert_eq!(won_flag(&replies), None);
        assert!(now < 180_000, "stalled at {:?}, {} dead, live {live:?}", g.state().position, dead.len());
        if g.gameplay().unwrap().startup_health().unwrap().0 == 0 {
            knockouts += 1;
            assert!(knockouts <= 5, "out of lives after {} kills", dead.len());
            recover_in_place(&mut g, now + 50);
            println!("Sheep Watch free recovery {knockouts} at {now}ms after {} kills", dead.len());
        }
        if opened && loot.is_none() { break; }
        now += 100;
        replies.clear();
        let here = g.state().position;
        if let Some(&(guid, position)) = flock.get(next) {
            if distance(here, position) < 5.8 {
                replies = send(&mut g, &interact(guid), now).replies;
                next += 1;
            } else {
                replies = walk_step(&mut g, &terrain, position, now).0;
            }
        } else if let Some((pile, killed)) = loot {
            // Reaching the body before the burst finishes doesn't collect the pile.
            if distance(here, pile) > 0.8 {
                replies = walk_step(&mut g, &terrain, pile, now).0;
            }
            if now > killed + 500 {
                assert_eq!(coins(&g) - before, if opened { 14 + 20 + 51 } else { 14 });
                loot = None;
            }
        } else {
            // Wolves leap in from outside. Never walk through the rail to attack a locked alpha.
            let nearest = live.iter().filter(|(_, p)| p[2] < 562. && p[1] < -55.)
                .min_by(|(_, a), (_, b)| distance(here, **a).total_cmp(&distance(here, **b)));
            if let Some((&id, &at)) = nearest {
                if distance(here, at) > 3.8 {
                    replies = walk_step(&mut g, &terrain, at, now).0;
                } else if now >= next_attack {
                    replies = send(&mut g, &melee(id), now).replies;
                    next_attack = now + 700;
                }
            } else if distance(here, center) > 1. {
                replies = walk_step(&mut g, &terrain, center, now).0;
            }
        }
        replies.extend(g.tick_at(now).unwrap().replies);
    }
    assert_eq!(gathered.len(), 6);
    assert_eq!(howls, [4, 3]);
    assert_eq!(notices, [92655, 93733, 93734, 93735, 93736]);
    assert_eq!((spawned.len(), dead.len()), (51, 51));
    assert!(live.is_empty());
    assert_eq!(g.run_phase(), Some(EncounterPhase::Fighting));
    let run = g.snapshot().gameplay.unwrap().encounter.unwrap().active.unwrap();
    let wire = serde_json::to_value(run.run_save.unwrap()).unwrap();
    let saved = director::Run::restore(&fight, &serde_json::from_value(wire).unwrap(), now).unwrap();
    assert_eq!((saved.knockouts, saved.kills), (knockouts, 51));
    assert!(saved.exit_is_open());
    let exit = fight.exit_spot();
    while distance(g.state().position, exit) > 1. {
        now += 100;
        assert!(now < 190_000);
        walk_step(&mut g, &terrain, exit, now);
        g.tick_at(now).unwrap();
    }
    assert_eq!(coins(&g), before + 14 + 20 + 51, "two alpha piles and member bonus");
    let kill_stars = brawler_stars(&g);
    now = (now + 500).next_multiple_of(6) + 4;
    let results = send(&mut g, &interact(fight.guid(None)), now);
    assert_eq!(won_flag(&results.replies), Some(1));
    let state = g.snapshot().gameplay.unwrap();
    assert_eq!(state.profiles.unwrap().experience[&BRAWLER], kill_stars + 122);
    assert_eq!(state.inventory.coins, before + 14 + 20 + 51 + 14);
    let landing = rows(&results.replies, 39, 45);
    assert_eq!(landing.len(), 1);
    assert_eq!(encounter_card::read_landing(landing[0]).items[0].0, 3082);
    assert!(send(&mut g, &[26, 0, 42, 0], now + 1000).began_zoning);
    send(&mut g, &13_u16.to_le_bytes(), now + 1100);
    send(&mut g, &10_u16.to_le_bytes(), now + 1200);
    assert_eq!((g.state().zone_id, g.state().position, g.state().rotation), (0, door.at, entry_rotation));
    assert_eq!(potions(&g), starting_potions + 3);
    assert_eq!(coins(&g), before + 99);
    assert_eq!(brawler_stars(&g), kill_stars + 122);
    println!("Sheep Watch clear {now}ms: six sheep, 49 wolves, both alphas, +99 coins, {kill_stars} kill XP +122 victory XP, three potions");
    drop(g);
    drop(fixture);
}

/// Replay the observed entrance walk, clear both tunnels and earn the Hive results.
/// Unlike the whole-route script below, this is a fresh player with no admin commands.
#[test]
fn hive_starter_brawler_destroys_both_tunnels() {
    let table = table();
    let door = row(&table, "bixie_hive");
    let Some(StarterArena { mut g, ready, terrain, entry_rotation, fixture }) = starter_brawler(door, 1203, &[
        ("obs", "83f163a5dc6fd6fe57bfbdc819ae9cbbe1bcaaf8a91d1c41056358841bb0af68"),
    ]) else { return };
    let room = fixture.root.join("terrain");
    let content = fixture.root.join("content");
    let me = g.state().guid;
    let fresh = g.snapshot().gameplay.unwrap();
    let hive = director::load_dir(&content).unwrap().into_iter().find(|f| f.id == 13003).unwrap();
    let queen = hive.guid(Some(hive.roster.iter().position(|a| a.key == "speaker").unwrap()));
    let crowned = packets(&ready.replies, [35, 0, 2, 0]).into_iter()
        .find(|p| p[4..12] == queen.to_le_bytes()).map(|p| parse_add_npc(p).unwrap()).unwrap();
    assert_eq!((crowned.name_string_id, crowned.model_id), (16234, 217));
    let [qx, qy, qz, _] = crowned.position;
    let mut queen_call = None;
    let mut outer_wave = None;
    let mut defense = None;
    let mut promised = None;
    let mut hearts = Vec::new();
    let fourth = hive.roster.iter().position(|a| a.key == "captive_4").unwrap();
    let worker = hive.guid(Some(fourth));
    let mut freed_at = None;
    let mut thanked = false;
    let mut departed = false;
    let mut third_wave = None;
    let mut betrayal = None;
    let party = ["boss", "fauzz_guard", "fauzz_mage"].map(|key| {
        hive.guid(Some(hive.roster.iter().position(|a| a.key == key).unwrap()))
    });
    let mut arrivals = [None; 3];
    const KEYS: [&str; 82] = [
        "approach_1", "approach_2", "approach_3", "approach_4",
        "g1", "g2", "g3", "g4", "ledge_mage_1", "ledge_mage_2",
        "g5", "g6", "junction_1", "junction_2", "g7", "junction_mage",
        "side_guard", "g8", "g9", "g10", "g11", "g12", "side_mage_1", "side_mage_2",
        "g13",
        "g14", "g15", "tunnel_1_guard_2",
        "tunnel_1_guard_3", "tunnel_1_guard_5", "tunnel_1_guard_6",
        "tunnel_1_guard_1", "tunnel_1_guard_4",
        "g16", "g17", "g18", "g19", "crossing_guard",
        "tunnel_2_guard_4", "tunnel_2_guard_3", "tunnel_2_guard_1", "tunnel_2_guard_2",
        "tunnel_2_mage_1", "tunnel_2_mage_2",
        "g21", "g20", "g23", "g22", "elite_guard_1", "elite_guard_2",
        "bend_guard", "g24", "g25", "g26", "g27", "bend_mage_1", "bend_mage_2",
        "basin_guard_1", "g28", "basin_guard_2", "g29", "g31", "g30",
        "pass_guard_1", "g32", "pass_guard_2", "g33", "g34", "g35", "pass_mage_1", "pass_mage_2",
        "w1.0.0.0", "w1.0.1.0", "w1.0.2.0",
        "g36", "g37", "g38",
        "w2.0.0.0", "w2.0.1.0",
        "w3.0.0.0", "w3.0.1.0", "w3.0.2.0",
    ];
    // Only advance once this group is dead. The side chamber requires a turn around the rock.
    let packs: &[(&str, std::ops::Range<usize>, &[[f32; 2]])] = &[
        ("approach", 0..4, &[[309., 260.]]),
        ("ledge", 4..10, &[[274.5, 265.5]]),
        ("junction", 10..16, &[[254.5, 290.2]]),
        ("side", 16..24, &[[266., 305.], [292., 308.]]),
        // Stay on the low-Z side of the raised ridge at (249, 307) before turning toward g13.
        ("elite", 24..25, &[[292., 308.], [266., 305.], [245., 303.5], [240., 308.5]]),
        // Let the sentries come to the player instead of entering all eight alert radii at once.
        ("bridge", 25..26, &[[238., 315.], [247., 320.5]]),
        ("near sentries", 26..28, &[[251., 324.]]),
        ("west sentries", 28..31, &[[248., 328.]]),
        ("last sentries", 31..33, &[[252., 332.]]),
        ("crossing east", 33..34, &[[234., 351.], [228., 347.], [219.5, 339.5]]),
        ("crossing near", 34..35, &[[218.5, 336.]]),
        ("crossing pair", 35..37, &[[215., 337.]]),
        ("crossing rear", 37..38, &[[209., 334.]]),
        ("second approach", 38..39, &[[202., 324.]]),
        ("second center", 39..40, &[[205.5, 321.5]]),
        ("second east", 40..41, &[[211., 319.5]]),
        ("second rear", 41..42, &[[212., 315.5]]),
        // Skirt the raised lip west of (206, 312) instead of walking through it.
        ("second mages", 42..44, &[[208., 314.], [207., 311.], [205., 310.]]),
        // Walk back around the ridge, then stay east of the ravine until past the Elite.
        ("west approach", 44..45, &[
            [202., 306.], [207., 311.], [208., 314.], [206., 321.], [205., 333.], [190., 344.5],
        ]),
        ("west elite", 45..46, &[[191.8, 346.8]]),
        ("west flank", 46..47, &[[197.5, 350.5]]),
        ("west center", 47..48, &[[193., 349.]]),
        ("west rear", 48..49, &[[191., 349.8]]),
        ("west tail", 49..50, &[[190., 352.5]]),
        ("bend approach", 50..51, &[
            [176.5, 384.5], [175.5, 385.5], [175., 387.5], [174., 399.5],
        ]),
        ("bend right", 51..52, &[[176., 404.]]),
        ("bend left", 52..53, &[[171.5, 405.8]]),
        ("bend mages", 53..57, &[[175., 409.], [175.5, 414.]]),
        // The basin worker is still available on the filmed return. Leave the fourth
        // rescue for the far side of the Queen, even though this worker is closer.
        ("basin front", 57..59, &[[170., 425.5], [166., 426.5], [161.6, 426.2]]),
        ("basin south", 59..60, &[[160.8, 429.7]]),
        ("basin center", 60..62, &[[159., 426.]]),
        ("basin rear", 62..63, &[[157., 426.]]),
        ("pass approach", 63..64, &[[146.5, 420.], [114.5, 415.]]),
        ("pass right", 64..65, &[[119., 412.]]),
        ("pass mages", 65..71, &[[116., 409.5], [113., 404.]]),
        ("outer captors", 71..74, &[
            [114., 399.], [115., 395.], [117., 389.], [115., 380.], [114., 377.],
        ]),
        // Pull the standing guards back through the pass. Closing directly on
        // the stationary mage would trigger the Queen's next wave mid-fight.
        ("royal guards", 74..77, &[
            [114., 373.], [114., 369.5], [114., 373.], [114., 379.], [115., 384.], [117., 388.],
        ]),
        // Free the east worker during the long approach, not in a paused arena.
        ("queen defense", 77..79, &[
            [115., 380.], [114., 373.], [114., 369.5], [114., 362.], [116.6, 356.6],
            [139.6, 350.6], [140.8, 350.], [139.6, 350.6], [116.6, 356.6],
        ]),
        ("last guard", 79..82, &[]),
    ];
    let mage = KEYS.map(|k| matches!(k,
        "g4" | "ledge_mage_1" | "ledge_mage_2" | "g7" | "junction_mage"
        | "g11" | "g12" | "side_mage_1" | "side_mage_2"
        | "tunnel_2_mage_1" | "tunnel_2_mage_2" | "g27" | "bend_mage_1" | "bend_mage_2"
        | "g35" | "pass_mage_1" | "pass_mage_2" | "w1.0.2.0" | "g38" | "w2.0.1.0" | "w3.0.2.0"
    ));
    let slots = KEYS.map(|key| hive.roster.iter().position(|a| a.key == key).unwrap());
    let guards = slots.map(|i| hive.guid(Some(i)));
    let mut hp = [0; KEYS.len()];
    let mut present = slots.map(|i| hive.roster[i].start);
    let mut positions = slots.map(|i| hive.roster[i].spot);
    let check_spawn = |i: usize, replies: &[Vec<u8>]| {
        let guid = guards[i];
        let add = packets(replies, [35, 0, 2, 0]).into_iter()
            .find(|p| p[4..12] == guid.to_le_bytes()).unwrap();
        let npc = parse_add_npc(add).unwrap();
        let identity = match KEYS[i] {
            "g13" | "g20" => (16346, 218),
            _ if mage[i] => (16347, 211),
            _ => (16348, 220),
        };
        assert_eq!((npc.name_string_id, npc.model_id), identity);
        assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (0, 1), "{}", KEYS[i]);
        let bar = packets(replies, [35, 0, 5, 0]).into_iter()
            .find(|p| p[4..12] == guid.to_le_bytes()).unwrap();
        let full = i32_at(bar, 20);
        assert_eq!(full, i32_at(bar, 16));
        assert!(full > 0);
        ([npc.position[0], npc.position[1], npc.position[2]], full)
    };
    for i in 0..KEYS.len() {
        if present[i] {
            (positions[i], hp[i]) = check_spawn(i, &ready.replies);
        } else {
            assert!(packets(&ready.replies, [35, 0, 2, 0]).into_iter()
                .all(|p| p[4..12] != guards[i].to_le_bytes()));
        }
    }
    assert_eq!(hp[..4], [260; 4]);
    let home = positions;
    // Native .54 waypoints end at frame 32. Subsequent pulls are server exercises.
    let observed = [
        [358.94128, 84.74055, 233.95297], [357.50696, 84.32204, 237.05998],
        [356.19003, 83.655365, 239.89444], [354.96844, 82.597786, 242.55237],
        [353.97577, 82.21284, 244.71313], [352.8517, 81.85709, 246.80429],
        [349.2774, 81.53901, 247.64035], [345.72635, 81.05926, 248.46713],
        [342.1222, 80.65656, 249.30403], [339.02106, 80.395035, 250.02588],
        [335.6938, 80.059715, 250.8004], [332.85568, 80.07199, 251.45856],
        [330.0031, 80.08692, 252.12196],
    ];
    let mut now = 700;
    let mut barks = [None; KEYS.len()];
    let mut chased = [false; KEYS.len()];
    let mut casts = [None; KEYS.len()];
    let mut dodged = [false; KEYS.len()];
    let mut hits = [0; KEYS.len()];
    let mut landed = 0;
    let mut knockouts = 0u32;
    let mut next_swing = now;
    let mut waypoint = 0;
    let mut pack = 0;
    let mut leg = 0;
    let step_toward = |g: &mut Gateway, to: [f32; 3], now| walk_step(g, &terrain, to, now);
    let follow = |g: &mut Gateway, mut now: u64, route: &[[f32; 2]]| {
        for &[x, z] in route {
            loop {
                now += 100;
                let (_, reached) = step_toward(g, [x, 0., z], now);
                g.tick_at(now).unwrap();
                if reached {
                    break;
                }
            }
        }
        now
    };
    let rescue_worker = |g: &mut Gateway, mut now: u64, key: &str, route: &[[f32; 2]]| {
        let worker = hive.roster.iter().position(|a| a.key == key).unwrap();
        let guid = hive.guid(Some(worker));
        let at = hive.roster[worker].spot;
        let stars = |replies: &[Vec<u8>], op| packets(replies, [35, 0, op, 0]).iter()
            .any(|p| p[4..12] == guid.to_le_bytes());
        assert!(stars(&ready.replies, 41));
        let rise = |replies: &[Vec<u8>]| packets(replies, [35, 0, 8, 0]).iter()
            .any(|p| p[4..12] == guid.to_le_bytes() && i32_at(p, 12) == 1403 && p[20] == 0);
        assert!(distance(g.state().position, at) > 12.);
        let far = send(g, &interact(guid), now + 50);
        assert!(!stars(&far.replies, 42) && !rise(&far.replies) && panel_twins(&far.replies) == 0);
        now = follow(g, now, route);
        for _ in 0..50 {
            if distance(g.state().position, at) < 2. {
                break;
            }
            now += 100;
            step_toward(g, at, now);
            g.tick_at(now).unwrap();
        }
        assert!(distance(g.state().position, at) < 2.);
        now += 100;
        let freed = send(g, &interact(guid), now);
        assert!(stars(&freed.replies, 42) && rise(&freed.replies) && panel_twins(&freed.replies) > 0);
        assert!(!said(&freed.replies, guid, 130474));
        let replay = send(g, &interact(guid), now + 100);
        assert!(!stars(&replay.replies, 42) && !rise(&replay.replies) && panel_twins(&replay.replies) == 0);
        assert!(!said(&g.tick_at(now + 999).unwrap().replies, guid, 130474));
        assert!(said(&g.tick_at(now + 1000).unwrap().replies, guid, 130474));
        // RemovePlayer carries a two-byte removal mode before the GUID, unlike animation packets.
        let gone = |replies: &[Vec<u8>]| packets(replies, [35, 0, 3, 0]).iter()
            .any(|p| p[4..6] == 1u16.to_le_bytes() && p[6..14] == guid.to_le_bytes());
        assert!(!gone(&g.tick_at(now + 17999).unwrap().replies));
        assert!(gone(&g.tick_at(now + 18000).unwrap().replies));
        println!("{key} at {now}ms: 1403, thanks at +1000, departed at +18000, duplicate inert");
        now + 18000
    };
    let [tunnel, second] = ["tunnel_1", "tunnel_2"].map(|key| {
        hive.guid(Some(hive.roster.iter().position(|a| a.key == key).unwrap()))
    });
    let brood = |number| [1, 2, 3, 4].map(|i| {
        let key = format!("drone_{number}_{i}");
        hive.guid(Some(hive.roster.iter().position(|a| a.key == key).unwrap()))
    });
    let eastern_rooms = |g: &mut Gateway, mut now| {
        let (end, downs) = destroy_tunnel(g, &ready.replies, tunnel, brood(1), now, step_toward,
            [240.5, 80.23, 347.5], 80.1, None);
        assert_eq!(downs, 0);
        now = end;
        // The upper worker and the lower pocket are separated by a wall. Return to the mouth
        // between them; the descent must stay on the upper surface until the ramps meet.
        now = rescue_worker(g, now, "captive_2", &[
            [235.5, 358.5], [235., 362.5], [234., 364.5], [233., 372.], [233.5, 372.], [237.5, 379.],
        ]);
        now = rescue_worker(g, now, "captive_3", &[
            [234., 371.5], [234., 364.], [239.5, 351.], [240.5, 347.5],
            [248., 335.], [256.5, 359.], [262.5, 382.5],
        ]);
        follow(g, now, &[[256.5, 359.], [248., 335.], [240.5, 347.5]])
    };
    let check_progress = |g: &Gateway, now, knockouts, kills, workers| {
        assert_eq!(g.run_phase(), Some(EncounterPhase::Fighting));
        let run = g.snapshot().gameplay.unwrap().encounter.unwrap().active.unwrap();
        // Free goals count departed captives on restore, not explicit script credits.
        let wire = serde_json::to_value(run.run_save.unwrap()).unwrap();
        let saved = serde_json::from_value(wire).unwrap();
        let restored = director::Run::restore(&hive, &saved, now).unwrap();
        assert_eq!(restored.knockouts, knockouts);
        assert_eq!(restored.kills as usize, kills);
        assert!(!restored.exit_is_open());
        let (_, freed, required) = restored.goal("bonus").unwrap();
        assert_eq!((freed, required), (workers, 4));
        println!("at {now}ms, restored {kills} kills, {freed}/{required}, HP {:?}, KO {knockouts}",
            g.gameplay().unwrap().startup_health());
    };
    let mut pile = None;
    let mut counterattack = false;
    let mut second_warning = None;
    let initial_coins = g.gameplay().unwrap().inventory_state().coins;
    let mut before = initial_coins;
    for _ in 0..3200 {
        now += 100;
        let (name, group, path) = &packs[pack];
        let from = g.state().position;
        let mut replies = Vec::new();
        if let Some(&to) = observed.get(waypoint) {
            let reached;
            (replies, reached) = step_toward(&mut g, to, now);
            if reached {
                let step = g.state().position;
                assert!(distance(step, to) < 0.5, "waypoint {waypoint}: {step:?} vs {to:?}");
                waypoint += 1;
                if waypoint == observed.len() {
                    assert!(barks.iter().all(Option::is_none));
                    assert_eq!(positions, home);
                    assert_eq!(g.gameplay().unwrap().startup_health(), Some((500, 500)));
                    println!("frame32 {now}ms {step:?} ranges={:?}", home.map(|p| distance(step, p)));
                }
            }
        } else if let Some(&[x, z]) = path.get(leg) {
            let reached;
            (replies, reached) = step_toward(&mut g, [x, from[1], z], now);
            leg += usize::from(reached);
        } else if group.clone().all(|i| mage[i] || hp[i] == 0)
            && let Some(i) = group.clone().filter(|&i| hp[i] > 0)
            .min_by(|&a, &b| distance(from, positions[a]).total_cmp(&distance(from, positions[b])))
            && distance(from, positions[i]) > 4.
        {
            // A ranged attacker may hold outside melee reach instead of closing on us.
            replies = step_toward(&mut g, positions[i], now).0;
        }
        let here = g.state().position;
        if *name == "queen defense" && freed_at.is_none() && distance(here, hive.roster[fourth].spot) < 2. {
            assert!(defense.is_some());
            let rescue = send(&mut g, &interact(worker), now);
            assert!(panel_twins(&rescue.replies) > 0);
            assert!(packets(&rescue.replies, [35, 0, 42, 0]).iter().any(|p| p[4..12] == worker.to_le_bytes()));
            assert!(packets(&rescue.replies, [35, 0, 8, 0]).iter()
                .any(|p| p[4..12] == worker.to_le_bytes() && i32_at(p, 12) == 1403));
            freed_at = Some(now);
            replies.extend(rescue.replies);
            println!("fourth worker freed at {now}ms");
        }
        // A solo soldier can die before its first swing. Let the western groups initiate contact.
        if now >= next_swing && (!counterattack || group.clone().any(|i| hits[i] > 0))
            && let Some(i) = group.clone()
            .find(|&i| hp[i] > 0 && distance(here, positions[i]) <= 4.)
        {
            replies.extend(send(&mut g, &melee(guards[i]), now).replies);
            next_swing = now + 700;
        }
        replies.extend(g.tick_at(now).unwrap().replies);
        for p in replies.iter().map(|r| unframe(r)) {
            let id = |at: usize| u64::from_le_bytes(p[at..at+8].try_into().unwrap());
            // Closing to melee range on the last mage can engage the mound before the mage dies.
            if tunnel_warning(p) {
                assert_eq!(*name, "second mages");
                assert!(second_warning.replace(now).is_none());
            }
            if p.starts_with(&[15, 0, 4, 0]) && id(4) == queen {
                assert_eq!(&p[16..23], &[0, 1, 1, 3, 0, 0, 0]);
                let line = i32_at(p, 12);
                println!("Queen line {line} at {now}ms");
                match line {
                    14787 => {
                        if let Some(last) = queen_call.replace(now) {
                            assert_eq!(now - last, 16_500);
                        } else {
                            assert_eq!(*name, "outer captors");
                        }
                    }
                    38625 => {
                        assert_eq!(*name, "queen defense");
                        assert!((11.1..=12.01).contains(&distance(here, [qx, qy, qz])));
                        assert!(defense.replace(now).is_none());
                    }
                    421146 => {
                        assert_eq!(now, defense.unwrap() + 4000);
                        assert!(promised.replace(now).is_none());
                    }
                    // WaveLeft uses the age of the previous wave, not a pause
                    // after its final kill. The next wave can arrive in that reply.
                    38626 => {
                        assert!(now >= defense.unwrap() + 6000);
                        assert!(third_wave.replace(now).is_none());
                    }
                    38627 => {
                        assert!(now >= third_wave.unwrap() + 1000);
                        assert!(betrayal.replace(now).is_none());
                    }
                    _ => panic!("unexpected Queen line {line} during {name}"),
                }
            } else if p.starts_with(&[35, 0, 3, 0, 1, 0]) && id(6) == worker {
                assert_eq!(now, freed_at.unwrap() + 18_000);
                assert!(!departed);
                departed = true;
            } else if p.starts_with(&[15, 0, 4, 0]) && id(4) == worker {
                assert_eq!((i32_at(p, 12), now), (130474, freed_at.unwrap() + 1000));
                assert!(!thanked);
                thanked = true;
            } else if p.starts_with(&[15, 0, 4, 0])
                && let Some(i) = guards.iter().position(|&g| g == id(4)) && !mage[i]
            {
                let text = i32_at(p, 12);
                if barks[i].is_none() {
                    assert!(group.contains(&i), "{} alerted during {name}", KEYS[i]);
                    let range = distance(home[i], here);
                    println!("{} at {:?}: {text} at {now}ms, {range:.2}m from {here:?}", KEYS[i], home[i]);
                    if matches!(KEYS[i], "g13" | "g20") {
                        assert!(matches!(text, 38287 | 38288));
                    } else {
                        assert!(matches!(text, 38279..=38281));
                        if hive.roster[slots[i]].start {
                            assert!(range <= 15.01);
                        } else {
                            // Reinforcements arrive already alerted, unlike standing guards.
                            assert_eq!(outer_wave, Some(now));
                            assert!(range > 15.);
                        }
                    }
                    barks[i] = Some(text);
                }
            } else if p.starts_with(&[125, 0]) && let Some(i) = guards.iter().position(|&g| g == id(2)) {
                positions[i] = [10usize, 14, 18].map(|at| f32::from_le_bytes(p[at..at+4].try_into().unwrap()));
                chased[i] |= distance(positions[i], here) < distance(home[i], here);
            } else if p.starts_with(&[35, 0, 5, 0]) && let Some(i) = guards.iter().position(|&g| g == id(4)) {
                hp[i] = i32_at(p, 20);
            } else if p.starts_with(&[35, 0, 2, 0]) {
                let actor = parse_add_npc(p).unwrap();
                assert_ne!(actor.name_string_id, 421147, "tunnel released a drone during {name}");
                if let Some(i) = guards.iter().position(|&g| g == actor.actor_id) {
                    assert!(!present[i]);
                    let range = distance(here, [qx, qy, qz]);
                    if KEYS[i].starts_with("w3.") {
                        assert_eq!(*name, "queen defense");
                        assert!(group.clone().all(|k| hp[k] == 0));
                        assert_eq!(third_wave, Some(now));
                    } else {
                        assert!(group.contains(&i));
                        if *name == "outer captors" {
                            assert!((31.1..=32.01).contains(&range), "wave at {range}m");
                            assert_eq!(*outer_wave.get_or_insert(now), now);
                        } else {
                            assert_eq!(*name, "queen defense");
                            assert!((11.1..=12.01).contains(&range), "defense at {range}m");
                        }
                    }
                    (positions[i], hp[i]) = check_spawn(i, &replies);
                    present[i] = true;
                    println!("{} at {now}ms: {} HP, {range:.2}m from Queen", KEYS[i], hp[i]);
                }
                if let Some(i) = party.iter().position(|&id| id == actor.actor_id) {
                    assert_eq!(*name, "last guard");
                    assert_eq!(betrayal, Some(now));
                    assert!(group.clone().all(|k| hp[k] == 0));
                    assert_eq!((actor.name_string_id, actor.model_id),
                        [(38510, 218), (16348, 220), (16347, 211)][i]);
                    assert_eq!((actor.hide_nameplate, actor.unknown_flag_41), (0, 1));
                    let bar = packets(&replies, [35, 0, 5, 0]).into_iter()
                        .find(|p| p[4..12] == party[i].to_le_bytes()).unwrap();
                    let full = [5320, 260, 260][i];
                    assert_eq!((i32_at(bar, 16), i32_at(bar, 20)), (full, full));
                    let [x, y, z, _] = actor.position;
                    assert!((x-148.).hypot(z-432.) < 12.);
                    assert!(arrivals[i].replace([x, y, z]).is_none());
                    println!("Fauzz party {i}: {full} HP at {x},{y},{z} at {now}ms");
                }
                if actor.model_id == 736 && *name == "queen defense" {
                    let elapsed = now - defense.unwrap();
                    let [x, _, z, _] = actor.position;
                    println!("healing pickup {x},{z} at +{elapsed}ms");
                    hearts.push((elapsed, x, z));
                }
                if actor.name_string_id == 139649 {
                    assert_eq!(actor.model_id, 841);
                    assert!(matches!(*name, "elite" | "west elite"));
                    assert!(pile.replace(actor.actor_id).is_none());
                }
            } else if p.starts_with(&[32, 0, 9, 0]) && id(4) == party[0] {
                panic!("boss bar before first damage");
            } else if p.starts_with(&[35, 0, 8, 0]) && [tunnel, second].contains(&id(4)) {
                assert_ne!(i32_at(p, 12), 2001, "tunnel summoned during {name}");
            } else if p.starts_with(&[35, 0, 8, 0]) && i32_at(p, 12) == 1113
                && let Some(i) = guards.iter().position(|&g| g == id(4)) && mage[i]
            {
                println!("{} cast 1113 at {now}ms from {:?}", KEYS[i], positions[i]);
                casts[i] = Some((now, here));
            } else if p.starts_with(&[32, 0, 7, 0]) && i32_at(p, 28) > 0 {
                if id(20) == me {
                    let i = guards.iter().position(|&g| g == id(4)).expect("unexpected attacker");
                    assert!(group.contains(&i), "{} joined {name} unexpectedly", KEYS[i]);
                    if mage[i] {
                        let (cast, _) = casts[i].take().expect("mage must wind up before contact");
                        assert!(now >= cast + 500);
                        if hp[i] == 0 {
                            assert_eq!(now, cast + 500, "already released lob");
                            println!("{} post-defeat impact at {now}ms", KEYS[i]);
                        }
                        if p[41] == 0 {
                            assert_eq!(i32_at(p, 36), 5409);
                        }
                        println!("{} hit after {}ms, damage {}", KEYS[i], now-cast, i32_at(p, 28));
                    }
                    hits[i] += 1;
                    knockouts += u32::from(p[41] != 0);
                } else if id(4) == me && guards.contains(&id(20)) {
                    landed += 1;
                }
            }
        }
        let health = g.gameplay().unwrap().startup_health().unwrap();
        if health.0 == 0 {
            println!("KO {knockouts} at {now}ms, remaining {hp:?}");
            assert!((1..=5).contains(&knockouts));
            recover_in_place(&mut g, now + 50);
        }
        for i in group.clone() {
            if let Some((cast, aim)) = casts[i]
                && now == cast + 500 && distance(here, aim) > 2.5
            {
                dodged[i] = true;
                println!("{} evaded at {now}ms", KEYS[i]);
            }
        }
        if *name == "last guard" {
            let age = now - third_wave.unwrap();
            // Even the longest approach starts under 70 m away at 5 m/s.
            // Allow time for detours, but not a fight stranded back in the basin.
            if age >= 25_000 {
                for i in group.clone() {
                    assert!(hp[i] == 0 || distance(positions[i], here) < 20.,
                        "{} stalled at {:?}, player {here:?}", KEYS[i], positions[i]);
                }
            }
        }
        if group.clone().all(|i| present[i] && hp[i] == 0) {
            // A released lob survives its caster. Keep processing the same group's
            // damage packets through the landing tick before switching to idle regen.
            if group.clone().any(|i| casts[i].is_some_and(|(at, _)| now < at + 500)) {
                continue;
            }
            for i in group.clone() {
                if let Some((at, aim)) = casts[i] {
                    if now == at + 500 && distance(here, aim) <= 2.5 && health.0 > 0 {
                        panic!("{} lost its released lob on defeat at {now}ms", KEYS[i]);
                    }
                }
            }
            assert_eq!((waypoint, leg), (observed.len(), path.len()));
            for i in group.clone().filter(|&i| !mage[i]) {
                assert!(chased[i], "{} never chased", KEYS[i]);
                // The distant reinforcements have no engagement bark.
                assert_eq!(barks[i].is_some(), !matches!(*name, "queen defense" | "last guard"), "{}", KEYS[i]);
            }
            assert!(group.clone().any(|i| hits[i] > 0));
            if group.clone().any(|i| mage[i]) {
                assert!(group.clone().any(|i| mage[i] && (hits[i] > 0 || (*name == "queen defense" && dodged[i]))));
            }
            assert_eq!(g.run_phase(), Some(EncounterPhase::Fighting));
            println!("{name} {now}ms: {health:?} landed={landed} received={hits:?} KO={knockouts}");
            if *name == "queen defense" {
                assert!(present[79..].iter().all(|&seen| seen));
                check_progress(&g, now, knockouts, group.end + 10, 4);
            }
            if *name == "side" {
                now = rescue_worker(&mut g, now, "captive_1", &[]);
            }
            if *name == "last sentries" {
                // Heal outside the alert radius before starting the timed brood check.
                now = rest_in_hive(&mut g, now);
                now = eastern_rooms(&mut g, now);
                counterattack = true;
                println!("back at tunnel at {now}ms, HP {:?}", g.gameplay().unwrap().startup_health());
            }
            if *name == "second mages" {
                // The second pivot is below the floor; use the filmed position above it.
                let (end, downs) = destroy_tunnel(&mut g, &ready.replies, second, brood(2), now,
                    step_toward, [195.83, 82.338, 297.31], 82.85, second_warning);
                now = end;
                knockouts += downs;
                assert!(knockouts <= 5);
                check_progress(&g, now, knockouts, group.end + 10, 3);
            }
            if matches!(*name, "west tail" | "bend mages" | "basin rear" | "pass right"
                | "pass mages" | "outer captors" | "royal guards")
            {
                check_progress(&g, now, knockouts, group.end + 10, 3);
                now = rest_in_hive(&mut g, now);
            }
            if matches!(*name, "elite" | "west elite") {
                let coin = pile.take().expect("elite should drop one personal pile");
                let burst = packets(&replies, [35, 0, 41, 0]).into_iter()
                    .find(|p| p[4..12] == coin.to_le_bytes()).unwrap();
                assert_eq!(i32_at(burst, 16), 15093);
                assert_eq!(burst[20..28], guards[group.start].to_le_bytes());
                let click = interact(coin);
                let early = send(&mut g, &click, now + 499);
                assert!(packets(&early.replies, [38, 0, 19, 0]).is_empty());
                assert_eq!(g.gameplay().unwrap().inventory_state().coins, before);
                let claimed = send(&mut g, &click, now + 500);
                let mut inner = claimed.replies.iter().map(|r| unframe(r));
                assert!(inner.any(|p| p.starts_with(&[35, 0, 42, 0]) && p[4..16] == burst[4..16]));
                let removed = inner.find(|p| p.starts_with(&[35, 0, 3, 0, 1, 0])
                    && p[6..14] == coin.to_le_bytes()).expect("stop burst before pickup");
                assert_eq!(i32_at(removed, 23), 15094);
                let wallet = packets(&claimed.replies, [38, 0, 19, 0]);
                assert_eq!(wallet.len(), 1);
                assert_eq!(i32_at(wallet[0], 4), (before + 28) as i32);
                let repeat = send(&mut g, &click, now + 600);
                assert!(packets(&repeat.replies, [38, 0, 19, 0]).is_empty());
                assert_eq!(g.gameplay().unwrap().inventory_state().coins, before + 28);
                before += 28;
                println!("{name} {now}ms: burst 15093, +499 early, +500 pickup 15094, +28 only once");
                now += 600;
            }
            pack += 1;
            leg = 0;
            if pack == packs.len() {
                break;
            }
        }
    }
    let health = g.gameplay().unwrap().startup_health().unwrap();
    println!("{now}ms guards={hp:?} blows={hits:?} player={health:?} landed={landed} KO={knockouts}");
    assert_eq!(pack, packs.len(), "fight stalled at {positions:?}");
    assert!(landed > 0);
    assert_eq!(hp, [0; KEYS.len()]);

    assert!(queen_call.is_some());
    assert!(thanked && departed && promised.is_some());
    assert!(arrivals.iter().all(Option::is_some));
    assert_eq!(hearts.len(), 4);
    for expected in [(4000, 116.61, 356.62), (4000, 115.1, 361.1),
                     (6000, 113.59, 395.51), (6000, 133.1, 417.1)] {
        assert!(hearts.contains(&expected), "missing healing pickup {expected:?}");
    }
    assert_eq!(g.gameplay().unwrap().inventory_state().coins, initial_coins + 56);
    check_progress(&g, now, knockouts, KEYS.len() + 10, 4);

    let gear = |bag: &osfr_tools::inventory::InventoryState| bag.items.iter()
        .filter(|item| (75853..=75858).contains(&item.definition_id))
        .map(|item| item.count).sum::<u32>();
    let earned = gear(&fresh.inventory) + 1;
    assert_eq!(gear(g.gameplay().unwrap().inventory_state()), earned, "fourth rescue pays immediately");
    let mut foes = arrivals.map(Option::unwrap);
    let mut remaining = [5320, 260, 260];
    let mut warning = None;
    let mut dodges = 0;
    let mut shown = false;
    let mut saved = false;
    let mut opened = false;
    let start = now;
    let mut back_at_queen = false;
    let mut eastbound = false;
    for _ in 0..700 {
        now += 100;
        let mut replies = Vec::new();
        let from = g.state().position;
        // Pass through the nearer heart on the way back to the Queen. Stand our
        // ground until the party arrives; don't fetch a stuck boss from the basin.
        if !back_at_queen {
            let (step, reached) = step_toward(&mut g, [115.1, 80.51, 361.1], now);
            replies = step;
            back_at_queen = reached;
        } else if warning.is_some_and(|at| (1800..=3500).contains(&(now - at)))
            || (warning.is_none() && remaining[1..] == [0, 0] && distance(from, foes[0]) < 3.2)
        {
            // Retreat along the cleared lane between swings. Random heart drops
            // aren't reliable enough to stand still and trade blows with Fauzz.
            let turn = [116.6, 81.13, 356.62];
            let east = [139.6, 80., 350.6];
            if distance(from, turn) < 1. {
                eastbound = true;
            } else if distance(from, east) < 1. {
                eastbound = false;
            }
            if distance(from, foes[0]) < 7. {
                let away = if eastbound { east } else { turn };
                replies = step_toward(&mut g, away, now).0;
            }
        } else if let Some(i) = [2, 1, 0].into_iter().find(|&i| remaining[i] > 0
            && (4.0..=12.0).contains(&distance(from, foes[i])))
            && !(1..=2).any(|j| remaining[j] > 0 && distance(from, foes[j]) <= 4.)
        {
            replies = step_toward(&mut g, foes[i], now).0;
        }
        let here = g.state().position;
        if now >= next_swing && let Some(i) = [2, 1, 0].into_iter()
            .find(|&i| remaining[i] > 0 && distance(here, foes[i]) <= 4.)
        {
            replies.extend(send(&mut g, &melee(party[i]), now).replies);
            next_swing = now + 700;
        }
        replies.extend(g.tick_at(now).unwrap().replies);
        for p in replies.iter().map(|r| unframe(r)) {
            let actor = |offset: usize| u64::from_le_bytes(p[offset..offset + 8].try_into().unwrap());
            if p.starts_with(&[125, 0]) && let Some(i) = party.iter().position(|&id| id == actor(2)) {
                foes[i] = [10, 14, 18].map(|at| f32::from_le_bytes(p[at..at + 4].try_into().unwrap()));
            } else if p.starts_with(&[35, 0, 5, 0]) && let Some(i) = party.iter().position(|&id| id == actor(4)) {
                remaining[i] = i32_at(p, 20);
                println!("boss party {now}ms: {remaining:?}");
            } else if p.starts_with(&[15, 0, 4, 0]) && actor(4) == party[0] && i32_at(p, 12) == 38640 {
                assert!(warning.replace(now).is_none());
                println!("Fauzz slam warning at {now}ms from {:?}", foes[0]);
            } else if p.starts_with(&[32, 0, 7, 0]) && actor(4) == party[0] && actor(20) == me {
                assert_ne!(i32_at(p, 36), 5622, "failed to dodge the warned slam");
            } else if p.starts_with(&[32, 0, 9, 0]) && actor(4) == party[0] {
                assert_eq!(p[12], 1);
                assert!(!shown);
                shown = true;
            } else if p.starts_with(&[15, 0, 4, 0]) && actor(4) == queen {
                assert!(!saved);
                match i32_at(p, 12) {
                    14787 => assert_eq!(now - queen_call.replace(now).unwrap(), 16_500),
                    38629 => saved = true,
                    line => panic!("unexpected Queen line {line} during boss"),
                }
            } else if p.starts_with(&[35, 0, 2, 0]) && actor(4) == hive.guid(None) {
                assert!(!opened);
                opened = true;
            }
        }
        if warning.is_some_and(|at| now == at + 3500) && remaining[0] > 0 {
            let range = distance(here, foes[0]);
            assert!(range > 6., "inside slam at {range}m");
            dodges += 1;
            warning = None;
            println!("Fauzz slam avoided at {range:.2}m at {now}ms");
        }
        assert_eq!(shown, remaining[0] < 5320);
        assert_eq!(saved, remaining[0] == 0);
        assert_eq!(opened, saved);
        assert!(g.gameplay().unwrap().startup_health().unwrap().0 > 0, "sixth KO at {now}: {remaining:?}");
        if now >= start + 25_000 {
            assert!((0..3).all(|i| remaining[i] == 0 || distance(here, foes[i]) < 20.),
                "boss party stalled: {foes:?} vs {here:?}, {remaining:?}");
        }
        assert_eq!(won_flag(&replies), None);
        if remaining == [0; 3] {
            break;
        }
    }
    assert_eq!(remaining, [0; 3]);
    assert!(dodges > 0);
    assert!(standing(&g).is_empty());
    let exit = hive.exit_spot();
    now = follow(&mut g, now, &[[exit[0], exit[2]]]);
    assert_eq!(g.run_phase(), Some(EncounterPhase::Fighting));
    let before_exit = g.snapshot().gameplay.unwrap();
    let stars = before_exit.profiles.unwrap().experience.get(&BRAWLER).copied().unwrap_or(0);
    let cleared_coins = initial_coins + 56 + 126; // Two piles, then the member grant on clear.
    assert_eq!(before_exit.inventory.coins, cleared_coins);
    assert_eq!(gear(&before_exit.inventory), earned);
    // Pick the coin landing so the guaranteed rescue item is accounted for separately.
    now = (now + 500).next_multiple_of(6) + 5;
    let use_exit = interact(hive.guid(None));
    let results = send(&mut g, &use_exit, now);
    assert_eq!(won_flag(&results.replies), Some(1));
    let landings = rows(&results.replies, 39, 45);
    assert_eq!(landings.len(), 1);
    let prize = encounter_card::read_landing(landings[0]);
    assert!(prize.items.is_empty());
    assert_eq!(prize.coins, 68);
    assert_eq!(rows(&results.replies, 39, 47).len(), 1);
    assert_eq!(packets(&results.replies, [32, 0, 9, 0]).into_iter()
        .filter(|p| p[4..12] == party[0].to_le_bytes()).map(|p| p[12]).collect::<Vec<_>>(), [0]);
    let paid = |g: &Gateway| {
        let state = g.snapshot().gameplay.unwrap();
        assert_eq!(gear(&state.inventory), earned);
        assert_eq!(state.inventory.coins, cleared_coins + 68);
        assert_eq!(state.profiles.unwrap().experience[&BRAWLER], stars + 228);
    };
    paid(&g);
    assert_eq!(won_flag(&send(&mut g, &use_exit, now + 500).replies), None);
    paid(&g);
    assert!(send(&mut g, &[26, 0, 42, 0], now + 1000).began_zoning);
    send(&mut g, &13_u16.to_le_bytes(), now + 1100);
    send(&mut g, &10_u16.to_le_bytes(), now + 1200);
    assert_eq!((g.state().zone_id, g.state().position, g.state().rotation), (0, door.at, entry_rotation));
    assert!(g.snapshot().gameplay.unwrap().encounter.unwrap().active.is_none());
    paid(&g);
    println!("exit {now}ms: {dodges} slams avoided, +228 stars, +126 member +68 wheel coins, one rescue item, returned");
    drop(g);
    drop(fixture);
    assert!(!room.exists() && !content.exists());
    println!("Hive clear: .54 collision, 82 defenders, 8 drones, 2 mounds, Fauzz and escorts, 4 workers, fixture removed");
}

// Spend real encounter ticks out of reach. Never inject a heal or skip the pickup/AI clock.
fn rest_in_hive(g: &mut Gateway, start: u64) -> u64 {
    let (initial, max) = g.gameplay().unwrap().startup_health().unwrap();
    assert!(initial > 0);
    if initial == max {
        return start;
    }
    let mut hp = initial;
    let mut last_heal = None;
    for tick in 1..=250 {
        let now = start + tick * 100;
        g.tick_at(now).unwrap();
        let current = g.gameplay().unwrap().startup_health().unwrap().0;
        if current != hp {
            // Five percent rounds to the nearest HP, including after a mid-run rank-up.
            assert_eq!(current, (hp + (max + 10) / 20).min(max));
            if let Some(previous) = last_heal {
                assert_eq!(now - previous, 1000);
            }
            last_heal = Some(now);
            hp = current;
            if hp == max {
                println!("idle regeneration {initial} → {hp} over {}ms", now - start);
                return now;
            }
        }
    }
    panic!("did not recover out of combat: {hp}/{max}");
}

fn brawler_stars(g: &Gateway) -> u32 {
    let stars = g.snapshot().gameplay.unwrap().profiles.unwrap().experience[&BRAWLER];
    assert!(stars > 0, "starter earned no combat stars");
    stars
}

fn recover_in_place(g: &mut Gateway, now: u64) -> GatewayOutcome {
    assert_eq!(g.run_phase(), Some(EncounterPhase::Fighting));
    let here = g.state().position;
    let coins = g.gameplay().unwrap().inventory_state().coins;
    // A starter can rank up during the fight. Recovery must preserve that new maximum.
    let (hp, max) = g.gameplay().unwrap().startup_health().unwrap();
    assert_eq!(hp, 0);
    assert!(max >= 500);
    let mut free = [0; 13];
    free[..4].copy_from_slice(&[41, 0, 122, 0]);
    let outcome = send(g, &free, now);
    assert_eq!(g.state().position, here);
    assert_eq!(g.gameplay().unwrap().startup_health(), Some((max, max)));
    assert_eq!(g.gameplay().unwrap().inventory_state().coins, coins);
    outcome
}

fn tunnel_warning(p: &[u8]) -> bool {
    if !p.starts_with(&[103, 0]) || i32_at(p, 2) != 421148 {
        return false;
    }
    assert_eq!((i32_at(p, 6), i32_at(p, 10)), (0, 1));
    true
}

fn destroy_tunnel(
    g: &mut Gateway,
    ready: &[Vec<u8>],
    tunnel: u64,
    brood: [u64; 4],
    mut now: u64,
    walk: impl Fn(&mut Gateway, [f32; 3], u64) -> (Vec<Vec<u8>>, bool),
    approach: [f32; 3],
    lip: f32,
    mut warned: Option<u64>,
) -> (u64, u32) {
    let mut downs = 0;
    let spawn = packets(ready, [35, 0, 2, 0]).into_iter()
        .find(|p| p[4..12] == tunnel.to_le_bytes()).unwrap();
    let mound = parse_add_npc(spawn).unwrap();
    assert_eq!((mound.model_id, mound.name_string_id, mound.unknown_flag_41), (1906, 421143, 1));
    let [fx, _, fz, _] = mound.rotation;
    let arrows = packets(ready, [35, 0, 41, 0]).into_iter()
        .filter(|p| p[4..12] == tunnel.to_le_bytes() && i32_at(p, 16) == 16392).count();
    assert_eq!(arrows, 1);
    let hp = packets(ready, [35, 0, 5, 0]).into_iter()
        .find(|p| p[4..12] == tunnel.to_le_bytes()).unwrap();
    let mut mound_hp = i32_at(hp, 20);
    assert_eq!(mound_hp, 3600);
    let mut near = false;
    // Observe both unprovoked releases on each tunnel's own clock. A strike on the
    // mound also invokes its brain; keep fighting the drones until the second pair.
    let mut next_swing = now;
    let mut appeared = [false; 4];
    let mut alive = [false; 4];
    let mut sprays = 0;
    let mut destroyed = None;
    // Fight drones first. The second pair must actually emerge before the mound dies.
    for _ in 0..500 {
        now += 100;
        let mut replies = Vec::new();
        if !near {
            (replies, near) = walk(g, approach, now);
            if near {
                assert!((g.state().position[1] - approach[1]).abs() < 0.2);
            }
        }
        let mut swung = false;
        if near && now >= next_swing {
            let target = alive.iter().position(|&up| up).map(|i| brood[i])
                .or_else(|| (mound_hp > 0 && sprays == 2).then_some(tunnel));
            if let Some(guid) = target {
                replies.extend(send(g, &melee(guid), now).replies);
                next_swing = now + 700;
                swung = true;
            }
        }
        replies.extend(g.tick_at(now).unwrap().replies);
        let mut mouths = Vec::new();
        let (mut animation, mut spray, mut removed) = (false, false, false);
        for p in replies.iter().map(|r| unframe(r)) {
            if tunnel_warning(p) {
                assert!(warned.replace(now).is_none());
            } else if p.starts_with(&[35, 0, 2, 0]) {
                let npc = parse_add_npc(p).unwrap();
                if npc.name_string_id != 421147 {
                    continue;
                }
                let i = brood.iter().position(|&guid| guid == npc.actor_id).unwrap();
                assert!(!appeared[i] && destroyed.is_none());
                appeared[i] = true;
                alive[i] = true;
                let [x, y, z, _] = npc.position;
                let dx = x - mound.position[0];
                let dz = z - mound.position[2];
                assert!((y - lip).abs() < 0.2, "drone at {y}, expected lip {lip}");
                assert!((1.6..1.9).contains(&(dx*fx + dz*fz)));
                mouths.push(dx*fz - dz*fx);
            } else if p.starts_with(&[35, 0, 5, 0]) {
                if p[4..12] == tunnel.to_le_bytes() {
                    mound_hp = i32_at(p, 20);
                } else if let Some(i) = brood.iter().position(|guid| p[4..12] == guid.to_le_bytes()) {
                    alive[i] = i32_at(p, 20) > 0;
                }
            } else if p.starts_with(&[35, 0, 8, 0]) && p[4..12] == tunnel.to_le_bytes()
                && i32_at(p, 12) == 2001
            {
                assert!(!animation);
                animation = true;
            } else if p.starts_with(&[35, 0, 3, 0, 1, 0]) && p[6..14] == tunnel.to_le_bytes() {
                assert!(swung && !removed && destroyed.is_none());
                assert_eq!(i32_at(p, 23), 0, "no second inline burst");
                removed = true;
            } else if p.starts_with(&[35, 0, 16, 0]) && p[4..12] == tunnel.to_le_bytes() {
                match i32_at(p, 20) {
                    16303 => {
                        assert!(!spray && destroyed.is_none());
                        assert_eq!(p[32..44], [0; 12]);
                        spray = true;
                    }
                    16302 => {
                        assert!(removed && destroyed.is_none(), "dirt must follow graceful removal once");
                        assert_eq!(p[32..44], [0; 12]);
                        destroyed = Some(now);
                        println!("tunnel 35/3 then actor-relative dirt 16302 at {now}ms");
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(removed, destroyed == Some(now));
        assert_eq!(animation, spray);
        assert_eq!(mouths.len(), if spray { 2 } else { 0 });
        if spray {
            let alert = warned.expect("green warning before first spray");
            if sprays == 0 {
                println!("tunnel green warning 421148 at {alert}ms");
            }
            assert_eq!(now, alert + 1000 + sprays * 8000);
            assert!(mouths[0]*mouths[1] < 0. && mouths.iter().all(|s| s.abs() < 0.8));
            sprays += 1;
            println!("brood {sprays} at {now}ms: 2001 + 16303, lip offsets {mouths:?}");
        }
        if g.gameplay().unwrap().startup_health().unwrap().0 == 0 {
            downs += 1;
            println!("down at {now}ms: mound HP {mound_hp}, living drones {alive:?}");
            recover_in_place(g, now + 50);
        }
        if destroyed.is_some_and(|at| now >= at + 8100) {
            break;
        }
    }
    assert_eq!((sprays, appeared, alive, mound_hp), (2, [true; 4], [false; 4], 0));
    assert!(now >= destroyed.unwrap() + 8100, "watch past the next brood timer");
    println!("no post-destruction spawn at {now}ms, HP {:?}", g.gameplay().unwrap().startup_health());
    (now, downs)
}

/// The Bixie Hive door, end to end: drawn at its point of interest, the click opens the hive's
/// card, Go switches the job with the live notice, zones into `sg_bixie_hive`, the workers go
/// free, the Queen's waves and then Drone Fauzz fall to real attacks, Royal Honey counts only
/// then, the exit gives the results and the close returns the player to the door.
#[test]
fn the_bixie_hive_door_runs_the_whole_route() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let table = table();
    let hive = row(&table, "bixie_hive");
    let scene = table.scene("sg_bixie_hive").unwrap();
    let fixture = fixture_with_fights();
    let (mut gateway, loaded) = session_with_honey(&fixture, hive.at, 2901);

    // The door is in the world: the invisible cube over the hive's own door prop, facing the
    // way the point of interest does.
    let add = (packets(&loaded.replies, [35, 0, 2, 0]).into_iter())
        .find(|packet| packet[4..12] == hive.guid.to_le_bytes())
        .expect("the door is drawn at world entry");
    let spawn = parse_add_npc(add).unwrap();
    assert_eq!(
        (spawn.model_id, spawn.name_string_id, spawn.scale),
        (hive.model_id, hive.name_id, hive.scale)
    );
    assert_eq!(spawn.position[..3], hive.at);
    assert!((spawn.rotation[0] - hive.heading.sin()).abs() < 1e-6);
    assert!((spawn.rotation[2] - hive.heading.cos()).abs() < 1e-6);

    let job_before = active_profile(&gateway);
    assert_ne!(job_before, BRAWLER, "the default job is not a combat job");
    let screen = send(&mut gateway, &interact(hive.guid), 400);
    let card = details(&screen).expect("the click opens 41/114").to_vec();
    let file = battles();
    let base = battle(&file, BIXIE_HIVE_BATTLE);
    let mut shown = base.clone();
    shown["id"] = json!(hive.encounter_id);
    field_battle_fixture::assert_start_screen(&card, &shown);
    // rc-0137: the native client dropped the two-goal card (657 bytes, rows 21 bytes short), so
    // Go did nothing. Read as the client reads it, the card ends on its last byte and opens the
    // start screen with both goals: the main one, then the Bonus one with its four workers.
    let read = encounter_card::read_card(&card);
    assert!(!read.launch, "the start screen, not a refresh");
    let goals: Vec<_> = (read.goals.iter()).map(|g| (g.key, g.category, g.counters)).collect();
    assert_eq!(goals, [(16791, 0, [0, 0, 1, 0]), (430337, 4, [0, 0, 4, 0])]);

    // Go, as the client sent it (trace 20261112T020333Z: id, instance, then 1 and 0): the job is
    // switched, the live notice says so, and the zone is the hive.
    let entered = send(&mut gateway, &client_go(&card), 500);
    assert!(entered.began_zoning, "{}", chat_text(&entered));
    assert_eq!(gateway.state().zone_id, scene.zone_id);
    let notice = packets(&entered.replies, [41, 0, 120, 0]);
    assert_eq!(notice.len(), 1, "one 41/120");
    assert_eq!(i32_at(notice[0], 12), 634, "text 634");
    assert_eq!(notice[0][16..24], 2901_u64.to_le_bytes(), "for this player");
    assert_eq!(notice[0].len(), 28, "and an empty name");
    assert_ne!(
        active_profile(&gateway),
        job_before,
        "the entry switched the job"
    );
    // 31: the zone load, its first field the 13-letter scene name.
    let zone = packets(&entered.replies, [31, 0, 13, 0]);
    assert!(
        zone.iter().any(|packet| packet[6..19] == *b"sg_bixie_hive"),
        "the zone load names the hive"
    );

    // Fix F5: the door runs the hive's own script (fights/13003.json), not the clearing battle.
    // The Queen is present from the start; Drone Fauzz is not.
    let fight = (director::load_dir(&content_dir()).unwrap().into_iter())
        .find(|f| Some(f.id) == hive.fight)
        .expect("the hive's fight ships");
    let ready = arena_spawned(&mut gateway, 600);
    let refresh = packets(&ready.replies, [41, 0, 114, 0]);
    assert!(encounter_card::read_card(refresh[0]).launch, "the zone-ready card refreshes the game");
    let key = |name: &str| fight.roster.iter().position(|s| s.key == name);
    let guid = |name: &str| fight.guid(key(name));
    let spot = |name: &str| fight.roster[key(name).unwrap()].spot;
    let spawned: Vec<u64> = (packets(&ready.replies, [35, 0, 2, 0]).iter())
        .map(|p| u64::from_le_bytes(p[4..12].try_into().unwrap()))
        .collect();
    assert!(spawned.contains(&guid("speaker")) && !spawned.contains(&guid("boss")));
    let mut now = 1_000;
    // The route, not the fight: since the owner's x2 health and x1.5 hits (rc-0137) a fresh
    // level-1 Brawler is knocked out in the hive's waves, so it walks the route in god mode.
    send(&mut gateway, &chat("realm god"), now);

    // Skip the worker near the Queen and finish the bonus with the one near Fauzz.
    for n in [1, 2, 3, 5] {
        let worker = format!("captive_{n}");
        let at = spot(&worker);
        walk_to(&mut gateway, [at[0] + 1.0, at[1], at[2]], &mut now);
        now += 300;
        let out = send(&mut gateway, &interact(guid(&worker)), now);
        assert!(!said(&out.replies, guid(&worker), 130474), "worker {n} rises first");
        now += 1_100;
        let thanks = gateway.tick_at(now).unwrap();
        assert!(said(&thanks.replies, guid(&worker), 130474), "worker {n} thanks the player");
        assert!(panel_twins(&out.replies) > 0, "worker {n}: the bonus count on both lists");
    }
    // Approaching reveals the captors; the rescue sends the distant reinforcements.
    let mut heard = walk_to(&mut gateway, spot("speaker"), &mut now);
    let guards: Vec<u64> = (0..fight.roster.len())
        .filter(|&i| fight.roster[i].tags.iter().any(|t| t == "guards"))
        .map(|i| fight.guid(Some(i)))
        .collect();
    // Twice the swings since the owner doubled enemy health (rc-0137).
    for _ in 0..1_200 {
        let targets: Vec<(u64, [f32; 3])> = (standing(&gateway).into_iter())
            .filter(|(g, _)| !guards.contains(g))
            .collect();
        if targets.iter().any(|(g, _)| *g == guid("boss")) {
            break;
        }
        assert_eq!(quest_counts(&gateway, ROYAL_HONEY), [0, 0], "no honey in a wave");
        now += 700;
        let Some((target, at)) = targets.first().copied() else {
            heard.extend(gateway.tick_at(now).unwrap().replies);
            continue;
        };
        heard.extend(walk_to(&mut gateway, [at[0] + 1.5, at[1], at[2]], &mut now));
        now += 700;
        heard.extend(send(&mut gateway, &melee(target), now).replies);
    }
    assert!(said(&heard, guid("speaker"), 38625), "the Queen calls for help");
    let fauzz_bar = |p: &&[u8]| p[4..12] == guid("boss").to_le_bytes();
    assert!(!packets(&heard, [32, 0, 9, 0]).iter().any(fauzz_bar));
    // Drone Fauzz falls: Royal Honey counts now, and the exit opens.
    let mut replies = Vec::new();
    for _ in 0..400 {
        let Some((_, at)) = standing(&gateway).into_iter().find(|(g, _)| *g == guid("boss")) else {
            break;
        };
        replies.extend(walk_to(&mut gateway, [at[0] + 1.5, at[1], at[2]], &mut now));
        now += 700;
        replies.extend(send(&mut gateway, &melee(guid("boss")), now).replies);
    }
    assert!(packets(&replies, [32, 0, 9, 0]).into_iter().filter(fauzz_bar).map(|p| p[12]).eq([1]));
    assert_eq!(quest_counts(&gateway, ROYAL_HONEY), [1, 0], "Fauzz's honey, at the end");
    assert_eq!(won_flag(&replies), None, "no results before the exit");
    // Drone Fauzz's fall meets the main goal on the card's record and on the Goals panel.
    assert!(panel_twins(&replies) > 0, "the main goal met on both lists");
    // The exit door: the results card.
    replies.extend(walk_to(&mut gateway, fight.exit_spot(), &mut now));
    assert_eq!(won_flag(&replies), None, "the Hive exit waits for use");
    now += 500;
    replies.extend(send(&mut gateway, &interact(fight.guid(None)), now).replies);
    assert_eq!(won_flag(&replies), Some(1), "the results say won");
    assert!(
        replies.iter().any(|r| unframe(r).starts_with(&[39, 0, 47])),
        "the score card"
    );
    let closed = send(&mut gateway, &[26, 0, 42, 0], now + 1_000);
    assert!(closed.began_zoning, "the close leaves the hive");
    send(&mut gateway, &13_u16.to_le_bytes(), now + 1_100);
    send(&mut gateway, &10_u16.to_le_bytes(), now + 1_200);
    assert_returned(&gateway, hive.at);
}

/// A wandering battle's starter (the Frosty Yeti of "Petty Yetis") starts its battle in its own
/// scene; a combat job is not switched, so no notice is sent. A starter with no fight answers
/// with the client's own refusal and changes nothing.
#[test]
fn a_battle_starter_enters_its_scene_and_a_closed_one_refuses() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let table = table();
    let yeti = row(&table, "petty_yetis");
    let scene = table.scene("sh_random_encounter_01").unwrap();
    let fixture = fixture_with_fights();
    let (mut gateway, loaded) = fixture.session(yeti.at, 2902);
    assert!(
        (packets(&loaded.replies, [35, 0, 2, 0]).iter())
            .any(|packet| packet[4..12] == yeti.guid.to_le_bytes()),
        "the starter is drawn"
    );
    assert!(
        send(
            &mut gateway,
            &field_battle_fixture::switch_job(BRAWLER),
            300
        )
        .state_changed
    );
    let screen = send(&mut gateway, &interact(yeti.guid), 400);
    let card = details(&screen).expect("the click opens 41/114").to_vec();
    assert_eq!(i32_at(&card, 4), yeti.encounter_id as i32);
    let entered = send(&mut gateway, &go(&card), 500);
    assert!(entered.began_zoning, "{}", chat_text(&entered));
    assert!(
        packets(&entered.replies, [41, 0, 120, 0]).is_empty(),
        "a combat job is not switched, so there is no notice"
    );
    assert_eq!(gateway.state().zone_id, scene.zone_id);
    let ready = arena_spawned(&mut gateway, 600).replies;
    assert_eq!(standing(&gateway).len(), 7, "the clearing is populated on arrival");
    assert!(
        !packets(&ready, [35, 0, 2, 0]).is_empty(),
        "the yetis stand in the arena"
    );

    // Exercise an unassigned starter without keeping a real battle closed.
    let pest = row(&table, "mushroom_mania");
    let mut closed = shipped_json();
    let starter = closed["entrances"].as_array_mut().unwrap().iter_mut()
        .find(|r| r["id"] == pest.id).unwrap();
    starter["fight"] = Value::Null;
    fs::write(fixture.content.join("entrances.json"), closed.to_string()).unwrap();
    // The gateway otherwise takes its NPCs and entrances from the bundled world.
    content_copy::copy_missing(&content_dir(), &fixture.content);
    let mut engine = engine_in(&fixture.content);
    let hive = row(&table, "bixie_hive");
    assert!(engine.battle_markers().iter().any(|m| m.0 == pest.guid));
    engine.handle(&click(hive.guid), 77, hive.at, BRAWLER, 2000).unwrap();
    assert!(engine.pending_battle_id().is_some());
    engine.handle(&click(pest.guid), 77, pest.at, BRAWLER, 3000).unwrap();
    assert_eq!(engine.take_pending_battle(hive.at), None);
    assert!(engine.begin(pest.encounter_id, at(pest.at), BRAWLER).is_err());
    assert!(!engine.active());
    let (mut gateway, loaded) = fixture.session(pest.at, 2903);
    assert!(
        (packets(&loaded.replies, [35, 0, 2, 0]).iter())
            .any(|packet| packet[4..12] == pest.guid.to_le_bytes()),
        "the closed starter is drawn too"
    );
    let before = gateway.snapshot();
    let refused = send(&mut gateway, &interact(pest.guid), 400);
    assert!(!refused.began_zoning && !refused.state_changed);
    let inner: Vec<&[u8]> = refused
        .replies
        .iter()
        .map(|packet| unframe(packet))
        .collect();
    assert_eq!(inner.len(), 1, "one packet: {inner:?}");
    assert!(inner[0].starts_with(&[41, 0, 4, 0]) && inner[0].len() == 16);
    assert_eq!(i32_at(inner[0], 4), pest.encounter_id as i32);
    assert_eq!(
        i32_at(inner[0], 12),
        139541,
        "the client's own refusal text"
    );
    assert_eq!(
        gateway.snapshot(),
        before,
        "a closed entrance changes nothing"
    );
}

#[test]
fn camp_starters_follow_the_viewers_open_step_and_recheck_the_card_and_invite() {
    use osfr_tools::quest_engine::{QuestProgress, QuestStatus};
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let table = table();
    let defender = row(&table, "bigfoot_defender");
    let lair = row(&table, "bigfoot_s_lair");
    const FRIEND: u32 = 3_958_510;
    const CONFRONT: u32 = 3_957_927;
    let camp = |guid, active: &[(u32, &[u32])], selected| {
        let seed = fixture.gateway(lair.at, guid);
        let mut snapshot = seed.snapshot();
        let journal = snapshot.gameplay.as_mut().unwrap().npc_quests.as_mut().unwrap();
        for &(id, counts) in active {
            journal.quests.insert(id, QuestProgress {
                status: QuestStatus::Active,
                counts: counts.to_vec(),
            });
        }
        journal.selected_quest_id = selected;
        let mut gateway = Gateway::load_gameplay(
            &fixture.reference, seed.state().clone(), &fixture.content, snapshot.gameplay,
        ).unwrap();
        gateway.set_dev_tools(true);
        gateway.set_role(AccountRole::Admin);
        gateway.gameplay_mut().unwrap().set_event_clock(Some(SUMMER_CAMP_MS));
        fixture.login(&mut gateway);
        send(&mut gateway, &13_u16.to_le_bytes(), 100);
        let loaded = send(&mut gateway, &10_u16.to_le_bytes(), 200);
        let mut shown = Vec::new();
        for id in [9_500_000_287, defender.guid, lair.guid] {
            if packets(&loaded.replies, [35, 0, 2, 0]).iter().any(|p| p[4..12] == id.to_le_bytes()) {
                shown.push(id);
            }
        }
        send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300);
        send(&mut gateway, &chat("realm level 13"), 350);
        (gateway, shown)
    };
    // Until Jacen sends the player, even a guessed interact or a party invitation fails.
    let (mut early, shown) = camp(310101, &[(FRIEND, &[0, 0, 0, 0])], Some(FRIEND));
    assert!(shown.is_empty(), "{shown:?}");
    assert!(details(&send(&mut early, &interact(defender.guid), 400)).is_none());
    assert!(!early.gameplay().unwrap().can_join_group_battle(14115));
    assert!(!send(&mut early, &chat("realm battle 14115"), 450).began_zoning);

    let both: &[(u32, &[u32])] = &[(FRIEND, &[1, 0, 0, 0]), (CONFRONT, &[0, 0, 0, 0])];
    let (mut a, shown) = camp(310102, both, Some(FRIEND));
    assert_eq!(shown, [defender.guid]);
    let (mut b, shown) = camp(310103, both, Some(CONFRONT));
    assert_eq!(shown, [lair.guid]);
    // One field can offer both candidates. Each viewer must spend only one NPC budget slot.
    let candidates = [defender, lair].map(|entry| osfr_tools::world::NpcInterest {
        guid: entry.guid, position: entry.at, engaged: false,
    });
    for (player, expected, hidden) in [(&a, defender.guid, lair.guid), (&b, lair.guid, defender.guid)] {
        let (visible, _) = player.gameplay().unwrap()
            .shared_npc_view(player.state(), &candidates, &BTreeSet::new()).unwrap();
        assert!(visible.contains(&expected) && !visible.contains(&hidden));
        assert!(!visible.contains(&9_500_000_287));
    }
    assert!(a.gameplay().unwrap().can_join_group_battle(14115));
    assert!(!b.gameplay().unwrap().can_join_group_battle(14115));
    assert!(details(&send(&mut b, &interact(defender.guid), 400)).is_none());
    let card = send(&mut a, &interact(defender.guid), 400);
    let card = details(&card).unwrap();
    assert_eq!(i32_at(card, 4), 14115);
    let track = [&[47, 0, 12][..], &CONFRONT.to_le_bytes()].concat();
    send(&mut a, &track, 450);
    let stale = send(&mut a, &go(card), 500);
    assert!(!stale.began_zoning && chat_text(&stale).contains("quest"));
    send(&mut b, &chat("realm god"), 450);
    let screen = send(&mut b, &interact(lair.guid), 500);
    let card = details(&screen).unwrap();
    assert_eq!(i32_at(card, 4), 14116);
    assert!(send(&mut b, &go(card), 550).began_zoning);
    assert_eq!(quest_counts(&b, CONFRONT), [0, 0, 0, 0], "a click is not a clear");
    arena_spawned(&mut b, 600);
    let fight = shipped_fight(14116);
    let mut now = 1_200;
    let revealed = fight_to_the_exit(&mut b, fight.guid(None), &mut now);
    let robbie = fight.roster.iter().position(|slot| slot.key == "robbie").unwrap();
    assert!(said(&revealed, fight.guid(Some(robbie)), 429240));
    assert_eq!(quest_counts(&b, CONFRONT), [0, 0, 0, 0], "the exit is not a win yet");
    assert_eq!(won_flag(&walk_to(&mut b, fight.exit_spot(), &mut now)), None);
    assert_eq!(won_flag(&send(&mut b, &interact(fight.guid(None)), now + 500).replies), Some(1));
    assert_eq!(quest_counts(&b, CONFRONT), [1, 0, 0, 0], "only the Lair step advances");
    assert_eq!(quest_counts(&b, FRIEND), [1, 0, 0, 0], "not the other camp");

    let (mut friend, _) = camp(310106, both, Some(FRIEND));
    let screen = send(&mut friend, &interact(defender.guid), 400);
    assert!(send(&mut friend, &go(details(&screen).unwrap()), 500).began_zoning);
    let ready = arena_spawned(&mut friend, 600);
    let goals: Vec<_> = rows(&ready.replies, 47, 1).iter().map(|row| i32_at(row, 11)).collect();
    assert_eq!(goals, [429404, 429406, 429408, 429410], "all four counselors, no fifth progress row");

    for (guid, daily, entry) in [(310104, 3_958_536, defender), (310105, 3_958_537, lair)] {
        let (mut day, shown) = camp(guid, &[(daily, &[0, 0])], None);
        assert_eq!(shown, [entry.guid]);
        let screen = send(&mut day, &interact(entry.guid), 400);
        let card = details(&screen).unwrap();
        day.gameplay_mut().unwrap().set_event_clock(Some(BIRTHDAY_MS));
        let expired = send(&mut day, &go(card), 500);
        assert!(!expired.began_zoning && chat_text(&expired).contains("Summer Camp"));
        assert!(!day.gameplay().unwrap().can_join_group_battle(entry.fight.unwrap()));
    }
}

#[test]
fn birthday_starters_require_the_event_even_after_the_card_opens() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let table = table();
    for name in ["cake_eating_cakelings", "cake_eating_cakelings_flowers",
        "cake_eating_cakelings_edge", "cakenstein_attacks"] {
        let e = row(&table, name);
        let (mut gateway, _) = fixture.login_session(e.at, e.guid - 100_000_000_000);
        gateway.gameplay_mut().unwrap().set_event_clock(Some(BIRTHDAY_MS));
        send(&mut gateway, &13_u16.to_le_bytes(), 100);
        let loaded = send(&mut gateway, &10_u16.to_le_bytes(), 200);
        assert!(packets(&loaded.replies, [35, 0, 2, 0]).iter()
            .any(|p| p[4..12] == e.guid.to_le_bytes()), "{name}: visible during Birthday Bash");
        send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300);
        send(&mut gateway, &chat("realm level 13"), 350);
        let screen = send(&mut gateway, &interact(e.guid), 400);
        let card = details(&screen).expect("birthday card");
        // Standalone scripts use their own fight id; only battle-table clones use encounter_id.
        assert_eq!(i32_at(card, 4), e.fight.unwrap() as i32);
        gateway.gameplay_mut().unwrap().set_event_clock(Some(SUMMER_CAMP_MS));
        let expired = send(&mut gateway, &go(card), 500);
        assert!(!expired.began_zoning && chat_text(&expired).contains("Birthday Bash"),
            "{name}: {}", chat_text(&expired));
        assert_eq!(gateway.state().zone_id, 0);
    }
}

/// Go (41/108) as the client sent it in the owner's recheck (trace 20261112T020333Z,
/// `29006c00 cb320000 09000000 01000000 00000000`): the card's id and instance, then 1 and 0.
fn client_go(card: &[u8]) -> Vec<u8> {
    [&[41, 0, 108, 0], &card[4..12], &[1, 0, 0, 0, 0, 0, 0, 0][..]].concat()
}

/// The leave (41/109) as the client sent it: no encounter id, the run's instance (trace
/// `29006d00 00000000 02000000`).
fn client_leave(instance: i32) -> Vec<u8> {
    [&[41, 0, 109, 0, 0, 0, 0, 0][..], &instance.to_le_bytes()].concat()
}

/// The BaseUi (47) or objective (45) rows with sub `sub` in one reply batch.
fn rows(replies: &[Vec<u8>], family: u8, sub: u8) -> Vec<&[u8]> {
    (replies.iter().map(|r| unframe(r)))
        .filter(|p| p.len() >= 7 && p[..3] == [family, 0, sub])
        .collect()
}

/// In one reply batch, every goal the card's records move (45/1, 45/2, 45/3) moves on the
/// in-game Goals panel too (47/1 with the same total, 47/2 with the same count, 47/3), the
/// panel's row first. Returns how many 45 rows it checked.
fn panel_twins(replies: &[Vec<u8>]) -> usize {
    let inner: Vec<&[u8]> = replies.iter().map(|r| unframe(r)).collect();
    let mut checked = 0;
    for (i, p) in inner.iter().enumerate() {
        if p.len() < 7 || p[..2] != [45, 0] || !(1..=3).contains(&p[2]) {
            continue;
        }
        let key = i32_at(p, 3);
        let twin = (inner.iter())
            .position(|q| q.len() >= 7 && q[..3] == [47, 0, p[2]] && i32_at(q, 3) == key)
            .unwrap_or_else(|| panic!("45/{} {key} has no 47 row", p[2]));
        assert!(twin < i, "the panel row comes first");
        match p[2] {
            1 => assert_eq!(i32_at(inner[twin], 22), i32_at(p, 7), "47/1 {key}: the record's total"),
            2 => assert_eq!(i32_at(inner[twin], 7), i32_at(p, 7), "47/2 {key}: the record's count"),
            _ => {}
        }
        checked += 1;
    }
    checked
}

/// Fight the run down: attack whatever stands, let the next wave come, until `exit` is drawn.
fn fight_to_the_exit(gateway: &mut Gateway, exit: u64, now: &mut u64) -> Vec<Vec<u8>> {
    let mut replies = Vec::new();
    for _ in 0..900 {
        if packets(&replies, [35, 0, 2, 0]).iter().any(|p| p[4..12] == exit.to_le_bytes()) {
            return replies;
        }
        *now += 700;
        let Some((target, at)) = standing(gateway).first().copied() else {
            replies.extend(gateway.tick_at(*now).unwrap().replies);
            continue;
        };
        replies.extend(walk_to(gateway, [at[0] + 1.5, at[1], at[2]], now));
        *now += 700;
        replies.extend(send(gateway, &melee(target), *now).replies);
    }
    panic!("the exit door never opened");
}

/// A fight file shipped beside the content.
fn shipped_fight(id: u32) -> director::fight::Fight {
    (director::load_dir(&content_dir()).unwrap().into_iter())
        .find(|f| f.id == id)
        .unwrap()
}

#[test]
fn trove_transfers_only_after_each_clear_and_recovers_in_the_current_chamber() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let table = table();
    let gate = row(&table, "robgoblin_treasure_trove");
    let fight = shipped_fight(gate.fight.unwrap());
    let slot = |key: &str| fight.roster.iter().position(|s| s.key == key).unwrap();
    let boss = fight.guid(Some(slot("boss")));
    let (mut gateway, _) = fixture.session(gate.at, 2958);
    send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300);
    send(&mut gateway, &chat("realm level 20"), 350);
    let offered = send(&mut gateway, &interact(gate.guid), 400);
    assert!(send(&mut gateway, &client_go(details(&offered).unwrap()), 500).began_zoning);
    arena_spawned(&mut gateway, 600);
    send(&mut gateway, &chat("realm god"), 800);
    let start = gateway.state().position;
    assert!(start[2] > 210., "the entrance cave, not the camp");
    gateway.tick_at(20_000).unwrap();
    assert_eq!(gateway.state().position, start, "wait for the approach");
    let mut now = 20_100;
    walk_to(&mut gateway, fight.roster[slot("host")].spot, &mut now);
    for (index, tag) in ["camp", "den", "boss"].into_iter().enumerate() {
        let mut transfers = 0;
        for _ in 0..32 {
            now += 500;
            let update = gateway.tick_at(now).unwrap();
            assert!(!update.began_zoning, "room travel must not replace the run");
            transfers += packets(&update.replies, [38, 0, 12, 0]).len();
        }
        assert_eq!(transfers, 1, "one transfer into {tag}");
        let landing = gateway.state().position;
        assert_eq!(gateway.state().zone_id, 1208);
        assert!(match index {
            0 => landing[0] > 250. && landing[2] < 170.,
            1 => (150.0..190.0).contains(&landing[0]),
            _ => landing[0] < 90.,
        }, "wrong chamber for {tag}: {landing:?}");
        let direction = gateway.state().rotation;
        now += 200;
        gateway.stage_staff_pose([landing[0], 0., landing[2]], direction, None, now).unwrap();
        now += 200;
        gateway.tick_at(now).unwrap();
        assert_eq!(gateway.state().position, landing, "a fall cannot strand us in the opening cave");
        if index == 2 { break; }
        if index == 1 {
            let book = slot("den_book");
            walk_to(&mut gateway, fight.roster[book].spot, &mut now);
            let click = interact(fight.guid(Some(book)));
            for expected in [1, 0] {
                now += 500;
                let took = send(&mut gateway, &click, now);
                let met = took.replies.iter().map(|r| unframe(r))
                    .filter(|p| p.starts_with(&[45, 0, 3]) && i32_at(p, 3) == 140123);
                assert_eq!(met.count(), expected);
            }
        }
        for _ in 0..600 {
            let alive = standing(&gateway);
            assert!(alive.iter().all(|(g, _)| *g != boss), "boss before both clears");
            let Some((target, pos)) = alive.into_iter().find(|(g, _)| {
                fight.roster.iter().enumerate().any(|(i, s)| {
                    fight.guid(Some(i)) == *g && s.tags.iter().any(|t| t == tag)
                })
            }) else { break };
            walk_to(&mut gateway, [pos[0] + 1., pos[1], pos[2]], &mut now);
            now += 700;
            send(&mut gateway, &melee(target), now);
        }
    }
    for _ in 0..300 {
        let Some((_, p)) = standing(&gateway).into_iter().find(|(g, _)| *g == boss) else { break };
        walk_to(&mut gateway, [p[0] + 1., p[1], p[2]], &mut now);
        now += 700;
        send(&mut gateway, &melee(boss), now);
    }
    assert!(standing(&gateway).iter().all(|(g, _)| *g != boss), "Hildegarde survived");
    let approach = walk_to(&mut gateway, fight.exit_spot(), &mut now);
    assert_eq!(won_flag(&approach), None, "approach must not claim the Trove reward");
    let exit = interact(fight.guid(None));
    now += 500;
    assert_eq!(won_flag(&send(&mut gateway, &exit, now).replies), Some(1));
    assert_eq!(won_flag(&send(&mut gateway, &exit, now + 500).replies), None);
    assert!(send(&mut gateway, &[26, 0, 42, 0], now + 1000).began_zoning);
    send(&mut gateway, &13_u16.to_le_bytes(), now + 1100);
    send(&mut gateway, &10_u16.to_le_bytes(), now + 1200);
    assert_returned(&gateway, gate.at);
}

#[test]
fn briar_patch_vortex_rejects_a_whole_step_until_nettalie_falls() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let table = table();
    let gate = row(&table, "briar_patch");
    let fight = shipped_fight(gate.fight.unwrap());
    let nettalie = fight.guid(Some(fight.roster.iter().position(|s| s.key == "nettalie").unwrap()));
    let (mut gateway, _) = fixture.session(gate.at, 2960);
    send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300);
    send(&mut gateway, &chat("realm level 20"), 350);
    let offered = send(&mut gateway, &interact(gate.guid), 400);
    assert!(send(&mut gateway, &client_go(details(&offered).unwrap()), 500).began_zoning);
    arena_spawned(&mut gateway, 600);
    send(&mut gateway, &chat("realm god"), 800);
    let direction = gateway.state().rotation;
    let guid = gateway.state().guid;
    let near = [176., -6.51, 281.];
    let far = [176., -5.7, 288.];
    gateway.stage_staff_pose(near, direction, None, 1000).unwrap();
    gateway.tick_at(1100).unwrap();
    let mut now = 1100;
    for to in [[176., -6.2, 284.], far] {
        now += 700;
        let denied = send(&mut gateway, &move_to(guid, to), now);
        assert_eq!(gateway.state().position, near);
        assert_eq!(packets(&denied.replies, [38, 0, 12, 0]).len(), 1);
    }
    let side = [173., -6.5, 281.];
    now += 700;
    send(&mut gateway, &move_to(guid, side), now);
    assert_eq!(gateway.state().position, side, "can move along the wall");
    // Fight through the approach and the staggered ambush on the near side.
    let mut fought = false;
    for _ in 0..700 {
        now += 700;
        let Some((target, pos)) = standing(&gateway).into_iter()
            .find(|(id, pos)| *id != nettalie || pos[2] < 283.) else {
            if fought { break; }
            gateway.stage_staff_pose(near, direction, None, now).unwrap();
            gateway.tick_at(now + 100).unwrap();
            continue;
        };
        fought |= target == nettalie;
        gateway.stage_staff_pose(pos, direction, None, now).unwrap();
        send(&mut gateway, &melee(target), now);
        gateway.tick_at(now + 100).unwrap();
    }
    assert!(fought && standing(&gateway).iter().all(|(g, _)| *g != nettalie));
    gateway.stage_staff_pose(near, direction, None, now + 150).unwrap();
    send(&mut gateway, &move_to(guid, far), now + 800);
    assert_eq!(gateway.state().position, far, "Nettalie's defeat opens the bridge");
}

#[test]
fn cray_caves_only_transfers_inside_the_pit_below_the_lip() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let gate = table().entrances.into_iter().find(|r| r.id == "cray_caves").unwrap();
    let (mut gateway, _) = fixture.session(gate.at, 2959);
    send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300);
    send(&mut gateway, &chat("realm level 20"), 350);
    let offered = send(&mut gateway, &interact(gate.guid), 400);
    assert!(send(&mut gateway, &client_go(details(&offered).unwrap()), 500).began_zoning);
    arena_spawned(&mut gateway, 600);
    let direction = gateway.state().rotation;
    let mut now = 800;
    for position in [[381., 74., 319.], [395., 76., 325.], [395., 59., 325.]] {
        gateway.stage_staff_pose(position, direction, None, now).unwrap();
        gateway.tick_at(now + 100).unwrap();
        assert_eq!(gateway.state().position, position, "premature transfer");
        now += 200;
    }
    gateway.stage_staff_pose([395., 39., 325.], direction, None, now).unwrap();
    let drop = gateway.tick_at(now + 100).unwrap();
    assert!(!drop.began_zoning);
    assert_eq!(packets(&drop.replies, [38, 0, 12, 0]).len(), 1);
    let [x, y, z] = gateway.state().position;
    assert!((245.0..258.).contains(&x) && y >= 77. && z > 362., "wrong deck");
    assert_eq!(gateway.state().zone_id, 1209);
    let next = gateway.tick_at(now + 200).unwrap();
    assert!(packets(&next.replies, [38, 0, 12, 0]).is_empty(), "landing repeated");
    let side_path = [182., 76., 352.];
    gateway.stage_staff_pose(side_path, direction, None, now + 300).unwrap();
    gateway.tick_at(now + 400).unwrap();
    assert_eq!(gateway.state().position, side_path);
}

#[test]
fn cave_fall_recovers_without_bouncing_the_lower_water_route() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let gate = table().entrances.into_iter().find(|r| r.id == "cracked_claw_caverns").unwrap();
    let (mut gateway, _) = fixture.session(gate.at, 2957);
    send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300);
    send(&mut gateway, &chat("realm level 20"), 350);
    let offered = send(&mut gateway, &interact(gate.guid), 400);
    assert!(send(&mut gateway, &client_go(details(&offered).unwrap()), 500).began_zoning);
    arena_spawned(&mut gateway, 600);
    let start = gateway.state().position;
    let direction = gateway.state().rotation;
    let pool = [229., 30., 263.];
    gateway.stage_staff_pose(pool, direction, None, 700).unwrap();
    gateway.tick_at(900).unwrap();
    assert_eq!(gateway.state().position, pool);
    gateway.stage_staff_pose([126.65, 0.04, 284.1], direction, None, 1000).unwrap();
    let rescue = gateway.tick_at(1100).unwrap();
    assert_eq!(gateway.state().position, start);
    assert!(!packets(&rescue.replies, [38, 0, 12, 0]).is_empty());
    assert!(standing(&gateway).iter().all(|(_, p)| p[1] >= 29.0));
    let next = [235., 43., 206.];
    walk_to(&mut gateway, next, &mut 1200);
    assert_eq!(gateway.state().position, next);
}

/// Bone Bog is a dungeon behind the swamp gate, not an open-world fight or
/// Blackspore's small random encounter arena. Inspect the actual client load.
#[test]
fn bone_bog_gate_and_portal_load_the_cemetery_and_return_to_their_own_origins() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let gate = [-2386.58, -23.79, 1236.64];
    let (mut gateway, _) = fixture.session(gate, 2904);
    send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300);
    for (n, remote) in [false, true].into_iter().enumerate() {
        let now = 1_000 + n as u64 * 10_000;
        if remote {
            send(&mut gateway, &chat("realm goto -733.952 9.09 945.973"), now);
        }
        let origin = gateway.state().position;
        assert_eq!(origin != gate, remote);
        for level in [4, 5] {
            let t = now + (level - 3) * 1_000;
            send(&mut gateway, &chat(&format!("realm level {level}")), t);
            let request = if remote {
                // The portal sends the original activity id, not the internal fight id.
                [vec![167, 0, 1, 2], 339_u32.to_le_bytes().to_vec(), vec![0; 4]].concat()
            } else {
                let offer = send(&mut gateway, &interact(100_003_000_064), t + 100);
                let card = details(&offer).expect("cemetery offer");
                let shown = encounter_card::read_card(card);
                assert_eq!((shown.id, shown.title), (13072, 414849));
                client_go(card)
            };
            let entered = send(&mut gateway, &request, t + 200);
            if level == 4 {
                assert!(!entered.began_zoning && !entered.state_changed);
                assert_eq!(gateway.state().position, origin);
                assert!(chat_text(&entered).contains("needs level 5"));
                let failed = packets(&entered.replies, [41, 0, 121, 0]);
                let show = osfr_tools::base_ui::execute_script("MiniMap.Configure", &[]).unwrap();
                let restores = |out: &GatewayOutcome| out.replies.iter().any(|p| unframe(p) == show);
                assert!(!restores(&entered), "Atlas is still locked inside the hub");
                if remote {
                    assert!(failed.is_empty(), "Games has no waiting gate card");
                } else {
                    assert_eq!(failed.len(), 1, "dismiss the launch and restore the HUD");
                    assert_eq!(failed[0][4..12], request[4..12]);
                    assert_eq!(&failed[0][12..], &[0]);
                    let mut ack = [&[39, 0, 7][..], &request[4..8], &[255; 8]].concat();
                    ack[3] ^= 1;
                    assert!(!restores(&send(&mut gateway, &ack, t + 210)), "unrelated removal");
                    ack[3] ^= 1;
                    assert!(restores(&send(&mut gateway, &ack, t + 220)), "restore after removal");
                    assert!(!restores(&send(&mut gateway, &ack, t + 230)), "duplicate removal");
                    assert!(rows(&entered.replies, 39, 18).is_empty(), "Go never started combat");
                    assert!(details(&entered).is_none());
                    send(&mut gateway, &chat("realm level 5"), t + 300);
                    assert!(!send(&mut gateway, &request, t + 400).began_zoning,
                        "a dismissed Go cannot start a battle after leveling up");
                }
                continue;
            }
            assert!(entered.began_zoning, "remote={remote}: {}", chat_text(&entered));
            let zone = entered.replies.iter()
                .find_map(|p| osfr_tools::zone_transition::decode(p).ok())
                .expect("client zone load");
            assert_eq!(zone.scene, "bs_bone_bog_cemetery");
            assert_eq!(zone.sky, "sky_blackspore24.xml");
            assert_eq!((zone.id, zone.geometry_id), (1229, 214));
            assert_eq!(zone.position[..3], gateway.state().position);
            assert_eq!(gateway.state().zone_id, 1229);
            assert_eq!(gateway.state().position, [547.48, -32.4, 568.49]);
            let ready = arena_spawned(&mut gateway, t + 300);
            let card = packets(&ready.replies, [41, 0, 114, 0])[0];
            assert_eq!(i32_at(card, 4), 13072);
            assert!(send(&mut gateway, &client_leave(i32_at(card, 8)), t + 600).began_zoning);
            send(&mut gateway, &13_u16.to_le_bytes(), t + 700);
            send(&mut gateway, &10_u16.to_le_bytes(), t + 800);
            assert_returned(&gateway, origin);
        }
    }
}

#[test]
fn quitting_bone_bog_mid_fight_restores_atlas_on_world_load_and_allows_travel() {
    check_quit_and_travel([-2386.58, -23.79, 1236.64], 100_003_000_064, 2905, |gateway, now| {
        let (target, pos) = standing(gateway)[0];
        walk_to(gateway, [pos[0] + 1.5, pos[1], pos[2]], now);
        *now += 700;
        let hit = send(gateway, &melee(target), *now);
        assert!(hit.state_changed && !standing(gateway).is_empty());
    });
}

#[test]
fn quitting_with_a_hooligan_arrow_in_flight_restores_atlas_and_allows_travel() {
    let archer = 100_000_004_675;
    let home = engine_with_camps().field_teleport_targets().into_iter().find(|a| a.guid == archer).unwrap().position;
    check_quit_and_travel(home, archer, 2906, |gateway, now| {
        assert_eq!(standing(gateway).len(), 3);
        for _ in 0..100 {
            *now += 100;
            let tick = gateway.tick_at(*now).unwrap();
            for shot in packets(&tick.replies, [36, 0, 4, 0]) {
                if shot.windows(20).any(|w| w == b"arrow_projectile.adr") {
                    assert_eq!(i32_at(shot, 56), 1102);
                    assert_eq!(shot[36..44], gateway.state().guid.to_le_bytes());
                    return; // Leave 100 ms into the 600 ms flight.
                }
            }
        }
        panic!("the tent archers never fired at the player");
    });
}

fn check_quit_and_travel(gate: [f32; 3], starter: u64, player: u64, engage: impl Fn(&mut Gateway, &mut u64)) {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    // The old startup fixture predates 36/4 launches. Use the same bow
    // template as the running server rather than the animation-only fallback.
    for file in ["travel.json", "combat_wire.json"] {
        fs::copy(content_dir().join(file), fixture.content.join(file)).unwrap();
    }
    let (mut gateway, _) = fixture.session(gate, player);
    send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300);
    send(&mut gateway, &chat("realm level 20"), 400);
    let terminations = |out: &GatewayOutcome| packets(&out.replies, [41, 0, 121, 0]).len();
    let mut now = 1_000;
    for _ in 0..2 {
        let offer = send(&mut gateway, &interact(starter), now);
        assert!(send(&mut gateway, &client_go(details(&offer).unwrap()), now + 100).began_zoning);
        let ready = arena_spawned(&mut gateway, now + 200);
        assert_eq!(terminations(&ready), 0);
        let active = packets(&ready.replies, [41, 0, 114, 0])[0];
        let instance = i32_at(active, 8);
        now += 1_000;
        engage(&mut gateway, &mut now);
        let quit = send(&mut gateway, &client_leave(instance), now + 100);
        assert!(quit.began_zoning && rows(&quit.replies, 39, 45).is_empty());
        let closed = packets(&quit.replies, [41, 0, 121, 0]);
        assert_eq!(closed.len(), 1);
        assert_eq!(&closed[0][4..12], &active[4..12], "terminate this encounter and instance");
        assert_eq!(&closed[0][12..], &[0]);
        let endings: Vec<_> = quit.replies.iter().map(|r| unframe(r))
            .filter_map(|p| match p {
                [39, 0, sub @ (18 | 19), ..] => Some(*sub),
                [41, 0, 121, 0, ..] => Some(121),
                _ => None,
            }).collect();
        assert_eq!(endings, [18, 19, 121], "no minigame removal after hub reset");
        assert_eq!(terminations(&send(&mut gateway, &13_u16.to_le_bytes(), now + 200)), 0);
        let loaded = send(&mut gateway, &10_u16.to_le_bytes(), now + 300);
        assert_returned(&gateway, gate);
        assert_eq!(terminations(&loaded), 0);
        assert!(packets(&loaded.replies, [41, 0, 133, 0]).iter().any(|p| p.last() == Some(&0)));
        assert_eq!(terminations(&send(&mut gateway, &10_u16.to_le_bytes(), now + 400)), 0);
        let late = gateway.tick_at(now + 800).unwrap();
        assert!(packets(&late.replies, [32, 0, 7, 0]).is_empty(), "no delayed damage after exit");
        now += 1_000;
    }
    let travel = [&[90, 0][..], &85_i32.to_le_bytes()].concat();
    send(&mut gateway, &travel, now + 6_000);
    assert_eq!(gateway.state().position, [-2265.079, -31.238, 900.852]);
}

/// The id displayed by a door is not necessarily the fight Go must actually load.
#[test]
fn every_entrance_routes_go_at_its_level_and_returns_to_its_own_marker() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let (mut gateway, _) = fixture.session([-733.952, 9.09, 945.973], 2930);
    assert!(send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300).state_changed);
    let engine = engine();
    let fights = director::load_dir(&content_dir()).unwrap();
    let mut now = 1_000;
    for row in &table().entrances {
        let event_clock = row.live_event.as_deref().map(|event| match event {
            "birthday_bash" => BIRTHDAY_MS,
            "summer_camp" => SUMMER_CAMP_MS,
            "snow_days" => SNOW_DAYS_MS,
            _ => panic!("missing in-season date for {event}"),
        });
        gateway.gameplay_mut().unwrap().set_event_clock(event_clock);
        let [x, y, z] = row.at;
        send(&mut gateway, &chat(&format!("realm goto {x} {y} {z}")), now);
        assert_eq!(gateway.state().position, row.at, "{}", row.id);
        now += 1_000;
        let (id, open) = engine.entrance(row.guid).unwrap();
        if !open {
            let refused = send(&mut gateway, &interact(row.guid), now);
            assert!(!refused.began_zoning && details(&refused).is_none(), "{}", row.id);
            assert_eq!(packets(&refused.replies, [41, 0, 4, 0]).len(), 1, "{}", row.id);
            eprintln!("closed: {} ({id})", row.id);
            now += 1_000;
            continue;
        }
        // Exercise one actual journal route per shared starter as well as the story gates.
        let step = match &row.quest_gate {
            Some(osfr_tools::world::QuestGate::During { quest, objectives }) => Some((*quest, objectives[0])),
            _ if row.quest_starter.is_some() => Some(match id {
                14115 => (3_958_510, 2),
                14116 => (3_957_927, 1),
                _ => panic!("missing journal route for {}", row.id),
            }),
            _ => None,
        };
        if let Some((quest, objective)) = step {
            let refused = send(&mut gateway, &interact(row.guid), now);
            assert!(!refused.began_zoning && details(&refused).is_none(), "{} leaked a card", row.id);
            // Continue the level and return checks from the real entry step.
            let mut saved = gateway.snapshot().gameplay.unwrap();
            let record = quest_records::shipped_quest(quest);
            if let Some(job) = record.job {
                let profiles = saved.profiles.as_mut().unwrap();
                profiles.active = job;
                profiles.unlocked.insert(job);
            }
            let counts = record.objectives.iter()
                .map(|goal| u32::from(goal["id"].as_u64().unwrap() < u64::from(objective)))
                .collect();
            saved.npc_quests.as_mut().unwrap().quests.insert(quest, osfr_tools::quest_engine::QuestProgress {
                status: osfr_tools::quest_engine::QuestStatus::Active, counts,
            });
            gateway = Gateway::load_gameplay(&fixture.reference, gateway.state().clone(),
                &fixture.content, Some(saved)).unwrap();
            gateway.set_dev_tools(true);
            gateway.set_role(AccountRole::Admin);
            gateway.gameplay_mut().unwrap().set_event_clock(event_clock);
            fixture.login(&mut gateway);
            send(&mut gateway, &13_u16.to_le_bytes(), now + 100);
            send(&mut gateway, &10_u16.to_le_bytes(), now + 200);
            now += 1000;
        }
        let floor = fights.iter().find(|f| f.id == id).unwrap().entry.min_combat_level.max(1);
        let mut dismissed: Option<Vec<u8>> = None;
        for level in floor.saturating_sub(1).max(1)..=floor {
            send(&mut gateway, &chat(&format!("realm level {level}")), now);
            if let Some(request) = dismissed.take() {
                assert!(!send(&mut gateway, &request, now + 50).began_zoning,
                    "{}: leveling up cannot revive a dismissed launch", row.id);
            }
            let offered = send(&mut gateway, &interact(row.guid), now + 100);
            let card = details(&offered).unwrap_or_else(|| panic!("{}: {}", row.id, chat_text(&offered)));
            let panel = i32_at(card, 51);
            assert!(panel > 0 && !matches!(panel, 310 | 313 | 683 | 882 | 892 | 1345 | 6375 | 6376),
                "{}: missing start art or marker in place of panel {panel}", row.id);
            match row.id.as_str() {
                "cracked_claw_caverns" => assert_eq!(panel, 9551),
                "bone_bog_cemetery" => assert_eq!(panel, 11413),
                "sheep_watch" => assert_eq!(panel, 9552),
                _ => {}
            }
            let request = client_go(card);
            let go = send(&mut gateway, &request, now + 200);
            now += 1_000;
            if level < floor {
                assert!(!go.began_zoning, "{}: admitted at {level}", row.id);
                assert!(chat_text(&go).contains(&floor.to_string()), "{}: {}", row.id, chat_text(&go));
                let failed = packets(&go.replies, [41, 0, 121, 0]);
                assert_eq!(failed.len(), 1, "{} left the client waiting", row.id);
                assert_eq!(failed[0][4..12], card[4..12]);
                dismissed = Some(request);
                continue;
            }
            assert!(go.began_zoning, "{} at {level}: {}", row.id, chat_text(&go));
            let ready = arena_spawned(&mut gateway, now);
            let refresh = packets(&ready.replies, [41, 0, 114, 0]);
            assert_eq!(i32_at(refresh[0], 4), id as i32, "{}", row.id);
            assert_eq!(refresh[0][38], 0, "{} incorrectly activated the tutorial", row.id);
            assert_eq!(i32_at(refresh[0], 51), panel, "{} lost its art on zone load", row.id);
            let leave = client_leave(i32_at(refresh[0], 8));
            assert!(send(&mut gateway, &leave, now + 500).began_zoning, "{}", row.id);
            send(&mut gateway, &13_u16.to_le_bytes(), now + 600);
            send(&mut gateway, &10_u16.to_le_bytes(), now + 700);
            assert_returned(&gateway, row.at);
            eprintln!("entered: {} ({id}) level {level}", row.id);
            now += 1_000;
            if let Some((quest, _)) = step {
                let retry = send(&mut gateway, &interact(row.guid), now);
                let go = client_go(details(&retry).expect("the quest still needs the confrontation"));
                let abandon = [&[26, 0, 23, 0][..], &quest.to_le_bytes()].concat();
                assert!(send(&mut gateway, &abandon, now + 100).state_changed);
                let refused = send(&mut gateway, &go, now + 200);
                assert!(!refused.began_zoning);
                assert_eq!(packets(&refused.replies, [41, 0, 121, 0]).len(), 1, "restore HUD");
                assert!(details(&send(&mut gateway, &interact(row.guid), now + 300)).is_none());
                if active_profile(&gateway) != BRAWLER {
                    send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), now + 400);
                    assert_eq!(active_profile(&gateway), BRAWLER);
                }
                now += 1_000;
            }
        }
    }
}

#[test]
fn crafty_robgoblins_opens_and_finishes_in_the_snowhill_arena() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let table = table();
    let starter = row(&table, "crafty_robgoblins");
    let fight = shipped_fight(starter.fight.unwrap());
    let fixture = fixture_with_fights();
    let (mut gateway, _) = fixture.session(starter.at, 2918);
    gateway.gameplay_mut().unwrap().set_event_clock(Some(SNOW_DAYS_MS));
    assert!(send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300).state_changed);
    send(&mut gateway, &chat("realm god"), 350);
    let offered = send(&mut gateway, &interact(starter.guid), 400);
    let card = details(&offered).expect("the holiday starter offers a playable battle");
    let read = encounter_card::read_card(card);
    assert!(read.goals.iter().any(|goal| goal.key == 422_975 && goal.counters[2] == 61));
    let entered = send(&mut gateway, &client_go(card), 500);
    assert!(entered.began_zoning, "{}", chat_text(&entered));
    assert_eq!(gateway.state().zone_id, 1240);
    let mut fought = arena_spawned(&mut gateway, 600).replies;
    let mut now = 1_000;
    let crates: BTreeSet<_> = fight.roster.iter().enumerate()
        .filter(|(_, slot)| slot.definition_id == 1402803)
        .map(|(slot, _)| fight.guid(Some(slot))).collect();
    assert_eq!(crates.len(), 18);
    // Leave every crate intact through victory, then attack one before taking the exit.
    for _ in 0..900 {
        if packets(&fought, [35, 0, 2, 0]).iter().any(|p| p[4..12] == fight.guid(None).to_le_bytes()) {
            break;
        }
        now += 700;
        let Some((target, at)) = standing(&gateway).into_iter().find(|(id, _)| !crates.contains(id)) else {
            fought.extend(gateway.tick_at(now).unwrap().replies);
            continue;
        };
        fought.extend(walk_to(&mut gateway, [at[0] + 1.5, at[1], at[2]], &mut now));
        now += 700;
        fought.extend(send(&mut gateway, &melee(target), now).replies);
    }
    assert!(packets(&fought, [35, 0, 2, 0]).iter().any(|p| p[4..12] == fight.guid(None).to_le_bytes()));
    let roars: Vec<_> = packets(&fought, [15, 0, 4, 0])
        .into_iter()
        .filter(|p| i32_at(p, 12) == 423_002)
        .map(|p| u64::from_le_bytes(p[4..12].try_into().unwrap()))
        .collect();
    assert_eq!(roars.iter().collect::<BTreeSet<_>>().len(), 6, "each workshop wakes its snowman");
    for speaker in roars {
        assert!(fight.roster.iter().enumerate().any(|(i, slot)| {
            slot.kind == "evil_snowman" && fight.guid(Some(i)) == speaker
        }));
    }
    let remaining = standing(&gateway);
    assert_eq!(remaining.iter().map(|&(guid, _)| guid).collect::<BTreeSet<_>>(), crates);
    let (target, at) = remaining[0];
    walk_to(&mut gateway, [at[0] + 1.5, at[1], at[2]], &mut now);
    let mut splinters = Vec::new();
    for _ in 0..15 {
        now += 1_100;
        splinters.extend(send(&mut gateway, &melee(target), now).replies);
        splinters.extend(gateway.tick_at(now + 500).unwrap().replies);
        if !standing(&gateway).iter().any(|&(guid, _)| guid == target) { break; }
    }
    assert_eq!(standing(&gateway).len(), 17);
    assert!(packets(&splinters, [35, 0, 16, 0]).iter().any(|p| i32_at(p, 20) == 16317));
    assert_eq!(won_flag(&splinters), None);
    now += 1_000;
    assert_eq!(won_flag(&walk_to(&mut gateway, fight.exit_spot(), &mut now)), Some(1));
}

/// A character logged out during the old outdoor fight. The journal and saved enemy
/// slots must still load, but only Mac in the cave may advance the defeat objective.
#[test]
fn showdown_moves_a_saved_opening_stage_behind_the_blackspore_gate() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let table = table();
    let door = row(&table, "cobblestone_showdown");
    let fight = shipped_fight(door.fight.unwrap());
    let seed = fixture.gateway(door.at, 2918);
    let mut save = seed.snapshot();
    let play = save.gameplay.as_mut().unwrap();
    let opening = osfr_tools::opening::OpeningEngine::load(&fixture.content, None).unwrap();
    let journal = play.opening.as_mut().unwrap();
    for stage in opening.stages() {
        let progress = journal.stages.get_mut(&stage.id).unwrap();
        progress.accepted = true;
        if stage.id == 910011 {
            break;
        }
        progress.counts = stage.objectives.iter().map(|o| o.required).collect();
        progress.completed = true;
        progress.rewarded = true;
    }
    play.encounter.as_mut().unwrap().world_stage = 910011;
    let mut g = Gateway::load_gameplay(
        &fixture.reference,
        seed.state().clone(),
        &fixture.content,
        save.gameplay,
    )
    .unwrap();
    g.set_dev_tools(true);
    g.set_role(AccountRole::Admin);
    fixture.login(&mut g);
    send(&mut g, &13_u16.to_le_bytes(), 100);
    let loaded = send(&mut g, &10_u16.to_le_bytes(), 200);
    let old_mac = 5_715_144_128_442_925_076_u64;
    assert!(!packets(&loaded.replies, [35, 0, 2, 0]).iter().any(|p| p[4..12] == old_mac.to_le_bytes()));
    assert_eq!(g.snapshot().gameplay.unwrap().encounter.unwrap().world_stage, 0);
    send(&mut g, &field_battle_fixture::switch_job(BRAWLER), 300);
    send(&mut g, &chat("realm god"), 350);
    let card = details(&send(&mut g, &interact(door.guid), 400)).unwrap().to_vec();
    assert!(send(&mut g, &client_go(&card), 500).began_zoning);
    assert_eq!(g.state().zone_id, 1285);
    arena_spawned(&mut g, 600);
    let progress = |g: &Gateway| g.snapshot().gameplay.unwrap().opening.unwrap().stages[&910011].clone();
    assert_eq!(progress(&g).counts, [0]);
    let mut now = 1000;
    let replies = fight_to_the_exit(&mut g, fight.guid(None), &mut now);
    assert_eq!(won_flag(&replies), None);
    assert_eq!(progress(&g).counts, [1]);
    assert!(!progress(&g).rewarded, "return to Bartle, not an automatic quest payout");
    assert_eq!(won_flag(&walk_to(&mut g, fight.exit_spot(), &mut now)), None);
    let exit = send(&mut g, &interact(fight.guid(None)), now + 500);
    assert_eq!(won_flag(&exit.replies), Some(1));
    assert_eq!(progress(&g).counts, [1]);
    assert!(!progress(&g).rewarded, "the exit is not Bartle");
}

/// rc-0137 recheck (trace 20261112T020333Z): the owner's Frostfang Snarlers loaded the grass
/// clearing (zone load 31/28, the 28-letter `sg_random_encounter_clearing`), every wolf wore the
/// den's name, no Goals panel showed, and after the last wolf the owner left by the menu (41/109)
/// with nothing paid. The 2014 video (5-IM2pBh2yY 01002) shows a snowy arena and "Goals (1)".
/// Now: Snow Hill's arena, Frostfang Wolves and the Frostfang Alpha, the goal on the panel with
/// its count, the Brawler's own wheel on the card, and the leave after the last wolf pays the win.
#[test]
fn the_snarlers_den_runs_in_snow_hill_and_leaving_after_the_last_wolf_pays_the_win() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let table = table();
    let den = row(&table, "frostfang_snarlers");
    let fight = shipped_fight(den.fight.unwrap());
    let fixture = fixture_with_fights();
    let (mut gateway, _) = fixture.session(den.at, 2903);
    assert!(send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300).state_changed);
    // The arena and the pay, not the fight: at the owner's x2 health and x1.5 hits (rc-0137) a
    // fresh level-1 Brawler who walks past the hearts is knocked out by the ten wolves.
    send(&mut gateway, &chat("realm god"), 350);
    let card = details(&send(&mut gateway, &interact(den.guid), 400))
        .expect("the click opens 41/114")
        .to_vec();
    let read = encounter_card::read_card(&card);
    // "Knock out all Snarlers!": two, three and four wolves, and the Alpha.
    let goals: Vec<_> = (read.goals.iter()).map(|g| (g.key, g.category, g.counters)).collect();
    assert_eq!(goals, [(78093, 0, [0, 0, 10, 0])]);
    let job_wheel = |job: i64| -> Vec<i32> {
        (fight.rewards.wheel.iter())
            .filter(|p| p["job"].as_i64() == Some(job))
            .map(|p| p["item_id"].as_i64().unwrap() as i32)
            .collect()
    };
    let shown: Vec<i32> = read.preview.items.iter().map(|i| i.0).collect();
    assert_eq!(shown, job_wheel(i64::from(BRAWLER)), "the Brawler's wheel");
    assert_ne!(shown, job_wheel(2), "not the Ninja's");
    assert_eq!(read.preview.coins, fight.rewards.wheel_coins as i32, "and the coin slot");

    let entered = send(&mut gateway, &client_go(&card), 500);
    assert!(entered.began_zoning, "{}", chat_text(&entered));
    assert!(
        (packets(&entered.replies, [31, 0, 22, 0]).iter())
            .any(|p| p[6..28] == *b"sh_random_encounter_01"),
        "the zone load names Snow Hill's arena"
    );
    assert_eq!(gateway.state().zone_id, 1240);
    let ready = arena_spawned(&mut gateway, 600);
    let instance = i32_at(packets(&ready.replies, [41, 0, 114, 0])[0], 8);
    assert_eq!(panel_twins(&ready.replies), 2, "the goal's row and count on both lists");

    let mut now = 1_000;
    let wheel: BTreeSet<i32> = job_wheel(i64::from(BRAWLER)).into_iter().collect();
    let before = field_battle_fixture::economy(&gateway, &wheel);
    let fought = fight_to_the_exit(&mut gateway, fight.guid(None), &mut now);
    let ours: BTreeSet<u64> = (0..fight.roster.len()).map(|i| fight.guid(Some(i))).collect();
    let names: BTreeSet<i32> = (packets(&fought, [35, 0, 2, 0]).into_iter())
        .map(|p| parse_add_npc(p).unwrap())
        .filter(|npc| ours.contains(&npc.actor_id) || npc.actor_id == fight.guid(None))
        .map(|npc| npc.name_string_id)
        .collect();
    assert_eq!(names, BTreeSet::from([6468, 423045, 4826]), "Frostfang Wolves, the Alpha, the Exit");
    assert!(rows(&fought, 47, 2).len() >= 10, "every knockout counted on the panel");
    assert_eq!(won_flag(&fought), None, "the door is open, the results wait for it");

    // Frostfang Snarlers pays the membership grant on clear, before the
    // player leaves. The wheel and completion grant must not pay it again.
    let cleared = field_battle_fixture::economy(&gateway, &wheel);
    assert_eq!(cleared.coins - before.coins, 70, "Members Only Bonus");
    assert_eq!(cleared.prizes, before.prizes, "no wheel item before leaving");

    // The owner's way out: the leave, with the door open. The win is paid and the player goes home.
    let left = send(&mut gateway, &client_leave(instance), now + 500);
    assert!(left.began_zoning, "the leave goes home");
    assert!(rows(&left.replies, 39, 68).is_empty(), "no refresh for a closed card");
    let after = field_battle_fixture::economy(&gateway, &wheel);
    let prizes: u32 = after.prizes.values().sum::<u32>() - before.prizes.values().sum::<u32>();
    let coins = after.coins - cleared.coins;
    let pay = fight.rewards.coins;
    assert!(
        (prizes == 1 && coins == pay) || (prizes == 0 && coins == pay + fight.rewards.wheel_coins),
        "one slot of the Brawler's wheel and the fight's coins: {prizes} prizes, {coins} coins"
    );
    // The wheel stops where the client stops it: the 39/45 read in `008e7930`'s order lands on
    // the card's prize that was paid, or on the coin slot after them with the wheel's coins.
    let landed = rows(&left.replies, 39, 45);
    assert_eq!(landed.len(), 1, "the win's one wheel landing");
    let landing = encounter_card::read_landing(landed[0]);
    let slot = encounter_card::landing_slot(&read.preview, &landing)
        .expect("the wheel stops on a slot the card showed");
    let gained: Vec<i32> = (after.prizes.iter())
        .filter(|(id, n)| **n > before.prizes.get(*id).copied().unwrap_or(0))
        .map(|(id, _)| *id)
        .collect();
    match read.preview.items.get(slot) {
        Some(item) => assert_eq!(gained, [item.0], "the prize the wheel stopped on was paid"),
        None => assert_eq!(
            (gained.len(), landing.coins),
            (0, fight.rewards.wheel_coins as i32),
            "the coin slot pays the wheel's coins"
        ),
    }
}

/// rc-0137 recheck: the owner clicked the old Petty Yetis marker (the wandering Yeti, guid
/// 100001231000, trace 20261112T020333Z) and got the grass clearing (31/28) and three yetis 3 m
/// apart that fell to one hit. Its row runs in Snow Hill's arena with its yetis far apart now.
#[test]
fn the_old_petty_yetis_marker_runs_in_snow_hill_with_its_yetis_apart() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let file = battles();
    let row = battle(&file, 12310);
    let marker = field_battle_fixture::position(&row["spawner"]["position"]);
    let fixture = fixture_with_fights();
    let (mut gateway, _) = fixture.session(marker, 2904);
    assert!(send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300).state_changed);
    let guid = row["spawner"]["guid"].as_u64().unwrap();
    let card = details(&send(&mut gateway, &interact(guid), 400))
        .expect("the click opens 41/114")
        .to_vec();
    assert_eq!(encounter_card::read_card(&card).id, 12310);
    let entered = send(&mut gateway, &client_go(&card), 500);
    assert!(entered.began_zoning, "{}", chat_text(&entered));
    assert!(
        (packets(&entered.replies, [31, 0, 22, 0]).iter())
            .any(|p| p[6..28] == *b"sh_random_encounter_01"),
        "the zone load names Snow Hill's arena"
    );
    assert_eq!(gateway.state().zone_id, 1240);
    arena_spawned(&mut gateway, 600);
    let yetis: Vec<[f32; 3]> = standing(&gateway).into_iter().map(|(_, at)| at).collect();
    assert_eq!(yetis.len(), 3);
    // The fork's first-wave spots for Petty Yetis! (8 to 29 m apart), not 3 m: one hit no longer
    // reaches all three.
    let mut apart = Vec::new();
    for (i, a) in yetis.iter().enumerate() {
        for b in &yetis[i + 1..] {
            apart.push((a[0] - b[0]).hypot(a[2] - b[2]));
        }
    }
    apart.sort_by(f32::total_cmp);
    assert!(apart[0] > 7.5 && apart[2] > 25.0, "the yetis stand apart: {apart:?}");
}

/// Both recordings show one "Stand up to the bullies!" row. The side panel and
/// the encounter card must count the same opponents, including the Rowdies.
#[test]
fn the_hooligan_goal_shows_on_the_side_panel_with_its_count() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let table = table();
    let hut = row(&table, "hooligan_bullies");
    let fixture = fixture_with_fights();
    let (mut gateway, _) = fixture.session(hut.at, 2905);
    assert!(send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300).state_changed);
    let card = details(&send(&mut gateway, &interact(hut.guid), 400))
        .expect("the click opens 41/114")
        .to_vec();
    let count = encounter_card::read_card(&card).goals[0].counters[2];
    assert!(send(&mut gateway, &client_go(&card), 500).began_zoning);
    let ready = arena_spawned(&mut gateway, 600);
    let panel = rows(&ready.replies, 47, 1);
    assert_eq!(panel.len(), 1, "one goal row on the panel");
    let opponents = standing(&gateway).len();
    assert_eq!(
        (i32_at(panel[0], 3), i32_at(panel[0], 11), i32_at(panel[0], 22)),
        (74758, 74758, opponents as i32),
        "its key, its name and how many to defeat"
    );
    assert_eq!(count as usize, opponents);
    assert_eq!(panel_twins(&ready.replies), 2, "the row and its count, on both lists");
    // The first knockout counts on both lists.
    let mut now = 1_000;
    for _ in 0..200 {
        now += 700;
        let Some((target, at)) = standing(&gateway).first().copied() else {
            gateway.tick_at(now).unwrap();
            continue;
        };
        walk_to(&mut gateway, [at[0] + 1.5, at[1], at[2]], &mut now);
        now += 700;
        let hit = send(&mut gateway, &melee(target), now);
        if !rows(&hit.replies, 45, 2).is_empty() {
            assert_eq!(panel_twins(&hit.replies), rows(&hit.replies, 45, 2).len());
            assert_eq!(i32_at(rows(&hit.replies, 47, 2)[0], 7), 1, "one down");
            return;
        }
    }
    panic!("no knockout counted");
}

/// C2 (known bugs, 2026-11-12): 37 of the Games window's 38 Battles rows started nothing; the
/// window joined a row only to a `field_battles.json` battle, and the dungeons are fight files
/// behind their doors. Each row now runs the fight its dungeon's door runs: Play (167/1/2, the
/// row's own id) from the open world zones into the door's scene through the same gates (a
/// combat job, the level floor, the prize wheel). A row whose dungeon has no fight to run (no
/// door, or a door that stands closed) still refuses and changes nothing.
#[test]
fn every_games_window_battle_row_starts_its_doors_fight() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let table = table();
    let engine = engine();
    let catalogue: Value =
        serde_json::from_slice(&fs::read(content_dir().join("activity_catalogue.json")).unwrap())
            .unwrap();
    let rows: Vec<&Value> = (catalogue["rows"].as_array().unwrap().iter())
        .filter(|row| row["category"] == 10)
        .collect();
    let fixture = fixture_with_fights();
    let lakeshore = [-733.952, 9.09, 945.973];
    let (mut gateway, _) = fixture.session(lakeshore, 2906);
    assert!(send(&mut gateway, &field_battle_fixture::switch_job(BRAWLER), 300).state_changed);
    send(&mut gateway, &osfr_tools::chat::local_request("realm level 20"), 400);
    let (mut now, mut started, mut refused) = (1_000, 0, Vec::new());
    for row in rows {
        let (id, name_id) = (row["id"].as_u64().unwrap() as u32, row["name_id"].as_i64().unwrap());
        let door = (table.entrances.iter()).find(|e| {
            e.kind == EntranceKind::Door
                && i64::from(e.name_id) == name_id
                && engine.entrance(e.guid).is_some_and(|(_, open)| open)
        });
        now += 1_000;
        let before = gateway.snapshot();
        let out = send(&mut gateway, &field_battle_fixture::portal_play(id), now);
        let Some(door) = door else {
            assert!(!out.began_zoning, "row {id} ({name_id}): no fight to run");
            assert_eq!(gateway.snapshot(), before, "row {id}: a refused Play changes nothing");
            refused.push(id);
            continue;
        };
        assert!(out.began_zoning, "row {id} ({}): {}", door.id, chat_text(&out));
        let (encounter, _) = engine.entrance(door.guid).unwrap();
        let mut world = engine.clone();
        world.set_player_job(BRAWLER, 20);
        let zone = (world.begin(encounter, at(door.at), BRAWLER).unwrap().zoning).unwrap();
        assert_eq!(gateway.state().zone_id, zone.zone_id, "row {id}: the door's own scene");
        let ready = arena_spawned(&mut gateway, now + 100);
        let card = packets(&ready.replies, [41, 0, 114, 0]);
        assert_eq!(i32_at(card[0], 4), encounter as i32, "row {id}: the door's own fight");
        // Leave, back to the open world, for the next row.
        now += 1_000;
        assert!(send(&mut gateway, &client_leave(i32_at(card[0], 8)), now).began_zoning);
        send(&mut gateway, &13_u16.to_le_bytes(), now + 100);
        send(&mut gateway, &10_u16.to_le_bytes(), now + 200);
        started += 1;
    }
    eprintln!("Games window Battles rows: {started} start their fight; no fight to run: {refused:?}");
    assert!(started > 1, "the window's dungeons start ({started})");
}

/// PB2: a party enters an entrance's run together (T440/T441). The leader's Go opens the hive;
/// a member who is not in a combat job is still invited and joins the leader's run in their best
/// combat job, as their own Go would switch them. A battle marker keeps its old gate.
#[test]
fn pb2_a_member_in_any_job_joins_the_leaders_entrance_run() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let table = table();
    let hive = row(&table, "bixie_hive");
    let scene = table.scene("sg_bixie_hive").unwrap();
    // Fix F5: the hive's door runs its own fight file, which the fixture needs beside its content.
    let fixture = fixture_with_fights();
    let (mut leader, _) = fixture.session(hive.at, 2901);
    let (mut member, _) = fixture.session(hive.at, 2902);
    let card = details(&send(&mut leader, &interact(hive.guid), 400))
        .expect("the click opens 41/114")
        .to_vec();
    assert!(send(&mut leader, &go(&card), 500).began_zoning);
    let (battle, run, _) = leader.joinable_run().expect("an entrance run is joinable");

    let job_before = active_profile(&member);
    assert_ne!(job_before, BRAWLER, "the member is not in a combat job");
    assert!(member.can_join_group_battle(battle), "and is still invited");
    let joined = member.stage_encounter_join(battle, run, 600).unwrap();
    assert!(joined.began_zoning, "Accept zones the member");
    assert_eq!(member.state().zone_id, scene.zone_id, "into the hive");
    assert_ne!(active_profile(&member), job_before, "in a combat job");
    assert_eq!(member.joinable_run().map(|(b, ..)| b), Some(battle), "the leader's battle");
}

#[test]
fn roaming_hooligan_go_switches_job_and_a_distant_retry_requires_a_fresh_click() {
    if !available() {
        eprintln!("skipped: the private fixture is missing");
        return;
    }
    let fixture = fixture_with_fights();
    let enemies: Value =
        serde_json::from_slice(&fs::read(content_dir().join("field_enemies.json")).unwrap()).unwrap();
    let actor = enemies["enemies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["name"] == "Hooligan"
                && row.get("instance").is_none()
                && row["quest_ids"].as_array().is_none_or(Vec::is_empty)
        })
        .expect("a roaming Hooligan without a dungeon door");
    let guid = actor["guid"].as_u64().unwrap();
    let home: [f32; 3] = serde_json::from_value(actor["position"].clone()).unwrap();
    let (mut gateway, _) = fixture.session(home, 2901);
    let adventurer = active_profile(&gateway);
    let open = |gateway: &mut Gateway, now| {
        let screen = send(gateway, &interact(guid), now);
        let card = details(&screen).expect("Hooligan fight card");
        assert_eq!(card[38], 0, "roaming offers must not lock the HUD in tutorial mode");
        client_go(card)
    };
    let go = open(&mut gateway, 400);
    let mut now = 500;
    walk_to(&mut gateway, [home[0] + 24.0, home[1], home[2]], &mut now);
    let denied = send(&mut gateway, &go, now + 100);
    assert!(!denied.began_zoning && details(&denied).is_none());
    assert!(chat_text(&denied).contains("Move closer"));
    let failed = packets(&denied.replies, [41, 0, 121, 0]);
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0][4..12], go[4..12]);
    assert_eq!(active_profile(&gateway), adventurer);
    walk_to(&mut gateway, home, &mut now);
    assert!(!send(&mut gateway, &go, now + 100).began_zoning);
    let fresh = open(&mut gateway, now + 200);
    let late = [&[39, 0, 7][..], &go[4..8], &[255; 8]].concat();
    let show = osfr_tools::base_ui::execute_script("MiniMap.Configure", &[]).unwrap();
    assert!(!send(&mut gateway, &late, now + 250).replies.iter().any(|p| unframe(p) == show));
    let entered = send(&mut gateway, &fresh, now + 300);
    assert!(entered.began_zoning, "{}", chat_text(&entered));
    assert_ne!(active_profile(&gateway), adventurer);
    assert_eq!(packets(&entered.replies, [41, 0, 120, 0]).len(), 1);
    assert_eq!(gateway.joinable_run().unwrap().0, i32_at(&fresh, 4) as u32);

    now += 500;
    arena_spawned(&mut gateway, now);
    let prizes = BTreeSet::new();
    let before = field_battle_fixture::economy(&gateway, &prizes);
    assert!(!standing(&gateway).is_empty());
    for _ in 0..200 {
        let Some((target, at)) = standing(&gateway).first().copied() else {
            break;
        };
        walk_to(&mut gateway, [at[0] + 1.5, at[1], at[2]], &mut now);
        now += 700;
        send(&mut gateway, &melee(target), now);
    }
    let encounter = gateway.snapshot().gameplay.unwrap().encounter.unwrap();
    assert_eq!(encounter.active.unwrap().phase, EncounterPhase::Won);
    let paid = field_battle_fixture::economy(&gateway, &prizes);
    let mut expected = before.experience;
    *expected.entry(active_profile(&gateway)).or_default() += 50;
    assert_eq!(paid.experience, expected);
    assert!(send(&mut gateway, &[26, 0, 42, 0], now + 1_400).began_zoning);
    assert_returned(&gateway, home);
    let closed = gateway.snapshot();
    let duplicate = send(&mut gateway, &[26, 0, 42, 0], now + 2_100);
    assert!(!duplicate.began_zoning && !duplicate.state_changed);
    assert_eq!(gateway.snapshot(), closed);
    assert_eq!(field_battle_fixture::economy(&gateway, &prizes), paid);
}

/// The shipped camp members of `camp` with their drawn positions.
fn camp_members(camp: &str) -> Vec<(u64, [f32; 3])> {
    let read = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(content_dir().join(name)).unwrap()).unwrap()
    };
    let (camps, spawns) = (read("field_camps.json"), read("npc_spawns_extra.json"));
    let row = camps["camps"].as_array().unwrap().iter().find(|c| c["id"] == camp).unwrap();
    row["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|guid| {
            let spawn = spawns["records"].as_array().unwrap().iter().find(|s| s["spawn_guid"] == *guid).unwrap();
            let p = spawn["position"].as_array().unwrap();
            (guid.as_u64().unwrap(), [0, 1, 2].map(|i| p[i].as_f64().unwrap() as f32))
        })
        .collect()
}

/// Gate displays keep their original body, not a field enemy's combat HUD or click.
#[test]
fn dungeon_previews_are_static_and_only_the_gate_offers_the_instance() {
    let mut world = engine_with_camps();
    let drawn = osfr_tools::world::NpcVisibility::load(&content_dir()).unwrap();
    let file: Value = serde_json::from_slice(&fs::read(content_dir().join("npc_spawns_extra.json")).unwrap()).unwrap();
    let previews: BTreeSet<_> = file["records"].as_array().unwrap().iter()
        .filter(|r| r["dungeon_preview"] == true).map(|r| r["spawn_guid"].as_u64().unwrap()).collect();
    // Include both Danger Peaks speakers; the conversation grants no interaction.
    for id in [1664, 3778, 3766, 3767, 3768, 3769, 4511, 3759, 3795, 3738, 3508, 95466] {
        assert!(previews.contains(&(100_000_000_000 + id)));
    }
    let mut visible = BTreeSet::new();
    for (_, actor) in drawn.drawn_spawns().filter(|(_, a)| previews.contains(&a.actor_id)) {
        let guid = actor.actor_id;
        assert!(visible.insert(guid));
        assert_eq!((actor.name_string_id, actor.hide_nameplate), (0, 1), "{guid}");
        assert_eq!((actor.is_interactable, actor.interact_range), (0, 0), "{guid}");
        assert!(!world.is_field_enemy(guid) && !world.is_battle_spawner(guid));
        let at = [actor.position[0], actor.position[1], actor.position[2]];
        assert!(world.handle(&click(guid), 77, at, BRAWLER, 1000).unwrap().replies.is_empty());
    }
    assert_eq!(visible, previews);
    let ready = world.on_zone_ready(BRAWLER, 0).unwrap();
    for p in ready.replies.iter().filter(|p| p.starts_with(&[35, 0, 5, 0])) {
        let guid = u64::from_le_bytes(p[4..12].try_into().unwrap());
        assert!(!previews.contains(&guid), "gate display {guid} received a combat bar");
    }
    for name in ["cracked_claw_caverns", "cray_marauders", "danger_peaks", "sweetwater_climb"] {
        let table = table();
        let door = row(&table, name);
        let out = world.handle(&click(door.guid), 77, door.at, BRAWLER, 2000).unwrap();
        assert!(out.replies.iter().any(|p| p.starts_with(&[41, 0, 107, 0])));
        assert_eq!(world.take_pending_battle(door.at), door.fight);
    }
}

/// Owner 2026-11-12: "doors for dungeons can be hotswapped to open a specific dungeon or
/// instance". Any drawn object marked `interactable` with an `instance` opens that starter's own
/// card when clicked, and nothing out of reach.
#[test]
fn an_interactable_object_opens_its_linked_dungeon_card() {
    let door = table().entrances.into_iter().find(|r| r.id == "cracked_claw_caverns").unwrap();
    let dir = std::env::temp_dir().join(format!("osfr-object-link-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    content_copy::copy_tree(&content_dir(), &dir);
    let shipped = engine();
    let path = dir.join("npc_spawns_extra.json");
    let mut extras: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let row = extras["records"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| {
            let guid = r["spawn_guid"].as_u64().unwrap();
            !shipped.is_battle_spawner(guid) && !shipped.is_field_enemy(guid)
        })
        .unwrap();
    row["interactable"] = json!(true);
    row["instance"] = json!(door.guid);
    let (guid, p) = (row["spawn_guid"].as_u64().unwrap(), row["position"].clone());
    let at: [f32; 3] = serde_json::from_value(p).unwrap();
    // The copy may hard-link the shipped file: replace it rather than write through it.
    fs::remove_file(&path).unwrap();
    fs::write(&path, serde_json::to_vec(&extras).unwrap()).unwrap();
    let mut linked = engine_in(&dir);
    linked.load_object_links(&dir).unwrap();
    assert!(linked.is_field_actor(guid), "the encounter owns the linked object's click");
    let subs = |out: &osfr_tools::encounter::EncounterOutcome| -> Vec<(u8, u8)> {
        out.replies.iter().map(|p| (p[0], p[2])).collect()
    };
    let at_door = linked.clone().handle(&click(door.guid), 77, door.at, BRAWLER, 1_000).unwrap();
    let out = linked.clone().handle(&click(guid), 77, at, BRAWLER, 1_000).unwrap();
    assert_eq!(subs(&out), subs(&at_door), "object {guid} opens the door's card");
    let far = [at[0] + 40.0, at[1], at[2]];
    let missed = linked.clone().handle(&click(guid), 77, far, BRAWLER, 1_000).unwrap();
    assert_ne!(subs(&missed), subs(&at_door), "out of reach it opens nothing");
    let _ = fs::remove_dir_all(&dir);
}

/// L1191: every shipped instance link is live. A field enemy or camp with `instance_enemy` names a
/// placed door, starter or field battle; the row (or at least one camp member) is homed within the
/// 400 m the click honours; each such actor's click opens exactly that starter's own card; and no
/// row carries an `instance` its switch leaves unread. Object rows with `interactable` name one too.
#[test]
fn every_shipped_instance_link_opens_its_starter() {
    let read = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(content_dir().join(name)).unwrap()).unwrap()
    };
    let mut starters: Vec<(u64, [f32; 3])> = table().entrances.iter().map(|e| (e.guid, e.at)).collect();
    for b in read("field_battles.json")["battles"].as_array().unwrap() {
        let p = b["spawner"]["position"].as_array().unwrap();
        starters.push((b["spawner"]["guid"].as_u64().unwrap(), [0, 1, 2].map(|i| p[i].as_f64().unwrap() as f32)));
    }
    let mut base = engine();
    base.load_behaviours(&content_dir().join("behaviours.json")).unwrap();
    base.load_field_enemies(&content_dir().join("field_enemies.json")).unwrap();
    base.load_field_camps(&content_dir()).unwrap();
    let subs = |out: &osfr_tools::encounter::EncounterOutcome| -> Vec<(u8, u8)> {
        out.replies.iter().map(|p| (p[0], p[2])).collect()
    };
    let point = |v: &Value| -> [f32; 3] {
        let p = v.as_array().unwrap();
        [0, 1, 2].map(|i| p[i].as_f64().unwrap() as f32)
    };
    // (who, instance, actors homed with their positions, drawn without a quest)
    let mut links: Vec<(String, u64, Vec<(u64, [f32; 3])>, bool)> = Vec::new();
    for e in read("field_enemies.json")["enemies"].as_array().unwrap() {
        let who = format!("field enemy {}", e["guid"]);
        if e["instance_enemy"] != true {
            assert!(e["instance"].is_null(), "{who}: an instance its switch leaves unread");
            continue;
        }
        let drawn = e["quest_ids"].as_array().is_none_or(|q| q.is_empty());
        links.push((who, e["instance"].as_u64().unwrap(), vec![(e["guid"].as_u64().unwrap(), point(&e["position"]))], drawn));
    }
    for c in read("field_camps.json")["camps"].as_array().unwrap() {
        let who = format!("camp {}", c["id"]);
        if c["instance_enemy"] != true {
            assert!(c["instance"].is_null(), "{who}: an instance its switch leaves unread");
            continue;
        }
        links.push((who, c["instance"].as_u64().unwrap(), camp_members(c["id"].as_str().unwrap()), true));
    }
    assert!(!links.is_empty(), "the shipped links");
    for (who, instance, actors, drawn) in &links {
        assert!(base.is_battle_spawner(*instance), "{who}: instance {instance} is no placed starter");
        let marker = starters.iter().find(|s| s.0 == *instance).unwrap().1;
        let own = base.clone().handle(&click(*instance), 77, marker, BRAWLER, 1_000).unwrap();
        assert!(!own.replies.is_empty(), "{who}: starter {instance} answers its own click");
        let near: Vec<_> = actors.iter().filter(|a| (a.1[0] - marker[0]).hypot(a.1[2] - marker[2]) < 390.0).collect();
        assert!(!near.is_empty(), "{who}: nothing homed within 400 m of {instance}, so the link is dead");
        // A quest-gated row is drawn only while its quest runs; its link and area are checked above.
        for &&(guid, at) in near.iter().filter(|_| *drawn) {
            let out = base.clone().handle(&click(guid), 77, at, BRAWLER, 1_000).unwrap();
            if base.entrance(*instance).is_some_and(|(_, open)| !open) {
                assert!(subs(&out).contains(&(41, 107)), "{who}: {guid} needs a playable alternative to the closed door");
            } else {
                assert_eq!(subs(&out), subs(&own), "{who}: {guid} opens {instance}'s card");
            }
        }
    }
    let mut objects = read("npc_spawns_extra.json")["records"].as_array().unwrap().clone();
    for path in fs::read_dir(content_dir().join("npcs")).unwrap() {
        let file: Value = serde_json::from_slice(&fs::read(path.unwrap().path()).unwrap()).unwrap();
        objects.extend(file["records"].as_array().unwrap().iter().cloned());
    }
    for r in objects.iter().filter(|r| r["interactable"] == true) {
        let starter = r["instance"].as_u64().unwrap_or(0);
        assert!(base.is_battle_spawner(starter), "object {}: instance {starter} is no placed starter", r["spawn_guid"]);
    }
}

fn engine_with_camps() -> EncounterEngine {
    let root = content_dir();
    let mut world = engine();
    world.load_behaviours(&root.join("behaviours.json")).unwrap();
    world.load_field_enemies(&root.join("field_enemies.json")).unwrap();
    world.load_field_camps(&root).unwrap();
    world.set_player_job(BRAWLER, 20);
    world
}

#[test]
fn bullseye_waits_for_mark_then_releases_aimed_arrows_from_his_bow() {
    let mut world = engine_with_camps();
    world.set_player_guid(77);
    world.set_player_job(35, 20);
    let entry = world.begin(14119, at([-1883., -38.617, 584.]), 35).unwrap().zoning.unwrap().position;
    let ready = world.on_zone_ready(35, 2000).unwrap();
    let enemies = &world.state().active.as_ref().unwrap().enemies;
    assert_eq!(enemies.len(), 1);
    let boss = enemies[0].guid;
    let [x, y, z] = enemies[0].position;
    let actor = ready.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap()).find(|a| a.actor_id == boss).unwrap();
    assert_eq!((actor.model_id, actor.wield_type), (425, 11));
    let mut calls = Vec::new();
    let mut launched = 0;
    for now in (2100..=28500).step_by(100) {
        let player = if now < 10000 { entry } else { [x + 10., y, z] };
        for p in world.tick(player, 35, now).unwrap().replies {
            if p.len() < 16 || p[4..12] != boss.to_le_bytes() { continue; }
            if p.starts_with(&[15, 0, 4, 0]) {
                assert!(now >= 10000, "challenge started at the entrance");
                calls.push(i32_at(&p, 12));
            }
            if p.starts_with(&[36, 0, 4, 0]) {
                assert_eq!(calls, [102114, 102107, 102108, 102109, 102110]);
                assert!(now >= 14000);
                assert_eq!(i32_at(&p, 56), 1102);
                assert_eq!(p[36..44], 77_u64.to_le_bytes());
                assert!(p.windows(20).any(|w| w == b"arrow_projectile.adr"));
                launched += 1;
            }
        }
    }
    assert_eq!(calls, [102114, 102107, 102108, 102109, 102110]);
    assert!(launched >= 5, "only {launched} arrows");
}

#[test]
fn highroad_tent_archers_back_away_and_shoot_in_the_roaming_encounter() {
    let mut world = engine_with_camps();
    world.set_player_guid(77);
    world.on_zone_ready(BRAWLER, 0).unwrap();
    let archer = 100_000_004_675;
    let home = world.field_teleport_targets().into_iter().find(|a| a.guid == archer).unwrap().position;
    world.handle(&click(archer), 77, home, BRAWLER, 1000).unwrap();
    let id = world.take_pending_battle(home).expect("tent archer offer");
    world.begin(id, at(home), BRAWLER).unwrap();
    let ready = world.on_zone_ready(BRAWLER, 2000).unwrap();
    let enemies = &world.state().active.as_ref().unwrap().enemies;
    let ids: BTreeSet<_> = enemies.iter().map(|enemy| enemy.guid).collect();
    assert_eq!(ids.len(), 3);
    let [x, y, z] = enemies[0].position;
    let player = [x, y, z - 1.0];
    let drawn: BTreeSet<_> = ready.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .filter_map(|p| {
            let npc = parse_add_npc(p).unwrap();
            (npc.model_id == 520 && npc.wield_type == 11).then_some(npc.actor_id)
        }).collect();
    assert_eq!(drawn, ids, "all three spawn in the Archer stance");
    let mut arrows = BTreeSet::new();
    for now in (2100..=12000).step_by(100) {
        for p in world.tick(player, BRAWLER, now).unwrap().replies {
            if p.len() < 16 { continue; }
            let guid = u64::from_le_bytes(p[4..12].try_into().unwrap());
            if !ids.contains(&guid) { continue; }
            if p.starts_with(&[35, 0, 8, 0]) {
                assert!(!matches!(i32_at(&p, 12), 1001 | 1101), "archer {guid} punched or threw");
            }
            if p.starts_with(&[36, 0, 4, 0]) {
                assert_eq!(i32_at(&p, 56), 1102);
                assert_eq!(p[36..44], 77_u64.to_le_bytes());
                assert!(p.windows(20).any(|w| w == b"arrow_projectile.adr"));
                arrows.insert(guid);
            }
        }
    }
    assert_eq!(arrows, ids, "each archer launched an arrow");
    for enemy in &world.state().active.as_ref().unwrap().enemies {
        let [ex, _, ez] = enemy.position;
        assert!((ex - x).hypot(ez - player[2]) >= 7.9, "archer stayed in melee range");
    }
    let instance = world.state().active.as_ref().unwrap().instance_id;
    let quit = world.handle(&client_leave(instance), 77, player, BRAWLER, 12100).unwrap();
    assert!(!world.active() && quit.zoning.is_some());
    let close = quit.replies.iter().find(|p| p.starts_with(&[41, 0, 121, 0])).unwrap();
    assert_eq!(&close[4..8], &id.to_le_bytes());
    assert_eq!(i32_at(close, 8), instance);
}

#[test]
fn pondblasters_at_hilforns_lake_and_stillwater_open_the_same_creek_locally() {
    let world = engine();
    let sites: Vec<_> = table().entrances.into_iter().filter(|e| e.fight == Some(14010)).collect();
    let greenwood = &sites[0];
    assert!((greenwood.at[0] + 1407.).hypot(greenwood.at[2] + 709.) < 4.);
    assert_eq!(greenwood.model_id, 4, "the filmed red marker is a male Robgoblin, not a hut");
    let hut = sites.iter().find(|e| e.guid == 100000004499).unwrap();
    assert_eq!(hut.model_id, 1914);
    for (near, far) in [(greenwood, hut), (hut, greenwood)] {
        let mut client = world.clone();
        client.handle(&click(near.guid), 77, near.at, BRAWLER, 1000).unwrap();
        assert_eq!(client.take_pending_battle(far.at), None);
        client.handle(&click(near.guid), 77, near.at, BRAWLER, 2000).unwrap();
        assert_eq!(client.take_pending_battle(near.at), Some(14010));
    }
}

#[test]
fn thistlerow_asps_patrol_independently_and_start_the_same_maze_from_either_end() {
    let mut world = engine();
    let sites = table().entrances.into_iter().filter(|e| e.fight == Some(14038)).collect::<Vec<_>>();
    let near = |x: f32, z: f32| {
        sites.iter().find(|e| (e.at[0] - x).hypot(e.at[2] - z) < 10.).unwrap()
    };
    // Distinct red markers at the Wilds approach and beyond the Hedges gate.
    let wilds = near(-809., 1709.);
    let carlisle = near(-881., 1913.);
    for site in [wilds, carlisle] {
        let mut client = world.clone();
        client.handle(&click(site.guid), 77, site.at, BRAWLER, 1000).unwrap();
        assert_eq!(client.take_pending_battle([0.; 3]), None, "no remote launch");
        client.handle(&click(site.guid), 77, site.at, BRAWLER, 2000).unwrap();
        assert_eq!(client.take_pending_battle(site.at), Some(14038));
    }
    let mut field = world.take_shared_fields().unwrap();
    let observer = |at: [f32; 3]| [at[0] + 15., at[1], at[2]];
    let first = world.field_participant(77, observer(wilds.at), false);
    world.shared_motion(&mut field, &[first], 1000, 100).unwrap();
    let walked = field.position(wilds.guid).unwrap();
    assert_ne!(walked, wilds.at);
    assert_eq!(field.position(carlisle.guid), Some(carlisle.at));
    let second = world.field_participant(78, observer(carlisle.at), false);
    world.shared_motion(&mut field, &[second], 1100, 100).unwrap();
    assert_eq!(field.position(wilds.guid), Some(walked));
    let pos = field.position(carlisle.guid).unwrap();
    let step = (pos[0] - carlisle.at[0]).hypot(pos[2] - carlisle.at[2]);
    assert!(step > 0. && step < 1., "the other Asp must not teleport across the maze");
}
#[test]
fn mobile_camp_starters_walk_and_reopen_from_their_current_position() {
    let mut world = engine_with_camps();
    world.on_zone_ready(BRAWLER, 0).unwrap();
    let before = world.field_teleport_targets();
    world.tick([0.; 3], BRAWLER, 1000).unwrap();
    let after = world.field_teleport_targets();
    let position = |rows: &[osfr_tools::dev_teleport::Target], guid| {
        rows.iter().find(|a| a.guid == guid).unwrap().position
    };
    let fixed = 100_000_003_398;
    assert_eq!(position(&before, fixed), position(&after, fixed));
    // Leafling, Defender, Snapper, Bubbler, Pest and a previously passive Hooligan.
    for guid in [
        100_000_003_361, 100_000_003_363, 100_000_004_194, 100_000_004_196,
        100_000_002_825, 100_000_023_623,
    ] {
        let home = position(&before, guid);
        let pos = position(&after, guid);
        let dist = (pos[0] - home[0]).hypot(pos[2] - home[2]);
        assert!(dist > 0.0 && dist <= 0.38, "{guid} should walk, not teleport");
        // Within 12 m of the current body but beyond reach of its old position.
        let edge = [
            pos[0] + 11.99 * (pos[0] - home[0]) / dist,
            pos[1],
            pos[2] + 11.99 * (pos[2] - home[2]) / dist,
        ];
        world.handle(&click(guid), 77, edge, BRAWLER, 1100).unwrap();
        let id = world.pending_battle_id().expect("starter opened its card");
        world.handle(&[26, 0, 42, 0], 77, edge, BRAWLER, 1200).unwrap();
        assert_eq!(world.take_pending_battle(edge), None);
        let mut mouse = click(guid);
        mouse[12] = 1;
        world.handle(&mouse, 77, pos, BRAWLER, 1300).unwrap();
        assert_eq!(world.take_pending_battle(pos), Some(id));
    }
}

#[test]
fn sunstone_roamers_notice_only_combatants_and_evade_when_they_leave() {
    let mut world = engine_with_camps();
    let mut field = world.take_shared_fields().unwrap();
    // Use disjoint views as the gateway does, so the other pack stays at home.
    for (start, guid) in [(1000, 100_000_003_869), (6000, 100_000_003_865)] {
        let home = field.position(guid).unwrap();
        let mut bystander = world.field_participant(81, home, false);
        bystander.known_npcs = Some(BTreeSet::from([guid]));
        let (walk, hits) = world.shared_motion(&mut field, std::slice::from_ref(&bystander), start, 100).unwrap();
        assert!(hits.is_empty());
        assert_ne!(field.position(guid), Some(home), "{guid} should wander");
        assert!(walk.replies.iter().any(|p| p.starts_with(&[125, 0]) && p[2..10] == guid.to_le_bytes()));
        let mut player = world.field_participant(82, [home[0] + 6., home[1], home[2]], true);
        player.known_npcs = Some(BTreeSet::from([guid]));
        let nearby = [bystander, player];
        let mut hit = false;
        for tick in 1..=8 {
            let (_, hits) = world.shared_motion(&mut field, &nearby, start + tick * 250, 250).unwrap();
            assert_eq!(field.target(guid), Some(82));
            hit |= hits.iter().any(|&(id, damage)| id == 82 && damage > 0);
        }
        assert!(hit, "{guid} must close to melee range and strike");
        for tick in 9..=16 {
            world.shared_motion(&mut field, &nearby[..1], start + tick * 250, 250).unwrap();
            assert_eq!(field.target(guid), None);
            if field.position(guid) == Some(home) {
                break;
            }
        }
        assert_eq!(field.position(guid), Some(home));
    }
}

/// Exercise the join as shipped, including camp bodies, gated rows and missing/closed links.
#[test]
fn only_sunstone_draws_field_health_and_every_other_body_opens_a_playable_arena() {
    let root = content_dir();
    let regions = osfr_tools::world_regions::RegionTable::load(&root).unwrap().unwrap();
    let mut world = engine_with_camps();
    let rows: Value = serde_json::from_slice(&fs::read(root.join("field_enemies.json")).unwrap()).unwrap();
    let quests = rows["enemies"].as_array().unwrap().iter()
        .flat_map(|row| row["quest_ids"].as_array().into_iter().flatten())
        .map(|id| id.as_u64().unwrap() as u32).collect();
    world.set_active_quests(&quests);
    let ready = world.on_zone_ready(BRAWLER, 0).unwrap();
    let bars: BTreeSet<_> = ready.replies.iter().filter(|p| p.starts_with(&[35, 0, 5, 0]))
        .map(|p| u64::from_le_bytes(p[4..12].try_into().unwrap())).collect();
    let mut actors: BTreeSet<_> = world.field_guids().into_iter().collect();
    let mut arenas = BTreeSet::new();
    let mut open = 0;
    let mut starters = 0;
    for actor in world.field_teleport_targets() {
        if !actors.remove(&actor.guid) { continue; }
        let guid = actor.guid;
        let pos = actor.position;
        let sunstone = regions.region_at(0, pos[0], pos[2]) == Some(10);
        assert_eq!(bars.contains(&guid), sunstone, "health bar for {guid} at {pos:?}");
        let clicked = world.handle(&click(guid), 77, pos, BRAWLER, 1000).unwrap();
        if sunstone {
            assert!(clicked.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])), "Attack menu for {guid}");
            open += 1;
            continue;
        }
        starters += 1;
        assert!(clicked.replies.iter().any(|p| p.starts_with(&[41, 0, 107, 0])), "Go for {guid}");
        let id = world.take_pending_battle(pos).unwrap_or_else(|| panic!("no battle for {guid}"));
        if matches!(guid, 100_000_002_723 | 100_000_003_801) {
            assert_eq!(id, 14099, "named Arachnids open Eight-Legged Monstrosities!");
        }
        if arenas.insert(id) {
            let mut run = world.clone();
            assert!(run.begin(id, at(pos), BRAWLER).unwrap().zoning.is_some());
            run.on_zone_ready(BRAWLER, 2000).unwrap();
            let active = run.state().active.as_ref().unwrap();
            assert_eq!(active.phase, EncounterPhase::Fighting);
            // Authored fights may hold the first wave dormant until its scripted trigger.
            assert!(!active.enemies.is_empty(), "empty fight {id} from {guid}");
        }
    }
    assert!(actors.is_empty(), "undrawn field bodies: {actors:?}");
    assert!(starters > 0 && open > 0);
    println!("{starters} starters, {} distinct fights, {open} Sunstone combatants", arenas.len());
}

/// A52: the map's arrival at a dungeon stood on the gate's own spot, inside the gate model, and a
/// player who then entered came back to that spot. Keep clear of barricades and the world's own
/// webs, even when only the click target is spawned. A portal may keep its own spot (Going Batty's
/// bat stands just ahead of Forgotten Caves' arrival, as the wiki says).
#[test]
fn a_dungeon_map_arrival_stands_in_front_of_its_gate() {
    let table = table();
    let travel: Value = serde_json::from_slice(&fs::read(content_dir().join("travel.json")).unwrap()).unwrap();
    let points = travel["points"].as_array().unwrap();
    let mut checked = 0;
    for row in table.entrances.iter().filter(|row| row.kind == EntranceKind::Door) {
        let web = matches!(row.id.as_str(), "arachnia_s_lair" | "grexan_s_camp");
        if !web && ![111, 413].contains(&row.model_id) { continue; }
        let Some(point) = points.iter().find(|p| p["name"].as_str() == Some(row.title.as_str())) else {
            continue;
        };
        let spot = &point["spawn"];
        let (x, z) = (spot[0].as_f64().unwrap() as f32 - row.at[0], spot[2].as_f64().unwrap() as f32 - row.at[2]);
        assert!(x.hypot(z) >= 2.0, "{}: the arrival is {:.1} m from the gate", row.id, x.hypot(z));
        if web {
            // The player must see the existing web head-on, not a second edge-on mesh.
            assert_eq!(row.model_id, 271, "{}: duplicate web", row.id);
            if row.id == "arachnia_s_lair" {
                assert!(x.hypot(z) < 4.0, "Drixi takes focus after cancelling the card");
            }
            let dx = point["facing"][0].as_f64().unwrap() as f32;
            let dz = point["facing"][2].as_f64().unwrap() as f32;
            assert!(x * dx + z * dz < -0.99 * x.hypot(z), "{}: not facing the web", row.id);
            assert!(x * row.heading.sin() + z * row.heading.cos() < -2.0, "{}: behind the web", row.id);
        }
        checked += 1;
    }
    assert!(checked > 0, "no solid gate has a travel point");
}

/// A gate can be far enough from the arrival but still trap the player on the
/// wrong side. Follow the Atlas move into the real card, cancel, Go and return.
#[test]
fn cave_arrivals_face_the_barricade_from_the_walk_up_side() {
    let table = table();
    let mut game = osfr_tools::gameplay::Gameplay::load(&content_dir(), None).unwrap();
    let mut world = engine();
    world.set_player_job(BRAWLER, 20);
    let mut now = 0;
    for (point, door, zone, edge) in [
        (53_i32, "hot_springs_haven", 1206, [264.22, 160.40]),
        (54, "bandit_hideout", 1201, [-1699.00, -573.50]),
        // The Snowhill road ends at sh_gates_01, not at the display actors beyond it.
        (57, "snowy_canyon", 1231, [421.06, 644.33]),
        // Road-height intersection with bw_thornygate_01.cdt, FabledRealms_32_-8.
        (71, "briar_patch", 1219, [-409.43, 2093.93]),
        (74, "dark_spore_depths", 1232, [-649.93, 2507.06]),
        (80, "darvon_s_descent", 1234, [-903.31, 238.97]),
        (84, "cray_caves", 1209, [-46.21, -1168.14]),
        (85, "cracked_claw_caverns", 1204, [-2267.70, 896.02]),
        // The captured map point is already inside the solid palisade.
        (86, "tanglewood_fort", 1227, [-360.28, 2403.68]),
        // Bone Bog and Stillwater use the same gate asset but opposite approaches.
        (119, "bone_bog_cemetery", 1229, [-2386.19, 1237.86]),
        // Stillwater's iron gate (bs_gate_01.adr), behind the invisible X target.
        (121, "cursed_graveyard", 1251, [-1159.97, 743.29]),
    ] {
        let gate = row(&table, door);
        let request = [&[90, 0][..], &point.to_le_bytes()].concat();
        now += 6_000; // Allow the five-second Atlas cooldown between trips.
        let from = if point == 85 {
            // A character saved on the old, interior landing can select the same marker to escape.
            at([-2270.319, -28.35, 891.184])
        } else {
            at([-1904.0, -42.0, 420.0])
        };
        let to = game.handle_in_world(&request, &from, now).unwrap().relocation.expect(door);
        let [x, y, z] = to.position;
        let (dx, dz) = (gate.at[0] - x, gate.at[2] - z);
        let range = dx.hypot(dz);
        assert!((2.0..=7.0).contains(&range.hypot(gate.at[1] - y)), "{door}");
        assert!(dx * to.rotation[0] + dz * to.rotation[2] > 0.99 * range, "{door}");
        // Keep the target in front of the mapped fence, even when a synthetic
        // click from the other side would still pass the server's range check.
        let outside = (gate.at[0] - edge[0]) * to.rotation[0]
            + (gate.at[2] - edge[1]) * to.rotation[2];
        assert!(outside < -1.0 && gate.model_id != 251, "{door}: target hidden by the fence");
        if matches!(point, 71 | 86) {
            // A valid click by GUID is not enough: X otherwise opens dialogue.
            let npcs: Value = serde_json::from_slice(&fs::read(content_dir().join("npcs/briarwood.json")).unwrap()).unwrap();
            let name = if point == 71 { "Sven" } else { "Lieutenant Snibug" };
            let speaker = npcs["records"].as_array().unwrap().iter().find(|n| n["name"] == name).unwrap();
            let [sx, _, sz]: [f32; 3] = serde_json::from_value(speaker["position"].clone()).unwrap();
            assert!(range < (sx - x).hypot(sz - z), "{name} is closer than {door}");
        } else if point == 85 {
            // The boardwalk starts outside the gate; the four Crays are behind it.
            assert!((x + 2262.5).hypot(z - 903.69) < 4.0 && z > gate.at[2]);
        } else if point == 80 {
            // The Memorial Caverns approach and the last plank beside the road.
            assert!(z > gate.at[2]);
            for pos in [[-898.44, -48.784, 243.78], [-907.52, -48.49, 242.98]] {
                let side = world.handle(&click(gate.guid), 77, pos, BRAWLER, now).unwrap();
                assert!(side.replies.iter().any(|p| p.starts_with(&[41, 0, 107, 0])));
                world.handle(&[26, 0, 42, 0], 77, pos, BRAWLER, now).unwrap();
                assert_eq!(world.take_pending_battle(pos), None);
            }
        }
        let card = world.handle(&click(gate.guid), 77, to.position, BRAWLER, now).unwrap();
        assert!(card.replies.iter().any(|p| p.starts_with(&[41, 0, 114, 0])));
        let fight = world.take_pending_battle(to.position).unwrap();
        let pose = CharacterState { rotation: to.rotation, ..at(to.position) };
        let scene = world.begin(fight, pose, BRAWLER).unwrap().zoning.unwrap();
        assert_eq!(scene.zone_id, zone);
        if point == 85 {
            assert_eq!(scene.position, [234.0, 43.05, 205.0]);
        }
        world.on_zone_ready(BRAWLER, now + 100).unwrap();
        let back = world.exit().unwrap().zoning.unwrap();
        assert_eq!((back.zone_id, back.position, back.rotation), (0, to.position, to.rotation));
    }
}

/// L1245 (A52): Mushroom Cavern's door drew the cave facade (model 2034,
/// `cave_entrance_facade_01_natural.adr`), and the client gave it no target and no press-X prompt,
/// natively, while the same packets with the fence or the invisible cube take X. The world already
/// draws the facade, so a door at one stays the invisible cube.
#[test]
fn no_door_draws_the_cave_facade_the_client_cannot_target() {
    const CAVE_FACADE: i32 = 2034;
    let table = table();
    let facades: Vec<&str> = (table.entrances.iter())
        .filter(|row| row.kind == EntranceKind::Door && row.model_id == CAVE_FACADE)
        .map(|row| row.id.as_str())
        .collect();
    assert!(facades.is_empty(), "doors drawn as the cave facade: {facades:?}");
}
