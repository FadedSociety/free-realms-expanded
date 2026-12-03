//! Observe the chassis, meter and hits through the ordinary match clock, not a predicted intercept.
#[path = "support/derby_play.rs"]
mod derby_play;
use osfr_tools::derby::{decode_inner, encode_inner, DerbyMessage, DerbyRules, DerbyService,
    DerbyVehicleTemplate, DrivingSurface, NpcDriving, ParticipantKey, VehiclePose};

const HUMAN: ParticipantKey = ParticipantKey(17);
const CRUISE: f32 = 12.0;

fn car(at: [f32; 3]) -> DerbyVehicleTemplate {
    DerbyVehicleTemplate { name: vec![], definition: vec![1], unknown_flag: false, unknown_value_bits: 0,
        start_transform_bits: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
            at[0], at[1], at[2], 1.0].map(f32::to_bits) }
}

fn running(road: Option<DrivingSurface>) -> DerbyService {
    let rules = DerbyRules { max_drivers: 2, ..Default::default() };
    let mut derby = DerbyService::new(1, 39, HUMAN, car([-45.0, 0.0, 0.0]), rules, vec![]).unwrap();
    derby.set_npc_driving(Some(NpcDriving { speed_mps: CRUISE, pose_interval_ms: 100,
        spawn_radius_m: 0.0, turn_rate_deg_s: 90.0, bump_impact: 5.0, bump_interval_ms: 1_500,
        human_chasers: 1 })).unwrap();
    derby.set_npc_vehicles(vec![car([0.0; 3])]).unwrap();
    if let Some(road) = road { derby.set_driving_surface(road.into()).unwrap(); }
    derby.offer_packet().unwrap();
    derby.handle_minigame_packet(&derby_play::start_request(1)).unwrap();
    derby.handle_client(HUMAN, &derby_play::register_for(HUMAN), 0).unwrap();
    for phase in 3..=8 {
        derby.handle_client(HUMAN, &derby_play::phase_for(HUMAN, phase), phase as u64).unwrap();
    }
    for count in (0..=4).rev() {
        derby.handle_client(HUMAN, &derby_play::countdown_for(HUMAN, count),
            100 + u64::from(4 - count) * 1_000).unwrap();
    }
    derby
}

fn observe(derby: &mut DerbyService, at: [f32; 3], now: u64) {
    let pose = VehiclePose { key: HUMAN, transform_bits: car(at).start_transform_bits,
        vector_a_bits: [0; 4], vector_b_bits: [0; 4], controls_bits: [0; 3], flags: [0; 4], sequence: now };
    derby.handle_client(HUMAN, &encode_inner(&DerbyMessage::VehiclePose(pose)).unwrap(), now).unwrap();
}

fn drive(derby: &mut DerbyService, now: u64) -> VehiclePose {
    derby.tick(now).unwrap().into_iter().find_map(|event| match decode_inner(&event.packet).unwrap() {
        DerbyMessage::VehiclePose(p) if p.key != HUMAN => Some(p), _ => None,
    }).expect("moving rival advertised a chassis")
}

fn speed(pose: &VehiclePose) -> f32 {
    let [x, _, z, _] = pose.vector_a_bits.map(f32::from_bits);
    x.hypot(z)
}

fn moving_chassis() -> (DerbyService, VehiclePose) {
    let mut derby = running(None);
    observe(&mut derby, [0.0, 0.0, 1_000.0], 4_200);
    for now in (4_200..8_200).step_by(100) { drive(&mut derby, now); }
    let prev = drive(&mut derby, 8_200);
    assert!(speed(&prev) > CRUISE && prev.flags[3] == 0);
    (derby, prev)
}

#[test]
fn a_rival_pulls_through_a_reachable_offset_bumper_instead_of_braking_for_its_centre() {
    let (mut derby, prev) = moving_chassis();
    let m = prev.transform_bits.map(f32::from_bits);
    let radius = DerbyRules::default().contact_radius_m;
    let goal = [m[12] + 0.55 * radius, m[13], m[14] + 0.88 * radius];
    observe(&mut derby, goal, 8_250);
    observe(&mut derby, goal, 8_300);
    let banked = derby.driver(prev.key).unwrap().boost;
    let impact = drive(&mut derby, 8_300);
    assert!(impact.flags[3] != 0 && derby.driver(impact.key).unwrap().boost < banked);
    assert!(derby.driver(HUMAN).unwrap().damage_received > 0, "only a real bumper hit counts");
}

#[test]
fn a_missed_pass_keeps_forward_momentum_and_a_new_opening_ends_the_circuit() {
    let (mut derby, mut prev) = moving_chassis();
    let radius = DerbyRules::default().contact_radius_m;
    let mut parked = None;
    let mut straight = 0.0;
    let mut turned = 0.0;
    for now in (8_300..28_300).step_by(100) {
        let m = prev.transform_bits.map(f32::from_bits);
        // Just ahead of the starboard beam; not a physical obstruction. A stalled
        // pursuit used to treat that positive forward projection as a request to reverse.
        let goal = parked.unwrap_or([m[12] + radius * (2.5 * m[10] + 0.25 * m[8]), m[13],
            m[14] + radius * (-2.5 * m[8] + 0.25 * m[10])]);
        observe(&mut derby, goal, now);
        let next = drive(&mut derby, now);
        if derby.driver(HUMAN).unwrap().damage_received > 0 {
            assert!(parked.is_some(), "a missed approach did not touch the car");
            return;
        }
        assert_eq!(f32::from_bits(next.controls_bits[1]), 0.0, "reversed in open space at {now}");
        if now == 8_300 { assert!(speed(&next) >= speed(&prev) * 0.8, "snapped to a crawl"); }
        let n = next.transform_bits.map(f32::from_bits);
        let yaw = n[8].atan2(n[10]) - m[8].atan2(m[10]);
        turned += yaw.sin().atan2(yaw.cos()).abs();
        straight += (n[12] - m[12]).hypot(n[14] - m[14]);
        if turned > 0.45 || now < 10_300 { turned = 0.0; straight = 0.0; }
        if parked.is_none() && straight > 2.0 * radius {
            parked = Some([n[12] + 3.5 * radius * n[8], n[13], n[14] + 3.5 * radius * n[10]]);
        }
        prev = next;
    }
    panic!("failed to open a new attack lane and ram the exposed rival: {parked:?}");
}

fn ramp(drop: bool, wall: bool) -> DrivingSurface {
    let mut chassis_y = Vec::new();
    for row in 0..32 {
        let z = 4.0 * row as f32 - 8.0;
        let y = if drop && z >= 12.0 { -8.0 } else { 0.3 * z.max(0.0) };
        chassis_y.extend([y; 32]);
    }
    DrivingSurface { banks: vec![], origin_xz: [-60.0, -8.0], cell_m: 4.0, columns: 32, chassis_y,
        barriers: if wall { vec![vec![[-55.0, 7.0], [55.0, 7.0]]] } else { vec![] } }
}

#[test]
fn an_open_supported_climb_builds_speed_and_spends_charge_without_an_aligned_rival() {
    let mut derby = running(Some(ramp(false, false)));
    let mut last = None;
    let mut pulling = 0;
    for now in (4_200..=5_100).step_by(100) {
        // No attack lane in the direction of the rise.
        observe(&mut derby, [-45.0, 0.0, 0.0], now);
        let p = drive(&mut derby, now);
        let meter = derby.driver(p.key).unwrap().boost;
        if let Some(prior) = last && p.flags[3] != 0 {
            assert!(meter < prior);
            pulling += 1;
        } else if pulling > 0 { panic!("lifted in the middle of an open climb"); }
        if pulling >= 5 && speed(&p) > CRUISE && f32::from_bits(p.transform_bits[13]) > 2.0 { return; }
        last = Some(meter);
    }
    panic!("rival failed to carry a powered climb");
}

#[test]
fn a_blocked_ramp_or_drop_beyond_the_rise_is_not_a_boost_lane() {
    for (drop, wall) in [(true, false), (false, true)] {
        let mut derby = running(Some(ramp(drop, wall)));
        let mut banked = None;
        for now in (4_200..=4_800).step_by(100) {
            observe(&mut derby, [-45.0, 0.0, 0.0], now);
            let p = drive(&mut derby, now);
            assert_eq!(p.flags[3], 0, "spent boost on a blocked or unsupported climb");
            let meter = derby.driver(p.key).unwrap().boost;
            assert_eq!(meter, *banked.get_or_insert(meter));
        }
    }
}

#[test]
fn a_rival_takes_the_powered_shoulder_to_reach_a_driver_above_a_steep_ridge() {
    // Three metres of rise in two metres of run straight ahead. The left shoulder
    // gives the car a longer approach; a direct boost into the face is not a pass.
    let mut heights = Vec::new();
    for row in 0..48 {
        let z = 2.0 * row as f32 - 32.0;
        for col in 0..48 {
            let x = 2.0 * col as f32 - 48.0;
            let run = 2.0 + (-x - 5.0).clamp(0.0, 12.0);
            heights.push(3.0 * ((z - 8.0) / run).clamp(0.0, 1.0));
        }
    }
    let road = DrivingSurface { banks: vec![], origin_xz: [-48.0, -32.0], cell_m: 2.0, columns: 48,
        chassis_y: heights, barriers: vec![] };
    let mut derby = running(Some(road));
    let mut shoulder = false;
    let mut powered = false;
    for t in (4_200..24_200).step_by(100) {
        observe(&mut derby, [0.0, 3.0, 22.0], t);
        let p = drive(&mut derby, t);
        let m = p.transform_bits.map(f32::from_bits);
        if m[12] < -5.0 && (4.0..20.0).contains(&m[14]) {
            shoulder = true;
            powered |= p.flags[3] != 0;
        }
        if derby.driver(HUMAN).unwrap().damage_received > 0 {
            assert!(shoulder && powered, "rammed without powering the traversable shoulder");
            return;
        }
    }
    panic!("did not reach upper driver after routing to shoulder: crossed={shoulder}, boosted={powered}");
}
