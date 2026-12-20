//! Fanbyte FR_Place_Grexan_s_Camp_7403b385: Buttercup's rescued pet fights and can
//! die. It is not a goal actor. Its movement and health belong to its rescuer;
//! only damage to the actual arena enemies is shared.
use super::*;

pub(crate) const CAMP: u32 = 14_050;
const TRAINED_SPIDER: i32 = 1_405_001;

/// (R) A pet caught inside a blow that landed on its owner also takes damage.
/// Keep the last advertised position in the arena, not the owner's position at
/// the next gameplay tick. Never synthesize another swing or redirect aggro.
#[derive(Clone)]
pub(in crate::encounter) struct Exposure {
    pub(in crate::encounter) owner: u64,
    at: [f32; 3],
    damage: u32,
}

impl Exposure {
    pub(in crate::encounter) fn hit(
        &mut self, centre: [f32; 3], attack: &brain::Attack, damage: u32, ground: &Ground,
    ) {
        let reach = match attack.kind {
            brain::AttackKind::Melee => attack.reach,
            brain::AttackKind::Burst | brain::AttackKind::Lob => attack.radius,
        };
        if distance(centre, self.at) <= reach && arena_ai::clear_segment(ground, centre, self.at) {
            self.damage = self.damage.saturating_add(damage);
        }
    }
}

#[derive(Clone)]
pub(crate) struct Spider {
    guid: u64,
    owner: u64,
    health: u32,
    max_health: u32,
    damage: u32,
    reach: f32,
    animation: i32,
    effect: i32,
    interval: u64,
    due: u64,
}

impl Spider {
    pub(crate) fn alive(&self) -> bool {
        self.health > 0
    }
}

impl EncounterEngine {
    /// (R) Use the fight's own Trained Spider body class, resolved health, damage
    /// and bite profile. No pet stats or exact cooldown survive for this quest.
    pub(crate) fn rescue_spider(
        &mut self, owner: u64, guid: u64, at: [f32; 3], replies: &mut Vec<Vec<u8>>,
    ) -> Option<Spider> {
        let run = self.fight_run()?;
        if run.definition().id != CAMP || run.outcome().is_some() || self.in_rehearsal() {
            return None;
        }
        let actor = self.dungeon()?.enemies.iter().find(|a| a.definition_id == TRAINED_SPIDER)?;
        let bite = self.behaviour(actor.guid)?.program().attack("bite")?;
        let spider = Spider {
            guid, owner, health: actor.max_health, max_health: actor.max_health,
            damage: (actor.damage as f32 * bite.hit).round() as u32,
            reach: bite.reach, animation: bite.animation, effect: bite.effect,
            interval: bite.interval_ms, due: 0,
        };
        self.dismiss_spider(owner);
        self.arena.rescued.push(Exposure { owner, at, damage: 0 });
        replies.extend(enemy_health(guid, spider.health, spider.max_health));
        Some(spider)
    }

    pub(crate) fn dismiss_spider(&mut self, owner: u64) {
        self.arena.rescued.retain(|pet| pet.owner != owner);
    }

    /// A private pet can soften one engaged enemy, never get a killing blow,
    /// spend player energy or supply a kill/defeat fact. Same nonlethal rule as
    /// a captain's tag-based assist in `bind::ally_attacks`.
    pub(crate) fn spider_step(
        &mut self, pet: &mut Spider, at: [f32; 3], now_ms: u64, out: &mut EncounterOutcome,
    ) {
        let Some(active) = self.state.active.as_ref() else { return };
        if active.encounter_id != CAMP || active.phase != EncounterPhase::Fighting
            || !pet.alive() || self.in_rehearsal() || self.arena.acting.unwrap_or_else(|| self.solo_guid()) != pet.owner
        {
            return;
        }
        if let Some(contact) = self.arena.rescued.iter_mut().find(|p| p.owner == pet.owner) {
            contact.at = at;
            if contact.damage != 0 {
                pet.health = pet.health.saturating_sub(std::mem::take(&mut contact.damage));
                out.replies.extend(enemy_health(pet.guid, pet.health, pet.max_health));
                if !pet.alive() {
                    self.dismiss_spider(pet.owner);
                    return;
                }
            }
        } else if self.state.player_health > 0 {
            // Shared arenas omit a knocked-out member from their target list.
            self.arena.rescued.push(Exposure { owner: pet.owner, at, damage: 0 });
        }
        if now_ms < pet.due || self.state.player_health == 0 { return; }
        let Some(run) = self.fight_run().filter(|r| r.outcome().is_none()) else { return };
        let nearest = active.enemies.iter().enumerate().filter_map(|(i, target)| {
            if target.dormant || target.health <= 1 { return None; }
            let gap = distance(at, target.position);
            (gap <= pet.reach && self.arena.brains.get(&target.guid).is_some_and(brain::Memory::is_engaged)
                && run.life(target.guid) == Some(Life::Alive) && !self.shielded(target.guid)
                && arena_ai::clear_segment(&self.ground(), at, target.position)).then_some((i, gap))
        }).min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, _)) = nearest else { return };
        let target = &active.enemies[i];
        let guid = target.guid;
        let Some((actor, _)) = self.enemy(guid) else { return };
        let max = actor.max_health;
        let damage = self.protected_damage(guid, pet.damage).min(target.health - 1);
        if damage == 0 { return; }
        let left = target.health - damage;
        if let Some(dir) = arena_ai::facing(at, target.position) {
            out.replies.push(movement(pet.guid, at, dir));
        }
        out.replies.push(animation(pet.guid, pet.animation, false));
        out.replies.extend(wire::player_hit(&wire::PlayerHit {
            attacker: pet.guid, target: guid, dealt: damage, health: left, max_health: max,
            effect: Some(pet.effect), ..Default::default()
        }));
        pet.due = now_ms.saturating_add(pet.interval);
        if let Some(active) = &mut self.state.active {
            active.enemies[i].health = left;
        }
        out.changed = true;
        self.enemy_hit_taken(guid, damage, left, max, now_ms, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grexan_pet_bites_only_engaged_enemies_and_never_earns_kills() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let mut engine = EncounterEngine::load(&dir, None).unwrap();
        engine.load_behaviours(&dir.join("behaviours.json")).unwrap();
        engine.set_player_job(43, 20);
        let home = CharacterState {
            guid: 7, zone_id: 0, position: [0.; 3], rotation: [0., 0., 1.],
        };
        engine.set_player_guid(home.guid);
        engine.begin(CAMP, home, 43).unwrap();
        engine.on_zone_ready(43, 1_000).unwrap();
        let target = engine.state.active.as_ref().unwrap().enemies.iter()
            .find(|s| !s.dormant && s.health > 1 && engine.enemy(s.guid).unwrap().0.definition_id == TRAINED_SPIDER)
            .unwrap();
        let (at, guid, hp) = (target.position, target.guid, target.health);
        let mut pet = engine.rescue_spider(7, 9_600_000_031, at, &mut Vec::new()).unwrap();
        let mut out = EncounterOutcome::default();
        engine.spider_step(&mut pet, at, 1_001, &mut out);
        assert_eq!(engine.enemy(guid).unwrap().1.health, hp, "no unprovoked attack");
        engine.arena.brains.get_mut(&guid).unwrap().engaged(1_002);
        engine.spider_step(&mut pet, at, 1_002, &mut out);
        let after = engine.enemy(guid).unwrap().1.health;
        assert!(after < hp);
        engine.spider_step(&mut pet, at, 1_003, &mut out);
        assert_eq!(engine.enemy(guid).unwrap().1.health, after, "respect bite cooldown");
        engine.state.active.as_mut().unwrap().enemies.iter_mut()
            .find(|s| s.guid == guid).unwrap().health = 2;
        let due = pet.due;
        engine.spider_step(&mut pet, at, due, &mut out);
        assert_eq!(engine.enemy(guid).unwrap().1.health, 1);

        let ground = engine.ground();
        let bite = brain::Attack::melee(2.5, 2300);
        let mut distant = at;
        distant[0] += 10.;
        engine.arena.rescued[0].hit(distant, &bite, pet.max_health, &ground);
        engine.spider_step(&mut pet, at, due + 1, &mut out);
        assert_eq!(pet.health, pet.max_health);
        engine.arena.rescued[0].hit(at, &bite, pet.max_health, &ground);
        engine.spider_step(&mut pet, at, due + 2, &mut out);
        assert!(!pet.alive());
        assert!(out.kills.is_empty() && out.defeated.is_empty() && out.rewards.is_empty());
        assert_eq!(engine.fight_run().unwrap().life(guid), Some(Life::Alive));
    }
}
