//! Reconstructed difficulty policy. Predictions choose an input, never a hit or a pose.
use super::*;

#[cfg(test)]
mod tests;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn delta(a: [f32; 3], b: [f32; 3]) -> [f32; 3] { std::array::from_fn(|k| a[k] - b[k]) }
fn projected(at: [f32; 3], v: [f32; 3], t: f32) -> [f32; 3] { std::array::from_fn(|k| at[k] + v[k] * t) }

/// The nose's closed forward semicircle. Unknown facing is not sight. Test the segment
/// between chassis, not an infinite ray: traffic behind the observed car cannot hide it.
pub(super) fn visible(from: [f32; 3], facing: [f32; 2], at: [f32; 3], surface: Option<&DrivingSurface>,
    mut occluders: impl Iterator<Item = [f32; 3]>, width: f32) -> bool {
    let d = delta(at, from);
    if facing == [0.0; 2] || facing[0] * d[0] + facing[1] * d[2] < 0.0 { return false; }
    let span = dot(d, d);
    if span <= f32::EPSILON || occluders.any(|p| {
        let t = dot(delta(p, from), d) / span;
        t > 0.0 && t < 1.0 && distance_squared(p, projected(from, d, t)) < (0.5 * width).powi(2)
    }) { return false; }
    if let Some(s) = surface {
        if barriers::separated(&s.barriers, from, at) { return false; }
        let pieces = ((2.0 * d[0].hypot(d[2]) / s.cell_m).ceil() as u32).clamp(1, 64);
        for i in 1..pieces {
            let p = projected(from, d, i as f32 / pieces as f32);
            if s.sample(p).0 > p[1] + 0.5 * width { return false; }
        }
    }
    true
}

pub(super) struct Observations {
    at: [Option<[f32; 3]>; MAX_DERBY_DRIVERS],
    velocities: [Option<[f32; 3]>; MAX_DERBY_DRIVERS],
}

pub(super) fn observations(service: &DerbyService, keys: &[ParticipantKey], positions: &[Option<[f32; 3]>; MAX_DERBY_DRIVERS],
    now: u64, cruise: f32) -> Observations {
    let mut seen = Observations { at: *positions, velocities: [None; MAX_DERBY_DRIVERS] };
    let max_age = service.rules.max_pose_age_ms.min(NPC_CONTACT_WINDOW_MS)
        .min(u64::from(service.tactics.reaction_window_ms));
    let human_limit = service.pose_guard.map_or((3.6 * cruise).max(65.0), |(limit, _)| limit);
    for (i, key) in keys.iter().enumerate() {
        let car = &service.drivers[key];
        let Some(at) = positions[i] else { continue };
        if !car.state.connected || car.state.health == 0 || car.recovery.is_some()
            || car.pose_at_ms.and_then(|t| now.checked_sub(t)).is_none_or(|age| age > max_age) {
            seen.at[i] = None;
            continue;
        }
        // Human velocity is derived from successive accepted translations and server
        // receipt time. The packet's claimed velocity, boost and sequence are not evidence.
        let v = car.driving_velocity();
        if car.state.human {
            // Allow the real player's boosted runs (over 55 m/s in the 011950Z replay),
            // not discontinuities after a reset, nor a chassis already in flight.
            if dot(v, v) > human_limit * human_limit || service.pose_jumps.get(key).is_some_and(|until| *until > now)
                || service.driving_surface.as_ref().is_some_and(|s|
                    (s.sample(at).0 - at[1]).abs() > 0.2 * service.rules.contact_radius_m) { continue; }
        } else if !car.motion.initialized || !car.motion.traction() { continue; }
        seen.velocities[i] = Some(v);
    }
    seen
}

#[derive(Clone, Copy)]
pub(super) struct Dodge { lift: f32, lateral: f32, cost: f32 }

impl Dodge {
    pub(super) fn uses_boost(self) -> bool { self.cost > 0.0 }
    pub(super) fn apply(self, motion: &mut motion::Motion, ultimate: bool) -> f32 {
        motion.dodge_impulse(self.lift, self.lateral);
        if ultimate { 0.0 } else { self.cost }
    }
}

impl Observations {
    pub(super) fn plan(&self, own: usize, driver: &Driver, motion: motion::Motion, tactics: DerbyTactics,
        surface: Option<&DrivingSurface>, reserved: &[Option<[f32; 3]>], radius: f32, ultimate: bool,
        cruise: f32, committed_bumper: Option<usize>) -> Option<Dodge> {
        let from = self.at[own]?;
        let v = self.velocities[own]?;
        let width = 0.6 * radius; // the solid chassis, not the more generous hit-report radius
        let horizon = f32::from(tactics.reaction_window_ms) / 1000.0;
        let facing = driver.facing_xz();
        let end = projected(from, v, horizon);
        let (j, at, w, _) = self.velocities.iter().enumerate().filter_map(|(j, &w)| {
            // Do not jump away from the knockout this car chose. Another incoming
            // driver still counts as a threat; a crown grants no collision immunity.
            if Some(j) == committed_bumper { return None; }
            let w = w?;
            let at = self.at[j]?;
            let r = delta(at, from);
            if own == j || w[0].hypot(w[2]) < 1.0 || r[0] * w[0] + r[2] * w[2] > 0.0
                || (surface.is_none() && r[1].abs() > 0.2 * radius) { return None; }
            let time = pair_contact::entry(from, at, end, projected(at, w, horizon), width)?;
            if time == 0.0 { return None; } // already in contact: use normal impact/release
            let traffic = self.at.iter().enumerate().filter_map(|(k, &p)| (k != own && k != j).then_some(p).flatten());
            visible(from, facing, at, surface, traffic, width).then_some((j, at, w, time))
        }).min_by(|a, b| a.3.total_cmp(&b.3))?;

        let r = delta(at, from);
        let dv = delta(w, v);
        let closest = -dot(r, dv) / dot(dv, dv);
        let miss = projected(r, dv, closest);
        // Compare against the whole incoming line, including the far side of the bumper,
        // so a jump landing on the nose doesn't look successful at the entry instant.
        let until = (closest + width / dot(dv, dv).sqrt()).min(horizon + 0.4);
        let mut best = dot(miss, miss).sqrt() + 0.15 * width;
        let mut choice = None;
        let mut bodies = self.at;
        bodies[j] = None; // this car is forecast moving, not parked at its old position
        let steps = ((until / 0.08).ceil() as u32).clamp(1, 24);
        let seconds = until / steps as f32;
        let mut consider = |dodge: Dodge| {
            if best >= 0.8 * radius { return; } // a cheaper maneuver already clears the impact band
            let mut m = motion;
            dodge.apply(&mut m, ultimate);
            let mut p = from;
            let mut offset = delta(from, at);
            let mut min2 = dot(offset, offset);
            for step in 1..=steps {
                // After landing or scrubbing off the skid, continue at the attained
                // forward speed. No new acceleration or steering is assumed in a forecast.
                let forward = m.forward_speed();
                let planned = projected(p, [facing[0] * forward, 0.0, facing[1] * forward], seconds);
                p = m.advance(p, planned, m.heading, seconds, surface, width, own, &bodies, reserved);
                let next = delta(p, projected(at, w, step as f32 * seconds));
                let change = delta(next, offset);
                let fraction = (-dot(offset, change) / dot(change, change).max(f32::EPSILON)).clamp(0.0, 1.0);
                let near = projected(offset, change, fraction);
                min2 = min2.min(dot(near, near));
                if min2 <= best * best { return; }
                offset = next;
            }
            best = min2.sqrt();
            choice = Some(dodge);
        };
        if tactics.jump_mps > 0.0 { consider(Dodge { lift: tactics.jump_mps, lateral: 0.0, cost: 0.0 }); }
        // A short reconstructed lateral impulse buys the same force/mass and meter as
        // a bounded motor pulse. A nearly empty tank buys only the remaining fraction.
        // Native flag[3] requests longitudinal thrust; do not send that for lateral slip.
        let motor = driver.motor;
        let pulse_s = 0.30_f32.min(1.65 * cruise / motor.boost_accel);
        let cost = if ultimate { pulse_s * motor.drain } else { driver.state.boost.min(pulse_s * motor.drain) };
        if cost > 0.0 {
            // A short pulse on takeoff keeps its lateral momentum in the air. Prefer
            // that half-pulse over a full ground skid if it already clears the line.
            let mut pulse = |lift: f32, budget: f32| {
                let kick = motor.boost_accel * (budget / motor.drain);
                for lateral in [kick, -kick] { consider(Dodge { lift, lateral, cost: budget }); }
            };
            if tactics.jump_mps > 0.0 { pulse(tactics.jump_mps, cost.min(0.5 * pulse_s * motor.drain)); }
            pulse(0.0, cost);
        }
        choice
    }
}
