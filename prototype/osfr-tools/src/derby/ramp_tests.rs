use super::super::{DerbyPickup, DerbyRules, DrivingSurface, PickupKind};
use super::Motion;

fn wildwood() -> DrivingSurface {
    let mut rows: serde_json::Value = serde_json::from_str(include_str!("../../data/content/derby_rows.json")).unwrap();
    serde_json::from_value(rows["driving_surfaces"]["sg_dm_arena"].take()).unwrap()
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
        for _ in 0..80 {
            at = car.advance(at, [at[0] - 0.30, at[1], z], heading, 0.05,
                Some(&road), 0.6 * rules.contact_radius_m, 0, &[], &[]);
            if (at[0] - x).abs() < 0.2 {
                // Placed racing-bowl collision yields lower chassis heights 10.58/10.40 m;
                // its opposite-facing ceiling is above 22 m. 34/5 row 2 is the forward axis.
                let fy = car.frame(at)[9];
                assert!((at[1] - 10.5).abs() < 0.8 && fy > 0.30 && car.traction(),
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
        for _ in 0..160 {
            at = car.advance(at, [at[0] - 0.40, at[1], z], heading, 0.05, Some(&road), 3.0, 0, &[], &[]);
            if at[0] <= 237.01 {
                let m = car.frame(at);
                let dot = |axis: &[f32]| axis.iter().zip(normal).map(|(x, n)| x * n).sum::<f32>();
                assert!(car.traction() && (at[1] - h).abs() < 0.75, "failed upper climb at {at:?}");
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
