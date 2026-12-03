use super::*;

// Entry into the existing spherical bumper on two simultaneous linear pose steps.
// A zero entry time means the step starts touching; the caller decides if it is a new impact.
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
                // Navigation (including backing out from a different rival) is not immunity.
                // A slow entry into the outer bumper can turn into a closing ram on a later
                // step. Once paid, the same overlap cannot score again by changing attacker
                // or simply waiting out the timer. A different pair is independent.
                let pair = ordered_pair(left, right);
                let blocked = self.rival_impacts.get_mut(&pair).is_some_and(|(hit, touch)| {
                    let held = t == 0.0 && *touch == at_a;
                    let cooling = now.saturating_sub(*hit) < npc.bump_interval_ms;
                    if held || cooling { *touch = now; }
                    held || cooling
                });
                // If the step starts inside, saved incoming velocity alone is not proof:
                // the observed chords must actually converge at the start of the step.
                let closing_step = t > 0.0 || (0..3).map(|k| (pb[k] - pa[k])
                    * ((end_a[k] - from_a[k]) - (end_b[k] - from_b[k]))).sum::<f32>() > 0.0;
                if !blocked && closing_step {
                    // Credit the stronger inward velocity, not the first car to be stepped.
                    let a_stronger = (va[0] + vb[0]) * (pb[0] - pa[0])
                        + (va[2] + vb[2]) * (pb[2] - pa[2]) > 0.0;
                    let (car, other, centers, speeds) = if a_stronger {
                        (left, right, [pa, pb], [va, vb])
                    } else {
                        (right, left, [pb, pa], [vb, va])
                    };
                    if let Some(impact) = npc_ram_impact(npc, centers[0], centers[1], speeds[0], speeds[1], true) {
                        self.npc_hit(car, other, impact, centers, speeds, now, actions)?;
                        self.rival_impacts.insert(pair, (now, now));
                        continue;
                    }
                }
                // Matching speed at the outer edge is not an instruction to reverse.
                if occupied {
                    for (car, other, at) in [(left, right, pb), (right, left, pa)] {
                        let driver = &self.drivers[&car];
                        if driver.npc_target == Some(other) && !matches!(driver.driving_line, DrivingLine::Exit { .. }) {
                            self.npc_contacts.insert(car, (now, other, at));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn npc_hit(&mut self, car: ParticipantKey, other: ParticipantKey, impact: f32,
        centers: [[f32; 3]; 2], velocities: [[f32; 3]; 2], now: u64,
        actions: &mut Vec<DerbyAction>) -> Result<(), DerbyError> {
        let hit = self.apply_hit(car, other, impact.min(self.rules.max_impact), centers, velocities, now)?;
        if !hit.is_empty() {
            self.npc_bumped_ms.insert(car, now);
            actions.extend(hit);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bout() -> (DerbyService, [ParticipantKey; 3]) {
        let car = DerbyVehicleTemplate { name: vec![], definition: vec![1], unknown_flag: false,
            unknown_value_bits: 0, start_transform_bits: [0; 16] };
        let rules = DerbyRules { max_drivers: 4, ..DerbyRules::default() };
        let mut derby = DerbyService::new(1, 39, ParticipantKey(11), car, rules, vec![]).unwrap();
        derby.set_npc_driving(Some(NpcDriving { pose_interval_ms: 100, speed_mps: 10.0,
            turn_rate_deg_s: 90.0, spawn_radius_m: 0.0, bump_impact: 5.0,
            bump_interval_ms: 5_000, human_chasers: 1 })).unwrap();
        derby.fill_npcs(0).unwrap();
        derby.phase = DerbyPhase::Running;
        let mut rivals = derby.drivers.values().filter(|d| !d.state.human).map(|d| d.state.key);
        let keys = std::array::from_fn(|_| rivals.next().unwrap());
        (derby, keys)
    }

    // Feed two observed, simultaneous chassis segments to the same adjudicator as drive_npcs.
    // Do not rely on navigation picking particular opponents to exercise contact eligibility.
    fn step(derby: &mut DerbyService, cars: [(ParticipantKey, f32, f32); 2], then: u64, now: u64)
        -> Vec<(ParticipantKey, ParticipantKey)> {
        let mut ends = [None; 2];
        for (i, (key, start, end)) in cars.into_iter().enumerate() {
            let driver = derby.drivers.get_mut(&key).unwrap();
            let (from, to) = ([0.0, 0.0, start], [0.0, 0.0, end]);
            ends[i] = Some(to);
            let mut pose = driver.vehicle.grid_pose(key, now);
            pose.transform_bits[8] = 0;
            pose.transform_bits[10] = (end - start).signum().to_bits();
            pose.transform_bits[14] = end.to_bits();
            pose.vector_a_bits[2] = velocity(from, to, now - then)[2].to_bits();
            driver.previous_npc_pose = Some((then, from));
            driver.pose = Some(pose);
            driver.pose_at_ms = Some(now);
        }
        let mut actions = Vec::new();
        derby.rival_contacts(derby.npc_driving.unwrap(), &cars.map(|(k, _, _)| k), &ends,
            &[None; 2], now, &mut actions).unwrap();
        actions.iter().filter_map(|a| match decode_inner(&a.packet).unwrap() {
            DerbyMessage::VehicleHit(h) => Some((h.reporter, h.other)),
            _ => None,
        }).collect()
    }

    #[test]
    fn nose_to_nose_ram_credits_the_stronger_approach_after_an_unrelated_impact_in_either_order() {
        for reverse in [false, true] {
            let (mut derby, [a, b, c]) = bout();
            assert_eq!(step(&mut derby, [(a, -6.0, -1.5), (c, 1.5, 1.5)], 900, 1_000), [(a, c)]);
            derby.rules.max_damage_per_contact = 4; // A real AI impact can exceed the HP cap.
            // Like the observed 3 m head-on: a recent impact, but not against this rival.
            let mut cars = [(a, -4.0, -1.5), (b, 3.0, 1.5)];
            if reverse { cars.swap(0, 1); }
            assert_eq!(step(&mut derby, cars, 4_884, 4_984), [(a, b)]);
            assert_eq!(derby.driver(b).unwrap().health, derby.rules.start_health - derby.rules.max_damage_per_contact);
            assert_eq!(derby.driver(a).unwrap().health, derby.rules.start_health);
        }
    }

    #[test]
    fn closing_from_inside_the_outer_bumper_scores_once_until_the_pair_separates() {
        let (mut derby, [a, b, _]) = bout();
        assert!(step(&mut derby, [(a, -2.0, -1.99), (b, 2.0, 1.99)], 900, 1_000).is_empty());
        assert_eq!(step(&mut derby, [(a, -1.99, -1.4), (b, 1.99, 1.6)], 1_000, 1_100), [(a, b)]);
        // Break contact and return inside the pair's cooldown: the interval prevents
        // that re-entry, and expiring it while still touching cannot revive the impact.
        assert!(step(&mut derby, [(a, -1.4, -4.0), (b, 1.6, 4.0)], 1_100, 1_200).is_empty());
        assert!(step(&mut derby, [(a, -4.0, -1.6), (b, 4.0, 1.6)], 1_200, 1_300).is_empty());
        assert!(step(&mut derby, [(a, -1.6, -1.6), (b, 1.6, 1.6)], 1_300, 6_300).is_empty());
        assert!(step(&mut derby, [(a, -1.6, -1.5), (b, 1.6, 1.35)], 6_300, 6_400).is_empty());
        assert!(step(&mut derby, [(a, -1.5, -4.0), (b, 1.35, 4.0)], 6_400, 6_500).is_empty());
        assert_eq!(step(&mut derby, [(a, -4.0, -1.9), (b, 4.0, 1.1)], 6_500, 6_600), [(b, a)]);
    }
}
