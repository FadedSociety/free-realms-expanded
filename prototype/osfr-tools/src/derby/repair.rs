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
            let to = std::array::from_fn(|k| f32::from_bits(pickup.position_bits[k]));
            let d2 = distance_squared(from, to);
            if best.is_some_and(|(cost, _)| cost <= d2) { continue; }
            let height = self.driving_surface.as_ref().map_or(from[1], |s| s.sample(to).0);
            if (height - to[1]).abs() > self.rules.pickup_radius { continue; }
            let approach = match self.driving_surface.as_deref() {
                Some(s) if !s.banks.is_empty() => {
                    let Some(route) = bank_approach(s, from, to, 0.4 * self.rules.contact_radius_m) else { continue };
                    route
                }
                Some(s) if barriers::separated(&s.barriers, from, to) => continue,
                _ => (d2, to),
            };
            if best.is_none_or(|(cost, _)| approach.0 < cost) { best = Some(approach); }
        }
        best.map(|(_, to)| to)
    }
}

// A driver in the centre passage can see a repair spot on the bank but not
// drive straight through the building's end wall to it. Route to a clear toe,
// never to the high back of the lip or a pickup behind an unrelated rail.
fn bank_approach(s: &DrivingSurface, from: [f32; 3], goal: [f32; 3], bumper: f32) -> Option<(f32, [f32; 3])> {
    let clear = |a: [f32; 3], b: [f32; 3]| {
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let len = dx.hypot(dz);
        len == 0.0 || s.drive_obstruction(a, [dx / len, dz / len], len, bumper).is_none()
    };
    if clear(from, goal) { return Some((distance_squared(from, goal), goal)); }
    let bank = s.banks.iter().find(|bank| bank.sample(goal[0], goal[2]).is_some())?;
    let rows = &bank.slices;
    let near = rows.partition_point(|r| r.z < goal[2]).min(rows.len() - 1);
    let mut best = None;
    for slice in [&rows[0], &rows[near], &rows[rows.len() - 1]] {
        for (end, side) in [(slice.samples[0], -1.0), (slice.samples[slice.samples.len() - 1], 1.0)] {
            let toe = [end[0], end[1], slice.z];
            if end[1] - s.grid_sample(toe).0 > 0.25 * bumper { continue; }
            // Give the entire chassis room to turn onto the supported face.
            let mut entry = [toe[0] + side * 2.0 * bumper, toe[1], toe[2]];
            entry[1] = s.sample(entry).0;
            let cost = (distance_squared(from, entry).sqrt() + distance_squared(entry, goal).sqrt()).powi(2);
            if best.is_none_or(|(before, _)| cost < before) && clear(from, entry) && clear(entry, goal) {
                best = Some((cost, entry));
            }
        }
    }
    best
}
