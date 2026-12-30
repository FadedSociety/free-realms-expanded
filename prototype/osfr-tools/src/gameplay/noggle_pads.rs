//! Global.Text 29654–59, 440091–93; fr_quest_noggle_interrupted_f1f1c5.html:200:
//! power the small pads to reach the large ones. The client owns steering and
//! collision. Only socket interactions credit installations, never a landing.
//! Snowhill's repeatable crown uses the same impulse without a quest.
//! Seaside's static mats declare AutoJump, but some clients walk straight
//! across. Give a native takeoff priority over a server Popup.
use super::snowhill_playground::{CROWN, RIDGE, SIDE, SUMMIT};
use super::*;
use crate::quest_engine::QuestStatus;
use std::time::Duration;

const SMALL: u32 = 3_958_661;
const LARGE: u32 = 3_958_662;
// The permanent sv_launch_pad_01 props, not the per-player crystal markers.
// prop_placements_2014.tsv:30356–59, paired west/east by proximity (R).
const PADS: [[f32; 3]; 4] = [
    [690.34, 53.19, 2150.56],
    [712.26, 54.06, 2161.02],
    [667.18, 71.13, 2182.45],
    [703.97, 71.26, 2198.48],
];
const GRAVITY: f32 = 17.0; // 00bf9430, default area gravity scalar 1
const ON_FOOT: f32 = 8.0; // captured MaxMovementSpeed, mounts.json
// (R) Confine the initiating hop to the green whirl, not its whole clearing.
const WHIRL_RADIUS: f32 = 3.;
const HOP_MS: u64 = 2_000;
// (R) Allow a stationary landing to settle for one movement interval,
// but don't send a jump from an old pose after a stall.
const SETTLE_MS: u64 = 150;
const CONTACT_TTL_MS: u64 = 600;

// Client: evnt_cliff_diving_bounce_pad_01/02, pack_00/000236.cdt and
// pack_19/001944.cdt faces 2,3. Center and half-edges from vertices 4–7,
// transformed by the FabledRealms GCNK placements (obstacles::placed).
// Each pair below: fr-spatial-20261029/prop_placements_2014.tsv line /
// FabledRealmsAreas.xml:3215–3286,3371–82 area ID (sphere + JumpHeightScalar).
// Not the older seaside_platform_jumping scene. 4093 is disabled and has
// no mat. GlobalClientAreas.xml:11–22 are housing floors, not static mats:
// Sanctuary FabledRealms.lua:4778–5088's raised playground isn't spawned here.
#[derive(Debug)]
struct Mat {
    center: [f32; 3],
    u: [f32; 3],
    v: [f32; 3],
    area: [f32; 3],
    radius: f32,
    scalar: f32,
}

static SEASIDE: &[Mat] = &[
    Mat { center: [-653.7572, -43.9871, -1145.8402], u: [-1.9959, 0.0222, 6.5273], v: [-6.4875, -0.0923, -1.9834],
          area: [-652., -43., -1145.], radius: 6., scalar: 40. }, // 2705 / 4076
    Mat { center: [-643.3084, -45.5871, -1184.5257], u: [4.1075, 0.0222, 5.4514], v: [-5.4179, -0.0923, 4.0827],
          area: [-642., -45., -1185.], radius: 6., scalar: 40. }, // 2706 / 4075
    Mat { center: [-633.3859, -46.3696, -1252.0194], u: [-0.8321, 0.0222, 6.7747], v: [-6.7334, -0.0923, -0.8268],
          area: [-632., -46., -1252.], radius: 6., scalar: 40. }, // 2707 / 4043
    Mat { center: [-625.4832, -46.4471, -1216.1135], u: [-0.5952, 0.0222, 6.7996], v: [-6.7581, -0.0923, -0.5913],
          area: [-625., -46., -1215.], radius: 5., scalar: 40. }, // 2708 / 4169
    Mat { center: [-675.4984, -14.8826, -1244.4884], u: [-0.4035, 0., 5.7701], v: [-6.2128, 0., -0.1483],
          area: [-677., -13., -1244.], radius: 5., scalar: 40. }, // 2709 / 4042
    Mat { center: [-603.1166, 2.6302, -1136.9381], u: [-3.0685, 0., 5.7710], v: [-6.3454, 0., -3.0086],
          area: [-603., 2., -1136.], radius: 6., scalar: 50. }, // 2710 / 4077
    Mat { center: [-948.3897, -45.4903, -1250.8555], u: [-0.0003, 0.0222, 6.8256], v: [-6.7840, -0.0923, 0.],
          area: [-947., -45., -1250.], radius: 6., scalar: 40. }, // 3139 / 4040
    Mat { center: [-913.6620, -45.7143, -1265.8245], u: [-0.8321, 0.0222, 6.7747], v: [-6.7334, -0.0923, -0.8268],
          area: [-912., -45., -1266.], radius: 6., scalar: 40. }, // 3140 / 4039
    Mat { center: [-855.2199, -11.2592, -1260.6469], u: [-0.3481, 0., 6.6426], v: [-7.1466, 0., -0.0458],
          area: [-855., -10., -1260.], radius: 5., scalar: 50. }, // 3141 / 4036
    Mat { center: [-397.0416, -40.5890, -1275.4658], u: [-0.6207, 0.0193, 5.9028], v: [-5.8668, -0.0802, -0.6166],
          area: [-396., -39., -1275.], radius: 5., scalar: 40. }, // 3821 / 4096
    Mat { center: [-656.5198, -46.6382, -1375.7535], u: [-5.6574, 0.0245, -3.8187], v: [3.7831, -0.5187, -5.6080],
          area: [-656., -46., -1374.], radius: 5., scalar: 40. }, // 4670 / 4171
    Mat { center: [-635.3984, -45.3510, -1317.1135], u: [1.8811, 0.0222, 6.5613], v: [-6.5212, -0.0923, 1.8699],
          area: [-634., -45., -1317.], radius: 5., scalar: 40. }, // 4671 / 4170
    Mat { center: [-622.8863, -45.8811, -1358.8376], u: [1.8811, 0.0222, 6.5613], v: [-6.5212, -0.0923, 1.8699],
          area: [-622., -45., -1359.], radius: 6., scalar: 40. }, // 4672 / 4082
    Mat { center: [-613.4586, -45.9425, -1283.2332], u: [3.3089, 0.0146, 5.9700], v: [-5.9333, 0.1162, 3.2883],
          area: [-612., -45., -1283.], radius: 6., scalar: 40. }, // 4673 / 4081
    Mat { center: [-694.6255, -46.6871, -1481.0256], u: [2.6242, 0.0933, 5.1538], v: [-5.4028, 0.0664, 3.0702],
          area: [-694., -46., -1480.], radius: 5., scalar: 48. }, // 4674 / 4084
    Mat { center: [-694.5782, -43.6102, -1521.9619], u: [-4.1608, 0.0162, 4.0179], v: [-4.5175, -0.0841, -4.2669],
          area: [-694., -43., -1521.], radius: 5., scalar: 48. }, // 4675 / 4091
    Mat { center: [-650.4935, -43.3290, -1409.2651], u: [3.1187, -0.0669, 6.1357], v: [-6.4145, -0.5753, 3.6352],
          area: [-650., -43., -1408.], radius: 6., scalar: 40. }, // 4676 / 4083
    Mat { center: [-220.8347, -45.5704, -1305.5434], u: [-0.6207, 0.0193, 5.9028], v: [-5.8668, -0.0802, -0.6166],
          area: [-219., -45., -1305.], radius: 5., scalar: 40. }, // 4923 / 4092
    Mat { center: [-201.8246, -45.6901, -1286.3551], u: [-0.6207, 0.0193, 5.9028], v: [-5.8668, -0.0802, -0.6166],
          area: [-200., -46., -1286.], radius: 5., scalar: 40. }, // 4924 / 4095
    Mat { center: [-178.3637, -45.2663, -1303.0401], u: [-0.6126, -0.0724, 5.9032], v: [-5.8595, -0.3134, -0.6119],
          area: [-177., -45., -1303.], radius: 5., scalar: 40. }, // 4925 / 4094
];

impl Mat {
    fn contact(&self, [x, y, z]: [f32; 3]) -> bool {
        let [ax, ay, az] = self.area;
        if (x - ax).powi(2) + (y - ay).powi(2) + (z - az).powi(2) > self.radius.powi(2) {
            return false;
        }
        // Solve the XZ projection of center + a*u + b*v. The top is
        // sheared as well as tilted; neither the sphere alone nor a
        // rotated rectangle at center Y represents its playable face.
        let [cx, cy, cz] = self.center;
        let [ux, uy, uz] = self.u;
        let [vx, vy, vz] = self.v;
        let det = ux * vz - uz * vx;
        let a = ((x - cx) * vz - (z - cz) * vx) / det;
        let b = ((z - cz) * ux - (x - cx) * uz) / det;
        a.abs() <= 1. && b.abs() <= 1. && (y - (cy + a * uy + b * vy)).abs() <= 0.075
    }
}

// The owner consumes 35/70 PlayerUpdatePacketPopup (008b5ca0, 008d7550):
// 0092f460 case 0x46 stores a height at +0x4d8 and calls 00960450. On the
// ground 00bf9430 takes sqrt(2*g*height), then clears the override. A 35/4
// knockback instead brakes horizontal movement and is not a pad jump.
fn pop_up(guid: u64, height: f32) -> Vec<u8> {
    let mut packet = Vec::with_capacity(16);
    packet.extend([35, 0, 70, 0]);
    packet.extend(guid.to_le_bytes());
    packet.extend(height.to_le_bytes());
    packet
}

#[derive(Clone, Copy, Debug)]
enum Pad {
    Noggle(usize),
    Spring { center: [f32; 3], left_ms: Option<u64> },
    SeasideContact { mat: &'static Mat, owner: u64, confirmed: bool },
    Seaside { mat: &'static Mat, owner: u64, departed: bool },
    // Armed by a native jump at the Raven whirl; no arc until the Popup.
    Jump { center: [f32; 3], falling: bool },
    Raven,
}

/// Session-only launch receipt. Remains latched while standing on the pad,
/// but the movement allowance expires even if no movement reports arrive.
/// A pending Raven jump grants no movement allowance.
#[derive(Clone, Copy, Debug)]
pub(super) struct PadFlight {
    pad: Pad,
    from: [f32; 3],
    started_ms: u64,
    // Zero until a native or server takeoff, never an allowance for contact.
    velocity: f32,
}

impl PadFlight {
    fn launch(pad: Pad, from: [f32; 3], started_ms: u64, height: f32) -> Self {
        Self { pad, from, started_ms, velocity: (2. * GRAVITY * height).sqrt() }
    }

    // GlobalClientAreas.xml 4224-4226: auto-jump and an effect at the floor.
    // Keep this receipt in the visit, never in the continent's pad state.
    pub(super) fn house_spring(
        c: &CharacterState, now_ms: u64, scalar: f32, out: &mut Outcome,
    ) -> Self {
        let height = 1.5 * scalar; // (R) Same unscaled jump as the Seaside mats.
        out.replies.push(pop_up(c.guid, height));
        let burst = crate::abilities::effect_packets::encode_play_composite_effect(
            c.guid, 16339, c.position,
        );
        out.nearby.push(burst.clone());
        out.replies.push(burst);
        let pad = Pad::Spring { center: c.position, left_ms: None };
        Self::launch(pad, c.position, now_ms, height)
    }

    /// A queued pair of off/on reports or jitter on the rim isn't a new landing.
    pub(super) fn left_house_spring(&mut self, position: [f32; 3], now_ms: u64) -> bool {
        let Pad::Spring { center, left_ms } = &mut self.pad else { return false };
        if now_ms > self.started_ms
            && ((position[1] - center[1]).abs() > 1. || flat_distance(*center, position) > 3.)
        {
            left_ms.get_or_insert(now_ms);
        }
        left_ms.is_some_and(|left| now_ms > left)
    }

    // (R) Tolerate a delayed start and discrete physics steps, not arbitrary
    // movement during a cooldown. No fixed XZ bearing: players steer in air.
    fn on_arc(&self, guid: u64, position: [f32; 3], now_ms: u64) -> bool {
        if self.velocity <= 0. || now_ms < self.started_ms {
            return false;
        }
        let t = (now_ms - self.started_ms) as f32 / 1000.;
        let peak = self.velocity / GRAVITY;
        let (floor, descent, speed) = match self.pad {
            Pad::SeasideContact { .. } | Pad::Jump { .. } => return false,
            Pad::Raven => (self.from[1], peak, ON_FOOT),
            Pad::Seaside { owner, .. } => {
                if guid != owner {
                    return false;
                }
                // P3116/3757 ocean. A miss can land far below the plank
                // (r-17Lwq5zLo 0–8). (R) 8–9 m/s from USbT8xq59VY 1066–88.
                let water = -47.75;
                let down = (peak * peak + 2. * (self.from[1] - water) / GRAVITY).sqrt();
                (water, down, 9.)
            }
            Pad::Noggle(_) => (PADS[0][1], peak, ON_FOOT),
            Pad::Spring { .. } => (f32::NEG_INFINITY, peak, ON_FOOT),
        };
        if t > peak + descent + 0.8 || flat_distance(self.from, position) > speed * t + 3. {
            return false;
        }
        let y = |s: f32| self.from[1] + s * (self.velocity - 0.5 * GRAVITY * s);
        let early = (t - 0.8).max(0.);
        let late = t + 0.1;
        // A player can also steer back down from the large pads to the valley.
        let low = y(early).min(y(late)).max(floor) - 3.;
        let high = y(peak.clamp(early, late)) + 3.;
        (low..=high).contains(&position[1])
    }
}

impl Gameplay {
    pub(super) fn step_on_noggle_pad(&mut self, c: &CharacterState, now_ms: u64, out: &mut Outcome) {
        if c.zone_id != 0 {
            self.pad_flight = None;
            return;
        }
        let p = c.position;
        let mut previous_contact = None;
        if let Some(flight) = &mut self.pad_flight {
            let mut raven = false;
            match &mut flight.pad {
                // Noggle requires walking clear, even after a vertical bounce.
                Pad::Noggle(i) if flat_distance(PADS[*i], p) <= 3. => return,
                Pad::Noggle(_) => {}
                // yM7bsex8Qag 62–78: missing the dark cloud can bring you
                // straight back. Require a departure outside the launch batch,
                // not just elapsed time or jitter at the edge of the target.
                Pad::Spring { center, left_ms } => {
                    if now_ms <= flight.started_ms {
                        return;
                    }
                    if (p[1] - center[1]).abs() > 1. || flat_distance(*center, p) > 3. {
                        left_ms.get_or_insert(now_ms);
                    } else if left_ms.is_none_or(|left| now_ms <= left) {
                        *left_ms = None;
                        return;
                    }
                }
                // raven_step owns the whirl latch and its arc.
                Pad::Jump { .. } | Pad::Raven => raven = true,
                Pad::SeasideContact { mat, owner, .. } => {
                    if *owner == c.guid
                        && now_ms.checked_sub(flight.started_ms).is_some_and(|age| age <= CONTACT_TTL_MS)
                    {
                        previous_contact = Some(*mat);
                    }
                }
                Pad::Seaside { mat, owner, departed } => {
                    if *owner == c.guid {
                        if now_ms <= flight.started_ms {
                            return;
                        }
                        // Stay latched through queued poses and jitter at the
                        // sphere edge. A vertical return can hit the same mat.
                        if (p[1] - mat.center[1]).abs() > 1.
                            || flat_distance(p, mat.area) > mat.radius + 0.5
                        {
                            *departed = true;
                        } else if !*departed
                            || (now_ms - flight.started_ms) as f32 / 1000. + 0.1
                                < 2. * flight.velocity / GRAVITY
                        {
                            // A queued off/on pair isn't a second landing.
                            return;
                        }
                    }
                }
            }
            if !raven && !flight.on_arc(c.guid, p, now_ms) {
                self.pad_flight = None;
            }
        }
        // Wine 20261228T080043Z-8c86d514: consecutive grounded 125s
        // crossed 4096 without a 164. Require contact with this top, not
        // a segment through it, and defer the Popup until after the bundle.
        if (-48.0..=3.0).contains(&p[1]) && (-1527.0..=-1130.0).contains(&p[2])
            && let Some(mat) = SEASIDE.iter().find(|mat| mat.contact(p))
        {
            if self.can_use_pad() {
                self.pad_flight = Some(PadFlight {
                    pad: Pad::SeasideContact {
                        mat, owner: c.guid,
                        confirmed: previous_contact.is_some_and(|last| std::ptr::eq(last, mat)),
                    },
                    from: p, started_ms: now_ms, velocity: 0.,
                });
            }
            return;
        }
        // A single bounce can clear the next 14.2 m rise, not both. Each
        // physical landing has its own ring origin and departure latch.
        // The native feet settle 0.025–0.04 m above the mesh. A wider
        // band can spend the first impulse while still below the lip.
        let spring = [(CROWN, 2.4), (SIDE, 1.35), (RIDGE, 1.95)].into_iter().find(|(at, radius)| {
            (p[1] - at[1]).abs() <= 0.075 && flat_distance(*at, p) <= *radius
        });
        let (pad, height) = if let Some((center, _)) = spring {
            if self.npc_visibility.as_ref().and_then(|v| v.model_of(SUMMIT)).is_none() {
                return;
            }
            (Pad::Spring { center, left_ms: None }, 21.)
        } else if let Some(launch) = self.noggle_launch(p) {
            launch
        } else {
            return;
        };
        if !self.can_use_pad() {
            return;
        }
        self.pad_flight = Some(PadFlight {
            pad, from: p, started_ms: now_ms, velocity: (2. * GRAVITY * height).sqrt(),
        });
        out.replies.push(pop_up(c.guid, height));
        if let Pad::Spring { center, .. } = pad {
            // ActorCompositeEffectDefinitions 16339 → emitter 22152,
            // rings_orange_up_circ_lg_short_l_springboard.xml. Keep the
            // rings at the target, not attached to the rising character.
            let burst = crate::abilities::effect_packets::encode_play_composite_effect(
                c.guid, 16339, center,
            );
            out.nearby.push(burst.clone());
            out.replies.push(burst);
        }
    }

    pub(crate) fn has_raven_motion(&self) -> bool {
        matches!(self.pad_flight, Some(PadFlight { pad: Pad::Jump { .. } | Pad::Raven, .. }))
    }

    // Avoid taking a writable gameplay clone for unrelated messages mid-flight.
    pub(crate) fn needs_raven_finish(&self, interrupted: bool) -> bool {
        matches!(self.pad_flight, Some(PadFlight { pad: Pad::Jump { .. }, .. }))
            || interrupted && self.has_raven_motion()
    }

    fn can_lift(&self, c: &CharacterState, center: [f32; 3]) -> bool {
        c.zone_id == 0 && flat_distance(c.position, center) <= WHIRL_RADIUS
            && self.encounter.as_ref().is_some_and(|e| e.player_health().0 > 0)
            && !self.activity_busy() && !self.in_rehearsal() && !self.is_mounted()
    }

    // Native 009637d0 sends 164 *after* 00bf9430 sets vertical velocity. A popup
    // in air can clear the request bit without consuming +0x4d8. Arm on the
    // jump, then wait for a falling 125 (0092e860/00934a20, bit 1) followed
    // by a settled report at the same whirl. Never boost an unrelated jump.
    pub(crate) fn raven_step(
        &mut self, c: &CharacterState, center: Option<[f32; 3]>, now_ms: u64,
        state: u8, jump: Option<crate::jump_relay::JumpImpulse>,
    ) -> bool {
        let p = c.position;
        if let Some(arc @ PadFlight { pad: Pad::Raven, .. }) = self.pad_flight {
            // The popup itself emits another 164. Keep this latch through the
            // flight even if Raven dies, but retire it on landing or deviation.
            let returned = now_ms.saturating_sub(arc.started_ms) > 1_000
                && p[1] <= arc.from[1] + 1.;
            if returned || !arc.on_arc(c.guid, p, now_ms) {
                self.pad_flight = None;
            }
            // Even a delayed echo of the popup must not arm another hop.
            return false;
        }
        let Some(center) = center else { return false };
        if let Some(PadFlight { pad: Pad::Jump { .. }, started_ms, .. }) = self.pad_flight
            && now_ms.saturating_sub(started_ms) > HOP_MS
        {
            self.pad_flight = None;
        }
        if let Some(PadFlight { pad: Pad::Jump { center: origin, ref mut falling }, from, .. }) =
            self.pad_flight
        {
            let takeoff_y = from[1];
            if origin != center || flat_distance(p, center) > WHIRL_RADIUS
                || (p[1] - takeoff_y).abs() > 4.
                || jump.is_some_and(|j| j.vertical_velocity <= 0. || *falling)
            {
                self.pad_flight = None;
            } else if jump.is_none() {
                if state & 2 != 0 {
                    *falling = true;
                } else if *falling {
                    if state & 4 == 0 && (p[1] - takeoff_y).abs() <= 0.4
                        && (p[1] - center[1]).abs() <= 1.25
                    {
                        return true;
                    }
                    self.pad_flight = None;
                }
            }
        } else if self.pad_flight.is_none()
            && jump.is_some_and(|j| j.state & 6 == 4 && j.vertical_velocity > 0.)
            && (p[1] - center[1]).abs() <= 1.25 && self.can_lift(c, center)
        {
            self.pad_flight = Some(PadFlight {
                pad: Pad::Jump { center, falling: false }, from: p, started_ms: now_ms, velocity: 0.,
            });
        }
        false
    }

    /// Decide at bundle end: a later child can relocate the character, start
    /// another activity or leave the whirl before any reply goes out.
    pub(crate) fn finish_raven_step(
        &mut self, c: &CharacterState, center: Option<[f32; 3]>, now_ms: u64,
        interrupted: bool, landed: bool,
    ) -> Option<Vec<u8>> {
        if interrupted {
            self.pad_flight = None;
        } else if let Some(PadFlight { pad: Pad::Jump { center: origin, .. }, started_ms, .. }) = self.pad_flight {
            if center != Some(origin) || now_ms.saturating_sub(started_ms) > HOP_MS
                || !self.can_lift(c, origin)
            {
                self.pad_flight = None;
            } else if landed {
                // (R) tS0B1efkBss 102.4–106 s: about two seconds to apex,
                // enough time to steer ~23 m to the log. Peak not measured.
                const HEIGHT: f32 = 40.;
                self.pad_flight = Some(PadFlight::launch(Pad::Raven, c.position, now_ms, HEIGHT));
                return Some(pop_up(c.guid, HEIGHT));
            }
        }
        None
    }

    fn can_use_pad(&self) -> bool {
        !self.activity_busy() && !self.encounter.as_ref().is_some_and(|e| e.state().player_health == 0)
    }

    /// 00bf9430 → 009637d0 → 0092e670 sends 164 at takeoff. Only accept
    /// the impulse paired with this exact on_location, before the climb.
    pub(crate) fn note_seaside_jump(
        &mut self, c: &CharacterState, now_ms: u64, jump: crate::jump_relay::JumpImpulse,
    ) {
        let Some(flight) = &mut self.pad_flight else { return };
        let Pad::SeasideContact { mat, owner, .. } = flight.pad else { return };
        let v = jump.vertical_velocity;
        if c.zone_id != 0 || owner != c.guid || flight.started_ms != now_ms
            || flight.from != c.position || !matches!(jump.state, 4 | 5) || !v.is_finite() || v <= 0.
        {
            return;
        }
        // The XML scalar is not metres. (R) Bound the implied unscaled jump
        // around the 49–53 m chain arcs (r-17Lwq5zLo 8–42) and 60–80 m
        // beach estimate (USbT8xq59VY 1066–74,1082–88), both at scalar 40.
        // Use the reported impulse, not either estimate, for the trajectory.
        let base = v * v / (2. * GRAVITY * mat.scalar);
        if (1.0..=2.0).contains(&base) {
            flight.pad = Pad::Seaside { mat, owner, departed: false };
            flight.velocity = v;
        }
    }

    pub(crate) fn seaside_jump_pending(&self) -> bool {
        matches!(&self.pad_flight, Some(PadFlight { pad: Pad::SeasideContact { .. }, .. }))
    }

    /// After the last child (which might itself be 164), or on an idle tick.
    /// A stale Popup could spend its override on the *next* landing.
    pub(crate) fn flush_seaside_jump(&mut self, c: &CharacterState, now_ms: u64) -> Option<Vec<u8>> {
        let flight = self.pad_flight.as_ref()?;
        let Pad::SeasideContact { mat, owner, confirmed } = flight.pad else { return None };
        let age = now_ms.checked_sub(flight.started_ms)?;
        if age > CONTACT_TTL_MS || c.zone_id != 0 || owner != c.guid || flight.from != c.position
            || !self.can_use_pad() || self.in_rehearsal()
        {
            self.pad_flight = None;
            return None;
        }
        if !confirmed && age < SETTLE_MS {
            return None;
        }
        // (R) A 1.5 m base gives ~5.3 s between level scalar-40 pads
        // (r-17Lwq5zLo 8–42; USbT8xq59VY 1066–74), and ~6.75 s from
        // scalar-50 P2710 down to P2705. No steering or destination override.
        let height = 1.5 * mat.scalar;
        self.pad_flight = Some(PadFlight {
            pad: Pad::Seaside { mat, owner, departed: false },
            from: c.position, started_ms: now_ms, velocity: (2. * GRAVITY * height).sqrt(),
        });
        Some(pop_up(owner, height))
    }

    fn noggle_launch(&self, p: [f32; 3]) -> Option<(Pad, f32)> {
        // sv_launch_pad_01_lod0.dme spans about 5.2 m, top Y +0.42.
        // (R) Stay inside the disc; don't launch someone flying overhead.
        let floor = |at| self.terrain.as_ref().map_or(at, |t| t.snapped(0, at));
        let pad = PADS.iter().position(|&at| {
            (p[0] - at[0]).abs() <= 2.25
                && flat_distance(p, at) <= 2.25
                && (p[1] - floor(at)[1]).abs() <= 1.25
        })?;
        let quest = if pad < 2 { SMALL } else { LARGE };
        let progress = self.npc_quests.as_ref()?.progress(quest)?;
        // Each site has its own persisted objective. Abandon keeps counters,
        // but revokes access; returning to Noggle doesn't unpower the pads.
        if !matches!(progress.status, QuestStatus::Active | QuestStatus::Completed)
            || !progress.counts.starts_with(&[1, 1])
        {
            return None;
        }
        // (R) Solve rise = v*t - g*t²/2 for the paired landing at running
        // speed, allowing 0.4 s for steering. Large pads give an open bounce
        // (Global.Text 29662); no third landing or mine location is specified.
        let height = if let Some(&upper) = PADS.get(pad + 2) {
            let end = floor(upper);
            let t = flat_distance(p, end) / ON_FOOT + 0.4;
            let v = (end[1] - p[1]) / t + 0.5 * GRAVITY * t;
            v * v / (2. * GRAVITY)
        } else {
            80.
        };
        Some((Pad::Noggle(pad), height))
    }

    /// A batch can deliver the entire rise or fall at the same server time.
    /// Keep ordinary validation (including zone, staff and finite checks),
    /// giving only plausible reports on this player's arc a jitter window.
    pub(crate) fn pad_interval(
        &self, c: &CharacterState, to: [f32; 3], now_ms: u64, elapsed: Duration,
    ) -> Duration {
        // Even the native slow bit permits 60 m in this window. The arc
        // gate independently bounds both time and reach from the takeoff.
        const BATCH: Duration = Duration::from_millis(600);
        let receipt = if c.zone_id == 0 { self.pad_flight } else { self.house_pad_flight(c) };
        if let Some(flight) = receipt
            && elapsed < BATCH && flight.on_arc(c.guid, to, now_ms)
            && flat_distance(c.position, to) <= 60.
        {
            return BATCH;
        }
        elapsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{character_admin::QuestOp, movement, npc_interaction::NpcInteractRequest};
    use snowhill_playground::CLOUD;

    fn quest(game: &mut Gameplay, id: u32, op: QuestOp) {
        let engine = game.npc_quests.as_mut().unwrap();
        let old = engine.progress(id).cloned();
        let next = engine.admin_target(id, op).unwrap();
        engine.admin_set_progress(id, old.as_ref(), next).unwrap();
        game.sync_node_gates(false);
    }

    fn install(game: &mut Gameplay, c: &CharacterState, site: u32, now: u64) -> bool {
        let click = NpcInteractRequest {
            target: 0x4e4f_4403_0000_0000 | u64::from(site),
            trailing_flag: false,
        };
        game.handle_gathering_node(&click.encode(), c, now).unwrap().unwrap().changed
    }

    fn launch(game: &mut Gameplay, c: &CharacterState, now: u64) -> Option<f32> {
        let out = game.on_location(c, now).unwrap();
        assert!(out.relocation.is_none() && out.zoning.is_none());
        let mut launches = out.replies.iter().filter(|p| p.starts_with(&[35, 0, 70, 0]));
        let packet = launches.next()?;
        assert!(launches.next().is_none());
        assert_eq!(packet.len(), 16);
        assert_eq!(le::u64(packet, 4), Some(c.guid));
        le::f32(packet, 12)
    }

    fn impulse(vertical_velocity: f32) -> crate::jump_relay::JumpImpulse {
        crate::jump_relay::JumpImpulse { vertical_velocity, state: 4, unknown: 255 }
    }

    #[test]
    fn seaside_walk_across_4096_without_a_native_jump_launches_once() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let mut c = CharacterState { guid: 72, zone_id: 0, position: [0.; 3], rotation: [1., 0., 0.] };
        // Wine 20261228T080043Z-8c86d514, accepted 125 positions (no 164).
        let walk = [
            [-402.40, -40.62], [-400.64, -40.60], [-399.76, -40.59],
            [-398.88, -40.58], [-398., -40.57], [-397.12, -40.56],
            [-396.24, -40.54], [-395.36, -40.53], [-394.48, -40.52],
        ];
        for (i, [x, y]) in walk.into_iter().enumerate() {
            let now = i as u64 * 100;
            c.position = [x, y, -1275.47];
            assert_eq!(launch(&mut game, &c, now), None);
            let popup = game.flush_seaside_jump(&c, now);
            if i == 2 {
                let packet = popup.unwrap();
                assert_eq!(packet.len(), 16);
                assert_eq!(&packet[..4], &[35, 0, 70, 0]);
                assert_eq!(le::u64(&packet, 4), Some(c.guid));
                let height = le::f32(&packet, 12).unwrap();
                assert!((60.0..=80.0).contains(&height));
                let peak = [-379., y + height, -1270.];
                let at = now + ((2. * height / GRAVITY).sqrt() * 1000.) as u64;
                assert!(game.pad_interval(&c, peak, at, Duration::ZERO) > Duration::ZERO);
                assert_eq!(game.pad_interval(&c, peak, now, Duration::ZERO), Duration::ZERO);
            } else {
                assert_eq!(popup, None, "walk sample {i}");
            }
        }
    }

    #[test]
    fn seaside_pending_popup_yields_to_a_later_jump_or_departure_in_the_bundle() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let mat = [-397.04, -40.55, -1275.47];
        let mut c = CharacterState { guid: 72, zone_id: 0, position: mat, rotation: [1., 0., 0.] };
        assert_eq!(launch(&mut game, &c, 0), None);
        assert_eq!(launch(&mut game, &c, 100), None);
        c.position[1] += 1.;
        assert_eq!(launch(&mut game, &c, 100), None);
        assert_eq!(game.flush_seaside_jump(&c, 100), None);
        c.position = mat;
        assert_eq!(launch(&mut game, &c, 200), None);
        assert_eq!(game.flush_seaside_jump(&c, 200), None);
        assert_eq!(launch(&mut game, &c, 300), None);
        game.note_seaside_jump(&c, 300, impulse(50.));
        assert_eq!(game.flush_seaside_jump(&c, 300), None);
        assert_eq!(game.flush_seaside_jump(&c, 500), None);
        assert!(game.pad_interval(&c, [-397., 33., -1275.], 3_240, Duration::ZERO) > Duration::ZERO);
    }

    #[test]
    fn seaside_idle_contact_rechecks_pose_and_age_and_scales_the_next_landing() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let plank = [-603.117, 2.66, -1136.938];
        let mut c = CharacterState { guid: 72, zone_id: 0, position: plank, rotation: [-1., 0., 0.] };
        assert_eq!(launch(&mut game, &c, 0), None);
        assert_eq!(game.flush_seaside_jump(&c, 1_000), None);
        assert_eq!(launch(&mut game, &c, 1_100), None);
        c.position[0] += 10.;
        assert_eq!(game.flush_seaside_jump(&c, 1_300), None);
        c.position = plank;
        assert_eq!(launch(&mut game, &c, 1_400), None);
        game.daily_wheel.begin().unwrap().unwrap();
        assert_eq!(game.flush_seaside_jump(&c, 1_600), None);
        game.daily_wheel.world_entry();
        assert_eq!(game.flush_seaside_jump(&c, 1_700), None);
        assert_eq!(launch(&mut game, &c, 2_000), None);
        assert_eq!(game.flush_seaside_jump(&c, 2_000), None);
        let high = game.flush_seaside_jump(&c, 2_200).unwrap();
        assert_eq!(game.flush_seaside_jump(&c, 2_400), None);
        c.position = [-629., 77.66, -1142.];
        assert_eq!(launch(&mut game, &c, 5_200), None);
        let low = [-653.757, -43.95, -1145.84];
        assert!(game.pad_interval(&c, low, 8_950, Duration::ZERO) > Duration::ZERO);
        c.position = low;
        assert_eq!(launch(&mut game, &c, 8_950), None);
        let next = game.flush_seaside_jump(&c, 9_150).unwrap();
        // P2710 (scalar 50) to P2705 (40), same unscaled jump.
        assert!((le::f32(&high, 12).unwrap() / le::f32(&next, 12).unwrap() - 1.25).abs() < 0.001);
    }

    #[test]
    fn seaside_walk_on_uses_only_the_matching_native_impulse_and_leaves_steering_free() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        // USbT8xq59VY 1066,1082: run north from the lip by Diggy.
        // P3821, just outside and then just inside sphere 4096.
        let mut c = CharacterState {
            guid: 72, zone_id: 0, position: [-402.4, -40.62, -1275.47], rotation: [1., 0., 0.],
        };
        let peak = [-374., 32.93, -1273.];
        let allowed = |g: &Gameplay, c: &CharacterState| {
            g.pad_interval(c, peak, 3_041, Duration::ZERO) > Duration::ZERO
        };
        assert_eq!(launch(&mut game, &c, 0), None);
        game.note_seaside_jump(&c, 0, impulse(50.));
        assert!(!allowed(&game, &c));
        c.position = [-400.6, -40.60, -1275.47];
        let out = game.on_location(&c, 100).unwrap();
        assert!(out.relocation.is_none() && out.zoning.is_none());
        assert!(!out.replies.iter().chain(&out.nearby).any(|p| {
            p.starts_with(&[35, 0, 70, 0])
                || (p.starts_with(&[35, 0, 16, 0]) && le::i32(p, 20) == Some(16339))
        }));
        assert!(!allowed(&game, &c), "contact alone is not a launch");
        game.note_seaside_jump(&c, 101, impulse(50.));
        c.guid += 1;
        game.note_seaside_jump(&c, 100, impulse(50.));
        c.guid -= 1;
        c.position[0] = -400.;
        game.note_seaside_jump(&c, 100, impulse(50.));
        c.position[0] = -400.6;
        let mut no_jump = impulse(50.);
        no_jump.state = 1;
        game.note_seaside_jump(&c, 100, no_jump);
        assert!(!allowed(&game, &c));
        for v in [f32::NAN, f32::INFINITY, -50., 0., 7., 100.] {
            game.note_seaside_jump(&c, 100, impulse(v));
        }
        // 50 m/s gives a 73.53 m rise in 2.94 s; 42.5 would stop at 53.13 m.
        game.note_seaside_jump(&c, 100, impulse(50.));
        game.note_seaside_jump(&c, 100, impulse(42.5));
        assert!(allowed(&game, &c));
        c.guid += 1;
        assert!(!allowed(&game, &c));
        c.guid -= 1;
        assert_eq!(game.pad_interval(&c, peak, 200, Duration::ZERO), Duration::ZERO);
        assert_eq!(game.pad_interval(&c, [-350., 32.93, -1273.], 3_041, Duration::ZERO), Duration::ZERO);
        assert_eq!(game.pad_interval(&c, [-374., 44., -1273.], 3_041, Duration::ZERO), Duration::ZERO);
        c.position = peak;
        assert_eq!(launch(&mut game, &c, 3_041), None);
        let deck = [-375., -24.60, -1251.];
        assert!(game.pad_interval(&c, deck, 5_643, Duration::ZERO) > Duration::ZERO);
        assert_eq!(game.pad_interval(&c, deck, 8_000, Duration::ZERO), Duration::ZERO);
        game.reset_session();
        assert_eq!(game.pad_interval(&c, deck, 5_643, Duration::ZERO), Duration::ZERO);
    }

    #[test]
    fn seaside_requires_the_tilted_top_inside_an_enabled_area_not_water_or_unplaced_blocks() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let mut c = CharacterState { guid: 72, zone_id: 0, position: [0.; 3], rotation: [1., 0., 0.] };
        // Independent world samples on P4676's tilted face and in its
        // trigger outside the rotated edge. A center-Y band gets both wrong.
        let mut attempt = |game: &mut Gameplay, zone, p: [f32; 3]| {
            c.position = p;
            c.zone_id = zone;
            assert_eq!(launch(game, &c, 50), None);
            game.note_seaside_jump(&c, 50, impulse(42.5));
            assert_eq!(game.flush_seaside_jump(&c, 250), None);
            c.zone_id = 0;
            let apex = [p[0], p[1] + 53.125, p[2]];
            game.pad_interval(&c, apex, 2_550, Duration::ZERO) > Duration::ZERO
        };
        for p in [
            [-646., -43.329, -1411.8], [-647.18, -43.36, -1402.85],
            [-646.95, -43.85, -1143.5], // P2705: inside sphere but past the side
            [-397.04, -43.4, -1275.47], [-397.04, -40.34, -1275.47], // sand / overhead
            [-656.52, -47.75, -1375.75], [-198., -46., -1322.], // ocean / disabled 4093
            [-567.819, -41.96, -1322.432], [-567.783, -24.307, -1321.59], // F4803,4864
        ] {
            assert!(!attempt(&mut game, 0, p), "{p:?}");
        }
        let tilted = [-646., -42.89, -1411.8];
        assert!(!attempt(&mut game, 1, tilted));
        game.daily_wheel.begin().unwrap().unwrap();
        assert!(!attempt(&mut game, 0, tilted));
        game.daily_wheel.world_entry();
        assert!(attempt(&mut game, 0, tilted));
    }

    #[test]
    fn seaside_plank_accepts_the_downhill_landing_then_rearms_only_after_departure() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        // r-17Lwq5zLo 0–8: high Hank plank to the lower offshore mat.
        let mut c = CharacterState {
            guid: 72, zone_id: 0, position: [-603.117, 2.66, -1136.938], rotation: [-1., 0., 0.],
        };
        assert_eq!(launch(&mut game, &c, 0), None);
        game.note_seaside_jump(&c, 0, impulse(51.));
        c.position = [-629., 79.16, -1142.];
        assert_eq!(launch(&mut game, &c, 3_000), None);
        let low = [-653.757, -43.95, -1145.84];
        let report = |game: &Gameplay, c: &CharacterState, position, now| {
            movement::validate(
                &movement::MovementState::new(c.zone_id, c.position, c.rotation),
                movement::MovementUpdate { position, direction: c.rotation, state: 16, unknown: 0 },
                c.zone_id, game.pad_interval(c, position, now, Duration::ZERO),
                Gameplay::speed_modifiers(Some(game)), None,
            ).decision
        };
        use movement::Decision::Accept;
        assert_ne!(report(&game, &c, low, 5_000), Accept);
        assert_eq!(report(&game, &c, low, 6_806), Accept);
        assert_ne!(report(&game, &c, low, 8_000), Accept);
        c.position = low;
        assert_eq!(launch(&mut game, &c, 6_806), None);
        assert_eq!(game.pad_interval(&c, low, 6_806, Duration::ZERO), Duration::ZERO);
        game.note_seaside_jump(&c, 6_806, impulse(42.5));
        // Queued departure/return cannot replace the observed launch.
        c.position[1] += 2.;
        assert_eq!(launch(&mut game, &c, 6_856), None);
        c.position = low;
        assert_eq!(launch(&mut game, &c, 6_856), None);
        game.note_seaside_jump(&c, 6_856, impulse(50.));
        let apex = [low[0], low[1] + 53.125, low[2]];
        assert_eq!(report(&game, &c, apex, 9_306), Accept);
        c.position = apex;
        assert_eq!(launch(&mut game, &c, 9_306), None);
        assert_eq!(report(&game, &c, low, 11_806), Accept);
        c.position = low;
        assert_eq!(launch(&mut game, &c, 11_806), None);
        game.note_seaside_jump(&c, 11_806, impulse(42.5));
        assert_eq!(report(&game, &c, apex, 14_306), Accept);
        // An idle pose even after expiry isn't a new landing.
        assert_eq!(launch(&mut game, &c, 20_000), None);
        game.note_seaside_jump(&c, 20_000, impulse(42.5));
        assert_ne!(report(&game, &c, apex, 22_500), Accept);
    }

    #[test]
    fn snowhill_crown_needs_contact_and_a_real_departure_before_another_bounce() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let [x, y, z] = CROWN;
        let mut c = CharacterState { guid: 1, zone_id: 0, position: CROWN, rotation: [0., 0., 1.] };
        for p in [[x, 96., z], [x, y - 0.5, z], [x, y + 0.5, z], [x + 2., y, z + 2.], CLOUD] {
            c.position = p;
            assert_eq!(launch(&mut game, &c, 0), None);
        }
        c.position = CROWN;
        c.zone_id = 1;
        assert_eq!(launch(&mut game, &c, 0), None);
        c.zone_id = 0;
        let view = game.npc_visibility.take();
        assert_eq!(launch(&mut game, &c, 10), None);
        game.npc_visibility = view;
        let height = launch(&mut game, &c, 100).unwrap();
        // Even an intervening queued pose can't release the latch.
        for now in [100, 150] {
            c.position = [x, y + 2., z];
            assert_eq!(launch(&mut game, &c, now), None);
            c.position = CROWN;
            assert_eq!(launch(&mut game, &c, now), None);
        }
        assert_eq!(launch(&mut game, &c, 5_000), None);
        // Walk clear and re-enter, then miss the high landing vertically.
        c.position = [x + 4., y, z];
        assert_eq!(launch(&mut game, &c, 6_000), None);
        c.position = [x + 2.3, y, z];
        assert_eq!(launch(&mut game, &c, 7_000), Some(height));
        c.position[1] += height;
        assert_eq!(launch(&mut game, &c, 8_600), None);
        c.position = CROWN;
        assert_eq!(launch(&mut game, &c, 10_200), Some(height));
        assert_eq!(launch(&mut game, &c, 10_200), None);
    }

    #[test]
    fn snowhill_ridge_is_an_independent_way_back_over_the_north_arch() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let mut c = CharacterState { guid: 1, zone_id: 0, position: RIDGE, rotation: [0., 0., 1.] };
        c.position[1] -= 0.12;
        assert_eq!(launch(&mut game, &c, 0), None);
        c.position[1] = RIDGE[1] + 0.04;
        let height = launch(&mut game, &c, 100).unwrap();
        assert!(c.position[1] + height > 113.);
        assert_eq!(launch(&mut game, &c, 200), None);
        // Steer to the deck, not to the crown; no forced relocation.
        c.position = [208., 106.04, 126.];
        assert_eq!(launch(&mut game, &c, 2_950), None);
        c.position = SIDE;
        assert!(launch(&mut game, &c, 10_000).is_some());
    }

    #[test]
    fn snowhill_side_bounce_needs_a_second_landing_to_reach_the_chest() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let mut c = CharacterState { guid: 1, zone_id: 0, position: SIDE, rotation: [0., 0., 1.] };
        let out = game.on_location(&c, 0).unwrap();
        let ring = out.replies.iter().find(|p| p.starts_with(&[35, 0, 16, 0])
            && le::i32(p, 20) == Some(16339)).unwrap();
        assert_eq!([32, 36, 40].map(|i| le::f32(ring, i).unwrap()), SIDE);
        let height = le::f32(out.replies.iter().find(|p| p.starts_with(&[35, 0, 70, 0])).unwrap(), 12).unwrap();
        assert!(SIDE[1] + height > CROWN[1] && SIDE[1] + height < CLOUD[1]);
        assert_eq!(launch(&mut game, &c, 100), None);
        c.position[1] += height;
        assert_eq!(launch(&mut game, &c, 1_550), None);
        c.position = CROWN;
        assert!(launch(&mut game, &c, 2_450).is_some());
        c.position = CLOUD;
        assert_eq!(launch(&mut game, &c, 4_900), None);
    }
    #[test]
    fn snowhill_rings_stay_at_the_crown_and_only_play_on_launch() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let mut c = CharacterState { guid: 1, zone_id: 0, position: CROWN, rotation: [0., 0., 1.] };
        c.position[0] += 1.;
        game.daily_wheel.begin().unwrap().unwrap();
        let busy = game.on_location(&c, 0).unwrap();
        let rings = |p: &[u8]| p.starts_with(&[35, 0, 16, 0]) && le::i32(p, 20) == Some(16339);
        let popup = |p: &[u8]| p.starts_with(&[35, 0, 70, 0]);
        assert!(!busy.replies.iter().any(|p| popup(p) || rings(p)));
        game.daily_wheel.world_entry();
        let jump = game.on_location(&c, 100).unwrap();
        assert!(jump.replies.iter().any(|p| popup(p)));
        assert!(!jump.nearby.iter().any(|p| popup(p)));
        let burst = jump.replies.iter().find(|p| rings(p)).unwrap();
        assert!(jump.nearby.contains(burst));
        assert_eq!([32, 36, 40].map(|offset| le::f32(burst, offset).unwrap()), CROWN);
        let queued = game.on_location(&c, 100).unwrap();
        assert!(!queued.replies.iter().chain(&queued.nearby).any(|p| rings(p)));
    }

    #[test]
    fn snowhill_crown_leaves_room_to_steer_after_clearing_the_cloud() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let mut c = CharacterState { guid: 1, zone_id: 0, position: CROWN, rotation: [0., 0., 1.] };
        let height = launch(&mut game, &c, 0).unwrap();
        assert!((20.0..=22.0).contains(&height));
        let peak = (2. * height / GRAVITY).sqrt();
        let descent = (2. * (CROWN[1] + height - CLOUD[1]) / GRAVITY).sqrt();
        assert!(ON_FOOT * descent > flat_distance(CROWN, CLOUD));
        let apex = [CROWN[0], CROWN[1] + height, CROWN[2]];
        let top_ms = (peak * 1000.) as u64;
        let landing_ms = ((peak + descent) * 1000.) as u64;
        assert_eq!(game.pad_interval(&c, apex, 0, Duration::ZERO), Duration::ZERO);
        assert!(game.pad_interval(&c, apex, top_ms, Duration::ZERO) > Duration::ZERO);
        c.position = apex;
        assert_eq!(launch(&mut game, &c, top_ms), None);
        assert!(game.pad_interval(&c, CLOUD, landing_ms, Duration::ZERO) > Duration::ZERO);
        c.position = CLOUD;
        assert_eq!(launch(&mut game, &c, landing_ms), None);
        assert_eq!(launch(&mut game, &c, 6_000), None);
    }

    #[test]
    fn separate_installations_unlock_each_tier_and_never_credit_a_landing() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        game.bind_npc_quest_catalogue(&content, 1).unwrap();
        let mut c = CharacterState { guid: 1, zone_id: 0, position: PADS[1], rotation: [0., 0., 1.] };
        assert_eq!(launch(&mut game, &c, 0), None);
        quest(&mut game, SMALL, QuestOp::Grant);
        assert!(install(&mut game, &c, 100491, 500));
        assert!(!install(&mut game, &c, 100491, 550));
        assert_eq!(launch(&mut game, &c, 600), None);
        c.position = PADS[0];
        assert!(install(&mut game, &c, 100490, 650));
        assert!(launch(&mut game, &c, 700).is_some());
        quest(&mut game, SMALL, QuestOp::Abandon);
        c.position = PADS[1];
        assert_eq!(launch(&mut game, &c, 800), None);
        quest(&mut game, SMALL, QuestOp::Complete);
        quest(&mut game, LARGE, QuestOp::Grant);
        for i in 0..2 {
            let now = 1_000 + i as u64 * 12_000;
            c.position = PADS[i];
            c.zone_id = 1;
            assert_eq!(launch(&mut game, &c, now - 100), None);
            c.zone_id = 0;
            c.position[1] += 4.;
            assert_eq!(launch(&mut game, &c, now - 50), None);
            c.position = PADS[i];
            let height = launch(&mut game, &c, now).unwrap();
            assert_eq!(launch(&mut game, &c, now + 50), None);
            assert_eq!(launch(&mut game, &c, now + 9_000), None);
            let end = PADS[i + 2];
            let rise = end[1] - c.position[1];
            let seconds = (2. * height / GRAVITY).sqrt() + (2. * (height - rise) / GRAVITY).sqrt();
            assert!(seconds * ON_FOOT > flat_distance(c.position, end));
            c.position = end;
            assert_eq!(launch(&mut game, &c, now + 10_000), None);
            assert_eq!(game.npc_quests.as_ref().unwrap().progress(LARGE).unwrap().counts[i], 0);
            assert!(install(&mut game, &c, 100492 + i as u32, now + 10_100));
        }
        assert!(launch(&mut game, &c, 24_000).is_some());
        game.reset_session();
        c.position = PADS[2];
        assert!(launch(&mut game, &c, 25_000).is_some());
    }

    fn report(game: &Gameplay, c: &CharacterState, position: [f32; 3], now: u64) -> movement::Decision {
        movement::validate(
            &movement::MovementState::new(c.zone_id, c.position, c.rotation),
            movement::MovementUpdate { position, direction: c.rotation, state: 16, unknown: 0 },
            c.zone_id, game.pad_interval(c, position, now, Duration::ZERO),
            Gameplay::speed_modifiers(Some(game)), None,
        ).decision
    }

    #[test]
    fn raven_lift_preserves_field_combat_and_limits_batched_motion_to_the_issued_arc() {
        use crate::{jump_relay::JumpImpulse, movement::Decision::Accept};
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        game.encounter = Some(EncounterEngine::load(&content, None).unwrap());
        game.field_engaged = true;
        let at = [-665., 2.405, 251.];
        let mut c = CharacterState { guid: 17, zone_id: 0, position: at, rotation: [0., 0., 1.] };
        let jump = Some(JumpImpulse { state: 4, unknown: 0, vertical_velocity: 7. });
        game.raven_step(&c, Some(at), 0, 4, jump);
        assert_ne!(report(&game, &c, [at[0], at[1] + 40., at[2]], 1_900), Accept);
        c.position[1] += 1.;
        game.raven_step(&c, Some(at), 500, 2, None);
        c.position = at;
        let landed = game.raven_step(&c, Some(at), 900, 1, None);
        let popup = game.finish_raven_step(&c, Some(at), 900, false, landed).unwrap();
        let height = le::f32(&popup, 12).unwrap();
        let peak = [at[0] + 10., at[1] + height, at[2]];
        let apex_ms = ((2. * height / GRAVITY).sqrt() * 1000.) as u64;
        let apex = 900 + apex_ms;
        // The whirl disappears before the jumper lands.
        game.raven_step(&c, None, 950, 4, jump);
        assert_ne!(report(&game, &c, peak, 950), Accept);
        assert_ne!(report(&game, &c, [at[0] + 50., peak[1], at[2]], apex), Accept);
        assert_eq!(report(&game, &c, peak, apex), Accept);
        c.position = peak;
        game.raven_step(&c, None, apex, 2, None);
        assert_eq!(report(&game, &c, at, apex + apex_ms), Accept);
        assert_ne!(report(&game, &c, at, apex + apex_ms + 2_000), Accept);
        c.zone_id = 1;
        assert_ne!(report(&game, &c, at, apex + apex_ms), Accept);
        game.reset_session();
        c.zone_id = 0;
        assert_ne!(report(&game, &c, at, apex + apex_ms), Accept);

        c.position = at;
        game.encounter.as_mut().unwrap().receive_field_damage(u32::MAX, 8_000, true);
        game.raven_step(&c, Some(at), 8_100, 4, jump);
        game.raven_step(&c, Some(at), 8_600, 2, None);
        let landed = game.raven_step(&c, Some(at), 9_000, 1, None);
        assert!(game.finish_raven_step(&c, Some(at), 9_000, false, landed).is_none());
    }

    #[test]
    fn only_a_live_arc_accepts_batched_climb_and_landing_without_correction() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        game.bind_npc_quest_catalogue(&content, 1).unwrap();
        quest(&mut game, SMALL, QuestOp::Complete);
        let mut c = CharacterState { guid: 1, zone_id: 0, position: PADS[0], rotation: [0., 0., 1.] };
        let height = launch(&mut game, &c, 0).unwrap();
        let peak = [680., c.position[1] + height, 2167.];
        use movement::Decision::Accept;
        assert_ne!(report(&game, &c, peak, 10), Accept);
        assert_ne!(report(&game, &c, [730., peak[1], 2150.], 3000), Accept);
        assert_eq!(report(&game, &c, peak, 3000), Accept);
        c.position = peak;
        assert_eq!(launch(&mut game, &c, 3000), None);
        assert_eq!(report(&game, &c, PADS[2], 5350), Accept);
        assert_ne!(report(&game, &c, PADS[2], 9000), Accept);
        c.zone_id = 1;
        assert_ne!(report(&game, &c, PADS[2], 5350), Accept);
        game.reset_session();
        c.zone_id = 0;
        assert_ne!(report(&game, &c, PADS[2], 5350), Accept);

        // A higher baked receiving shelf needs more lift for the same run.
        let [x, y, z] = PADS[2];
        let mut grid = crate::terrain::HeightGrid::new([x - 1., z - 1.], [x + 1., z + 1.], 1.).unwrap();
        grid.add_triangle([[x - 2., y + 4., z - 2.], [x + 4., y + 4., z - 2.], [x - 2., y + 4., z + 4.]]);
        game.set_terrain(Some(Arc::new(crate::terrain::Terrain::from_grids([(0, grid)]))));
        c.position = PADS[0];
        assert!(launch(&mut game, &c, 10_000).unwrap() > height);
    }
}
