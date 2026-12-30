//! Direct hits and shared enemy-death settlement for players and allies.

use super::*;

fn percent_of_hit(damage: u32, percent: u32) -> u32 {
    ((u64::from(damage) * u64::from(percent) / 100) as u32).max(1)
}

impl EncounterEngine {
    /// One hit on `guid` within `range` for `damage`: the basic attack and the
    /// job abilities share it (summon, shield, defeat and win handling).
    pub(super) fn strike(
        &mut self,
        guid: u64,
        position: [f32; 3],
        range: f32,
        damage: u32,
        now_ms: u64,
    ) -> io::Result<EncounterOutcome> {
        self.strike_damage(guid, position, range, damage, now_ms, true)
    }

    pub(super) fn strike_damage(
        &mut self,
        guid: u64,
        position: [f32; 3],
        range: f32,
        damage: u32,
        now_ms: u64,
        swing: bool,
    ) -> io::Result<EncounterOutcome> {
        self.strike_landed(guid, position, range, (damage, 0), now_ms, swing).map(|(out, _)| out)
    }

    pub(super) fn protected_damage(&self, guid: u64, damage: u32) -> u32 {
        let Some(run) = self.fight_run() else { return damage };
        // Full wards already went through shielded() before bonuses and critical hits.
        if damage == 0 { return 0; }
        let mut damage = damage;
        if let Some(link) = run.protection(guid)
            && link.damage_percent > 0 && run.alive(&link.tag) > 0
        {
            damage = percent_of_hit(damage, link.damage_percent);
        }
        if let Some(pct) = run.health_stop(guid)
            && let Some((actor, state)) = self.enemy(guid)
        {
            // HealthBelow is strictly less than pct, even for exact multiples.
            let floor = ((u64::from(actor.max_health) * u64::from(pct) - 1) / 100) as u32;
            damage = damage.min(state.health.saturating_sub(floor));
        }
        damage
    }

    // Global.Text 5101238–39: Defender of the Hive protects non-Guardian allies.
    // (R) 8 m covers the close Legacy pairs (4.49–6.05 m), not the next group (10.51 m).
    fn hive_defends(&self, target: &FieldEnemy) -> bool {
        if target.actor.definition_id != raven::MAGUS
            || self.field_sim.grove.as_ref().is_some_and(|g| g.transformed())
        {
            return false;
        }
        // restrict_to masks even living Guardians outside the attacker's interest.
        // In the shared grove the transformation, not that mask, removes the guards.
        let shared_grove = self.shared_sender.is_some() && self.field_sim.grove.is_some();
        self.field_sim.enemies.iter().any(|guard| {
            guard.actor.definition_id == raven::GUARDIAN
                && (guard.present || shared_grove)
                && guard.state.health > 0
                && guard.motion != FieldMotion::Returning
                && distance(guard.state.position, target.state.position) <= 8.0
        })
    }

    pub(super) fn strike_landed(
        &mut self,
        guid: u64,
        position: [f32; 3],
        range: f32,
        (damage, flat_add): (u32, u32),
        now_ms: u64,
        swing: bool,
    ) -> io::Result<(EncounterOutcome, bool)> {
        self.skills.expire(now_ms);
        if self.state.player_health == 0 {
            return Ok((EncounterOutcome::default(), false));
        }
        // (R) Evading field actors cannot be damaged or re-aggroed by attacks
        // (including an old DoT); return-home healing must finish first.
        let field_index = if self.state.active.is_none() {
            self.field_sim
                .enemies
                .iter()
                .position(|f| f.present && f.actor.guid == guid)
        } else {
            None
        };
        if field_index.is_some_and(|i| self.field_sim.enemies[i].motion == FieldMotion::Returning) {
            return Ok((EncounterOutcome::default(), false));
        }
        let Some((a, s)) = self.enemy(guid) else {
            return Ok((EncounterOutcome::default(), false));
        };
        if s.health == 0
            || distance(position, s.position) > range
            || swing
                && self
                    .last_attack
                    .is_some_and(|last| now_ms.saturating_sub(last) < self.rules.basic_gate_ms)
            || swing && !self.target_visible(position, s.position)
            || swing && !self.field_sight(position, s.position)
        {
            return Ok((EncounterOutcome::default(), false));
        }
        // Only a validated three-way Shock Paddles cast can dismiss Docaloc's
        // volunteers. This also covers basic swings, pets, items and DoT ticks.
        if a.definition_id == skills::VOLUNTEER && self.paddles_lesson()
            && !matches!(self.kit_state.cast.as_ref().map(|c| c.ability),
                Some(skills::SHOCK_PADDLES | skills::KIT_PADDLES))
        {
            return Ok((EncounterOutcome::default(), false));
        }
        let (max_health, health) = (a.max_health, s.health);
        let target_name = a.name.clone();
        // A summoner is shielded while its minions stand: clear them first.
        let damage = if self.shielded(guid) {
            0.0
        } else {
            // The crest sword adds the same 1186 to both filmed attacks, after Precision.
            self.skills.damage(guid, damage) + flat_add as f32
        };
        let critical = damage >= 1.0 && self.roll_crit();
        let damage = if critical {
            f64::from(damage) * (self.rules.crit_multiplier() + f64::from(self.skills.crit_damage_bonus()))
        } else {
            f64::from(damage)
        } as u32;
        let damage = if damage > 0
            && field_index.is_some_and(|i| self.hive_defends(&self.field_sim.enemies[i]))
        {
            // (R) As for damage_reduction in status_effects.json: 20% less, once per hit.
            percent_of_hit(damage, 80)
        } else if damage > 0 && field_index.is_some_and(|i| self.field_sim.enemies[i].rage_until > now_ms) {
            (damage / 2).max(1)
        } else {
            self.protected_damage(guid, damage)
        };
        let dealt = damage.min(health);
        let hp = health - dealt;
        if let (Some(member), true) = (self.arena.acting, dealt > 0) {
            self.arena.last_hit.insert(guid, member);
        }
        self.add_threat(guid, dealt);
        self.skills.wake(guid, dealt);
        if let (Some(sender), true) = (self.shared_sender, dealt > 0) {
            self.field_sim
                .kills
                .hits
                .entry(guid)
                .or_default()
                .insert(sender, now_ms);
        }
        if self.active() {
            if !self.armed {
                self.last_tick = Some(now_ms);
            }
            self.armed = true;
        }
        if swing {
            self.last_attack = Some(now_ms);
        }
        if let Some(i) = field_index {
            self.field_sim.enemies[i].state.health = hp;
            self.field_sim.enemies[i].motion = FieldMotion::Chasing;
        } else {
            let states = if let Some(active) = &mut self.state.active {
                &mut active.enemies
            } else {
                &mut self.state.world_enemies
            };
            let Some(target) = states.iter_mut().find(|s| s.guid == guid) else {
                return Err(invalid("unknown encounter enemy"));
            };
            target.health = hp;
        }
        self.log_fight(
            now_ms,
            if critical { "crit" } else { "hit" },
            "you",
            &target_name,
            i64::from(dealt),
        );
        let mut out = EncounterOutcome {
            changed: true,
            replies: self.player_hit_packets(wire::PlayerHit {
                attacker: self.me(),
                target: guid,
                // The HUD shows the whole strike. Threat, rewards and saved HP above
                // still account for only the health actually removed.
                dealt: damage,
                overkill: damage - dealt,
                health: hp,
                max_health,
                critical,
                swing,
                ..Default::default()
            }),
            ..Default::default()
        };
        if let Some(i) = field_index {
            self.field_sim.enemies[i].wounded(dealt, now_ms, &mut out);
        }
        self.enemy_hit_taken(guid, dealt, hp, max_health, now_ms, &mut out);
        if hp == 0 {
            self.settle_enemy_death(guid, field_index, now_ms, "you", &mut out);
        }
        self.present_results(now_ms, &mut out);
        Ok((out, dealt > 0))
    }

    /// Allies can land the finishing hit. Use the same brain verdict, credit, drops and
    /// director transition without borrowing a player's cast, threat or attack clock.
    pub(super) fn settle_enemy_death(
        &mut self,
        guid: u64,
        field_index: Option<usize>,
        now_ms: u64,
        attacker: &str,
        out: &mut EncounterOutcome,
    ) {
        let Some((a, s)) = self.enemy(guid) else { return };
        let (definition, level, boss) = (a.definition_id, a.level, a.boss);
        let rank = a.rank
            .or_else(|| self.scale.catalogue().by_kind(definition).and_then(|kind| kind.rank))
            .unwrap_or(if boss { Rank::Boss } else { Rank::Normal });
        let keep_body = boss && a.boss_bar_hit_to_results;
        let killed_at = s.position;
        let target_name = a.name.clone();
        let drop_table = a.power_up_table.clone();
        let death = self.enemy_died(guid, now_ms, out);
        if death == acts::Death::Survive {
            return;
        }
        self.log_fight(now_ms, "defeat", attacker, &target_name, 0);
        self.skills.forget_target(guid);
        if self.shared_sender.is_none() && death == acts::Death::Die {
            // 35/3 queues fall and rest immediately, then waits before fading
            // (0096b520). Explicit KO instead drops the boss bar at once.
            let delay = if keep_body { 10_000 } else { self.rules.death_delay(field_index.is_some()) };
            if nekark::part(guid) {
                nekark::collapse(guid, &mut out.replies);
            } else {
                self.enemy_death_packets(guid, delay, &mut out.replies);
            }
        }
        // A farewell keeps the empty strip, not a second copy of the body.
        if boss && !keep_body && !self.fight_run().is_some_and(|run| {
            run.slot_of(guid).is_some_and(|i| run.def.objectives.iter().any(|goal| {
                goal.delay_ms > 0 && goal.target.actor.as_ref() == Some(&run.def.roster[i].key)
            }))
        }) {
            out.replies.push(boss_display(guid, false));
        }
        // T256: the shared field also credits the killer's own quests.
        self.record_kill(definition, guid, boss, false, out);
        // Pay the actual defeat before the director can close the fight, including the last boss.
        if field_index.is_none() && !self.in_rehearsal() && !nekark::part(guid) {
            let xp = self.field_rewards.kill_xp(level, rank);
            if xp > 0 {
                out.rewards.push(EncounterReward::kill(xp));
                if self.arena.acting.is_some() {
                    self.arena.kill_xp.insert(guid, (now_ms, xp));
                }
            }
        }
        self.arena.forget(guid);
        // A director run owns its goals and its win; without one the single legacy goal runs.
        let directed = self.run_kill(guid, now_ms, out);
        if let Some(i) = field_index {
            self.field_sim.moving.remove(&guid);
            self.field_sim.attacks.remove(&guid);
            if let Some((target, _)) = self.field_sim.drains.remove(&i) {
                out.replies.push(wire::detach(target, field::drain_tag(i)));
            }
            let f = &mut self.field_sim.enemies[i];
            f.end_rage(out);
            if nekark::part(guid) {
                self.field_sim.defeated_part(guid, now_ms);
            } else {
                f.respawn_at = Some(now_ms.saturating_add(f.respawn_ms));
            }
        } else if let (Some(active), Some(d)) = (&self.state.active, self.dungeon()) {
            let (count, goal) = goal_progress(d, active);
            if !directed && !d.completion_only {
                out.replies.extend(card::goal_counted(d.objective_id, count));
            }
            if !directed && count >= goal && !self.next_round(now_ms) {
                self.win_run(now_ms, out);
            }
        } else if !self.world_stage_fighting() && !self.field_combat {
            out.replies.extend([
                rules(false),
                combat_flag(132, 0, 0, false),
                combat_flag(133, 0, 0, false),
            ]);
        }
        let hitters = self.field_sim.kills.hits.remove(&guid).unwrap_or_default();
        // A won encounter is over: its zone is about to close, nothing to pick up.
        if self
            .state
            .active
            .as_ref()
            .is_none_or(|a| a.phase == EncounterPhase::Fighting)
        {
            let reward = field_index.and_then(|_| {
                if guid == nekark::BODY {
                    // (R) One boss defeat for the whole reef. Treasure stays on the chest.
                    Some(field_rewards::FieldReward::stars(self.field_rewards.kill_xp(level, Rank::Boss)))
                } else if nekark::part(guid) {
                    None
                } else {
                    self.field_rewards.field_kill(definition, level, rank)
                }
            });
            let engaged = field_index.and_then(|i| self.field_sim.enemies[i].target);
            self.pace_heal_drop(guid, killed_at, now_ms, out);
            self.credit_field_kill(
                drop_table.as_deref(),
                reward,
                definition,
                guid,
                killed_at,
                now_ms,
                hitters,
                engaged,
                out,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defender_of_the_hive_follows_live_guards_not_attacker_interest() {
        const MAGUS: u64 = 100000002916;
        const GUARD: u64 = 100000002914;
        let (mut e, mut field, player) = raven::tests::grove();
        e.crit_percent = 0;
        e.skills = SkillEffects::default();
        let at = field.position(MAGUS).unwrap();
        let hp = field.health(MAGUS).unwrap();
        let guard_hp = field.health(GUARD).unwrap();
        let [first, second] = [GUARD, 100000002915].map(|guid| {
            field.field_sim.enemies.iter().position(|f| f.actor.guid == guid).unwrap()
        });
        for f in &mut field.field_sim.enemies {
            if f.actor.definition_id == raven::GUARDIAN {
                f.state.position = [at[0] + 9., at[1], at[2]];
            }
        }
        field.field_sim.enemies[first].state.position = [at[0] + 8., at[1], at[2]];
        field.field_sim.enemies[second].state.position = at;

        let presence = field.restrict_to(&BTreeSet::from([MAGUS]));
        e.with_shared_fields(&mut field, player.guid, |e| {
            e.strike(MAGUS, at, 1., 10, 1000)?;
            e.strike_landed(MAGUS, at, 1., (5, 5), 1100, false)?;
            e.apply_dot(&[MAGUS], 0, 10, 3000, 1000, 1100);
            Ok(())
        }).unwrap();
        field.restore_presence(presence);
        assert_eq!(field.health(MAGUS), Some(hp - 16), "one reduction per swing and skill");

        e.with_shared_fields(&mut field, player.guid, |e| {
            e.strike_damage(GUARD, at, 10., 10, 1200, false)
        }).unwrap();
        assert_eq!(field.health(GUARD), Some(guard_hp - 10), "no Guardian protects another");

        field.field_sim.enemies[second].state.health = 0;
        e.shared_effects(&mut field, player.guid, 2100).unwrap();
        assert_eq!(field.health(MAGUS), Some(hp - 24), "live Guardian at the boundary");
        field.field_sim.enemies[first].motion = FieldMotion::Returning;
        e.shared_effects(&mut field, player.guid, 3100).unwrap();
        assert_eq!(field.health(MAGUS), Some(hp - 34), "dead, evading or out of range");
        field.field_sim.enemies[first].reset_motion();
        e.shared_effects(&mut field, player.guid, 4100).unwrap();
        assert_eq!(field.health(MAGUS), Some(hp - 42), "aura resumes after reset");
    }
}
