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
    pub tangent: f32,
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
            let mut consider = |distance: f32, ox: f32, oz: f32| {
                if distance < free {
                    free = distance;
                    result = Some(Contact { distance, offset: [ox, oz], tangent: tx.atan2(tz) });
                }
            };
            if signed * normal_speed < 0.0 {
                let at = ((signed.abs() - r) / normal_speed.abs()).max(0.0);
                let along = (x - ax + dx * at) * tx + (z - az + dz * at) * tz;
                if (0.0..=len).contains(&along) {
                    consider(at, ax + along * tx - x, az + along * tz - z);
                }
            }
            for [px, pz] in [w[0], w[1]] {
                let (ox, oz) = (px - x, pz - z);
                let projection = ox * dx + oz * dz;
                let cross = ox * dz - oz * dx;
                if projection > 0.0 && cross.abs() < r {
                    consider((projection - (r * r - cross * cross).sqrt()).max(0.0), ox, oz);
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
