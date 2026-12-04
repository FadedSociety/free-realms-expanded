//! A disabled rival still falls until supported. ResetVehicle owns relocation after that cue.
use super::{Driver, DrivingSurface, VehiclePose, npc_pose, pose_position};

pub(super) fn park(pose: &mut VehiclePose) {
    pose.vector_a_bits[..3].fill(0);
    pose.vector_b_bits[..3].fill(0);
}

pub(super) fn step(driver: &mut Driver, now: u64, max_step_ms: u64, surface: Option<&DrivingSurface>,
    width: f32, slot: usize, bodies: &[Option<[f32; 3]>], reserved: &[Option<[f32; 3]>]) -> Option<VehiclePose> {
    let pose = driver.pose.as_mut()?;
    if now <= pose.sequence { return None; }
    let motion = &mut driver.motion;
    if motion.airborne {
        let from = pose_position(pose)?;
        let dt = (now - pose.sequence).min(max_step_ms) as f32 * 0.001;
        let before = *motion;
        let at = motion.advance(from, from, motion.heading, dt, surface, width, slot, bodies, reserved);
        *pose = npc_pose(pose.key, motion.frame(at), motion.velocity(&before, [0.0; 3]),
            motion.angular(&before, 0.0, dt), 0.0, 0.0, [0; 4], now);
        if !motion.airborne { park(pose); }
    } else {
        pose.sequence = now;
    }
    driver.pose_at_ms = Some(now);
    Some(*pose)
}
