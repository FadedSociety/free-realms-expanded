//! Cannon fire between ships: the guns a ship carries, the balls in the air and the hulls they
//! strike. The server owns all of it; the client only says which side to fire.
use super::{Chart, Content, Ship, VecDeque, distance, packet, spawn_projectile};

/// ShipHit (23; reader `sub_CA59A0`, handler 00ca64e0).
const SHIP_HIT: u16 = 23;
/// The ship flag that sinks it (`sub_C9E680`: animation 7120 and the sink effect; clearing it
/// plays the idle again).
pub(super) const SINKING: u32 = 0x40;

/// A ball in the air, from `from` at `velocity` since `fired_ms`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shot {
    pub(super) id: u32,
    pub(super) owner: u64,
    from: [f32; 3],
    velocity: [f32; 3],
    fired_ms: u64,
    pub(super) lands_ms: u64,
    /// Where it meets the water.
    pub(super) at: [f32; 3],
    /// How far along its flight hits have been looked for.
    checked_ms: u64,
}

impl Shot {
    /// The same parabola as SpawnProjectile, including the muzzle's height.
    pub(super) fn flown(&mut self, now_ms: u64, gravity: f32) -> Flight {
        let elapsed = |ms: u64| ms.saturating_sub(self.fired_ms) as f32 / 1000.0;
        let position = |s: f32| {
            let mut p: [f32; 3] = std::array::from_fn(|i| self.from[i] + self.velocity[i] * s);
            p[1] -= gravity * s * s * 0.5;
            p
        };
        let end = now_ms.min(self.lands_ms).max(self.checked_ms);
        let start_s = elapsed(self.checked_ms);
        let end_s = elapsed(end);
        self.checked_ms = end;
        Flight {
            from: position(start_s),
            to: position(end_s),
            lift: gravity * (end_s - start_s).powi(2) * 0.5,
        }
    }
}

/// One tick's flight. Compare the first contact along it, not the order of ships in the lobby.
pub(super) struct Flight {
    from: [f32; 3],
    to: [f32; 3],
    lift: f32,
}

impl Flight {
    pub(super) fn at(&self, t: f32) -> [f32; 3] {
        let mut p: [f32; 3] = std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * t);
        p[1] += self.lift * t * (1.0 - t);
        p
    }

    pub(super) fn hull(&self, point: [f32; 3], radius: f32) -> Option<f32> {
        contact(self.from, self.to, point, radius)
    }

    /// Stop at the first bank or placed mesh before `until`. A low island under the arc
    /// isn't a hit; neither is submerged ground under a splash.
    pub(super) fn land(&self, chart: Chart<'_>, until: f32, radius: f32) -> Option<[f32; 3]> {
        if chart.grid.is_none() && chart.objects.is_none() {
            return None;
        }
        let step = chart.grid.map_or(radius.max(1.0), |g| g.cell * 0.5);
        let steps = (distance(self.from, self.to) * until / step).ceil().clamp(1.0, 4096.0) as u32;
        let mut prev = self.from;
        for i in 0..=steps {
            let p = self.at(until * (i as f32 / steps as f32));
            if chart.grid.and_then(|g| g.height_at(p[0], p[2]))
                .is_some_and(|y| y > chart.water && y >= p[1] - radius)
            {
                return Some(p);
            }
            if let Some((mesh, zone)) = chart.objects && radius * 2.0 > 0.1 {
                let bottom = |[x, y, z]: [f32; 3]| [x, (y - radius).max(chart.water.next_up()), z];
                if mesh.segment_blocked(zone, bottom(prev), bottom(p), 0.0, radius * 2.0) {
                    return Some(p);
                }
            }
            prev = p;
        }
        None
    }
}

/// First intersection with a hull's horizontal disc, including a ball already touching it.
pub(super) fn contact(a: [f32; 3], b: [f32; 3], point: [f32; 3], radius: f32) -> Option<f32> {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let (x, z) = (point[0] - a[0], point[2] - a[2]);
    let outside = x * x + z * z - radius * radius;
    if outside <= 0.0 {
        return Some(0.0);
    }
    let toward = x * dx + z * dz;
    let discriminant = toward * toward - (dx * dx + dz * dz) * outside;
    if toward <= 0.0 || discriminant < 0.0 {
        return None;
    }
    let t = outside / (toward + discriminant.sqrt());
    (t <= 1.0).then_some(t)
}

/// A hull at the end of a fleet step, before any collision damage is applied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Target {
    pub(super) guid: u64,
    pub(super) slot: usize,
    pub(super) at: [f32; 3],
    pub(super) radius: f32,
    pub(super) health: i32,
}

impl Target {
    pub(super) fn new(guid: u64, slot: u32, at: [f32; 3], ship: &Ship) -> Self {
        Self { guid, slot: slot as usize, at, radius: ship.hit_radius, health: ship.health }
    }

    /// Sweep the *relative* motion. A ship moving away, resting against another hull,
    /// or merely reporting a throttle without moving cannot score a ram. Credit the
    /// larger approach along the contact normal, not the first slot in the lobby.
    pub(super) fn ram(
        self,
        other: Self,
        starts: &[[f32; 3]],
        seconds: f32,
        chart: Chart<'_>,
        height: f32,
    ) -> Option<(Self, Self, f32)> {
        let (a, b) = (starts[self.slot], starts[other.slot]);
        let radius = self.radius + other.radius;
        let start = [b[0] - a[0], 0.0, b[2] - a[2]];
        let end = [other.at[0] - self.at[0], 0.0, other.at[2] - self.at[2]];
        let t = contact(start, end, [0.0; 3], radius)?;
        if t == 0.0 || radius <= 0.0 {
            return None;
        }
        let dx = (start[0] + t * (end[0] - start[0])) / radius;
        let dz = (start[2] + t * (end[2] - start[2])) / radius;
        let approach = |from: [f32; 3], to: [f32; 3]| {
            ((to[0] - from[0]) * dx + (to[2] - from[2]) * dz) / seconds
        };
        let first = approach(a, self.at);
        let second = approach(other.at, b);
        let point = |from: [f32; 3], to: [f32; 3]| {
            std::array::from_fn(|i| from[i] + t * (to[i] - from[i]))
        };
        if first + second <= 0.0 || !chart.clear(point(a, self.at), point(b, other.at), height) {
            return None;
        }
        let speed = first.max(second).min(first + second);
        Some(if first >= second { (self, other, speed) } else { (other, self, speed) })
    }
}

/// A ship a gun can swing to: where it is, and how fast it moves if the gunner leads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Mark {
    pub(super) at: [f32; 3],
    pub(super) velocity: [f32; 3],
}

/// (R) How far a gun swings off the beam, as the cosine of the angle: about 53 degrees. The live
/// cannon config carried this as AutoFireMinAngle and AutoFireMaxAngle, with AutoFireRadius (here
/// the ball's reach) and AutoFireLeadTime, so its guns laid themselves.
const SWING: f32 = 0.6;
/// (R) The shortest flight a laid gun takes.
const MIN_FLIGHT: f32 = 0.4;

/// Where a gun at `from` firing along `out_of_side` puts its ball: the nearest mark in its arc and
/// reach, led by the flight, as the landing point and the flight. `None` fires straight out.
fn lay(
    from: [f32; 3],
    out_of_side: [f32; 2],
    (speed, flight): (f32, f32),
    marks: &[Mark],
) -> Option<([f32; 2], f32)> {
    let reach = speed * flight;
    let bearing = |x: f32, z: f32| {
        let (dx, dz) = (x - from[0], z - from[2]);
        let range = dx.hypot(dz);
        let on_side = dx * out_of_side[0] + dz * out_of_side[1];
        (range > 1.0 && range <= reach && on_side >= SWING * range).then_some(range)
    };
    marks.iter().filter_map(|mark| {
        let range = bearing(mark.at[0], mark.at[2])?;
        let time = (range / speed).max(MIN_FLIGHT).min(flight);
        let x = mark.at[0] + mark.velocity[0] * time;
        let z = mark.at[2] + mark.velocity[2] * time;
        // A lead cannot swing the gun through its own ship or past its reach.
        bearing(x, z)?;
        Some((range, ([x, z], time)))
    }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, aim)| aim)
}

/// Who fires, from where, and how it moves: the bow is flat and of length 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Aim {
    pub(super) owner: u64,
    pub(super) slot: u32,
    pub(super) at: [f32; 3],
    pub(super) forward: [f32; 3],
    pub(super) velocity: [f32; 3],
    /// The share of `reload_seconds` a side takes: rapid fire halves it.
    pub(super) reload: f32,
}

/// One ship's guns: when each is loaded again, in the ship's order (one past the end is loaded),
/// and when each side's crew (right, left) has finished the guns it has been given.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Battery {
    pub(super) reloads: Vec<u64>,
    crews: [u64; 2],
}

impl Battery {
    /// `side` fires (1 left, 2 right, 5 both): every loaded gun there sends a ball at the nearest
    /// of `marks` in its arc, or straight out to land on the water `flight_seconds` on, and its
    /// side's crew takes it next, so a side reloads in `reload_seconds` however long the button
    /// stays down. The client's pool (`ProjectileMax`) bounds the balls in the air; a gun past it
    /// keeps its ball.
    pub(super) fn fire(
        &mut self,
        side: u32,
        now_ms: u64,
        ship: &Ship,
        content: &Content,
        (aim, marks): (&Aim, &[Mark]),
        (shots, next_shot): (&mut VecDeque<Shot>, &mut u32),
    ) -> Vec<Vec<u8>> {
        let zone = |key: &str| content.zone_config.get(key).copied().unwrap_or(0.0);
        let gravity = zone("Gravity") as f32;
        let water = zone("WaterLevel") as f32;
        let model = (zone("ProjectileModelId") as u32, content.gunnery.ball_scale);
        let flight = content.gunnery.flight_seconds;
        let most = zone("ProjectileMax") as usize;
        let per_side = (ship.cannons.len() / 2).max(1) as f32;
        let [fx, _, fz] = aim.forward;
        self.reloads.resize(ship.cannons.len(), 0);
        let mut out = Vec::new();
        for (gun, ready) in ship.cannons.iter().zip(&mut self.reloads) {
            if *ready > now_ms || (gun.left && side == 2) || (!gun.left && side == 1) {
                continue;
            }
            if shots.len() >= most {
                break;
            }
            let crew = &mut self.crews[usize::from(gun.left)];
            let turn = (gun.reload_seconds * aim.reload * 1000.0 / per_side) as u64;
            *crew = (*crew).max(now_ms).saturating_add(turn);
            *ready = *crew;
            // The ship's frame: the left is the bow turned a quarter (the rows `create_ship` writes).
            let [ox, oy, oz] = gun.offset;
            let at = aim.at;
            let from = [at[0] + fz * ox + fx * oz, at[1] + oy, at[2] - fx * ox + fz * oz];
            let sign = if gun.left { 1.0 } else { -1.0 };
            let laid = lay(from, [fz * sign, -fx * sign], (gun.speed, flight), marks);
            let (vx, vz, time) = match laid {
                Some(([x, z], time)) => ((x - from[0]) / time, (z - from[2]) / time, time),
                None => (
                    aim.velocity[0] + fz * sign * gun.speed,
                    aim.velocity[2] - fx * sign * gun.speed,
                    flight,
                ),
            };
            // Up just enough to meet the water as the flight ends.
            let vy = (water - from[1]) / time + gravity * time / 2.0;
            let id = *next_shot;
            *next_shot = next_shot.wrapping_add(1).max(1);
            let velocity = [vx, vy, vz];
            let ball = (from, velocity, gravity);
            out.push(spawn_projectile(id, aim.slot, &gun.name, model, ball));
            shots.push_back(Shot {
                id,
                owner: aim.owner,
                from,
                velocity,
                fired_ms: now_ms,
                lands_ms: now_ms.saturating_add((time * 1000.0) as u64),
                at: [from[0] + vx * time, water, from[2] + vz * time],
                checked_ms: now_ms,
            });
        }
        out
    }

    /// The loaded guns as left and right masks.
    pub(super) fn loaded(&self, ship: &Ship, now_ms: u64) -> (u32, u32) {
        let (mut left, mut right) = (0, 0);
        for (index, gun) in ship.cannons.iter().enumerate() {
            if self.reloads.get(index).is_none_or(|ready| *ready <= now_ms) {
                *(if gun.left { &mut left } else { &mut right }) |= gun.bit;
            }
        }
        (left, right)
    }
}

/// What a ship has taken: the damage counts up from a full hull, so a new ship needs no setup.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Hull {
    pub(super) damage: i32,
    pub(super) sunk: bool,
    pub(super) home: bool,
    /// No ball counts until then: the grace after a respawn.
    pub(super) safe_until: u64,
}

impl Hull {
    /// Health left in `ship`.
    pub(super) fn health(&self, ship: &Ship) -> i32 {
        (ship.health - self.damage).max(0)
    }

    /// A ball strikes: true if that sank it.
    pub(super) fn strike(&mut self, ship: &Ship, damage: i32) -> bool {
        self.damage = self.damage.saturating_add(damage);
        self.sunk = self.health(ship) == 0;
        self.sunk
    }

    /// Whole again, with the respawn's grace.
    pub(super) fn repair(&mut self, safe_until: u64) {
        *self = Self { safe_until, ..Self::default() };
    }
}

/// ShipHit: the ship, the damage (0 is ignored), the side struck (1 left, 2 right: where the sparks
/// show, `sub_C9BEE0`) and 1 for a ball.
pub(super) fn ship_hit(guid: u64, damage: i32, side: u32) -> Vec<u8> {
    let mut body = guid.to_le_bytes().to_vec();
    body.extend(u32::try_from(damage).unwrap_or(0).to_le_bytes());
    body.extend(side.to_le_bytes());
    body.extend(1_u32.to_le_bytes());
    packet(SHIP_HIT, &body)
}

/// Which side of a ship at `at` with bow `forward` lies towards `ball`: 1 left, 2 right.
pub(super) fn side_of(at: [f32; 3], forward: [f32; 3], ball: [f32; 3]) -> u32 {
    let [fx, _, fz] = forward;
    if (ball[0] - at[0]) * fz - (ball[2] - at[2]) * fx >= 0.0 { 1 } else { 2 }
}

/// The seconds a sinking takes and the grace after a respawn, in milliseconds.
pub(super) fn sinking_ms(content: &Content) -> (u64, u64) {
    let zone = |key: &str| content.zone_config.get(key).copied().unwrap_or(0.0);
    let sink = zone("MaxSinkingTime") + zone("RespawnTime");
    ((sink * 1000.0) as u64, (zone("InvincibleAfterRespawnTime") * 1000.0) as u64)
}
