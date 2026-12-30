//! Every dungeon guide runs its own script (fix F5, release candidate 0.1.36).
//!
//! The owner's report: the Bixie Hive ended after its first spawn, showed none of the original
//! goals and credited the quests that need it at once. The hive's door ran a one-wave battle
//! written for a clearing (`field_battles.json` row 12370). `scripts/dungeon_fights.py` now maps
//! every guide (`data/content/dungeons/*.json` and its notes page) onto the fight its entrance
//! runs, and each record lists the fight goals it maps to, or says why no script runs.
//!
//! Client facts the goal rows rest on: the card's goal list is read by `008fd770` (key, name,
//! description, flag, reward bundle, four counters, members flag, category) and turned into the
//! panel's records by `00c42870`; 45/1, 45/2 and 45/3 find a record by its key (`009ad510`,
//! `009ad5a0`, `009b6700`); category 4 prefixes "Bonus" (`GetObjectiveCategoryPrefix`
//! `00a872f0`); a total of 1 shows no counter (`ObjectiveStatus_FormatText` `00c42440`).
//! The boss bar is 32/9; the results card 39/47. The gateway walk through the hive door, with
//! Royal Honey counted only when Drone Fauzz falls, is `entrances::the_bixie_hive_door_runs_the_whole_route`.
#[path = "support/terrain.rs"]
mod terrain;
#[path = "support/scratch.rs"]
mod scratch;
#[path = "support/fight_kit.rs"]
mod fight_kit;
#[path = "common/field_battle_fixture.rs"]
mod field_battle_fixture;
#[path = "support/encounter_card.rs"]
mod encounter_card;
#[path = "support/quest_marker_packets.rs"]
mod quest_marker_packets;

use field_battle_fixture::{content_dir, unframe};
use fight_kit::{score_rows, spawned};
use osfr_tools::{
    character_store::CharacterState,
    encounter::{
        EncounterEngine, EncounterPhase, FightFact,
        director::{self, entrances::Table, fight::Fight},
    },
};
use serde_json::Value;
use std::{collections::BTreeMap, fs};

const BRAWLER: i32 = 43;
const HIVE_FIGHT: u32 = 13003;
const HIVE_BATTLE: u32 = 12370;
const MAIN_TEXT: i32 = 16791;
const BONUS_TEXT: i32 = 430337;
const WORKER_THANKS: i32 = 130474;
const QUEEN_LINES: [i32; 5] = [38625, 421146, 38626, 38627, 38629];
const QUEEN_CALL: i32 = 14787;
/// Drone Fauzz in the hive: his own kind, the one Royal Honey's drop follows.
const FAUZZ: u32 = 1_300_319;

fn read(path: &std::path::Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn fights() -> BTreeMap<u32, Fight> {
    let loaded = director::load_dir(&content_dir()).unwrap_or_else(|e| panic!("{e}"));
    loaded.into_iter().map(|f| (f.id, f)).collect()
}

#[test]
fn filmed_five_knockout_encounters_share_the_allowance_across_players() {
    let catalogue = fights();
    for id in [12365, 14007, 14010, 14019, 14021, 14028, 14076, 14081, 14115, 14117] {
        let mut replay = fight_kit::Replay::start(&catalogue[&id], 2);
        for taken in 1..=5 {
            replay.fact(director::Signal::PlayerDown { guid: 1 + taken % 2 });
            assert_eq!(replay.run.knockouts_left(), 5 - taken as u32, "fight {id}");
            assert_eq!(replay.run.outcome(), None, "fight {id}, knockout {taken}");
        }
        replay.knock_out();
        assert_eq!(replay.run.outcome(), Some(false), "fight {id}");
    }
}

/// The roster slot of a named actor, as (guid, spot).
fn actor(fight: &Fight, key: &str) -> (u64, [f32; 3]) {
    let i = (fight.roster.iter().position(|s| s.key == key)).unwrap_or_else(|| panic!("{key}"));
    (fight.guid(Some(i)), fight.roster[i].spot)
}

/// Guids of the guards along the tunnels.
fn guards(fight: &Fight) -> Vec<u64> {
    (0..fight.roster.len())
        .filter(|&i| fight.roster[i].tags.iter().any(|t| t == "guards"))
        .map(|i| fight.guid(Some(i)))
        .collect()
}

/// The card's goal rows (41/114) as (key, category), read the way the client reads the card.
fn goal_rows(card: &[u8]) -> Vec<(i32, i32)> {
    let card = encounter_card::read_card(card);
    assert!(card.goals.iter().all(|g| g.key == g.name && g.name == g.description), "{card:?}");
    card.goals.iter().map(|g| (g.key, g.category)).collect()
}

/// A 15/4 line said by `speaker` with client text `text`.
fn said(replies: &[Vec<u8>], speaker: u64, text: i32) -> bool {
    replies.iter().map(|r| unframe(r)).any(|r| {
        r.len() >= 16
            && r.starts_with(&[15, 0, 4, 0])
            && r[4..12] == speaker.to_le_bytes()
            && r[12..16] == text.to_le_bytes()
    })
}

// A named HUD line also draws a bubble. A second bubble-only packet stacks the text.
fn captions(replies: &[Vec<u8>], speaker: u64, text: i32) -> impl Iterator<Item = bool> + '_ {
    replies.iter().map(|p| unframe(p)).filter(move |p| p.starts_with(&[15, 0, 4, 0])
        && p[4..12] == speaker.to_le_bytes() && p[12..16] == text.to_le_bytes())
        .map(|p| p[18] != 0)
}

/// The 45/<sub> rows of a batch: (key, value).
fn objective(replies: &[Vec<u8>], sub: u8) -> Vec<(i32, i32)> {
    let int = |r: &[u8], at: usize| i32::from_le_bytes(r[at..at + 4].try_into().unwrap());
    (replies.iter().map(|r| unframe(r)))
        .filter(|r| r.len() >= 11 && r.starts_with(&[45, 0, sub]))
        .map(|r| (int(r, 3), int(r, 7)))
        .collect()
}

#[test]
fn dedicated_dungeon_doors_match_direct_arrivals_and_exits() {
    let table = Table::load(&content_dir()).unwrap().unwrap();
    for fight in fights().values().filter(|f| f.kind == director::fight::Kind::Dungeon) {
        let door = table.entrances.iter().find(|e| e.fight == Some(fight.id))
            .unwrap_or_else(|| panic!("no door for {}", fight.id));
        let scene = table.scene(door.scene.as_deref().unwrap()).unwrap();
        assert_eq!(scene.scene, fight.place.arena, "{}", door.id);
        assert_eq!(scene.zone_id, fight.place.zone, "{}", door.id);
        assert_eq!(scene.arrive, fight.place.arrive, "{} arrival", door.id);
        assert_eq!(scene.exit_door, fight.exit_spot(), "{} exit", door.id);
    }
}

#[test]
fn every_dungeon_record_runs_its_fight_or_says_why() {
    let fights = fights();
    let table = Table::load(&content_dir()).unwrap().unwrap();
    let (mut mapped, mut fallback) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(content_dir().join("dungeons")).unwrap() {
        let path = entry.unwrap().path();
        let file = read(&path);
        let record = &file["records"][0]["record"];
        let id = record["id"].as_str().unwrap().to_owned();
        let encounter = &record["encounters"][0];
        let goals = encounter["goals"].as_array().unwrap();
        let note = encounter["source"].as_array().unwrap().last().unwrap()["evidence"]
            .as_str()
            .unwrap();
        if goals.is_empty() {
            assert!(
                note.starts_with("(R) No script runs (scripts/dungeon_fights.py): ") && note.len() > 60,
                "{id} runs nothing and must say why: {note}"
            );
            fallback.push(id);
            continue;
        }

        let fight_id = goals[0]["fight_id"].as_u64().unwrap() as u32;
        let fight = (fights.get(&fight_id)).unwrap_or_else(|| panic!("{id}: no fight {fight_id}"));
        assert!(fight.is_enabled(), "{id}: fight {fight_id} is switched off");
        // The record's entrance runs that fight.
        let door = (table.entrances.iter().find(|e| e.id == id))
            .unwrap_or_else(|| panic!("{id} has no entrance"));
        assert_eq!(door.fight, Some(fight_id), "{id}");
        // The visible main goal includes the boss, alone or as one of several leaders.
        // Scripted intermediate steps (such as escorting the miner) need no extra HUD row.
        let primary = fight.objectives.iter().filter(|o| o.primary && o.text_id > 0);
        assert!(primary.clone().next().is_some(), "{id}: no visible primary goal");
        for visible in fight.objectives.iter().filter(|o| !o.bonus && o.text_id > 0) {
            assert!(goals.iter().any(|g| g["goal"] == visible.id),
                "{id}: missing visible objective {} from guide", visible.id);
        }
        if fight.actors.contains_key("boss") {
            let boss = primary.flat_map(|o| fight.targets(&o.target)).map(|i| &fight.roster[i])
                .find(|actor| actor.key == "boss").unwrap_or_else(|| panic!("{id}: boss not in primary goals"));
            assert!(boss.boss, "{id}: the main target is a boss");
            if boss.wave.is_some() {
                assert!(!boss.start, "{id}: a wave must not duplicate a standing boss");
            }
        }
        for goal in goals {
            assert_eq!(goal["kind"], "fight_goal", "{id}");
            assert_eq!(goal["fight_id"].as_u64(), Some(u64::from(fight_id)), "{id}");
            let name = goal["goal"].as_str().unwrap();
            let row = (fight.objectives.iter().find(|o| o.id == name))
                .unwrap_or_else(|| panic!("{id}: fight {fight_id} has no goal {name}"));
            // A paced fight (`instance_pacing.json`) brings its waves again after its own last
            // one; the record maps the fight as authored, its own waves.
            let cycled = |id: &str| (fight.waves.iter()).any(|o| id.starts_with(&format!("{}_", o.id)));
            let own = (fight.waves.iter().position(|w| cycled(&w.id))).unwrap_or(fight.waves.len());
            let authored = (fight.targets(&row.target).into_iter())
                .filter(|&i| fight.roster[i].wave.is_none_or(|(w, _)| w < own))
                .count();
            // One group arrival, not one goal per surviving captain.
            let size = if row.kind == director::fight::GoalKind::Escort && row.route.is_some() {
                1
            } else { row.count.unwrap_or(authored as u32) };
            assert_eq!(goal["count"].as_u64(), Some(u64::from(size)), "{id} {name}");
        }
        mapped.push(id);
    }
    // Every guide either runs its fight (each checked above) or says why it runs nothing; no
    // totals to keep in step (L1197 mapped thirteen more doors).
    assert!(!mapped.is_empty(), "guides run their fights: {fallback:?}");
}

const HIGHROAD: u32 = 13075;
const WARRIOR: i32 = 32;

fn highroad() -> (EncounterEngine, Fight, u64) {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 10);
    let gate = [-2182.35, -36.54, 141.08];
    let card = engine.handle(&click(100_003_000_067), 77, gate, WARRIOR, 1000).unwrap();
    assert_eq!(goal_rows(&card.replies[0]), [(15241, 0), (130609, 4)]);
    assert_eq!(engine.take_pending_battle(gate), Some(HIGHROAD));
    let zone = engine.begin(HIGHROAD, at(gate), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!((zone.name.as_str(), zone.zone_id), ("sg_highroad_hijinx", 1226));
    assert_eq!(zone.position, [242.4, 46.0, 133.5]);
    let ready = engine.on_zone_ready(WARRIOR, 2000).unwrap();
    assert!(objective(&ready.replies, 1).contains(&(130609, 4)));
    let fight = engine.fight_run().unwrap().definition().clone();
    (engine, fight, 2000)
}

fn warrior_kill(engine: &mut EncounterEngine, guid: u64, now: &mut u64) {
    warrior_kill_packets(engine, guid, now);
}

fn warrior_kill_packets(engine: &mut EncounterEngine, guid: u64, now: &mut u64) -> Vec<Vec<u8>> {
    finishing_blow(engine, guid, WARRIOR, now).replies
}

fn finishing_blow(
    engine: &mut EncounterEngine, guid: u64, job: i32, now: &mut u64,
) -> osfr_tools::encounter::EncounterOutcome {
    for _ in 0..150 {
        *now += 700;
        let (_, pos, _) = engine.standing_enemies().into_iter().find(|e| e.0 == guid)
            .unwrap_or_else(|| panic!("enemy {guid} not standing at {now}"));
        let hit = engine.attack(guid, pos, job, 0, *now).unwrap();
        if hit.kills.iter().any(|k| k.guid == guid) { return hit; }
    }
    panic!("did not defeat {guid}");
}

#[test]
fn bullies_wait_for_approach_and_the_last_bully_can_outlive_the_rowdies() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 10);
    let zone = engine.begin(14021, at([0.; 3]), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "sg_random_encounter_02");
    let mut now = 2000;
    engine.on_zone_ready(WARRIOR, now).unwrap();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (speaker, near) = actor(&fight, "lookout");
    let (last, far) = actor(&fight, "rock_1");
    let enemies = engine.standing_enemies();
    assert!(enemies.iter().any(|e| e.0 == last && e.1 == far));
    for _ in 0..20 {
        now += 250;
        let tick = engine.tick(zone.position, WARRIOR, now).unwrap();
        assert!(!said(&tick.replies, speaker, 141234));
    }
    assert_eq!(engine.player_health().0, engine.player_health().1);
    now += 250;
    let welcome = engine.tick(near, WARRIOR, now).unwrap();
    assert!(said(&welcome.replies, speaker, 141234));
    assert!(said(&welcome.replies, speaker, 141235));
    now += 1000;
    let tick = engine.tick(near, WARRIOR, now).unwrap();
    assert!(!said(&tick.replies, speaker, 141234));
    assert!(engine.standing_enemies().iter().any(|e| e.0 == last && e.1 == far));
    for (guid, _, _) in enemies {
        if guid != last {
            warrior_kill(&mut engine, guid, &mut now);
        }
    }
    assert!(!engine.fight_run().unwrap().exit_is_open());
    warrior_kill(&mut engine, last, &mut now);
    assert!(engine.fight_run().unwrap().exit_is_open());
}

#[test]
fn shared_hooligans_only_attack_the_member_who_approaches() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 10);
    let gate = engine.begin(14021, at([0.; 3]), WARRIOR).unwrap().zoning.unwrap().position;
    engine.on_zone_ready(WARRIOR, 1000).unwrap();
    let near = actor(engine.fight_run().unwrap().definition(), "lookout").1;
    let arena = engine.open_arena(77).unwrap();
    assert!(engine.enter_arena(&arena, 77));
    let mut players = [77, 78].map(|id| engine.arena_participant(id, gate).unwrap());
    let mut taken = 0;
    for now in (1100..=10000).step_by(100) {
        if now == 6000 { players[1].position = near; }
        engine.tick_shared_run(&players, now);
        for (member, damage, _) in engine.tick_arena_enemies(&players, now, 100) {
            if damage > 0 {
                assert!(now >= 6000);
                assert_eq!(member, 78);
                taken += damage;
            }
        }
    }
    assert!(taken > 0);
}

#[test]
fn petty_yetis_wait_for_each_clear_and_the_thirteenth_kill_opens_the_door() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let zone = engine.begin(13035, at([0.; 3]), WARRIOR).unwrap().zoning.unwrap();
    let mut now = 2000;
    let ready = engine.on_zone_ready(WARRIOR, now).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let far = actor(&fight, "far_1");
    // 5BMpDnHeRYg: the quest counts to twelve, the battle shows only a final checkmark.
    assert_eq!(objective(&ready.replies, 1), [(116824, 1)]);
    // Follow the first eight metres of 5BMpDnHeRYg. Only the front trio should close.
    let approach = [126.4, -1.0, 207.7];
    for _ in 0..60 {
        now += 100;
        engine.tick(approach, WARRIOR, now).unwrap();
    }
    let moving = engine.standing_enemies();
    for key in ["front_frosty", "near_frosty", "tree_1", "tree_2", "tree_3", "far_1", "far_2"] {
        let (guid, start) = actor(&fight, key);
        let (_, pos, _) = moving.iter().find(|e| e.0 == guid).unwrap();
        assert_eq!(*pos != start, matches!(key, "front_frosty" | "near_frosty" | "tree_1"), "{key}");
    }
    // The opening group is still fighting after the former 16-second timer.
    now += 14000;
    engine.tick(approach, WARRIOR, now).unwrap();
    let opening = engine.standing_enemies();
    assert_eq!(opening.len(), 7);
    assert!(opening.iter().any(|&(guid, pos, _)| guid == far.0 && pos == far.1));
    let mut replies = Vec::new();
    for (guid, _, _) in opening {
        replies.extend(warrior_kill_packets(&mut engine, guid, &mut now));
    }
    for (wave, line) in [(2, 116840), (3, 91395)] {
        for _ in 0..40 {
            if !engine.standing_enemies().is_empty() { break; }
            now += 100;
            replies.extend(engine.tick(zone.position, WARRIOR, now).unwrap().replies);
        }
        let group = engine.standing_enemies();
        assert_eq!(group.len(), 3, "{wave}");
        let (speaker, _, _) = group.iter().find(|(guid, _, _)| said(&replies, *guid, line))
            .expect("the new Icy Yeti calls out on arrival");
        assert!(fight.roster.iter().enumerate().any(|(i, slot)| {
            fight.guid(Some(i)) == *speaker && slot.definition_id == 1303501
        }));
        assert!(objective(&replies, 2).is_empty());
        replies.clear();
        for (guid, _, _) in group {
            assert!(!engine.fight_run().unwrap().exit_is_open());
            assert!(objective(&replies, 2).is_empty());
            replies.extend(warrior_kill_packets(&mut engine, guid, &mut now));
        }
    }
    assert_eq!(objective(&replies, 2), [(116824, 1)]);
    assert!(engine.fight_run().unwrap().exit_is_open());
    let won = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 500).unwrap();
    assert_eq!(won.win_completed, Some(12310), "credit the Petty Yetis battle");
    assert_eq!(won.rewards.len(), 1);
    let reward = &won.rewards[0];
    assert_eq!(reward.job_xp, 92);
    assert_eq!(reward.coins, 92 + reward.victory_wheel_coins.unwrap());
}

#[test]
fn hooligan_club_packs_are_present_together_and_cages_are_optional() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 10);
    let zone = engine.begin(14017, at([0.; 3]), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!(zone.zone_id, 9600);
    let mut now = 2000;
    let ready = engine.on_zone_ready(WARRIOR, now).unwrap();
    let fight = engine.fight_run().unwrap().definition().clone();
    assert_eq!(objective(&ready.replies, 1).len(), 1);
    let enemies = engine.standing_enemies();
    for key in ["north_01", "path_01", "fire_05"] {
        assert!(enemies.iter().any(|e| e.0 == actor(&fight, key).0), "{key} missing on arrival");
    }
    let (cage, pos) = actor(&fight, "cage_1");
    for _ in 0..2 {
        now += 1000;
        let used = engine.handle(&click(cage), 77, pos, WARRIOR, now).unwrap();
        assert!(used.kills.is_empty() && used.rewards.is_empty());
        assert!(objective(&used.replies, 2).is_empty());
        let run = engine.fight_run().unwrap();
        assert_eq!(run.life(cage), Some(director::Life::Gone));
        assert_eq!(run.life(actor(&fight, "open_1").0), Some(director::Life::Alive));
    }
    for (guid, _, _) in enemies {
        assert!(!engine.fight_run().unwrap().exit_is_open());
        warrior_kill(&mut engine, guid, &mut now);
    }
    assert!(engine.fight_run().unwrap().exit_is_open(), "three cages can be left untouched");
    assert_eq!(engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 500)
        .unwrap().win_completed, Some(14017));
}

#[test]
fn fleetfoot_roof_display_stays_on_the_awning_above_the_clearing() {
    use osfr_tools::terrain::{HeightGrid, Terrain};
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 10);
    let zone = engine.begin(14083, at([0.; 3]), BRAWLER).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "sg_random_encounter_clearing");
    let ready = engine.on_zone_ready(BRAWLER, 2000).unwrap();
    let fight = engine.fight_run().unwrap().definition();
    let (tent, [x, y, z]) = actor(fight, "tent");
    let mut displays = ["niobe_peak", "pink_left", "pink_right", "black_center"]
        .map(|key| actor(fight, key)).into_iter().collect::<BTreeMap<_, _>>();
    let mut grid = HeightGrid::new([x - 8., z - 8.], [x + 8., z + 8.], 1.).unwrap();
    let a = [x - 8., y, z - 8.];
    let b = [x + 8., y, z - 8.];
    let c = [x + 8., y, z + 8.];
    let d = [x - 8., y, z + 8.];
    grid.add_triangle([a, b, c]);
    grid.add_triangle([a, c, d]);
    let dir = scratch::Scratch::new("fleetfoot-awning");
    fs::write(dir.path().join(format!("zone_{}.hgt", zone.zone_id)), grid.to_bytes()).unwrap();
    engine.set_terrain(Some(std::sync::Arc::new(Terrain::load(dir.path()).unwrap())));
    assert!(ready.replies.iter().any(|p| p.starts_with(&[35, 0, 2, 0]) && p[4..12] == tent.to_le_bytes()));
    for now in (2100..=15000).step_by(100) {
        let tick = engine.tick(zone.position, BRAWLER, now).unwrap();
        for npc in tick.replies.iter().filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok()) {
            if let Some(pos) = displays.remove(&npc.actor_id) {
                assert!(pos[1] > y + 3.0, "the roof is above the floor");
                assert_eq!(npc.position[..3], pos, "roof actor snapped through the awning");
            }
        }
    }
    assert!(displays.is_empty(), "missing rooftop actors: {displays:?}");
}

#[test]
fn feisty_floren_wait_for_approach_then_cast_a_green_projectile_before_the_ring() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 10);
    let zone = engine.begin(14082, at([0.; 3]), BRAWLER).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "sg_random_encounter_clearing");
    engine.on_zone_ready(BRAWLER, 2000).unwrap();
    assert_eq!(engine.standing_enemies().len(), 10);
    let mut bolt = None;
    for now in (2100..=18000).step_by(100) {
        let far = now < 7100;
        let at = if far { zone.position } else { [157., 0.27, 144.] };
        let tick = engine.tick(at, BRAWLER, now).unwrap();
        for p in &tick.replies {
            if p.starts_with(&[36, 0, 4, 0]) {
                assert!(!far, "a distant group cast at the entry");
                assert_eq!(p[36..44], 77u64.to_le_bytes());
                assert_eq!(p[56..60], 1111i32.to_le_bytes());
                assert_eq!(p[118..122], 5607i32.to_le_bytes());
                bolt.get_or_insert((now, u64::from_le_bytes(p[4..12].try_into().unwrap())));
            }
            if dome_effect(p, 5670) {
                let (cast, who) = bolt.as_ref().expect("impact without a projectile");
                assert_eq!(p[4..12], who.to_le_bytes());
                assert!((2212..2312).contains(&(now - cast)));
                return;
            }
        }
    }
    panic!("no green impact; first launch {bolt:?}");
}

#[test]
fn sampson_is_the_winged_card_opponent_and_issues_one_ordered_challenge() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 10);
    let table = Table::load(&content_dir()).unwrap().unwrap();
    let npc = table.entrances.iter().find(|e| e.guid == 9_500_000_767).unwrap();
    let card = engine.handle(&click(npc.guid), 77, npc.at, BRAWLER, 1000).unwrap();
    assert_eq!(goal_rows(&card.replies[0]), [(103385, 0)]);
    let battle = engine.take_pending_battle(npc.at).unwrap();
    let zone = engine.begin(battle, at(npc.at), BRAWLER).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "sg_random_encounter_clearing");
    assert_eq!(zone.position, [188., 1.2, 170.]);
    let ready = engine.on_zone_ready(BRAWLER, 2000).unwrap();
    let boss = ready.replies.iter().filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok())
        .find(|s| s.name_string_id == 22804).unwrap();
    assert_eq!((boss.model_id, boss.texture_alias.as_str()), (398, "sanctuary-m-02"));
    assert_eq!(engine.standing_enemies().len(), 1);
    assert!(!said(&ready.replies, boss.actor_id, 103361));
    let mut speech = Vec::new();
    for now in (2100..=7100).step_by(100) {
        let tick = engine.tick([151., 0., 170.], BRAWLER, now).unwrap();
        for text in [103361, 103362] {
            if said(&tick.replies, boss.actor_id, text) {
                speech.push((text, now));
            }
        }
    }
    assert_eq!(speech.iter().map(|s| s.0).collect::<Vec<_>>(), [103361, 103362]);
    assert_eq!(speech[1].1 - speech[0].1, 2000);
    assert!(engine.open_exit().is_none());
}

#[test]
fn bandit_hideout_trainer_releases_three_and_last_big_bandit_counts_after_the_boss() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let gate = [-1698.97, -5.1, -574.39];
    let card = engine.handle(&click(100_003_000_002), 77, gate, WARRIOR, 1000).unwrap();
    assert_eq!(goal_rows(&card.replies[0]), [(6997, 0), (139346, 4)]);
    assert_eq!(engine.take_pending_battle(gate), Some(13002));
    let zone = engine.begin(13002, at(gate), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!(zone.position, [42.05, 19.09, 207.55]);
    engine.on_zone_ready(WARRIOR, 2000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let hogs = [1, 2, 3].map(|i| actor(&fight, &format!("trainer2_hog{i}")).0);
    let pigs = |e: &EncounterEngine| e.standing_enemies().into_iter()
        .filter(|(guid, _, _)| hogs.contains(guid)).count();
    assert_eq!(pigs(&engine), 0);
    let (_, fire) = actor(&fight, "trainer2");
    for t in (2100..=3000).step_by(100) {
        engine.tick(fire, WARRIOR, t).unwrap();
    }
    assert_eq!(pigs(&engine), 3);
    let mut now = 3000;
    warrior_kill(&mut engine, hogs[0], &mut now);
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    for i in 1..=4 {
        warrior_kill(&mut engine, actor(&fight, &format!("big{i}")).0, &mut now);
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, i);
    }
    // 9gfkEIFMV4s 232–240: the fifth Big Bandit outlives Muggenstomp.
    let (boss, home) = actor(&fight, "boss");
    assert_eq!(home, [276.91, 7.68, 107.33]);
    assert!(!engine.fight_run().unwrap().exit_is_open());
    let practice = engine.tick([276.9, 7.7, 88.0], WARRIOR, now + 100).unwrap();
    assert!(said(&practice.replies, boss, 38169));
    assert!(!said(&practice.replies, boss, 38170));
    assert!(practice.replies.iter().any(|p| p.starts_with(&[35, 0, 8, 0])
        && p[4..12] == boss.to_le_bytes() && p[12..16] == 1001_i32.to_le_bytes()));
    let mut challenge = Vec::new();
    for _ in 0..10 {
        now += 200;
        challenge.extend(engine.tick([276.9, 7.7, 99.0], WARRIOR, now).unwrap().replies);
    }
    assert!(said(&challenge, boss, 38170));
    assert!(!said(&challenge, boss, 38169));
    let knockout = warrior_kill_packets(&mut engine, boss, &mut now);
    assert!(!said(&knockout, boss, 38179));
    now += 12_000;
    engine.tick(home, WARRIOR, now).unwrap();
    assert_eq!(engine.fight_run().unwrap().alive("reserves"), 0);
    let run = engine.fight_run().unwrap();
    assert!(run.exit_is_open());
    assert_eq!(run.goal("bonus").unwrap().1, 4);
    warrior_kill(&mut engine, actor(&fight, "big5").0, &mut now);
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 5);
    exit_hideout(&mut engine, &fight, now);
}

fn exit_hideout(engine: &mut EncounterEngine, fight: &Fight, now: u64) {
    let won = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 500).unwrap();
    assert_eq!(won.win_completed, Some(12360), "the Hideout door credits the linked battle");
    assert_eq!(won.rewards.len(), 1);
}

#[test]
fn bandit_hideout_all_camps_show_health_and_only_big_bandits_advance_the_bonus() {
    let (mut engine, fight, mut now) = enter_dungeon(13002);
    let ready = engine.on_zone_ready(WARRIOR, now + 1).unwrap();
    let mut kills = 0;
    let mut bonus = 0;
    // Drive combat at each camp, not a collision walk. The optional west loop
    // returns through the campfire before the bridge to the upper trainers.
    for (guards, others) in [
        (1..=6, &["sentry"][..]),
        (7..=15, &["trainer1", "trainer1_hog1"]),
        (16..=19, &["big1"]),
        (20..=25, &["trainer2", "trainer2_hog1", "trainer2_hog2", "trainer2_hog3"]),
        (32..=39, &["big2"]),
        (40..=41, &["trainer3", "hog1"]),
        (42..=48, &["big3"]),
        (26..=31, &[]),
        (49..=50, &["big4"]),
        (51..=57, &["trainer4"]),
        (58..=60, &["trainer5"]),
        (61..=67, &["big5"]),
    ] {
        let mut releases = Vec::new();
        for key in guards.map(|i| format!("guard{i}")).chain(others.iter().map(|k| k.to_string())) {
            let (guid, spot) = actor(&fight, &key);
            let summoned = key.contains("_hog");
            let npc = enemy_with_health(if summoned { &releases } else { &ready.replies }, guid);
            let big = key.starts_with("big");
            if big {
                assert_eq!(npc.name_string_id, 139345);
            } else if summoned || key == "hog1" {
                assert_eq!(npc.name_string_id, 23196);
            } else if key.starts_with("trainer") {
                assert_eq!(npc.name_string_id, 419765);
                for _ in 0..10 {
                    now += 100;
                    releases.extend(engine.tick(spot, WARRIOR, now).unwrap().replies);
                }
            } else {
                assert!(matches!(npc.name_string_id, 22247 | 440716));
            }
            warrior_kill(&mut engine, guid, &mut now);
            kills += 1;
            bonus += u32::from(big);
            let run = engine.fight_run().unwrap();
            assert_eq!(run.kills, kills, "{key}");
            assert_eq!(run.goal("bonus").unwrap().1, bonus, "{key}");
            assert!(!run.exit_is_open());
        }
    }
    let (boss, _) = actor(&fight, "boss");
    assert_eq!(enemy_with_health(&ready.replies, boss).name_string_id, 7058);
    assert_eq!(engine.standing_enemies().len(), 1);
    warrior_kill(&mut engine, boss, &mut now);
    assert_eq!(engine.fight_run().unwrap().kills, 84);
    exit_hideout(&mut engine, &fight, now);
}

#[test]
fn bandit_hideout_trainer_orders_repeat_without_replacing_a_dead_hog() {
    let (initial, fight, start) = enter_dungeon(13002);
    for key in ["trainer1", "trainer4", "trainer5"] {
        let mut engine = initial.clone();
        let (trainer, pos) = actor(&fight, key);
        let mut now = start + 13_000;
        let idle = engine.tick(fight.place.arrive, WARRIOR, now).unwrap();
        assert!(!said(&idle.replies, trainer, 116202));
        let mut orders = Vec::new();
        let end = now + 14_000;
        while now < end {
            now += 100;
            let tick = engine.tick(pos, WARRIOR, now).unwrap();
            for announced in captions(&tick.replies, trainer, 116202) {
                assert!(!announced);
                orders.push(now);
            }
            if key == "trainer1" && engine.fight_run().unwrap().alive("trainer1_hogs") == 1 {
                assert_eq!(orders.len(), 1);
                warrior_kill(&mut engine, actor(&fight, "trainer1_hog1").0, &mut now);
            }
        }
        assert_eq!(orders.len(), 2, "{key}: {orders:?}");
        assert_eq!(orders[1] - orders[0], 12_000);
        assert_eq!(engine.fight_run().unwrap().alive("brood"), 0);
        warrior_kill(&mut engine, trainer, &mut now);
        let quiet = engine.tick(pos, WARRIOR, now + 13_000).unwrap();
        assert!(!said(&quiet.replies, trainer, 116202));
    }
}

#[test]
fn bandit_hideout_living_boss_calls_two_pairs_that_chase_then_withdraw() {
    let (mut engine, fight, mut now) = enter_dungeon(13002);
    engine.set_player_job(WARRIOR, 3);
    let (boss, camp) = actor(&fight, "boss");
    let reserves = ["reserve1", "reserve2", "reserve3", "reserve4"].map(|k| actor(&fight, k));
    let mut lines = Vec::new();
    let mut called = None;
    let mut swing = now + 700;
    for _ in 0..1200 {
        now += 100;
        let tick = engine.tick(camp, WARRIOR, now).unwrap();
        for packet in &tick.replies {
            let p = unframe(packet);
            if !p.starts_with(&[15, 0, 4, 0]) || p[4..12] != boss.to_le_bytes() { continue; }
            let text = i32::from_le_bytes(p[12..16].try_into().unwrap());
            if matches!(text, 38179 | 38292 | 38293) { lines.push(text); }
            if text == 38179 {
                assert_eq!(&p[18..20], &[1, 1], "red call while Muggenstomp is alive");
                assert!(remaining_health(&engine, boss) > 0);
                // A fast party can finish after the call but before either pair arrives.
                let mut fast = engine.clone();
                fast.set_player_job(WARRIOR, 20);
                let mut finish = now;
                warrior_kill(&mut fast, boss, &mut finish);
                assert!(finish < now + 8000);
                fast.tick(camp, WARRIOR, now + 12_000).unwrap();
                assert_eq!(fast.fight_run().unwrap().alive("reserves"), 0);
                exit_hideout(&mut fast, &fight, now + 12_000);
                called = Some(now);
                swing = now + 12_000;
            }
        }
        if let Some(at) = called {
            let dt = now - at;
            let expected = match dt { 0..8000 => 0, 8000..10000 => 2, _ => 4 };
            assert_eq!(engine.fight_run().unwrap().alive("reserves"), expected, "at +{dt}ms");
            if dt == 8000 || dt == 10000 {
                let first = if dt == 8000 { 0 } else { 2 };
                for &(guid, _) in &reserves[first..first + 2] {
                    assert_eq!(enemy_with_health(&tick.replies, guid).name_string_id, 22247);
                }
            }
            if dt == 12_000 {
                let enemies = engine.standing_enemies();
                for (guid, home) in reserves {
                    let (_, pos, _) = enemies.iter().find(|e| e.0 == guid).unwrap();
                    assert!(pos[0] > home[0] + 5., "{guid} did not approach: {home:?} -> {pos:?}");
                }
            }
        }
        if now < swing { continue; }
        let hit = engine.attack(boss, camp, WARRIOR, 0, now).unwrap();
        if hit.kills.iter().any(|k| k.guid == boss) { break; }
        swing = now + 700;
    }
    assert_eq!(lines, [38179, 38292, 38293]);
    let run = engine.fight_run().unwrap();
    assert!(run.exit_is_open());
    assert_eq!(run.alive("reserves"), 0);
    assert_eq!(run.kills, 1, "withdrawal is not kill credit");
    assert_eq!(run.goal("bonus").unwrap().1, 0);
    assert!(engine.standing_enemies().iter().all(|e| !reserves.iter().any(|r| r.0 == e.0)));
    exit_hideout(&mut engine, &fight, now);
}

#[test]
fn highroad_racks_pay_on_four_not_on_reconnect_or_exit() {
    let (mut engine, fight, mut now) = highroad();
    for n in 1..=4 {
        let (id, pos) = actor(&fight, &format!("rack_{n}"));
        let far = engine.handle(&click(id), 77, fight.place.arrive, WARRIOR, now + 1).unwrap();
        assert!(far.rewards.is_empty() && objective(&far.replies, 2).is_empty());
        now += 1000;
        let hit = engine.handle(&click(id), 77, pos, WARRIOR, now).unwrap();
        assert!(hit.kills.is_empty());
        assert!(objective(&hit.replies, 2).contains(&(130609, n)));
        assert!(hit.replies.iter().any(|p| dome_effect(p, 5386)));
        if n == 4 {
            assert_eq!(hit.rewards.len(), 1);
            assert_eq!(hit.rewards[0].items, [(76324, 1)]);
        } else {
            assert!(hit.rewards.is_empty());
        }
        let again = engine.handle(&click(id), 77, pos, WARRIOR, now + 10).unwrap();
        assert!(again.rewards.is_empty() && objective(&again.replies, 2).is_empty());
    }
    assert!(!engine.fight_run().unwrap().exit_is_open());
    // A full reconnect drops an instanced battle back at its gate. A zone reload
    // inside the session, by contrast, must replay the completed HUD without loot.
    let mut reconnect = EncounterEngine::load(content_dir(), Some(engine.state().clone())).unwrap();
    assert_eq!(reconnect.take_dropped_return().unwrap().position, [-2182.35, -36.54, 141.08]);
    assert!(!reconnect.active());
    let ready = engine.on_zone_ready(WARRIOR, now + 100).unwrap();
    assert!(ready.rewards.is_empty());
    assert!(objective(&ready.replies, 2).contains(&(130609, 4)));
    let (mac, pos) = actor(&fight, "boss");
    now += 1000;
    let camp = engine.tick(pos, WARRIOR, now).unwrap();
    assert!(said(&camp.replies, mac, 38431));
    warrior_kill(&mut engine, mac, &mut now);
    assert!(engine.fight_run().unwrap().exit_is_open());
    let won = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 500).unwrap();
    assert_eq!(won.win_completed, Some(HIGHROAD));
    assert!(won.rewards.iter().all(|r| r.items.len() <= 1 && !r.items.contains(&(76324, 1))));
    assert_eq!(score_rows(&won.replies)["scoreEnemiesDefeated"].0, 1);
    assert_eq!(engine.exit().unwrap().zoning.unwrap().position, [-2182.35, -36.54, 141.08]);
}

#[test]
fn highroad_lower_tent_replaces_its_guard_until_broken_without_rack_credit() {
    let (mut engine, fight, mut now) = highroad();
    engine.toggle_god();
    let (tent, pos) = actor(&fight, "lower_tent");
    let guard = actor(&fight, "tent_guard").0;
    let near = [pos[0] + 6.0, pos[1], pos[2]];
    let alive = |game: &EncounterEngine| game.standing_enemies().iter().any(|e| e.0 == guard);
    now += 500;
    engine.tick(fight.place.arrive, WARRIOR, now).unwrap();
    assert!(!alive(&engine));
    for cycle in 0..3 {
        let mut sprays = 0;
        for _ in 0..24 {
            now += 500;
            let out = engine.tick(near, WARRIOR, now).unwrap();
            sprays += out.replies.iter().filter(|p| dome_effect(p, 16332)).count();
        }
        assert_eq!(sprays, usize::from(cycle < 2));
        assert_eq!(alive(&engine), cycle < 2);
        if cycle == 1 {
            let hit = warrior_kill_packets(&mut engine, tent, &mut now);
            assert!(hit.iter().any(|p| dome_effect(p, 16296)));
            assert!(alive(&engine), "breaking the tent must not kill the live guard");
        }
        if cycle < 2 {
            warrior_kill(&mut engine, guard, &mut now);
        }
    }
    let run = engine.fight_run().unwrap();
    assert_eq!(run.goal("bonus").unwrap().1, 0);
    assert!(!run.exit_is_open());
}

#[test]
fn highroad_chest_waits_for_its_last_guard_and_pays_once() {
    let (mut engine, fight, mut now) = highroad();
    // Follow the camps in the recorded order, moving the synthetic melee position
    // to each actor. This exercises real kills, not pathfinding or visual fidelity.
    for (camp, count) in [("ridge", 4), ("bend", 3), ("boulder", 3), ("tent", 2), ("side", 2), ("hill", 4), ("fork", 3)] {
        if camp == "tent" {
            let (tent, pos) = actor(&fight, "lower_tent");
            let guard = actor(&fight, "tent_guard").0;
            for _ in 0..22 {
                now += 500;
                engine.tick(pos, WARRIOR, now).unwrap();
                if engine.standing_enemies().iter().any(|e| e.0 == guard) {
                    break;
                }
            }
            warrior_kill(&mut engine, tent, &mut now);
            warrior_kill(&mut engine, guard, &mut now);
        }
        for n in 1..=count {
            warrior_kill(&mut engine, actor(&fight, &format!("{camp}_{n}")).0, &mut now);
        }
        if camp == "side" {
            let (collin, at) = actor(&fight, "collin");
            let challenge = engine.tick(at, WARRIOR, now + 1).unwrap();
            assert!(said(&challenge.replies, collin, 38426));
            warrior_kill(&mut engine, collin, &mut now);
        }
        assert!(!engine.fight_run().unwrap().exit_is_open());
    }
    let (chest, pos) = actor(&fight, "chest");
    for n in 1..=5 {
        let blocked = engine.handle(&click(chest), 77, pos, WARRIOR, now + 1).unwrap();
        assert!(said(&blocked.replies, chest, 424596));
        assert!(blocked.rewards.is_empty());
        warrior_kill(&mut engine, actor(&fight, &format!("waterfall_{n}")).0, &mut now);
    }
    let opened = engine.handle(&click(chest), 77, pos, WARRIOR, now + 100).unwrap();
    assert_eq!(opened.rewards.len(), 1);
    assert_eq!(opened.rewards[0].coins, 24);
    assert!(opened.replies.iter().any(|p| dome_effect(p, 5596)));
    let again = engine.handle(&click(chest), 77, pos, WARRIOR, now + 200).unwrap();
    assert!(again.rewards.is_empty());
    assert!(!again.replies.iter().any(|p| dome_effect(p, 5596)));
    assert!(!engine.fight_run().unwrap().exit_is_open());
    let reload = engine.on_zone_ready(WARRIOR, now + 300).unwrap();
    assert!(reload.rewards.is_empty());
    let (mac, camp) = actor(&fight, "boss");
    now += 1000;
    engine.tick(camp, WARRIOR, now).unwrap();
    for pack in ["approach", "camp"] {
        for n in 1..=3 {
            warrior_kill(&mut engine, actor(&fight, &format!("{pack}_{n}")).0, &mut now);
        }
    }
    assert_eq!(engine.standing_enemies().len(), 1);
    warrior_kill(&mut engine, mac, &mut now);
    assert!(engine.fight_run().unwrap().exit_is_open());
    let won = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 500).unwrap();
    assert_eq!(won.win_completed, Some(HIGHROAD));
    assert_eq!(score_rows(&won.replies)["scoreEnemiesDefeated"].0, 36);
    assert!(won.rewards.iter().all(|r| r.items.len() <= 1));
}

#[test]
fn cray_caves_ninja_can_finish_a_missed_guard_after_both_bosses_for_one_soke_piece() {
    let mut game = shipped_engine();
    let ninja = 2;
    game.set_player_job(ninja, 20);
    game.begin(14064, at([0.; 3]), ninja).unwrap();
    game.on_zone_ready(ninja, 2000).unwrap();
    game.toggle_god();
    let fight = game.fight_run().unwrap().definition().clone();
    let guard = actor(&fight, "pass_4").0;
    let mut now = 2000;
    // The Ninja's strike can take out neighboring broodlings too.
    while let Some((guid, _, _)) = game.standing_enemies().into_iter().find(|e| e.1[0] > 282.) {
        finishing_blow(&mut game, guid, ninja, &mut now);
    }
    now += 1000;
    game.tick([251., 78., 374.], ninja, now).unwrap();
    now += 1000;
    game.tick(actor(&fight, "boss").1, ninja, now).unwrap();
    while let Some((guid, _, _)) = game.standing_enemies().into_iter().find(|e| e.0 != guard) {
        let hit = finishing_blow(&mut game, guid, ninja, &mut now);
        assert!(hit.rewards.iter().all(|r| r.items.is_empty()));
    }
    assert!(game.fight_run().unwrap().exit_is_open());
    let hit = finishing_blow(&mut game, guard, ninja, &mut now);
    let gear: Vec<_> = hit.rewards.iter().flat_map(|r| r.items.iter().copied()).collect();
    assert!(matches!(gear.as_slice(), [(76256..=76261, 1)]), "{gear:?}");
    assert!(game.on_zone_ready(ninja, now + 250).unwrap().rewards.is_empty());
}

#[test]
fn cray_caves_shares_the_descent_and_accepts_either_boss_order() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let gate = [-45.18, -31.05, -1172.11];
    let card = engine.handle(&click(100_003_000_009), 77, gate, WARRIOR, 1000).unwrap();
    assert_eq!(goal_rows(&card.replies[0]), [(76459, 0), (76857, 0), (76355, 4), (130277, 0)]);
    let shown = encounter_card::read_card(&card.replies[0]);
    assert_eq!(shown.difficulty, 5);
    assert_eq!(shown.goals[2].counters[2], 1, "no kill fraction on the bonus");
    assert_eq!(engine.take_pending_battle(gate), Some(14064));
    let zone = engine.begin(14064, at(gate), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "ss_cray_caves");
    let ready = engine.on_zone_ready(WARRIOR, 2000).unwrap();
    let opening = objective(&ready.replies, 1);
    assert!(opening.contains(&(76459, 1)) && opening.contains(&(76857, 1)));
    assert!(!opening.contains(&(130277, 1)), "the pit is revealed on the way down");
    assert!(opening.contains(&(76355, 1)));
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (knight, bank) = actor(&fight, "boss");
    let queen = actor(&fight, "oceana").0;
    let lip = [381., 74., 319.];
    let lower = [251., 78., 374.];
    let mut party = engine.clone();
    let arena = party.open_arena(77).unwrap();
    assert!(party.enter_arena(&arena, 77));
    let mut members = [77, 78].map(|guid| party.arena_participant(guid, lip).unwrap());
    members[1].position = lower;
    party.tick_shared_run(&members, 3000);
    assert_eq!(party.fight_run().unwrap().goal("descent").unwrap().1, 1);
    assert!(!party.fight_run().unwrap().exit_is_open());
    let falling = engine.tick([395., 54., 325.], WARRIOR, 3000).unwrap();
    assert!(objective(&falling.replies, 1).contains(&(130277, 1)));
    assert!(falling.replies.iter().any(|p| p.starts_with(&[103, 0]) && p[2..6] == 422893_i32.to_le_bytes()));
    assert_eq!(engine.fight_run().unwrap().goal("descent").unwrap().1, 0);
    engine.tick(lower, WARRIOR, 4000).unwrap();
    assert_eq!(engine.fight_run().unwrap().goal("descent").unwrap().1, 1);
    assert!(!engine.standing_enemies().iter().any(|e| e.0 == knight || e.0 == queen));
    for (key, name, scale) in [
        ("lip_2", 76159, 1.08), ("lip_young_5", 419788, 1.65),
        ("pass_3", 419788, 1.65), ("pass_4", 76159, 1.08),
    ] {
        let npc = enemy_with_health(&ready.replies, actor(&fight, key).0);
        assert_eq!((npc.name_string_id, npc.hide_nameplate, npc.scale), (name, 0, scale), "{key}");
    }
    let wake = engine.tick(bank, WARRIOR, 5000).unwrap();
    let bar = |id: u64, on: bool| [vec![32, 0, 9, 0], id.to_le_bytes().to_vec(), vec![u8::from(on)]].concat();
    for boss in [knight, queen] { assert!(!wake.replies.contains(&bar(boss, true))); }
    // The Flash HUD reads the first registered actor. The second first-hit
    // takes the strip, but an ordinary hit on the first must not steal it back.
    for (first, second) in [(knight, queen), (queen, knight)] {
        let mut member = engine.clone();
        let mut shared = member.open_arena(77).unwrap();
        assert!(member.enter_arena(&shared, 77));
        let bars = |packets: Vec<Vec<u8>>| packets.into_iter()
            .filter(|p| p.starts_with(&[32, 0, 9, 0])).collect::<Vec<_>>();
        let strike = |game: &mut EncounterEngine, id, time| {
            let pos = game.standing_enemies().into_iter().find(|e| e.0 == id).unwrap().1;
            bars(game.attack(id, pos, WARRIOR, 0, time).unwrap().replies)
        };
        assert_eq!(strike(&mut member, first, 6000), [bar(first, true)]);
        assert_eq!(strike(&mut member, second, 7000), [bar(second, true), bar(first, false), bar(first, true)]);
        assert!(strike(&mut member, first, 8000).is_empty());
        member.leave_arena(&mut shared);
        let mut peer = engine.clone();
        assert!(peer.enter_arena(&shared, 78));
        assert_eq!(bars(peer.on_zone_ready(WARRIOR, 9000).unwrap().replies), [bar(second, true), bar(first, true)]);
        let mut time = 9000;
        let last = finishing_blow(&mut peer, second, WARRIOR, &mut time);
        assert!(bars(last.replies).is_empty());
        assert_eq!(bars(peer.on_zone_ready(WARRIOR, time + 1000).unwrap().replies), [bar(first, true)]);
    }
    // Different time to first charge in the solo and party runs. A long
    // engagement at full health must not start the warning loop.
    for (wait, threshold) in [(0, 23), (30_000, 50)] {
        let mut casting = engine.clone();
        let mut now = 5000;
        let full = remaining_health(&casting, queen);
        for _ in 0..wait / 100 {
            now += 100;
            let tick = casting.tick(bank, WARRIOR, now).unwrap();
            assert!(!said(&tick.replies, queen, 431704));
        }
        let mut warnings = Vec::new();
        let mut impacts = Vec::new();
        // Hits run the brain immediately. Collect their packets as well as ticks.
        for i in 0..1500 {
            now += 100;
            if i % 7 == 0 && remaining_health(&casting, queen) * 100 > threshold * full {
                let pos = casting.standing_enemies().into_iter().find(|e| e.0 == queen).unwrap().1;
                let hit = casting.attack(queen, pos, WARRIOR, 0, now).unwrap();
                if i == 0 { assert!(hit.replies.contains(&bar(queen, true))); }
                if said(&hit.replies, queen, 431704) { warnings.push(now); }
            }
            let tick = casting.tick(bank, WARRIOR, now).unwrap();
            if said(&tick.replies, queen, 431704) { warnings.push(now); }
            if tick.replies.iter().any(|p| dome_effect(p, 16300)) { impacts.push(now); }
            if impacts.len() == 2 { break; }
        }
        assert!((1..=threshold * full).contains(&(remaining_health(&casting, queen) * 100)));
        assert_eq!(warnings.len(), 2, "charge times {warnings:?}");
        assert!((16_000..=18_000).contains(&(warnings[1] - warnings[0])));
        assert_eq!(impacts.len(), 2, "water impacts {impacts:?}");
        for (warning, surge) in warnings.into_iter().zip(impacts) {
            assert!((warning + 6000..=warning + 8000).contains(&surge));
        }
    }
    for (first, second, goal, clear) in [(queen, knight, "oceana", false), (knight, queen, "main", true)] {
        let mut run = engine.clone();
        let mut now = 5000;
        if clear {
            for (guid, _, _) in run.standing_enemies() {
                if guid != knight && guid != queen { warrior_kill(&mut run, guid, &mut now); }
            }
        }
        let first_hit = finishing_blow(&mut run, first, WARRIOR, &mut now);
        assert!(first_hit.rewards.iter().all(|r| r.items.is_empty()));
        assert!(!objective(&first_hit.replies, 2).iter().any(|&(id, _)| id == 76355));
        let reload = run.clone().on_zone_ready(WARRIOR, now + 100).unwrap();
        assert!(objective(&reload.replies, 1).contains(&(76355, 1)));
        assert!(objective(&reload.replies, 2).contains(&(76355, 0)));
        assert!(!first_hit.replies.contains(&bar(first, false)));
        assert_eq!(first_hit.replies.iter().filter(|p| p.starts_with(&[35, 0, 3, 0, 1, 0])
            && p[6..14] == first.to_le_bytes() && p[15..19] == 10_000_i32.to_le_bytes()).count(), 1);
        assert_eq!(run.fight_run().unwrap().goal(goal).unwrap().1, 1);
        assert!(!run.fight_run().unwrap().exit_is_open());
        let last = finishing_blow(&mut run, second, WARRIOR, &mut now);
        assert!(!last.replies.contains(&bar(second, false)));
        assert_eq!(objective(&last.replies, 2).contains(&(76355, 1)), clear);
        assert_eq!(objective(&last.replies, 3).iter().any(|&(id, _)| id == 76355), clear);
        let gear: Vec<_> = last.rewards.iter().flat_map(|r| r.items.iter().copied()).collect();
        assert_eq!(gear.len(), usize::from(clear), "award on the last kill, not on Exit");
        if clear {
            assert!(fight.rewards.bonus_by_job[&WARRIOR].contains(&gear[0].0));
            assert_eq!(gear[0].1, 1);
        }
        let state = run.fight_run().unwrap();
        let (_, done, total) = state.goal("bonus").unwrap();
        assert_eq!(done == total, clear);
        assert!(state.exit_is_open());
        assert!(run.on_zone_ready(WARRIOR, now + 250).unwrap().rewards.is_empty());
        let exit = run.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 500).unwrap();
        assert_eq!(exit.win_completed, Some(14064));
        assert!(exit.rewards.iter().all(|r| r.items.len() <= 1), "no second gear roll");
        for boss in [knight, queen] { assert!(exit.replies.contains(&bar(boss, false))); }
    }
}

#[test]
fn haunted_mines_only_hatched_brood_carry_the_contract_tag() {
    // ZAM Hatched Stalkerling 222c381b and Cheap Clients 5011ef2b describe
    // egg hatches, not every spider with the Baby Black Widow model.
    let (base, fight, _) = enter_dungeon(14072);
    let mut spawned = 0;
    for slot in &fight.roster {
        let hatch = slot.tags.iter().any(|t| t.ends_with("_young"));
        assert_eq!(slot.tags.iter().any(|t| t == "hatched"), hatch, "{}", slot.key);
        if hatch {
            assert!(!slot.start);
            assert_eq!(slot.definition_id, 1407202);
            spawned += 1;
        }
    }
    assert!(spawned >= 25);
    for name in ["web_1", "web_2", "web_3", "web_4", "crates_1"] {
        let mut engine = base.clone();
        let mut now = 2000;
        let hatched = name == "crates_1";
        if hatched {
            let (_, at) = actor(&fight, "crates1_egg1");
            for t in [4000, 5200, 5800] {
                engine.tick(at, WARRIOR, t).unwrap();
                now = t;
            }
        }
        let guid = actor(&fight, name).0;
        let blow = finishing_blow(&mut engine, guid, WARRIOR, &mut now);
        let kill = blow.kills.iter().find(|k| k.guid == guid).unwrap();
        assert_eq!((kill.kind, kill.fight), (1407202, Some(14072)));
        assert_eq!(kill.tags.iter().any(|t| t == "hatched"), hatched, "{name}");
    }
}

#[test]
fn haunted_mines_hatch_only_local_clutches_with_a_visible_release() {
    use osfr_tools::encounter::animation;
    let (base, fight, _) = enter_dungeon(14072);
    for (group, young, shelf) in [
        ("crates1", "crates_1", 18.1), ("loft1", "loft_1", 10.4),
        ("bend1", "bend_1", 25.0), ("far_bend1", "far_bend_1", 31.5),
    ] {
        let mut engine = base.clone();
        let (shell, at) = actor(&fight, &format!("{group}_egg1"));
        let (spider, _) = actor(&fight, young);
        let visible = |e: &EncounterEngine, id| e.standing_enemies().iter().any(|p| p.0 == id);
        let stir = animation(shell, 1111, false);
        let other_level = engine.tick([at[0], shelf, at[2]], WARRIOR, 3000).unwrap();
        assert!(!other_level.replies.contains(&stir));
        assert!(visible(&engine, shell) && !visible(&engine, spider));
        assert!(engine.tick(at, WARRIOR, 4000).unwrap().replies.contains(&stir), "{group}");
        let hatch = engine.tick(at, WARRIOR, 5200).unwrap();
        assert!(hatch.replies.contains(&animation(shell, 1112, false)));
        assert!(!visible(&engine, spider));
        let released = engine.tick(at, WARRIOR, 5800).unwrap();
        assert!(!visible(&engine, shell) && visible(&engine, spider));
        let burst = |p: &Vec<u8>| p.starts_with(&[35, 0, 41, 0]) && p[4..12] == spider.to_le_bytes()
            && p[16..20] == 16334_i32.to_le_bytes();
        assert!(released.replies.iter().any(burst));
        assert!(!engine.tick(at, WARRIOR, 8000).unwrap().replies.iter().any(burst));
        assert!(!engine.fight_run().unwrap().exit_is_open());
    }
}

#[test]
fn haunted_mines_miners_speak_at_the_graves_and_flank_the_foreman() {
    let (mut engine, fight, _) = enter_dungeon(14072);
    let grave = engine.tick(actor(&fight, "remains_2").1, WARRIOR, 3000).unwrap();
    for key in ["branch_3", "branch_4"] {
        assert!(said(&grave.replies, actor(&fight, key).0, 71103));
    }
    assert_eq!(engine.fight_run().unwrap().alive("actor:boss"), 0);
    let pit = engine.tick(actor(&fight, "guard_2").1, WARRIOR, 5000).unwrap();
    for key in ["guard_1", "guard_2"] {
        assert!(said(&pit.replies, actor(&fight, key).0, 70922));
    }
}

#[test]
fn haunted_mines_distinguishes_the_upper_web_from_the_route_below_it() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let gate = [-2590.25, -15.13, 1031.75];
    let card = engine.handle(&click(100_003_000_065), 77, gate, WARRIOR, 1000).unwrap();
    assert_eq!(goal_rows(&card.replies[0]), [(18717, 0), (139310, 4)]);
    assert_eq!(engine.take_pending_battle(gate), Some(14072));
    let zone = engine.begin(14072, at(gate), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "sg_haunted_mines_150");
    assert!(zone.position[0] < 35. && zone.position[1] < 12., "start below the rim");
    engine.on_zone_ready(WARRIOR, 2000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (queen, web) = actor(&fight, "queen");
    let (foreman, pit) = actor(&fight, "boss");
    let under = engine.tick([web[0], 19.5, web[2]], WARRIOR, 3000).unwrap();
    assert!(!said(&under.replies, queen, 70792));
    assert!(!engine.standing_enemies().iter().any(|e| e.0 == queen || e.0 == foreman));
    // The upper web is empty even on a direct visit until the Foreman falls.
    assert!(!said(&engine.tick(web, WARRIOR, 4000).unwrap().replies, queen, 70792));
    assert!(!engine.standing_enemies().iter().any(|e| e.0 == queen));
    for detour in [false, true] {
        let mut run = engine.clone();
        let mut now = 5000;
        run.tick(pit, WARRIOR, now).unwrap();
        now += 1600;
        assert!(said(&run.tick(pit, WARRIOR, now).unwrap().replies, foreman, 70922));
        let win = warrior_kill_packets(&mut run, foreman, &mut now);
        assert!(said(&win, queen, 70792));
        assert!(run.standing_enemies().iter().any(|e| e.0 == queen));
        assert_eq!(run.fight_run().unwrap().goal("bonus").unwrap().1, 0);
        assert!(run.fight_run().unwrap().exit_is_open());
        if detour {
            now += 1000;
            assert!(!said(&run.tick(web, WARRIOR, now).unwrap().replies, queen, 70792));
            let hit = finishing_blow(&mut run, queen, WARRIOR, &mut now);
            let gear: Vec<_> = hit.rewards.iter().flat_map(|r| r.items.iter().copied()).collect();
            assert_eq!(gear.len(), 1);
            assert!(fight.rewards.bonus_by_job[&WARRIOR].contains(&gear[0].0));
            assert_eq!(gear[0].1, 1);
        }
        assert_eq!(run.fight_run().unwrap().goal("bonus").unwrap().1, u32::from(detour));
        assert!(!run.standing_enemies().is_empty(), "no mandatory full clear");
        assert!(run.fight_run().unwrap().exit_is_open());
        let door = fight.exit_spot();
        assert!(door[0] > 215. && door[2] > 120., "exit belongs in the pit chamber");
        assert!(run.tick(door, WARRIOR, now + 500).unwrap().win_completed.is_none());
        let exit = run.handle(&click(fight.guid(None)), 77, door, WARRIOR, now + 1000).unwrap();
        assert_eq!(exit.win_completed, Some(14072));
        assert!(exit.rewards.iter().all(|r| r.items.len() <= 1), "no second gear roll");
    }
}

#[test]
fn frostfang_chest_and_giant_bat_are_separate_from_the_teek_reveal() {
    let mut engine = shipped_engine();
    engine.load_power_ups(&content_dir().join("power_ups.json")).unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let gate = [92.82, 66.34, 554.86];
    let card = engine.handle(&click(100_000_033_823), 77, gate, WARRIOR, 1000).unwrap();
    assert_eq!(goal_rows(&card.replies[0]), [(6590, 0), (139544, 4)]);
    assert_eq!(engine.take_pending_battle(gate), Some(14027));
    let zone = engine.begin(14027, at(gate), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "sh_frostfang_cavern");
    assert!(zone.position[0] > 350., "start on the ledge, not inside the bat den");
    let mut now = 2000;
    engine.on_zone_ready(WARRIOR, now).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (teek, here) = actor(&fight, "teek");
    let boss = actor(&fight, "boss").0;
    let (chest, den) = actor(&fight, "chest");
    for (pos, line) in [(zone.position, 36303), (actor(&fight, "wolf_b1").1, 36302)] {
        now += 1000;
        let batch = engine.tick(pos, WARRIOR, now).unwrap();
        let msg = batch.replies.iter().find(|p| said(std::slice::from_ref(p), teek, line)).unwrap();
        assert_eq!(unframe(msg)[18..23], [1, 0, 0, 0, 0], "named white HUD line");
    }
    for detour in [false, true] {
        let mut run = engine.clone();
        let mut t = now;
        if detour {
            let branch = actor(&fight, "bat_1").1;
            t += 500;
            assert!(said(&run.tick(branch, WARRIOR, t).unwrap().replies, teek, 36398));
            let blocked = run.handle(&click(chest), 77, den, WARRIOR, t + 5).unwrap();
            let msg = blocked.replies.iter().find(|p| said(std::slice::from_ref(p), chest, 424597)).unwrap();
            assert_eq!(unframe(msg)[18..23], [1, 3, 0, 0, 0]);
            assert!(blocked.rewards.is_empty());
            for i in 8..=13 { warrior_kill(&mut run, actor(&fight, &format!("bat_{i}")).0, &mut t); }
            let opened = run.handle(&click(chest), 77, den, WARRIOR, t + 10).unwrap();
            assert_eq!(opened.rewards.iter().map(|r| r.coins).sum::<u32>(), 82);
            assert!(run.handle(&click(chest), 77, den, WARRIOR, t + 20).unwrap().rewards.is_empty());
            assert_eq!(run.fight_run().unwrap().goal("bonus").unwrap().1, 0);
            warrior_kill(&mut run, actor(&fight, "giant_bat").0, &mut t);
            assert!(!run.fight_run().unwrap().exit_is_open());
        }
        t += 1000;
        assert!(said(&run.tick([261.67, 80.04, 362.27], WARRIOR, t).unwrap().replies, teek, 36405));
        t += 1000;
        assert!(said(&run.tick(here, WARRIOR, t).unwrap().replies, teek, 36406));
        let mut roar = 0;
        let mut hail = false;
        for dt in (100..=6500).step_by(100) {
            let tick = run.tick(here, WARRIOR, t + dt).unwrap();
            assert!(!said(&tick.replies, teek, 36406));
            if dt < 2800 { assert!(!run.standing_enemies().iter().any(|e| e.0 == boss)); }
            roar += usize::from(said(&tick.replies, boss, 36407));
            hail |= tick.replies.iter().any(|p| dome_effect(p, 5194));
        }
        assert_eq!(roar, 1);
        assert!(hail);
        t += 7000;
        if !detour {
            let mut warned = false;
            for _ in 0..100 {
                t += 700;
                let hit = run.attack(boss, here, WARRIOR, 0, t).unwrap();
                if said(&hit.replies, boss, 430749) {
                    warned = true;
                    break;
                }
                assert!(hit.kills.is_empty(), "boss died before the charge");
            }
            assert!(warned);
            let mut blasts = 0;
            for dt in (100..=5500).step_by(100) {
                let tick = run.tick(here, WARRIOR, t + dt).unwrap();
                assert!(!said(&tick.replies, boss, 430749), "repeated warning");
                for p in tick.replies.iter().filter(|p| dome_effect(p, 16172)) {
                    assert_eq!(p[4..12], boss.to_le_bytes());
                    assert!((4000..=5000).contains(&dt), "nova at {dt} ms");
                    blasts += 1;
                }
            }
            assert_eq!(blasts, 1);
            t += 5500;
        }
        warrior_kill(&mut run, boss, &mut t);
        assert_eq!(run.fight_run().unwrap().goal("bonus").unwrap().1, u32::from(detour));
        assert!(run.fight_run().unwrap().exit_is_open());
        let coins = run.tick(here, WARRIOR, t + 1000).unwrap();
        assert_eq!(coins.rewards.iter().map(|r| r.coins).sum::<u32>(), 440);
        walk_to_prompt(&mut run, &fight, WARRIOR, t + 1000);
        let exit = run.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, t + 1500).unwrap();
        assert_eq!(exit.win_completed, Some(14027));
    }
}

#[test]
fn deep_mines_dynamite_knocks_away_from_taraz_without_crossing_walls_or_drops() {
    use osfr_tools::{obstacles::ZoneObstacles, terrain::Terrain};
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14045, at([0.; 3]), WARRIOR).unwrap();
    engine.on_zone_ready(WARRIOR, 1000).unwrap();
    let (taraz, [x, y, z]) = actor(engine.fight_run().unwrap().definition(), "taraz");
    let here = [x, y, z + 7.];
    for (edge, wall, god, travel) in [(6., false, false, 4.), (2., false, false, 2.),
        (6., true, false, 1.), (6., false, true, 0.)] {
        let mut run = engine.clone();
        if god { run.toggle_god(); }
        let mut faces = Vec::new();
        let mut quad = |y0, z0, y1, z1| {
            let a = [x - 3., y0, z0];
            let b = [x + 3., y0, z0];
            let c = [x + 3., y1, z1];
            let d = [x - 3., y1, z1];
            faces.extend([[a, b, c], [a, c, d]]);
        };
        quad(y, z - 2., y, here[2] + edge);
        if wall { quad(y, here[2] + 1.25, y + 3., here[2] + 1.25); }
        let dir = scratch::Scratch::new("taraz-impact");
        let mesh = ZoneObstacles::from_world_triangles(faces, 8.).unwrap();
        fs::write(dir.path().join("zone_1211.obs"), mesh.to_bytes()).unwrap();
        run.set_terrain(Some(std::sync::Arc::new(Terrain::load(dir.path()).unwrap())));
        let mut fired = None;
        let mut calls = 0;
        let mut launches = 0;
        let mut released = false;
        let idle = osfr_tools::encounter::wire::state(77, 1);
        for now in (1100..=4200).step_by(100) {
            let tick = run.tick(here, WARRIOR, now).unwrap();
            if launches > 0 && tick.replies.contains(&idle) { released = true; }
            for (i, p) in tick.replies.iter().enumerate() {
                if said(std::slice::from_ref(p), taraz, 36972) {
                    assert_eq!(unframe(p)[18..23], [1, 1, 0, 0, 0], "red HUD line with speaker");
                    calls += 1;
                }
                if p.starts_with(&[36, 0, 4, 0]) && p[4..12] == taraz.to_le_bytes() {
                    assert_eq!(p[74..78], [0; 4], "the fuse must not detonate twice");
                    fired.get_or_insert(now);
                }
                if p.starts_with(&[32, 0, 7, 0]) && p[4..12] == taraz.to_le_bytes() {
                    assert_ne!(p[36..40], 5644_i32.to_le_bytes(), "blast must not follow the victim");
                }
                if p.starts_with(&[35, 0, 8, 0]) && p[4..12] == 77_u64.to_le_bytes() {
                    assert_ne!(p[12..16], 1402_i32.to_le_bytes(), "duplicate fall");
                }
                if !p.starts_with(&[35, 0, 4, 0]) { continue; }
                assert!(now >= fired.unwrap() + 750);
                assert_eq!(tick.replies.iter().filter(|q| dome_effect(q, 5644)).count(), 1,
                    "one blast at the start of the fall");
                assert_eq!(p.len(), 52);
                assert_eq!(p[4..12], 77_u64.to_le_bytes());
                assert_eq!(p[12..16], 1402_i32.to_le_bytes());
                let floats = p[16..48].chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap()));
                assert!(floats.eq([x, y, here[2] + travel, 1., 0., 0., -1., 0.]), "{edge} {wall}: {p:?}");
                assert_eq!(p[48..], 0_f32.to_le_bytes());
                assert_eq!(tick.replies[i + 1], osfr_tools::encounter::wire::state(77, 0x201));
                assert!(run.clone().exit().unwrap().replies.contains(&idle));
                assert!(run.clone().receive_arena_damage(u32::MAX, now).replies.contains(&idle));
                launches += 1;
            }
        }
        assert!(fired.is_some());
        assert_eq!(calls, 1);
        assert_eq!(released, !god, "restore normal movement when the fall ends");
        assert_eq!(launches, usize::from(!god), "immune follow-up must not relaunch");
    }
}

#[test]
fn deep_mines_patrol_takes_both_bends_then_engages_on_the_lower_floor() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14045, at([0.; 3]), WARRIOR).unwrap();
    engine.on_zone_ready(WARRIOR, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition();
    let party = ["patrol_west", "guard_26", "patrol_east"].map(|k| actor(fight, k).0);
    let mut now = 1000;
    let mut walk = |target, ticks| {
        for _ in 0..ticks {
            now += 250;
            engine.tick(target, WARRIOR, now).unwrap();
        }
        let enemies = engine.standing_enemies();
        party.map(|id| enemies.iter().find(|e| e.0 == id).unwrap().1)
    };
    // The group keeps moving while the player is out of sight in a different tunnel.
    let away = [47., 12., 179.];
    let bend = walk(away, 52);
    assert!(bend.iter().all(|p| p[0] > 155. && p[1] < 6. && p[2] < 182.), "{bend:?}");
    let taraz = walk(away, 52);
    assert!(taraz.iter().all(|p| p[2] < 136.), "{taraz:?}");
    let cart = walk(away, 128);
    assert!(cart.iter().all(|p| p[0] < 142. && p[2] > 200.), "{cart:?}");
    let returning = walk(away, 64);
    assert!(returning.iter().all(|p| p[0] > 156. && p[2] < 183.), "{returning:?}");
    let player = [163., 4.5, 174.];
    let chase = walk(player, 15);
    assert!(chase.iter().all(|p| (p[0] - player[0]).hypot(p[2] - player[2]) < 4.), "{chase:?}");
}

#[test]
fn trove_den_crew_reach_the_corridor_instead_of_spawning_behind_the_wall() {
    use osfr_tools::{obstacles::ZoneObstacles, terrain::Terrain};

    // Zone 1208 is model-only: include the walkable floor and the bend behind the cart.
    let a = [104., 20.4, 198.];
    let b = [124., 20.4, 198.];
    let c = [124., 20.4, 208.];
    let d = [104., 20.4, 208.];
    let mut faces = vec![[a, b, c], [a, c, d]];
    for ([x, z], [u, v]) in [([105., 202.85], [111.1, 202.85]), ([111.1, 202.85], [117.6, 206.8])] {
        let (a, b, c, d) = ([x, 18., z], [u, 18., v], [u, 27., v], [x, 27., z]);
        faces.extend([[a, b, c], [a, c, d]]);
    }
    let dir = scratch::Scratch::new("trove-den");
    let mesh = ZoneObstacles::from_world_triangles(faces, 8.).unwrap();
    fs::write(dir.path().join("zone_1208.obs"), mesh.to_bytes()).unwrap();
    let mut game = shipped_engine();
    game.set_terrain(Some(std::sync::Arc::new(Terrain::load(dir.path()).unwrap())));
    game.set_player_guid(77);
    game.set_player_job(WARRIOR, 20);
    game.begin(14041, at([0.; 3]), WARRIOR).unwrap();
    game.on_zone_ready(WARRIOR, 1000).unwrap();
    game.toggle_god();

    // Within the cart footprint the client snaps a Wiz-ord onto the roof.
    let fight = game.fight_run().unwrap().definition();
    let (_, cart) = actor(fight, "den_home");
    let guards = ["mage_7", "mage_8", "mage_9", "mage_10"].map(|key| actor(fight, key).0);
    let player = [121., 20.2, 201.5];
    for now in (1100..=13000).step_by(100) {
        game.tick(player, WARRIOR, now).unwrap();
        for (id, pos, _) in game.standing_enemies() {
            if guards.contains(&id) {
                assert!((pos[0] - cart[0]).hypot(pos[2] - cart[2]) > 3., "Wiz-ord on cart: {pos:?}");
            }
        }
    }
    let fight = game.fight_run().unwrap().definition();
    let standing = game.standing_enemies();
    for key in ["den_crew_1", "den_crew_2", "den_crew_3"] {
        let (id, _) = actor(fight, key);
        let (_, pos, _) = standing.iter().find(|e| e.0 == id).expect("crew released");
        assert!((pos[0] - player[0]).hypot(pos[2] - player[2]) < 3., "{key} stranded at {pos:?}");
    }
}

#[test]
fn trove_book_in_either_chamber_pays_once_and_only_the_armored_guard_drops_coins() {
    let mut engine = shipped_engine();
    engine.load_power_ups(&content_dir().join("power_ups.json")).unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let gate = [-537.53, 26.04, 772.46];
    engine.begin(14041, at(gate), WARRIOR).unwrap();
    engine.on_zone_ready(WARRIOR, 2000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    for (first, second) in [("camp_book", "den_book"), ("den_book", "camp_book")] {
        let mut run = engine.clone();
        let (id, pos) = actor(&fight, first);
        let reward = run.handle(&click(id), 77, pos, WARRIOR, 2100).unwrap();
        assert_eq!(reward.rewards.iter().map(|r| r.items.len()).sum::<usize>(), 1);
        let (id, pos) = actor(&fight, second);
        assert!(run.handle(&click(id), 77, pos, WARRIOR, 2400).unwrap().rewards.is_empty());
        assert_eq!(run.fight_run().unwrap().goal("main").unwrap().1, 0);
    }
    let mut now = 2000;
    for (name, coins) in [("bruiser_1", 0), ("armor", 90)] {
        let (guid, pos) = actor(&fight, name);
        warrior_kill(&mut engine, guid, &mut now);
        now += 1000;
        let pickup = engine.tick(pos, WARRIOR, now).unwrap();
        assert_eq!(pickup.rewards.iter().map(|r| r.coins).sum::<u32>(), coins, "{name}");
        now += 1000;
        assert!(engine.tick(pos, WARRIOR, now).unwrap().rewards.iter().all(|r| r.coins == 0));
    }
}

#[test]
fn deep_mines_chest_blocks_the_attacked_player_not_the_party() {
    check_chest(14045, "wizard_chest", 17, None);
}

#[test]
fn deep_mines_counts_both_leaders_but_not_the_apartments_or_optional_pyromancer() {
    let mut engine = shipped_engine();
    engine.load_power_ups(&content_dir().join("power_ups.json")).unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let gate = [489.99, 47.29, 273.66];
    let card = engine.handle(&click(100_003_000_015), 77, gate, WARRIOR, 1000).unwrap();
    assert_eq!(goal_rows(&card.replies[0]), [(6688, 0), (7034, 4)]);
    assert_eq!(engine.take_pending_battle(gate), Some(14045));
    let zone = engine.begin(14045, at(gate), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "sh_deep_mines");
    assert!(zone.position[0] < 0., "start by the lantern, not beside Taraz");
    let ready = engine.on_zone_ready(WARRIOR, 2000).unwrap();
    assert!(objective(&ready.replies, 1).contains(&(6688, 2)));
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let mut now = 2000;
    for (i, slot) in fight.roster.iter().enumerate() {
        let guid = fight.guid(Some(i));
        if slot.key.starts_with("crew_") || slot.key == "boss" {
            assert!(!spawned(&ready.replies).contains(&guid));
            continue;
        }
        let name = match slot.kind.as_str() {
            "robgoblin" | "robgoblin_scout" => 2232,
            "wizard" => 6648,
            "taraz" => 36922,
            "apartment" => 147973,
            "pyromancer" => 430417,
            "miner" | "rock" | "boulder" | "chest" => continue,
            kind => panic!("unexpected Deep Mines actor {kind}"),
        };
        assert_eq!(combat_plate(&ready.replies, guid).name_string_id, name, "{}", slot.key);
    }
    let (cart, pos) = actor(&fight, "apartment_1");
    let mut emitted = false;
    let mut released = Vec::new();
    for _ in 0..30 {
        now += 200;
        let tick = engine.tick(pos, WARRIOR, now).unwrap();
        emitted |= tick.replies.iter().any(|p| dome_effect(p, 16335) && p[4..12] == cart.to_le_bytes());
        for guid in spawned(&tick.replies) {
            if ["crew_1_1", "crew_1_2", "crew_1_3"].iter().any(|key| actor(&fight, key).0 == guid) {
                let npc = combat_plate(&tick.replies, guid);
                assert_eq!(npc.name_string_id, 2232);
                released.push(npc.model_id);
            }
        }
    }
    assert!(emitted);
    assert_eq!(released, [4, 190], "regular and scout emerge from the cart");
    assert!(warrior_kill_packets(&mut engine, cart, &mut now).iter().any(|p| dome_effect(p, 16317)));
    let collect = |engine: &mut EncounterEngine, name: &str, now: &mut u64| {
        let guid = actor(&fight, name).0;
        let pos = engine.standing_enemies().into_iter().find(|e| e.0 == guid).unwrap().1;
        warrior_kill(engine, guid, now);
        *now += 1000;
        let pickup = engine.tick(pos, WARRIOR, *now).unwrap();
        let coins = pickup.rewards.iter().map(|r| r.coins).sum::<u32>();
        assert_eq!(coins, 17, "{name}");
        coins
    };
    let mut purse = 0;
    for name in ["wizard_1", "wizard_2", "wizard_3", "wizard_4", "taraz"] {
        purse += collect(&mut engine, name, &mut now);
    }
    let run = engine.fight_run().unwrap();
    assert_eq!(run.goal("main").unwrap().1, 1);
    assert!(!run.exit_is_open());
    let (miner, mut here) = actor(&fight, "miner");
    let (core, _) = actor(&fight, "rock_core");
    let (wall, _) = actor(&fight, "cave_in");
    let boss = actor(&fight, "boss").0;
    for prop in [wall, core, actor(&fight, "rock_left").0, actor(&fight, "rock_right").0] {
        let packet = ready.replies.iter().find(|p| p.starts_with(&[35, 0, 2, 0])
            && p[4..12] == prop.to_le_bytes()).unwrap();
        let rock = osfr_tools::startup_world::parse_add_npc(packet).unwrap();
        assert_eq!((rock.hide_nameplate, rock.unknown_flag_41), (1, 0));
    }
    assert!(!spawned(&ready.replies).contains(&miner));
    let moving = |p: &[u8]| p.starts_with(&[125, 0]) && p[2..10] == miner.to_le_bytes();
    let reminder = |batch: &[Vec<u8>]| batch.iter().map(|p| unframe(p)).filter(|p| {
        p.starts_with(&[103, 0]) && p[2..6] == 419886_i32.to_le_bytes()
    }).count();
    let bubble = |batch: &[Vec<u8>], text| batch.iter().any(|p| {
        said(std::slice::from_ref(p), miner, text) && unframe(p)[18] == 0
    });
    let mut prompts = Vec::new();
    let mut dialogue = Vec::new();
    for _ in 0..55 {
        now += 200;
        let batch = engine.tick(gate, WARRIOR, now).unwrap().replies;
        assert!(!batch.iter().any(|p| moving(p)), "do not run ahead of an absent party");
        prompts.extend(std::iter::repeat_n(now, reminder(&batch)));
        for text in [37130, 37133] {
            if said(&batch, miner, text) { dialogue.push(text); }
        }
    }
    assert_eq!(dialogue, [37130, 37133]);
    let mut path = vec![here];
    for n in 0..275 {
        now += 200;
        let batch = engine.tick(here, WARRIOR, now).unwrap().replies;
        for p in batch.iter().filter(|p| moving(p)) {
            let coord = |a| f32::from_le_bytes(p[a..a+4].try_into().unwrap());
            let next = [coord(10), coord(14), coord(18)];
            assert!((next[0] - here[0]).hypot(next[2] - here[2]) <= 1.4);
            path.push(next);
            here = next;
            if path.len() == 2 {
                let scene = engine.clone().on_zone_ready(WARRIOR, now).unwrap();
                assert_eq!(redrawn_walker(&scene.replies, miner, 3), here);
            }
        }
        if n == 75 {
            let run = engine.fight_run().unwrap();
            let saved = serde_json::from_slice(&serde_json::to_vec(&run.save()).unwrap()).unwrap();
            let restored = director::Run::restore(&fight, &saved, now).unwrap();
            assert_eq!(serde_json::to_value(restored.save()).unwrap()["spots"],
                serde_json::to_value(&saved).unwrap()["spots"]);
            let reload = engine.clone().on_zone_ready(WARRIOR, now + 1).unwrap();
            let spawn = reload.replies.iter().find(|p| p.starts_with(&[35, 0, 2, 0])
                && p[4..12] == miner.to_le_bytes()).unwrap();
            let npc = osfr_tools::startup_world::parse_add_npc(spawn).unwrap();
            assert_eq!(npc.tint_alias, "01-blue", "rejoining must preserve the miner’s blue shirt");
            assert_eq!(npc.position[..3], here, "rejoining must not rewind to Taraz");
        }
        prompts.extend(std::iter::repeat_n(now, reminder(&batch)));
        if said(&batch, miner, 37171) {
            assert!(bubble(&batch, 37171), "the miner speaks over the follow notice");
            break;
        }
    }
    assert_eq!(prompts.len(), 5, "keep the instruction visible during the walk");
    assert!(prompts.windows(2).all(|pair| pair[1] - pair[0] == 10_000));
    assert!(path.iter().any(|p| p[2] > 200.), "take the loop past the patrol");
    assert!((here[0] - 73.66).hypot(here[2] - 116.31) < 0.1);
    assert_eq!(engine.fight_run().unwrap().goal("escort").unwrap().1, 1);
    assert!(!engine.standing_enemies().iter().any(|e| e.0 == boss));
    let mut thrown = None;
    let mut dust = None;
    let mut departed = false;
    for _ in 0..45 {
        now += 200;
        let batch = engine.tick(here, WARRIOR, now).unwrap().replies;
        for p in &batch {
            if p.starts_with(&[36, 0, 4, 0]) && p[4..12] == miner.to_le_bytes() {
                assert_eq!(p[36..44], wall.to_le_bytes());
                assert_eq!(p[56..60], 1101_i32.to_le_bytes());
                assert_eq!(p[118..122], 15491_i32.to_le_bytes());
                assert_eq!(p[74..78], 5361_i32.to_le_bytes());
                assert!(thrown.replace(now).is_none());
            }
            assert!(!dome_effect(p, 5361), "the projectile already supplies the fireball");
            if p.starts_with(&[35, 0, 41, 0]) && p[4..12] == wall.to_le_bytes()
                && p[16..20] == 5388_i32.to_le_bytes()
            {
                assert!(departed);
                assert!(dust.replace(now).is_none());
                // The cloud builds for about 200 ms before the first visible dust.
                assert!((2100..=2300).contains(&(now - thrown.unwrap())));
            }
        }
        assert_eq!(reminder(&batch), 0, "stop renewing the notice at the cave-in");
        departed |= bubble(&batch, 37174);
        if dust.is_none() { assert!(!engine.standing_enemies().iter().any(|e| e.0 == boss)); }
        if dust == Some(now - 1000) {
            let visible = spawned(&engine.clone().on_zone_ready(WARRIOR, now + 1).unwrap().replies);
            assert!(!visible.contains(&core), "the tunnel opens inside the cloud");
            assert!(visible.contains(&wall), "do not cut off the rock’s smoke emitter");
        }
    }
    assert!(dust.is_some());
    let after = engine.clone().on_zone_ready(WARRIOR, now + 1).unwrap();
    let visible = spawned(&after.replies);
    assert!(!visible.contains(&core) && !visible.contains(&wall) && !visible.contains(&miner));
    assert!(engine.standing_enemies().iter().any(|e| e.0 == boss));
    assert_eq!(combat_plate(&after.replies, boss).name_string_id, 6472);
    purse += collect(&mut engine, "wizard_5", &mut now);
    let (chest, shelf) = actor(&fight, "wizard_chest");
    for expected in [17, 0] {
        now += 100;
        let open = engine.handle(&click(chest), 77, shelf, WARRIOR, now).unwrap();
        let coins = open.rewards.iter().map(|r| r.coins).sum::<u32>();
        assert_eq!(coins, expected);
        purse += coins;
    }
    assert_eq!(purse, 119);
    let mut duel = engine.clone();
    let spot = actor(&fight, "boss").1;
    let mut burps = Vec::new();
    for dt in (100..=16_000).step_by(100) {
        let tick = duel.tick(spot, WARRIOR, now + dt).unwrap();
        if said(&tick.replies, boss, 36976) { burps.push(dt); }
    }
    assert_eq!(burps.len(), 2, "{burps:?}");
    assert_eq!(burps[1] - burps[0], 12_000);
    let health = |e: &EncounterEngine| e.state().active.as_ref().unwrap().enemies.iter()
        .find(|e| e.guid == boss).unwrap().health;
    let full = health(&duel);
    let mut retorts = 0;
    for dt in (16_700..=121_000).step_by(700) {
        let before = health(&duel);
        let attack = duel.attack(boss, spot, WARRIOR, 0, now + dt).unwrap();
        if attack.kills.iter().any(|k| k.guid == boss) { break; }
        let spoke = said(&attack.replies, boss, 4845);
        assert_eq!(spoke, before * 2 >= full && health(&duel) * 2 < full);
        retorts += usize::from(spoke);
    }
    assert_eq!(retorts, 1);
    for detour in [false, true] {
        let mut route = engine.clone();
        let mut time = now;
        if detour {
            warrior_kill(&mut route, actor(&fight, "pyromancer").0, &mut time);
            assert!(!route.fight_run().unwrap().exit_is_open());
        }
        warrior_kill(&mut route, actor(&fight, "boss").0, &mut time);
        let run = route.fight_run().unwrap();
        assert_eq!(run.goal("bonus").unwrap().1, u32::from(detour));
        assert_eq!(run.goal("main").unwrap().1, 2);
        assert!(run.exit_is_open());
        let door = fight.exit_spot();
        assert!(door[2] < 10., "exit in Tuga's room");
        let exit = route.handle(&click(fight.guid(None)), 77, door, WARRIOR, time + 750).unwrap();
        assert_eq!(exit.win_completed, Some(14045));
    }
}

fn bat_cave() -> (EncounterEngine, Fight, u64) {
    let mut engine = shipped_engine();
    engine.load_power_ups(&content_dir().join("power_ups.json")).unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let gate = [496.57, 47.07, 357.1];
    let card = engine.handle(&click(100_003_000_047), 77, gate, WARRIOR, 1000).unwrap();
    assert_eq!(goal_rows(&card.replies[0]), [(6467, 0), (6611, 4)]);
    assert_eq!(engine.take_pending_battle(gate), Some(14044));
    let zone = engine.begin(14044, at(gate), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "sh_bat_cave");
    assert!(zone.position[0] < 430. && zone.position[1] > 90., "above the slope, not at the first web");
    let ready = engine.on_zone_ready(WARRIOR, 2000).unwrap();
    assert!(objective(&ready.replies, 1).contains(&(6611, 3)));
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    for (guid, _, _) in engine.standing_enemies() {
        let npc = combat_plate(&ready.replies, guid);
        assert_eq!(npc.name_scale, engine.wire_data().enemy_name_scale, "{guid}");
    }
    (engine, fight, 2000)
}

#[test]
fn bat_cave_damaged_boss_keeps_its_name_and_current_health_on_redraw() {
    let (mut engine, fight, now) = bat_cave();
    let (boss, pos) = actor(&fight, "boss");
    let hit = engine.attack(boss, pos, WARRIOR, 0, now + 700).unwrap();
    let bar = |p: &&Vec<u8>| p.starts_with(&[35, 0, 5, 0]) && p[4..12] == boss.to_le_bytes();
    let update = hit.replies.iter().rev().find(bar).expect("Echolyss health after targeting and damage");
    let maximum = u32::from_le_bytes(update[16..20].try_into().unwrap());
    let left = u32::from_le_bytes(update[20..24].try_into().unwrap());
    assert!((1..maximum).contains(&left));
    let redraw = engine.on_zone_ready(WARRIOR, now + 701).unwrap();
    let mut packets = redraw.replies.iter();
    let spawn = packets.find(|p| p.starts_with(&[35, 0, 2, 0]) && p[4..12] == boss.to_le_bytes()).unwrap();
    let npc = osfr_tools::startup_world::parse_add_npc(spawn).unwrap();
    assert_eq!((npc.name_string_id, npc.hide_nameplate, npc.unknown_flag_41), (6449, 0, 1));
    assert_eq!(npc.name_scale, engine.wire_data().enemy_name_scale);
    assert_eq!(packets.find(bar).unwrap()[12..24], update[12..24]);
}

#[test]
fn bat_cave_elders_pay_on_three_but_two_do_not_block_the_exit() {
    let (mut engine, fight, mut now) = bat_cave();
    let (boss, _) = actor(&fight, "boss");
    let door = fight.exit_spot();
    let mut bonus = 0;
    for name in ["calren", "elder_1", "elder_3", "elder_2"] {
        let (guid, pos) = actor(&fight, name);
        let mut items = Vec::new();
        let mut killed = false;
        for _ in 0..40 {
            now += 700;
            let hit = engine.attack(guid, pos, WARRIOR, 0, now).unwrap();
            items.extend(hit.rewards.into_iter().flat_map(|r| r.items));
            if hit.kills.iter().any(|k| k.guid == guid) { killed = true; break; }
        }
        assert!(killed, "{name}");
        if name != "calren" { bonus += 1; }
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, bonus);
        if bonus == 3 {
            assert_eq!(items.len(), 1);
            assert!(fight.rewards.bonus_by_job[&WARRIOR].contains(&items[0].0));
        } else {
            assert!(items.is_empty());
        }
        now += 1000;
        let pickup = engine.tick(pos, WARRIOR, now).unwrap();
        assert_eq!(pickup.rewards.iter().map(|r| r.coins).sum::<u32>(), 21);
        now += 500;
        assert!(engine.tick(pos, WARRIOR, now).unwrap().rewards.is_empty());
        if bonus < 2 { continue; }
        assert!(!engine.fight_run().unwrap().exit_is_open());
        let mut route = engine.clone();
        let mut time = now;
        warrior_kill(&mut route, boss, &mut time);
        assert!(route.fight_run().unwrap().exit_is_open());
        assert!(route.on_zone_ready(WARRIOR, time + 250).unwrap().rewards.is_empty());
        assert_eq!(route.fight_run().unwrap().goal("bonus").unwrap().1, bonus);
        assert_eq!(route.tick(door, WARRIOR, time + 500).unwrap().win_completed, None);
        let end = route.handle(&click(fight.guid(None)), 77, door, WARRIOR, time + 750).unwrap();
        assert_eq!(end.win_completed, Some(14044));
        assert!(end.rewards.iter().all(|r| r.items.len() <= 1), "no second clothing roll");
    }
}

#[test]
fn bat_cave_call_opens_two_tunnels_before_defeat_and_does_not_replay() {
    let (mut engine, fight, start) = bat_cave();
    let (boss, [x, y, z]) = actor(&fight, "boss");
    let at = [x + 11., y, z];
    let mut call = None;
    let mut rings = None;
    let mut stopped = None;
    let mut holes = Vec::new();
    let mut adds = Vec::new();
    for delta in (100..=10000).step_by(100) {
        let tick = engine.tick(at, WARRIOR, start + delta).unwrap();
        for p in &tick.replies {
            if p.starts_with(&[103, 0]) && p[2..6] == 422697_i32.to_le_bytes() {
                assert_eq!(call.replace(delta), None);
            }
            if p.starts_with(&[35, 0, 41, 0]) && p[4..12] == boss.to_le_bytes()
                && p[16..20] == 5027_i32.to_le_bytes()
            {
                assert!(rings.replace(p[4..16].to_vec()).is_none());
                let mut early = engine.clone();
                let mut time = start + delta;
                early.set_consumable_buff(1000, 0, time + 5000);
                let death = warrior_kill_packets(&mut early, boss, &mut time);
                assert!(death.iter().any(|q| q.starts_with(&[35, 0, 42, 0]) && q[4..16] == p[4..16]));
                for _ in 0..30 {
                    time += 250;
                    let out = early.tick(at, WARRIOR, time).unwrap();
                    assert!(!out.replies.iter().any(|q| q.starts_with(&[35, 0, 2, 0])
                        && ["west_tunnel", "east_tunnel", "west_screechling", "east_screechling"]
                            .iter().any(|k| q[4..12] == actor(&fight, k).0.to_le_bytes())));
                }
            }
            if p.starts_with(&[35, 0, 42, 0]) && rings.as_deref() == Some(&p[4..16]) {
                stopped = Some(delta);
            }
            if !p.starts_with(&[35, 0, 2, 0]) { continue; }
            let guid = u64::from_le_bytes(p[4..12].try_into().unwrap());
            for side in ["west", "east"] {
                if guid == actor(&fight, &format!("{side}_tunnel")).0 {
                    let tunnel = osfr_tools::startup_world::parse_add_npc(p).unwrap();
                    assert_eq!((tunnel.disposition, tunnel.unknown_flag_41), (1, 0));
                    holes.push(delta);
                }
                if guid == actor(&fight, &format!("{side}_screechling")).0 {
                    let add = combat_plate(&tick.replies, guid);
                    assert_eq!(add.name_string_id, 422701);
                    assert_eq!(add.name_scale, engine.wire_data().enemy_name_scale);
                    adds.push(delta);
                }
            }
        }
    }
    let shout = call.unwrap();
    assert_eq!((holes.len(), adds.len()), (2, 2));
    assert!(shout < holes[0] && holes[1] < adds[0] && adds[1] <= stopped.unwrap());
    assert!(!engine.fight_run().unwrap().exit_is_open());
    let mut now = start + 10000;
    warrior_kill(&mut engine, boss, &mut now);
    assert!(engine.fight_run().unwrap().exit_is_open());
    let (west, _) = actor(&fight, "west_screechling");
    assert!(engine.standing_enemies().iter().any(|e| e.0 == west));
}

#[test]
fn bat_cave_breaking_a_web_stops_its_brood_without_elder_credit() {
    let (base, fight, start) = bat_cave();
    for i in 1..=3 {
        let (web, pos) = actor(&fight, &format!("web_{i}"));
        let mut engine = base.clone();
        let mut now = start;
        let mut releases = 0;
        for _ in 0..15 {
            now += 200;
            let out = engine.tick(pos, WARRIOR, now).unwrap();
            let sprays = out.replies.iter().filter(|p| dome_effect(p, 16334) && p[4..12] == web.to_le_bytes()).count();
            if sprays > 0 {
                let spawned = spawned(&out.replies);
                let brood = (1..=4).map(|n| actor(&fight, &format!("web_{i}_bat_{n}")).0)
                    .find(|guid| spawned.contains(guid)).expect("web released a Shrieker");
                assert_eq!(combat_plate(&out.replies, brood).name_string_id, 6452);
                releases += sprays;
            }
        }
        assert_eq!(releases, 1);
        let death = warrior_kill_packets(&mut engine, web, &mut now);
        assert!(death.iter().any(|p| dome_effect(p, 16322)));
        for _ in 0..40 {
            now += 250;
            let out = engine.tick(pos, WARRIOR, now).unwrap();
            assert!(!out.replies.iter().any(|p| dome_effect(p, 16334) && p[4..12] == web.to_le_bytes()));
        }
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    }
}

fn enter_dungeon(id: u32) -> (EncounterEngine, Fight, u64) {
    let mut engine = shipped_engine();
    engine.load_power_ups(&content_dir().join("power_ups.json")).unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let table = Table::load(&content_dir()).unwrap().unwrap();
    let door = table.entrances.iter().find(|e| e.fight == Some(id)).unwrap();
    let scene = table.scene(door.scene.as_deref().unwrap()).unwrap();
    engine.handle(&click(door.guid), 77, door.at, WARRIOR, 1000).unwrap();
    assert_eq!(engine.take_pending_battle(door.at), Some(id));
    let zone = engine.begin(id, at(door.at), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!(zone.zone_id, scene.zone_id);
    assert_eq!(zone.position, scene.arrive, "gate and direct entry disagree for {id}");
    engine.on_zone_ready(WARRIOR, 2000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    assert_eq!(fight.exit_spot(), scene.exit_door);
    (engine, fight, 2000)
}

fn walk_to_prompt(engine: &mut EncounterEngine, fight: &Fight, job: i32, now: u64) {
    assert!(engine.fight_run().unwrap().exit_is_open());
    engine.tick(fight.place.arrive, job, now + 100).unwrap();
    let approach = engine.tick(fight.exit_spot(), job, now + 300).unwrap();
    assert_eq!(approach.win_completed, None, "fight {}: walking to Exit must not claim the win", fight.id);
    assert!(engine.fight_run().unwrap().exit_is_open());
}

fn take_dungeon_exit(engine: &mut EncounterEngine, fight: &Fight, now: u64) {
    assert!(engine.fight_run().unwrap().exit_is_open());
    let won = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 500).unwrap();
    assert_eq!(won.win_completed, Some(fight.id));
}

fn remaining_health(engine: &EncounterEngine, guid: u64) -> u32 {
    engine.state().active.as_ref().unwrap().enemies.iter().find(|e| e.guid == guid).unwrap().health
}

#[test]
fn pondblasters_both_bridges_count_twenty_eight_but_rock_head_also_blocks_the_exit() {
    let mut engine = shipped_engine();
    engine.load_behaviours(&content_dir().join("behaviours.json")).unwrap();
    engine.prepare_fights().unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 20);
    engine.begin(14010, at([0.; 3]), BRAWLER).unwrap();
    let ready = engine.on_zone_ready(BRAWLER, 1000).unwrap();
    assert_eq!(objective(&ready.replies, 1), [(95068, 1)], "the filmed goal is a checkmark, not 0/29");
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let zone = engine.zone().unwrap();
    assert_eq!(zone.name, "sg_random_encounter_creek");
    assert!((zone.position[0] - 163.).hypot(zone.position[2] - 163.) < 3.);
    let rock = actor(&fight, "rock_head").0;
    let opener = engine.tick(zone.position, BRAWLER, 2100).unwrap();
    assert!(opener.replies.iter().any(|p| {
        let p = unframe(p);
        p.starts_with(&[103, 0]) && p[2..6] == 100570_i32.to_le_bytes() && p[10..14] == [0; 4]
    }), "red fishing call");
    let mut now = 2100;
    let mut count = 0;
    for (pack, total) in [("near", 6), ("bank", 12), ("ridge", 20), ("far", 28), ("rock_head", 28)] {
        for (slot, row) in fight.roster.iter().enumerate().filter(|(_, row)| {
            row.key == pack || row.tags.iter().any(|tag| tag == pack)
        }) {
            let target = fight.guid(Some(slot));
            let mut killed = false;
            for _ in 0..80 {
                let (_, pos, _) = engine.standing_enemies().into_iter().find(|e| e.0 == target).unwrap();
                now += 750;
                let hit = engine.attack(target, pos, BRAWLER, 0, now).unwrap();
                let tick = engine.tick(pos, BRAWLER, now + 250).unwrap();
                if let Some(k) = hit.kills.iter().chain(&tick.kills).find(|k| k.guid == target) {
                    assert_eq!(k.fight, Some(14010));
                    if target == rock {
                        assert_ne!(k.kind, 1294);
                    } else {
                        assert_eq!(k.kind, 1294);
                        count += 1;
                    }
                    killed = true;
                    break;
                }
            }
            assert!(killed, "could not reach {}", row.key);
        }
        assert_eq!(count, total, "{pack}");
        assert_eq!(engine.fight_run().unwrap().exit_is_open(), pack == "rock_head");
    }
    let exit = click(fight.guid(None));
    let won = engine.handle(&exit, 77, fight.exit_spot(), BRAWLER, now + 500).unwrap();
    assert_eq!((won.win_completed, won.rewards.len()), (Some(14010), 1));
}

// A stop clears the owner's whole tag; it has no supplier field.
fn protection_changes(packets: &[Vec<u8>], owner: u64) -> Vec<Option<(i32, u64)>> {
    packets.iter().map(|p| unframe(p)).filter_map(|p| {
        if p.get(4..12)? != owner.to_le_bytes() || p.get(12..16)? != 6_i32.to_le_bytes() {
            return None;
        }
        match p[..4] {
            [35, 0, 41, 0] => Some(Some((
                i32::from_le_bytes(p[16..20].try_into().unwrap()),
                u64::from_le_bytes(p[20..28].try_into().unwrap()),
            ))),
            [35, 0, 42, 0] => Some(None),
            _ => None,
        }
    }).collect()
}

#[test]
fn thugawug_bumbler_two_trios_and_two_counters_credit_eight_then_open_one_exit() {
    bumbler_run(false);
    bumbler_run(true);
}

fn bumbler_run(shared: bool) {
    let mut engine = shipped_engine();
    engine.load_behaviours(&content_dir().join("behaviours.json")).unwrap();
    engine.prepare_fights().unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 20);
    engine.begin(14076, at([0.; 3]), BRAWLER).unwrap();
    let ready = engine.on_zone_ready(BRAWLER, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (boss, _) = actor(&fight, "boss");
    literal_combat_plate(&ready.replies, boss, "Thugawug Bumbler");
    let zone = engine.zone().unwrap();
    assert_eq!((zone.name.as_str(), zone.zone_id), ("sg_random_encounter_clearing", 9600));
    assert_eq!(engine.standing_enemies().len(), 1);
    if shared {
        let arena = engine.open_arena(77).unwrap();
        assert!(engine.enter_arena(&arena, 77));
    }
    let mut now = 1000;
    let mut credits = Vec::new();
    let mut trios = Vec::new();
    let mut counters = Vec::new();
    let mut calls = Vec::new();
    let mut shields = Vec::new();
    for _ in 0..240 {
        let live = engine.standing_enemies();
        let &(_, pos, shield) = live.iter().find(|e| e.0 == boss).unwrap();
        let run = engine.fight_run().unwrap();
        let guards = run.alive("guards");
        if guards == 3 && trios.last() != Some(&credits.len()) {
            trios.push(credits.len());
            let redraw = engine.clone().on_zone_ready(BRAWLER, now + 300).unwrap();
            assert_eq!(protection_changes(&redraw.replies, boss), [Some((15068, boss))]);
        }
        let throwing = run.alive("actor:thrower_1") + run.alive("actor:thrower_2");
        if throwing > 0 {
            assert_eq!((throwing, live.len(), guards), (1, 1, 0), "lone thrower must not be targetable");
            assert!(shield, "boss must finish the counter even against a high-level attacker");
            if counters.last() != Some(&credits.len()) {
                counters.push(credits.len());
                let redraw = engine.clone().on_zone_ready(BRAWLER, now + 300).unwrap();
                assert_eq!(protection_changes(&redraw.replies, boss), [Some((15068, boss))]);
            }
        }
        if guards > 0 { assert!(shield); }
        assert_eq!(
            shields.last().copied().flatten(),
            (guards > 0 || throwing > 0).then_some((15068, boss)),
            "the self-bound bubble must span the counter and clear on its last frame"
        );
        let (target, at, _) = live.into_iter().find(|e| e.0 != boss).unwrap_or((boss, pos, shield));
        now += 750;
        let hit = engine.attack(target, at, BRAWLER, 0, now).unwrap();
        let group = if shared {
            let players = [77, 78].map(|id| engine.arena_participant(id, at).unwrap());
            engine.tick_shared_run(&players, now + 200)
        } else {
            Vec::new()
        };
        let tick = engine.tick(at, BRAWLER, now + 250).unwrap();
        for batch in [&hit.replies, &group, &tick.replies] {
            shields.extend(protection_changes(batch, boss));
            for id in [75607, 75471] {
                calls.extend(captions(batch, boss, id).map(|hud| (id, hud)));
            }
        }
        for kill in hit.kills.iter().chain(&tick.kills) {
            assert_eq!(kill.fight, Some(14076));
            credits.push((kill.kind, kill.guid));
        }
        assert!(hit.rewards.is_empty() && tick.rewards.is_empty());
        if engine.fight_run().unwrap().exit_is_open() { break; }
    }
    assert_eq!(trios, [0, 4]);
    assert_eq!(counters, [3, 7]);
    assert_eq!(shields, [Some((15068, boss)), None].repeat(2));
    assert_eq!(credits.len(), 9, "{credits:?}");
    assert!(credits[..8].iter().all(|k| k.0 == 1638));
    assert_eq!(credits[3].1, actor(&fight, "thrower_1").0);
    assert_eq!(credits[7].1, actor(&fight, "thrower_2").0);
    assert_eq!(credits[8], (3491, boss));
    assert!(engine.fight_run().unwrap().exit_is_open());
    if shared { return; }
    assert_eq!(calls, [(75607, false), (75471, true)].repeat(2));
    let exit = click(fight.guid(None));
    let won = engine.handle(&exit, 77, fight.exit_spot(), BRAWLER, now + 500).unwrap();
    assert_eq!((won.win_completed, won.rewards.len()), (Some(14076), 1));
    assert!(engine.handle(&exit, 77, fight.exit_spot(), BRAWLER, now + 750).unwrap().rewards.is_empty());
}

#[test]
fn troll_summoner_slips_away_and_opens_the_door_with_both_guardians_alive() {
    let mut engine = shipped_engine();
    engine.load_behaviours(&content_dir().join("behaviours.json")).unwrap();
    engine.prepare_fights().unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 1);
    engine.begin(96, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (boss, start) = actor(&fight, "summoner");
    let zone = engine.zone().unwrap();
    assert_eq!((zone.name.as_str(), zone.zone_id), ("sg_random_encounter_02", 1242));
    assert!((zone.position[0] - 156.).hypot(zone.position[2] - 138.) < 3.);
    assert_eq!(engine.standing_enemies().len(), 1);
    let mut now = 1000;
    let mut stops = vec![start];
    let mut groups = Vec::new();
    for _ in 0..120 {
        let (_, pos, shielded) = engine.standing_enemies().into_iter().find(|e| e.0 == boss).unwrap();
        assert!(!shielded, "helpers cannot prevent the filmed killing blow");
        if stops.last() != Some(&pos) {
            stops.push(pos);
        }
        now += 1000;
        let mut hit = engine.attack(boss, pos, BRAWLER, 0, now).unwrap();
        let tick = engine.tick(pos, BRAWLER, now + 250).unwrap();
        let run = engine.fight_run().unwrap();
        let pair = (run.alive("small"), run.alive("guardians"));
        if groups.last() != Some(&pair) {
            groups.push(pair);
            hit.replies.extend(tick.replies);
            for key in match pair {
                (2, 0) => &["scout", "rage"][..],
                (2, 2) => &["left", "right"][..],
                _ => &[],
            } {
                let helper = combat_plate(&hit.replies, actor(&fight, key).0);
                assert_eq!(helper.name_scale, engine.wire_data().enemy_name_scale, "{key}");
                let [x, _, z, _] = helper.position;
                if pair.1 == 2 {
                    assert!((x - 130.).hypot(z - 167.) < 4., "mounds on the approach, not at the boss");
                }
            }
        }
        if hit.kills.iter().any(|k| k.guid == boss) {
            assert!(hit.rewards.is_empty(), "door precedes payout");
            break;
        }
        assert!(!run.exit_is_open());
    }
    assert_eq!(stops.len(), 3, "{stops:?}");
    for (p, (x, z)) in stops.iter().zip([(156., 160.), (165., 186.), (115., 168.)]) {
        assert!((p[0] - x).hypot(p[2] - z) < 3., "{p:?} missed the filmed stop");
    }
    assert_eq!(groups, [(0, 0), (2, 0), (2, 2)]);
    assert!(engine.fight_run().unwrap().exit_is_open());
    assert_eq!(engine.standing_enemies().len(), 4);
    let exit = click(fight.guid(None));
    let won = engine.handle(&exit, 77, fight.exit_spot(), BRAWLER, now + 500).unwrap();
    assert_eq!(won.win_completed, Some(96));
    assert_eq!(won.rewards.len(), 1);
    let score = engine.fight_run().unwrap().score(now + 500);
    assert_eq!((score.enemy_points, score.knockout_points), (300, 25_000));
    assert_eq!(score.time_bonus, 100_000 - 500 * (score.seconds - 1));
    assert!(engine.handle(&exit, 77, fight.exit_spot(), BRAWLER, now + 750).unwrap().rewards.is_empty());
}

#[test]
fn showdown_mac_challenges_once_in_two_red_lines_before_the_exit_opens() {
    let (mut engine, fight, mut now) = enter_dungeon(14117);
    let (mac, camp) = actor(&fight, "mac");
    assert_eq!(engine.fight_run().unwrap().alive("actor:sheila"), 1);
    let (guard, post) = actor(&fight, "fire_guard");
    assert!((post[0] - camp[0]).hypot(post[2] - camp[2]) < 3.0);
    // The filmed approach starts above the sacks, not inside the second camp.
    let [x, _, z] = fight.place.arrive;
    let [dx, _, dz] = fight.place.heading;
    assert!(x < 428. && z > 232. && dx > 0. && dz < 0.);
    let guards = engine.standing_enemies();
    assert_eq!(guards.iter().filter(|(_, p, _)| p[0] > 430. && p[2] > 207.).count(), 3);
    assert_eq!(guards.iter().filter(|(_, p, _)| p[0] > 440. && (160.0..180.0).contains(&p[2])).count(), 2);
    assert_eq!(guards.iter().filter(|(_, p, _)| p[0] > 450. && p[2] < 155.).count(), 3);
    let bar = |on: u8| [vec![32, 0, 9, 0], mac.to_le_bytes().to_vec(), vec![on]].concat();
    let pack: Vec<_> = fight.roster.iter().enumerate().filter(|(_, s)| s.kind == "gloamling")
        .map(|(i, _)| fight.guid(Some(i))).collect();
    assert_eq!(pack.len(), 5);
    let mut lines = Vec::new();
    for pos in [fight.place.arrive, camp, camp, fight.place.arrive, camp, camp] {
        now += 2500;
        let tick = engine.tick(pos, WARRIOR, now).unwrap();
        if now == 9500 {
            for &id in &pack {
                let npc = enemy_with_health(&tick.replies, id);
                assert_eq!((npc.model_id, npc.name_string_id), (4201, 441457));
            }
        }
        assert_eq!(engine.fight_run().unwrap().alive("wave:return_pack"), if now < 9500 { 0 } else { 5 });
        for p in tick.replies {
            let r = unframe(&p);
            if r.starts_with(&[15, 0, 4, 0]) && r[4..12] == mac.to_le_bytes() {
                assert_eq!(&r[18..20], &[1, 1], "red speaker announcement");
                lines.push((now, i32::from_le_bytes(r[12..16].try_into().unwrap())));
            }
        }
    }
    assert_eq!(lines, [(7000, 38431), (9500, 38436)]);
    assert!(!engine.fight_run().unwrap().exit_is_open());
    warrior_kill(&mut engine, pack[0], &mut now);
    now += 700;
    let hit = engine.attack(mac, camp, WARRIOR, 0, now).unwrap();
    assert!(hit.replies.contains(&bar(1)), "show the bar only on first damage");
    if remaining_health(&engine, mac) > 0 {
        warrior_kill(&mut engine, mac, &mut now);
    }
    assert_eq!(engine.fight_run().unwrap().alive("wave:return_pack"), 4);
    assert!(!engine.fight_run().unwrap().exit_is_open());
    now += 3000;
    let farewell = engine.tick(camp, WARRIOR, now).unwrap();
    assert!(farewell.replies.contains(&bar(0)));
    assert!(fight.exit_spot()[2] < 191., "back across the bridge by the web");
    assert_eq!(engine.fight_run().unwrap().alive("actor:sheila"), 0);
    assert!(engine.standing_enemies().iter().any(|e| e.0 == guard && e.1 == post),
        "the archer holds the camp and is not required to open the exit");
    assert_eq!(engine.standing_enemies().iter().filter(|e| pack.contains(&e.0)).count(), 4);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn showdown_mac_taunts_once_in_a_sustained_fight_but_not_after_a_fast_clear() {
    let (mut engine, fight, mut now) = enter_dungeon(14117);
    let (mac, camp) = actor(&fight, "mac");
    let mut bubbles = Vec::new();
    for _ in 0..105 {
        now += 250;
        let tick = engine.tick(camp, WARRIOR, now).unwrap();
        for announced in captions(&tick.replies, mac, 38437) {
            assert!(!announced);
            bubbles.push(now);
        }
    }
    assert_eq!(bubbles.len(), 1);
    assert!(bubbles[0] >= 14_000);
    assert!(!engine.fight_run().unwrap().exit_is_open());

    let (mut engine, _, mut now) = enter_dungeon(14117);
    warrior_kill(&mut engine, mac, &mut now);
    assert_eq!(engine.fight_run().unwrap().alive("wave:return_pack"), 5);
    let tick = engine.tick(camp, WARRIOR, now + 15_000).unwrap();
    assert!(!said(&tick.replies, mac, 38437));
    assert_eq!(engine.fight_run().unwrap().alive("wave:return_pack"), 5);
    take_dungeon_exit(&mut engine, &fight, now + 15_000);
}

#[test]
fn mushroom_mania_previews_each_jobs_weapon_and_the_shared_pack() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    let gate = [-404.6, -90.33, 2433.0];
    for (job, weapon) in [(35, 75020), (43, 75050), (11, 75080), (2, 75110), (32, 75140), (12, 75170)] {
        engine.set_player_job(job, 13);
        let show = engine.handle(&click(100_003_000_033), 77, gate, job, 1000).unwrap();
        let card = encounter_card::read_card(&show.replies[0]);
        assert_eq!(card.preview.coins, 77);
        let prizes: Vec<_> = card.preview.items.iter().map(|p| (p.0, p.2)).collect();
        assert_eq!(prizes.len(), 6);
        assert!(prizes.contains(&(10482, 1)) && prizes.contains(&(weapon, 1)), "job {job}: {prizes:?}");
        assert_eq!(engine.take_pending_battle(gate), Some(14121));
    }
}

#[test]
fn mushroom_mania_counts_successful_splits_and_waits_for_the_last_spawn() {
    use director::fight::GoalState::{Active, Done, Failed};
    for splits in [5, 6] {
        let (mut engine, fight, mut now) = enter_dungeon(14121);
        let run = |engine: &EncounterEngine| engine.fight_run().unwrap().alive("offspring");
        now += 5000;
        engine.tick([140.78, 0.74, 140.22], WARRIOR, now).unwrap();
        assert_eq!(run(&engine), 0);
        let mut parents = vec!["path", "bank_1", "hollow_1"];
        if splits == 6 {
            parents.push("west");
        }
        for key in parents {
            let (guid, here) = actor(&fight, key);
            let before = run(&engine);
            now += 500;
            let warning = engine.tick(here, WARRIOR, now).unwrap();
            assert!(said(&warning.replies, guid, 74051), "no warning at {key}");
            now += 2700;
            engine.tick(here, WARRIOR, now).unwrap();
            assert_eq!(run(&engine), before);
            now += 100;
            let release = engine.tick(here, WARRIOR, now).unwrap();
            let child = actor(&fight, &format!("spawn_{}", before + 1)).0;
            assert!(release.replies.iter().map(|p| unframe(p)).any(|p| {
                p.starts_with(&[35, 0, 2, 0]) && p[4..12] == child.to_le_bytes()
            }), "missing spawn at {key}");
            // The director reconciles the AI's new bodies at the start of its next tick.
            now += 100;
            engine.tick(here, WARRIOR, now).unwrap();
            assert_eq!(run(&engine), before + if key.ends_with("_1") { 2 } else { 1 });
        }
        assert_eq!(run(&engine), splits);
        let bonus = |engine: &EncounterEngine| engine.fight_run().unwrap().goal("bonus").unwrap().0;
        assert_eq!(bonus(&engine), if splits == 5 { Active } else { Failed });
        for key in ["path", "west", "bank_1", "bank_2", "hollow_1", "hollow_2", "east_1", "east_2", "east_3"] {
            warrior_kill(&mut engine, actor(&fight, key).0, &mut now);
        }
        assert_eq!(engine.standing_enemies().len(), splits as usize);
        for (guid, _, _) in engine.standing_enemies() {
            assert!(!engine.fight_run().unwrap().exit_is_open());
            warrior_kill(&mut engine, guid, &mut now);
        }
        assert_eq!(bonus(&engine), if splits == 5 { Done } else { Failed });
        take_dungeon_exit(&mut engine, &fight, now);
    }
}

#[test]
fn alpha_wolf_waits_for_the_troll_and_requires_every_straggler_after_the_alpha() {
    let (mut engine, fight, mut now) = enter_dungeon(14120);
    let (troll, here) = actor(&fight, "refugee");
    let (alpha, _) = actor(&fight, "boss");
    now += 30_000;
    engine.tick([139.11, 1.17, 136.02], WARRIOR, now).unwrap();
    assert!(engine.standing_enemies().is_empty());
    for (delay, text) in [(250, 102134), (2400, 102135)] {
        now += delay;
        let speech = engine.tick(here, WARRIOR, now).unwrap();
        assert!(said(&speech.replies, troll, text), "missing line {text}");
    }
    for (wave, remaining) in [("first", 3), ("second", 4), ("last", 5)] {
        now += 2500;
        engine.tick(here, WARRIOR, now).unwrap();
        let run = engine.fight_run().unwrap();
        assert_eq!(run.alive(wave), 3);
        assert_eq!(run.alive("pack"), remaining);
        assert_eq!(run.alive("actor:boss") == 1, wave == "last");
        if wave == "last" { break; }
        for key in fight.roster.iter().filter(|s| s.tags.iter().any(|t| t == wave)).take(2) {
            warrior_kill(&mut engine, actor(&fight, &key.key).0, &mut now);
        }
    }
    warrior_kill(&mut engine, alpha, &mut now);
    let run = engine.fight_run().unwrap();
    assert_eq!(run.goal("wolves").unwrap().1, 5);
    assert!(!run.exit_is_open(), "five kills including the Alpha are not a clear");
    for (guid, _, _) in engine.standing_enemies() {
        warrior_kill(&mut engine, guid, &mut now);
    }
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn grave_danger_ghosts_and_elemental_announce_each_line_once_until_the_bones_are_gone() {
    let mut engine = shipped_engine();
    engine.load_behaviours(&content_dir().join("behaviours.json")).unwrap();
    engine.prepare_fights().unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14026, at([0.; 3]), WARRIOR).unwrap();
    engine.on_zone_ready(WARRIOR, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let [(first, a), (second, b), (third, c), (lord, post)] =
        ["first", "second", "third", "lord"].map(|key| actor(&fight, key));

    // Gwiz8NCIyjE: green Ghost at 4/16/34 s, red Grave Elemental at 36/42/64 s.
    // One localized packet draws both the bubble and the named HUD caption.
    let mut calls = Vec::new();
    for now in (2000..=27000).step_by(100) {
        let pos = if now < 4500 { a } else if now < 7000 { b } else { c };
        let tick = engine.tick(pos, WARRIOR, now).unwrap();
        for packet in &tick.replies {
            let r = unframe(packet);
            if !r.starts_with(&[15, 0, 4, 0]) { continue; }
            let speaker = u64::from_le_bytes(r[4..12].try_into().unwrap());
            let id = i32::from_le_bytes(r[12..16].try_into().unwrap());
            assert_eq!(engine.fight_run().unwrap().life(speaker), Some(director::Life::Alive));
            assert_eq!(&r[16..19], &[0, 1, 1], "bubble and HUD for {id}");
            calls.push((now, speaker, id, i32::from_le_bytes(r[19..23].try_into().unwrap())));
        }
    }
    // The reveal follows the warning by 1.8 s. The two feeding timers start on engagement.
    assert_eq!(calls, [
        (2000, first, 141634, 3), (4500, second, 141635, 3), (7000, third, 141639, 3),
        (9100, lord, 141640, 1), (14800, lord, 141641, 1), (26800, lord, 141642, 1),
    ]);
    let mut now = 27000;
    for key in ["hill", "bank", "fork", "island", "north", "west", "south", "east", "bend"] {
        warrior_kill(&mut engine, actor(&fight, key).0, &mut now);
    }
    assert_eq!(engine.fight_run().unwrap().alive("bone_cluster"), 0);
    assert!(!engine.fight_run().unwrap().exit_is_open());
    now += 24000;
    let quiet = engine.tick(post, WARRIOR, now).unwrap();
    for id in [141641, 141642] {
        assert!(!said(&quiet.replies, lord, id), "no feeding call without Bones");
    }
    warrior_kill(&mut engine, lord, &mut now);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn grave_danger_offers_shared_potions_alongside_each_jobs_gear() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    let gate = [-2337.7, -32.4, 1253.7];
    for (job, ring) in [(43, 75263), (12, 75523), (35, 75198), (11, 75328), (2, 75393), (32, 75458)] {
        engine.set_player_job(job, 16);
        let show = engine.handle(&click(100_003_000_062), 77, gate, job, 1000).unwrap();
        let card = encounter_card::read_card(&show.replies[0]);
        let prizes: Vec<_> = card.preview.items.iter().map(|p| (p.0, p.2)).collect();
        assert!(prizes.contains(&(3082, 3)) && prizes.contains(&(ring, 1)), "job {job}: {prizes:?}");
        assert_eq!(engine.take_pending_battle(gate), Some(14026));
    }
}

#[test]
fn hewey_replay_at_level_one_previews_the_selected_jobs_gloves_and_three_potions() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    let gate = [-447.58, -0.68, 326.01];
    for (job, glove) in [(43, 75855), (12, 76429), (35, 75734), (11, 76080), (2, 76210), (32, 76320)] {
        engine.set_player_job(job, 1);
        let show = engine.handle(&click(100_003_000_066), 77, gate, job, 1000).unwrap();
        let card = encounter_card::read_card(&show.replies[0]);
        assert_eq!((card.id, card.title, card.difficulty), (13074, 102010, 1));
        assert_eq!(goal_rows(&show.replies[0]), [(101560, 0)]);
        assert_eq!(card.preview.coins, 36);
        let prizes: Vec<_> = card.preview.items.iter().map(|p| (p.0, p.2)).collect();
        assert_eq!(prizes, [(glove, 1), (2173, 3)]);
        assert_eq!(engine.take_pending_battle(gate), Some(13074));
    }
    let zone = engine.begin(13074, at(gate), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!((zone.name.as_str(), zone.sky.as_str()), ("sg_bear_cave_combat", "sky_bear_cave.xml"));
    assert!(zone.position[1].abs() < 0.1, "inside the shrine, not the hillside");
    let ready = engine.on_zone_ready(WARRIOR, 2000).unwrap();
    let actors: Vec<_> = ready.replies.iter().filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok()).collect();
    assert!(actors.iter().any(|a| a.model_id == 3161 && a.name_string_id == 103736));
    let bear = actors.iter().find(|a| a.name_string_id == 5734).unwrap();
    assert_eq!((bear.model_id, bear.texture_alias.as_str(), bear.tint_alias.as_str()), (91, "normal", "brownbear"));
}

#[test]
fn hewey_pursues_harold_then_fights_the_rescuer_and_opens_the_exit_without_a_wait() {
    let (mut engine, fight, mut now) = enter_dungeon(13074);
    let (bear, _) = actor(&fight, "hewey");
    let (harold, _) = actor(&fight, "harold");
    let moving = |p: &[u8], who: u64| p.starts_with(&[125, 0]) && p[2..10] == who.to_le_bytes();
    let anim = |p: &[u8], who: u64, id: i32| p.starts_with(&[35, 0, 8, 0])
        && p[4..12] == who.to_le_bytes() && p[12..16] == id.to_le_bytes();
    let mut panic = false;
    let mut leader = false;
    let mut laps = 0;
    let mut west = true;
    for _ in 0..160 {
        now += 200;
        let tick = engine.tick(fight.place.arrive, WARRIOR, now).unwrap();
        panic |= said(&tick.replies, harold, 430194);
        for p in &tick.replies {
            leader |= moving(p, harold);
            if moving(p, bear) {
                let x = f32::from_le_bytes(p[10..14].try_into().unwrap());
                let z = f32::from_le_bytes(p[18..22].try_into().unwrap());
                if x > 583. && west {
                    assert!(z > 554., "pursuit reversed on the lower leg");
                    laps += 1;
                    west = false;
                }
                if x < 575. { west = true; }
            }
        }
    }
    assert!(panic && leader && laps >= 2, "the chase runs behind the help screen");
    let contact = engine.standing_enemies().into_iter().find(|e| e.0 == bear).unwrap().1;
    let mut help = Vec::new();
    let mut claws = 0;
    let mut flames = 0;
    for frame in 0..185 {
        now += 200;
        let tick = engine.tick(contact, WARRIOR, now).unwrap();
        help.extend(captions(&tick.replies, harold, 430138));
        assert!(!said(&tick.replies, harold, 430194));
        for p in &tick.replies {
            if frame > 1 { assert!(!moving(p, harold), "the coach has stopped"); }
            claws += usize::from(anim(p, bear, 1002));
            if p.starts_with(&[35, 0, 2, 0]) && osfr_tools::startup_world::parse_add_npc(p).unwrap().model_id == 1949 {
                flames += 1;
            }
        }
    }
    assert_eq!(help, [true]);
    assert_eq!(flames, 2);
    assert!(claws >= 2, "Hewey repeats the knockdown between swipes");
    assert!(!engine.fight_run().unwrap().exit_is_open());
    warrior_kill(&mut engine, bear, &mut now);
    assert!(engine.fight_run().unwrap().exit_is_open());
    let mut coaching = Vec::new();
    let mut turns = 0;
    for _ in 0..70 {
        now += 200;
        let tick = engine.tick(contact, WARRIOR, now).unwrap();
        for p in &tick.replies {
            let p = unframe(p);
            if p.starts_with(&[15, 0, 4, 0]) && p[4..12] == harold.to_le_bytes() {
                let id = i32::from_le_bytes(p[12..16].try_into().unwrap());
                if (430157..=430160).contains(&id) {
                    assert_eq!(p[18], 1, "the bubble packet also carries the caption");
                    coaching.push(id);
                }
            }
        }
        turns += tick.replies.iter().filter(|p| anim(p, harold, 2002)).count();
    }
    assert_eq!(coaching, [430157, 430158, 430159, 430160]);
    assert_eq!(turns, 1);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn hewey_flame_wave_burns_and_slows_the_bear_not_the_rescuer() {
    let (mut e, fight, mut now) = enter_dungeon(13074);
    e.set_player_job(WARRIOR, 1);
    let (bear, pos) = actor(&fight, "hewey");
    let mut flame = None;
    for _ in 0..55 {
        now += 200;
        let out = e.tick(pos, WARRIOR, now).unwrap();
        flame = out.replies.iter().filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok())
            .find(|a| a.model_id == 1949);
        if flame.is_some() { break; }
    }
    let [x, y, z, _] = flame.expect("Harold's first Flame Wave lesson").position;
    let at = [x, y, z];
    e.tick(at, WARRIOR, now + 200).unwrap();
    assert_eq!(e.held_power_up(), Some("flame_wave"));
    now += 300;
    e.use_power_up(at, WARRIOR, now).unwrap().unwrap();
    let after = remaining_health(&e, bear);
    assert!(e.enemy_speed_factor(bear) < 1.0 && !e.has_status(77, "slow", now));
    e.tick(at, WARRIOR, now + 1_000).unwrap();
    assert!(remaining_health(&e, bear) < after);
    assert!(e.use_power_up(at, WARRIOR, now + 2_000).unwrap().is_none());
    e.tick(at, WARRIOR, now + 4_000).unwrap();
    assert_eq!(e.enemy_speed_factor(bear), 1.0, "a replay must not extend the slow");
}

#[test]
fn precursor_hairs_and_shaper_beams_stop_at_contact_instead_of_sticking_to_the_player() {
    for (name, effect, ms) in [
        ("cavern_2", 15862_i32, 722),
        ("shaper_1", 15851, 1048),
        ("shaper_1", 15852, 1235),
    ] {
        let (mut engine, fight, start) = enter_dungeon(13076);
        let (caster, at) = actor(&fight, name);
        let mut channel = None;
        let mut landed = false;
        for elapsed in (100..=20000).step_by(100) {
            let packets = engine.tick(at, WARRIOR, start + elapsed).unwrap().replies;
            for p in &packets {
                if p.starts_with(&[35, 0, 41, 0]) && p[4..12] == caster.to_le_bytes()
                    && p[16..20] == effect.to_le_bytes()
                {
                    assert_eq!(p[20..28], 77_u64.to_le_bytes());
                    assert!(channel.replace((elapsed, p[4..16].to_vec())).is_none());
                }
            }
            let Some((began, key)) = &channel else { continue };
            let stop = packets.iter().any(|p| p.starts_with(&[35, 0, 42, 0]) && p[4..16] == **key);
            if elapsed - began < ms {
                assert!(!stop, "cut off {effect} before contact");
                continue;
            }
            assert!(stop, "missing stop for {effect}");
            let hit = packets.iter().find(|p| p.starts_with(&[32, 0, 7, 0])
                && p[4..12] == caster.to_le_bytes() && p[20..28] == 77_u64.to_le_bytes()).unwrap();
            assert_ne!(hit[28..32], 0_i32.to_le_bytes());
            assert_ne!(hit[36..40], effect.to_le_bytes(), "32/7 has no stop handle");
            landed = true;
            break;
        }
        assert!(landed, "missing channel or contact for {effect}");
    }
}

fn check_bonus_gear(fight: &Fight, job: i32, hit: &osfr_tools::encounter::EncounterOutcome, complete: bool) {
    let mut items = hit.rewards.iter().flat_map(|r| &r.items);
    if complete {
        let &(item, count) = items.next().expect("gear on the final bonus target");
        assert_eq!(count, 1);
        assert!(fight.rewards.bonus_by_job[&job].contains(&item));
    }
    assert!(items.next().is_none(), "unexpected early or duplicate bonus");
}

#[test]
fn precursor_tunnels_count_the_holes_not_their_broods_and_garros_blocks_the_queen() {
    use director::fight::GoalState::{Active, Done};
    let (mut engine, fight, mut now) = enter_dungeon(13076);
    let run = engine.fight_run().unwrap();
    assert_eq!(run.goal("main"), Some((Active, 0, 1)));
    assert_eq!(run.goal("garros"), Some((Active, 0, 1)));
    assert_eq!(run.goal("bonus"), Some((Active, 0, 6)));
    assert_eq!(run.alive("actor:bogse"), 0, "the rescue is journal-only");
    let hole = actor(&fight, "tunnel_1");
    let mut approach = Vec::new();
    for dt in [100, 700, 900] {
        now += dt;
        approach.extend(engine.tick(hole.1, WARRIOR, now).unwrap().replies);
    }
    let brood = engine.standing_enemies().into_iter().find(|(guid, _, _)| {
        ["tunnel_1_spawn_1", "tunnel_1_spawn_2"].iter().any(|k| actor(&fight, k).0 == *guid)
    }).expect("approach awakens the local brood");
    let burst = |p: &Vec<u8>| p.starts_with(&[35, 0, 41, 0]) && p[4..12] == brood.0.to_le_bytes()
        && p[12..16] == 4_i32.to_le_bytes() && p[16..20] == 16334_i32.to_le_bytes();
    let index = approach.iter().position(burst).expect("summoned tarantula emerges from web");
    assert!(spawned(&approach[..index]).contains(&brood.0));
    assert!(!approach[index + 1..].iter().any(burst));
    assert!(!engine.clone().on_zone_ready(WARRIOR, now + 1).unwrap().replies.iter().any(burst));
    warrior_kill(&mut engine, brood.0, &mut now);
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    for i in 1..=6 {
        let hit = finishing_blow(&mut engine, actor(&fight, &format!("tunnel_{i}")).0, WARRIOR, &mut now);
        check_bonus_gear(&fight, WARRIOR, &hit, i == 6);
        let run = engine.fight_run().unwrap();
        assert_eq!(run.goal("bonus").unwrap().1, i);
        assert_eq!(run.alive("actor:venoxa"), 0);
        assert!(!run.exit_is_open());
    }
    assert_eq!(engine.fight_run().unwrap().goal("bonus"), Some((Done, 6, 6)));
    assert!(engine.clone().on_zone_ready(WARRIOR, now + 100).unwrap().rewards.is_empty());
    now += 6000;
    engine.tick(hole.1, WARRIOR, now).unwrap();
    assert_eq!(engine.fight_run().unwrap().alive("tunnel_1_brood"), 0);
    let (garros, at) = actor(&fight, "garros");
    now += 1000;
    engine.tick(at, WARRIOR, now).unwrap();
    assert_eq!(engine.fight_run().unwrap().alive("garros_relic"), 0);
    // Brain signals are carried to the next director frame.
    now += 5000;
    engine.tick(at, WARRIOR, now).unwrap();
    now += 100;
    let power = engine.tick(at, WARRIOR, now).unwrap();
    assert!(said(&power.replies, garros, 409585));
    assert_eq!(engine.fight_run().unwrap().alive("garros_relic"), 1);
    let first = actor(&fight, "source_1").0;
    assert_eq!(protection_changes(&power.replies, garros), [Some((15860, first))]);
    let broken = warrior_kill_packets(&mut engine, first, &mut now);
    assert_eq!(protection_changes(&broken, garros), [None]);
    assert_eq!(engine.fight_run().unwrap().alive("garros_relic"), 0);
    now += 12100;
    engine.tick(at, WARRIOR, now).unwrap();
    now += 100;
    let second = engine.tick(at, WARRIOR, now).unwrap();
    assert_eq!(engine.fight_run().unwrap().alive("actor:source_2"), 1);
    assert_eq!(protection_changes(&second.replies, garros), [Some((15860, actor(&fight, "source_2").0))]);
    let down = warrior_kill_packets(&mut engine, garros, &mut now);
    assert_eq!(protection_changes(&down, garros), [None]);
    let run = engine.fight_run().unwrap();
    assert_eq!(run.goal("garros"), Some((Done, 1, 1)));
    assert_eq!(run.alive("garros_relic"), 0);
    assert_eq!(run.alive("actor:venoxa"), 1);
    assert_eq!(run.alive("sentinels"), 2);
    assert!(!run.exit_is_open());
    warrior_kill(&mut engine, actor(&fight, "venoxa").0, &mut now);
    let end = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 500).unwrap();
    assert_eq!(end.win_completed, Some(fight.id));
    let [award] = end.rewards.as_slice() else { panic!("one payout at the door") };
    assert_eq!(award.items, fight.rewards.bonus.items, "only the two consumables remain");
}

#[test]
fn precursor_overlapping_relics_keep_one_garros_link_until_last_loss_or_owner_death() {
    let (mut engine, fight, mut now) = enter_dungeon(13076);
    let (garros, at) = actor(&fight, "garros");
    let [first, second] = ["source_1", "source_2"].map(|key| actor(&fight, key).0);
    let mut links = Vec::new();
    for dt in [1000, 5000, 100, 12100, 100] {
        now += dt;
        let tick = engine.tick(at, WARRIOR, now).unwrap();
        links.extend(protection_changes(&tick.replies, garros));
    }
    assert_eq!(engine.fight_run().unwrap().alive("garros_relic"), 2);
    assert_eq!(links, [Some((15860, first))]);

    for (lost, survivor) in [(first, second), (second, first)] {
        let (mut branch, mut time) = (engine.clone(), now);
        let broken = warrior_kill_packets(&mut branch, lost, &mut time);
        let changes = protection_changes(&broken, garros);
        if lost == first {
            assert_eq!(changes, [Some((15860, survivor))]);
        } else {
            assert!(changes.is_empty());
        }
        let redraw = branch.on_zone_ready(WARRIOR, time).unwrap();
        assert_eq!(protection_changes(&redraw.replies, garros), [Some((15860, survivor))]);
        let last = warrior_kill_packets(&mut branch, survivor, &mut time);
        assert_eq!(protection_changes(&last, garros), [None]);
        let down = warrior_kill_packets(&mut branch, garros, &mut time);
        assert!(protection_changes(&down, garros).is_empty());
    }

    // The boss death withdraws both still-live relics in the very same action.
    let down = warrior_kill_packets(&mut engine, garros, &mut now);
    assert_eq!(protection_changes(&down, garros), [None]);
    assert_eq!(engine.fight_run().unwrap().alive("garros_relic"), 0);
    let redraw = engine.on_zone_ready(WARRIOR, now).unwrap();
    assert!(protection_changes(&redraw.replies, garros).is_empty());
}

#[test]
fn precursor_venoxa_releases_guardians_in_order_without_requiring_tunnels_or_an_artifact_click() {
    let (mut engine, fight, mut now) = enter_dungeon(13076);
    let (queen, at) = actor(&fight, "venoxa");
    let relic = actor(&fight, "artifact").0;
    let garros = actor(&fight, "garros").0;
    let open = warrior_kill_packets(&mut engine, garros, &mut now);
    assert!(protection_changes(&open, garros).is_empty(), "no relic ever appeared");
    let check_scene = |packets: &[Vec<u8>]| {
        assert_eq!(protection_changes(packets, queen), [Some((15853, relic))]);
        let beam = packets.iter().map(|p| unframe(p)).position(|p| p.starts_with(&[35, 0, 41, 0])
            && p[4..12] == queen.to_le_bytes() && p[16..20] == 15853_i32.to_le_bytes()).unwrap();
        for guid in [queen, relic] {
            let adds = packets.iter().map(|p| unframe(p)).enumerate().filter(|(_, p)|
                p.starts_with(&[35, 0, 2, 0]) && p[4..12] == guid.to_le_bytes()
            ).map(|(i, _)| i).collect::<Vec<_>>();
            assert!(matches!(adds.as_slice(), [i] if *i < beam), "endpoint {guid}: {adds:?}, beam {beam}");
        }
    };
    check_scene(&open);
    check_scene(&engine.on_zone_ready(WARRIOR, now).unwrap().replies);
    let mut arena = engine.open_arena(77).unwrap();
    assert!(arena.protection_links().contains(&(queen, relic, 15853)));
    let mut peer = shipped_engine();
    peer.set_player_guid(78);
    peer.set_player_job(WARRIOR, 20);
    peer.begin(13076, self::at([0.; 3]), WARRIOR).unwrap();
    arena.members.insert(78);
    assert!(peer.enter_arena(&arena, 78));
    check_scene(&peer.on_zone_ready(WARRIOR, now).unwrap().replies);
    peer.leave_arena(&mut arena);
    arena.members.remove(&78);
    assert!(arena.protection_links().contains(&(queen, relic, 15853)));
    assert!(engine.enter_arena(&arena, 77));
    let players = [engine.arena_participant(77, at).unwrap()];
    let same_frame = engine.tick_shared_run(&players, now);
    assert!(protection_changes(&same_frame, queen).is_empty());
    engine.leave_arena(&mut arena);
    for _ in 0..40 {
        now += 700;
        engine.attack(queen, at, WARRIOR, 0, now).unwrap();
        engine.tick(at, WARRIOR, now).unwrap();
        if engine.fight_run().unwrap().alive("actor:slave_1") == 1 { break; }
    }
    assert_eq!(engine.fight_run().unwrap().alive("actor:slave_2"), 0);
    for (n, line, hiss) in [(1, 408256, 409377), (2, 408257, 409407)] {
        let guard = actor(&fight, &format!("slave_{n}")).0;
        warrior_kill(&mut engine, guard, &mut now);
        let freed = actor(&fight, &format!("freed_{n}")).0;
        now += 300;
        let thanks = engine.tick(at, WARRIOR, now).unwrap();
        assert!(captions(&thanks.replies, freed, line).eq([true]));
        assert_eq!(engine.fight_run().unwrap().alive("actor:artifact"), 1);
        assert_eq!(engine.fight_run().unwrap().alive("actor:slave_2"), 0);
        now += 6400;
        let reply = engine.tick(at, WARRIOR, now).unwrap();
        assert!(captions(&reply.replies, queen, hiss).eq([true]));
        assert!(!engine.fight_run().unwrap().exit_is_open());
    }
    let down = warrior_kill_packets(&mut engine, queen, &mut now);
    assert_eq!(protection_changes(&down, queen), [None]);
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn sandscale_jake_dies_with_four_bandits_and_stops_the_thorn_cycle() {
    let (mut engine, fight, mut now) = enter_dungeon(13077);
    let (survivor, start) = actor(&fight, "survivor");
    now += 1500;
    assert!(said(&engine.tick(start, WARRIOR, now).unwrap().replies, survivor, 435972));
    assert_eq!(engine.fight_run().unwrap().alive("thorn_guard"), 0);
    now += 3000;
    let down = engine.tick(start, WARRIOR, now).unwrap();
    let fallen = actor(&fight, "fallen").0;
    let body = down.replies.iter().find(|p| p.starts_with(&[35, 0, 2, 0])
        && p[4..12] == fallen.to_le_bytes()).unwrap();
    assert_eq!(osfr_tools::startup_world::parse_add_npc(body).unwrap().stand_animation_id, 1152);
    let boss = actor(&fight, "boss").0;
    now += 60000;
    let waiting = engine.tick(start, WARRIOR, now).unwrap();
    assert!(!said(&waiting.replies, boss, 436143));
    assert_eq!(engine.fight_run().unwrap().alive("thorn_guard"), 0);
    // rWTxDOHv-eY 170–176: Jake challenges the approaching party first.
    let bridge = [1068., 108.9, 818.];
    now += 1000;
    let challenge = engine.tick(bridge, WARRIOR, now).unwrap();
    assert!(said(&challenge.replies, boss, 437020));
    assert!(!said(&challenge.replies, boss, 436143));
    now += 6000;
    let shield = engine.tick(bridge, WARRIOR, now).unwrap();
    assert!(said(&shield.replies, boss, 436143));
    assert_eq!(engine.fight_run().unwrap().alive("thorn_guard"), 2);
    now += 12500;
    engine.tick(bridge, WARRIOR, now).unwrap();
    assert_eq!(engine.fight_run().unwrap().alive("thorn_guard"), 0);
    now += 31500;
    let repeat = engine.tick(bridge, WARRIOR, now).unwrap();
    assert!(said(&repeat.replies, boss, 436143));
    assert_eq!(engine.fight_run().unwrap().alive("thorn_guard"), 2);
    for name in ["descent_1", "bandit_5", "bandit_6", "bandit_11", "bandit_12"] {
        warrior_kill(&mut engine, actor(&fight, name).0, &mut now);
    }
    let run = engine.fight_run().unwrap();
    assert_eq!(run.goal("bonus").map(|(_, n, target)| (n, target)), Some((4, 10)));
    assert!(!run.exit_is_open());
    warrior_kill(&mut engine, boss, &mut now);
    now += 45000;
    let after = engine.tick(fight.exit_spot(), WARRIOR, now).unwrap();
    assert!(!said(&after.replies, boss, 436143));
    assert_eq!(engine.fight_run().unwrap().alive("thorn_guard"), 0);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn sandscale_both_bandit_skins_count_without_clearing_the_boss() {
    let (mut engine, fight, mut now) = enter_dungeon(13077);
    for i in 1..=10 {
        let (guid, spot) = actor(&fight, &format!("bandit_{i}"));
        engine.tick(spot, WARRIOR, now + 100).unwrap();
        warrior_kill(&mut engine, guid, &mut now);
        let run = engine.fight_run().unwrap();
        assert_eq!(run.goal("bonus").unwrap().1, i);
        assert!(!run.exit_is_open());
    }
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn arachnia_webs_bind_to_their_spinner_and_the_princesses_are_optional() {
    let (mut engine, fight, mut now) = enter_dungeon(14057);
    warrior_kill(&mut engine, actor(&fight, "upper_spinner").0, &mut now);
    assert_eq!(engine.fight_run().unwrap().alive("actor:upper_web"), 0);
    assert_eq!(engine.fight_run().unwrap().alive("actor:lower_web"), 1);
    warrior_kill(&mut engine, actor(&fight, "lower_spinner").0, &mut now);
    assert_eq!(engine.fight_run().unwrap().alive("actor:lower_web"), 0);
    warrior_kill(&mut engine, actor(&fight, "cocoon").0, &mut now);
    assert_eq!(engine.fight_run().unwrap().alive("actor:wuumba"), 1);
    assert_eq!(engine.fight_run().unwrap().alive("princesses"), 0);
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    assert!(engine.fight_run().unwrap().exit_is_open());
    assert_eq!(engine.fight_run().unwrap().alive("princesses"), 3);
    for i in 1..=3 {
        warrior_kill(&mut engine, actor(&fight, &format!("princess_{i}")).0, &mut now);
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, i);
    }
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn grexan_web_burst_follows_the_rescued_traveler_once_not_on_redraw_or_late_join() {
    let (mut engine, fight, now) = enter_dungeon(14050);
    let mut peer = engine.clone();
    let (web, at) = actor(&fight, "cocoon_1");
    let freed = engine.handle(&click(web), 77, at, WARRIOR, now + 500).unwrap();
    let added = spawned(&freed.replies);
    let traveler = ["traveler_1", "traveler_2"].map(|key| actor(&fight, key).0)
        .into_iter().find(|id| added.contains(id)).unwrap();
    let burst = |p: &Vec<u8>| p.starts_with(&[35, 0, 41, 0])
        && p[12..16] == 4_i32.to_le_bytes() && p[16..20] == 16322_i32.to_le_bytes();
    let mut effects = freed.replies.iter().enumerate().filter(|(_, p)| burst(p));
    let (index, effect) = effects.next().unwrap();
    assert_eq!(effect[4..12], traveler.to_le_bytes());
    assert!(spawned(&freed.replies[..index]).contains(&traveler));
    assert!(effects.next().is_none());
    let arena = engine.open_arena(77).unwrap();
    assert!(peer.enter_arena(&arena, 78));
    for client in [&mut engine, &mut peer] {
        let redraw = client.on_zone_ready(WARRIOR, now + 600).unwrap();
        assert!(spawned(&redraw.replies).contains(&traveler));
        assert!(!redraw.replies.iter().any(burst));
    }
    let again = engine.handle(&click(web), 77, at, WARRIOR, now + 700).unwrap();
    assert!(!again.replies.iter().any(burst));
}

#[test]
fn grexan_travelers_speak_while_running_away_then_leave_without_an_escort() {
    let (mut engine, fight, mut now) = enter_dungeon(14050);
    for (site, line) in [(3, 139301), (1, 139301), (2, 139300)] {
        let (web, pos) = actor(&fight, &format!("cocoon_{site}"));
        now += 500;
        engine.handle(&click(web), 77, pos, WARRIOR, now).unwrap();
        let tag = format!("freed_{site}");
        let run = engine.fight_run().unwrap();
        assert_eq!(run.alive(&tag), 1);
        let traveler = [site * 2 - 1, site * 2].map(|n| actor(&fight, &format!("traveler_{n}")).0)
            .into_iter().find(|&id| run.life(id) == Some(director::Life::Alive)).unwrap();
        let mut spoke = false;
        let mut distance = 0.;
        for _ in 0..30 {
            now += 200;
            let tick = engine.tick(pos, WARRIOR, now).unwrap();
            spoke |= said(&tick.replies, traveler, line);
            for p in tick.replies {
                if p.starts_with(&[125, 0]) && p[2..10] == traveler.to_le_bytes() {
                    let x = f32::from_le_bytes(p[10..14].try_into().unwrap());
                    let z = f32::from_le_bytes(p[18..22].try_into().unwrap());
                    let next = (x - pos[0]).hypot(z - pos[2]);
                    assert!(next >= distance, "Traveler returned to the empty cocoon at {site}");
                    distance = next;
                }
            }
        }
        assert!(spoke && distance > 10., "no spoken escape at {site}: {distance} m");
        assert_eq!(engine.fight_run().unwrap().alive(&tag), 0);
    }
    let run = engine.fight_run().unwrap();
    assert_eq!(run.goal("bonus").unwrap().1, 3);
    assert!(!run.exit_is_open());
}

#[test]
fn grexan_camp_kill_leaves_the_travelers_rescuable() {
    let (mut engine, fight, mut now) = enter_dungeon(14050);
    assert_eq!(engine.fight_run().unwrap().alive("actor:sleepy_trainer"), 0);
    rescue_once(&mut engine, &fight, "cocoon_1", &mut now, 1);
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    assert!(engine.fight_run().unwrap().exit_is_open());
    // The filmed bonus leads the panel, but completing Grexan must not tick that row.
    let reload = engine.on_zone_ready(WARRIOR, now + 100).unwrap();
    assert_eq!(objective(&reload.replies, 1), [(139304, 3), (18948, 1)]);
    assert_eq!(objective(&reload.replies, 2), [(139304, 1), (18948, 1)]);
    assert_eq!(objective(&reload.replies, 3).iter().map(|r| r.0).collect::<Vec<_>>(), [18948]);
    let (second, pos) = actor(&fight, "cocoon_2");
    now += 500;
    let partial = engine.handle(&click(second), 77, pos, WARRIOR, now).unwrap();
    assert!(partial.rewards.is_empty());
    assert!(objective(&partial.replies, 2).contains(&(139304, 2)));
    let (last, pos) = actor(&fight, "cocoon_3");
    now += 500;
    let rescue = engine.handle(&click(last), 77, pos, WARRIOR, now).unwrap();
    let mut payments = rescue.rewards.iter().filter(|r| r.reward_toast.is_some());
    let paid = payments.next().unwrap();
    assert_eq!((paid.coins, paid.job_xp), (65, 13));
    assert_eq!(paid.reward_toast.unwrap().1, 77);
    assert!(payments.next().is_none());
    now += 500;
    assert!(engine.handle(&click(last), 77, pos, WARRIOR, now).unwrap().rewards.is_empty());
    let done = engine.on_zone_ready(WARRIOR, now + 100).unwrap();
    assert_eq!(objective(&done.replies, 2), [(139304, 3), (18948, 1)]);
    assert!(done.rewards.is_empty());
    let exit = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 600).unwrap();
    assert_eq!(exit.win_completed, Some(fight.id));
    let win = exit.rewards.iter().find(|r| r.victory_wheel_coins.is_some()).unwrap();
    assert_eq!(win.coins, win.victory_wheel_coins.unwrap());
    assert_eq!(win.job_xp, 251);
}

#[test]
fn mugwort_green_bolt_only_hits_a_target_still_at_the_cast_point() {
    let (mut engine, fight, start) = enter_dungeon(14023);
    assert!(!engine.toggle_god());
    let (elder, mut aim) = actor(&fight, "first");
    aim[2] += 6.;
    let arena = engine.open_arena(77).unwrap();
    assert!(engine.enter_arena(&arena, 77));
    let mut target = engine.arena_participant(77, aim).unwrap();
    target.dodge = 0;
    target.absorb = 0;
    target.grace_until = 0;
    let observer = engine.arena_participant(78, fight.place.arrive).unwrap();

    for (sidestep, leave) in [(false, false), (true, false), (false, true)] {
        let mut run = engine.clone();
        let mut players = [observer.clone(), target.clone()];
        let mut cast = false;
        let mut launched = None;
        let mut impacts = 0;
        for elapsed in (100..=5000).step_by(100) {
            let now = start + elapsed;
            // Depart for one tick and rejoin with the same GUID before impact.
            let away = leave && launched == Some(now - 100);
            let present = if away { &players[..1] } else { &players[..] };
            for (_, _, packets) in run.tick_arena_enemies(present, now, 100) {
                for p in packets {
                    if p.len() < 12 || p[4..12] != elder.to_le_bytes() { continue; }
                    assert!(!dome_effect(&p, 5607), "a loose mana ball has no stop handle");
                    if p.starts_with(&[36, 0, 3, 0]) {
                        assert_eq!(p[12..20], 77_u64.to_le_bytes());
                        cast = true;
                    }
                    if p.starts_with(&[36, 0, 4, 0]) {
                        assert!(cast && launched.is_none());
                        assert_eq!(p[36..44], 77_u64.to_le_bytes());
                        assert_eq!(p[56..60], 1113_i32.to_le_bytes());
                        assert_eq!(p[118..122], 5607_i32.to_le_bytes());
                        launched = Some(now);
                    }
                    if p.starts_with(&[32, 0, 7, 0]) {
                        assert_eq!(now - launched.expect("hit without a bolt"), 600);
                        assert_eq!(p[20..28], 77_u64.to_le_bytes());
                        assert_ne!(p[28..32], [0; 4]);
                        impacts += 1;
                    }
                }
            }
            if launched.is_some() && sidestep { players[1].position[0] = aim[0] + 4.; }
            if launched.is_some_and(|t| now >= t + 800) { break; }
        }
        assert!(launched.is_some(), "no Mugwort launch");
        assert_eq!(impacts, i32::from(!sidestep && !leave), "sidestep={sidestep}, leave={leave}");
    }
}
fn camp_battle(id: u32) -> (EncounterEngine, Fight, u64) {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(id, at([0.; 3]), WARRIOR).unwrap();
    engine.on_zone_ready(WARRIOR, 2_000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    (engine, fight, 2_000)
}

#[test]
fn camp_lair_only_tyras_guards_release_her_and_the_reveal_finishes_before_the_exit() {
    let (mut game, fight, mut now) = camp_battle(14116);
    let (edmond, start) = actor(&fight, "edmond");
    let (tyra, at_tyra) = actor(&fight, "tyra");
    let robbie = actor(&fight, "robbie").0;
    let (boss, at_boss) = actor(&fight, "bigfoot");
    let mut opening = game.tick(start, WARRIOR, now + 100).unwrap().replies;
    now += 13_500;
    opening.extend(game.tick(start, WARRIOR, now).unwrap().replies);
    for line in [428938, 428939, 429144, 428940, 428941] {
        assert!(said(&opening, edmond, line), "missing Edmond line {line}");
    }
    for key in ["fire_1", "fire_2"] {
        let hit = warrior_kill_packets(&mut game, actor(&fight, key).0, &mut now);
        assert!(!said(&hit, tyra, 429142));
    }
    now += 500;
    assert!(said(&game.tick(at_tyra, WARRIOR, now).unwrap().replies, tyra, 428975));
    let first = warrior_kill_packets(&mut game, actor(&fight, "tyra_left").0, &mut now);
    assert!(!said(&first, tyra, 429142));
    let (right, at_right) = actor(&fight, "tyra_right");
    let mut last = warrior_kill_packets(&mut game, right, &mut now);
    now += 250;
    last.extend(game.tick(at_right, WARRIOR, now).unwrap().replies);
    assert!(said(&last, tyra, 429142));
    now += 3_100;
    assert!(said(&game.tick(at_tyra, WARRIOR, now).unwrap().replies, tyra, 429143));
    let mut reveal = warrior_kill_packets(&mut game, boss, &mut now);
    assert!(said(&reveal, robbie, 429240));
    assert!(!said(&reveal, edmond, 429246));
    for ms in [2_100, 10_100, 19_100, 29_900] {
        reveal.extend(game.tick(at_boss, WARRIOR, now + ms).unwrap().replies);
        assert!(!game.fight_run().unwrap().exit_is_open());
    }
    reveal.extend(game.tick(at_boss, WARRIOR, now + 35_000).unwrap().replies);
    let sequence: Vec<_> = reveal.iter().filter_map(|p| {
        let p = unframe(p);
        if !p.starts_with(&[15, 0, 4, 0]) { return None; }
        let who = u64::from_le_bytes(p[4..12].try_into().unwrap());
        if who != robbie && who != edmond { return None; }
        assert_eq!(&p[18..23], &[1, 0, 0, 0, 0], "white actor announcement");
        Some((who, i32::from_le_bytes(p[12..16].try_into().unwrap())))
    }).collect();
    assert_eq!(sequence, [
        (robbie, 429240), (edmond, 429246), (robbie, 429241),
        (robbie, 429242), (robbie, 429243), (edmond, 429248),
        (robbie, 429244), (robbie, 429245), (edmond, 429249), (edmond, 429250),
    ]);
    take_dungeon_exit(&mut game, &fight, now + 35_000);
}

#[test]
fn camp_defender_celebrates_the_last_counselor_not_a_robbie_reveal() {
    let (mut game, fight, mut now) = camp_battle(14115);
    let (bigfoot, here) = actor(&fight, "bigfoot");
    for (who, line) in [(bigfoot, 429392), (actor(&fight, "edmond").0, 429387), (bigfoot, 429393)] {
        now += 2_100;
        assert!(said(&game.tick(here, WARRIOR, now).unwrap().replies, who, line), "{line}");
    }
    for key in ["tyra", "edmond", "jake", "kaela"] {
        let hit = warrior_kill_packets(&mut game, actor(&fight, key).0, &mut now);
        assert_eq!(said(&hit, bigfoot, 429412), key == "kaela");
    }
    assert!(game.fight_run().unwrap().exit_is_open());
    assert!(said(&game.tick(here, WARRIOR, now + 2_100).unwrap().replies, bigfoot, 429413));
    let exit = game.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 6_000).unwrap();
    assert!(said(&exit.replies, bigfoot, 429414));
    assert_eq!(exit.win_completed, Some(14115));
}

#[test]
fn mugwort_retreats_twice_and_the_last_farewell_precedes_the_exit() {
    let (mut engine, fight, mut now) = enter_dungeon(14023);
    let boss = actor(&fight, "boss").0;
    let hide = [vec![32, 0, 9, 0], boss.to_le_bytes().to_vec(), vec![0]].concat();
    for key in ["first", "middle", "boss"] {
        assert_eq!(engine.fight_run().unwrap().alive("actor:boss"), u32::from(key == "boss"));
        let lethal = warrior_kill_packets(&mut engine, actor(&fight, key).0, &mut now);
        assert!(!lethal.contains(&hide));
        assert!(!engine.fight_run().unwrap().exit_is_open());
    }
    let at = actor(&fight, "boss").1;
    // A new session may have a much younger clock than the fight. Reconnect
    // partway through the farewell, then again just before the exit opens.
    let run = engine.fight_run().unwrap();
    let before = run.score(now).seconds;
    let saved = serde_json::to_vec(&run.save()).unwrap();
    let mut resumed = director::Run::restore(&fight, &serde_json::from_slice(&saved).unwrap(), 50).unwrap();
    assert_eq!(resumed.score(50).seconds, before);
    director::tick(&mut resumed, 9_950, &mut Vec::new());
    assert!(!resumed.exit_is_open());
    let mut again = director::Run::restore(&fight, &resumed.save(), 0).unwrap();
    director::tick(&mut again, 99, &mut Vec::new());
    assert!(!again.exit_is_open());
    director::tick(&mut again, 100, &mut Vec::new());
    assert!(again.exit_is_open());
    assert_eq!(again.score(100).seconds, before + 10);

    let farewell = engine.tick(at, WARRIOR, now + 9_900).unwrap();
    assert!(!farewell.replies.contains(&hide));
    assert!(!engine.fight_run().unwrap().exit_is_open());
    let clear = engine.tick(at, WARRIOR, now + 10_100).unwrap();
    assert_eq!(clear.replies.iter().filter(|p| **p == hide).count(), 1);
    assert!(clear.facts.contains(&FightFact::Cleared { fight: 14023 }));
    let run = engine.fight_run().unwrap();
    assert!(run.exit_is_open());
    let (_, kills, required) = run.goal("bonus").unwrap();
    assert!(kills < required, "three Elder encounters are not the optional full clear");
    take_dungeon_exit(&mut engine, &fight, now + 10_100);
}

fn talk_in_run(e: &mut EncounterEngine, fight: &Fight, key: &str, now: &mut u64) {
    let (guid, pos) = actor(fight, key);
    *now += 500;
    e.handle(&click(guid), 77, pos, WARRIOR, *now).unwrap();
}

#[test]
fn tanglewood_nests_show_health_before_the_first_shot() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14039, at([0.; 3]), WARRIOR).unwrap();
    let ready = engine.on_zone_ready(WARRIOR, 1000).unwrap();
    let fight = engine.fight_run().unwrap().definition();
    for i in 1..=4 {
        let guid = actor(fight, &format!("nest_{i}")).0;
        let nest = combat_plate(&ready.replies, guid);
        assert_eq!(nest.name_string_id, 422923, "Nibbler Nest");
    }
}

#[test]
fn tanglewood_fifth_lookout_can_give_soke_wristguards_before_the_trials_finish() {
    let mut engine = shipped_engine();
    let ninja = 2;
    engine.set_player_guid(77);
    engine.set_player_job(ninja, 20);
    engine.begin(14039, at([0.; 3]), ninja).unwrap();
    engine.on_zone_ready(ninja, 1000).unwrap();
    let fight = engine.fight_run().unwrap().definition().clone();
    for i in 1..=4 {
        let (guid, pos) = actor(&fight, &format!("lookout_{i}"));
        let out = engine.handle(&click(guid), 77, pos, ninja, 1000 + i * 500).unwrap();
        assert!(out.rewards.is_empty());
    }
    let (guid, pos) = actor(&fight, "lookout_5");
    let mut wristguards = false;
    for now in 3500..3506 {
        let mut visit = engine.clone();
        let out = visit.handle(&click(guid), 77, pos, ninja, now).unwrap();
        let gear: Vec<_> = out.rewards.iter().flat_map(|r| r.items.iter().copied()).collect();
        assert!(matches!(gear.as_slice(), [(76256..=76261, 1)]), "{gear:?}");
        wristguards |= gear[0].0 == 76258;
        assert!(!visit.fight_run().unwrap().exit_is_open());
        assert!(visit.handle(&click(guid), 77, pos, ninja, now + 500).unwrap().rewards.is_empty());
        assert!(visit.on_zone_ready(ninja, now + 1000).unwrap().rewards.is_empty());
    }
    assert!(wristguards, "mnlp1o5Bj-E at 214s");
}

#[test]
fn tanglewood_fireballs_hit_on_the_palisade_ramp_not_the_dirt_road() {
    let (mut engine, fight, now) = enter_dungeon(14039);
    engine.toggle_god();
    let rollers = ["boulder_1", "boulder_2", "boulder_3", "boulder_4"]
        .map(|key| actor(&fight, key).0);
    // Independent player locations from the two filmed approaches and the lower nest road.
    for (pos, exposed) in [
        ([424.7, -53.4, 437.1], true),
        ([437.8, -53.3, 428.8], true),
        ([420., -71.5, 419.], false),
    ] {
        let mut run = engine.clone();
        let mut hits = 0;
        for ms in (100..=2200).step_by(100) {
            let tick = run.tick(pos, WARRIOR, now + ms).unwrap();
            for p in &tick.replies {
                if p.starts_with(&[32, 0, 7, 0]) && rollers.contains(&u64::from_le_bytes(p[4..12].try_into().unwrap())) {
                    assert!(u32::from_le_bytes(p[28..32].try_into().unwrap()) > 0);
                    hits += 1;
                }
            }
        }
        assert_eq!(hits > 0, exposed, "fireball contact at {pos:?}");
    }
}

#[test]
fn tanglewood_orders_gate_each_trial_and_boulders_descend_out_of_phase() {
    let (mut engine, fight, mut now) = enter_dungeon(14039);
    let at = fight.place.arrive;
    engine.tick(at, WARRIOR, now + 100).unwrap();
    let packets = engine.tick(at, WARRIOR, now + 350).unwrap().replies;
    let y = |key| {
        let id = actor(&fight, key).0;
        let p = packets.iter().find(|p| p.starts_with(&[125, 0]) && p[2..10] == id.to_le_bytes()).unwrap();
        f32::from_le_bytes(p[14..18].try_into().unwrap())
    };
    let rollers = ["boulder_1", "boulder_2", "boulder_3", "boulder_4"];
    assert!(rollers.windows(2).all(|pair| y(pair[0]) > y(pair[1])));
    // 4yBJN2HL04o 74s: four moving orange fireballs, not four stacked spawn points.
    // Put a floor under the first emitter. Rejoining must not bury half the flame.
    let [x, _, z] = actor(&fight, rollers[0]).1;
    let road_y = y(rollers[0]) - 0.6;
    let road = terrain::surface([x - 8., z - 8.], [x + 8., z + 8.], 1., |_, _| road_y);
    let dir = scratch::Scratch::new("tanglewood-road");
    fs::write(dir.path().join(format!("zone_{}.hgt", fight.place.zone)), road.to_bytes()).unwrap();
    let terrain = osfr_tools::terrain::Terrain::load(dir.path()).unwrap();
    engine.set_terrain(Some(std::sync::Arc::new(terrain)));
    let rejoined = engine.on_zone_ready(WARRIOR, now + 400).unwrap();
    engine.set_terrain(None);
    for key in rollers {
        let guid = actor(&fight, key).0;
        let spawn = quest_marker_packets::spawn_index(&rejoined.replies, guid).unwrap();
        let npc = osfr_tools::startup_world::parse_add_npc(&rejoined.replies[spawn]).unwrap();
        assert_eq!((npc.model_id, npc.hide_nameplate, npc.unknown_flag_41), (271, 1, 0));
        let movement = packets.iter().find(|p| p.starts_with(&[125, 0]) && p[2..10] == guid.to_le_bytes()).unwrap();
        assert_eq!(npc.position[0], f32::from_le_bytes(movement[10..14].try_into().unwrap()));
        assert_eq!(npc.position[1], y(key), "fireball jumped on rejoin");
        assert!(rejoined.replies[spawn + 1..].iter().any(|p| p.starts_with(&[35, 0, 41, 0])
            && p[4..12] == guid.to_le_bytes() && p[16..20] == 5483_i32.to_le_bytes()));
    }
    assert_eq!(engine.fight_run().unwrap().alive("training"), 0);
    talk_in_run(&mut engine, &fight, "commander", &mut now);
    for i in 1..=5 {
        rescue_once(&mut engine, &fight, &format!("lookout_{i}"), &mut now, i);
    }
    for key in ["soldier_1", "soldier_2", "soldier_3", "soldier_4", "soldier_5", "soldier_6", "archer_1"] {
        warrior_kill(&mut engine, actor(&fight, key).0, &mut now);
    }
    assert_eq!(engine.fight_run().unwrap().alive("escaped"), 0);
    for key in ["return_commander", "chef"] { talk_in_run(&mut engine, &fight, key, &mut now); }
    for i in 1..=6 { warrior_kill(&mut engine, actor(&fight, &format!("boar_{i}")).0, &mut now); }
    talk_in_run(&mut engine, &fight, "return_chef", &mut now);
    // Let the chef finish speaking before crossing the forge trigger.
    now += 4500;
    engine.tick(actor(&fight, "return_chef").1, WARRIOR, now).unwrap();
    now += 6000;
    engine.tick(fight.points["anvil"][0], WARRIOR, now).unwrap();
    warrior_kill(&mut engine, actor(&fight, "brix").0, &mut now);
    now += 6000;
    engine.tick(fight.points["challenge"][0], WARRIOR, now).unwrap();
    let boss = actor(&fight, "boss").0;
    let passed = warrior_kill_packets(&mut engine, boss, &mut now);
    assert!(said(&passed, boss, 91781));
    for key in rollers {
        let guid = actor(&fight, key).0.to_le_bytes();
        assert!(passed.iter().any(|p| p.starts_with(&[35, 0, 42, 0]) && p[4..12] == guid));
        assert!(passed.iter().any(|p| p.starts_with(&[35, 0, 3, 0]) && p[6..14] == guid));
    }
    assert!(passed.iter().any(|p| p.starts_with(&[35, 0, 28, 0]) && p[4..12] == boss.to_le_bytes()
        && p[12..16] == 2_i32.to_le_bytes()));
    assert!(!passed.iter().any(|p| p.starts_with(&[35, 0, 3, 0]) && p[6..14] == boss.to_le_bytes()));
    let reload = engine.on_zone_ready(WARRIOR, now + 250).unwrap();
    let spawn = quest_marker_packets::spawn_index(&reload.replies, boss).unwrap();
    let commander = osfr_tools::startup_world::parse_add_npc(&reload.replies[spawn]).unwrap();
    assert_eq!((commander.name_string_id, commander.disposition), (90308, 2));
    for key in rollers {
        assert!(quest_marker_packets::spawn_index(&reload.replies, actor(&fight, key).0).is_none());
    }
    assert!(!reload.replies.iter().any(|p| p.starts_with(&[35, 0, 5, 0]) && p[4..12] == boss.to_le_bytes()));
    assert!(reload.rewards.is_empty());
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn trail_of_betrayal_marks_oakhearts_shaman_apart_from_the_summoners() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 15);
    engine.begin(13050, at([-546.12, -39.05, 2591.94]), WARRIOR).unwrap();
    for now in [2000, 2500] {
        let ready = engine.on_zone_ready(WARRIOR, now).unwrap();
        let fight = engine.fight_run().unwrap().definition();
        // Only the Shaman carries a Magic Pouch. All six casters share one model.
        let shaman = combat_plate(&ready.replies, actor(fight, "ramp_1").0);
        assert_eq!((shaman.model_id, shaman.name_string_id), (168, 38253));
        for key in ["south_1", "west_1", "spur_1", "ridge_1", "rise_1"] {
            let npc = enemy_with_health(&ready.replies, actor(fight, key).0);
            assert_eq!((npc.model_id, npc.name_string_id), (168, 15623), "{key}");
            assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (0, 0), "{key}");
        }
    }
}

#[test]
fn trail_of_betrayal_sergeants_lead_the_road_pull_and_the_fork_waits() {
    let (mut engine, fight, mut now) = enter_dungeon(13050);
    let group = |prefix, count| (1..=count)
        .map(|i| actor(&fight, &format!("{prefix}_{i}")).0).collect::<Vec<_>>();
    let gate = group("gate", 8);
    let rear = group("road", 4);
    let fork = group("fork", 5);
    let mut moved = std::collections::BTreeSet::new();
    let mut watch = |pos| {
        for _ in 0..8 {
            now += 250;
            for p in engine.tick(pos, WARRIOR, now).unwrap().replies {
                if p.starts_with(&[125, 0]) {
                    moved.insert(u64::from_le_bytes(p[2..10].try_into().unwrap()));
                }
            }
        }
        let count = |group: &[u64]| group.iter().filter(|id| moved.contains(*id)).count();
        (count(&gate[..2]), count(&gate[2..]), count(&rear), moved.contains(&fork[0]), count(&fork))
    };
    // Cumulative pulls along r6Or58Gq3co, not the number still walking at the end of each stop.
    assert_eq!(watch([203.3, 30.4, 157.3]), (0, 0, 0, false, 0), "first bend");
    assert_eq!(watch([187.2, 32.4, 151.4]), (2, 0, 0, false, 0), "Sergeants at 40s");
    assert_eq!(watch([175.5, 33., 148.5]).1, 6, "both flanks at 42s");
    assert_eq!(watch([172.5, 33., 147.]).2, 4, "rear guards by 44s");
    assert_eq!(watch([153.46, 33.6, 160.21]).4, 0, "fork still guarding supplies at 60s");
    assert!(watch([149.06, 34., 171.96]).3, "fork Sergeant at 62s");
    assert_eq!(watch([145., 35., 177.]).4, 5, "no guard stranded behind the brazier");
}

#[test]
fn trail_of_betrayal_web_wall_has_three_bows_behind_two_melee_guards() {
    let (mut engine, fight, now) = enter_dungeon(13050);
    // r6Or58Gq3co 78–86 s: count the live pack by location, not authored slot names.
    let mut bows = std::collections::BTreeSet::new();
    let mut guards = 0;
    for (guid, [x, y, z], _) in engine.standing_enemies() {
        if !(198.0..215.0).contains(&x) || !(190.0..214.0).contains(&z) { continue; }
        assert!((43.0..46.0).contains(&y));
        let slot = fight.roster.iter().enumerate().find(|(i, _)| fight.guid(Some(*i)) == guid).unwrap().1;
        match fight.resolved[&slot.kind].model_id {
            183 if x > 205.0 => { bows.insert(guid); }
            314 if x < 205.0 => guards += 1,
            model => panic!("unexpected web guard {model} at {x}/{z}"),
        }
    }
    assert_eq!((bows.len(), guards), (3, 2));
    assert_trail_volley(&mut engine, now, [199., 44., 199.], bows);
}

#[test]
fn trail_of_betrayal_second_road_keeps_the_archer_line_separate_from_the_rock_pair() {
    let (mut engine, _, now) = enter_dungeon(13050);
    let mut bows = std::collections::BTreeSet::new();
    for (guid, [x, _, z], _) in engine.standing_enemies() {
        if (108.0..116.0).contains(&x) && (222.0..232.0).contains(&z) {
            bows.insert(guid);
        }
    }
    assert_eq!(bows.len(), 4, "r6Or58Gq3co 166s");
    for t in (100..=2000).step_by(100) {
        engine.tick([139., 48., 236.5], WARRIOR, now + t).unwrap();
    }
    let mut pair = 0;
    for (guid, [x, _, z], _) in engine.standing_enemies() {
        if bows.contains(&guid) { assert!(x < 116., "bow carrier pulled with the rock guards"); }
        if (136.0..144.0).contains(&x) && (231.0..241.0).contains(&z) { pair += 1; }
    }
    assert_eq!(pair, 2);
    assert_trail_volley(&mut engine, now + 2000, [123., 50., 228.], bows);
}

#[test]
fn trail_of_betrayal_hill_and_tower_archers_fire_from_their_own_ranks() {
    // 3aNVByt_RuQ 8–28s: two trios by the tree. 34–40s: five on the Summoner's right.
    for (speaker, line, approach, target, expected) in [
        ("hill_1", 79062, [70., 65.6, 187.], [57., 65.6, 178.], 6),
        ("west_2", 78527, [7., 65., 168.], [-7., 65., 158.], 5),
        ("ridge_2", 78527, [147.6, 49.756, 39.5], [162., 50.1, 34.], 2),
    ] {
        let (mut engine, fight, now) = enter_dungeon(13050);
        let mut bows = std::collections::BTreeSet::new();
        for (i, slot) in fight.roster.iter().enumerate() {
            if fight.resolved[&slot.kind].model_id == 183
                && (slot.spot[0] - target[0]).abs() < 12. && (slot.spot[2] - target[2]).abs() < 12.
            {
                bows.insert(fight.guid(Some(i)));
            }
        }
        assert_eq!(bows.len(), expected, "{speaker}");
        let guid = actor(&fight, speaker).0;
        let mut calls = 0;
        for t in (100..=2000).step_by(100) {
            let out = engine.tick(approach, WARRIOR, now + t).unwrap();
            calls += usize::from(said(&out.replies, guid, line));
        }
        assert_eq!(calls, 1, "{speaker}");
        assert_trail_volley(&mut engine, now + 2000, target, bows);
    }
}

#[test]
fn trail_of_betrayal_chest_detour_leaves_the_rock_guard_for_the_return() {
    let (mut engine, fight, mut now) = enter_dungeon(13050);
    let rock = actor(&fight, "trail_3").0;
    let trio = ["detour_1", "detour_2", "detour_3"].map(|key| actor(&fight, key).0);
    let mut moved = std::collections::BTreeSet::new();
    // 3aNVByt_RuQ 82–98s and 138–140s: the side pull is not the last rock guard.
    let mut approach = |pos| {
        for _ in 0..8 {
            now += 250;
            for p in engine.tick(pos, WARRIOR, now).unwrap().replies {
                if p.starts_with(&[125, 0]) {
                    moved.insert(u64::from_le_bytes(p[2..10].try_into().unwrap()));
                }
            }
        }
        (trio.iter().filter(|id| moved.contains(*id)).count(), moved.contains(&rock))
    };
    approach([22., 68., 94.]);
    assert_eq!(approach([31., 67., 91.]), (0, false));
    approach([49., 66., 92.]);
    assert_eq!(approach([54., 66., 97.]), (3, false));
    approach([64., 66., 111.]);
    assert_eq!(approach([52., 66., 93.]), (3, false));
    assert_eq!(approach([48., 66., 75.]), (3, true));
}

fn assert_trail_volley(
    engine: &mut EncounterEngine, now: u64, player: [f32; 3], mut bows: std::collections::BTreeSet<u64>,
) {
    for t in (100..=4000).step_by(100) {
        for p in engine.tick(player, WARRIOR, now + t).unwrap().replies {
            if p.starts_with(&[36, 0, 4, 0]) && p.windows(20).any(|w| w == b"arrow_projectile.adr") {
                bows.remove(&u64::from_le_bytes(p[4..12].try_into().unwrap()));
            }
        }
        if bows.is_empty() { break; }
    }
    assert!(bows.is_empty(), "no arrows from {bows:?}");
}

#[test]
fn trail_of_betrayal_first_tower_faces_the_road_with_bows_on_both_flanks() {
    let mut engine = shipped_engine();
    engine.set_player_job(WARRIOR, 20);
    engine.begin(13050, at([0.; 3]), WARRIOR).unwrap();
    let ready = engine.on_zone_ready(WARRIOR, 0).unwrap();
    let mut rows = [0; 5];
    let mut bend = [0; 3];
    let mut web_guards = 0;
    for p in ready.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0])) {
        let npc = osfr_tools::startup_world::parse_add_npc(p).unwrap();
        let [x, y, z, _] = npc.position;
        let [dx, _, dz, _] = npc.rotation;
        if (193.0..211.0).contains(&x) && (145.0..162.0).contains(&z) {
            // The road projects along -X/-Z. No guard belongs across the fire on the right.
            assert!(0.615 * (x - 208.7) - 0.788 * (z - 153.4) < 0.);
            assert!(dx > 0. && dz > 0., "bend guard facing away");
            let behind = 0.788 * (x - 202.7) + 0.615 * (z - 154.6) < -2.;
            match (behind, npc.model_id) {
                (true, _) => bend[0] += 1,
                (false, 314) => bend[1] += 1,
                (false, 77) if npc.name_string_id == 15940 => bend[2] += 1,
                _ => panic!("unexpected first bend guard at {:?}", npc.position),
            }
        }
        if (198.0..215.0).contains(&x) && (190.0..214.0).contains(&z) {
            assert!(dx < -0.5, "web guard looking away from the brazier");
            web_guards += 1;
        }
        if !(178.0..204.0).contains(&x) || !(242.0..265.0).contains(&z) { continue; }
        assert!((44.8..46.5).contains(&y) && dz < -0.8, "guard facing away or off the road: {:?}", npc.position);
        match npc.model_id {
            183 if x < 187. => rows[0] += 1,
            183 if x > 197. => rows[1] += 1,
            168 if z > 260. => rows[2] += 1,
            77 if npc.name_string_id == 15940 && z > 256. => rows[3] += 1,
            77 | 166 | 167 if (252.0..256.0).contains(&z) => rows[4] += 1,
            model => panic!("unexpected tower defender: {model} at {:?}", npc.position),
        }
    }
    assert_eq!(bend, [3, 2, 1]);
    assert_eq!(web_guards, 5);
    assert_eq!(rows, [2, 2, 1, 1, 3]);
}

#[test]
fn trail_of_betrayal_walking_away_or_closing_the_second_page_does_not_start_the_escort() {
    let (mut engine, fight, mut now) = enter_dungeon(13050);
    let (guid, pos) = actor(&fight, "sentry");
    let away = [pos[0] + 30., pos[1], pos[2]];
    let more = |id: u32| [vec![26, 0, 6, 0], id.to_le_bytes().to_vec()].concat();
    for finish_at in [away, pos] {
        now += 1000;
        let mut act = |packet: &[u8], at| engine.handle(packet, 77, at, WARRIOR, now).unwrap();
        assert_eq!(act(&click(guid), pos).dialogue, Some((guid, 15637)));
        assert_eq!(act(&more(15637), pos).dialogue, Some((guid, 15709)));
        act(&[26, 0, 4, 0], pos); // client echo
        if finish_at == pos {
            act(&[26, 0, 4, 0], pos); // player cancellation
        }
        act(&more(15709), finish_at);
        assert_eq!(engine.fight_run().unwrap().goal("sentry").unwrap().1, 0);
    }
}

fn read_trail_briefing(
    engine: &mut EncounterEngine, fight: &Fight, now: &mut u64,
    key: &str, goal: &str, pages: [u32; 2],
) {
    let (guid, pos) = actor(fight, key);
    *now += 500;
    let mut step = engine.handle(&click(guid), 77, pos, WARRIOR, *now).unwrap();
    for text in pages {
        assert_eq!(step.dialogue, Some((guid, text)));
        *now += 8000;
        engine.tick(pos, WARRIOR, *now).unwrap();
        assert_eq!(engine.fight_run().unwrap().goal(goal).unwrap().1, 0);
        assert_eq!(engine.fight_run().unwrap().alive("actor:boss"), 0);
        let more = [vec![26, 0, 6, 0], text.to_le_bytes().to_vec()].concat();
        step = engine.handle(&more, 77, pos, WARRIOR, *now).unwrap();
        assert_eq!(step.replies[0], [26, 0, 4, 0]);
        engine.handle(&[26, 0, 4, 0], 77, pos, WARRIOR, *now + 1).unwrap();
    }
    assert_eq!(step.dialogue, None);
    assert_eq!(engine.fight_run().unwrap().goal(goal).unwrap().1, 1);
}

#[test]
fn trail_of_betrayal_four_captures_then_betrayal_with_orders_still_optional() {
    let (mut engine, fight, mut now) = enter_dungeon(13050);
    read_trail_briefing(&mut engine, &fight, &mut now, "sentry", "sentry", [15637, 15709]);
    let leader = actor(&fight, "captain_1");
    let mut at = leader.1;
    for i in 1..=4 {
        let goal = format!("tower_{i}");
        for _ in 0..650 {
            now += 250;
            let result = engine.tick(at, WARRIOR, now).unwrap();
            for p in &result.replies {
                if p.starts_with(&[125, 0]) && p[2..10] == leader.0.to_le_bytes() {
                    at = [10, 14, 18].map(|j| f32::from_le_bytes(p[j..j+4].try_into().unwrap()));
                }
            }
            if engine.fight_run().unwrap().goal(&goal).unwrap().1 == 1 { break; }
        }
        assert_eq!(engine.fight_run().unwrap().goal(&goal).unwrap().1, 1, "{goal}");
        assert_eq!(engine.fight_run().unwrap().alive("actor:boss"), 0);
        if i == 3 {
            // dRti6qqY4G0 4s: the column secures the bend before reaching the Summoner.
            assert!((at[0] - 140.).hypot(at[2] - 38.) < 6., "third capture at {at:?}");
        }
        let speaker = actor(&fight, &format!("captain_{i}")).0;
        now += 1250;
        let calls = engine.tick(at, WARRIOR, now).unwrap();
        let run = engine.fight_run().unwrap();
        assert_eq!(said(&calls.replies, speaker, 421635), run.life(speaker) == Some(director::Life::Alive));
        if i == 2 {
            assert!(said(&calls.replies, actor(&fight, "archer_2").0, 78693));
        }
        assert!(!calls.replies.iter().any(|p| dome_effect(p, 55)));
        now += 750;
        let healed = engine.tick(at, WARRIOR, now).unwrap();
        for n in 1..=4 {
            let captain = actor(&fight, &format!("captain_{n}")).0;
            let live = engine.fight_run().unwrap().life(captain) == Some(director::Life::Alive);
            let hearts = healed.replies.iter()
                .filter(|p| dome_effect(p, 55) && p[4..12] == captain.to_le_bytes()).count();
            assert_eq!(hearts, usize::from(live), "tower {i}, captain {n}");
        }
    }
    let traitor = actor(&fight, "traitor").0;
    now += 3500;
    let warning = engine.tick(at, WARRIOR, now).unwrap();
    assert!(said(&warning.replies, traitor, 90010));
    read_trail_briefing(&mut engine, &fight, &mut now, "traitor", "betrayal", [90011, 90013]);
    now += 4500;
    engine.tick(at, WARRIOR, now).unwrap();
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    assert!(engine.fight_run().unwrap().exit_is_open());
    for i in 1..=4 { rescue_once(&mut engine, &fight, &format!("orders_{i}"), &mut now, i); }
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn treeleaf_seedlings_require_engaging_arboreants_and_not_the_boss() {
    let (mut engine, fight, mut now) = enter_dungeon(14067);
    for i in 1..=7 {
        let spot = actor(&fight, &format!("arboreant_{i}")).1;
        for _ in 0..44 {
            now += 250;
            engine.tick(spot, WARRIOR, now).unwrap();
        }
    }
    let seedlings: Vec<_> = fight.roster.iter().enumerate().filter(|(_, a)| a.definition_id == 1406704)
        .map(|(i, _)| fight.guid(Some(i))).collect();
    let live: Vec<_> = engine.standing_enemies().into_iter().filter(|e| seedlings.contains(&e.0)).collect();
    assert_eq!(live.len(), 56);
    for (id, _, _) in live.into_iter().take(50) { warrior_kill(&mut engine, id, &mut now); }
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 50);
    assert!(!engine.fight_run().unwrap().exit_is_open());
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn vale_first_contact_shows_full_strip_for_either_target_before_the_ward_breaks() {
    for first in ["boss", "sentinel"] {
        let (mut engine, fight, mut now) = enter_dungeon(13052);
        let (boss, pos) = actor(&fight, "boss");
        let full = remaining_health(&engine, boss);
        let bar = |p: &&Vec<u8>| p.starts_with(&[32, 0, 9, 0]) && p[4..12] == boss.to_le_bytes();
        now += 250;
        let warning = engine.tick(pos, WARRIOR, now).unwrap();
        assert!(warning.replies.iter().filter(bar).next().is_none());
        let (target, at) = actor(&fight, first);
        now += 850;
        let contact = engine.attack(target, at, WARRIOR, 0, now).unwrap();
        assert!(contact.replies.iter().filter(bar).map(|p| p[12]).eq([1]), "{first}");
        assert_eq!(remaining_health(&engine, boss), full);
        now += 850;
        let blocked = engine.attack(boss, pos, WARRIOR, 0, now).unwrap();
        assert!(blocked.replies.iter().filter(bar).next().is_none());
        assert_eq!(remaining_health(&engine, boss), full);
        now += 100;
        let rejoin = engine.on_zone_ready(WARRIOR, now).unwrap();
        assert!(rejoin.replies.iter().filter(bar).map(|p| p[12]).eq([1]));
        warrior_kill(&mut engine, actor(&fight, "sentinel").0, &mut now);
        now += 850;
        let unblocked = engine.attack(boss, pos, WARRIOR, 0, now).unwrap();
        assert!(remaining_health(&engine, boss) < full);
        assert!(unblocked.replies.iter().filter(bar).next().is_none());
    }
}

#[test]
fn vale_fire_columns_leave_a_clear_window_at_sustained_melee_range() {
    let mut e = shipped_engine();
    e.load_behaviours(&content_dir().join("behaviours.json")).unwrap();
    e.prepare_fights().unwrap();
    e.set_player_guid(77);
    e.set_player_job(WARRIOR, 20);
    e.begin(13052, at([0.; 3]), WARRIOR).unwrap();
    e.on_zone_ready(WARRIOR, 2000).unwrap();
    e.toggle_god();
    let (_, pos) = actor(e.fight_run().unwrap().definition(), "boss");
    let mut columns = Vec::new();
    let mut active = None;
    for t in (2250..=47500).step_by(250) {
        let tick = e.tick(pos, WARRIOR, t).unwrap();
        for p in &tick.replies {
            assert!(!dome_effect(p, 5593), "35/16 leaves an unbounded pillar");
            if p.starts_with(&[35, 0, 41, 0]) && p[16..20] == 5593_i32.to_le_bytes() {
                let owner = u64::from_le_bytes(p[4..12].try_into().unwrap());
                let prop = tick.replies.iter().find(|q| q.starts_with(&[35, 0, 2, 0])
                    && q[4..12] == owner.to_le_bytes()).expect("stationary pillar owner");
                let npc = osfr_tools::startup_world::parse_add_npc(prop).unwrap();
                assert_eq!((npc.model_id, npc.hide_nameplate, npc.unknown_flag_41), (271, 1, 0));
                assert!(active.replace((owner, t)).is_none(), "overlapping orange casts");
                columns.push(t);
            }
            if let Some((owner, start)) = active
                && p.starts_with(&[35, 0, 42, 0]) && p[4..12] == owner.to_le_bytes()
            {
                assert_eq!(t - start, 5000);
                assert!(tick.replies.iter().any(|q| q.starts_with(&[35, 0, 3, 0])
                    && q[6..14] == owner.to_le_bytes()));
                active = None;
            }
        }
    }
    assert_eq!(active, None);
    assert!(columns.len() >= 2 && columns.windows(2).all(|p| (16_000..=24_000).contains(&(p[1] - p[0]))),
        "n5B-UbM6Rco 46–104s; observed casts {columns:?}");
}

#[test]
fn vale_blue_pillar_stays_on_the_floor_until_its_hound_dies() {
    let mut e = shipped_engine();
    e.load_behaviours(&content_dir().join("behaviours.json")).unwrap();
    e.prepare_fights().unwrap();
    e.set_player_guid(77);
    e.set_player_job(WARRIOR, 20);
    e.begin(13052, at([0.; 3]), WARRIOR).unwrap();
    e.on_zone_ready(WARRIOR, 2000).unwrap();
    e.toggle_god();
    let (hound, pos) = actor(e.fight_run().unwrap().definition(), "underpass_4");
    for mut now in (2250..=12000).step_by(250) {
        let tick = e.tick(pos, WARRIOR, now).unwrap();
        let Some(tag) = tick.replies.iter().find(|p| p.starts_with(&[35, 0, 41, 0])
            && p[16..20] == 5123_i32.to_le_bytes()) else { continue };
        let owner = &tag[4..12];
        assert_ne!(owner, hound.to_le_bytes());
        let ready = e.on_zone_ready(WARRIOR, now + 10).unwrap();
        assert!(ready.replies.contains(tag));
        let death = warrior_kill_packets(&mut e, hound, &mut now);
        assert!(death.iter().any(|p| p.starts_with(&[35, 0, 42, 0]) && p[4..16] == tag[4..16]));
        assert!(death.iter().any(|p| p.starts_with(&[35, 0, 3, 0]) && &p[6..14] == owner));
        assert!(!e.on_zone_ready(WARRIOR, now + 10).unwrap().replies.contains(tag));
        return;
    }
    panic!("no blue pillar at the first Howling Fate-eater");
}

#[test]
fn vale_of_the_ancients_greater_hounds_interrupt_the_boss_twice() {
    let (mut engine, fight, mut now) = enter_dungeon(13052);
    now += 250;
    engine.tick(fight.points["pool"][0], WARRIOR, now).unwrap();
    let (boss, pos) = actor(&fight, "boss");
    warrior_kill(&mut engine, actor(&fight, "sentinel").0, &mut now);
    for wave in 1..=2 {
        for _ in 0..120 {
            now += 700;
            engine.attack(boss, pos, WARRIOR, 0, now).unwrap();
            engine.tick(pos, WARRIOR, now).unwrap();
            if engine.fight_run().unwrap().alive("greater") > 0 { break; }
        }
        assert_eq!(engine.fight_run().unwrap().alive("greater"), 2, "summon {wave}");
        for side in ["left", "right"] {
            warrior_kill(&mut engine, actor(&fight, &format!("{side}_{wave}")).0, &mut now);
        }
    }
    warrior_kill(&mut engine, boss, &mut now);
    assert!(engine.fight_run().unwrap().exit_is_open());
    for i in 1..=9 { warrior_kill(&mut engine, actor(&fight, &format!("artifact_{i}")).0, &mut now); }
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 9);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn cobblestone_showdown_defeating_mac_opens_the_door_before_the_win() {
    let (mut engine, fight, mut now) = enter_dungeon(14117);
    warrior_kill(&mut engine, actor(&fight, "mac").0, &mut now);
    walk_to_prompt(&mut engine, &fight, WARRIOR, now);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn misty_mountain_tablets_and_hermit_are_independent_of_the_shrine() {
    let (mut engine, fight, mut now) = enter_dungeon(14047);
    for (i, key) in ["fork_tablet", "tree_tablet", "cave_tablet", "overlook_tablet"].iter().enumerate() {
        rescue_once(&mut engine, &fight, key, &mut now, i as u32 + 1);
    }
    warrior_kill(&mut engine, actor(&fight, "hermit").0, &mut now);
    assert_eq!(engine.fight_run().unwrap().goal("main").unwrap().1, 0);
    let shrine = fight.points["shrine"][0];
    now += 100;
    engine.tick(shrine, WARRIOR, now).unwrap();
    assert_eq!(engine.fight_run().unwrap().alive("actor:boss"), 0);
    now += 14_000;
    engine.tick(shrine, WARRIOR, now).unwrap();
    assert_eq!(engine.fight_run().unwrap().alive("shrine_guard"), 5);
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    walk_to_prompt(&mut engine, &fight, WARRIOR, now);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn sweetwater_climb_permits_a_boss_rush_without_a_bear_kill() {
    for hunt in [false, true] {
        let (mut engine, fight, mut now) = enter_dungeon(14029);
        if hunt {
            warrior_kill(&mut engine, actor(&fight, "hungry").0, &mut now);
            assert!(!engine.fight_run().unwrap().exit_is_open());
        }
        let welcome = engine.tick(fight.points["summit"][0], WARRIOR, now + 100).unwrap();
        let boss = actor(&fight, "boss").0;
        assert!(captions(&welcome.replies, boss, 74525).eq([true]));
        warrior_kill(&mut engine, boss, &mut now);
        let run = engine.fight_run().unwrap();
        assert_eq!(run.goal("bonus").unwrap().1, u32::from(hunt));
        assert_eq!(run.alive("actor:hungry"), u32::from(!hunt));
        walk_to_prompt(&mut engine, &fight, WARRIOR, now);
        take_dungeon_exit(&mut engine, &fight, now);
    }
}

#[test]
fn snowy_canyon_only_the_ordered_sightings_release_the_sasquatch_bonus() {
    let (mut engine, fight, mut now) = enter_dungeon(14034);
    for (point, expected) in [("home", 0), ("rock", 0), ("ice_cave", 0), ("pine", 0), ("ice_cave", 0), ("home", 1)] {
        let at = fight.points[point][0];
        now += 500;
        engine.tick(at, WARRIOR, now).unwrap();
        now += 3500;
        engine.tick(at, WARRIOR, now).unwrap();
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, expected, "{point}");
    }
    assert!(!engine.fight_run().unwrap().exit_is_open());
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn snowy_canyon_dousing_needs_the_bucket_and_both_guards_in_either_order() {
    use osfr_tools::encounter::FightFact;
    for bucket_first in [true, false] {
        let (mut engine, fight, mut now) = enter_dungeon(14034);
        let tap = |e: &mut EncounterEngine, key: &str, now: &mut u64| {
            let (guid, pos) = actor(&fight, key);
            *now += 500;
            e.handle(&click(guid), 77, pos, WARRIOR, *now).unwrap().facts.iter()
                .filter(|f| matches!(f, FightFact::Freed { kind: 1403410, .. })).count()
        };
        assert_eq!(tap(&mut engine, "bonfire", &mut now), 0);
        if bucket_first { tap(&mut engine, "bucket", &mut now); }
        warrior_kill(&mut engine, actor(&fight, "hoard_1").0, &mut now);
        assert_eq!(tap(&mut engine, "bonfire_ready", &mut now), 0);
        warrior_kill(&mut engine, actor(&fight, "hoard_2").0, &mut now);
        if !bucket_first {
            assert_eq!(tap(&mut engine, "bonfire_ready", &mut now), 0);
            tap(&mut engine, "bucket", &mut now);
        }
        assert_eq!(tap(&mut engine, "bonfire_ready", &mut now), 1);
        assert_eq!(tap(&mut engine, "bonfire_ready", &mut now), 0);
        assert_eq!(engine.fight_run().unwrap().alive("actor:extinguished"), 1);
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    }
}

#[test]
fn tavern_cellar_changes_the_two_pupils_before_cal_can_attack() {
    let (mut engine, fight, mut now) = enter_dungeon(14043);
    for i in 1..=4 { rescue_once(&mut engine, &fight, &format!("rule_{i}"), &mut now, i); }
    let at = fight.points["practice"][0];
    let start = now + 100;
    for (elapsed, ducks, cal) in [(0, 0, 0), (10_000, 1, 0), (14_000, 2, 0), (18_000, 2, 0), (19_100, 0, 1)] {
        now = start + elapsed;
        engine.tick(at, WARRIOR, now).unwrap();
        let run = engine.fight_run().unwrap();
        assert_eq!(run.alive("ducks"), ducks, "{elapsed}");
        assert_eq!(run.alive("actor:boss"), cal, "{elapsed}");
    }
    assert_eq!(engine.fight_run().unwrap().alive("actor:teacher"), 0);
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn den_of_secrets_story_targets_are_not_the_rainbow_prism_or_exit() {
    use osfr_tools::quest_engine::{CharacterEligibility, QuestEngine, QuestEvent, QuestProgress, QuestStatus};
    const RAINBOW: u32 = 3_000_372;
    const STORY: u32 = 3_000_084;
    const WUGUNBUMP: u64 = 9_500_000_432;
    const SHAGGY: u64 = 9_500_000_424;
    let player = |member| CharacterEligibility {
        member, player_level: 20, nonmember_quest_limit: 30, member_quest_limit: 30, ..Default::default()
    };
    let mut state = QuestEngine::from_split_content(&content_dir(), 77, player(false), None).unwrap().state().clone();
    for id in [3_958_198, 3_000_083] {
        state.quests.insert(id, QuestProgress { status: QuestStatus::Completed, counts: Vec::new() });
    }
    let free = QuestEngine::from_split_content(&content_dir(), 77, player(false), Some(state.clone())).unwrap();
    assert!(!free.can_offer(RAINBOW, WUGUNBUMP));
    let mut journal = QuestEngine::from_split_content(&content_dir(), 77, player(true), Some(state)).unwrap();
    let (mut engine, fight, mut now) = enter_dungeon(13016);
    let (crystal, at) = actor(&fight, "prism");
    let begin = |engine: &mut EncounterEngine, journal: &QuestEngine| {
        let mut out = osfr_tools::encounter::EncounterOutcome::default();
        engine.enter_quest_fight(journal, 2100, &mut out);
        spawned(&out.replies)
    };
    let alive = |engine: &EncounterEngine, tag| engine.fight_run().unwrap().alive(tag);
    assert_eq!(alive(&engine, "kidnappers"), 0);
    assert_eq!(alive(&engine, "actor:prism"), 0);
    assert!(journal.offer(STORY, SHAGGY).changed && journal.accept(STORY).changed);
    begin(&mut engine, &journal);
    assert_eq!(alive(&engine, "kidnappers"), 2);
    assert_eq!(alive(&engine, "actor:prism"), 0);
    assert!(journal.offer(RAINBOW, WUGUNBUMP).changed && journal.accept(RAINBOW).changed);
    assert!(begin(&mut engine, &journal).contains(&crystal));
    assert!(begin(&mut engine, &journal).is_empty());
    let prism = FightFact::Goal { fight: 13016, goal: "prism_destroyed".into(), done: 1, of: 1 };
    let use_at = |e: &mut EncounterEngine, p, time| e.handle(&click(crystal), 77, p, WARRIOR, time).unwrap();
    assert!(!use_at(&mut engine, at, 2200).facts.contains(&prism));
    let defeat = |name: &str, engine: &mut EncounterEngine, journal: &mut QuestEngine, now: &mut u64| {
        let hit = finishing_blow(engine, actor(&fight, name).0, WARRIOR, now);
        for fact in hit.kills {
            journal.on_event(QuestEvent::Kill { fact }).unwrap();
        }
    };
    defeat("mayor", &mut engine, &mut journal, &mut now);
    defeat("gallery_shambler", &mut engine, &mut journal, &mut now);
    assert_eq!(journal.progress(RAINBOW).unwrap().counts, [0, 0, 1, 0, 0, 0]);
    assert_eq!(journal.progress(STORY).unwrap().counts, [0, 1, 0, 0]);
    for slot in fight.roster.iter().filter(|s| s.definition_id == 1301605).take(16) {
        defeat(&slot.key, &mut engine, &mut journal, &mut now);
    }
    defeat("boss", &mut engine, &mut journal, &mut now);
    assert!(engine.fight_run().unwrap().exit_is_open());
    assert_eq!(journal.progress(RAINBOW).unwrap().counts, [15, 0, 1, 1, 0, 0]);
    assert!(!use_at(&mut engine, [at[0] + 6., at[1], at[2]], now + 10).facts.contains(&prism));
    let used = use_at(&mut engine, at, now + 20);
    assert!(used.facts.contains(&prism));
    assert!(!use_at(&mut engine, at, now + 30).facts.contains(&prism));
    journal.on_event(QuestEvent::FightGoal { fight_id: 13016, goal: "prism_destroyed".into(), done: 1, of: 1 }).unwrap();
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    assert_eq!(journal.progress(RAINBOW).unwrap().counts, [15, 0, 1, 1, 1, 0]);
    let mut journal = QuestEngine::from_split_content(&content_dir(), 77, player(false), Some(journal.state().clone())).unwrap();
    defeat("yuriah", &mut engine, &mut journal, &mut now);
    assert_eq!(journal.progress(RAINBOW).unwrap().counts, [15, 1, 1, 1, 1, 0]);
    assert_eq!(journal.progress(STORY).unwrap().counts, [1, 1, 1, 0]);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn den_of_secrets_cells_are_not_pillars_and_a_fast_clear_skips_the_illusions() {
    let (mut engine, fight, mut now) = enter_dungeon(13016);
    rescue_once(&mut engine, &fight, "cage_1", &mut now, 0);
    assert_eq!(engine.fight_run().unwrap().alive("kind:prisoner"), 1);
    assert_eq!(engine.fight_run().unwrap().alive("actor:prisoner_1"), 1);
    for i in 1..=7 {
        warrior_kill(&mut engine, actor(&fight, &format!("pillar_{i}")).0, &mut now);
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, i);
        if i == 4 {
            let panel = engine.clone().on_zone_ready(WARRIOR, now + 100).unwrap();
            assert!(objective(&panel.replies, 1).contains(&(74909, 10)));
            assert!(objective(&panel.replies, 2).contains(&(74909, 4)));
        }
    }
    assert!(!engine.fight_run().unwrap().exit_is_open());
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    engine.tick(fight.exit_spot(), WARRIOR, now + 22000).unwrap();
    assert_eq!(engine.fight_run().unwrap().alive("illusions"), 0);
    take_dungeon_exit(&mut engine, &fight, now + 22000);
}

#[test]
fn jarvie_geomancer_heals_only_while_his_healers_live() {
    let (mut engine, fight, mut now) = enter_dungeon(14118);
    let (boss, pos) = actor(&fight, "boss");
    let left = actor(&fight, "healer_1").0;
    let right = actor(&fight, "healer_2").0;
    let wave = |engine: &EncounterEngine| engine.standing_enemies().into_iter()
        .map(|e| e.0).filter(|id| ![left, right, boss].contains(id)).collect::<Vec<_>>();
    assert_eq!(engine.fight_run().unwrap().alive("healers"), 2);
    for expected in [3, 1, 2] {
        for _ in 0..300 {
            now += 100;
            engine.tick(pos, WARRIOR, now).unwrap();
            if !wave(&engine).is_empty() { break; }
        }
        let pack = wave(&engine);
        assert_eq!(pack.len(), expected);
        assert_eq!(engine.fight_run().unwrap().alive("boss"), u32::from(expected == 2));
        for id in pack { warrior_kill(&mut engine, id, &mut now); }
    }
    for healer in [Some(left), Some(right), None] {
        // Compare the same nonlethal strike, not three hits stacking on one low-level boss.
        let mut probe = engine.clone();
        probe.set_player_job(WARRIOR, 3);
        let full = remaining_health(&probe, boss);
        let at = probe.standing_enemies().into_iter().find(|e| e.0 == boss).unwrap().1;
        probe.attack(boss, at, WARRIOR, 0, now + 1000).unwrap();
        let hit = remaining_health(&probe, boss);
        assert!(hit > 0 && hit < full, "{healer:?}: {full} -> {hit}");
        for tick in 1..=45 {
            probe.tick(at, WARRIOR, now + 1000 + tick * 100).unwrap();
        }
        if let Some(id) = healer {
            assert!(remaining_health(&probe, boss) > hit, "healer {id}");
            let replies = warrior_kill_packets(&mut engine, id, &mut now);
            assert_eq!(said(&replies, boss, 72987), id == right);
        } else {
            assert_eq!(remaining_health(&probe, boss), hit);
        }
    }
    warrior_kill(&mut engine, boss, &mut now);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn den_of_secrets_liana_returns_wounded_only_after_all_three_illusions_fall() {
    let (mut engine, fight, mut now) = enter_dungeon(13016);
    for i in 1..=10 {
        warrior_kill(&mut engine, actor(&fight, &format!("pillar_{i}")).0, &mut now);
    }
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 10);
    assert!(!engine.fight_run().unwrap().exit_is_open());
    let (boss, pos) = actor(&fight, "boss");
    now += 700;
    let full = remaining_health(&engine, boss);
    engine.attack(boss, pos, WARRIOR, 0, now).unwrap();
    let wounded = remaining_health(&engine, boss);
    assert!(wounded > 0 && wounded < full);
    for _ in 0..230 {
        now += 100;
        engine.tick(pos, WARRIOR, now).unwrap();
        if engine.fight_run().unwrap().alive("illusions") == 3 { break; }
    }
    assert_eq!(engine.fight_run().unwrap().alive("illusions"), 3);
    let reload = engine.clone().on_zone_ready(WARRIOR, now + 1).unwrap();
    assert!(!spawned(&reload.replies).contains(&boss));
    for key in ["illusion_1", "illusion_2"] {
        warrior_kill(&mut engine, actor(&fight, key).0, &mut now);
        now += 700;
        engine.attack(boss, pos, WARRIOR, 0, now).unwrap();
        assert!(!engine.standing_enemies().iter().any(|e| e.0 == boss));
    }
    let back = warrior_kill_packets(&mut engine, actor(&fight, "illusion_3").0, &mut now);
    assert!(spawned(&back).contains(&boss));
    assert!(back.contains(&osfr_tools::encounter::wire::enemy_hp(boss, wounded, full)));
    assert_eq!(remaining_health(&engine, boss), wounded);
    warrior_kill(&mut engine, boss, &mut now);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn hot_springs_haven_bouncers_each_pay_nine_before_boosters() {
    let (mut engine, fight, mut now) = enter_dungeon(14013);
    for name in ["benches_1", "lower_1"] {
        let (guard, pos) = actor(&fight, name);
        warrior_kill(&mut engine, guard, &mut now);
        now += 1000;
        let pickup = engine.tick(pos, WARRIOR, now).unwrap();
        assert_eq!(pickup.rewards.iter().map(|r| r.coins).sum::<u32>(), 9, "{name}");
        now += 1000;
        assert!(engine.tick(pos, WARRIOR, now).unwrap().rewards.iter().all(|r| r.coins == 0));
    }
}

#[test]
fn hot_springs_haven_the_tunnel_stops_spawning_and_the_upper_exit_accepts_partial_bonus() {
    let (mut engine, fight, mut now) = enter_dungeon(14013);
    for i in 1..=3 {
        let key = format!("tunnel_{i}");
        let (hole, pos) = actor(&fight, &key);
        let brood = actor(&fight, &format!("{key}_spawn_1")).0;
        for _ in 0..22 {
            now += 100;
            engine.tick(pos, WARRIOR, now).unwrap();
        }
        assert!(engine.standing_enemies().iter().any(|e| e.0 == brood));
        assert_eq!(engine.fight_run().unwrap().alive("replenishing"), 1, "only {key} is nearby");
        warrior_kill(&mut engine, hole, &mut now);
        warrior_kill(&mut engine, brood, &mut now);
        for _ in 0..14 {
            now += 500;
            engine.tick(pos, WARRIOR, now).unwrap();
        }
        assert_eq!(engine.fight_run().unwrap().alive(&format!("{key}_brood")), 0);
    }
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    let (boss, _) = actor(&fight, "boss");
    let stage = fight.points["stage"][0];
    now += 500;
    let dance = engine.tick(stage, WARRIOR, now).unwrap();
    assert!(said(&dance.replies, boss, 45827));
    now += 2500;
    assert!(said(&engine.tick(stage, WARRIOR, now).unwrap().replies, boss, 421238));
    warrior_kill(&mut engine, boss, &mut now);
    assert!(engine.fight_run().unwrap().alive("river") > 0);
    assert_eq!(engine.tick(fight.exit_spot(), WARRIOR, now + 1).unwrap().win_completed, None);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn hot_springs_haven_umari_freezes_the_player_and_clears_the_ice_on_expiry_or_exit() {
    use osfr_tools::encounter::wire;
    let (mut engine, fight, mut now) = enter_dungeon(14013);
    assert!(!engine.toggle_god());
    let (boss, pos) = actor(&fight, "boss");
    let mut warning = None;
    let mut frozen = None;
    let mut shell = None;
    for _ in 0..200 {
        now += 100;
        let tick = engine.tick(pos, WARRIOR, now).unwrap();
        for hud in captions(&tick.replies, boss, 45830) {
            assert!(!hud, "the short warning is a bubble, not a second entrance caption");
            assert!(warning.replace(now).is_none(), "only one warning for this cast");
        }
        if tick.replies.contains(&wire::state(77, 1 | wire::bits::FROZEN)) {
            assert!(warning.is_some_and(|at| at < now && now - at < 2000),
                "Umari warns during the windup, not on arrival or after the freeze");
            assert!(frozen.replace(now).is_none());
            assert!(engine.has_status(77, "umari_ice", now));
            assert!(!engine.has_status(boss, "umari_ice", now));
        }
        for p in &tick.replies {
            if p.starts_with(&[35, 0, 41, 0]) && p[16..20] == 5338_i32.to_le_bytes() {
                assert_eq!(p[4..12], 77_u64.to_le_bytes());
                assert!(frozen.is_some_and(|at| at < now));
                let tag = i32::from_le_bytes(p[12..16].try_into().unwrap());
                assert!(shell.replace(tag).is_none());
                let exit = engine.clone().exit().unwrap();
                assert!(exit.replies.contains(&wire::detach(77, tag)));
                assert!(exit.replies.contains(&wire::state(77, 1)));
            }
        }
        if let Some(tag) = shell && tick.replies.contains(&wire::detach(77, tag)) {
            assert!(tick.replies.contains(&wire::state(77, 1)));
            assert!(!engine.has_status(77, "umari_ice", now));
            assert!(now - frozen.unwrap() < 2000);
            return;
        }
    }
    panic!("Umari nova did not freeze and release the player");
}

#[test]
fn hot_springs_haven_ninth_radio_pays_after_umari_not_on_contact_or_reloading() {
    let (mut engine, fight, mut now) = enter_dungeon(14013);
    for i in 1..=9 {
        if i == 8 { warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now); }
        let (box_id, pos) = actor(&fight, &format!("jam_{i}"));
        now += 700;
        engine.tick(pos, WARRIOR, now).unwrap();
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, i - 1);
        let mut awards = Vec::new();
        for _ in 0..12 {
            now += 700;
            let hit = engine.attack(box_id, pos, WARRIOR, 0, now).unwrap();
            for reward in hit.rewards { awards.extend(reward.items); }
            if remaining_health(&engine, box_id) == 0 { break; }
        }
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, i);
        assert_eq!(awards.len(), usize::from(i == 9));
    }
    let reload = engine.on_zone_ready(WARRIOR, now + 100).unwrap();
    assert!(reload.rewards.is_empty());
    assert!(objective(&reload.replies, 2).contains(&(130575, 9)));
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn floren_forest_freed_floren_turns_on_the_idol_and_can_land_the_last_hit() {
    let (mut engine, fight, mut now) = enter_dungeon(14037);
    for i in 1..=4 {
        rescue_once(&mut engine, &fight, &format!("budling_{i}"), &mut now, i);
        assert_eq!(engine.fight_run().unwrap().alive(&format!("actor:sprout_{i}")), 1);
    }
    let (evil, pos) = actor(&fight, "evil_1");
    let (boss, altar) = actor(&fight, "boss");
    let freed = actor(&fight, "freed_floren").0;
    let bar = [vec![32, 0, 9, 0], boss.to_le_bytes().to_vec(), vec![1]].concat();
    let initial = remaining_health(&engine, boss);
    for _ in 0..90 {
        now += 700;
        let hit = engine.attack(evil, pos, WARRIOR, 0, now).unwrap();
        now += 100;
        let tick = engine.tick(pos, WARRIOR, now).unwrap();
        if engine.fight_run().unwrap().life(freed) == Some(director::Life::Alive) {
            let mut packets = hit.replies;
            packets.extend(tick.replies);
            assert_eq!(combat_plate(&packets, freed).name_string_id, 45047);
            assert_eq!(packets.iter().filter(|p| **p == bar).count(), 1, "the ally opened the boss bar");
            break;
        }
    }
    assert_eq!(engine.fight_run().unwrap().life(evil), Some(director::Life::Gone));
    assert!(!engine.standing_enemies().iter().any(|e| e.0 == evil));
    let left = remaining_health(&engine, boss);
    assert!(left < initial);
    engine.tick(altar, WARRIOR, now + 1999).unwrap();
    assert_eq!(remaining_health(&engine, boss), left);
    now += 2000;
    assert!(!engine.tick(altar, WARRIOR, now).unwrap().replies.contains(&bar));
    assert_eq!(left - remaining_health(&engine, boss), initial - left);
    let mut player_joins = engine.clone();
    let hit = player_joins.attack(boss, altar, WARRIOR, 0, now + 700).unwrap();
    assert!(remaining_health(&player_joins, boss) < remaining_health(&engine, boss));
    assert!(!hit.replies.contains(&bar), "the player's first swing must not register it twice");
    for _ in 0..220 {
        now += 2000;
        let hit = engine.tick(altar, WARRIOR, now).unwrap();
        if hit.kills.iter().any(|k| k.guid == boss) { break; }
    }
    assert_eq!(remaining_health(&engine, boss), 0);
    let thanks = engine.tick(altar, WARRIOR, now + 1100).unwrap();
    assert!(said(&thanks.replies, freed, 386219));
    assert!(thanks.kills.is_empty());
    take_dungeon_exit(&mut engine, &fight, now + 1100);
}

#[test]
fn floren_forest_burst_damage_releases_one_ally_without_requiring_mounds() {
    let (mut engine, fight, mut now) = enter_dungeon(14037);
    warrior_kill(&mut engine, actor(&fight, "evil_1").0, &mut now);
    assert_eq!(engine.fight_run().unwrap().alive("actor:freed_floren"), 1);
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn forest_troll_fort_ground_pound_needs_two_players_and_hits_current_occupants_once() {
    let (mut engine, fight, mut now) = enter_dungeon(14008);
    for key in ["pogush", "videez", "blutin"] {
        warrior_kill(&mut engine, actor(&fight, key).0, &mut now);
    }
    assert!(!engine.toggle_god());
    let (boss, pos) = actor(&fight, "boss");
    let arena = engine.open_arena(77).unwrap();
    assert!(engine.enter_arena(&arena, 77));
    let mut players = [77, 78, 79].map(|id| engine.arena_participant(id, pos).unwrap());
    for p in &mut players { p.dodge = 0; p.absorb = 0; p.grace_until = 0; }
    players[1].position[0] += 5.1;
    players[2].grace_until = now + 10000;
    let mut warnings = 0;
    let mut pounds = 0;
    for step in 1..=50 {
        now += 100;
        if step == 21 { players[1].position[0] = pos[0] + 5.; }
        engine.tick_shared_run(&players, now);
        let hits = engine.tick_arena_enemies(&players, now, 100);
        for (_, _, packets) in &hits {
            if said(packets, boss, 36106) {
                assert!(step >= 21, "distant and protected players do not count");
                warnings += 1;
                players[0].position = fight.place.arrive;
                players[2].grace_until = 0;
            }
            if packets.iter().any(|p| dome_effect(p, 5341)) {
                pounds += 1;
                let hurt: Vec<_> = hits.iter().filter(|h| h.1 > 0).map(|h| h.0).collect();
                assert_eq!(hurt, [78, 79], "one stepped out, another joined");
            }
        }
    }
    assert_eq!((warnings, pounds), (1, 1));
}

#[test]
fn forest_troll_fort_two_scouts_and_surviving_reinforcements_do_not_block_exit() {
    let (mut engine, fight, mut now) = enter_dungeon(14008);
    for i in 1..=2 {
        let (hiding, pos) = actor(&fight, &format!("hiding_{i}"));
        now += 700;
        engine.handle(&click(hiding), 77, pos, WARRIOR, now).unwrap();
        now += 3500;
        engine.tick(pos, WARRIOR, now).unwrap();
        warrior_kill(&mut engine, actor(&fight, &format!("scout_{i}")).0, &mut now);
    }
    for key in ["pogush", "videez", "blutin", "guardian_1", "guardian_2"] {
        warrior_kill(&mut engine, actor(&fight, key).0, &mut now);
    }
    let (boss, pos) = actor(&fight, "boss");
    let seer = actor(&fight, "help_2").0;
    let mut calls = 0;
    for _ in 0..150 {
        now += 700;
        engine.attack(boss, pos, WARRIOR, 0, now).unwrap();
        now += 100;
        let tick = engine.tick(pos, WARRIOR, now).unwrap();
        if said(&tick.replies, boss, 36234) {
            literal_combat_plate(&tick.replies, seer, "Troll Seerdoctor");
            calls += 1;
        }
        if remaining_health(&engine, boss) == 0 { break; }
    }
    assert_eq!(calls, 1);
    let run = engine.fight_run().unwrap();
    assert_eq!(run.goal("bonus").unwrap().1, 2);
    assert_eq!(run.score(now).bonus_points, 0);
    assert_eq!(run.alive("reinforcements"), 3);
    assert!(engine.standing_enemies().iter().any(|e| e.0 == seer));
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn forest_troll_fort_scout_credit_follows_combat_and_verda_loses_protection() {
    let (mut engine, fight, mut now) = enter_dungeon(14008);
    let points = |packets: &[Vec<u8>], text: i32, value: u32| packets.iter().any(|p| {
        let p = unframe(p);
        p.len() == 15 && p.starts_with(&[45, 0, 3]) && p[3..7] == text.to_le_bytes()
            && p[11..15] == value.to_le_bytes()
    });
    for i in 1..=4 {
        let (hiding, pos) = actor(&fight, &format!("hiding_{i}"));
        let scout = actor(&fight, &format!("scout_{i}")).0;
        now += 700;
        engine.handle(&click(hiding), 77, pos, WARRIOR, now).unwrap();
        engine.tick(pos, WARRIOR, now + 1500).unwrap();
        assert!(!engine.standing_enemies().iter().any(|e| e.0 == scout));
        now += 3500;
        engine.tick(pos, WARRIOR, now).unwrap();
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, i - 1);
        let hit = warrior_kill_packets(&mut engine, scout, &mut now);
        assert_eq!(points(&hit, 130802, 25000), i == 4);
    }
    for key in ["pogush", "videez"] {
        warrior_kill(&mut engine, actor(&fight, key).0, &mut now);
        assert_eq!(engine.fight_run().unwrap().alive("royal_party"), 0);
    }
    let (boss, pos) = actor(&fight, "boss");
    let wake = warrior_kill_packets(&mut engine, actor(&fight, "blutin").0, &mut now);
    let beam_count = |ps: &[Vec<u8>]| ps.iter().filter(|p| p.starts_with(&[35, 0, 41, 0])
        && p[16..20] == 5574_i32.to_le_bytes() && p[20..28] == boss.to_le_bytes()).count();
    assert_eq!(beam_count(&wake), 2);
    let mut impacts = Vec::new();
    for links in (0..=2).rev() {
        let before = remaining_health(&engine, boss);
        now += 700;
        engine.attack(boss, pos, WARRIOR, 0, now).unwrap();
        impacts.push(before - remaining_health(&engine, boss));
        if links != 0 {
            let guard = actor(&fight, &format!("guardian_{links}")).0;
            warrior_kill(&mut engine, guard, &mut now);
            assert_eq!(beam_count(&engine.clone().on_zone_ready(WARRIOR, now + 1).unwrap().replies), links - 1);
        }
    }
    assert!(impacts[0] > 0 && impacts[1] > 0 && impacts[2] >= 2 * impacts[0].max(impacts[1]));
    let mut falls = 0;
    let mut awards = 0;
    let mut lines = Vec::new();
    let mut record = |packets: &[Vec<u8>]| {
        for id in [36204, 36107, 36214, 36108, 36106] {
            if said(packets, boss, id) { lines.push(id); }
        }
    };
    for _ in 0..150 {
        if remaining_health(&engine, boss) == 0 { break; }
        let here = engine.standing_enemies().into_iter().find(|e| e.0 == boss).unwrap().1;
        now += 700;
        let hit = engine.attack(boss, here, WARRIOR, 0, now).unwrap();
        awards += usize::from(points(&hit.replies, 16381, 120000));
        record(&hit.replies);
        for _ in 0..7 {
            now += 100;
            let tick = engine.tick(here, WARRIOR, now).unwrap();
            falls += tick.replies.iter().filter(|p| dome_effect(p, 5336)).count();
            record(&tick.replies);
        }
    }
    assert_eq!((falls, awards), (2, 1));
    assert_eq!(lines, [36204, 36107, 36214, 36108], "two recoveries, no solo crowd warning");
    let run = engine.fight_run().unwrap();
    assert_eq!(run.alive("reinforcements"), 3);
    assert_eq!((run.score(now).goal_points, run.score(now).bonus_points), (120000, 25000));
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn briarheart_only_the_last_hailstorm_defeat_opens_the_bridge_exit() {
    let (mut engine, fight, mut now) = enter_dungeon(14003);
    assert!(fight.place.arrive[1] > 24. && fight.exit_spot()[1] > 18.);
    let (warning, ledge) = actor(&fight, "warning");
    engine.tick(ledge, WARRIOR, now + 100).unwrap();
    let before = engine.tick(ledge, WARRIOR, now + 449).unwrap();
    assert!(!said(&before.replies, warning, 419776));
    let line = engine.tick(ledge, WARRIOR, now + 450).unwrap();
    assert!(captions(&line.replies, warning, 419776).eq([true]));
    for key in ["basin", "rise", "fork", "bridge", "boss"] {
        let (target, pos) = actor(&fight, key);
        now += 1000;
        engine.tick(pos, WARRIOR, now).unwrap();
        assert!(!engine.fight_run().unwrap().exit_is_open(), "before {key}");
        if key == "boss" {
            now += 700;
            engine.attack(target, pos, WARRIOR, 0, now).unwrap();
            now += 100;
            engine.tick(pos, WARRIOR, now).unwrap();
            let run = engine.fight_run().unwrap();
            assert_eq!((run.alive("pack"), run.alive("rear")), (3, 0));
            let mut fire = false;
            for t in (100..=22500).step_by(100) {
                let hit = engine.tick(pos, WARRIOR, now + t).unwrap();
                fire |= hit.replies.iter().any(|p| dome_effect(p, 5415));
            }
            now += 22500;
            assert!(fire, "Hailstorm's fire pillar must reach the fight");
            assert_eq!(engine.fight_run().unwrap().alive("rear"), 6);
        }
        let death = warrior_kill_packets(&mut engine, target, &mut now);
        if key != "boss" {
            assert!(captions(&death, target, 419783).eq([true]), "one named retreat at {key}");
        }
        let run = engine.fight_run().unwrap();
        assert_eq!(run.goal("main").unwrap().1, u32::from(key == "boss"), "after {key}");
    }
    let (_, kills, all) = engine.fight_run().unwrap().goal("bonus").unwrap();
    assert!(kills < all, "the boss route can skip the lower cave guards");
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn mushroom_cavern_marasmius_circles_above_the_pit_then_breaks_off_to_chase() {
    let (mut engine, fight, mut now) = enter_dungeon(13032);
    let (boss, start) = actor(&fight, "boss");
    let position = |e: &EncounterEngine| e.standing_enemies().into_iter().find(|m| m.0 == boss).unwrap().1;
    let mut crossed = false;
    let mut returned = false;
    for _ in 0..260 {
        now += 250;
        engine.tick([194., 31., 193.], WARRIOR, now).unwrap();
        let pos = position(&engine);
        assert!(pos[1] > 28., "boss dropped into the lower cave at {pos:?}");
        crossed |= pos[2] < 130.;
        if crossed && (pos[0] - start[0]).hypot(pos[2] - start[2]) < 2. {
            returned = true;
            break;
        }
    }
    assert!(returned, "Marasmius never completed the rim circuit");
    let target = [311., 35., 200.];
    for _ in 0..16 {
        now += 250;
        engine.tick(target, WARRIOR, now).unwrap();
    }
    let pos = position(&engine);
    assert!((pos[0] - target[0]).hypot(pos[2] - target[2]) <= 4., "did not pursue: {pos:?}");
}
#[test]
fn mushroom_cavern_keeps_the_lower_fungus_and_budlings_available_after_marasmius() {
    let (mut engine, fight, mut now) = enter_dungeon(13032);
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    walk_to_prompt(&mut engine, &fight, WARRIOR, now);
    now += 300;
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    let (fungus, spot) = actor(&fight, "fungus_1");
    warrior_kill(&mut engine, fungus, &mut now);
    for expected in [47, 0] {
        now += 1000;
        let pickup = engine.tick(spot, WARRIOR, now).unwrap();
        assert_eq!(pickup.rewards.iter().map(|r| r.coins).sum::<u32>(), expected);
    }
    for i in 1..=6 {
        let (budling, pos) = actor(&fight, &format!("budling_{i}"));
        for _ in 0..2 {
            now += 500;
            engine.handle(&click(budling), 77, pos, WARRIOR, now).unwrap();
            assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, i);
        }
    }
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn briar_patch_azure_engages_before_the_last_two_bonus_targets_die() {
    let (mut engine, fight, mut now) = enter_dungeon(14075);
    let (boss, pos) = actor(&fight, "boss");
    let (guardian, rear) = actor(&fight, "nettalie");
    let sentry = |game: &EncounterEngine| game.standing_enemies().into_iter()
        .find(|e| e.0 == guardian).expect("visible sentry behind the vortex");
    assert_eq!(sentry(&engine), (guardian, rear, true));
    let wolf = actor(&fight, "wolf_waterfall");
    warrior_kill(&mut engine, wolf.0, &mut now);
    now += 1000;
    let drop = engine.tick(wolf.1, WARRIOR, now).unwrap();
    assert_eq!(drop.rewards.iter().map(|r| r.coins).sum::<u32>(), 37);
    for (guid, _, shielded) in engine.standing_enemies() {
        if !shielded { warrior_kill(&mut engine, guid, &mut now); }
    }
    let near = [176., -6.51, 281.];
    now += 500;
    engine.tick(near, WARRIOR, now).unwrap();
    let first = engine.standing_enemies().len();
    now += 2500;
    engine.tick(near, WARRIOR, now).unwrap();
    assert!(first > 1 && engine.standing_enemies().len() > first, "staggered ambush");
    assert_eq!(sentry(&engine), (guardian, rear, true));
    for (guid, _, shielded) in engine.standing_enemies() {
        if !shielded { warrior_kill(&mut engine, guid, &mut now); }
    }
    assert!(!sentry(&engine).2);
    // aqvZX0lVUhY 238–248s: the guardian runs down the slope while the player
    // is still in the basin. She waits at the gate instead of walking back up.
    let basin = [176., -14.85, 191.];
    let mut waiting = engine.clone();
    for step in 1..=55 {
        waiting.tick(near, WARRIOR, now + step * 100).unwrap();
    }
    assert!(sentry(&waiting).1[2] < 283., "the guardian must cross before attacking");
    let mut party = engine.clone();
    let arena = party.open_arena(77).unwrap();
    assert!(party.enter_arena(&arena, 77));
    let players = [77, 78].map(|id| party.arena_participant(id, basin).unwrap());
    for n in 1..=85 {
        now += 100;
        engine.tick(basin, WARRIOR, now).unwrap();
        party.tick_shared_run(&players, now);
        party.tick_arena_enemies(&players, now, 100);
        for game in [&engine, &party] {
            let (_, [x, _, z], _) = sentry(game);
            if n == 25 { assert!((292.0..298.0).contains(&z), "mid-approach: {z}"); }
            if n >= 55 { assert!((x-176.).abs() < 0.2 && (z-279.).abs() < 0.2, "post: {x}, {z}"); }
        }
    }
    warrior_kill(&mut engine, guardian, &mut now);
    now += 500;
    let bridge = fight.points["bridge"][0];
    let caster = actor(&fight, "azure_channel").0;
    let beam = actor(&fight, "cauldron_beam").0;
    let stir = osfr_tools::encounter::wire::animation(caster, 1131, false);
    let arc = |p: &Vec<u8>| p.starts_with(&[35, 0, 41, 0]) && p[4..12] == beam.to_le_bytes();
    let rise = engine.tick(bridge, WARRIOR, now).unwrap().replies;
    assert!(rise.contains(&osfr_tools::encounter::wire::animation(caster, 1114, false)));
    assert!(!rise.contains(&stir) && !rise.iter().any(arc));
    let mut disrupted = engine.clone();
    let mut disrupted_at = now;
    let broken = warrior_kill_packets(&mut disrupted, actor(&fight, "cauldron").0, &mut disrupted_at);
    assert!(captions(&broken, caster, 3275).eq([true]));
    let later = disrupted.tick(bridge, WARRIOR, disrupted_at + 5100).unwrap().replies;
    assert!(!later.contains(&stir) && !later.iter().any(arc), "no channel without a cauldron");

    now += 5000;
    let channel = engine.tick(bridge, WARRIOR, now).unwrap().replies;
    assert!(channel.contains(&stir));
    let link = channel.iter().find(|p| arc(p)).expect("Azure to cauldron");
    assert_eq!(link[16..20], 15372_i32.to_le_bytes());
    assert_eq!(link[20..28], caster.to_le_bytes());
    now += 5000;
    let repeat = engine.tick(bridge, WARRIOR, now).unwrap().replies;
    assert!(repeat.contains(&stir) && !repeat.iter().any(arc), "reuse the looping arc");
    let active = |e: &EncounterEngine| e.standing_enemies().iter().any(|a| a.0 == boss);
    for (i, slot) in fight.roster.iter().enumerate() {
        if slot.tags.iter().any(|s| s == "final_shepards") {
            assert!(!active(&engine));
            let death = warrior_kill_packets(&mut engine, fight.guid(Some(i)), &mut now);
            if active(&engine) {
                assert!(death.iter().any(|p| p.starts_with(&[35, 0, 42, 0]) && p[4..16] == link[4..16]));
                assert!(spawned(&death).contains(&boss));
                break;
            }
        }
    }
    assert!(active(&engine));
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 8);
    let near_boss = [pos[0] + 5., pos[1], pos[2]];
    let mut vulnerable = engine.clone();
    assert!(!vulnerable.toggle_god());
    let mut launches = 0;
    let mut burst = false;
    for step in 1..=55 {
        now += 100;
        let tick = engine.tick(near_boss, WARRIOR, now).unwrap();
        if step == 1 {
            assert!(tick.replies.contains(&osfr_tools::encounter::wire::animation(boss, 1114, false)));
        }
        assert!(!tick.replies.contains(&stir) && !tick.replies.iter().any(arc));
        burst |= tick.replies.iter().any(|p| dome_effect(p, 15972));
        assert!(!tick.replies.iter().any(|p| p.starts_with(&[35, 0, 4, 0])));
        let hit = vulnerable.tick(near_boss, WARRIOR, now).unwrap();
        for p in hit.replies.iter().filter(|p| p.starts_with(&[35, 0, 4, 0])) {
            assert!(hit.replies.iter().any(|p| dome_effect(p, 15972)));
            assert_eq!(p[4..12], 77_u64.to_le_bytes());
            assert!(f32::from_le_bytes(p[16..20].try_into().unwrap()) > near_boss[0]);
            assert!(vulnerable.has_status(77, "knock_down", now));
            launches += 1;
        }
    }
    assert_eq!(launches, 1, "one outward push for the unguarded player");
    assert!(!vulnerable.has_status(77, "knock_down", now));
    assert!(burst, "Azure's close-range lightning");
    let mut skip = engine.clone();
    let mut early = now;
    warrior_kill(&mut skip, boss, &mut early);
    take_dungeon_exit(&mut skip, &fight, early);

    // aqvZX0lVUhY 360–404s: ninth Shepard, cauldron broken, tenth Shepard grants gear.
    let mut last = fight.roster.iter().enumerate()
        .filter(|(_, row)| row.tags.iter().any(|s| s == "final_shepards"))
        .map(|(idx, _)| fight.guid(Some(idx)))
        .filter(|guid| engine.standing_enemies().iter().any(|e| e.0 == *guid));
    let ninth = last.next().unwrap();
    let tenth = last.next().unwrap();
    let hit = finishing_blow(&mut engine, ninth, WARRIOR, &mut now);
    assert!(hit.rewards.iter().all(|r| r.items.is_empty()));

    let wound = |engine: &mut EncounterEngine, now: &mut u64| {
        let (_, at, _) = engine.standing_enemies().into_iter().find(|e| e.0 == boss).unwrap();
        let before = remaining_health(engine, boss);
        *now += 1000;
        engine.attack(boss, at, WARRIOR, 0, *now).unwrap();
        let hurt = remaining_health(engine, boss);
        assert!(hurt < before);
        for _ in 0..25 {
            *now += 100;
            engine.tick(at, WARRIOR, *now).unwrap();
        }
        remaining_health(engine, boss) > hurt
    };
    assert!(wound(&mut engine, &mut now), "live cauldron must heal Azure");
    let broken = warrior_kill_packets(&mut engine, actor(&fight, "cauldron").0, &mut now);
    assert!(captions(&broken, boss, 3275).eq([true]));
    assert!(!wound(&mut engine, &mut now), "destroyed cauldron must stop healing");
    let reward = finishing_blow(&mut engine, tenth, WARRIOR, &mut now);
    let items: Vec<_> = reward.rewards.iter().flat_map(|r| &r.items).collect();
    assert_eq!(items.len(), 1);
    assert!(fight.rewards.bonus_by_job[&WARRIOR].contains(&items[0].0));
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 10);
    warrior_kill(&mut engine, boss, &mut now);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn bristlewood_glade_late_bears_follow_the_west_bloom_once_even_across_relog() {
    let fight = fights().remove(&13007).unwrap();
    let mut replay = fight_kit::Replay::start(&fight, 1);
    assert_eq!(replay.clear("actor:bend_vilebloom"), 1);
    replay.step(6000);
    assert!(replay.living("west_reinforcements").is_empty());
    assert_eq!(replay.clear("actor:west_vilebloom"), 1);
    replay.step(2000);
    assert!(replay.living("west_reinforcements").is_empty());
    assert_eq!(replay.run.goal("bonus").unwrap().1, 2);
    let saved = replay.run.save();
    replay.now += 60_000;
    replay.run = director::Run::restore(&fight, &saved, replay.now).unwrap();
    replay.step(2500);
    assert_eq!(replay.clear("west_reinforcements"), 2);
    replay.step(10000);
    assert!(replay.living("west_reinforcements").is_empty());
    assert_eq!(replay.run.goal("bonus").unwrap().1, 2);
    assert!(!replay.run.exit_is_open());
}

#[test]
fn bristlewood_glade_replenishes_each_outlet_until_amaranthus_dies() {
    let (mut engine, fight, mut now) = enter_dungeon(13007);
    let (boss, bank) = actor(&fight, "boss");
    let mut all = engine.clone();
    let mut time = now;
    for (i, key) in ["west_vilebloom", "bend_vilebloom", "east_vilebloom", "hollow_vilebloom"].into_iter().enumerate() {
        let (bloom, pos) = actor(&fight, key);
        warrior_kill(&mut all, bloom, &mut time);
        assert_eq!(all.fight_run().unwrap().goal("bonus").unwrap().1, i as u32 + 1);
        for expected in [26, 0] {
            time += 1000;
            let drop = all.tick(pos, WARRIOR, time).unwrap();
            assert_eq!(drop.rewards.iter().map(|r| r.coins).sum::<u32>(), expected);
        }
    }
    assert!(!all.fight_run().unwrap().exit_is_open(), "blooms alone do not win");
    assert_eq!(engine.fight_run().unwrap().alive("spawners"), 0);
    let mut lines = 0;
    for _ in 0..30 {
        now += 100;
        let tick = engine.tick(bank, WARRIOR, now).unwrap();
        lines += usize::from(said(&tick.replies, boss, 72222));
    }
    assert_eq!(lines, 1);
    assert_eq!(engine.fight_run().unwrap().alive("spawners"), 4);
    assert_eq!(engine.fight_run().unwrap().alive("brood"), 4);
    warrior_kill(&mut engine, actor(&fight, "sprout_1").0, &mut now);
    assert_eq!(engine.fight_run().unwrap().alive("brood"), 3);
    // A fallen helper is reusable after six seconds, on the next five-second pulse.
    for step in 1..=110 {
        now += 100;
        engine.tick(bank, WARRIOR, now).unwrap();
        if step < 60 { assert_eq!(engine.fight_run().unwrap().alive("brood"), 3); }
    }
    assert_eq!(engine.fight_run().unwrap().alive("brood"), 4);
    let wither = warrior_kill_packets(&mut engine, boss, &mut now);
    assert_eq!(wither.iter().filter(|p| dome_effect(p, 16323)).count(), 4);
    // The effect plays on the lethal hit; arena upkeep removes the actors next tick.
    now += 100;
    engine.tick(bank, WARRIOR, now).unwrap();
    assert_eq!(engine.fight_run().unwrap().alive("spawners"), 0);
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn cursed_graveyard_wakes_one_wraith_at_the_tomb() {
    let (mut engine, fight, mut now) = enter_dungeon(14018);
    let (wraith, _) = actor(&fight, "boss");
    now += 4000;
    engine.tick(fight.place.arrive, WARRIOR, now).unwrap();
    assert!(engine.standing_enemies().is_empty());
    // A step along the central path, not a teleport into the gravestone.
    let path = [319.77, -39.592, 287.48];
    now += 1000;
    let wake = engine.tick(path, WARRIOR, now).unwrap();
    assert_eq!(engine.standing_enemies().len(), 1);
    let plate = combat_plate(&wake.replies, wraith);
    assert_eq!((plate.hide_nameplate, plate.unknown_flag_41), (0, 1));
    assert!(!wake.replies.iter().any(|p| p.starts_with(&[32, 0, 9, 0])));
    now += 1100;
    let challenge = engine.tick(path, WARRIOR, now).unwrap();
    assert!(said(&challenge.replies, wraith, 115978));
    warrior_kill(&mut engine, wraith, &mut now);
    now += 1000;
    let wait = engine.tick(fight.exit_spot(), WARRIOR, now).unwrap();
    assert_eq!(wait.win_completed, None, "the filmed player waits beside the Exit prompt");
    take_dungeon_exit(&mut engine, &fight, now);
}

fn rescue_once(engine: &mut EncounterEngine, fight: &Fight, key: &str, now: &mut u64, count: u32) {
    let (guid, pos) = actor(fight, key);
    for _ in 0..2 {
        *now += 500;
        engine.handle(&click(guid), 77, pos, WARRIOR, *now).unwrap();
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, count);
    }
}

#[test]
fn croaking_vale_requires_both_smugglers_in_either_order_but_not_the_frogs() {
    for (first, second) in [("boss", "han"), ("han", "boss")] {
        let (mut engine, fight, mut now) = enter_dungeon(14012);
        if first == "han" {
            for i in 1..=5 {
                rescue_once(&mut engine, &fight, &format!("trap_{i}"), &mut now, i);
            }
        }
        warrior_kill(&mut engine, actor(&fight, first).0, &mut now);
        assert_eq!(engine.fight_run().unwrap().goal("main").unwrap().1, 1);
        assert!(!engine.fight_run().unwrap().exit_is_open());
        warrior_kill(&mut engine, actor(&fight, second).0, &mut now);
        take_dungeon_exit(&mut engine, &fight, now);
    }
}

#[test]
fn danger_peaks_tents_stop_replacing_guards_and_only_taka_opens_the_exit() {
    let (mut engine, fight, mut now) = enter_dungeon(14001);
    let ready = engine.clone().on_zone_ready(WARRIOR, now).unwrap();
    for (i, slot) in fight.roster.iter().enumerate() {
        let guid = fight.guid(Some(i));
        let name = match slot.kind.as_str() {
            "courier" | "receiver" | "bird_cage" => {
                // The receiver shares a model and name with a hostile Ninja.
                let spawn = ready.replies.iter().find(|p| p.starts_with(&[35, 0, 2, 0])
                    && p[4..12] == guid.to_le_bytes()).unwrap();
                let npc = osfr_tools::startup_world::parse_add_npc(spawn).unwrap();
                assert_eq!(npc.unknown_flag_41, 0, "{}", slot.key);
                if slot.kind != "bird_cage" { assert_eq!(npc.hide_nameplate, 1); }
                continue;
            }
            "tent_guard" => continue, // Checked below on each emergence.
            "shadow_talon_master" => 39871,
            "shadow_talon_ninja" | "swordsman" => 15568,
            "ninja_tent" => 423104,
            "taka" => 15570,
            other => panic!("unexpected Danger Peaks actor {other}"),
        };
        assert_eq!(combat_plate(&ready.replies, guid).name_string_id, name, "{}", slot.key);
    }
    for i in 1..=10 {
        rescue_once(&mut engine, &fight, &format!("cage_{i}"), &mut now, i);
        if i >= 9 {
            let panel = engine.clone().on_zone_ready(WARRIOR, now + 100).unwrap();
            assert!(objective(&panel.replies, 1).contains(&(16026, 1)));
            assert!(objective(&panel.replies, 2).contains(&(16026, i32::from(i == 10))));
            assert_eq!(objective(&panel.replies, 3).iter().any(|&(id, _)| id == 16026), i == 10);
        }
    }
    for i in 1..=2 {
        let (tent, pos) = actor(&fight, &format!("tent_{i}"));
        let guard = actor(&fight, &format!("tent_{i}_guard")).0;
        for cycle in 0..3 {
            let mut sprays = 0;
            for _ in 0..22 {
                now += 500;
                let tick = engine.tick(pos, WARRIOR, now).unwrap();
                if tick.replies.iter().any(|p| dome_effect(p, 16332)) {
                    sprays += 1;
                    assert_eq!(combat_plate(&tick.replies, guard).name_string_id, 15568);
                }
            }
            assert_eq!(sprays, usize::from(cycle < 2));
            assert_eq!(engine.standing_enemies().iter().any(|e| e.0 == guard), cycle < 2, "tent {i} cycle {cycle}");
            if cycle == 1 {
                let hit = warrior_kill_packets(&mut engine, tent, &mut now);
                assert_eq!(hit.iter().filter(|p| dome_effect(p, 16296)).count(), 1);
            }
            if cycle < 2 { warrior_kill(&mut engine, guard, &mut now); }
        }
        warrior_kill(&mut engine, actor(&fight, &format!("master_{i}")).0, &mut now);
    }
    assert!(!engine.fight_run().unwrap().exit_is_open());
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    assert!(!engine.standing_enemies().is_empty());
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn darvon_announces_one_start_and_end_per_eight_second_storm() {
    let (mut engine, fight, now) = enter_dungeon(14079);
    let (boss, at) = actor(&fight, "boss");
    engine.attack(boss, at, WARRIOR, 0, now + 700).unwrap();
    let mut lines = Vec::new();
    let mut hits = Vec::new();
    let mut casts = Vec::new();
    let mut funnel = None;
    let mut stopped = None;
    // Include the recovery: the recorded end call is not immediately covered by another start.
    for ms in (800..=29_000).step_by(100) {
        let tick = engine.tick(at, WARRIOR, now + ms).unwrap();
        for p in &tick.replies {
            if p.starts_with(&[32, 0, 7, 0]) && p[4..12] == boss.to_le_bytes() {
                hits.push((ms, u32::from_le_bytes(p[28..32].try_into().unwrap())));
            }
            if p.starts_with(&[35, 0, 41, 0]) && p[4..12] == boss.to_le_bytes() {
                let id = i32::from_le_bytes(p[16..20].try_into().unwrap());
                if id == 15678 {
                    funnel = Some(p[4..16].to_vec());
                }
                casts.push((ms, id));
            }
            if p.starts_with(&[35, 0, 42, 0]) && funnel.as_deref() == Some(&p[4..16]) {
                stopped = Some(ms);
            }
        }
        for id in [94171, 94218] {
            lines.extend(captions(&tick.replies, boss, id).map(|hud| (ms, id, hud)));
        }
    }
    let start = lines.first().expect("missing Bladestorm").0;
    // The signal and the first 100 ms wind-up land on the tick after the cast begins.
    let end = start + 7900;
    assert_eq!(lines, [(start, 94171, true), (end, 94218, true)]);
    assert_eq!(casts, [(start, 15678), (end, 16159)]);
    assert_eq!(stopped, Some(end));
    let normal = hits.iter().find(|(ms, _)| *ms < start).expect("melee before storm").1;
    let pulse = (normal * 3 + 1) / 2;
    hits.retain(|(ms, _)| (start..end).contains(ms));
    assert_eq!(hits, [(start, pulse), (start + 2000, pulse), (start + 4000, pulse), (start + 6000, pulse)]);
}
#[test]
fn darvon_gallery_chest_blocks_the_attacked_player_not_the_party() {
    check_chest(14079, "gallery_chest", 13, None);
}

#[test]
fn darvon_bruiser_pays_on_pickup_before_any_rescue() {
    let (mut engine, fight, mut now) = enter_dungeon(14079);
    let (guid, at) = actor(&fight, "pit_bruiser");
    warrior_kill(&mut engine, guid, &mut now);
    for (delay, expected) in [(1000, 13), (2000, 0)] {
        let drop = engine.tick(at, WARRIOR, now + delay).unwrap();
        assert_eq!(drop.rewards.iter().map(|r| r.coins).sum::<u32>(), expected);
    }
}

#[test]
fn darvon_cages_can_be_skipped_or_finished_after_the_boss() {
    for rescued in [0, 3] {
        let (mut engine, fight, mut now) = enter_dungeon(14079);
        for i in 1..=rescued {
            warrior_kill(&mut engine, actor(&fight, &format!("cage_{i}")).0, &mut now);
        }
        let (boss, spot) = actor(&fight, "boss");
        let bar = [vec![32, 0, 9, 0], boss.to_le_bytes().to_vec(), vec![1]].concat();
        now += 700;
        assert!(engine.attack(boss, spot, WARRIOR, 0, now).unwrap().replies.contains(&bar));
        warrior_kill(&mut engine, boss, &mut now);
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, rescued);
        now += 500;
        assert_eq!(engine.tick(fight.exit_spot(), WARRIOR, now).unwrap().win_completed, None);
        if rescued == 3 {
            let last = finishing_blow(&mut engine, actor(&fight, "cage_4").0, WARRIOR, &mut now);
            let items: Vec<_> = last.rewards.iter().flat_map(|r| &r.items).collect();
            assert_eq!(items.len(), 1);
            assert!((76348..=76359).contains(&items[0].0), "Warrior rescue gear");
            assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 4);
        }
        take_dungeon_exit(&mut engine, &fight, now);
    }
}

#[test]
fn dark_spore_only_the_eighth_knight_wakes_necrolaceous() {
    let (mut engine, fight, mut now) = enter_dungeon(14024);
    let boss = actor(&fight, "boss").0;
    for key in ["rim", "bridge", "east", "fork_left", "fork_right", "west", "north_left", "north_right"] {
        assert!(!engine.standing_enemies().iter().any(|e| e.0 == boss));
        warrior_kill(&mut engine, actor(&fight, &format!("{key}_knight")).0, &mut now);
    }
    warrior_kill(&mut engine, boss, &mut now);
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    assert!(engine.fight_run().unwrap().exit_is_open());
    for (i, key) in ["hollow_spore", "west_spore_1", "west_spore_2", "north_spore_1", "north_spore_2"].iter().enumerate() {
        rescue_once(&mut engine, &fight, key, &mut now, i as u32 + 1);
    }
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn dark_spore_pulses_overlap_per_player_and_end_on_removal() {
    let (mut engine, fight, mut now) = enter_dungeon(14024);
    // Clear the nearby packs first; the only remaining source of damage here is the floor.
    for (guid, pos, _) in engine.standing_enemies() {
        if [[173.2, 183.5], [308.7, 105.6]].iter().any(|p| (pos[0]-p[0]).hypot(pos[2]-p[1]) < 16.) {
            warrior_kill(&mut engine, guid, &mut now);
        }
    }
    engine.toggle_god();
    let arena = engine.open_arena(77).unwrap();
    assert!(engine.enter_arena(&arena, 77));
    let mut players = [77, 78, 79].map(|id| engine.arena_participant(id, actor(&fight, "hollow_chest").1).unwrap());
    // OrfNBeSJByM: one poison pulse at 90s and two at 426s. The chest
    // remains safe, and removing the lower spore must not clear the pair.
    players[0].position = [174.15, 20., 190.53];
    players[1].position = [298.71, 35.3, 104.87];
    for p in &mut players { p.dodge = 0; p.absorb = 0; p.mitigation = 1.; }
    for expected in [[430, 860, 0], [0, 860, 0]] {
        now += 1000;
        engine.tick_shared_run(&players, now);
        let hits = engine.tick_arena_enemies(&players, now, 100);
        let damage = [77, 78, 79].map(|id| hits.iter().filter(|h| h.0 == id).map(|h| h.1).sum::<u32>());
        assert_eq!(damage, expected);
        if expected[0] != 0 {
            // Remove it between the director's next pulse and sampling its occupants.
            now += 1000;
            engine.tick_shared_run(&players, now);
            rescue_once(&mut engine, &fight, "hollow_spore", &mut now, 1);
        }
    }
}

#[test]
fn forgotten_caves_amoranth_warns_then_leaves_the_sleeper_for_the_brazier() {
    let (mut engine, fight, now) = enter_dungeon(13019);
    let (boss, home) = actor(&fight, "boss");
    let fire = actor(&fight, "brazier_6").1;
    let player = [home[0] + 9., home[1], home[2] + 2.];
    let mut lines = Vec::new();
    let mut powder = Vec::new();
    let mut path = Vec::new();
    // No player damage to Amoranth: this is an engagement clock, not a half-HP phase.
    for ms in (100..=20_000).step_by(100) {
        let tick = engine.tick(player, WARRIOR, now + ms).unwrap();
        for id in [41205, 40181, 40182] {
            lines.extend(captions(&tick.replies, boss, id).map(|hud| (ms, id, hud)));
        }
        if tick.replies.iter().any(|p| dome_effect(p, 16572)) {
            powder.push(ms);
        }
        let (_, at, _) = engine.standing_enemies().into_iter().find(|e| e.0 == boss).unwrap();
        path.push((ms, (at[0] - fire[0]).hypot(at[2] - fire[2])));
    }
    let start = lines.first().expect("missing challenge").0;
    assert_eq!(lines, [(start, 41205, false), (start + 9000, 40181, false), (start + 16700, 40182, false)]);
    assert_eq!(powder, [start + 9700]);
    let gap = |ms| path.iter().find(|p| p.0 == start + ms).unwrap().1;
    assert!(gap(9000) > 5., "must approach before charging");
    assert!(gap(15000) < 2.5, "must leave melee and return to the last fire");
    assert!(gap(19000) > 5., "must resume pursuit after charging");
}

#[test]
fn forgotten_caves_the_escort_is_optional() {
    let (mut engine, fight, mut now) = enter_dungeon(13019);
    warrior_kill(&mut engine, actor(&fight, "boss").0, &mut now);
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn forgotten_caves_petulia_waits_for_amoranth_before_taking_sample_six() {
    let (mut engine, fight, mut now) = enter_dungeon(13019);
    let (petulia, mut pos) = actor(&fight, "petulia");
    let boss = actor(&fight, "boss").0;
    for (id, _, _) in engine.standing_enemies() {
        if id != boss { warrior_kill(&mut engine, id, &mut now); }
    }
    let mut lines = Vec::new();
    for phase in 0..2 {
        for _ in 0..850 {
            now += 200;
            let tick = engine.tick(pos, WARRIOR, now).unwrap();
            for text in [40296, 40300, 17173, 40343, 384074] {
                if said(&tick.replies, petulia, text) { lines.push(text); }
            }
            for p in tick.replies {
                if p.starts_with(&[125, 0]) && p[2..10] == petulia.to_le_bytes() {
                    pos = std::array::from_fn(|i| f32::from_le_bytes(p[10+i*4..14+i*4].try_into().unwrap()));
                }
            }
            if engine.fight_run().unwrap().goal("bonus").unwrap().1 == 1 { break; }
        }
        if phase == 0 {
            let mut expected = vec![40296, 40300];
            expected.extend([17173, 40343].repeat(5));
            assert_eq!(lines, expected);
            assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
            warrior_kill(&mut engine, boss, &mut now);
            lines.clear();
        }
    }
    assert_eq!(lines, [17173, 384074]);
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 1);
    take_dungeon_exit(&mut engine, &fight, now);
}

#[test]
fn trail_of_betrayal_chest_cannot_open_between_swings_before_the_next_ai_turn() {
    let (mut engine, fight, mut now) = enter_dungeon(13050);
    let (chest, spot) = actor(&fight, "fire_chest");
    for _ in 0..40 {
        now += 200;
        engine.tick(spot, WARRIOR, now).unwrap();
    }
    // Input can run ahead of a delayed simulation tick. No guard has stopped attacking.
    now += 5000;
    let blocked = engine.handle(&click(chest), 77, spot, WARRIOR, now).unwrap();
    assert!(said(&blocked.replies, chest, 424598));
    assert!(blocked.rewards.is_empty());
    // Once the simulation advances without a target in reach, the lock must expire.
    engine.tick(fight.place.arrive, WARRIOR, now + 100).unwrap();
    let opened = engine.handle(&click(chest), 77, spot, WARRIOR, now + 101).unwrap();
    assert_eq!(opened.rewards.iter().map(|r| r.coins).sum::<u32>(), 24);
}

#[test]
fn trail_of_betrayal_fire_chest_blocks_the_attacked_player_not_the_party() {
    check_chest(13050, "fire_chest", 24, None);
}

#[test]
fn mushroom_cavern_chest_blocks_the_attacked_player_not_the_party() {
    check_chest(13032, "chest", 47, None);
}

#[test]
fn dark_spore_chest_blocks_the_attacked_player_not_the_party() {
    check_chest(14024, "hollow_chest", 39, Some("hollow_golem"));
}

fn check_chest(id: u32, key: &str, coins: u32, pull: Option<&str>) {
    let (mut engine, fight, mut now) = enter_dungeon(id);
    let (chest, pos) = actor(&fight, key);
    let mut arena = engine.open_arena(77).unwrap();
    assert!(engine.enter_arena(&arena, 77));
    let mut players = [77, 78].map(|guid| engine.arena_participant(guid, pos).unwrap());
    players[1].position = fight.place.arrive;
    // Pull the guard from the spore patch back to the chest, outside its initial notice radius.
    let start = pull.map_or(pos, |key| actor(&fight, key).1);
    for step in 0..105 {
        let t = (step as f32 / 65.).min(1.);
        players[0].position = std::array::from_fn(|i| start[i] + t * (pos[i] - start[i]));
        now += 100;
        engine.tick_shared_run(&players, now);
        engine.tick_arena_enemies(&players, now, 100);
    }
    let denied = engine.handle(&click(chest), 77, pos, WARRIOR, now).unwrap();
    assert!(said(&denied.replies, chest, 424598));
    assert!(denied.rewards.is_empty());
    engine.leave_arena(&mut arena);
    assert!(engine.enter_arena(&arena, 78));
    for expected in [coins, 0] {
        now += 100;
        let attempt = engine.handle(&click(chest), 78, pos, WARRIOR, now).unwrap();
        assert_eq!(attempt.rewards.iter().map(|r| r.coins).sum::<u32>(), expected);
        let toasts = attempt.rewards.iter().filter_map(|r| r.reward_toast);
        assert!(toasts.eq((expected > 0).then_some((chest, 78))));
    }
}

#[test]
fn snakes_in_a_maze_credits_each_species_and_only_cobra_bites_leave_ticking_poison() {
    const ASP: u32 = 1_403_801;
    const COBRA: u32 = 1_403_802;
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 19); // Below Resilience's on-hit heal.
    let starter = engine.entrances().unwrap().entrances.iter().find(|e| e.fight == Some(14038)).unwrap();
    let (guid, gate) = (starter.guid, starter.at);
    assert_eq!(starter.name_id, 115500);
    let card = engine.handle(&click(guid), 77, gate, BRAWLER, 1000).unwrap();
    assert!(card.kills.is_empty());
    assert_eq!(goal_rows(&card.replies[0]), [(115954, 0)]);
    assert_eq!(engine.take_pending_battle(gate), Some(14038));
    let entry = engine.begin(14038, at(gate), BRAWLER).unwrap().zoning.unwrap().position;
    let mut now = 2000;
    engine.on_zone_ready(BRAWLER, now).unwrap();
    let fight = engine.fight_run().unwrap().definition();
    let total = fight.roster.len();
    let door = fight.guid(None);
    let mut killed = 0;
    let (mut asp_bit, mut cobra_bit) = (false, false);
    while engine.open_exit().is_none() && now < 180_000 {
        now += 100;
        let wave = engine.tick(entry, BRAWLER, now).unwrap();
        let mut snakes = engine.standing_enemies().into_iter().map(|(guid, _, _)| {
            let npc = enemy_with_health(&wave.replies, guid);
            assert_eq!((npc.model_id, npc.hide_nameplate), (180, 0));
            let kind = match npc.name_string_id {
                115500 => ASP,
                115514 => COBRA,
                other => panic!("unexpected snake label {other}"),
            };
            (kind, guid)
        }).collect::<Vec<_>>();
        // Leave one Cobra alone in a mixed pack so no other attack can explain the DoT.
        snakes.sort_unstable_by_key(|&(kind, _)| kind != COBRA);
        while let Some((kind, guid)) = snakes.pop() {
            let bit = if kind == COBRA { &mut cobra_bit } else { &mut asp_bit };
            if snakes.is_empty() && !*bit {
                assert!(!engine.has_status(77, "poison", now));
                *bit = (0..100).any(|_| {
                    now += 100;
                    engine.tick(entry, BRAWLER, now).unwrap().replies.iter()
                        .any(|p| bite_target(p) == Some(77) && p[4..12] == guid.to_le_bytes())
                });
                assert!(*bit, "snake {guid} did not bite");
                assert_eq!(engine.has_status(77, "poison", now), kind == COBRA);
                if kind == COBRA {
                    let hp = engine.player_health().0;
                    now += 1000;
                    let poison = engine.tick(entry, BRAWLER, now).unwrap();
                    assert!(!poison.replies.iter().any(|p| bite_target(p) == Some(77)));
                    assert!(engine.player_health().0 < hp, "poison marker without damage");
                }
            }
            let hit = finishing_blow(&mut engine, guid, BRAWLER, &mut now);
            let [kill] = hit.kills.as_slice() else { panic!("expected one kill for {guid}") };
            assert_eq!((kill.guid, kill.kind, kill.fight, kill.job), (guid, kind, Some(14038), 43));
            killed += 1;
            assert_eq!(hit.facts.contains(&FightFact::Cleared { fight: 14038 }), killed == total);
            assert_eq!(engine.open_exit().is_some(), killed == total);
        }
    }
    assert!(asp_bit && cobra_bit);
    let exit = engine.open_exit().expect("defeating the paced roster must open the exit");
    let won = engine.handle(&click(door), 77, exit, BRAWLER, now + 500).unwrap();
    assert_eq!(won.win_completed, Some(14038));
    assert!(won.kills.is_empty());
}

#[test]
fn snarling_hedges_staging_keeps_old_runs_and_rejects_conflicting_spawns() {
    let dir = content_dir();
    let catalogue = director::Catalogue::load(&dir).unwrap();
    let mut row = read(&dir.join("fights/14042.json"));
    let parse = |value: &Value| Fight::parse(&serde_json::to_vec(value).unwrap(), &catalogue, "14042");
    let fight = parse(&row).unwrap();
    let (nogg, _) = actor(&fight, "boss");
    row["actors"]["boss"].as_object_mut().unwrap().remove("staged");
    let old = parse(&row).unwrap();
    let mut run = director::begin(&old, &director::Party::default());
    director::tick(&mut run, 1000, &mut Vec::new());
    let restore = |run: &director::Run| {
        let bytes = serde_json::to_vec(&run.save()).unwrap();
        director::Run::restore(&fight, &serde_json::from_slice(&bytes).unwrap(), 5000).unwrap()
    };
    assert_eq!(restore(&run).life(nogg), Some(director::Life::Waiting));
    director::on_fact(&mut run, &director::Signal::Reached { place: "clearing".into() }, &mut Vec::new());
    director::tick(&mut run, 1100, &mut Vec::new());
    let mut resumed = restore(&run);
    assert_eq!(resumed.life(nogg), Some(director::Life::Alive));
    let mut acts = Vec::new();
    director::tick(&mut resumed, 6300, &mut acts);
    director::tick(&mut resumed, 7600, &mut acts);
    assert_eq!(acts.iter().filter(|a| matches!(a, director::DirectorAct::Actor { guid, .. } if *guid == nogg)).count(), 1);

    row["actors"]["boss"]["staged"] = true.into();
    let reject = |value: &Value| assert!(parse(value).unwrap_err().to_string().contains("/actors/boss/staged"));
    row["actors"]["boss"]["dormant"] = false.into();
    reject(&row);
    row["actors"]["boss"]["dormant"] = true.into();
    row["actors"]["boss"]["side"] = "ally".into();
    reject(&row);
    row["actors"]["boss"]["side"] = "enemy".into();
    row["waves"] = serde_json::json!([{"id":"late", "spawn":[{"actor":"boss", "at":"clearing"}]}]);
    reject(&row);
}

fn waiting_nogg(packets: &[Vec<u8>], guid: u64, spot: [f32; 3]) {
    let mut bodies = packets.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]) && p[4..12] == guid.to_le_bytes());
    let npc = osfr_tools::startup_world::parse_add_npc(bodies.next().unwrap()).unwrap();
    assert!(bodies.next().is_none());
    assert_eq!((npc.model_id, npc.name_string_id, npc.disposition), (75, 4093, 1));
    assert_eq!(npc.position[..3], spot);
    assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (0, 1));
    assert!(!said(packets, guid, 21376));
    assert!(!packets.iter().any(|p| match p.get(..4) {
        Some([35, 0, 5 | 28, 0] | [32, 0, 9, 0]) => p[4..12] == guid.to_le_bytes(),
        Some([35, 0, 35, 0]) => p[12..20] == guid.to_le_bytes(),
        _ => false,
    }));
}

#[test]
fn snarling_hedges_one_party_member_wakes_the_same_waiting_nogg_for_both() {
    let (mut host, fight, now) = enter_dungeon(14042);
    let (nogg, spot) = actor(&fight, "boss");
    let mut arena = host.open_arena(77).unwrap();
    let mut guest = shipped_engine();
    guest.set_player_guid(78);
    guest.set_player_job(WARRIOR, 20);
    guest.begin(14042, at([0.; 3]), WARRIOR).unwrap();
    arena.members.insert(78);
    assert!(guest.enter_arena(&arena, 78));
    waiting_nogg(&guest.on_zone_ready(WARRIOR, now).unwrap().replies, nogg, spot);
    guest.leave_arena(&mut arena);
    assert!(host.enter_arena(&arena, 77));
    let mut players = [77, 78].map(|id| host.arena_participant(id, fight.place.arrive).unwrap());
    let hostile = [vec![35, 0, 28, 0], nogg.to_le_bytes().to_vec(), 0_i32.to_le_bytes().to_vec()].concat();
    players[1].position = [661., -27.5, 204.1];
    let outside = host.tick_shared_run(&players, now + 100);
    assert!(!outside.contains(&hostile));
    assert_eq!(host.fight_run().unwrap().life(nogg), Some(director::Life::Waiting));
    players[1].position[2] = 204.;
    let wake = host.tick_shared_run(&players, now + 200);
    assert_eq!(wake.iter().filter(|p| **p == hostile).count(), 1);
    assert!(!spawned(&wake).contains(&nogg));
    assert!(wake.iter().any(|p| p.starts_with(&[35, 0, 5, 0]) && p[4..12] == nogg.to_le_bytes()));
    assert!(!wake.iter().any(|p| p.starts_with(&[32, 0, 9, 0])));
    assert!(!said(&wake, nogg, 21376));
    let next = host.tick_shared_run(&players, now + 1400);
    assert!(!next.contains(&hostile));
    assert_eq!(captions(&next, nogg, 21376).collect::<Vec<_>>(), [true]);
    host.leave_arena(&mut arena);
    assert!(guest.enter_arena(&arena, 78));
    let redraw = guest.on_zone_ready(WARRIOR, now + 1500).unwrap();
    assert_eq!(combat_plate(&redraw.replies, nogg).disposition, 0);
    assert!(!said(&redraw.replies, nogg, 21376));
    assert!(!redraw.replies.iter().any(|p| p.starts_with(&[32, 0, 9, 0])));
    guest.leave_arena(&mut arena);
}

#[test]
fn snarling_hedges_nogg_opens_the_exit_even_without_the_island_detour() {
    let gate = [-901.38, -49.96, 1835.92];
    for island in [false, true] {
        let mut engine = shipped_engine();
        engine.load_power_ups(&content_dir().join("power_ups.json")).unwrap();
        engine.set_player_guid(77);
        engine.set_player_job(WARRIOR, 20);
        let card = engine.handle(&click(100_003_000_071), 77, gate, WARRIOR, 1000).unwrap();
        assert_eq!(goal_rows(&card.replies[0]), [(4788, 0), (430643, 4)]);
        assert_eq!(engine.take_pending_battle(gate), Some(14042));
        let zone = engine.begin(14042, at(gate), WARRIOR).unwrap().zoning.unwrap();
        assert_eq!(zone.name, "bw_snarling_hedges");
        assert!(zone.position[2] > 940.0 && zone.position[1].abs() < 1.0);
        let ready = engine.on_zone_ready(WARRIOR, 2000).unwrap();
        assert!(objective(&ready.replies, 1).contains(&(430643, 3)));
        engine.toggle_god();
        let fight = engine.fight_run().unwrap().definition().clone();
        let mut now = 2000;
        let (nogg, post) = actor(&fight, "boss");
        waiting_nogg(&ready.replies, nogg, post);
        let live = |e: &EncounterEngine, id| e.standing_enemies().iter().any(|a| a.0 == id);
        if island {
            for n in 1..=3 {
                let (knight, pos) = actor(&fight, &format!("hedge_knight_{n}"));
                warrior_kill(&mut engine, knight, &mut now);
                assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, n);
                now += 1000;
                let picked = engine.tick(pos, WARRIOR, now).unwrap();
                assert_eq!(picked.rewards.iter().map(|r| r.coins).sum::<u32>(), 18);
                now += 500;
                assert!(engine.tick(pos, WARRIOR, now).unwrap().rewards.is_empty());
            }
        }
        assert!(!engine.fight_run().unwrap().exit_is_open());
        for pos in [[655., -30., 250.], [658., -27.5, 218.], [661., -27.5, 204.1]] {
            now += 500;
            let outside = engine.tick(pos, WARRIOR, now).unwrap();
            assert!(!live(&engine, nogg));
            assert!(!said(&outside.replies, nogg, 21376));
        }
        waiting_nogg(&engine.on_zone_ready(WARRIOR, now).unwrap().replies, nogg, post);
        // Even a close stale click or strike before the next proximity tick cannot pull him.
        let hp = remaining_health(&engine, nogg);
        assert!(engine.handle(&click(nogg), 77, post, WARRIOR, now).unwrap().replies.is_empty());
        let early = engine.attack(nogg, post, WARRIOR, 0, now).unwrap();
        assert!(early.kills.is_empty() && early.rewards.is_empty());
        assert_eq!(remaining_health(&engine, nogg), hp);
        assert!(!live(&engine, nogg));
        assert!(!engine.fight_run().unwrap().exit_is_open());
        now += 1500;
        let approach = engine.tick([660., -27., 188.], WARRIOR, now).unwrap();
        assert!(live(&engine, nogg));
        assert!(!spawned(&approach.replies).contains(&nogg));
        let bar = |on: u8| [vec![32, 0, 9, 0], nogg.to_le_bytes().to_vec(), vec![on]].concat();
        assert!(!approach.replies.contains(&bar(1)));
        now += 700;
        let pos = engine.standing_enemies().into_iter().find(|e| e.0 == nogg).unwrap().1;
        let hit = engine.attack(nogg, pos, WARRIOR, 0, now).unwrap();
        assert!(hit.replies.contains(&bar(1)));
        let defeat = warrior_kill_packets(&mut engine, nogg, &mut now);
        assert!(!defeat.contains(&bar(0)), "empty bar stays until the exit");
        let cleared = engine.on_zone_ready(WARRIOR, now).unwrap();
        assert!(!spawned(&cleared.replies).contains(&nogg));
        let run = engine.fight_run().unwrap();
        assert!(run.exit_is_open());
        assert_eq!(run.goal("bonus").unwrap().1, if island { 3 } else { 0 });
        assert!(fight.exit_spot()[2] < 180.0);
        let win = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 500).unwrap();
        assert_eq!(win.win_completed, Some(14042));
        assert_eq!(engine.exit().unwrap().zoning.unwrap().position, gate);
    }
}

#[test]
fn snarling_hedges_clearing_has_two_casting_statues_and_no_bears_on_the_maze_walls() {
    let mut engine = shipped_engine();
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14042, at([0.; 3]), WARRIOR).unwrap();
    let ready = engine.on_zone_ready(WARRIOR, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition();
    let mouths = ["statue_5", "statue_6"].map(|key| actor(fight, key));
    let mut ranks = [0; 3];
    let mut clearing = std::collections::BTreeSet::new();
    for p in ready.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0])) {
        let bear = osfr_tools::startup_world::parse_add_npc(p).unwrap();
        if bear.name_string_id != 3744 { continue; }
        let [_, y, z, _] = bear.position;
        if z < 340. {
            assert!((y + 30.).abs() < 0.2, "Cursed Bear above the maze floor: {:?}", bear.position);
            assert_eq!((bear.hide_nameplate, bear.unknown_flag_41), (0, 1));
            if z > 300. {
                clearing.insert(bear.actor_id);
                ranks[usize::from(z > 320.) + usize::from(z > 328.)] += 1;
            }
        }
    }
    assert_eq!(ranks, [4, 2, 3]);
    let mut releases = [Vec::new(), Vec::new()];
    for step in 0..=75 {
        // Approach the left head first. Both should already be active before melee.
        let pos = [664., -30., (348. - step as f32).max(322.)];
        let now = 1100 + step * 100;
        let tick = engine.tick(pos, WARRIOR, now).unwrap();
        let mut casts = Vec::new();
        let mut flashes = Vec::new();
        let mut vipers = Vec::new();
        for p in &tick.replies {
            if p.starts_with(&[125, 0]) {
                clearing.remove(&u64::from_le_bytes(p[2..10].try_into().unwrap()));
            }
            if p.starts_with(&[35, 0, 8, 0]) && p[12..16] == 2001_i32.to_le_bytes() {
                casts.push(u64::from_le_bytes(p[4..12].try_into().unwrap()));
            } else if p.starts_with(&[35, 0, 16, 0]) && p[20..24] == 16367_i32.to_le_bytes() {
                flashes.push(u64::from_le_bytes(p[4..12].try_into().unwrap()));
            } else if p.starts_with(&[35, 0, 2, 0]) {
                let n = osfr_tools::startup_world::parse_add_npc(p).unwrap();
                if n.name_string_id != 4230 { continue; }
                assert_eq!((n.model_id, n.hide_nameplate, n.unknown_flag_41), (180, 0, 1));
                let (i, &(guid, spot)) = mouths.iter().enumerate().find(|(_, (_, spot))|
                    (n.position[0] - spot[0]).abs() < 0.2).expect("viper did not leave the mouth");
                assert!((1.5..2.1).contains(&(n.position[2] - spot[2])));
                vipers.push(guid);
                releases[i].push(now);
            }
        }
        assert_eq!(casts, vipers);
        assert_eq!(flashes, vipers);
    }
    for times in &releases {
        assert_eq!(times.len(), 2);
        assert_eq!(times[1] - times[0], 5000);
    }
    assert!(clearing.is_empty(), "bypassed the outer ranks: {clearing:?}");
    assert!(releases[0][0] < releases[1][0]);
}

#[test]
fn snarling_hedges_snake_statue_stops_spawning_on_destruction() {
    let mut engine = shipped_engine();
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14042, at([0.; 3]), WARRIOR).unwrap();
    engine.on_zone_ready(WARRIOR, 2000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (statue, pos) = actor(&fight, "statue_1");
    let mut now = 2000;
    let brood = [1, 2, 3, 4].map(|i| actor(&fight, &format!("viper_1_{i}")).0);
    let snakes = |engine: &EncounterEngine| engine.standing_enemies().into_iter()
        .filter_map(|e| brood.contains(&e.0).then_some(e.0)).collect::<Vec<_>>();
    assert!(snakes(&engine).is_empty());
    for _ in 0..16 {
        now += 500;
        engine.tick(pos, WARRIOR, now).unwrap();
    }
    let emerged = snakes(&engine);
    assert_eq!(emerged.len(), 2);
    warrior_kill(&mut engine, statue, &mut now);
    for id in emerged { warrior_kill(&mut engine, id, &mut now); }
    for _ in 0..16 {
        now += 500;
        engine.tick(pos, WARRIOR, now).unwrap();
    }
    assert!(snakes(&engine).is_empty());
}

#[test]
fn wraiths_of_wrath_opens_the_exit_on_the_fifteenth_wraith_without_a_second_wave() {
    let mut engine = shipped_engine();
    engine.load_behaviours(&content_dir().join("behaviours.json")).unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let zone = engine.begin(14105, at([-2488.4, -0.352, 1310.2]), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "bs_random_encounter_01");
    let ready = engine.on_zone_ready(WARRIOR, 2000).unwrap();
    assert!(objective(&ready.replies, 1).contains(&(141356, 15)));
    let wraiths = engine.standing_enemies();
    assert_eq!(wraiths.len(), 15);
    for &(guid, _, _) in &wraiths {
        let npc = combat_plate(&ready.replies, guid);
        assert_eq!((npc.model_id, npc.name_string_id), (751, 141352));
    }
    // 8F4ZomE2kxI: the far shore stays populated while the player clears the west.
    for now in (2250..=12000).step_by(250) {
        engine.tick(zone.position, WARRIOR, now).unwrap();
    }
    let remaining = engine.standing_enemies();
    assert!(remaining.iter().any(|e| e.1[2] < 125.0));
    assert!(remaining.iter().any(|e| e.1[2] > 190.0));
    let mut now = 12000;
    for (i, (guid, _, _)) in wraiths.into_iter().enumerate() {
        assert!(!engine.fight_run().unwrap().exit_is_open());
        warrior_kill(&mut engine, guid, &mut now);
        assert_eq!(engine.fight_run().unwrap().goal("wraiths").unwrap().1, i as u32 + 1);
    }
    let run = engine.fight_run().unwrap();
    assert!(run.exit_is_open());
    let fight = run.definition();
    let win = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 500).unwrap();
    assert_eq!(win.win_completed, Some(14105));
}

#[test]
fn lukov_speaks_only_after_the_clear_and_yields_kill_credit_separately() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let zone = engine.begin(14105, at([-2488.4, -0.352, 1310.2]), WARRIOR).unwrap().zoning.unwrap();
    engine.on_zone_ready(WARRIOR, 2000).unwrap();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (speaker, at) = actor(&fight, "speaker");
    let (hostile, _) = actor(&fight, "lukov");
    let (traveler, _) = actor(&fight, "traveler");
    let check_drain = |packets: &[Vec<u8>]| {
        let caster = quest_marker_packets::spawn_index(packets, speaker).unwrap();
        let target = quest_marker_packets::spawn_index(packets, traveler).unwrap();
        let npc = osfr_tools::startup_world::parse_add_npc(&packets[target]).unwrap();
        assert_eq!((npc.model_id, npc.name_string_id, npc.disposition), (505, 139314, 1));
        let beam = packets.iter().position(|p| p.starts_with(&[35, 0, 41, 0])
            && p[4..12] == traveler.to_le_bytes() && p[16..20] == 15223_i32.to_le_bytes()
            && p[20..28] == speaker.to_le_bytes()).unwrap();
        assert!(caster < beam && target < beam);
        assert!(packets.iter().any(|p| p.starts_with(&[35, 0, 8, 0])
            && p[4..12] == traveler.to_le_bytes() && p[12..16] == 1401_i32.to_le_bytes()));
        assert!(!packets.iter().any(|p| dome_effect(p, 15972)));
    };
    let mut now = 2000;
    let mut enemies = engine.standing_enemies();
    let last = enemies.pop().unwrap().0;
    for (guid, _, _) in enemies {
        warrior_kill(&mut engine, guid, &mut now);
    }
    assert_eq!(engine.fight_run().unwrap().life(traveler), Some(director::Life::Waiting));
    check_drain(&warrior_kill_packets(&mut engine, last, &mut now));
    check_drain(&engine.on_zone_ready(WARRIOR, now + 100).unwrap().replies);
    now += 20000;
    let distant = engine.tick(zone.position, WARRIOR, now).unwrap();
    assert!(!said(&distant.replies, speaker, 384198));
    assert!(engine.standing_enemies().is_empty());
    assert_eq!(engine.fight_run().unwrap().life(speaker), Some(director::Life::Alive));
    engine.tick(at, WARRIOR, now + 100).unwrap();
    let burst = engine.tick(at, WARRIOR, now + 2100).unwrap();
    assert_eq!(burst.replies.iter().filter(|p| dome_effect(p, 15972)
        && p[4..12] == traveler.to_le_bytes()).count(), 1);
    assert_eq!(engine.fight_run().unwrap().life(traveler), Some(director::Life::Alive));
    let gone = engine.tick(at, WARRIOR, now + 3100).unwrap();
    let end = gone.replies.iter().position(|p| p.starts_with(&[35, 0, 42, 0])
        && p[4..12] == traveler.to_le_bytes() && p[12..16] == 2_i32.to_le_bytes()).unwrap();
    assert!(gone.replies[end + 1..].iter().any(|p| p.starts_with(&[35, 0, 3, 0])
        && p[6..14] == traveler.to_le_bytes()));
    assert!(gone.kills.is_empty());
    let reload = engine.on_zone_ready(WARRIOR, now + 3200).unwrap();
    assert!(!spawned(&reload.replies).contains(&traveler));
    assert!(!reload.replies.iter().any(|p| dome_effect(p, 15972)));
    for (delay, line) in [(4100, 384198), (8100, 384208), (12100, 384209)] {
        let speech = engine.tick(at, WARRIOR, now + delay).unwrap();
        assert!(said(&speech.replies, speaker, line), "missing line {line}");
        assert!(engine.standing_enemies().is_empty());
    }
    now += 18100;
    let change = engine.tick(at, WARRIOR, now).unwrap();
    assert!(change.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0]) && p[6..14] == speaker.to_le_bytes()));
    let npc = combat_plate(&change.replies, hostile);
    assert_eq!((npc.model_id, npc.name_string_id, npc.disposition), (404, 78458, 0));
    assert!(change.kills.is_empty());
    let kill = warrior_kill_packets(&mut engine, hostile, &mut now);
    let neutral = kill.iter().position(|p| p.starts_with(&[35, 0, 28, 0])
        && p[4..12] == hostile.to_le_bytes() && p[12..16] == 1_i32.to_le_bytes()).unwrap();
    assert!(kill[neutral + 1..].iter().any(|p| p.starts_with(&[35, 0, 3, 0])
        && p[6..14] == hostile.to_le_bytes() && p[14] == 1));
    let run = engine.fight_run().unwrap();
    assert_eq!(run.kills, 16);
    assert_eq!(run.goal("wraiths").unwrap().1, 15);
    assert!(run.exit_is_open());
}

#[test]
fn bigfoot_lair_rescuers_follow_only_after_contact_and_the_correct_pair() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    let entry = engine.begin(14116, at([0.; 3]), WARRIOR).unwrap().zoning.unwrap().position;
    engine.on_zone_ready(WARRIOR, 1000).unwrap();
    engine.toggle_god();
    let fight = fights().remove(&14116).unwrap();
    let (edmond, start) = actor(&fight, "edmond");
    let (tyra, rescue) = actor(&fight, "tyra");
    let moves = |packets: &[Vec<u8>], who: u64| packets.iter()
        .any(|p| p.starts_with(&[125, 0]) && p[2..10] == who.to_le_bytes());
    assert!(!said(&engine.tick(entry, WARRIOR, 4000).unwrap().replies, edmond, 428938));
    assert!(said(&engine.tick(start, WARRIOR, 4250).unwrap().replies, edmond, 428938));
    let mut now = 4500;
    for key in ["fire_1", "fire_2"] {
        let packets = warrior_kill_packets(&mut engine, actor(&fight, key).0, &mut now);
        assert!(!said(&packets, tyra, 429142));
    }
    now += 250;
    let near = engine.tick(rescue, WARRIOR, now).unwrap();
    assert!(said(&near.replies, tyra, 428975));
    assert!(moves(&near.replies, edmond));
    warrior_kill(&mut engine, actor(&fight, "tyra_left").0, &mut now);
    let path = actor(&fight, "tyra_right").1;
    now += 250;
    let before = engine.tick(path, WARRIOR, now).unwrap();
    assert!(!moves(&before.replies, tyra));
    assert!(!said(&before.replies, tyra, 429142));
    let mut rescued = warrior_kill_packets(&mut engine, actor(&fight, "tyra_right").0, &mut now);
    now += 250;
    rescued.extend(engine.tick(path, WARRIOR, now).unwrap().replies);
    assert!(said(&rescued, tyra, 429142));
    assert!(moves(&rescued, tyra));
    assert!(!engine.fight_run().unwrap().exit_is_open());
    let boss = actor(&fight, "bigfoot").0;
    let reveal = warrior_kill_packets(&mut engine, boss, &mut now);
    assert!(said(&reveal, actor(&fight, "robbie").0, 429240));
    assert!(!said(&reveal, edmond, 429246));
    let later = engine.tick(fight.exit_spot(), WARRIOR, now + 3000).unwrap();
    assert!(said(&later.replies, edmond, 429246));
    take_dungeon_exit(&mut engine, &fight, now + 3000);
}

#[test]
fn bigfoot_defender_uses_the_speakers_and_hud_colours_in_the_ambush_and_rescue() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14115, at([0.; 3]), WARRIOR).unwrap();
    engine.on_zone_ready(WARRIOR, 1000).unwrap();
    let fight = fights().remove(&14115).unwrap();
    let (bigfoot, spot) = actor(&fight, "bigfoot");
    let edmond = actor(&fight, "edmond").0;
    let mut lines = Vec::new();
    let mut collect = |packets: Vec<Vec<u8>>| {
        for p in packets {
            let r = unframe(&p);
            if r.starts_with(&[15, 0, 4, 0]) {
                let speaker = u64::from_le_bytes(r[4..12].try_into().unwrap());
                if speaker == bigfoot || speaker == edmond {
                    let id = i32::from_le_bytes(r[12..16].try_into().unwrap());
                    assert_eq!(r[18], 1, "speaker announcement, not a chat bubble");
                    lines.push((speaker, id, r[19]));
                }
            }
        }
    };
    let mut now = 1250;
    for _ in 0..3 {
        collect(engine.tick(spot, WARRIOR, now).unwrap().replies);
        now += 2000;
    }
    for name in ["edmond", "tyra", "kaela", "jake"] {
        collect(warrior_kill_packets(&mut engine, actor(&fight, name).0, &mut now));
    }
    for delta in [2000, 6000] {
        collect(engine.tick(spot, WARRIOR, now + delta).unwrap().replies);
    }
    assert_eq!(lines, [
        (bigfoot, 429392, 0), (edmond, 429387, 1), (bigfoot, 429393, 0),
        (bigfoot, 429412, 0), (bigfoot, 429413, 0), (bigfoot, 429414, 0),
    ]);
}

#[test]
fn bigfoot_defender_counts_out_of_order_and_can_be_lost_before_the_last_counselor() {
    use director::fight::GoalState::{Active, Done};
    let fight = fights().remove(&14115).unwrap();
    let ambush = || {
        let mut replay = fight_kit::Replay::start(&fight, 1);
        replay.fact(director::Signal::Reached { place: "guard".into() });
        assert_eq!(replay.living("counselors").len(), 4);
        replay
    };
    let mut replay = ambush();
    for name in ["jake", "tyra", "kaela"] {
        replay.kill(replay.guid(name));
        assert_eq!(replay.run.goal(&format!("stop_{name}")).unwrap().0, Done);
    }
    assert_eq!(replay.run.goal("stop_edmond").unwrap().0, Active);
    assert_eq!(replay.run.goal("protect"), Some((Active, 3, 4)));
    assert!(!replay.run.exit_is_open());
    replay.kill(replay.guid("edmond"));
    assert!(replay.run.exit_is_open());
    assert_eq!(replay.leave(), [director::DirectorAct::Win]);

    let mut lost = ambush();
    lost.kill(lost.guid("bigfoot"));
    assert_eq!(lost.run.outcome(), Some(false));
    assert!(!lost.run.exit_is_open());
}

#[test]
fn waiting_beside_lukov_through_the_last_kill_and_relogging_does_not_skip_or_repeat_him() {
    let fight = fights().remove(&14105).unwrap();
    let mut replay = fight_kit::Replay::start(&fight, 1);
    let approach = || director::Signal::Reached { place: "relic".into() };
    replay.fact(approach());
    replay.step(30000);
    assert!(replay.living("kind:lukov").is_empty());
    assert_eq!(replay.clear("kind:b5_vengeful_wraith"), 15);
    replay.step(2000);
    assert_eq!(replay.living("actor:traveler").len(), 1);
    assert_eq!(replay.living("actor:speaker").len(), 1);
    let saved = replay.run.save();
    replay.run = director::Run::restore(&fight, &saved, replay.now).unwrap();
    let after = replay.step(16000);
    assert!(!after.iter().any(|a| matches!(a, director::DirectorAct::Effect { .. })));
    assert!(replay.living("actor:traveler").is_empty());
    assert!(replay.living("actor:speaker").is_empty());
    assert_eq!(replay.clear("actor:lukov"), 1);
    replay.fact(approach());
    replay.step(30000);
    assert!(replay.living("kind:lukov").is_empty());
    assert_eq!(replay.run.kills, 16);
}

#[test]
fn bone_bog_road_pack_closes_in_before_the_first_archer_volley() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 16);
    let start = engine.begin(13072, at([-2386.58, -23.79, 1236.64]), WARRIOR).unwrap().zoning.unwrap();
    engine.on_zone_ready(WARRIOR, 2000).unwrap();
    let fight = engine.fight_run().unwrap().definition().clone();
    let road: Vec<_> = (1..=7).map(|n| actor(&fight, &format!("gate_{n}"))).collect();
    // Registered TjpDl22Lwpk positions at 60.40, 62.20 and 64.35 s. Sample every 50 ms.
    let lamp = [558.865, -32.9, 582.026];
    let volley = [567.371, -32.9, 591.606];
    let mut now = 2000;
    for (from, to, count) in [(start.position, lamp, 36), (lamp, volley, 43)] {
        for step in 1..=count {
            let pos = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * step as f32 / count as f32);
            now += 50;
            engine.tick(pos, WARRIOR, now).unwrap();
        }
        let enemies = engine.standing_enemies();
        for (index, &(guid, home)) in road.iter().enumerate() {
            let at = enemies.iter().find(|e| e.0 == guid).unwrap().1;
            if to == lamp {
                assert_eq!(at, home, "arrival should not pull the road pack");
            } else {
                let gap = (at[0] - volley[0]).hypot(at[2] - volley[2]);
                assert_ne!(at, home, "Wraith {index} still waiting at first contact");
                match index {
                    0..=1 => assert!(gap < 5., "lead pair still {gap} m away"),
                    2..=3 => assert!((5.0..12.0).contains(&gap), "purple pair {gap} m away"),
                    _ => assert!(gap > 12., "rear rank already at {gap} m"),
                }
            }
        }
    }
}

#[test]
fn bone_bog_crypt_wraiths_rise_once_and_only_final_deaths_count() {
    use osfr_tools::encounter::animation;
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 16);
    engine.begin(13072, at([-2386.58, -23.79, 1236.64]), WARRIOR).unwrap();
    let ready = engine.on_zone_ready(WARRIOR, 2000).unwrap();
    let fight = engine.fight_run().unwrap().definition().clone();
    let crypt: Vec<_> = engine.standing_enemies().into_iter()
        .filter(|(_, [x, _, z], _)| (570.0..615.0).contains(x) && (620.0..650.0).contains(z))
        .collect();
    // TjpDl22Lwpk 85.80: the two alongside the lamp separate as they turn.
    assert_eq!(crypt.len(), 9);
    for &(guid, _, _) in &crypt {
        let npc = combat_plate(&ready.replies, guid);
        assert_eq!((npc.model_id, npc.name_string_id), (751, 118994));
    }
    let (guid, pos) = actor(&fight, "north_1");
    let mut now = 2000;
    let fall = loop {
        now += 700;
        assert!(now < 100_000, "no first fall");
        let hit = engine.attack(guid, pos, WARRIOR, 0, now).unwrap();
        assert!(!hit.kills.iter().any(|k| k.guid == guid));
        if hit.replies.contains(&animation(guid, 1402, false)) { break hit; }
    };
    assert!(fall.replies.contains(&animation(guid, 1152, true)));
    let hp = |engine: &EncounterEngine| engine.state().active.as_ref().unwrap().enemies.iter()
        .find(|e| e.guid == guid).unwrap().health;
    let restored = hp(&engine);
    let rise = animation(guid, 1403, false);
    let waiting = engine.tick(pos, WARRIOR, now + 7500).unwrap();
    assert!(!waiting.replies.contains(&rise));
    engine.attack(guid, pos, WARRIOR, 0, now + 7600).unwrap();
    assert_eq!(hp(&engine), restored);
    now += 8000;
    let up = engine.tick(pos, WARRIOR, now).unwrap();
    assert!(up.replies.contains(&rise) && up.replies.contains(&animation(guid, 1, true)));
    now += 500;
    assert!(!engine.tick(pos, WARRIOR, now).unwrap().replies.contains(&rise));
    warrior_kill(&mut engine, guid, &mut now);
    assert_eq!(hp(&engine), 0);
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    assert!(!engine.fight_run().unwrap().exit_is_open());

    // A Studio clear must not stall on the other prone actors or award a second kill.
    let clear = engine.debug_win(now + 1000).unwrap();
    for (id, _, _) in crypt {
        assert_eq!(clear.kills.iter().filter(|k| k.guid == id).count(), usize::from(id != guid));
    }
}

#[test]
fn bone_bog_skeleton_spins_after_melee_and_can_be_evaded() {
    use osfr_tools::encounter::animation;
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 16);
    engine.begin(13072, at([-2386.58, -23.79, 1236.64]), WARRIOR).unwrap();
    engine.on_zone_ready(WARRIOR, 2000).unwrap();
    let fight = engine.fight_run().unwrap().definition();
    for n in 1..=3 {
        let (guid, [x, y, z]) = actor(fight, &format!("grave_{n}"));
        let mut run = engine.clone();
        let near = [x + 1.5, y, z];
        let damage = |packets: &[Vec<u8>]| packets.iter().filter(|p|
            p.starts_with(&[32, 0, 7, 0]) && p[4..12] == guid.to_le_bytes()
        ).map(|p| u32::from_le_bytes(p[28..32].try_into().unwrap())).sum::<u32>();
        let spin = animation(guid, 1011, false);
        let mut normal = 0;
        for now in (2100..3800).step_by(100) {
            let tick = run.tick(near, WARRIOR, now).unwrap();
            assert!(!tick.replies.contains(&spin));
            normal += damage(&tick.replies);
        }
        assert_eq!(normal, 90);
        let start = run.tick(near, WARRIOR, 3800).unwrap();
        assert!(start.replies.contains(&spin));
        assert!(start.replies.iter().any(|p| dome_effect(p, 15586) && p[4..12] == guid.to_le_bytes()));
        assert_eq!(damage(&start.replies), 0);
        let miss = run.clone().tick([x + 5., y, z], WARRIOR, 3900).unwrap();
        assert_eq!(damage(&miss.replies), 0);
        let hit = run.tick(near, WARRIOR, 3900).unwrap();
        assert!(hit.replies.iter().any(|p| dome_effect(p, 5462) && p[4..12] == guid.to_le_bytes()));
        assert_eq!(damage(&hit.replies), 137);
        assert_eq!(run.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    }
}

#[test]
fn bone_bog_first_skeleton_waits_on_the_steps_and_survives_the_four_opening_arrows() {
    use osfr_tools::encounter::kits::WeaponFacts;
    const ARCHER: i32 = 35;
    let mut run = shipped_engine();
    run.set_player_guid(77);
    run.set_player_job(ARCHER, 16);
    run.equip_weapon(ARCHER, WeaponFacts { item_id: 75029, power: 5, ..Default::default() });
    run.begin(13072, at([0.; 3]), ARCHER).unwrap();
    let ready = run.on_zone_ready(ARCHER, 1000).unwrap();
    let (guid, _) = actor(run.fight_run().unwrap().definition(), "grave_1");
    // TjpDl22Lwpk 106.97–107.87: beside the door rings, behind the foreground grave.
    let [x, y, z, _] = combat_plate(&ready.replies, guid).position;
    assert!((x - 625.82).hypot(z - 650.07) < 1.0 && (y + 31.84).abs() < 0.15);
    run.tick([612., -33., 649.], ARCHER, 1100).unwrap();
    let position = |e: &EncounterEngine| e.standing_enemies().into_iter().find(|s| s.0 == guid).unwrap().1;
    assert_eq!(position(&run), [x, y, z]);
    run.tick([615., -33., 650.], ARCHER, 1200).unwrap();
    assert!(position(&run)[0] < x);
    for (i, now) in [2000, 2750, 3500, 4250, 7250].into_iter().enumerate() {
        let hit = run.cast_slot(0, guid, [x - 2., y, z], ARCHER, now).unwrap();
        assert_eq!(hit.kills.iter().any(|k| k.guid == guid), i == 4);
        assert_eq!(run.fight_run().unwrap().goal("bonus").unwrap().1, u32::from(i == 4));
    }
}


#[test]
fn bone_bog_ridge_flock_closes_before_the_diggers_and_does_not_respawn() {
    let mut run = shipped_engine();
    run.set_player_guid(77);
    run.set_player_job(WARRIOR, 16);
    run.begin(13072, at([-2386.58, -23.79, 1236.64]), WARRIOR).unwrap();
    let ready = run.on_zone_ready(WARRIOR, 2000).unwrap();
    let fight = run.fight_run().unwrap().definition();
    let miners = ["path_1", "path_2", "path_3"].map(|name| actor(fight, name));
    for (guid, _) in miners {
        let miner = combat_plate(&ready.replies, guid);
        assert_eq!(miner.model_id, 10);
    }
    // TjpDl22Lwpk 134–136 s: cross the rise, don't teleport into the flock.
    let approach = [544., -30.4, 619.];
    let crest = [531., -26.6, 614.];
    run.tick(approach, WARRIOR, 2100).unwrap();
    let before = run.standing_enemies();
    let mut birds = Vec::new();
    for step in 1..=20 {
        let pos = std::array::from_fn(|i| approach[i] + (crest[i] - approach[i]) * step as f32 / 20.);
        let tick = run.tick(pos, WARRIOR, 2100 + step * 100).unwrap();
        for packet in tick.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0])) {
            let guid = u64::from_le_bytes(packet[4..12].try_into().unwrap());
            let npc = combat_plate(&tick.replies, guid);
            assert_eq!((npc.model_id, npc.name_string_id), (198, 414851));
            birds.push(guid);
        }
    }
    let active = run.standing_enemies();
    assert_eq!(birds.len(), 6);
    assert_eq!(active.len(), before.len() + 6);
    assert!(active.iter().any(|(guid, p, _)| birds.contains(guid)
        && (p[0] - crest[0]).hypot(p[2] - crest[2]) < 5.));
    for (guid, home) in miners {
        assert_eq!(active.iter().find(|e| e.0 == guid).unwrap().1, home);
    }
    run.tick(approach, WARRIOR, 4200).unwrap();
    run.tick(crest, WARRIOR, 4300).unwrap();
    assert_eq!(run.standing_enemies().len(), active.len());
    assert!(!run.fight_run().unwrap().exit_is_open());
}

fn cast_glow(p: &[u8], caster: u64) -> bool {
    p.starts_with(&[35, 0, 41, 0]) && p[4..12] == caster.to_le_bytes()
        && p[16..20] == 5332_i32.to_le_bytes()
}

#[test]
fn bone_bog_hollow_barrels_and_west_guards_join_in_stages() {
    let mut run = shipped_engine();
    run.set_player_guid(77);
    run.set_player_job(WARRIOR, 16);
    run.begin(13072, at([-2386.58, -23.79, 1236.64]), WARRIOR).unwrap();
    run.toggle_god();
    let ready = run.on_zone_ready(WARRIOR, 2000).unwrap();
    let fight = run.fight_run().unwrap().definition();
    let mut road = Vec::new();
    let mut barrels = Vec::new();
    let mut elementals = 0;
    for (i, slot) in fight.roster.iter().enumerate() {
        let [x, _, z] = slot.spot;
        if !(485.0..510.0).contains(&x) || !(580.0..625.0).contains(&z) {
            continue;
        }
        let guid = fight.guid(Some(i));
        let npc = combat_plate(&ready.replies, guid);
        if npc.model_id == 767 {
            assert!(z < 600.);
            assert_eq!(npc.name_string_id, 115851);
            elementals += 1;
        } else {
            assert_eq!((npc.model_id, npc.name_string_id), (10, 414852));
        }
        let group = if z < 600. { &mut road } else { &mut barrels };
        group.push((guid, slot.spot));
    }
    assert_eq!((elementals, road.len(), barrels.len()), (1, 4, 3));


    let (caster, home) = actor(fight, "west_caster");
    let necro = combat_plate(&ready.replies, caster);
    assert_eq!((necro.model_id, necro.name_string_id), (751, 414861));
    let miners = [1, 2, 3, 4, 5].map(|n| actor(fight, &format!("west_{n}")));
    for (guid, _) in miners {
        let miner = combat_plate(&ready.replies, guid);
        assert_eq!(miner.model_id, 10);
    }
    // TjpDl22Lwpk 140–176 s: fight on the road, turn at the barrels, then run uphill.
    let route = [[522.7, -24.8, 608.6], [519.5, -24.9, 600.1], [511., -24.7, 592.7],
        [505.7, -24.6, 591.6], [508.9, -24.6, 590.5], [508.9, -24.6, 591.6],
        [500.4, -24.6, 595.9], [497.2, -24.6, 598.], [498.3, -24.6, 595.9],
        [507.8, -24.6, 605.4], [502.5, -23.1, 618.2], [505.7, -24.8, 634.2],
        [500.4, -24.7, 629.9], [496.1, -24.4, 631.], [496.1, -24.7, 629.9],
        [507.8, -24.8, 632.1], [513.1, -24.6, 635.2], [514.2, -24.6, 635.2], [516.3, -24.6, 638.4]];
    let mut now = 2000;
    let mut casts = Vec::new();
    let mut bats = Vec::new();
    for (leg, pair) in route.windows(2).enumerate() {
        for step in 1..=20 {
            let pos = std::array::from_fn(|i| pair[0][i] + (pair[1][i] - pair[0][i]) * step as f32 / 20.);
            now += 100;
            let tick = run.tick(pos, WARRIOR, now).unwrap();
            for p in &tick.replies {
                if cast_glow(p, caster) { casts.push(now); }
                if p.starts_with(&[35, 0, 2, 0]) {
                    let guid = u64::from_le_bytes(p[4..12].try_into().unwrap());
                    let npc = combat_plate(&tick.replies, guid);
                    if npc.model_id == 28 {
                        assert_eq!(npc.name_string_id, 422782);
                        bats.push((guid, now));
                    }
                }
            }
        }
        let alive = run.standing_enemies();
        let position = |guid| alive.iter().find(|e| e.0 == guid).unwrap().1;
        let moved = |&(guid, home): &(u64, [f32; 3])| position(guid) != home;
        let second = 142 + leg * 2;
        if second == 146 {
            assert!(road.iter().all(moved));
        }
        if second <= 150 {
            assert!(!barrels.iter().any(moved), "premature pull on leg {leg}");
        } else if second == 154 {
            assert!(barrels.iter().all(moved));
        }
        let distance = |guid| {
            let [x, _, z] = position(guid);
            (x - pair[1][0]).hypot(z - pair[1][2])
        };
        assert_eq!(position(caster), home);
        if second == 152 { assert!(miners.iter().all(|&(g, p)| position(g) == p)); }
        if second == 162 { assert!(miners[2..].iter().all(|&(g, p)| position(g) == p)); }
        if second == 166 {
            assert_eq!(bats.len(), 1);
            assert!(distance(bats[0].0) < 5.);
            assert!(miners[..2].iter().all(|&(g, _)| distance(g) < 6.));
            assert!(miners[2..].iter().all(|&(g, _)| distance(g) > 20.));
        }
        if second == 176 { assert!(miners[2..].iter().all(|&(g, _)| distance(g) < 6.)); }
    }
    assert_eq!(bats.len(), 1);
    assert_eq!(casts, [bats[0].1 - 1800]);
}

#[test]
fn bone_bog_killing_the_necromancer_interrupts_the_next_bat() {
    let mut run = shipped_engine();
    run.set_player_job(WARRIOR, 20);
    run.begin(13072, at([0.; 3]), WARRIOR).unwrap();
    run.on_zone_ready(WARRIOR, 2000).unwrap();
    run.toggle_god();
    let fight = run.fight_run().unwrap().definition();
    let (caster, pos) = actor(fight, "west_caster");
    let bats = [1, 2, 3].map(|n| actor(fight, &format!("west_bat_{n}")).0);
    let live = |run: &EncounterEngine| run.standing_enemies().into_iter()
        .filter_map(|e| bats.contains(&e.0).then_some(e.0)).collect::<Vec<_>>();
    let mut now = 2000;
    assert!(live(&run).is_empty());
    for cast in 0..3 {
        let mut glow = false;
        for _ in 0..60 {
            now += 100;
            if run.tick(pos, WARRIOR, now).unwrap().replies.iter().any(|p| cast_glow(p, caster)) {
                glow = true;
                break;
            }
        }
        assert!(glow && live(&run).is_empty());
        if cast == 2 {
            // A series of basic swings can outlast the cast. Require a lethal
            // hit inside the windup, not a kill after the bat already flew.
            run.set_consumable_buff(1000, 0, now + 1500);
            let start = now;
            warrior_kill(&mut run, caster, &mut now);
            assert!(now - start < 1800, "caster died after release");
            break;
        }
        for step in 1..=18 {
            now += 100;
            run.tick(pos, WARRIOR, now).unwrap();
            if step < 18 { assert!(live(&run).is_empty()); }
        }
        assert_eq!(live(&run), [bats[cast]]);
        warrior_kill(&mut run, bats[cast], &mut now);
    }
    for _ in 0..60 {
        now += 100;
        let tick = run.tick(pos, WARRIOR, now).unwrap();
        assert!(!tick.replies.iter().any(|p| cast_glow(p, caster)));
    }
    assert!(live(&run).is_empty());
    assert!(!run.fight_run().unwrap().exit_is_open());
}

#[test]
fn bone_bog_altar_wraiths_close_in_then_rise_in_order() {
    let mut run = shipped_engine();
    run.set_player_job(WARRIOR, 20);
    run.begin(13072, at([0.; 3]), WARRIOR).unwrap();
    let ready = run.on_zone_ready(WARRIOR, 2000).unwrap();
    run.toggle_god();
    let pack: Vec<_> = run.standing_enemies().into_iter()
        .filter(|(_, [x, _, z], _)| (520.0..570.0).contains(x) && (670.0..715.0).contains(z))
        .map(|(guid, pos, _)| (guid, pos)).collect();
    assert_eq!(pack.len(), 6);
    for &(guid, _) in &pack {
        let npc = combat_plate(&ready.replies, guid);
        assert_eq!(npc.model_id, 751);
    }
    // Two-second samples of the uphill turn in TjpDl22Lwpk, 178–186 s.
    let route = [[524.8, -24., 644.8], [525.9, -21.9, 655.5], [539.7, -18.9, 671.4],
        [542.9, -18.8, 676.8], [546.1, -18.8, 682.1]];
    let mut now = 2000;
    for pair in route.windows(2) {
        for step in 1..=20 {
            now += 100;
            let pos = std::array::from_fn(|i| pair[0][i] + (pair[1][i] - pair[0][i]) * step as f32 / 20.);
            run.tick(pos, WARRIOR, now).unwrap();
        }
        let enemies = run.standing_enemies();
        for &(guid, home) in &pack {
            let pos = enemies.iter().find(|e| e.0 == guid).unwrap().1;
            if pair[1] == route[1] { assert_eq!(pos, home); }
            if pair[1] == route[4] {
                assert!((pos[0] - route[4][0]).hypot(pos[2] - route[4][2]) < 10., "straggler at {pos:?}");
            }
        }
    }
    assert_staggered_rises(&mut run, &pack, route[4], now);
}

fn assert_staggered_rises(run: &mut EncounterEngine, pack: &[(u64, [f32; 3])], player: [f32; 3], mut now: u64) {
    use osfr_tools::encounter::animation;
    run.set_consumable_buff(1000, 0, now + 8000);
    let mut fallen = Vec::new();
    for &(guid, _) in pack {
        let pos = run.standing_enemies().into_iter().find(|e| e.0 == guid).unwrap().1;
        now += 700;
        let hit = run.attack(guid, pos, WARRIOR, 0, now).unwrap();
        assert!(hit.kills.is_empty() && hit.replies.contains(&animation(guid, 1402, false)));
        fallen.push((guid, now));
    }
    for &(guid, fell) in &fallen {
        let rise = animation(guid, 1403, false);
        assert!(!run.tick(player, WARRIOR, fell + 7900).unwrap().replies.contains(&rise));
        assert!(run.tick(player, WARRIOR, fell + 8000).unwrap().replies.contains(&rise));
    }
    assert_eq!(run.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    assert!(!run.fight_run().unwrap().exit_is_open());
}

#[test]
fn bone_bog_east_flock_leads_the_graveside_pack_only_once() {
    let mut run = shipped_engine();
    run.set_player_job(WARRIOR, 16);
    run.begin(13072, at([0.; 3]), WARRIOR).unwrap();
    let ready = run.on_zone_ready(WARRIOR, 2000).unwrap();
    run.toggle_god();
    let fight = run.fight_run().unwrap().definition();
    let (elemental, home) = actor(fight, "east_1");
    let plate = combat_plate(&ready.replies, elemental);
    assert_eq!(plate.model_id, 767);
    let rear = actor(fight, "east_9");
    // TjpDl22Lwpk 216–224 s, from the fence to the graves. The first volley is at 222 s.
    let route = [[563.1, -5.4, 749.1], [568.4, -3.4, 759.8], [551.4, -3.3, 770.4],
        [535.5, -3.2, 776.8], [523.8, -3.4, 780.]];
    let mut now = 2000;
    let mut flock = Vec::new();
    let mut side_bats = 0;
    for pair in route.windows(2) {
        for step in 1..=20 {
            now += 100;
            let pos = std::array::from_fn(|i| pair[0][i] + (pair[1][i] - pair[0][i]) * step as f32 / 20.);
            let tick = run.tick(pos, WARRIOR, now).unwrap();
            for guid in spawned(&tick.replies) {
                let npc = combat_plate(&tick.replies, guid);
                match npc.model_id {
                    198 => flock.push(guid),
                    28 => side_bats += 1,
                    other => panic!("unexpected arrival {other}"),
                }
            }
        }
        let alive = run.standing_enemies();
        let at = |guid| alive.iter().find(|e| e.0 == guid).unwrap().1;
        let gap = |p: [f32; 3]| (p[0] - pair[1][0]).hypot(p[2] - pair[1][2]);
        if pair[1] == route[1] {
            assert!(flock.is_empty());
            assert_eq!(at(elemental), home);
        } else if pair[1] == route[3] {
            assert_eq!(side_bats, 0, "the fence bat arrived before the first volley");
            assert!(flock.iter().filter(|&&id| gap(at(id)) < 5.).count() >= 2);
            assert!(gap(at(elemental)) > 5.);
            assert_eq!(at(rear.0), rear.1);
        } else if pair[1] == route[4] {
            assert!(gap(at(elemental)) < 6.);
            assert_ne!(at(rear.0), rear.1);
        }
    }
    assert_eq!(flock.len(), 10);
    assert_eq!(side_bats, 1);
    let count = run.standing_enemies().len();
    run.tick(route[1], WARRIOR, now + 100).unwrap();
    run.tick(route[3], WARRIOR, now + 200).unwrap();
    assert_eq!(run.standing_enemies().len(), count);
    assert!(!run.fight_run().unwrap().exit_is_open());
}

#[test]
fn bone_bog_fence_caster_sends_overlapping_bats_and_stops_on_death() {
    let mut run = shipped_engine();
    run.set_player_job(WARRIOR, 20);
    run.begin(13072, at([0.; 3]), WARRIOR).unwrap();
    let ready = run.on_zone_ready(WARRIOR, 2000).unwrap();
    run.toggle_god();
    let fight = run.fight_run().unwrap().definition();
    let (caster, fence) = actor(fight, "east_caster");
    let label = combat_plate(&ready.replies, caster);
    assert_eq!(label.name_string_id, 414861);
    let pool = [1, 2, 3, 4].map(|n| actor(fight, &format!("east_bat_{n}")).0);
    let west = [1, 2, 3].map(|n| actor(fight, &format!("west_bat_{n}")).0);
    let mut now = 2000;
    let mut casts = Vec::new();
    let mut flights = Vec::new();
    // TjpDl22Lwpk: the second dot leaves the fence while the first is still in flight.
    let route = [[568.4, -3.4, 759.8], [551.4, -3.3, 770.4], [535.5, -3.2, 776.8],
        [523.8, -3.4, 780.], [528., -3.6, 778.9], [525.9, -3.6, 778.9],
        [523.8, -3.5, 777.9], [533.3, -3.2, 778.9]];
    for pair in route.windows(2) {
        for step in 1..=20 {
            now += 100;
            let pos = std::array::from_fn(|i| pair[0][i] + (pair[1][i] - pair[0][i]) * step as f32 / 20.);
            let tick = run.tick(pos, WARRIOR, now).unwrap();
            if tick.replies.iter().any(|p| cast_glow(p, caster)) { casts.push(now); }
            for guid in spawned(&tick.replies) {
                assert!(!west.contains(&guid));
                if pool.contains(&guid) {
                    let bat = combat_plate(&tick.replies, guid);
                    assert_eq!(bat.model_id, 28);
                    flights.push((guid, now));
                }
            }
        }
    }
    assert_eq!(flights.len(), 2);
    assert_ne!(flights[0].0, flights[1].0);
    // The director consumes the glow signal on the next tick; the summon runs on
    // the actor's own clock. Allow one 100 ms frame between the two clocks.
    assert_eq!(casts.len(), flights.len());
    for (&start, &(_, release)) in casts.iter().zip(&flights) {
        assert!((1700..=1800).contains(&(release - start)));
    }
    assert_eq!(casts[1] - casts[0], 5500);
    let alive = run.standing_enemies();
    let position = |id| alive.iter().find(|e| e.0 == id).unwrap().1;
    assert_eq!(position(caster), fence);
    assert!(position(flights[0].0)[2] < 789. && position(flights[1].0)[2] > 797.);
    run.set_consumable_buff(1000, 0, now + 8000);
    warrior_kill(&mut run, flights[0].0, &mut now);
    for _ in 0..60 {
        now += 100;
        let tick = run.tick(fence, WARRIOR, now).unwrap();
        if tick.replies.iter().any(|p| cast_glow(p, caster)) { casts.push(now); break; }
    }
    assert_eq!(casts.len(), 3);
    warrior_kill(&mut run, caster, &mut now);
    assert!(now < casts[2] + 1800);
    for _ in 0..80 {
        now += 100;
        let tick = run.tick(fence, WARRIOR, now).unwrap();
        assert!(!spawned(&tick.replies).iter().any(|id| pool.contains(id)));
    }
    assert_eq!(run.fight_run().unwrap().goal("bonus").unwrap().1, 0);
}

#[test]
fn bone_bog_climb_separates_the_lamp_crest_flock_and_summit() {
    let mut run = shipped_engine();
    run.set_player_job(WARRIOR, 16);
    run.begin(13072, at([0.; 3]), WARRIOR).unwrap();
    let ready = run.on_zone_ready(WARRIOR, 2000).unwrap();
    run.toggle_god();
    let fight = run.fight_run().unwrap().definition();
    let front = ["ascent_1", "ascent_2"].map(|key| actor(fight, key));
    let lamp = ["lamp_1", "lamp_2", "lamp_3"].map(|key| actor(fight, key));
    let (caster, home) = actor(fight, "ascent_3");
    let bats = ["crest_bat_1", "crest_bat_2"].map(|key| actor(fight, key).0);
    let (scout, perch) = actor(fight, "crest_scout");
    let (elemental, summit) = actor(fight, "summit_1");
    for (guid, _) in front.iter().chain(&lamp) {
        combat_plate(&ready.replies, *guid);
    }
    let plate = combat_plate(&ready.replies, caster);
    assert_eq!(plate.name_string_id, 414861);
    let plate = combat_plate(&ready.replies, elemental);
    assert_eq!(plate.model_id, 767);
    // TjpDl22Lwpk 246–286 s: keep the pause at the crest before the final turn.
    let route = [
        (246, [500.4, -3.6, 763.]), (248, [484.4, -2.1, 755.5]),
        (250, [481.3, -2.2, 750.2]), (252, [478.1, -1.8, 752.3]),
        (254, [469.6, 0.4, 755.5]), (256, [458.9, 2.7, 758.7]),
        (258, [451.5, 6.1, 754.5]), (260, [450.4, 7., 750.2]),
        (262, [450.4, 6.7, 752.3]), (270, [450.4, 6.7, 752.3]),
        (272, [454.7, 6.6, 754.5]), (274, [453.6, 8.5, 748.1]),
        (276, [451.5, 8.1, 745.9]), (278, [453.6, 9.1, 736.4]),
        (280, [451.5, 8.5, 726.8]), (282, [451.5, 8.7, 721.5]),
        (284, [452.5, 8.7, 711.9]), (286, [453.6, 8.7, 705.5]),
    ];
    let mut now = 2000;
    let mut flock = Vec::new();
    let mut flashes = 0;
    let mut flights = Vec::new();
    for pair in route.windows(2) {
        let [(start, from), (end, to)] = [pair[0], pair[1]];
        let steps = (end - start) * 10;
        for step in 1..=steps {
            now += 100;
            let pos = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * step as f32 / steps as f32);
            let tick = run.tick(pos, WARRIOR, now).unwrap();
            if tick.replies.iter().any(|p| cast_glow(p, caster)) { flashes += 1; }
            for guid in spawned(&tick.replies) {
                let npc = combat_plate(&tick.replies, guid);
                match npc.model_id {
                    198 => flock.push(guid),
                    28 if bats.contains(&guid) => flights.push(guid),
                    other => panic!("unexpected ascent arrival {other} at {now}"),
                }
            }
        }
        let alive = run.standing_enemies();
        let at = |id| alive.iter().find(|e| e.0 == id).unwrap().1;
        let gap = |id| (at(id)[0] - to[0]).hypot(at(id)[2] - to[2]);
        assert_eq!(at(caster), home);
        if end <= 276 { assert_eq!(at(scout), perch); }
        if end <= 280 { assert_eq!(at(elemental), summit); }
        match end {
            250 => {
                assert!(front.iter().all(|&(id, _)| gap(id) < 6.));
                assert!(lamp.iter().all(|&(id, pos)| at(id) == pos));
            }
            256 => {
                assert!(lamp.iter().all(|&(id, _)| gap(id) < 7.));
                // At the lamp the red bat is behind the player, not from the crest.
                assert!(flights.is_empty() && flock.is_empty());
                assert_eq!(flashes, 0);
            }
            260 => {
                assert_eq!(flights.len(), 1);
                assert_eq!(flock.len(), 10);
                assert!(flock.iter().any(|&id| gap(id) < 6.));
            }
            262 | 270 => assert_eq!((flashes, flights.len()), (2, 2)),
            280 => assert_ne!(at(scout), perch),
            286 => assert_ne!(at(elemental), summit),
            _ => {}
        }
    }
    assert_eq!(flock.len(), 10);
    assert!(!run.fight_run().unwrap().exit_is_open());
}

#[test]
fn bone_bog_summit_wraiths_screen_the_elemental_then_rise_by_the_stones() {
    let mut run = shipped_engine();
    run.set_player_job(WARRIOR, 16);
    run.begin(13072, at([0.; 3]), WARRIOR).unwrap();
    let ready = run.on_zone_ready(WARRIOR, 2000).unwrap();
    run.toggle_god();
    let fight = run.fight_run().unwrap().definition();
    let (elemental, home) = actor(fight, "summit_1");
    let group = |name: &str, n| (1..=n).map(|i| actor(fight, &format!("summit_{name}_{i}"))).collect::<Vec<_>>();
    let front = group("front", 3);
    let flanks = group("flank", 4);
    let side = group("side", 2);
    let rear = group("rear", 4);
    for &(id, _) in front.iter().chain(&flanks).chain(&side).chain(&rear) {
        let npc = combat_plate(&ready.replies, id);
        assert_eq!(npc.model_id, 751);
    }
    // TjpDl22Lwpk 280–300 s. The player doubles back before the rear rank closes.
    let route = [[451.5, 8.5, 726.8], [451.5, 8.7, 721.5], [452.5, 8.3, 711.9],
        [453.6, 8.4, 705.5], [454.7, 8.5, 702.3], [453.6, 8.3, 706.6], [452.5, 8.7, 699.1],
        [453.6, 8.7, 690.6], [449.4, 8.5, 706.6], [449.4, 8.6, 705.5], [448.3, 8.5, 706.6]];
    let mut now = 2000;
    for (i, pair) in route.windows(2).enumerate() {
        for step in 1..=20 {
            now += 100;
            let pos = std::array::from_fn(|j| pair[0][j] + (pair[1][j] - pair[0][j]) * step as f32 / 20.);
            run.tick(pos, WARRIOR, now).unwrap();
        }
        let alive = run.standing_enemies();
        let at = |id| alive.iter().find(|e| e.0 == id).unwrap().1;
        let gap = |id| (at(id)[0] - pair[1][0]).hypot(at(id)[2] - pair[1][2]);
        if i == 0 {
            assert!(front.iter().all(|&(id, pos)| at(id) != pos));
            assert!(flanks.iter().chain(&side).all(|&(id, pos)| at(id) == pos));
            assert_eq!(at(elemental), home);
        }
        if i == 2 {
            assert!(front.iter().all(|&(id, _)| gap(id) < 6.));
            assert!(flanks.iter().chain(&side).all(|&(id, pos)| at(id) != pos));
            assert!(gap(elemental) > 8.);
        }
        if i == 5 { assert!(rear.iter().all(|&(id, pos)| at(id) == pos)); }
        if i == 9 { assert!(rear.iter().all(|&(id, _)| gap(id) < 9.)); }
    }
    assert_staggered_rises(&mut run, &rear, route[10], now);
}

#[test]
fn bone_bog_mausoleum_guards_lead_and_the_boss_bar_waits_for_damage() {
    let mut run = shipped_engine();
    run.set_player_job(WARRIOR, 16);
    run.begin(13072, at([0.; 3]), WARRIOR).unwrap();
    let ready = run.on_zone_ready(WARRIOR, 2000).unwrap();
    run.toggle_god();
    let fight = run.fight_run().unwrap().definition();
    let (boss, home) = actor(fight, "boss");
    let pack: Vec<_> = (1..=5).map(|i| actor(fight, &format!("door_{i}"))).collect();
    for &(id, _) in &pack {
        let npc = combat_plate(&ready.replies, id);
        assert_eq!(npc.model_id, 751);
    }
    let npc = combat_plate(&ready.replies, boss);
    assert_eq!(npc.name_string_id, 3082);
    let beam = |p: &Vec<u8>| p.starts_with(&[35, 0, 41, 0]) && p[4..12] == boss.to_le_bytes()
        && p[16..20] == 5486_i32.to_le_bytes();
    let bar = [vec![32, 0, 9, 0], boss.to_le_bytes().to_vec(), vec![1]].concat();
    assert!(ready.replies.iter().any(beam));
    assert!(!ready.replies.contains(&bar));
    // TjpDl22Lwpk 312–320 s. The hoods break formation before the bar appears.
    let route = [[450.4, 8.7, 702.3], [446.2, 8.7, 697.], [430.2, 12.9, 686.3],
        [420.6, 15.9, 684.2], [420.6, 15.9, 685.3]];
    let mut now = 2000;
    for (i, pair) in route.windows(2).enumerate() {
        for step in 1..=20 {
            now += 100;
            let pos = std::array::from_fn(|j| pair[0][j] + (pair[1][j] - pair[0][j]) * step as f32 / 20.);
            let tick = run.tick(pos, WARRIOR, now).unwrap();
            assert!(!tick.replies.contains(&bar));
            if i == 2 && step == 8 {
                let alive = run.standing_enemies();
                let at = |id| alive.iter().find(|e| e.0 == id).unwrap().1;
                assert_eq!(at(boss), home);
                assert!(pack[..2].iter().all(|&(id, pos)| at(id) != pos));
                assert!(pack[2..].iter().all(|&(id, pos)| at(id) == pos));
            }
        }
    }
    let pos = run.standing_enemies().into_iter().find(|e| e.0 == boss).unwrap().1;
    assert!(pos[0] > home[0]);
    let hit = run.attack(boss, pos, WARRIOR, 0, now + 700).unwrap();
    assert!(hit.replies.contains(&bar));
    let again = run.attack(boss, pos, WARRIOR, 0, now + 1400).unwrap();
    assert!(!again.replies.contains(&bar));
    let rejoin = run.on_zone_ready(WARRIOR, now + 1500).unwrap();
    assert!(rejoin.replies.contains(&bar) && rejoin.replies.iter().any(beam));
    assert_staggered_rises(&mut run, &pack, route[4], now + 1500);
}

#[test]
fn bone_bog_banshee_scream_stops_on_hit_miss_or_death_without_removing_the_beam() {
    use osfr_tools::encounter::animation;
    let mut run = shipped_engine();
    run.set_player_guid(77);
    run.set_player_job(WARRIOR, 16);
    run.begin(13072, at([0.; 3]), WARRIOR).unwrap();
    run.on_zone_ready(WARRIOR, 2000).unwrap();
    run.toggle_god();
    let (boss, [x, y, z]) = actor(run.fight_run().unwrap().definition(), "boss");
    let player = [x + 1.5, y, z];
    let cast = animation(boss, 1112, false);
    let hp = |engine: &EncounterEngine| engine.state().active.as_ref().unwrap().enemies.iter()
        .find(|s| s.guid == boss).unwrap().health;
    let full = hp(&run);
    let mut now = 2100;
    let start = loop {
        let tick = run.tick(player, WARRIOR, now).unwrap();
        if tick.replies.contains(&cast) { break tick; }
        assert!(now < 120000 && hp(&run) > 0, "expected a late scream before the kill");
        let pos = run.standing_enemies().into_iter().find(|e| e.0 == boss).unwrap().1;
        run.attack(boss, pos, WARRIOR, 0, now).unwrap();
        now += 700;
    };
    assert!(hp(&run) > 0 && hp(&run) * 4 <= full);
    let rings = start.replies.iter().find(|p| p.starts_with(&[35, 0, 41, 0])
        && p[4..12] == boss.to_le_bytes() && p[16..20] == 15946_i32.to_le_bytes()).unwrap();
    let stop = |p: &Vec<u8>| p.starts_with(&[35, 0, 42, 0]) && p[4..16] == rings[4..16];
    assert_ne!(rings[12..16], 3_i32.to_le_bytes());
    let mut interrupt = run.clone();
    interrupt.set_consumable_buff(1000, 0, now + 5000);
    let mut killed_at = now;
    let kill = warrior_kill_packets(&mut interrupt, boss, &mut killed_at);
    assert!(killed_at < now + 2000);
    assert!(kill.iter().any(stop));
    assert!(interrupt.fight_run().unwrap().exit_is_open());
    for (away, immune) in [(false, false), (true, false), (false, true)] {
        let mut attempt = run.clone();
        if !immune { attempt.toggle_god(); }
        let spot = if away { [x + 10., y, z] } else { player };
        for elapsed in (100..=2000).step_by(100) {
            let tick = attempt.tick(spot, WARRIOR, now + elapsed).unwrap();
            assert_eq!(tick.replies.iter().any(stop), elapsed == 2000);
            assert!(!tick.replies.contains(&cast));
            assert_eq!(attempt.has_status(77, "stun", now + elapsed), elapsed == 2000 && !away && !immune);
        }
        assert_eq!(attempt.has_status(77, "stun", now + 3499), !away && !immune);
        assert!(!attempt.has_status(77, "stun", now + 3500));
    }
}

#[test]
fn bone_bog_crest_sword_is_automatic_once_and_adds_flat_damage_until_expiry() {
    use osfr_tools::encounter::{kits::WeaponFacts, wire};
    const ARCHER: i32 = 35;
    let mut run = shipped_engine();
    run.load_power_ups(&content_dir().join("power_ups.json")).unwrap();
    run.set_player_guid(77);
    run.set_player_job(ARCHER, 16);
    run.equip_weapon(ARCHER, WeaponFacts { item_id: 75029, power: 5, ..Default::default() });
    run.begin(13072, at([0.; 3]), ARCHER).unwrap();
    run.on_zone_ready(ARCHER, 2000).unwrap();
    run.toggle_god();
    let crest = [451.48, 9., 745.94];
    let approach = run.tick(crest, ARCHER, 3000).unwrap();
    assert!(approach.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .any(|p| osfr_tools::startup_world::parse_add_npc(p).unwrap().model_id == 746));
    assert_eq!(run.pickup_count(), 1);
    assert!(!run.has_status(77, "damage_sword", 3000));
    let pickup = run.tick([453.606, 9.1, 736.364], ARCHER, 5000).unwrap();
    assert!(pickup.replies.iter().any(|p| p.starts_with(&[35, 0, 16, 0])
        && p[4..12] == 77_u64.to_le_bytes() && p[20..24] == 15507_i32.to_le_bytes()));
    assert_eq!(run.pickup_count(), 0);
    assert!(run.held_power_up().is_none());
    let tag = pickup.replies.iter().find(|p| p.starts_with(&[38, 0, 16, 0])).unwrap();
    let id = i32::from_le_bytes(tag[4..8].try_into().unwrap());
    assert_eq!(tag, &wire::tag_add(&wire::Tag { id, duration_ms: 15000, icon_id: 17342, name_id: 103699 }));
    let (boss, [x, y, z]) = actor(run.fight_run().unwrap().definition(), "boss");
    let player = [x + 1.5, y, z];
    // Replay both casts against a target that survives the whole volley. Check the
    // boundary without an intervening tick: input can arrive before the icon clears.
    // At 20000 Ember Arrow also rolls its secondary hit. Neither may retain the bonus.
    for (now, basic, fire) in [(19999, vec![3676], 3626), (20000, vec![2490, 1245], 2440)] {
        assert_eq!(run.has_status(77, "damage_sword", now), now < 20000);
        for (slot, expected) in [(0, basic), (1, vec![fire; 3])] {
            let cast = run.clone().cast_slot(slot, boss, player, ARCHER, now).unwrap();
            let hits: Vec<_> = cast.replies.iter().filter(|p| p.starts_with(&[32, 0, 7, 0]) && p[20..28] == boss.to_le_bytes())
                .map(|p| i32::from_le_bytes(p[28..32].try_into().unwrap())).collect();
            assert_eq!(hits, expected, "slot {slot} at {now}");
        }
    }
    let expired = run.tick(player, ARCHER, 20000).unwrap();
    assert!(expired.replies.contains(&wire::tag_remove(id)));
    run.tick(crest, ARCHER, 21000).unwrap();
    assert_eq!(run.pickup_count(), 0, "walking back does not farm another sword");
}

#[test]
fn bone_bog_door_pair_refreshes_one_root_without_disarming_the_archer() {
    use osfr_tools::encounter::wire;
    let mut run = shipped_engine();
    run.set_player_guid(77);
    run.set_player_job(35, 16);
    run.begin(13072, at([0.; 3]), 35).unwrap();
    run.on_zone_ready(35, 1000).unwrap();
    let fight = run.fight_run().unwrap().definition();
    let pair = [actor(fight, "door_1").0, actor(fight, "door_2").0];
    let boss = actor(fight, "boss").0;
    let player = [416.4, 17.2, 681.];
    let mut hits = [Vec::new(), Vec::new()];
    let mut rooted = Vec::new();
    let mut loops = Vec::new();
    let mut released = Vec::new();
    for now in (1000..=8500).step_by(100) {
        let tick = run.tick(player, 35, now).unwrap();
        if tick.replies.contains(&wire::state(77, 0x21)) {
            rooted.push(now);
        }
        for p in &tick.replies {
            if p.starts_with(&[32, 0, 7, 0]) {
                if let Some(i) = pair.iter().position(|id| p[4..12] == id.to_le_bytes()) {
                    hits[i].push((now, u32::from_le_bytes(p[28..32].try_into().unwrap())));
                }
            } else if p.starts_with(&[35, 0, 41, 0]) && p[4..12] == 77_u64.to_le_bytes() {
                assert_eq!(p[16..20], 15926_i32.to_le_bytes());
                loops.push((now, i32::from_le_bytes(p[12..16].try_into().unwrap())));
                assert!(run.has_status(77, "bone_root", now));
            } else if p.starts_with(&[35, 0, 42, 0]) && p[4..12] == 77_u64.to_le_bytes() {
                assert!(tick.replies.contains(&wire::state(77, 1)));
                released.push((now, i32::from_le_bytes(p[12..16].try_into().unwrap())));
            }
        }
        if now == 4500 {
            assert!(run.has_status(77, "bone_root", now));
            let arrow = run.cast_slot(0, boss, player, 35, now).unwrap();
            assert!(arrow.replies.iter().any(|p| p.starts_with(&[32, 0, 7, 0]) && p[4..12] == 77_u64.to_le_bytes()));
        }
    }
    for row in &hits {
        assert_eq!((row[0].1, row[1].1), (55, 48));
        assert!(row[2..].iter().all(|&(_, damage)| damage == 55));
    }
    assert_eq!(loops.len(), 1);
    // The client holds 32/7 for the attacker's strike. Rooted at the flash, bones after it.
    assert_eq!(rooted, [hits[0][1].0 + 500]);
    assert_eq!(loops[0].0, rooted[0] + 600);
    assert_eq!(released, [(hits[1][1].0 + 500 + 4000, loops[0].1)]);
}

#[test]
fn bone_bog_archer_opening_matches_the_recorded_banshee_bar_and_swings() {
    use osfr_tools::encounter::kits::WeaponFacts;
    const ARCHER: i32 = 35;
    let mut run = shipped_engine();
    run.set_player_guid(77);
    run.set_player_job(ARCHER, 16);
    run.equip_weapon(ARCHER, WeaponFacts { item_id: 75029, power: 5, ..Default::default() });
    run.begin(13072, at([0.; 3]), ARCHER).unwrap();
    run.on_zone_ready(ARCHER, 2000).unwrap();
    let (boss, [x, y, z]) = actor(run.fight_run().unwrap().definition(), "boss");
    let player = [x + 1.5, y, z];
    let hp = |e: &EncounterEngine| e.state().active.as_ref().unwrap().enemies.iter()
        .find(|s| s.guid == boss).unwrap().health;
    let full = hp(&run);
    // TjpDl22Lwpk 320.17–321.50 s, before the radial attack overlaps the bar.
    for (now, expected) in [(2200, 94_u32), (3000, 89), (3800, 84)] {
        run.cast_slot(0, boss, player, ARCHER, now).unwrap();
        let percent = 100 * hp(&run) / full;
        assert!(percent.abs_diff(expected) <= 1, "at {now} ms: {percent}%");
    }
    run.cast_slot(1, boss, player, ARCHER, 3850).unwrap();
    let percent = 100 * hp(&run) / full;
    assert!(percent.abs_diff(68) <= 1, "after the three Firebomb hits: {percent}%");
    let mut hits = Vec::new();
    for now in (3900..=7900).step_by(100) {
        for p in run.tick(player, ARCHER, now).unwrap().replies {
            if p.starts_with(&[32, 0, 7, 0]) && p[4..12] == boss.to_le_bytes() {
                hits.push((now, u32::from_le_bytes(p[28..32].try_into().unwrap())));
            }
        }
    }
    assert_eq!(hits, [(3900, 190), (5900, 190), (7900, 190)]);
}

#[test]
fn bone_bog_banshee_opens_the_exit_independently_of_the_three_graves() {
    let gate = [-2386.58, -23.79, 1236.64];
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 16);
    for graves in [1, 3] {
        let offer = engine.handle(&click(100_003_000_064), 77, gate, WARRIOR, 1000).unwrap();
        assert_eq!(goal_rows(&offer.replies[0]), [(414879, 0), (430433, 4)]);
        assert_eq!(engine.take_pending_battle(gate), Some(13072));
        let zone = engine.begin(13072, at(gate), WARRIOR).unwrap().zoning.unwrap();
        assert_eq!(zone.name, "bs_bone_bog_cemetery");
        assert_eq!((zone.zone_id, zone.geometry_id), (1229, 214));
        assert_eq!(zone.sky, "sky_blackspore24.xml");
        let ready = engine.on_zone_ready(WARRIOR, 2000).unwrap();
        assert!(objective(&ready.replies, 1).contains(&(430433, 3)));
        let fight = engine.fight_run().unwrap().definition().clone();
        // TjpDl22Lwpk 63.85–64.55: several bodies overlap on the minimap. Check
        // the road, not the boss's five Wraiths or the unlabelled gate scenery.
        let mut cloaks = BTreeMap::new();
        for (guid, [x, _, z], _) in engine.standing_enemies() {
            if (570.0..595.0).contains(&x) && (590.0..615.0).contains(&z) {
                let npc = combat_plate(&ready.replies, guid);
                assert_eq!((npc.model_id, npc.name_string_id), (751, 118994));
                *cloaks.entry(npc.tint_alias).or_insert(0_u32) += 1;
            }
        }
        assert_eq!(cloaks.values().sum::<u32>(), 7);
        assert!(cloaks.contains_key("black") && cloaks.contains_key("purple") && cloaks.contains_key("royalblue"));
        let mut now = 2000;
        for n in 1..=graves {
            let (id, _) = actor(&fight, &format!("grave_{n}"));
            warrior_kill(&mut engine, id, &mut now);
            let run = engine.fight_run().unwrap();
            assert_eq!(run.goal("bonus").unwrap().1, n);
            assert!(!run.exit_is_open());
        }
        let (boss, home) = actor(&fight, "boss");
        // The seasonal Pumpkin Prince is filmed at this altar; the Banshee stays at the doors.
        engine.tick([541.7, -18.8, 666.8], WARRIOR, now + 100).unwrap();
        assert_eq!(home, [407., 17.8, 683.]);
        assert!(engine.standing_enemies().iter().any(|e| e.0 == boss && e.1 == home));
        warrior_kill(&mut engine, actor(&fight, "ascent_3").0, &mut now);
        assert!(!engine.fight_run().unwrap().exit_is_open(), "Necromancer is not the boss");
        let before = engine.standing_enemies().len();
        engine.tick([420.65, 16.7, 685.27], WARRIOR, now + 100).unwrap();
        assert_eq!(engine.standing_enemies().len(), before);
        let kill = warrior_kill_packets(&mut engine, boss, &mut now);
        let hide = [vec![32, 0, 9, 0], boss.to_le_bytes().to_vec(), vec![0]].concat();
        assert!(kill.iter().any(|p| p.starts_with(&[32, 0, 7, 0]) && p[20..28] == boss.to_le_bytes()
            && p[46..50] == 0_i32.to_le_bytes()));
        use osfr_tools::encounter::wire;
        let removed = |p: &Vec<u8>| p.starts_with(&[35, 0, 3, 0]) && p[6..14] == boss.to_le_bytes();
        let death = kill.iter().find(|p| removed(p)).expect("the Banshee falls");
        assert!(!kill.contains(&hide), "the empty bar survives the killing blow");
        assert_eq!(kill.iter().filter(|p| removed(p)).count(), 1);
        assert_eq!(*death, wire::death(boss, 10_000), "10 s hold before the native 1 s fade");
        assert!(!kill.iter().any(|p| p.starts_with(&[35, 0, 20, 0]) && p[4..12] == boss.to_le_bytes()
            && p[12] & wire::bits::KNOCKED_OUT as u8 != 0), "explicit KO hides the empty bar");
        assert!(!engine.standing_enemies().iter().any(|e| e.0 == boss));
        let mut resumed = engine.clone();
        let ready = resumed.on_zone_ready(WARRIOR, now + 200).unwrap();
        assert!(!spawned(&ready.replies).contains(&boss), "do not replay a dead boss on rejoin");
        assert!(!ready.replies.iter().any(removed));
        assert!(!ready.replies.contains(&[vec![32, 0, 9, 0], boss.to_le_bytes().to_vec(), vec![1]].concat()));
        let again = resumed.attack(boss, home, WARRIOR, 0, now + 1000).unwrap();
        assert!(again.kills.is_empty() && again.rewards.is_empty());
        let early = resumed.exit().unwrap();
        assert!(early.replies.contains(&hide) && !early.replies.iter().any(removed));
        assert!(engine.fight_run().unwrap().exit_is_open());
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, graves);
        let is_marker = |p: &Vec<u8>| p.starts_with(&[35, 0, 10, 0]) && p[8..16] == fight.guid(None).to_le_bytes();
        assert!(!kill.iter().chain(&ready.replies).any(is_marker));
        let at = [420.65, 16.7, 685.27];
        assert!(!engine.tick(at, WARRIOR, now + 1200).unwrap().replies.iter().any(is_marker));
        let marked = engine.tick(at, WARRIOR, now + 1600).unwrap();
        assert_eq!(marked.replies.iter().filter(|p| is_marker(p)).count(), 1);
        let mut rejoined = engine.clone();
        let reload = rejoined.on_zone_ready(WARRIOR, now + 2000).unwrap();
        let marker = reload.replies.iter().position(is_marker).expect("restore the Exit marker");
        assert!(spawned(&reload.replies[..marker]).contains(&fight.guid(None)));
        let walk = engine.tick(at, WARRIOR, now + 10000).unwrap();
        assert!(!walk.replies.iter().any(is_marker), "do not stack Exit icons");
        assert!(!walk.replies.contains(&hide) && !walk.replies.iter().any(removed));
        // PYhpPJQbdXs walks through prompt range, then continues the bonus hunt.
        let door = fight.exit_spot();
        let past = [door[0] + 7.1, door[1], door[2]];
        for (i, at) in [door, past].into_iter().enumerate() {
            let step = engine.tick(at, WARRIOR, now + 10200 + i as u64 * 200).unwrap();
            assert!(step.win_completed.is_none() && step.rewards.is_empty());
        }
        let far = engine.handle(&click(fight.guid(None)), 77, past, WARRIOR, now + 10600).unwrap();
        assert!(far.win_completed.is_none() && far.rewards.is_empty());
        assert_eq!(engine.run_phase(), Some(EncounterPhase::Fighting));
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, graves);
        let edge = [door[0], door[1], door[2] + 7.0];
        let win = engine.handle(&click(fight.guid(None)), 77, edge, WARRIOR, now + 11000).unwrap();
        assert_eq!(win.win_completed, Some(13072));
        assert!(win.replies.contains(&hide) && !win.replies.iter().any(removed));
        let left = engine.exit().unwrap();
        assert!(!left.replies.contains(&hide));
        assert_eq!(left.zoning.unwrap().position, gate);
    }
}

const DOME: u32 = 13078;
const DOME_GATE: [f32; 3] = [428.47, 71.53, 1840.53];

fn dome() -> (EncounterEngine, Fight, u64) {
    let mut engine = shipped_engine();
    engine.load_power_ups(&content_dir().join("power_ups.json")).unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 20);
    let card = engine.handle(&click(100_003_000_070), 77, DOME_GATE, BRAWLER, 1000).unwrap();
    assert_eq!(goal_rows(&card.replies[0]), [(410433, 0)]);
    assert_eq!(engine.take_pending_battle(DOME_GATE), Some(DOME));
    let zone = engine.begin(DOME, at(DOME_GATE), BRAWLER).unwrap().zoning.unwrap();
    assert_eq!((zone.name.as_str(), zone.zone_id), ("gw_rumbledome", 256670));
    let ready = engine.on_zone_ready(BRAWLER, 2000).unwrap();
    assert!(ready.facts.contains(&FightFact::Entered { fight: DOME }));
    let fight = engine.fight_run().unwrap().definition().clone();
    let speaker = actor(&fight, "speaker").0;
    for (now, line) in [(6000, 438818), (20000, 438819)] {
        let out = engine.tick(zone.position, BRAWLER, now).unwrap();
        assert!(said(&out.replies, speaker, line), "announcement {line}");
        assert!(engine.standing_enemies().is_empty());
    }
    engine.tick(zone.position, BRAWLER, 22000).unwrap();
    (engine, fight, 22000)
}

/// A synthetic melee position is not a traversal test. Keep the engine's ticks,
/// attacks, pickups, wave transitions and result handling intact.
fn clear_dome_round(engine: &mut EncounterEngine, fight: &Fight, now: &mut u64, wave: usize, count: usize) -> Vec<Vec<u8>> {
    let standing = engine.standing_enemies();
    assert_eq!(standing.len(), count, "round {wave}");
    let center = actor(fight, "grate_0").1;
    let mut replies = Vec::new();
    for (guid, _, _) in standing {
        assert!((0..fight.roster.len()).any(|i| fight.guid(Some(i)) == guid && fight.roster[i].wave == Some((wave, 0))));
        let mut killed = false;
        for _ in 0..150 {
            *now += 700;
            let (_, pos, _) = engine.standing_enemies().into_iter().find(|e| e.0 == guid).unwrap();
            let hit = engine.attack(guid, pos, BRAWLER, 0, *now).unwrap();
            killed = hit.kills.iter().any(|k| k.guid == guid);
            if killed && matches!(wave, 0 | 4) {
                let coin = hit.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
                    .map(|p| osfr_tools::startup_world::parse_add_npc(p).unwrap())
                    .find(|npc| npc.model_id == 841).expect("Coin Drop");
                let collect = |e: &mut EncounterEngine| e.handle(&click(coin.actor_id), 77, pos, BRAWLER, *now + 600).unwrap();
                let pile = collect(engine);
                assert_eq!(pile.rewards[0].coins, if wave == 0 { 4 } else { 22 });
                assert!(collect(engine).rewards.is_empty());
            }
            replies.extend(hit.replies);
            replies.extend(engine.tick(center, BRAWLER, *now + 650).unwrap().replies);
            if killed { break; }
        }
        assert!(killed, "round {wave}, actor {guid}");
    }
    *now += 650;
    assert!(engine.standing_enemies().is_empty());
    replies
}

fn dome_effect(p: &[u8], id: i32) -> bool {
    p.starts_with(&[35, 0, 16, 0]) && p[20..24] == id.to_le_bytes()
}

#[test]
fn rumbledome_two_then_three_gladiators_only_gold_opens_the_exit() {
    let (mut engine, fight, mut now) = dome();
    engine.toggle_god();
    let speaker = actor(&fight, "speaker").0;
    let center = actor(&fight, "grate_0").1;
    let mut seen = Vec::new();
    for (wave, (count, line, gap)) in [(1, 438820, 9000), (2, 438821, 3000), (1, 438822, 8000), (3, 438823, 8000), (1, 438826, 0)].into_iter().enumerate() {
        let cleared = clear_dome_round(&mut engine, &fight, &mut now, wave, count);
        assert!(said(&cleared, speaker, line), "round {wave} line {line}");
        assert_eq!(spawned(&cleared).contains(&fight.guid(None)), wave == 4);
        assert_eq!(objective(&cleared, 3).iter().any(|r| r.0 == 410433), wave == 4);
        assert_eq!(engine.run_phase(), Some(EncounterPhase::Fighting));
        seen.extend(cleared);
        for _ in 0..gap / 250 {
            now += 250;
            seen.extend(engine.tick(center, BRAWLER, now).unwrap().replies);
        }
        if wave == 0 {
            assert!(seen.iter().any(|p| dome_effect(p, 16895)));
            assert!(!seen.iter().any(|p| dome_effect(p, 16896)));
        }
    }
    for id in [16893, 16894, 16896, 16981] {
        assert!(seen.iter().any(|p| dome_effect(p, id)), "arena effect {id}");
    }
    assert!(said(&seen, speaker, 438824));
    walk_to_prompt(&mut engine, &fight, BRAWLER, now);
    let won = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), BRAWLER, now + 1000).unwrap();
    assert_eq!(won.win_completed, Some(DOME));
    assert!(said(&won.replies, speaker, 438828));
    assert_eq!(score_rows(&won.replies)["scoreEnemiesDefeated"].0, 8);
    assert_eq!(engine.exit().unwrap().zoning.unwrap().position, DOME_GATE);
}

#[test]
fn rumbledome_floor_checks_each_current_occupant_after_one_shared_warning() {
    let (mut engine, fight, mut now) = dome();
    clear_dome_round(&mut engine, &fight, &mut now, 0, 1);
    let arena = engine.open_arena(77).unwrap();
    assert!(engine.enter_arena(&arena, 77));
    let center = actor(&fight, "grate_0").1;
    let safe = fight.place.arrive;
    let mut players = [77, 78, 79].map(|id| engine.arena_participant(id, center).unwrap());
    for p in &mut players { p.dodge = 0; p.absorb = 0; }
    players[1].position = safe;
    let mut warned = false;
    for _ in 0..32 {
        now += 250;
        let packets = engine.tick_shared_run(&players, now);
        if packets.iter().any(|p| dome_effect(p, 16895)) {
            warned = true;
            break;
        }
    }
    assert!(warned);
    players[0].position = safe;
    players[1].position = center;
    let early = engine.tick_arena_enemies(&players, now + 1999, 250);
    assert!(early.iter().all(|(_, damage, _)| *damage == 0));
    let hits = engine.tick_arena_enemies(&players, now + 2000, 250);
    let hurt: Vec<_> = hits.iter().filter(|h| h.1 > 0).map(|h| h.0).collect();
    assert_eq!(hurt, [78, 79]);
    assert_eq!(hits.iter().flat_map(|h| &h.2).filter(|p| dome_effect(p, 16893)).count(), 5);
}

#[test]
fn rumbledome_loss_and_retry_reset_the_champion_and_trap_clocks() {
    let (mut engine, fight, mut now) = dome();
    clear_dome_round(&mut engine, &fight, &mut now, 0, 1);
    // The gold knockout badge reads 3 in both the Warrior and Medic runs.
    for left in [2, 1, 0] {
        engine.receive_arena_damage(u32::MAX, now + 1000);
        assert_eq!(engine.fight_run().unwrap().knockouts_left(), left);
        assert_eq!(engine.run_phase(), Some(EncounterPhase::Fighting));
        engine.handle(&fight_kit::stand_up(), 77, fight.place.arrive, BRAWLER, now + 12000).unwrap();
        now += 23000;
    }
    let lost = engine.receive_arena_damage(u32::MAX, now + 1000);
    assert!(lost.facts.contains(&FightFact::Lost { fight: DOME }));
    assert!(lost.rewards.is_empty());
    assert_eq!(engine.retry(BRAWLER, now + 25000).unwrap().zoning.unwrap().name, "gw_rumbledome");
    engine.on_zone_ready(BRAWLER, now + 26000).unwrap();
    let reset = engine.tick(fight.place.arrive, BRAWLER, now + 30000).unwrap();
    assert!(said(&reset.replies, actor(&fight, "speaker").0, 438818));
    assert!(!reset.replies.iter().any(|p| dome_effect(p, 16893)));
    assert!(engine.standing_enemies().is_empty());
    engine.tick(fight.place.arrive, BRAWLER, now + 44000).unwrap();
    engine.tick(fight.place.arrive, BRAWLER, now + 46000).unwrap();
    assert_eq!(engine.standing_enemies()[0].0, actor(&fight, "bronze").0);
}

// An AddNpc with a visible name is not enough: the client needs a bar and
// current HP for that same actor *after* it exists, before its first hit.
fn combat_plate(packets: &[Vec<u8>], guid: u64) -> osfr_tools::startup_world::NpcSpawn {
    let npc = enemy_with_health(packets, guid);
    assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (0, 1), "{guid}");
    npc
}

fn literal_combat_plate(packets: &[Vec<u8>], guid: u64, name: &str) {
    let npc = spawn_with_health(packets, guid);
    assert_eq!((npc.name_string_id, npc.npc_name.as_str()), (0, name));
    assert_eq!((npc.hide_nameplate, npc.unknown_flag_41), (0, 1), "{guid}");
}

fn enemy_with_health(packets: &[Vec<u8>], guid: u64) -> osfr_tools::startup_world::NpcSpawn {
    let npc = spawn_with_health(packets, guid);
    assert!(npc.name_string_id > 0, "missing localized name for {guid}");
    npc
}

fn spawn_with_health(packets: &[Vec<u8>], guid: u64) -> osfr_tools::startup_world::NpcSpawn {
    let target = guid.to_le_bytes();
    let mut stream = packets.iter();
    let spawn = stream.find(|p| p.starts_with(&[35, 0, 2, 0]) && p[4..12] == target)
        .unwrap_or_else(|| panic!("missing enemy spawn {guid}"));
    let npc = osfr_tools::startup_world::parse_add_npc(spawn).unwrap();
    let bar = stream.find(|p| p.starts_with(&[35, 0, 5, 0]) && p[4..12] == target)
        .unwrap_or_else(|| panic!("missing health bar for {guid}"));
    assert_eq!(bar[12..16], 100_i32.to_le_bytes());
    assert!(i32::from_le_bytes(bar[16..20].try_into().unwrap()) > 0);
    assert_eq!(bar[16..20], bar[20..24]);
    assert!(stream.any(|p| p.starts_with(&[35, 0, 35, 0]) && p[12..20] == target
        && p[21..29] == bar[16..24]), "missing initial health statement for {guid}");
    npc
}

#[test]
fn each_bone_pile_stays_until_its_own_explorer_dies() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 10);
    engine.begin(14007, at([0.; 3]), BRAWLER).unwrap();
    let ready = engine.on_zone_ready(BRAWLER, 1000).unwrap();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (bones, spot) = actor(&fight, "bones_3");
    let (spirit, _) = actor(&fight, "spirit_3");
    assert!(objective(&ready.replies, 1).contains(&(139367, 6)));
    assert!(spawned(&ready.replies).contains(&bones));
    assert!(!spawned(&ready.replies).contains(&spirit));
    let dots = quest_marker_packets::compact_rows(&ready.replies);
    assert!(dots.contains(&actor(&fight, "entry_1").0));
    assert!(!dots.contains(&bones) && !dots.contains(&spirit));
    let spawn = |key| {
        let guid = actor(&fight, key).0;
        let packet = ready.replies.iter().find(|p| {
            p.starts_with(&[35, 0, 2, 0]) && p[4..12] == guid.to_le_bytes()
        }).unwrap();
        osfr_tools::startup_world::parse_add_npc(packet).unwrap()
    };
    for (slot, actor) in fight.roster.iter().enumerate() {
        if matches!(actor.kind.as_str(), "giant_toad" | "spotted_toad" | "swamp_cray" | "swamp_cray_broodling" | "elder_swamp_cray") {
            let npc = combat_plate(&ready.replies, fight.guid(Some(slot)));
            assert_eq!(npc.interact_range, 100, "{}", actor.key);
        }
    }
    let elder = spawn("narrows_1");
    assert_eq!((elder.model_id, elder.scale), (471, 1.3), "not the final boss shell");
    assert_eq!(elder.tint_alias, "gold");
    assert_eq!(spawn("rise_1").tint_alias, "pea");
    assert_eq!(elder.name_scale, engine.wire_data().enemy_name_scale);
    engine.handle(&click(bones), 77, fight.place.arrive, BRAWLER, 1100).unwrap();
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    let freed = engine.handle(&click(bones), 77, spot, BRAWLER, 1200).unwrap();
    assert!(!freed.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0]) && p[6..14] == bones.to_le_bytes()));
    let cleared = |p: &Vec<u8>| p.starts_with(&[35, 0, 12, 0])
        && p[8..16] == bones.to_le_bytes() && p[16..] == [0, 0];
    assert!(!freed.replies.iter().any(cleared), "the warning precedes the prompt disappearing");
    let warning = freed.replies.iter().find(|p| p.starts_with(&[103, 0])).unwrap();
    assert_eq!(warning[2..6], 139366_i32.to_le_bytes());
    assert_eq!(warning[6..10], 0_i32.to_le_bytes(), "no image lookup for the text id");
    assert_eq!(warning[10..14], 0_i32.to_le_bytes(), "red, without a speaker prefix");
    assert!(!spawned(&freed.replies).contains(&spirit));
    assert!(!freed.facts.iter().any(|f| matches!(f, FightFact::Freed { .. })));
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    let again = engine.handle(&click(bones), 77, spot, BRAWLER, 1300).unwrap();
    assert!(!again.facts.iter().any(|f| matches!(f, FightFact::Freed { .. })));
    assert!(!again.replies.iter().any(|p| p.starts_with(&[103, 0])));
    let saved = engine.fight_run().unwrap().save();
    let mut resumed = director::Run::restore(&fight, &saved, 2000).unwrap();
    director::tick(&mut resumed, 3900, &mut Vec::new());
    assert_eq!(resumed.life(spirit), Some(director::Life::Waiting));
    director::tick(&mut resumed, 4300, &mut Vec::new());
    assert_eq!(resumed.goal("bonus").unwrap().1, 0);
    assert_eq!(resumed.life(spirit), Some(director::Life::Alive));
    assert_eq!(resumed.life(actor(&fight, "spirit_2").0), Some(director::Life::Waiting));
    assert_eq!(resumed.life(bones), Some(director::Life::Used));
    assert_eq!(resumed.freeable().len(), 5);
    assert!(!resumed.exit_is_open());
    engine.toggle_god();
    let waiting = engine.tick(spot, BRAWLER, 3499).unwrap();
    assert!(!waiting.replies.iter().any(cleared));
    assert!(!spawned(&waiting.replies).contains(&spirit));
    let emerged = engine.tick(spot, BRAWLER, 3500).unwrap();
    assert_eq!(spawned(&emerged.replies).iter().filter(|&&g| g == spirit).count(), 1);
    assert_eq!(quest_marker_packets::compact_rows(&emerged.replies), [spirit]);
    let added = quest_marker_packets::spawn_index(&emerged.replies, spirit).unwrap();
    assert_eq!(combat_plate(&emerged.replies, spirit).name_string_id, 139363);
    assert!(emerged.replies[..added].iter().any(cleared));
    let shimmer = |p: &Vec<u8>| p.starts_with(&[35, 0, 41, 0])
        && p[4..12] == spirit.to_le_bytes() && p[16..20] == 5332_i32.to_le_bytes();
    assert_eq!(emerged.replies[added + 1..].iter().filter(|p| shimmer(p)).count(), 1);
    assert_eq!(emerged.replies.iter().filter(|p| cleared(p)).count(), 1);
    assert!(!engine.tick(spot, BRAWLER, 3550).unwrap().replies.iter().any(cleared));
    assert!(quest_marker_packets::compact_rows(&emerged.replies[..added]).is_empty());
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    let reload = engine.on_zone_ready(BRAWLER, 3575).unwrap();
    combat_plate(&reload.replies, spirit);
    assert!(spawned(&reload.replies).contains(&bones), "still guarding this pile");
    assert!(!reload.replies.iter().any(shimmer), "a live explorer does not materialize twice");
    assert!(!reload.replies.iter().any(|p| p.starts_with(&[35, 0, 12, 0])
        && p[8..16] == bones.to_le_bytes() && p[16..] != [0, 0]));
    let hit = engine.attack(spirit, spot, BRAWLER, 0, 3600).unwrap();
    assert_eq!(hit.kills.iter().filter(|k| k.kind == 1400702).count(), 1);
    assert!(hit.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0]) && p[6..14] == bones.to_le_bytes()),
        "the live scene must remove the pile, not just omit it on reload");
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 1);
    let run = engine.fight_run().unwrap();
    assert_eq!(run.life(spirit), Some(director::Life::Dead));
    assert_eq!(run.life(bones), Some(director::Life::Gone));
    assert!(!hit.facts.iter().any(|f| matches!(f, FightFact::Freed { .. })));
    let restored = director::Run::restore(&fight, &run.save(), 3700).unwrap();
    assert_eq!(restored.life(bones), Some(director::Life::Gone));
    assert_eq!(restored.goal("bonus").unwrap().1, 1);
    let visible = spawned(&engine.on_zone_ready(BRAWLER, 3800).unwrap().replies);
    for n in 1..=6 {
        let pile = actor(&fight, &format!("bones_{n}")).0;
        assert_eq!(visible.contains(&pile), pile != bones, "pile {n} after reload");
    }
}

#[test]
fn six_lost_explorers_killed_out_of_order_clear_only_their_own_piles() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 20);
    engine.begin(14007, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let piles = [1, 2, 3, 4, 5, 6].map(|n| actor(&fight, &format!("bones_{n}")));
    let spirits = [1, 2, 3, 4, 5, 6].map(|n| actor(&fight, &format!("spirit_{n}")).0);
    let mut now = 1000;
    for ((pile, spot), spirit) in piles.into_iter().zip(spirits) {
        now += 100;
        engine.handle(&click(pile), 77, spot, BRAWLER, now).unwrap();
        now += 2300;
        let wake = engine.tick(spot, BRAWLER, now).unwrap();
        assert_eq!(combat_plate(&wake.replies, spirit).name_string_id, 139363, "Lost Explorer");
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    }
    for (done, i) in [5, 2, 0, 4, 1, 3].into_iter().enumerate() {
        let spirit = spirits[i];
        let (_, spot, _) = engine.standing_enemies().into_iter().find(|e| e.0 == spirit).unwrap();
        now += 1000;
        let hit = engine.attack(spirit, spot, BRAWLER, 0, now).unwrap();
        check_bonus_gear(&fight, BRAWLER, &hit, done == 5);
        let removed: Vec<_> = hit.replies.iter().filter(|p| p.starts_with(&[35, 0, 3, 0]))
            .map(|p| u64::from_le_bytes(p[6..14].try_into().unwrap()))
            .filter(|id| piles.iter().any(|p| p.0 == *id)).collect();
        assert_eq!(removed, [piles[i].0], "spirit {}", i + 1);
        assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, done as u32 + 1);
    }
    let reload = engine.on_zone_ready(BRAWLER, now + 100).unwrap();
    assert!(reload.rewards.is_empty());
    let visible = spawned(&reload.replies);
    assert!(piles.iter().all(|(pile, _)| !visible.contains(pile)));
    assert!(!engine.fight_run().unwrap().exit_is_open());
    now += 1000;
    engine.tick(fight.points["pearls"][0], BRAWLER, now).unwrap();
    finishing_blow(&mut engine, actor(&fight, "boss").0, BRAWLER, &mut now);
    let end = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), BRAWLER, now + 500).unwrap();
    assert_eq!(end.win_completed, Some(fight.id));
    let [award] = end.rewards.as_slice() else { panic!("one payout at the door") };
    assert_eq!(award.items.len(), usize::from(award.victory_wheel_item.is_some()), "only a wheel prize remains");
}

#[test]
fn lost_explorer_hovers_through_the_shimmer_before_its_first_swing() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 20);
    engine.begin(14007, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 1000).unwrap();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (bones, spot) = actor(&fight, "bones_5");
    let (spirit, _) = actor(&fight, "spirit_5");
    engine.handle(&click(bones), 77, spot, BRAWLER, 1100).unwrap();
    let mut first_swing = None;
    for now in (3400..=7400).step_by(100) {
        let tick = engine.tick(spot, BRAWLER, now).unwrap();
        if tick.replies.iter().any(|p| p.starts_with(&[35, 0, 8, 0])
            && p[4..12] == spirit.to_le_bytes() && p[12..16] == 1001_i32.to_le_bytes()) {
            first_swing = Some(now);
            break;
        }
    }
    assert!(matches!(first_swing, Some(5900..=7400)), "first swing: {first_swing:?}");
}

#[test]
fn a_cave_chaser_rounds_a_short_gap_on_either_side_without_leaving_the_floor() {
    use osfr_tools::{obstacles::ZoneObstacles, terrain::Terrain};
    let mut base = shipped_engine();
    base.set_player_guid(77);
    base.set_player_job(BRAWLER, 20);
    base.begin(14007, at([0.; 3]), BRAWLER).unwrap();
    base.on_zone_ready(BRAWLER, 1000).unwrap();
    base.toggle_god();
    let (cray, [x, y, z]) = actor(base.fight_run().unwrap().definition(), "west_1");
    for side in [-1., 1.] {
        let mut engine = base.clone();
        let mut faces = Vec::new();
        // Only one narrow strip connects the two platforms. A straight chase stalls.
        for (start, end, inner) in [(-1., 2., -0.1), (2., 4., 0.2), (4., 9., -0.1)] {
            let a = [x + start, y, z + side * inner];
            let b = [x + end, y, z + side * inner];
            let c = [x + end, y, z + side * 3.];
            let d = [x + start, y, z + side * 3.];
            faces.extend([[a, b, c], [a, c, d]]);
        }
        let dir = scratch::Scratch::new("cave-bend");
        let mesh = ZoneObstacles::from_world_triangles(faces, 8.).unwrap();
        fs::write(dir.path().join("zone_1204.obs"), mesh.to_bytes()).unwrap();
        engine.set_terrain(Some(std::sync::Arc::new(Terrain::load(dir.path()).unwrap())));
        let player = [x + 7., y, z];
        let mut crossed = false;
        let mut gap = 7.;
        for now in (1100..=4000).step_by(100) {
            engine.tick(player, BRAWLER, now).unwrap();
            let (_, p, _) = engine.standing_enemies().into_iter().find(|e| e.0 == cray).unwrap();
            assert!((p[1] - y).abs() < 0.01);
            if p[0] > x + 2. && p[0] < x + 4. {
                assert!((p[2] - z) * side >= 0.199, "unsupported step: {p:?}");
                crossed = true;
            }
            gap = (p[0] - player[0]).hypot(p[2] - player[2]);
        }
        assert!(crossed && gap <= 2.6, "chaser stalled {gap} m away on side {side}");
    }
}

#[test]
fn a_cave_chaser_steps_onto_an_overlapping_ramp_but_not_through_a_wall() {
    use osfr_tools::{obstacles::ZoneObstacles, terrain::Terrain};
    let mut base = shipped_engine();
    base.set_player_guid(77);
    base.set_player_job(BRAWLER, 20);
    base.begin(14007, at([0.; 3]), BRAWLER).unwrap();
    base.on_zone_ready(BRAWLER, 1000).unwrap();
    base.toggle_god();
    let (cray, [x, y, z]) = actor(base.fight_run().unwrap().definition(), "west_1");
    for wall in [false, true] {
        let mut engine = base.clone();
        let mut faces = Vec::new();
        // Both surfaces continue past the seam. Staying on the nearest one
        // wedges the body under the slope once the gap reaches half a metre.
        for (start, low, end, high) in [(-1., 0., 10., 0.), (0., 0., 3., 0.9), (3., 0.9, 10., 0.9)] {
            let a = [x + start, y + low, z - 5.];
            let b = [x + end, y + high, z - 5.];
            let c = [x + end, y + high, z + 5.];
            let d = [x + start, y + low, z + 5.];
            faces.extend([[a, b, c], [a, c, d]]);
        }
        if wall {
            let a = [x + 1.6, y, z - 5.];
            let b = [x + 1.6, y + 3., z - 5.];
            let c = [x + 1.6, y + 3., z + 5.];
            let d = [x + 1.6, y, z + 5.];
            faces.extend([[a, b, c], [a, c, d]]);
        }
        let dir = scratch::Scratch::new("cave-overlap");
        let mesh = ZoneObstacles::from_world_triangles(faces, 8.).unwrap();
        fs::write(dir.path().join("zone_1204.obs"), mesh.to_bytes()).unwrap();
        engine.set_terrain(Some(std::sync::Arc::new(Terrain::load(dir.path()).unwrap())));
        let player = [x + 8., y + 0.9, z];
        for now in (1100..=4100).step_by(100) {
            engine.tick(player, BRAWLER, now).unwrap();
        }
        let (_, p, _) = engine.standing_enemies().into_iter().find(|e| e.0 == cray).unwrap();
        if wall {
            assert!(p[0] < x + 1.6, "crossed the wall: {p:?}");
        } else {
            assert!((player[0] - p[0]).hypot(player[2] - p[2]) <= 2.6 && (p[1] - player[1]).abs() < 0.01,
                "failed to follow the upper surface: {p:?}");
        }
    }
}

#[test]
fn a_model_only_cave_chase_stops_at_the_end_of_its_deck() {
    use osfr_tools::{obstacles::ZoneObstacles, terrain::Terrain};
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 20);
    engine.begin(14007, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition();
    let (cray, [x, y, z]) = actor(fight, "west_1");
    let mut faces = Vec::new();
    for (end, height) in [(2., y), (9., y - 4.)] {
        let a = [x - 1., height, z - 2.];
        let b = [x + end, height, z - 2.];
        let c = [x + end, height, z + 2.];
        let d = [x - 1., height, z + 2.];
        faces.extend([[a, b, c], [a, c, d]]);
    }
    let dir = scratch::Scratch::new("cave-decks");
    let mesh = ZoneObstacles::from_world_triangles(faces, 8.).unwrap();
    fs::write(dir.path().join("zone_1204.obs"), mesh.to_bytes()).unwrap();
    engine.set_terrain(Some(std::sync::Arc::new(Terrain::load(dir.path()).unwrap())));
    for now in (1100..=4000).step_by(100) {
        engine.tick([x + 7., y, z], BRAWLER, now).unwrap();
    }
    let (_, p, _) = engine.standing_enemies().into_iter().find(|e| e.0 == cray).unwrap();
    assert!(p[0] > x + 1. && p[0] <= x + 2., "expected pursuit up to the edge: {p:?}");
    assert!((p[1] - y).abs() < 0.01, "fell through to the lower passage");
}

#[test]
fn cave_pursuit_and_interaction_stay_on_their_own_deck() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 20);
    engine.begin(14007, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    // Count living bodies rather than merged minimap regions or other decks overhead.
    let standing = engine.standing_enemies();
    let in_room = |xs: std::ops::Range<f32>, ys: std::ops::Range<f32>, zs: std::ops::Range<f32>| {
        standing.iter().filter(|(_, [x, y, z], _)| {
            xs.contains(x) && ys.contains(y) && zs.contains(z)
        }).count()
    };
    assert_eq!(in_room(218.0..245.0, 39.0..43.0, 225.0..240.0), 7, "bend and ledge");
    assert_eq!(in_room(220.0..240.0, 29.0..31.0, 280.0..296.0), 10, "pool before aggro");
    assert_eq!(in_room(152.0..171.0, 39.0..42.0, 252.0..272.0), 10, "crossing above the pool route");
    assert_eq!(in_room(132.0..142.0, 39.0..42.0, 236.0..248.0), 5, "Elder and escorts");
    let (bones, [x, _, z]) = actor(&fight, "bones_2");
    engine.handle(&click(bones), 77, [x, 40., z], BRAWLER, 1100).unwrap();
    assert_eq!(engine.fight_run().unwrap().life(bones), Some(director::Life::Alive));
    let (cray, home) = actor(&fight, "west_1");
    let pos = |engine: &EncounterEngine| {
        engine.standing_enemies().into_iter().find(|e| e.0 == cray).unwrap().1
    };
    engine.tick([home[0] + 6., home[1], home[2]], BRAWLER, 1400).unwrap();
    let before = pos(&engine);
    for now in (1500..=4000).step_by(100) {
        engine.tick([home[0] + 6., 30., home[2]], BRAWLER, now).unwrap();
    }
    assert_eq!(pos(&engine), before);
    assert_eq!(engine.fight_run().unwrap().life(actor(&fight, "boss").0), Some(director::Life::Waiting));
    engine.tick(fight.points["pearls"][0], BRAWLER, 4200).unwrap();
    assert_eq!(engine.fight_run().unwrap().life(actor(&fight, "boss").0), Some(director::Life::Alive));
}

#[test]
fn cracked_claw_eggs_burst_once_and_can_hatch_after_victory() {
    let mut engine = shipped_engine();
    engine.load_power_ups(&content_dir().join("power_ups.json")).unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14007, at([0.; 3]), WARRIOR).unwrap();
    let ready = engine.on_zone_ready(WARRIOR, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (boss, _) = actor(&fight, "boss");
    let dots = quest_marker_packets::compact_rows(&ready.replies);
    let approach = engine.tick([134., 40., 242.], WARRIOR, 1200).unwrap();
    assert!(approach.replies.iter().any(|p| p.starts_with(&[35, 0, 41, 0])
        && p[4..12] == boss.to_le_bytes() && p[16..20] == 5569_i32.to_le_bytes()));
    let mut now = 1200;
    // 8-n-7P6VAHQ 131–138: the boss can fall before the remaining shells open.
    warrior_kill(&mut engine, boss, &mut now);
    assert!(engine.fight_run().unwrap().exit_is_open());
    let mut hatched = 0;
    let mut drops = 0;
    for i in 1..=8 {
        let (egg, spot) = actor(&fight, &format!("pearls_{i}"));
        assert!(dots.contains(&egg));
        let shell = combat_plate(&ready.replies, egg);
        assert_eq!(shell.model_id, 682);
        let burst = warrior_kill_packets(&mut engine, egg, &mut now);
        let mut contents = 0;
        for packet in burst.iter().filter(|p| p.starts_with(&[35, 0, 2, 0])) {
            let npc = osfr_tools::startup_world::parse_add_npc(packet).unwrap();
            if npc.model_id == 471 {
                assert_eq!(npc.tint_alias, "red");
                assert!(!dots.contains(&npc.actor_id));
                assert!((npc.position[0] - spot[0]).hypot(npc.position[2] - spot[2]) < 0.1);
                hatched += 1;
            } else if npc.model_id == 1949 {
                engine.tick(spot, WARRIOR, now + 100).unwrap();
                assert_eq!(engine.held_power_up(), Some("flame_wave"));
                drops += 1;
            } else {
                continue;
            }
            contents += 1;
        }
        assert_eq!(contents, 1, "egg {i}");
        now += 700;
        let repeated = engine.attack(egg, spot, WARRIOR, 0, now).unwrap();
        assert!(repeated.kills.is_empty() && spawned(&repeated.replies).is_empty());
    }
    assert_eq!((hatched, drops), (7, 1));
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    assert_eq!(fight.exit_spot(), [139.43, 40.04, 245.3]);
}

#[test]
fn cracked_claw_survives_six_filmed_brawler_hits_but_not_the_seventh() {
    use osfr_tools::encounter::kits::WeaponFacts;

    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 10);
    engine.equip_weapon(BRAWLER, WeaponFacts { item_id: 75040, power: 3, ..Default::default() });
    engine.begin(14007, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 1000).unwrap();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (boss, spot) = actor(&fight, "boss");
    let arrival = engine.tick(fight.points["pearls"][0], BRAWLER, 1200).unwrap();
    combat_plate(&arrival.replies, boss);
    let hp = |engine: &EncounterEngine| {
        engine.state().active.as_ref().unwrap().enemies.iter()
            .find(|e| e.guid == boss).unwrap().health
    };
    let full = hp(&engine);
    // NtXTmB-wPW0, 136.47–147.30 s. Check the visible steps, not an exact inferred maximum.
    for (i, percent) in [85_u32, 70, 56, 41, 27, 12, 0].into_iter().enumerate() {
        let out = engine.attack(boss, spot, BRAWLER, 0, 2000 + 700 * i as u64).unwrap();
        let remaining = hp(&engine);
        assert!((100 * remaining / full).abs_diff(percent) <= 1, "swing {i}: {remaining}/{full}");
        let bar = out.replies.iter().rev().find(|p| p.starts_with(&[35, 0, 5, 0])
            && p[4..12] == boss.to_le_bytes()).expect("boss bar after damage");
        assert_eq!(bar[16..20], full.to_le_bytes());
        assert_eq!(bar[20..24], remaining.to_le_bytes());
        assert!(u32::from_le_bytes(bar[12..16].try_into().unwrap()).abs_diff(percent) <= 1);
        assert_eq!(spawned(&out.replies).contains(&fight.guid(None)), percent == 0, "exit on swing {i}");
    }
}

#[test]
fn a_broodling_killed_immediately_on_emergence_counts_once() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 20);
    engine.begin(14007, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (_, near) = actor(&fight, "tunnel");
    let (brood, _) = actor(&fight, "brood_1");
    let mut warned = false;
    for now in (1100..=18000).step_by(100) {
        let tick = engine.tick(near, BRAWLER, now).unwrap();
        for line in tick.replies.iter().filter(|p| p.starts_with(&[103, 0])) {
            assert_eq!(line[2..6], 421160_i32.to_le_bytes());
            assert_eq!(line[6..10], 0_i32.to_le_bytes());
            assert_eq!(line[10..14], 1_i32.to_le_bytes(), "green tunnel warning");
            warned = true;
        }
        if let Some((_, at, _)) = engine.standing_enemies().into_iter().find(|e| e.0 == brood) {
            combat_plate(&tick.replies, brood);
            let hit = engine.attack(brood, at, BRAWLER, 0, now + 1).unwrap();
            assert!(warned, "the log warns before its first toad attacks");
            assert!(hit.kills.iter().any(|kill| kill.guid == brood && kill.kind == 930059));
            assert_eq!(engine.fight_run().unwrap().life(brood), Some(director::Life::Dead));
            engine.tick(near, BRAWLER, now + 100).unwrap();
            assert_eq!(engine.fight_run().unwrap().kills, 1);
            return;
        }
    }
    panic!("the Frog Log sent no toads");
}

fn sheep_watch() -> (EncounterEngine, Fight, [f32; 3]) {
    let mut engine = shipped_engine();
    engine.load_power_ups(&content_dir().join("power_ups.json")).unwrap();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 10);
    let zone = engine.begin(13041, at([0.; 3]), WARRIOR).unwrap().zoning.unwrap();
    assert_eq!((zone.name.as_str(), zone.zone_id), ("sg_sheep_watch", 1238));
    let ready = engine.on_zone_ready(WARRIOR, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    assert!(objective(&ready.replies, 1).iter().any(|&(id, _)| id == 92660));
    for n in 1..=6 {
        let (guid, _) = actor(&fight, &format!("sheep_{n}"));
        let sheep = enemy_with_health(&ready.replies, guid);
        assert_eq!((sheep.name_string_id, sheep.disposition), (2059, 1));
        assert_eq!((sheep.hide_nameplate, sheep.unknown_flag_41), (0, 0), "focus only");
    }
    let (female, ridge) = actor(&fight, "female");
    let alpha = combat_plate(&ready.replies, female);
    assert_eq!(alpha.name_string_id, 92276);
    assert_eq!(alpha.name_scale, engine.wire_data().enemy_name_scale);
    assert!(alpha.position[2] > ridge[2] + 10. && alpha.position[1] > ridge[1] + 3.);
    assert_eq!(engine.standing_enemies(), [(female, alpha.position[..3].try_into().unwrap(), true)]);
    (engine, fight, zone.position)
}

// Measured top of the Sheep Watch rail in the installed piece 02/03 meshes.
fn clears_sheep_rail(p: &[u8]) -> bool {
    let x = f32::from_le_bytes(p[10..14].try_into().unwrap());
    let y = f32::from_le_bytes(p[14..18].try_into().unwrap());
    let z = f32::from_le_bytes(p[18..22].try_into().unwrap());
    if (z - (563.2 + (x - 360.8) * 3.6 / 44.7)).abs() > 1.45 { return false; }
    assert!(y > -55., "clipped rail at {x}, {y}, {z}");
    true
}

#[test]
fn sheep_watch_alpha_descends_once_then_stops_before_calling_the_pack() {
    for step in [100, 250] {
        let (mut engine, fight, pen) = sheep_watch();
        let (female, ridge) = actor(&fight, "female");
        let mut prev = engine.standing_enemies()[0].1;
        let mut stopped = false;
        let mut howled = false;
        for now in (1000 + step..=4500).step_by(step as usize) {
            for p in engine.tick(pen, WARRIOR, now).unwrap().replies {
                if p.starts_with(&[125, 0]) && p[2..10] == female.to_le_bytes() {
                    assert!(!stopped, "walked through the call");
                    let at = std::array::from_fn::<_, 3, _>(|j|
                        f32::from_le_bytes(p[10 + j * 4..14 + j * 4].try_into().unwrap()));
                    assert!(at[0] > prev[0] && at[1] < prev[1] && at[2] < prev[2]);
                    assert!((at[0] - prev[0]).hypot(at[2] - prev[2]) <= 0.005 + 5.6 * step as f32 / 1000.);
                    prev = at;
                } else if p.starts_with(&[35, 0, 8, 0]) && p[4..12] == female.to_le_bytes() {
                    match i32::from_le_bytes(p[12..16].try_into().unwrap()) {
                        1 => {
                            assert_eq!(prev, ridge);
                            assert!(!stopped);
                            stopped = true;
                        }
                        5021 => {
                            assert!(stopped && !howled);
                            howled = true;
                        }
                        _ => {}
                    }
                }
            }
            assert_eq!(engine.standing_enemies(), [(female, prev, true)]);
        }
        assert!(howled);
    }
}

#[test]
fn sheep_watch_pack_leaps_the_rail_only_when_crossing_into_the_pen() {
    for crossing in [true, false] {
        let (mut engine, fight, pen) = sheep_watch();
        let target = if crossing { pen } else { [385., -56.5, 574.] };
        let mut jumped = std::collections::BTreeSet::new();
        let mut cleared = std::collections::BTreeSet::new();
        let mut previous = None;
        let mut impulses = std::collections::BTreeSet::new();
        let mut landed = std::collections::BTreeSet::new();
        let (female, _) = actor(&fight, "female");
        for now in (1100..=24500).step_by(100) {
            for p in engine.tick(target, WARRIOR, now).unwrap().replies {
                if p.starts_with(&[35, 0, 8, 0]) {
                    let id = u64::from_le_bytes(p[4..12].try_into().unwrap());
                    match i32::from_le_bytes(p[12..16].try_into().unwrap()) {
                        103 => {
                            assert_ne!(id, female, "guarded alpha must stay on the ridge");
                            assert!(jumped.insert(id), "repeated takeoff");
                            if let Some(last) = previous.replace(now) {
                                assert!(now >= last + 200, "pack launched together");
                            }
                        }
                        105 => {
                            assert!(cleared.contains(&id), "landed without clearing the rail");
                            assert!(landed.insert(id));
                        }
                        _ => {}
                    }
                } else if p.starts_with(&[164, 0]) {
                    let id = u64::from_le_bytes(p[2..10].try_into().unwrap());
                    let jump = osfr_tools::jump_relay::decode(&p, id).unwrap();
                    assert_eq!(jump.state & 4, 4);
                    assert!(jumped.contains(&id) && !landed.contains(&id));
                    assert!(jump.vertical_velocity > 0. && impulses.insert(id), "repeated lift");
                } else if p.starts_with(&[125, 0]) {
                    let id = u64::from_le_bytes(p[2..10].try_into().unwrap());
                    if jumped.contains(&id) && !landed.contains(&id) && clears_sheep_rail(&p) {
                        cleared.insert(id);
                    }
                }
            }
            if crossing && now == 16300 {
                // -zp-94_-ImE 1191.17: already descending, before the first jump.
                let wolves = engine.standing_enemies();
                assert_eq!(wolves.len(), 8);
                assert!(wolves.iter().all(|(id, p, _)| *id == female || (p[2] > 585. && p[1] > -55.)));
            }
        }
        assert_eq!(jumped.len(), if crossing { 7 } else { 0 });
        assert_eq!(jumped, impulses);
        assert_eq!(jumped, landed);
        if crossing {
            // The second file is running down the far slope as the first lands.
            let wolves = engine.standing_enemies();
            assert!((9..15).contains(&wolves.len()), "second file should still be emerging");
            for (id, pos, _) in wolves {
                if landed.contains(&id) {
                    assert!(pos[2] < 563. && pos[1] < -56.);
                } else if id != female {
                    assert!(pos[2] > 580., "second file started on the flat: {pos:?}");
                }
            }
        }
    }
}

#[test]
fn sheep_watch_scene_refresh_keeps_a_wolf_above_the_rail_without_relaunching_it() {
    let (mut engine, _, pen) = sheep_watch();
    let mut leader = None;
    let mut refreshed = false;
    for now in (1100..=24500).step_by(100) {
        for packet in engine.tick(pen, WARRIOR, now).unwrap().replies {
            if packet.starts_with(&[164, 0]) {
                leader.get_or_insert(u64::from_le_bytes(packet[2..10].try_into().unwrap()));
            }
            let Some(id) = leader else { continue };
            if refreshed && packet.starts_with(&[35, 0, 8, 0]) && packet[4..12] == id.to_le_bytes()
                && packet[12..16] == 105_i32.to_le_bytes()
            {
                return;
            }
            if !refreshed && packet.starts_with(&[125, 0]) && packet[2..10] == id.to_le_bytes()
                && clears_sheep_rail(&packet)
            {
                let y = f32::from_le_bytes(packet[14..18].try_into().unwrap());
                let reload = engine.on_zone_ready(WARRIOR, now).unwrap();
                let wolf = combat_plate(&reload.replies, id);
                assert_eq!(wolf.name_string_id, 92266);
                assert_eq!(wolf.position[1], y, "reload placed the wolf inside the rail");
                assert!(!reload.replies.iter().any(|p| p.starts_with(&[164, 0]) && p[2..10] == id.to_le_bytes()));
                refreshed = true;
            }
        }
    }
    panic!("no wolf completed the crossing through a scene refresh");
}

#[test]
fn sheep_watch_files_enter_their_own_lanes_before_chasing_a_moving_player() {
    let (mut engine, _, _) = sheep_watch();
    let mut takeoffs = Vec::new();
    let mut speeds = BTreeMap::new();
    let mut lifting = BTreeMap::new();
    for now in (1100..=56000).step_by(100) {
        // Cross the pen while each wave is still outside. A direct chase pulls
        // the far file away from its rail and bunches the pack on the player.
        let player = [383. + 17. * (now as f32 * 0.0004).sin(), -57., 551.];
        for packet in engine.tick(player, WARRIOR, now).unwrap().replies {
            if packet.starts_with(&[35, 0, 2, 0]) {
                let npc = osfr_tools::startup_world::parse_add_npc(&packet).unwrap();
                speeds.insert(npc.actor_id, npc.speed);
            } else if packet.starts_with(&[35, 0, 23, 0]) {
                let guid = u64::from_le_bytes(packet[4..12].try_into().unwrap());
                speeds.insert(guid, f32::from_le_bytes(packet[12..16].try_into().unwrap()));
            } else if packet.starts_with(&[164, 0]) {
                let guid = u64::from_le_bytes(packet[2..10].try_into().unwrap());
                let jump = osfr_tools::jump_relay::decode(&packet, guid).unwrap();
                lifting.insert(guid, (now, jump.position, speeds[&guid]));
                takeoffs.push(jump.position[0]);
            } else if packet.starts_with(&[125, 0]) {
                let guid = u64::from_le_bytes(packet[2..10].try_into().unwrap());
                if let Some((start, from, speed)) = lifting.remove(&guid) {
                    let x = f32::from_le_bytes(packet[10..14].try_into().unwrap());
                    let z = f32::from_le_bytes(packet[18..22].try_into().unwrap());
                    let travel = (x - from[0]).hypot(z - from[2]);
                    let predicted = speed * (now - start) as f32 / 1000.;
                    assert!((travel - predicted).abs() < 0.01, "{guid}: {travel} vs {predicted}");
                }
            }
        }
    }
    assert_eq!(takeoffs.len(), 28);
    assert!(lifting.is_empty(), "missing first airborne step");
    for (file, lane) in takeoffs.chunks_exact(7).zip([377.0..383., 362.0..369., 378.0..384., 392.0..400.]) {
        assert!(file.iter().all(|x| lane.contains(x)), "wrong approach: {file:?}");
    }
}

#[test]
fn sheep_watch_hugging_either_end_of_the_rail_never_draws_wolves_back_across() {
    for (x, inset) in [(365., 0.5), (383., 1.5), (401., 0.5)] {
        let target = [x, -56.96, 563.2 + (x - 360.8) * 3.6 / 44.7 - inset];
        let (mut engine, fight, _) = sheep_watch();
        let (alpha, _) = actor(&fight, "female");
        // Keep watching after the last landing: the melee ring used to make wolves
        // jump back out as soon as they joined the pack surrounding the player.
        let landed = watch_crossings(&mut engine, target, &mut 1000, 100, 560);
        assert_eq!(landed.len(), 28);
        assert!(engine.standing_enemies().iter().all(|(id, p, _)| *id == alpha
            || p[2] < 563.2 + (p[0] - 360.8) * 3.6 / 44.7));
    }
}

fn watch_crossings(
    engine: &mut EncounterEngine, target: [f32; 3], now: &mut u64, tick: u64, steps: usize,
) -> std::collections::BTreeSet<u64> {
    let mut launched = std::collections::BTreeSet::new();
    let mut landed = std::collections::BTreeSet::new();
    let mut last = 0;
    let mut cleared = std::collections::BTreeSet::new();
    let mut motion = BTreeMap::<u64, Vec<u8>>::new();
    for _ in 0..steps {
        *now += tick;
        for p in engine.tick(target, WARRIOR, *now).unwrap().replies {
            if p.starts_with(&[164, 0]) {
                let id = u64::from_le_bytes(p[2..10].try_into().unwrap());
                let jump = osfr_tools::jump_relay::decode(&p, id).unwrap();
                let [x, _, z] = jump.position;
                let gap = z - (563.2 + (x - 360.8) * 3.6 / 44.7);
                assert!(launched.insert(id), "airborne actor received a second impulse");
                assert!(*now >= last + 200 && gap > 3. && jump.vertical_velocity > 0., "late or simultaneous launch {x}, {z}, {now}");
                last = *now;
            } else if p.starts_with(&[125, 0]) {
                let id = u64::from_le_bytes(p[2..10].try_into().unwrap());
                if launched.contains(&id) && !landed.contains(&id) {
                    let states = motion.entry(id).or_default();
                    if states.last() != Some(&p[34]) { states.push(p[34]); }
                    if clears_sheep_rail(&p) { cleared.insert(id); }
                }
            } else if p.starts_with(&[35, 0, 8, 0]) && p[12..16] == 105_i32.to_le_bytes() {
                let id = u64::from_le_bytes(p[4..12].try_into().unwrap());
                assert_eq!(motion[&id], [0, 2, 1], "{id}: expected moving, falling, then stopped");
                assert!(cleared.contains(&id) && landed.insert(id));
            }
        }
    }
    assert_eq!(launched, landed);
    landed
}

#[test]
fn sheep_watch_checks_the_airborne_path_not_a_walk_through_the_fence() {
    use osfr_tools::{obstacles::ZoneObstacles, terrain::Terrain};
    for (bottom, top, expected) in [(-58., -55.7, 7), (-58., -53., 0), (-54., -52., 0)] {
        let dir = scratch::Scratch::new("sheep-rail");
        let a = [360.8, bottom, 563.2];
        let b = [405.5, bottom, 566.8];
        let c = [405.5, top, 566.8];
        let d = [360.8, top, 563.2];
        let wall = ZoneObstacles::from_world_triangles(vec![[a, b, c], [a, c, d]], 8.).unwrap();
        let hill = terrain::surface([340., 520.], [420., 620.], 1., |_, z| {
            -57. + (z - 580.).max(0.) * 0.35
        });
        fs::write(dir.path().join("zone_1238.hgt"), hill.to_bytes()).unwrap();
        fs::write(dir.path().join("zone_1238.obs"), wall.to_bytes()).unwrap();
        let (mut engine, _, pen) = sheep_watch();
        engine.set_terrain(Some(std::sync::Arc::new(Terrain::load(dir.path()).unwrap())));
        // Allow the trailing wolf to touch down before the second file takes off.
        let landed = watch_crossings(&mut engine, pen, &mut 1000, 100, 240);
        assert_eq!(landed.len(), expected, "obstruction {bottom}..{top}");
        for (id, [x, _, z], boss) in engine.standing_enemies() {
            if !boss {
                assert_eq!(z < 563.2 + (x - 360.8) * 3.6 / 44.7, landed.contains(&id));
            }
        }
    }
}

#[test]
fn sheep_watch_every_file_clears_the_corral_even_at_the_maximum_chase_step() {
    let (mut engine, fight, pen) = sheep_watch();
    let mut now = 1000;
    for (leader, count) in [("female", 28), ("boss", 21)] {
        let (alpha, _) = actor(&fight, leader);
        let landed = watch_crossings(&mut engine, pen, &mut now, 250, 240);
        assert_eq!(landed.len(), count);
        assert!(!landed.contains(&alpha));
        for id in landed {
            warrior_kill_packets(&mut engine, id, &mut now);
        }
        // Both alphas pause after fury and take the same middle crossing
        // despite the defender standing on opposite sides of the pen.
        let target = [if leader == "female" { 367. } else { 397. }, -57., 549.];
        let fury = now;
        let mut crossed = None;
        let mut landed = false;
        while now < fury + 9000 && !landed {
            now += 100;
            for p in engine.tick(target, WARRIOR, now).unwrap().replies {
                if p.starts_with(&[125, 0]) && p[2..10] == alpha.to_le_bytes() {
                    assert!(now >= fury + 4000, "charged before the warning ended");
                    if clears_sheep_rail(&p) {
                        let x = f32::from_le_bytes(p[10..14].try_into().unwrap());
                        assert!((381.0..383.).contains(&x));
                        crossed.get_or_insert(now - fury);
                    }
                } else if p.starts_with(&[35, 0, 8, 0]) && p[4..12] == alpha.to_le_bytes()
                    && p[12..16] == 105_i32.to_le_bytes()
                {
                    landed = true;
                }
            }
        }
        let expected = if leader == "female" { 7300 } else { 6400 };
        assert!(landed && crossed.is_some_and(|t| t.abs_diff(expected) <= 300), "{leader} crossing: {crossed:?}");
        warrior_kill_packets(&mut engine, alpha, &mut now);
    }
}

#[test]
fn sheep_watch_tapping_sends_only_that_sheep_to_the_center_without_credit() {
    let (mut engine, fight, arrival) = sheep_watch();
    let (sheep, spot) = actor(&fight, "sheep_1");
    let away = actor(&fight, "sheep_4").1;
    let saved = |e: &EncounterEngine| serde_json::to_value(e.fight_run().unwrap().save()).unwrap();
    let outside = [spot[0] + 7.1, spot[1], spot[2]];
    engine.handle(&click(sheep), 77, outside, WARRIOR, 1100).unwrap();
    assert!(saved(&engine)["followers"].is_null());
    // -zp-94_-ImE 1176.75: X is available immediately, before moving toward the ewe.
    for t in [1200, 1300] {
        engine.handle(&click(sheep), 77, arrival, WARRIOR, t).unwrap();
    }
    let mut walked = false;
    for t in (1400..=3900).step_by(100) {
        let tick = engine.tick(away, WARRIOR, t).unwrap();
        if !walked && tick.replies.iter().any(|p| p.starts_with(&[125, 0]) && p[2..10] == sheep.to_le_bytes()) {
            let scene = engine.clone().on_zone_ready(WARRIOR, t).unwrap();
            assert_ne!(redrawn_walker(&scene.replies, sheep, 3), spot);
            walked = true;
        }
    }
    assert!(walked);
    let settled = engine.on_zone_ready(WARRIOR, 4000).unwrap();
    redrawn_walker(&settled.replies, sheep, 1);
    let state = saved(&engine);
    let followers = state["followers"].as_object().unwrap();
    assert_eq!(followers.len(), 1);
    let gathered = followers.values().next().unwrap();
    assert!(gathered["leader"].is_null());
    let point: [f32; 3] = serde_json::from_value(gathered["at"].clone()).unwrap();
    assert!((point[0] - 382.).hypot(point[2] - 553.) < 0.2);
    engine.handle(&click(sheep), 77, point, WARRIOR, 4000).unwrap();
    assert_eq!(saved(&engine)["followers"], state["followers"]);
    assert_eq!(engine.fight_run().unwrap().goal("main").unwrap().1, 0);
}

#[test]
fn sheep_watch_rejoining_during_the_howl_keeps_the_pack_but_does_not_repeat_the_call() {
    let fight = fights().remove(&13041).unwrap();
    let mut replay = fight_kit::Replay::start(&fight, 1);
    let before = replay.step(3500);
    assert!(before.iter().any(|a| matches!(a, director::DirectorAct::Animation { id: 5021, .. })));
    assert!(replay.living("first_pack").is_empty());
    let saved = replay.run.save();
    replay.run = director::Run::restore(&fight, &saved, replay.now).unwrap();
    let after = replay.step(9300);
    assert!(!after.iter().any(|a| matches!(a, director::DirectorAct::Animation { .. })));
    assert_eq!(replay.living("first_pack").len(), 1);
    for count in 2..=7 {
        replay.step(400);
        assert_eq!(replay.living("first_pack").len(), count);
    }
}

fn bite_target(packet: &[u8]) -> Option<u64> {
    packet.starts_with(&[32, 0, 7, 0]).then(|| u64::from_le_bytes(packet[20..28].try_into().unwrap()))
}

#[test]
fn sheep_watch_unopposed_bites_wound_then_remove_a_stray_without_wolf_credit() {
    let (mut engine, fight, _) = sheep_watch();
    let away = [380., -57., 540.];
    let health = engine.state().player_health;
    let mut wounded = None;
    for now in (1100..=30000).step_by(100) {
        let out = engine.tick(away, WARRIOR, now).unwrap();
        assert!(out.kills.is_empty() && out.rewards.is_empty());
        for p in &out.replies {
            let Some(id) = bite_target(p) else { continue };
            assert!((1..=6).any(|n| actor(&fight, &format!("sheep_{n}")).0 == id));
            assert_eq!(p[28..32], 25_u32.to_le_bytes());
            if wounded.is_none() {
                // A reconnect returns to the gate; a scene reload keeps the live run.
                let saved = engine.fight_run().unwrap().save();
                let restored = director::Run::restore(&fight, &saved, now + 1).unwrap();
                assert_eq!(restored.save(), saved);
                let reload = engine.on_zone_ready(WARRIOR, now + 1).unwrap();
                let hp = reload.replies.iter().find(|b| b.starts_with(&[35, 0, 5, 0])
                    && b[4..12] == id.to_le_bytes()).unwrap();
                let last = out.replies.iter().rev().find(|b| bite_target(b) == Some(id)).unwrap();
                assert_eq!(hp[20..24], last[46..50], "reload must keep the injury");
                wounded = Some(id);
            }
        }
        if let Some(id) = wounded && engine.fight_run().unwrap().life(id) == Some(director::Life::Dead) {
            assert!(out.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0]) && p[6..14] == id.to_le_bytes()));
            let run = engine.fight_run().unwrap();
            assert_eq!((run.kills, run.knockouts, run.goal("main").unwrap().1), (0, 0, 0));
            assert_eq!(engine.state().player_health, health);
            assert_eq!(engine.run_phase(), Some(EncounterPhase::Fighting));
            return;
        }
    }
    panic!("an undefended sheep never fell");
}

#[test]
fn sheep_watch_herding_protects_the_flock_and_the_pack_turns_on_the_player() {
    let (mut engine, fight, pen) = sheep_watch();
    for n in 1..=6 {
        let (id, spot) = actor(&fight, &format!("sheep_{n}"));
        engine.handle(&click(id), 77, spot, WARRIOR, 1000 + n * 100).unwrap();
    }
    let mut intercepted = false;
    for now in (1700..=26000).step_by(100) {
        let out = engine.tick(pen, WARRIOR, now).unwrap();
        for victim in out.replies.iter().filter_map(|p| bite_target(p)) {
            assert_eq!(victim, 77, "wolves bit a safely gathered sheep");
            intercepted = true;
        }
    }
    assert!(intercepted);
}

#[test]
fn sheep_watch_crowded_files_take_turns_in_reach_after_landings_and_a_death() {
    let (mut engine, fight, _) = sheep_watch();
    for n in 1..=6 {
        let (id, spot) = actor(&fight, &format!("sheep_{n}"));
        engine.handle(&click(id), 77, spot, WARRIOR, 1000 + n * 100).unwrap();
    }
    let alpha = actor(&fight, "female").0;
    let pen = [382., -57., 550.];
    let mut last = BTreeMap::new();
    let mut now = 1600;
    for remaining in [28, 27] {
        let mut seen = std::collections::BTreeSet::new();
        let until = if remaining == 28 { 80_900 } else { 101_900 };
        while now < until {
            now += 100;
            let out = engine.tick(pen, WARRIOR, now).unwrap();
            for hit in out.replies.iter().filter(|p| bite_target(p) == Some(77)) {
                let id = u64::from_le_bytes(hit[4..12].try_into().unwrap());
                let (_, pos, _) = engine.standing_enemies().into_iter().find(|e| e.0 == id).unwrap();
                let [x, y, z] = pos;
                let reach = (x - pen[0]).hypot(z - pen[2]).hypot(y - pen[1]);
                assert!(reach <= 2.501, "{id} bit from {reach} m at {now}");
                assert!(last.insert(id, now).is_none_or(|t| now - t >= 1000));
                if until - now < 15_000 { seen.insert(id); }
            }
        }
        let pack: Vec<_> = engine.standing_enemies().into_iter().filter(|e| e.0 != alpha).collect();
        assert_eq!(pack.len(), remaining);
        assert_eq!(seen.len(), remaining, "no hunter waits forever");
        for (i, &(_, a, _)) in pack.iter().enumerate() {
            for &(_, b, _) in &pack[i + 1..] {
                let gap = (a[0] - b[0]).hypot(a[2] - b[2]);
                assert!(gap >= 1.55, "settled hunters {gap} m apart: {a:?} {b:?}");
            }
        }
        if remaining == 28 {
            warrior_kill(&mut engine, pack[0].0, &mut now);
        }
    }
}

#[test]
fn sheep_watch_shared_chase_reaches_the_pen_but_not_below_it() {
    let (mut engine, fight, pen) = sheep_watch();
    let arena = engine.open_arena(77).unwrap();
    assert!(engine.enter_arena(&arena, 77));
    let mut players = [engine.arena_participant(77, [pen[0], pen[1] - 10., pen[2]]).unwrap()];
    let mut movers = std::collections::BTreeSet::new();
    for now in (1100..=18000).step_by(100) {
        if now == 17000 { players[0].position = pen; }
        engine.tick_shared_run(&players, now);
        for (_, _, packets) in engine.tick_arena_enemies(&players, now, 100) {
            for p in packets.iter().filter(|p| p.starts_with(&[125, 0])) {
                let guid = u64::from_le_bytes(p[2..10].try_into().unwrap());
                assert!(now >= 17000, "followed a player below the pen");
                let home = fight.roster.iter().enumerate().find(|(i, _)| fight.guid(Some(*i)) == guid).unwrap().1.spot;
                assert!(f32::from_le_bytes(p[14..18].try_into().unwrap()) < home[1]);
                movers.insert(guid);
            }
        }
    }
    assert_eq!(movers.len(), 7, "the high end of the file stayed on the ridge");
}

#[test]
fn sheep_watch_shared_pack_attacks_once_and_a_nearby_member_can_intercept() {
    let (mut engine, _, _) = sheep_watch();
    let arena = engine.open_arena(77).unwrap();
    assert!(engine.enter_arena(&arena, 77));
    let mut players = [77, 78].map(|id| engine.arena_participant(id, [380., -57., 540.]).unwrap());
    let mut attacker = None;
    for now in (1100..=27000).step_by(100) {
        engine.tick_shared_run(&players, now);
        let hits = engine.tick_arena_enemies(&players, now, 100);
        let mut seen = std::collections::BTreeSet::new();
        for (member, damage, packets) in hits {
            if attacker.is_none() { assert_eq!(damage, 0); }
            for p in packets {
                let Some(victim) = bite_target(&p) else { continue };
                let wolf = u64::from_le_bytes(p[4..12].try_into().unwrap());
                assert!(seen.insert(wolf), "both members drove the same bite");
                if victim == 78 {
                    assert_eq!(member, 78);
                    assert!(attacker.is_some());
                    return;
                }
                assert_ne!(victim, 77);
                attacker.get_or_insert(wolf);
            }
        }
        if let Some(id) = attacker {
            players[1].position = engine.standing_enemies().into_iter().find(|e| e.0 == id).unwrap().1;
        }
    }
    panic!("no wolf switched from flock to defender");
}

#[test]
fn sheep_watch_only_the_last_pack_releases_each_alpha_and_only_the_male_opens_the_door() {
    let (mut engine, fight, pen) = sheep_watch();
    let (female, ridge) = actor(&fight, "female");
    let (male, _) = actor(&fight, "boss");
    let notice = |packets: &[Vec<u8>]| packets.iter().filter(|p| p.starts_with(&[103, 0])).map(|p| {
        assert_eq!(&p[6..], &[0, 0, 0, 0, 3, 0, 0, 0]);
        i32::from_le_bytes(p[2..6].try_into().unwrap())
    }).collect::<Vec<_>>();
    let call = engine.tick(pen, WARRIOR, 3000).unwrap();
    assert_eq!(notice(&call.replies), [92655]);
    assert!(!call.replies.iter().any(|p| p.starts_with(&[32, 0, 9, 0])));
    let mut now = 3700;
    engine.tick(pen, WARRIOR, now).unwrap();
    for (leader, packs, fury) in [(female, 4, 93733), (male, 3, 93736)] {
        assert_eq!(engine.standing_enemies(), [(leader, ridge, true)]);
        now += 50;
        let early = engine.attack(leader, ridge, WARRIOR, 0, now).unwrap();
        assert!(early.kills.is_empty());
        let mut pack = Vec::new();
        let mut howl = None;
        for _ in 0..225 {
            now += 250;
            let tick = engine.tick(pen, WARRIOR, now).unwrap();
            assert!(notice(&tick.replies).is_empty());
            for p in &tick.replies {
                if p.starts_with(&[35, 0, 8, 0]) && p[12..16] == 5021_i32.to_le_bytes() {
                    assert_eq!(p[4..12], leader.to_le_bytes());
                    assert!(howl.replace(now).is_none(), "duplicate howl before a file");
                }
            }
            let standing = engine.standing_enemies();
            assert!(standing.contains(&(leader, ridge, true)));
            if standing.len() != 1 + pack.len() {
                assert_eq!(standing.len(), 2 + pack.len(), "wolves appeared together");
                let &(id, _, _) = standing.iter().find(|(id, _, locked)| !locked && !pack.contains(id))
                    .expect("newly released wolf");
                assert_eq!(combat_plate(&tick.replies, id).name_string_id, 92266);
                if pack.len() % 7 == 0 {
                    let lead = now - howl.take().expect("a file appeared without its alpha's howl");
                    let opening = leader == female && pack.is_empty();
                    let window = if opening { 9700..=10300 } else { 4300..=4900 };
                    assert!(window.contains(&lead), "howl lead {lead} ms");
                }
                pack.push(id);
                if pack.len() == 7 * packs {
                    break;
                }
            }
        }
        assert_eq!(pack.len(), 7 * packs);
        // Leave an early straggler standing while clearing the last pack.
        for (i, id) in pack.into_iter().rev().enumerate() {
            let replies = warrior_kill_packets(&mut engine, id, &mut now);
            if i + 1 == 7 * packs {
                assert_eq!(notice(&replies), [fury]);
            } else {
                assert!(notice(&replies).is_empty());
            }
            assert!(!engine.fight_run().unwrap().exit_is_open());
        }
        assert_eq!(engine.standing_enemies(), [(leader, ridge, false)]);
        let replies = warrior_kill_packets(&mut engine, leader, &mut now);
        now += 1000;
        let picked = engine.tick(ridge, WARRIOR, now).unwrap();
        let coins = if leader == female { 14 } else { 20 };
        assert_eq!(picked.rewards.iter().map(|r| r.coins).sum::<u32>(), coins);
        now += 500;
        assert!(engine.tick(ridge, WARRIOR, now).unwrap().rewards.is_empty());
        if leader == female {
            assert_eq!(notice(&replies), [93734, 93735]);
            assert_eq!(combat_plate(&replies, male).name_string_id, 92277);
            assert!(!replies.iter().any(|p| p.starts_with(&[32, 0, 9, 0])));
            assert!(!engine.fight_run().unwrap().exit_is_open());
        }
    }
    assert!(engine.fight_run().unwrap().exit_is_open());
    let won = engine.handle(&click(fight.guid(None)), 77, fight.exit_spot(), WARRIOR, now + 500).unwrap();
    assert_eq!(won.win_completed, Some(12350));
    assert_eq!(won.rewards.len(), 1);
    let reward = &won.rewards[0];
    assert_eq!(reward.job_xp, 122);
    assert_eq!(reward.coins, 14 + u32::from(reward.items.is_empty())); // optional wheel coin
}

#[test]
fn howling_hills_patrol_turns_at_the_bend_then_breaks_formation_to_chase() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14016, at([0.; 3]), WARRIOR).unwrap();
    engine.on_zone_ready(WARRIOR, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition();
    let (wolf, start) = actor(fight, "bend_wolf_2");
    let (guard, cave) = actor(fight, "ice_cave_guard");
    let pos = |e: &EncounterEngine, guid| e.standing_enemies().into_iter().find(|a| a.0 == guid).unwrap().1;
    let mut now = 1000;
    let mut advance = |engine: &mut EncounterEngine, target, ticks| {
        for _ in 0..ticks {
            now += 250;
            engine.tick(target, WARRIOR, now).unwrap();
        }
        pos(engine, wolf)
    };
    let fork = [214.2, 37.35, 170.7];
    // kXeF2h7Xsoo: ready at 17 s; minimap pack turns near 34 s and meets the
    // Archer at 40–44 s. An early turn leaves it down by the bridge instead.
    let bend = advance(&mut engine, fork, 68);
    assert!(bend[2] > start[2] + 40., "wolf never reached the bend: {bend:?}");
    advance(&mut engine, [212.8, 37.7, 166.5], 8);
    let returning = advance(&mut engine, [218.1, 40., 157.7], 8);
    assert!(returning[2] < bend[2] - 3., "patrol did not turn: {returning:?}");
    advance(&mut engine, [231., 41.1, 148.3], 8);
    let chase = advance(&mut engine, [232., 40.8, 145.3], 16);
    assert!((chase[0] - 232.).hypot(chase[2] - 145.3) < 4., "missed the player: {chase:?}");
    assert_eq!(pos(&engine, guard), cave, "main road pulled the cave guard");
}

#[test]
fn howling_hills_ice_cave_pursuit_stays_under_the_snow_grid() {
    use osfr_tools::{obstacles::ZoneObstacles, terrain::{HeightGrid, Terrain}};
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14016, at([0.; 3]), WARRIOR).unwrap();
    engine.on_zone_ready(WARRIOR, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition();
    let (wolf, [x, y, z]) = actor(fight, "ice_cave_wolf_1");
    let dir = scratch::Scratch::new("ice-tunnel");
    let mut grid = HeightGrid::new([x - 4., z - 4.], [x + 10., z + 4.], 1.).unwrap();
    let span = |end, h| {
        let a = [x - 4., h, z - 4.];
        let b = [x + end, h, z - 4.];
        let c = [x + end, h, z + 4.];
        let d = [x - 4., h, z + 4.];
        [[a, b, c], [a, c, d]]
    };
    for face in span(10., y + 15.) { grid.add_triangle(face); }
    let mut faces = span(3., y).to_vec();
    let wall = |dx, dy| [x + dx, y + dy, z - 2.];
    let rail = |dz, dy| [x + 5., y + dy, z + dz];
    faces.extend([
        [wall(-4., 0.), wall(4., 0.), wall(4., 4.)],
        [wall(-4., 0.), wall(4., 4.), wall(-4., 4.)],
        [rail(-4., 0.), rail(4., 0.), rail(4., 1.)],
        [rail(-4., 0.), rail(4., 1.), rail(-4., 1.)],
    ]);
    let mesh = ZoneObstacles::from_world_triangles(faces, 8.).unwrap();
    fs::write(dir.path().join("zone_1218.hgt"), grid.to_bytes()).unwrap();
    fs::write(dir.path().join("zone_1218.obs"), mesh.to_bytes()).unwrap();
    engine.set_terrain(Some(std::sync::Arc::new(Terrain::load(dir.path()).unwrap())));
    for now in (1100..=2000).step_by(100) {
        engine.tick([x, y, z - 6.], WARRIOR, now).unwrap();
    }
    let (_, waiting, _) = engine.standing_enemies().into_iter().find(|e| e.0 == wolf).unwrap();
    assert_eq!(waiting, [x, y, z], "a guard noticed the player through a cave wall");
    for now in (2100..=5000).step_by(100) {
        engine.tick([x + 8., y, z], WARRIOR, now).unwrap();
    }
    let (_, p, _) = engine.standing_enemies().into_iter().find(|e| e.0 == wolf).unwrap();
    assert!(p[0] > x + 1. && p[0] <= x + 3., "expected pursuit up to the cave edge: {p:?}");
    assert!((p[1] - y).abs() < 0.01, "snapped up to the snow above");
}

#[test]
fn wolf_houses_release_single_wolves_from_the_porch_until_broken() {
    for (key, approach) in [("bridge_house", [218., 37., 105.64]), ("hut_house", [80., 22., 86.7])] {
        let mut engine = shipped_engine();
        engine.set_player_guid(77);
        engine.set_player_job(WARRIOR, 20);
        engine.begin(14016, at([0.; 3]), WARRIOR).unwrap();
        let ready = engine.on_zone_ready(WARRIOR, 1000).unwrap();
        engine.toggle_god();
        let fight = engine.fight_run().unwrap().definition();
        let (guid, spot) = actor(fight, key);
        let house = enemy_with_health(&ready.replies, guid);
        assert_eq!((house.name_string_id, house.model_id), (21386, 1938));
        let [fx, _, fz, _] = house.rotation;
        let (guard, _) = actor(fight, "bridge_guard");
        assert_eq!(enemy_with_health(&ready.replies, guard).name_string_id, 422751);
        let mut releases = Vec::new();
        let mut chasing = Vec::new();
        let mut now = 1000;
        for step in 1..=52 {
            now += 250;
            let pos = if step <= 24 { [230., 38., 148.] } else { approach };
            // Redrawing the area between releases must not restart the short first delay.
            if step == 30 {
                let redraw = engine.on_zone_ready(WARRIOR, now - 100).unwrap();
                assert!(!redraw.replies.iter().any(|p| dome_effect(p, 16363)));
            }
            let out = engine.tick(pos, WARRIOR, now).unwrap();
            let mut flashes = out.replies.iter().filter(|p| p.starts_with(&[35, 0, 16, 0])
                && p[20..24] == 16363_i32.to_le_bytes());
            let mut casts = out.replies.iter().filter(|p| p.starts_with(&[35, 0, 8, 0])
                && p[4..12] == guid.to_le_bytes() && p[12..16] == 2001_i32.to_le_bytes());
            for p in out.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0])) {
                let wolf = osfr_tools::startup_world::parse_add_npc(p).unwrap();
                if wolf.model_id != 176 { continue; }
                assert!(step > 24, "{key} released a wolf on the other side of the pass");
                assert_eq!((wolf.hide_nameplate, wolf.unknown_flag_41), (0, 1));
                let (dx, dz) = (wolf.position[0] - spot[0], wolf.position[2] - spot[2]);
                assert!((2.6..3.).contains(&(dx * fx + dz * fz)) && (dx * fz - dz * fx).abs() < 0.2);
                assert_eq!(flashes.next().unwrap()[4..12], guid.to_le_bytes());
                assert!(casts.next().is_some());
                releases.push(now);
                chasing.push((wolf.actor_id, wolf.position));
            }
            assert!(flashes.next().is_none() && casts.next().is_none());
        }
        assert_eq!(releases.len(), 2, "{key}: {releases:?}");
        assert_eq!(releases[1] - releases[0], 5000);
        for (id, start) in chasing {
            let (_, pos, _) = engine.standing_enemies().into_iter().find(|e| e.0 == id).unwrap();
            assert!(pos[0] > start[0] + 1., "{key}: wolf waited on the porch");
        }
        // Do not empty the reserve back at the porch while the party is elsewhere.
        for _ in 0..20 {
            now += 250;
            let out = engine.tick([230., 38., 148.], WARRIOR, now).unwrap();
            assert!(!out.replies.iter().any(|p| p.starts_with(&[35, 0, 16, 0])
                && p[20..24] == 16363_i32.to_le_bytes()));
        }
        warrior_kill(&mut engine, guid, &mut now);
        for _ in 0..24 {
            now += 250;
            let out = engine.tick(spot, WARRIOR, now).unwrap();
            assert!(!out.replies.iter().any(|p| p.starts_with(&[35, 0, 2, 0])
                && p[16..20] == 176_i32.to_le_bytes()), "a destroyed house released a wolf");
        }
    }
}

#[test]
fn wolf_houses_replenish_fallen_wolves_but_never_duplicate_live_ones() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14016, at([0.; 3]), WARRIOR).unwrap();
    engine.on_zone_ready(WARRIOR, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (house, spot) = actor(&fight, "firepit_house");
    let mut now = 1000;
    let mut wolves = Vec::new();
    for _ in 0..100 {
        now += 250;
        for p in engine.tick(spot, WARRIOR, now).unwrap().replies {
            if p.starts_with(&[35, 0, 2, 0]) {
                let npc = osfr_tools::startup_world::parse_add_npc(&p).unwrap();
                if npc.model_id == 176 { wolves.push(npc.actor_id); }
            }
        }
    }
    assert_eq!(wolves.len(), 4, "no fifth release while all four wolves live");
    let wolf = wolves[0];
    for kills in 1..=3 {
        warrior_kill(&mut engine, wolf, &mut now);
        let run = engine.fight_run().unwrap();
        assert_eq!(run.life(wolf), Some(director::Life::Dead));
        assert_eq!(run.kills, kills);
        let fell = now;
        loop {
            now += 250;
            assert!(now - fell <= 12000, "a live house stopped replacing fallen wolves");
            let tick = engine.tick(spot, WARRIOR, now).unwrap();
            if tick.replies.iter().any(|p| p.starts_with(&[35, 0, 2, 0]) && p[4..12] == wolf.to_le_bytes()) {
                assert!(now - fell >= 6000, "reused a visible corpse");
                break;
            }
        }
    }
    warrior_kill(&mut engine, house, &mut now);
    warrior_kill(&mut engine, wolf, &mut now);
    for _ in 0..52 {
        now += 250;
        engine.tick(spot, WARRIOR, now).unwrap();
    }
    assert_eq!(engine.fight_run().unwrap().life(wolf), Some(director::Life::Dead));
    assert!(!engine.fight_run().unwrap().exit_is_open());
}

#[test]
fn wolf_houses_on_the_ridge_break_separately_and_the_chest_pays_once() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14016, at([0.; 3]), WARRIOR).unwrap();
    let mut now = 1000;
    engine.on_zone_ready(WARRIOR, now).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (east, _) = actor(&fight, "ridge_east_house");
    let (west, _) = actor(&fight, "ridge_west_house");
    let (chest, spot) = actor(&fight, "ridge_chest");
    for expected in [vec![east, west], vec![west], vec![]] {
        let mut casts = Vec::new();
        for _ in 0..20 {
            now += 250;
            for p in engine.tick(spot, WARRIOR, now).unwrap().replies {
                if p.starts_with(&[35, 0, 16, 0]) && p[20..24] == 16363_i32.to_le_bytes() {
                    casts.push(u64::from_le_bytes(p[4..12].try_into().unwrap()));
                }
            }
        }
        casts.sort_unstable();
        assert_eq!(casts, expected);
        if let Some(&house) = expected.first() {
            warrior_kill(&mut engine, house, &mut now);
        }
    }
    let open = engine.handle(&click(chest), 77, spot, WARRIOR, now + 100).unwrap();
    assert_eq!(open.rewards.len(), 1);
    assert_eq!(open.rewards[0].coins, 16);
    assert!(open.replies.iter().any(|p| dome_effect(p, 5596)));
    engine.on_zone_ready(WARRIOR, now + 200).unwrap();
    let again = engine.handle(&click(chest), 77, spot, WARRIOR, now + 300).unwrap();
    assert!(again.rewards.is_empty());
    assert!(!engine.fight_run().unwrap().exit_is_open());
}

#[test]
fn snognosh_charges_alone_then_calls_the_camp_and_reinforcements() {
    let mut run = shipped_engine();
    run.set_player_guid(77);
    run.set_player_job(BRAWLER, 20);
    run.begin(14016, at([0.; 3]), BRAWLER).unwrap();
    run.on_zone_ready(BRAWLER, 1000).unwrap();
    run.toggle_god();
    let fight = run.fight_run().unwrap().definition();
    let (boss, home) = actor(fight, "boss");
    let guards = ["door_trainer", "door_wolf", "fire_trainer", "fire_wolf"]
        .map(|key| actor(fight, key));
    let pack = ["door_reinforcement", "fire_reinforcement"].map(|key| actor(fight, key).0);
    let spot = |e: &EncounterEngine, guid| e.standing_enemies().into_iter()
        .find(|row| row.0 == guid).map(|row| row.1);
    // l9KGu6gpmC4 56.5–61: charge past the small tree, camp still at the hut.
    let player = [51.57, 21.4, 55.68];
    for t in (1100..=3600).step_by(100) {
        run.tick(player, BRAWLER, t).unwrap();
    }
    assert!(home[2] < 49.0 && spot(&run, boss).unwrap()[2] > 51.0);
    for (guid, start) in guards {
        assert_eq!(spot(&run, guid), Some(start));
    }
    let hp = |e: &EncounterEngine| e.state().active.as_ref().unwrap().enemies.iter()
        .find(|s| s.guid == boss).unwrap().health;
    let full = hp(&run);
    // kpRQm2dl3Ac 151.0–152.3: 8302 opener, then two 2372 basics.
    for (now, slot, expected) in [(3700, 1, 74_u32), (4500, 0, 67), (5300, 0, 59)] {
        run.cast_slot(slot, boss, player, BRAWLER, now).unwrap();
        let percent = 100 * hp(&run) / full;
        assert!(percent.abs_diff(expected) <= 1, "at {now}: {percent}%");
        for t in (now + 100..=now + 700).step_by(100) {
            run.tick(player, BRAWLER, t).unwrap();
            assert!(pack.iter().all(|&g| spot(&run, g).is_none()));
        }
    }
    for t in (6100..=11000).step_by(100) {
        run.tick(player, BRAWLER, t).unwrap();
    }
    for guid in guards.map(|(g, _)| g).into_iter().chain(pack) {
        let [x, _, z] = spot(&run, guid).expect("camp actor present");
        assert!((x - player[0]).hypot(z - player[2]) < 3.0, "{guid} stuck at {x}, {z}");
    }
}


#[test]
fn snognosh_warns_the_patrol_then_can_be_rushed_without_clearing_it() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 10);
    engine.begin(14016, at([0.; 3]), WARRIOR).unwrap();
    let mut now = 1000;
    let ready = engine.on_zone_ready(WARRIOR, now).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition();
    let (boss, spot) = actor(fight, "boss");
    let exit = fight.guid(None);
    let (patrol, _) = actor(fight, "fork_wolf_1");
    let bar = |on: u8| [vec![32, 0, 9, 0], boss.to_le_bytes().to_vec(), vec![on]].concat();
    assert_eq!(enemy_with_health(&ready.replies, boss).name_string_id, 5044);
    assert!(!ready.replies.contains(&bar(1)));
    let mut warnings = Vec::new();
    for elapsed in (250..=30000).step_by(250) {
        let out = engine.tick([214.2, 37.35, 170.7], WARRIOR, now + elapsed).unwrap();
        assert!(!out.replies.contains(&bar(1)));
        assert!(!said(&out.replies, boss, 424556));
        if said(&out.replies, boss, 93114) {
            warnings.push((elapsed, 93114));
        }
        for p in out.replies.iter().filter(|p| p.starts_with(&[103, 0])) {
            assert_eq!(&p[6..14], &[0; 8], "red notice without a speaker");
            warnings.push((elapsed, i32::from_le_bytes(p[2..6].try_into().unwrap())));
        }
    }
    assert_eq!(warnings, [(16000, 93114), (20000, 93117), (24000, 93116)]);
    now += 30000;
    let hit = engine.attack(boss, spot, WARRIOR, 0, now + 700).unwrap();
    assert!(hit.replies.contains(&bar(1)));
    assert!(!said(&hit.replies, boss, 424556));
    let mut calls = 0;
    for elapsed in (100..=4000).step_by(100) {
        let out = engine.tick(spot, WARRIOR, now + 700 + elapsed).unwrap();
        for p in &out.replies {
            if said(std::slice::from_ref(p), boss, 424556) {
                assert!((1000..=2000).contains(&elapsed));
                assert_eq!(&unframe(p)[18..23], &[1, 1, 0, 0, 0], "red HUD line");
                calls += 1;
            }
        }
    }
    assert_eq!(calls, 1);
    now += 4700;
    let defeat = warrior_kill_packets(&mut engine, boss, &mut now);
    assert!(defeat.contains(&bar(0)));
    assert!(engine.fight_run().unwrap().exit_is_open());
    assert!(engine.standing_enemies().iter().any(|e| e.0 == patrol));
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);

    // kXeF2h7Xsoo 126–130s: the player approaches the blue marker, then uses Exit.
    let road = [52.16, 21.3, 38.64];
    let prompt = [51.33, 21.19, 28.01];
    engine.tick(road, WARRIOR, now + 2000).unwrap();
    let far = engine.handle(&click(exit), 77, road, WARRIOR, now + 2100).unwrap();
    assert!(far.rewards.is_empty());
    engine.tick(prompt, WARRIOR, now + 4000).unwrap();
    assert_eq!(engine.run_phase(), Some(EncounterPhase::Fighting));
    let won = engine.handle(&click(exit), 77, prompt, WARRIOR, now + 4500).unwrap();
    assert_eq!(won.win_completed, Some(14016));
    assert_eq!(won.rewards.len(), 1);
}

fn redrawn_walker(packets: &[Vec<u8>], guid: u64, stand: i64) -> [f32; 3] {
    let mut bodies = packets.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]) && p[4..12] == guid.to_le_bytes());
    let npc = osfr_tools::startup_world::parse_add_npc(bodies.next().unwrap()).unwrap();
    assert!(bodies.next().is_none());
    assert_eq!(i64::from(npc.stand_animation_id), stand);
    assert!(!packets.iter().any(|p| p.starts_with(&[125, 0]) && p[2..10] == guid.to_le_bytes()));
    npc.position[..3].try_into().unwrap()
}

#[test]
fn camp_lair_edmond_keeps_walking_on_redraw_then_stops_at_the_player() {
    let (mut game, fight, now) = camp_battle(14116);
    let (edmond, start) = actor(&fight, "edmond");
    game.tick(start, WARRIOR, now + 100).unwrap();
    let mut away = start;
    away[0] += 12.;
    game.tick(away, WARRIOR, now + 350).unwrap();
    let scene = game.on_zone_ready(WARRIOR, now + 351).unwrap();
    let moved = redrawn_walker(&scene.replies, edmond, 3);
    assert_ne!(moved, start);
    game.tick(moved, WARRIOR, now + 600).unwrap();
    let stopped = game.on_zone_ready(WARRIOR, now + 601).unwrap();
    assert_eq!(redrawn_walker(&stopped.replies, edmond, 1), moved);
}

#[test]
fn cubs_keep_their_stride_on_a_party_handoff_and_stop_once_at_the_new_leader() {
    use osfr_tools::encounter::animation;

    let (mut host, fight, now) = camp_battle(14016);
    let (cub, spot) = actor(&fight, "cub_1");
    let home = actor(&fight, "mother").1;
    let mut arena = host.open_arena(77).unwrap();
    assert!(host.enter_arena(&arena, 77));
    let mut players = [77, 78].map(|id| host.arena_participant(id, spot).unwrap());
    host.tick_shared_run(&players, now + 100);
    let pickup = host.handle(&click(cub), 77, spot, WARRIOR, now + 110).unwrap();
    assert!(said(&pickup.replies, cub, 140091));
    players[0].position = home;
    let check_step = |packets: &[Vec<u8>], moves: usize, base: Option<i32>| {
        assert_eq!(packets.iter().filter(|p| p.starts_with(&[125, 0]) && p[2..10] == cub.to_le_bytes()).count(), moves);
        let poses = packets.iter().filter(|p| p.starts_with(&[35, 0, 8, 0]) && p[4..12] == cub.to_le_bytes());
        assert!(poses.eq(base.map(|id| animation(cub, id, true)).iter()));
    };
    check_step(&host.tick_shared_run(&players, now + 200), 1, Some(3));
    host.leave_arena(&mut arena);

    let mut guest = shipped_engine();
    guest.set_player_guid(78);
    guest.set_player_job(WARRIOR, 20);
    guest.begin(14016, at([0.; 3]), WARRIOR).unwrap();
    arena.members.insert(78);
    assert!(guest.enter_arena(&arena, 78));
    let join = guest.on_zone_ready(WARRIOR, now + 210).unwrap();
    let here = redrawn_walker(&join.replies, cub, 3);
    assert_ne!(here, spot);
    players[1].position = here;
    let take = guest.handle(&click(cub), 78, here, WARRIOR, now + 220).unwrap();
    assert!(said(&take.replies, cub, 140091));
    check_step(&guest.tick_shared_run(&players, now + 300), 0, Some(1));
    check_step(&guest.tick_shared_run(&players, now + 400), 0, None);
    let paused = guest.on_zone_ready(WARRIOR, now + 410).unwrap();
    assert_eq!(redrawn_walker(&paused.replies, cub, 1), here);

    players[1].position = home;
    check_step(&guest.tick_shared_run(&players, now + 500), 1, Some(3));
    guest.leave_arena(&mut arena);
    assert!(host.enter_arena(&arena, 77));
    let back = host.handle(&click(cub), 77, here, WARRIOR, now + 510).unwrap();
    assert!(said(&back.replies, cub, 140091));
    check_step(&host.tick_shared_run(&players[..1], now + 600), 1, None);
    let mut deliveries = 0;
    for t in (850..=20850).step_by(250) {
        let step = host.tick_shared_run(&players, now + t);
        deliveries += usize::from(said(&step, cub, 140093));
    }
    assert_eq!(deliveries, 1);
    host.leave_arena(&mut arena);
    assert!(guest.enter_arena(&arena, 78));
    let reunited = guest.on_zone_ready(WARRIOR, now + 21000).unwrap();
    let rest = redrawn_walker(&reunited.replies, cub, 1);
    assert_eq!(guest.fight_run().unwrap().goal("bonus").unwrap().1, 1);
    let retry = guest.handle(&click(cub), 78, rest, WARRIOR, now + 21100).unwrap();
    assert!(!said(&retry.replies, cub, 140091));
    check_step(&guest.tick_shared_run(&players, now + 21200), 0, None);
    guest.leave_arena(&mut arena);
}

#[test]
fn cubs_stop_sending_movement_when_the_last_step_rounds_to_the_same_spot() {
    use osfr_tools::encounter::animation;

    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(WARRIOR, 20);
    engine.begin(14016, at([0.; 3]), WARRIOR).unwrap();
    let mut now = 1000;
    engine.on_zone_ready(WARRIOR, now).unwrap();
    engine.toggle_god();
    let (cub, spot) = actor(engine.fight_run().unwrap().definition(), "cub_1");
    let movement = |p: &[u8]| p.starts_with(&[125, 0]) && p[2..10] == cub.to_le_bytes();
    engine.handle(&click(cub), 77, spot, WARRIOR, now + 50).unwrap();
    now += 100;
    engine.tick(spot, WARRIOR, now).unwrap();

    // Walk from the real spawn to the recorded stop, 3.7000067 m from the rescuer.
    let lead = [175.10295, 35.74855, 164.71819];
    let rescuer = [174.92137, 37.077003, 164.35365];
    let mut last = [0.; 3];
    for _ in 0..5 {
        now += 200;
        let out = engine.tick(lead, WARRIOR, now).unwrap();
        let p = out.replies.iter().find(|p| movement(p)).unwrap();
        last = std::array::from_fn(|i| f32::from_le_bytes(p[10 + i * 4..14 + i * 4].try_into().unwrap()));
    }
    assert_eq!(last, [171.70534, 37.04039, 166.18318]);
    let idle = animation(cub, 1, true);
    let running = animation(cub, 3, true);
    for i in 0..3 {
        now += 100;
        let out = engine.tick(rescuer, WARRIOR, now).unwrap();
        assert!(!out.replies.iter().any(|p| movement(p)));
        assert_eq!(out.replies.iter().filter(|p| **p == idle).count(), usize::from(i == 0));
        assert!(!out.replies.contains(&running));
    }
    let out = engine.tick([176., rescuer[1], rescuer[2]], WARRIOR, now + 100).unwrap();
    assert!(out.replies.iter().any(|p| movement(p)));
    assert!(out.replies.contains(&running));
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
}

#[test]
fn cubs_follow_once_and_count_only_when_reunited() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 13);
    engine.begin(14016, at([0.; 3]), BRAWLER).unwrap();
    let ready = engine.on_zone_ready(BRAWLER, 1000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (cub, spot) = actor(&fight, "cub_1");
    let (_, home) = actor(&fight, "mother");
    assert!(objective(&ready.replies, 1).contains(&(139323, 3)));
    for (now, pos, starts) in [(1100, home, false), (1200, spot, true), (1300, spot, false)] {
        let out = engine.handle(&click(cub), 77, pos, BRAWLER, now).unwrap();
        assert_eq!(said(&out.replies, cub, 140091), starts);
    }
    let walking = engine.tick(home, BRAWLER, 1500).unwrap();
    assert!(walking.replies.iter().any(|p| p.starts_with(&[125, 0]) && p[2..10] == cub.to_le_bytes()));
    assert_eq!(engine.fight_run().unwrap().goal("bonus").unwrap().1, 0);
    let scene = engine.clone().on_zone_ready(BRAWLER, 1501).unwrap();
    assert_ne!(redrawn_walker(&scene.replies, cub, 3), spot);
    // Cold login hands a dynamic fight back to the world, not a moving escort.
    let state = serde_json::from_slice(&serde_json::to_vec(engine.state()).unwrap()).unwrap();
    let mut cold = EncounterEngine::load(content_dir(), Some(state)).unwrap();
    assert_eq!(cold.take_dropped_return().unwrap().position, [0.; 3]);
    assert!(!cold.active());
    assert!(!spawned(&cold.on_zone_ready(BRAWLER, 1501).unwrap().replies).contains(&cub));
    let mut deliveries = 0;
    for now in (1750..=25000).step_by(250) {
        let out = engine.tick(home, BRAWLER, now).unwrap();
        deliveries += usize::from(said(&out.replies, cub, 140093));
    }
    assert_eq!(deliveries, 1);
    let saved = serde_json::to_vec(&engine.fight_run().unwrap().save()).unwrap();
    let resumed = director::Run::restore(&fight, &serde_json::from_slice(&saved).unwrap(), 30_000).unwrap();
    assert_eq!(resumed.goal("bonus").unwrap().1, 1);

    // Bring the remaining two down the same path. The first must not pay
    // again, and the three resting places must have room for separate models.
    for key in ["cub_2", "cub_3"] {
        let (other, start) = actor(&fight, key);
        engine.handle(&click(other), 77, start, BRAWLER, 26000).unwrap();
    }
    for now in (26250..=52000).step_by(250) {
        let out = engine.tick(home, BRAWLER, now).unwrap();
        assert!(!said(&out.replies, cub, 140093));
    }
    let run = engine.fight_run().unwrap();
    assert_eq!(run.goal("bonus").unwrap().1, 3);
    let saved = serde_json::to_value(run.save()).unwrap();
    let positions: Vec<[f32; 3]> = saved["followers"].as_object().unwrap().values()
        .map(|f| serde_json::from_value(f["at"].clone()).unwrap()).collect();
    assert_eq!(positions.len(), 3);
    for (i, a) in positions.iter().enumerate() {
        for b in &positions[..i] {
            assert!((a[0] - b[0]).hypot(a[2] - b[2]) > 1.5);
        }
    }
}

#[path = "common/melee_pose.rs"]
mod melee_pose;

fn shipped_engine() -> EncounterEngine {
    let mut engine = EncounterEngine::load(&content_dir(), None).unwrap_or_else(|e| panic!("{e}"));
    engine
        .load_field_battles(&content_dir().join("field_battles.json"))
        .unwrap_or_else(|e| panic!("{e}"));
    engine
}

fn at(position: [f32; 3]) -> CharacterState {
    CharacterState {
        guid: 77,
        zone_id: 0,
        position,
        rotation: [0.0, 0.0, 1.0],
    }
}

fn click(guid: u64) -> Vec<u8> {
    let mut b = vec![26, 0, 8, 0];
    b.extend(guid.to_le_bytes());
    b.push(0);
    b
}

#[test]
fn an_archer_retreats_on_its_own_floor_even_when_the_player_overlaps_it() {
    let mut engine = shipped_engine();
    engine.set_player_job(BRAWLER, 13);
    engine.begin(14043, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 0).unwrap();
    let (archer, [x, y, z]) = actor(engine.fight_run().unwrap().definition(), "g2");
    for player in [[x, y, z], [x - 1., y + 3., z]] {
        let mut fight = engine.clone();
        for now in (100..=2500).step_by(100) {
            fight.tick(player, BRAWLER, now).unwrap();
        }
        let (_, p, _) = fight.standing_enemies().into_iter().find(|e| e.0 == archer).unwrap();
        assert!((p[1] - y).abs() < 0.01, "followed the player's height: {p:?}");
        assert!((p[0] - x).hypot(p[2] - z) > 6., "ran in place: {p:?}");
    }
}

#[test]
fn an_archer_sidesteps_at_a_wall_or_ledge_without_falling_or_losing_its_shot() {
    use osfr_tools::{obstacles::ZoneObstacles, terrain::Terrain};
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 13);
    engine.begin(14043, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 0).unwrap();
    let def = engine.fight_run().unwrap().definition();
    let (archer, [x, y, z]) = actor(def, "g2");
    for wall in [false, true] {
        let mut fight = engine.clone();
        let mut faces = Vec::new();
        let mut quad = |a, b, c, d| faces.extend([[a, b, c], [a, c, d]]);
        let edge = x + 1.;
        let end = if wall { x + 10. } else { edge };
        quad(
            [x - 2., y, z - 12.], [end, y, z - 12.],
            [end, y, z + 12.], [x - 2., y, z + 12.],
        );
        if wall {
            quad(
                [edge, y, z - 12.], [edge, y, z + 12.],
                [edge, y + 4., z + 12.], [edge, y + 4., z - 12.],
            );
        }
        let dir = scratch::Scratch::new("archer-retreat");
        let mesh = ZoneObstacles::from_world_triangles(faces, 8.).unwrap();
        fs::write(dir.path().join(format!("zone_{}.obs", def.place.zone)), mesh.to_bytes()).unwrap();
        fight.set_terrain(Some(std::sync::Arc::new(Terrain::load(dir.path()).unwrap())));
        let mut shots = Vec::new();
        for now in (100..=4000).step_by(100) {
            for packet in fight.tick([x - 1., y, z], BRAWLER, now).unwrap().replies {
                if packet.starts_with(&[36, 0, 4, 0]) && packet[4..12] == archer.to_le_bytes() {
                    shots.push(now);
                }
            }
            let (_, p, _) = fight.standing_enemies().into_iter().find(|e| e.0 == archer).unwrap();
            assert!(p[0] <= edge && (p[1] - y).abs() < 0.01, "crossed edge: {p:?}");
        }
        let (_, p, _) = fight.standing_enemies().into_iter().find(|e| e.0 == archer).unwrap();
        assert!((p[2] - z).abs() > 6., "did not move along the edge: {p:?}");
        assert!(shots.len() >= 2 && shots[1] - shots[0] >= 2300, "{shots:?}");
    }
}

#[test]
fn hooligan_archer_fires_at_range_and_a_sidestep_avoids_the_shot() {
    check_archer_shot(14043, "g2");
    check_archer_shot(14117, "fire_guard");
}

fn check_archer_shot(id: u32, key: &str) {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 13);
    engine.begin(id, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 0).unwrap();
    let (archer, [x, y, z]) = actor(engine.fight_run().unwrap().definition(), key);
    for dodge in [false, true] {
        let mut fight = engine.clone();
        let mut fired = None;
        let mut cast = false;
        let mut hit = false;
        for now in (100..=3000).step_by(100) {
            let sidestep = if dodge && fired.is_some() { 4.0 } else { 0.0 };
            let target = [x + sidestep, y, z + 9.0];
            for p in fight.tick(target, BRAWLER, now).unwrap().replies {
                if p.len() < 12 || p[4..12] != archer.to_le_bytes() {
                    continue;
                }
                if p.starts_with(&[36, 0, 3, 0]) {
                    assert_eq!(p[12..20], 77_u64.to_le_bytes());
                    cast = true;
                }
                if p.starts_with(&[36, 0, 4, 0]) {
                    assert!(cast && fired.is_none());
                    assert_eq!(p[36..44], 77_u64.to_le_bytes());
                    assert_eq!(p[56..60], 1102_i32.to_le_bytes(), "human bow shot");
                    assert_eq!(p[74..78], [0; 4], "no sniper flash before hit resolution");
                    assert_eq!(p[139..143], 30_f32.to_le_bytes());
                    assert_eq!(&p[191..211], b"arrow_projectile.adr");
                    assert_eq!(p[118..122], 15501_i32.to_le_bytes());
                    assert_eq!(p[248..252], 15501_i32.to_le_bytes());
                    assert_eq!(p[252..256], [0; 4], "no projectile flash on a miss");
                    fired = Some(now);
                }
                if p.starts_with(&[32, 0, 7, 0]) {
                    assert!(now >= fired.expect("shot before hit") + 600);
                    assert_eq!(p[20..28], 77_u64.to_le_bytes());
                    assert_ne!(p[28..32], [0; 4]);
                    assert_eq!(p[36..40], 15384_i32.to_le_bytes());
                    hit = true;
                }
            }
            if fired.is_some_and(|start| now >= start + 800) {
                break;
            }
        }
        assert!(fired.is_some(), "expected a launched arrow, not just an effect");
        assert_eq!(hit, !dodge, "hit only at the aimed point");
    }
}

#[test]
fn hive_guards_never_draw_a_healer_line() {
    use osfr_tools::encounter::brain::Act;

    let mut engine = shipped_engine();
    engine.begin(HIVE_FIGHT, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 2_000).unwrap();
    let hive = engine.fight_run().unwrap().definition();
    for key in ["approach_1", "g13"] {
        let guard = engine.behaviour(actor(hive, key).0).unwrap().program();
        // Check every possible draw, including the delayed taunt, not just one random opening.
        let mut has_bark = false;
        for (_, action) in guard.rules.iter().flat_map(|rule| &rule.acts) {
            let Act::Say(line) = action else { continue };
            for &text in line.text_ids.iter().chain(&line.text_id) {
                assert!(!matches!(text, 38289 | 38290), "{key} spoke as a healer: {text}");
                has_bark |= matches!(text, 38279..=38288);
            }
        }
        assert!(has_bark, "{key} lost its rebel dialogue");
    }
}

#[test]
fn a_hive_mage_casts_at_range_and_hits_the_actual_avatar() {
    let mut engine = shipped_engine();
    let mut player = at([0.; 3]);
    player.guid = 8;
    engine.set_player_guid(player.guid);
    engine.begin(HIVE_FIGHT, player, BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 2_000).unwrap();
    let (mage, [x, y, z]) = actor(engine.fight_run().unwrap().definition(), "g4");
    let spot = [x, y, z + 6.0];
    let mut cast = false;
    for now in (2_100..=6_000).step_by(100) {
        let tick = engine.tick(spot, BRAWLER, now).unwrap();
        for r in tick.replies {
            if r.len() < 12 || r[4..12] != mage.to_le_bytes() {
                continue;
            }
            if r.starts_with(&[35, 0, 8, 0]) && r[12..16] == 1113_i32.to_le_bytes() {
                cast = true;
            }
            if r.starts_with(&[32, 0, 7, 0]) {
                assert!(cast, "model 211 must play a supported cast before the hit");
                assert_eq!(r[20..28], 8_u64.to_le_bytes());
                assert_eq!(r[36..40], 5409_i32.to_le_bytes(), "Mage impact on the avatar");
                assert_ne!(r[28..32], [0; 4]);
                return;
            }
        }
    }
    panic!("no ranged hit from the Unruly Mage");
}

fn check_fauzz_slam(mut engine: EncounterEngine, fauzz: u64, queen: [f32; 3], now: u64) {
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 20);
    let warning = (1..=100).map(|i| now + 250 * i).find(|&time| {
        said(&engine.tick(queen, BRAWLER, time).unwrap().replies, fauzz, 38640)
    }).expect("Fauzz warns on reaching the Queen");
    for (step_away, immune) in [(false, false), (true, false), (false, true)] {
        let mut run = engine.clone();
        if !immune {
            run.toggle_god();
        }
        let mut spot = queen;
        if step_away {
            spot[0] += 12.;
        }
        for elapsed in (250..=3500).step_by(250) {
            let tick = run.tick(spot, BRAWLER, warning + elapsed).unwrap();
            let impact = tick.replies.iter().find(|r| r.starts_with(&[32, 0, 7, 0])
                && r[4..12] == fauzz.to_le_bytes() && r[20..28] == 77_u64.to_le_bytes());
            let lands = !step_away && !immune && elapsed == 3500;
            if !immune {
                assert_eq!(impact.is_some(), lands, "at {elapsed} ms, step away: {step_away}");
            }
            if lands {
                let hit = impact.unwrap();
                assert_ne!(hit[28..32], [0; 4]);
                assert_eq!(hit[36..40], 5622_i32.to_le_bytes());
            }
            let knocked_down = tick.replies.iter().any(|r| r.starts_with(&[35, 0, 8, 0])
                && r[4..12] == 77_u64.to_le_bytes() && r[12..16] == 1402_i32.to_le_bytes());
            assert_eq!(knocked_down, lands);
        }
        assert_eq!(run.has_status(77, "knock_down", warning + 5499), !step_away && !immune);
        assert!(!run.has_status(77, "knock_down", warning + 5500));
    }
}

fn check_fauzz_bar(mut engine: EncounterEngine, boss: u64, now: u64) {
    use osfr_tools::encounter::kits::WeaponFacts;

    engine.set_player_job(BRAWLER, 9);
    engine.equip_weapon(BRAWLER, WeaponFacts { item_id: 75040, power: 3, ..Default::default() });
    let target = |engine: &EncounterEngine| {
        let enemy = engine.state().active.as_ref().unwrap().enemies.iter()
            .find(|s| s.guid == boss).unwrap();
        (enemy.health, enemy.position)
    };
    let (full, at) = target(&engine);
    // 5_U-uAzDuR4 185–189 s, before the boosted 931 hits.
    for (step, (slot, percent)) in [(0, 85_u32), (0, 70), (1, 34)].into_iter().enumerate() {
        engine.cast_slot(slot, boss, at, BRAWLER, now + 1500 * (step as u64 + 1)).unwrap();
        let (hp, _) = target(&engine);
        assert!((100 * hp / full).abs_diff(percent) <= 1, "Fauzz hit {step}: {hp}/{full}");
    }
}

/// Resolve kills before the Queen's proximity trigger. The old clearing battle
/// ended when no defenders stood; the Hive must still start its defense.
#[test]
fn hive_opening_guards_credit_the_archer_contract_but_never_clear_the_dungeon() {
    const ARCHER: i32 = 35;
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(ARCHER, 20);
    engine.begin(HIVE_FIGHT, at([0.; 3]), ARCHER).unwrap();
    let mut now = 2_000;
    engine.on_zone_ready(ARCHER, now).unwrap();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (boss, _) = actor(&fight, "boss");
    let mut remaining: std::collections::BTreeSet<_> = fight.roster.iter().enumerate()
        .filter(|(_, slot)| slot.start && slot.tags.iter().any(|tag| tag == "guards"))
        .map(|(i, _)| fight.guid(Some(i)))
        .collect();
    let mut counts = [0; 3];
    // Barrage can kill several guards, including on a nonlethal hit to the target.
    for _ in 0..150 * remaining.len() {
        let Some(&guid) = remaining.first() else { break };
        let (_, spot, _) = engine.standing_enemies().into_iter().find(|e| e.0 == guid)
            .expect("every missing guard must have produced a kill fact");
        now += 700;
        let hit = engine.attack(guid, spot, ARCHER, 0, now).unwrap();
        for kill in hit.kills {
            assert!(remaining.remove(&kill.guid), "duplicate or unexpected kill: {kill:?}");
            assert_eq!((kill.fight, kill.job), (Some(HIVE_BATTLE), ARCHER as u32));
            match kill.kind {
                930053 => counts[0] += 1,
                930052 => counts[1] += 1,
                1300352 => counts[2] += 1,
                _ => {}
            }
        }
        assert!(!hit.facts.iter().any(|f| matches!(f, FightFact::Cleared { .. } | FightFact::Won { .. })));
        let run = engine.fight_run().unwrap();
        assert_eq!(run.life(boss), Some(director::Life::Waiting));
        assert!(!run.exit_is_open(), "premature exit after attacking {guid}");
    }
    assert!(remaining.is_empty(), "guards left: {remaining:?}");
    // Contract: All Around Win (3010010), not a pin on the size of each pack.
    let [warriors, mages, elites] = counts;
    assert!(warriors >= 18 && mages >= 10 && elites >= 2, "{counts:?}");
    let refresh = engine.on_zone_ready(ARCHER, now + 100).unwrap();
    assert!(engine.standing_enemies().is_empty(), "a cleared guard respawned on refresh");
    assert!(!spawned(&refresh.replies).contains(&boss));
    let meeting = engine.tick(actor(&fight, "speaker").1, ARCHER, now + 200).unwrap();
    assert!(meeting.facts.iter().any(|f| matches!(f, FightFact::Goal { goal, .. } if goal == "queen_rescued")));
    assert!(!engine.standing_enemies().is_empty(), "the Queen still needs defending");
}

#[test]
fn hive_elites_each_drop_one_claimable_pile_not_a_second_exit_payment() {
    let (mut engine, fight, mut now) = enter_dungeon(HIVE_FIGHT);
    for name in ["g13", "g20"] {
        let (guid, at) = actor(&fight, name);
        let ko = finishing_blow(&mut engine, guid, WARRIOR, &mut now);
        let mut coins = ko.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
            .map(|p| osfr_tools::startup_world::parse_add_npc(p).unwrap())
            .filter(|body| body.name_string_id == 139649);
        let pile = coins.next().expect("Coin Drop on the Elite");
        assert!(coins.next().is_none());
        let take = click(pile.actor_id);
        now += 700;
        let pickup = engine.handle(&take, 77, at, WARRIOR, now).unwrap();
        assert_eq!(pickup.rewards.iter().map(|r| r.coins).sum::<u32>(), 28);
        assert!(engine.handle(&take, 77, at, WARRIOR, now + 1).unwrap().rewards.is_empty());
    }
    assert_eq!(engine.pile_coins(), 56);
}
// Branch from the same cleared Hive before the solo exit. Both members see the
// same exit and spin time, but each gets their own job's item and only one win.
fn check_hive_party_wheels(mut leader: EncounterEngine, fight: &Fight, now: u64) {
    leader.set_player_job(BRAWLER, 1);
    let mut arena = leader.open_arena(77).unwrap();
    let mut member = shipped_engine();
    member.set_player_guid(78);
    member.set_player_job(WARRIOR, 1);
    let mut home = at([0.; 3]);
    home.guid = 78;
    member.begin(HIVE_FIGHT, home, WARRIOR).unwrap();
    member.on_zone_ready(WARRIOR, now).unwrap();
    assert!(arena.admits());
    arena.members.insert(78);
    assert!(leader.enter_arena(&arena, 77));
    let exit = fight.exit_spot();
    let party = [leader.arena_participant(77, exit).unwrap(), member.arena_participant(78, exit).unwrap()];
    leader.tick_shared_run(&party, now + 500);
    leader.leave_arena(&mut arena);
    assert!(!arena.won(), "the door requires use even with both players beside it");

    // Five prizes plus coins; land on a job-specific slot, not a shared one.
    let spin = (now + 1_000).next_multiple_of(6);
    for (engine, guid, job) in [(&mut leader, 77, BRAWLER), (&mut member, 78, WARRIOR)] {
        assert!(engine.enter_arena(&arena, guid));
        let coin_spin = engine.clone().finish_shared_win(spin + 5);
        let [coins] = coin_spin.rewards.as_slice() else { panic!("one coin landing") };
        assert_eq!((coins.coins, coins.victory_wheel_coins, coins.job_xp), (68, Some(68), 228));
        let win = if guid == 77 {
            engine.handle(&click(fight.guid(None)), guid, exit, job, spin).unwrap()
        } else {
            assert!(arena.won());
            engine.finish_shared_win(spin)
        };
        assert_eq!(win.win_completed, Some(HIVE_BATTLE));
        let [reward] = win.rewards.as_slice() else { panic!("one payout per member") };
        let prize = fight.rewards.wheel.iter().find(|p| p["job"] == job).unwrap();
        let item = prize["item_id"].as_i64().unwrap() as i32;
        assert_eq!(reward.items, [(item, 1)]);
        assert_eq!(reward.victory_wheel_item, Some(0));
        assert_eq!(coins.victory_wheel_item, None);
        assert!(reward.bonus_items.is_empty(), "the Hive has no extra drop roll");
        assert_eq!((reward.coins, reward.job_xp), (0, 228), "no wheel coins on item landings");
        let mut landings = win.replies.iter().filter(|p| p.starts_with(&[39, 0, 45]));
        let landing = encounter_card::read_landing(landings.next().unwrap());
        assert_eq!(landing.items[0].0, item);
        assert!(landings.next().is_none());
        let retry = engine.finish_shared_win(spin + 1);
        assert!(retry.rewards.is_empty() && retry.win_completed.is_none());
        assert!(!retry.replies.iter().any(|p| p.starts_with(&[39, 0, 45])));
        engine.leave_arena(&mut arena);
    }
}

/// The Bixie Hive through its door, in the engine: the card lists both goals, the workers go
/// free one by one, the captors are visible before the rescue, then reinforcements and
/// Drone Fauzz arrive. Results require both the main goal and using the exit.
#[test]
fn the_bixie_hive_plays_waves_bonus_boss_then_results() {
    let table = Table::load(&content_dir()).unwrap().unwrap();
    let hive = table.entrances.iter().find(|e| e.id == "bixie_hive").unwrap();
    assert_eq!((hive.fight, hive.counts_as), (Some(HIVE_FIGHT), Some(HIVE_BATTLE)));
    let mut engine = shipped_engine();
    assert_eq!(engine.entrance(hive.guid), Some((HIVE_FIGHT, true)));
    engine.set_player_job(BRAWLER, 1);

    // The card: the main goal with no prefix, the bonus in the Bonus category.
    let card = engine
        .handle(&click(hive.guid), 77, hive.at, BRAWLER, 1_000)
        .unwrap();
    assert_eq!(goal_rows(&card.replies[0]), [(MAIN_TEXT, 0), (BONUS_TEXT, 4)]);
    assert_eq!(engine.take_pending_battle(hive.at), Some(HIVE_FIGHT));
    let zone = (engine.begin(HIVE_FIGHT, at(hive.at), BRAWLER).unwrap().zoning).unwrap();
    assert_eq!((zone.name.as_str(), zone.zone_id), ("sg_bixie_hive", 1203));
    let ready = engine.on_zone_ready(BRAWLER, 2_000).unwrap();
    assert!(ready.facts.contains(&FightFact::Entered { fight: HIVE_BATTLE }));
    let fight = engine.fight_run().expect("the hive runs its fight").definition().clone();
    let (queen, queen_at) = actor(&fight, "speaker");
    let (fauzz, _) = actor(&fight, "boss");
    // Guards, both Bixie Tunnels, the Queen and workers; not Drone Fauzz, a wave or a tunnel's brood.
    let standing = spawned(&ready.replies);
    let starts = fight.roster.iter().filter(|slot| slot.start).count();
    assert_eq!(standing.len(), starts, "{standing:?}");
    assert!(standing.contains(&queen) && !standing.contains(&fauzz));
    let speaker = ready.replies.iter().filter_map(|r| osfr_tools::startup_world::parse_add_npc(r).ok())
        .find(|body| body.actor_id == queen).unwrap();
    assert_eq!(speaker.model_id, 217, "crowned Queen, not a mage");
    let tunnels = (0..fight.roster.len()).filter(|&i| fight.roster[i].kind == "bixie_tunnel");
    assert!(tunnels.map(|i| fight.guid(Some(i))).all(|t| standing.contains(&t)), "the tunnels stand");
    // Goals (2): the main one with no counter (a total of 1), the bonus 0/4.
    let rows = objective(&ready.replies, 1);
    assert!(rows.contains(&(MAIN_TEXT, 1)) && rows.contains(&(BONUS_TEXT, 4)), "{rows:?}");
    engine.toggle_god();

    // A74: the workers lie stunned under the stun stars (35/41, effect 2) until helped up.
    let stars = |replies: &[Vec<u8>], worker: u64, op: u8| {
        replies.iter().any(|r| r.starts_with(&[35, 0, op, 0]) && r[4..12] == worker.to_le_bytes())
    };
    // A worker remains visible after the speech; the nearer file of guards
    // comes into view on the fourth approach, before the rescue line.
    let mut arrivals = Vec::new();
    let mut now = 3_000;
    for n in 1..=5_u32 {
        let (worker, spot) = actor(&fight, &format!("captive_{n}"));
        let spawn = ready.replies.iter().find(|r| r.starts_with(&[35, 0, 2, 0])
            && r[4..12] == worker.to_le_bytes()).unwrap();
        let body = osfr_tools::startup_world::parse_add_npc(spawn).unwrap();
        assert_eq!((body.model_id, body.stand_animation_id), (220, 1152));
        assert!(stars(&ready.replies, worker, 41), "worker {n} wears the stun stars");
        now += 1_000;
        let out = engine.handle(&click(worker), 77, spot, BRAWLER, now).unwrap();
        assert!(stars(&out.replies, worker, 42), "worker {n} is helped up: the stars go");
        assert!(out.replies.iter().any(|r| r.starts_with(&[35, 0, 8, 0])
            && r[4..12] == worker.to_le_bytes() && r[12..16] == 1403_i32.to_le_bytes() && r[20] == 0));
        assert!(!said(&out.replies, worker, WORKER_THANKS));
        let freed = |fact: &&FightFact| matches!(fact, FightFact::Freed { guid, .. } if *guid == worker);
        assert_eq!(out.facts.iter().filter(freed).count(), 1);
        let gear: Vec<_> = out.rewards.iter().flat_map(|r| r.items.iter().copied()).collect();
        assert_eq!(gear.len(), usize::from(n == 4), "gear only on the fourth rescue");
        if n == 4 {
            assert!(fight.rewards.bonus_by_job[&BRAWLER].contains(&gear[0].0));
            assert_eq!(gear[0].1, 1);
        }
        // The worker still exists on screen during the get-up animation.
        let retry = engine.handle(&click(worker), 77, spot, BRAWLER, now + 1).unwrap();
        assert_eq!(retry.facts.iter().filter(freed).count(), 0);
        assert!(!stars(&retry.replies, worker, 42));
        assert!(objective(&retry.replies, 2).is_empty() && objective(&retry.replies, 3).is_empty());
        assert!(retry.rewards.is_empty());
        let thanks = engine.tick(spot, BRAWLER, now + 1_100).unwrap();
        assert!(said(&thanks.replies, worker, WORKER_THANKS), "worker {n} thanks");
        assert!(!said(&thanks.replies, queen, 38625), "approach is not the defense trigger");
        let updates = objective(&out.replies, 2);
        if n <= 4 {
            assert!(updates.contains(&(BONUS_TEXT, n as i32)), "{n}/4");
        } else {
            assert!(!updates.iter().any(|(key, _)| *key == BONUS_TEXT));
            let (_, done, total) = engine.fight_run().unwrap().goal("bonus").unwrap();
            assert_eq!((done, total), (4, 4));
            assert!(out.rewards.is_empty());
        }
        let complete = objective(&out.replies, 3).iter().any(|(key, _)| *key == BONUS_TEXT);
        assert_eq!(complete, n == 4, "the bonus's Goal Complete! with the fourth");
        let linger = engine.tick(spot, BRAWLER, now + 3_100).unwrap();
        let removed = |r: &Vec<u8>| r.starts_with(&[35, 0, 3, 0]) && r[6..14] == worker.to_le_bytes();
        let mut heard = 0;
        for event in [&out, &retry, &thanks] {
            heard += usize::from(said(&event.replies, queen, QUEEN_CALL));
            assert!(!event.replies.iter().any(removed), "worker {n} vanished with its line");
            arrivals.extend(spawned(&event.replies));
        }
        heard += usize::from(said(&linger.replies, queen, QUEEN_CALL));
        arrivals.extend(spawned(&linger.replies));
        if n == 5 {
            assert!(linger.replies.iter().any(removed), "worker 5 leaves after its short farewell");
        } else {
            assert!(!linger.replies.iter().any(removed), "worker {n} stays for its farewell");
        }
        assert_eq!(heard, usize::from(n == 4), "only the last approach hears her plea");
        if n == 1 {
            let again = engine.handle(&click(worker), 77, spot, BRAWLER, now + 9_000).unwrap();
            assert!(!again.replies.iter().any(removed));
            assert_eq!(again.facts.iter().filter(freed).count(), 0);
            assert!(again.rewards.is_empty() && !said(&again.replies, worker, WORKER_THANKS));
            now += 18_100;
            assert!(engine.tick(spot, BRAWLER, now).unwrap().replies.iter().any(removed));
        } else {
            now += 3_100;
        }
    }
    assert_eq!(arrivals.len(), 3, "three nearer captors before the rescue");

    // 15/4 (IDA 00B0F680, 00B14350): the third flag and colour 3 put this
    // same localized line on the green HUD. No separate chat copy.
    let queen_lines = |replies: &[Vec<u8>]| -> Vec<i32> {
        replies.iter().map(|r| unframe(r))
            .filter(|p| p.starts_with(&[15, 0, 4, 0]) && p[4..12] == queen.to_le_bytes())
            .map(|p| {
                assert_eq!(p.len(), 43);
                assert_eq!(&p[16..23], &[0, 1, 1, 3, 0, 0, 0]);
                i32::from_le_bytes(p[12..16].try_into().unwrap())
            })
            .collect()
    };
    engine.load_power_ups(&content_dir().join("power_ups.json")).unwrap();
    engine.set_player_guid(77);
    // No intervening tick on the walk from the last worker: the promise is timed from
    // reaching the Queen, not the stale clock at the previous interaction.
    now += 8_000;
    let met = engine.tick(queen_at, BRAWLER, now).unwrap();
    assert_eq!(queen_lines(&met.replies), [QUEEN_LINES[0]]);
    let mut all = met.replies;
    let early = engine.tick(queen_at, BRAWLER, now + 3_999).unwrap();
    // The independent cry is due on this walk; the power-up promise isn't.
    assert_eq!(queen_lines(&early.replies), [QUEEN_CALL]);
    all.extend(early.replies);
    assert_eq!(engine.pickup_count(), 0);
    now += 4_000;
    let promise = engine.tick(queen_at, BRAWLER, now).unwrap();
    assert_eq!(queen_lines(&promise.replies), [QUEEN_LINES[1]]);
    let hearts: Vec<_> = promise.replies.iter()
        .filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| {
            let heart = osfr_tools::startup_world::parse_add_npc(p).unwrap();
            assert!(osfr_tools::encounter::is_pickup_guid(heart.actor_id));
            assert_eq!(heart.model_id, 736);
            let [x, y, z, _] = heart.position;
            (heart.actor_id, [x, y, z])
        })
        .collect();
    assert_eq!(hearts.len(), 2);
    let distance = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[2] - b[2]);
    assert!(hearts.iter().all(|&(_, at)| distance(at, queen_at) < 8.0));
    assert!(distance(hearts[0].1, hearts[1].1) > 3.0);
    all.extend(promise.replies);

    // Walk across one heart while hurt. It heals exactly once, removes that
    // pickup from the client and leaves the other available.
    let (hp, max) = engine.player_health();
    engine.toggle_god();
    engine.receive_arena_damage(hp / 2, now);
    engine.toggle_god();
    let hurt = engine.player_health().0;
    assert!(hurt < hp);
    let (heart, spot) = hearts[0];
    let picked = engine.tick(spot, BRAWLER, now + 1).unwrap();
    assert_eq!(engine.player_health().0, hurt + max * 15 / 100);
    assert!(picked.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0])
        && p[6..14] == heart.to_le_bytes()));
    assert_eq!(engine.pickup_count(), 1);
    engine.tick(spot, BRAWLER, now + 2).unwrap();
    assert_eq!(engine.player_health().0, hurt + max * 15 / 100);

    let (mut kills, mut facts) = (Vec::new(), Vec::new());
    let guards = guards(&fight);
    // A swing at a wave enemy can also fell the bixies standing at the Queen (A74).
    let mut wave_kills = 0;
    for _ in 0..400 {
        if engine.standing_enemies().iter().any(|e| e.0 == fauzz) {
            break;
        }
        now += 700;
        let Some((guid, spot, _)) = (engine.standing_enemies().into_iter())
            .find(|e| !guards.contains(&e.0))
        else {
            let out = engine.tick(queen_at, BRAWLER, now).unwrap();
            all.extend(out.replies);
            facts.extend(out.facts);
            continue;
        };
        let hit = engine.attack(guid, spot, BRAWLER, 0, now).unwrap();
        kills.extend(hit.kills.iter().map(|k| k.kind));
        wave_kills += hit.kills.iter().filter(|k| !guards.contains(&k.guid)).count();
        facts.extend(hit.facts);
        let out = engine.tick(queen_at, BRAWLER, now + 100).unwrap();
        all.extend(hit.replies);
        all.extend(out.replies);
        facts.extend(out.facts);
    }
    // Count both the nearer file of captors and the distant groups, not pickups.
    arrivals.extend(spawned(&all));
    let waves: Vec<_> = arrivals.iter().filter_map(|guid| {
        let i = (0..fight.roster.len()).find(|&i| fight.guid(Some(i)) == *guid)?;
        fight.roster[i].wave.map(|(wave, _)| wave)
    }).collect();
    assert_eq!(waves, [0, 0, 0, 1, 1, 2, 2, 2]);
    assert_eq!(wave_kills, waves.len());
    assert!(!kills.contains(&FAUZZ), "Drone Fauzz is not in a wave");
    let lines = queen_lines(&all);
    assert!(lines.contains(&QUEEN_CALL), "she calls again while the waves are active");
    assert!(lines.iter().copied().filter(|&line| line != QUEEN_CALL).eq(QUEEN_LINES[..4].iter().copied()));
    let party = [fauzz, actor(&fight, "fauzz_guard").0, actor(&fight, "fauzz_mage").0];
    for guid in party {
        let spawn = all.iter().find(|p| p.starts_with(&[35, 0, 2, 0])
            && p[4..12] == guid.to_le_bytes()).expect("Fauzz and escorts must spawn");
        let [x, y, z, _] = osfr_tools::startup_world::parse_add_npc(spawn).unwrap().position;
        assert!(distance([x, y, z], [148., 0., 432.]) < 12.0, "5_U-uAzDuR4 186 s: {x}, {z}");
    }
    let boss_bar = |p: &&Vec<u8>| p.starts_with(&[32, 0, 9, 0]) && p[4..12] == fauzz.to_le_bytes();
    assert!(all.iter().filter(boss_bar).next().is_none(), "the betrayal line precedes the first hit");
    assert!(!facts.iter().any(|f| matches!(f, FightFact::Won { .. })));

    assert!(!facts.iter().any(|f| matches!(f, FightFact::Cleared { .. })));
    check_fauzz_bar(engine.clone(), fauzz, now);
    check_fauzz_slam(engine.clone(), fauzz, queen_at, now);

    // A party that stays beside the Queen instead (YiiSNx4cjZw 202-216 s)
    // must not be left hunting an idle boss 77 m away.
    let mut cries = Vec::new();
    for _ in 0..140 {
        now += 250;
        let out = engine.tick(queen_at, BRAWLER, now).unwrap();
        for line in queen_lines(&out.replies) {
            assert_eq!(line, QUEEN_CALL, "no repeated wave dialogue or betrayal");
            cries.push(now);
        }
    }
    assert!(cries.len() >= 2);
    assert!(cries.windows(2).all(|w| (16_000..=17_000).contains(&(w[1] - w[0]))));
    let standing = engine.standing_enemies();
    for guid in party {
        let (_, spot, _) = standing.iter().find(|e| e.0 == guid).unwrap();
        assert!(distance(*spot, queen_at) < 20.0, "incoming enemy stalled at {spot:?}");
    }

    // Fauzz falls: the main goal is done, the Queen thanks the player, the exit opens.
    let mut end = Vec::new();
    for _ in 0..200 {
        let Some((_, at, _)) = engine.standing_enemies().into_iter().find(|e| e.0 == fauzz) else {
            break;
        };
        now += 700;
        let hit = engine.attack(fauzz, at, BRAWLER, 0, now).unwrap();
        kills.extend(hit.kills.iter().map(|k| k.kind));
        end.extend(hit.replies);
        facts.extend(hit.facts);
        let out = engine.tick(at, BRAWLER, now + 100).unwrap();
        end.extend(out.replies);
        facts.extend(out.facts);
    }
    assert_eq!(kills.iter().filter(|&&kind| kind == FAUZZ).count(), 1);
    assert!(end.iter().filter(boss_bar).map(|p| p[12]).eq([1]), "show once on damage and keep the empty bar");
    assert!(objective(&end, 3).iter().any(|(key, _)| *key == MAIN_TEXT), "Goal Complete!");
    let last_lines = queen_lines(&end);
    assert_eq!(last_lines.last(), Some(&QUEEN_LINES[4]), "the Queen's thanks");
    assert!(last_lines[..last_lines.len() - 1].iter().all(|&line| line == QUEEN_CALL));
    let quiet = engine.clone().tick(queen_at, BRAWLER, now + 18_000).unwrap();
    assert!(queen_lines(&quiet.replies).is_empty(), "no cries after the rescue");
    let door = fight.guid(None);
    assert!(spawned(&end).contains(&door), "the exit door");
    assert_eq!(facts.iter().filter(|f| **f == FightFact::Cleared { fight: fight.id }).count(), 1);
    assert!(!facts.iter().any(|f| matches!(f, FightFact::Won { .. })), "no results yet");
    assert_eq!(engine.run_phase(), Some(EncounterPhase::Fighting));

    check_hive_party_wheels(engine.clone(), &fight, now + 200);

    // The exit: the results card, the win counted as the hive's battle, once.
    now += 1_000;
    assert!(engine.tick(fight.exit_spot(), BRAWLER, now).unwrap().win_completed.is_none());
    let out = engine.handle(&click(door), 77, fight.exit_spot(), BRAWLER, now + 500).unwrap();
    assert!(out.replies.iter().filter(boss_bar).map(|p| p[12]).eq([0]), "dismiss Fauzz at results");
    assert_eq!(out.facts.iter().filter(|f| **f == FightFact::Won { fight: HIVE_BATTLE }).count(), 1);
    assert_eq!(out.win_completed, Some(HIVE_BATTLE));
    assert!(!out.facts.iter().any(|f| matches!(f, FightFact::Cleared { .. })));
    let card = score_rows(&out.replies);
    assert!(!card.contains_key("scoreObjectives"));
    assert!(!card.contains_key("scoreBonusObjectives"));
    assert_eq!(
        card["scoreTotalScore"].2,
        card["scoreEnemiesDefeated"].2 + card["scorePlayerKnockouts"].2
            + card["scoreTimeBonus"].2 + 10_000,
        "both client-displayed goals count once"
    );
    assert_eq!(engine.run_phase(), Some(EncounterPhase::Won));
}

/// A slow party never has a live wave skipped by timeout. Instant clears still
/// give the Queen time to speak; a relog during a lull cannot strand the run.
#[test]
fn hive_wave_gates_survive_a_relog_after_a_fast_clear() {
    let hive = fights().remove(&HIVE_FIGHT).unwrap();
    let mut replay = fight_kit::Replay::start(&hive, 1);
    replay.fact(director::Signal::Reached { place: "queen_approach".into() });
    replay.step(31_000);
    assert_eq!(replay.waves(), ["w1"]);
    assert_eq!(replay.clear("wave:w1"), 3);
    assert!(replay.living("wave:w2").is_empty(), "no defense from hitting guards at range");
    replay.fact(director::Signal::Reached { place: "speaker".into() });
    for (current, count, next, floor) in [
        ("wave:w2", 2, "wave:w3", 6_000), ("wave:w3", 3, "fauzz_party", 1_000),
    ] {
        assert_eq!(replay.clear(current), count);
        assert!(replay.living(next).is_empty(), "no immediate {next}");
        let saved = replay.run.save();
        replay.now += 60_000;
        replay.run = director::Run::restore(&hive, &saved, replay.now).unwrap();
        replay.step(floor - 1);
        assert!(replay.living(next).is_empty());
        replay.step(1);
        assert!(!replay.living(next).is_empty(), "missing {next} on return");
    }
    assert_eq!(replay.living("fauzz_party").len(), 3);

    let mut held = fight_kit::Replay::start(&hive, 1);
    held.fact(director::Signal::Reached { place: "queen_approach".into() });
    held.fact(director::Signal::Reached { place: "speaker".into() });
    assert_eq!(held.waves(), ["w1", "w2"], "distant pair moves at once");
    held.step(30_000);
    assert!(held.living("wave:w3").is_empty());
    assert_eq!(held.clear("wave:w2"), 2);
    held.step(30_000);
    assert!(held.living("fauzz_party").is_empty());
    assert_eq!(held.clear("wave:w3"), 3);
    assert_eq!(held.living("fauzz_party").len(), 3);
}

/// Royal Honey ("Recover some Royal Honey from Fauzz") drops from the hive's own Drone Fauzz, who
/// comes after the waves; the clearing battle's copy (12370's 1237001), met in its only wave,
/// no longer pays it.
#[test]
fn royal_honey_drops_from_the_hives_fauzz_only() {
    let rewards = read(&content_dir().join("field_kill_rewards.json"));
    let drops: Vec<u64> = (rewards["quest_drops"].as_array().unwrap().iter())
        .filter(|row| row["quest_id"] == 3_957_507)
        .map(|row| row["definition_id"].as_u64().unwrap())
        .collect();
    assert_eq!(drops, [u64::from(FAUZZ)]);
    let hive = fights().remove(&HIVE_FIGHT).unwrap();
    let boss = &hive.resolved[&hive.actors["boss"].definition];
    assert_eq!((boss.definition_id, boss.name_id, boss.model_id), (FAUZZ as i32, 38510, 218));
}

/// rc-0137 recheck: the native client drops a 41/114 it cannot read to the last byte, and then
/// Go does nothing (the Bixie Hive's two goal rows were 21 bytes short each). Every open
/// entrance's card and every battle marker's card reads whole and opens the start screen.
#[test]
fn every_start_card_reads_to_its_last_byte() {
    let table = Table::load(&content_dir()).unwrap().unwrap();
    let engine = shipped_engine();
    let file = read(&content_dir().join("field_battles.json"));
    let markers = (file["battles"].as_array().unwrap().iter()).map(|b| {
        let at = &b["spawner"]["position"];
        let at = [0, 1, 2].map(|i| at[i].as_f64().unwrap() as f32);
        (b["spawner"]["guid"].as_u64().unwrap(), at, b["id"].to_string())
    });
    let doors = (table.entrances.iter()).map(|e| (e.guid, e.at, e.id.clone()));
    for (guid, at, name) in doors.chain(markers) {
        let mut engine = engine.clone();
        if engine.entrance(guid).is_some_and(|(_, open)| !open) {
            continue;
        }
        let out = engine.handle(&click(guid), 77, at, BRAWLER, 1_000).unwrap();
        let card = encounter_card::read_card(&out.replies[0]);
        assert!(!card.launch && !card.goals.is_empty(), "{name}");
        assert_eq!(out.replies[0][38], 0, "{name}: a combat offer must not suppress HUD restoration");
    }
}

/// A74: a Bixie Tunnel (`sg_spawner_bixie_01`) sends its Bixie Drones two at a time while a
/// player is at it and at most one of them lives, and destroying it stops them (the line
/// "Attack the hive to stop the bixies from coming out!", wlFOW5TbYSI and YiiSNx4cjZw).
#[test]
fn a_bixie_tunnel_sends_drones_until_it_is_destroyed() {
    let table = Table::load(&content_dir()).unwrap().unwrap();
    let hive = table.entrances.iter().find(|e| e.id == "bixie_hive").unwrap();
    let mut engine = shipped_engine();
    engine.handle(&click(hive.guid), 77, hive.at, BRAWLER, 1_000).unwrap();
    assert_eq!(engine.take_pending_battle(hive.at), Some(HIVE_FIGHT));
    engine.begin(HIVE_FIGHT, at(hive.at), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 2_000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let came_out = |engine: &EncounterEngine, brood: &[u64]| {
        let run = engine.fight_run().unwrap();
        brood.iter().filter(|g| run.life(**g).is_some_and(|l| l != director::Life::Waiting)).count()
    };
    let brood_of = |tag: &str| -> Vec<u64> {
        (0..fight.roster.len())
            .filter(|&i| fight.roster[i].tags.iter().any(|t| t == tag))
            .map(|i| fight.guid(Some(i)))
            .collect()
    };
    let wait = |engine: &mut EncounterEngine, near: [f32; 3], now: &mut u64, steps: u32| {
        for _ in 0..steps {
            *now += 500;
            engine.tick(near, BRAWLER, *now).unwrap();
        }
    };
    // Tunnel 1: standing at it wakes it; two drones come out, no more while two live.
    let (_, near) = actor(&fight, "tunnel_1");
    let brood = brood_of("brood_1");
    assert_eq!(brood.len(), 4, "tunnel 1 holds four drones");
    assert_eq!(came_out(&engine, &brood), 0, "the drones wait inside");
    let mut now = 3_000;
    wait(&mut engine, near, &mut now, 30);
    assert_eq!(came_out(&engine, &brood), 2, "two drones come out");
    wait(&mut engine, near, &mut now, 30);
    assert_eq!(came_out(&engine, &brood), 2, "no more while both live");
    // Fell them: the next pair comes.
    for _ in 0..400 {
        let Some((guid, spot, _)) =
            (engine.standing_enemies().into_iter()).find(|s| brood.contains(&s.0))
        else {
            break;
        };
        now += 700;
        engine.attack(guid, spot, BRAWLER, 0, now).unwrap();
    }
    wait(&mut engine, near, &mut now, 30);
    assert_eq!(came_out(&engine, &brood), 4, "the next pair comes out");
    // Tunnel 2, destroyed as soon as it wakes: whatever came out is all that ever does.
    let (tunnel, near) = actor(&fight, "tunnel_2");
    let brood = brood_of("brood_2");
    wait(&mut engine, near, &mut now, 1);
    for _ in 0..400 {
        if !engine.standing_enemies().iter().any(|s| s.0 == tunnel) {
            break;
        }
        now += 700;
        engine.attack(tunnel, near, BRAWLER, 0, now).unwrap();
    }
    assert!(!engine.standing_enemies().iter().any(|s| s.0 == tunnel), "the tunnel falls");
    let before = came_out(&engine, &brood);
    wait(&mut engine, near, &mut now, 60);
    assert_eq!(came_out(&engine, &brood), before, "a destroyed tunnel sends no more");
    assert!(before < brood.len(), "its last drones never came out");
}

/// A75: Pixie Hunters! as the live battle. Macannis takes no harm; a dancing fairy goes free
/// only once her ring (cultists, a shambler, its Awful Pop Music box) is down; the fourth freed
/// fairy completes the goal.
#[test]
fn pixie_hunters_is_won_by_freeing_the_four_dancing_fairies() {
    const PIXIE_FIGHT: u32 = 14085;
    let table = Table::load(&content_dir()).unwrap().unwrap();
    let starter = table.entrances.iter().find(|e| e.id == "pixie_hunters").unwrap();
    let mut engine = shipped_engine();
    engine.set_player_job(BRAWLER, 3);
    engine.handle(&click(starter.guid), 77, starter.at, BRAWLER, 1_000).unwrap();
    assert_eq!(engine.take_pending_battle(starter.at), Some(PIXIE_FIGHT));
    engine.begin(PIXIE_FIGHT, at(starter.at), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 2_000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let (macannis, by_her) = actor(&fight, "boss");
    let mut now = 3_000;
    for _ in 0..20 {
        now += 700;
        engine.attack(macannis, by_her, BRAWLER, 0, now).unwrap();
    }
    let standing = |engine: &EncounterEngine, guid: u64| engine.standing_enemies().iter().any(|s| s.0 == guid);
    assert!(standing(&engine, macannis), "a straight up fight will not work");
    let shielded = engine.standing_enemies().iter().any(|s| s.0 == macannis && s.2);
    assert!(shielded, "Macannis takes no harm");
    let tagged = |tag: &str| -> Vec<u64> {
        (0..fight.roster.len())
            .filter(|&i| fight.roster[i].tags.iter().any(|t| t == tag))
            .map(|i| fight.guid(Some(i)))
            .collect()
    };
    for k in 1..=4 {
        let (fairy, spot) = actor(&fight, &format!("fairy_{k}"));
        let life = |engine: &EncounterEngine| engine.fight_run().unwrap().life(fairy);
        engine.handle(&click(fairy), 77, spot, BRAWLER, now).unwrap();
        assert_eq!(life(&engine), Some(director::Life::Alive), "fairy {k} dances while her ring stands");
        // Her ring's cultists come as wave k, after the ring before it is broken.
        let ring = tagged(&format!("wave:w{k}"));
        for _ in 0..80 {
            now += 500;
            engine.tick(spot, BRAWLER, now).unwrap();
        }
        for _ in 0..600 {
            let Some((guid, at, _)) =
                (engine.standing_enemies().into_iter()).find(|s| ring.contains(&s.0))
            else {
                break;
            };
            now += 700;
            engine.attack(guid, at, BRAWLER, 0, now).unwrap();
        }
        assert!(ring.iter().all(|&g| !standing(&engine, g)), "ring {k} falls");
        now += 500;
        engine.handle(&click(fairy), 77, spot, BRAWLER, now).unwrap();
        assert_eq!(life(&engine), Some(director::Life::Gone), "fairy {k} goes free");
    }
    let goal = engine.fight_run().unwrap().goal("fairies").map(|g| (g.1, g.2));
    assert_eq!(goal, Some((4, 4)), "all four fairies free");
    // Beaten, she says so and leaves, and the run does not bring her back.
    for _ in 0..40 {
        now += 500;
        engine.tick(by_her, BRAWLER, now).unwrap();
    }
    assert!(!standing(&engine, macannis), "beaten, Macannis leaves");
    assert_eq!(engine.fight_run().unwrap().life(macannis), Some(director::Life::Gone));
}

/// A75: Robgoblin Camp! The foragers hold their spots until a camper is struck; then they all
/// run to help (the wiki's tip), which the fight script does by turning their stance to chase.
#[test]
fn a_struck_camper_calls_the_foragers() {
    const CAMP_FIGHT: u32 = 14054;
    let table = Table::load(&content_dir()).unwrap().unwrap();
    let starter = table.entrances.iter().find(|e| e.id == "robgoblin_camp").unwrap();
    let mut engine = shipped_engine();
    engine.set_player_job(BRAWLER, 1);
    engine.handle(&click(starter.guid), 77, starter.at, BRAWLER, 1_000).unwrap();
    assert_eq!(engine.take_pending_battle(starter.at), Some(CAMP_FIGHT));
    engine.begin(CAMP_FIGHT, at(starter.at), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 2_000).unwrap();
    engine.toggle_god();
    let fight = engine.fight_run().unwrap().definition().clone();
    let foragers: Vec<u64> = (0..fight.roster.len())
        .filter(|&i| fight.roster[i].tags.iter().any(|t| t == "foragers"))
        .map(|i| fight.guid(Some(i)))
        .collect();
    let (camper, by_camper) = actor(&fight, "camper_1");
    let spots = |engine: &EncounterEngine| -> Vec<(u64, [f32; 3])> {
        (engine.standing_enemies().into_iter())
            .filter(|s| foragers.contains(&s.0))
            .map(|s| (s.0, s.1))
            .collect()
    };
    // The first band arrives and holds, though the player stands at the camp.
    let mut now = 3_000;
    for _ in 0..10 {
        now += 500;
        engine.tick(by_camper, BRAWLER, now).unwrap();
    }
    let before = spots(&engine);
    assert!(!before.is_empty(), "foragers are out");
    for _ in 0..10 {
        now += 500;
        engine.tick(by_camper, BRAWLER, now).unwrap();
    }
    assert_eq!(spots(&engine), before, "they hold while no camper is struck");
    // A camper is struck: the foragers come running.
    now += 500;
    engine.attack(camper, by_camper, BRAWLER, 0, now).unwrap();
    for _ in 0..10 {
        now += 500;
        engine.tick(by_camper, BRAWLER, now).unwrap();
    }
    let dist = |p: [f32; 3]| ((p[0] - by_camper[0]).powi(2) + (p[2] - by_camper[2]).powi(2)).sqrt();
    for (guid, was) in &before {
        let now_at = spots(&engine).into_iter().find(|s| s.0 == *guid).map(|s| s.1).unwrap();
        assert!(dist(now_at) < dist(*was) - 1.0, "forager {guid:#x} runs to help");
    }
}

/// A melee pack should take separate places around a stationary player.
#[test]
fn chasers_surround_the_player_instead_of_stacking() {
    let mut engine = shipped_engine();
    engine.set_player_job(BRAWLER, 20);
    let me = engine.begin(14011, at([0.; 3]), BRAWLER).unwrap().zoning.unwrap().position;
    engine.on_zone_ready(BRAWLER, 2_000).unwrap();
    engine.toggle_god();
    let flat = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[2] - b[2]);
    let mut now = 2_000;
    let mut most = 0;
    for _ in 0..120 {
        now += 500;
        engine.tick(me, BRAWLER, now).unwrap();
        let near: Vec<[f32; 3]> = (engine.standing_enemies().into_iter())
            .map(|s| s.1)
            .filter(|p| flat(*p, me) <= 3.0)
            .collect();
        most = most.max(near.len());
        if near.len() < 2 {
            continue;
        }
        // Once the crowd has had a few seconds to take its places, no two share a body.
        if now >= 40_000 {
            for (i, a) in near.iter().enumerate() {
                for b in &near[i + 1..] {
                    assert!(flat(*a, *b) >= 1.4, "two enemies {} m apart at {now} ms", flat(*a, *b));
                }
            }
        }
    }
    assert!(most >= 2, "several enemies reached the player (most {most})");
}

#[test]
fn pixie_hunters_surround_face_and_attack_on_independent_cooldowns() {
    let dir = content_dir();
    let mut e = EncounterEngine::load(&dir, None).unwrap();
    e.load_behaviours(&dir.join("behaviours.json")).unwrap();
    e.load_field_battles(&dir.join("field_battles.json")).unwrap();
    e.set_player_job(BRAWLER, 1);
    let start = e.begin(12311, at([-888., -33.5, -376.]), BRAWLER).unwrap();
    let me = start.zoning.unwrap().position;
    e.on_zone_ready(BRAWLER, 0).unwrap();
    let ids = [100001231101_u64, 100001231102, 100001231103];
    let mut poses = [None; 3];
    let mut counts = [0; 3];
    let mut last = [None; 3];
    for tick in 1..=240 {
        let now = tick * 100;
        let out = e.tick(me, BRAWLER, now).unwrap();
        let mut swung = Vec::new();
        let mut hit = Vec::new();
        for p in &out.replies {
            if let Some((guid, at, face)) = melee_pose::pose(p)
                && let Some(i) = ids.iter().position(|&g| g == guid) { poses[i] = Some((at, face)); }
            if p.starts_with(&[35,0,8,0]) && p[12..16] == 1001_i32.to_le_bytes() {
                swung.push(u64::from_le_bytes(p[4..12].try_into().unwrap()));
            }
            if p.starts_with(&[32,0,7,0]) {
                let guid = u64::from_le_bytes(p[4..12].try_into().unwrap());
                if let Some(i) = ids.iter().position(|&g| g == guid) {
                    assert!(u32::from_le_bytes(p[28..32].try_into().unwrap()) > 0);
                    counts[i] += 1;
                    hit.push(guid);
                    assert!(last[i].is_none_or(|previous| now - previous >= 2300), "cultist {guid} bypassed its cooldown");
                    last[i] = Some(now);
                }
            }
        }
        assert_eq!(swung, hit, "the body that swings deals the damage");
    }
    assert!(counts.iter().all(|&n| n >= 2), "starved cultist: {counts:?}");
    let positions = poses.map(|pose| {
        let (at, face) = pose.unwrap();
        melee_pose::assert_facing(at, face, me);
        at
    });
    melee_pose::assert_surround(positions, me);
}
