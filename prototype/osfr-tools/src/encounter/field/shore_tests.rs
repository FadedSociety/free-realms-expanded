use super::*;
use crate::{obstacles::ZoneObstacles, terrain::HeightGrid};

const SEA: f32 = -47.71431;
const LOWER: f32 = -89.71431;

#[test]
fn sand_throw_never_targets_visitors_and_only_debuffs_on_contact() {
    let root = crate::content::bundled_content();
    let mut e = EncounterEngine::load(&root, None).unwrap();
    e.load_behaviours(&root.join("behaviours.json")).unwrap();
    e.load_field_enemies(&root.join("field_enemies.json")).unwrap();
    e.load_field_camps(&root).unwrap();
    e.load_field_battles(&root.join("field_battles.json")).unwrap();
    e.set_player_job(11, 20);
    e.on_zone_ready(11, 0).unwrap();
    let mut f = e.take_shared_fields().unwrap();
    let starter = 100_000_004_199;
    let actor = starter | (1 << 48);
    f.set_active_quests(&BTreeSet::from([3_000_089]), &BTreeSet::new());
    let home = f.position(actor).unwrap();
    let mut visitor = e.field_participant(100, home, true);
    visitor.known_npcs = Some(BTreeSet::from([starter]));
    let mut hero = visitor.clone();
    hero.guid = 101;
    hero.known_npcs = Some(BTreeSet::from([actor]));
    hero.position[0] += 1.;
    hero.dodge = 0;
    hero.mitigation = 1.;
    hero.absorb = 0;
    let players = [visitor, hero];
    let (_, hits) = e.shared_motion(&mut f, &players[..1], 9_000, 100).unwrap();
    assert!(hits.is_empty() && f.attack_clock(actor).is_none());
    let (start, hits) = e.shared_motion(&mut f, &players, 10_000, 100).unwrap();
    assert!(hits.is_empty() && start.replies.contains(&animation(actor, 1001, false)));
    assert!(e.shared_motion(&mut f, &players, 10_291, 100).unwrap().1.is_empty());
    assert!(matches!(e.shared_motion(&mut f, &players, 10_292, 100).unwrap().1.as_slice(), [(101, _)]));
    let (cast, hits) = e.shared_motion(&mut f, &players, 12_500, 100).unwrap();
    assert!(hits.is_empty() && cast.replies.contains(&animation(actor, 1002, false)));
    assert!(e.shared_motion(&mut f, &players, 13_182, 100).unwrap().1.is_empty());
    assert!(matches!(e.shared_motion(&mut f, &players, 13_183, 100).unwrap().1.as_slice(), [(101, d)] if *d > 0));
    // Each connected character owns a separate local status book.
    let mut guest = e.clone();
    guest.shared_effects(&mut f, 100, 13_183).unwrap();
    e.shared_effects(&mut f, 101, 13_183).unwrap();
    assert!(!guest.has_status(100, "cray_sand", 13_183));
    assert!(e.has_status(101, "cray_sand", 17_182));
    assert!(!e.has_status(101, "cray_sand", 17_183));
}

#[test]
fn bubbler_places_four_shore_contacts_then_despawns_without_rewards() {
    let root = crate::content::bundled_content();
    let mut e = EncounterEngine::load(&root, None).unwrap();
    e.load_behaviours(&root.join("behaviours.json")).unwrap();
    e.load_field_enemies(&root.join("field_enemies.json")).unwrap();
    e.load_field_camps(&root).unwrap();
    e.load_field_battles(&root.join("field_battles.json")).unwrap();
    e.set_player_job(11, 20);
    e.on_zone_ready(11, 0).unwrap();
    let mut field = e.take_shared_fields().unwrap();
    let caster = 100_000_004_204 | (1 << 48);
    field.set_active_quests(&BTreeSet::from([3_000_089]), &BTreeSet::new());
    let mut p = e.field_participant(101, field.position(caster).unwrap(), true);
    p.known_npcs = Some(BTreeSet::from([caster]));
    p.position[0] += 1.;
    p.dodge = 0;
    let source = [p];
    let at = source[0].position;
    e.shared_motion(&mut field, &source, 10_000, 100).unwrap();
    e.shared_motion(&mut field, &source, 10_371, 100).unwrap();
    let ids: Vec<_> = CrayBubble::ids(caster).collect();
    assert!(ids.iter().all(|&id| field.position(id).is_none()));
    let (impact, hits) = e.shared_motion(&mut field, &source, 10_372, 100).unwrap();
    assert!(impact.rewards.is_empty() && impact.kills.is_empty());
    assert!(matches!(hits.as_slice(), [(101, _)]));
    let candidates = field.interest_candidates(false);
    for (&guid, dx) in ids.iter().zip([-2., 0., 2., 4.]) {
        assert!(candidates.iter().any(|npc| npc.guid == guid));
        let init = field.initialization(guid).unwrap();
        let spawn = crate::startup_world::parse_add_npc(&init[0]).unwrap();
        assert_eq!((spawn.model_id, spawn.name_string_id, spawn.composite_effect_id), (1056, 5101112, 5102));
        assert_eq!((spawn.is_interactable, spawn.disposition), (0, 0));
        assert_eq!(spawn.position, [at[0] + dx, at[1], at[2], 1.]);
        assert!(init[1].starts_with(&[35, 0, 10, 0]));
        assert_eq!(field.health(guid), None);
    }
    let (end, hits) = e.shared_motion(&mut field, &[], 12_272, 100).unwrap();
    assert!(end.rewards.is_empty() && end.kills.is_empty() && hits.is_empty());
    assert!(field.interest_candidates(false).iter().all(|npc| !ids.contains(&npc.guid)));
}
fn shoreline() -> Arc<Terrain> {
    // One column per metre: rock, shallows, deep water, lower pool, then a hole.
    let mut grid = HeightGrid::new([0., 0.], [7., 2.], 1.).unwrap();
    for (x, y) in [-47.3, -48.8, -56.2, -56.3, -90.8, -90.8].into_iter().enumerate() {
        let x = x as f32;
        grid.add_triangle([[x, y, 0.], [x, y, 2.], [x + 0.5, y, 0.]]);
    }
    let water = |y| [[-5., y, -5.], [145., y, -5.], [-5., y, 145.]];
    let rock = [[1., -47.4, 1.], [2., -47.4, 1.], [1., -47.4, 2.]];
    shore_terrain("coast", grid, vec![water(LOWER), water(SEA), rock])
}

fn shore_terrain(name: &str, grid: HeightGrid, triangles: Vec<[[f32; 3]; 3]>) -> Arc<Terrain> {
    let mesh = ZoneObstacles::from_world_triangles(triangles, 8.).unwrap().to_bytes();
    let dir = std::env::temp_dir().join(format!("osfr-field-shore-{name}-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("zone_0.hgt"), grid.to_bytes()).unwrap();
    fs::write(dir.join("zone_0.obs"), &mesh).unwrap();
    fs::write(dir.join("zone_1.obs"), mesh).unwrap();
    let terrain = Terrain::load(&dir).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    Arc::new(terrain)
}

#[test]
fn nekark_submerged_arm_keeps_arrow_damage_and_swings_across_the_waterline() {
    let root = crate::content::bundled_content();
    let mut e = EncounterEngine::load(&root, None).unwrap();
    e.load_behaviours(&root.join("behaviours.json")).unwrap();
    e.load_field_enemies(&root.join("field_enemies.json")).unwrap();
    e.load_field_camps(&root).unwrap();
    e.load_field_battles(&root.join("field_battles.json")).unwrap();
    let sea = [[-560., SEA, -1510.], [-410., SEA, -1510.], [-560., SEA, -1360.]];
    let grid = HeightGrid::new([-560., -1510.], [-410., -1360.], 4.).unwrap();
    let reef = shore_terrain("reef", grid, vec![sea]);
    e.set_terrain(Some(reef.clone()));
    e.set_player_job(35, 16);
    e.on_zone_ready(35, 0).unwrap();
    let mut field = e.take_shared_fields().unwrap();
    field.set_active_quests(&BTreeSet::from([nekark::QUEST]), &BTreeSet::new());
    let arm = nekark::BODY + 3;
    let at = [-507.96243, -47.709072, -1471.6069];
    let from = field.position(arm).unwrap();
    assert!(reef.obstacles().segment_blocked(0, from, at, 0.5, 1.8));
    let mut player = e.field_participant(101, at, true);
    player.known_npcs = Some(BTreeSet::from([arm]));
    player.dodge = 0;
    player.mitigation = 1.;
    player.absorb = 0;
    let max = field.health(arm).unwrap();
    e.shared_attack(&mut field, player.guid, arm, at, 35, 10_000).unwrap();
    let wounded = field.health(arm).unwrap();
    assert!((1..max).contains(&wounded));
    let mut struck = false;
    for now in (10_001..=13_001).step_by(100) {
        let (_, hits) = e.shared_motion(&mut field, std::slice::from_ref(&player), now, 100).unwrap();
        assert_eq!(field.health(arm), Some(wounded), "evaded at {now}");
        struck |= hits.iter().any(|&(who, damage)| who == player.guid && damage > 0);
    }
    assert!(struck, "arm never hit its attacker");
    e.shared_attack(&mut field, player.guid, arm, at, 35, 14_000).unwrap();
    assert!(field.health(arm).unwrap() < wounded);
}

fn assert_step(step: Option<[f32; 3]>, expected: [f32; 3]) {
    assert!(
        step.is_some_and(|p| distance(p, expected) < 0.001),
        "expected {expected:?}, got {step:?}"
    );
}

#[test]
fn shore_motion_follows_reachable_water_without_lifting_dry_walkers_or_crossing_layers() {
    let terrain = shoreline();
    let ground = Ground(Some((Arc::clone(&terrain), 0)));
    let wet = SEA + 0.04;
    let from = [0.75, wet, 0.5];
    let shallow = [1., wet, 0.5];
    assert_step(ground.grounded_position(shallow, Some(from)), [1., -48.8, 0.5]);
    assert_step(ground.shore_position(shallow, from), shallow);

    // The bed is 8.559 m below the feet in the deep-side step, beyond dry snap range.
    // A second step puts it 8.559 m below the plane and varies the requested Y.
    let deep = [2.3331, wet, 0.5];
    let approach = [2., wet, 0.5];
    assert_eq!(ground.grounded_position(deep, Some(approach)), None);
    assert_step(ground.shore_position(deep, approach), deep);
    assert_step(ground.shore_position([2.7331, wet - 0.2, 0.5], deep), [2.7331, wet, 0.5]);
    let bed = [2., -56.2, 0.5];
    assert_step(ground.shore_position([2.3331, -55.9, 0.5], bed), [2.3331, -56.23331, 0.5]);
    assert_eq!(ground.shore_position(deep, bed), None);
    let lower = [4.25, LOWER + 0.04, 0.5];
    assert_step(ground.shore_position([4.5, LOWER + 0.2, 0.5], lower), [4.5, LOWER + 0.04, 0.5]);

    // Both the raised beach and a dry collision top stand above the water.
    assert_step(ground.shore_position([0., wet, 0.5], from), [0., -47.3, 0.5]);
    let rock = [1.125, -47.4, 1.125];
    assert_step(ground.shore_position(rock, shallow), rock);
    assert_step(ground.shore_position(shallow, rock), shallow);
    assert_eq!(ground.shore_position([6.25, wet, 0.5], [5.75, wet, 0.5]), None);

    let room = Ground(Some((terrain, 1)));
    assert_eq!(room.shore_position(shallow, from), None);
    assert_step(room.shore_position(rock, shallow), rock);
    assert_eq!(Ground(None).shore_position(shallow, from), Some(shallow));
}
