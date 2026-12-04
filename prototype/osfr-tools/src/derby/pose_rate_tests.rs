use super::Motion;
use super::super::{NpcDriving, ParticipantKey, npc_pose, steer_clear};
use std::f32::consts::{FRAC_PI_2, PI};

#[test]
fn recontact_after_a_full_roll_advertises_only_the_physical_turn() {
    // Slot 1, 86609 -> 86662 ms. Flat suspension held -2π roll before bank recontact.
    let before = Motion { heading: -0.47802147, pitch: 0.0002389, roll: -6.2834635,
        ..Motion::default() };
    let after = Motion { heading: -0.41741994, pitch: 0.16806181, roll: -0.14472994, ..before };
    let dt = 0.053;
    let omega = after.angular(&before, (after.heading - before.heading) / dt, dt);
    // Independent axis-angle of the two transmitted bases / 53 ms. Instantaneous
    // Euler axes at the endpoint differ slightly from the mean axes of the chord.
    for (value, expected) in omega.into_iter().zip([-1.6724, 0.9094, -3.8198]) {
        assert!((value - expected).abs() < 0.25, "unexpected world spin: {omega:?}");
    }
}

#[test]
fn steep_chassis_roll_cannot_steer_the_next_drive_step() {
    let npc = NpcDriving { pose_interval_ms: 50, speed_mps: 13.0, turn_rate_deg_s: 90.0,
        spawn_radius_m: 25.0, bump_impact: 10.0, bump_interval_ms: 5000, human_chasers: 1 };
    let before = Motion { heading: PI - 0.01, pitch: FRAC_PI_2, ..Motion::default() };
    let after = Motion { roll: 0.5, ..before };
    let at = [0.0; 3];
    let dt = 0.05;
    let pose = npc_pose(ParticipantKey(2), after.frame(at), [0.0; 3],
        after.angular(&before, 0.0, dt), 0.0, 0.0, [0; 4], 50);
    let (_, turn, _, _) = steer_clear(at, &pose, 0.0, after.heading, -PI + 0.01,
        0.5, dt, &npc, 10.0, 2.0, 0, None, &[], None);
    assert!(turn > 0.0 && turn < 0.02, "roll drove the turn across ±π: {turn}");
}
