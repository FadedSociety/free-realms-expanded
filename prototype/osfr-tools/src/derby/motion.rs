//! Reconstructed rival dynamics. The heightfield contains chassis heights, not terrain under the arena.
use super::{DrivingSurface, Driver, VehiclePose, angle_delta, pair_contact};

// The retail grid drop (34/5, frames 12599..12690): -8.731 to -11.621 m/s in 84 ms.
pub(super) const GRAVITY: f32 = 34.4;

#[derive(Clone, Copy, Default)]
pub(super) struct Motion {
    pub(super) initialized: bool,
    pub(super) dropping: bool,
    pub(super) dodge_ready_at: u64,
    pub(super) skidding: bool,
    bank_slip: bool,
    bank_regrip: bool,
    pub(super) airborne: bool,
    tumbling: bool,
    support_angles: [f32; 2], // unloaded wheels cannot acquire a new contact plane across a cliff
    pub(super) heading: f32,
    pitch: f32, // positive lifts the nose
    roll: f32,  // positive lifts the right wheels
    pitch_rate: f32,
    roll_rate: f32,
    vy: f32,
    coast: [f32; 2],
    grade: [f32; 2], // the last supported patch, including the uphill tangent at a crest
    flat_y: f32, // legacy arenas without a road grid
}

fn angles([dx, dz]: [f32; 2], heading: f32) -> (f32, f32) {
    let (s, c) = heading.sin_cos();
    let pitch = (s * dx + c * dz).atan();
    (pitch, ((c * dx - s * dz) * pitch.cos()).atan())
}

// Fit the supported axle plane over the car's existing contact width (R). Project
// the footprint onto the bank: a metre along a near-vertical ramp is not a metre
// horizontally. A wheel beyond a surveyed edge must not pull the body toward the
// unsurveyed floor behind it; retain the measured local tangent there.
fn wheel_angles(surf: &DrivingSurface, [x, _, z]: [f32; 3], heading: f32, grade: [f32; 2],
    half: f32) -> (f32, f32) {
    let tangent = angles(grade, heading);
    let (s, c) = heading.sin_cos();
    let (sp, cp) = tangent.0.sin_cos();
    let (sr, cr) = tangent.1.sin_cos();
    let (rx, rz) = (half * (c * cr - s * sp * sr), half * (-s * cr - c * sp * sr));
    let (fx, fz) = (half * s * cp, half * c * cp);
    let h = |r: f32, f: f32| surf.bank_sample([x + r * rx + f * fx, 0.0, z + r * rz + f * fz]).map(|p| p.0);
    let (Some(fr), Some(fl), Some(br), Some(bl)) = (h(1.0, 1.0), h(-1.0, 1.0), h(1.0, -1.0), h(-1.0, -1.0))
        else { return tangent };
    let (right, fwd) = (0.25 * ((fr - fl) + (br - bl)), 0.25 * ((fr - br) + (fl - bl)));
    let det = rx * fz - rz * fx;
    if det <= f32::EPSILON { return tangent; }
    angles([(right * fz - rz * fwd) / det, (rx * fwd - right * fx) / det], heading)
}

impl Motion {
    pub(super) fn place(&mut self, at: [f32; 3], surface: Option<&DrivingSurface>, pose: Option<VehiclePose>, heading: f32) {
        self.flat_y = at[1];
        let (floor, grade) = self.road(surface, at);
        self.initialized = true;
        self.grade = grade;
        self.bank_slip = surface.and_then(|s| s.bank_grip_at(at)).is_some_and(|(_, g, grip)| loses_bank_grip(g, grip));
        self.heading = heading;
        self.dropping = pose.is_some() && at[1] > floor + 0.001;
        self.airborne = self.dropping;
        (self.pitch, self.roll) = if let Some(p) = pose.filter(|_| self.dropping) {
            let m = p.transform_bits.map(f32::from_bits);
            (m[9].atan2(m[8].hypot(m[10])), m[1].atan2(m[5]))
        } else { angles(grade, heading) };
    }

    fn road(&self, s: Option<&DrivingSurface>, at: [f32; 3]) -> (f32, [f32; 2]) {
        s.map_or((self.flat_y, [0.0; 2]), |s| s.sample(at))
    }

    pub(super) fn traction(&self) -> bool {
        let (p, r) = angles(self.grade, self.heading);
        !self.airborne && !self.bank_slip && (self.pitch - p).cos() * (self.roll - r).cos() > std::f32::consts::FRAC_1_SQRT_2
    }

    // Reconstructed takeoff and lateral boost are impulses, not transform changes.
    // Keep the supported tangent velocity, then let the existing swept suspension
    // resolve gravity, terrain, rails and every other body.
    pub(super) fn dodge_impulse(&mut self, lift: f32, lateral: f32) {
        let (s, c) = self.heading.sin_cos();
        let side_grade = self.grade[0] * c - self.grade[1] * s;
        let lateral = lateral / (1.0 + side_grade * side_grade).sqrt();
        self.coast[0] += c * lateral;
        self.coast[1] -= s * lateral;
        self.vy = self.grade[0] * self.coast[0] + self.grade[1] * self.coast[1] + lift;
        self.airborne = lift > 0.0;
        self.skidding = lateral != 0.0;
    }

    // (R) Keep a tilted chassis off its axle line while it rolls onto its roof
    // and back onto the wheels. Width comes from the arena's existing bumper.
    fn body_lift(&self, width: f32) -> f32 {
        if !self.tumbling { return 0.0; }
        let [pitch, roll] = self.support_angles;
        let up = (self.pitch - pitch).cos() * (self.roll - roll).cos();
        0.5 * width * ((1.0 - up) * 0.5).sqrt()
    }

    pub(super) fn advance(&mut self, from: [f32; 3], planned: [f32; 3], heading: f32, seconds: f32,
        surface: Option<&DrivingSurface>, width: f32, own: usize, bodies: &[Option<[f32; 3]>],
        reserved: &[Option<[f32; 3]>]) -> [f32; 3] {
        let mut at = from;
        self.heading = heading;
        let driven = self.traction() && !self.skidding;
        if seconds == 0.0 {
            if !self.airborne { at[1] = self.road(surface, at).0 + self.body_lift(width); }
            return at;
        }
        let delta = [planned[0] - from[0], planned[2] - from[2]];
        if driven && !self.bank_regrip { self.coast = delta.map(|v| v / seconds); }
        if surface.is_none() && driven && !self.tumbling && reserved.iter().all(Option::is_none) {
            return planned;
        }
        let travel = seconds * self.coast[0].hypot(self.coast[1]);
        // Resolve both sides of a crest within one pose interval. Bound work also on late ticks.
        let steps = ((seconds * 50.0).max(surface.map_or(0.0, |s| 2.0 * travel / s.cell_m))
            .ceil() as u32).clamp(1, 128);
        let dt = seconds / steps as f32;
        let frequency = (GRAVITY / (0.5 * width).max(0.01)).sqrt();
        let mut coasting = !driven || self.bank_regrip;
        let mut progress = 0.0;
        for step in 0..steps {
            let on_wheels = !self.airborne && !self.tumbling && !self.skidding;
            let mut end = if coasting {
                [at[0] + self.coast[0] * dt, at[1] + (self.vy - 0.5 * GRAVITY * dt) * dt, at[2] + self.coast[1] * dt]
            } else {
                // Meter travel along the supported tangent rather than giving the car
                // its full planar speed plus a free upward velocity on a steep ramp.
                let rise = delta[0] * self.grade[0] + delta[1] * self.grade[1];
                let projection = if rise == 0.0 { 1.0 } else { travel / travel.hypot(rise) };
                progress += projection / steps as f32;
                self.coast = delta.map(|v| v * projection / seconds);
                [from[0] + progress * delta[0], at[1], from[2] + progress * delta[1]]
            };
            let free = planar_clearance(at, end, surface.filter(|_| coasting), width, own, reserved);
            if free < 1.0 {
                end = pair_contact::point(at, end, free);
                self.coast = [0.0; 2];
                coasting = true;
            }
            let (mut road, mut grade) = self.road(surface, end);
            // If this substep just entered a *steeper* face, its incoming tangent
            // overestimates horizontal reach. Use the actual chord through the rise.
            if !coasting && road > at[1] {
                let chord = (end[0] - at[0]).hypot(end[2] - at[2]).hypot(road - at[1]);
                let budget = travel / steps as f32;
                if chord > budget && budget > 0.0 {
                    let reach = budget / chord;
                    let short = pair_contact::point(at, end, reach);
                    progress -= (short[0] - end[0]).hypot(short[2] - end[2]) / travel;
                    end = short;
                    self.coast = self.coast.map(|v| v * reach);
                    (road, grade) = self.road(surface, end);
                }
            }
            let lift = self.body_lift(width);
            let mut floor = road + lift;
            if !self.airborne && !coasting {
                self.vy = self.grade[0] * self.coast[0] + self.grade[1] * self.coast[1];
            }
            end[1] = at[1] + (self.vy - 0.5 * GRAVITY * dt) * dt;
            self.vy -= GRAVITY * dt;
            if coasting && end[1] < floor {
                // The signed distance to the tangent plane divided by its normal length.
                // Correct position AND velocity along that normal; following grade*vx
                // with unchanged planar speed previously launched a 47 m/s car at 107 m/s.
                let [dx, dz] = grade;
                let inv_normal2 = 1.0 / (1.0 + dx * dx + dz * dz);
                let correction = (floor - end[1]) * inv_normal2;
                if dx != 0.0 || dz != 0.0 {
                    end[0] -= dx * correction;
                    end[1] += correction;
                    end[2] -= dz * correction;
                    (road, grade) = self.road(surface, end);
                    floor = road + lift;
                }
                // Only remove motion *into* the support. Tangential momentum cannot
                // gain energy from an inelastic contact; gravity in flight stays untouched.
                let inward = (dx * self.coast[0] + dz * self.coast[1] - self.vy).max(0.0) * inv_normal2;
                self.coast[0] -= dx * inward;
                self.coast[1] -= dz * inward;
                self.vy += inward;
            }
            end[1] = end[1].max(floor);
            let mut body_support = false;
            if (coasting || self.tumbling || end[1] > floor + 0.0001)
                && let Some((j, other, t)) = first_body(at, end, width, own, bodies, None) {
                let hit = pair_contact::point(at, end, t);
                let normal: [f32; 3] = std::array::from_fn(|k| hit[k] - other[k]);
                // A bumper stops approach along its normal, not gravity, lateral
                // momentum or suspension time. An off-centre roof landing slides off.
                let slide = reject_inward(std::array::from_fn(|k| end[k] - hit[k]), normal);
                let [vx, vy, vz] = reject_inward([self.coast[0], self.vy, self.coast[1]], normal);
                self.coast = [vx, vz];
                if self.tumbling && vy > self.vy {
                    self.roof_friction(0.5 * width, vy - self.vy);
                }
                self.vy = vy;
                coasting = true;
                body_support = normal[1] > 0.0;
                end = std::array::from_fn(|k| hit[k] + slide[k]);
                // The redirected remainder is a new swept segment, not free travel
                // through the next car, an occupied drop column or a rail.
                let free = first_body(hit, end, width, own, bodies, Some(j)).map_or(1.0, |b| b.2)
                    .min(planar_clearance(hit, end, surface, width, own, reserved));
                if free < 1.0 { end = pair_contact::point(hit, end, free); }
                (road, grade) = self.road(surface, end);
                floor = road + lift;
            }
            // The sliding contact was corrected along the face normal. A small
            // vertical residual on a steep curved face is smaller still in that
            // normal; classify it with the same contact tolerance as flat road.
            self.airborne = end[1] > floor + 0.0001 && (!self.bank_slip ||
                (end[1] - floor).powi(2) > 0.0001_f32.powi(2) * (1.0 + grade[0]*grade[0] + grade[1]*grade[1]));
            if !self.airborne {
                end[1] = floor;
                // Sample the supported side at a cell boundary, not the outgoing side
                // of the lip: losing support cannot instantaneously turn momentum downhill.
                self.grade = if travel > 0.0 { self.road(surface, pair_contact::point(at, end, 0.5)).1 } else { grade };
                if !coasting {
                    // Resolve a change of supported grade using the same tread-speed
                    // budget as the drive step, not a new vertical component on top.
                    let tangent_y = self.grade[0] * self.coast[0] + self.grade[1] * self.coast[1];
                    let norm = self.coast[0].hypot(self.coast[1]).hypot(tangent_y);
                    let scale = if norm > 0.0 { (travel / seconds / norm).min(1.0) } else { 1.0 };
                    self.coast = self.coast.map(|v| v * scale);
                    self.vy = tangent_y * scale;
                }
            }
            if self.airborne && !body_support {
                coasting = true;
                self.pitch += self.pitch_rate * dt;
                self.roll += self.roll_rate * dt;
            } else {
                if !self.airborne { self.dropping = false; }
                let (pitch, roll) = angles(grade, heading);
                let bank = surface.and_then(|s| s.surveyed_bank(end));
                let was_slipping = self.bank_slip;
                self.bank_slip = !self.airborne && !body_support && !self.tumbling
                    && bank.is_some_and(|(_, g, grip)| grip.is_some_and(|grip| loses_bank_grip(g, grip)));
                let grip = bank.and_then(|(_, _, grip)| grip);
                self.bank_regrip = (self.bank_regrip || was_slipping) && !self.bank_slip
                    && !self.airborne && !body_support && !self.tumbling && !self.skidding && grip.is_some();
                coasting |= self.bank_slip;
                if on_wheels && !self.airborne && !body_support && let Some(s) = surface
                    && let Some((_, g, grip)) = bank {
                    // Supported tires follow the road, not a delayed correction toward
                    // world up. Do not pull a released, overturned or roof-supported car
                    // toward a wall; those use the existing suspension and flight paths.
                    let (p, r) = wheel_angles(s, end, heading, g, 0.5 * width);
                    if grip.is_some() {
                        // A lip releases the rotation accumulated as the wheels rode
                        // around the curve. Use the suspension response to average
                        // finite changes of tread angle across survey stations.
                        let blend = 1.0 - (-frequency * dt).exp();
                        self.pitch_rate += blend * (angle_delta(self.pitch, p) / dt - self.pitch_rate);
                        self.roll_rate += blend * (angle_delta(self.roll, r) / dt - self.roll_rate);
                    } else {
                        self.pitch_rate = 0.0;
                        self.roll_rate = 0.0;
                    }
                    (self.pitch, self.roll) = (p, r);
                } else {
                    settle(&mut self.pitch, &mut self.pitch_rate, pitch, frequency, dt);
                    settle(&mut self.roll, &mut self.roll_rate, roll, frequency, dt);
                }
                if self.tumbling {
                    // Only a supported chassis can change its suspension reference, and
                    // only over time. Looking at the next sampled face lifted the car on
                    // the *downhill* edge before gravity could separate it from the road.
                    let blend = 1.0 - (-frequency * dt).exp();
                    for (angle, target) in self.support_angles.iter_mut().zip([pitch, roll]) {
                        *angle += angle_delta(*angle, target) * blend;
                    }
                    // Seat the chassis on the clearance of its *new* attitude this
                    // substep. Leaving it at its old clearance as the springs righted
                    // it manufactured an air gap and restarted free fall every tick.
                    if !self.airborne && !body_support {
                        let seated = [end[0], road + self.body_lift(width), end[2]];
                        let t = first_body(end, seated, width, own, bodies, None).map_or(1.0, |b| b.2);
                        end[1] += t * (seated[1] - end[1]);
                    }
                }
                if self.tumbling && self.body_lift(width) < 0.001
                    && self.pitch_rate.abs() + self.roll_rate.abs() < 0.01 {
                    self.tumbling = false;
                }
                if self.bank_regrip {
                    // The first lower patch supplies a finite tire impulse, not
                    // permission to replace the whole incoming slide with throttle.
                    // Until drive input is available, carry the slide unmodified.
                    if driven && free >= 1.0 && let Some(grip) = grip {
                        let [dx, dz] = grade;
                        let rise = dx * delta[0] + dz * delta[1];
                        let planar = delta[0].hypot(delta[1]);
                        let scale = if planar > 0.0 { planar / planar.hypot(rise) / seconds } else { 0.0 };
                        let vx = delta[0] * scale - self.coast[0];
                        let vz = delta[1] * scale - self.coast[1];
                        let vy = dx * vx + dz * vz;
                        let needed = vx.hypot(vz).hypot(vy);
                        let available = grip * GRAVITY * dt / (1.0 + dx * dx + dz * dz).sqrt();
                        let fraction = if needed > available { available / needed } else { 1.0 };
                        self.coast[0] += fraction * vx;
                        self.coast[1] += fraction * vz;
                        self.vy += fraction * vy;
                        self.bank_regrip = needed > available || step + 1 < steps;
                    }
                } else if coasting && !self.airborne && !self.bank_slip {
                    let drag = (-frequency * dt).exp();
                    if self.skidding {
                        // Tires scrub lateral slip, not forward momentum. The normal
                        // drive takes over once the wheels are tracking the nose again.
                        let (s, c) = self.heading.sin_cos();
                        let side = c * self.coast[0] - s * self.coast[1];
                        self.coast[0] -= c * side * (1.0 - drag);
                        self.coast[1] += s * side * (1.0 - drag);
                        self.vy = self.grade[0] * self.coast[0] + self.grade[1] * self.coast[1];
                        self.skidding = (side * drag).abs() > 0.5;
                    } else {
                        self.coast = self.coast.map(|v| v * drag);
                        self.vy *= drag;
                    }
                }
            }
            at = end;
        }
        at
    }

    // (R) An upper car with spin cannot balance on the exact centre of a roof.
    // Share contact-patch slip between translation and rotation (I ≈ m*r²).
    // Coulomb bound: never spend more lateral impulse than the roof supplied upwards.
    fn roof_friction(&mut self, lever: f32, load: f32) {
        let (s, c) = self.heading.sin_cos();
        let [vx, vz] = self.coast;
        let forward = -0.5 * (s * vx + c * vz + lever * self.pitch_rate);
        let right = -0.5 * (c * vx - s * vz + lever * self.roll_rate);
        let slip = forward.hypot(right);
        if slip == 0.0 { return; }
        let share = (load / slip).min(1.0);
        self.coast[0] += (s * forward + c * right) * share;
        self.coast[1] += (c * forward - s * right) * share;
        self.pitch_rate += forward * share / lever;
        self.roll_rate += right * share / lever;
    }

    pub(super) fn forward_speed(&self) -> f32 {
        let (s, c) = self.heading.sin_cos();
        s * self.coast[0] + c * self.coast[1]
    }

    pub(super) fn stopped(&mut self) { self.coast = [0.0; 2]; }

    pub(super) fn velocity(&self, before: &Self, chord: [f32; 3]) -> [f32; 3] {
        // A landing redirects the whole velocity. Combining pre-contact horizontal
        // displacement with post-contact climb advertises energy the chassis doesn't have.
        if self.airborne || before.airborne || before.skidding || !before.traction() {
            [self.coast[0], self.vy, self.coast[1]]
        } else { chord }
    }

    // Row-major (right, up, forward), as read by 009ef5e0 and applied by 009f39b0/5.
    pub(super) fn frame(&self, at: [f32; 3]) -> [f32; 16] {
        let (s, c) = self.heading.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let (sr, cr) = self.roll.sin_cos();
        [c * cr - s * sp * sr, cp * sr, -s * cr - c * sp * sr, 0.0,
         -c * sr - s * sp * cr, cp * cr, s * sr - c * sp * cr, 0.0,
         s * cp, sp, c * cp, 0.0, at[0], at[1], at[2], 1.0]
    }

    pub(super) fn angular(&self, before: &Self, yaw: f32, seconds: f32) -> [f32; 3] {
        if seconds == 0.0 { return [0.0; 3]; }
        let (s, c) = self.heading.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        // Wheel contact can express the same attitude on a different Euler branch.
        // Send the physical turn, not an extra revolution during the pose interval.
        let p = angle_delta(before.pitch, self.pitch) / seconds;
        let r = angle_delta(before.roll, self.roll) / seconds;
        [-c * p + s * cp * r, yaw + sp * r, s * p + c * cp * r]
    }
}

#[cfg(test)]
#[path = "pose_rate_tests.rs"]
mod pose_rate_tests;

// (R) Once the downhill load exceeds the available grip on a running face,
// the tires no longer dictate the chord. Keep the incident tangent and let
// gravity and unilateral contact turn the slide, rather than driving up a wall.
fn loses_bank_grip([dx, dz]: [f32; 2], grip: f32) -> bool {
    dx * dx + dz * dz > grip * grip
}

// Exact critically damped rotation toward the local road. Even an inverted car
// rights by rotating over several poses, never by replacing its basis on landing.
fn settle(angle: &mut f32, rate: &mut f32, target: f32, freq: f32, dt: f32) {
    let offset = -angle_delta(*angle, target);
    let c = *rate + freq * offset;
    let decay = (-freq * dt).exp();
    *angle += (offset + c * dt) * decay - offset;
    *rate = (*rate - freq * c * dt) * decay;
}

fn inward_entry(at: [f32; 3], end: [f32; 3], other: [f32; 3], width: f32) -> Option<f32> {
    let inward: f32 = (0..3).map(|k| (other[k] - at[k]) * (end[k] - at[k])).sum();
    if inward <= 0.0 { return None; }
    pair_contact::entry(at, other, end, other, width)
}

fn planar_clearance(at: [f32; 3], end: [f32; 3], surface: Option<&DrivingSurface>, width: f32,
    own: usize, reserved: &[Option<[f32; 3]>]) -> f32 {
    let (x, z) = (end[0] - at[0], end[2] - at[2]);
    let length = x.hypot(z);
    if length == 0.0 { return 1.0; }
    let mut free = surface.and_then(|s| s.swept_obstruction(at, [x / length, z / length], length,
        0.5 * width, Some((end[1] - at[1]) / length))).map_or(1.0, |r| r.distance / length);
    // A released wreck owns its entire descending column, not just its current Y.
    for (k, &column) in reserved.iter().enumerate() {
        if k != own && let Some([x, _, z]) = column
            && let Some(t) = inward_entry(at, [end[0], at[1], end[2]], [x, at[1], z], width) {
            free = free.min(t);
        }
    }
    free
}

fn first_body(at: [f32; 3], end: [f32; 3], width: f32, own: usize, bodies: &[Option<[f32; 3]>],
    skip: Option<usize>) -> Option<(usize, [f32; 3], f32)> {
    bodies.iter().enumerate().filter_map(|(j, &body)| {
        if j == own || Some(j) == skip { return None; }
        let other = body?;
        Some((j, other, inward_entry(at, end, other, width)?))
    }).min_by(|a, b| a.2.total_cmp(&b.2))
}

fn reject_inward(v: [f32; 3], normal: [f32; 3]) -> [f32; 3] {
    let norm2: f32 = normal.iter().map(|n| n * n).sum();
    if norm2 == 0.0 { return v; }
    let inward = (-(v[0] * normal[0] + v[1] * normal[1] + v[2] * normal[2]) / norm2).max(0.0);
    std::array::from_fn(|k| v[k] + inward * normal[k])
}

// An oblique ram catches a corner rather than lifting two centred bumpers. Use
// the impact parameter of the *relative approach*, not the chosen target, score
// float, or an arbitrary side based on participant ID. (R) The struck corner
// takes part of the closing speed as lift, rotating about the opposite wheels.
pub(super) fn impact(driver: &mut Driver, center: [f32; 3], other: [f32; 3], velocity: [f32; 3],
    other_velocity: [f32; 3], heading: f32, width: f32) {
    let m = &mut driver.motion;
    // This is a lever about the opposite wheels. Another scored contact while
    // the wheels are unloaded cannot restart the same pop on every side of a pile.
    if driver.state.human || driver.state.health == 0 || !m.initialized || m.tumbling || !m.traction() { return; }
    let (x, z) = (other[0] - center[0], other[2] - center[2]);
    let (vx, vz) = (velocity[0] - other_velocity[0], velocity[2] - other_velocity[2]);
    let speed = vx.hypot(vz);
    let range = x.hypot(z);
    if !speed.is_finite() || !range.is_finite() || range <= 0.001 || speed <= 0.001
        || range < (other[1] - center[1]).abs() { return; } // stacked bodies use roof support
    let (nx, nz) = (x / range, z / range);
    let offset = ((vx / speed * z - vz / speed * x) / width).abs().min(1.0);
    let closing = vx * nx + vz * nz;
    if closing <= 0.0 { return; }
    // Equal-mass inelastic bumpers share normal velocity; tangent momentum
    // survives. Use the incident velocity, not a drive chord clipped to zero.
    let shove = 0.5 * closing;
    m.coast = [velocity[0] - shove * nx, velocity[2] - shove * nz];
    // The energy lost along the collision normal pays for both the lift and
    // the rotation (I ≈ m*r²); an off-centre target must not spin in place.
    let lift = shove.min(2.0 * (GRAVITY * width).sqrt()) * offset * std::f32::consts::FRAC_1_SQRT_2;
    if lift == 0.0 {
        m.skidding = true;
        return;
    }
    let (s, c) = heading.sin_cos();
    let rate = 2.0 * lift / width;
    let max_rate = 4.0 * (GRAVITY / width.max(0.01)).sqrt();
    m.roll_rate = (m.roll_rate + rate * (c * nx - s * nz)).clamp(-max_rate, max_rate);
    m.pitch_rate = (m.pitch_rate + rate * (s * nx + c * nz)).clamp(-max_rate, max_rate);
    m.vy += lift.min((2.0 * (GRAVITY * width).sqrt() - m.vy).max(0.0));
    let (pitch, roll) = angles(m.grade, m.heading);
    m.support_angles = [pitch, roll];
    m.tumbling = true;
    m.airborne = true;
}

#[cfg(test)]
mod replay_tests {
    use super::super::*;
    use super::{GRAVITY, Motion};

    // Resume each recorded 34/5 in the real service. Only the unrecorded internal
    // suspension state is reconstructed; ground, steering, tick and wire path are live.
    fn resume(at: [f32; 3], motion: Motion, t: u64, goal: Option<[f32; 3]>) -> DerbyService {
        let human = ParticipantKey(8671);
        let car = DerbyVehicleTemplate { name: vec![], definition: vec![],
            start_transform_bits: motion.frame(at).map(f32::to_bits), unknown_flag: false, unknown_value_bits: 0 };
        let mut svc = DerbyService::new(931, 607, human, car.clone(),
            DerbyRules { max_drivers: 2, ..DerbyRules::default() }, vec![]).unwrap();
        let mut rows: serde_json::Value = serde_json::from_str(include_str!("../../data/content/derby_rows.json")).unwrap();
        let surface: DrivingSurface = serde_json::from_value(rows["driving_surfaces"]["sg_dm_arena"].take()).unwrap();
        svc.set_driving_surface(surface.into()).unwrap();
        svc.set_npc_driving(Some(NpcDriving { pose_interval_ms: 50, speed_mps: 13.0, turn_rate_deg_s: 90.0,
            spawn_radius_m: 12.0, bump_impact: 5.0, bump_interval_ms: 1500, human_chasers: 1 })).unwrap();
        svc.set_npc_vehicles(vec![car]).unwrap();
        svc.fill_npcs(t).unwrap();
        svc.phase = DerbyPhase::Running;
        svc.npc_stepped_ms = Some(t);
        let d = svc.drivers.values_mut().find(|d| !d.state.human).unwrap();
        d.motion = motion;
        d.sim_speed = motion.forward_speed();
        d.pose = Some(npc_pose(d.state.key, motion.frame(at), [motion.coast[0], motion.vy, motion.coast[1]],
            [0.0; 3], 0.0, 0.0, [0; 4], t));
        if let Some(goal) = goal {
            let at = npc_pose(human, Motion::default().frame(goal), [0.0; 3], [0.0; 3], 0.0, 0.0, [0; 4], t);
            svc.handle_client(human, &encode_inner(&DerbyMessage::VehiclePose(at)).unwrap(), t).unwrap();
        }
        svc
    }

    #[test]
    fn reported_wildwood_near_misses_score_without_a_shove_or_a_second_launch() {
        // 053436Z: actual centres and incident velocities submitted to impact.
        // Reconstruct a 100 ms closing observation, ending 4.721 / 4.233 m apart.
        let h = ParticipantKey(8671);
        for (t, at, other, v, hv) in [
            (57_475, [303.51334,7.12783,263.24454], [304.5478,6.91893,258.6435],
                [-8.81183,-0.19482,-2.33381], [-40.43266,-1.08340,25.02441]),
            (61_479, [308.54282,7.03983,258.60172], [304.90134,6.94350,260.75845],
                [-0.15680,-0.03876,-0.01842], [17.67810,-0.09436,-22.10209]),
        ] {
            for tumbling in [true, false] {
                let m = Motion { initialized: true, tumbling, coast: [v[0],v[2]], vy: v[1], ..Motion::default() };
                let mut svc = resume(at, m, t, None);
                let d = svc.drivers.values_mut().find(|d| !d.state.human).unwrap();
                let rival = d.state.key;
                d.previous_npc_pose = Some((t - 100, std::array::from_fn(|i| at[i] - 0.1*v[i])));
                d.pose_at_ms = Some(t);
                for (time, pos) in [(t-100, std::array::from_fn(|i| other[i] - 0.1*hv[i])), (t, other)] {
                    let pose = npc_pose(h, m.frame(pos), hv, [0.0; 3], 0.0, 0.0, [0; 4], time);
                    svc.relay_pose(h, pose, time).unwrap();
                }
                svc.contact(h, VehicleHitReport { reporter: h, other: rival, impact_bits: 2.0_f32.to_bits() }, t).unwrap();
                let d = &svc.drivers[&rival];
                assert!(d.state.damage_received > 0, "the existing scoring band still pays");
                assert_eq!((d.motion.coast, d.motion.vy, d.motion.pitch_rate, d.motion.roll_rate),
                    (m.coast, m.vy, m.pitch_rate, m.roll_rate), "{t}: impulse without bumper entry");
            }
        }
    }

    #[test]
    fn a_supported_but_still_righting_car_has_no_wheel_lever_for_another_pop() {
        let m = Motion { initialized: true, tumbling: true, pitch: 0.2493, roll: -0.0054,
            pitch_rate: -0.8406, roll_rate: 0.0141, ..Motion::default() };
        let mut svc = resume([0.0; 3], m, 57_475, None);
        let d = svc.drivers.values_mut().find(|d| !d.state.human).unwrap();
        super::impact(d, [0.0; 3], [-3.0,0.0,0.0], [0.0; 3], [40.0,0.0,20.0], 0.0, 3.0);
        assert_eq!((d.motion.vy, d.motion.pitch_rate, d.motion.roll_rate), (m.vy, m.pitch_rate, m.roll_rate));
        assert!(!d.motion.airborne);
    }

    #[test]
    fn a_settling_wildwood_chassis_does_not_repeatedly_lose_the_floor_as_its_clearance_shrinks() {
        // Slot 2 at 61607, just before landing; 61813..62607 alternated support
        // six times over 0.30 m of planar travel. No further impact or drive input.
        let mut at = [308.86127,7.49969,258.68530];
        let heading = -1.68902;
        let grade = [0.05,0.0];
        let (p,r) = super::angles(grade, heading);
        let mut m = Motion { initialized: true, tumbling: true, airborne: true, heading, grade,
            coast: [2.15772,0.63367], vy: 0.25585, pitch: 0.49324, roll: 0.39490,
            pitch_rate: 3.41796, roll_rate: 2.71066, support_angles: [p,r], ..Motion::default() };
        let road = resume(at, m, 61_607, None).driving_surface.unwrap();
        let mut landed = false;
        for _ in 0..60 {
            at = m.advance(at, at, heading, 0.052, Some(&road), 3.0, 0, &[], &[]);
            assert!(!landed || !m.airborne, "lost support on the same measured road: {at:?}");
            landed |= !m.airborne;
        }
        assert!(landed && !m.tumbling && m.traction() && (at[1] - road.sample(at).0).abs() < 0.01);
    }

    #[test]
    fn touching_rivals_on_a_ridge_settle_on_the_road_without_spinning_in_place() {
        // 011950Z, 34/5 sequence 871095, just after the 871068 oblique ram.
        // Slot 4 retained angular speed at this exact position for another 129.604 s.
        let mut at = [[341.03415, 6.853689, 255.57951], [338.03757, 6.721382, 255.63406]];
        let states = [(-1.11273, 0.12645, -0.06893, 3.55360, -1.26974),
            (1.54215, 0.19852, 0.07915, 3.72114, 0.60535)];
        let mut svc = resume(at[0], Motion::default(), 871_095, None);
        let surface = svc.driving_surface.take().unwrap();
        let width = 0.6 * svc.rules.contact_radius_m;
        let mut cars: [Motion; 2] = std::array::from_fn(|i| {
            let (heading, pitch, roll, pitch_rate, roll_rate) = states[i];
            let grade = surface.sample(at[i]).1;
            let (p, r) = super::angles(grade, heading);
            Motion { initialized: true, airborne: true, tumbling: true, heading, pitch, roll,
                pitch_rate, roll_rate, support_angles: [p, r], grade, ..Motion::default() }
        });
        // No further drive input: contacts can redirect momentum, not supply
        // a second ram or rely on either car backing away to unwind the suspension.
        for tick in 1..=80 {
            for (i, car) in cars.iter_mut().enumerate() {
                at[i] = car.advance(at[i], at[i], car.heading, 0.05, Some(&surface), width, i, &at.map(Some), &[]);
                if tick >= 40 {
                    let (y, [dx, dz]) = surface.sample(at[i]);
                    let m = car.frame(at[i]);
                    let alignment = (-dx * m[4] + m[5] - dz * m[6]) / (1.0 + dx * dx + dz * dz).sqrt();
                    assert!(car.traction() && alignment > 0.99 && (at[i][1] - y).abs() < 0.08
                        && car.pitch_rate.hypot(car.roll_rate) < 0.1,
                        "slot {i} still rotating or held off the road at {} ms: {:?}", tick * 50, at[i]);
                }
            }
            assert!(distance_squared(at[0], at[1]) >= (width - 0.03).powi(2), "bumper penetration: {at:?}");
        }
    }

    #[test]
    fn a_spinning_roof_landing_slides_clear_despite_a_second_oblique_contact() {
        let other = [0.0; 3];
        let initial = Motion { initialized: true, tumbling: true, airborne: true,
            pitch: 1.0, pitch_rate: 2.0, vy: -2.0, ..Motion::default() };
        let mut svc = resume([0.0; 3], initial, 1000, None);
        let width = 0.6 * svc.rules.contact_radius_m;
        let d = svc.drivers.values_mut().find(|d| !d.state.human).unwrap();
        for offset in [0.0, 0.75] {
            let mut at = [offset, 3.2, 0.0];
            d.motion = initial;
            for tick in 1..=80 {
                if tick == 2 {
                    // No wheel lever while falling. The same oblique approach on the
                    // road is eligible to flip a car, but must not renew this launch.
                    super::impact(d, at, [at[0] + 2.0, at[1], at[2] + 1.5],
                        [32.0, 0.0, 0.0], [0.0; 3], 0.0, width);
                }
                at = d.motion.advance(at, at, 0.0, 0.05, None, width, 1, &[Some(other)], &[]);
                assert!(at[1] <= 3.21 && distance_squared(at, other) >= (width - 0.01).powi(2),
                    "renewed launch or passed through the occupied car: {at:?}");
                if tick >= 50 {
                    assert!(at[0].hypot(at[2]) >= width - 0.01 && at[1].abs() < 0.05 && d.motion.traction(),
                        "failed to slide off the occupied roof onto the road: {at:?}");
                }
            }
        }
    }

    fn sample(svc: &mut DerbyService, time: u64) -> ([f32; 3], [f32; 3]) {
        svc.tick(time).unwrap().iter().find_map(|action| match decode_inner(&action.packet).unwrap() {
            DerbyMessage::VehiclePose(p) => Some((pose_position(&p).unwrap(), [0, 1, 2].map(|i| f32::from_bits(p.vector_a_bits[i])))),
            _ => None,
        }).expect("rival motion broadcast")
    }

    #[test]
    fn airborne_contact_with_a_steep_wildwood_face_cannot_create_launch_energy() {
        // Last pose before the bad takeoff in replay round 1. The side hit at 56.300 s
        // gave the car 9 m/s upwards; the next face gave it 107, previously reaching y=146.
        let at = [379.68, 3.19, 269.73];
        let m = Motion { initialized: true, tumbling: true, airborne: true, coast: [12.462, -45.082],
            vy: 9.014, heading: 0.2664_f32.atan2(-0.9639), pitch: 0.164, roll: -0.318,
            pitch_rate: 3.28, roll_rate: -6.36, ..Motion::default() };
        let total = |p: [f32; 3], v: [f32; 3]| v.iter().map(|c| c * c * 0.5).sum::<f32>() + GRAVITY * p[1];
        let initial = total(at, [m.coast[0], m.vy, m.coast[1]]);
        let mut svc = resume(at, m, 56_350, None);
        let mut ascended = false;
        for time in (56_400..=59_300).step_by(50) {
            let (p, v) = sample(&mut svc, time);
            ascended |= p[1] > at[1] + 1.0;
            // Allow rotation of the body about a bumper; never conjure translational energy.
            assert!(total(p, v) <= initial + GRAVITY * svc.rules.contact_radius_m, "{time}: {p:?} {v:?}");
        }
        assert!(ascended, "must ride the actual incline, not freeze at its base");
    }

    #[test]
    fn an_unloaded_downhill_face_does_not_lift_then_drop_a_recovering_chassis() {
        // Replay round 3: 7.03 -> 7.47 -> 6.20 m in two 50 ms samples, while the
        // road *fell* from 7.00 to 6.69 to 5.43 m and the chassis was almost level.
        let at = [349.13, 7.03, 259.51];
        let m = Motion { initialized: true, tumbling: true, coast: [1.481, 13.018], vy: -0.055,
            heading: 0.113_f32.atan2(0.9933), pitch: -0.0237, roll: 0.0234, ..Motion::default() };
        let mut svc = resume(at, m, 53_950, Some([352.0, 3.0, 288.0]));
        for time in (54_000..=54_150).step_by(50) {
            let (p, v) = sample(&mut svc, time);
            let dt = (time - 53_950) as f32 / 1000.0;
            assert!(p[1] <= at[1] + 0.05 && p[1] >= at[1] + m.vy * dt - 0.5 * GRAVITY * dt * dt - 0.08,
                "discontinuous body clearance or downhill snap: {time} {p:?}");
            assert!(v[1] >= m.vy - GRAVITY * dt - 0.5, "downward acceleration beyond gravity: {v:?}");
            assert!(p[2] > at[2] + 8.0 * dt, "must carry forward through the lip");
        }
    }
}

#[cfg(test)]
#[path = "ramp_tests.rs"]
mod ramp_tests;
