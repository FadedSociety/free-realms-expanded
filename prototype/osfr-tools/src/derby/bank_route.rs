//! A heightfield alone cannot distinguish the back of a raised bank from a ramp.
//! Sweep its exposed edges from the low side only. Wheels on the bank may ride
//! all the way to the upper lip; once support ends the normal motion solver coasts.
use super::{DrivingSurface, barriers::Contact};

impl DrivingSurface {
    pub(super) fn drive_obstruction(&self, from: [f32; 3], dir: [f32; 2], limit: f32, radius: f32) -> Option<Contact> {
        self.swept_obstruction(from, dir, limit, radius, None)
    }

    pub(super) fn swept_obstruction(&self, from: [f32; 3], dir: [f32; 2], limit: f32, radius: f32,
        coast_grade: Option<f32>) -> Option<Contact> {
        let rail = super::barriers::sweep(&self.barriers, from, dir, limit, radius);
        if self.banks.is_empty() { return rail; }
        sweep(self, from, dir, rail.as_ref().map_or(limit, |h| h.distance), radius, coast_grade).or(rail)
    }
}

fn sweep(s: &DrivingSurface, from: [f32; 3], dir: [f32; 2], limit: f32, radius: f32,
    coast_grade: Option<f32>) -> Option<Contact> {
    let [x, y, z] = from;
    let [dx, dz] = dir;
    let (ex, ez) = (x + dx * limit, z + dz * limit);
    let (xmin, xmax) = (x.min(ex) - radius, x.max(ex) + radius);
    let (zmin, zmax) = (z.min(ez) - radius, z.max(ez) + radius);
    let mut result = None;
    let mut free = limit;
    let mut edge = |[ax, ay, az]: [f32; 3], [bx, by, bz]: [f32; 3]| {
        if ax.min(bx) > xmax || ax.max(bx) < xmin { return; }
        // Oriented counterclockwise in X/Z: the supported side is to the left.
        let (tx, tz) = (bx - ax, bz - az);
        let len2 = tx * tx + tz * tz;
        let inward = tx * dz - tz * dx;
        let outside = (x - ax) * tz - (z - az) * tx;
        if inward <= 0.0 || outside < 0.0 { return; }
        let crossing = outside / inward;
        // A low airborne or skidding car has a bumper too. Sweep that footprint
        // before its centre reaches the side, even across short physics substeps.
        // A car whose centre will pass above the open lip can still clear it.
        let len = len2.sqrt();
        let at = ((outside - radius * len) / inward).max(0.0);
        if at >= free { return; }
        let along = |d| ((x + dx * d - ax) * tx + (z + dz * d - az) * tz) / len2;
        let mut t = along(at);
        // At a convex joint the padded faces do not meet, but a centre crossing
        // still enters the bank even if the projected bumper grazes a tip.
        if !(0.0..=1.0).contains(&t) {
            if crossing > limit { return; }
            t = along(crossing);
            if !(0.0..=1.0).contains(&t) { return; }
        }
        let lip = [ax + t * tx, ay + t * (by - ay), az + t * tz];
        // Ignore a flush toe and ignore cliffs below the chassis. Clearance
        // belongs only to this low-side approach, not the driveable upper face.
        if lip[1] - s.grid_sample(lip).0 <= 0.25 * radius { return; }
        let overlap = lip[1] - coast_grade.map_or(y, |g| y + crossing * g);
        if overlap <= 0.0 { return; }
        // Taper the side clearance as a flying chassis just skims the top.
        let at = if coast_grade.is_some() && overlap < radius {
            ((outside - overlap * len) / inward).max(0.0)
        } else { at };
        if at >= free { return; }
        free = at;
        result = Some(Contact { distance: at, offset: [lip[0] - x, lip[2] - z], tangent: [tx / len, tz / len] });
    };
    for bank in &s.banks {
        let slices = &bank.slices;
        let first = &slices[0];
        let last = &slices[slices.len() - 1];
        if zmax < first.z || zmin > last.z { continue; }
        let p = |[x, y]: [f32; 2], z| [x, y, z];
        for (cap, reverse) in [(first, false), (last, true)] {
            if !(zmin..=zmax).contains(&cap.z) { continue; }
            for seg in cap.samples.windows(2) {
                let (a, b) = (p(seg[0], cap.z), p(seg[1], cap.z));
                if reverse { edge(b, a); } else { edge(a, b); }
            }
        }
        let start = slices.partition_point(|r| r.z < zmin).saturating_sub(1);
        for pair in slices[start..].windows(2).take_while(|r| r[0].z <= zmax) {
            let (a, b) = (&pair[0], &pair[1]);
            edge(p(b.samples[0], b.z), p(a.samples[0], a.z));
            edge(p(a.samples[a.samples.len() - 1], a.z), p(b.samples[b.samples.len() - 1], b.z));
        }
    }
    result
}
