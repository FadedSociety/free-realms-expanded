//! T010: each combat job starts with its client-derived weapon and can defeat
//! a cave enemy through the ordinary action-bar packet.
//!
//! The test content is the preserved private opening package. Its profile
//! starter lists predate the Ninja, Warrior and Wizard weapons, so this also
//! covers the reconstructed (R) fallback to the canonical basic-attack row.
use osfr_tools::{
    abilities::equipped_weapon_matches,
    account_store::AccountRole,
    character_store::CharacterState,
    chat,
    encounter::EncounterPhase,
    gameplay::{Gameplay, GameplayState},
    inventory::Inventory,
};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[path = "common/job_playtest.rs"]
mod job_playtest;

static SERIAL: AtomicU64 = AtomicU64::new(0);

const COMBAT_JOBS: [(i32, i32, i32); 6] = [
    (2, 75091, 6),
    (11, 4622, 27),
    (12, 4914, 10),
    (32, 29963, 17),
    (35, 4266, 18),
    (43, 75030, 71),
];

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../lab/references/opening-anvil-placement-v1/content");
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "t010-combat-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        for entry in fs::read_dir(source).unwrap() {
            let source = entry.unwrap().path();
            if source.is_file() {
                fs::copy(&source, path.join(source.file_name().unwrap())).unwrap();
            }
        }
        // The private campaign carries the first three jobs only. Use the
        // shipped canonical roster to exercise all six without changing the
        // pinned package on disk.
        fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content/opening-abilities.json"),
            path.join("opening-abilities.json"),
        )
        .unwrap();
        job_playtest::install_starter_weapon_definitions(&path);
        job_playtest::install_starter_outfits(&path);
        patch_encounter(&path);
        Self(path)
    }

    fn content(&self) -> &Path {
        &self.0
    }
}

/// One harmless 300 HP target makes each test about the job's weapon and
/// action-bar path, not four separate dungeon objectives.
fn patch_encounter(path: &Path) {
    let encounter_path = path.join("encounters.json");
    let mut encounters: Value =
        serde_json::from_slice(&fs::read(&encounter_path).unwrap()).unwrap();
    let cave = encounters["dungeons"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|dungeon| dungeon["id"] == 411)
        .expect("opening cave 411 exists");
    cave["enemies"].as_array_mut().unwrap().truncate(1);
    cave["enemies"][0]["max_health"] = serde_json::json!(300);
    cave["enemies"][0]["damage"] = serde_json::json!(0);
    fs::write(encounter_path, serde_json::to_vec(&encounters).unwrap()).unwrap();
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn command(family: u16, sub: u16, fields: &[i32]) -> Vec<u8> {
    [
        family.to_le_bytes().to_vec(),
        sub.to_le_bytes().to_vec(),
        fields
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect(),
    ]
    .concat()
}

fn basic(target: u64) -> Vec<u8> {
    [command(36, 10, &[1, 0, 0]), target.to_le_bytes().to_vec()].concat()
}

fn hit(out: &osfr_tools::gameplay::Outcome) -> bool {
    out.replies.iter().any(|packet| {
        packet.starts_with(&[32, 0, 7, 0])
            && packet.get(4..12) == Some(1_u64.to_le_bytes().as_slice())
    })
}

fn fresh_game(fixture: &Fixture, job: i32) -> (Gameplay, CharacterState, GameplayState) {
    let base = Gameplay::load(fixture.content(), None).unwrap();
    let mut seed = base.state();
    let profiles = seed.profiles.as_mut().unwrap();
    profiles.unlocked.extend([2, 11, 12, 32, 35, 43, job]);
    profiles.active = 1;
    for equipment in &mut seed.inventory.equipment {
        if equipment.profile_id == job && equipment.slot == 7 {
            equipment.item_id = 0;
        }
    }
    let location = CharacterState {
        guid: 1,
        zone_id: 0,
        position: [0.0; 3],
        rotation: [0.0; 3],
    };
    let mut game = Gameplay::load(fixture.content(), Some(seed.clone())).unwrap();
    game.set_dev_tools(true);
    game.set_role(AccountRole::Admin);
    let out = game
        .handle_in_world(&command(26, 13, &[job]), &location, 100)
        .unwrap();
    assert!(
        out.replies
            .iter()
            .any(|packet| packet.starts_with(&[38, 0, 21, 0])),
        "job {job} activation"
    );
    (game, location, seed)
}

fn equipped_weapon(fixture: &Fixture, game: &Gameplay, job: i32, class: i32) -> i32 {
    let state = game.state().inventory;
    let equipped = state
        .equipment
        .iter()
        .find(|entry| entry.profile_id == job && entry.slot == 7)
        .expect("the job has a weapon slot");
    assert_ne!(equipped.item_id, 0, "job {job} has a starter weapon");
    let item = state
        .items
        .iter()
        .find(|item| item.id == equipped.item_id)
        .expect("equipped weapon instance exists");
    let definition = item.definition_id;
    let inventory = Inventory::load(fixture.content(), Some(state)).unwrap();
    assert!(
        equipped_weapon_matches(&inventory, job, Some(class)),
        "job {job} starter weapon passes the live cast gate"
    );
    definition
}

fn start_cave(game: &mut Gameplay, location: &CharacterState) -> ([f32; 3], u64, u32) {
    let out = game
        .handle_in_world(&chat::local_request("realm battle 411"), location, 200)
        .unwrap();
    assert!(!out.replies.is_empty(), "opening cave 411 exists");
    let active = game
        .state()
        .encounter
        .and_then(|encounter| encounter.active)
        .expect("the cave encounter starts");
    let enemy = active.enemies.first().expect("the cave has an enemy");
    (enemy.position, enemy.guid, enemy.health)
}

fn kill_with_basic(
    game: &mut Gameplay,
    location: &CharacterState,
    target: u64,
    starting_health: u32,
) {
    for attempt in 0..16 {
        let out = game
            .handle_in_world(&basic(target), location, 1_000 + attempt * 700)
            .unwrap();
        if attempt == 0 {
            assert!(hit(&out), "the basic attack produces a player hit");
        }
        let encounter = game.state().encounter.unwrap();
        let enemy = encounter
            .active
            .as_ref()
            .unwrap()
            .enemies
            .iter()
            .find(|enemy| enemy.guid == target)
            .unwrap();
        assert!(
            enemy.health < starting_health,
            "job basic attack dealt damage"
        );
        if encounter.active.as_ref().unwrap().phase == EncounterPhase::Won {
            assert_eq!(enemy.health, 0);
            return;
        }
    }
    panic!("job basic attack did not defeat the cave enemy");
}

fn job_kills_cave_enemy(job: i32, weapon: i32, class: i32) {
    let fixture = Fixture::new();
    let (mut game, mut location, _) = fresh_game(&fixture, job);
    assert_eq!(
        equipped_weapon(&fixture, &game, job, class),
        weapon,
        "job {job} starter weapon"
    );
    let (position, target, health) = start_cave(&mut game, &location);
    location.zone_id = 411;
    location.position = position;
    game.initialize_world(&location, 300).unwrap();
    kill_with_basic(&mut game, &location, target, health);
}

macro_rules! starter_test {
    ($name:ident, $job:expr, $weapon:expr, $class:expr) => {
        #[test]
        fn $name() {
            job_kills_cave_enemy($job, $weapon, $class);
        }
    };
}

starter_test!(ninja_starter_weapon_kills_cave_enemy, 2, 75091, 6);
starter_test!(medic_starter_weapon_kills_cave_enemy, 11, 4622, 27);
starter_test!(wizard_starter_weapon_kills_cave_enemy, 12, 4914, 10);
starter_test!(warrior_starter_weapon_kills_cave_enemy, 32, 29963, 17);
starter_test!(archer_starter_weapon_kills_cave_enemy, 35, 4266, 18);
starter_test!(brawler_starter_weapon_kills_cave_enemy, 43, 75030, 71);

#[test]
fn shipped_rows_name_each_jobs_starter_weapon() {
    let rows: Value =
        serde_json::from_str(include_str!("../data/content/opening-abilities.json")).unwrap();
    for (job, weapon, class) in COMBAT_JOBS {
        let row = rows["basics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["profile_id"] == job)
            .unwrap_or_else(|| panic!("profile {job} basic row"));
        assert_eq!(row["weapon_definition_id"], weapon, "profile {job}");
        assert_eq!(row["weapon_class"], class, "profile {job}");
    }
}

#[test]
fn clothed_warrior_without_a_weapon_gets_the_starter_cudgel() {
    let fixture = Fixture::new();
    let (mut game, location, _) = fresh_game(&fixture, 32);
    game.handle_in_world(&command(42, 2, &[7, 32]), &location, 200)
        .unwrap();
    let given = game
        .handle_in_world(&chat::local_request("realm give 46644"), &location, 300)
        .unwrap();
    assert!(!given.replies.is_empty());
    let helmet = game
        .state()
        .inventory
        .items
        .iter()
        .find(|item| item.definition_id == 46644)
        .expect("the Warrior chest was granted")
        .id;
    game.handle_in_world(&command(42, 3, &[helmet, 32, 1]), &location, 400)
        .unwrap();
    assert!(
        game.state()
            .inventory
            .equipment
            .iter()
            .any(|entry| entry.profile_id == 32 && entry.slot == 1 && entry.item_id != 0),
        "the fixture save carries a Warrior clothing slot"
    );
    game.handle_in_world(&command(26, 13, &[32]), &location, 500)
        .unwrap();
    assert_eq!(equipped_weapon(&fixture, &game, 32, 17), 29963);
}

/// T421: through the real 36/10 bar 1 request, every available skill casts on
/// its row from its own unlock level, and rows 4-7 (no client button,
/// ScriptsBase.lua:5215) are refused without a state change.
#[test]
fn each_job_row_casts_its_skill_from_its_unlock_level() {
    let jobs: Value =
        serde_json::from_str(include_str!("../data/content/job_abilities.json")).unwrap();
    let fixture = Fixture::new();
    for (job, _, _) in COMBAT_JOBS {
        let (mut game, mut location, _) = fresh_game(&fixture, job);
        let (position, target, _) = start_cave(&mut game, &location);
        location.zone_id = 411;
        location.position = position;
        game.initialize_world(&location, 300).unwrap();
        let cast =
            |row: i32| [command(36, 10, &[1, row, 0]), target.to_le_bytes().to_vec()].concat();
        let skills = &jobs["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["profile_id"] == job)
            .unwrap()["slots"];
        for skill in skills.as_array().unwrap() {
            let row = skill["slot"].as_i64().unwrap() as i32;
            let what = format!("job {job}, skill {}, row {row}", skill["definition_id"]);
            assert!(
                (1..=3).contains(&row),
                "{what}: the client has three job buttons"
            );
            if skill["unavailable"] == true {
                continue;
            }
            let mut leveled = game.clone();
            let level = format!("realm level {}", skill["min_level"]);
            leveled
                .handle_in_world(&chat::local_request(&level), &location, 400)
                .unwrap();
            let out = leveled
                .handle_in_world(&cast(row), &location, 1_000)
                .unwrap();
            assert!(
                !out.replies.iter().any(|p| p.starts_with(&[36, 0, 1, 0])),
                "{what}: refused"
            );
            assert!(
                out.replies.iter().any(|p| p.starts_with(&[35, 0, 8, 0])),
                "{what}: no cast"
            );
            // 35/16 carries the cast skill's composite effect after two GUIDs
            // (encounter.rs `composite_effect`), so a row-mate cannot pass.
            if let Some(effect) = skill["effect_id"].as_i64().filter(|id| *id > 0) {
                assert!(
                    out.replies.iter().any(|p| p.starts_with(&[35, 0, 16, 0])
                        && p[20..24] == (effect as i32).to_le_bytes()),
                    "{what}: another skill fired"
                );
            }
        }
        game.handle_in_world(&chat::local_request("realm level 20"), &location, 400)
            .unwrap();
        for row in 4..=7 {
            let before = game.state();
            let out = game.handle_in_world(&cast(row), &location, 1_000).unwrap();
            assert!(
                out.replies.iter().any(|p| p.starts_with(&[36, 0, 1, 0])),
                "job {job}, row {row} has no button"
            );
            assert_eq!(game.state(), before, "job {job}, row {row} changed state");
        }
    }
}

#[test]
fn unequipped_basic_is_refused_without_combat_change() {
    let fixture = Fixture::new();
    let (mut game, mut location, _) = fresh_game(&fixture, 2);
    let (position, target, _) = start_cave(&mut game, &location);
    location.zone_id = 411;
    location.position = position;
    game.initialize_world(&location, 300).unwrap();
    game.handle_in_world(&command(42, 2, &[7, 2]), &location, 400)
        .unwrap();
    let before = game.state();
    let out = game
        .handle_in_world(&basic(target), &location, 1_000)
        .unwrap();
    assert!(!hit(&out), "unarmed attack produces no player hit");
    assert_eq!(
        game.state(),
        before,
        "a refused attack mutates no combat state"
    );
}

/// P2 combat-kits: the same campaign with the shipped weapon kits installed, and an enemy
/// that survives a super.
fn kit_fixture() -> Fixture {
    let fixture = Fixture::new();
    for name in ["weapon_kits.json", "status_effects.json"] {
        fs::copy(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content").join(name),
            fixture.content().join(name),
        )
        .unwrap();
    }
    let path = fixture.content().join("encounters.json");
    let mut encounters: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for dungeon in encounters["dungeons"].as_array_mut().unwrap() {
        if dungeon["id"] == 411 {
            dungeon["enemies"][0]["max_health"] = serde_json::json!(100_000);
        }
    }
    fs::write(path, serde_json::to_vec(&encounters).unwrap()).unwrap();
    fixture
}

fn slot_press(slot: i32, target: u64) -> Vec<u8> {
    [command(36, 10, &[1, slot, 0]), target.to_le_bytes().to_vec()].concat()
}

fn enemy_health(game: &Gameplay, target: u64) -> u32 {
    let encounter = game.state().encounter.unwrap();
    let active = encounter.active.as_ref().unwrap();
    active.enemies.iter().find(|enemy| enemy.guid == target).unwrap().health
}

/// L1212 (KNOWN-BUGS A42, owner 2026-11-14: "clicking enemies or using 1 and 2 ... doesn't work
/// at all"): the client aims its basic at itself, the player's own guid. A realm's characters are
/// 7, 8 and so on, and the kit path took only guid 1 as the caster, so every other character's
/// basic was dropped in instance fights (the lab's characters are all guid 1). Guid 8's
/// self-aimed basic lands, and its hit names guid 8.
#[test]
fn a_character_that_is_not_guid_1_lands_its_self_aimed_basic() {
    let fixture = kit_fixture();
    let (mut game, mut location, _) = fresh_game(&fixture, 43);
    location.guid = 8;
    let (position, target, health) = start_cave(&mut game, &location);
    location.zone_id = 411;
    location.position = position;
    game.initialize_world(&location, 300).unwrap();

    let out = game.handle_in_world(&slot_press(0, 8), &location, 1_000).unwrap();
    assert!(enemy_health(&game, target) < health, "guid 8's self-aimed basic dealt damage");
    let names_eight = |packet: &Vec<u8>| {
        packet.starts_with(&[32, 0, 7, 0]) && packet.get(4..12) == Some(8_u64.to_le_bytes().as_slice())
    };
    assert!(out.replies.iter().any(names_eight), "the hit names guid 8, not 1");
}

#[test]
fn druid_four_native_buttons_work_in_battle_with_the_starter_wand() {
    let fixture = kit_fixture();
    for file in ["profiles.json", "item-table.json", "item-table-supplement.json", "job_xp_curve.json"] {
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release").join(file),
            fixture.content().join(file)).unwrap();
    }
    let (mut game, mut who, _) = fresh_game(&fixture, 13);
    assert_eq!(equipped_weapon(&fixture, &game, 13, 10), 912_012);
    let (position, target, _) = start_cave(&mut game, &who);
    who.zone_id = 411;
    who.position = position;
    game.initialize_world(&who, 300).unwrap();
    let claws = game.handle_in_world(&slot_press(0, target), &who, 1000).unwrap();
    assert_eq!(job_playtest::hits_from(&claws.replies, who.guid).len(), 2);
    let tornado = game.handle_in_world(&slot_press(1, target), &who, 2000).unwrap();
    assert!(hit(&tornado));
    let before = enemy_health(&game, target);
    let fire = game.handle_in_world(&slot_press(2, who.guid), &who, 3000).unwrap();
    assert!(fire.replies.iter().any(|p| p.starts_with(&[35, 0, 41, 0])));
    assert_eq!(enemy_health(&game, target), before);
    let bear = game.handle_in_world(&slot_press(3, who.guid), &who, 3100).unwrap();
    assert!(bear.replies.iter().any(|p| p.starts_with(&[35, 0, 2, 0])
        && osfr_tools::encounter::EncounterEngine::is_bear_guid(u64::from_le_bytes(p[4..12].try_into().unwrap()))));
    game.tick(&who, 4000).unwrap();
    assert!(enemy_health(&game, target) < before, "first Fairy Fire pulse");
}

/// The real entry path: 36/10 bar 1 slot 0 and slot 1 through `Gameplay`, each job holding its
/// starter weapon. Slot 0 is the kit's basic on the Power 1 ladder, slot 1 its super for the
/// whole energy bar, and a second super is refused with the client's "not enough energy" (285).
#[test]
fn weapon_kits_cast_the_basic_and_the_super_for_each_job() {
    // (job, basic, super per hit, hits of the super) at Power 1, from the wiki ladder.
    let expected = [
        (2, 254, 889, 1),   // 75091: Lightning Strike, 1000 Storms (piece_034)
        (11, 279, 889, 1),  // Incision, Triage
        (12, 279, 1143, 1), // Zap, Lightning Blast
        (32, 279, 506, 3),  // Sweeping Slash, Spinning Attack 3 x (4732 at Power 5)
        (35, 279, 506, 3),  // Barrage, Volley 3 x
        (43, 254, 889, 1),  // Glancing Blow, Leg Sweep
    ];
    for (job, basic, super_hit, super_hits) in expected {
        let fixture = kit_fixture();
        let (mut game, mut location, _) = fresh_game(&fixture, job);
        let (position, target, health) = start_cave(&mut game, &location);
        location.zone_id = 411;
        location.position = position;
        game.initialize_world(&location, 300).unwrap();

        let out = game.handle_in_world(&slot_press(0, target), &location, 1_000).unwrap();
        assert!(hit(&out), "job {job}: the basic lands");
        let after_basic = enemy_health(&game, target);
        let lost = health - after_basic;
        assert!(lost == basic || lost == basic * 3 / 2, "job {job}: the basic took {lost}, not {basic}");

        let out = game.handle_in_world(&slot_press(1, target), &location, 2_000).unwrap();
        let energy = out
            .replies
            .iter()
            .rev()
            .find(|packet| packet.starts_with(&[38, 0, 13, 0]))
            .map(|packet| i32::from_le_bytes(packet[4..8].try_into().unwrap()));
        assert_eq!(energy, Some(0), "job {job}: the super costs the whole bar");
        let lost = after_basic - enemy_health(&game, target);
        let (low, high) = (super_hit * super_hits, super_hit * 3 / 2 * super_hits);
        assert!((low..=high).contains(&lost), "job {job}: the super took {lost}, not {low} to {high}");

        let before = enemy_health(&game, target);
        let out = game.handle_in_world(&slot_press(1, target), &location, 3_500).unwrap();
        let refused = out
            .replies
            .iter()
            .find(|packet| packet.starts_with(&[36, 0, 1, 0]))
            .map(|packet| i32::from_le_bytes(packet[4..8].try_into().unwrap()));
        assert_eq!(refused, Some(285), "job {job}: no energy for a second super");
        assert_eq!(enemy_health(&game, target), before, "job {job}: a refused cast does nothing");
    }
}
