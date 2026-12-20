use super::*;

impl DerbyService {
    /// A wounded driver can know the arena's pickup spots but cannot claim an absent
    /// turn or heal from a spot on a different floor. The existing tick owns collection.
    pub(super) fn repair_goal(&self, driver: &Driver, from: [f32; 3]) -> Option<[f32; 3]> {
        let hp = driver.state.health;
        if hp == 0 || hp >= self.rules.start_health || self.rules.health_pickup == 0
            || u64::from(hp) * 100 > u64::from(self.rules.start_health) * u64::from(self.tactics.repair_seek_health_pct)
            || driver.recovery.is_some() || !driver.motion.traction() { return None; }
        let mut best = None;
        for pickup in self.pickups.values().filter(|p| p.kind == PickupKind::Health) {
            let to = pickup.position();
            let d2 = distance_squared(from, to);
            if best.is_some_and(|(cost, _)| cost <= d2) { continue; }
            let height = self.driving_surface.as_ref().map_or(from[1], |s| s.sample(to).0);
            if (height - to[1]).abs() > self.rules.pickup_radius { continue; }
            let approach = match self.driving_surface.as_deref() {
                Some(s) if !s.banks.is_empty() || !s.barriers.is_empty() => {
                    let Some(route) = repair_approach(s, from, to, 0.4 * self.rules.contact_radius_m) else { continue };
                    route
                }
                _ => (d2, to),
            };
            if best.is_none_or(|(cost, _)| approach.0 < cost) { best = Some(approach); }
        }
        best.map(|(_, to)| to)
    }

    /// (R) A reactive driver may adjust a live approach for protection or a refill.
    /// Keep the original opponent; reassess the floor every step, including after a theft.
    pub(super) fn supply_on_run(&self, driver: &Driver, from: [f32; 3], target: [f32; 3],
        now: u64, cruise: f32) -> Option<[f32; 3]> {
        let state = &driver.state;
        if state.ultimate_until_ms.is_some_and(|end| end > now) { return None; }
        let shield = self.rules.shield_duration_ms > 0 && !state.shield_until_ms.is_some_and(|end| end > now);
        let boost = state.boost < self.rules.boost_pickup.min(0.75 * driver.motor.drain)
            && u64::from(state.health) * 100 > u64::from(self.rules.start_health) * u64::from(self.tactics.repair_seek_health_pct);
        if !shield && !boost { return None; }
        let speed = driver.sim_speed.max(cruise);
        let reach = speed * f32::from(self.tactics.reaction_window_ms) * 0.001;
        let (dx, dz) = (target[0] - from[0], target[2] - from[2]);
        let gap = dx.hypot(dz);
        let [fx, fz] = driver.facing_xz();
        let surface = self.driving_surface.as_deref();
        self.pickups.values().filter_map(|pickup| {
            match pickup.kind {
                PickupKind::Shield if shield => {}
                PickupKind::Boost if boost => {}
                _ => return None,
            }
            let at = pickup.position();
            let (x, z) = (at[0] - from[0], at[2] - from[2]);
            let distance = x.hypot(z);
            if distance > reach || distance + self.rules.contact_radius_m >= gap
                || x * fx + z * fz <= 0.0 || x * dx + z * dz <= 0.85 * gap * distance
                || (pickup.kind == PickupKind::Boost &&
                    state.boost + driver.motor.refill * distance / speed >= self.rules.boost_pickup)
                || (surface.map_or(from[1], |s| s.sample(at).0) - at[1]).abs() > self.rules.pickup_radius
                || surface.is_some_and(|s| !clear(s, from, at, 0.4 * self.rules.contact_radius_m))
            { return None; }
            Some((distance, at))
        }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, at)| at)
    }
}

fn clear(s: &DrivingSurface, a: [f32; 3], b: [f32; 3], bumper: f32) -> bool {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let len = dx.hypot(dz);
    len == 0.0 || s.drive_obstruction(a, [dx / len, dz / len], len, bumper).is_none()
}

// A driver in the centre passage can see a repair spot on the bank but not
// drive straight through the building's end wall to it. Route to a clear toe,
// never to the high back of the lip or a pickup behind an unrelated rail.
fn repair_approach(s: &DrivingSurface, from: [f32; 3], goal: [f32; 3], bumper: f32) -> Option<(f32, [f32; 3])> {
    if clear(s, from, goal, bumper) { return Some((distance_squared(from, goal), goal)); }
    let mut best = None;
    let mut consider = |mut entry: [f32; 3]| {
        entry[1] = s.sample(entry).0;
        let cost = (distance_squared(from, entry).sqrt() + distance_squared(entry, goal).sqrt()).powi(2);
        if best.is_none_or(|(before, _)| cost < before)
            && clear(s, from, entry, bumper) && clear(s, entry, goal, bumper)
        {
            best = Some((cost, entry));
        }
    };
    let Some(bank) = s.banks.iter().find(|bank| bank.sample(goal[0], goal[2]).is_some()) else {
        // Try a chassis-length beyond each open rail tip. A closed facade or
        // a rail spanning the surveyed road has no known way around its ends.
        let rows = s.chassis_y.len() / s.columns;
        for rail in s.barriers.iter().filter(|line| line.first() != line.last()) {
            let last = rail.len() - 1;
            for ([x, z], [ax, az]) in [(rail[0], rail[1]), (rail[last], rail[last - 1])] {
                let scale = 2.0 * bumper / (x - ax).hypot(z - az);
                let entry = [x + (x - ax) * scale, 0.0, z + (z - az) * scale];
                if [(0, 0, s.columns), (2, 1, rows)].iter().all(|&(axis, index, cells)| {
                    let d = entry[axis] - s.origin_xz[index];
                    d >= bumper && d + bumper <= (cells - 1) as f32 * s.cell_m
                }) {
                    consider(entry);
                }
            }
        }
        return best;
    };
    let rows = &bank.slices;
    let near = rows.partition_point(|r| r.z < goal[2]).min(rows.len() - 1);
    for slice in [&rows[0], &rows[near], &rows[rows.len() - 1]] {
        for (end, side) in [(slice.samples[0], -1.0), (slice.samples[slice.samples.len() - 1], 1.0)] {
            let toe = [end[0], end[1], slice.z];
            if end[1] - s.grid_sample(toe).0 > 0.25 * bumper { continue; }
            // Give the entire chassis room to turn onto the supported face.
            consider([toe[0] + side * 2.0 * bumper, toe[1], toe[2]]);
        }
    }
    best
}
