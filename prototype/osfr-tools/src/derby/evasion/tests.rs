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
    DrivingSurface { origin_xz: [-20.0; 2], cell_m: 40.0, columns: 2, chassis_y: vec![0.0; 4], barriers: rails }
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
fn front_boundary_traffic_and_ridge_occlude_only_the_actual_sight_segment() {
    let nose = [0.0, 1.0];
    let goal = [8.0, 0.0, 0.0];
    let sight = |p, obstacles: &[[f32; 3]]| visible(ORIGIN, nose, p, None, obstacles.iter().copied(), 3.0);
    assert!(sight(goal, &[[9.0, 0.0, 0.0]])); // exactly ninety degrees; blocker beyond target
    assert!(!sight([8.0, 0.0, -0.01], &[]));
    assert!(!sight(goal, &[[4.0, 0.0, 0.5]]));
    assert!(sight(goal, &[[4.0, 4.0, 0.0]]));
    let ridge = DrivingSurface { origin_xz: [0.0; 2], cell_m: 4.0, columns: 3,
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
