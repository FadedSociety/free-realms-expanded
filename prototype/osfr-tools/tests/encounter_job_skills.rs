use osfr_tools::{
    character_store::CharacterState,
    encounter::{EncounterEngine, EncounterPhase, FightFact, kits::WeaponFacts},
    opening_abilities::{JobAbility, OpeningAbilities},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

#[path = "common/combat_scale.rs"]
mod combat_scale;
#[path = "common/kit_fixture.rs"]
mod kit_fixture;

static SERIAL: AtomicU64 = AtomicU64::new(0);

#[test]
fn unbuffed_critical_damage_keeps_existing_integer_rounding() {
    // Crits are 3 % (the captured stat block), so the sample is ten times the old one.
    let f = Fixture::new(100000, 0);
    let basic = combat_scale::basic(11); // odd, so a crit must round down
    let mut e = f.load(11, 1);
    let mut critical = false;
    for t in (0..448000).step_by(700) {
        let damage = hit_damages(&e.attack(100, [0.0; 3], 11, 0, t).unwrap())[0];
        if damage > basic {
            assert_eq!(damage, basic * 3 / 2, "x1.5 rounds down");
            critical = true;
        }
    }
    assert!(critical);
}
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    fn new(health: u32, damage: u32) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "w101-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let mut template = vec![0; 334];
        template[..4].copy_from_slice(&[35, 0, 2, 0]);
        template[133..137].copy_from_slice(&100_i32.to_le_bytes());
        template[224] = 1;
        fs::write(dir.join("npc.bin"), &template).unwrap();
        let zone = json!({"zone_id":0,"name":"SyntheticWorld","sky":"","geometry_id":214,"position":[0,0,0],"rotation":[0,0,0],"tutorial":false});
        let mut cave = zone.clone();
        cave["zone_id"] = json!(411);
        cave["name"] = json!("SyntheticCave");
        // The cave enemy's 25 is the old 50 under the owner's x2 enemy health (rc-0137).
        let content = json!({"schema_version":1,"template_file":"npc.bin","template_sha256":format!("{:x}",Sha256::digest(template)),"world":zone,"world_enemies":[],"dungeons":[{"id":411,"title_id":12,"description_id":13,"objective_id":14,"zone":cave,"guide":null,"enemies":[{"guid":200,"definition_id":401,"model_id":3,"name_id":100,"name":"Synthetic cave enemy","texture_alias":"","position":[0,0,0],"max_health":25,"damage":1,"boss":false}],"reward_coins":0,"reward_items":[]}]});
        fs::write(
            dir.join("encounters.json"),
            serde_json::to_vec(&content).unwrap(),
        )
        .unwrap();
        let enemies:Vec<_>=(100..103).map(|guid| json!({"guid":guid,"definition_id":400,"model_id":3,"name_id":100,"name":"Synthetic enemy","texture_alias":"","position":[2.0,0.0,(guid-100) as f32],"max_health":health,"damage":damage,"boss":false,"respawn_seconds":3600,"aggro_range":10})).collect();
        fs::write(
            dir.join("field_enemies.json"),
            serde_json::to_vec(&json!({"schema_version":1,"enemies":enemies})).unwrap(),
        )
        .unwrap();
        Self(dir)
    }
    fn load(&self, profile: i32, level: u32) -> EncounterEngine {
        let mut e = EncounterEngine::load(&self.0, None).unwrap();
        e.load_field_enemies(&self.0.join("field_enemies.json"))
            .unwrap();
        e.set_player_job(profile, level);
        e
    }
}
fn skill(effects: Value, damage: f32, heal: u32) -> JobAbility {
    serde_json::from_value(json!({"slot":1,"definition_id":62000,"name_id":1,"icon_id":1,"min_level":1,"cooldown_ms":5000,"damage_multiplier":damage,"heal":heal,"effects":effects})).unwrap()
}
fn hit_damages(out: &osfr_tools::encounter::EncounterOutcome) -> Vec<u32> {
    out.replies
        .iter()
        .filter(|p| p.starts_with(&[32, 0, 7, 0]))
        .map(|p| u32::from_le_bytes(p[28..32].try_into().unwrap()))
        .collect()
}
fn hits_from(out: &osfr_tools::encounter::EncounterOutcome, attacker: u64) -> Vec<u32> {
    out.replies
        .iter()
        .filter(|p| {
            p.starts_with(&[32, 0, 7, 0]) && p.get(4..12) == Some(attacker.to_le_bytes().as_slice())
        })
        .map(|p| u32::from_le_bytes(p[28..32].try_into().unwrap()))
        .collect()
}
fn timed_effect(effects: Value) -> JobAbility {
    serde_json::from_value(json!({"slot":1,"definition_id":62001,"name_id":1,"icon_id":1,"min_level":1,"cooldown_ms":0,"damage_multiplier":0.0,"heal":0,"effects":effects})).unwrap()
}
/// T789 regression: `job_ability` used to read the primary target's definition *after*
/// `strike_damage`, so the killing blow of a run (which sets the phase to Won) resolved no
/// enemy and reported no target. A targeted `use_ability` goal could never tick on that cast.
#[test]
fn a_lethal_cast_that_wins_the_run_still_reports_its_target_kind() {
    let f = Fixture::new(10_000, 100);
    let mut e = f.load(11, 1);
    let home = CharacterState {
        guid: 1,
        zone_id: 0,
        position: [9.0, 2.0, 3.0],
        rotation: [0.0; 3],
    };
    e.begin(411, home, 11).unwrap();
    e.on_zone_ready(11, 0).unwrap();
    // The fixture's cave holds one 50-health enemy (definition 401) at the origin; a x10
    // ability kills it, so this cast is the run's winning blow.
    let lethal = skill(json!([]), 10.0, 0);
    let out = e.job_ability(&lethal, 200, [0.0; 3], 11, 700).unwrap();
    assert_eq!(
        e.run_phase(),
        Some(EncounterPhase::Won),
        "the only enemy died, so the run is won"
    );
    assert_eq!(
        out.abilities_used,
        vec![(lethal.definition_id, Some(401))],
        "the winning cast still reports the primary target's enemy definition"
    );
    assert!(matches!(out.facts.first(), Some(FightFact::Used { on_kind: Some(401), .. })));
    assert!(out.facts.iter().any(|fact| matches!(fact, FightFact::Won { .. })));
}

#[test]
fn warrior_weapon_skills_credit_one_primary_even_for_three_hits_or_a_taunt() {
    let f = kit_fixture::Fixture::new(50_000, 0, false);
    f.patch("field_enemies.json", |doc| {
        doc["enemies"][0]["definition_id"] = json!(401);
    });
    let player = 77_u64;
    let click = [&[26, 0, 8, 0][..], &100_u64.to_le_bytes(), &[0]].concat();
    for (item_id, skill) in [(4108, 62005), (30564, 62005), (75124, 62006), (75148, 62007)] {
        let mut e = f.load(32, 20);
        e.set_player_guid(player);
        e.equip_weapon(32, WeaponFacts { item_id, ..Default::default() });
        let forged = e.cast_slot(1, u64::MAX, [0.; 3], 32, 10).unwrap();
        assert!(forged.facts.is_empty() && forged.abilities_used.is_empty());
        // 101 is closer; the server remembers the click on 100 for a self-addressed 36/10.
        e.handle(&click, player, [0.; 3], 32, 20).unwrap();
        let out = e.cast_slot(1, player, [0.; 3], 32, 30).unwrap();
        if skill == 62007 {
            assert!(e.has_status(100, "taunt", 30));
        } else {
            assert!(kit_fixture::hits(&out).iter().any(|h| h.1 == 100 && h.2 > 0));
        }
        let uses: Vec<_> = out.facts.iter().filter_map(|fact| match fact {
            FightFact::Used { ability, on_kind } if *ability == skill => Some(*on_kind),
            _ => None,
        }).collect();
        assert_eq!(uses, [Some(401)], "one training use for weapon {item_id}");
        let repeated = e.cast_slot(1, player, [0.; 3], 32, 31).unwrap();
        assert!(repeated.abilities_used.is_empty() && repeated.facts.is_empty());
    }
    let mut e = f.load(32, 20);
    e.set_player_guid(player);
    e.equip_weapon(32, WeaponFacts { item_id: 75148, ..Default::default() });
    let alone = e.cast_slot(1, player, [100.; 3], 32, 10).unwrap();
    assert!(e.has_status(player, "damage_up", 10));
    assert!(!alone.facts.iter().any(|fact| matches!(fact, FightFact::Used { ability: 62007, .. })));
}

#[test]
fn archer_lesson_and_non_kit_basic_fire_once_without_a_melee_swing() {
    let f = Fixture::new(100_000, 0);
    let mut jobs = OpeningAbilities::load(&kit_fixture::shipped("")).unwrap();
    jobs.load_job_abilities(&kit_fixture::shipped("job_abilities.json")).unwrap();
    let arrow = jobs.job_bar(35, 5)[1].unwrap();
    let mut unrecorded = f.load(35, 5);
    let basic = unrecorded.attack(100, [0.; 3], 35, 0, 1000).unwrap();
    assert_eq!(basic.replies[0], osfr_tools::encounter::wire::animation(1, 1102, false));

    std::fs::copy(kit_fixture::shipped("combat_wire.json"), f.0.join("combat_wire.json")).unwrap();
    let mut e = f.load(35, 5);
    let basic = e.attack(100, [0.; 3], 35, 0, 1000).unwrap();
    let lesson = e.job_ability(arrow, 100, [0.; 3], 35, 3000).unwrap();
    assert_eq!(lesson.abilities_used, [(62019, Some(400))]);
    for (out, count) in [(basic, 1_u32), (lesson, 3)] {
        let p = &out.replies[1];
        assert_eq!(&p[..4], &[36, 0, 4, 0]);
        assert_eq!(p[12..16], count.to_le_bytes());
        let data = &p[16 + 32 * count as usize..];
        assert_eq!(data[8..12], 1102_i32.to_le_bytes());
        assert_eq!(&data[143..163], b"arrow_projectile.adr");
        assert!(!out.replies.iter().any(|p| p.starts_with(&[35, 0, 8, 0])));
    }
}

#[test]
fn the_four_legacy_warrior_moves_credit_landed_hits_but_not_a_stale_target() {
    let f = Fixture::new(100_000, 0);
    let mut e = f.load(32, 15);
    e.set_player_guid(77);
    let mut jobs = OpeningAbilities::load(&kit_fixture::shipped("")).unwrap();
    jobs.load_job_abilities(&kit_fixture::shipped("job_abilities.json")).unwrap();
    let learned = jobs.job_bar(32, 15);
    let blade = jobs.job_bar(32, 5)[1]; // Shout upgrades this slot at 15.
    let stale = e.job_ability(learned[0].unwrap(), 999, [0.; 3], 32, 100).unwrap();
    assert_eq!(kit_fixture::refusal(&stale), Some(288));
    assert!(stale.facts.is_empty() && hit_damages(&stale).is_empty());
    for (i, skill) in [learned[0], blade, learned[2], learned[1]].into_iter().enumerate() {
        let hit = e.job_ability(skill.unwrap(), 100, [0.; 3], 32, 100 + 1000 * i as u64).unwrap();
        assert!(kit_fixture::hits(&hit).iter().any(|h| h.1 == 100 && h.2 > 0));
        assert_eq!(hit.abilities_used, [(62004 + i as i32, Some(400))]);
    }
}

#[test]
fn an_ordinary_three_target_paddles_hit_is_not_docalocs_lesson() {
    let f = kit_fixture::Fixture::new(50_000, 0, false);
    let mut e = f.load(11, 15);
    e.equip_weapon(11, WeaponFacts { item_id: 75071, ..Default::default() });
    let hit = e.cast_slot(1, 101, [0.; 3], 11, 1000).unwrap();
    assert_eq!(kit_fixture::hits(&hit).len(), 3);
    assert_eq!(hit.abilities_used, [(62559, Some(400))]);
}

#[test]
fn self_heal_clamps_and_scales_with_the_existing_hp_curve() {
    let f = Fixture::new(10000, 100);
    let mut e = f.load(11, 5);
    e.tick([0.0; 3], 11, 0).unwrap();
    let before = e.player_health();
    assert!(before.0 < before.1);
    let a = skill(json!([]), 0.0, 250);
    e.job_ability(&a, 1, [0.0; 3], 11, 600).unwrap();
    assert_eq!(e.player_health().0, e.player_health().1);
    let again = e.job_ability(&a, 1, [0.0; 3], 11, 700).unwrap();
    assert!(again.replies.contains(&vec![36, 0, 1, 0, 31, 1, 0, 0])); // 287 cooldown
}
#[test]
fn area_damage_hits_each_in_radius_once_and_honours_target_limit() {
    let f = Fixture::new(10000, 1);
    let mut e = f.load(32, 5);
    let a = skill(
        json!([{"kind":"area_damage","radius":6,"max_targets":2,"centered_on_caster":true}]),
        1.0,
        0,
    );
    let out = e.job_ability(&a, 100, [0.0; 3], 32, 0).unwrap();
    assert_eq!(hit_damages(&out).len(), 2);
    assert!(
        hit_damages(&out)
            .iter()
            .all(|x| *x >= combat_scale::strike(32, 5))
    );
}
#[test]
fn dot_ticks_on_deadlines_and_does_not_consume_basic_swing_gate() {
    let f = Fixture::new(10000, 1);
    let mut e = f.load(12, 1);
    let a = skill(
        json!([{"kind":"damage_over_time","multiplier":0.5,"duration_ms":2000,"interval_ms":1000}]),
        1.0,
        0,
    );
    e.job_ability(&a, 100, [0.0; 3], 12, 0).unwrap();
    assert!(
        hit_damages(&e.tick([0.0; 3], 12, 999).unwrap())
            .iter()
            .all(|x| *x == 1)
    );
    let dot = e.tick([0.0; 3], 12, 1100).unwrap();
    let tick = combat_scale::basic(12) / 2;
    assert!(hit_damages(&dot).iter().any(|x| *x >= tick));
    assert!(
        !e.attack(100, [0.0; 3], 12, 0, 1100)
            .unwrap()
            .replies
            .is_empty()
    );
    let late = e.tick([0.0; 3], 12, 10000).unwrap();
    assert_eq!(hit_damages(&late).iter().filter(|x| **x >= tick).count(), 1);
    assert!(
        hit_damages(&e.tick([0.0; 3], 12, 11000).unwrap())
            .iter()
            .all(|x| *x == 1)
    );
}
#[test]
fn stun_stops_attacks_and_movement_until_exact_expiry() {
    let f = Fixture::new(10000, 10);
    let mut e = f.load(32, 1);
    let a = skill(
        json!([{"kind":"area_damage","radius":6,"max_targets":16,"centered_on_caster":true},{"kind":"stun","duration_ms":2000}]),
        0.0,
        0,
    );
    e.job_ability(&a, 100, [0.0; 3], 32, 0).unwrap();
    let before = e.player_health();
    assert!(hit_damages(&e.tick([0.0; 3], 32, 1900).unwrap()).is_empty());
    assert_eq!(e.player_health(), before);
    assert!(!hit_damages(&e.tick([0.0; 3], 32, 2000).unwrap()).is_empty());
}

#[test]
fn target_vitals_debuff_only_increases_damage_on_its_target_and_expires() {
    let f = Fixture::new(10000, 0);
    let mut e = f.load(11, 5);
    let a = skill(
        json!([{"kind":"buff","recipient":"target","duration_ms":2000,"damage_multiplier":1.0,"damage_taken_multiplier":2.0,"crit_bonus":0,"crit_damage_bonus":0.0}]),
        0.0,
        0,
    );
    e.job_ability(&a, 100, [0.0; 3], 11, 0).unwrap();
    let marked = hit_damages(&e.attack(100, [0.0; 3], 11, 0, 650).unwrap())[0];
    let other = hit_damages(&e.attack(101, [0.0; 3], 11, 0, 1300).unwrap())[0];
    let hit = combat_scale::strike(11, 5);
    assert!(marked >= 2 * hit && other <= hit * 3 / 2);
    let expired = hit_damages(&e.attack(100, [0.0; 3], 11, 0, 2000).unwrap())[0];
    assert!(expired <= hit * 3 / 2);
}

#[test]
fn critical_buff_affects_chance_and_damage_and_clears_on_job_change() {
    let f = Fixture::new(10000, 0);
    let mut normal = f.load(43, 1);
    let mut boosted = normal.clone();
    let a = skill(
        json!([{"kind":"buff","recipient":"caster","duration_ms":30000,"damage_multiplier":1.0,"damage_taken_multiplier":1.0,"crit_bonus":50,"crit_damage_bonus":1.0}]),
        0.0,
        0,
    );
    boosted.job_ability(&a, 1, [0.0; 3], 43, 0).unwrap();
    let mut normal_damage = 0;
    let mut boosted_damage = 0;
    for t in (0..14000).step_by(700) {
        normal_damage += hit_damages(&normal.attack(100, [0.0; 3], 43, 0, t).unwrap())[0];
        boosted_damage += hit_damages(&boosted.attack(100, [0.0; 3], 43, 0, t).unwrap())[0];
    }
    assert!(boosted_damage > normal_damage + 5 * combat_scale::basic(43));
    boosted.set_player_job(32, 1);
    let hit = hit_damages(&boosted.attack(100, [0.0; 3], 32, 0, 15000).unwrap())[0];
    assert!(hit <= combat_scale::basic(32) * 3 / 2);
}

#[test]
fn pure_dot_arms_an_arena_and_stops_at_victory_without_repeating_rewards() {
    use osfr_tools::{character_store::CharacterState, encounter::EncounterPhase};
    let f = Fixture::new(10000, 0);
    let mut e = f.load(12, 1);
    e.begin(
        411,
        CharacterState {
            guid: 1,
            zone_id: 0,
            position: [0.0; 3],
            rotation: [0.0; 3],
        },
        12,
    )
    .unwrap();
    e.on_zone_ready(12, 0).unwrap();
    let a = skill(
        json!([{"kind":"damage_over_time","multiplier":1.0,"duration_ms":2000,"interval_ms":1000}]),
        0.0,
        0,
    );
    e.job_ability(&a, 200, [0.0; 3], 12, 0).unwrap();
    let win = e.tick([0.0; 3], 12, 1000).unwrap();
    assert_eq!(
        e.state().active.as_ref().unwrap().phase,
        EncounterPhase::Won
    );
    assert_eq!(win.defeated, [401]);
    assert_eq!(win.rewards.len(), 1);
    // The DoT lands the killing blow, so the win transition must still name the
    // completed encounter for regional quest credit; the results-Close field stays empty.
    assert_eq!(win.win_completed, Some(411));
    assert_eq!(win.completed, None);
    let after = e.tick([0.0; 3], 12, 2000).unwrap();
    assert!(after.rewards.is_empty());
    assert_eq!(
        after.win_completed, None,
        "a second tick must not re-credit"
    );
}
#[test]
fn buff_changes_damage_and_mitigation_then_expires_without_stacking() {
    let f = Fixture::new(10000, 100);
    let mut e = f.load(43, 1);
    let a = skill(
        json!([{"kind":"buff","recipient":"caster","duration_ms":2000,"damage_multiplier":2.0,"damage_taken_multiplier":0.5,"crit_bonus":0,"crit_damage_bonus":0.0}]),
        0.0,
        0,
    );
    e.job_ability(&a, 1, [0.0; 3], 43, 0).unwrap();
    let hit = e.attack(100, [0.0; 3], 43, 0, 0).unwrap();
    assert!(hit_damages(&hit)[0] >= 2 * combat_scale::basic(43));
    let before = e.player_health().0;
    let incoming = e.tick([0.0; 3], 43, 100).unwrap();
    let taken = hit_damages(&incoming).iter().sum::<u32>();
    assert_eq!(before - e.player_health().0, taken);
    assert!(taken <= 150);
    let hit = e.attack(100, [0.0; 3], 43, 0, 2100).unwrap();
    assert!(hit_damages(&hit)[0] <= combat_scale::basic(43) * 3 / 2);
}
#[test]
fn invalid_range_cooldown_and_unavailable_summon_do_not_spend_or_damage() {
    let f = Fixture::new(10000, 1);
    let mut e = f.load(2, 10);
    let mut a = skill(json!([]), 1.0, 0);
    let out = e.job_ability(&a, 100, [1000.0; 3], 2, 0).unwrap();
    assert!(out.replies[0].starts_with(&[36, 0, 1, 0]));
    assert!(!hit_damages(&e.job_ability(&a, 100, [0.0; 3], 2, 0).unwrap()).is_empty());
    assert!(hit_damages(&e.job_ability(&a, 100, [0.0; 3], 2, 600).unwrap()).is_empty());
    a.unavailable = true;
    assert!(hit_damages(&e.job_ability(&a, 100, [0.0; 3], 2, 10000).unwrap()).is_empty());
}

#[test]
fn knockout_clears_skill_effects() {
    let f = Fixture::new(20000, 400);
    let mut e = f.load(99, 20);
    let caster_buff = timed_effect(
        json!([{"kind":"buff","recipient":"caster","duration_ms":30000,"damage_multiplier":2.0,"damage_taken_multiplier":1.0,"crit_bonus":0,"crit_damage_bonus":0.0}]),
    );
    let debuff = timed_effect(
        json!([{"kind":"buff","recipient":"target","duration_ms":30000,"damage_multiplier":1.0,"damage_taken_multiplier":2.0,"crit_bonus":0,"crit_damage_bonus":0.0}]),
    );
    let dot = timed_effect(
        json!([{"kind":"damage_over_time","multiplier":0.5,"duration_ms":30000,"interval_ms":1000}]),
    );
    let stun = timed_effect(json!([{"kind":"stun","duration_ms":30000}]));
    e.job_ability(&caster_buff, 0, [0.0; 3], 99, 0).unwrap();
    e.job_ability(&dot, 100, [0.0; 3], 99, 700).unwrap();
    e.job_ability(&stun, 101, [0.0; 3], 99, 1400).unwrap();
    e.job_ability(&debuff, 100, [0.0; 3], 99, 2100).unwrap();
    let mut now = 2200;
    while e.player_health().0 > 0 {
        e.tick([0.0; 3], 99, now).unwrap();
        now += 1000;
        assert!(now < 30_000, "field enemies must knock the player out");
    }
    let revive = [vec![41_u8, 0, 122, 0], vec![0; 9]].concat();
    e.handle(&revive, 1, [0.0; 3], 99, now).unwrap();
    assert_eq!(e.player_health().0, e.player_health().1);
    // The safe-location grace is 8 s: wait it out so the nearby enemies stay
    // engaged instead of evading home and clearing the same state via a second
    // clear site.
    now += 8_000;
    let out = e.tick([0.0; 3], 99, now).unwrap();
    assert!(
        hits_from(&out, 1).is_empty(),
        "damage over time was cleared"
    );
    assert!(!hits_from(&out, 101).is_empty(), "the stun was cleared");
    let hit = e.attack(100, [2.0, 0.0, 0.0], 99, 0, now + 100).unwrap();
    assert_eq!(
        hit_damages(&hit),
        vec![combat_scale::strike(99, 20)],
        "caster and target buffs were cleared"
    );
}

#[test]
fn reset_session_clears_skill_effects() {
    let f = Fixture::new(10000, 10);
    let mut e = f.load(99, 1);
    let caster_buff = timed_effect(
        json!([{"kind":"buff","recipient":"caster","duration_ms":30000,"damage_multiplier":2.0,"damage_taken_multiplier":1.0,"crit_bonus":0,"crit_damage_bonus":0.0}]),
    );
    let debuff = timed_effect(
        json!([{"kind":"buff","recipient":"target","duration_ms":30000,"damage_multiplier":1.0,"damage_taken_multiplier":2.0,"crit_bonus":0,"crit_damage_bonus":0.0}]),
    );
    let dot = timed_effect(
        json!([{"kind":"damage_over_time","multiplier":0.5,"duration_ms":30000,"interval_ms":1000}]),
    );
    let stun = timed_effect(json!([{"kind":"stun","duration_ms":30000}]));
    e.job_ability(&caster_buff, 0, [0.0; 3], 99, 0).unwrap();
    e.job_ability(&dot, 100, [0.0; 3], 99, 700).unwrap();
    e.job_ability(&stun, 101, [0.0; 3], 99, 1400).unwrap();
    e.job_ability(&debuff, 100, [0.0; 3], 99, 2100).unwrap();
    e.reset_session();
    let out = e.tick([0.0; 3], 99, 2200).unwrap();
    assert!(
        hits_from(&out, 1).is_empty(),
        "damage over time was cleared"
    );
    assert!(!hits_from(&out, 101).is_empty(), "the stun was cleared");
    let hit = e.attack(100, [2.0, 0.0, 0.0], 99, 0, 2800).unwrap();
    assert_eq!(
        hit_damages(&hit),
        vec![combat_scale::strike(99, 1)],
        "caster and target buffs were cleared"
    );
}

fn job_wins(profile: i32) {
    let content = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let mut abilities = OpeningAbilities::load(&content).unwrap();
    abilities
        .load_job_abilities(&content.join("job_abilities.json"))
        .unwrap();
    // (R) Same-level field packs follow the weapon tier ladder, three enemies,
    // no god mode, no basic attack; repeat at every ladder level with only
    // the skills the bar shows there (T421: an upgrade replaces its row).
    for level in [1_u32, 5, 10, 15, 20] {
        let scale = combat_scale::tier_factor(level) as f32;
        // The skills under test, at the pack's pre-rc-0137 numbers: the owner's enemy multipliers
        // (x2 health, x1.5 hits) are divided back out; the balance itself is `instance_pacing.rs`'s.
        let (health, hit) = combat_scale::multipliers();
        let f = Fixture::new(
            (230.0 * scale / health as f32) as u32,
            (12.0 * scale / hit as f32) as u32,
        );
        let mut e = f.load(profile, level);
        let mut defeated = 0;
        let mut casts = 0;
        for t in (0..120000).step_by(500) {
            for a in abilities.job_bar(profile, level).into_iter().flatten() {
                let out = e.job_ability(a, 0, [0.0; 3], profile, t).unwrap();
                defeated += out.defeated.len();
                casts += usize::from(!hit_damages(&out).is_empty());
            }
            if defeated >= 3 {
                break;
            }
            let out = e.tick([0.0; 3], profile, t).unwrap();
            defeated += out.defeated.len();
            assert!(e.player_health().0 > 0, "profile {profile}, level {level}");
            assert!(
                !out.feedback
                    .as_deref()
                    .unwrap_or("")
                    .contains("Knocked out"),
                "profile {profile}, level {level}"
            );
        }
        assert_eq!(
            defeated, 3,
            "profile {profile}, level {level}, casts {casts}"
        );
        assert!(casts > 0);
    }
}
#[test]
fn medic_wins_using_skills() {
    job_wins(11)
}
#[test]
fn warrior_wins_using_skills() {
    job_wins(32)
}
#[test]
fn wizard_wins_using_skills() {
    job_wins(12)
}
#[test]
fn ninja_wins_using_skills() {
    job_wins(2)
}
#[test]
fn brawler_wins_using_skills() {
    job_wins(43)
}
#[test]
fn archer_wins_using_skills() {
    job_wins(35)
}
