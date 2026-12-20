//! Global.Text 29654–59, 440091–93; fr_quest_noggle_interrupted_f1f1c5.html:200:
//! power the small pads to reach the large ones. The client owns steering and
//! collision. Only socket interactions credit installations, never a landing.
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

/// Session-only launch receipt. Remains latched while standing on the pad,
/// but the movement allowance expires even if no movement reports arrive.
#[derive(Clone, Copy)]
pub(super) struct Flight {
    pad: usize,
    from: [f32; 3],
    started_ms: u64,
    velocity: f32,
}

impl Flight {
    // (R) Tolerate a delayed start and discrete physics steps, not arbitrary
    // movement during a cooldown. No fixed XZ bearing: players steer in air.
    fn on_arc(&self, position: [f32; 3], now_ms: u64) -> bool {
        let t = now_ms.saturating_sub(self.started_ms) as f32 / 1000.;
        let peak = self.velocity / GRAVITY;
        if t > 2. * peak + 0.8 || flat_distance(self.from, position) > ON_FOOT * t + 3. {
            return false;
        }
        let y = |s: f32| self.from[1] + s * (self.velocity - 0.5 * GRAVITY * s);
        let early = (t - 0.8).max(0.);
        let late = t + 0.1;
        // A player can also steer back down from the large pads to the valley.
        let low = y(early).min(y(late)).max(PADS[0][1]) - 3.;
        let high = y(peak.clamp(early, late)) + 3.;
        (low..=high).contains(&position[1])
    }
}

impl Gameplay {
    pub(super) fn step_on_noggle_pad(&mut self, c: &CharacterState, now_ms: u64, out: &mut Outcome) {
        if c.zone_id != 0 {
            self.noggle_flight = None;
            return;
        }
        let p = c.position;
        if let Some(flight) = self.noggle_flight {
            // A vertical return or a queued pose on the same pad is not another entry.
            if flat_distance(PADS[flight.pad], p) <= 3. {
                return;
            }
            if !flight.on_arc(p, now_ms) {
                self.noggle_flight = None;
            }
        }
        // sv_launch_pad_01_lod0.dme spans about 5.2 m, top Y +0.42.
        // (R) Stay inside the disc; don't launch someone flying overhead.
        let floor = |at| self.terrain.as_ref().map_or(at, |t| t.snapped(0, at));
        let Some(pad) = PADS.iter().position(|&at| {
            (p[0] - at[0]).abs() <= 2.25
                && flat_distance(p, at) <= 2.25
                && (p[1] - floor(at)[1]).abs() <= 1.25
        }) else { return };
        let quest = if pad < 2 { SMALL } else { LARGE };
        let Some(progress) = self.npc_quests.as_ref().and_then(|q| q.progress(quest)) else { return };
        // Each site has its own persisted objective. Abandon keeps counters,
        // but revokes access; returning to Noggle doesn't unpower the pads.
        if !matches!(progress.status, QuestStatus::Active | QuestStatus::Completed)
            || !progress.counts.starts_with(&[1, 1])
            || self.activity_busy()
            || self.encounter.as_ref().is_some_and(|e| e.state().player_health == 0)
        {
            return;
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
        self.noggle_flight = Some(Flight {
            pad, from: p, started_ms: now_ms, velocity: (2. * GRAVITY * height).sqrt(),
        });
        out.replies.push(pop_up(c.guid, height));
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
        if let Some(flight) = self.noggle_flight
            && elapsed < BATCH && c.zone_id == 0 && flight.on_arc(to, now_ms)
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

    #[test]
    fn only_a_live_arc_accepts_batched_climb_and_landing_without_correction() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        game.bind_npc_quest_catalogue(&content, 1).unwrap();
        quest(&mut game, SMALL, QuestOp::Complete);
        let mut c = CharacterState { guid: 1, zone_id: 0, position: PADS[0], rotation: [0., 0., 1.] };
        let height = launch(&mut game, &c, 0).unwrap();
        let peak = [680., c.position[1] + height, 2167.];
        let report = |game: &Gameplay, c: &CharacterState, position, now| {
            movement::validate(
                &movement::MovementState::new(c.zone_id, c.position, c.rotation),
                movement::MovementUpdate { position, direction: c.rotation, state: 16, unknown: 0 },
                c.zone_id, game.pad_interval(c, position, now, Duration::ZERO),
                Gameplay::speed_modifiers(Some(game)), None,
            ).decision
        };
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
