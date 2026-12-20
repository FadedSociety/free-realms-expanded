//! Exercise actual damage and status outcomes, not just trait unlock counts.
#[path = "common/kit_fixture.rs"]
mod kit_fixture;
use kit_fixture::{Fixture, dealt, energy, hits};
use osfr_tools::encounter::{EncounterOutcome, GroupHeal, kits::WeaponFacts};
use serde_json::{Value, json};

const HERE: [f32; 3] = [0.0; 3];

fn configure(f: &Fixture, profile: &str, id: &str, change: impl FnOnce(&mut Value)) {
    f.patch("weapon_kits.json", |data| {
        let rows = data["traits"][profile].as_array_mut().unwrap();
        change(rows.iter_mut().find(|r| r["id"] == id).unwrap());
    });
}

// The nearer middle actor never swings. Its neighbours both hit the same player.
fn attackers() -> Fixture {
    let f = Fixture::new(100_000, 100, false);
    f.patch("field_enemies.json", |data| {
        for enemy in data["enemies"].as_array_mut().unwrap() {
            enemy["attacks_in_overworld"] = json!(enemy["guid"] != 101);
        }
    });
    f
}

#[test]
fn each_landed_hit_counters_its_attacker_before_the_first_cast() {
    let f = attackers();
    let mut e = f.load(32, 20);
    e.set_player_guid(8);
    let out = e.tick(HERE, 32, 1000).unwrap();
    let packets = hits(&out);
    let sources: Vec<_> = packets.iter().filter(|h| h.1 == 8 && h.2 > 0).map(|h| h.0).collect();
    assert_eq!(sources, [100, 102]);
    let counters: Vec<_> = packets.iter().filter(|h| h.0 == 8 && h.2 > 0).map(|h| h.1).collect();
    assert_eq!(counters, sources);
    assert!(hits(&e.tick(HERE, 32, 1100).unwrap()).is_empty(), "no replay on the next tick");
    let mut locked = f.load(32, 19);
    assert!(dealt(&locked.tick(HERE, 32, 1000).unwrap()).is_empty());
}

#[test]
fn damage_reduction_dodge_and_freezes_follow_the_current_job_without_a_cast() {
    let f = attackers();
    configure(&f, "35", "reflexes", |t| t["passive"]["dodge"] = json!(100));
    configure(&f, "12", "ice_armor", |t| t["chance"] = json!(1.0));
    let mut e = f.load(12, 15);
    assert!(e.field_participant(8, HERE, true).mitigation < 1.0);
    e.tick(HERE, 12, 1000).unwrap();
    for guid in [100, 102] {
        assert!(e.has_status(guid, "freeze", 1001));
    }
    assert!(!e.has_status(101, "freeze", 1001));
    e.set_player_job(35, 15);
    let full = e.player_health().0;
    assert_eq!(e.field_participant(8, HERE, true).mitigation, 1.0);
    e.tick(HERE, 35, 5000).unwrap();
    assert_eq!(e.player_health().0, full, "guaranteed dodge");
    e.set_player_job(35, 14);
    let before = e.player_health().0;
    e.tick(HERE, 35, 9000).unwrap();
    assert!(e.player_health().0 < before, "no dodge below the unlock");
}

#[test]
fn a_multi_target_cast_bruises_each_surviving_victim() {
    let f = Fixture::new(100_000, 0, false);
    let mut e = f.load(43, 5);
    let out = e.cast_slot(1, 101, HERE, 43, 1000).unwrap();
    assert_eq!(dealt(&out).len(), 3);
    for guid in 100..103 {
        assert!(e.has_status(guid, "crit_vulnerable", 1001));
    }
}

#[test]
fn precision_keeps_its_fraction_until_marksmanship_has_doubled_the_arrow() {
    let f = Fixture::new(100_000, 0, false);
    let bow = WeaponFacts { item_id: 75029, power: 5, ..Default::default() };
    // Force only the roll. The shipped passives, weapon ladder and hit packets
    // should give the two numbers shown together at TjpDl22Lwpk 137.3 s.
    for (chance, expected) in [(0, 2490), (100, 4981)] {
        configure(&f, "35", "precision", |t| t["passive"]["crit"] = json!(chance));
        let mut e = f.load(35, 16);
        e.equip_weapon(35, bow.clone());
        let out = e.cast_slot(0, 101, HERE, 35, 1000).unwrap();
        assert_eq!(hits(&out)[0], (1, 101, expected));
    }
    // Below level 10 only the ordinary 1.5 multiplier applies.
    let mut e = f.load(35, 9);
    let out = e.cast_slot(0, 101, HERE, 35, 1000).unwrap();
    assert_eq!(dealt(&out), [1343; 3]); // 853 × 1.05 × 1.5
}

#[test]
fn each_critical_hit_grants_energy_after_the_cast_cost() {
    let f = Fixture::new(100_000, 0, false);
    configure(&f, "2", "ultimate_power", |t| {
        t["passive"] = json!({"crit": 100});
        t["energy"] = json!(7);
    });
    let mut e = f.load(2, 5);
    let out = e.cast_slot(1, 101, HERE, 2, 1000).unwrap();
    assert_eq!(dealt(&out).len(), 3);
    assert_eq!(energy(&out), Some(21));
}

#[test]
fn combat_medicine_accumulates_without_displacing_triage() {
    let f = Fixture::new(100_000, 0, false);
    configure(&f, "11", "combat_medicine", |t| {
        t["passive"] = json!({"crit": 100});
        t["heal_pct"] = json!(3);
    });
    let mut e = f.load(11, 5);
    let out = e.cast_slot(1, 101, HERE, 11, 1000).unwrap();
    assert_eq!(dealt(&out).len(), 3);
    let group = out.group_heal.unwrap();
    assert_eq!(group.percent, 9);
    assert!(group.reaches([10.0, 0.0, 0.0]));
    assert!(!group.reaches([20.0, 0.0, 0.0]), "the mixed heal retains Triage's radius");
}

#[test]
fn combat_medicine_limits_basic_and_helper_crits_to_the_configured_radius() {
    let f = Fixture::new(100_000, 0, false);
    configure(&f, "11", "combat_medicine", |t| {
        t["passive"] = json!({"crit": 100});
        t["heal_pct"] = json!(3);
    });
    f.patch("weapon_kits.json", |data| {
        data["rider_defaults"]["group_radius"] = json!(4.0);
        let summon = &mut data["abilities"]["nurse"]["summon"];
        summon["every_ms"] = json!(1000);
        summon["count"] = json!(2);
    });
    let mut medic = f.load(11, 5);
    medic.set_player_guid(8);
    medic.equip_weapon(11, WeaponFacts { item_id: 75064, ..Default::default() });
    let origin = [2.0, 0.0, 2.0];
    let in_range = [6.0, 4.0, 2.0];
    let outside = [6.0, 0.0, 3.0];
    let basic = medic.cast_slot(0, 101, origin, 11, 1000).unwrap().group_heal.unwrap();
    assert_eq!(basic.percent, 3);
    assert!(basic.reaches(in_range));
    assert!(!basic.reaches(outside));
    assert!(GroupHeal::percent(10, (100, 1000)).reaches(outside), "hearts are not local");

    let mut field = medic.take_shared_fields().unwrap();
    assert!(medic.cast_slot(1, 8, origin, 11, 2000).unwrap().group_heal.is_none());
    let tick = medic.shared_effects(&mut field, 8, 3000).unwrap();
    let heal = tick.group_heal.unwrap();
    assert_eq!(heal.kill, (8, 3000));
    assert_eq!(heal.percent, 6, "both helpers contribute to one group heal");
    assert!(heal.reaches(in_range));
    assert!(!heal.reaches(outside));
    assert!(medic.shared_effects(&mut field, 8, 3100).unwrap().group_heal.is_none());
}

#[test]
fn arcane_flare_counts_opponents_inside_the_radius_per_crit() {
    let f = Fixture::new(100_000, 0, false);
    configure(&f, "12", "arcane_flare", |t| {
        t["passive"] = json!({"crit": 100});
        t["energy_radius"] = json!(2.1);
        t["energy"] = json!(2);
    });
    let mut e = f.load(12, 20);
    let out = e.cast_slot(1, 101, HERE, 12, 1000).unwrap();
    let count = dealt(&out).len() as i32;
    assert!(count > 1);
    assert_eq!(energy(&out), Some(2 * count), "only the centre enemy is within 2.1 m");
}

#[test]
fn a_non_driver_reacts_to_its_shared_field_hit_only_once() {
    let f = attackers();
    let mut driver = f.load(11, 1);
    let mut victim = f.load(32, 20);
    let mut field = driver.take_shared_fields().unwrap();
    victim.take_shared_fields().unwrap();
    let players = [victim.field_participant(8, HERE, true)];
    let (_, damage) = driver.shared_motion(&mut field, &players, 1000, 100).unwrap();
    assert_eq!(damage.len(), 2);
    assert!(damage.iter().all(|&(target, amount)| target == 8 && amount > 0));
    let before = field.health(100).unwrap();
    driver.shared_effects(&mut field, 7, 1100).unwrap();
    assert_eq!(field.health(100), Some(before));
    let counter = victim.shared_effects(&mut field, 8, 1100).unwrap();
    assert_eq!(hits(&counter).iter().map(|h| (h.0, h.1)).collect::<Vec<_>>(), [(8, 100), (8, 102)]);
    let after = field.health(100).unwrap();
    assert!(after < before);
    victim.shared_effects(&mut field, 8, 1200).unwrap();
    assert_eq!(field.health(100), Some(after));
}

#[test]
fn attack_down_reduces_only_the_afflicted_enemy_hit() {
    let f = attackers();
    let mut e = f.load(11, 1);
    assert!(e.apply_status(100, "attack_down", 1000, 1000, &mut EncounterOutcome::default()));
    let out = e.tick(HERE, 11, 1000).unwrap();
    let packets = hits(&out);
    let amount = |guid| packets.iter().find(|hit| hit.0 == guid).unwrap().2;
    assert!(amount(100) > 0 && amount(100) < amount(102));
}
