//! Global.Text 408932..408936, 408965..408983 and 408985/408999. The PC
//! composite definitions supply the loops; the cast timings and power scale are (R).
use super::*;

pub(super) const TORNADO: i32 = 63811;
pub(super) const FAIRY_FIRE: i32 = 63812;
pub(super) const BEAR: i32 = 63813;
const SECONDS: u32 = 6;
pub(super) const FIRE_MS: u64 = SECONDS as u64 * 1000;

#[derive(Clone, Copy)]
struct Healing {
    start: u64,
    total: u32,
    paid: u32,
}

#[derive(Clone, Copy)]
struct Rage {
    until: u64,
    tier: u8,
    damage: u32,
    own_bear: bool,
}

#[derive(Clone, Default)]
pub(super) struct Effects {
    healing: Option<Healing>,
    rage: Option<Rage>,
    // The client definitions loop indefinitely without 35/42, including on job changes.
    loops: Vec<(u64, i32, u64)>,
}

pub(super) fn radial(caster: &Caster) -> bool {
    let chance = [0.10, 0.15, 0.20, 0.25, 0.30][usize::from(caster.tier.clamp(1, 5) - 1)];
    roll(caster, TORNADO, 0) < chance
}

fn portion(total: u32, seconds: u32) -> u32 {
    (u64::from(total) * u64::from(seconds) / u64::from(SECONDS)) as u32
}

impl EncounterEngine {
    pub(in crate::encounter) fn track_bear_owner(&mut self, position: [f32; 3]) {
        if self.skills.kit.bear.is_some() {
            self.skills.kit.position = Some(position);
        }
    }

    fn druid_loop(&mut self, actor: u64, tag: i32, fx: i32, until: u64, out: &mut EncounterOutcome) {
        if fx <= 0 { return; }
        let loops = &mut self.skills.kit.druid.loops;
        if let Some(i) = loops.iter().position(|&(g, t, _)| g == actor && t == tag) {
            loops.swap_remove(i);
            out.replies.push(wire::detach(actor, tag));
        }
        loops.push((actor, tag, until));
        out.replies.push(wire::attach(actor, tag, fx, self.me()));
    }

    pub(super) fn druid_cast_fx(&mut self, strike: &Strike, caster_fx: i32, caster: &Caster, out: &mut EncounterOutcome) {
        let fire = strike.ability_id == FAIRY_FIRE;
        if fire {
            self.druid_loop(caster.guid, FAIRY_FIRE, caster_fx, caster.now_ms.saturating_add(1000), out);
        }
        let until = caster.now_ms.saturating_add(if fire { FIRE_MS } else { 1500 });
        // Different casters can have independent loops on the same foe.
        let tag = strike.ability_id.wrapping_add((caster.guid as i32).wrapping_mul(4));
        let all = fire || radial(caster);
        for &(target, _) in &strike.hits {
            if !self.shielded(target) && (all || Some(target) == strike.primary) {
                self.druid_loop(target, tag, strike.effect, until, out);
            }
        }
    }

    pub(super) fn start_fairy_heal(&mut self, total: u32, tier: u8, now: u64, out: &mut EncounterOutcome) {
        self.skills.kit.druid.healing = Some(Healing { start: now, total, paid: 0 });
        // PC ActorCompositeEffectDefinitions: 15694..15698, orange heal, distinct from hurt.
        self.druid_loop(self.me(), -FAIRY_FIRE, 15693 + i32::from(tier), now.saturating_add(FIRE_MS), out);
        out.changed = true;
    }

    pub(super) fn grant_rage(&mut self, ability: &Ability, tier: u8, now: u64, own_bear: bool, out: &mut EncounterOutcome) {
        let Some(summon) = ability.summon.as_ref().filter(|_| (4..=5).contains(&tier)) else { return };
        // (R) Nearby allies receive the blessing for this summon duration, without stacking.
        // Its extra hit is one bear swipe; Improved also returns half a swipe as health.
        self.skills.kit.druid.rage = Some(Rage {
            tier, own_bear, until: now.saturating_add(u64::from(summon.ms)),
            damage: summon.damage[usize::from(tier - 1)],
        });
        out.changed = true;
    }

    /// One roll per attack, not per claw, AoE victim, helper or periodic tick.
    pub(super) fn try_rage(&mut self, target: u64, now: u64, out: &mut EncounterOutcome) -> io::Result<()> {
        let Some(rage) = self.skills.kit.druid.rage else { return Ok(()) };
        if now >= rage.until || (rage.own_bear && self.bear_tier(now).is_none()) {
            self.skills.kit.druid.rage = None;
            return Ok(());
        }
        let improved = rage.tier == 5;
        let chance = if improved { 0.20 } else { 0.15 };
        if self.kit_roll() < chance {
            self.kit_hit(target, (rage.damage, 0), 0, now, out)?;
            if improved {
                self.kit_heal_self(rage.damage / 2, now, out);
            }
        }
        Ok(())
    }

    pub(super) fn tick_druid(&mut self, now: u64, out: &mut EncounterOutcome) {
        let effects = &mut self.skills.kit.druid;
        effects.loops.retain(|&(actor, tag, until)| {
            if now < until { return true; }
            out.replies.push(wire::detach(actor, tag));
            false
        });
        if let Some(heal) = &mut effects.healing {
            let elapsed = (now.saturating_sub(heal.start).min(FIRE_MS) / 1000) as u32;
            let due = portion(heal.total, elapsed);
            let amount = due.saturating_sub(heal.paid);
            heal.paid = due;
            if elapsed == SECONDS { effects.healing = None; }
            if amount > 0 && self.state.player_health < self.max_health {
                self.kit_heal_self(amount, now, out);
            }
        }
    }

    pub(in crate::encounter) fn end_druid_effects(&mut self, replies: &mut Vec<Vec<u8>>) {
        self.dismiss_bear(replies);
        let effects = std::mem::take(&mut self.skills.kit.druid);
        for (actor, tag, _) in effects.loops {
            replies.push(wire::detach(actor, tag));
        }
    }
}

impl skills::SkillDot {
    /// The kit's Fairy Fire damage is the six-second total. Split exactly even on delayed ticks.
    pub(in crate::encounter) fn tick_amount(&self, id: i32) -> u32 {
        if id != FAIRY_FIRE { return self.damage; }
        let left = (self.until_ms.saturating_sub(self.next_ms) / 1000).min(5) as u32;
        portion(self.damage, SECONDS - left) - portion(self.damage, SECONDS - left - 1)
    }
}
