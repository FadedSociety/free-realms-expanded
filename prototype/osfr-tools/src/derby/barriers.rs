//! Planar steering guides at chassis height, not a replacement for the client's collision mesh.

pub(super) type Rails = [Vec<[f32; 2]>];

pub(super) fn valid(rails: &Rails) -> bool {
    rails.len() <= 64 && rails.iter().map(Vec::len).sum::<usize>() <= 256
        && rails.iter().all(|line| line.len() >= 2
            && line.iter().flatten().all(|v| v.abs() <= 1_000_000.0)
            && line.windows(2).all(|w| w[0] != w[1]))
}

pub(super) fn separated(rails: &Rails, a: [f32; 3], b: [f32; 3]) -> bool {
    if rails.is_empty() { return false; }
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let gap = dx.hypot(dz);
    gap > 0.0 && sweep(rails, a, [dx / gap, dz / gap], gap, 0.0).is_some()
}

pub(super) struct Contact {
    pub distance: f32,
    pub offset: [f32; 2],
    pub tangent: [f32; 2],
}

/// First contact of a moving disc with a finite line (including its round ends).
/// A car already in the clearance margin may drive parallel to or away from the rail.
/// No implicit closing edge: a gap in the mapped geometry is not an invisible wall.
pub(super) fn sweep(rails: &Rails, from: [f32; 3], dir: [f32; 2], limit: f32, r: f32) -> Option<Contact> {
    let [dx, dz] = dir;
    let [x, _, z] = from;
    let ex = x + dx * limit;
    let ez = z + dz * limit;
    let mut free = limit;
    let mut result = None;
    for line in rails {
        for w in line.windows(2) {
            let ([ax, az], [bx, bz]) = (w[0], w[1]);
            if ax.min(bx) > x.max(ex) + r || ax.max(bx) < x.min(ex) - r
                || az.min(bz) > z.max(ez) + r || az.max(bz) < z.min(ez) - r { continue; }
            let len = (bx - ax).hypot(bz - az);
            let (tx, tz) = ((bx - ax) / len, (bz - az) / len);
            let (nx, nz) = (-tz, tx);
            let signed = (x - ax) * nx + (z - az) * nz;
            let normal_speed = dx * nx + dz * nz;
            let mut consider = |distance: f32, ox: f32, oz: f32, tangent: [f32; 2]| {
                if distance < free {
                    free = distance;
                    result = Some(Contact { distance, offset: [ox, oz], tangent });
                }
            };
            if signed * normal_speed < 0.0 {
                let at = ((signed.abs() - r) / normal_speed.abs()).max(0.0);
                let along = (x - ax + dx * at) * tx + (z - az + dz * at) * tz;
                if (0.0..=len).contains(&along) {
                    consider(at, ax + along * tx - x, az + along * tz - z, [tx, tz]);
                }
            }
            for [px, pz] in [w[0], w[1]] {
                let (ox, oz) = (px - x, pz - z);
                let (along_x, along_z) = (ox * dx, oz * dz);
                let projection = along_x + along_z;
                let cross = ox * dz - oz * dx;
                // Re-sweeping a normalized round-tip tangent can leave one ulp of
                // inward motion where these products cancel. It is still a slide.
                if projection > f32::EPSILON * (along_x.abs() + along_z.abs()) && cross.abs() < r {
                    let at = (projection - (r * r - cross * cross).sqrt()).max(0.0);
                    // At a round tip the contact plane is perpendicular to the
                    // radius at impact, not parallel to either incident segment.
                    let (rx, rz) = (dx * at - ox, dz * at - oz);
                    let len = rx.hypot(rz);
                    if len > 0.0 {
                        consider(at, ox, oz, [-rz / len, rx / len]);
                    }
                }
            }
        }
    }
    result
}

/// A slow nose-first impact needs room to steer, even if the goal ray is clear.
/// Keep a glancing car sliding unless the next face closes that lane too.
pub(super) fn back_out(surface: &super::DrivingSurface, from: [f32; 3], heading: f32, clearance: f32,
    forward: f32, cruise: f32) -> bool {
    if forward > 0.35 * cruise || (surface.barriers.is_empty() && surface.banks.is_empty()) { return false; }
    let (sx, sz) = heading.sin_cos();
    let r = 0.5 * clearance;
    // Once backing, open a chassis-length of space before returning to drive.
    let probe = if forward < 0.0 { clearance } else { 0.25 * r };
    let sweep = |dir, length| surface.drive_obstruction(from, dir, length, r);
    let Some(hit) = sweep([sx, sz], probe) else { return false; };
    let along = sx * hit.tangent[0] + sz * hit.tangent[1];
    if along.abs() >= std::f32::consts::FRAC_1_SQRT_2
        && sweep(hit.tangent.map(|v| v * along.signum()), r).is_none() {
        return false;
    }
    sweep([-sx, -sz], 0.25 * r).is_none()
}

/// Sweep to impact, then keep only the remaining motion in the contact plane.
/// The caller sweeps this single chord before broadcasting it to interpolating clients.
pub(super) fn slide(dir: [f32; 2], length: f32, hit: f32, tangent: [f32; 2]) -> ([f32; 2], f32) {
    let along = dir[0] * tangent[0] + dir[1] * tangent[1];
    let remaining = (length - hit) * along;
    if hit == 0.0 {
        // Use the exact face tangent rather than round-tripping it through an angle.
        return (tangent.map(|axis| axis * along.signum()), remaining.abs());
    }
    let step = [dir[0] * hit + tangent[0] * remaining, dir[1] * hit + tangent[1] * remaining];
    let length = step[0].hypot(step[1]);
    (step.map(|axis| axis / length), length)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn road(rail: Vec<[f32; 2]>) -> super::super::DrivingSurface {
        super::super::DrivingSurface { origin_xz: [0.0; 2], cell_m: 1.0, columns: 2,
            chassis_y: vec![0.0; 4], barriers: vec![rail], banks: vec![] }
    }
    #[test]
    fn a_wedged_car_can_leave_or_follow_a_rail_but_cannot_drive_through_it() {
        let rails = [vec![[-20.0, 8.0], [20.0, 8.0]]];
        let from = [0.0, 0.0, 7.5];
        assert_eq!(sweep(&rails, from, [0.0, 1.0], 6.0, 1.0).unwrap().distance, 0.0);
        assert!(sweep(&rails, from, [0.0, -1.0], 6.0, 1.0).is_none());
        assert!(sweep(&rails, from, [1.0, 0.0], 6.0, 1.0).is_none());
        let hit = sweep(&rails, [0.0; 3], [0.6, 0.8], 12.0, 1.0).unwrap();
        assert!((hit.distance - 8.75).abs() < 0.001);
    }

    #[test]
    fn a_bumper_clips_a_rail_end_but_can_pass_through_a_real_opening() {
        let rails = [vec![[-10.0, 8.0], [-2.0, 8.0]], vec![[2.0, 8.0], [10.0, 8.0]]];
        assert!(sweep(&rails, [0.0; 3], [0.0, 1.0], 20.0, 1.0).is_none());
        let hit = sweep(&rails, [1.5, 0.0, 0.0], [0.0, 1.0], 20.0, 1.0).unwrap();
        assert!(hit.distance > 7.0 && hit.distance < 7.5);
    }

    #[test]
    fn sliding_off_a_round_tip_does_not_recollide_but_turning_back_toward_it_does() {
        let rails = [vec![[-6.0, 0.0], [0.0, 0.0]]];
        let nose = [-std::f32::consts::FRAC_1_SQRT_2; 2];
        // Two recorded bumper offsets, translated to a tip at the origin.
        for [x, z] in [[1.4882202, 1.3255615], [1.9495392, -0.23690796]] {
            let from = [x, 0.0, z];
            let hit = sweep(&rails, from, nose, 0.1, 2.0).unwrap();
            let (dir, length) = slide(nose, 0.1, hit.distance, hit.tangent);
            assert!(length > 0.0 && sweep(&rails, from, dir, length, 2.0).is_none());
            let inward = [dir[0] - 0.0001, dir[1]];
            let unit = inward.map(|v| v / inward[0].hypot(inward[1]));
            assert_eq!(sweep(&rails, from, unit, length, 2.0).unwrap().distance, 0.0);
        }
    }

    #[test]
    fn a_glancing_drive_follows_the_bend_and_reaches_the_open_side() {
        use super::super::{NpcDriving, ParticipantKey, VehiclePose, steer_clear};
        let road = road(vec![[-20.0, 8.0], [0.0, 8.0], [10.0, 5.0], [16.0, 5.0]]);
        let npc = NpcDriving { pose_interval_ms: 50, speed_mps: 13.0, turn_rate_deg_s: 90.0,
            spawn_radius_m: 25.0, bump_impact: 10.0, bump_interval_ms: 5000, human_chasers: 1 };
        let mut prior = VehiclePose { key: ParticipantKey(1), transform_bits: [0; 16],
            vector_a_bits: [0; 4], vector_b_bits: [0; 4], controls_bits: [0; 3],
            flags: [0; 4], sequence: 0 };
        let mut at = [-6.0, 0.0, 6.0];
        let mut heading = std::f32::consts::FRAC_PI_3;
        let mut yaw = 0.0;
        let goal = [8.0_f32, 0.0, 14.0];
        let mut passed_end = false;
        for tick in 0..400 {
            let (dx, dz) = (goal[0] - at[0], goal[2] - at[2]);
            let gap = dx.hypot(dz);
            let (next, turn, wheel, _) = steer_clear(at, &prior, yaw, heading, dx.atan2(dz),
                0.65, 0.05, &npc, gap, 4.0, 0, Some(1), &[Some(at), Some(goal)], Some(&road));
            let (sx, sz) = (next[0] - at[0], next[2] - at[2]);
            if tick == 0 { assert!(sx > 0.0, "the first glancing impact killed all motion"); }
            assert!(sx.hypot(sz) <= 0.651, "uncommanded displacement");
            // Independent of the sweep: keep a full bumper radius from each
            // finite chord. A step is shorter than that radius.
            for segment in road.barriers[0].windows(2) {
                let ([ax, az], [bx, bz]) = (segment[0], segment[1]);
                let (x, z) = (bx - ax, bz - az);
                let t = (((next[0] - ax) * x + (next[2] - az) * z) / (x*x + z*z)).clamp(0.0, 1.0);
                assert!((next[0] - ax - t*x).hypot(next[2] - az - t*z) >= 1.999);
            }
            passed_end |= next[0] > 16.0;
            if passed_end && gap < 3.0 { return; }
            prior.controls_bits[2] = wheel.to_bits();
            yaw = turn / 0.05;
            prior.vector_a_bits = [sx / 0.05, 0.0, sz / 0.05, 1.0].map(f32::to_bits);
            at = next;
            heading += turn;
        }
        panic!("failed to clear the bent rail and resume pursuit: {at:?}");
    }

    #[test]
    fn a_wall_bound_nose_backs_and_turns_onto_the_clear_goal_lane() {
        use super::super::{NpcDriving, ParticipantKey, motion::Motion, npc_pose, steer_clear};
        let road = road(vec![[-32.0, 8.0], [32.0, 8.0]]);
        let npc = NpcDriving { pose_interval_ms: 50, speed_mps: 13.0, turn_rate_deg_s: 90.0,
            spawn_radius_m: 25.0, bump_impact: 10.0, bump_interval_ms: 5000, human_chasers: 1 };
        for side in [-1.0_f32, 1.0] {
            let mut at = [0.0, 0.0, 6.0];
            let goal = [side * 20.0, 0.0, 1.0];
            let (mut heading, mut speed) = (0.0, 0.0);
            let mut yaw = 0.0;
            let mut chassis = Motion::default();
            let mut pose = npc_pose(ParticipantKey(2), chassis.frame(at), [0.0; 3],
                [0.0; 3], 0.0, 0.0, [0; 4], 0);
            let mut forward_again = false;
            for tick in 1..=300 {
                let backing = back_out(&road, at, heading, 4.0, speed, npc.speed_mps);
                let (dx, dz) = (goal[0] - at[0], goal[2] - at[2]);
                let gap = dx.hypot(dz);
                let (next, turn, wheel, signed_speed) = steer_clear(at, &pose, yaw, heading, dx.atan2(dz),
                    if backing { -0.2 } else { 0.2 }, 0.05, &npc, gap, 4.0, 0,
                    Some(1), &[Some(at), Some(goal)], Some(&road));
                if tick == 1 {
                    assert!(next[2] < at[2] && signed_speed < 0.0, "did not back off the wall");
                    assert!(turn * side > 0.0 && turn * wheel < 0.0, "incorrect reverse lock");
                }
                assert!(next[2] <= 6.001, "cut inside the bumper clearance");
                if signed_speed > 0.0 { forward_again = true; }
                if forward_again {
                    assert!(!backing, "alternated between gears at the wall");
                    if gap < 3.0 { break; }
                }
                assert!(tick < 300, "never returned to pursuit: {next:?}");
                let velocity = [(next[0] - at[0]) / 0.05, 0.0, (next[2] - at[2]) / 0.05];
                heading += turn;
                chassis.heading = heading;
                yaw = turn / 0.05;
                pose = npc_pose(pose.key, chassis.frame(next), velocity,
                    [0.0, yaw, 0.0], signed_speed, wheel, [0; 4], tick);
                at = next;
                speed = signed_speed;
            }
        }
    }
}
