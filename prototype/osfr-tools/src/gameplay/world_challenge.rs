//! L937: in-world timed challenges (client minigame TYPE 1) in `Gameplay`.
//!
//! The giver's menu offers the challenge (39/16); the client's Go (39/5) lays the run out around
//! the giver; the host tick and the player's clicks drive it (`crate::world_challenge::Session`);
//! the end settles once through `MinigameRuns::finish`: a win pays the row's coins and the job's
//! XP through the one reward applier and credits `FinishMinigame` and `MinigameResult` to the
//! quests; a loss pays nothing. The run is session-only, like the other in-world games: a
//! reconnect drops it unpaid, and nothing is paid before the end.
//!
//! Adapted from the Sanctuary community server fork (BubbaJoeX), `Sanctuary.Game/Challenges/
//! ChallengeManager.cs` (AGPL-3.0, credited in NOTICE): its offer, start, abandon and end flow,
//! rebuilt on this crate's run lifecycle, reward applier and quest credit.
use super::*;
use crate::{
    minigame::{self, Activity, ActivityFinish, MinigameRuns, RunState},
    rewards::{RewardDisplay, RewardGrant},
    world_challenge::{self, Challenge, Challenges, End, Session, Setup, Step},
};

// qMVNGix9zZM 18-40s: twin fire trails appear past the green gate. Use a
// course-owned tag so stopping the run leaves consumable and pet auras intact.
const SPRINT_TAG: i32 = 0x5348_007f;
use crate::abilities::effect_packets::{encode_add_composite_effect, encode_remove_composite_effect};

const UNAVAILABLE: &str = "That challenge is not available right now.";
const BUSY: &str = "Finish what you are doing before you start a challenge.";
const JOB: &str = "You can't play this minigame because you don't have the required job.";
const FAR: &str = "Move closer to the challenge giver, then try again.";
const NO_ROOM: &str = "Not enough open ground. Try starting this challenge again.";
const UNPAID: &str = "Your reward could not be paid.";

/// The offer on the start screen, or the run after it.
#[derive(Clone, Copy)]
struct Offered {
    id: u32,
    instance: i32,
    /// Where the start screen went up: zoning away from it drops the offer.
    zone: u32,
    /// Guest of Honor replaces the worn job's bar, not necessarily the reward job's.
    profile: Option<i32>,
}

#[derive(Clone)]
pub(super) struct State {
    content: Option<Arc<Challenges>>,
    runs: MinigameRuns,
    offered: Option<Offered>,
    session: Option<Session>,
}

impl State {
    /// Load `world_challenges.json` if the content set has one and list each challenge in its
    /// giver's menu. A giver that is not NPC content is logged and left out.
    pub(super) fn load(
        directory: &Path,
        interaction: Option<&mut npc_interaction::NpcInteraction>,
    ) -> io::Result<Box<Self>> {
        let content = Challenges::load(directory)?.map(Arc::new);
        if let (Some(content), Some(interaction)) = (&content, interaction) {
            let offers: Vec<(u64, u32, u32)> = content
                .rows()
                .map(|row| (row.giver, row.id, row.name_id))
                .collect();
            for npc in interaction.set_challenge_gates(&offers) {
                npc_event(serde_json::json!({
                    "event": "challenge_giver_unknown_npc", "content_key": npc
                }));
            }
        }
        // Boxed: `Gameplay` is moved by value, and the debug gateway's test threads are near
        // their stack limit already.
        Ok(Box::new(Self {
            content,
            runs: MinigameRuns::new(world_challenge::FIRST_INSTANCE_ID)?,
            offered: None,
            session: None,
        }))
    }

    /// The start screen or the HUD is up: the player is busy.
    pub(super) fn is_active(&self) -> bool {
        self.runs.current_instance_id().is_some_and(|id| {
            matches!(
                self.runs.state(id),
                Some(RunState::Offered | RunState::Starting | RunState::Playing)
            )
        })
    }

    pub(super) fn playing(&self) -> bool {
        self.session.is_some()
    }

    pub(super) fn firework_profile(&self) -> Option<i32> {
        self.offered.filter(|o| o.id == world_challenge::GUEST_OF_HONOR && self.playing())?.profile
    }

    /// (R) The downhill leg covers roughly 310 m in 21 s after the green pair.
    /// Shared by the client stat and the gateway movement allowance.
    pub(super) fn downhill(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.challenge().id == world_challenge::SHOOSHBOOMING
            && s.done() != 0)
    }

    /// A reconnect drops whatever was up, unpaid; the new client holds no state of it.
    pub(super) fn reset(&mut self) {
        self.session = None;
        self.offered = None;
        let _ = self.runs.disconnect();
    }

    /// The end screen of a finished run is closed for good, so the next offer is not blocked.
    fn close_finished(&mut self) {
        let finished = self
            .runs
            .current_instance_id()
            .is_some_and(|id| matches!(self.runs.state(id), Some(RunState::Won | RunState::Lost)));
        if finished {
            let _ = self.runs.handle_client(&[26, 0, 42, 0]);
        }
    }

    fn cancel(&mut self, out: &mut Outcome, text: &str) {
        if let Some(offered) = self.offered.take() {
            let id = offered.instance;
            let game = offered.id as i32;
            let after_go = matches!(self.runs.state(id), Some(RunState::Starting | RunState::Playing));
            let _ = self.runs.disconnect();
            out.replies.push(chat::system(text));
            if after_go {
                // A zero result releases the client without settling a played loss.
                out.replies.extend(minigame::result_packets(id, game, false, 0, 0, 0)
                    .expect("zero stars and elapsed time fit the result packet"));
            } else {
                out.replies.push(minigame::state_remove_packet(id, game));
            }
        }
    }
}

/// The settled facts the shared lifecycle reports on the 39/18.
struct Verdict {
    won: bool,
    stars: u32,
    elapsed: u32,
    score: u32,
}

impl Activity for Verdict {
    fn score(&self) -> u32 {
        self.score
    }

    fn finish(&self) -> Option<ActivityFinish> {
        Some(ActivityFinish {
            won: self.won,
            stars: self.stars,
            elapsed_seconds: self.elapsed,
        })
    }
}

impl Gameplay {
    /// The job a challenge belongs to; 0 pays whichever is active.
    fn challenge_profile(&self, row: &Challenge) -> i32 {
        if row.profile != 0 {
            return row.profile;
        }
        self.profiles.as_ref().map_or(0, Profiles::active)
    }

    /// L927: a challenge pays the job's `activity_xp` where one challenge is one unit of its
    /// activity (a mail round, a race). A combat job's rate is per kill, so its skill tests keep
    /// the row's own constant (R).
    fn challenge_xp(&self, row: &Challenge) -> u32 {
        if row.pays_own_xp {
            return row.xp;
        }
        let profile = self.challenge_profile(row);
        match &self.profiles {
            Some(profiles) if profiles.kill_xp(profile).is_none() => {
                self.activity_xp(profile, row.xp)
            }
            _ => row.xp,
        }
    }

    fn challenge_available(&self, id: u32) -> bool {
        if id == world_challenge::SHOOSHBOOMING {
            return self.game_rules.membership.is_active_at(current_unix_seconds())
                && world_challenge::summit_unlocked(self.npc_quests.as_ref());
        }
        if let Some(gate) = world_challenge::chef_starter_gate(id) {
            return gate.open(self.npc_quests.as_ref());
        }
        if id == world_challenge::BIXIE_BUD_BLITZ {
            return world_challenge::blitz_unlocked(self.npc_quests.as_ref());
        }
        if id == world_challenge::GUEST_OF_HONOR {
            return self.active_profile().is_some()
                && self.npc_quests.as_ref().is_some_and(|engine| engine.wants_minigame(id));
        }
        if id == world_challenge::MISSING_SOCCER_BALLS {
            return self.npc_quests.as_ref().is_some_and(|engine| engine.wants_minigame(id));
        }
        if matches!(id, world_challenge::FLU_SEASON | world_challenge::MASTERLESS_NINJA) {
            let job = if id == world_challenge::MASTERLESS_NINJA { 2 } else { 11 };
            return self.active_profile() == Some(job)
                && self.npc_quests.as_ref().is_some_and(|engine| engine.wants_minigame(id));
        }
        if crate::world_challenge::bucket_quest(id).is_some() {
            return crate::world_challenge::bucket_unlocked(id, self.npc_quests.as_ref());
        }
        true
    }

    fn challenge_still_available(&self, offered: Offered) -> bool {
        (offered.id != world_challenge::GUEST_OF_HONOR || self.active_profile() == offered.profile)
            && self.challenge_available(offered.id)
    }

    /// The giver's menu choice: put the start screen (39/16) up. A refusal is one chat line.
    pub(super) fn begin_world_challenge(
        &mut self,
        id: u32,
        giver: u64,
        zone: u32,
    ) -> io::Result<Outcome> {
        let refuse = |text: &str| Outcome {
            replies: vec![chat::system(text)],
            ..Outcome::default()
        };
        let row = self
            .world_challenge
            .content
            .as_ref()
            .and_then(|content| content.get(id))
            .filter(|row| row.giver == giver && self.challenge_available(id))
            .cloned();
        let Some(row) = row else {
            return Ok(refuse(UNAVAILABLE));
        };
        if id == world_challenge::GUEST_OF_HONOR
            && (zone != crate::world::OPEN_WORLD_ZONE
                || self.content_npc_key(world_challenge::FIREWORK_CART) != Some(giver))
        {
            return Ok(refuse(UNAVAILABLE));
        }
        if self.activity_busy() {
            return Ok(refuse(BUSY));
        }
        let locked = row.profile != 0
            && self
                .profiles
                .as_ref()
                .is_some_and(|profiles| !profiles.state().unlocked.contains(&row.profile));
        if locked {
            return Ok(refuse(JOB));
        }
        self.world_challenge.close_finished();
        let offer = self
            .world_challenge
            .runs
            .offer(row.run_spec(self.challenge_xp(&row)))?;
        let Some(instance) = self.world_challenge.runs.current_instance_id() else {
            return Ok(refuse(BUSY));
        };
        if !offer.accepted {
            return Ok(refuse(BUSY));
        }
        self.world_challenge.offered = Some(Offered { id, instance, zone, profile: self.active_profile() });
        let mut out = Outcome { changed: true, ..Outcome::default() };
        if let Some(quest) = crate::world_challenge::bucket_quest(id)
            && let Some(engine) = &mut self.npc_quests
        {
            let result = engine.use_bucket(quest, giver)?;
            self.append_npc_quest_outcome_synced(result, &mut out)?;
        }
        out.replies.extend(offer.replies);
        Ok(out)
    }

    /// The daily wheel's and the in-world challenge's client packets.
    pub(super) fn handle_open_world_games(
        &mut self,
        inner: &[u8],
        character: &CharacterState,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        if let Some(out) = self.handle_daily_wheel(inner, character.guid)? {
            return Ok(Some(out));
        }
        self.handle_world_challenge(inner, character, now_ms)
    }

    /// The run's client packets: a click on one of its things, and the shared 39/x lifecycle
    /// (Go, leave, the automatic acknowledgement) and 26/42 close while it is on the screen.
    /// `None` leaves every other packet to later owners.
    pub(super) fn handle_world_challenge(
        &mut self,
        inner: &[u8],
        character: &CharacterState,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        if inner.starts_with(&[36, 0, 10, 0])
            && let Some(offered) = self.world_challenge.offered
            && offered.id == world_challenge::MAIL_MARKSMAN
            && let Some(session) = self.world_challenge.session.as_mut()
        {
            use crate::item_bar::use_wire::{ActivateRequest, Target, decode_client_request_start_ability};

            let step = if offered.zone != character.zone_id {
                Step { end: Some(End::Left), ..Step::default() }
            } else if decode_client_request_start_ability(inner) == Some(ActivateRequest {
                bar: 3, slot: 0, target: Target::Guid(character.guid),
            }) {
                session.throw_mail(character.position, now_ms)
            } else {
                Step { packets: vec![crate::abilities::unsupported_cast_failure()], end: None }
            };
            return Ok(Some(self.world_challenge_step(step, character, now_ms)));
        }
        // A queued press aimed at a removed course actor must not turn into a
        // job attack on the shared field after Quit, timeout or a job switch.
        if inner.starts_with(&[36, 0, 10, 0]) && self.world_challenge.firework_profile().is_none()
            && le::u32(inner, 12) == Some(0)
            && le::u64(inner, 16).is_some_and(world_challenge::is_challenge_prop)
        {
            return Ok(Some(Outcome::default()));
        }
        let Some(offered) = self.world_challenge.offered else {
            return Ok(None);
        };
        // Own the whole temporary bar before the item, power-up and shared
        // combat routers, including invalid slots and the menu's basic attack.
        if let Some(profile) = self.world_challenge.firework_profile()
            && (matches!(inner, [36, 0, 10 | 12, 0, ..])
                || inner.starts_with(&[26, 0, 10, 0]) && le::i32(inner, 12) == Some(103))
        {
            let mut out = Outcome::default();
            if self.quest_course_interrupted(offered, character) {
                self.finish_world_challenge(End::Left, now_ms, character.guid, &mut out);
            } else if let Some(session) = self.world_challenge.session.as_mut() {
                if session.elapsed_seconds(now_ms) >= session.challenge().time_limit_seconds {
                    self.finish_world_challenge(End::TimedOut, now_ms, character.guid, &mut out);
                } else if inner.starts_with(&[36, 0, 12, 0]) {
                    let id = crate::abilities::parse_definition_request(inner)?;
                    out.replies.extend(crate::abilities::definition_reply(&world_challenge::firework_bar(profile), id));
                } else if inner.starts_with(&[36, 0, 10, 0]) && inner.len() == 24
                    && le::u32(inner, 4) == Some(1) && le::u32(inner, 12) == Some(0)
                    && let (Some(slot @ 0..=1), Some(target)) = (le::u32(inner, 8), le::u64(inner, 16))
                {
                    let step = session.firework_cast(character.guid, slot, target, character.position, now_ms);
                    out = self.world_challenge_step(step, character, now_ms);
                } else {
                    out.replies.push(crate::abilities::unsupported_cast_failure());
                }
            }
            return Ok(Some(out));
        }
        if inner.starts_with(&[26, 0, 8, 0]) && self.world_challenge.playing() {
            if self.quest_course_interrupted(offered, character) {
                let mut out = Outcome::default();
                self.finish_world_challenge(End::Left, now_ms, character.guid, &mut out);
                return Ok(Some(out));
            }
            let step = npc_interaction::decode_npc_interact_26_8(inner).ok().and_then(|request| {
                // A click can beat the next tick after zoning. Never score it against
                // the old course or swallow a regular NPC click in the new zone.
                if offered.zone != character.zone_id {
                    return world_challenge::is_challenge_prop(request.target).then_some(Step {
                        end: Some(End::Left),
                        ..Step::default()
                    });
                }
                // Resolve shared buckets through the visible actor table, not a guessed key.
                let target = if crate::world_challenge::bucket_quest(offered.id).is_some()
                    && !crate::world_challenge::is_challenge_prop(request.target)
                {
                    self.content_npc_key(request.target)?
                } else {
                    request.target
                };
                self.world_challenge.session.as_mut()?.click(target, character.position, now_ms)
            });
            return match step {
                Some(step) => Ok(Some(self.world_challenge_step(step, character, now_ms))),
                None => Ok(None),
            };
        }
        let runs = &self.world_challenge.runs;
        // Closing the start screen sends 26/42 and then 39/6: only the 39/6 answers it.
        // A finished course doesn't block a new activity. After its 39/7 ack,
        // the next unnumbered Close can belong to that newer game (e.g. Seaside
        // Mail Sorting after Invitation Investigation), not the old results.
        let close = inner == [26, 0, 42, 0] && match runs.state(offered.instance) {
            None | Some(RunState::Offered) => false,
            Some(RunState::Won | RunState::Lost) => !self.activity_busy(),
            _ => true,
        };
        if !(runs.names_run(inner) || close) {
            return Ok(None);
        }
        // Quitting mid-game still needs the 39/18, or the client's HUD never comes back
        // (`009bf190`; the same trap as `minigame.rs`'s closing note).
        if inner.starts_with(&[39, 0, 6]) && self.world_challenge.session.is_some() {
            // names_run also recognizes the previous instance. Only the current
            // run's complete Leave may bypass handle_client to show a loss.
            if inner[3..7] != offered.instance.to_le_bytes() || inner[7..] != [0xff; 8] {
                return Ok(Some(Outcome::default()));
            }
            let mut out = Outcome::default();
            self.finish_world_challenge(End::Left, now_ms, character.guid, &mut out);
            return Ok(Some(out));
        }
        let run = self.world_challenge.runs.handle_client(inner)?;
        if !run.accepted {
            return Ok(None);
        }
        let mut out = Outcome {
            changed: run.changed,
            ..Outcome::default()
        };
        match run.state {
            Some(RunState::Starting) => {
                self.start_world_challenge(run.replies, character, now_ms, &mut out)?;
            }
            Some(RunState::Cancelled) => {
                // The player left the game: its things and HUD go, and no verdict is shown.
                if self.world_challenge.downhill() {
                    out.replies.push(encode_remove_composite_effect(character.guid, SPRINT_TAG));
                }
                if let Some(session) = self.world_challenge.session.take() {
                    out.replies.extend(session.cleanup_packets());
                    if session.challenge().id == world_challenge::GUEST_OF_HONOR {
                        self.restore_firework_bar(&mut out);
                    }
                    if session.challenge().replacement().is_some() {
                        self.set_challenge_replacement(None, &mut out)?;
                    }
                }
                self.world_challenge.offered = None;
                out.replies.extend(run.replies);
            }
            Some(RunState::Closed) => self.world_challenge.offered = None,
            _ => out.replies.extend(run.replies),
        }
        Ok(Some(out))
    }

    /// A stale interaction after zoning, changing jobs or abandoning the quest cannot score.
    fn quest_course_interrupted(&self, offered: Offered, character: &CharacterState) -> bool {
        let quest_course = matches!(offered.id, world_challenge::MASTERLESS_NINJA | world_challenge::LIVE_BAIT
            | world_challenge::SHOOSHBOOMING | world_challenge::MISSING_SOCCER_BALLS
            | world_challenge::GUEST_OF_HONOR) || world_challenge::chef_starter_gate(offered.id).is_some();
        quest_course
            && self.world_challenge.playing()
            && (offered.zone != character.zone_id || !self.challenge_still_available(offered))
    }

    // A job change or quest abandonment and a second input can arrive in one tick.
    pub(super) fn interrupt_fireworks_on_change(
        &mut self, character: &CharacterState, now_ms: u64, out: &mut Outcome,
    ) {
        if let Some(offered) = self.world_challenge.offered
            && offered.id == world_challenge::GUEST_OF_HONOR && self.world_challenge.playing()
            && (out.zoning.is_some() || out.scene_zoning.is_some() || out.relocation.is_some()
                || out.changed && self.quest_course_interrupted(offered, character))
        {
            self.finish_world_challenge(End::Left, now_ms, character.guid, out);
        }
    }

    fn restore_firework_bar(&self, out: &mut Outcome) {
        if let Some(profile) = self.active_profile() {
            match self.ability_activation_for(profile) {
                Ok(bar) => out.replies.extend(bar),
                Err(error) => npc_event(serde_json::json!({
                    "event": "world_challenge_refresh_failed", "error": error.to_string()
                })),
            }
        }
    }

    /// Per-viewer: the shared writer sees the revision, the local writer refreshes immediately.
    fn set_challenge_replacement(
        &mut self, replacement: Option<world_challenge::Replacement>, out: &mut Outcome,
    ) -> io::Result<()> {
        if let Some(view) = &mut self.npc_visibility {
            view.set_challenge_replacement(replacement);
            out.replies.extend(view.refresh()?);
        }
        Ok(())
    }

    /// Go was pressed: lay the run out around the giver, or refuse it where it cannot be.
    fn start_world_challenge(
        &mut self,
        ack: Vec<Vec<u8>>,
        character: &CharacterState,
        now_ms: u64,
        out: &mut Outcome,
    ) -> io::Result<()> {
        let Some(offered) = self.world_challenge.offered else { return Ok(()) };
        let session = match self.plan_world_challenge(offered, character, now_ms) {
            Ok(session) => session,
            Err(reason) => {
                // Without 39/17 the client processes the loss but skips its HUD teardown.
                // Acknowledge Go without installing a session, timer, targets or abilities.
                out.replies.extend(ack);
                self.world_challenge.cancel(out, reason);
                return Ok(());
            }
        };
        let row = session.challenge();
        npc_event(serde_json::json!({
            "event": "world_challenge_laid", "id": row.id, "stages": session.laid_positions()
        }));
        if let Some(replacement) = row.replacement() {
            self.set_challenge_replacement(Some(replacement), out)?;
        }
        let (before, after) = session.start_packets();
        out.replies.extend(before);
        out.replies.extend(ack);
        out.replies.extend(after);
        self.world_challenge.runs.started(offered.instance);
        self.world_challenge.session = Some(session);
        if offered.id == world_challenge::BOOBY_TRAPPED {
            self.npc_quest_event(crate::quest_engine::QuestEvent::CarInspectionStarted, out)?;
        }
        if let Some(profile) = self.world_challenge.firework_profile() {
            out.replies.extend(self.ability_activation_for(profile)?);
        }
        Ok(())
    }

    fn plan_world_challenge(
        &self,
        offered: Offered,
        character: &CharacterState,
        now_ms: u64,
    ) -> Result<Session, &'static str> {
        let content = self.world_challenge.content.as_ref().ok_or(UNAVAILABLE)?;
        let row = content.get(offered.id)
            .filter(|_| offered.zone == character.zone_id && self.challenge_still_available(offered))
            .ok_or(UNAVAILABLE)?;
        let tuning = content.tuning();
        let interaction = self.npc_interaction.as_ref();
        let (_, giver) = interaction.and_then(|npcs| npcs.location(row.giver)).ok_or(UNAVAILABLE)?;
        if !Session::within_start_range(tuning, giver, character.position)
            || (row.id == world_challenge::GUEST_OF_HONOR
                && (self.content_npc_key(world_challenge::FIREWORK_CART) != Some(row.giver)
                    || self.overworld_actor_distance_sq(character, world_challenge::FIREWORK_CART).is_none()))
            || ((row.ordered_contacts || row.pursuit().is_some() || row.id == world_challenge::SHOOSHBOOMING)
                && (offered.zone != character.zone_id
                    || !interaction.is_some_and(|npcs| {
                        npcs.in_reach(row.giver, character.zone_id, character.position)
                    })))
        {
            return Err(FAR);
        }
        let recipients = (row.stages.iter())
            .flat_map(|stage| stage.recipients.iter().copied().chain(stage.bucket.map(|b| b.key)))
            .filter_map(|key| {
                let position = interaction
                    .and_then(|npcs| npcs.location(key))
                    .map(|(_, at)| at)
                    .or_else(|| self.npc_visibility.as_ref()?.actor_position(key))?;
                Some((key, position))
            })
            .collect();
        let zone = character.zone_id;
        let terrain = self.terrain.as_ref();
        let flat = !terrain
            .is_some_and(|terrain| terrain.grid(zone).is_some());
        let ground = |x: f32, z: f32| terrain?.height_at(zone, x, z);
        let (clearance, body, step) = (tuning.prop_clearance, tuning.body_height, tuning.walk_step);
        let prop_floor = |x: f32, z: f32, from: f32| {
            terrain?.obstacles().surface_below(zone, x, z, from + step, 2.0 * step)
        };
        let blocked = |a: [f32; 3], b: [f32; 3]| {
            terrain.is_some_and(|t| t.obstacles().segment_blocked(zone, a, b, clearance, body))
        };
        let setup = Setup {
            instance: offered.instance,
            zone_id: zone,
            giver,
            recipients,
            xp: self.challenge_xp(row),
            now_ms,
            seed: now_ms
                ^ character.guid.rotate_left(17)
                ^ (u64::from(offered.instance as u32) << 32),
            ground: &ground,
            blocked: &blocked,
            prop_floor: &prop_floor,
            flat,
        };
        Session::plan(row, tuning, setup).ok_or(NO_ROOM)
    }

    /// The host tick (the common world path runs it from `pet_tick`): the deadline, the area, and
    /// walking over things.
    pub(super) fn tick_world_challenge(
        &mut self,
        character: &CharacterState,
        now_ms: u64,
        out: &mut Outcome,
    ) {
        out.replies.extend(self.daily_wheel.day_rollover()); // the wheel's count at UTC midnight
        let Some(offered) = self.world_challenge.offered else { return };
        if self.quest_course_interrupted(offered, character) {
            self.finish_world_challenge(End::Left, now_ms, character.guid, out);
            return;
        }
        if offered.zone != character.zone_id
            && self.world_challenge.runs.state(offered.instance) == Some(RunState::Offered)
        {
            self.world_challenge.cancel(out, UNAVAILABLE);
        }
        let Some(session) = self.world_challenge.session.as_mut() else { return };
        let green_gate = session.challenge().id == world_challenge::SHOOSHBOOMING && session.done() == 0;
        let step = session.tick(character.zone_id, character.position, now_ms);
        if green_gate && session.done() != 0 {
            out.replies.push(encode_add_composite_effect(character.guid, SPRINT_TAG, 12, character.guid));
        }
        out.replies.extend(step.packets);
        if let Some(end) = step.end {
            self.finish_world_challenge(end, now_ms, character.guid, out);
        }
    }

    fn world_challenge_step(
        &mut self,
        step: Step,
        character: &CharacterState,
        now_ms: u64,
    ) -> Outcome {
        let mut out = Outcome {
            replies: step.packets,
            ..Outcome::default()
        };
        if let Some(end) = step.end {
            self.finish_world_challenge(end, now_ms, character.guid, &mut out);
        }
        out
    }

    /// Settle on a staged copy, so a refusal part-way changes nothing. A run that cannot settle
    /// is dropped with its course taken away, not retried every tick.
    fn finish_world_challenge(&mut self, end: End, now_ms: u64, player: u64, out: &mut Outcome) {
        if self.world_challenge.downhill() {
            out.replies.push(encode_remove_composite_effect(player, SPRINT_TAG));
        }
        let restore_bar = self.world_challenge.firework_profile().is_some();
        let reveal = self.world_challenge.session.as_ref()
            .is_some_and(|s| s.challenge().replacement().is_some());
        let mut staged = self.clone();
        let mut settled = Outcome::default();
        match staged.settle_world_challenge(end, now_ms, player, &mut settled) {
            Ok(()) => {
                *self = staged;
                out.absorb(settled);
            }
            Err(error) => {
                npc_event(serde_json::json!({
                    "event": "world_challenge_unsettled", "error": error.to_string()
                }));
                if let Some(session) = self.world_challenge.session.take() {
                    out.replies.extend(session.cleanup_packets());
                }
                self.world_challenge.cancel(out, UNPAID);
            }
        }
        if restore_bar {
            self.restore_firework_bar(out);
        }
        if reveal && let Err(error) = self.set_challenge_replacement(None, out) {
            npc_event(serde_json::json!({
                "event": "world_challenge_refresh_failed", "error": error.to_string()
            }));
        }
    }

    fn settle_world_challenge(
        &mut self,
        end: End,
        now_ms: u64,
        player: u64,
        out: &mut Outcome,
    ) -> io::Result<()> {
        let (Some(session), Some(offered)) = (
            self.world_challenge.session.take(),
            self.world_challenge.offered,
        ) else {
            return Ok(());
        };
        let row = Arc::clone(session.challenge());
        let won = end == End::Won && self.challenge_still_available(offered);
        let grant = self.challenge_grant(&row, &session, now_ms, player);
        let snapshot = self.reward_snapshot();
        // apply_grant raises the base amounts once. Display the same settlement-time
        // boost, including a scroll bought after the offer or expired during the run.
        let mut verdict = Verdict {
            won,
            stars: if won && !grant.job_xp.is_empty() {
                snapshot.boost.stars(session.xp())
            } else {
                0
            },
            elapsed: session.elapsed_seconds(now_ms),
            score: session.done(),
        };
        let runs = &mut self.world_challenge.runs;
        let paid = if won {
            runs.finish(offered.instance, &verdict, Some((&snapshot, &grant)))
                .ok()
        } else {
            None
        };
        let run = match paid {
            Some(run) => run,
            None if won => {
                out.replies.push(chat::system(UNPAID));
                verdict.stars = 0;
                runs.finish_win_without_reward(offered.instance, &verdict)?
            }
            None => runs.finish(offered.instance, &verdict, None)?,
        };
        out.replies.extend(session.ending_packets(won.then_some(verdict.stars), now_ms));
        if run.reward_state.is_some() {
            // The score screen's rewards tab reads the bundle this replaces.
            let mut spec = row.run_spec(session.xp());
            let coins = snapshot.boost.coins(grant.coins);
            spec.reward_bundles = row.bundles(Some((coins, verdict.stars)), session.xp());
            out.replies
                .push(minigame::reward_update_packet(offered.instance, &spec)?);
        }
        out.replies.extend(run.replies.iter().cloned());
        out.replies.extend(run.reward_packets);
        if let Some(next) = run.reward_state {
            self.adopt_reward_state(next, out)?;
        }
        if won {
            self.npc_minigame_win(&run.replies, out)?;
        }
        Ok(())
    }

    /// A win's pay: the row's coins, the bonuses made, and the job's XP (nothing for a job the
    /// content lacks).
    fn challenge_grant(
        &self,
        row: &Challenge,
        session: &Session,
        now_ms: u64,
        player: u64,
    ) -> RewardGrant {
        let profile = self.challenge_profile(row);
        let job_xp = if self.profiles.is_some() && profile != 0 && session.xp() > 0 {
            BTreeMap::from([(profile, session.xp())])
        } else {
            BTreeMap::new()
        };
        RewardGrant {
            coins: row.coins.saturating_add(session.bonus_coins(now_ms)),
            items: Vec::new(),
            job_xp,
            sc: 0,
            display: RewardDisplay {
                source_guid: player,
                player_guid: player,
                reward_kind: 0,
                icon_id: row.icon_id as i32,
                name_id: row.name_id as i32,
                rows: Vec::new(),
            },
        }
    }
}

#[cfg(test)]
mod tests;
