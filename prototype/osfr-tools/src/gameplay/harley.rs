//! Hog Wild Harley. One viewer owns the hog; nobody owns another copy of the camp.
//! The journal saves Find and delivery, never an in-flight walk or a pressure clock.
use super::*;
use crate::encounter::{SharedFieldState, wire};
use crate::quest_engine::{QuestProgress, QuestStatus};
use crate::world_events::piece_052 as patrol;

pub(super) const HARLEY: u64 = 9_500_000_823;
const QUEST: u32 = 3_958_631;
// (R) Global.Text 440267..440285 names ten escort stages, not coordinates.
// Follow the FabledRealms road from the southeast camp via 1692..1694,
// 1646, 1645 and 1644. The last bend leaves the territory, not Pete's porch.
const START: [f32; 3] = [683., -2.05, 2012.];
const ROAD: [[f32; 3]; 10] = [
    [695., -2.8, 2009.],
    [710.527, -4.326, 2004.1],
    [742.267, -5.406, 1992.868],
    [769.066, -7.113, 1976.473],
    [764.996, -6.267, 1951.289],
    [757., -5.15, 1954.],
    [742., -0.15, 1959.],
    [719., 7.5, 1962.],
    [694.733, 14.65, 1962.728],
    [684.055, 16.486, 1945.167],
];
// Field name ids: Magus, Hunter and Scavenger. A Magus shares a combat
// definition with the Water Seeker, which isn't a member of this patrol.
const SANDSCALES: &[i32] = &[439_202, 5_102_869, 403_236];
// (R) Ward balance, pace, leash and restart rules. 440321 labels a self-heal;
// no retail damage, timing, ambush or kill quota is known.
const HEALTH: u32 = 100;
const PULSE_MS: u64 = 2_000;
const SPEED: f32 = 3.;
const FOLLOW: f32 = 13.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Home,
    Find,
    Escort,
}

fn phase(progress: Option<&QuestProgress>) -> Phase {
    match progress.filter(|p| p.status == QuestStatus::Active).map(|p| p.counts.as_slice()) {
        Some([0, 0, ..]) => Phase::Find,
        Some([_, 0, ..]) => Phase::Escort,
        _ => Phase::Home,
    }
}

#[derive(Clone, Debug)]
pub(super) struct Escort {
    phase: Phase,
    at: [f32; 3],
    next: usize,
    hp: u32,
    moving: bool,
    last_ms: u64,
    pressured: bool,
    pulse_ms: u64,
}

fn near(a: [f32; 3], b: [f32; 3], radius: f32) -> bool {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) <= radius * radius
}

impl Escort {
    fn spawn(home: Option<[f32; 3]>, out: &mut Outcome) -> io::Result<Self> {
        let at = home.unwrap_or(START);
        // (R) Dwarfhog body and home facing beside Wheelie Pete. The same
        // non-interactive GUID is excluded from passive NPC visibility.
        let heading = if home.is_some() {
            -2.490465
        } else {
            (ROAD[0][0] - at[0]).atan2(ROAD[0][2] - at[2])
        };
        let mut spawn = crate::world::content_spawn_template();
        spawn.actor_id = HARLEY;
        spawn.name_string_id = 439_945;
        spawn.model_id = 778;
        spawn.position = [at[0], at[1], at[2], 1.];
        spawn.rotation = [heading.sin(), 0., heading.cos(), 0.];
        spawn.is_interactable = 0;
        spawn.interact_range = 0;
        spawn.speed = SPEED;
        (spawn.walk_animation_id, spawn.run_animation_id, spawn.stand_animation_id) =
            patrol::locomotion_animation_ids();
        out.replies.push(crate::world::unframe_tunnel(&crate::startup_world::build_add_npc(&spawn))?);
        let escort = Self {
            phase: if home.is_some() { Phase::Home } else { Phase::Find },
            at,
            next: 0,
            hp: HEALTH,
            moving: false,
            last_ms: 0,
            pressured: false,
            pulse_ms: 0,
        };
        if home.is_none() {
            escort.show_health(out);
        }
        Ok(escort)
    }

    // As for director wards: update the bar and current HP, never synthesize
    // a strike, an enemy animation or a player's damage/kill credit.
    fn show_health(&self, out: &mut Outcome) {
        out.replies.extend([
            wire::enemy_hp(HARLEY, self.hp, HEALTH),
            wire::hitpoints(HARLEY, HARLEY, false, HEALTH as i32, self.hp as i32, 0, false),
        ]);
    }

    fn locomotion(&mut self, moving: bool, out: &mut Outcome) {
        if self.moving != moving {
            self.moving = moving;
            let pose = if moving { patrol::ANIM_ID_RUN } else { patrol::ANIM_ID_STAND };
            out.replies.push(patrol::animation_packet(HARLEY, pose, true));
        }
    }

    /// Only an unguarded final footfall with the owner present may deliver.
    fn advance(
        &mut self,
        owner: [f32; 3],
        threats: u32,
        now_ms: u64,
        terrain: Option<&crate::terrain::Terrain>,
        out: &mut Outcome,
    ) -> bool {
        let elapsed = now_ms.saturating_sub(self.last_ms).min(patrol::MAX_STEP_MS);
        self.last_ms = now_ms;
        let close = near(self.at, owner, FOLLOW);
        if self.pressured != (threats > 0) {
            self.pressured = threats > 0;
            self.pulse_ms = 0;
            if self.pressured {
                out.replies.push(chat::system("Protect Harley from the Sandscales!"));
            }
        }
        // Lag, a pause and a cleared threat cannot bank a later hit or heal.
        if self.pressured || (close && self.hp < HEALTH) {
            self.pulse_ms += elapsed;
            if self.pulse_ms >= PULSE_MS {
                self.pulse_ms -= PULSE_MS;
                self.hp = if self.pressured {
                    self.hp.saturating_sub(5 * threats)
                } else {
                    (self.hp + 5).min(HEALTH)
                };
                self.show_health(out);
            }
        } else {
            self.pulse_ms = 0;
        }
        if self.pressured || !close {
            self.locomotion(false, out);
            return false;
        }
        if let Some(&to) = ROAD.get(self.next) {
            let gap = flat_distance(self.at, to);
            let face = [(to[0] - self.at[0]) / gap, 0., (to[2] - self.at[2]) / gap];
            let step = SPEED * elapsed as f32 / 1000.;
            // Snap the last millimetre before f32 rounding can put us exactly
            // on the next point without consuming it (zero facing next tick).
            self.at = if step + 0.001 >= gap {
                self.next += 1;
                to
            } else {
                std::array::from_fn(|i| self.at[i] + (to[i] - self.at[i]) * step / gap)
            };
            if let Some(terrain) = terrain {
                self.at = terrain.snapped(0, self.at);
            }
            self.locomotion(true, out);
            out.replies.push(patrol::movement_packet(HARLEY, self.at, face));
        }
        if self.next == ROAD.len() {
            self.locomotion(false, out);
            return near(self.at, owner, 5.);
        }
        false
    }
}

impl Gameplay {
    pub(super) fn pin_harley(&self, wanted: &mut Option<crate::quest_journal::Pin>) {
        // Only the two positional stages, never Pete's turn-in.
        if let Some(pin) = wanted && pin.quest_id == QUEST && pin.guid == 0 {
            pin.guid = HARLEY;
            pin.position = self.harley.as_ref().filter(|h| h.phase == Phase::Escort).map_or(START, |h| h.at);
        }
    }

    fn dismiss_harley(&mut self, out: &mut Outcome) {
        if self.harley.take().is_some() {
            out.replies.push(SharedFieldState::removal(HARLEY));
        }
    }

    /// The host calls this after shared motion and player damage. These
    /// private replies never enter the field packet fan-out.
    pub fn tick_harley_shared(
        &mut self,
        character: &CharacterState,
        field: &SharedFieldState,
        now_ms: u64,
    ) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        if !self.is_opening() || self.harley.as_ref().is_some_and(|h| h.phase == Phase::Escort) {
            self.update_harley(character, Some(field), now_ms, &mut out)?;
            if out.changed || !out.replies.is_empty() {
                self.sync_tracked_target(character, &mut out);
            }
        }
        Ok(out)
    }

    pub(super) fn tick_harley(
        &mut self,
        character: &CharacterState,
        now_ms: u64,
        out: &mut Outcome,
    ) -> io::Result<()> {
        self.update_harley(character, None, now_ms, out)
    }

    fn update_harley(
        &mut self,
        character: &CharacterState,
        field: Option<&SharedFieldState>,
        now_ms: u64,
        out: &mut Outcome,
    ) -> io::Result<()> {
        let Some(quests) = self.npc_quests.as_ref().filter(|q| {
            character.zone_id == 0 && q.state().character_id == character.guid && q.is_enabled(QUEST)
        }) else {
            self.dismiss_harley(out);
            return Ok(());
        };
        let wanted = phase(quests.progress(QUEST));
        if self.encounter.as_ref().is_some_and(|e| e.state().player_health == 0 || e.active())
            || self.in_rehearsal() || self.visiting_house().is_some()
        {
            self.dismiss_harley(out);
            return Ok(());
        }
        let owner = character.position;
        if wanted == Phase::Home {
            let home = self.npc_interaction.as_ref().and_then(|n| n.location(HARLEY))
                .map(|(_, at)| at).filter(|&at| near(at, owner, 100.));
            if self.harley.as_ref().is_some_and(|h| h.phase != Phase::Home || Some(h.at) != home) {
                self.dismiss_harley(out);
            }
            if self.harley.is_none() && home.is_some() {
                self.harley = Some(Box::new(Escort::spawn(home, out)?));
            }
            return Ok(());
        }
        if self.activity_busy() {
            self.dismiss_harley(out);
            return Ok(());
        }
        if self.harley.as_ref().is_some_and(|h| h.phase == Phase::Home
            || (h.phase == Phase::Escort && wanted == Phase::Find)
            || (h.phase == Phase::Find && !near(START, owner, 100.)))
        {
            self.dismiss_harley(out);
        }
        if self.harley.is_none() && near(START, owner, 100.) {
            self.harley = Some(Box::new(Escort::spawn(None, out)?));
        }
        let Some(hog) = &mut self.harley else { return Ok(()) };
        if hog.phase == Phase::Find {
            // A resumed step two must find the replacement at camp too.
            if near(hog.at, owner, 4.) {
                let quests = self.npc_quests.as_mut().ok_or_else(|| unloaded("NPC quests"))?;
                let result = if wanted == Phase::Find {
                    let result = quests.personal_visit(QUEST, 0, owner)?;
                    if !result.changed { return Ok(()); }
                    Some(result)
                } else {
                    None
                };
                hog.phase = Phase::Escort;
                hog.last_ms = now_ms;
                if let Some(result) = result {
                    self.append_npc_quest_outcome_synced(result, out)?;
                }
            }
            return Ok(());
        }
        if now_ms.saturating_sub(hog.last_ms) < patrol::TICK_MS { return Ok(()); }
        let threats = match &self.encounter {
            Some(engine) => {
                let Some(n) = engine.field_pressure(field, hog.at, 11., SANDSCALES, now_ms) else {
                    return Ok(());
                };
                n
            }
            None => 0,
        };
        if hog.advance(owner, threats, now_ms, self.terrain.as_deref(), out) {
            let quests = self.npc_quests.as_mut().ok_or_else(|| unloaded("NPC quests"))?;
            let result = quests.personal_visit(QUEST, 0, hog.at)?;
            self.dismiss_harley(out);
            self.append_npc_quest_outcome_synced(result, out)?;
        } else if hog.hp == 0 {
            self.dismiss_harley(out);
            out.replies.push(chat::system("Harley fell! Find her back at the Sandscale camp to try again."));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delivered_but_not_turned_in_never_restarts() {
        let mut progress = QuestProgress { status: QuestStatus::Active, counts: vec![1, 0, 0] };
        assert_eq!(phase(Some(&progress)), Phase::Escort);
        progress.counts[1] = 1;
        assert_eq!(phase(Some(&progress)), Phase::Home);
        progress.counts = vec![0, 0, 0];
        progress.status = QuestStatus::Abandoned;
        assert_eq!(phase(Some(&progress)), Phase::Home);
    }

    #[test]
    fn pressure_while_owner_hangs_back_can_kill_but_never_awards_a_hit() {
        let mut out = Outcome::default();
        let mut hog = Escort::spawn(None, &mut out).unwrap();
        let away = ROAD[9];
        let mut now = 0;
        for _ in 0..200 {
            now += 250;
            assert!(!hog.advance(away, 1, now, None, &mut out));
            if hog.hp == 0 { break; }
        }
        assert_eq!(hog.hp, 0);
        assert_eq!(hog.at, START);
        assert!(!out.changed && out.nearby.is_empty());
        assert!(!out.replies.iter().any(|p| p.starts_with(&[32, 0, 7, 0])));
        let retry = Escort::spawn(None, &mut out).unwrap();
        assert_eq!((retry.phase, retry.at, retry.hp), (Phase::Find, START, HEALTH));
    }

    #[test]
    fn waiting_at_the_exit_or_returning_after_a_stall_cannot_skip_the_road() {
        let mut out = Outcome::default();
        let mut hog = Escort::spawn(None, &mut out).unwrap();
        let end = ROAD[9];
        assert!(!hog.advance(end, 0, 60_000, None, &mut out));
        assert_eq!(hog.at, START);
        assert!(!hog.advance(START, 0, 120_000, None, &mut out));
        assert!(flat_distance(hog.at, START) <= SPEED * 0.25 + 0.001);
        let mut now = 120_000;
        for _ in 0..400 {
            now += 250;
            let owner = if near(hog.at, end, 2.) { [end[0] + 8., end[1], end[2]] } else { hog.at };
            assert!(!hog.advance(owner, 0, now, None, &mut out));
            if hog.next == ROAD.len() { break; }
        }
        assert_eq!(hog.at, end);
        assert!(!hog.advance(end, 1, now + 250, None, &mut out));
        assert!(hog.advance(end, 0, now + 500, None, &mut out));
        assert_eq!(hog.hp, HEALTH, "no deferred damage after pressure clears");
    }
}
