//! Fanbyte Shambler Madness / You'll Need a Cold Shower: click the wandering
//! targets, not a combat ability. The last challenge is MiniGameData 801.
//! dnabluW9Tyo 0:04–0:10 shows the barrel, Go and key 1; 0:12–0:48 shows
//! knockdowns, broken pursuit and three successive counters, with no timer.
use super::*;
use crate::{
    abilities::effect_packets::encode_play_composite_effect,
    consumable_effects::{encode_remove_temporary_appearance, encode_temporary_appearance},
    encounter::wire::{animation, speed},
    enemies::movement_packet,
    item_bar::use_wire,
    minigame::{self, Activity, ActivityFinish, Goal, MinigameRuns, RunMode, RunSpec},

    opening_abilities,
    quest_engine::{FARM_REGINALD, FarmAction, ObjectiveKind, QuestStatus},
    quest_markers,

};
use std::sync::atomic::{AtomicI32, Ordering};
use actors::{Point, REACH, near, spawn};
mod lanes;
use lanes::Lanes;
const MADNESS: u32 = 3_960_103;
const SHOWER: u32 = 3_960_107;
const FLORENS: u32 = 3_960_109;
const GAME: i32 = 801;
const COINS: u32 = 23; // Fanbyte Do Florens Count as Vegetables, primary goal
const WAVE: u32 = 8;
const CHASE_SPEED: f32 = 4.5;
const RETURN_SPEED: f32 = 3.;
const ILLUSION: i32 = 435_839; // (R) ability key from its locale, not an item
const MASKS: i32 = 4010; // ImageSetMappings 1024/5, icon_emote_masks_32
// (R) Centre of the gate lane, between Reginald and the machine (0:04, 0:26).
const GAS: Point = [1403., GROUND, 751.];

static NEXT_GAME: AtomicI32 = AtomicI32::new(801_000_001);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Task {
    Madness,
    Shower,
    Barrel,
    Cure,
    Replay,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Scene(Option<Box<Challenge>>);

#[derive(Clone, Debug)]
struct Challenge {
    task: Task,
    route: [Point; 8],
    lanes: Lanes,
    actors: Vec<Walker>,
    last: u64,
    ready: u64,
    barrel: u64,
    marker: Option<i32>,
    game: Option<Game>,
}

#[derive(Clone, Debug)]
struct Walker {
    guid: u64,
    pos: Point,
    home: Point,
    waypoint: usize,
    following: bool,
    moving: bool,
}

#[derive(Clone, Debug)]
struct Game {
    runs: MinigameRuns,
    instance: i32,
    player: u64,
    profile: i32,
    restore: Packets,
    prize: u32,
    started: Option<u64>,
    floren: bool,
    score: u32,
}



impl Walker {
    fn new(guid: u64, pos: Point, waypoint: usize) -> Self {
        Self {
            guid,
            pos,
            home: pos,
            waypoint,
            following: false,
            moving: false,
        }
    }

    fn follow(&mut self, following: bool, out: &mut Outcome) {
        if self.following != following {
            self.following = following;
            let rate = if following { CHASE_SPEED } else { RETURN_SPEED };
            out.replies.push(speed(self.guid, rate));
        }
    }

    fn walk(&mut self, lanes: &Lanes, to: Point, distance: f32, out: &mut Outcome) {
        let to = if self.pos == to { to } else { lanes.steer(self.pos, to) };
        let dx = to[0] - self.pos[0];
        let dz = to[2] - self.pos[2];
        let len = (dx * dx + dz * dz).sqrt();
        let moving = len > 0.05;
        if self.moving != moving {
            self.moving = moving;
            out.replies
                .push(animation(self.guid, if moving { 3 } else { 1 }, true));
        }
        if moving {
            let heading = [dx / len, 0., dz / len];
            self.pos[0] += heading[0] * distance.min(len);
            self.pos[2] += heading[2] * distance.min(len);
            out.replies
                .push(movement_packet(self.guid, self.pos, heading));
        }
    }
}

fn goal(wave: u32, prize: u32) -> Goal {
    let name = 435846 + 2 * wave;
    Goal {
        id: name,
        name_id: name,
        description_id: name + 1,
        category: if wave == 2 { 4 } else { wave + 1 },
        bonus: wave == 2,
        stars: 0,
        coins: if wave == 0 { prize as i32 } else { 0 },
        total: WAVE,
        failure_condition: false,
        members_only: false,
    }
}

fn illusion_definition() -> Vec<u8> {
    opening_abilities::definition(ILLUSION, 435839, 435840, MASKS, 0)
}

impl Game {
    fn card(prize: u32) -> RunSpec {
        let mut spec = RunSpec::empty(GAME, 1, RunMode::InWorld);
        spec.name_id = 435662;
        spec.description_id = 435843;
        spec.icon_id = 35556;
        spec.objectives = (0..3).map(|wave| goal(wave, prize)).collect();
        spec.reward_bundles[0] = 1;
        spec.reward_bundles[1..5].copy_from_slice(&prize.to_le_bytes());
        spec
    }

    fn offer(player: u64, profile: i32, prize: u32, out: &mut Outcome) -> io::Result<Self> {
        let instance = NEXT_GAME
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |id| {
                (id < 802_000_000).then_some(id + 1)
            })
            .map_err(|_| invalid("Floren instance range exhausted"))?;
        let mut runs = MinigameRuns::new(instance)?;
        out.replies.extend(runs.offer(Self::card(prize))?.replies);
        Ok(Self {
            runs,
            instance,
            player,
            profile,
            prize,
            restore: Vec::new(),
            started: None,
            floren: false,
            score: 0,
        })
    }

    fn start(&mut self, ms: u64, restore: Packets, out: &mut Outcome) {
        self.started = Some(ms);
        self.restore = restore;
        self.runs.started(self.instance);
        let mut bar = vec![36, 0, 5, 0];
        bar.extend(self.profile.to_le_bytes());
        bar.extend(8_i32.to_le_bytes());
        opening_abilities::ability_entry(&mut bar, ILLUSION, 0, MASKS, 435839, 0.);
        bar.extend([0; 7 * 4]);
        out.replies.extend([illusion_definition(), bar]);
        out.replies.push(chat::system(
            "Press 1 to become a Floren. Get close, then lead the shamblers back to the green gas. Don't let them catch you!",
        ));
    }

    fn revert(&mut self, out: &mut Outcome) {
        if self.floren {
            self.floren = false;
            out.replies
                .push(encode_remove_temporary_appearance(self.player));
        }
    }

    fn cleanup(&mut self, out: &mut Outcome) {
        self.revert(out);
        if self.started.is_some() {
            out.replies.extend(minigame::goal_panel_clear_packets());
            out.replies.append(&mut self.restore);
        }
    }
}

struct Verdict {
    score: u32,
    seconds: u32,
    won: bool,
}

impl Activity for Verdict {
    fn score(&self) -> u32 {
        self.score
    }

    fn finish(&self) -> Option<ActivityFinish> {
        Some(ActivityFinish {
            won: self.won,
            stars: 0,
            elapsed_seconds: self.seconds,
        })
    }
}

impl Scene {
    // The challenge owns this private actor, not the housing fixture table.
    // A cancelled run can be restarted at the barrel; a live run uses its own goals.
    pub(super) fn barrel_target(&self) -> Option<(u64, Point)> {
        let c = self.0.as_ref()?;
        (matches!(c.task, Task::Barrel | Task::Cure) && c.game.is_none()).then_some((c.barrel, GAS))
    }

    pub(super) fn active(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|c| !c.actors.is_empty() || c.game.is_some())
    }

    pub(super) fn leave(&mut self, out: &mut Outcome) {
        let Some(mut c) = self.0.take() else { return };
        c.clear_actors(out);
        if let Some(mut game) = c.game.take() {
            // In play the client needs the 39/18 verdict before 39/19 to
            // restore its HUD. The pending Go card only needs removal.
            if game.started.is_some() {
                let loss = Verdict {
                    score: game.score,
                    seconds: 0,
                    won: false,
                };
                if let Ok(result) = game.runs.finish(game.instance, &loss, None) {
                    out.replies.extend(result.replies);
                }
            } else {
                out.replies
                    .push(minigame::state_remove_packet(game.instance, GAME));
            }
            game.cleanup(out);
        }
        if c.barrel != 0 {
            c.clear_marker(out);
            out.replies.push(farming::exit_packet(c.barrel, 0));
        }
    }
}

impl Challenge {
    fn clear_marker(&mut self, out: &mut Outcome) {
        if let Some(image) = self.marker.take() {
            out.replies
                .extend(quest_markers::encode_remove_notifications(&[(
                    self.barrel,
                    image,
                )]));
        }
    }

    fn clear_actors(&mut self, out: &mut Outcome) {
        for a in self.actors.drain(..) {
            if a.guid == FARM_REGINALD {
                out.replies
                    .push(movement_packet(a.guid, a.home, [0., 0., -1.]));
                out.replies.push(animation(a.guid, 1, true));
            } else {
                out.replies.push(farming::exit_packet(a.guid, 0));
            }
        }
    }

    // The wiki specifies a click, not a crop or a charge from the can.
    fn douse(&mut self, index: usize, at: &CharacterState, ms: u64, out: &mut Outcome) -> bool {
        let actor = &self.actors[index];
        if !near(at.position, actor.pos, REACH) {
            out.replies
                .push(chat::system("Move closer to hose that shambler down."));
            return false;
        }
        if ms < self.ready {
            return false;
        }
        // A second hit is legal halfway through farm_water's three seconds.
        // Only interrupt our previous douse, and only on a successful hit.
        if self.ready != 0 && ms - self.ready < 1_500 {
            out.replies.push(stop_action(at.guid, 3_900_004));
        }
        self.ready = ms.saturating_add(1_500);
        out.replies.push(farming::action_animation(at.guid, 3_900_004));
        if actor.guid == FARM_REGINALD {
            out.replies
                .push(encode_play_composite_effect(actor.guid, 16298, actor.pos));
            out.replies.push(chat::string_say(actor.guid, 435690));
        } else {
            out.replies
                .push(farming::exit_packet(actor.guid, 16298));
            self.actors.swap_remove(index);
        }
        true
    }
    fn wave(&mut self, wave: u32, out: &mut Outcome) -> io::Result<()> {
        let prize = self.game.as_ref().ok_or_else(|| invalid("missing Floren run"))?.prize;
        let row = goal(wave, prize);
        out.replies.extend([
            minigame::goal_row_packet(&row),
            minigame::goal_activate_packet(&row),
        ]);
        for (i, pos) in self.route.into_iter().enumerate() {
            // Necrowartzombie 01 and 02: purple and pink mushroom caps.
            let id = spawn(pos, 435852 + wave as i32, 71 + (i % 2) as i32, false, out)?;
            self.actors.push(Walker::new(id, pos, i));
        }
        Ok(())
    }

    fn tick(&mut self, player: Point, ms: u64, out: &mut Outcome) -> io::Result<bool> {
        let elapsed = ms.saturating_sub(self.last);
        if elapsed < 150 || self.actors.is_empty() {
            return Ok(false);
        }
        self.last = ms;
        // (R) Bound missed ticks rather than jumping over the lure or contact radii.
        let dt = elapsed.min(300) as f32 / 1000.;
        let Some(game) = self.game.as_mut() else {
            for a in &mut self.actors {
                if near(a.pos, self.route[a.waypoint], 0.2) {
                    a.waypoint = (a.waypoint + 1) % self.route.len();
                }
                a.walk(&self.lanes, self.route[a.waypoint], dt * 2.5, out);
            }
            return Ok(false);
        };
        let before = game.score;
        let mut caught_by = None;
        self.actors.retain_mut(|a| {
            // (R) Get close to draw attention; running too far ahead loses it.
            let range = if a.following { 12. } else { 6. };
            a.follow(game.floren && near(a.pos, player, range), out);
            if !a.following {
                a.walk(&self.lanes, a.home, dt * RETURN_SPEED, out);
                return true;
            }
            a.walk(&self.lanes, player, dt * CHASE_SPEED, out);
            if near(a.pos, GAS, 3.) {
                game.score += 1;
                out.replies.push(farming::exit_packet(a.guid, 5386));
                return false;
            }
            if caught_by.is_none() && near(a.pos, player, 1.3) {
                caught_by = Some(a.guid);
            }
            true
        });
        // Resolve contact after all walkers have taken this step. Otherwise a
        // catch earlier in the list prevents a simultaneous cure at the gas.
        if let Some(attacker) = caught_by {
            for actor in &mut self.actors {
                actor.follow(false, out);
            }
            // (R) Both mushroom-cap models have com_h2h_attack_01.
            out.replies.push(animation(attacker, 1001, false));
            game.revert(out);
            self.ready = ms.saturating_add(2_000);
            out.replies.push(animation(game.player, 1402, false));
            out.replies.push(chat::system(
                "You were caught! Press 1 again when you get up.",
            ));
        }
        if before == game.score {
            return Ok(false);
        }
        let wave = before / WAVE;
        let id = goal(wave, game.prize).id;
        out.replies.extend(minigame::goal_progress_packets(
            id,
            game.score - wave * WAVE,
        ));
        if self.actors.is_empty() {
            out.replies.extend(minigame::goal_done_packets(id));
            if wave == 2 {
                return Ok(true);
            }
            out.replies.push(chat::system(
                "Wave cured! Click the barrel to finish or lure the next wave.",
            ));
            self.wave(wave + 1, out)?;
        }
        Ok(false)
    }
}

impl Gameplay {
    // These three quests are ordered. Read the first unfinished authored row
    // without allocating a journal view on every movement tick.
    fn shambler_task(&self) -> Option<(Task, u32)> {
        let book = self.npc_quests.as_ref()?;
        for id in [MADNESS, SHOWER, FLORENS] {
            let Some(p) = book.progress(id) else { continue };
            if id == FLORENS && p.status == QuestStatus::Completed && book.is_enabled(id) {
                return Some((Task::Replay, 0));
            }
            if p.status != QuestStatus::Active || !book.is_enabled(id) {
                continue;
            }
            let Some((row, &n)) = book
                .personal_objectives(id)?
                .iter()
                .zip(&p.counts)
                .find(|(row, n)| **n < row.required)
            else {
                continue;
            };
            let task = match (id, &row.kind) {
                (
                    MADNESS,
                    ObjectiveKind::FarmAction {
                        action: FarmAction::Douse,
                        ..
                    },
                ) => Task::Madness,
                (
                    SHOWER,
                    ObjectiveKind::FarmAction {
                        action: FarmAction::Douse,
                        ..
                    },
                ) => Task::Shower,
                (
                    FLORENS,
                    ObjectiveKind::FarmAction {
                        action: FarmAction::Barrel,
                        ..
                    },
                ) => Task::Barrel,
                (
                    FLORENS,
                    ObjectiveKind::FarmAction {
                        action: FarmAction::Cure,
                        ..
                    },
                ) => Task::Cure,
                _ => continue,
            };
            return Some((task, row.required - n));
        }
        None
    }

    fn shambler_ready(&self, at: &CharacterState) -> bool {
        at.zone_id == 33
            && self
                .current_farm(at)
                .is_some_and(|(v, _)| v.owner && v.briar)
            && !self.housing.as_ref().is_some_and(|s| s.editing())
            && !self.in_rehearsal()
            && !self.busy_outside_housing()
    }

    fn shambler_blocked(&self, visit: &Visit) -> bool {
        visit.work.is_some() || visit.flight.is_some() || self.is_mounted()
            || self.consumable_effects.has_transform()
    }

    pub(in crate::gameplay) fn can_buy_at_florens(
        &self, at: &CharacterState, instance: i32, ms: u64,
    ) -> bool {
        let Some((visit, _)) = self.current_farm(at) else { return false };
        let Some(c) = visit.shamblers.0.as_ref() else { return false };
        let Some(g) = &c.game else { return false };
        g.instance == instance && g.started.is_none() && g.player == at.guid
            && self.profiles.as_ref().map(Profiles::active) == Some(g.profile)
            && near(at.position, GAS, REACH) && self.shambler_ready(at)
            && !self.shambler_blocked(visit) && self.shambler_task().map(|(t, _)| t) == Some(c.task)
            && self.farm_boost(ms).coins(COINS) >= g.prize
    }

    pub(in crate::gameplay) fn tick_shamblers(
        &mut self,
        at: &CharacterState,
        ms: u64,
        out: &mut Outcome,
    ) -> io::Result<()> {
        let Some((visit, _)) = self.current_farm(at) else {
            return Ok(());
        };
        let task = self
            .shambler_ready(at)
            .then(|| self.shambler_task())
            .flatten();
        let running = visit.shamblers.0.as_deref();
        let interrupted = running.and_then(|c| c.game.as_ref()).is_some_and(|g| {
            g.player != at.guid
                || self.profiles.as_ref().map(Profiles::active) != Some(g.profile)
                || self.is_mounted()
                || self.consumable_effects.has_transform()
        });
        if interrupted || running.map(|c| c.task) != task.map(|(t, _)| t) {
            let transformed = self.consumable_effects.has_transform();
            let profile = self.profiles.as_ref().map(Profiles::active);
            let scene = &mut self.farm_visit_mut()?.shamblers;
            if let Some(g) = scene.0.as_mut().and_then(|c| c.game.as_mut()) {
                // The newer transform or job bar has already replaced ours.
                if transformed {
                    g.floren = false;
                }
                if profile != Some(g.profile) {
                    g.restore.clear();
                }
            }
            scene.leave(out);
        }
        let Some((task, left)) = task else {
            return Ok(());
        };
        let Some((v, field)) = self.current_farm(at) else {
            return Ok(());
        };
        if v.shamblers.0.is_none() {
            // Do not rescan a packed lot or repeat the warning every tick.
            if v.route_blocked {
                return Ok(());
            }
            let lanes = Lanes::new(field);
            let mut route = [[0.; 3]; 8];
            if !actors::route(field, 0, |p| lanes.blocked(p), &mut route) {
                self.farm_visit_mut()?.route_blocked = true;
                out.replies.push(chat::system(actors::NO_SPACE));
                return Ok(());
            }
            let mut c = Box::new(Challenge {
                task,
                route,
                lanes,
                actors: Vec::with_capacity(8),
                last: ms,
                ready: 0,
                barrel: 0,
                marker: None,
                game: None,
            });
            match task {
                Task::Madness => {
                    let Some((_, 33, home)) = self
                        .npc_table()
                        .and_then(|t| t.model_location(FARM_REGINALD))
                    else {
                        return Ok(());
                    };
                    c.actors.push(Walker::new(FARM_REGINALD, home, 7));
                    out.replies.push(chat::string_say(FARM_REGINALD, 435689));
                    out.replies.push(chat::system(
                        "Chase Reginald and click him to hose him down!",
                    ));
                }
                Task::Shower => {
                    for (i, pos) in c.route.into_iter().take(left as usize).enumerate() {
                        let id = spawn(pos, 435833, 71 + (i % 2) as i32, true, out)?;
                        c.actors.push(Walker::new(id, pos, (i + 1) % c.route.len()));
                    }
                    out.replies.push(chat::system(
                        "Get close and click each Raging Shambler to douse it!",
                    ));
                }
                Task::Barrel | Task::Cure | Task::Replay => {
                    c.barrel = spawn(GAS, 435838, 1728, true, out)?;
                    if task == Task::Barrel
                        && let Some(content) = &self.quest_markers.content
                    {
                        let image = content.turnin_image_id;
                        c.marker = Some(image);
                        out.replies
                            .extend(quest_markers::encode_add_notifications(&[(
                                c.barrel, image, 435838,
                            )]));
                    }
                }
            }
            self.farm_visit_mut()?.shamblers.0 = Some(c);
        } else if let Some(c) = self.farm_visit_mut()?.shamblers.0.as_mut()
            && c.tick(at.position, ms, out)?
        {
            self.finish_florens(ms, true, out)?;
        }
        Ok(())
    }

    fn finish_florens(&mut self, ms: u64, win: bool, out: &mut Outcome) -> io::Result<()> {
        let Some(c) = self.farm_visit_mut()?.shamblers.0.as_mut() else {
            return Ok(());
        };
        let Some(mut g) = c.game.take() else {
            return Ok(());
        };
        c.clear_actors(out);
        let Some(start) = g.started else {
            out.replies
                .push(minigame::state_remove_packet(g.instance, GAME));
            return Ok(());
        };
        let seconds = (ms.saturating_sub(start) / 1000).min(u32::MAX as u64) as u32;
        let earned = win && g.score >= WAVE;
        // The run can outlive either bonus. Never bank one by leaving a chase open.
        let prize = self.farm_boost(ms).coins(COINS);
        let won = earned && self.inventory.can_grant_coins(prize);
        let result = Verdict {
            score: g.score,
            seconds,
            won,
        };
        let settled = if won {
            g.runs.finish_win_without_reward(g.instance, &result)?
        } else {
            g.runs.finish(g.instance, &result, None)?
        };
        if earned && !won {
            out.replies.push(chat::system(
                "Make room for the coin prize before trying again.",
            ));
        }
        if won && settled.accepted {
            // As with farm orders, the inventory owns the coin balance.
            self.advance_playtime(ms);
            out.replies.extend(self.inventory.grant_coins(prize)?.replies);
            out.replies.push(crate::kart_rewards::reward_bundle_toast(g.player, g.player, prize, 0)?);
            out.changed = true;
            if self.shambler_task() == Some((Task::Cure, 1)) {
                self.farm_event("cure", 0, 1, out)?;
                // The last wave can finish on a tick, without a follow-up click.
                self.farm_visit_mut()?.shamblers.leave(out);
            }
            self.npc_minigame_win(&settled.replies, out)?;
        }
        out.replies.extend(settled.replies);
        g.cleanup(out);
        Ok(())
    }

    pub(in crate::gameplay) fn shambler_click(
        &mut self,
        at: &CharacterState,
        ms: u64,
        inner: &[u8],
    ) -> io::Result<Option<Outcome>> {
        if !matches!(
            inner,
            [26, 0, 8 | 42, 0, ..] | [39, 0, ..] | [36, 0, 10 | 12, 0, ..] | [188, 0, ..]
        ) {
            return Ok(None);
        }
        let Some((v, _)) = self.current_farm(at) else {
            return Ok(None);
        };
        let Some(c) = v.shamblers.0.as_deref() else {
            return Ok(None);
        };
        let target = ni::decode_npc_interact_26_8(inner).ok().map(|r| r.target);
        let barrel = c.barrel != 0 && target == Some(c.barrel);
        let douse = target
            .filter(|_| c.barrel == 0)
            .and_then(|id| c.actors.iter().position(|a| a.guid == id));
        if !barrel && douse.is_none() && c.game.is_none() {
            return Ok(None);
        }
        let mut out = Outcome::default();
        if !self.shambler_ready(at) || self.shambler_task().map(|(t, _)| t) != Some(c.task) {
            self.farm_visit_mut()?.shamblers.leave(&mut out);
            return Ok(Some(out));
        }
        if self.shambler_blocked(v) {
            return Ok(Some(message(
                "Finish your other activity and return on foot.",
            )));
        }
        if let Some(index) = douse {
            if let Some(c) = self.farm_visit_mut()?.shamblers.0.as_mut()
                && c.douse(index, at, ms, &mut out)
            {
                self.farm_event("douse", 0, 1, &mut out)?;
                self.tick_shamblers(at, ms, &mut out)?;
            }
            return Ok(Some(out));
        }
        if barrel && !near(at.position, GAS, REACH) {
            return Ok(Some(message("Move closer to the barrel.")));
        }
        let Some(g) = c.game.as_ref() else {
            let Some(profile) = self.profiles.as_ref().map(Profiles::active) else {
                return Ok(None);
            };
            let prize = self.farm_boost(ms).coins(COINS);
            if !self.inventory.can_grant_coins(prize) {
                return Ok(Some(message(
                    "Make room for the coin prize before starting.",
                )));
            }
            let visit = self.farm_visit_mut()?;
            visit.close(&mut out);
            let Some(c) = visit.shamblers.0.as_mut() else {
                return Ok(None);
            };
            if c.task == Task::Barrel {
                c.clear_marker(&mut out);
                c.task = Task::Cure;
                self.farm_event("barrel", 0, 1, &mut out)?;
            }
            let game = Game::offer(at.guid, profile, prize, &mut out)?;
            if let Some(c) = self.farm_visit_mut()?.shamblers.0.as_mut() {
                c.game = Some(game)
            }
            return Ok(Some(out));
        };
        if g.player != at.guid || self.profiles.as_ref().map(Profiles::active) != Some(g.profile) {
            self.tick_shamblers(at, ms, &mut out)?;
            return Ok(Some(out));
        }
        let lifecycle = inner.len() == 15 && g.runs.names_run(inner) && inner[7..] == [0xff; 8];
        if inner == [26, 0, 42, 0] || lifecycle && inner[2] == 6 {
            self.finish_florens(ms, false, &mut out)?;
        } else if lifecycle && inner[2] == 5 && g.started.is_none() {
            let prize = self.farm_boost(ms).coins(COINS);
            if prize < g.prize {
                self.finish_florens(ms, false, &mut out)?;
                out.replies.push(chat::system("Your coin bonus changed. Click the barrel for a new offer."));
            } else if !near(at.position, GAS, REACH) {
                self.finish_florens(ms, false, &mut out)?;
                out.replies
                    .push(chat::system("Return to the barrel to start."));
            } else {
                // A stronger scroll bought on the card raises this same run.
                if prize > g.prize {
                    out.replies.push(minigame::reward_update_packet(g.instance, &Game::card(prize))?);
                }
                let restore = self.ability_activation_for(g.profile)?;
                let Some(c) = self.farm_visit_mut()?.shamblers.0.as_mut() else {
                    return Ok(None);
                };
                c.last = ms;
                c.ready = ms;
                if let Some(game) = &mut c.game {
                    game.prize = prize;
                }
                c.wave(0, &mut out)?;
                if let Some(g) = c.game.as_mut() {
                    out.replies.extend(g.runs.handle_client(inner)?.replies);
                    g.start(ms, restore, &mut out);
                }
            }
        } else if barrel && g.started.is_some() && g.score >= WAVE {
            self.finish_florens(ms, true, &mut out)?;
        } else if inner.starts_with(&[36, 0, 12, 0])
            && g.started.is_some()
            && crate::abilities::parse_definition_request(inner).ok() == Some(ILLUSION)
        {
            out.replies.push(illusion_definition());
        } else if g.started.is_some()
            && let Some(press) = use_wire::decode_client_request_start_ability(inner)
        {
            if press.bar == 1
                && press.slot == 0
                && matches!(press.target, use_wire::Target::Guid(_))
                && !g.floren
                && ms >= c.ready
            {
                if let Some(g) = self
                    .farm_visit_mut()?
                    .shamblers
                    .0
                    .as_mut()
                    .and_then(|c| c.game.as_mut())
                {
                    g.floren = true;
                    out.replies.push(encode_temporary_appearance(134, at.guid));
                }
            }
        } else if target.is_some() {
            return Ok(Some(message(
                "Lead the shamblers to the gas or exit the minigame first.",
            )));
        } else if !lifecycle && !inner.starts_with(&[188, 0]) {
            return Ok(None);
        }
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn challenge(task: Task) -> Challenge {
        Challenge {
            task,
            route: [[1395., GROUND, 751.]; 8],
            lanes: Lanes::open(),
            actors: Vec::new(),
            last: 0,
            ready: 0,
            barrel: 0,
            marker: None,
            game: None,
        }
    }

    #[test]
    fn moving_a_shed_redirects_chase_and_return_without_cutting_through_it() {
        let mut field = Farm::start(5, 11, 0);
        field.objects.clear();
        let start = [1394., GROUND, 751.];
        let mut obj = Object { x: 1398, z: 751, kind: Soil, yaw: 0., tint: 0 };
        let bed = field.insert(obj);
        assert_eq!(Lanes::new(&field).steer(start, GAS), GAS);
        field.objects.remove(&bed);
        obj.kind = Shed;
        assert!(field.fits(obj, None));
        field.insert(obj);
        let mut c = challenge(Task::Cure);
        c.lanes = Lanes::new(&field);
        let mut out = Outcome::default();
        let mut game = Game::offer(17, 1, COINS, &mut out).unwrap();
        game.floren = true;
        c.game = Some(game);
        c.actors.push(Walker::new(81, start, 0));
        c.actors.push(Walker::new(82, [1370., GROUND, 770.], 1));
        let clear = |p: Point| (p[0] - 1398.).abs() >= 2.5 || (p[2] - 751.).abs() >= 2.5;
        // Break the chase halfway around the shed, then attract it again.
        for step in 1..=50 {
            let player = match step {
                1 | 24 => [1397., GROUND, 754.],
                7..=23 => [1370., GROUND, 751.],
                _ => GAS,
            };
            let p = c.actors[0].pos;
            c.tick(player, step * 200, &mut out).unwrap();
            if c.game.as_ref().unwrap().score == 1 {
                assert!(step > 24);
                assert!(out.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0, 1, 0])
                && p[6..14] == 81u64.to_le_bytes() && p[23..27] == 5386i32.to_le_bytes()
                && i32::from_le_bytes(p[27..31].try_into().unwrap()) > 0));
                return;
            }
            let q = c.actors[0].pos;
            for i in 0..=10 {
                let point = std::array::from_fn(|j| p[j] + (q[j] - p[j]) * (i as f32 / 10.));
                assert!(clear(point), "walked through shed: {p:?} -> {q:?}");
            }
            if step == 23 { assert!(near(q, start, 0.1), "did not return: {q:?}"); }
        }
        panic!("second lure never reached the gas");
    }

    #[test]
    fn douse_follows_the_walker_and_cannot_double_count() {
        let mut out = Outcome::default();
        let mut c = challenge(Task::Madness);
        let mut player = CharacterState {
            guid: 17,
            zone_id: 33,
            position: GAS,
            rotation: [0., 0., 1.],
        };
        c.actors.push(Walker::new(FARM_REGINALD, GAS, 0));
        assert!(c.douse(0, &player, 0, &mut out));
        assert!(!c.douse(0, &player, 1, &mut out));
        for i in 1..=16 {
            c.tick(GAS, 200 * i, &mut out).unwrap();
        }
        assert!(
            !c.douse(0, &player, 3200, &mut out),
            "not at his original spawn"
        );
        player.position = c.route[0];
        assert!(c.douse(0, &player, 3200, &mut out));
        c.clear_actors(&mut out);
        assert!(
            out.replies
                .contains(&movement_packet(FARM_REGINALD, GAS, [0., 0., -1.]))
        );

        c.task = Task::Shower;
        c.actors.push(Walker::new(83, player.position, 0));
        out.replies.clear();
        assert!(!c.douse(0, &player, 4699, &mut out));
        assert!(out.replies.is_empty());
        assert!(c.douse(0, &player, 4700, &mut out));
        assert_eq!(out.replies[0], stop_action(player.guid, 3_900_004));
        assert_eq!(out.replies[1], farming::action_animation(player.guid, 3_900_004));
        assert!(out.nearby.is_empty());
        assert!(
            c.actors.is_empty(),
            "the same Raging Shambler cannot count twice"
        );
    }

    #[test]
    fn cure_needs_a_disguise_and_a_live_chase_for_each_wave() {
        let mut out = Outcome::default();
        let mut c = challenge(Task::Cure);
        let mut g = Game::offer(17, 1, COINS, &mut out).unwrap();
        g.runs.start(g.instance).unwrap();
        g.start(0, Vec::new(), &mut out);
        c.game = Some(g);
        c.wave(0, &mut out).unwrap();
        let home = c.route[0];
        c.tick(home, 200, &mut out).unwrap();
        assert_eq!(c.actors[0].pos, home);
        c.game.as_mut().unwrap().floren = true;
        c.tick(home, 400, &mut out).unwrap();
        assert!(
            !c.game.as_ref().unwrap().floren,
            "contact breaks the illusion"
        );
        c.game.as_mut().unwrap().floren = true;
        c.tick(GAS, 2600, &mut out).unwrap();
        assert_eq!(c.actors[0].pos, home, "waiting by the barrel is not a lure");
        let mut ms = 2600;
        for wave in 1..=3 {
            for x in [1399., 1400., 1401., 1402., 1403., 1403.] {
                ms += 200;
                let done = c.tick([x, GROUND, 751.], ms, &mut out).unwrap();
                assert_eq!(done, wave == 3 && c.actors.is_empty());
            }
            assert_eq!(c.game.as_ref().unwrap().score, WAVE * wave);
        }
        assert!(c.actors.is_empty());
    }

    #[test]
    fn a_catch_and_a_cure_on_the_same_step_count_in_either_order() {
        for reverse in [false, true] {
            let mut out = Outcome::default();
            let mut c = challenge(Task::Cure);
            let mut game = Game::offer(17, 1, COINS, &mut out).unwrap();
            game.floren = true;
            c.game = Some(game);
            // One reaches the gas from the east as two reach the player
            // from just outside the gas on the west side.
            let player = [1400.5, GROUND, 751.];
            c.actors = vec![
                Walker::new(81, [1398.5, GROUND, 751.], 0),
                Walker::new(82, [1398.5, GROUND, 751.], 1),
                Walker::new(83, [1406.5, GROUND, 751.], 2),
            ];
            if reverse {
                c.actors.reverse();
            }
            out.replies.clear();
            c.tick(player, 200, &mut out).unwrap();
            assert_eq!(c.game.as_ref().unwrap().score, 1);
            assert!(out.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0, 1, 0])
                && p[6..14] == 83u64.to_le_bytes() && p[23..27] == 5386i32.to_le_bytes()
                && i32::from_le_bytes(p[27..31].try_into().unwrap()) > 0));
            for packet in [animation(17, 1402, false), encode_remove_temporary_appearance(17)] {
                assert_eq!(out.replies.iter().filter(|p| **p == packet).count(), 1);
            }
            assert_ne!(out.replies.contains(&animation(81, 1001, false)),
                       out.replies.contains(&animation(82, 1001, false)));
            assert!(out.replies.contains(&speed(81, 4.5)));
            assert!(out.replies.contains(&speed(81, 3.)));
            assert!(out.nearby.is_empty());
            out.replies.clear();
            c.tick(player, 400, &mut out).unwrap();
            assert!(out.replies.contains(&movement_packet(
                81, [1398.5 + 0.9 - 0.6, GROUND, 751.], [-1., 0., 0.],
            )));
            assert!(!out.replies.contains(&speed(81, 3.)));
            assert_eq!(c.game.as_ref().unwrap().score, 1);
        }
    }

    #[test]
    fn leaving_a_live_chase_closes_the_hud_and_reverts_the_illusion_once() {
        let mut out = Outcome::default();
        let mut c = challenge(Task::Replay);
        let mut g = Game::offer(17, 1, COINS, &mut out).unwrap();
        g.runs.start(g.instance).unwrap();
        g.start(0, Vec::new(), &mut out);
        g.floren = true;
        c.game = Some(g);
        c.wave(0, &mut out).unwrap();
        let mut scene = Scene(Some(Box::new(c)));
        out.replies.clear();
        scene.leave(&mut out);
        assert!(!scene.active());
        assert!(
            out.replies
                .contains(&encode_remove_temporary_appearance(17))
        );
        assert!(out.replies.iter().any(|p| p.starts_with(&[39, 0, 18])));
        assert_eq!(
            out.replies
                .iter()
                .filter(|p| p.starts_with(&[35, 0, 3, 0]))
                .count(),
            8
        );
        out.replies.clear();
        scene.leave(&mut out);
        assert!(out.replies.is_empty());
    }
}
