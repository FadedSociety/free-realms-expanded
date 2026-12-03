use super::*;

// Entry into the existing spherical bumper on two simultaneous linear pose steps.
// Starting inside is resting contact, not another impact, even after a damage timer expires.
pub(super) fn entry(a: [f32; 3], b: [f32; 3], end_a: [f32; 3], end_b: [f32; 3], radius: f32) -> Option<f32> {
    let r: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let dr: [f32; 3] = std::array::from_fn(|i| (end_b[i] - end_a[i]) - r[i]);
    let dot = |v: [f32; 3], w: [f32; 3]| v[0] * w[0] + v[1] * w[1] + v[2] * w[2];
    let outside = dot(r, r) - radius * radius;
    if outside <= 0.0 { return Some(0.0); }
    let closing = -dot(r, dr);
    if closing <= 0.0 { return None; }
    let discriminant = closing * closing - dot(dr, dr) * outside;
    if discriminant < 0.0 { return None; }
    let t = outside / (closing + discriminant.sqrt());
    (t <= 1.0).then_some(t)
}

pub(super) fn point(from: [f32; 3], end: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|k| from[k] + t * (end[k] - from[k]))
}

impl DerbyService {
    pub(super) fn rival_contacts(&mut self, npc: NpcDriving, keys: &[ParticipantKey], ends: &[Option<[f32; 3]>],
        incoming: &[Option<(usize, [f32; 3])>], now: u64, actions: &mut Vec<DerbyAction>) -> Result<(), DerbyError> {
        let bumper = 0.8 * self.rules.contact_radius_m;
        for (i, &left) in keys.iter().enumerate() {
            for (j, &right) in keys[..i].iter().enumerate() {
                if self.phase != DerbyPhase::Running { return Ok(()); }
                let a = &self.drivers[&left];
                let b = &self.drivers[&right];
                // Only actual driven steps; never sweep a placement, grid reset or resting wreck.
                let (Some((at_a, from_a)), Some((at_b, from_b)), Some(end_a), Some(end_b)) =
                    (a.previous_npc_pose, b.previous_npc_pose, ends[i], ends[j]) else { continue };
                if at_a != at_b || a.state.health == 0 || b.state.health == 0 { continue; }
                let Some(t) = entry(from_a, from_b, end_a, end_b, bumper) else { continue };
                let (pa, pb) = (point(from_a, end_a, t), point(from_b, end_b, t));
                if self.driving_surface.as_ref().is_some_and(|s| barriers::separated(&s.barriers, pa, pb)) { continue; }
                // A clip shortens the broadcast chord, not the velocity at impact.
                // Don't lend its speed to an unrelated crossing elsewhere in this step.
                let velocity = |car: usize, other: usize, driver: &Driver| incoming[car]
                    .filter(|(target, _)| *target == other).map_or_else(|| driver.driving_velocity(), |(_, v)| v);
                let (va, vb) = (velocity(i, j, a), velocity(j, i, b));
                let end_gap = distance_squared(end_a, end_b);
                let occupied = end_gap <= (0.6 * self.rules.contact_radius_m).powi(2)
                    || (end_gap <= bumper * bumper && (incoming[i].is_some_and(|(k, _)| k == j)
                        || incoming[j].is_some_and(|(k, _)| k == i)));
                let mut sides = [(left, right, pa, pb, va, vb), (right, left, pb, pa, vb, va)];
                // The stronger inward velocity gets the ram, not the earlier vehicle slot.
                if (va[0] + vb[0]) * (pb[0] - pa[0]) + (va[2] + vb[2]) * (pb[2] - pa[2]) <= 0.0 { sides.swap(0, 1); }
                for (car, other, from, to, speed, other_speed) in sides {
                    let driver = &self.drivers[&car];
                    if matches!(driver.driving_line, DrivingLine::Exit { .. }) { continue; }
                    let cooling = self.npc_bumped_ms.get(&car).is_some_and(|at| now.saturating_sub(*at) < npc.bump_interval_ms);
                    if t > 0.0 && !cooling && let Some(impact) = npc_ram_impact(npc, from, to, speed, other_speed, true) {
                        self.npc_hit(car, other, impact, now, actions)?;
                        break;
                    }
                    // Matching speed at the outer edge is not an instruction to reverse.
                    if occupied && driver.npc_target == Some(other) { self.npc_contacts.insert(car, (now, other, to)); }
                }
            }
        }
        Ok(())
    }

    pub(super) fn npc_hit(&mut self, car: ParticipantKey, other: ParticipantKey, impact: f32,
        now: u64, actions: &mut Vec<DerbyAction>) -> Result<(), DerbyError> {
        let hit = self.apply_hit(car, other, impact.min(self.rules.max_impact), now)?;
        if !hit.is_empty() {
            self.npc_bumped_ms.insert(car, now);
            actions.extend(hit);
        }
        Ok(())
    }
}
