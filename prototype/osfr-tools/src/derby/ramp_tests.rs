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
