//! Transient, per-visit housing play. Only accepted poses can land or cross a gate;
//! the clock can change an actor and carry an existing rider, never invent a landing.
use super::*;
use crate::{
    abilities::effect_packets::{encode_add_composite_effect, encode_play_composite_effect,
        encode_remove_composite_effect},
    consumable_effects::encode_update_scale,
    encounter::animation,
    gameplay::noggle_pads::PadFlight,
    housing::{FixtureTransform, PropertyDefinition, SavedFixture},
    housing_native::PositionUpdate,
    housing_service::fixture_actor_guid,
};

type Pieces = BTreeMap<u64, SavedFixture>;
type Point = [f32; 3];

// Leave room in the reliable window for gameplay and the rider's location.
// Even replacing the entire active set costs at most 8 moves and 8 resets.
const ACTIVE_PLATFORMS: usize = 8;

#[derive(Clone, Copy, Debug)]
enum Kind {
    Sound,
    Dance,
    Spring(i32),
    Fall,
    Hidden,
    Platform(Point),
    Gate { circular: bool },
    Wildlife(i32),
}

// Classify by the item, not a model shared with inert scenery, nor a presumed
// fixture key. The trampoline *size* follows its mesh, not its texture alias.
fn kind(item: i32, model: i32) -> Option<Kind> {
    Some(match item {
        38901..=38908 | 38917..=38924 => Kind::Sound,
        16907 | 36131 => Kind::Dance,
        2929..=2931 | 8851 | 16887 | 16888 | 18161..=18166 => Kind::Spring(model),
        6858 | 16895 => Kind::Fall,
        10346 => Kind::Hidden,
        // hsg_moving_block_01[_up].adr: local Z/Y paths, 10m, 20m and
        // hypotenuse. (R) The unqualified vertical block uses the short path.
        10341 | 10396 | 16845 => Kind::Platform([0., 10., 0.]),
        10342 | 10397 => Kind::Platform([0., 20., 0.]),
        10343 => Kind::Platform([0., 0., 10.]),
        10344 => Kind::Platform([0., 0., 20.]),
        10345 => Kind::Platform([0., 20., 20.]),
        9118 | 10398 | 10357 => Kind::Gate { circular: item == 10357 },
        70426 | 70428..=70431 | 911351 | 911352 => Kind::Wildlife(item),
        _ => return None,
    })
}

#[derive(Clone, Debug, Default)]
pub(super) struct Contacts {
    // Cache only the relevant handles, never a copy of the lot or its transforms.
    tiles: Option<Arc<[(u64, Kind)]>>,
    next_ms: u64,
    standing: Option<u64>,
    rearm: BTreeMap<u64, u64>,
    flight: Option<PadFlight>,
    hidden: BTreeSet<u64>,
    falling: BTreeMap<u64, Fall>,
    platforms: BTreeMap<u64, Point>,
    wildlife_ms: u64,
    wandering: Option<u64>,
    race: Option<Race>,
    race_start: Option<u64>,
    race_finish: Option<u64>,
}

struct Lot<'a> {
    pieces: &'a Pieces,
    bounds: &'a PropertyDefinition,
    config: &'a FixtureConfig,
    house: u64,
}

impl<'a> Lot<'a> {
    fn visit(service: &'a HousingService, house: u64, actor: u64) -> Option<Self> {
        let (pieces, bounds) = service.housing.visit_fixtures(actor, house)?;
        Some(Self { pieces, bounds, config: service.config(), house })
    }
}

impl HousingSession {
    fn playing(&self, c: &CharacterState) -> bool {
        self.return_to.as_ref().is_some_and(|back| back.guid == c.guid)
            && self.scene.as_ref().is_some_and(|s| u32::try_from(s.id) == Ok(c.zone_id))
            && !self.loading() && !self.editing()
    }

    fn contact_state(&mut self, c: &CharacterState) -> Option<(&mut Contacts, Lot<'_>)> {
        if !self.playing(c) { return None; }
        let lot = Lot::visit(&self.service, self.house?, c.guid)?;
        Some((&mut self.contacts, lot))
    }

    pub(super) fn restore_contact_actors(&mut self, out: &mut Outcome) -> io::Result<()> {
        let old = std::mem::take(&mut self.contacts);
        if let (Some(back), Some(house)) = (&self.return_to, self.house)
            && let Some(lot) = Lot::visit(&self.service, house, back.guid)
        {
            old.restore(lot.pieces, out)?;
        }
        Ok(())
    }
}

impl Gameplay {
    pub(in crate::gameplay) fn house_pad_flight(&self, c: &CharacterState) -> Option<PadFlight> {
        let session = self.housing.as_ref()?;
        let flight = session.contacts.flight?;
        (session.playing(c) && Lot::visit(&session.service, session.house?, c.guid).is_some())
            .then_some(flight)
    }

    pub(crate) fn house_contact(&mut self, c: &CharacterState, now_ms: u64) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        let mounted = self.is_mounted();
        if let Some((contacts, lot)) = self.housing.as_mut().and_then(|s| s.contact_state(c)) {
            contacts.prepare(&lot, &mut out)?;
            contacts.step(lot.pieces, c, now_ms, mounted, &mut out);
        }
        Ok(out)
    }

    pub(crate) fn house_contact_tick(&mut self, c: &CharacterState, now_ms: u64) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        if let Some((contacts, lot)) = self.housing.as_mut().and_then(|s| s.contact_state(c))
            && contacts.due(now_ms)
        {
            contacts.prepare(&lot, &mut out)?;
            contacts.tick(&lot, c, now_ms, &mut out)?;
        }
        Ok(out)
    }

    /// The one-shot signal is consumed by the shared server after commit, never
    /// replicated by a checkpoint update or a login replay.
    pub fn take_race_start(&mut self) -> Option<u64> {
        let contacts = &mut self.housing.as_mut()?.contacts;
        contacts.race_start.take().filter(|_| contacts.tiles.is_some() && contacts.race.is_some())
    }

    pub fn take_race_finish(&mut self) -> Option<u64> {
        self.housing.as_mut()?.contacts.race_finish.take()
    }

    pub fn join_house_race(&mut self, at: &CharacterState, actor: u64, now: u64) -> io::Result<Vec<Vec<u8>>> {
        if self.housing.as_ref().is_none_or(|s| s.contacts.race.is_some() || !s.playing(at)) {
            return Ok(Vec::new());
        }
        let result = self.house_race_start(at, actor, now)?;
        // No cross-house warp or forced restart; only runners at the same
        // starting gate see the challenge. A join cannot invite the party again.
        if self.take_race_start() != Some(actor) { return Ok(Vec::new()); }
        Ok(result.map(|out| out.replies).unwrap_or_default())
    }

    pub(super) fn house_race_start(
        &mut self, c: &CharacterState, target: u64, now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        let Some((contacts, lot)) = self.housing.as_mut().and_then(|s| s.contact_state(c))
            else { return Ok(None) };
        let Some(gate) = lot.pieces.values().find(|p| fixture_actor_guid(p.fixture_guid) == target)
            else { return Ok(None) };
        let Some(row) = lot.config.rows.iter().find(|r| r.fixture_definition_id == gate.fixture_definition_id)
            else { return Ok(None) };
        let Some(Kind::Gate { circular }) = kind(row.item_definition_id, row.model_id)
            else { return Ok(None) };
        if gate.house_guid != lot.house || !lot.bounds.contains(gate.transform.position)
            || distance2(c.position, gate.transform.position) > 25.
        {
            return Ok(Some(Outcome::default()));
        }
        let mut out = Outcome::default();
        contacts.prepare(&lot, &mut out)?;
        contacts.start(lot.pieces, gate.fixture_guid, circular, c, now_ms, &mut out);
        Ok(Some(out))
    }
}

impl Contacts {
    pub(super) fn due(&self, now_ms: u64) -> bool {
        self.next_ms <= now_ms
    }

    pub(super) fn teleported(&mut self, position: Point) {
        self.standing = None;
        self.flight = None;
        self.next_ms = 0;
        if let Some(race) = &mut self.race { race.previous = position; }
    }

    pub(super) fn layout_changed(&mut self) {
        self.tiles = None;
        self.flight = None;
        self.next_ms = 0;
    }

    fn prepare(&mut self, lot: &Lot<'_>, out: &mut Outcome) -> io::Result<()> {
        if self.tiles.is_some() { return Ok(()) }
        std::mem::take(self).restore(lot.pieces, out)?;
        let kinds: BTreeMap<_, _> = lot.config.rows.iter().filter_map(|row| {
            Some((row.fixture_definition_id, kind(row.item_definition_id, row.model_id)?))
        }).collect();
        self.tiles = Some(lot.pieces.values().filter_map(|p| {
            let mut kind = *kinds.get(&p.fixture_definition_id)?;
            if p.house_guid != lot.house || !lot.bounds.contains(p.transform.position) { return None; }
            if let Kind::Platform(path) = kind {
                kind = Kind::Platform(platform_path(&p.transform, path, lot.bounds)?);
            }
            Some((p.fixture_guid, kind))
        }).collect());
        Ok(())
    }

    fn restore(self, pieces: &Pieces, out: &mut Outcome) -> io::Result<()> {
        for id in self.hidden {
            if let Some(p) = pieces.get(&id) {
                out.replies.push(encode_update_scale(fixture_actor_guid(id), p.transform.scale));
            }
        }
        for id in self.falling.keys() {
            if pieces.contains_key(id) { reset_stone(fixture_actor_guid(*id), out); }
        }
        for id in self.platforms.keys() {
            if let Some(p) = pieces.get(id) { move_actor(p, p.transform.position, out)?; }
        }
        if let Some(id) = self.wandering && let Some(p) = pieces.get(&id) {
            move_actor(p, p.transform.position, out)?;
            out.replies.push(animation(fixture_actor_guid(id), 1, true));
        }
        if let Some(race) = self.race && pieces.contains_key(&race.target()) {
            race.light(false, out);
        }
        Ok(())
    }

    fn step(&mut self, pieces: &Pieces, c: &CharacterState, now: u64, mounted: bool, out: &mut Outcome) {
        let previous = self.standing.take();
        let can_bounce = self.flight.as_mut().is_none_or(|f| f.left_house_spring(c.position, now));
        self.rearm.retain(|_, until| *until > now);
        for &(id, kind) in self.tiles.as_deref().unwrap_or_default() {
            let Some(p) = pieces.get(&id) else { continue };
            let t = &p.transform;
            if matches!(kind, Kind::Hidden) {
                reveal(&mut self.hidden, p, c.position, out);
                continue;
            }
            if self.standing.is_some() || matches!(kind, Kind::Gate { .. } | Kind::Wildlife(_)) { continue; }
            let origin = self.platforms.get(&id).copied().unwrap_or(t.position);
            let point = local(t, origin, c.position);
            let on_top = match kind {
                Kind::Sound => top(point, 0.5, 0.5, 0.5),
                Kind::Dance => top(point, 1.493, 0.047, 1.495),
                Kind::Fall => top(point, 0.892, 1.47105, 0.895),
                Kind::Platform(_) => platform_top(point),
                Kind::Spring(model) => {
                    let Some(scalar) = spring(model, point) else { continue };
                    if !mounted && can_bounce && previous != Some(id) {
                        self.flight = Some(PadFlight::house_spring(c, now, scalar, out));
                    }
                    true
                }
                _ => false,
            };
            if !on_top { continue; }
            self.standing = Some(id);
            if !matches!(kind, Kind::Spring(_)) && can_bounce { self.flight = None; }
            if previous == Some(id) || self.rearm.contains_key(&id) { continue; }
            let actor = fixture_actor_guid(id);
            match kind {
                Kind::Sound | Kind::Dance => {
                    // mkt_{piano,fart}_block_*.adr bind their own sound on loc_stand.
                    // Basic dance tiles have no radio; play emo_dance_basic once.
                    let dance = matches!(kind, Kind::Dance);
                    if dance && mounted { continue; }
                    let packet = if dance { animation(c.guid, 3201, false) } else { animation(actor, 1, false) };
                    out.nearby.push(packet.clone());
                    out.replies.push(packet);
                    // (R) Require a new edge as well as rejecting short rim jitter.
                    self.rearm.insert(id, now.saturating_add(if dance { 1000 } else { 150 }));
                }
                Kind::Fall if !self.falling.contains_key(&id) => {
                    out.replies.push(animation(actor, 2801, false));
                    self.falling.insert(id, Fall { start: now, phase: Phase::Warning });
                    self.next_ms = self.next_ms.min(now.saturating_add(SHRINK));
                }
                _ => {}
            }
        }
        if let Some(race) = &mut self.race && race.advance(pieces, c.position, now, out) {
            if race.next == race.course.len() { self.race_finish = Some(now - race.start); }
            self.race = None;
        }
    }

    // Locale 420563: squirrel, 10 m wander. (R) Short out-and-back walk,
    // actor only. Leave a rest period and keep the saved placement untouched.
    fn wander(&mut self, lot: &Lot<'_>, nearest: Option<&SavedFixture>, now: u64, out: &mut Outcome) -> io::Result<()> {
        let phase = (now / 500) % 32;
        let walking = nearest.filter(|p| phase > 0 && phase < 16 && p.transform.rotation[1..3] == [0., 0.]);
        let next = walking.and_then(|p| {
            let [x, y, z] = p.transform.position;
            let (dx, dz) = p.transform.rotation[0].sin_cos();
            let distance = phase.min(16 - phase) as f32 * 0.5;
            let to = [x + dx * distance, y, z + dz * distance];
            lot.bounds.contains(to).then_some((p, to))
        });
        let id = next.map(|(p, _)| p.fixture_guid);
        if self.wandering != id {
            if let Some(old) = self.wandering.and_then(|i| lot.pieces.get(&i)) {
                move_actor(old, old.transform.position, out)?;
                out.replies.push(animation(fixture_actor_guid(old.fixture_guid), 1, true));
            }
            if let Some(id) = id { out.replies.push(animation(fixture_actor_guid(id), 2, true)); }
            self.wandering = id;
        }
        if let Some((p, to)) = next {
            let mut facing = p.transform.rotation;
            if phase > 8 { facing[0] += std::f32::consts::PI; }
            move_facing(p, to, facing, out)?;
        }
        Ok(())
    }

    fn tick(&mut self, lot: &Lot<'_>, c: &CharacterState, now: u64, out: &mut Outcome) -> io::Result<()> {
        self.next_ms = u64::MAX;
        self.falling.retain(|&id, fall| {
            if !lot.pieces.contains_key(&id) { return false; }
            let Some(next) = fall.advance(fixture_actor_guid(id), now, out) else { return false };
            self.next_ms = self.next_ms.min(next);
            true
        });
        // Prioritize the occupied platform even when its path takes the rider
        // past other anchors. Equal distances keep the stable fixture order.
        let mut nearest = [(f32::INFINITY, None); ACTIVE_PLATFORMS];
        let mut squirrel = None;
        let mut fidget = None;
        let watch = now >= self.wildlife_ms;
        let mut wildlife = false;
        for &(id, kind) in self.tiles.as_deref().unwrap_or_default() {
            let Some(p) = lot.pieces.get(&id) else { continue };
            if matches!(kind, Kind::Hidden) { reveal(&mut self.hidden, p, c.position, out); }
            if let Kind::Wildlife(item) = kind {
                wildlife = true;
                if !watch { continue; }
                let d = distance2(c.position, p.transform.position);
                if d > 30. * 30. { continue; }
                if item == 70426 && squirrel.is_none_or(|(dist, _)| d < dist) {
                    squirrel = Some((d, p));
                }
                // At most one one-shot per half second, even in a lot of 4096 animals.
                if (id % 16 + now / 500) % 16 == 0 && fidget.is_none_or(|(dist, _, _)| d < dist) {
                    fidget = Some((d, p, item));
                }
                continue;
            }
            let Kind::Platform(path) = kind else { continue };
            self.next_ms = self.next_ms.min(now.saturating_add(100 - now % 100));
            let distance = distance2(c.position, p.transform.position);
            if distance > 60. * 60. { continue; }
            let priority = if self.standing == Some(id) { -1. } else { distance };
            if priority >= nearest[ACTIVE_PLATFORMS - 1].0 { continue; }
            let index = nearest.partition_point(|&(d, _)| d <= priority);
            nearest[index..].rotate_right(1);
            nearest[index] = (priority, Some((p, path)));
        }
        if wildlife {
            if watch {
                self.wildlife_ms = now.saturating_add(500 - now % 500);
                self.wander(lot, squirrel.map(|(_, p)| p), now, out)?;
                if let Some((_, p, item)) = fidget && self.wandering != Some(p.fixture_guid) {
                    let slots: &[i32] = match item {
                        70426 => &[201, 2002],
                        70428 => &[201, 202, 203, 204, 205],
                        70429 | 911352 => &[2001, 2002, 2003, 2004],
                        70430 => &[201],
                        70431 => &[201, 202, 203, 204],
                        911351 => &[201, 202, 2001, 2002, 2003],
                        _ => unreachable!(),
                    };
                    let slot = slots[((now / 8000) % slots.len() as u64) as usize];
                    out.replies.push(animation(fixture_actor_guid(p.fixture_guid), slot, false));
                }
            }
            self.next_ms = self.next_ms.min(self.wildlife_ms);
        }
        let selected = |id: u64| nearest.iter().any(|(_, candidate)| {
            candidate.is_some_and(|(p, _)| p.fixture_guid == id)
        });
        for &id in self.platforms.keys() {
            if !selected(id) && let Some(p) = lot.pieces.get(&id) {
                move_actor(p, p.transform.position, out)?;
            }
        }
        self.platforms.retain(|&id, _| selected(id));
        for (_, candidate) in nearest {
            let Some((p, path)) = candidate else { break };
            let id = p.fixture_guid;
            let t = &p.transform;
            // Quantize to a common clock; never queue missed frames.
            let to = platform_position(t, path, now - now % 100);
            let from = self.platforms.insert(id, to).unwrap_or(t.position);
            if from == to { continue; }
            move_actor(p, to, out)?;
            if self.standing != Some(id) { continue; }
            let position = std::array::from_fn(|i| c.position[i] + (to[i] - from[i]));
            // Never pull a departed player back, or carry across a clock stall.
            if distance2(from, to) <= 1. && platform_top(local(t, from, c.position))
                && lot.bounds.contains(position)
            {
                out.relocation = Some(dev_teleport::Relocation { position, rotation: c.rotation });
            } else {
                self.standing = None;
            }
        }
        Ok(())
    }
}

fn distance2(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

// Inverse of obstacles::placed, with the *displayed* pivot for moving fixtures.
fn local(t: &FixtureTransform, origin: Point, p: Point) -> Point {
    let [x, y, z] = std::array::from_fn(|i| (p[i] - origin[i]) / t.scale);
    let [yaw, pitch, roll, _] = t.rotation;
    let (s, c) = yaw.sin_cos();
    let (x, z) = (x * c - z * s, x * s + z * c);
    let (s, c) = pitch.sin_cos();
    let (y, z) = (y * c + z * s, z * c - y * s);
    let (s, c) = roll.sin_cos();
    [x * c + y * s, y * c - x * s, z]
}

// Top faces of hsg_{piano_block_01,dance_floor_01,block_01,moving_block_01}.cdt.
// (R) Allow the native foot offset, not an entire layer above or below the tile.
fn top([x, y, z]: Point, half_x: f32, height: f32, half_z: f32) -> bool {
    x.abs() <= half_x && z.abs() <= half_z && (y - height).abs() <= 0.10
}

fn spring(model: i32, [x, y, z]: Point) -> Option<f32> {
    // Slightly sloping tops from hsg_trampoline_{small,med,large}_01.cdt;
    // orange variants share the same vertices. GlobalClientAreas 4224-4226.
    let (cx, cy, cz, half_x, half_z, slope, scalar) = match model {
        2067 | 3014 => (-0.069, 0.287, 0.198, 1.356, 1.195, 0.013, 10.),
        2068 | 3013 => (-0.092, 0.352, -0.343, 1.693, 1.641, 0.0038, 20.),
        2069 | 3012 => (-0.014, 0.423, -0.561, 2.722, 2.691, 0.0045, 30.),
        _ => return None,
    };
    let (x, z) = (x - cx, z - cz);
    (x.abs() <= half_x && z.abs() <= half_z && (y - (cy + 0.003 * x - slope * z)).abs() <= 0.075)
        .then_some(scalar)
}

fn platform_top(point: Point) -> bool { top(point, 1.694, 0.8243, 1.844) }

fn platform_path(t: &FixtureTransform, path: Point, bounds: &PropertyDefinition) -> Option<Point> {
    let [yaw, pitch, roll, _] = t.rotation;
    let delta = crate::obstacles::placed([0.; 3], [yaw, pitch, roll], 1., path);
    // Clip to a single containing box. Two valid endpoints don't guarantee
    // that a rider can cross the gap between separate build areas.
    let mut reach = 0_f32;
    for area in &bounds.build_areas {
        if !(0..3).all(|i| (area[i]..=area[i + 3]).contains(&t.position[i])) { continue; }
        let mut limit = 1_f32;
        for i in 0..3 {
            if delta[i] == 0. { continue; }
            let edge = if delta[i] > 0. { area[i + 3] } else { area[i] };
            limit = limit.min((edge - t.position[i]) / delta[i]);
        }
        reach = reach.max(limit);
    }
    (reach > 0.).then(|| delta.map(|d| d * reach))
}

fn platform_position(t: &FixtureTransform, path: Point, now: u64) -> Point {
    // (R) 2 m/s, reversing at each end, including the escalator diagonal.
    let leg = ((distance2(path, [0.; 3]).sqrt() * 500.) as u64).max(1);
    let fraction = 1. - (now % (2 * leg)).abs_diff(leg) as f32 / leg as f32;
    std::array::from_fn(|i| t.position[i] + path[i] * fraction)
}

fn move_actor(p: &SavedFixture, point: Point, out: &mut Outcome) -> io::Result<()> {
    move_facing(p, point, p.transform.rotation, out)
}

fn move_facing(p: &SavedFixture, [x, y, z]: Point, orientation: [f32; 4], out: &mut Outcome) -> io::Result<()> {
    out.replies.push(HousingReply::PositionUpdate(PositionUpdate {
        actor_guid: fixture_actor_guid(p.fixture_guid), position: [x, y, z, 1.],
        orientation,
    }).encode_inner()?);
    Ok(())
}

fn reveal(hidden: &mut BTreeSet<u64>, p: &SavedFixture, pos: Point, out: &mut Outcome) {
    // Global.Text 6208: almost invisible until close. (R) Use a tiny distant
    // model and restore full size before contact; keep the saved scale intact.
    let id = p.fixture_guid;
    let distance = distance2(pos, p.transform.position) / p.transform.scale.max(1.).powi(2);
    let scale = if distance > 49. && hidden.insert(id) {
        0.015
    } else if distance <= 36. && hidden.remove(&id) {
        1.
    } else { return };
    out.replies.push(encode_update_scale(fixture_actor_guid(id), p.transform.scale * scale));
}

// Same hsg_block_01 slots and (R) timings as Snowhill's world stones.
const SHRINK: u64 = 900;
const DROP: u64 = 2400;
const RESET: u64 = DROP + 5000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase { Warning, Shrink, Gap }

#[derive(Clone, Debug)]
struct Fall { start: u64, phase: Phase }

impl Fall {
    fn advance(&mut self, actor: u64, now: u64, out: &mut Outcome) -> Option<u64> {
        let age = now.saturating_sub(self.start);
        if age >= RESET {
            reset_stone(actor, out);
            return None;
        }
        if age >= SHRINK && self.phase == Phase::Warning {
            out.replies.push(animation(actor, 104, true));
            if age < DROP { out.replies.push(animation(actor, 2802, false)); }
            self.phase = Phase::Shrink;
        }
        if age >= DROP && self.phase == Phase::Shrink {
            out.replies.push(collidable(actor, false));
            self.phase = Phase::Gap;
        }
        Some(self.start.saturating_add(match self.phase {
            Phase::Warning => SHRINK, Phase::Shrink => DROP, Phase::Gap => RESET,
        }))
    }
}

fn collidable(actor: u64, enabled: bool) -> Vec<u8> {
    let mut packet = Vec::with_capacity(13);
    packet.extend([35, 0, 50, 0]);
    packet.extend(actor.to_le_bytes());
    packet.push(u8::from(enabled));
    packet
}

fn reset_stone(actor: u64, out: &mut Outcome) {
    out.replies.push(collidable(actor, true));
    out.replies.push(animation(actor, 1, true));
}

#[derive(Clone, Debug)]
struct Race {
    course: Arc<[u64]>,
    next: usize,
    start: u64,
    previous: Point,
}

impl Contacts {
    fn start(&mut self, pieces: &Pieces, id: u64, circular: bool, c: &CharacterState, now: u64, out: &mut Outcome) {
        let mut gates: Vec<_> = self.tiles.as_deref().unwrap_or_default().iter()
            .filter_map(|&(guid, kind)| match kind {
                Kind::Gate { circular: ring } if ring == circular => pieces.get(&guid),
                _ => None,
            }).collect();
        // (R) Fixture GUIDs are hashes. Creative instance IDs increase in
        // placement order; use the same stable ordering for owned checkpoints.
        gates.sort_unstable_by_key(|p| (p.item_instance_id, p.fixture_guid));
        if gates.len() < 2 {
            out.replies.push(chat::system("Place at least two checkpoints of the same type."));
            return;
        }
        if gates[0].fixture_guid != id {
            out.replies.push(chat::system("Click the first checkpoint to start the race."));
            return;
        }
        if let Some(old) = self.race.take() { old.light(false, out); }
        let course = gates[1..].iter().map(|p| p.fixture_guid).chain(circular.then_some(id)).collect();
        let race = Race { course, next: 0, start: now, previous: c.position };
        race.light(true, out);
        out.replies.push(chat::system("Go! Pass through the green checkpoint."));
        self.race = Some(race);
        self.race_start = Some(fixture_actor_guid(id));
    }
}

impl Race {
    fn target(&self) -> u64 { self.course[self.next] }

    fn light(&self, on: bool, out: &mut Outcome) {
        // ActorCompositeEffectDefinitions 16561 checkpoint-light-go_loop.
        let actor = fixture_actor_guid(self.target());
        out.replies.push(if on {
            encode_add_composite_effect(actor, 16561, 16561, actor)
        } else {
            encode_remove_composite_effect(actor, 16561)
        });
    }

    fn advance(&mut self, pieces: &Pieces, position: Point, now: u64, out: &mut Outcome) -> bool {
        let Some(gate) = pieces.get(&self.target()) else { return true };
        let t = &gate.transform;
        let from = std::mem::replace(&mut self.previous, position);
        let a = local(t, t.position, from);
        let b = local(t, t.position, position);
        // hsg_checkpoint_01.cdt: between the posts and below the lintel. Only
        // interpolate a short accepted stride, never a teleport across the house.
        let inside = |[x, y, z]: Point| x.abs() <= 1.7 && (-0.15..=3.4).contains(&y) && z.abs() <= 0.69;
        if inside(a) || now <= self.start { return false; }
        if !inside(b) {
            if a[2] * b[2] >= 0. || distance2(from, position) > 64. { return false; }
            let fraction = a[2] / (a[2] - b[2]);
            if !inside(std::array::from_fn(|i| a[i] + fraction * (b[i] - a[i]))) { return false; }
        }
        self.light(false, out);
        out.replies.push(encode_play_composite_effect(fixture_actor_guid(self.target()), 16562, t.position));
        self.next += 1;
        if self.next == self.course.len() {
            let ms = now - self.start;
            out.replies.push(chat::system(&format!("Race finished in {}.{:03} seconds!", ms / 1000, ms % 1000)));
            return true;
        }
        self.light(true, out);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Course {
        config: FixtureConfig,
        bounds: PropertyDefinition,
        pieces: Pieces,
    }

    impl Course {
        fn new(rows: &[(u64, i32, i32, Point)]) -> Self {
            let mut config = FixtureConfig::capture_defaults();
            let mut row = config.rows.remove(0);
            config.rows.clear();
            let mut pieces = Pieces::new();
            for (i, &(id, item, model, position)) in rows.iter().enumerate() {
                // Deliberately disjoint fixture keys, item IDs and actor GUIDs.
                row.fixture_definition_id = 100 + i as i32;
                row.item_definition_id = item;
                row.model_id = model;
                config.rows.push(row.clone());
                pieces.insert(id, SavedFixture {
                    fixture_guid: id, house_guid: 7, placed_by: 9,
                    fixture_definition_id: row.fixture_definition_id,
                    item_instance_id: i as u32 + 1,
                    transform: FixtureTransform { position, ..Default::default() },
                });
            }
            Self {
                pieces, config,
                bounds: PropertyDefinition {
                    property_id: 1, zone_id: 1, name_id: 1, max_fixtures: 100,
                    max_landmarks: 0, build_areas: vec![[-100., -100., -100., 100., 100., 100.]],
                },
            }
        }

        fn lot(&self) -> Lot<'_> {
            Lot { config: &self.config, bounds: &self.bounds, pieces: &self.pieces, house: 7 }
        }

        fn step(&self, contacts: &mut Contacts, p: Point, now: u64) -> Outcome {
            let mut out = Outcome::default();
            contacts.prepare(&self.lot(), &mut out).unwrap();
            contacts.step(&self.pieces, &player(p), now, false, &mut out);
            out
        }

        fn tick(&self, contacts: &mut Contacts, p: Point, now: u64) -> Outcome {
            let mut out = Outcome::default();
            contacts.prepare(&self.lot(), &mut out).unwrap();
            contacts.tick(&self.lot(), &player(p), now, &mut out).unwrap();
            out
        }
    }

    fn player(position: Point) -> CharacterState {
        CharacterState { guid: 42, zone_id: 1, position, rotation: [1., 0., 0.] }
    }

    #[test]
    fn all_released_touch_tiles_trigger_the_right_actor_and_impulse() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content/housing_fixtures.json");
        let shipped = FixtureConfig::load(&path).unwrap();
        let land = |item, height| {
            let row = shipped.row_for_item_definition(item).unwrap();
            let lot = Course::new(&[(10, item, row.model_id, [0.; 3])]);
            let mut contacts = Contacts::default();
            lot.step(&mut contacts, [0., height, 0.], 100)
        };
        for item in (38901..=38908).chain(38917..=38924) {
            assert_eq!(land(item, 0.5).replies, [animation(fixture_actor_guid(10), 1, false)], "sound {item}");
        }
        for item in [16907, 36131] {
            assert_eq!(land(item, 0.047).replies, [animation(42, 3201, false)], "tile {item}");
        }
        for (items, height, velocity) in [
            (&[2929, 8851, 18166][..], 0.29, 15_f32),
            (&[2930, 16887, 18164, 18165], 0.35, 30.),
            (&[2931, 16888, 18161, 18162, 18163], 0.42, 45.),
        ] {
            for &item in items {
                let hit = land(item, height);
                let impulse = hit.replies.iter().find(|p| p.starts_with(&[35, 0, 70, 0])).unwrap();
                assert_eq!(&impulse[12..], &velocity.to_le_bytes(), "spring {item}");
            }
        }
    }
    #[test]
    fn sound_is_per_landing_not_per_report_and_dance_targets_the_player() {
        let lot = Course::new(&[
            (10, 38901, 4154, [0.; 3]), (11, 38924, 4147, [1., 0., 0.]),
            (12, 36131, 1838, [4., 0., 0.]),
        ]);
        let mut s = Contacts::default();
        let key = [0., 0.53, 0.];
        assert!(lot.step(&mut s, [0.; 3], 1).replies.is_empty());
        let hit = lot.step(&mut s, key, 10);
        assert_eq!(hit.replies, [animation(fixture_actor_guid(10), 1, false)]);
        assert_eq!(hit.nearby, hit.replies);
        assert!(lot.step(&mut s, [0., 1., 0.], 20).replies.is_empty());
        assert!(lot.step(&mut s, key, 30).replies.is_empty());
        assert!(lot.step(&mut s, key, 500).replies.is_empty());
        assert_eq!(lot.step(&mut s, [1., 0.5, 0.], 510).replies,
            [animation(fixture_actor_guid(11), 1, false)]);
        assert_eq!(lot.step(&mut s, key, 550).replies, hit.replies);
        let dance = lot.step(&mut s, [4., 0.047, 0.], 650);
        assert_eq!(dance.replies, [animation(42, 3201, false)]);
        assert_eq!(dance.nearby, dance.replies);
    }

    #[test]
    fn rotated_trampoline_uses_mesh_size_and_needs_a_real_departure() {
        let mut lot = Course::new(&[(8, 18163, 3012, [1., 0., 2.])]);
        let t = &mut lot.pieces.get_mut(&8).unwrap().transform;
        t.rotation[0] = std::f32::consts::FRAC_PI_2;
        t.tilt = FixtureTransform::facing(t.rotation);
        t.scale = 2.;
        let mut s = Contacts::default();
        let foot = [-5., 0.89, 2.];
        assert!(lot.step(&mut s, [7., 0.89, 2.], 0).replies.is_empty());
        let hit = lot.step(&mut s, foot, 100);
        assert_eq!(&hit.replies[0][..4], &[35, 0, 70, 0]);
        assert_eq!(&hit.replies[0][12..], &45_f32.to_le_bytes());
        assert_eq!(hit.nearby, [encode_play_composite_effect(42, 16339, foot)]);
        lot.step(&mut s, [-5., 1.3, 2.], 200);
        assert!(lot.step(&mut s, foot, 300).replies.is_empty());
        lot.step(&mut s, [-5., 10., 2.], 1500);
        assert_eq!(lot.step(&mut s, foot, 4800).replies, hit.replies);
        assert_eq!(spring(2067, [0., 0.3, 0.]), Some(10.));
        assert_eq!(spring(3013, [0., 0.35, 0.]), Some(20.));
    }

    #[test]
    fn stone_keeps_its_deadline_after_departure_and_recovers_from_a_late_tick() {
        let lot = Course::new(&[(1, 6858, 1926, [0.; 3]), (2, 7466, 1926, [3., 0., 0.])]);
        let mut s = Contacts::default();
        let actor = fixture_actor_guid(1);
        let foot = [0., 1.5, 0.];
        assert!(s.due(0));
        lot.tick(&mut s, foot, 0);
        assert!(!s.due(500));
        assert_eq!(lot.step(&mut s, foot, 500).replies, [animation(actor, 2801, false)]);
        assert!(lot.step(&mut s, [3., 1.5, 0.], 700).replies.is_empty());
        assert!(!s.due(1399));
        assert!(s.due(1400));
        assert_eq!(lot.tick(&mut s, foot, 3000).replies,
            [animation(actor, 104, true), collidable(actor, false)]);
        assert!(lot.step(&mut s, foot, 4000).replies.is_empty());
        assert_eq!(lot.tick(&mut s, foot, 7900).replies,
            [collidable(actor, true), animation(actor, 1, true)]);
        assert!(lot.step(&mut s, foot, 8100).replies.is_empty());
        assert!(!s.due(9000));
    }

    #[test]
    fn hidden_block_is_viewer_local_and_removal_drops_the_stale_actor() {
        let mut lot = Course::new(&[(4, 10346, 1926, [0.; 3])]);
        let mut a = Contacts::default();
        let mut b = Contacts::default();
        let far = [20., 0., 0.];
        let actor = fixture_actor_guid(4);
        assert_eq!(lot.tick(&mut a, far, 1).replies, [encode_update_scale(actor, 0.015)]);
        assert!(lot.tick(&mut b, [0.; 3], 1).replies.is_empty());
        assert!(lot.step(&mut a, far, 10).replies.is_empty());
        assert_eq!(lot.step(&mut a, [0.; 3], 20).replies, [encode_update_scale(actor, 1.)]);
        lot.step(&mut a, far, 30);
        lot.pieces.clear();
        a.layout_changed();
        assert!(a.due(31));
        assert!(lot.tick(&mut a, [0.; 3], 31).replies.is_empty());
    }

    #[test]
    fn platform_carries_only_a_confirmed_rider_without_moving_the_placement() {
        let mut lot = Course::new(&[(2, 10343, 3111, [0.; 3])]);
        lot.bounds.build_areas[0][5] = 4.;
        let mut s = Contacts::default();
        let p = [0., 0.85, 0.];
        assert!(lot.tick(&mut s, p, 0).relocation.is_none());
        lot.step(&mut s, p, 1);
        let tick = lot.tick(&mut s, p, 100);
        let moved = PositionUpdate::decode(&tick.replies[0][2..]).unwrap();
        assert_eq!(moved.actor_guid, fixture_actor_guid(2));
        assert!((moved.position[2] - 0.2).abs() < 0.001);
        assert_eq!(tick.relocation.unwrap().position, [0., 0.85, moved.position[2]]);
        let away = [4., 0.85, 0.];
        lot.step(&mut s, away, 110);
        assert!(lot.tick(&mut s, away, 200).relocation.is_none());
        let end = lot.tick(&mut s, away, 2000);
        assert_eq!(PositionUpdate::decode(&end.replies[0][2..]).unwrap().position[2], 4.);
        let mut out = Outcome::default();
        s.restore(&lot.pieces, &mut out).unwrap();
        assert_eq!(PositionUpdate::decode(&out.replies[0][2..]).unwrap().position, [0., 0., 0., 1.]);
        assert_eq!(lot.pieces[&2].transform.position, [0.; 3]);
    }

    #[test]
    fn crowded_platforms_prioritize_riders_and_reset_displaced_actors_within_budget() {
        let mut rows: Vec<_> = (1..=99).map(|id| (id, 10343, 3111, [0., 1., 0.])).collect();
        rows.push((100, 10343, 3111, [0.; 3]));
        let lot = Course::new(&rows);
        let mut s = Contacts::default();
        let foot = [0., 0.85, 0.];
        lot.step(&mut s, foot, 0);
        let moving = lot.tick(&mut s, foot, 100);
        assert!(moving.replies.len() <= ACTIVE_PLATFORMS);
        let rider = fixture_actor_guid(100);
        let updates = |out: &Outcome| out.replies.iter()
            .map(|p| PositionUpdate::decode(&p[2..]).unwrap()).collect::<Vec<_>>();
        assert!(updates(&moving).iter().any(|p| p.actor_guid == rider));
        assert!((moving.relocation.unwrap().position[2] - 0.2).abs() < 0.001);
        let away = [0., 2., 0.];
        lot.step(&mut s, away, 101);
        let swapped = lot.tick(&mut s, away, 200);
        assert!(swapped.replies.len() <= 2 * ACTIVE_PLATFORMS);
        assert!(updates(&swapped).iter().any(|p| p.actor_guid == rider && p.position == [0., 0., 0., 1.]));
        let remote = lot.tick(&mut s, [80., 0., 0.], 300);
        assert!(remote.replies.len() <= ACTIVE_PLATFORMS);
        assert!(updates(&remote).iter().all(|p| p.position == [0., 1., 0., 1.]));
        assert!(lot.tick(&mut s, [80., 0., 0.], 400).replies.is_empty());
    }

    #[test]
    fn all_seven_wildlife_models_fidget_without_moving_players_or_the_saved_fixture() {
        for (item, slot) in [(70426,201), (70428,201), (70429,2001), (70430,201),
            (70431,201), (911351,201), (911352,2001)] {
            let lot = Course::new(&[(16, item, 0, [0.; 3])]);
            let mut s = Contacts::default();
            let out = lot.tick(&mut s, [0.; 3], 0);
            let actor = fixture_actor_guid(16);
            assert!(out.replies.contains(&animation(actor, slot, false)), "item {item}");
            let step = lot.tick(&mut s, [0.; 3], 500);
            assert!(step.relocation.is_none() && step.nearby.is_empty());
            if item == 70426 {
                let moved = PositionUpdate::decode(&step.replies.last().unwrap()[2..]).unwrap();
                assert_eq!(moved.actor_guid, actor);
                assert_eq!(moved.position, [0., 0., 0.5, 1.]);
                let left = lot.tick(&mut s, [50., 0., 0.], 1000);
                assert_eq!(PositionUpdate::decode(&left.replies[0][2..]).unwrap().position, [0., 0., 0., 1.]);
            } else { assert!(step.replies.is_empty()); }
            assert_eq!(lot.pieces[&16].transform.position, [0.; 3]);
        }
    }
    #[test]
    fn race_uses_placement_order_requires_every_gate_and_returns_only_for_a_circuit() {
        for circular in [false, true] {
            let item = if circular { 10357 } else { 9118 };
            let a = [0.; 3];
            let b = [5., 0., 0.];
            let c = [10., 0., 0.];
            let lot = Course::new(&[(9, item, 3028, a), (1, item, 3028, b), (7, item, 3028, c)]);
            let mut s = Contacts::default();
            let mut out = Outcome::default();
            s.prepare(&lot.lot(), &mut out).unwrap();
            s.start(&lot.pieces, 1, circular, &player(b), 1, &mut out);
            assert!(lot.step(&mut s, c, 10).replies.is_empty());
            s.start(&lot.pieces, 9, circular, &player(a), 100, &mut out);
            assert!(lot.step(&mut s, c, 150).replies.is_empty());
            assert!(lot.step(&mut s, [5., 0., -2.], 200).replies.is_empty());
            let pass = lot.step(&mut s, [5., 0., 2.], 400);
            assert!(pass.replies.contains(&encode_play_composite_effect(fixture_actor_guid(1), 16562, b)));
            let end = lot.step(&mut s, c, 1100);
            let finish = if circular {
                assert!(!end.replies.contains(&chat::system("Race finished in 1.000 seconds!")));
                s.teleported(a);
                assert!(lot.step(&mut s, a, 1200).replies.is_empty());
                lot.step(&mut s, b, 1300);
                lot.step(&mut s, a, 2100)
            } else { end };
            let time = if circular { "2.000" } else { "1.000" };
            assert!(finish.replies.contains(&chat::system(&format!("Race finished in {time} seconds!"))));
            assert_eq!(s.race_finish.take(), Some(if circular { 2000 } else { 1000 }));
            assert!(lot.step(&mut s, a, 2200).replies.is_empty());
        }
    }
}
