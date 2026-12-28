//! The simulate-a-clear the balance tools and the pacing test share (rc-0136, enemy tuning): a
//! scripted solo player of a job and level plays one fight on a copy of the engine with the
//! job's real rotation, and reports how it ended, how long it took and the health left.
//! `realm sim` and `tests/instance_pacing.rs` both run it; nothing it does reaches a save.
use super::*;
use crate::opening_abilities::JobAbility;

/// The longest one simulated fight may run.
pub const LIMIT_MS: u64 = 600_000;
const STEP_MS: u64 = 100;

// Same forward and A/D measurements as studio/replay.py. A leg turns first,
// then walks. Re-aim each tick because a noticed enemy can meet us halfway.
fn approach(me: &mut [f32; 3], heading: &mut f32, to: [f32; 3], stop: f32) -> bool {
    let left = horizontal_distance(*me, to);
    if left == 0.0 {
        return true;
    }
    let aim = (to[0] - me[0]).atan2(to[2] - me[2]);
    let angle = aim - *heading;
    let turn = angle.sin().atan2(angle.cos());
    let ms = STEP_MS as f32 - turn.abs() * 725.0;
    if ms <= 0.0 {
        *heading += turn.signum() * STEP_MS as f32 / 725.0;
        return false;
    }
    *heading = aim;
    if left <= stop {
        return true;
    }
    let step = (ms / 125.0).min(left - stop);
    for (here, there) in me.iter_mut().zip(to) {
        *here += (there - *here) * (step / left);
    }
    step >= left - stop
}

/// How a simulated fight ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimEnd {
    Won,
    Lost,
    Timeout,
}

/// One simulated fight.
#[derive(Clone, Debug, PartialEq)]
pub struct SimClear {
    pub end: SimEnd,
    pub seconds: f32,
    /// Health at the end, the lowest it fell to, and the player's maximum.
    pub health: u32,
    pub lowest: u32,
    pub max_health: u32,
    pub dealt: i64,
    pub crits: usize,
    /// Health power-ups the player stepped onto.
    pub hearts: u32,
    /// Times the player went down (a fight file lets it get up again; a battle row ends).
    pub knockouts: u32,
}

impl EncounterEngine {
    /// A scripted solo player of `profile` at job `level` fights encounter `id` on a copy of
    /// this engine. The rotation is the job's own, from its bar `slots`: a basic swing on the
    /// gate, its strike ability whenever its energy allows, First Aid (its heal) below 60 %
    /// health. It stands beside the nearest standing enemy (the unshielded first), steps onto
    /// a dropped heart below 85 % health, and walks to the open exit. Where the exit
    /// needs a click, it uses the door just as it would interact with a captive.
    /// Knocked out, it waits to get up as a player does. Power-up hearts help it as they help
    /// a player. The run's own phase says how it ended.
    pub fn simulate_clear(
        &self,
        id: u32,
        level: u32,
        profile: i32,
        slots: &[JobAbility],
        home: CharacterState,
    ) -> io::Result<SimClear> {
        let mut e = self.clone();
        // The drops roll on a generator of their own; seeded per fight and level, every run of
        // the simulator plays the same fight.
        if e.power_up_rng.is_some() {
            e.power_up_rng = Some(Rng::seeded(u64::from(id) << 8 | u64::from(level)));
        }
        e.set_player_job(profile, level);
        // A live field launch binds the authored roster before entering the arena.
        if e.fight_state.fights.get(&id).is_some_and(|fight| fight.entry.battle_row) {
            e.prepare_fights()?;
        }
        e.begin(id, home.clone(), profile)?;
        e.on_zone_ready(profile, 0)?;
        let heal = (slots.iter()).find(|a| a.heal > 0 && a.damage_multiplier == 0.0);
        let strike = slots.iter().find(|a| a.damage_multiplier > 0.0);
        let mut me = e.dungeon().map_or(home.position, |d| d.zone.position);
        // Local packs require travel even if later reinforcements arrive in waves.
        // Keep the close-combat benchmark for unplaced waves and legacy rounds.
        let walk = e.fight_run().is_some_and(|run| {
            e.pacing().map_or_else(|| run.definition().waves.is_empty(), |p| p.local_aggro)
        });
        let mut heading = e.dungeon().map_or(0.0, |d| d.zone.rotation[0].atan2(d.zone.rotation[2]));
        // Meet recruitable allies, then approach the objective. An optional
        // pack across the map shouldn't draw us away from a rescue or boss.
        let recruit = walk && e.fight_run().is_some_and(|run| run.nearest_companion(me).is_some());
        let objective = e.fight_run().and_then(|run| {
            use director::fight::{GoalKind, GoalState};
            let def = run.definition();
            let goal = def.objectives.iter().find(|g| {
                (g.kind == GoalKind::Defend || (recruit && g.primary && g.kind == GoalKind::Defeat))
                    && run.goal(&g.id).is_some_and(|v| v.0 == GoalState::Active)
            })?;
            let key = goal.target.actor.as_ref()?;
            def.roster.iter().find(|slot| &slot.key == key).map(|slot| slot.spot)
        });
        let mut selected = None;
        let (mut t, mut lowest, mut hearts) = (0_u64, e.player_health().0, 0_u32);
        let (mut knockouts, mut down, mut clear_of_door) = (0_u32, false, false);
        let phase = |e: &Self| e.state.active.as_ref().map(|a| a.phase.clone());
        let mut end = SimEnd::Timeout;
        while t < LIMIT_MS {
            t += STEP_MS;
            match phase(&e) {
                Some(EncounterPhase::Won) => end = SimEnd::Won,
                Some(EncounterPhase::Lost) | None => end = SimEnd::Lost,
                _ => {}
            }
            if end != SimEnd::Timeout {
                break;
            }
            let (hp, max) = e.player_health();
            let captive = e.fight_run().and_then(|run| run.freeable().into_iter().next());
            let exit = e.open_exit();
            // A duel can begin with the opponent invulnerable until we enter
            // their challenge circle. Walk in, but don't strike during the count.
            let standing = e.standing_enemies();
            let challenge = match standing.as_slice() {
                // An unarmed speaker may be the only live actor until approached.
                // Follow its actual wake sequence, not dormant or vanished speakers.
                [] if walk && exit.is_none() => e.fight_run().and_then(|run| {
                    use director::fight::{Action, Trigger};
                    let def = run.definition();
                    def.script.iter().find_map(|rule| {
                        let Trigger::PlayerWithin { point, m } = &rule.when else { return None };
                        let speaker = rule.steps.first()?.on.as_deref()?;
                        if !rule.once || run.alive(speaker) == 0
                            || !rule.steps.iter().any(|s| matches!(s.action, Action::Brain(brain::Act::Wake(_))))
                        {
                            return None;
                        }
                        Some((*def.points.get(point)?.first()?, m * 0.5))
                    })
                }),
                [(guid, at, true)] if walk => e.fight_run().and_then(|run| {
                    if let Some(post) = run.guard_post(*guid) {
                        return Some((post, 6.0));
                    }
                    let def = run.definition();
                    def.script.iter().find_map(|rule| {
                        let director::fight::Trigger::PlayerWithin { point, m } = &rule.when else { return None };
                        let center = *def.points.get(point)?.first()?;
                        (distance(*at, center) <= *m).then_some((center, m * 0.5))
                    })
                }),
                _ => None,
            };
            let mut enemies = standing.into_iter().filter(|&(guid, at, shielded)| {
                if shielded || (objective.is_some() && exit.is_some()) {
                    return false;
                }
                objective.is_none() || Some(guid) == selected || if recruit {
                    e.arena.brains.get(&guid).is_some_and(|brain| brain.is_engaged())
                } else {
                    distance(me, at) <= 15.
                }
            });
            // Keep the selected enemy until it falls or becomes shielded.
            // Two circling attackers can swap nearest every tick, leaving
            // the bot turning back and forth without finishing either turn.
            let target = if walk {
                // Break a protective link instead of attacking into its damage reduction.
                let protected = |guid| e.fight_run().is_some_and(|run| {
                    run.protection(guid).is_some_and(|link| link.damage_percent < 100 && run.alive(&link.tag) > 0)
                });
                enemies.min_by(|a, b| {
                    protected(a.0).cmp(&protected(b.0))
                        .then_with(|| (Some(b.0) == selected).cmp(&(Some(a.0) == selected)))
                        .then_with(|| distance(me, a.1).total_cmp(&distance(me, b.1)))
                })
            } else {
                enemies.next()
            };
            selected = target.map(|e| e.0);
            let pickups = e.health_pickups();
            let heart = (hp * 20 < max * 17)
                .then(|| {
                    pickups
                        .iter()
                        .copied()
                        .min_by(|a, b| distance(me, *a).total_cmp(&distance(me, *b)))
                })
                .flatten();
            // In the filmed runs the player crosses the slain enemy to loot
            // before heading to the next pack. Let the normal landing tick pay.
            // While silenced the player can still move to a turtle to free themselves.
            let rescue = if e.skills.kit.book.blocked(kits::status::ME, "act", t) {
                e.bubble_rescue_point(me)
            } else {
                None
            };
            let loot = rescue.or(heart).or_else(|| {
                if !walk || e.pickups.is_empty() {
                    return None;
                }
                e.coin_pickups()
                    .min_by(|a, b| distance(me, *a).total_cmp(&distance(me, *b)))
            });
            let (destination, stop) = match (loot, target, exit) {
                (Some(at), ..) => (at, 0.0),
                // The melee ring spreads attackers 2.4 m from their target.
                // Trying to close to 1.5 m chases a moving ring indefinitely.
                (None, Some((_, at, _)), _) => (at, if walk { 2.5 } else { 1.5 }),
                (None, None, Some(door)) if clear_of_door => (door, 0.0),
                (None, None, Some(_)) => {
                    clear_of_door = true;
                    (me, 0.0)
                }
                (None, None, None) => captive.map(|(_, at)| (at, 1.5))
                    .or_else(|| e.fight_run().filter(|_| recruit).and_then(|run| run.nearest_companion(me)).map(|at| (at, 0.0)))
                    .or_else(|| objective.map(|at| (at, 1.5))).or(challenge).unwrap_or((me, 0.0)),
            };
            let arrived = if walk {
                !down && approach(&mut me, &mut heading, destination, stop)
            } else {
                me = [destination[0] + stop, destination[1], destination[2]];
                true
            };
            e.tick(me, profile, t)?;
            if arrived && !down && loot.is_none() && target.is_none() && exit.is_some()
                && let Some(run) = e.fight_run().filter(|r| r.def.place.exit_requires_use)
            {
                e.interact(run.def.guid(None), me, profile, t);
            }
            if let (None, Some((guid, at))) = (target, captive)
                && distance(me, at) <= 3.0
            {
                e.interact(guid, me, profile, t);
            }
            hearts += pickups.len().saturating_sub(e.health_pickups().len()) as u32;
            let (hp, max) = e.player_health();
            lowest = lowest.min(hp);
            knockouts += u32::from(hp == 0 && !down);
            down = hp == 0;
            if down {
                continue;
            }
            if let Some(heal) = heal.filter(|_| hp * 10 < max * 6) {
                e.job_ability(heal, 1, me, profile, t)?;
            }
            if arrived && (!walk || loot.is_none()) && let Some((target, ..)) = target {
                if let Some(strike) = strike {
                    e.job_ability(strike, target, me, profile, t)?;
                }
                e.attack(target, me, profile, 0, t)?;
            }
        }
        if end == SimEnd::Timeout && phase(&e) == Some(EncounterPhase::Won) {
            end = SimEnd::Won;
        }
        let log = e.fight_log();
        let dealt = (log.iter())
            .filter(|ev| matches!(ev.kind, "hit" | "crit"))
            .map(|ev| ev.amount)
            .sum();
        let (health, max_health) = e.player_health();
        Ok(SimClear {
            end,
            seconds: t as f32 / 1000.0,
            health,
            lowest,
            max_health,
            dealt,
            crits: log.iter().filter(|ev| ev.kind == "crit").count(),
            hearts,
            knockouts,
        })
    }

    /// The open exit door of a fight file's run, where a player walks out.
    pub fn open_exit(&self) -> Option<[f32; 3]> {
        let run = (self.run.run.as_ref()).filter(|run| !run.legacy && run.exit_is_open())?;
        Some(run.def.exit_spot())
    }
}
