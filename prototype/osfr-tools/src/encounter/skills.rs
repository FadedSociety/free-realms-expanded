//! Job skills: abilities, damage over time, buffs, stuns, mitigation, energy and critical hits.
use super::*;

pub(super) const VOLUNTEER: i32 = 1_409_801;
pub(super) const SHOCK_PADDLES: i32 = 62003;
pub(super) const KIT_PADDLES: i32 = 62559;

#[derive(Clone)]
pub(super) struct SkillDot {
    pub(super) damage: u32,
    pub(super) next_ms: u64,
    pub(super) until_ms: u64,
    pub(super) interval_ms: u64,
}

#[derive(Clone)]
pub(super) struct SkillBuff {
    pub(super) until_ms: u64,
    pub(super) damage: f32,
    pub(super) taken: f32,
    pub(super) speed: f32,
    pub(super) crit: u32,
    pub(super) crit_damage: f32,
}

/// L089: a battle item's hold on an enemy: asleep (stunned until a hit) or rooted. L092: or
/// scared, running from `flee_from` (a hit does not end it). L101: a sleep is its own hold, not a
/// stun entry, so ending it never touches another item's or skill's stun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hold {
    pub(super) until: u64,
    pub(super) root: bool,
    pub(super) flee_from: Option<[f32; 3]>,
}

impl Hold {
    pub(super) fn asleep(&self) -> bool {
        !self.root && self.flee_from.is_none()
    }
}

/// (R) Session-only skill state: DoTs, stuns and buffs. Reapplication refreshes
/// one entry per target/definition; caster buffs are private to the player,
/// while stuns and target buffs are shared with the field.
#[derive(Clone, Default)]
pub(super) struct SkillEffects {
    pub(super) dots: BTreeMap<(u64, i32), SkillDot>,
    pub(super) stuns: BTreeMap<u64, u64>,
    /// L089: battle-item holds, shared like stuns.
    pub(super) holds: BTreeMap<u64, Hold>,
    pub(super) caster_buffs: BTreeMap<i32, SkillBuff>,
    /// Main and optional foot tags still visible after a strike expires the buff.
    pub(super) power_up_loops: Vec<(i32, Option<i32>)>,
    pub(super) target_buffs: BTreeMap<(u64, i32), SkillBuff>,
    /// The weapon kits and the status book (`kits.rs`).
    pub(super) kit: kits::KitRun,
}

impl SkillEffects {
    pub(super) fn clear_player(&mut self) {
        self.dots.clear();
        self.caster_buffs.clear();
        self.power_up_loops.clear();
        self.kit.reset_player();
    }

    pub(super) fn clear(&mut self) {
        self.clear_player();
        self.stuns.clear();
        self.holds.clear();
        self.target_buffs.clear();
        self.kit.book.enemies = Default::default();
    }

    /// A defeated or evaded incarnation ends: drop every effect on it.
    pub(super) fn forget_target(&mut self, guid: u64) {
        self.dots.retain(|(target, _), _| *target != guid);
        self.stuns.remove(&guid);
        self.holds.remove(&guid);
        self.target_buffs.retain(|(target, _), _| *target != guid);
        self.kit.book.forget(guid);
        if self.kit.focus == Some(guid) {
            self.kit.focus = None;
        }
    }

    pub(super) fn expire(&mut self, now_ms: u64) {
        self.stuns.retain(|_, until| now_ms < *until);
        self.holds.retain(|_, hold| now_ms < hold.until);
        self.caster_buffs.retain(|_, buff| now_ms < buff.until_ms);
        self.target_buffs.retain(|_, buff| now_ms < buff.until_ms);
    }

    /// Stunned by a skill or item, or (L089) asleep.
    pub(super) fn stunned(&self, guid: u64, now_ms: u64) -> bool {
        self.stuns.get(&guid).is_some_and(|until| now_ms < *until)
            || (self.holds.get(&guid)).is_some_and(|hold| hold.asleep() && now_ms < hold.until)
    }

    /// L089: a rooted enemy does not walk (it still strikes what is in reach).
    pub(super) fn rooted(&self, guid: u64, now_ms: u64) -> bool {
        self.holds
            .get(&guid)
            .is_some_and(|hold| hold.root && now_ms < hold.until)
            || self.kit.book.blocked(guid, "move", now_ms)
    }

    /// L092: where a scared enemy runs from, while it is scared.
    pub(super) fn fleeing_from(&self, guid: u64, now_ms: u64) -> Option<[f32; 3]> {
        self.holds
            .get(&guid)
            .filter(|hold| now_ms < hold.until)
            .and_then(|hold| hold.flee_from)
    }

    /// L089: a hit that deals damage ends a sleep or a root; a scare runs its course, and so does
    /// any stun (L101).
    pub(super) fn wake(&mut self, guid: u64, dealt: u32) {
        // A status that breaks on damage (sleep) ends here too, with its hold on the enemy.
        if dealt > 0 && self.kit.book.broken_by_damage(guid) {
            self.stuns.remove(&guid);
        }
        if dealt > 0
            && self
                .holds
                .get(&guid)
                .is_some_and(|hold| hold.flee_from.is_none())
        {
            self.holds.remove(&guid);
        }
    }

    /// (R) Strongest modifier wins; repeated casts refresh instead of stacking.
    pub(super) fn damage(&self, target: u64, damage: u32) -> f32 {
        let outgoing = self
            .caster_buffs
            .values()
            .map(|buff| buff.damage)
            .fold(1.0_f32, f32::max);
        let taken = self
            .target_buffs
            .iter()
            .filter(|((guid, _), _)| *guid == target)
            .map(|(_, buff)| buff.taken)
            .fold(1.0_f32, f32::max);
        let kit = &self.kit;
        let statuses = kit.book.dealt(kits::status::ME) * kit.book.taken(target);
        // Temporary effects round to whole points. Keep passive fractions through
        // the critical roll: the filmed Archer's 2490.6 becomes 2490 or 4981.
        (damage as f32 * outgoing * taken * statuses).round() * kit.passive.dealt
    }

    pub(super) fn mitigation(&self) -> f32 {
        self.caster_buffs
            .values()
            .map(|buff| buff.taken)
            .fold(1.0_f32, f32::min)
            * self.kit.book.taken(kits::status::ME)
            * self.kit.passive.taken
    }

    pub(super) fn crit_bonus(&self) -> u32 {
        self.caster_buffs
            .values()
            .map(|buff| buff.crit)
            .max()
            .unwrap_or(0)
            .saturating_add(self.kit.passive.crit + self.kit.crit_against)
            .saturating_add_signed(self.kit.book.crit(kits::status::ME))
    }

    pub(super) fn crit_damage_bonus(&self) -> f32 {
        self.caster_buffs
            .values()
            .map(|buff| buff.crit_damage)
            .fold(0.0_f32, f32::max)
            + self.kit.passive.crit_damage
            + self.kit.book.crit_damage(kits::status::ME)
    }
}

pub(super) fn merge_skill_outcome(out: &mut EncounterOutcome, other: EncounterOutcome) {
    out.changed |= other.changed;
    out.replies.extend(other.replies);
    out.rewards.extend(other.rewards);
    out.defeated.extend(other.defeated);
    out.kills.extend(other.kills);
    out.facts.extend(other.facts);
    out.abilities_used.extend(other.abilities_used);
    out.completed = other.completed.or(out.completed);
    out.win_completed = other.win_completed.or(out.win_completed);
    if other.feedback.is_some() {
        out.feedback = other.feedback;
    }
    if other.zoning.is_some() {
        out.zoning = other.zoning;
    }
}

impl EncounterEngine {
    /// The two non-damaging world actions share the regular ability lock, energy
    /// regeneration and per-definition clock. Their cost and duration are (R).
    pub(crate) fn start_field_skill(&mut self, skill: i32, now: u64) -> Result<(), i32> {
        use crate::opening_abilities::{HIDE, HIDE_ENERGY, SPRAY};
        let (cost, recast) = match skill {
            HIDE => (HIDE_ENERGY, 15_000),
            SPRAY => (0, 3_000),
            _ => return Err(286),
        };
        let book = &self.skills.kit.book;
        if self.active() || self.state.player_health == 0
            || book.blocked(kits::status::ME, "act", now)
            || book.blocked(kits::status::ME, "cast", now)
        {
            return Err(286);
        }
        if self.ability_ready.get(&skill).is_some_and(|&ready| ready > now) {
            return Err(287);
        }
        if self.energy < cost {
            return Err(285);
        }
        if skill == HIDE {
            self.energy -= cost;
            self.energy_regen_at = now.saturating_add(self.rules.energy.step_ms);
            // Both local and shared field AI forget a protected player, including old threat.
            self.field_grace_until = self.field_grace_until.max(now.saturating_add(5_000));
        }
        self.ability_ready.insert(skill, now.saturating_add(recast));
        Ok(())
    }

    /// Global.Text 93350: all three volunteers in one use, not three separate
    /// attacks. Both area selectors supply distinct living actors before damage.
    pub(super) fn paddles_lesson(&self) -> bool {
        self.state.active.as_ref().is_some_and(|a| a.encounter_id == kits::PADDLES_LESSON)
    }

    pub(super) fn hits_all_volunteers(
        &self,
        profile: i32,
        mut targets: impl ExactSizeIterator<Item = u64>,
    ) -> bool {
        profile == 11 && self.job_level >= 15 && targets.len() == 3 && targets.all(|guid| {
            self.enemy(guid).is_some_and(|(actor, _)| actor.definition_id == VOLUNTEER)
                && !self.shielded(guid)
        })
    }

    /// A job ability (toolbar slot 1..): strike the targeted enemy (or the
    /// nearest one in reach, unshielded first) for a multiple of the basic
    /// attack, and/or heal the player. Refusals use the client's ability
    /// failure strings: 285 not enough energy, 287 not ready, 288 no target.
    pub fn job_ability(
        &mut self,
        ability: &crate::opening_abilities::JobAbility,
        target: u64,
        position: [f32; 3],
        profile_id: i32,
        now_ms: u64,
    ) -> io::Result<EncounterOutcome> {
        self.job_ability_on(ability, Some(target), position, profile_id, now_ms, None)
    }

    /// Some(0) and self-addressed casts resolve enemies as usual. None is a
    /// quest prop already admitted by Gameplay, not an auto-target request.
    pub(crate) fn job_ability_on(
        &mut self,
        ability: &crate::opening_abilities::JobAbility,
        target: Option<u64>,
        position: [f32; 3],
        profile_id: i32,
        now_ms: u64,
        required_kind: Option<u32>,
    ) -> io::Result<EncounterOutcome> {
        use crate::abilities::{build_energy, build_failure};
        if let Some(slot) = ability.kit_slot.filter(|_| self.kit_applies(profile_id)) {
            return self.kit_cast(slot, target.ok_or_else(|| invalid("kit cast needs an actor"))?, position, profile_id, now_ms);
        }
        if !valid_position(position) {
            return Err(invalid("invalid job ability position"));
        }
        let refuse = |id| EncounterOutcome {
            replies: vec![build_failure(id)],
            ..Default::default()
        };
        if !ability.valid() || ability.unavailable {
            return Ok(refuse(286));
        }
        if self.state.player_health == 0
            || self
                .state
                .active
                .as_ref()
                .is_some_and(|a| a.phase != EncounterPhase::Fighting)
        {
            return Ok(refuse(286));
        }
        if self
            .ability_ready
            .get(&ability.definition_id)
            .is_some_and(|ready| now_ms < *ready)
        {
            return Ok(refuse(287));
        }
        if self.energy < ability.energy_cost {
            return Ok(refuse(285));
        }
        self.skills.expire(now_ms);
        let book = &self.skills.kit.book;
        if book.blocked(kits::status::ME, "act", now_ms) || book.blocked(kits::status::ME, "cast", now_ms) {
            return Ok(refuse(286));
        }
        let mut out = EncounterOutcome::default();
        let offensive =
            ability.damage_multiplier > 0.0 || ability.effects.iter().any(JobEffect::needs_target);
        let (basic_range, base) = self.scale.profile_stats(profile_id, 0);
        let range = if ability.range > 0.0 {
            ability.range
        } else {
            basic_range
        };
        let base = (base as f32 * self.damage_scale).round() as u32;
        let mut targets = Vec::new();
        let mut target_actor_kind_id = None;
        if let Some(target) = target.filter(|_| offensive) {
            let area = ability.effects.iter().find_map(|e| match *e {
                JobEffect::AreaDamage {
                    radius,
                    max_targets,
                    centered_on_caster,
                } => Some((radius, max_targets, centered_on_caster)),
                _ => None,
            });
            let nearby = self.living_enemies();
            let caster_area = area.is_some_and(|(_, _, caster)| caster);
            let select_range = match area {
                Some((radius, _, true)) => radius,
                _ => range,
            };
            // Only zero/self allows auto-targeting. A stale or forged GUID must not
            // turn into a cast on a different enemy standing beside the player.
            let in_reach = |at| distance(position, at) <= select_range
                && self.target_visible(position, at) && self.field_sight(position, at);
            let selected = if target != 0 && target != self.me() {
                nearby.iter().copied().find(|(guid, at)| *guid == target && in_reach(*at))
            } else {
                let focus = self.skills.kit.focus.filter(|_| target == self.me());
                nearby
                    .iter()
                    .copied()
                    .filter(|(_, at)| in_reach(*at))
                    .min_by(|(a_guid, a_at), (b_guid, b_at)| {
                        let key = |guid, at| (self.shielded(guid), focus != Some(guid), distance(position, at));
                        key(*a_guid, *a_at).partial_cmp(&key(*b_guid, *b_at)).unwrap_or(std::cmp::Ordering::Equal)
                    })
            };
            let Some((selected_guid, selected_at)) = selected else {
                return Ok(refuse(288));
            };

            let center = if caster_area { position } else { selected_at };
            let (radius, limit, _) = area.unwrap_or((0.0, 1, false));
            targets = if area.is_some() {
                self.area_targets(center, radius, limit as usize, Some(selected_guid))
            } else {
                vec![selected_guid]
            };
            if targets.is_empty() {
                return Ok(refuse(288));
            }
            // Capture the primary before a winning hit makes it unresolvable.
            target_actor_kind_id = self.enemy(selected_guid)
                .filter(|(actor, _)| actor.definition_id > 0 && !self.shielded(selected_guid))
                .and_then(|(actor, _)| u32::try_from(actor.definition_id).ok());
        }
        if offensive && self.last_attack.is_some_and(|last| now_ms.saturating_sub(last) < self.rules.basic_gate_ms) {
            return Ok(refuse(287));
        }
        if required_kind.is_some() && target_actor_kind_id != required_kind {
            return Ok(refuse(288));
        }
        let lesson = offensive && self.paddles_lesson();
        if lesson && (ability.definition_id != SHOCK_PADDLES || ability.damage_multiplier <= 0.0
            || !self.hits_all_volunteers(profile_id, targets.iter().copied()))
        {
            return Ok(refuse(288));
        }
        // One accepted use before the hit's goal/clear/win facts, never one per splash victim.
        out.abilities_used.push((ability.definition_id, target_actor_kind_id));
        out.facts.push(FightFact::Used {
            ability: ability.definition_id,
            on_kind: target_actor_kind_id,
        });
        // A lesson can put a learned Archer move on the bar independently of
        // the weapon kit. Launch before a lethal strike removes its targets.
        let arrow = if profile_id == 35 && offensive && !targets.is_empty() {
            let (trail, impact) = match ability.definition_id {
                62019 => (15479, ability.effect_id), // Explosive Arrow
                62020 => (16056, 5307), // Multi-Arrow's old effect is the trail
                62022 => (16050, ability.effect_id), // Stunning Shot
                _ => (15501, ability.effect_id),
            };
            self.wire_state.data.projectile(
                "5060", self.me(), targets.iter().copied(), 1102, trail, impact,
            )
        } else {
            None
        };
        let launched = arrow.is_some();
        if let Some((_, packet)) = arrow {
            out.replies.push(wire::cast(self.me(), self.me(), ability.definition_id));
            out.replies.push(packet);
        }
        if offensive {
            if self.active() && !self.armed {
                self.armed = true;
                self.last_tick = Some(now_ms);
            }
            self.last_attack = Some(now_ms);
            // All hits reuse the existing authoritative shield/summon/defeat/reward
            // path; secondary hits and later DoT ticks do not consume swing time.
            if ability.damage_multiplier > 0.0 {
                let damage = (base as f32 * ability.damage_multiplier).round() as u32;
                for &guid in &targets {
                    if let Some(at) = self.enemy(guid).map(|(_, s)| s.position) {
                        if lesson {
                            self.kit_state.cast = Some(kits::Cast { ability: SHOCK_PADDLES, effect: None });
                        }
                        let hit = self.strike_damage(guid, at, f32::MAX, damage, now_ms, false);
                        if lesson {
                            self.kit_state.cast = None;
                        }
                        merge_skill_outcome(&mut out, hit?);
                    }
                }
            }
        }
        if ability.heal > 0 {
            let before = self.state.player_health;
            // (R) Heals follow the damage tier ladder (live Triage 254 / 444 / 776 /
            // 1357 / 2372, Damage Scale.md Q3). Healing never revives a knocked-out actor.
            let heal = (ability.heal as f32 * self.damage_scale).round() as u32;
            self.state.player_health = before.saturating_add(heal).min(self.max_health);
            let healed = self.state.player_health.saturating_sub(before) as i32;
            self.log_fight(now_ms, "heal", "you", "you", i64::from(healed));
            let me = self.me();
            out.replies.push(wire::hitpoints(
                me,
                me,
                true,
                self.max_health as i32,
                self.state.player_health as i32,
                healed,
                false,
            ));
            out.replies
                .push(player_hp(self.state.player_health, self.max_health));
            out.changed = true;
        }
        for effect in &ability.effects {
            match *effect {
                JobEffect::AreaDamage { .. } => {} // target list already resolved above
                JobEffect::DamageOverTime {
                    multiplier,
                    duration_ms,
                    interval_ms,
                } => self.apply_dot(
                    &targets,
                    ability.definition_id,
                    (base as f32 * multiplier).round() as u32,
                    duration_ms,
                    interval_ms,
                    now_ms,
                ),
                JobEffect::Stun { duration_ms } => {
                    self.apply_stun(&targets, duration_ms, now_ms, &mut out)
                }
                JobEffect::Buff {
                    recipient,
                    duration_ms,
                    damage_multiplier,
                    damage_taken_multiplier,
                    crit_bonus,
                    crit_damage_bonus,
                } => {
                    let buff = SkillBuff {
                        until_ms: now_ms.saturating_add(duration_ms),
                        damage: damage_multiplier,
                        taken: damage_taken_multiplier,
                        speed: 1.0,
                        crit: crit_bonus,
                        crit_damage: crit_damage_bonus,
                    };
                    if recipient == EffectRecipient::Caster {
                        self.apply_caster_buff(ability.definition_id, buff);
                    } else {
                        for &guid in &targets {
                            if self.enemy(guid).is_some_and(|(_, s)| s.health > 0)
                                && !self.shielded(guid)
                            {
                                self.skills
                                    .target_buffs
                                    .insert((guid, ability.definition_id), buff.clone());
                            }
                        }
                    }
                }
            }
        }
        if !launched {
            let motion = if ability.animation_id > 0 { ability.animation_id } else { 1099 };
            out.replies.push(animation(self.me(), motion, false));
            if ability.effect_id > 0 {
                out.replies.push(composite_effect(self.me(), ability.effect_id, position));
            }
        }
        self.energy -= ability.energy_cost;
        if ability.energy_cost > 0 {
            out.replies
                .push(build_energy(self.energy, self.energy_max()));
            self.energy_regen_at = now_ms.saturating_add(self.rules.energy.step_ms);
        }
        self.ability_ready.insert(
            ability.definition_id,
            now_ms.saturating_add(ability.cooldown_ms),
        );
        Ok(out)
    }

    /// Field attacks share the guard sight band. Instance encounters have their
    /// own authored targeting rules, including shots across scripted barriers.
    pub(super) fn field_sight(&self, from: [f32; 3], to: [f32; 3]) -> bool {
        self.state.active.is_some() || self.terrain.as_ref().is_none_or(|terrain| {
            !terrain.obstacles().sight_blocked(self.content.world.zone_id, from, to)
        })
    }

    /// Every live, present, non-dormant enemy, as (guid, position). Job
    /// abilities and the held power-up select their targets from here.
    pub(super) fn living_enemies(&self) -> Vec<(u64, [f32; 3])> {
        let states: Vec<&EnemyState> = match &self.state.active {
            Some(a) => a.enemies.iter().collect(),
            None => self
                .state
                .world_enemies
                .iter()
                .chain(
                    self.field_sim
                        .enemies
                        .iter()
                        .filter(|f| f.present)
                        .map(|f| &f.state),
                )
                .collect(),
        };
        states
            .into_iter()
            .filter(|s| self.enemy(s.guid).is_some() && s.health > 0 && !s.dormant)
            .map(|s| (s.guid, s.position))
            .collect()
    }

    /// The nearest `max_targets` living enemies within `radius` of `center`,
    /// `primary` first (ties by distance, then guid). Shared by a job
    /// ability's area and the held power-up's caster-centred area.
    pub(super) fn area_targets(
        &self,
        center: [f32; 3],
        radius: f32,
        max_targets: usize,
        primary: Option<u64>,
    ) -> Vec<u64> {
        let mut targets: Vec<(u64, [f32; 3])> = self
            .living_enemies()
            .into_iter()
            .filter(|(_, at)| distance(center, *at) <= radius && self.field_sight(center, *at))
            .collect();
        targets.sort_by(|(a_guid, a_at), (b_guid, b_at)| {
            (Some(*a_guid) != primary, distance(center, *a_at), *a_guid)
                .partial_cmp(&(Some(*b_guid) != primary, distance(center, *b_at), *b_guid))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        targets.into_iter()
            .filter(|(_, at)| self.target_visible(center, *at))
            .take(max_targets)
            .map(|(guid, _)| guid)
            .collect()
    }

    /// The authored burn: one refreshing entry per target/definition. A
    /// shielded summoner, like a dead target, never takes it.
    pub(super) fn apply_dot(
        &mut self,
        targets: &[u64],
        definition_id: i32,
        damage: u32,
        duration_ms: u64,
        interval_ms: u64,
        now_ms: u64,
    ) {
        for &guid in targets {
            if self.enemy(guid).is_some_and(|(_, s)| s.health > 0) && !self.shielded(guid) {
                self.skills.dots.insert(
                    (guid, definition_id),
                    SkillDot {
                        damage,
                        next_ms: now_ms.saturating_add(interval_ms),
                        until_ms: now_ms.saturating_add(duration_ms),
                        interval_ms,
                    },
                );
            }
        }
    }

    /// Only after the stun lands: even a short hold interrupts a pending cast.
    pub(super) fn stun_enemy_until(&mut self, guid: u64, until: u64) {
        let deadline = self.skills.stuns.entry(guid).or_default();
        *deadline = (*deadline).max(until);
        // Only arena enemies have a roster to summon from.
        if let Some(memory) = self.arena.brains.get_mut(&guid) {
            memory.interrupt_summons();
        }
    }

    /// Freeze each living, unshielded target until `now_ms + duration_ms` and
    /// send the client's `com_stunned` clip (1401).
    pub(super) fn apply_stun(
        &mut self,
        targets: &[u64],
        duration_ms: u64,
        now_ms: u64,
        out: &mut EncounterOutcome,
    ) {
        for &guid in targets {
            if self.enemy(guid).is_some_and(|(_, s)| s.health > 0) && !self.shielded(guid) {
                self.stun_enemy_until(guid, now_ms.saturating_add(duration_ms));
                self.show_stun(guid, out);
            }
        }
    }

    /// The stunned (or, L089, sleeping) enemy stops and plays the stun clip. It is an arena's or
    /// the field's; the GUID sets are disjoint.
    pub(super) fn show_stun(&mut self, guid: u64, out: &mut EncounterOutcome) {
        self.arena.moving.remove(&guid);
        self.field_sim.moving.remove(&guid);
        out.replies.push(animation(guid, 1, true));
        out.replies.push(animation(guid, 1401, false)); // client com_stunned
    }

    /// A caster-private buff (the player's own damage/mitigation fold).
    pub(super) fn apply_caster_buff(&mut self, definition_id: i32, buff: SkillBuff) {
        self.skills.caster_buffs.insert(definition_id, buff);
    }

    pub(super) fn tick_job_effects(
        &mut self,
        now_ms: u64,
        out: &mut EncounterOutcome,
    ) -> io::Result<()> {
        self.skills.expire(now_ms);
        self.tick_kits(now_ms, out)?;
        // At most 60 ticks per definition/target (30 s / 500 ms); delayed
        // calls catch up only the authored window, never extend its lifetime.
        let pending = std::mem::take(&mut self.skills.dots);
        for (key, mut dot) in pending {
            let (guid, definition) = key;
            self.kit_state.cast = Some(definition)
                .filter(|id| *id > 0)
                .map(|ability| kits::Cast { ability, effect: None });
            while dot.next_ms <= now_ms && dot.next_ms <= dot.until_ms {
                if self.enemy(guid).is_none_or(|(_, s)| s.health == 0) {
                    break;
                }
                self.periodic_hit(guid, dot.tick_amount(definition), now_ms, out)?;
                let Some(next) = dot.next_ms.checked_add(dot.interval_ms) else {
                    dot.until_ms = 0; // no repeat forever at a saturated deadline
                    break;
                };
                dot.next_ms = next;
                if self
                    .state
                    .active
                    .as_ref()
                    .is_some_and(|a| a.phase != EncounterPhase::Fighting)
                {
                    break;
                }
            }
            if dot.next_ms <= dot.until_ms
                && self.enemy(guid).is_some_and(|(_, s)| s.health > 0)
                && self
                    .state
                    .active
                    .as_ref()
                    .is_none_or(|a| a.phase == EncounterPhase::Fighting)
            {
                self.skills.dots.insert(key, dot);
            }
        }
        self.kit_state.cast = None;
        Ok(())
    }

    pub(super) fn regenerate_energy(&mut self, now_ms: u64, out: &mut EncounterOutcome) {
        // With the kits live the captured rhythm applies (+4 once a second), plus what
        // traits and statuses add; otherwise the rules' own step.
        let max = self.energy_max();
        let (step, step_ms) = match &self.skills.kit.table {
            Some(table) if self.kit_applies(self.player_profile) => (
                table.energy.per_tick
                    + self.skills.kit.passive.energy_per_tick
                    + self.skills.kit.book.energy_per_tick(kits::status::ME),
                table.energy.tick_ms,
            ),
            _ => (self.rules.energy.step, self.rules.energy.step_ms),
        };
        if self.energy < max && now_ms >= self.energy_regen_at {
            self.energy = (self.energy + step).min(max);
            self.energy_regen_at = now_ms.saturating_add(step_ms);
            out.replies.push(crate::abilities::build_energy(self.energy, max));
        }
    }

    /// L1234 (A52): out of a fight the player's health comes back, `regen_percent.idle` of the
    /// maximum each second once no damage has landed for `idle_after_ms` (the client's stat 4
    /// Health Refill, +356 a second on 7116 in capture packets_3; the job items grant "bonus
    /// health ... regeneration while out of combat"; Sanctuary's server also regenerates out of
    /// combat only). Any fall in health restarts the wait, whatever caused it. A knocked-out
    /// player gets none.
    pub(super) fn regenerate_health(&mut self, now_ms: u64, out: &mut EncounterOutcome) {
        let (health, max) = (self.state.player_health, self.max_health);
        let (percent, after_ms) = self.scale.health_regen();
        let regen = &mut self.fight_state.regen;
        if health < regen.seen {
            regen.hit_at = now_ms;
        }
        regen.seen = health;
        if health == 0
            || health >= max
            || percent <= 0.0
            || now_ms < regen.hit_at.saturating_add(after_ms)
            || now_ms < regen.next_at
        {
            return;
        }
        let step = ((max as f32 * percent * self.skills.kit.passive.regen / 100.0).round() as u32).max(1);
        let health = health.saturating_add(step).saturating_add(self.kit_state.gear.regen).min(max);
        (regen.seen, regen.next_at) = (health, now_ms.saturating_add(1_000));
        // No save of its own, as a heal over time: the next change saves the health with it.
        self.state.player_health = health;
        out.replies.push(player_hp(health, max));
    }

    /// One critical-hit roll for the player at the active job's chance.
    pub(crate) fn roll_crit(&mut self) -> bool {
        self.crit_seed = self
            .crit_seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let bonus = self.skills.crit_bonus();
        let critical = ((self.crit_seed >> 33) % 100) < u64::from((self.crit_percent + bonus).min(100));
        if critical {
            self.skills.kit.crits = self.skills.kit.crits.wrapping_add(1);
        }
        critical
    }
}
