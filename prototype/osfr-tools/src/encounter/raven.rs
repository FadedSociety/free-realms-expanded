//! Highroad Junction, not Mugwort's Hollow. A single overworld encounter per
//! instance. The passive regional Queen owns the approach; no door or Go card.
use super::*;
use crate::world::NpcInterest;

pub(crate) const GUID: u64 = 131000950336;
pub(crate) const QUEEN: u64 = 9500000329;
pub(super) const GUARDIAN: i32 = 930337;
pub(super) const MAGUS: i32 = 930338;
const GUARD: u64 = 100000002914;
const LAST: u64 = 100000002936;
const LIFT: u64 = GUID + 1;
const LOG: u64 = GUID + 2;
const REVEAL: u64 = 14_150;
// tS0B1efkBss 26.4: first wingbeat. Diamonds last through 27.1, bodies through 28.3.
const WITHDRAW: u64 = REVEAL + 800;
const SPOKEN: [(u64, u64, i32); 4] = [
    (0, QUEEN, 424338),
    (4450, QUEEN, 5101975),
    (8750, QUEEN, 5101976),
    (13250, GUARD, 5101977),
];

pub(super) fn combatant(guid: u64) -> bool {
    matches!(guid, GUID | GUARD..=LAST)
}

pub(crate) fn is_guard(guid: u64) -> bool {
    (GUARD..=LAST).contains(&guid)
}

/// Hide the combat marker before the model fades, without a death pose or loot burst.
pub(crate) fn withdraw_guard(guid: u64, packets: &mut Vec<Vec<u8>>) {
    packets.extend(crate::quest_markers::encode_remove_notifications(&[(guid, 24)]));
    let quiet = wire::templates::Death { animate: false, effect_id: 0, duration_ms: 0 };
    packets.push(wire::death_with(&quiet, guid, 1200));
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Band {
    first: FieldActor,
    others: Vec<(u64, [f32; 3], f32)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scene {
    schema_version: u32,
    guardian: Band,
    magus: Band,
    raven: FieldActor,
    approach_m: f32,
    lift: [f32; 3],
    perches: [[f32; 3]; 4],
    flight_ms: Vec<(u64, usize)>,
    source: Vec<serde_json::Value>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Reveal {
    #[default]
    Disguised,
    Greeting,
    Alone,
}

#[derive(Clone, Default)]
struct Clock {
    started: Option<u64>,
    last_present: u64,
    next_line: usize,
    reveal: Reveal,
    rise: f32,
    lowering: Option<(u64, f32)>,
}

#[derive(Clone)]
pub(super) struct Grove {
    index: usize,
    scene: Arc<Scene>,
    clock: Clock,
}

impl Grove {
    pub(super) fn transformed(&self) -> bool {
        self.clock.reveal == Reveal::Alone
    }

    fn move_stumps(&self, out: &mut EncounterOutcome) {
        for n in 0..4 {
            out.replies
                .push(movement(LOG + n as u64, self.stump(n), [0., 0., 1.]));
        }
        out.changed = true;
    }

    // The model origin is near the base, not on the playable cut face.
    fn stump(&self, n: usize) -> [f32; 3] {
        let [x, y, z] = self.scene.perches[n];
        [
            x,
            y - 15.2 * 0.62 - (1. - self.clock.rise) * (y - self.scene.lift[1]),
            z,
        ]
    }

    fn flight(&self, elapsed: u64) -> [f32; 3] {
        let route = &self.scene.flight_ms;
        let (last, end) = route[route.len() - 1];
        let cycle = last + 10_000;
        let t = elapsed % cycle;
        let n = route.partition_point(|&(at, _)| at <= t);
        let mut from = if elapsed < cycle {
            self.scene.raven.actor.position
        } else {
            self.scene.perches[end]
        };
        if n == 0 {
            return from;
        }
        if n > 1 {
            from = self.scene.perches[route[n - 2].1];
        }
        let (depart, to) = route[n - 1];
        let target = self.scene.perches[to];
        let span = route
            .get(n)
            .map_or(900, |&(next, _)| (next - depart).min(900));
        if t - depart >= span {
            return target;
        }
        let progress = (t - depart) as f32 / span as f32;
        let mut at: [f32; 3] = std::array::from_fn(|i| from[i] + (target[i] - from[i]) * progress);
        at[1] += 12. * progress * (1. - progress);
        at
    }
}

impl EncounterEngine {
    pub(crate) fn load_highroad(&mut self, directory: &Path) -> io::Result<()> {
        let path = directory.join("highroad_raven.json");
        if !path.try_exists()? {
            return Ok(());
        }
        if fs::metadata(&path)?.len() > 32 * 1024 {
            return Err(invalid("oversized Highroad event"));
        }
        let scene: Scene =
            serde_json::from_slice(&fs::read(path)?).map_err(|e| invalid(&e.to_string()))?;
        let row = &scene.raven;
        let route = &scene.flight_ms;
        if scene.schema_version != 1
            || row.actor.guid != GUID
            || row.actor.definition_id != 930336
            || row.zone_id != 0
            || row.instance.is_some()
            || row.instance_enemy
            || !row.quest_ids.is_empty()
            || row.actor.live_event.is_some()
            || row.actor.dormant
            || !row.attacks_in_overworld
            || !(1.0..=20.0).contains(&scene.approach_m)
            || !valid_position(scene.lift)
            || scene.perches.iter().any(|&p| {
                !valid_position(p) || distance(p, scene.lift) > 60. || p[1] <= scene.lift[1]
            })
            || route.is_empty()
            || route.len() > 64
            || route.windows(2).any(|p| p[0].0 >= p[1].0)
            || route
                .iter()
                .any(|&(at, n)| !(1000..=300_000).contains(&at) || n >= scene.perches.len())
            || scene.source.is_empty()
        {
            return Err(invalid("invalid Highroad scene or flight"));
        }
        field::field_content::check_sources("Highroad", &scene.source)?;
        let mut guids = self.claimed_guids();
        guids.extend(self.field_sim.enemies.iter().map(|f| f.actor.guid));
        if (LIFT..LOG + 4).any(|guid| guids.contains(&guid)) {
            return Err(invalid("Highroad scenery GUID collision"));
        }
        let mut raven =
            self.build_field_enemy(row.clone(), &mut guids, &mut BTreeSet::new(), None)?;
        // Use the fight's measured health rather than the generic 1,100-basic
        // world-boss curve. Kill facts still use the proper rank.
        Arc::make_mut(&mut raven.actor).rank = Some(Rank::WorldBoss);
        raven.present = false;
        let mut guards = Vec::new();
        let mut areas = BTreeSet::new();
        for (band, kind) in [(&scene.guardian, GUARDIAN), (&scene.magus, MAGUS)] {
            let row = &band.first;
            if row.actor.definition_id != kind
                || row.instance_enemy
                || row.instance.is_some()
                || !row.quest_ids.is_empty()
                || row.actor.live_event.is_some()
                || row.actor.dormant
                || !row.attacks_in_overworld
            {
                return Err(invalid("invalid Highroad guard"));
            }
            let first = (
                row.actor.guid,
                row.actor.position,
                row.actor.heading.unwrap_or(0.),
            );
            for (guid, pos, heading) in std::iter::once(first).chain(band.others.iter().copied()) {
                if !(GUARD..=LAST).contains(&guid) || distance(pos, scene.lift) > 55. {
                    return Err(invalid("Highroad guard outside the grove"));
                }
                let mut body = row.clone();
                body.actor.guid = guid;
                body.actor.position = pos;
                body.actor.heading = Some(heading);
                guards.push(self.build_field_enemy(body, &mut guids, &mut areas, raven.marker)?);
            }
        }
        // GUID collisions were rejected by build_field_enemy. Require the full Legacy set.
        if guards.len() != (LAST - GUARD + 1) as usize {
            return Err(invalid("incomplete Highroad guard roster"));
        }
        // W102's three starter placeholders borrowed these exact Legacy bodies.
        // Only the version with the filmed grove replaces them.
        let replaced = 131000102007..=131000102009;
        self.field_sim
            .enemies
            .retain(|f| !replaced.contains(&f.actor.guid));
        let sites = &mut Arc::make_mut(&mut self.content).field_sites;
        sites.retain(|site| !replaced.contains(&site.1));
        sites.extend(
            guards
                .iter()
                .map(|f| (f.actor.definition_id, f.actor.guid, f.actor.position, None)),
        );
        self.field_sim.grove = Some(Grove {
            index: self.field_sim.enemies.len(),
            scene: Arc::new(scene),
            clock: Clock::default(),
        });
        self.field_sim.enemies.push(raven);
        self.field_sim.enemies.extend(guards);
        self.rebuild_behaviours()
    }

    pub(super) fn tick_grove(
        &mut self,
        players: &[FieldParticipant],
        now: u64,
        out: &mut EncounterOutcome,
    ) {
        let sim = &mut self.field_sim;
        let Some(grove) = &mut sim.grove else { return };
        let (boss, guards) = sim.enemies.split_at_mut(grove.index + 1);
        let f = &mut boss[grove.index];
        let guards = &mut guards[..(LAST - GUARD + 1) as usize];
        let clock = &mut grove.clock;
        let home = f.actor.position;
        if f.state.health == 0 {
            // Existing observers already received the committed lethal HP. Keep
            // the ordinary field respawn deadline, but never auto-show the boss.
            if f.present {
                f.present = false;
                f.reset_motion();
                for guard in guards {
                    guard.present = true;
                }
                clock.reveal = Reveal::Disguised;
                clock.lowering = Some((now, clock.rise));
                out.changed = true;
            }
            // The lift stops on defeat. The cut faces are still descending beside
            // the chest at 128–130 s; keep collision until they reach the ground.
            if let Some((start, rise)) = clock.lowering {
                clock.rise = (rise - now.saturating_sub(start) as f32 / 8000.).max(0.);
                if clock.rise == 0. {
                    *clock = Clock::default();
                    out.changed = true;
                } else {
                    grove.move_stumps(out);
                }
            }
            return;
        }
        let living = |p: &&FieldParticipant| p.combat && p.health > 0 && valid_position(p.position);
        if clock.started.is_none() {
            if !players.iter().filter(living).any(|p| {
                distance(p.position, home) <= grove.scene.approach_m
                    && p.known_npcs
                        .as_ref()
                        .is_none_or(|known| known.contains(&QUEEN))
            }) {
                return;
            }
            clock.started = Some(now);
            clock.last_present = now;
        }
        // (R) Don't replay an unattended cutscene or hand a returning player a
        // damaged boss after the field slept. Allow time for a fall or revival.
        if now.saturating_sub(clock.last_present) > 15_000 {
            *clock = Clock::default();
            f.present = false;
            for guard in guards {
                guard.present = true;
            }
            f.state = enemy_state(&f.actor);
            f.reset_motion();
            sim.kills.hits.remove(&GUID);
            sim.brains.remove(&GUID);
            sim.attacks.remove(&GUID);
            self.skills.forget_target(GUID);
            out.changed = true;
            return;
        }
        if players
            .iter()
            .filter(living)
            .any(|p| distance(p.position, grove.scene.lift) <= 66.)
        {
            clock.last_present = now;
        }
        let elapsed = now.saturating_sub(clock.started.unwrap());
        while let Some(&(ms, speaker, text)) = SPOKEN.get(clock.next_line) {
            if elapsed < ms {
                break;
            }
            out.replies.push(crate::chat::string_say(speaker, text));
            if speaker == GUARD {
                out.replies.push(composite_effect(QUEEN, 21, home));
            }
            clock.next_line += 1;
        }
        if elapsed < REVEAL {
            return;
        }
        if !f.present {
            f.present = true;
            out.changed = true;
            return; // Publish AddNpc before any speech from the new GUID.
        }
        if clock.reveal == Reveal::Disguised {
            out.replies.push(animation(GUID, 1404, false));
            out.replies.push(crate::chat::string_say(GUID, 423710));
            clock.reveal = Reveal::Greeting;
        }
        if elapsed >= WITHDRAW && clock.reveal == Reveal::Greeting {
            clock.reveal = Reveal::Alone;
            out.changed = true;
            // Remove the whole formation, including engaged actors: no invisible
            // attacks, stale effects or carry-over damage credit after the swap.
            for guard in guards {
                let id = guard.actor.guid;
                guard.present = false;
                guard.reset_motion();
                if guard.state.health > 0 {
                    guard.state = enemy_state(&guard.actor);
                }
                sim.kills.hits.remove(&id);
                sim.brains.remove(&id);
                sim.attacks.remove(&id);
                sim.homing.remove(&id);
                sim.moving.remove(&id);
                self.skills.forget_target(id);
            }
        }
        let flight_ms = elapsed - REVEAL;
        let rise = ((flight_ms as f32 - 3000.) / 12_000.).clamp(0., 1.);
        if rise != clock.rise {
            let first = clock.rise == 0.;
            clock.rise = rise;
            if !first {
                grove.move_stumps(out);
            }
            out.changed = true;
        }
        let at = grove.flight(flight_ms);
        if f.state.position != at {
            let [dx, dz] = [at[0] - f.state.position[0], at[2] - f.state.position[2]];
            let angle = dz.atan2(dx);
            f.state.position = at;
            out.replies
                .push(movement(GUID, at, [angle.cos(), 0., angle.sin()]));
            out.changed = true;
        }
    }
}

impl SharedFieldState {
    fn live_grove(&self) -> Option<&Grove> {
        let grove = self.field_sim.grove.as_ref()?;
        let f = &self.field_sim.enemies[grove.index];
        (f.present && f.state.health > 0).then_some(grove)
    }

    pub fn raven_lift(&self) -> Option<[f32; 3]> {
        let grove = self.live_grove()?;
        (grove.clock.rise > 0.).then_some(grove.scene.lift)
    }

    pub(super) fn grove_interest(&self, visible: &mut Vec<NpcInterest>) {
        let Some(grove) = &self.field_sim.grove else {
            return;
        };
        if let Some(position) = self.raven_lift() {
            visible.push(NpcInterest {
                guid: LIFT,
                position,
                engaged: false,
            });
        }
        if grove.clock.rise > 0. {
            for n in 0..4 {
                visible.push(NpcInterest {
                    guid: LOG + n as u64,
                    position: grove.stump(n),
                    engaged: false,
                });
            }
        }
    }

    pub(super) fn grove_scenery(&self, guid: u64) -> Option<Vec<Vec<u8>>> {
        if !(LIFT..LOG + 4).contains(&guid) {
            return None;
        }
        let vent = guid == LIFT;
        let at = if vent {
            self.raven_lift()?
        } else {
            let grove = self
                .field_sim
                .grove
                .as_ref()
                .filter(|g| g.clock.rise > 0.)?;
            grove.stump((guid - LOG) as usize)
        };
        let prop = Actor {
            guid,
            model_id: if vent { 271 } else { 4471 },
            scale: (!vent).then_some(0.62),
            nameplate: Some(director::fight::EnemyPlate::Hidden),
            ..Actor::default()
        };
        let mut packets = vec![spawn_actor(
            &self.template.template,
            &prop,
            at,
            1,
            None,
            0,
            wire::STANDING,
        )];
        if vent {
            packets.push(wire::attach(guid, 1, 17038, guid));
        }
        Some(packets)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::encounter) fn grove() -> (EncounterEngine, SharedFieldState, FieldParticipant) {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let mut e = EncounterEngine::load(&dir, None).unwrap();
        e.load_behaviours(&dir.join("behaviours.json")).unwrap();
        e.load_field_enemies(&dir.join("field_enemies.json"))
            .unwrap();
        e.load_highroad(&dir).unwrap();
        e.load_field_battles(&dir.join("field_battles.json"))
            .unwrap();
        e.set_player_guid(77);
        e.set_player_job(35, 20);
        let mut p = e.field_participant(77, [-629.1, 2.4, 246.5], true);
        p.grace_until = 0;
        p.dodge = 0;
        p.known_npcs = Some(BTreeSet::from([QUEEN, GUARD]));
        let field = e.take_shared_fields().unwrap();
        e.tick(p.position, 35, 0).unwrap();
        (e, field, p)
    }

    fn step(
        e: &mut EncounterEngine,
        f: &mut SharedFieldState,
        p: &FieldParticipant,
        ms: u64,
    ) -> EncounterOutcome {
        f.set_active_quests(&BTreeSet::new(), &BTreeSet::new());
        e.shared_motion(f, std::slice::from_ref(p), ms, 100)
            .unwrap()
            .0
    }

    fn speech(out: &EncounterOutcome) -> Vec<(u64, i32)> {
        out.replies
            .iter()
            .filter(|r| r.starts_with(&[15, 0, 4, 0]))
            .map(|r| {
                (
                    u64::from_le_bytes(r[4..12].try_into().unwrap()),
                    i32::from_le_bytes(r[12..16].try_into().unwrap()),
                )
            })
            .collect()
    }

    #[test]
    fn raven_requires_a_visible_queen_and_swaps_once_for_the_whole_instance() {
        let (mut e, mut f, mut p) = grove();
        let other = f.clone();
        let table = crate::world::NpcVisibility::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content"),
        )
        .unwrap();
        let view = |f: &SharedFieldState, at| {
            table
                .shared_view(0, at, &f.interest_candidates(false), &BTreeSet::new())
                .unwrap()
                .0
        };
        let before = view(&f, p.position);
        assert!(before.contains(&QUEEN));
        assert_eq!(table.content_key(QUEEN), None, "approach, not a talk menu");
        assert!(!before.contains(&9500000326) && !before.contains(&9500000327));
        assert!(
            !before
                .iter()
                .any(|id| (131000102007..=131000102009).contains(id))
        );
        for id in GUARD..=LAST {
            assert!(before.contains(&id), "guard {id} not visible");
            let packets = f.initialization(id).unwrap();
            assert!(
                packets.iter().any(|p| p.starts_with(&[35, 0, 10, 0])),
                "red dot"
            );
            assert!(
                packets.iter().any(|p| p.starts_with(&[35, 0, 5, 0])),
                "field HP"
            );
        }
        p.known_npcs.as_mut().unwrap().remove(&QUEEN);
        assert!(speech(&step(&mut e, &mut f, &p, 0)).is_empty());
        p.known_npcs.as_mut().unwrap().insert(QUEEN);
        p.position[0] += 10.;
        assert!(speech(&step(&mut e, &mut f, &p, 100)).is_empty());
        p.position[0] -= 10.;
        let hp = f.health(GUID);
        assert!(hp.is_some_and(|hp| (18_000..=22_000).contains(&hp)));
        e.shared_attack(&mut f, 77, GUID, p.position, 35, 500)
            .unwrap();
        assert_eq!(f.health(GUID), hp);
        for (ms, speaker, line) in SPOKEN {
            assert_eq!(
                speech(&step(&mut e, &mut f, &p, 1000 + ms)),
                [(speaker, line)]
            );
            assert!(speech(&step(&mut e, &mut f, &p, 1100 + ms)).is_empty());
            assert!(f.initialization(GUID).unwrap().is_empty());
        }
        step(&mut e, &mut f, &p, 15_150);
        let after = view(&f, p.position);
        assert!(after.contains(&GUID) && !after.contains(&QUEEN));
        assert!(
            !after
                .iter()
                .any(|id| (131000102007..=131000102009).contains(id))
        );
        assert!(view(&other, p.position).contains(&QUEEN));
        assert!(other.initialization(GUID).unwrap().is_empty());
        p.known_npcs = Some(after);
        assert_eq!(speech(&step(&mut e, &mut f, &p, 15_250)), [(GUID, 423710)]);
        assert!(speech(&step(&mut e, &mut f, &p, 15_350)).is_empty());
        step(&mut e, &mut f, &p, 15_949);
        let known = view(&f, p.position);
        assert!((GUARD..=LAST).all(|id| known.contains(&id)), "first wingbeat");
        let withdrawn = step(&mut e, &mut f, &p, 15_950);
        assert!(withdrawn.changed && speech(&withdrawn).is_empty());
        let (remaining, packets) = table
            .shared_view(0, p.position, &f.interest_candidates(false), &known)
            .unwrap();
        assert!(remaining.contains(&GUID));
        for id in GUARD..=LAST {
            assert!(!remaining.contains(&id) && f.initialization(id).unwrap().is_empty());
            let clear = packets.iter().position(|r| r.starts_with(&[35, 0, 11, 0])
                && r[8..16] == id.to_le_bytes()).unwrap();
            let removal = &packets[clear + 1];
            assert!(removal.starts_with(&[35, 0, 3, 0, 1, 0]) && removal[6..14] == id.to_le_bytes());
            assert_eq!(removal[14], 0, "no death animation");
            assert_eq!(removal[15..19], 1200_i32.to_le_bytes());
            assert_eq!(removal[19..], [0; 12]);
        }
        p.known_npcs = Some(remaining);
        e.shared_attack(&mut f, 77, GUID, p.position, 35, 16_000)
            .unwrap();
        assert!(
            f.health(GUID) < hp,
            "attackable in the open before the logs"
        );
        assert_eq!(f.raven_lift(), None);
        step(&mut e, &mut f, &p, 19_500);
        let early = f.initialization(LOG).unwrap();
        assert_eq!(
            i32::from_le_bytes(early[0][16..20].try_into().unwrap()),
            4471
        );
        assert_eq!(f.raven_lift(), Some([-665., 2.405, 251.]));
        assert!(
            f.initialization(LIFT)
                .unwrap()
                .iter()
                .any(|r| r.starts_with(&[35, 0, 41, 0]) && r[16..20] == 17038_i32.to_le_bytes())
        );
        p.position = [-670., 11.7, 270.];
        step(&mut e, &mut f, &p, 24_000);
        step(&mut e, &mut f, &p, 31_000);
        let late = f.initialization(LOG).unwrap();
        let y = |r: &[u8]| f32::from_le_bytes(r[41..45].try_into().unwrap());
        assert!(y(&late[0]) > y(&early[0]) + 5.);
        assert!(distance(f.position(GUID).unwrap(), [-686.8, 10.9, 255.8]) < 0.1);
        step(&mut e, &mut f, &p, 47_000);
        assert_eq!(f.health(GUID), hp);
        assert!(view(&f, p.position).contains(&QUEEN));
        assert!(f.raven_lift().is_none() && f.initialization(LOG).unwrap().is_empty());
        assert!(view(&f, p.position).contains(&GUARD));
    }

    #[test]
    fn raven_volley_holds_position_then_reacquires_on_the_log_after_a_full_tick() {
        let (mut e, mut f, mut p) = grove();
        step(&mut e, &mut f, &p, 0);
        step(&mut e, &mut f, &p, REVEAL);
        p.known_npcs = Some(BTreeSet::from([GUID]));
        let home = f.position(GUID).unwrap();
        let mut volley = false;
        for t in (100..=2900).step_by(100) {
            let out = step(&mut e, &mut f, &p, REVEAL + t);
            assert_eq!(
                f.position(GUID),
                Some(home),
                "should not walk before takeoff"
            );
            volley |= out.replies.iter().any(|r| {
                r.starts_with(&[36, 0, 4, 0])
                    && r[4..12] == GUID.to_le_bytes()
                    && r[36..44] == p.guid.to_le_bytes()
            });
        }
        assert!(volley, "Feather Volley must launch a projectile");
        step(&mut e, &mut f, &p, REVEAL + 6000);
        assert_eq!(f.target(GUID), None);
        p.position = [-677.01, 11.81, 270.36];
        step(&mut e, &mut f, &p, REVEAL + 7000);
        assert_eq!(f.target(GUID), Some(p.guid));
        let hp = f.health(GUID).unwrap();
        e.shared_attack(&mut f, p.guid, GUID, p.position, 35, REVEAL + 7100)
            .unwrap();
        assert!(f.health(GUID).unwrap() < hp);
    }

    #[test]
    fn raven_lethal_hit_withdraws_lift_and_prevents_automatic_respawn() {
        let (mut e, mut f, mut p) = grove();
        step(&mut e, &mut f, &p, 0);
        step(&mut e, &mut f, &p, REVEAL);
        p.known_npcs = Some(BTreeSet::from([GUID]));
        step(&mut e, &mut f, &p, 20_000);
        assert!(f.raven_lift().is_some());
        let mut now = 20_000;
        for _ in 0..100 {
            now += 900;
            p.position = f.position(GUID).unwrap();
            let out = e
                .shared_attack(&mut f, 77, GUID, p.position, 35, now)
                .unwrap();
            if !out.kills.is_empty() {
                assert_eq!(out.kills[0].kind, 930336);
                break;
            }
            step(&mut e, &mut f, &p, now + 100);
        }
        assert_eq!(f.health(GUID), Some(0));
        assert!(f.held_deaths().contains(&GUID));
        assert!(f.raven_lift().is_none());
        assert!(
            f.interest_candidates(false)
                .iter()
                .all(|n| n.guid != GUID && n.guid != LIFT)
        );
        let deadline = f.respawn_at(GUID).unwrap();
        step(&mut e, &mut f, &p, now + 100);
        assert!(!f.initialization(GUARD).unwrap().is_empty());
        let top = |f: &SharedFieldState| {
            f32::from_le_bytes(
                f.initialization(LOG).unwrap()[0][41..45]
                    .try_into()
                    .unwrap(),
            )
        };
        let upper = top(&f);
        step(&mut e, &mut f, &p, now + 1100);
        assert!(top(&f) < upper);
        assert!(f.raven_lift().is_none());
        step(&mut e, &mut f, &p, now + 8200);
        assert!(f.initialization(LOG).unwrap().is_empty());
        step(&mut e, &mut f, &p, deadline);
        assert!(f.initialization(GUID).unwrap().is_empty());
        p.known_npcs = Some(BTreeSet::from([QUEEN]));
        p.position = [-629.1, 2.4, 246.5];
        assert_eq!(
            speech(&step(&mut e, &mut f, &p, deadline + 100)),
            [(QUEEN, 424338)]
        );
    }
}
