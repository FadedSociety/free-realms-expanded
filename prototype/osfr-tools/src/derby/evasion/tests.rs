use super::*;

const HUMAN: ParticipantKey = ParticipantKey(11);
const ORIGIN: [f32; 3] = [0.0; 3];
fn hard() -> DerbyTactics {
    DerbyTactics { reaction_window_ms: 900, dodge_cooldown_ms: 1500, jump_mps: 14.0, ..DerbyTactics::default() }
}

fn bout(at: [f32; 3], cruise: f32, charge: f32, tactics: DerbyTactics) -> (DerbyService, ParticipantKey) {
    field(at, cruise, charge, tactics, 2)
}

fn field(at: [f32; 3], cruise: f32, charge: f32, tactics: DerbyTactics, drivers: usize) -> (DerbyService, ParticipantKey) {
    let mut m = motion::Motion::default();
    m.place(at, None, None, 0.0);
    m.advance([at[0], at[1], at[2] - 0.05 * cruise], at, 0.0, 0.05, None, 3.0, 0, &[], &[]);
    let template = DerbyVehicleTemplate { name: vec![], definition: vec![], unknown_flag: false,
        unknown_value_bits: 0, start_transform_bits: m.frame(at).map(f32::to_bits) };
    let mut svc = DerbyService::new(1, 39, HUMAN, template.clone(),
        DerbyRules { max_drivers: drivers, ..DerbyRules::default() }, vec![]).unwrap();
    svc.set_npc_driving(Some(NpcDriving { pose_interval_ms: 50, speed_mps: 13.0, turn_rate_deg_s: 90.0,
        spawn_radius_m: 12.0, bump_impact: 5.0, bump_interval_ms: 1500, human_chasers: 1 })).unwrap();
    svc.set_npc_vehicles(vec![template]).unwrap();
    svc.fill_npcs(950).unwrap();
    svc.phase = DerbyPhase::Running;
    svc.npc_stepped_ms = Some(950);
    svc.tactics = tactics;
    let d = svc.drivers.values_mut().find(|d| !d.state.human).unwrap();
    let key = d.state.key;
    d.motion = m;
    d.sim_speed = cruise;
    d.state.boost = charge;
    d.pose = Some(npc_pose(key, m.frame(at), [0.0, 0.0, cruise], [0.0; 3], cruise, 0.0, [0; 4], 950));
    (svc, key)
}

fn observe(svc: &mut DerbyService, t: u64, at: [f32; 3], claimed: [f32; 3]) {
    let p = npc_pose(HUMAN, motion::Motion::default().frame(at), claimed, [0.0; 3], 0.0, 0.0, [0; 4], t);
    svc.handle_client(HUMAN, &encode_inner(&DerbyMessage::VehiclePose(p)).unwrap(), t).unwrap();
}

fn approaching(svc: &mut DerbyService, end: u64, at: [f32; 3], v: [f32; 3]) {
    // Deliberately disagree with both the measured motion and the unchanged native nose.
    observe(svc, end - 50, projected(at, v, -0.05), [0.0, 0.0, -90.0]);
    observe(svc, end, at, [0.0, 0.0, -90.0]);
}

fn wire(svc: &mut DerbyService, key: ParticipantKey, t: u64) -> VehiclePose {
    svc.tick(t).unwrap().iter().find_map(|action| match decode_inner(&action.packet).unwrap() {
        DerbyMessage::VehiclePose(p) if p.key == key => Some(p), _ => None,
    }).expect("the connected human receives the simulated rival's native 34/5")
}

fn flat_with(rails: Vec<Vec<[f32; 2]>>) -> DrivingSurface {
    DrivingSurface { banks: vec![], origin_xz: [-20.0; 2], cell_m: 40.0, columns: 2, chassis_y: vec![0.0; 4], barriers: rails }
}

#[test]
fn recorded_incoming_player_produces_a_ballistic_native_pose_not_a_jump_flag() {
    // 011950Z player replay, 15.750/15.800 seconds. The nose direction isn't used;
    // the measured segment before the observed collision passes this test chassis.
    let start = [295.0, 6.75, 227.6];
    let (mut svc, car) = bout(start, 0.0, 0.0, hard());
    observe(&mut svc, 900, [308.414, 6.755, 233.742], [-50.868, -0.101, -23.645]);
    observe(&mut svc, 950, [306.101, 6.741, 232.682], [-26.319, -1.329, -11.314]);
    let first = wire(&mut svc, car, 1000);
    let p = pose_position(&first).unwrap();
    assert!((p[1] - start[1] - (hard().jump_mps - 0.5 * motion::GRAVITY * 0.05) * 0.05).abs() < 0.002);
    assert_eq!(first.flags, [0; 4]);
    assert!((f32::from_bits(first.vector_a_bits[1]) - (hard().jump_mps - motion::GRAVITY * 0.05)).abs() < 0.01);
    let second = wire(&mut svc, car, 1050);
    assert!(pose_position(&second).unwrap()[1] > p[1]);
    assert!((f32::from_bits(first.vector_a_bits[1]) - f32::from_bits(second.vector_a_bits[1]) - 0.05 * motion::GRAVITY).abs() < 0.01);
}

#[test]
fn a_midair_knockout_cuts_the_engine_but_not_gravity() {
    let (mut svc, car) = bout(ORIGIN, 0.0, 0.0, DerbyTactics::default());
    let rival = svc.drivers.get_mut(&car).unwrap();
    rival.state.health = 1;
    rival.motion.dodge_impulse(14.0, 0.0);
    observe(&mut svc, 950, [100.0, 0.0, 0.0], [0.0; 3]);
    for t in (1000..1500).step_by(50) { wire(&mut svc, car, t); }
    let falling = wire(&mut svc, car, 1500);
    let [x, y, z] = pose_position(&falling).unwrap();
    assert!(y > 1.0 && f32::from_bits(falling.vector_a_bits[1]) < 0.0);
    observe(&mut svc, 1501, [x + 7.0, y, z], [0.0; 3]);
    observe(&mut svc, 1551, [x + 3.8, y, z], [0.0; 3]);
    let report = DerbyMessage::VehicleHit(VehicleHitReport { reporter: HUMAN, other: car, impact_bits: 2.0_f32.to_bits() });
    svc.handle_client(HUMAN, &encode_inner(&report).unwrap(), 1551).unwrap();
    assert_eq!(svc.driver(car).unwrap().health, 0);
    let hit = svc.drivers[&car].pose.unwrap();
    assert!(f32::from_bits(hit.vector_a_bits[1]) < 0.0, "a wreck in flight retains its descent");
    let mut height = y;
    for t in (1600..=2600).step_by(50) {
        let p = wire(&mut svc, car, t);
        let next = pose_position(&p).unwrap()[1];
        assert!(next >= -0.001 && next <= height, "wreck rose or penetrated the road");
        assert_eq!((p.controls_bits, p.flags), ([0; 3], [0; 4]));
        height = next;
    }
    assert!(height.abs() < 0.001);
    let parked = svc.drivers[&car].pose.unwrap();
    assert_eq!(parked.vector_a_bits[..3], [0; 3]);
    assert_eq!(parked.vector_b_bits[..3], [0; 3]);
}

#[test]
fn front_boundary_traffic_and_ridge_occlude_only_the_actual_sight_segment() {
    let nose = [0.0, 1.0];
    let goal = [8.0, 0.0, 0.0];
    let sight = |p, obstacles: &[[f32; 3]]| visible(ORIGIN, nose, p, None, obstacles.iter().copied(), 3.0);
    assert!(sight(goal, &[[9.0, 0.0, 0.0]])); // exactly ninety degrees; blocker beyond target
    assert!(!sight([8.0, 0.0, -0.01], &[]));
    assert!(!sight(goal, &[[4.0, 0.0, 0.5]]));
    assert!(sight(goal, &[[4.0, 4.0, 0.0]]));
    let ridge = DrivingSurface { banks: vec![], origin_xz: [0.0; 2], cell_m: 4.0, columns: 3,
        chassis_y: vec![0.0, 4.0, 0.0, 0.0, 4.0, 0.0], barriers: vec![] };
    assert!(!visible(ORIGIN, nose, goal, Some(&ridge), std::iter::empty(), 3.0));
}

#[test]
fn crossing_traffic_triggers_only_when_both_chassis_will_reach_the_intersection() {
    for (speed, jumps) in [(12.0, true), (0.0, false)] {
        let (mut svc, car) = bout(ORIGIN, speed, 0.0, hard());
        approaching(&mut svc, 950, [6.0, 0.0, 6.0], [-12.0, 0.0, 0.0]);
        let pose = wire(&mut svc, car, 1000);
        assert_eq!(pose_position(&pose).unwrap()[1] > 0.5, jumps);
        if jumps { assert!((pose_position(&pose).unwrap()[2] - 0.6).abs() < 0.01); }
    }
    let (mut chasing, car) = bout(ORIGIN, 30.0, 0.0, hard());
    approaching(&mut chasing, 950, [0.0, 0.0, 8.0], [0.0, 0.0, 15.0]);
    assert!(pose_position(&wire(&mut chasing, car, 1000)).unwrap()[1].abs() < 0.001,
        "overtaking another car is not an incoming ram");
}

#[test]
fn rear_retreating_walled_stale_parked_and_easy_do_not_evade() {
    for (at, v, stamp, rail, policy) in [
        ([0.0, 0.0, -8.0], [0.0, 0.0, 20.0], 950, false, hard()),
        ([0.0, 0.0, 8.0], [0.0, 0.0, 15.0], 950, false, hard()),
        ([0.0, 0.0, 8.0], ORIGIN, 950, false, hard()),
        ([0.0, 0.0, 8.0], [0.0, 0.0, -200.0], 950, false, hard()),
        ([0.0, 0.0, 8.0], [0.0, 0.0, -20.0], 950, true, hard()),
        ([0.0, 0.0, 8.0], [0.0, 0.0, -20.0], 500, false, hard()),
        ([0.0, 0.0, 8.0], [0.0, 0.0, -20.0], 950, false, DerbyTactics::default()),
    ] {
        let (mut svc, car) = bout(ORIGIN, 0.0, 100.0, policy);
        if rail { svc.driving_surface = Some(flat_with(vec![vec![[-10.0, 4.0], [10.0, 4.0]]]).into()); }
        approaching(&mut svc, stamp, at, v);
        let pose = wire(&mut svc, car, 1000);
        let [x, y, _] = pose_position(&pose).unwrap();
        assert!(y.abs() < 0.001 && x.abs() < 0.05 && svc.drivers[&car].state.boost > 99.0, "{at:?} {v:?} {stamp} {rail}");
    }
}

#[test]
fn side_boost_exits_the_incoming_line_away_from_the_wall_using_real_charge() {
    let policy = DerbyTactics { jump_mps: 0.0, ..hard() };
    let (mut svc, car) = bout(ORIGIN, 0.0, 11.0, policy);
    svc.driving_surface = Some(flat_with(vec![vec![[2.0, -20.0], [2.0, 20.0]]]).into());
    approaching(&mut svc, 950, [0.0, 0.0, 8.0], [0.0, 0.0, -20.0]);
    let first = wire(&mut svc, car, 1000);
    let [x, y, _] = pose_position(&first).unwrap();
    assert!((-0.65..-0.35).contains(&x) && y.abs() < 0.001, "{x} {y}");
    assert!(svc.drivers[&car].state.boost < 0.01);
    assert!(f32::from_bits(first.vector_a_bits[0]) < -8.0 && first.flags[3] == 0);
    let next = wire(&mut svc, car, 1050);
    assert!(pose_position(&next).unwrap()[0] < 1.5 * x && f32::from_bits(next.vector_a_bits[0]) < -5.0);

    let (mut empty, key) = bout(ORIGIN, 0.0, 0.0, policy);
    approaching(&mut empty, 950, [0.0, 0.0, 8.0], [0.0, 0.0, -20.0]);
    assert!(pose_position(&wire(&mut empty, key, 1000)).unwrap()[0].abs() < 0.05);
}

#[test]
fn new_approaches_cannot_relaunch_until_grounded_and_off_cooldown() {
    for cooldown in [500, 1500] {
        let policy = DerbyTactics { dodge_cooldown_ms: cooldown, ..hard() };
        let (mut svc, car) = bout(ORIGIN, 0.0, 0.0, policy);
        for t in (1000..=2550).step_by(50) {
            // Renew a measured front approach even after the first one has passed.
            // Keep the actual car out of the airborne rival's footprint.
            approaching(&mut svc, t - 1, [0.0, 0.0, 8.0], [0.0, 0.0, -20.0]);
            let p = wire(&mut svc, car, t);
            let vy = f32::from_bits(p.vector_a_bits[1]);
            if t == 1600 { assert!(vy < -4.0, "no second takeoff in flight: {vy}"); }
            if t == 1850 {
                if cooldown == 500 { assert!(vy > 11.0, "jump again after landing: {vy}"); }
                else { assert!(vy.abs() < 0.01, "grounded but still cooling: {vy}"); }
            }
            if cooldown == 1500 && t == 2500 { assert!(vy > 11.0, "cooldown expired: {vy}"); }
        }
    }
}

#[test]
fn a_server_driven_rival_can_be_the_incoming_threat_without_a_human_target() {
    let (mut svc, car) = field(ORIGIN, 0.0, 0.0, hard(), 3);
    let threat = svc.drivers.values_mut().find(|d| !d.state.human && d.state.key != car).unwrap();
    let at = [0.0, 0.0, 8.0];
    let heading = std::f32::consts::PI;
    threat.motion.place(at, None, None, heading);
    threat.motion.advance([0.0, 0.0, 9.0], at, heading, 0.05, None, 3.0, 0, &[], &[]);
    threat.pose = Some(npc_pose(threat.state.key, threat.motion.frame(at), [0.0, 0.0, -20.0],
        ORIGIN, 20.0, 0.0, [0; 4], 950));
    threat.pose_at_ms = Some(950);
    threat.sim_speed = 20.0;
    let p = wire(&mut svc, car, 1000);
    assert!(pose_position(&p).unwrap()[1] > 0.5 && f32::from_bits(p.vector_a_bits[1]) > 11.0);
}

#[test]
fn a_powered_jump_physically_clears_the_incoming_bumper_without_muting_collisions() {
    let (mut svc, car) = bout(ORIGIN, 0.0, 100.0, hard());
    let v = [0.0, 0.0, -20.0];
    let start = [0.0, 0.0, 8.0];
    approaching(&mut svc, 950, start, v);
    let mut nearest = f32::INFINITY;
    for step in 1..=12 {
        let next = projected(start, v, step as f32 * 0.05);
        let t = 950 + step * 50;
        let p = wire(&mut svc, car, t);
        let at = pose_position(&p).unwrap();
        if step == 1 {
            assert!(at[0].abs() > 0.2 && (0.5..0.8).contains(&at[1]));
            assert!((89.0..92.0).contains(&svc.drivers[&car].state.boost));
        }
        nearest = nearest.min(distance_squared(next, at).sqrt());
        observe(&mut svc, t, next, v);
    }
    assert!(nearest > 0.8 * svc.rules.contact_radius_m, "closest native pose: {nearest} m");
}

#[test]
fn a_visible_one_hit_king_is_rammed_instead_of_dodged() {
    let profile = DerbyTactics { podium_pressure_pct: 90, ..hard() };
    let (mut s, rival) = bout(ORIGIN, 20.0, 100.0, profile);
    let driver = &mut s.drivers.get_mut(&HUMAN).unwrap().state;
    driver.score = 8;
    driver.health = 1;
    let v = [0.0, 0.0, -12.0];
    let from = [0.0, 0.0, 12.0];
    approaching(&mut s, 950, from, v);
    for step in 1..=12 {
        let t = 950 + 50 * step;
        observe(&mut s, t, projected(from, v, step as f32 * 0.05), v);
        let car = wire(&mut s, rival, t);
        if step == 1 {
            let p = pose_position(&car).unwrap();
            assert!(p[0].abs()<0.05 && p[1].abs()<0.05 && p[2]>0.5, "did not commit to the bumper: {p:?}");
        }
        if s.drivers[&HUMAN].state.health == 0 {
            assert_eq!(s.drivers[&rival].state.score, s.rules.leader_knockout_points);
            return;
        }
    }
    panic!("car started a charge but did not finish the visible king");
}

fn pad(id: u32, kind: PickupKind, [x, y, z]: [f32; 3]) -> DerbyPickup {
    DerbyPickup { id, definition_id: 900 + id, kind, position_bits: [x, y, z, 1.0].map(f32::to_bits),
        unknown_floats_bits: [0; 2], response_parameters_bits: [0; 3] }
}

#[test]
fn a_repair_run_needs_bumper_clearance_and_can_round_an_open_rail_tip() {
    let policy = DerbyTactics { repair_seek_health_pct: 25, ..Default::default() };
    let (mut s, car) = bout(ORIGIN, 0.0, 0.0, policy);
    s.drivers.get_mut(&car).unwrap().state.health = 1;
    s.pickups.insert(1, pad(1, PickupKind::Health, [0.0, 0.0, 10.0]));
    s.driving_surface = Some(flat_with(vec![
        vec![[-20.0, 5.0], [-1.0, 5.0]], vec![[1.0, 5.0], [20.0, 5.0]],
    ]).into());
    assert_eq!(pose_position(&wire(&mut s, car, 1000)), Some(ORIGIN),
        "a clear centre ray is not a lane wide enough for this car");
    s.driving_surface = Some(flat_with(vec![vec![[-20.0, 5.0], [1.0, 5.0]]]).into());
    let turn = wire(&mut s, car, 1050);
    assert!(f32::from_bits(turn.controls_bits[2]) > 0.0, "take the open right end");
    assert_eq!(s.drivers[&car].state.health, 1, "a waypoint cannot claim the repair");
}

#[test]
fn a_rival_cannot_heal_through_a_rail_or_collect_twice_on_one_room_step() {
    let (mut s, car) = bout(ORIGIN, 0.0, 0.0, DerbyTactics::default());
    s.drivers.get_mut(&car).unwrap().state.health = 1;
    s.driving_surface = Some(flat_with(vec![vec![[-20.0, 1.0], [20.0, 1.0]]]).into());
    for (id, at) in [(1, [0.0, 0.0, 2.0]), (2, [2.5, 0.0, 0.0]), (3, [-2.8, 0.0, 0.0])] {
        s.pickups.insert(id, pad(id, PickupKind::Health, at));
    }
    let step = s.tick(1000).unwrap();
    assert!(step.iter().any(|a| matches!(decode_inner(&a.packet), Ok(DerbyMessage::DestroyPickup(2)))));
    assert!(s.tick(1000).unwrap().is_empty());
    assert_eq!(s.drivers[&car].state.health, 1 + s.rules.health_pickup);
    assert!(s.pickups.contains_key(&1) && s.pickups.contains_key(&3));
    s.tick(1050).unwrap();
    assert_eq!(s.drivers[&car].state.health, 1 + 2 * s.rules.health_pickup);
    assert!(s.pickups.contains_key(&1));
}

#[test]
fn a_reactive_rival_steers_for_useful_supplies_without_abandoning_the_attack() {
    for kind in [PickupKind::Shield, PickupKind::Boost] {
        let (mut s, car) = bout(ORIGIN, 13.0, 0.0, hard());
        s.pickups.insert(1, pad(1, kind, [3.05, 0.0, 10.0]));
        observe(&mut s, 950, [0.0, 0.0, 50.0], ORIGIN);
        let mut stocked = s.clone();
        let state = &mut stocked.drivers.get_mut(&car).unwrap().state;
        state.boost = BOOST_CAPACITY;
        state.shield_until_ms = Some(5000);
        let straight = wire(&mut stocked, car, 1000);
        assert_eq!(f32::from_bits(straight.controls_bits[2]), 0.0, "no benefit from {kind:?}");
        let turn = wire(&mut s, car, 1000);
        assert!(f32::from_bits(turn.controls_bits[2]) > 0.0, "missed useful {kind:?}");
        for now in (1050..=2000).step_by(50) {
            observe(&mut s, now, [0.0, 0.0, 50.0], ORIGIN);
            s.tick(now).unwrap();
            if !s.pickups.contains_key(&1) { break; }
        }
        let rival = &s.drivers[&car];
        assert_eq!(rival.state.pickups_taken.get(&kind), Some(&1), "{kind:?}");
        assert_eq!(rival.npc_target, Some(HUMAN));
    }
}

#[test]
fn the_last_rival_drives_clear_instead_of_stranding_a_human_at_reset() {
    let (mut s, car) = bout([0.0, 0.0, -1.0], 0.0, 0.0, DerbyTactics::default());
    observe(&mut s, 950, [0.0, 0.0, 30.0], ORIGIN);
    let human = s.drivers.get_mut(&HUMAN).unwrap();
    human.vehicle.start_transform_bits = motion::Motion::default().frame(ORIGIN).map(f32::to_bits);
    human.state.health = 0;
    human.recovery = Some(Recovery::ResetAt(1000));
    let mut previous = s.driver_position(car).unwrap();
    for now in (1000..=4000).step_by(50) {
        let actions = s.tick(now).unwrap();
        let at = s.driver_position(car).unwrap();
        assert!(distance_squared(at, previous) < 1.0, "the blocker must drive, not warp");
        previous = at;
        if actions.iter().any(|a| matches!(decode_inner(&a.packet), Ok(DerbyMessage::ResetVehicle(HUMAN)))) {
            assert!(at[2] <= -s.rules.contact_radius_m);
            assert_eq!(s.driver(HUMAN).unwrap().health, 0);
            s.tick(now + RESET_ANIMATION_MS).unwrap();
            assert_eq!(s.driver_position(HUMAN), Some(ORIGIN));
            assert_eq!(s.driver(HUMAN).unwrap().health, s.rules.start_health);
            assert_eq!(s.driver(car).unwrap().score, 0);
            return;
        }
    }
    panic!("idle rival parked on the human's grid");
}

#[test]
fn a_wounded_driver_detours_for_a_live_repair_then_reengages() {
    let policy = DerbyTactics { repair_seek_health_pct: 25, ..Default::default() };
    let (mut s, car) = bout(ORIGIN, 8.0, 0.0, policy);
    let original = s.rules.start_health / 4;
    s.drivers.get_mut(&car).unwrap().state.health = original;
    let make = |id, pos: [f32; 3]| DerbyPickup { id, definition_id: 469, kind: PickupKind::Health,
        position_bits: [pos[0], pos[1], pos[2], 1.0].map(f32::to_bits),
        unknown_floats_bits: [0; 2], response_parameters_bits: [0; 3] };
    s.pickups.insert(1, make(1, [0.0, 10.0, 0.0])); // overhead, not on this road
    let repair = [-8.0, 0.0, 18.0];
    s.pickups.insert(2, make(2, repair)); // left of the nose; the opponent is to the right
    let enemy = [30.0, 0.0, -30.0];
    let mut collected = false;
    for t in (1000..6000).step_by(50) {
        observe(&mut s, t, enemy, [0.0; 3]);
        let step = s.tick(t).unwrap();
        let removed = step.iter().any(|a| matches!(decode_inner(&a.packet), Ok(DerbyMessage::DestroyPickup(2))));
        let driver = &s.drivers[&car];
        if removed {
            let at = driver.pose.as_ref().and_then(pose_position).unwrap();
            assert!(!collected && distance_squared(at, repair) <= s.rules.pickup_radius.powi(2));
            assert_eq!(driver.state.health, (original + s.rules.health_pickup).min(s.rules.start_health));
            assert_eq!(driver.state.pickups_taken.get(&PickupKind::Health), Some(&1));
            collected = true;
        } else if collected {
            assert!(s.pickups.contains_key(&1) && !s.pickups.contains_key(&2));
            assert_eq!(driver.npc_target, Some(HUMAN));
            return;
        } else {
            assert_eq!(driver.state.health, original, "no passive healing");
        }
    }
    panic!("the wounded driver never collected the available health pickup");
}

#[test]
fn a_driver_does_not_chase_unusable_repairs_or_heal_at_range() {
    let policy = DerbyTactics { repair_seek_health_pct: 25, ..Default::default() };
    let (mut s, car) = bout(ORIGIN, 8.0, 0.0, policy);
    s.driving_surface = Some(std::sync::Arc::new(flat_with(vec![vec![[-20.0, 5.0], [20.0, 5.0]]])));
    let kit = DerbyPickup { id: 42, definition_id: 469, kind: PickupKind::Health,
        position_bits: [0.0_f32, 0.0, 10.0, 1.0].map(f32::to_bits),
        unknown_floats_bits: [0; 2], response_parameters_bits: [0; 3] };
    s.drivers.get_mut(&car).unwrap().state.health = 1;
    s.pickups.insert(42, kit);
    assert!(s.repair_goal(&s.drivers[&car], ORIGIN).is_none(), "other side of a rail");
    let kit = s.pickups.get_mut(&42).unwrap();
    kit.position_bits[2] = (-10.0_f32).to_bits();
    kit.kind = PickupKind::Boost;
    assert!(s.repair_goal(&s.drivers[&car], ORIGIN).is_none(), "boost is not health");
    s.pickups.get_mut(&42).unwrap().kind = PickupKind::Health;
    s.drivers.get_mut(&car).unwrap().state.health = s.rules.start_health;
    assert!(s.repair_goal(&s.drivers[&car], ORIGIN).is_none(), "healthy drivers do not divert");
    s.drivers.get_mut(&car).unwrap().state.health = 1;
    s.pickups.clear();
    assert!(s.repair_goal(&s.drivers[&car], ORIGIN).is_none(), "another car took it");
}

fn wildwood() -> std::sync::Arc<DrivingSurface> {
    let mut rows: serde_json::Value = serde_json::from_str(include_str!("../../../data/content/derby_rows.json")).unwrap();
    std::sync::Arc::new(serde_json::from_value(rows["driving_surfaces"]["sg_dm_arena"].take()).unwrap())
}

// Cross-sections of the two gaps in the placed sg_dm_track_bbec_101.cdt.
// Intersecting ALL projected triangles (both windings) leaves these intervals
// empty. Bounds are rounded inward, not taken from our grid, banks or rails.
// d is the distance from the centre passage; both measured wings fit.
fn assert_outside_wildwood_hollows(at: [f32; 3]) {
    let [x, y, z] = at;
    let d = (z - 241.81).abs();
    for w in [
        [11.3, 206.6, 232.6], [25.85, 211.3, 236.3], [37.12, 217.8, 241.7],
        [47.85, 227.4, 249.6], [55.0, 237.3, 243.4],
    ].windows(2) {
        let ([a, left, right], [b, end_left, end_right]) = (w[0], w[1]);
        if (a..=b).contains(&d) {
            let t = (d - a) / (b - a);
            assert!(x <= left + t * (end_left - left) || x >= right + t * (end_right - right)
                || y > 41.8, "advertised chassis inside a floorless building: {at:?}");
        }
    }
}

fn wildwood_bout(road: &std::sync::Arc<DrivingSurface>, at: [f32; 3], heading: f32,
    speed: f32, policy: DerbyTactics) -> (DerbyService, ParticipantKey) {
    let (mut svc, k) = bout(at, speed, 100.0, policy);
    svc.driving_surface = Some(road.clone());
    let d = svc.drivers.get_mut(&k).unwrap();
    d.motion.place(at, Some(road), None, heading);
    let (sx, sz) = heading.sin_cos();
    d.pose = Some(npc_pose(k, d.motion.frame(at), [speed * sx, 0.0, speed * sz],
        [0.0; 3], speed, 0.0, [0; 4], 950));
    (svc, k)
}

#[test]
fn a_rival_carried_off_either_repair_face_cannot_land_inside_the_building() {
    let road = wildwood();
    // +9.471 s: the recorded car is on face 1197, 14.27 m up. Its
    // counterpart on face 1268 is at 14.25. Both have a second face above
    // the chassis at 18.7: cresting this fold isn't a jump into clear air.
    for (z, side) in [(286.73, 1.0), (196.89, -1.0)] {
        let mut at = [248.16, 14.4, z];
        let (dx, dz) = (-0.8_f32, side * 0.6);
        let heading = dx.atan2(dz);
        let mut m = motion::Motion::default();
        m.place(at, Some(&road), None, heading);
        let tread = [at[0] + 0.65 * dx, at[1], at[2] + 0.65 * dz];
        at = m.advance(at, tread, heading, 0.05, Some(&road), 3.0, 0, &[], &[]);
        m.dodge_impulse(2.0, 0.0);
        // No steering once released. Test every pose through the fall, not
        // just the peak at which a one-sided open lip would let the car out.
        for _ in 0..40 {
            at = m.advance(at, at, heading, 0.05, Some(&road), 3.0, 0, &[], &[]);
            assert_outside_wildwood_hollows(at);
        }
    }
}

#[test]
fn rivals_cannot_drive_or_fall_into_either_wildwood_building() {
    let road = wildwood();
    for side in [1.0, -1.0] {
        // 010615Z rival 3 at +7.392 s was still on native face 1190.
        // It climbed off the rim and drove (247.29,7.09,289.58) to
        // (226,6.4,279.4) without a single road face below it. Exercise both
        // the climb and the low approach to that route, from real road to
        // real road. The sibling starts on faces 1259 and 484 respectively.
        let mirror = |[x, y, z]: [f32; 3]| [x, y, 241.81 + side * (z - 241.81)];
        for (start, goal, speed) in [
            ([252.94, 7.47, 282.28], [235.0, 7.12, 303.0], 19.4),
            ([255.0, 7.12, 293.50], [203.0, 7.45, 268.0], 13.0),
        ] {
            let (start, goal) = (mirror(start), mirror(goal));
            let heading = (goal[0] - start[0]).atan2(goal[2] - start[2]);
            let (mut s, k) = wildwood_bout(&road, start, heading, speed, DerbyTactics::default());
            let mut approach = 0.0_f32;
            let (sx, sz) = heading.sin_cos();
            for t in (1000..5500).step_by(50) {
                observe(&mut s, t, goal, [0.0; 3]);
                let at = pose_position(&wire(&mut s, k, t)).unwrap();
                assert_outside_wildwood_hollows(at);
                approach = approach.max((at[0] - start[0]) * sx + (at[2] - start[2]) * sz);
            }
            assert!(approach > 3.0, "never drove the approach from {start:?}");
        }
    }
}

#[test]
fn rivals_drive_through_the_lower_wildwood_passage_in_both_directions() {
    let road = wildwood();
    for (start, goal, exit, dir) in [
        ([201.0, 7.83, 242.0], [259.0, 6.48, 242.0], 248.0, 1.0_f32),
        ([259.0, 6.48, 242.0], [201.0, 7.83, 242.0], 211.0, -1.0),
    ] {
        let heading = dir * std::f32::consts::FRAC_PI_2;
        let (mut s, k) = wildwood_bout(&road, start, heading, 13.0, DerbyTactics::default());
        let mut at = start;
        for t in (1000..7000).step_by(50) {
            observe(&mut s, t, goal, [0.0; 3]);
            at = pose_position(&wire(&mut s, k, t)).unwrap();
            // Native centre passage floor ranges from y6.29 to 7.71 here;
            // building/track surfaces overhead are >=16 m, not this road.
            assert!((5.9..8.4).contains(&at[1]) && (at[2] - 242.0).abs() < 8.0,
                "left the lower passage: {at:?}");
            if (at[0] - exit) * dir >= 0.0 { break; }
        }
        assert!((at[0] - exit) * dir >= 0.0, "did not emerge from the passage: {at:?}");
    }
}

#[test]
fn every_hosted_tier_reaches_both_repair_spots_on_frost_ridge_and_tangletrack() {
    let lobby: crate::derby_gateway::DerbyLobby =
        serde_json::from_str(include_str!("../../../data/content/derby_lobby.json")).unwrap();
    let mut rows: serde_json::Value =
        serde_json::from_str(include_str!("../../../data/content/derby_rows.json")).unwrap();
    for (track, arena) in [(11, "sh_dm_arena"), (8, "bw_dm_arena")] {
        let road: Arc<DrivingSurface> = Arc::new(serde_json::from_value(rows["driving_surfaces"][arena].take()).unwrap());
        for tier in [4, 26, 5, 27] {
            let plan = lobby.plan(&[(6, track), (2, tier)]).unwrap();
            let row = rows["rows"].as_array().unwrap().iter().find(|r| r["game_id"] == plan.game_id).unwrap();
            let pads: Vec<DerbyPickup> = serde_json::from_value(row["pickups"].clone()).unwrap();
            let mut repaired = 0;
            for pad in pads.into_iter().filter(|p| p.kind == PickupKind::Health) {
                let mut start = pad.position();
                start[2] -= 8.0;
                start[1] = road.sample(start).0;
                let (mut s, car) = bout(start, 8.0, 0.0, plan.tactics);
                s.npc_driving.as_mut().unwrap().speed_mps *= plan.ai_speed;
                s.driving_surface = Some(road.clone());
                s.drivers.get_mut(&car).unwrap().state.health = 1;
                s.pickups.insert(pad.id, pad);
                for now in (1000..=2500).step_by(50) {
                    s.tick(now).unwrap();
                    if s.pickups.is_empty() { break; }
                }
                assert_eq!(s.drivers[&car].state.health, 1 + s.rules.health_pickup, "{arena} tier {tier}");
                repaired += 1;
            }
            assert_eq!(repaired, 2, "{arena} tier {tier}");
        }
    }
}

#[test]
fn a_wounded_rival_drives_up_each_shipped_wildwood_bank_for_the_repair() {
    let road = wildwood();
    let mut entry: serde_json::Value = serde_json::from_str(include_str!("../../../data/content/derby_entry.json")).unwrap();
    let pickups: Vec<DerbyPickup> = serde_json::from_value(entry["pickups"].take()).unwrap();
    let rules: DerbyRules = serde_json::from_value(entry["rules"].take()).unwrap();
    let pads: Vec<_> = pickups.into_iter().filter(|p| p.kind == PickupKind::Health).collect();
    let passage_z = pads.iter().map(|p| f32::from_bits(p.position_bits[2])).sum::<f32>() / pads.len() as f32;
    let mut repaired_wing = [false; 2];
    for pad in pads {
        let goal = pad.position_bits.map(f32::from_bits);
        // Start on the clear arena lane, then inside the open central passage
        // with the building's end wall screening a straight line to the pad.
        for (mut start, direction) in [
            ([goal[0] + 18.0, 0.0, goal[2]], -1.0_f32),
            ([goal[0] - 18.0, 0.0, passage_z], 1.0_f32),
        ] {
            start[1] = road.sample(start).0;
            if direction > 0.0 {
                assert!(barriers::separated(&road.barriers, start, [goal[0], goal[1], goal[2]]));
            }
            let heading = direction * std::f32::consts::FRAC_PI_2;
            let (mut s, k) = wildwood_bout(&road, start, heading, 8.0,
                DerbyTactics { repair_seek_health_pct: 25, ..Default::default() });
            s.rules = rules.clone();
            s.pickups.insert(pad.id, pad.clone());
            s.drivers.get_mut(&k).unwrap().state.health = 1;
            let mut climb = false;
            let mut previous = start;
            for now in (1000..21000).step_by(50) {
                let actions = s.tick(now).unwrap();
                let driver = &s.drivers[&k];
                let pose = driver.pose.as_ref().unwrap();
                let at = pose_position(pose).unwrap();
                assert_outside_wildwood_hollows(at);
                assert!(!barriers::separated(&road.barriers, previous, at), "crossed a building facade");
                if road.bank_sample(previous).is_none() && road.bank_sample(at).is_some() {
                    assert!(at[1] < road.grid_sample(at).0 + 0.5 * rules.contact_radius_m,
                        "entered through the high back instead of the running surface: {at:?}");
                }
                previous = at;
                climb |= at[1] > start[1] + 0.5 && f32::from_bits(pose.transform_bits[9]) > 0.15;
                if actions.iter().any(|a| matches!(decode_inner(&a.packet), Ok(DerbyMessage::DestroyPickup(id)) if id == pad.id)) {
                    assert!(climb && distance_squared(at, [goal[0], goal[1], goal[2]]) <= rules.pickup_radius.powi(2));
                    repaired_wing[usize::from(goal[2] > 241.81)] = true;
                    break;
                }
            }
            assert_eq!(s.drivers[&k].state.health, 1 + rules.health_pickup,
                "failed to drive from {start:?} to pad {} (last pose {previous:?})", pad.id);
        }
    }
    assert!(repaired_wing.into_iter().all(|repaired| repaired), "missing bank repair");
}

#[test]
fn actual_wildwood_facade_crossings_are_solid_but_the_central_passage_is_open() {
    let road = wildwood();
    // Consecutive native 34/5 poses through building faces 71, 79, 81 and 85
    // (033717Z); unlike a curve's upper lip these are physical side panels.
    for (from, to) in [
        ([234.052, 9.913, 230.779], [234.068, 9.951, 230.759]),
        ([227.204, 6.592, 194.152], [226.863, 6.600, 193.908]),
        ([217.263, 6.515, 205.209], [214.915, 6.554, 206.770]),
        ([207.675, 7.042, 225.420], [207.815, 7.027, 225.448]),
    ] {
        let (dx, dz): (f32, f32) = (to[0] - from[0], to[2] - from[2]);
        let travel = dx.hypot(dz);
        assert!(road.drive_obstruction(from, [dx / travel, dz / travel], travel, 2.0).is_some(),
            "the captured chassis can still pass through its building panel: {from:?}");
    }
    assert!(road.drive_obstruction([201.0, 7.0, 242.0], [1.0, 0.0], 48.0, 2.0).is_none());
}

#[test]
fn exposed_bank_edges_test_the_flying_chassis_at_crossing_and_allow_a_supported_runout() {
    let road = wildwood();
    let mut checked = 0;
    for bank in &road.banks {
        // Isolate an open-air bank for the two-sided flight/skid cases. On
        // Wildwood the area behind this lip is inside a full-height building.
        let open_bank = DrivingSurface { banks: vec![bank.clone()], ..flat_with(vec![]) };
        let slice = &bank.slices[bank.slices.len() / 2];
        let [lip_x, lip_y] = slice.samples[0];
        // Fly toward the lip at 10 m/s. The falling car crosses *below*
        // rim height; the rising car starts lower but clears it in flight.
        for (y, vy, clears) in [(lip_y + 0.65, 1.0, false), (lip_y - 1.0, 10.0, true)] {
            let from = [lip_x - 2.35, y, slice.z];
            let mut m = motion::Motion::default();
            let heading = std::f32::consts::FRAC_PI_2;
            m.place(from, None, None, heading);
            m.advance([from[0] - 0.5, y, from[2]], from, heading, 0.05, None, 3.0, 0, &[], &[]);
            m.dodge_impulse(vy, 0.0);
            let at = m.advance(from, from, heading, 0.32, Some(&open_bank), 3.0, 0, &[], &[]);
            if clears { assert!(at[0] > lip_x + 0.5 && at[1] > lip_y, "{at:?}"); }
            else { assert!(at[0] < lip_x && at[1] < lip_y, "{at:?}"); }
        }
        // A low oblique skid in 033717Z-style bank traffic used to advance
        // its centre to within millimetres of the outside and fall vertically
        // with half its chassis inside the wall. Check repeated short sweeps,
        // not just a long ray whose centre crosses the lip in one step.
        let mut from = [lip_x - 3.5, lip_y - 6.0, slice.z];
        let (dx, dz) = (0.8, 0.6);
        for _ in 0..60 {
            let step = open_bank.swept_obstruction(from, [dx, dz], 0.10, 1.5, Some(0.0))
                .map_or(0.10, |hit| hit.distance);
            from[0] += dx * step;
            from[2] += dz * step;
        }
        // The body can lean against the *back*, not overlap the running face.
        assert!(bank.sample(from[0] + dx, from[2] + dz).is_none(), "low coast clipped bank: {from:?}");
        // Drive from the supported face over its passage-side open end. A
        // bilateral rail, or snapping to dirt at the cut, would kill this runout.
        let ends = [&bank.slices[0], bank.slices.last().unwrap()];
        let span = |slice: &BankSlice| slice.samples.last().unwrap()[0] - slice.samples[0][0];
        let cap = *ends.iter().max_by(|a, b| span(a).total_cmp(&span(b))).unwrap();
        let outward = (cap.z - slice.z).signum();
        let x = cap.samples.iter().min_by(|a, b| (a[1] - 9.0).abs().total_cmp(&(b[1] - 9.0).abs())).unwrap()[0];
        let mut from = [x, 0.0, cap.z - 0.2 * outward];
        from[1] = road.sample(from).0;
        let heading = if outward < 0.0 { std::f32::consts::PI } else { 0.0 };
        assert!(road.drive_obstruction(from, [0.0, outward], 1.5, 2.0).is_none());
        let mut m = motion::Motion::default();
        m.place(from, Some(&road), None, heading);
        let at = m.advance(from, [x, from[1], from[2] + 1.5 * outward], heading, 0.1, Some(&road), 3.0, 0, &[], &[]);
        assert!((at[2] - cap.z) * outward > 0.5 && at[1] > road.grid_sample(at).0 + 1.0, "{at:?}");
        // Continue down the actual open end. On both wings the track near
        // (236.5,242) has a road at 6.35 and an overhead face at 24.62.
        let mut at = at;
        for _ in 0..40 {
            let next = [at[0], at[1], at[2] + 0.75 * outward];
            at = m.advance(at, next, heading, 0.05, Some(&road), 3.0, 0, &[], &[]);
            if (at[2] - 242.0) * outward >= 0.0 { break; }
        }
        assert!((at[2] - 242.0) * outward >= 0.0 && (at[1] - 6.47).abs() < 0.5 && m.traction(),
            "did not land and drive on the lower downstream road: {at:?}");
        checked += 1;
    }
    assert_eq!(checked, 2);
}
