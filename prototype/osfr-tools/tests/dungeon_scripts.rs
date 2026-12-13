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
#[path = "support/fight_kit.rs"]
mod fight_kit;
#[path = "common/field_battle_fixture.rs"]
mod field_battle_fixture;
#[path = "support/encounter_card.rs"]
mod encounter_card;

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
const QUEEN_LINES: [i32; 6] = [38625, 421146, 14787, 38626, 38627, 38629];
/// Drone Fauzz in the hive: his own kind, the one Royal Honey's drop follows.
const FAUZZ: u32 = 1_300_319;

fn read(path: &std::path::Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn fights() -> BTreeMap<u32, Fight> {
    let loaded = director::load_dir(&content_dir()).unwrap_or_else(|e| panic!("{e}"));
    loaded.into_iter().map(|f| (f.id, f)).collect()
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

/// The 45/<sub> rows of a batch: (key, value).
fn objective(replies: &[Vec<u8>], sub: u8) -> Vec<(i32, i32)> {
    let int = |r: &[u8], at: usize| i32::from_le_bytes(r[at..at + 4].try_into().unwrap());
    (replies.iter().map(|r| unframe(r)))
        .filter(|r| r.len() >= 11 && r.starts_with(&[45, 0, sub]))
        .map(|r| (int(r, 3), int(r, 7)))
        .collect()
}

#[test]
fn every_dungeon_record_runs_its_fight_or_says_why() {
    let fights = fights();
    let table = Table::load(&content_dir()).unwrap().unwrap();
    let (mut mapped, mut fallback, mut bonus) = (Vec::new(), Vec::new(), Vec::new());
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
        assert!(note.contains("Goals map onto fights/"), "{id}: {note}");
        let fight_id = goals[0]["fight_id"].as_u64().unwrap() as u32;
        let fight = (fights.get(&fight_id)).unwrap_or_else(|| panic!("{id}: no fight {fight_id}"));
        assert!(fight.is_enabled(), "{id}: fight {fight_id} is switched off");
        // The record's entrance runs that fight.
        let door = (table.entrances.iter().find(|e| e.id == id))
            .unwrap_or_else(|| panic!("{id} has no entrance"));
        assert_eq!(door.fight, Some(fight_id), "{id}");
        // The main goal comes first, shows from the start and is the fight's last step: the
        // boss when there is one.
        let main = &fight.objectives[0];
        assert_eq!((main.id.as_str(), main.bonus), ("main", false), "{id}");
        assert!(main.text_id > 0, "{id}: the main goal shows a row");
        assert_eq!(fight.objectives.iter().filter(|o| !o.bonus).count(), 1, "{id}");
        if fight.actors.contains_key("boss") {
            assert_eq!(main.target.actor.as_deref(), Some("boss"), "{id}");
            assert!(fight.actors["boss"].dormant, "{id}: the boss waits for the waves");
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
            let size = row.count.unwrap_or(authored as u32);
            assert_eq!(goal["count"].as_u64(), Some(u64::from(size)), "{id} {name}");
            if row.bonus {
                bonus.push(id.clone());
            }
        }
        mapped.push(id);
    }
    // Every guide either runs its fight (each checked above) or says why it runs nothing; no
    // totals to keep in step (L1197 mapped thirteen more doors).
    assert!(!mapped.is_empty(), "guides run their fights: {fallback:?}");
    assert_eq!(bonus, ["bixie_hive"], "the one bonus goal the evidence places");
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
fn hooligan_archer_fires_at_range_and_a_sidestep_avoids_the_shot() {
    let mut engine = shipped_engine();
    engine.set_player_guid(77);
    engine.set_player_job(BRAWLER, 13);
    engine.begin(14043, at([0.; 3]), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 0).unwrap();
    let (archer, [x, y, z]) = actor(engine.fight_run().unwrap().definition(), "g2");
    for dodge in [false, true] {
        let mut fight = engine.clone();
        let mut fired = None;
        let mut trail = false;
        let mut hit = false;
        for now in (100..=3000).step_by(100) {
            let sidestep = if dodge && fired.is_some() { 4.0 } else { 0.0 };
            let target = [x + sidestep, y, z + 9.0];
            for p in fight.tick(target, BRAWLER, now).unwrap().replies {
                if p.len() < 12 || p[4..12] != archer.to_le_bytes() {
                    continue;
                }
                if p.starts_with(&[35, 0, 8, 0]) && p[12..16] == 1101_i32.to_le_bytes() {
                    fired = Some(now);
                }
                if p.starts_with(&[35, 0, 16, 0]) && p[20..24] == 15501_i32.to_le_bytes() {
                    trail = true;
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
        assert!(fired.is_some() && trail, "expected a bow attack and arrow effect");
        assert_eq!(hit, !dodge, "hit only at the aimed point");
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

/// The Bixie Hive through its door, in the engine: the card lists both goals, the workers go
/// free one by one, the Queen's arrival brings three waves, Drone Fauzz only after them, and
/// the results only when the main goal is done and the player takes the exit.
#[test]
fn the_bixie_hive_plays_waves_bonus_boss_then_results() {
    let table = Table::load(&content_dir()).unwrap().unwrap();
    let hive = table.entrances.iter().find(|e| e.id == "bixie_hive").unwrap();
    assert_eq!((hive.fight, hive.counts_as), (Some(HIVE_FIGHT), Some(HIVE_BATTLE)));
    let mut engine = shipped_engine();
    assert_eq!(engine.entrance(hive.guid), Some((HIVE_FIGHT, true)));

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
    // Everything the file stands from the start (the guards, both Bixie Tunnels, the Queen and
    // four workers); not Drone Fauzz, a wave or a tunnel's brood.
    let standing = spawned(&ready.replies);
    let starts = fight.roster.iter().filter(|slot| slot.start).count();
    assert_eq!(standing.len(), starts, "{standing:?}");
    assert!(standing.contains(&queen) && !standing.contains(&fauzz));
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
    // One rescue: lying down, rise in place, say thanks, then disappear.
    let mut now = 3_000;
    for n in 1..=4_u32 {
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
        let thanks = engine.tick(spot, BRAWLER, now + 1_100).unwrap();
        assert!(said(&thanks.replies, worker, WORKER_THANKS), "worker {n} thanks");
        assert!(objective(&out.replies, 2).contains(&(BONUS_TEXT, n as i32)), "{n}/4");
        let complete = objective(&out.replies, 3).iter().any(|(key, _)| *key == BONUS_TEXT);
        assert_eq!(complete, n == 4, "the bonus's Goal Complete! with the fourth");
        let gone = engine.tick(spot, BRAWLER, now + 3_100).unwrap();
        assert!(
            gone.replies
                .iter()
                .any(|r| r.starts_with(&[35, 0, 3, 0]) && r[6..14] == worker.to_le_bytes()),
            "worker {n} has run off"
        );
        now += 3_100;
    }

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
    // No intervening tick on the walk from worker 4: the promise is timed from
    // reaching the Queen, not the stale clock at the previous interaction.
    now += 12_000;
    let met = engine.tick(queen_at, BRAWLER, now).unwrap();
    assert_eq!(queen_lines(&met.replies), [QUEEN_LINES[0]]);
    let mut all = met.replies;
    let early = engine.tick(queen_at, BRAWLER, now + 3_999).unwrap();
    assert!(queen_lines(&early.replies).is_empty());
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
    // Count the wave actors, not pickups. Fauzz and both escorts first
    // appear after all three incoming groups have fallen.
    let arrivals = spawned(&all);
    let waves: Vec<_> = arrivals.iter().filter_map(|guid| {
        let i = (0..fight.roster.len()).find(|&i| fight.guid(Some(i)) == *guid)?;
        fight.roster[i].wave.map(|(wave, _)| wave)
    }).collect();
    assert_eq!(waves, [0, 0, 0, 1, 1, 2, 2, 2]);
    assert_eq!(wave_kills, waves.len());
    assert!(!kills.contains(&FAUZZ), "Drone Fauzz is not in a wave");
    assert_eq!(queen_lines(&all), &QUEEN_LINES[..5]);
    let party = [fauzz, actor(&fight, "fauzz_guard").0, actor(&fight, "fauzz_mage").0];
    for guid in party {
        let spawn = all.iter().find(|p| p.starts_with(&[35, 0, 2, 0])
            && p[4..12] == guid.to_le_bytes()).expect("Fauzz and escorts must spawn");
        let [x, y, z, _] = osfr_tools::startup_world::parse_add_npc(spawn).unwrap().position;
        assert!(distance([x, y, z], [148., 0., 432.]) < 12.0, "5_U-uAzDuR4 186 s: {x}, {z}");
    }
    assert!(
        all.iter().any(|r| r.starts_with(&[32, 0, 9, 0]) && r[4..12] == fauzz.to_le_bytes()),
        "his boss bar"
    );
    assert!(!facts.iter().any(|f| matches!(f, FightFact::Won { .. })));

    // A party that stays beside the Queen instead (YiiSNx4cjZw 202-216 s)
    // must not be left hunting an idle boss 77 m away.
    for _ in 0..72 {
        now += 250;
        let out = engine.tick(queen_at, BRAWLER, now).unwrap();
        assert!(queen_lines(&out.replies).is_empty(), "no repeated call");
    }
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
    assert!(objective(&end, 3).iter().any(|(key, _)| *key == MAIN_TEXT), "Goal Complete!");
    assert_eq!(queen_lines(&end), [QUEEN_LINES[5]], "the Queen's thanks");
    let door = fight.guid(None);
    assert!(spawned(&end).contains(&door), "the exit door");
    assert!(!facts.iter().any(|f| matches!(f, FightFact::Won { .. })), "no results yet");
    assert_eq!(engine.run_phase(), Some(EncounterPhase::Fighting));

    // The exit: the results card, the win counted as the hive's battle, once.
    now += 1_000;
    let out = engine.tick(fight.exit_spot(), BRAWLER, now).unwrap();
    assert_eq!(out.facts.iter().filter(|f| **f == FightFact::Won { fight: HIVE_BATTLE }).count(), 1);
    assert_eq!(out.win_completed, Some(HIVE_BATTLE));
    let card = score_rows(&out.replies);
    assert_eq!((card["scoreObjectives"].0, card["scoreObjectives"].1), (1, 1));
    assert_eq!((card["scoreBonusObjectives"].0, card["scoreBonusObjectives"].1), (1, 1));
    assert_eq!(engine.run_phase(), Some(EncounterPhase::Won));
}

/// A slow party never has a live wave skipped by timeout. Instant clears still
/// give the Queen time to speak; a relog during a lull cannot strand the run.
#[test]
fn hive_wave_gates_survive_a_relog_after_a_fast_clear() {
    let hive = fights().remove(&HIVE_FIGHT).unwrap();
    let mut replay = fight_kit::Replay::start(&hive, 1);
    replay.fact(director::Signal::Reached { place: "speaker".into() });
    replay.step(31_000);
    assert_eq!(replay.waves(), ["w1"]);
    assert_eq!(replay.clear("wave:w1"), 3);
    for (current, count, next) in [("wave:w2", 2, "wave:w3"), ("wave:w3", 3, "fauzz_party")] {
        assert_eq!(replay.clear(current), count);
        assert!(replay.living(next).is_empty(), "no immediate {next}");
        let saved = replay.run.save();
        replay.now += 60_000;
        replay.run = director::Run::restore(&hive, &saved, replay.now).unwrap();
        replay.step(4_000);
        assert!(replay.living(next).is_empty(), "no overlap with the Queen's line");
        replay.step(6_000);
        assert!(!replay.living(next).is_empty(), "missing {next} on return");
    }
    assert_eq!(replay.living("fauzz_party").len(), 3);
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

/// A77 (owner 11-30): graveyard and hooligan enemies "clip into each other in perfect sequence
/// so they attack effectively as one body". In Cursed Graveyard's waves every chaser takes its own
/// place around a player who stands still, at least `spacing` (1.6 m) from the others.
#[test]
fn chasers_surround_the_player_instead_of_stacking() {
    const GRAVEYARD: u32 = 14018;
    let table = Table::load(&content_dir()).unwrap().unwrap();
    let door = table.entrances.iter().find(|e| e.id == "cursed_graveyard").unwrap();
    let mut engine = shipped_engine();
    engine.set_player_job(BRAWLER, 1);
    engine.handle(&click(door.guid), 77, door.at, BRAWLER, 1_000).unwrap();
    assert_eq!(engine.take_pending_battle(door.at), Some(GRAVEYARD));
    engine.begin(GRAVEYARD, at(door.at), BRAWLER).unwrap();
    engine.on_zone_ready(BRAWLER, 2_000).unwrap();
    engine.toggle_god();
    let me = engine.fight_run().unwrap().definition().place.arrive;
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
