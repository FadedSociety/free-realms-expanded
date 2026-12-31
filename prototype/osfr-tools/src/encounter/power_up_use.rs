//! T222: the held combat power-up on its own action-bar key.
//!
//! The 2014 client has no separate combat power-up input. `ActionBarSlot3`
//! (default `3`; binding table 0x1b4198c row 21, keysym 0x33) is dispatched by
//! the regular-controller input dispatcher `00b02880` case 21 into
//! `DispatchActionBarSlot` `008a7eb0` with slot 2; the alternate-bar flag it
//! passes selects mode 1 (job bar) normally and mode 2 (item bar) while the
//! alternate bar is held. The job path is `009cf430` and the AbilityProcessor
//! sends 36/10 bar 1 slot 2 (writer `00a342e0`). The `UsePowerup` action (row
//! 15, default Control_L) belongs to the demolition-derby/minigame controllers
//! and is not handled by `00b02880`. The locale dev note "power ups - add super
//! shield to bar" makes the slot server-owned, so `power_ups::SLOT` is the
//! held kind's own key (see `notes/Research/Power-up Use Key.md`).
//!
//! (R) Every magnitude, duration and radius comes from `power_ups.json`. The
//! kind is consumed before any effect runs, so a refused or replayed request
//! cannot duplicate it; there is no energy cost, cooldown or client-supplied
//! target. The caster buff drives both movement validation and the 38/7 speed stat.
//! (R) Casts and particles use the matching kit clips and client composites;
//! no original power-up-specific ability table survives.

use super::skills::{SkillBuff, merge_skill_outcome};
use super::*;

impl EncounterEngine {
    /// The held kind as the client's key-slot record, if it can be shown.
    pub fn held_power_up_slot(&self) -> Option<crate::power_ups::Slot> {
        self.power_ups
            .as_ref()?
            .slot(self.held_power_up.as_deref()?)
    }

    /// The active fight's battle tier, 1..5: a director fight's authored `difficulty` (0 is
    /// unset), else a field battle's. The overworld and the opening cave carry no battle tier,
    /// so they count as tier 1.
    pub(super) fn battle_tier(&self) -> usize {
        let fight = (self.run.run.as_ref()).map(|run| run.def.difficulty);
        let fight = fight.filter(|&d| d > 0);
        let battle = (self.dungeon())
            .and_then(|d| self.battles.iter().find(|b| b.id == d.id))
            .map(|b| b.difficulty);
        fight.or(battle).map_or(1, |d| d.clamp(1, 5) as usize)
    }

    /// Use the held power-up at the server's position. `None` means nothing is
    /// held, so the caller keeps its normal handling of the request. A held
    /// kind is consumed before the effect runs; a knocked-out player or a
    /// finished battle gets the 36/1 refusal and keeps the kind.
    pub fn use_power_up(
        &mut self,
        position: [f32; 3],
        profile: i32,
        now_ms: u64,
    ) -> io::Result<Option<EncounterOutcome>> {
        let Some(kind_id) = self.held_power_up.clone() else {
            return Ok(None);
        };
        if !valid_position(position) {
            return Err(invalid("invalid power-up position"));
        }
        let Some(power_ups) = self.power_ups.clone() else {
            // A reload removed the tables: drop the stale hold.
            self.held_power_up = None;
            return Ok(Some(EncounterOutcome::default()));
        };
        let Some(kind) = power_ups.kind(&kind_id) else {
            self.held_power_up = None;
            return Ok(Some(EncounterOutcome::default()));
        };
        let Some(slot) = power_ups.slot(&kind_id) else {
            self.held_power_up = None;
            return Ok(Some(EncounterOutcome::default()));
        };
        if self.state.player_health == 0
            || self
                .state
                .active
                .as_ref()
                .is_some_and(|a| a.phase != EncounterPhase::Fighting)
        {
            return Ok(Some(EncounterOutcome {
                replies: vec![crate::abilities::unsupported_cast_failure()],
                ..Default::default()
            }));
        }
        // Consume first: nothing below can run a second time for this hold.
        self.held_power_up = None;
        self.skills.expire(now_ms);
        // (R) The battle tier indexes the authored curve. The current basic
        // already carries the job level's weapon scale, so the curve is
        // applied exactly once (a tier-1 Fight uses the plain basic).
        let tier = self.battle_tier() - 1;
        let (_, base) = self.scale.profile_stats(profile, 0);
        let base = (base as f32 * self.damage_scale).round() as u32;
        let mut out = EncounterOutcome::default();
        let me = self.me();
        if let Some(clip) = kind.animation_id {
            out.replies.push(animation(me, clip, false));
        }
        if let Some(effect) = kind.effect_id {
            out.replies.push(composite_effect(me, effect, position));
        }
        if let Some(area) = &kind.area {
            let targets = self.area_targets(
                position,
                area.radius as f32,
                area.max_targets as usize,
                None,
            );
            if let Some(multiplier) = kind.damage_by_tier.as_ref().and_then(|t| t.get(tier)) {
                let damage = (base as f32 * *multiplier as f32).round() as u32;
                for &guid in &targets {
                    if let Some(at) = self.enemy(guid).map(|(_, s)| s.position) {
                        if let Some(effect) = kind.hit_effect_id && !self.shielded(guid) {
                            out.replies.push(composite_effect(guid, effect, at));
                        }
                        merge_skill_outcome(
                            &mut out,
                            self.strike_damage(guid, at, f32::MAX, damage, now_ms, false)?,
                        );
                    }
                }
            }
            if let Some(burn) = &kind.burn {
                self.apply_dot(
                    &targets,
                    slot.definition_id,
                    (base as f32 * burn.multiplier as f32).round() as u32,
                    u64::from(burn.duration_ms),
                    u64::from(burn.interval_ms),
                    now_ms,
                );
                // Global.Text 419615: Flame Wave lowers run speed while burning.
                // A despawned victim must not fall through to the caster.
                if kind_id == "flame_wave" {
                    for &guid in &targets {
                        if self.enemy(guid).is_some() {
                            self.apply_status(guid, "slow", burn.duration_ms, now_ms, &mut out);
                        }
                    }
                }
            }
            if let Some(stun_ms) = kind.stun_ms {
                self.apply_stun(&targets, u64::from(stun_ms), now_ms, &mut out);
            }
        }
        if let Some(duration) = kind.duration_ms && (kind.invulnerable || kind.speed_pct.is_some()) {
            let tag = slot.definition_id;
            self.apply_caster_buff(tag, SkillBuff {
                until_ms: now_ms.saturating_add(u64::from(duration)),
                damage: 1.0,
                taken: if kind.invulnerable { 0.0 } else { 1.0 },
                speed: 1.0 + kind.speed_pct.unwrap_or(0) as f32 / 100.0,
                crit: 0,
                crit_damage: 0.0,
            });
            out.replies.push(crate::abilities::build_effect_tag(
                tag, u64::from(duration), slot.icon_id, slot.name_id,
            ));
            if let Some(effect) = kind.loop_effect_id
                && !self.skills.power_up_loops.iter().any(|&(main, _)| main == tag)
            {
                out.replies.push(wire::attach(me, tag, effect, me));
                // Each attachment needs a distinct key. Definitions are positive;
                // the opposite signed key keeps the foot loop off the HUD tag.
                let feet = kind.foot_loop_effect_id.map(|effect| {
                    out.replies.push(wire::attach(me, -tag, effect, me));
                    -tag
                });
                self.skills.power_up_loops.push((tag, feet));
            }
        }
        Ok(Some(out))
    }

    /// A refresh replaces the buff, not its visual. No separate visual clock.
    pub(super) fn settle_power_up_loops(&mut self, now_ms: u64, replies: &mut Vec<Vec<u8>>) {
        let me = self.me();
        let buffs = &mut self.skills.caster_buffs;
        self.skills.power_up_loops.retain(|(tag, feet)| {
            if buffs.get(tag).is_some_and(|buff| now_ms < buff.until_ms) {
                return true;
            }
            buffs.remove(tag);
            replies.push(wire::detach(me, *tag));
            if let Some(foot_tag) = feet {
                replies.push(wire::detach(me, *foot_tag));
            }
            replies.push(wire::tag_remove(*tag));
            false
        });
    }
}
