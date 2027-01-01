//! `status_effects.json`: one status table and one book for players and enemies alike, so a
//! stun from a kit ability and a stun from an enemy attack are the same code and packets.
use super::table::{RawDot, read_optional};
use crate::encounter::*;
use crate::consumable_effects::{encode_remove_temporary_appearance, encode_temporary_appearance};
use std::sync::OnceLock;

fn bad(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// The book's key for the engine's own player (enemy guids are never 0).
pub(in crate::encounter) const ME: u64 = 0;

/// The client queues 32/7 on the attacker's animation clock. State and attachment
/// packets are immediate, so offset them from the first successful hit.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct PlayerCue {
    state_ms: u32,
    effect_ms: u32,
}

/// One status row. A modifier of `None` or 0 changes nothing.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StatusRow {
    /// Native proof for this player's bit and attachment, not other rows or enemies.
    #[serde(default)]
    native_player: Option<PlayerCue>,
    /// Apply this loop to enemies without enabling the unverified global attachment set.
    #[serde(default)]
    native_enemy: bool,
    /// A player-only disguise scoped to the lifetime of the status (35/14 and 35/15).
    #[serde(default)]
    player_model: i32,
    /// Bit of the client's 35/20 state word.
    #[serde(default)]
    pub bit: Option<u8>,
    /// Looping composite effect attached while the status lasts (35/41).
    #[serde(default)]
    pub effect_id: i32,
    /// Clip played when it lands.
    #[serde(default)]
    pub animation: i32,
    /// Buff-bar icon and name (38/16); 0 sends no icon.
    #[serde(default)]
    pub icon_id: i32,
    #[serde(default)]
    pub name_id: i32,
    /// Any of `move`, `act`, `cast`.
    #[serde(default)]
    pub blocks: Vec<String>,
    #[serde(default)]
    pub breaks_on_damage: bool,
    pub default_ms: u32,
    /// After it ends the target cannot get it again for this long.
    #[serde(default)]
    pub immune_ms: u32,
    #[serde(default)]
    pub immune_bosses: bool,
    #[serde(default)]
    pub helpful: bool,
    #[serde(default)]
    pub dealt: Option<f32>,
    #[serde(default)]
    pub taken: Option<f32>,
    #[serde(default)]
    pub crit: i32,
    #[serde(default)]
    pub crit_against: u32,
    #[serde(default)]
    pub crit_damage: f32,
    #[serde(default)]
    pub speed: Option<f32>,
    #[serde(default)]
    pub energy_per_tick: i32,
    /// Share of each hit taken that comes back as health.
    #[serde(default)]
    pub heal_on_damage: f32,
    /// Flat damage added to each hit, as its Power 5 value.
    #[serde(default)]
    pub dealt_add_power5: u32,
    #[serde(default)]
    pub(in crate::encounter) on_hit_dot: Option<RawDot>,
    #[serde(default)]
    #[allow(dead_code)]
    source: serde_json::Value,
}

impl StatusRow {
    pub fn blocks(&self, what: &str) -> bool {
        self.blocks.iter().any(|b| b == what)
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BaseBits {
    pub enemy: u32,
    pub player: u32,
}

/// Which status packets go out. The clip is always sent; the state word and the attached
/// effect wait for their native proof.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StatusWire {
    pub state_bits: bool,
    pub attached_effects: bool,
    pub base_bits: BaseBits,
    pub first_tag: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    schema_version: u32,
    #[allow(dead_code)]
    source: serde_json::Value,
    wire: StatusWire,
    statuses: BTreeMap<String, StatusRow>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusTable {
    pub wire: StatusWire,
    rows: BTreeMap<String, Arc<StatusRow>>,
}

impl StatusTable {
    pub fn builtin() -> &'static StatusTable {
        static TABLE: OnceLock<StatusTable> = OnceLock::new();
        TABLE.get_or_init(|| {
            Self::parse(include_bytes!("../../../data/content/status_effects.json")).unwrap_or_default()
        })
    }

    /// `status_effects.json` in `directory`; `None` when the file is absent.
    pub fn load(directory: &Path) -> io::Result<Option<StatusTable>> {
        read_optional(&directory.join("status_effects.json"))?
            .map(|bytes| Self::parse(&bytes))
            .transpose()
    }

    pub fn parse(bytes: &[u8]) -> io::Result<StatusTable> {
        let raw: Raw = serde_json::from_slice(bytes)
            .map_err(|e| bad(format!("status_effects.json: {e}")))?;
        if raw.schema_version != 1 || raw.statuses.len() > 256 || raw.wire.first_tag <= 0 {
            return Err(bad("status_effects.json: unsupported content"));
        }
        let factor = |v: Option<f32>| v.is_none_or(|v| (0.05..=10.0).contains(&v));
        for (id, row) in &raw.statuses {
            if row.bit.is_some_and(|bit| bit > 31)
                || row.native_player.is_some_and(|cue| {
                    row.bit.is_none() || row.effect_id == 0 || cue.state_ms == 0
                        || cue.state_ms > 60_000 || cue.effect_ms <= cue.state_ms
                        || cue.effect_ms - cue.state_ms >= row.default_ms
                })
                || (row.native_enemy && row.effect_id == 0)
                || row.player_model < 0
                || row.effect_id < 0
                || row.animation < 0
                || row.icon_id < 0
                || row.name_id < 0
                || !(100..=600_000).contains(&row.default_ms)
                || row.immune_ms > 600_000
                || row.blocks.iter().any(|b| !matches!(b.as_str(), "move" | "act" | "cast"))
                || !factor(row.dealt)
                || !factor(row.taken)
                || !factor(row.speed)
                || !(-100..=100).contains(&row.crit)
                || row.crit_against > 100
                || !(-1.0..=5.0).contains(&row.crit_damage)
                || !(0..=100).contains(&row.energy_per_tick)
                || !(0.0..=1.0).contains(&row.heal_on_damage)
                || row.on_hit_dot.as_ref().is_some_and(|d| {
                    !(250..=60_000).contains(&d.every_ms) || !(250..=60_000).contains(&d.ms)
                })
            {
                return Err(bad(format!("status_effects.json: status {id} out of range")));
            }
        }
        Ok(StatusTable {
            wire: raw.wire,
            rows: raw.statuses.into_iter().map(|(id, row)| (id, Arc::new(row))).collect(),
        })
    }

    pub fn row(&self, id: &str) -> Option<&Arc<StatusRow>> {
        self.rows.get(id)
    }

    pub fn ids(&self) -> impl Iterator<Item = &String> {
        self.rows.keys()
    }
}

#[derive(Clone)]
pub(in crate::encounter) struct Applied {
    pub until: u64,
    // Zero once sent. Refreshing a live tag extends expiry, not its intro.
    state_at: u64,
    // Only the bits actually presented for this application, including a moving fall.
    state_bits: u32,
    attach_at: u64,
    pub row: Arc<StatusRow>,
    pub tag: i32,
    /// This entry also holds the enemy in the shared stun table.
    stuns: bool,
    taunter: Option<u64>,
}

/// Player effects stay with the character. Enemy effects travel with the simulation.
#[derive(Clone, Default)]
pub(in crate::encounter) struct Book {
    player: StatusSet,
    poison: Option<skills::SkillDot>,
    drowning: Option<skills::SkillDot>,
    hungering_darkness: Option<skills::SkillDot>,
    pub(in crate::encounter) enemies: StatusSet,
}

#[derive(Clone, Default)]
pub(in crate::encounter) struct StatusSet {
    active: BTreeMap<(u64, String), Applied>,
    immune: BTreeMap<(u64, String), u64>,
    /// Ended outside a tick (broken by damage): their packets go out on the next tick.
    ended: Vec<(u64, Applied)>,
    next_tag: i32,
}

impl Book {
    pub fn clear_player(&mut self) {
        self.player = StatusSet::default();
        self.poison = None;
        self.drowning = None;
    }

    /// Each periodic rider refreshes only its own clock, without postponing a tick.
    pub fn start_periodic(&mut self, rider: &brain::Rider, damage: u32, now_ms: u64) {
        let clock = match rider.status.as_str() {
            "poison" => &mut self.poison,
            "drowning" => &mut self.drowning,
            "hungering_darkness" => &mut self.hungering_darkness,
            _ => return,
        };
        let interval_ms = u64::from(rider.tick_ms);
        let next_ms = clock.as_ref().filter(|dot| now_ms < dot.until_ms)
            .map_or_else(|| now_ms.saturating_add(interval_ms), |dot| dot.next_ms);
        *clock = Some(skills::SkillDot {
            damage: ((damage as f32 * rider.tick_hit).round() as u32).max(1),
            next_ms,
            until_ms: now_ms.saturating_add(u64::from(rider.ms)),
            interval_ms,
        });
    }

    fn tick_damage(clock: &mut Option<skills::SkillDot>, now_ms: u64) -> u32 {
        let Some(dot) = clock else { return 0 };
        if now_ms >= dot.until_ms {
            *clock = None;
            return 0;
        }
        if now_ms < dot.next_ms {
            return 0;
        }
        // Don't burst several hits at once after a stalled tick.
        dot.next_ms = now_ms.saturating_add(dot.interval_ms);
        dot.damage
    }

    /// Poison and hungering_darkness tick on independent clocks.
    pub fn poison_damage(&mut self, now_ms: u64) -> u32 {
        let mut damage = 0u32;
        for clock in [&mut self.poison, &mut self.hungering_darkness] {
            damage = damage.saturating_add(Self::tick_damage(clock, now_ms));
        }
        damage
    }

    pub fn forget(&mut self, guid: u64) {
        self.enemies.active.retain(|(target, _), _| *target != guid);
        self.enemies.immune.retain(|(target, _), _| *target != guid);
    }

    fn statuses(&self, guid: u64) -> &StatusSet {
        if guid == ME { &self.player } else { &self.enemies }
    }

    pub fn taunter(&self, guid: u64, now_ms: u64) -> Option<u64> {
        self.of(guid).filter(|a| now_ms < a.until).find_map(|a| a.taunter)
    }

    fn of(&self, guid: u64) -> impl Iterator<Item = &Applied> {
        self.statuses(guid).active
            .range((guid, String::new())..)
            .take_while(move |((target, _), _)| *target == guid)
            .map(|(_, applied)| applied)
    }

    pub fn has(&self, guid: u64, id: &str, now_ms: u64) -> bool {
        self.statuses(guid).active
            .get(&(guid, id.to_string()))
            .is_some_and(|a| a.state_at <= now_ms && now_ms < a.until)
    }

    pub fn blocked(&self, guid: u64, what: &str, now_ms: u64) -> bool {
        self.of(guid).any(|a| a.state_at <= now_ms && now_ms < a.until && a.row.blocks(what))
    }

    /// Product of one factor over the statuses on `guid`.
    fn product(&self, guid: u64, pick: impl Fn(&StatusRow) -> Option<f32>) -> f32 {
        self.of(guid).filter_map(|a| pick(&a.row)).product()
    }

    pub fn dealt(&self, guid: u64) -> f32 {
        self.product(guid, |row| row.dealt)
    }

    pub fn taken(&self, guid: u64) -> f32 {
        self.product(guid, |row| row.taken)
    }

    pub fn speed(&self, guid: u64) -> f32 {
        self.product(guid, |row| row.speed)
    }

    pub fn crit(&self, guid: u64) -> i32 {
        self.of(guid).map(|a| a.row.crit).sum()
    }

    pub fn crit_against(&self, guid: u64) -> u32 {
        self.of(guid).map(|a| a.row.crit_against).sum()
    }

    pub fn crit_damage(&self, guid: u64) -> f32 {
        self.of(guid).map(|a| a.row.crit_damage).sum()
    }

    pub fn energy_per_tick(&self, guid: u64) -> i32 {
        self.of(guid).map(|a| a.row.energy_per_tick).sum()
    }

    pub fn heal_on_damage(&self, guid: u64) -> f32 {
        self.of(guid).map(|a| a.row.heal_on_damage).fold(0.0, f32::max)
    }

    pub fn dealt_add_power5(&self, guid: u64, now_ms: u64) -> u32 {
        self.of(guid).filter(|a| now_ms < a.until).map(|a| a.row.dealt_add_power5).sum()
    }

    pub fn on_hit_dots(&self, guid: u64) -> Vec<RawDot> {
        self.of(guid).filter_map(|a| a.row.on_hit_dot.clone()).collect()
    }

    fn bits(&self, guid: u64) -> u32 {
        self.of(guid).filter(|a| a.state_at == 0).fold(0, |bits, a| bits | a.state_bits)
    }

    /// A damaging hit ends every status on `guid` that breaks on damage. Returns whether one
    /// of them held the enemy in the stun table.
    pub fn broken_by_damage(&mut self, guid: u64) -> bool {
        let keys: Vec<_> = self.enemies
            .active
            .range((guid, String::new())..)
            .take_while(|((target, _), _)| *target == guid)
            .filter(|(_, a)| a.row.breaks_on_damage)
            .map(|(key, _)| key.clone())
            .collect();
        let mut stuns = false;
        for key in keys {
            if let Some(applied) = self.enemies.active.remove(&key) {
                stuns |= applied.stuns;
                self.enemies.ended.push((guid, applied));
            }
        }
        stuns && !self.of(guid).any(|a| a.stuns)
    }
}

impl EncounterEngine {
    fn status_wire_guid(&self, key: u64) -> u64 {
        if key == ME {
            self.me()
        } else {
            key
        }
    }

    /// L1236 (A52, testers' Dungeons 2: "the knocked-out character does not fall"): this
    /// player's 35/20 for a knock-out: knocked out and still alive, live's 0x81 (live sent 0x8080
    /// first; natively 0x8080 left the HUD portrait blank after recovery, 0x81 keeps the face and
    /// the player still falls and lies down), and for standing up again: alive
    /// (live's 0x1 at rest) with the player's base bits and any status still on them. The client
    /// blocks abilities and plays `PFX_knocked_out_loop` (composite 5017) on the knocked-out bit
    /// (`0x0092f460`).
    pub(in crate::encounter) fn knockout_state(&self, down: bool) -> Vec<u8> {
        let bits = if down {
            wire::bits::KNOCKED_OUT | wire::bits::ALIVE
        } else {
            let wire = &self.skills.kit.statuses.wire;
            wire::bits::ALIVE | wire.base_bits.player | self.skills.kit.book.bits(ME)
        };
        wire::state(self.me(), bits)
    }

    fn status_state_packet(&self, key: u64) -> Vec<u8> {
        let wire = &self.skills.kit.statuses.wire;
        let base = if key == ME { wire.base_bits.player } else { wire.base_bits.enemy };
        let bits = self.skills.kit.book.bits(key);
        wire::state(self.status_wire_guid(key), base | bits)
    }

    /// Put status `id` on `target` for `ms` (0 = the status's own default). `target` is an
    /// enemy's guid; any other guid is this engine's player. Returns whether it landed: a dead,
    /// shielded or immune target takes none. Kit abilities, traits, battle items and enemy
    /// attacks all come through here.
    pub fn apply_status(
        &mut self,
        target: u64,
        id: &str,
        ms: u32,
        now_ms: u64,
        out: &mut EncounterOutcome,
    ) -> bool {
        self.apply_status_with_push(target, id, ms, now_ms, out, None)
    }

    pub(in crate::encounter) fn apply_status_with_push(
        &mut self,
        target: u64,
        id: &str,
        ms: u32,
        now_ms: u64,
        out: &mut EncounterOutcome,
        push: Option<arena_ai::Knockback>,
    ) -> bool {
        let Some(row) = self.skills.kit.statuses.row(id).cloned() else {
            return false;
        };
        let enemy = self.enemy(target).map(|(a, s)| (a.boss, s.health));
        let key = match enemy {
            Some((boss, health)) => {
                if health == 0 || self.shielded(target) || boss && row.immune_bosses {
                    return false;
                }
                target
            }
            None if self.state.player_health == 0 => return false,
            None => ME,
        };
        let book_key = (key, id.to_string());
        if self
            .skills
            .kit
            .book
            .statuses(key)
            .immune
            .get(&book_key)
            .is_some_and(|until| now_ms < *until)
        {
            return false;
        }
        let ms = if ms == 0 { row.default_ms } else { ms };
        let cue = if key == ME { row.native_player } else { None };
        let start = now_ms.saturating_add(u64::from(cue.map_or(0, |c| c.state_ms)));
        let until = start.saturating_add(u64::from(ms));
        let stuns = key != ME && row.blocks("act");
        let wire_guid = self.status_wire_guid(key);
        let wire = self.skills.kit.statuses.wire.clone();
        // Without KNOCKED_BACK the local controller cancels 35/4 in one frame.
        // A refresh extends the original hold without launching a second time.
        let launch = push.filter(|_| key == ME && row.animation > 0
            && !self.skills.kit.book.player.active.contains_key(&book_key))
            .and_then(|p| p.packet(self, wire_guid, row.animation));
        let taunter = (key != ME && id == "taunt").then(|| self.me());
        let book = &mut self.skills.kit.book;
        let book = if key == ME { &mut book.player } else { &mut book.enemies };
        // A second application while it runs refreshes it and keeps the longer end.
        // Until the expiry tick sends 35/42 the client still owns this tag, even at `until`.
        let running = book.active.get(&book_key);
        let until = running.map_or(until, |a| a.until.max(until));
        let (state_at, attach_at) = match (running, cue) {
            (Some(a), _) => (a.state_at, a.attach_at),
            (None, Some(c)) => (start, now_ms.saturating_add(u64::from(c.effect_ms))),
            _ => (0, 0),
        };
        let state_bits = if let Some(a) = running {
            a.state_bits
        } else if launch.is_some() {
            wire::bits::KNOCKED_BACK
        } else if wire.state_bits || cue.is_some() {
            row.bit.map_or(0, |bit| 1 << bit)
        } else {
            0
        };
        let refresh = running.map(|a| a.tag);
        let tag = refresh.unwrap_or_else(|| {
            book.next_tag = book.next_tag.wrapping_add(1).rem_euclid(1_000_000);
            wire.first_tag.saturating_add(book.next_tag)
        });
        book.active.insert(book_key, Applied {
            until, state_at, state_bits, attach_at, row: row.clone(), tag, stuns, taunter,
        });
        if stuns {
            self.stun_enemy_until(target, until);
        }
        // A root has no one-shot animation, but it must still end a running gait.
        let stopped = key != ME && row.blocks("move")
            && (self.arena.moving.remove(&target) | self.field_sim.moving.remove(&target));
        if id == "taunt" && key != ME {
            let threat = self.skills.kit.taunt_threat;
            self.add_threat(target, threat);
        }
        if stopped || (key != ME && row.animation > 0) {
            out.replies.push(animation(target, 1, true));
        }
        if key == ME && row.player_model != 0 && refresh.is_none() {
            out.replies.push(encode_temporary_appearance(row.player_model, wire_guid));
        }
        if let Some(packet) = launch {
            out.replies.push(packet);
        } else if row.animation > 0 && (refresh.is_none() || state_bits & wire::bits::KNOCKED_BACK == 0) {
            out.replies.push(animation(wire_guid, row.animation, false));
        }
        if cue.is_none() && state_bits != 0 {
            out.replies.push(self.status_state_packet(key));
        }
        if cue.is_none() && refresh.is_none() && row.effect_id > 0
            && (wire.attached_effects || (key != ME && row.native_enemy))
        {
            let source = self.me();
            out.replies.push(wire::attach(wire_guid, tag, row.effect_id, source));
        }
        if key == ME && row.icon_id > 0 {
            out.replies.push(wire::tag_add(&wire::Tag {
                id: tag,
                duration_ms: u64::from(ms),
                icon_id: row.icon_id,
                name_id: row.name_id,
            }));
        }
        out.changed = true;
        true
    }

    /// Whether `guid` (an enemy, or any other guid for the player) has status `id` now.
    pub fn has_status(&self, guid: u64, id: &str, now_ms: u64) -> bool {
        let key = if self.enemy(guid).is_some() { guid } else { ME };
        self.skills.kit.book.has(key, id, now_ms)
    }

    /// An enemy's damage factor from its statuses (attack down), for the enemy ticks.
    pub fn enemy_dealt_factor(&self, guid: u64) -> f32 {
        self.skills.kit.book.dealt(guid)
    }

    /// An enemy's speed factor from its statuses (slow), for the enemy ticks.
    pub fn enemy_speed_factor(&self, guid: u64) -> f32 {
        self.skills.kit.book.speed(guid)
    }

    /// Player attachments survive zoning, unlike the dungeon actors. Release them before
    /// clearing the book, including on a personal knockout in a shared arena.
    pub(in crate::encounter) fn release_player_statuses(&mut self, replies: &mut Vec<Vec<u8>>) {
        self.end_druid_effects(replies);
        self.settle_power_up_loops(u64::MAX, replies);
        let ticking_poison = self.skills.kit.book.poison.take().is_some();
        self.skills.kit.book.drowning = None;
        self.skills.kit.book.hungering_darkness = None;
        self.skills.kit.survival_heal = None;
        let guid = self.me();
        let wire = &self.skills.kit.statuses.wire;
        let mut reset = false;
        self.skills.kit.book.player.active.retain(|(_, id), a| {
            let row = &a.row;
            let state = a.state_bits != 0;
            let attached = (wire.attached_effects || row.native_player.is_some()) && row.effect_id > 0;
            reset |= state && a.state_at == 0;
            if attached && a.attach_at == 0 {
                replies.push(wire::detach(guid, a.tag));
            }
            if row.player_model != 0 {
                replies.push(encode_remove_temporary_appearance(guid));
            }
            let remove = state || attached || row.player_model != 0 || id == "drowning"
                || (ticking_poison && id == "poison") || id == "hungering_darkness";
            if remove && row.icon_id > 0 {
                replies.push(wire::tag_remove(a.tag));
            }
            !remove
        });
        if reset {
            replies.push(self.status_state_packet(ME));
        }
    }

    /// A rescue is personal, even when the fight roster is shared. Resolve contact
    /// before the damage clock so a last-moment escape cannot also cause a KO.
    pub(in crate::encounter) fn periodic_damage(
        &mut self,
        position: [f32; 3],
        now_ms: u64,
        out: &mut EncounterOutcome,
    ) -> u32 {
        let poison = self.skills.kit.book.poison_damage(now_ms);
        let Some(dot) = &self.skills.kit.book.drowning else { return poison };
        let live = now_ms < dot.until_ms && self.fight_run().is_some_and(|r| !r.exit_is_open());
        let rescued = live && self.bubble_rescue_point(position)
            .is_some_and(|mouth| distance(position, mouth) <= 1.2);
        if live && !rescued {
            return poison.saturating_add(Book::tick_damage(&mut self.skills.kit.book.drowning, now_ms));
        }
        let book = &mut self.skills.kit.book;
        book.drowning = None;
        if let Some(applied) = book.player.active.remove(&(ME, "drowning".into())) {
            self.end_status(ME, &applied, out);
            out.changed = true;
            if rescued {
                out.replies.push(crate::chat::notice(91831, 3));
                out.replies.push(composite_effect(self.me(), 56, position));
            }
        }
        poison
    }

    /// Remove the current player's poison immediately, without expiry immunity.
    pub(in crate::encounter) fn cure_poison(&mut self, out: &mut EncounterOutcome) {
        let book = &mut self.skills.kit.book;
        if let Some(applied) = book.player.active.remove(&(ME, "poison".into())) {
            book.poison = None;
            self.end_status(ME, &applied, out);
            out.changed = true;
        }
    }

    /// End what has run out, and send the end of everything that ended since the last tick.
    pub(in crate::encounter) fn expire_statuses(&mut self, now_ms: u64, out: &mut EncounterOutcome) {
        self.expire_status_set(true, now_ms, out);
        self.expire_status_set(false, now_ms, out);
        // Expire first: a skipped tick or early exit must never start a stale loop.
        let guid = self.me();
        let mut update = false;
        for a in self.skills.kit.book.player.active.values_mut() {
            if a.state_at != 0 && now_ms >= a.state_at {
                a.state_at = 0;
                update = true;
            }
            if a.attach_at != 0 && now_ms >= a.attach_at {
                a.attach_at = 0;
                out.replies.push(wire::attach(guid, a.tag, a.row.effect_id, guid));
            }
        }
        if update {
            out.replies.push(self.status_state_packet(ME));
        }
    }

    fn expire_status_set(&mut self, player: bool, now_ms: u64, out: &mut EncounterOutcome) {
        let book = &mut self.skills.kit.book;
        let book = if player { &mut book.player } else { &mut book.enemies };
        book.immune.retain(|_, until| now_ms < *until);
        let over: Vec<_> = book
            .active
            .iter()
            .filter(|(_, a)| a.until <= now_ms)
            .map(|(key, _)| key.clone())
            .collect();
        let mut ended = std::mem::take(&mut book.ended);
        for key in over {
            if let Some(applied) = book.active.remove(&key) {
                if applied.row.immune_ms > 0 {
                    book.immune
                        .insert(key.clone(), now_ms.saturating_add(u64::from(applied.row.immune_ms)));
                }
                ended.push((key.0, applied));
            }
        }
        for (key, applied) in ended {
            self.end_status(key, &applied, out);
        }
    }

    fn end_status(&self, key: u64, applied: &Applied, out: &mut EncounterOutcome) {
        if key != ME && self.enemy(key).is_none() {
            return; // gone with its actor
        }
        let guid = self.status_wire_guid(key);
        let native = if key == ME { applied.row.native_player.is_some() } else { applied.row.native_enemy };
        if applied.state_at == 0 && applied.state_bits != 0 {
            out.replies.push(self.status_state_packet(key));
        }
        let attached = self.skills.kit.statuses.wire.attached_effects || native;
        if applied.attach_at == 0 && attached && applied.row.effect_id > 0 {
            out.replies.push(wire::detach(guid, applied.tag));
        }
        if key == ME && applied.row.player_model != 0 {
            out.replies.push(encode_remove_temporary_appearance(guid));
        }
        if key == ME && applied.row.icon_id > 0 {
            out.replies.push(wire::tag_remove(applied.tag));
        }
    }
}

#[test]
fn hungering_darkness_ticks_through_poison_cure_but_not_expiry_or_wipe() {
    let mut engine = EncounterEngine::load(crate::content::bundled_content(), None).unwrap();
    let attacks = brain::parse_attacks(&serde_json::json!({
        "bite": {"riders": [{"status": "poison", "ms": 4000, "tick_ms": 500, "tick_hit": 0.5}]},
        "skull": {"riders": [{"status": "hungering_darkness", "ms": 6500, "tick_ms": 1000, "tick_hit": 1.0}]}
    })).unwrap();
    let hit = |engine: &mut EncounterEngine, attack: &str, damage, now| {
        let rider = &attacks[attack].riders[0];
        assert!(engine.apply_status(ME, &rider.status, rider.ms, now, &mut Default::default()));
        engine.skills.kit.book.start_periodic(rider, damage, now);
    };
    hit(&mut engine, "skull", 10, 0);
    hit(&mut engine, "bite", 6, 0);
    assert_eq!(engine.skills.kit.book.poison_damage(500), 3);
    hit(&mut engine, "skull", 11, 750);
    assert_eq!(engine.skills.kit.book.poison_damage(1000), 14);
    hit(&mut engine, "bite", 8, 1200);
    assert_eq!(engine.skills.kit.book.poison_damage(1500), 4);
    assert_eq!(engine.skills.kit.book.poison_damage(2000), 15);
    engine.cure_poison(&mut Default::default());
    assert!(!engine.has_status(ME, "poison", 2000));
    assert!(engine.has_status(ME, "hungering_darkness", 2000));
    assert!(!engine.skills.kit.book.blocked(ME, "act", 2000));
    assert_eq!(engine.skills.kit.book.poison_damage(2500), 0);
    assert_eq!(engine.skills.kit.book.poison_damage(3000), 11);
    assert_eq!(engine.skills.kit.book.poison_damage(6500), 11);
    assert!(engine.has_status(ME, "hungering_darkness", 7249));
    engine.expire_statuses(7250, &mut Default::default());
    assert!(!engine.has_status(ME, "hungering_darkness", 7250));
    assert_eq!(engine.skills.kit.book.poison_damage(7500), 0);

    hit(&mut engine, "skull", 10, 8000);
    hit(&mut engine, "bite", 6, 8000);
    engine.release_player_statuses(&mut Vec::new());
    assert!(!engine.has_status(ME, "hungering_darkness", 8000));
    assert!(!engine.has_status(ME, "poison", 8000));
    assert_eq!(engine.skills.kit.book.poison_damage(9000), 0);
}
