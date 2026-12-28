//! The Snowhill invasion is a public field event, not a per-player minigame.
//! One writer publishes a hit or a chest receipt only after the player transaction commits.
use std::collections::BTreeMap;

pub const BOSS: u64 = 9_500_000_724;
pub const CHEST: u64 = 100_000_095_467;
// 2fhn8kePbKQ 354/510/1254/2154; NJHypBoFXY4 0/156/186/198/294.
// (R) Quarter-hour alignment, end of the ordinary attack, failure deadline,
// health, throw recovery and chest lifetime are reconstructed, not a fixed win time.
const PERIOD: u64 = 900_000;
const ENTRANCE: u64 = 156_000;
const ATTACK: u64 = 300_000;
const THEFT: u64 = ATTACK - ENTRANCE;
const COLLAPSE: u64 = 4_000;
pub const MAX_HP: u32 = 100;

pub(crate) fn attacking(unix_ms: u64) -> bool {
    unix_ms % PERIOD < ATTACK
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Boss {
    pub age_ms: u64,
    pub hp: u32,
    pub last_hit_age_ms: Option<u64>,
    pub end_age_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Scene {
    pub(crate) run: u64,
    pub(crate) boss: Option<Boss>,
    pub(crate) chest: Option<Boss>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Access {
    pub(crate) claim: Option<(u64, bool)>,
    pub(crate) hit: Option<(u64, u64)>,
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Hit { run: u64, age: u64 },
    Claim { run: u64 },
}

#[derive(Clone, Debug, PartialEq)]
struct Defense {
    run: u64,
    hp: u32,
    last: u64,
    // Next legal throw per character. On victory remove each paid participant;
    // reconnecting changes the session id but not the receipt.
    participants: BTreeMap<u64, u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snowfall {
    defenses: BTreeMap<i32, Defense>,
    last_tick: Option<u64>,
}

impl Snowfall {
    /// A warning reaches even a private house (ILiNEcTn-XI 162). Do not replay
    /// it on login, server startup mid-attack or a jump over an entire attack.
    pub fn advance(&mut self, unix_ms: u64, running: bool) -> Option<Vec<u8>> {
        let before = self.last_tick.replace(unix_ms);
        if !running {
            self.defenses.clear();
            return None;
        }
        let run = unix_ms / PERIOD;
        self.defenses.retain(|_, d| d.run == run);
        (before.is_some_and(|old| old / PERIOD < run) && unix_ms % PERIOD < 5_000)
            .then(|| crate::chat::actor_say(0, 423066, Some(0)))
    }

    fn defense(&self, instance: i32, run: u64) -> Option<&Defense> {
        self.defenses.get(&instance).filter(|d| d.run == run)
    }

    pub fn scene(&self, instance: i32, unix_ms: u64) -> Scene {
        let Some(age) = (unix_ms % PERIOD).checked_sub(ENTRANCE) else { return Scene::default() };
        if age >= THEFT + 64_000 { return Scene::default(); }
        let run = unix_ms / PERIOD;
        let defense = self.defense(instance, run);
        let hp = defense.map_or(MAX_HP, |d| d.hp);
        let last_hit_age_ms = defense.map(|d| d.last);
        let end_age_ms = if hp == 0 { last_hit_age_ms } else { (age >= THEFT).then_some(THEFT) };
        let boss = Boss { age_ms: age / 100 * 100, hp, last_hit_age_ms, end_age_ms };
        let elapsed = end_age_ms.map_or(0, |end| age.saturating_sub(end));
        if elapsed < if hp == 0 { COLLAPSE } else { 7_000 } {
            Scene { run, boss: Some(boss), chest: None }
        } else if hp == 0 && elapsed < COLLAPSE + 60_000 {
            Scene { run, boss: None, chest: Some(Boss { age_ms: end_age_ms.unwrap(), ..boss }) }
        } else {
            Scene::default()
        }
    }

    pub fn access(
        &self, instance: i32, character: u64, unix_ms: u64, now: u64,
        known: &std::collections::BTreeSet<u64>,
    ) -> Access {
        let scene = self.scene(instance, unix_ms);
        let entry = self.defense(instance, scene.run).and_then(|d| d.participants.get(&character));
        let hit = scene.boss.filter(|b| b.end_age_ms.is_none() && known.contains(&BOSS)
            && entry.is_none_or(|due| *due <= now)).map(|_| (scene.run, unix_ms % PERIOD - ENTRANCE));
        let claim = scene.chest.filter(|_| known.contains(&CHEST)).map(|_| (scene.run, entry.is_some()));
        Access { hit, claim }
    }

    /// The gateway serializes access, player commit and publish without yielding.
    pub fn publish(&mut self, instance: i32, character: u64, now: u64, action: Action) {
        match action {
            Action::Hit { run, age } => {
                let fresh = || Defense { run, hp: MAX_HP, last: age, participants: BTreeMap::new() };
                let d = self.defenses.entry(instance).or_insert_with(fresh);
                if d.run != run { *d = fresh(); }
                d.hp -= 1;
                d.last = age;
                d.participants.insert(character, now.saturating_add(500));
            }
            Action::Claim { run } => {
                if let Some(d) = self.defenses.get_mut(&instance).filter(|d| d.run == run) {
                    d.participants.remove(&character);
                }
            }
        }
    }
}
