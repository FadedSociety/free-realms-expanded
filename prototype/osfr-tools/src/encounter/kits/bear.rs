//! Bear Companion (Global.Text 408905, 408907, 408974–83). The actor belongs to the
//! caster, not the field's enemy roster or the player's adopted pets. Its attacks
//! go through the owner's normal hit, threat, kill and reward path.
use super::*;

const BEAR: u64 = 0x4245_4152_0000_0000;
// (R) The helper leash, a bear's melee reach (hewey_swipe), and a following pace.
const LEASH: f32 = 15.;
const REACH: f32 = 2.5;
const SPEED: f32 = 9.;

#[derive(Clone)]
pub(in crate::encounter) struct Bear {
    guid: u64,
    shared: bool,
    position: [f32; 3],
    moving: bool,
    last_move: u64,
    health: u32,
    max_health: u32,
    tier: u8,
    ability: i32,
    damage: u32,
    every_ms: u64,
    next: u64,
    until: u64,
}

fn step(ground: &Ground, from: [f32; 3], mut to: [f32; 3]) -> Option<[f32; 3]> {
    if ground.has_floor_data() {
        to = ground.grounded_position(to, Some(from))?;
    }
    arena_ai::clear_segment(ground, from, to).then_some(to)
}

fn beside(ground: &Ground, owner: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = owner;
    step(ground, owner, [x + 1.5, y, z]).unwrap_or(owner)
}

impl Bear {
    /// (R) Run until in reach. If separated by a wall or a long jump, regroup
    /// at the caster instead of walking through scenery or attacking across it.
    fn approach(
        &mut self,
        ground: &Ground,
        owner: [f32; 3],
        goal: [f32; 3],
        reach: f32,
        now_ms: u64,
        replies: &mut Vec<Vec<u8>>,
    ) -> bool {
        let elapsed = now_ms.saturating_sub(self.last_move).min(1000);
        self.last_move = now_ms;
        let gap = distance(self.position, goal);
        let mut remaining = gap;
        if gap > reach {
            let fraction = (gap - reach + 0.1).min(SPEED * elapsed as f32 / 1000.) / gap;
            let raw = std::array::from_fn(|i| self.position[i] + (goal[i] - self.position[i]) * fraction);
            let heading = arena_ai::facing(self.position, goal).unwrap_or([0.; 3]);
            self.position = if distance(self.position, owner) > LEASH * 2. {
                beside(ground, owner)
            } else if let Some(next) = step(ground, self.position, raw) {
                next
            } else {
                beside(ground, owner)
            };
            remaining = distance(self.position, goal);
            replies.push(movement(self.guid, self.position, heading));
        }
        let moving = remaining > reach;
        if moving != self.moving {
            replies.push(animation(self.guid, if moving { 3 } else { 1 }, true));
            self.moving = moving;
        }
        !moving
    }
}

impl EncounterEngine {
    /// Bear packets are personal, including movement and animation: a shared
    /// field's NPC interest list deliberately contains no temporary helpers.
    pub fn is_bear_guid(guid: u64) -> bool {
        guid & 0xffff_ffff_0000_0000 == BEAR
    }

    pub(in crate::encounter) fn bear_tier(&self, now_ms: u64) -> Option<u8> {
        self.skills.kit.bear.as_ref().filter(|b| now_ms < b.until).map(|b| b.tier)
    }

    pub(in crate::encounter) fn dismiss_bear(&mut self, replies: &mut Vec<Vec<u8>>) {
        if let Some(bear) = self.skills.kit.bear.take() {
            replies.push(remove(bear.guid));
        }
    }

    pub(in crate::encounter) fn summon_bear(
        &mut self,
        caster: &Caster,
        ability: i32,
        ms: u32,
        damage: u32,
        every_ms: u32,
        out: &mut EncounterOutcome,
    ) {
        self.dismiss_bear(&mut out.replies);
        // A fresh id keeps a retiring actor's 35/3 from removing its replacement.
        let guid = BEAR | ((caster.guid ^ caster.now_ms) & 0xffff_ffff);
        let position = beside(&self.ground(), caster.position);
        // (R) Half the caster's HP, rising to three quarters with the first upgrade.
        let quarters = if caster.tier >= 2 { 3 } else { 2 };
        let health = (self.max_health * quarters / 4).max(1);
        let actor = Actor {
            guid, name_id: 408905, model_id: 1566, // bear_m_druid.adr, Pets.json 1566
            tint_alias: "brown".into(),
            ..Default::default()
        };
        out.replies.push(spawn_actor(&self.content.template, &actor, position, 1, Some(0.), 0,
            wire::SpawnMotion { stand: 1, speed: SPEED }));
        out.replies.extend(enemy_health(guid, health, health));
        let every_ms = u64::from(every_ms);
        self.skills.kit.bear = Some(Bear {
            guid, shared: self.shared_sender.is_some(), position, moving: false,
            last_move: caster.now_ms, health, max_health: health, tier: caster.tier,
            ability, damage, every_ms, next: caster.now_ms.saturating_add(every_ms),
            until: caster.now_ms.saturating_add(u64::from(ms)),
        });
    }

    /// (R) A foe striking the owner in paw range also hits the bear. The first
    /// upgrade absorbs a quarter of that damage, without reducing the owner's hit.
    pub(in crate::encounter) fn bear_struck(
        &mut self,
        attacker: u64,
        damage: u32,
        now_ms: u64,
        out: &mut EncounterOutcome,
    ) {
        let Some(bear) = &self.skills.kit.bear else { return };
        if now_ms >= bear.until || damage == 0 { return; }
        let Some((_, enemy)) = self.enemy(attacker) else { return };
        if distance(enemy.position, bear.position) > REACH + self.target_radius(attacker)
            || !self.field_sight(enemy.position, bear.position)
            || !self.target_visible(enemy.position, bear.position)
        {
            return;
        }
        let Some(bear) = &mut self.skills.kit.bear else { return };
        let damage = if bear.tier >= 2 { damage - damage / 4 } else { damage };
        bear.health = bear.health.saturating_sub(damage);
        let knockout = bear.health == 0;
        out.replies.push(wire::enemy_hit(&wire::EnemyHit {
            attacker, target: bear.guid, damage, target_max: bear.max_health,
            target_current: bear.health, effect: self.wire_state.data.hit_effects.pick(false, knockout),
            special: false, knockout,
        }));
        out.replies.push(enemy_hp(bear.guid, bear.health, bear.max_health));
        if knockout {
            out.replies.push(self.wire_state.data.death(bear.guid, 0));
            self.skills.kit.bear = None;
        }
    }

    fn bear_target(&self, owner: [f32; 3], from: [f32; 3]) -> Option<(u64, [f32; 3])> {
        // Filter in place: a field can have hundreds of actors and the bear only
        // needs the nearest visible, vulnerable one. Don't scan the detached roster.
        let local = match (&self.state.active, self.shared_sender) {
            (_, Some(_)) => &[][..],
            (Some(active), _) => &active.enemies[..],
            (None, _) => &self.state.world_enemies[..],
        };
        let field = if self.active() { &[][..] } else { &self.field_sim.enemies[..] };
        let enemies = local.iter().filter(|s| self.enemy(s.guid).is_some()).chain(
            field.iter().filter(|f| f.present && !f.is_starter() && f.motion != FieldMotion::Returning)
                .map(|f| &f.state),
        );
        enemies.filter(|s| {
            s.health > 0 && !s.dormant && distance(owner, s.position) <= LEASH
                && !self.shielded(s.guid)
                && self.target_visible(owner, s.position) && self.field_sight(owner, s.position)
                && self.target_visible(from, s.position) && self.field_sight(from, s.position)
        }).min_by(|a, b| {
            let focus = self.skills.kit.focus;
            (Some(a.guid) != focus).cmp(&(Some(b.guid) != focus))
                .then_with(|| distance(from, a.position).total_cmp(&distance(from, b.position)))
                .then_with(|| a.guid.cmp(&b.guid))
        }).map(|s| (s.guid, s.position))
    }

    pub(in crate::encounter) fn tick_bear(
        &mut self,
        position: [f32; 3],
        now_ms: u64,
        out: &mut EncounterOutcome,
    ) -> io::Result<()> {
        let Some(bear) = &self.skills.kit.bear else { return Ok(()) };
        if now_ms >= bear.until || self.state.player_health == 0
            || self.state.active.as_ref().is_some_and(|a| a.phase != EncounterPhase::Fighting)
        {
            self.dismiss_bear(&mut out.replies);
            return Ok(());
        }
        // The personal and shared field ticks both visit this engine. Only the
        // tick holding the summon's enemy roster can move it or spend its swing.
        if bear.shared != self.shared_sender.is_some() || now_ms <= bear.last_move {
            return Ok(());
        }
        let target = self.bear_target(position, bear.position);
        let (goal, reach) = target.map_or((position, 1.8), |(guid, at)| {
            (at, REACH + self.target_radius(guid))
        });
        let ground = self.ground();
        let Some(bear) = &mut self.skills.kit.bear else { return Ok(()) };
        if !bear.approach(&ground, position, goal, reach, now_ms, &mut out.replies) || now_ms < bear.next {
            return Ok(());
        }
        let Some((guid, at)) = target else { return Ok(()) };
        // Never bank attacks while chasing or when an enemy leaves reach.
        bear.next = now_ms.saturating_add(bear.every_ms);
        if let Some(face) = arena_ai::facing(bear.position, at) {
            out.replies.push(movement(bear.guid, bear.position, face));
        }
        out.replies.push(animation(bear.guid, 1001, false)); // bear_m_druid com_h2h_attack_01
        out.replies.push(composite_effect(guid, 5022, at)); // (R) PFX_Slashes_Three_Blue
        let damage = bear.damage; // includes the second upgrade's attack increase
        self.kit_state.cast = Some(Cast { ability: bear.ability, effect: None });
        let result = self.periodic_hit(guid, damage, now_ms, out);
        self.kit_state.cast = None;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::shared::tests::{TEST_ENEMY, engine};

    #[test]
    fn first_upgrade_increases_health_and_resists_swings_until_knockout() {
        let (dir, mut e) = engine();
        e.load_kits(&Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content")).unwrap();
        fs::remove_dir_all(dir).unwrap();
        let [base, upgrade] = [1, 5].map(|level| {
            let mut druid = e.clone();
            druid.set_player_job(13, level);
            druid.cast_slot(3, 0, [0.; 3], 13, 1000).unwrap();
            let bear = druid.skills.kit.bear.as_ref().unwrap();
            let (guid, max) = (bear.guid, bear.max_health);
            let mut out = EncounterOutcome::default();
            druid.react_to_hit(TEST_ENEMY, 40, [0.; 3], 1100, &mut out).unwrap();
            let current = druid.skills.kit.bear.as_ref().unwrap().health;
            assert!(out.replies.contains(&enemy_hp(guid, current, max)));
            // Repeated nonlethal hits on the owner can defeat the companion.
            druid.bear_struck(TEST_ENEMY, max, 1200, &mut out);
            druid.bear_struck(TEST_ENEMY, max, 1300, &mut out);
            assert!(out.replies.contains(&enemy_hp(guid, 0, max)));
            assert!(out.replies.contains(&druid.wire_data().death(guid, 0)));
            assert_eq!(druid.bear_tier(1300), None);
            (max * 100 / druid.player_health().1, max - current)
        });
        assert!(upgrade.0 > base.0, "larger share of the owner's health");
        assert!(upgrade.1 > 0 && upgrade.1 < base.1);
    }
}
