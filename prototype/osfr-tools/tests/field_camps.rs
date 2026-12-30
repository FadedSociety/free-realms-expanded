//! T892: the Legacy overworld spawns that `npc_spawns_extra.json` drew as friendly NPC actors
//! although they are enemies (Sandscale, Skullz, cultists, crays, widows, ...) fight through the
//! field enemy system: `field_camps.json` takes each body over by `spawn_guid`, so it keeps its
//! place and model, shows a hostile name, can be fought and respawns, and the passive table no
//! longer draws it. T889 owns the tent Hooligans; bosses, Group N enemies without a
//! definition and the Stone Heart battle marker are not routed here.
//!
//! The fight runs through the real 26/8 -> Attack -> 26/10 path (`kill_field_enemy`); a body is
//! friendly exactly when the passive visibility table still knows it (`Gameplay::npc_model`).

#[path = "common/field_camp_centres.rs"]
mod field_camp_centres;
#[path = "common/field_enemy_fixture.rs"]
mod field_enemy_fixture;
#[path = "common/job_playtest.rs"]
mod job_playtest;
#[path = "support/mining_quest_chain.rs"]
mod mining_quest_chain;
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/quest_marker_packets.rs"]
mod quest_marker_packets;
#[path = "support/scratch.rs"]
mod scratch;

use field_camp_centres::VERIFIED_CENTRES;
use field_enemy_fixture::Fixture as EngineFixture;
use npc_quest_chain::{ADVENTURER, CHARACTER, character_at_for, content_dir, read_json};
use osfr_tools::gameplay::Gameplay;
use osfr_tools::startup_world::parse_add_npc;
use quest_marker_packets::spawn_index;
use scratch::Scratch;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    sync::LazyLock,
};

const MINER: i32 = 14;
const BRAWLER: i32 = 43;
/// The 4 m chase hysteresis in the field tick (`encounter/field.rs`).
const CHASE_MARGIN: f32 = 4.0;
/// The top of the starter bands; a player of these levels meets only its own band at the
/// starter camps (T415, `field_camp_separation.rs`).
const STARTER_TOP: u64 = 4;
/// (R) The clearance T415 keeps between a higher band and where a low-level player goes.
const LOW_LEVEL_MARGIN: f32 = 20.0;

static EXTRAS: LazyLock<BTreeMap<u64, Value>> = LazyLock::new(|| {
    read_json(&content_dir().join("npc_spawns_extra.json"))["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["spawn_guid"].as_u64().unwrap(), row.clone()))
        .collect()
});

fn camps() -> Vec<Value> {
    read_json(&content_dir().join("field_camps.json"))["camps"]
        .as_array()
        .unwrap()
        .clone()
}

fn members(camp: &Value) -> impl Iterator<Item = u64> + '_ {
    camp["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|guid| guid.as_u64().unwrap())
}

fn home(guid: u64) -> [f32; 3] {
    serde_json::from_value(EXTRAS[&guid]["position"].clone()).unwrap()
}

/// The named Sandscale Scavengers, Hunters and Magi of Sunstone Valley with the
/// respawn timer of the camp that took them over.
fn sandscale() -> Vec<(u64, [f32; 3], u64)> {
    camps()
        .iter()
        .flat_map(|camp| {
            let respawn_ms = camp["respawn_seconds"].as_u64().unwrap() * 1000;
            members(camp)
                .filter(|guid| {
                    matches!(
                        EXTRAS[guid]["name"].as_str(),
                        Some("Sandscale Scavenger" | "Sandscale Hunter" | "Sandscale Magus")
                    )
                })
                .map(move |guid| (guid, home(guid), respawn_ms))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The shipped content as a Brawler plays it; the fixture owns the content copy.
fn rig() -> (mining_quest_chain::Fixture, Gameplay) {
    let fixture = mining_quest_chain::Fixture::new();
    let game = fixture.game(BRAWLER, &[ADVENTURER, MINER, BRAWLER]);
    (fixture, game)
}

#[test]
fn kaboomers_supply_the_smith_without_a_quest_but_sandscales_do_not() {
    let fixture = mining_quest_chain::Fixture::new();
    let content = content_dir();
    for file in ["field_kill_rewards.json", "loot_tables.json"] {
        fs::copy(content.join(file), fixture.path().join(file)).unwrap();
    }
    fs::copy(
        content.with_file_name("release").join("item-table.json"),
        fixture.path().join("item-table.json"),
    ).unwrap();
    let mut game = fixture.game(BRAWLER, &[ADVENTURER, BRAWLER]);
    let shinies = |game: &Gameplay| -> u32 {
        game.inventory_state().items.iter()
            .filter(|item| item.definition_id == 18173)
            .map(|item| item.count)
            .sum()
    };
    let mut now = 1_000;
    assert_eq!(shinies(&game), 0);
    for (guid, total) in [(100_000_003_888, 0), (100_000_003_936, 1), (100_000_003_937, 2)] {
        let at = game.known_actors(&character_at_for(CHARACTER, 0, home(guid)))
            .into_iter().find(|a| a.guid == guid).unwrap().position;
        assert!(npc_quest_chain::kill_field_enemy(&mut game, at, guid, &mut now));
        assert_eq!(shinies(&game), total, "after defeating {guid}");
    }
}
#[test]
fn the_sandscale_camp_fights_and_respawns() {
    let camp = sandscale();
    assert_eq!(camp.len(), 27 + 18 + 24, "Sunstone Valley's Sandscale camp");
    let (_fixture, mut game) = rig();
    let mut now = 1_000;

    // A Hunter away from the proactive packs still retaliates only after a hit.
    let &(first, at, _) = camp.iter().find(|c| c.0 == 100_000_003_888).unwrap();
    let character = character_at_for(CHARACTER, 0, at);
    let swings = |game: &mut Gameplay, from: u64| -> Vec<u32> {
        (0..30)
            .flat_map(|step| game.tick(&character, from + step * 100).unwrap().replies)
            .flat_map(|packet| job_playtest::hits_from(&[packet], first))
            .filter(|damage| *damage > 0)
            .collect()
    };
    assert!(swings(&mut game, now).is_empty(), "{first} leaves a player in reach alone");
    now += 3_100;
    npc_quest_chain::send(&mut game, &character, &npc_quest_chain::npc_interact(first), now);
    npc_quest_chain::send(&mut game, &character, &npc_quest_chain::npc_select(first, 103), now + 700);
    now += 800;
    assert!(!swings(&mut game, now).is_empty(), "{first} swings back once hit");
    now += 3_100;

    // Every body is fightable, dies, and returns exactly on its camp's timer.
    let away = character_at_for(CHARACTER, 0, [10_000.0, 0.0, 10_000.0]);
    for (guid, _, respawn_ms) in camp {
        // Idle movement continues between kills. Attack the body, not its old home.
        let at = game.known_actors(&away).into_iter().find(|a| a.guid == guid).unwrap().position;
        assert!(
            npc_quest_chain::kill_field_enemy(&mut game, at, guid, &mut now),
            "{guid} dies to basic attacks"
        );
        let killed = now;
        let early = game.tick(&away, killed + respawn_ms - 1_000).unwrap();
        assert!(
            spawn_index(&early.replies, guid).is_none(),
            "{guid} returned early"
        );
        let due = game.tick(&away, killed + respawn_ms + 1_000).unwrap();
        assert!(
            spawn_index(&due.replies, guid).is_some(),
            "{guid} did not respawn"
        );
        now = killed + respawn_ms + 1_000;
    }
}

#[test]
fn sarkins_defense_requires_real_defeats_and_stops_when_the_quest_ends() {
    const WIZARD: i32 = 12;
    const AMBUSHER: u32 = 1_307_643;
    let mut engine = EngineFixture::shipped().load_paying();
    engine.set_player_job(WIZARD, 20);
    let (guid, home) = engine.field_enemy_site(AMBUSHER, None).unwrap();
    let ready = engine.on_zone_ready(WIZARD, 0).unwrap();
    assert!(!field_enemy_fixture::spawned(&ready).contains(&guid));
    let start = engine.set_active_quests(&BTreeSet::from([3_958_643]));
    assert!(field_enemy_fixture::spawned(&start).contains(&guid));
    assert!(start.defeated.is_empty());
    let mut now = 1_000;
    for _ in 0..20 {
        let mut kill = None;
        for _ in 0..16 {
            now += 1_000;
            let hit = engine.attack(guid, home, WIZARD, 0, now).unwrap();
            if !hit.defeated.is_empty() {
                kill = Some(hit);
                break;
            }
        }
        let kill = kill.expect("a live ambusher must be defeatable");
        assert_eq!(kill.defeated, [AMBUSHER as i32]);
        let [paid] = kill.rewards.as_slice() else { panic!("expected one ambusher payout") };
        assert_eq!((paid.coins, paid.job_xp), (0, 15));
        now += 30_000;
        let returned = engine.tick([0.0; 3], WIZARD, now).unwrap();
        assert!(returned.defeated.is_empty(), "a timer cannot grant credit");
        assert!(field_enemy_fixture::spawned(&returned).contains(&guid));
    }
    engine.set_active_quests(&BTreeSet::new());
    assert_eq!(engine.field_level(guid), None);
}

#[test]
fn camp_bodies_are_no_longer_drawn_as_friendly_actors() {
    let camps = camps();
    let guids: Vec<u64> = camps.iter()
        .filter(|c| c["shore_fight"]["passive_outside"] != true)
        .flat_map(members).collect();
    assert!(guids.len() > 300, "the routed census records");

    // Control: without the camp file the same bodies are friendly actors.
    let control = npc_quest_chain::Fixture::new().with_field_enemies(&[]);
    let without = control.game(None);
    for guid in &guids {
        assert!(without.npc_model(*guid).is_some(), "{guid} is drawn today");
    }

    let (_fixture, routed) = rig();
    for guid in &guids {
        assert_eq!(routed.npc_model(*guid), None, "{guid} is still friendly");
    }
}

#[test]
fn every_named_enemy_body_is_routed_unless_it_belongs_elsewhere() {
    // Not routed here: the T889 Archer, bosses (a boss cannot be a field enemy), the
    // census Group N enemies that have no definition yet, and the Stone Heart battle marker.
    let elsewhere = [
        "Hooligan Archer",
        "Hooligan Wolf",
        "Hooligan Bullies!",
        "Alpha Wolf",
        "Surfmonger Arthur",
        "The Pumpkin Prince",
        "Stone Heart's Hideaway",
        // rc-0136: the Snarler den is the Frostfang Snarlers battle's starter (entrances.json).
        "Frostfang Snarler",
        "Evil Postman", // The river-fork body starts Return to Sender.
        // L1193: the Legacy body 4115 is the Thugawug Thug! battle's starter (entrances.json).
        "Thugawug Thug!",
        "Robgoblin Tinkerer",
        "Robgoblin Mechanic",
        "Robgoblin Shinyseeker",
        "Three of Three",
    ];
    // The census's named enemy records this task routes.
    let routed = [
        "Skullz Thug",
        "Skullz Hooligan",
        "Skullz Commander",
        "Sandscale Scavenger",
        "Sandscale Magus",
        "Sandscale Hunter",
        "Sandscale Water Seeker",
        "Cultist Initiate",
        "Fairy Cultist",
        "Monsterous Necrowart",
        "Cray Snapper",
        "Cray Bubbler",
        "Ghost Ninja",
        "King of Low Tide",
        "Ghost Ninja Striker",
        "Ninja Apprentice",
        "Ninja Ambusher",
        "Ninja Deceiver",
        "Jintaka",
        "Floren Leafling",
        "Floren Defender",
        "Bitterleaf",
        "Scavenger Swooper",
        "Lazy Swooper",
        "Nettleseed Pest",
        "Nettleseed Nibbler",
        "Bristlewood Vulture",
        "Bristlewood Arachnid",
        "Stealthy Despoiler",
        "Shady Smuggler",
        "Troll Guard",

        "Brutus the Brute",
        "Snake",
        // Has its definition since the combat quests went on (Ka-Boom or Not To Boom).
        "Robgoblin Kaboomer",
    ];
    let camps = camps();
    let taken: BTreeSet<u64> = camps.iter().flat_map(members).collect();
    let field = read_json(&content_dir().join("field_enemies.json"));
    assert!(!taken.contains(&100_000_004_297), "the party tent is not a bear camp");
    let mut seen = BTreeSet::new();
    for (guid, row) in EXTRAS.iter() {
        let Some(name) = row["name"].as_str() else {
            continue;
        };
        if matches!(name, "Hooligan" | "Skullz Roughrider") {
            let own_row = field["enemies"].as_array().unwrap().iter().any(|r| r["guid"] == *guid);
            assert_ne!(own_row, taken.contains(guid), "{guid} needs exactly one field owner");
        }
        // The cave pack uses 3217; the pair outside uses 73 and has no field role here.
        if name == "Mini Necrowart Zombie" {
            assert_eq!(taken.contains(guid), row["model_id"] == 3217, "Mini {guid}");
        }
        if routed.contains(&name) {
            seen.insert(name);
            // A Shady Smuggler on the boss smuggler's spot is the one named exception.
            let boss_spot = name == "Shady Smuggler" && row["legacy_npc_id"] == 2834;
            assert!(
                taken.contains(guid) || boss_spot,
                "{name} {guid} still stands as a friendly actor"
            );
        }
        if elsewhere.contains(&name) {
            assert!(!taken.contains(guid), "{name} {guid} is not routed here");
        }
    }
    assert_eq!(seen.len(), routed.len(), "every routed name has bodies");
}

#[test]
fn camps_keep_to_their_places_in_the_level_bands() {
    // No camp body above the starter bands stands where a low-level player goes: a starter camp,
    // a difficulty 1-2 battle marker or an opening stage enemy (T415 clearance), and no body is
    // within camp-overlap range of a field actor whose band is more than two levels away.
    let battles = read_json(&content_dir().join("field_battles.json"));
    let encounters = read_json(&content_dir().join("encounters.json"));
    let field = read_json(&content_dir().join("field_enemies.json"));
    let xz = |at: &Value| {
        [
            at[0].as_f64().unwrap() as f32,
            at[2].as_f64().unwrap() as f32,
        ]
    };
    let mut low: Vec<[f32; 2]> = VERIFIED_CENTRES[..12]
        .iter()
        .map(|(_, at)| [at[0], at[2]])
        .collect();
    low.extend(
        battles["battles"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|battle| battle["difficulty"].as_u64().unwrap() <= 2)
            .map(|battle| xz(&battle["spawner"]["position"])),
    );
    low.extend(
        encounters["world_enemies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|enemy| xz(&enemy["position"])),
    );
    let groups = field["spawn_groups"].as_array().unwrap();
    // Each shipped field actor: its level band (its group's, else its own level) and place.
    let existing: Vec<_> = field["enemies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let group = groups
                .iter()
                .find(|g| g["members"].as_array().unwrap().contains(&row["guid"]));
            let level = row["level"].as_u64().unwrap_or(1);
            let [lo, hi] = group.map_or([level, level], |g| {
                [
                    g["level_band"][0].as_u64().unwrap(),
                    g["level_band"][1].as_u64().unwrap(),
                ]
            });
            (lo, hi, xz(&row["position"]), row, group)
        })
        .collect();
    let distance = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let shipped = EngineFixture::shipped().load();
    let camps = camps();
    for camp in &camps {
        let level = camp["level"].as_u64().unwrap();
        let leash = camp["leash_radius"].as_f64().unwrap() as f32;
        let aggro = camp["aggro_range"].as_f64().unwrap() as f32;
        for guid in members(camp) {
            let at = xz(&json!(home(guid)));
            if level > STARTER_TOP {
                let need = leash + aggro + CHASE_MARGIN + LOW_LEVEL_MARGIN;
                for place in &low {
                    assert!(
                        distance(at, *place) >= need,
                        "level {level} body {guid} is {:.1} m from a low-level place",
                        distance(at, *place)
                    );
                }
            }
            for (lo, hi, other, row, group) in &existing {
                if *lo > level + 2 || level > hi + 2 {
                    let need = leash + leash + aggro + CHASE_MARGIN;
                    let horizontal = distance(at, *other);
                    if horizontal >= need { continue; }
                    // Stacked caves overlap in XZ. A gated actor on a different
                    // floor must still be outside actual 3-D pursuit range, even
                    // when the visiting player has unlocked the fight.
                    let from = home(guid);
                    let height = (from[1] - row["position"][1].as_f64().unwrap() as f32).abs();
                    let pursuit = group.and_then(|g| g["leash_radius"].as_f64()).unwrap_or(f64::INFINITY) as f32;
                    let quests = row["quest_ids"].as_array();
                    assert!(quests.is_some_and(|ids| !ids.is_empty()) && height > aggro
                        && horizontal.hypot(height) > pursuit,
                        "level {level} body {guid} is {horizontal:.1} m from band {lo}-{hi} with {height:.1} m height difference");
                    let id = row["guid"].as_u64().unwrap();
                    let mut e = shipped.clone();
                    e.set_player_job(BRAWLER, 20);
                    e.on_zone_ready(BRAWLER, 0).unwrap();
                    let mut live = e.take_shared_fields().unwrap();
                    let active = quests.unwrap().iter().map(|q| q.as_u64().unwrap() as u32).collect();
                    live.set_active_quests(&active, &BTreeSet::new());
                    let mut p = e.field_participant(101, live.position(id).unwrap(), true);
                    p.known_npcs = Some(BTreeSet::from([id]));
                    e.shared_motion(&mut live, std::slice::from_ref(&p), 10_000, 100).unwrap();
                    assert_eq!(live.target(id), Some(101), "the gated enemy must actually engage");
                    p.position = from;
                    let (_, damage) = e.shared_motion(&mut live, &[p], 11_500, 100).unwrap();
                    assert!(damage.is_empty() && live.target(id).is_none(), "chased onto {guid}'s floor");
                }
            }
        }
    }
}

/// A scratch content root holding what `load_field_camps` reads, with the camp file `edit`ed.
fn camp_root(edit: impl FnOnce(&mut Value)) -> Scratch {
    let root = Scratch::new("t892-camps");
    for name in [
        "enemies.json",
        "npc_spawns_extra.json",
        "field_enemies.json",
    ] {
        fs::copy(content_dir().join(name), root.path().join(name)).unwrap();
    }
    let mut camps = read_json(&content_dir().join("field_camps.json"));
    edit(&mut camps);
    fs::write(root.path().join("field_camps.json"), camps.to_string()).unwrap();
    root
}

#[test]
fn a_refused_camp_file_changes_nothing() {
    let refusals: [(&str, fn(&mut Value)); 6] = [
        ("a boss definition", |c| {
            c["camps"][0]["definition"] = json!("alpha_wolf");
        }),
        ("an unknown definition", |c| {
            c["camps"][0]["definition"] = json!("no_such_enemy");
        }),
        ("a body that is not an extras row", |c| {
            c["camps"][0]["members"][0] = json!(1_u64 << 40);
        }),
        ("a guid that a field enemy already holds", |c| {
            c["camps"][0]["members"][0] = json!(100_000_004_154_u64);
        }),
        ("a source with no (R) marker", |c| {
            c["camps"][0]["source"] = json!([{"kind": "reconstructed", "evidence": "a guess"}]);
        }),
        ("a level past the table", |c| {
            c["camps"][0]["level"] = json!(21);
        }),
    ];
    for (what, edit) in refusals {
        let root = camp_root(edit);
        let mut engine = EngineFixture::shipped().load();
        let before = engine.field_guids();
        assert!(
            engine.load_field_camps(root.path()).is_err(),
            "{what} must be refused"
        );
        assert_eq!(engine.field_guids(), before, "{what} changed the engine");
    }
}

#[test]
fn camp_spawns_keep_individual_legacy_headings() {
    let mut engine = EngineFixture::shipped().load();
    engine.load_field_camps(&content_dir()).unwrap();
    let field = engine.take_shared_fields().unwrap();

    // Two Ghost Dwarves in the same camp face different directions.
    let guids = [100_000_001_496, 100_000_001_497];
    let headings = guids.map(|guid| EXTRAS[&guid]["heading"].as_f64().unwrap() as f32);
    assert_ne!(headings[0], headings[1]);
    for (guid, heading) in guids.into_iter().zip(headings) {
        let packets = field.initialization(guid).unwrap();
        let spawn = parse_add_npc(&packets[spawn_index(&packets, guid).unwrap()]).unwrap();
        let (x, z) = heading.sin_cos();
        assert_eq!(spawn.rotation, [x, 0.0, z, 0.0], "body {guid}");
    }
}

#[test]
fn camps_load_once_and_survive_a_field_reload() {
    let root = camp_root(|_| {});
    let mut engine = EngineFixture::shipped().load();
    let field_rows = engine.field_guids().len();
    engine.load_field_camps(root.path()).unwrap();
    let camps = camps();
    let camp_rows: usize = camps.iter().map(|camp| {
        let shore = &camp["shore_fight"];
        let paired = shore.is_object() && shore["passive_outside"] != true;
        members(camp).count() * if paired { 2 } else { 1 }
    }).sum();
    assert_eq!(engine.field_guids().len(), field_rows + camp_rows);
    // Loading the same camps again would stack duplicates: refused.
    assert!(engine.load_field_camps(root.path()).is_err());
    assert_eq!(engine.field_guids().len(), field_rows + camp_rows);
    // The developer reload re-reads the field file and its camps together.
    engine
        .reload_field_enemies(&root.path().join("field_enemies.json"))
        .unwrap();
    assert_eq!(engine.field_guids().len(), field_rows + camp_rows);
}
