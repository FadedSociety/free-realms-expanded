//! T398: the shipped starter field enemies stay inside the reconstructed (R)
//! final-era budget. Bounds only (The owner: tunable over locked); the numbers come
//! from `data/content/field_enemies.json` (each row) and `combat_scale.json`
//! (player health, tier factors, enemy scales).
//!
//! (R) Budget: at its own level, a lone starter enemy needs over 90 s to knock
//! out an idle player of the weakest job (Wizard, health x0.85), and a whole
//! starter camp, every member swinging at once, over 30 s. A camp is a spawn
//! group, or the ungrouped spawns of one quest (they appear together).
//! Starter means a legacy camp at level 5 or less. The Southern Wilds use
//! rank scaling and are exercised in shared combat below. Health and hits
//! come from the engine: the player's max health after `set_player_job`, and each hit
//! from its 32/7 `attack_processed` (client reader `0x00a2a910`, damage dword
//! at +28, `common/job_playtest.rs`).

use std::collections::{BTreeMap, BTreeSet};

#[path = "common/field_enemy_fixture.rs"]
mod field_enemy_fixture;
#[path = "common/job_playtest.rs"]
mod job_playtest;

use field_enemy_fixture::{Fixture, content_dir, content_path};
use osfr_tools::encounter::{EncounterEngine, Rank, scale};
use serde_json::Value;

const WIZARD: i32 = 12;
const STARTER_MAX_LEVEL: u32 = 5;
const LONE_FLOOR_S: f32 = 90.0;
const CAMP_FLOOR_S: f32 = 30.0;

// The two mage yards are a single spray objective. These are the only groups
// using the Southern Wilds budget instead of the legacy starter floors.
const WILDS: [(&str, u32, usize, u32, Rank); 8] = [
    ("eastern_bixie_soldiers", 944711, 9, 1, Rank::Minion),
    ("eastern_bixie_hive_mages", 944712, 3, 2, Rank::Minion),
    ("eastern_bixie_vat_mages", 944712, 2, 2, Rank::Minion),
    ("western_bixie_pikemen", 944713, 4, 3, Rank::Normal),
    ("western_bixie_lieutenant", 944714, 1, 3, Rank::Elite),
    ("greenwood_bandit_patrolmen", 944715, 11, 4, Rank::Minion),
    ("hidden_thugawug_guardian", 944718, 1, 5, Rank::Minion),
    ("hidden_thugawug_saboteur", 930043, 1, 5, Rank::Elite),
];

/// The owner's enemy hit multiplier (`combat_scale.json`, rc-0137: x1.5): a starter knocks a
/// player out that much sooner, so the final-era floors above are divided by it.
fn damage_multiplier() -> f32 {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/content/combat_scale.json");
    let scale: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    scale["enemy_damage_multiplier"].as_f64().unwrap_or(1.0) as f32
}

/// The legacy camps don't aggro by distance. Give them proximity aggro on
/// a private copy and expose every quest gate without changing hit damage.
fn loaded(field: &Value) -> (Fixture, osfr_tools::encounter::EncounterEngine) {
    let fixture = Fixture::copied();
    let mut aggressive = field.clone();
    for row in aggressive["enemies"].as_array_mut().unwrap() {
        row.as_object_mut().unwrap().remove("attacks_in_overworld");
    }
    std::fs::write(fixture.field_path(), aggressive.to_string()).unwrap();
    let mut engine = fixture.load();
    let quests: BTreeSet<u32> = field["enemies"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|row| row["quest_ids"].as_array().into_iter().flatten())
        .map(|id| id.as_u64().unwrap() as u32)
        .collect();
    engine.set_active_quests(&quests);
    (fixture, engine)
}

/// The weakest level-matched player's max health and the damage per second
/// `row` deals it, both read from a fresh engine over the shipped file.
fn measure(field: &Value, row: &Value, level: u32) -> (u32, f32) {
    let guid = row["guid"].as_u64().unwrap();
    let (_fixture, mut engine) = loaded(field);
    engine.set_player_job(WIZARD, level);
    engine.on_zone_ready(WIZARD, 0).unwrap();
    let at: Vec<f32> = row["position"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as f32)
        .collect();
    let out = engine.tick([at[0], at[1], at[2]], WIZARD, 100).unwrap();
    let hits = job_playtest::hits_from(&out.replies, guid);
    assert!(
        hits.len() == 1 && hits[0] > 0,
        "{guid} must swing once at a player in reach: {hits:?}"
    );
    let attack_ms = engine.behaviour(guid).unwrap().attack_ms;
    let dps = hits[0] as f32 * 1000.0 / attack_ms as f32;
    (engine.player_health().1, dps)
}

#[test]
fn starter_enemies_and_camps_stay_inside_the_final_era_budget() {
    let field: Value = serde_json::from_slice(&std::fs::read(content_path()).unwrap()).unwrap();
    let mut camp_of: BTreeMap<u64, String> = field["spawn_groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| {
            let id = group["id"].as_str().unwrap().to_owned();
            group["members"]
                .as_array()
                .unwrap()
                .iter()
                .map(move |m| (m.as_u64().unwrap(), id.clone()))
        })
        .collect();
    // camp -> (lowest member level, summed damage per second)
    let mut camps: BTreeMap<String, (u32, f32)> = BTreeMap::new();
    let mut starters = 0;
    let (_fixture, levels) = loaded(&field);
    for row in field["enemies"].as_array().unwrap() {
        let guid = row["guid"].as_u64().unwrap();
        let level = levels.field_level(guid).unwrap();
        if level > STARTER_MAX_LEVEL
            || WILDS.iter().any(|&(group, kind, ..)| {
                camp_of.get(&guid).is_some_and(|id| id == group) && row["definition_id"] == kind
            })
        {
            continue;
        }
        starters += 1;
        let (health, dps) = measure(&field, row, level);
        if !camp_of.contains_key(&guid)
            && row["quest_ids"].as_array().is_some_and(|q| !q.is_empty())
        {
            camp_of.insert(guid, format!("quest {}", row["quest_ids"]));
        }
        let lone = health as f32 / dps;
        assert!(
            lone > LONE_FLOOR_S / damage_multiplier(),
            "{guid} (level {level}) knocks out a level-{level} Wizard ({health} HP) in {lone:.0} s"
        );
        if let Some(camp) = camp_of.get(&guid) {
            let entry = camps.entry(camp.clone()).or_insert((level, 0.0));
            entry.0 = entry.0.min(level);
            entry.1 += dps;
        }
    }
    assert!(starters >= 14, "the starter rows were found: {starters}");
    assert!(camps.len() >= 5, "the starter camps were found: {camps:?}");
    for (camp, (level, dps)) in camps {
        let mut engine = Fixture::shipped().load();
        engine.set_player_job(WIZARD, level);
        let seconds = engine.player_health().1 as f32 / dps;
        assert!(
            seconds > CAMP_FLOOR_S / damage_multiplier(),
            "{camp}: all members together knock out a level-{level} Wizard in {seconds:.0} s"
        );
    }
}

#[test]
fn southern_wilds_fight_in_the_shared_field_and_credit_their_own_kinds() {
    let root = content_dir();
    let field: Value = serde_json::from_slice(&std::fs::read(content_path()).unwrap()).unwrap();
    let mut engine = EncounterEngine::load(&root, None).unwrap();
    engine.load_field_enemies(&content_path()).unwrap();
    engine.load_field_camps(&root).unwrap();
    // The production skirmish policy converts ordinary field actors to private
    // battle starters. A fixture without this step cannot prove a shared kill.
    engine
        .load_field_battles(&root.join("field_battles.json"))
        .unwrap();
    let groups = field["spawn_groups"].as_array().unwrap();
    let attacks: Value = serde_json::from_slice(&std::fs::read(root.join("attacks.json")).unwrap()).unwrap();
    let cast_ms = attacks["attacks"]["bixie_mage_cast"]["windup_ms"].as_u64().unwrap();
    // The quest-gated Gloam Lord also spawns in the Wilds. Only the starter
    // camps below use this budget; JSON order does not identify a camp.
    let enemies = field["enemies"].as_array().unwrap();
    for group in groups {
        let id = group["id"].as_str().unwrap();
        let Some(&(_, _, count, level, _)) = WILDS.iter().find(|&&(name, ..)| name == id) else {
            for guid in group["members"].as_array().unwrap() {
                let row = enemies.iter().find(|e| e["guid"] == *guid).unwrap();
                assert!(
                    row["attacks_in_overworld"] == false
                        || row["quest_ids"].as_array().is_some_and(|ids| !ids.is_empty())
                        || row["level"].as_u64().unwrap() > u64::from(STARTER_MAX_LEVEL),
                    "unbudgeted open starter camp: {id}"
                );
            }
            continue;
        };
        let members = group["members"].as_array().unwrap();
        assert_eq!(members.len(), count, "{id}");
        for member in members {
            let guid = member.as_u64().unwrap();
            assert_eq!(engine.field_level(guid), Some(level), "{id} {guid}");
        }
    }
    let medic = 11;
    engine.set_player_job(medic, 20);
    engine.on_zone_ready(medic, 0).unwrap();
    let mut shared = engine.take_shared_fields().unwrap();
    let mut now = 10_000;
    let mut west_road = BTreeSet::new();
    for (id, kind, _, level, rank) in WILDS {
        let group = groups.iter().find(|g| g["id"] == id).unwrap();
        let tier = scale::tier_of_level(level as u8);
        for member in group["members"].as_array().unwrap() {
            let guid = member.as_u64().unwrap();
            let home = shared.position(guid).unwrap();
            assert_eq!(shared.health(guid), Some(scale::enemy_health(rank, tier, 1)), "{id}");
            match id {
                "eastern_bixie_hive_mages" => assert!(home[0] < -1503.0),
                "eastern_bixie_vat_mages" => assert!(home[0] > -1451.0),
                "western_bixie_lieutenant" => assert!(home[0] > -1422.0 && home[2] > 90.0),
                _ => {}
            }
            // A mage can hit across the yard, whereas a polearm or bite must close.
            let mut at = home;
            at[2] += if kind == 944712 { 6.0 } else { 2.0 };
            let mut player = engine.field_participant(101, at, true);
            player.known_npcs = Some(BTreeSet::from([guid]));
            let players = [player];
            let (mut out, _) = engine.shared_motion(&mut shared, &players, now, 100).unwrap();
            if kind == 944712 {
                // A mage starts its cast at range; the stationary target takes
                // the hit on contact, not on the first frame of the animation.
                assert!(job_playtest::hits_from(&out.replies, guid).is_empty());
                now += cast_ms;
                (out, _) = engine.shared_motion(&mut shared, &players, now, cast_ms).unwrap();
            }
            let hits = job_playtest::hits_from(&out.replies, guid);
            let normal = scale::enemy_hit(rank, tier);
            assert!(
                hits == [normal] || (kind == 944711 && hits == [scale::special_hit(normal)]),
                "{id}: expected a tier-{tier} field hit from {guid}, got {hits:?}"
            );

            // Give Incision enough swings for the shipped health multiplier, without crits.
            let swings = scale::enemy_health(rank, tier, 1).div_ceil(scale::ability_damage("basic_plain", 5));
            let kill = (0..swings).find_map(|_| {
                now += 2_000;
                let mut out = engine.shared_attack(&mut shared, 101, guid, home, medic, now).unwrap();
                assert!(out.kills.len() <= 1, "Incision hit more than one enemy");
                out.kills.pop()
            }).unwrap_or_else(|| panic!("{guid} must fall without entering a battle"));
            assert_eq!((kill.guid, kill.kind, kill.rank, kill.fight), (guid, kind, rank, None));
            assert!(kill.tags.iter().any(|tag| tag == "southern_wilds"));
            if matches!(kind, 944715 | 944718 | 930043) {
                assert!(kill.tags.iter().any(|tag| tag == "thugawug"));
                // The west road and bend, not the elevated hideout or the scout's outlier.
                if (home[0] + 1790.0).hypot(home[2] + 710.0) <= 60.0
                    && (-40.0..-30.0).contains(&home[1])
                {
                    west_road.insert((home[0].round() as i32, home[2].round() as i32));
                }
            } else {
                assert!(kill.tags.iter().any(|tag| tag == "bixie"));
            }
            assert!(shared.respawn_at(guid).is_some());
        }
    }
    assert!(west_road.len() >= 8, "Thugawhomp must not require a respawn");
    // The old Queensfields population still opens skirmishes, not shared combat.
    let old = 131000102007;
    let home = shared.position(old).unwrap();
    let hp = shared.health(old).unwrap();
    let out = engine.shared_attack(&mut shared, 101, old, home, medic, now + 2_000).unwrap();
    assert!(out.kills.is_empty());
    assert_eq!(shared.health(old), Some(hp));
}
