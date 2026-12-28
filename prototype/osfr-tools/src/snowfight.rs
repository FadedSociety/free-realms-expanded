//! Calvin Coldcastle's Snowball Fighting. Matchmaking queue 51, not activity
//! 369 (queue parameter) or a public Snowhill challenge. The World owns one
//! clock and lends the match to each staged session, as for hosted soccer.
//! Fanbyte Snowball Fighting; recordings H_KE9TDWTU4, 6mlYpIzNXhM, 9clzUZgtV5E.
use bar::Aura;

pub(crate) mod bar;
pub mod field;
pub(crate) mod hud;
pub mod line;

/// Local quest bridge, not a recovered MiniGameData row.
pub const GAME: u32 = 733;
pub const CALVIN: u64 = 9_500_000_732;
pub const QUEUE: u32 = 51;
pub const TARGET: u32 = 80;
pub const ZONE: u32 = 59_051; // (R) separate instances of the supplied sh_snowball_battle
// (R) Times from the shield and ice overlays, charge expiry and rate of fire.
pub const RANGE: u16 = 30;
pub const SPEED: f32 = 40.;
pub const BASIC_MS: u64 = 900;
pub const SPECIAL_MS: u64 = 8000;
pub const SHIELD_MS: u64 = 10000;
pub const RECAST_MS: u64 = 60000;
pub const AMMO_MS: u64 = 45000;
pub const FREEZE_MS: u64 = 5000;
pub(crate) const PILE: u64 = 95_100_000_001;
pub(crate) const REFEREE: u64 = PILE + 4;
pub(crate) const EXIT: u64 = PILE + 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Team { Blue, Red }

impl Team {
    pub fn index(self) -> usize { self as usize }
    pub fn other(self) -> Team { if self == Team::Blue { Team::Red } else { Team::Blue } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special { Power, Freezing }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase { Loading, Starting(u64), Playing, Won(Team), Abandoned }

#[derive(Clone, Copy, Debug)]
pub(crate) struct Fighter {
    pub guid: u64,
    pub team: Team,
    pub seat: usize,
    pub position: [f32; 3],
    pub loaded: bool,
    pub ready: [u64; 3],
    pub shield: u64,
    pub frozen: u64,
    pub ammo: Option<(Special, u8, u64)>,
    pub landing: Option<[f32; 3]>,
    recover: u64,
}

#[derive(Clone, Copy, Debug)]
struct Ball {
    from: u64,
    origin: [f32; 3],
    target: u64,
    due: u64,
    kind: Option<Special>,
}

#[derive(Clone, Debug)]
pub struct Match {
    pub id: u32,
    pub(crate) phase: Phase,
    pub(crate) players: Vec<Fighter>,
    pub(crate) score: [u32; 2],
    load_deadline: u64,
    shots: Vec<Ball>,
}

pub(crate) fn near(a: [f32; 3], b: [f32; 3], range: f32) -> bool {
    distance2(a, b) <= range * range
}

fn distance2(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.into_iter().zip(b).map(|(x,y)| (x-y).powi(2)).sum()
}

impl Match {
    pub fn new(id: u32, roster: &[(u64, Team)], now: u64) -> Option<Self> {
        let mut players = Vec::with_capacity(roster.len());
        let mut sizes = [0; 2];
        for &(guid, team) in roster {
            let seat = sizes[team.index()];
            if guid == 0 || seat >= 2 || players.iter().any(|p: &Fighter| p.guid == guid) { return None; }
            sizes[team.index()] += 1;
            players.push(Fighter {
                guid, team, seat, position: field::spawn(team, seat), loaded: false,
                ready: [0; 3], shield: 0, frozen: 0, ammo: None, landing: None, recover: 0,
            });
        }
        if sizes[0] == 0 || sizes[0] != sizes[1] { return None; }
        Some(Self { id, players, phase: Phase::Loading, score: [0; 2],
            shots: Vec::new(), load_deadline: now.saturating_add(60_000) })
    }

    pub fn members(&self) -> impl Iterator<Item = u64> + '_ { self.players.iter().map(|p| p.guid) }
    pub fn seated(&self, guid: u64) -> bool { self.members().any(|id| id == guid) }
    pub fn all_settled(&self) -> bool { self.players.is_empty() }
    pub(crate) fn player(&self, guid: u64) -> Option<&Fighter> { self.players.iter().find(|p| p.guid == guid) }
    pub(crate) fn player_mut(&mut self, guid: u64) -> Option<&mut Fighter> {
        self.players.iter_mut().find(|p| p.guid == guid)
    }

    pub fn release(&mut self, guid: u64) {
        let Some(index) = self.players.iter().position(|p| p.guid == guid) else { return };
        let gone = self.players.remove(index);
        self.shots.retain(|s| s.target != guid && s.from != guid);
        if !matches!(self.phase, Phase::Won(_)) && (self.phase != Phase::Playing
            || !self.players.iter().any(|p| p.team == gone.team)) {
            self.phase = Phase::Abandoned;
        }
    }

    pub(crate) fn loaded(&mut self, guid: u64, now: u64) {
        if self.phase != Phase::Loading || now >= self.load_deadline { return; }
        if let Some(player) = self.player_mut(guid) { player.loaded = true; }
        if self.players.iter().all(|p| p.loaded) { self.phase = Phase::Starting(now.saturating_add(3000)); }
    }

    pub(crate) fn collect(&mut self, guid: u64, pile: u64, now: u64) -> bool {
        if self.phase != Phase::Playing { return false; }
        let Some(&(kind, at)) = field::PILES.get(pile.wrapping_sub(PILE) as usize) else { return false };
        let Some(player) = self.player_mut(guid) else { return false };
        if now < player.frozen || !near(player.position, at, 4.) { return false; }
        player.ammo = Some((kind, 2, now.saturating_add(AMMO_MS)));
        true
    }

    /// 36/10 is an intent, not proof of a hit. Only opposing players in this
    /// match, in reach and not behind one of the six authored forts, count.
    pub(crate) fn cast(&mut self, guid: u64, slot: i32, target: u64, now: u64) -> bool {
        if self.phase != Phase::Playing || !(0..=2).contains(&slot) { return false; }
        let Some(&actor) = self.player(guid) else { return false };
        if actor.shield > now || actor.frozen > now || actor.ready[slot as usize] > now { return false; }
        if slot == 1 {
            let player = self.player_mut(guid).unwrap();
            player.shield = now.saturating_add(SHIELD_MS);
            player.ready[1] = now.saturating_add(RECAST_MS);
            return true;
        }
        let Some(peer) = self.player(target) else { return false };
        let d2 = distance2(actor.position, peer.position);
        if peer.team == actor.team || peer.shield > now || d2 > f32::from(RANGE).powi(2)
            || !field::clear(actor.position, peer.position) { return false; }
        let actor = self.player_mut(guid).unwrap();
        let kind = if slot == 2 {
            let Some((kind, left, end)) = actor.ammo.filter(|&(_, _, end)| now < end) else { return false };
            actor.ammo = (left > 1).then_some((kind, left - 1, end));
            Some(kind)
        } else { None };
        actor.ready[slot as usize] = now.saturating_add(if slot == 0 { BASIC_MS } else { SPECIAL_MS });
        let due = now.saturating_add((d2.sqrt() * 1000. / SPEED).ceil() as u64);
        let shot = Ball { from: guid, origin: actor.position, target, due, kind };
        let index = self.shots.partition_point(|s| s.due <= due);
        self.shots.insert(index, shot);
        true
    }

    pub(crate) fn broadcast(&self, out: &mut Vec<(u64, Vec<u8>)>, packet: Vec<u8>) {
        let mut viewers = self.players.iter().filter(|p| p.loaded);
        let Some(first) = viewers.next() else { return };
        for other in viewers { out.push((other.guid, packet.clone())); }
        out.push((first.guid, packet));
    }

    /// One clock, including all in-flight shots. First impact to 80 ends
    /// scoring; readiness, sharing an instance or sending GameOver never do.
    pub fn watch(&mut self, now: u64) -> Vec<(u64, Vec<u8>)> {
        let mut out = Vec::new();
        match self.phase {
            Phase::Loading if now >= self.load_deadline => self.phase = Phase::Abandoned,
            Phase::Starting(at) if now >= at => self.phase = Phase::Playing,
            _ => {}
        }
        if self.phase != Phase::Playing { return out; }
        while self.shots.first().is_some_and(|s| s.due <= now) {
            let ball = self.shots.remove(0);
            let victim = self.player_mut(ball.target).unwrap();
            if victim.shield > ball.due || !field::clear(ball.origin, victim.position) { continue; }
            let team = victim.team.other();
            if ball.kind == Some(Special::Freezing) {
                victim.frozen = ball.due.saturating_add(FREEZE_MS);
                self.broadcast(&mut out, bar::visual(ball.target, Aura::Freeze, true));
            } else {
                let power = ball.kind == Some(Special::Power);
                let landing = field::pushed(ball.origin, victim.position, if power { 5. } else { 1. });
                victim.landing = Some(landing);
                victim.position = landing;
                victim.recover = ball.due.saturating_add(if power { 1400 } else { 800 });
            }
            for packet in bar::impact(ball.target, ball.kind) { self.broadcast(&mut out, packet); }
            self.score[team.index()] += 1;
            let hits = self.score[team.index()];
            for packet in hud::score(team, hits) { self.broadcast(&mut out, packet); }
            if hits == TARGET {
                self.phase = Phase::Won(team);
                self.shots.clear();
                break;
            }
        }
        let ended = self.phase != Phase::Playing;
        for i in 0..self.players.len() {
            let p = self.players[i];
            if p.shield != 0 && (ended || now >= p.shield) {
                self.players[i].shield = 0;
                self.broadcast(&mut out, bar::visual(p.guid, Aura::Shield, false));
            }
            if p.frozen != 0 && (ended || now >= p.frozen) {
                self.players[i].frozen = 0;
                self.broadcast(&mut out, bar::visual(p.guid, Aura::Freeze, false));
            }
            if p.recover != 0 && (ended || now >= p.recover) {
                self.players[i].recover = 0;
                self.broadcast(&mut out, bar::recover(p.guid));
            }
            if ended || p.ammo.is_some_and(|(_,_,at)| now >= at) { self.players[i].ammo = None; }
        }
        out
    }
}

pub(crate) struct Projectile {
    pub model: &'static [u8],
    pub motion: i32,
    pub reaction: i32,
    pub impact: i32,
    pub trail: i32,
    pub cooldown_ms: i32,
}

// Arena reactions come only from a confirmed hit, never a shielded throw.
const SNOWBALL: Projectile = Projectile {
    model: b"snowball.adr",
    motion: 0,
    reaction: 0,
    impact: 0,
    trail: 15329,
    cooldown_ms: 500,
};

pub fn pond_launch(caster: u64, target: u64, now: u64, range: u16) -> Vec<u8> {
    let pond = Projectile { motion: 1101, reaction: 1402, impact: 5236, ..SNOWBALL };
    projectile(caster, target, now, crate::power_ups::SLOT, f32::from(range), pond)
}

pub(crate) fn launch(caster: u64, target: u64, now: u64, slot: i32, range: u16) -> Vec<u8> {
    projectile(caster, target, now, slot, f32::from(range), SNOWBALL)
}

// Sanctuary SnowballInteraction.HandleAbility, Npcs 33613 and the 36/4
// CharacterBoneId + ProjectileParameters layout used by encounter/wire_templates.
pub(crate) fn projectile(
    caster: u64, target: u64, now: u64, slot: i32, range: f32, shot: Projectile,
) -> Vec<u8> {
    let Projectile { model, motion, reaction, impact, trail, cooldown_ms } = shot;
    let mut packet = Vec::with_capacity(276 + model.len());
    let words = |p: &mut Vec<u8>, values: &[i32]| {
        for word in values { p.extend(word.to_le_bytes()); }
    };
    packet.extend([36, 0, 4, 0]);
    packet.extend(caster.to_le_bytes());
    words(&mut packet, &[1, 4, 0, 0, 0, 0]);
    packet.extend(target.to_le_bytes());
    // 00a31f30 reads the fifth word after the targets into +0x34; for bar 1
    // 00a33760 passes it to 009cfd60, halving durations below 1000 ms.
    words(&mut packet, &[-1, 23, 0, motion, 0, cooldown_ms]);
    packet.extend([0, 0]);
    let one = 1_f32.to_bits() as i32;
    let tag = (now as i32 & 0x3fff_ffff) + 1;
    words(&mut packet, &[reaction, impact, 0, 0, 0, 0, one, 0, 0, tag,
        1, slot, 0, 0, 0]);
    packet.push(0);
    words(&mut packet, &[0, 0, SPEED.to_bits() as i32, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, one, model.len() as i32]);
    packet.extend(model);
    words(&mut packet, &[0, 0, 0, one, 0, 0, 0]);
    packet.push(0);
    words(&mut packet, &[one, one, trail, impact, 0, 0, 0, 0, 0, 0, 0, 0,
        range.to_bits() as i32, 0]);
    packet
}
