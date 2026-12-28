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
    // Never sweep against a parked car's location before it was observed there.
    pub(super) fn parked_contact(&mut self, keys: [ParticipantKey; 2], from: [f32; 3], end: [f32; 3],
        parked: [f32; 3], v: [f32; 3], [start, stop]: [u64; 2], parked_at: u64) {
        let lo = start.max(parked_at);
        if lo < stop {
            let from = point(from, end, (lo - start) as f32 / (stop - start) as f32);
            self.solid_contact(keys, [from, parked], [end, parked], [v, [0.0; 3]], [lo, stop]);
        }
    }

    // Position/time evidence, not an outer-band score, establishes a physical entry.
    // Use the entry normal even when fast karts have passed one another by the end.
    fn solid_contact(&mut self, keys: [ParticipantKey; 2], from: [[f32; 3]; 2], end: [[f32; 3]; 2],
        v: [[f32; 3]; 2], [start, stop]: [u64; 2]) {
        let width = 0.6 * self.rules.contact_radius_m;
        // Same geometric tolerance as the suspension: a clipped world-space f32
        // endpoint can round a few micrometres outside its own intersection.
        let Some(t) = entry(from[0], from[1], end[0], end[1], width + 0.0001) else { return };
        if t == 0.0 { return; } // pressing against a chassis isn't a fresh impact
        let stamp = start + ((stop - start) as f32 * t).round() as u64;
        let pair = ordered_pair(keys[0], keys[1]);
        // Either observer can finish an overlapping interval more than once. A
        // genuinely separated new approach needn't wait out the scoring cooldown.
        if self.solid_times.get(&pair).is_some_and(|&last| start < last || stamp <= last) { return; }
        let p = [0, 1].map(|i| point(from[i], end[i], t));
        if self.driving_surface.as_ref().is_some_and(|s| barriers::separated(&s.barriers, p[0], p[1]))
            || !self.plausible_approach(keys, v) { return; }
        self.solid_times.insert(pair, stamp);
        for i in 0..2 {
            if let Some(d) = self.drivers.get_mut(&keys[i]) {
                let heading = d.motion.heading;
                motion::impact(d, p[i], p[1-i], v[i], v[1-i], heading, width);
            }
        }
    }

    fn plausible_approach(&self, keys: [ParticipantKey; 2], v: [[f32; 3]; 2]) -> bool {
        // Packet bursts and relocations are not additional energy in either direction.
        let limit = self.pose_guard.map_or(65.0, |(speed, _)| speed);
        (0..2).all(|i| !self.drivers[&keys[i]].state.human
            || v[i].iter().map(|x| x * x).sum::<f32>() <= limit * limit)
    }

    // A client report and a server sweep can describe the same impact in either order.
    // Rearm after a position actually clears the bumper, never on time alone.
    pub(super) fn observe_separation(&mut self, key: ParticipantKey, at: [f32; 3]) {
        for (&(a, b), (_, touch)) in &mut self.contact_times {
            let other = if a == key { b } else if b == key { a } else { continue };
            if touch.is_none() { continue; }
            let Some(driver) = self.drivers.get(&other) else { continue };
            // Two server karts use aligned swept steps instead, not two asynchronously updated poses.
            if (driver.state.human || self.drivers[&key].state.human)
                && driver.pose.as_ref().and_then(pose_position).is_some_and(|p|
                    distance_squared(at, p) > self.rules.contact_radius_m.powi(2)) {
                *touch = None;
            }
        }
    }

    /// Reconstructed closing-force curve shared by native reports and simulated contacts.
    /// Return impulse and whether both front panels were struck.
    pub(super) fn measured_impact(&self, keys: [ParticipantKey; 2], p: [[f32; 3]; 2], v: [[f32; 3]; 2])
        -> Option<(f32, bool)> {
        if !self.plausible_approach(keys, v) { return None; }
        let (x, z) = (p[1][0] - p[0][0], p[1][2] - p[0][2]);
        let gap = x.hypot(z);
        if gap <= f32::EPSILON { return None; }
        // Without a driving row use the shipped reference, bounded by the room's impact units.
        let (cruise, reference) = self.npc_driving.filter(|n| n.speed_mps > 0.0).map_or(
            (13.0, 500.0_f32.min(self.rules.max_impact * 0.25)), |n| (n.speed_mps, n.bump_impact));
        let (nx, nz) = (x / gap, z / gap);
        let inward = [v[0][0] * nx + v[0][2] * nz, -(v[1][0] * nx + v[1][2] * nz)];
        let closure = (inward[0] + inward[1]) / cruise;
        if inward[0] <= 0.0 || closure < 0.2 { return None; }
        // Original 21411: two incoming fronts, both health rows lose 10. Mirrored
        // hit packets alone aren't proof of reciprocal damage (20505: only rear loses 42).
        let mutual = distance_squared(p[0], p[1]) <= self.rules.contact_radius_m.powi(2) && (0..2).all(|i| {
            let [fx, fz] = self.drivers[&keys[i]].facing_xz();
            let sign = if i == 0 { 1.0 } else { -1.0 };
            inward[i] >= 0.2 * cruise && sign * (fx * nx + fz * nz) > (fx * nz - fz * nx).abs()
        });
        (mutual || inward[0] >= inward[1])
            .then(|| ((reference * closure.min(2.0).powi(2)).min(self.rules.max_impact), mutual))
    }

    // A sampled human and a driven rival need not finish their steps together. Intersect
    // their *times* first. Two paths through the same spot at different times are a miss.
    fn mixed_contact(&mut self, human: ParticipantKey, rival: ParticipantKey, now: u64,
        actions: &mut Vec<DerbyAction>) -> Result<(), DerbyError> {
        let h = &self.drivers[&human];
        let r = &self.drivers[&rival];
        if h.state.health == 0 || r.state.health == 0 || h.recovery.is_some() || r.recovery.is_some()
            || self.pose_jumps.get(&human).is_some_and(|until| *until > now) { return Ok(()); }
        let (Some((h0, a)), Some(h1), Some(b), Some((r0, c)), Some(r1), Some(d)) =
            (h.human_contact_origin, h.pose_at_ms, h.pose.as_ref().and_then(pose_position),
             r.previous_npc_pose, r.pose_at_ms, r.pose.as_ref().and_then(pose_position))
            else { return Ok(()) };
        let (lo, hi) = (h0.max(r0), h1.min(r1));
        let window = NPC_CONTACT_WINDOW_MS.min(self.rules.max_pose_age_ms);
        if lo >= hi || h1 - h0 > window || r1 - r0 > window || now.saturating_sub(hi) > window {
            return Ok(());
        }
        let at = |from, to, start: u64, end: u64, t: u64|
            point(from, to, (t - start) as f32 / (end - start) as f32);
        let (a0, a1) = (at(a, b, h0, h1, lo), at(a, b, h0, h1, hi));
        let (b0, b1) = (at(c, d, r0, r1, lo), at(c, d, r0, r1, hi));
        let radius = self.rules.contact_radius_m;
        let va = velocity(a, b, h1 - h0);
        let chord = velocity(c, d, r1 - r0);
        let approach = r.npc_contact_approach.filter(|(target, _)| *target == human).map_or(chord, |(_, v)| v);
        self.solid_contact([human, rival], [a0, b0], [a1, b1], [va, approach], [lo, hi]);
        let Some(mut t) = entry(a0, b0, a1, b1, 0.8 * radius) else { return Ok(()) };
        if t == 0.0 {
            // An observation starting inside the outer band must actually reach the
            // solid bumper. Merely pressing against an already overlapping chassis isn't a ram.
            let Some(inner) = entry(a0, b0, a1, b1, 0.6 * radius) else { return Ok(()) };
            if inner == 0.0 { return Ok(()); }
            t = inner;
        }
        let (pa, pb) = (point(a0, a1, t), point(b0, b1, t));
        let (dx, dy, dz) = (pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]);
        let (vx, vz) = (va[0] - chord[0], va[2] - chord[2]);
        // Without a native impact, require a primarily closing (not grazing or
        // vertically stacked) encounter on the observed chords, even if braking clipped one.
        if dx.hypot(dz) < dy.abs() || vx * dx + vz * dz <= (vx * dz - vz * dx).abs()
            || self.driving_surface.as_ref().is_some_and(|s| barriers::separated(&s.barriers, pa, pb))
        { return Ok(()); }
        let at = lo + ((hi - lo) as f32 * t).round() as u64;
        if !self.blocked_mixed_entry(human, rival, at, now, distance_squared(a1, b1)) {
            self.driven_pair_hit([human, rival], [pa, pb], [va, approach], now, actions)?;
        }
        Ok(())
    }

    // The human observation can finish after the rival's last completed step, or vice versa.
    // Reconsider only their common witnessed interval, with the same pair latch as a 34/16.
    pub(super) fn human_contacts(&mut self, human: ParticipantKey, now: u64, actions: &mut Vec<DerbyAction>)
        -> Result<(), DerbyError> {
        if self.npc_driving.is_none() { return Ok(()); }
        let mut rivals = [human; MAX_DERBY_DRIVERS];
        let mut count = 0;
        for (&key, driver) in &self.drivers {
            if driver.previous_npc_pose.is_some() { rivals[count] = key; count += 1; }
        }
        for &rival in &rivals[..count] {
            if self.phase != DerbyPhase::Running { break; }
            self.mixed_contact(human, rival, now, actions)?;
        }
        Ok(())
    }

    // Pair cooldown is measured against the observed contact, not the later packet/tick
    // that finally completed both segments. A blocked re-entry held through its cooldown
    // cannot turn into a fresh impact merely by submitting another pose.
    fn blocked_mixed_entry(&mut self, human: ParticipantKey, rival: ParticipantKey,
        at: u64, now: u64, end_gap: f32) -> bool {
        self.contact_times.get_mut(&ordered_pair(human, rival)).is_some_and(|(prev, touch)| {
            if at <= *prev || touch.is_some() { return true; }
            if at - *prev >= self.rules.contact_cooldown_ms { return false; }
            if end_gap <= self.rules.contact_radius_m.powi(2) { *touch = Some(now); }
            true
        })
    }

    fn driven_pair_hit(&mut self, mut keys: [ParticipantKey; 2], mut p: [[f32; 3]; 2],
        mut v: [[f32; 3]; 2], now: u64, actions: &mut Vec<DerbyAction>) -> Result<bool, DerbyError> {
        // Credit the stronger inward velocity, independent of pursuit and iteration order.
        if (v[0][0] + v[1][0]) * (p[1][0] - p[0][0])
            + (v[0][2] + v[1][2]) * (p[1][2] - p[0][2]) <= 0.0 {
            keys.swap(0, 1); p.swap(0, 1); v.swap(0, 1);
        }
        let Some(impact) = self.measured_impact(keys, p, v) else { return Ok(false) };
        self.npc_hit(keys[0], keys[1], impact, p, now, actions)?;
        Ok(true)
    }

    pub(super) fn rival_contacts(&mut self, keys: &[ParticipantKey], ends: &[Option<[f32; 3]>],
        incoming: &[Option<(usize, [f32; 3])>], now: u64, actions: &mut Vec<DerbyAction>) -> Result<(), DerbyError> {
        let bumper = 0.8 * self.rules.contact_radius_m;
        for (i, &left) in keys.iter().enumerate() {
            for (j, &right) in keys[..i].iter().enumerate() {
                if self.phase != DerbyPhase::Running { return Ok(()); }
                let a = &self.drivers[&left];
                let b = &self.drivers[&right];
                if a.state.human != b.state.human {
                    let (h, r) = if a.state.human { (left, right) } else { (right, left) };
                    self.mixed_contact(h, r, now, actions)?;
                    continue;
                }
                // Only actual driven steps; never sweep a placement, grid reset or resting wreck.
                let (Some((at_a, from_a)), Some((at_b, from_b)), Some(end_a), Some(end_b)) =
                    (a.previous_npc_pose, b.previous_npc_pose, ends[i], ends[j]) else { continue };
                if at_a != at_b || a.state.health == 0 || b.state.health == 0 { continue; }
                let Some(t) = entry(from_a, from_b, end_a, end_b, bumper) else { continue };
                let (pa, pb) = (point(from_a, end_a, t), point(from_b, end_b, t));
                if self.driving_surface.as_ref().is_some_and(|s| barriers::separated(&s.barriers, pa, pb)) { continue; }
                // A clip shortens the broadcast chord, not the velocity at impact.
                // Don't lend its speed to an unrelated crossing elsewhere in this step.
                let approach = |car: usize, other: usize, from, to| incoming[car]
                    .filter(|(target, _)| *target == other)
                    .map_or_else(|| velocity(from, to, now - at_a), |(_, v)| v);
                let (va, vb) = (approach(i, j, from_a, end_a), approach(j, i, from_b, end_b));
                self.solid_contact([left, right], [from_a, from_b], [end_a, end_b], [va, vb], [at_a, now]);
                let end_gap = distance_squared(end_a, end_b);
                let occupied = end_gap <= (0.6 * self.rules.contact_radius_m).powi(2)
                    || (end_gap <= bumper * bumper && (incoming[i].is_some_and(|(k, _)| k == j)
                        || incoming[j].is_some_and(|(k, _)| k == i)));
                // Navigation (including backing out from a different rival) is not immunity.
                // A slow entry into the outer bumper can turn into a closing ram on a later
                // step. Once paid, the same overlap cannot score again by changing attacker
                // or simply waiting out the timer. A different pair is independent.
                let pair = ordered_pair(left, right);
                let blocked = self.contact_times.get_mut(&pair).is_some_and(|(hit, touch)| {
                    let held = t == 0.0 && *touch == Some(at_a);
                    let cooling = now.saturating_sub(*hit) < self.rules.contact_cooldown_ms;
                    if held || cooling { *touch = Some(now); }
                    held || cooling
                });
                // If the step starts inside, saved incoming velocity alone is not proof:
                // the observed chords must actually converge at the start of the step.
                let closing_step = t > 0.0 || (0..3).map(|k| (pb[k] - pa[k])
                    * ((end_a[k] - from_a[k]) - (end_b[k] - from_b[k]))).sum::<f32>() > 0.0;
                if !blocked && closing_step
                    && self.driven_pair_hit([left, right], [pa, pb], [va, vb], now, actions)? {
                    continue;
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

    pub(super) fn npc_hit(&mut self, car: ParticipantKey, other: ParticipantKey, impact: (f32, bool),
        centers: [[f32; 3]; 2], now: u64,
        actions: &mut Vec<DerbyAction>) -> Result<(), DerbyError> {
        let hit = self.apply_hit(car, other, impact, centers, now)?;
        if !hit.is_empty() {
            if !self.drivers[&car].state.human { self.npc_bumped_ms.insert(car, now); }
            actions.extend(hit);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn bout() -> (DerbyService, [ParticipantKey; 3]) {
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
        step_with_approach(derby, cars, then, now, [None; 2])
    }

    fn step_with_approach(derby: &mut DerbyService, cars: [(ParticipantKey, f32, f32); 2],
        then: u64, now: u64, incoming: [Option<(usize, [f32; 3])>; 2]) -> Vec<(ParticipantKey, ParticipantKey)> {
        let mut ends = [None; 2];
        for (i, (key, start, end)) in cars.into_iter().enumerate() {
            let driver = derby.drivers.get_mut(&key).unwrap();
            let (from, to) = ([0.0, 0.0, start], [0.0, 0.0, end]);
            ends[i] = Some(to);
            let mut pose = driver.vehicle.grid_pose(key, now);
            pose.transform_bits[8] = 0;
            pose.transform_bits[10] = (end - start).signum().to_bits();
            pose.transform_bits[14] = end.to_bits();
            // A real coasting car clipped by the opposing chassis reports its outgoing
            // (stopped) velocity. The adjudicator must use the observed approach instead.
            pose.vector_a_bits = [0; 4];
            driver.previous_npc_pose = Some((then, from));
            driver.pose = Some(pose);
            driver.pose_at_ms = Some(now);
        }
        let mut actions = Vec::new();
        derby.rival_contacts(&cars.map(|(k, _, _)| k), &ends,
            &incoming, now, &mut actions).unwrap();
        let mut reports = actions.iter().filter_map(|a| match decode_inner(&a.packet).unwrap() {
            DerbyMessage::VehicleHit(h) => Some(h),
            _ => None,
        });
        let mut contacts = Vec::new();
        while let Some(h) = reports.next() {
            assert_eq!(reports.next(), Some(VehicleHitReport {
                reporter: h.other, other: h.reporter, impact_bits: h.impact_bits,
            }));
            contacts.push((h.reporter, h.other));
        }
        contacts
    }

    #[test]
    fn a_score_in_the_outer_band_does_not_consume_the_next_steps_fast_bumper_crossing() {
        let (mut derby, [a, b, _]) = bout();
        derby.drivers.get_mut(&b).unwrap().motion.place([0.0; 3], None, None, 0.0);
        assert_eq!(step(&mut derby, [(a,-6.5,-3.75),(b,0.0,0.0)], 1_000, 1_100), [(a,b)]);
        let hp = derby.driver(b).unwrap().health;
        assert!(hp < derby.rules.start_health && derby.drivers[&b].motion.forward_speed() == 0.0);
        // Both endpoints are clear of the solid. The entry on the inside of
        // this segment shoves +Z, not -Z from the attacker's final position.
        assert!(step(&mut derby, [(a,-3.75,4.0),(b,0.0,0.0)], 1_100, 1_300).is_empty());
        assert_eq!(derby.driver(b).unwrap().health, hp, "no second payment");
        let m = &mut derby.drivers.get_mut(&b).unwrap().motion;
        let pos = m.advance([0.0;3], [0.0;3], 0.0, 0.05, None, 3.0, 1, &[], &[]);
        assert!(pos[2] > 0.5 && pos[1] == 0.0, "centred solid hit should shove, not pop: {pos:?}");
    }

    #[test]
    fn two_braking_fronts_use_their_own_pre_clip_speed_not_a_third_cars() {
        for paired in [false, true] {
            let (mut derby, [a, b, _]) = bout();
            // Both noses stop at the solid bumper; just 6 cm of each 100 ms chord
            // remains. Only the approach clipped by this particular target counts.
            let hits = step_with_approach(&mut derby, [(a, -1.56, -1.5), (b, 1.56, 1.5)], 900, 1_000,
                [Some((if paired { 1 } else { 2 }, [0.0, 0.0, 25.0])),
                 Some((if paired { 0 } else { 2 }, [0.0, 0.0, -20.0]))]);
            assert_eq!(hits.len(), usize::from(paired));
            for k in [a,b] { assert_eq!(derby.driver(k).unwrap().damage_received > 0, paired); }
        }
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
            assert_eq!(derby.driver(a).unwrap().health, derby.rules.start_health - derby.rules.max_damage_per_contact);
        }
    }

    #[test]
    fn a_separated_pair_can_ram_again_before_the_navigation_timer_expires() {
        let (mut derby, [a, b, _]) = bout();
        assert_eq!(step(&mut derby, [(a, -5.0, -1.5), (b, 1.5, 1.5)], 900, 1_000), [(a, b)]);
        let hp = derby.driver(b).unwrap().health;
        assert!(step(&mut derby, [(a, -1.5, -5.0), (b, 1.5, 5.0)], 1_000, 1_100).is_empty());
        assert_eq!(step(&mut derby, [(a, -5.0, -1.5), (b, 5.0, 1.5)], 4_400, 4_500).len(), 1);
        assert!(derby.driver(b).unwrap().health < hp && derby.driver(a).unwrap().health < derby.rules.start_health);
    }

    #[test]
    fn a_recovering_co_leader_gives_up_the_crown_on_release() {
        // Wildwood 31893 -> 32848/32898: two cars at 3, the wreck returns at
        // 2, and only then is the other 3-point driver announced as leader.
        let (mut derby, [a, b, c]) = bout();
        derby.npc_driving = None;
        derby.rules.respawn_delay_ms = 5_000;
        derby.drivers.get_mut(&c).unwrap().state.score = 3;
        let victim = &mut derby.drivers.get_mut(&b).unwrap().state;
        victim.score = 3;
        victim.health = 1;
        let hit = derby.apply_hit(a, b, (5.0, false), [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]], 1_000).unwrap();
        let crown = encode_inner(&DerbyMessage::Announcer {
            kind: 1, sub_kind: 0, first: c, second: ParticipantKey(0),
        }).unwrap();
        assert!(!hit.iter().any(|a| a.packet == crown));
        assert_eq!(derby.driver(a).unwrap().score, 2);
        assert!(!derby.tick(5_000).unwrap().iter().any(|a| a.packet == crown));
        let release = derby.tick(6_000).unwrap();
        assert_eq!(derby.driver(b).unwrap().score, 2);
        assert_eq!(release.last().unwrap().packet, crown);
    }

    #[test]
    fn opposing_knockouts_are_settled_before_either_score_can_finish_the_match() {
        let (mut derby, [a, b, _]) = bout();
        for key in [a, b] { derby.drivers.get_mut(&key).unwrap().state.health = 1; }
        derby.rules.score_target = Some(1);
        assert_eq!(step(&mut derby, [(a, -4.0, -1.5), (b, 3.5, 1.5)], 900, 1_000).len(), 1);
        for key in [a, b] {
            let d = derby.driver(key).unwrap();
            assert_eq!((d.health, d.knockouts_made, d.knockouts_taken, d.score), (0, 1, 1, 1));
        }
        assert_eq!(derby.phase(), DerbyPhase::Results);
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

#[cfg(test)]
mod mixed_tests {
    use super::*;

    // Two real pose observations, in receipt order, and one server-driven chord.
    // Neither driver's pursuit target is the other. A held 34/16 is not needed.
    fn crossing(human_z: [f32; 2], human_time: [u64; 2], rival_z: [f32; 2], rival_time: [u64; 2],
        offset: [f32; 2], shield: bool) -> (DerbyService, ParticipantKey, ParticipantKey, Vec<DerbyAction>) {
        let (mut derby, [rival, _, _]) = super::tests::bout();
        let human = *derby.humans.first().unwrap();
        let pose = |key, x: f32, y: f32, z: f32, facing: f32, t| {
            let mut p = derby.drivers[&key].vehicle.grid_pose(key, t);
            p.transform_bits[8] = 0;
            p.transform_bits[10] = facing.to_bits();
            p.transform_bits[12..15].copy_from_slice(&[x,y,z].map(f32::to_bits));
            p
        };
        let [open, close] = [0,1].map(|i| pose(human, offset[0], offset[1], human_z[i], 1.0, human_time[i]));
        let driver_pose = pose(rival, 0.0, 0.0, rival_z[1], -1.0, rival_time[1]);
        if shield { derby.drivers.get_mut(&rival).unwrap().state.shield_until_ms = Some(20_000); }
        let mut actions = derby.relay_pose(human, open, human_time[0]).unwrap();
        let advance = |bout: &mut DerbyService, actions: &mut Vec<_>| {
            let r = bout.drivers.get_mut(&rival).unwrap();
            r.previous_npc_pose = Some((rival_time[0], [0.0, 0.0, rival_z[0]]));
            r.pose = Some(driver_pose);
            r.pose_at_ms = Some(rival_time[1]);
            bout.rival_contacts(&[human, rival], &[None, pose_position(&driver_pose)], &[None; 2],
                rival_time[1], actions).unwrap();
        };
        if rival_time[1] < human_time[1] { advance(&mut derby, &mut actions); }
        actions.extend(derby.relay_pose(human, close, human_time[1]).unwrap());
        if rival_time[1] >= human_time[1] { advance(&mut derby, &mut actions); }
        (derby, human, rival, actions)
    }

    #[test]
    fn observed_wildwood_approaches_hit_only_after_the_later_poses_confirm_them() {
        // The 34/16 preceded the collision: the report-time centres were 9.21 m
        // and 8.18 m apart. Subsequent accepted human poses and actual server steps
        // reached 2.74 m and 3.72 m respectively. No impulse or velocity from the client.
        for (ht, hp, rt, rp) in [
            ([157235,157408], [[266.2551,6.9385,275.5939],[261.7124,9.6402,284.5106]],
             [157068,157408], [[263.5352,7.1,284.3896],[263.7979,7.1,284.2090]]),
            ([163360,163557], [[257.9110,7.6658,308.2820],[259.6833,9.2692,306.9018]],
             [163443,163557], [[260.0920,7.2251,303.8371],[260.0920,7.2030,303.8371]]),
        ] {
            let (mut derby, [rival, _, _]) = super::tests::bout();
            let h = *derby.humans.first().unwrap();
            derby.set_pose_guard(60.0, 2_000);
            let pose = |k, at: [f32; 3], t| {
                let mut p = derby.drivers[&k].vehicle.grid_pose(k, t);
                p.transform_bits[12..15].copy_from_slice(&at.map(f32::to_bits));
                p
            };
            let [open, close] = [0,1].map(|i| pose(h, hp[i], ht[i]));
            let rival_end = pose(rival, rp[1], rt[1]);
            derby.relay_pose(h, open, ht[0]).unwrap();
            derby.relay_pose(h, close, ht[1]).unwrap();
            let r = derby.drivers.get_mut(&rival).unwrap();
            assert_eq!(r.state.damage_received, 0);
            r.previous_npc_pose = Some((rt[0], rp[0]));
            r.pose = Some(rival_end);
            r.pose_at_ms = Some(rt[1]);
            let mut actions = Vec::new();
            derby.rival_contacts(&[h, rival], &[Some(hp[1]), Some(rp[1])], &[None; 2], rt[1], &mut actions).unwrap();
            let victim = derby.driver(rival).unwrap();
            assert!(victim.damage_received > 0 && victim.damage_received == derby.driver(h).unwrap().damage_dealt);
            assert!(actions.iter().any(|a| a.recipients.contains(&h) && matches!(decode_inner(&a.packet).unwrap(),
                DerbyMessage::VehicleState(s) if s.key == rival && s.health == victim.health)));
        }
    }

    #[test]
    fn a_low_rate_head_on_pass_damages_both_fronts_once_in_either_pose_order() {
        for (ht, rt) in [([1_000, 1_250], [1_020, 1_230]), ([1_020, 1_230], [1_000, 1_250])] {
            let (mut derby, h, r, actions) = crossing([-6.0, 5.0], ht, [5.0, -5.0], rt, [0.0; 2], false);
            for key in [h, r] {
                let car = derby.driver(key).unwrap();
                assert!(car.damage_received > 0 && car.damage_dealt > 0);
                assert!(actions.iter().any(|a| a.recipients.contains(&h) &&
                    matches!(decode_inner(&a.packet).unwrap(), DerbyMessage::VehicleState(s)
                        if s.key == key && s.health == car.health && s.damage_received == car.damage_received)));
            }
            // Both final centres are clear. Even after real separation and expiry
            // of a short pair cooldown, the *same old crossing* cannot become a new hit.
            derby.rules.contact_cooldown_ms = 1;
            let separated = pose_position(derby.drivers[&h].pose.as_ref().unwrap()).unwrap();
            derby.observe_separation(h, separated);
            let hp = derby.driver(r).unwrap().health;
            let report = VehicleHitReport { reporter: h, other: r, impact_bits: 5.0_f32.to_bits() };
            derby.contact(h, report, 1_251).unwrap();
            derby.human_contacts(h, 1_253, &mut Vec::new()).unwrap();
            assert_eq!(derby.driver(r).unwrap().health, hp);
        }
    }

    #[test]
    fn an_unassigned_rival_can_hit_the_player_and_a_player_can_hit_a_parked_rival() {
        let (bout, h, r, _) = crossing([0.0; 2], [1_000, 1_240], [8.0, -6.0], [1_000, 1_250], [0.0; 2], false);
        assert!(bout.driver(h).unwrap().damage_received > 0 && bout.driver(r).unwrap().damage_received == 0);
        for shield in [false, true] {
            let (bout, h, r, _) = crossing([-8.0, 6.0], [1_000, 1_250], [0.0; 2], [1_010, 1_240], [0.0; 2], shield);
            assert_eq!(bout.driver(r).unwrap().damage_received > 0, !shield);
            assert_eq!(bout.driver(h).unwrap().damage_received, 0);
        }
    }

    #[test]
    fn overlaps_grazes_overpasses_and_crossings_at_different_times_do_not_damage_either_car() {
        for (hz, ht, rz, rt, offset) in [
            ([-1.5, -1.3], [1_000, 1_250], [0.0; 2], [1_000, 1_250], [0.0; 2]),
            ([-8.0, 6.0], [1_000, 1_250], [0.0; 2], [1_010, 1_240], [3.9, 0.0]),
            ([-8.0, 6.0], [1_000, 1_250], [0.0; 2], [1_010, 1_240], [0.0, 4.1]),
            ([-8.0, 6.0], [1_000, 1_250], [0.0; 2], [1_260, 1_450], [0.0; 2]),
            ([-8.0, 6.0], [1_000, 1_015], [0.0; 2], [1_000, 1_015], [0.0; 2]),
        ] {
            let (bout, h, r, _) = crossing(hz, ht, rz, rt, offset, false);
            for k in [h, r] { assert_eq!(bout.driver(k).unwrap().damage_received, 0); }
        }
    }
}
