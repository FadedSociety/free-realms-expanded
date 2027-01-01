//! The AI captains: the ships the server sails beside the player. Each takes the nearest free chest
//! and brings it home to its own pad, and the client shows them as it shows any other ship: the
//! standings row, the flag, the health bar and the chests over the mast. (R) The live AI (Kynapse,
//! `EnableAI` and `NpcCount` in the zone loader) never shipped, so this behaviour follows the
//! videos: "they collect, bank, ram and sink like players".
use super::battle::{self, Aim, Battery, Hull, Mark, Shot};
use super::{
    Arena, Chart, Content, Decal, Deserialize, Salvage, Ship, Tally, Treasure, UPDATE_SHIP_PHYSICS, VecDeque,
    Powers, SPEEDING, WHIRLPOOL_HOLD_MS, collected, destroy_pickup, distance, packet, player_gold,
    refresh_ui, reset_ship, ship_state,
};

/// How often a captain's ship reports: the client flies it on between reports.
const REPORT_MS: u64 = 250;
/// The longest step a captain's clock takes, so a stalled tick cannot jump a ship ashore.
const MAX_STEP_MS: u64 = 500;
/// Far from any player guid: their low nibble is 1, and 0 here sends the standings to the name id
/// (`sub_A62FD0`).
const GUID_BASE: u64 = 0x7000_0000_0000_0000;

/// One seat in `Content::captains`: a name from the client's locale, the ship and the flag.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Captain {
    pub name_id: u32,
    pub ship: String,
    pub flag: String,
}

/// Borrowed once per fleet tick. A power-up is not a chest, and a wreck's cargo is
/// never a respawning X spot.
#[derive(Default)]
pub(super) struct Sea<'a> {
    pub(super) powers: &'a [Option<usize>],
    pub(super) salvage: &'a mut [Salvage],
    pub(super) chart: Chart<'a>,
    pub(super) teleport_grace_ms: u64,
}

/// A captain at sea.
#[derive(Clone, Debug, PartialEq)]
pub struct Bot {
    pub guid: u64,
    /// Its dock slot and standings colour.
    pub slot: u32,
    pub name_id: u32,
    pub ship: Ship,
    flag: Option<Decal>,
    pub(super) at: [f32; 3],
    /// Radians from +z towards +x, as `atan2(dx, dz)`.
    heading: f32,
    /// The X spot or salvage it is after; none sends it home.
    goal: Option<usize>,
    course: Vec<[f32; 3]>,
    /// Keep clear of further entrances until home, even if another ship takes the target.
    teleported: bool,
    pub(super) hold: u32,
    gold: u32,
    stepped_ms: Option<u64>,
    reported_ms: u64,
    unloaded_ms: u64,
    /// The speed it last made, for the balls it fires.
    speed: f32,
    battery: Battery,
    hull: Hull,
    powers: Powers,
    flags: u32,
    down: Option<Down>,
    /// Its kills, streak and pad visit, as the player's.
    pub(super) tally: Tally,
}

/// A captain out of the fight: going down, then back on its pad and held, each until a time.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Down {
    Sinking(u64),
    Refloating(u64),
}

impl Content {
    /// The captains for `place`, each on its own pad after the player's, as many as there are
    /// seats and docks.
    pub fn crew(&self, place: &Arena) -> Vec<Bot> {
        self.crew_after(place, 1)
    }

    /// The captains for `place` with `players` players on the first docks: one on each dock after
    /// theirs, as many as there are seats and docks.
    pub fn crew_after(&self, place: &Arena, players: usize) -> Vec<Bot> {
        let first = u32::try_from(players).unwrap_or(u32::MAX);
        // Each added human takes a captain's dock, not the colour of every
        // remaining captain. Keep short custom crews intact while they fit.
        let remaining = place.docks.len().saturating_sub(players);
        let replaced = self.captains.len().saturating_sub(remaining).min(players.saturating_sub(1));
        let seats = self.captains.iter().skip(replaced).zip(place.docks.iter().skip(players)).zip(first..);
        seats
            .filter_map(|((captain, dock), slot)| {
                let mut ship = self.fleet_ship(&captain.ship)?;
                let flag = self.decals.iter().find(|d| d.alias == captain.flag).cloned();
                ship.flag.clone_from(&captain.flag);
                Some(Bot {
                    guid: GUID_BASE + u64::from(slot) * 16,
                    slot,
                    name_id: captain.name_id,
                    ship,
                    flag,
                    at: dock.bank,
                    heading: 0.0,
                    goal: None,
                    course: Vec::new(),
                    teleported: false,
                    hold: 0,
                    gold: 0,
                    stepped_ms: None,
                    reported_ms: 0,
                    unloaded_ms: 0,
                    speed: 0.0,
                    battery: Battery::default(),
                    hull: Hull { home: true, ..Hull::default() },
                    powers: Powers::default(),
                    flags: 0,
                    down: None,
                    tally: Tally::default(),
                })
            })
            .collect()
    }
}

impl Bot {
    /// Its ship, locked at full health, and its standings row.
    pub fn introduce(&self, content: &Content) -> [Vec<u8>; 3] {
        let colour = content.colours.get(self.slot as usize).map_or("", String::as_str);
        [
            super::create_ship(self.guid, self.slot, self.at, &self.ship, colour),
            super::spawn_state(self.guid, &self.ship),
            super::captain_card(self.guid, self.name_id, self.slot, &self.ship, self.flag.as_ref(), colour),
        ]
    }

    /// What lets the ship go when the player is released.
    pub fn launch(&self) -> Vec<u8> {
        ship_state(self.guid, self.flags, self.hull.health(&self.ship), self.hold)
    }

    /// One tick at `now_ms`: sail for the goal, take what lies in reach out of `chests` (`None`
    /// where one lies free), and bank on the pad.
    pub(super) fn sail(
        &mut self,
        now_ms: u64,
        place: &Arena,
        treasure: &Treasure,
        chests: &mut [Option<u64>],
        grace_ms: u64,
        sea: &mut Sea<'_>,
    ) -> Vec<Vec<u8>> {
        let Some(home) = place.docks.get(self.slot as usize).map(|dock| dock.bank) else {
            return Vec::new();
        };
        let previous_flags = self.flags;
        self.flags = self.powers.flags(now_ms);
        if self.down.is_some() {
            return self.recover(now_ms, home, grace_ms);
        }
        let step_ms = now_ms.saturating_sub(self.stepped_ms.unwrap_or(now_ms)).min(MAX_STEP_MS);
        self.stepped_ms = Some(now_ms);
        let mut out = Vec::new();
        let height = self.ship.physics.get("Height").copied().unwrap_or_default() as f32;
        let next = self.choose(place, chests, sea);
        let goal = next.map(|(i, _)| i);
        let chart = if goal.is_none() || self.teleported {
            Chart { avoid: &place.whirlpools, ..sea.chart }
        } else {
            sea.chart
        };
        let destination = next.map_or(home, |(_, point)| point);
        // Loose cargo can come aboard en route, without ever being the selected goal.
        let return_with_cargo = self.hold > 0 && self.course.is_empty() && !self.hull.home;
        if self.goal != goal || return_with_cargo {
            self.goal = goal;
            chart.plot(self.at, destination, treasure.pickup_radius, height, &mut self.course);
        }
        // Do not cut the last metre off a bend when the next leg is still behind land.
        if let Some((point, rest)) = self.course.split_last()
            && distance(*point, self.at) < 1.0
            && rest.last().is_none_or(|&next| chart.clear(self.at, next, height))
        {
            self.course.pop();
        }
        let (speed, yaw) = match self.course.last().copied() {
            Some(target) => {
                let motion = self.steer(target, step_ms, chart, height);
                // A short step can find shoreline between the longer leg's terrain
                // samples. Once facing the obstruction, replot from the actual hull.
                if step_ms > 0 && motion.0 == 0.0 && motion.1.abs() < f32::EPSILON {
                    chart.plot(self.at, destination, treasure.pickup_radius, height, &mut self.course);
                }
                motion
            }
            None => (0.0, 0.0),
        };
        self.speed = speed;
        if let Some(pool) = place.whirlpools.iter().find(|p| distance(p.vortex, self.at) <= p.radius) {
            let release = now_ms.saturating_add(WHIRLPOOL_HOLD_MS);
            self.at = pool.teleport;
            self.speed = 0.0;
            self.heading = 0.0;
            self.stepped_ms = None;
            self.hull.safe_until = self.hull.safe_until.max(release.saturating_add(sea.teleport_grace_ms));
            self.down = Some(Down::Refloating(release));
            self.teleported = true;
            self.hull.home = false;
            let exit_chart = Chart { avoid: &place.whirlpools, ..sea.chart };
            exit_chart.plot(self.at, destination, treasure.pickup_radius, height, &mut self.course);
            return vec![reset_ship(self.guid, self.at, pool.speed)];
        }
        let capacity = u32::try_from(self.ship.hold_capacity).unwrap_or(0);
        let held = self.hold;
        let mut powered = false;
        for (i, (point, until)) in place.pickups.iter().zip(chests.iter_mut()).enumerate() {
            let power = sea.powers.get(i).copied().flatten().and_then(|at| treasure.power_ups.get(at));
            if until.is_some() || (power.is_none() && self.hold >= capacity)
                || distance(*point, self.at) > treasure.pickup_radius
            {
                continue;
            }
            *until = Some(now_ms.saturating_add(u64::from(treasure.respawn_seconds) * 1000));
            out.push(destroy_pickup(i as u32 + 1, true));
            if let Some(power) = power {
                out.extend(self.powers.take(self.guid, &mut self.hull, power.kind, now_ms, treasure.power_seconds));
                self.flags = self.powers.flags(now_ms);
                powered = true;
            } else {
                self.hold += 1;
                out.push(collected(self.guid, treasure.value));
            }
        }
        for cargo in &mut *sea.salvage {
            self.hold += cargo.take(self.guid, self.at, capacity - self.hold, treasure, &mut out);
        }
        let unload = 1000 / u64::try_from(self.ship.hold_unload_per_second.max(1)).unwrap_or(1);
        let due = now_ms.saturating_sub(self.unloaded_ms) >= unload;
        self.hull.home = distance(home, self.at) <= treasure.bank_radius;
        if self.hull.home {
            self.teleported = false;
        }
        if self.hold > 0 && due && self.hull.home {
            self.hold -= 1;
            self.unloaded_ms = now_ms;
            self.gold = self.gold.saturating_add(treasure.value);
            let row = player_gold(self.guid, self.gold, self.tally.kills, treasure.value);
            out.extend([row, refresh_ui()]);
            out.extend(self.tally.bank(self.guid, treasure.value, self.hold));
        }
        // The home pad repairs, as the player's does.
        let healed = self.hull.damage > 0 && self.hull.home;
        if healed {
            self.hull.damage = 0;
        }
        if self.hold != held || healed || powered || self.flags != previous_flags {
            out.push(self.launch());
        }
        if now_ms.saturating_sub(self.reported_ms) >= REPORT_MS {
            self.reported_ms = now_ms;
            out.push(ship_physics(self.guid, now_ms, (self.heading, yaw), self.at, speed));
        }
        out
    }

    /// Sunk, it waits out the sinking, comes back whole on its pad, and is let go a beat later.
    fn recover(&mut self, now_ms: u64, home: [f32; 3], grace_ms: u64) -> Vec<Vec<u8>> {
        match self.down {
            Some(Down::Sinking(until)) if until <= now_ms => {
                self.at = home;
                self.hull.repair(now_ms.saturating_add(WHIRLPOOL_HOLD_MS + grace_ms));
                self.hull.home = true;
                self.goal = None;
                self.course.clear();
                self.teleported = false;
                self.speed = 0.0;
                self.heading = 0.0;
                self.stepped_ms = None;
                self.down = Some(Down::Refloating(now_ms.saturating_add(WHIRLPOOL_HOLD_MS)));
                super::refloat_ship(self.guid, home, self.ship.health).into()
            }
            Some(Down::Refloating(until)) if until <= now_ms => {
                self.down = None;
                vec![self.launch()]
            }
            _ => Vec::new(),
        }
    }

    /// Whether it is out of the fight.
    pub(super) fn down(&self) -> bool {
        self.down.is_some()
    }

    /// Whether a ball can strike it now.
    pub(super) fn exposed(&self, now_ms: u64) -> bool {
        self.down.is_none() && !self.hull.home && now_ms >= self.hull.safe_until
    }

    /// Cannon and collision damage share the hull and sinking state. Only a ball sparks.
    pub(super) fn strike(
        &mut self,
        damage: i32,
        ball: Option<[f32; 3]>,
        now_ms: u64,
        sink_ms: u64,
        out: &mut Vec<Vec<u8>>,
    ) {
        if let Some(point) = ball {
            let (x, z) = self.heading.sin_cos();
            let side = battle::side_of(self.at, [x, 0.0, z], point);
            out.push(battle::ship_hit(self.guid, damage, side));
        }
        if self.hull.strike(&self.ship, damage) {
            self.hold = 0;
            self.powers = Powers::default();
            self.flags = 0;
            self.down = Some(Down::Sinking(now_ms.saturating_add(sink_ms)));
            // The flag only shows the sinking: the last report's throttle would sail it on, and
            // this tick's report may already have used `now_ms`.
            let stopped = ship_physics(self.guid, now_ms.saturating_add(1), (self.heading, 0.0), self.at, 0.0);
            out.extend([stopped, ship_state(self.guid, battle::SINKING, 0, 0)]);
        } else {
            out.push(self.launch());
        }
    }

    /// Where a gun of the player's aims: the ship and its way.
    pub(super) fn mark(&self) -> Mark {
        let (x, z) = self.heading.sin_cos();
        Mark { at: self.at, velocity: [x * self.speed, 0.0, z * self.speed] }
    }

    /// Aim one broadside at the nearest rival it can engage. A reloading side must not
    /// screen the other one. Keep aiming at the current position so players can dodge.
    pub(super) fn engage(
        &mut self,
        targets: impl Iterator<Item = [f32; 3]>,
        now_ms: u64,
        content: &Content,
        air: (&mut VecDeque<Shot>, &mut u32),
    ) -> Vec<Vec<u8>> {
        if self.down.is_some() {
            return Vec::new();
        }
        let (left, right) = self.battery.loaded(&self.ship, now_ms);
        if left == 0 && right == 0 {
            return Vec::new();
        }
        let (x, z) = self.heading.sin_cos();
        let forward = [x, 0.0, z];
        let reach = content.gunnery.speed * content.gunnery.flight_seconds;
        let nearest = targets.filter_map(|at| {
            let (dx, dz) = (at[0] - self.at[0], at[2] - self.at[2]);
            let range = dx.hypot(dz);
            if !(1.0..=reach).contains(&range) || (dx * x + dz * z).abs() > 0.8 * range {
                return None;
            }
            let side = battle::side_of(self.at, forward, at);
            let ready = if side == 1 { left } else { right };
            (ready != 0).then_some((range, side, at))
        }).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, side, target)) = nearest else { return Vec::new() };
        let aim = Aim {
            owner: self.guid,
            slot: self.slot,
            at: self.at,
            forward,
            velocity: [x * self.speed, 0.0, z * self.speed],
            reload: self.powers.reload(now_ms),
        };
        let mark = [Mark { at: target, velocity: [0.0; 3] }];
        self.battery.fire(side, now_ms, &self.ship, content, (&aim, &mark), air)
    }

    /// With a chest aboard it goes home, as a hold of one is worth banking (R); otherwise it wants
    /// the nearest free chest.
    fn choose(&self, place: &Arena, chests: &[Option<u64>], sea: &Sea<'_>) -> Option<(usize, [f32; 3])> {
        if self.hold > 0 {
            return None;
        }
        let free = place.pickups.iter().zip(chests).enumerate()
            .filter(|(i, (_, until))| until.is_none() && !sea.powers.get(*i).is_some_and(Option::is_some))
            .map(|(i, (&point, _))| (i, point));
        let drops = sea.salvage.iter().filter(|s| s.chests > 0).map(|s| (s.id as usize, s.at));
        let mut nearest = None;
        let mut range = f32::INFINITY;
        for (i, point) in free.chain(drops) {
            if self.goal == Some(i) {
                return Some((i, point));
            }
            let d = distance(point, self.at);
            if d < range {
                nearest = Some((i, point));
                range = d;
            }
        }
        // Prefer gold, but if every X has rolled a power, take one so the spot
        // can respawn. Otherwise the entire fleet can idle for the rest of the match.
        nearest.or_else(|| {
            place.pickups.iter().zip(chests).enumerate()
                .filter(|(_, (_, until))| until.is_none())
                .min_by(|a, b| distance(*a.1.0, self.at).total_cmp(&distance(*b.1.0, self.at)))
                .map(|(i, (&point, _))| (i, point))
        })
    }

    /// Turns towards `target` at the ship's own turn rate and moves on at its own top speed, the
    /// speed the client's own physics reach (a slower report would fight them), slowing while the
    /// bow points away so a chest inside its turning circle is still reached.
    fn steer(&mut self, target: [f32; 3], step_ms: u64, chart: Chart<'_>, height: f32) -> (f32, f32) {
        let seconds = step_ms as f32 / 1000.0;
        let turn = self.ship.gears.first().and_then(|gear| gear.get("MaxAngularSpeed"));
        let turn = (turn.copied().unwrap_or(60.0) as f32).to_radians() * seconds;
        let wanted = (target[0] - self.at[0]).atan2(target[2] - self.at[2]);
        let off = (wanted - self.heading + std::f32::consts::PI)
            .rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        let turned = off.clamp(-turn, turn);
        self.heading += turned;
        let limit = if self.flags & SPEEDING == 0 { "MaxSpeed" } else { "TurboSpeed" };
        let top = self.ship.physics.get(limit).copied().unwrap_or(0.0) as f32;
        // A minimum throttle can circle a tight bend forever (Arctic Bay). While
        // turning, keep the turn radius (travel / turn) within the remaining range.
        let range = distance(target, self.at);
        let travel = if off.abs() > turn {
            (top * seconds).min(range * turn) * off.cos().max(0.0)
        } else {
            (top * seconds).min(range)
        };
        let [x, y, z] = self.at;
        let next = [x + self.heading.sin() * travel, y, z + self.heading.cos() * travel];
        let yaw = if seconds > 0.0 { turned / seconds } else { 0.0 };
        // Turn in place if the turn would cut across land or put the next bend out of sight.
        if !chart.clear(self.at, next, height)
            || (off.abs() > turn && !chart.clear(next, target, height))
        {
            return (0.0, yaw);
        }
        self.at = next;
        let made = if seconds > 0.0 { travel / seconds } else { 0.0 };
        (made, yaw)
    }

    /// The gold it has banked.
    pub fn gold(&self) -> u32 {
        self.gold
    }
}

/// UpdateShipPhysics (16) for a ship the server sails (reader `sub_CA5F90`, handler 00ca6c90): the
/// guid, a flag, a stamp that must rise, the transform as `create_ship` writes it, the velocity,
/// the rate of turn about +y (`sub_FEDC80`), then the vehicle's throttle and steering and a word
/// of bits. The client flies the ship on its own physics between these (full throttle, no
/// steering) and eases it to each one.
fn ship_physics(
    guid: u64,
    stamp: u64,
    (heading, yaw): (f32, f32),
    at: [f32; 3],
    speed: f32,
) -> Vec<u8> {
    let (x, z) = heading.sin_cos();
    let mut body = guid.to_le_bytes().to_vec();
    body.push(0);
    body.extend(stamp.to_le_bytes());
    let throttle = if speed > 0.0 { 1.0 } else { 0.0 };
    let values = [
        z, 0.0, -x, 0.0, 0.0, 1.0, 0.0, 0.0, x, 0.0, z, 0.0, at[0], at[1], at[2], 1.0, x * speed,
        0.0, z * speed, 0.0, yaw, throttle, 0.0,
    ];
    for value in values {
        body.extend(f32::to_le_bytes(value));
    }
    body.extend(0_u32.to_le_bytes());
    packet(UPDATE_SHIP_PHYSICS, &body)
}

#[cfg(test)]
impl Bot {
    /// Puts it somewhere and stops it, for a test.
    pub(super) fn moor(&mut self, at: [f32; 3]) {
        self.at = at;
        self.hull.home = false;
    }
}

#[cfg(test)]
mod tests {
    use super::super::ship_position;
    use super::*;
    use std::path::Path;

    fn content() -> Content {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        Content::load(&dir).unwrap().unwrap()
    }

    /// Every seat takes a dock of its own after the player's, with the client's own names.
    #[test]
    fn the_crew_takes_the_docks_after_the_players() {
        let content = content();
        let place = &content.arenas[0];
        let crew = content.crew(place);
        assert_eq!(crew.len(), 5);
        assert_eq!(crew[0].slot, 1);
        assert_eq!(crew[0].at, place.docks[1].bank);
        // ueexejuOOSo at 558s and z4ndzULrtQg at 62s: the same five named flags.
        let insignia = [
            (427_715_u32, 6028_u32, 0xffa0_e1be_u32), // Baroness Rose, fish skeleton
            (427_712, 6035, 0xff91_afe6), // Jimmy Red Beard, spyglass
            (427_711, 6024, 0xffff_dca0), // Commodore Kraken, crab
            (427_714, 6037, 0xffb4_a0d2), // Mistress Kala Mari, stingray
            (427_713, 6025, 0xffc8_c8c8), // Captain Scurvy, crossed cutlasses
        ];
        for players in 1..=5 {
            for bot in content.crew_after(place, players) {
                let (name, icon, tint) = insignia[bot.slot as usize - 1];
                let [_, _, card] = bot.introduce(&content);
                let at = 20 + bot.ship.key.len();
                assert_eq!(card[at..at + 4], icon.to_le_bytes());
                let tail = card.len() - 12;
                assert_eq!(card[tail..tail + 4], name.to_le_bytes());
                assert_eq!(card[tail + 4..tail + 8], bot.slot.to_le_bytes());
                assert_eq!(card[tail + 8..], tint.to_le_bytes());
            }
        }
        assert!(crew.iter().all(|bot| bot.guid & 0xf == 0));
        let few = Arena { docks: place.docks[..2].to_vec(), ..place.clone() };
        assert_eq!(content.crew(&few).len(), 1, "no dock, no seat");
        let [ship, _, card] = crew[0].introduce(&content);
        assert_eq!(ship[..4], [94, 0, 9, 0]);
        assert_eq!(ship[4..12], crew[0].guid.to_le_bytes());
        assert_eq!(card[..4], [94, 0, 8, 0]);
    }

    /// The report has the size and shape of the client's own: its reader takes the same packet.
    #[test]
    fn a_captains_report_matches_the_clients_own() {
        let out = ship_physics(7, 9, (0.0, 0.5), [1.0, 2.0, 3.0], 20.0);
        assert_eq!(out.len(), 117);
        assert_eq!(out[4 + 97..4 + 101], 0.5_f32.to_le_bytes(), "the turn, after the velocity");
        assert_eq!(ship_position(&out), Some((7, [1.0, 2.0, 3.0])));
        let motion = super::super::ship_motion(&out).unwrap();
        assert_eq!(motion, ([0.0, 0.0, 1.0], [0.0, 0.0, 20.0]));
    }

    /// A captain takes the nearest chest, turns for home and banks it; a chest someone else took
    /// sends it for another.
    #[test]
    fn a_captain_fetches_a_chest_and_banks_it() {
        let content = content();
        let mut place = content.arenas[0].clone();
        let bank = place.docks[1].bank;
        let near = [bank[0] + 100.0, bank[1], bank[2]];
        let far = [bank[0], bank[1], bank[2] + 400.0];
        place.pickups = vec![far, near];
        let mut bot = content.crew(&place).remove(0);
        let mut chests = vec![None, None];
        chests[1] = Some(1_000_000);
        let treasure = &content.treasure;
        let mut now = 1;
        bot.sail(now, &place, treasure, &mut chests, 0, &mut Sea::default());
        assert_eq!(bot.goal, Some(0), "the near one is gone");
        chests[1] = None;
        bot.goal = None;
        bot.sail(now, &place, treasure, &mut chests, 0, &mut Sea::default());
        assert_eq!(bot.goal, Some(1), "the nearest");
        let mut packets = Vec::new();
        while bot.gold == 0 {
            now += 100;
            assert!(now < 120_000, "banked by now");
            packets.extend(bot.sail(now, &place, treasure, &mut chests, 0, &mut Sea::default()));
        }
        let has = |head: [u8; 4]| packets.iter().any(|p| p.starts_with(&head));
        assert!(has([94, 0, 29, 0]), "the chest goes");
        assert!(has([94, 0, 16, 0]), "the ship reports");
        assert!(has([94, 0, 17, 0]), "the hold shows");
        assert_eq!(bot.gold, treasure.value);
        assert_eq!(bot.hold, 0);
    }

    #[test]
    fn a_loaded_captain_sails_around_a_crest_between_route_samples() {
        use crate::terrain::HeightGrid;

        // Shipwreck Cove's row at z=888, with open sea on either side. A 15 m
        // leg misses the crest at x=1016 while a 250 ms Cutlass step clips it.
        let mut grid = HeightGrid::new([1012.0, 884.0], [1018.0, 892.0], 2.0).unwrap();
        for (i, h) in [53.0, 53.4, 53.7, 52.2].into_iter().enumerate() {
            let x = 1012.0 + i as f32 * 2.0;
            grid.add_triangle([[x, h, 884.0], [x, h, 892.0], [x + 1.0, h, 888.0]]);
        }
        let content = content();
        let mut place = content.arenas[0].clone();
        place.pickups.clear();
        place.whirlpools.clear();
        let start = [1013.26996, 53.0, 888.0775];
        place.docks[2].bank = [start[0] + 45.0, start[1], start[2]];
        let mut bot = content.crew(&place).remove(1);
        bot.moor(start);
        bot.hold = 1;
        bot.heading = std::f32::consts::FRAC_PI_2;
        let chart = Chart { grid: Some(&grid), water: 53.6, ..Default::default() };
        let mut sea = Sea { chart, ..Default::default() };
        for tick in 0..80 {
            bot.sail(tick * 250, &place, &content.treasure, &mut [], 0, &mut sea);
            if bot.gold > 0 {
                break;
            }
        }
        assert_eq!(bot.gold, content.treasure.value, "still at {:?}", bot.at);
        assert_eq!(bot.hold, 0);
    }

    #[test]
    fn a_diagonal_avoids_the_peak_between_submerged_cell_edges() {
        let mut grid = crate::terrain::HeightGrid::new([0.0, 0.0], [2.0, 2.0], 2.0).unwrap();
        let a = [0.0, 0.0, 0.0];
        let b = [2.0, 20.0, 2.0];
        grid.add_triangle([a, b, [2.0, 100.0, 0.0]]);
        grid.add_triangle([a, b, [0.0, 100.0, 2.0]]);
        let chart = Chart { grid: Some(&grid), water: 55.5, ..Default::default() };
        assert!(!chart.clear(a, b, 5.0));
        assert!(!chart.clear(b, a, 5.0));
        assert!(Chart { water: 56.0, ..chart }.clear(a, b, 5.0));
    }

    /// It fires only with the player in its guns' arc and reach, from the side that faces them.
    #[test]
    fn a_captain_fires_on_the_beam() {
        let content = content();
        let place = content.arenas[0].clone();
        let mut bot = content.crew(&place).remove(0);
        bot.at = [0.0, 53.6, 0.0];
        let (mut shots, mut next) = (VecDeque::new(), 1);
        let mut fire = |bot: &mut Bot, target: [f32; 3], now: u64| {
            bot.engage(std::iter::once(target), now, &content, (&mut shots, &mut next)).len()
        };
        assert_eq!(fire(&mut bot, [0.0, 53.6, 40.0], 0), 0, "dead ahead");
        assert_eq!(fire(&mut bot, [500.0, 53.6, 0.0], 0), 0, "out of reach");
        let side = bot.ship.cannons.iter().filter(|gun| gun.left).count();
        assert_eq!(fire(&mut bot, [40.0, 53.6, 0.0], 0), side, "the left side, +x");
        assert_eq!(fire(&mut bot, [40.0, 53.6, 0.0], 10), 0, "reloading");
        assert_eq!(fire(&mut bot, [-40.0, 53.6, 0.0], 10), side, "the other side was loaded");
    }

    #[test]
    fn a_captain_uses_repair_turbo_and_rapid_fire_but_loses_them_when_sunk() {
        use super::super::{PowerKind, RAPID_FIRE};
        let content = content();
        let mut place = content.arenas[0].clone();
        let mut bot = content.crew(&place).remove(0);
        let start = [0.0, 53.6, 0.0];
        bot.moor(start);
        bot.hull.damage = 20;
        place.whirlpools.clear();
        place.pickups = vec![start];
        let mut taken = [None];
        for kind in [PowerKind::Repair, PowerKind::Speed, PowerKind::RapidFire] {
            let powers = [Some(content.treasure.power_ups.iter().position(|p| p.kind == kind).unwrap())];
            taken[0] = None;
            let mut sea = Sea { powers: &powers, ..Default::default() };
            bot.sail(100, &place, &content.treasure, &mut taken, 0, &mut sea);
            assert!(taken[0].is_some());
        }
        assert_eq!(bot.launch(), ship_state(bot.guid, SPEEDING | RAPID_FIRE, bot.ship.health, 0));
        let target = [40.0, start[1], 0.0];
        let (mut shots, mut id) = (VecDeque::new(), 1);
        let side = bot.engage(std::iter::once(target), 100, &content, (&mut shots, &mut id)).len();
        let half = (bot.ship.cannons[0].reload_seconds * 500.0) as u64;
        assert!(side > 0);
        assert_eq!(bot.engage(std::iter::once(target), 100 + half, &content, (&mut shots, &mut id)).len(), side);
        // The power remains gone at its own X. Sail for a different, open spot.
        place.pickups.push([0.0, start[1], 100.0]);
        let now = 100 + half + 500;
        bot.sail(now, &place, &content.treasure, &mut [taken[0], None], 0, &mut Sea::default());
        assert!(bot.speed > bot.ship.physics["MaxSpeed"] as f32);
        assert!(bot.speed <= bot.ship.physics["TurboSpeed"] as f32);
        bot.strike(bot.ship.health, None, now, 100, &mut Vec::new());
        let home = place.docks[bot.slot as usize].bank;
        bot.recover(now + 100, home, 0);
        let released = bot.recover(now + 100 + WHIRLPOOL_HOLD_MS, home, 0);
        assert_eq!(released, [ship_state(bot.guid, 0, bot.ship.health, 0)]);
    }

    #[test]
    fn a_captain_closes_on_a_tight_waypoint_abeam() {
        let content = content();
        let mut bot = content.crew(&content.arenas[0]).remove(0);
        let target = [bot.at[0] + 2.0, bot.at[1], bot.at[2]];
        for _ in 0..30 {
            bot.steer(target, 100, Chart::default(), 5.0);
            if distance(bot.at, target) < 1.0 {
                return;
            }
        }
        panic!("orbiting the bend at {:?}", bot.at);
    }

    #[test]
    fn a_near_ship_cannot_screen_an_opponent_on_the_loaded_side() {
        let content = content();
        let mut bot = content.crew(&content.arenas[0]).remove(0);
        bot.at = [0.0, 53.6, 0.0];
        let (mut shots, mut next) = (VecDeque::new(), 1);
        let near = [20.0, 53.6, 0.0];
        let far = [-40.0, 53.6, 0.0];
        let side = bot.ship.cannons.len() / 2;
        let mut salvo = |targets: [[f32; 3]; 2], now| {
            bot.engage(targets.into_iter(), now, &content, (&mut shots, &mut next)).len()
        };
        assert_eq!(salvo([far, near], 0), side);
        assert_eq!(salvo([near, far], 10), side);
        assert_eq!(salvo([near, far], 20), 0);
        assert!(shots.iter().take(side).all(|shot| shot.at[0] > 0.0));
        assert!(shots.iter().skip(side).all(|shot| shot.at[0] < 0.0));
    }

    /// A chest just inside the turning circle is still reached: the ship slows to come round.
    #[test]
    fn a_captain_never_orbits_a_chest() {
        let content = content();
        let mut place = content.arenas[0].clone();
        let mut bot = content.crew(&place).remove(0);
        let abeam = [bot.at[0] + 20.0, bot.at[1], bot.at[2]];
        place.pickups = vec![abeam];
        place.docks[bot.slot as usize].bank = [abeam[0] + 400.0, abeam[1], abeam[2] + 400.0];
        let mut chests = vec![None];
        let mut now = 1;
        while bot.hold == 0 {
            bot.sail(now, &place, &content.treasure, &mut chests, 0, &mut Sea::default());
            now += 50;
            assert!(now < 30_000, "still circling at {:?}", bot.at);
        }
    }

    /// With nothing to fetch it stays on its pad, and a stalled tick moves it no more than a step.
    #[test]
    fn a_captain_waits_at_home_and_never_jumps() {
        let content = content();
        let place = content.arenas[0].clone();
        let mut bot = content.crew(&place).remove(0);
        let mut taken = vec![Some(u64::MAX); place.pickups.len()];
        let home = bot.at;
        let mut sea = Sea::default();
        bot.sail(1, &place, &content.treasure, &mut taken, 0, &mut sea);
        bot.sail(5_000, &place, &content.treasure, &mut taken, 0, &mut sea);
        assert_eq!(bot.at, home);
        let mut free = vec![None; place.pickups.len()];
        bot.sail(5_001, &place, &content.treasure, &mut free, 0, &mut sea);
        bot.sail(60_000, &place, &content.treasure, &mut free, 0, &mut sea);
        let reach = 0.5 * bot.ship.physics["MaxSpeed"] as f32 + 1.0;
        assert!(distance(bot.at, home) <= reach, "{:?}", bot.at);
    }
}
