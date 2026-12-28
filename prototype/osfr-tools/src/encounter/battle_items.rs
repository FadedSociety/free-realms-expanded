//! L088 (Sanctuary port P4c): battle items, the orbs and spheres thrown from the item bar. Adapted
//! from Sanctuary's item-ability attack (BubbaJoeX fork of Open-Source-Free-Realms/Sanctuary,
//! `src/Sanctuary.Gateway/Helpers/Abilities/ItemAbility.cs` `FindMobs`/`AttackMobs`,
//! AGPL-3.0); the numbers are the wiki's, in `consumables.json`. An orb lands on the clicked
//! enemy, or on the nearest one in reach when none is clicked; a clicked enemy out of reach is no
//! target, like a job ability's. A sphere's blast also takes every enemy within its radius of that one.
use super::skills::{Hold, merge_skill_outcome};
use super::*;

/// (R) How far a battle item is thrown: the Wizard's reach.
pub const BATTLE_ITEM_REACH: f32 = 20.0;
/// (R) The most enemies one blast takes, as the Flame Wave power-up's.
const MAX_BLAST_TARGETS: usize = 16;
/// L091 (R): how long a knocked-back enemy stays down before it walks back (the fork's knockback hold).
const KNOCKBACK_MS: u64 = 2_000;
// (R) Close group exposure in 0Xb2hC8365Y 388–428; the Scare Orb's short flee.
const SPRAY_RADIUS: f32 = 4.5;
const SPRAY_FLEE_MS: u64 = 4_000;

// r3jxLZdlBWI 44–48 s: green Greenwood archer and one Patrolman bark; gone by 50 s.
// (R) Six seconds, the Wild Bixie Bomb's 10 m radius and a short walk along the caster's facing.
const DECOY_MS: u64 = 6_000;
const DECOY_RADIUS: f32 = 10.;
const DECOY_GUID_BASE: u64 = 0x4445_434f_0000_0000; // DECO + serial within the instance

#[derive(Clone, Copy)]
pub(crate) struct ThugawugDecoy {
    pub(super) guid: u64,
    pub(super) owner: u64,
    pub(super) expires_ms: u64,
    pub(super) position: [f32; 3],
    pub(super) facing: [f32; 3],
    pub(super) walk_left: f32,
}

impl ThugawugDecoy {
    pub(super) fn spawn(&self) -> io::Result<Vec<u8>> {
        let [x, y, z] = self.position;
        let spawn = crate::startup_world::NpcSpawn {
            actor_id: self.guid,
            name_string_id: 442_078,
            model_id: 214, // chugawug_m_greenwood_archer_01.adr (R: visual match)
            tint_alias: "green".into(),
            position: [x, y, z, 1.],
            rotation: [self.facing[0], 0., self.facing[2], 0.],
            animation_id: if self.walk_left > 0. { 2 } else { 1 },
            walk_animation_id: 2,
            stand_animation_id: 1,
            speed: field::WANDER_SPEED,
            is_interactable: 0,
            interact_range: 0,
            ..crate::world::content_spawn_template()
        };
        crate::world::unframe_tunnel(&crate::startup_world::build_add_npc(&spawn))
    }

    pub(super) fn draws(&self, f: &FieldEnemy, leash: f32, ground: &Ground) -> bool {
        distance(self.position, f.state.position) <= DECOY_RADIUS
            && horizontal_distance(self.position, f.actor.position) <= leash
            && arena_ai::clear_segment(ground, f.state.position, self.position)
    }
}

impl FieldEnemy {
    /// (R) Wild Ninja Varnish (442484) prevents fresh Southern Wilds ninja aggro.
    /// It doesn't interrupt a chase or erase a hit, even a zero-damage hit.
    pub(super) fn can_notice(&self, player: u64, ninja_concealed: bool) -> bool {
        !ninja_concealed
            || !matches!(self.actor.definition_id, 944_721..=944_724)
            || (self.motion == FieldMotion::Chasing && self.target == Some(player))
            || self.threat.holds(player)
    }

    pub(super) fn can_chase_decoy(&self) -> bool {
        self.actor.definition_id == 944_715 && self.present && self.attacks && !self.is_starter()
            && !self.state.dormant && self.state.health > 0 && self.motion != FieldMotion::Returning
    }
}

impl FieldSim {
    pub(super) fn retain_decoys(&mut self, mut keep: impl FnMut(&ThugawugDecoy) -> bool) {
        self.decoys.retain(|d| {
            if keep(d) {
                return true;
            }
            for f in &mut self.enemies {
                if f.target == Some(d.guid) {
                    f.target = None;
                }
            }
            false
        });
    }
}

impl EncounterEngine {
    /// Session-clock expiry from the wearer's timed effects; zero clears it.
    pub(crate) fn set_ninja_concealment(&mut self, until_ms: u64) {
        self.ninja_concealment_until = until_ms;
    }

    /// Stage an actor and its closest speaker against the same interest-limited field
    /// used for strikes. Checks and refusals neither allocate a GUID nor publish a lure.
    pub(crate) fn prepare_thugawug_decoy(
        &self,
        who: &CharacterState,
        field: Option<&SharedFieldState>,
        now_ms: u64,
    ) -> Option<(ThugawugDecoy, u64)> {
        if self.active() || self.state.player_health == 0 || who.zone_id != self.world().zone_id
            || who.validate().is_err()
        {
            return None;
        }
        let sim = field.map_or(&self.field_sim, |s| &s.field_sim);
        if sim.decoys.iter().any(|d| d.owner == who.guid && now_ms < d.expires_ms) {
            return None;
        }
        let ground = self.ground();
        let (x, z) = who.rotation[0].atan2(who.rotation[2]).sin_cos();
        let [px, py, pz] = who.position;
        let position = ground.field_position([px + x, py, pz + z])?;
        if !arena_ai::clear_segment(&ground, who.position, position) {
            return None;
        }
        let decoy = ThugawugDecoy {
            guid: DECOY_GUID_BASE | u64::from(sim.decoy_serial.wrapping_add(1)),
            owner: who.guid,
            expires_ms: now_ms.checked_add(DECOY_MS)?,
            position,
            facing: [x, 0., z],
            walk_left: 1.5,
        };
        let speaker = sim.enemies.iter()
            .filter(|f| f.can_chase_decoy())
            .filter(|f| {
                f.leash_radius.or_else(|| self.behaviour_of.get(&f.actor.guid).map(|b| b.leash))
                    .is_some_and(|leash| decoy.draws(f, leash, &ground))
                    && !sim.brains.get(&f.actor.guid).is_some_and(|m| m.yielded)
            })
            .min_by(|a, b| distance(a.state.position, position)
                .total_cmp(&distance(b.state.position, position)))?;
        Some((decoy, speaker.actor.guid))
    }

    pub(crate) fn place_thugawug_decoy(
        &mut self,
        field: Option<&mut SharedFieldState>,
        (decoy, speaker): (ThugawugDecoy, u64),
        replies: &mut Vec<Vec<u8>>,
    ) -> io::Result<()> {
        let sim = if let Some(field) = field {
            // Shared AddNpc and removal come only from the per-viewer NPC diff.
            &mut field.field_sim
        } else {
            replies.push(decoy.spawn()?);
            &mut self.field_sim
        };
        sim.decoy_serial = sim.decoy_serial.wrapping_add(1);
        sim.decoys.push(decoy);
        replies.push(crate::chat::string_say(speaker, 5_100_908));
        Ok(())
    }

    /// The enemy a battle item thrown from `position` lands on, if any.
    pub fn battle_item_target(&self, position: [f32; 3], aimed: Option<u64>) -> Option<u64> {
        let Some(guid) = aimed else {
            return self.nearest_battle_item_target(position, BATTLE_ITEM_REACH);
        };
        // A stale click (including one outside the sender's interest) is not an untargeted
        // throw. Never spend the item against a different enemy.
        let (_, enemy) = self.enemy(guid)?;
        (enemy.health > 0
            && !enemy.dormant
            && distance(position, enemy.position) <= BATTLE_ITEM_REACH
            && !self.battle_item_evading(guid)
            && self.target_visible(position, enemy.position))
            .then_some(guid)
    }

    pub(crate) fn nearest_battle_item_target(&self, position: [f32; 3], radius: f32) -> Option<u64> {
        self.area_targets(position, radius, usize::MAX, None)
            .into_iter()
            .find(|&guid| !self.battle_item_evading(guid))
    }

    // strike_damage ignores returning enemies even on a private field.
    fn battle_item_evading(&self, guid: u64) -> bool {
        self.shared_sender.is_none()
            && self
                .field_sim
                .enemies
                .iter()
                .any(|f| f.actor.guid == guid && f.motion == FieldMotion::Returning)
    }

    fn nearby_wild_bixie(&self, f: &FieldEnemy, position: [f32; 3], radius: f32) -> bool {
        matches!(f.actor.definition_id, 944_711..=944_714)
            && f.present
            && f.state.health > 0
            && !f.state.dormant
            && !f.is_starter()
            && f.motion != FieldMotion::Returning
            && distance(position, f.state.position) <= radius
            && !self.shielded(f.actor.guid)
    }

    /// Check before spending. The bomb requires an eligible nearby bixie, not just any enemy
    /// in throwing range. An explicit aim must qualify too, but never moves the blast centre.
    pub(crate) fn strike_target(
        &self,
        strike: &crate::item_bar::Strike,
        position: [f32; 3],
        aimed: Option<u64>,
    ) -> Option<u64> {
        if strike.bixie_flee_ms == 0 {
            return self.battle_item_target(position, aimed);
        }
        if self.active() || self.state.player_health == 0 {
            return None;
        }
        self.field_sim.enemies.iter().find(|f| {
            aimed.is_none_or(|guid| guid == f.actor.guid)
                && self.nearby_wild_bixie(f, position, strike.radius)
        }).map(|f| f.actor.guid)
    }

    /// Spray and Play credits bodies, not casts or kills. The hand plume plays even on a miss.
    pub(crate) fn spray_bixies(
        &mut self,
        position: [f32; 3],
        now_ms: u64,
    ) -> (EncounterOutcome, Vec<u32>) {
        let mut out = EncounterOutcome::default();
        let mut sprayed = Vec::new();
        if self.active() || self.state.player_health == 0 || !valid_position(position) {
            return (out, sprayed);
        }
        // 16723 emits from L_INDEXA; the similarly named cropduster effect uses two pipes.
        out.replies.push(composite_effect(self.me(), 16_723, position));
        let until = now_ms.saturating_add(SPRAY_FLEE_MS);
        for i in 0..self.field_sim.enemies.len() {
            let f = &self.field_sim.enemies[i];
            let guid = f.actor.guid;
            if !matches!(f.actor.definition_id, 944_711 | 944_712)
                || !self.nearby_wild_bixie(f, position, SPRAY_RADIUS)
                || self.skills.fleeing_from(guid, now_ms).is_some()
                || self.skills.kit.book.has(guid, "fear", now_ms)
            {
                continue;
            }
            sprayed.push(f.actor.definition_id as u32);
            self.scare_target(guid, position, until, Some(f.state.position), &mut out);
        }
        (out, sprayed)
    }

    /// Throw a battle item: its damage (the tier-1 value, scaled by the job level's tier like every
    /// hit), stun, sleep and root land on the enemy it hits and, with a radius, on every enemy within
    /// it of that one.
    pub fn use_battle_item(
        &mut self,
        strike: crate::item_bar::Strike,
        aimed: Option<u64>,
        position: [f32; 3],
        now_ms: u64,
    ) -> io::Result<EncounterOutcome> {
        let mut out = EncounterOutcome::default();
        let Some(primary) = self.strike_target(&strike, position, aimed) else {
            return Ok(out);
        };
        let targets = if strike.bixie_flee_ms > 0 {
            self.field_sim.enemies.iter()
                .filter(|f| self.nearby_wild_bixie(f, position, strike.radius))
                .map(|f| f.actor.guid)
                .collect()
        } else if strike.radius > 0.0 {
            let Some(at) = self.enemy(primary).map(|(_, s)| s.position) else {
                return Ok(out);
            };
            let mut targets = self.area_targets(at, strike.radius, MAX_BLAST_TARGETS, Some(primary));
            targets.retain(|&guid| !self.battle_item_evading(guid));
            targets
        } else {
            vec![primary]
        };
        let damage = (strike.damage as f32 * self.damage_scale).round() as u32;
        if damage > 0 {
            for &guid in &targets {
                if let Some(at) = self.enemy(guid).map(|(_, s)| s.position) {
                    merge_skill_outcome(
                        &mut out,
                        self.strike_damage(guid, at, f32::MAX, damage, now_ms, false)?,
                    );
                    if strike.bixie_flee_ms > 0 && self.enemy(guid).is_some_and(|(_, s)| s.health > 0) {
                        let until = now_ms.saturating_add(strike.bixie_flee_ms);
                        self.scare_target(guid, position, until, Some(at), &mut out);
                    }
                }
            }
        }
        if strike.stun_ms > 0 {
            self.apply_stun(&targets, strike.stun_ms, now_ms, &mut out);
        }
        if strike.sleep_ms > 0 {
            self.apply_hold(&targets, strike.sleep_ms, false, now_ms, &mut out);
        }
        if strike.root_ms > 0 {
            self.apply_hold(&targets, strike.root_ms, true, now_ms, &mut out);
        }
        if strike.knockback > 0.0 {
            self.apply_knockback(&targets, position, strike.knockback, now_ms, &mut out);
        }
        Ok(out)
    }

    /// L091: push each living target `distance` straight away from `from` (the thrower), onto the
    /// ground, facing the thrower, then hold it for `KNOCKBACK_MS` with the client's com_knock_down
    /// clip (1402). A push that would leave the terrain (a ledge, a hole) does not move it (R).
    fn apply_knockback(
        &mut self,
        targets: &[u64],
        from: [f32; 3],
        distance: f32,
        now_ms: u64,
        out: &mut EncounterOutcome,
    ) {
        let ground = self.ground();
        let until = now_ms.saturating_add(KNOCKBACK_MS);
        for &guid in targets {
            let Some(at) = self
                .enemy(guid)
                .filter(|(_, s)| s.health > 0)
                .map(|(_, s)| s.position)
            else {
                continue;
            };
            if self.shielded(guid) {
                continue;
            }
            let (dx, dz) = (at[0] - from[0], at[2] - from[2]);
            let length = dx.hypot(dz);
            let (ux, uz) = if length > 0.001 {
                (dx / length, dz / length)
            } else {
                (1.0, 0.0)
            };
            let Some(to) =
                ground.field_position([at[0] + ux * distance, at[1], at[2] + uz * distance])
            else {
                continue;
            };
            self.set_enemy_position(guid, to);
            out.replies.push(movement(guid, to, [-ux, 0.0, -uz]));
            // Keep the same stun deadline, but don't queue com_stunned in front of the
            // knock-down. These are distinct one-shot clips on the same actor.
            let deadline = self.skills.stuns.entry(guid).or_default();
            *deadline = (*deadline).max(until);
            self.arena.moving.remove(&guid);
            self.field_sim.moving.remove(&guid);
            out.replies.push(animation(guid, 1, true));
            out.replies.push(animation(guid, 1402, false)); // client com_knock_down
        }
    }

    /// L092: send every living enemy within `radius` of the player running from it for `flee_ms`;
    /// it strikes nobody meanwhile, and the client plays its emo_scare clip (3369) once (R).
    pub fn scare(
        &mut self,
        radius: f32,
        flee_ms: u64,
        position: [f32; 3],
        now_ms: u64,
    ) -> EncounterOutcome {
        let mut out = EncounterOutcome::default();
        let until = now_ms.saturating_add(flee_ms);
        for guid in self.area_targets(position, radius, MAX_BLAST_TARGETS, None) {
            if self.battle_item_evading(guid) || self.shielded(guid) {
                continue;
            }
            self.scare_target(guid, position, until, None, &mut out);
        }
        out
    }

    fn scare_target(
        &mut self,
        guid: u64,
        position: [f32; 3],
        until: u64,
        fan_at: Option<[f32; 3]>,
        out: &mut EncounterOutcome,
    ) {
        self.skills.holds.insert(
            guid,
            Hold {
                until,
                root: false,
                flee_from: Some(position),
            },
        );
        out.replies.push(animation(guid, 3369, false)); // client emo_scare
        if let Some(at) = fan_at {
            out.replies.push(composite_effect(guid, 5735, at)); // five red exclamation marks
        }
    }

    /// Where a knocked-back enemy now stands: the field's copy, or the fight's or world's.
    fn set_enemy_position(&mut self, guid: u64, to: [f32; 3]) {
        if self.state.active.is_none()
            && let Some(f) = self
                .field_sim
                .enemies
                .iter_mut()
                .find(|f| f.present && f.actor.guid == guid)
        {
            f.state.position = to;
            return;
        }
        let states = if let Some(active) = &mut self.state.active {
            &mut active.enemies
        } else {
            &mut self.state.world_enemies
        };
        if let Some(s) = states.iter_mut().find(|s| s.guid == guid) {
            s.position = to;
        }
    }

    /// L089: put each living target to sleep (stunned until its next hit) or root it (it cannot
    /// walk until a hit) for `duration_ms`. A sleeper shows the stun clip (R: no sleep clip is
    /// wired). A new hold replaces the old one (L101: a root over a sleep ends the sleep).
    fn apply_hold(
        &mut self,
        targets: &[u64],
        duration_ms: u64,
        root: bool,
        now_ms: u64,
        out: &mut EncounterOutcome,
    ) {
        let until = now_ms.saturating_add(duration_ms);
        for &guid in targets {
            if self.enemy(guid).is_some_and(|(_, s)| s.health > 0) && !self.shielded(guid) {
                self.skills.holds.insert(
                    guid,
                    Hold {
                        until,
                        root,
                        flee_from: None,
                    },
                );
                if !root {
                    self.show_stun(guid, out);
                } else if self.arena.moving.remove(&guid) | self.field_sim.moving.remove(&guid) {
                    out.replies.push(animation(guid, 1, true));
                }
            }
        }
    }
}

/// L092: `distance` straight away from `from`, level with `at` (along +x when they coincide).
pub(super) fn away_from(at: [f32; 3], from: [f32; 3], distance: f32) -> [f32; 3] {
    let (dx, dz) = (at[0] - from[0], at[2] - from[2]);
    let length = dx.hypot(dz);
    let (ux, uz) = if length > 0.001 {
        (dx / length, dz / length)
    } else {
        (1.0, 0.0)
    };
    [at[0] + ux * distance, at[1], at[2] + uz * distance]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(definitions: &[i32]) -> EncounterEngine {
        let (dir, mut engine) = shared::tests::engine();
        std::fs::remove_dir_all(dir).unwrap();
        let base = engine.field_sim.enemies.pop().unwrap();
        for (i, &definition_id) in definitions.iter().enumerate() {
            let mut f = base.clone();
            let actor = Arc::make_mut(&mut f.actor);
            actor.guid += i as u64;
            actor.definition_id = definition_id;
            f.state.guid = actor.guid;
            engine.field_sim.enemies.push(f);
        }
        engine
    }

    fn caster() -> CharacterState {
        CharacterState { guid: 101, zone_id: 0, position: [0.; 3], rotation: [1., 0., 0.] }
    }

    #[test]
    fn ninja_varnish_blocks_solo_notice_and_pack_alerts_until_expiry() {
        let mut engine = field(&[944_721, 944_722, 944_711]);
        let [apprentice, ambusher, bixie] = engine.field_sim.enemies.as_mut_slice() else {
            unreachable!()
        };
        Arc::make_mut(&mut apprentice.actor).tags.push("ninja".into());
        Arc::make_mut(&mut ambusher.actor).tags.push("ninja".into());
        Arc::make_mut(&mut bixie.actor).behaviour = Some(serde_json::json!({
            "rules": [{"id":"alert", "when":{"engaged":{}}, "do":[{"wake":{"tag":"ninja"}}]}]
        }));
        Arc::make_mut(&mut engine.brain_state.data).field = Some(serde_json::from_value(
            serde_json::json!({"home_speed":10., "idle_state":1, "fight_state":32769,
                "home_state":16385, "home_tag":2, "home_effect":5, "join_radius":6.})
        ).unwrap());
        engine.rebuild_behaviours().unwrap();
        engine.set_player_guid(101);
        engine.set_ninja_concealment(10_100);
        for now in [100, 10_000] {
            engine.tick([0.; 3], 0, now).unwrap();
            let foes = &engine.field_sim.enemies;
            assert_eq!(foes[0].target, None);
            assert_eq!(foes[1].target, None);
            assert_eq!(foes[2].target, Some(101), "a Bixie still notices the wearer");
        }
        let health = engine.state.player_health;
        engine.tick([0.; 3], 0, 10_100).unwrap();
        assert!(engine.field_sim.enemies.iter().all(|f| f.target == Some(101)));
        assert!(engine.state.player_health < health, "the ninjas can strike at expiry");
    }

    #[test]
    fn ninja_varnish_covers_both_citadel_targets_but_not_dungeon_ninjas() {
        let engine = field(&[944_723, 944_724, 950_002]);
        let targets = &engine.field_sim.enemies;
        assert!(!targets[0].can_notice(101, true));
        assert!(!targets[1].can_notice(101, true));
        assert!(targets[2].can_notice(101, true));
        assert!(targets.iter().all(|f| f.can_notice(101, false)));
    }

    #[test]
    fn ninja_varnish_is_personal_and_does_not_break_a_shared_chase() {
        let mut engine = field(&[944_722]);
        let mut shared = engine.take_shared_fields().unwrap();
        let ninja = shared::tests::TEST_ENEMY;
        let other = engine.field_participant(202, [1., 0., 0.], true);
        engine.set_ninja_concealment(10_100);
        let wearer = engine.field_participant(101, [0.; 3], true);
        let (_, hits) = engine.shared_motion(&mut shared, &[wearer, other], 100, 100).unwrap();
        assert_eq!(shared.target(ninja), Some(202));
        assert!(matches!(hits.as_slice(), [(202, damage)] if *damage > 0));

        // Applying it after a proximity pull does not end combat, even without damage threat.
        let chased = engine.field_participant(202, [1., 0., 0.], true);
        engine.set_ninja_concealment(0);
        let (_, hits) = engine.shared_motion(&mut shared, &[chased], 1_100, 100).unwrap();
        assert!(matches!(hits.as_slice(), [(202, damage)] if *damage > 0));
        let cleared = engine.field_participant(101, [0.; 3], true);
        engine.shared_motion(&mut shared, &[cleared], 2_100, 100).unwrap();
        assert_eq!(shared.target(ninja), Some(101));
    }

    #[test]
    fn ninja_varnish_preserves_threat_before_the_first_chase() {
        let mut engine = field(&[944_721]);
        engine.add_threat(shared::tests::TEST_ENEMY, 0);
        engine.set_ninja_concealment(10_100);
        // Outside the fixture's 8 m notice radius but inside its 12 m leash.
        engine.tick([10., 0., 0.], 0, 100).unwrap();
        assert_eq!(engine.field_sim.enemies[0].target, Some(engine.solo_guid()));
    }

    #[test]
    fn thugawug_decoy_diverts_only_nearby_patrolmen_then_player_threat_resumes() {
        let who = caster();
        let mut engine = field(&[944715, 944715, 944711, 944715]);
        for (f, x) in engine.field_sim.enemies.iter_mut().zip([1.5, 7., 0., 15.]) {
            let actor = Arc::make_mut(&mut f.actor);
            actor.behaviour = None; // ordinary melee pursuit, not the fixture's stationary swing
            actor.position[0] = x;
            f.state.position = actor.position;
        }
        engine.rebuild_behaviours().unwrap();
        let [close, far, bixie, outside] = std::array::from_fn(|i| engine.field_sim.enemies[i].actor.guid);
        let mut shared = engine.take_shared_fields().unwrap();
        let players = [engine.field_participant(who.guid, who.position, true)];
        engine.shared_motion(&mut shared, &players, 100, 100).unwrap();
        assert_eq!(shared.target(close), Some(who.guid));
        let placement = engine.prepare_thugawug_decoy(&who, Some(&shared), 200).unwrap();
        let id = placement.0.guid;
        let mut replies = Vec::new();
        engine.place_thugawug_decoy(Some(&mut shared), placement, &mut replies).unwrap();
        assert_eq!(replies, [crate::chat::string_say(close, 5_100_908)]);
        assert!(engine.prepare_thugawug_decoy(&who, Some(&shared), 201).is_none());
        let candidates = shared.interest_candidates(false);
        let views = crate::world::NpcVisibility::default();
        let (near, _) = views.shared_view(0, who.position, &candidates, &BTreeSet::new()).unwrap();
        assert!(near.contains(&id));
        let (away, removed) = views.shared_view(0, [500.; 3], &candidates, &near).unwrap();
        assert!(!away.contains(&id) && removed.contains(&remove(id)));

        let before = shared.position(far).unwrap();
        let (out, hits) = engine.shared_motion(&mut shared, &players, 1_100, 250).unwrap();
        assert_eq!(shared.target(close), Some(id));
        assert_eq!(shared.target(far), Some(id));
        assert!(shared.position(far).unwrap()[0] < before[0]);
        assert_eq!(shared.target(outside), None);
        assert_eq!(shared.target(bixie), Some(who.guid));
        assert_eq!(hits.len(), 1, "only the bixie damages the player");
        let hits_from_close = |packet: &[u8], target| {
            packet.starts_with(&[32, 0, 7, 0])
                && crate::le::u64(packet, 4) == Some(close)
                && crate::le::u64(packet, 20) == Some(target)
        };
        assert!(out.replies.iter().any(|p| hits_from_close(p, id)));
        assert!(shared.holds.is_empty() && out.kills.is_empty() && out.defeated.is_empty());
        for f in &shared.field_sim.enemies {
            assert_eq!(f.state.health, f.actor.max_health);
        }
        let late = shared.initialization(id).unwrap();
        assert_eq!(late.len(), 1, "no replay of the bark");
        assert!(late[0].starts_with(&[35, 0, 2, 0]));
        assert_eq!(crate::le::i32(&late[0], 12), Some(442_078));
        assert_eq!(crate::le::i32(&late[0], 16), Some(214));
        assert_eq!(&late[0][37..41], &shared.position(id).unwrap()[0].to_le_bytes());
        let (out, _) = engine.shared_motion(&mut shared, &players, 200 + DECOY_MS, 250).unwrap();
        assert_eq!(shared.target(close), Some(who.guid));
        assert!(out.replies.iter().any(|p| hits_from_close(p, who.guid)));
        assert!(!shared.interest_candidates(false).iter().any(|c| c.guid == id));
        assert!(shared.initialization(id).unwrap().is_empty());
    }

    #[test]
    fn thugawug_decoy_is_removed_once_on_a_solo_field_and_cannot_enter_a_dungeon() {
        let who = caster();
        let mut engine = field(&[944715]);
        engine.set_player_guid(who.guid);
        let placement = engine.prepare_thugawug_decoy(&who, None, 100).unwrap();
        let id = placement.0.guid;
        let mut replies = Vec::new();
        engine.place_thugawug_decoy(None, placement, &mut replies).unwrap();
        assert!(replies.iter().any(|p| p.starts_with(&[35, 0, 2, 0]) && crate::le::u64(p, 4) == Some(id)));
        let before = engine.state.player_health;
        engine.tick(who.position, 0, 200).unwrap();
        assert_eq!(engine.state.player_health, before);
        let expired = engine.tick(who.position, 0, 100 + DECOY_MS).unwrap();
        assert!(expired.replies.contains(&remove(id)));
        assert!(engine.state.player_health < before);
        assert!(!engine.tick(who.position, 0, 300 + DECOY_MS).unwrap().replies.contains(&remove(id)));
        engine.begin(411, who.clone(), 0).unwrap();
        assert!(engine.prepare_thugawug_decoy(&who, None, 10_000).is_none());
    }

    #[test]
    fn spray_credits_each_new_soldier_and_mage_without_damage_or_refreshed_fear() {
        let mut engine = field(&[
            944711, 944711, 944712, 944713, 944714, 930108, 944711, 944712, 944711, 944712, 944711,
        ]);
        let enemies = &mut engine.field_sim.enemies;
        enemies[6].present = false;
        enemies[7].state.health = 0;
        enemies[8].state.dormant = true;
        enemies[9].motion = FieldMotion::Returning;
        enemies[10].state.position[0] = 6.;
        let mut shared = engine.take_shared_fields().unwrap();
        let mut spray = |sender, now| {
            engine.with_shared_fields(&mut shared, sender, |e| Ok(e.spray_bixies([0.; 3], now))).unwrap()
        };
        let (first, ids) = spray(101, 100);
        assert_eq!(ids, [944711, 944711, 944712]);
        assert!(first.kills.is_empty() && first.defeated.is_empty());
        assert!(first.replies.contains(&composite_effect(101, 16723, [0.; 3])));
        let (repeat, ids) = spray(102, 101);
        assert!(ids.is_empty());
        assert_eq!(repeat.replies, [composite_effect(102, 16723, [0.; 3])]);
        assert_eq!(spray(102, 100 + SPRAY_FLEE_MS).1, [944711, 944711, 944712]);
        assert_eq!(shared.holds.len(), 3);
        for f in &shared.field_sim.enemies[..3] {
            assert_eq!(f.state.health, f.actor.max_health);
            assert_eq!(shared.holds[&f.actor.guid].flee_from, Some([0.; 3]));
            assert!(first.replies.contains(&composite_effect(f.actor.guid, 5735, f.state.position)));
        }
    }

    #[test]
    fn wild_bixie_bomb_only_fears_survivors_and_settles_real_kills() {
        let mut engine = field(&[930108, 944711, 944712, 944713, 944714, 944711]);
        let enemies = &mut engine.field_sim.enemies;
        enemies[1].state.health = 1;
        enemies[5].state.position[0] = 11.;
        let wrong = enemies[0].actor.guid;
        let bomb = crate::item_bar::Strike {
            damage: 10,
            radius: 10.,
            bixie_flee_ms: 4000,
            ..Default::default()
        };
        assert!(engine.strike_target(&bomb, [0.; 3], Some(wrong)).is_none());
        let out = engine.use_battle_item(bomb, None, [0.; 3], 100).unwrap();
        assert_eq!(out.defeated, [944711]);
        assert_eq!(out.kills.len(), 1);
        assert!(out.abilities_used.is_empty());
        let enemies = &engine.field_sim.enemies;
        for (i, f) in enemies.iter().enumerate() {
            let survivor = (2..=4).contains(&i);
            assert_eq!(f.state.health < f.actor.max_health, (1..=4).contains(&i));
            assert_eq!(engine.skills.fleeing_from(f.actor.guid, 101).is_some(), survivor);
        }
    }
}
