use super::super::{DerbyPickup, DerbyRules, DrivingSurface, PickupKind};
use super::Motion;

fn arena(scene: &str) -> DrivingSurface {
    let mut rows: serde_json::Value = serde_json::from_str(include_str!("../../data/content/derby_rows.json")).unwrap();
    serde_json::from_value(rows["driving_surfaces"][scene].take()).unwrap()
}

fn wildwood() -> DrivingSurface {
    arena("sg_dm_arena")
}

#[test]
fn tangletrack_west_floor_is_not_a_jump_or_an_exit() {
    let road = arena("bw_dm_arena");
    // bw_dm_track_bbec_414 face 961 is level at 1.20 m below this recorded run.
    // The wall curls overhead; its upper surface isn't a second driving lane.
    for [x, z] in [[250.0, 206.0], [245.0, 202.0], [244.0, 200.0], [239.0, 197.0], [242.0, 308.0]] {
        let (y, [dx, dz]) = road.sample([x, 0.0, z]);
        assert!((y - 1.3).abs() < 0.05 && dx.hypot(dz) < 0.01, "false ramp at {x}, {z}");
    }
    assert!(road.sample([245.0, 0.0, 260.0]).0 > 3.0, "lost the raised island");
    // The gaps in the inner bumpers must not let rivals drive past the last road face.
    for (from, dir, limit) in [
        ([245.0, 1.3, 202.0], [-0.8, -0.6], 25.0),
        ([277.0, 1.3, 311.0], [0.0, 1.0], 24.0),
        ([392.0, 12.0, 275.0], [1.0, 0.0], 30.0),
        ([218.0, 1.3, 255.0], [-1.0, 0.0], 20.0),
    ] {
        let hit = road.drive_obstruction(from, dir, limit, 1.0).expect("drove off the arena");
        assert!(hit.distance > 5.0, "blocked the approach at {from:?}");
    }
}

#[test]
fn rivals_pitch_up_the_lower_wildwood_banks_into_both_health_pickup_volumes() {
    let road = wildwood();
    let mut entry: serde_json::Value = serde_json::from_str(include_str!("../../data/content/derby_entry.json")).unwrap();
    let pickups: Vec<DerbyPickup> = serde_json::from_value(entry["pickups"].take()).unwrap();
    let rules: DerbyRules = serde_json::from_value(entry["rules"].take()).unwrap();
    let heading = -std::f32::consts::FRAC_PI_2;
    for id in [1, 2] {
        let pad = pickups.iter().find(|p| p.id == id && p.kind == PickupKind::Health).unwrap();
        let [x, y, z, _] = pad.position_bits.map(f32::from_bits);
        let mut at = [x + 12.0, 0.0, z];
        at[1] = road.sample(at).0;
        let mut car = Motion::default();
        car.place(at, Some(&road), None, heading);
        let mut reached = false;
        // Carry speed onto the bank, as the native car does; holding a slow
        // throttle cannot haul a stopped chassis up the near-vertical section.
        for _ in 0..300 {
            at = car.advance(at, [at[0] - 0.24, at[1], at[2]], heading, 0.01,
                Some(&road), 0.6 * rules.contact_radius_m, 0, &[], &[]);
            if (at[0] - x).abs() < 0.2 {
                // Placed racing-bowl collision yields lower chassis heights 10.58/10.40 m;
                // its opposite-facing ceiling is above 22 m. 34/5 row 2 is the forward axis.
                let fy = car.frame(at)[9];
                assert!((at[1] - 10.5).abs() < 0.8 && fy > 0.30 && !car.airborne,
                    "pad {id}: not climbing on the lower wheels: {at:?}, forward Y {fy}");
                assert!((at[0] - x).hypot(at[1] - y).hypot(at[2] - z) < rules.pickup_radius,
                    "the driven chassis never enters the native pickup volume at pad {id}");
                reached = true;
                break;
            }
        }
        assert!(reached, "rival failed to drive up the approach to pad {id}");
    }
}

#[test]
fn wildwood_keeps_the_open_lane_between_the_raised_banks() {
    let road = wildwood();
    // The placed collider has a single shallow floor through this gap, not a deck
    // between the two curved ramps that flank it. A rectangle over the banks closes it.
    for x in [234.0, 238.75, 242.0, 246.0] {
        let (floor, [dx, dz]) = road.sample([x, 0.0, 242.0]);
        assert!((floor - 6.45).abs() < 0.25 && dx.hypot(dz) < 0.15,
            "raised or banked the open lane at x={x}: {floor}, [{dx}, {dz}]");
    }
}

#[test]
fn rivals_climb_both_wildwood_faces_with_their_wheels_toward_the_road() {
    // Independent normals of the placed lower collision faces. The roofs and
    // the two-metre grid's former phantom backsides face the other direction.
    let road = wildwood();
    for (z, h, normal) in [(216.0, 13.467, [0.892, 0.149, 0.427]),
                            (268.0, 14.567, [0.892, 0.149, -0.427])] {
        let heading = -std::f32::consts::FRAC_PI_2;
        let mut at = [249.0, 0.0, z];
        at[1] = road.sample(at).0;
        let mut car = Motion::default();
        car.place(at, Some(&road), None, heading);
        let mut climbed = false;
        for _ in 0..300 {
            at = car.advance(at, [at[0] - 0.24, at[1], at[2]], heading, 0.01, Some(&road), 3.0, 0, &[], &[]);
            if at[1] >= h {
                let m = car.frame(at);
                let dot = |axis: &[f32]| axis.iter().zip(normal).map(|(x, n)| x * n).sum::<f32>();
                assert!(!car.airborne && (at[1] - h).abs() < 0.75, "failed upper climb at {at:?}");
                assert!(dot(&m[4..7]) > 0.94, "wheels not facing track: up={:?}", &m[4..7]);
                // Every corner of the reconstructed tread, not only the nose:
                // signed separation from the local face through the chassis.
                for side in [-1.0, 1.0] {
                    for end in [-1.0, 1.0] {
                        assert!((1.5 * (side * dot(&m[0..3]) + end * dot(&m[8..11]))).abs() < 0.65);
                    }
                }
                climbed = true;
                break;
            }
        }
        assert!(climbed, "rival stalled before reaching the upper running face, z={z}, at={at:?}");
    }
}

#[test]
fn captured_rivals_do_not_sink_through_the_bank_or_point_out_of_its_back() {
    let road = wildwood();
    // 033717Z: Jet at 2:59 and Willow shortly after taking Health. X/Z
    // rounded from outbound 34/5; Y and normals from the placed lower face.
    for (x,z,y,n) in [(233.93,226.49,15.768,[0.959,0.145,0.245]),
                       (238.573,211.790,16.127,[0.892,0.148,0.428])] {
        let (h,[dx,dz]) = road.sample([x, 0.0, z]);
        let dot = (n[1] - dx*n[0] - dz*n[2]) / (1.0 + dx*dx + dz*dz).sqrt();
        assert!((h-y).abs() < 0.4 && dot > 0.97, "wrong side of the ramp at ({x},{z}): {h}, {dot}");
    }
}

#[test]
fn a_cross_slope_turn_holds_all_four_wheels_on_the_face_but_an_airborne_car_is_not_glued_to_it() {
    let road: DrivingSurface = serde_json::from_str(r#"{"origin_xz":[0,0],"cell_m":100,"columns":2,
       "chassis_y":[0,0,0,0],"banks":[{"slices":[{"z":0,"samples":[[0,0],[16,48]]},
       {"z":40,"samples":[[8,0],[24,48]]}]}]}"#).unwrap();
    assert!(road.is_valid());
    let mut at = [8.0, 12.0, 20.0]; // plane: Y = 3X - 0.6Z
    let mut car = Motion::default();
    car.place(at, Some(&road), None, 0.0);
    for tick in 1..=14 {
        let heading = tick as f32 * 0.06;
        let (s,c) = heading.sin_cos();
        at = car.advance(at, [at[0]+0.2*s, at[1], at[2]+0.2*c], heading, 0.05, Some(&road), 3.0, 0, &[], &[]);
        let m = car.frame(at);
        for r in [-1.5,1.5] {
            for f in [-1.5,1.5] {
                let [x,y,z] = [0,1,2].map(|k| at[k] + r*m[k] + f*m[k+8]);
                assert!((y - (3.0*x - 0.6*z)).abs() < 0.015, "wheel missed bank on turn: {x} {y} {z}");
            }
        }
    }
    car.dodge_impulse(14.0, 0.0);
    let before = at;
    at = car.advance(at, at, car.heading, 0.1, Some(&road), 3.0, 0, &[], &[]);
    assert!(at[1] > before[1] && at[1] > road.sample(at).0 + 0.8 && !car.traction());
}

#[test]
fn a_slow_rival_slips_down_the_repair_bank_despite_uphill_throttle() {
    // 044513Z: slot 2 spent 19.7 s within two metres of this point.
    let road = wildwood();
    let mut at = [238.2914, 0.0, 269.5420];
    let (floor, [dx, dz]) = road.sample(at);
    at[1] = floor;
    let heading = dx.atan2(dz);
    let (s, c) = heading.sin_cos();
    let mut car = Motion::default();
    car.place(at, Some(&road), None, heading);
    for _ in 0..16 {
        at = car.advance(at, [at[0] + 0.1*s, at[1], at[2] + 0.1*c], heading, 0.05,
            Some(&road), 3.0, 0, &[], &[]);
        assert!(at[1] >= road.sample(at).0 - 0.01, "slipped through the bank: {at:?}");
    }
    assert!(floor - at[1] > 2.0, "slow tires held the chassis on the wall: {at:?}");
}

#[test]
fn an_oblique_bank_exit_carries_its_along_face_motion_and_rotation_into_flight() {
    // 044513Z: Willow and the human passed the same lip near (250.6, 12.8,
    // 288.8). The rival lost almost all lateral motion and froze its basis for
    // half a second. Start at its last pose on the lower approach.
    let road = wildwood();
    let mut at = [251.68, 8.46, 284.00];
    let heading = -0.04375_f32;
    let (s, c) = heading.sin_cos();
    let mut car = Motion::default();
    car.place(at, Some(&road), None, heading);
    let dt = 0.05;
    let step = dt * 36.76_f32.hypot(14.91).hypot(1.61);
    for _ in 0..40 {
        at = car.advance(at, [at[0] + s*step, at[1], at[2] + c*step], heading, dt,
            Some(&road), 3.0, 0, &[], &[]);
        if car.airborne && at[1] > road.sample(at).0 + 1.0 {
            let prior = car;
            let start = at;
            at = car.advance(at, at, heading, dt, Some(&road), 3.0, 0, &[], &[]);
            assert!(car.airborne && at[2] > start[2] + 0.5, "stopped against the open lip: {start:?} -> {at:?}");
            assert!((car.vy - prior.vy + super::GRAVITY * dt).abs() < 0.02, "flight lost gravity");
            assert!((car.pitch-prior.pitch).hypot(car.roll-prior.roll) > 0.005, "attitude froze at takeoff");
            return;
        }
    }
    panic!("the oblique approach never cleared the lip: {at:?}");
}

#[test]
fn crossing_onto_a_gripping_face_cannot_stop_a_sideways_slide_in_one_pose() {
    // Expert 17, t=228.5 s: each return from the steep face to the lower face
    // erased the entire velocity in one 50 ms pose. Isolate the same transition
    // on two continuous planes, without a repair, rail or other car.
    let road: DrivingSurface = serde_json::from_str(r#"{"origin_xz":[0,0],"cell_m":100,"columns":2,
        "chassis_y":[0,0,0,0],"banks":[{"max_grip":1.5,"slices":[
        {"z":0,"samples":[[0,40],[10,20],[30,0]]},{"z":40,"samples":[[0,40],[10,20],[30,0]]}]}]}"#).unwrap();
    let mut at = [9.95, 20.10, 12.0];
    let heading = -std::f32::consts::FRAC_PI_2;
    let mut car = Motion::default();
    car.place(at, Some(&road), None, heading);
    car.coast = [2.0, 8.0];
    car.vy = -4.0;
    let dt = 0.05;
    at = car.advance(at, at, heading, dt, Some(&road), 3.0, 0, &[], &[]);
    assert!(at[0] > 10.0 && car.traction(), "did not reach the lower running face");
    let before = at;
    let along = car.coast[1];
    // Drive requests uphill with no sideways velocity. Only the surface's
    // friction can remove that component: gravity and the normal have no Z.
    at = car.advance(at, [at[0]-0.1, at[1], at[2]], heading, dt, Some(&road), 3.0, 0, &[], &[]);
    let bound = along - 1.5 * super::GRAVITY * dt / 2.0_f32.sqrt();
    assert!(car.coast[1] >= bound - 0.001 && at[2] - before[2] >= bound * dt,
        "reacquiring grip erased the slide: {before:?} -> {at:?}, vz={}", car.coast[1]);
}
