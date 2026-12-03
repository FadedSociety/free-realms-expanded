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
            // The maximum boost grade is not a wall: a kart can coast up the
            // last bank into pickup range. Leave shoulder selection and traction
            // to the same road solver used for every other driving goal.
            if self.driving_surface.as_deref().is_some_and(|s| barriers::separated(&s.barriers, from, to)) { continue; }
            best = Some((d2, to));
        }
        best.map(|(_, to)| to)
    }
}
