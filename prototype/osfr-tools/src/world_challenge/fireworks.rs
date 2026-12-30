//! Guest of Honor (6LcwfMc16UY, 0:06–1:58). Two concurrent troublemakers,
//! a recoverable stolen rocket, and a separate Light action. Timing, patrols
//! and ranges are reconstructed. Each site owns one rocket until recovered.
use super::{End, SQUEE, Session, Step, Thing, firework_sites::{ROCKETS, lane},
    firework_wire as fx, guid, wire};
use std::collections::BTreeSet;

type Point = [f32; 3];
type Packets = Vec<Vec<u8>>;

// (R) 6LcwfMc16UY: 1/6 with head stars at 16s, running away at 18s.
// Keep a short exit on the surveyed lane, not a third active competitor.
const ESCAPE_MS: u64 = 2_000;

fn distance(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

#[derive(Clone, Debug)]
struct Thief {
    id: u64,
    site: usize,
    at: Point,
    next: usize,
    returning: bool,
    carrying: bool,
    running: bool,
    last: u64,
    hit_at: Option<u64>,
    stunned_until: Option<u64>,
}

impl Thief {
    fn new(instance: i32, site: usize, now: u64) -> Self {
        Self {
            id: guid(instance, 0, ROCKETS.len() + site), site, at: lane(site).0[0],
            next: 1, returning: false, carrying: false, running: false,
            last: now.saturating_add(4_000), hit_at: None, stunned_until: None,
        }
    }

    fn heading(&self) -> Point {
        let p = lane(self.site).0[self.next];
        let len = (p[0] - self.at[0]).hypot(p[2] - self.at[2]);
        [(p[0] - self.at[0]) / len, 0.0, (p[2] - self.at[2]) / len]
    }

    fn spawn(&self, packets: &mut Packets) {
        fx::spawn(self.id, self.at, self.heading(), packets);
    }

    fn release_rocket(&self, packets: &mut Packets) {
        packets.push(fx::unmark_rocket(self.id));
        fx::shine(self.id, false, packets);
    }

    fn remove(&self, packets: &mut Packets) {
        if self.carrying { self.release_rocket(packets); }
        if self.stunned_until.is_some() { fx::stun(self.id, false, packets); }
        packets.push(wire::remove_after(self.id, 0));
    }

    /// No distant off-camera theft. Once warned, the runner follows the
    /// surveyed path and patrols its escape leg until the player catches up.
    fn advance(&mut self, rocket: Option<u64>, player: Point, now: u64, packets: &mut Packets) {
        if let Some(hit) = self.hit_at && hit <= now {
            self.hit_at = None;
            self.stunned_until = Some(hit.saturating_add(fx::FISH_MS));
            fx::movement(self.id, self.at, self.heading(), 0.0, packets);
            fx::stun(self.id, true, packets);
            packets.push(crate::chat::actor_say(self.id, 399514, Some(1)));
        }
        if let Some(end) = self.stunned_until {
            if now < end { return; }
            self.stunned_until = None;
            fx::stun(self.id, false, packets);
            self.last = self.last.max(end);
        }
        if now <= self.last { return; }
        if !self.running {
            self.last = now;
            if distance(player, ROCKETS[self.site]) > 22.0 { return; }
            self.running = true;
            let warning = [399515, 399513, 399511, 399509, 399507, 399515][self.site];
            packets.push(crate::chat::actor_say(self.id, warning, Some(1)));
            fx::movement(self.id, self.at, self.heading(), fx::SPEED, packets);
            return;
        }
        let (points, pickup) = lane(self.site);
        let mut left = (now - self.last) as f32 * fx::SPEED / 1_000.0;
        self.last = now;
        loop {
            let target = points[self.next];
            let length = distance(self.at, target);
            if left < length {
                self.at = std::array::from_fn(|i| self.at[i] + (target[i] - self.at[i]) * (left / length));
                break;
            }
            self.at = target;
            left -= length;
            if self.next == pickup {
                self.returning = false;
                if let Some(rocket) = rocket && !self.carrying {
                    self.carrying = true;
                    packets.push(fx::unmark_rocket(rocket));
                    packets.push(wire::remove_after(rocket, 0));
                    packets.push(fx::mark_rockets([self.id]));
                    fx::shine(self.id, true, packets);
                    packets.push(crate::chat::actor_say(self.id, 399508, Some(2)));
                }
            } else if self.next + 1 == points.len() {
                self.returning = true;
            }
            if self.returning { self.next -= 1; } else { self.next += 1; }
        }
        fx::movement(self.id, self.at, self.heading(), fx::SPEED, packets);
    }
}

#[derive(Clone, Debug)]
pub(super) struct Hunt {
    runners: [Option<Thief>; 2],
    // Recovered carriers are visual only; targeting and pins see only runners.
    leaving: Vec<(Thief, u64)>,
    pub(super) stolen: bool,
    ready_at: u64,
}

impl Hunt {
    pub(super) fn new(instance: i32, now: u64) -> Self {
        Self { runners: [0, ROCKETS.len() - 1].map(|site| Some(Thief::new(instance, site, now))),
            leaving: Vec::new(), stolen: false, ready_at: now }
    }

    pub(super) fn spawn(&self, packets: &mut Packets) {
        for t in self.runners.iter().flatten() { t.spawn(packets); }
    }

    fn carrier(&self, site: usize) -> Option<&Thief> {
        self.runners.iter().flatten().find(|t| t.site == site && t.carrying)
    }

    pub(super) fn nearest(
        &self, things: &[Thing], taken: &BTreeSet<usize>, from: Point,
    ) -> Option<(u64, Point)> {
        things.iter().enumerate().filter(|(i, _)| !taken.contains(i))
            .map(|(i, prop)| self.carrier(i).map_or((prop.guid, prop.position), |t| (t.id, t.at)))
            .min_by(|a, b| distance(a.1, from).total_cmp(&distance(b.1, from)))
    }

    pub(super) fn cleanup(&self, things: &[Thing], taken: &BTreeSet<usize>) -> Packets {
        let mut packets = Vec::new();
        for t in self.runners.iter().flatten() { t.remove(&mut packets); }
        for (t, _) in &self.leaving { t.remove(&mut packets); }
        for (i, thing) in things.iter().enumerate() {
            if !taken.contains(&i) && self.carrier(i).is_none() {
                packets.push(fx::unmark_rocket(thing.guid));
                packets.push(wire::remove_after(thing.guid, 0));
            }
        }
        packets
    }

    fn advance(&mut self, things: &[Thing], player: Point, now: u64, packets: &mut Packets) -> bool {
        self.leaving.retain_mut(|(t, until)| {
            if now >= *until {
                t.remove(packets);
                return false;
            }
            t.advance(None, player, now, packets);
            true
        });
        let mut repin = false;
        for t in self.runners.iter_mut().flatten() {
            let carried = t.carrying;
            t.advance(Some(things[t.site].guid), player, now, packets);
            repin |= !carried && t.carrying;
        }
        self.stolen |= repin;
        repin
    }

    /// A new guard gets a new actor identity; a stale click or missile can
    /// never hit a different site's guard, even in the same run.
    fn retire(&mut self, site: usize, taken: &BTreeSet<usize>, instance: i32, now: u64, packets: &mut Packets) {
        let Some(slot) = self.runners.iter().position(|r| r.as_ref().is_some_and(|t| t.site == site)) else { return };
        let mut t = self.runners[slot].take().unwrap();
        if t.carrying && let Some(end) = t.stunned_until {
            t.release_rocket(packets);
            t.carrying = false;
            t.hit_at = None;
            self.leaving.push((t, end.saturating_add(ESCAPE_MS)));
        } else {
            t.remove(packets);
        }
        let next = (0..ROCKETS.len()).filter(|i| !taken.contains(i)
            && !self.runners.iter().flatten().any(|t| t.site == *i))
            .min_by_key(|i| i.abs_diff(site));
        if let Some(next) = next {
            let t = Thief::new(instance, next, now);
            t.spawn(packets);
            self.runners[slot] = Some(t);
        }
    }
}

impl Session {
    fn firework_end(&self, at: Point, now: u64) -> Option<End> {
        if now >= self.ends_ms { Some(End::TimedOut) }
        else if distance(at, self.giver) > self.reach + self.tuning.abandon_margin { Some(End::Left) }
        else { None }
    }

    pub(super) fn firework_contact(&mut self, target: Option<u64>, at: Point, now: u64) -> Step {
        if let Some(end) = self.firework_end(at, now) { return Step::ended(end); }
        let mut step = Step::default();
        if self.stage == 1 {
            if target.is_none_or(|id| id == SQUEE) && distance(at, self.things[0].position) <= self.tuning.return_range {
                step.packets.push(crate::chat::string_say(SQUEE, 399506));
                return self.progress(0, at, step);
            }
            return step;
        }
        // The crate responds to the second ability, never a click or walk-over.
        if self.stage != 0 { return step; }
        let hunt = self.fireworks.as_mut().unwrap();
        let repin = hunt.advance(&self.things, at, now, &mut step.packets);
        let range = if target.is_some() { self.tuning.click_range } else { self.tuning.touch_range };
        for (i, thing) in self.things.iter().enumerate() {
            if self.taken.contains(&i) { continue; }
            if let Some(t) = hunt.carrier(i) {
                if t.stunned_until.is_none() || target.is_some_and(|id| id != t.id)
                    || distance(at, t.at) > range { continue; }
            } else {
                if target.is_some_and(|id| id != thing.guid) || distance(at, thing.position) > range { continue; }
                step.packets.push(fx::unmark_rocket(thing.guid));
                step.packets.push(wire::remove_with_sparkle(thing.guid));
            }
            self.taken.insert(i);
            hunt.retire(i, &self.taken, self.instance, now, &mut step.packets);
            let step = self.progress(i, at, step);
            if self.stage != 0 {
                // progress already sent the collection stage's cleanup.
                self.fireworks.as_mut().unwrap().leaving.clear();
            }
            return step;
        }
        if repin { step.packets.extend(self.pin_next(at)); }
        step
    }

    pub(crate) fn firework_cast(&mut self, player: u64, slot: u32, target: u64, at: Point, now: u64) -> Step {
        if let Some(end) = self.firework_end(at, now) { return Step::ended(end); }
        let mut step = Step::default();
        let auto = target == 0 || target == player;
        if slot == 1 && self.stage == 2 && self.done == 0 {
            let item = &self.things[0];
            if (auto || target == item.guid) && distance(at, item.position) <= fx::LIGHT_RANGE {
                fx::light(player, item.guid, &mut step.packets);
                let mut lit = self.touch(0, at);
                step.packets.append(&mut lit.packets);
                step.end = lit.end;
            }
            return step;
        }
        if slot != 0 || self.stage != 0 { return step; }
        let hunt = self.fireworks.as_mut().unwrap();
        if now < hunt.ready_at {
            step.packets.push(crate::abilities::build_failure(287));
            return step;
        }
        let repin = hunt.advance(&self.things, at, now, &mut step.packets);
        if let Some(t) = hunt.runners.iter_mut().flatten()
            .filter(|t| (auto || target == t.id) && distance(t.at, at) <= fx::FISH_RANGE)
            .min_by(|a,b| distance(a.at, at).total_cmp(&distance(b.at, at)))
        {
            fx::toss(player, t.id, now, &mut step.packets);
            hunt.ready_at = now.saturating_add(fx::FISH_MS);
            t.hit_at = Some(now.saturating_add((distance(at, t.at) * 25.0).ceil() as u64));
        }
        if repin { step.packets.extend(self.pin_next(at)); }
        step
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use super::super::{Challenges, GUEST_OF_HONOR, Setup, firework_sites::CRATE};

    const CART: Point = [-490.266, 9.608817, 775.985];
    const BACK: Point = [-491.1717, 9.964384, 778.1584];

    pub(crate) fn run() -> Session {
        let games = Challenges::load(&crate::content::bundled_content()).unwrap().unwrap();
        let game = games.get(GUEST_OF_HONOR).unwrap();
        Session::plan(game, games.tuning(), Setup {
            instance: 7, zone_id: 0, giver: CART, recipients: vec![(SQUEE, BACK)], xp: 0,
            now_ms: 1_000, seed: 42, ground: &|_, _| None, blocked: &|_, _| false,
            prop_floor: &|_, _, _| None, flat: true,
        }).unwrap()
    }

    #[test]
    fn the_stolen_firework_is_not_a_ground_pickup_or_a_fish_hit() {
        let mut game = run();
        let guard = guid(7, 0, 6);
        let rocket = game.things[0].guid;
        let mut watch = ROCKETS[0];
        watch[2] += 10.0;
        // A's approach is 7.38 m along the bend, not the straight chord.
        game.tick(0, watch, 5_010);
        let theft = game.tick(0, watch, 6_700);
        assert!(theft.packets.contains(&wire::remove_after(rocket, 0)));
        assert!(theft.packets.contains(&crate::chat::actor_say(guard, 399508, Some(2))));
        assert!(!game.bonus_made(1, 6_700));
        game.click(rocket, ROCKETS[0], 6_705).unwrap();
        game.click(guard, ROCKETS[0], 6_715).unwrap();
        assert_eq!(game.done(), 0);
        let mut high = watch;
        high[1] += 30.0;
        for (target, at) in [(guard, high), (SQUEE, watch), (guid(8, 0, 6), watch)] {
            game.firework_cast(1, 0, target, at, 6_750);
        }
        assert_eq!(game.fireworks.as_ref().unwrap().ready_at, 1_000);
        game.firework_cast(1, 0, guard, watch, 6_800);
        assert!(game.firework_cast(1, 0, guard, watch, 6_900).packets
            .contains(&crate::abilities::build_failure(287)));
        let hit = game.tick(0, watch, 7_300);
        assert!(hit.packets.contains(&crate::chat::actor_say(guard, 399514, Some(1))));
        assert_eq!(game.done(), 0, "must approach to recover");
        let at = game.fireworks.as_ref().unwrap().carrier(0).unwrap().at;
        let recovered = game.click(guard, at, 7_400).unwrap();
        let remove = wire::remove_after(guard, 0);
        let mut detach = Vec::new();
        fx::shine(guard, false, &mut detach);
        fx::stun(guard, false, &mut detach);
        let [unshine, unstun] = detach.as_slice() else { panic!("two effect removals") };
        assert!(recovered.packets.contains(unshine));
        assert!(!recovered.packets.contains(unstun));
        assert!(!recovered.packets.contains(&remove));
        game.click(guard, at, 7_500).unwrap();
        game.tick(0, ROCKETS[0], 7_600);
        assert_eq!(game.done(), 1, "only one logical rocket");
        assert!(!game.bonus_made(1, 7_600), "recovery does not undo theft");
        assert!(!game.cleanup_packets().contains(&wire::remove_after(rocket, 0)));

        for (zone, now, end) in [(7, 7_800, End::Left), (0, 121_000, End::TimedOut)] {
            let mut interrupted = game.clone();
            assert_eq!(interrupted.tick(zone, at, now).end, Some(end));
            let cleanup = interrupted.ending_packets(None, now);
            assert!(cleanup.contains(unstun));
            assert_eq!(cleanup.iter().filter(|p| **p == remove).count(), 1);
        }

        // Finish the other sites before the stun wears off: no old actor
        // survives the transition, even if the normal departure never ticks.
        let mut fast = game.clone();
        let mut cleanup = Vec::new();
        for p in &ROCKETS[1..] {
            cleanup = fast.tick(0, *p, 7_800).packets;
        }
        assert!(cleanup.contains(&remove));
        assert!(!fast.cleanup_packets().contains(&remove));

        // The fish is ready again but a credited actor cannot be hit.
        let attempt = game.firework_cast(1, 0, guard, at, 9_801);
        assert!(!attempt.packets.iter().any(|p| p.starts_with(&[36, 0, 4, 0])));
        let escape = game.tick(0, at, 10_500);
        assert!(escape.packets.contains(unstun));
        assert!(escape.packets.contains(&crate::encounter::wire::speed(guard, fx::SPEED)));
        assert!(!escape.packets.contains(&remove));
        assert!(game.cleanup_packets().contains(&remove));
        assert!(game.tick(0, at, 12_500).packets.contains(&remove));
        assert!(!game.cleanup_packets().contains(&remove));
        assert_eq!(game.done(), 1);
    }

    #[test]
    fn a_missed_recovery_resumes_the_escape_and_can_be_retried() {
        let mut game = run();
        let mut at = ROCKETS[5];
        at[0] += 8.0;
        game.tick(0, at, 5_100);
        game.tick(0, at, 8_100);
        game.firework_cast(1, 0, 0, at, 8_110);
        for now in [8_600, 12_100] {
            let step = game.tick(0, at, now);
            assert!(!step.packets.iter().any(|p| p.starts_with(&[35, 0, 11, 0])),
                "stunning a carrier or missing the recovery must leave its dot");
        }
        let guard = game.fireworks.as_ref().unwrap().carrier(5).unwrap();
        let (target, here) = (guard.id, guard.at);
        game.click(target, here, 12_100).unwrap();
        assert_eq!(game.done(), 0);
        game.firework_cast(1, 0, 1, here, 12_100);
        let recovered = game.tick(0, here, 12_150);
        assert!(recovered.packets.contains(&fx::unmark_rocket(target)));
        assert_eq!(game.done(), 1);
    }

    #[test]
    fn no_theft_and_speed_are_independent_and_light_checks_its_target_and_deadline() {
        let mut game = run();
        assert_eq!(game.challenge.run_spec(0).objectives.iter().map(|g| g.category)
            .collect::<Vec<_>>(), [0, 0, 0, 0, 4, 4, 5]);
        for p in ROCKETS { game.tick(0, p, 2_000); }
        assert_eq!(game.firework_cast(1, 1, 0, CRATE, 2_100).end, None);
        game.click(SQUEE, BACK, 2_200).unwrap();
        let light = game.things[0].guid;
        assert_eq!(game.firework_cast(1, 1, SQUEE, CRATE, 2_300).end, None);
        assert_eq!(game.firework_cast(1, 1, light, ROCKETS[0], 2_400).end, None);
        assert!(game.bonus_made(0, 50_999));
        assert!(!game.bonus_made(0, 51_000));
        assert!(game.bonus_made(1, 51_000));
        assert_eq!(game.firework_cast(1, 1, light, CRATE, 121_000).end, Some(End::TimedOut));
        assert!(game.cleanup_packets().contains(&wire::remove_after(light, 0)));
    }
}
