//! T418: live events an admin opens and closes while the world runs.
//!
//! A quest marked `live_event` in content (the scavenger hunt, 3000200) is
//! offered and accepted only while `<live_dir>/events.json`
//! (`{"schema_version":1,"open":[ids]}`, at most 4 KiB and 64 ids) lists it.
//! `realm event open <id>`, `realm event close <id>` and `realm event list` keep
//! that file; they are admin-only through `account_store::can_run_realm_command`'s
//! default (`event` is neither a builder nor an ordinary command). A session reads
//! the file when its quest catalogue binds or its live folder changes, then polls
//! it once a second with the placement watch, so another session's open needs no
//! relog. A missing, malformed or oversized file closes every event. A closed
//! event is never disabled: an active quest can still turn in and ordinary steps
//! advance, but event-only pickups require the event to be open. No packet is added: the
//! offer is the existing 49/1 (client reader 0x00c7bb60) and each command answers
//! with one `chat::system` line.
//!
//! The event calendar (`crate::event_calendar`) shares the gate: a quest whose `live_event` is
//! an event key (or that an event's old `quest_ids` list holds) is open while
//! `EventCalendar::is_running` says that event runs (by date or by hand), beside whatever the
//! admin has opened. Once a second the session re-reads the hand toggles, and when the running
//! events moved it holds the seasons in its NPC view and closes the ended events' quests:
//! a started one is abandoned (26/23's own `QuestAbandoned` answer) and a finished one is
//! forgotten, as the calendar's `on_end` says. `realm event season` shows and sets the toggles;
//! a toggle holds until the event's next calendar edge or until it is cleared.
use super::*;
use crate::client_areas::{ClientAreas, unix_now_ms};
use crate::event_calendar::{self, Mode};
use crate::world_events::WorldEventCommand;
use std::fs;

mod presents;
mod truffles;
mod treasure;
use crate::world_events::snowfall;
pub(super) use truffles::Batch as TruffleBatch;
pub use presents::Presents;

// Og-juPzCe08 36/62, Zk_zh3FS1_s 96: a temporary buff and a snowflake on
// ActionBarSlot3. (R) Use the ordinary pile's 26946/26947 icons and pickup
// burst (Sanctuary 33613), not its player-targeted ability or buff name.
const AMMO_MS: u64 = 30_000;
pub(super) const AMMO_TAG: i32 = crate::power_ups::DEFINITION_BASE + 421164;
const THROW: crate::power_ups::Slot = crate::power_ups::Slot {
    definition_id: crate::power_ups::DEFINITION_BASE + 421181,
    icon_id: 26947, name_id: 421181, description_id: 424486,
    range_m: 12, combat_only: false,
};

// Ordinary lake piles and the Gifting Tree share a key, never their targets.
// Sanctuary Npcs 33613/33622/33716; kH8VFmUfyc4 50–56 and 9clzUZgtV5E
// 24 show key 3. The wire toolbar is zero-based, unlike the reference slot.
const SOCIAL_THROW: crate::power_ups::Slot = crate::power_ups::Slot {
    definition_id: 4656, icon_id: 26947, name_id: 22959, description_id: 0,
    range_m: 20, combat_only: false,
};
const SOCIAL_TAG: i32 = crate::power_ups::DEFINITION_BASE + 422856;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Snowballs {
    Social,
    AntiSnowman,
}

impl Snowballs {
    fn tag(self) -> i32 {
        match self {
            Self::Social => SOCIAL_TAG,
            Self::AntiSnowman => AMMO_TAG,
        }
    }
}

#[derive(Clone, Copy)]
struct Charge {
    kind: Snowballs,
    until: u64,
}

#[derive(Clone, Copy)]
struct Reaction {
    player: u64,
    impact: u64,
    down: bool,
}

fn in_throw_range(character: &CharacterState, at: [f32; 3]) -> bool {
    at.iter().zip(character.position).map(|(a, b)| (a - b).powi(2)).sum::<f32>()
        <= f32::from(THROW.range_m).powi(2)
}

const EVENTS_FILE: &str = "events.json";
/// (R) Sanity bounds for an admin's hand-sized list, not tuning values.
const MAX_EVENTS_BYTES: u64 = 4 * 1024;
const MAX_OPEN_EVENTS: usize = 64;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct EventsFile {
    schema_version: u32,
    open: BTreeSet<u32>,
}

/// The open ids. A non-regular, oversized or malformed file is an error, which
/// every caller treats as "everything closed"; `NotFound` passes through so the
/// watch and the commands can tell a missing file apart.
fn read_events(path: &Path) -> io::Result<BTreeSet<u32>> {
    let file = fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_EVENTS_BYTES {
        return Err(invalid(
            "events.json must be a regular file of at most 4 KiB",
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_EVENTS_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_EVENTS_BYTES {
        return Err(invalid(
            "events.json must be a regular file of at most 4 KiB",
        ));
    }
    let events: EventsFile = serde_json::from_slice(&bytes).map_err(invalid)?;
    if events.schema_version != 1 || events.open.len() > MAX_OPEN_EVENTS {
        return Err(invalid(
            "events.json needs schema_version 1 and at most 64 ids",
        ));
    }
    Ok(events.open)
}

// The filmed timer still reads 01:22:59 (6tprZb9SDgM 02:12). (R) Allow two
// hours of sales and an hour away. Clock-derived visits agree across logins.
const VISIT_MS: u64 = 7_200_000;
pub(super) const CYCLE_MS: u64 = 10_800_000;

/// Two phases per run: trading, then away. Round a live countdown up to the next second.
fn merchant_phase(ms: u64) -> (u64, u32) {
    let left = VISIT_MS.saturating_sub(ms % CYCLE_MS);
    ((ms / CYCLE_MS) * 2 + u64::from(left == 0), left.div_ceil(1_000) as u32)
}

/// Advance each town's shelf once per circuit, regardless of that circuit's starting town.
pub(super) fn merchant_shelf(run: u64, actor: u64) -> Option<u64> {
    let stops = &npc_interaction::MERCHANT_STOPS;
    let ordinal = stops.iter().position(|stop| stop.0 == actor)?;
    Some(run - run % stops.len() as u64 + ordinal as u64)
}

/// What this session has applied of `events.json` and the event calendar. Never saved.
#[derive(Clone, Default)]
pub(super) struct EventWatch {
    file: placement_watch::PlacementWatch,
    /// The admin's open list, kept so a calendar change does not need the file again.
    admin_open: BTreeSet<u32>,
    /// This session's season table with the calendar's hand toggles; `None` without content.
    seasons: Option<ClientAreas>,
    /// Tests pin the clock the calendar is judged at; `None` is the wall clock.
    clock: Option<u64>,
    /// The journal has not been cleaned since the last load: the first tick does it, once the
    /// live world (and so the hand toggles) is known and the client can be told.
    unsettled: bool,
    /// A new daily quest can open at midnight without changing the active season.
    local_day: Option<i64>,
    merchant_phase: Option<u64>,
    // Neither temporary buff grants a tradable Snowball.
    ammo: Option<Charge>,
    social_ready: u64,
    thrown_at: Option<u64>,
    reaction: Option<Reaction>,
    raid: snowfall::Access,
    hit: bool,
    claimed: bool,
    treasure: Option<treasure::Prompt>,
    pub(super) toppling: Option<(u64, u64)>,
}

impl Gameplay {
    pub(super) fn snowball_slot(&self, profile: i32) -> Option<crate::power_ups::Slot> {
        let ammo = self.event_watch.ammo?;
        if self.encounter.as_ref().is_some_and(|e| e.active()) {
            return None;
        }
        // A usable held combat drop keeps its key. An Adventurer cannot use it.
        if self.held_power_up().is_some() && self.abilities.as_ref()?.supports_basic(profile) {
            return None;
        }
        Some(match ammo.kind {
            Snowballs::Social => SOCIAL_THROW,
            Snowballs::AntiSnowman => THROW,
        })
    }

    pub(super) fn snowball_tag(&self) -> Option<i32> {
        self.event_watch.ammo.map(|a| a.kind.tag())
    }

    fn snowballs_live(&self, ammo: Charge, now: u64) -> bool {
        now < ammo.until && self.event_running("snow_days")
            && (ammo.kind == Snowballs::Social || snowfall::attacking(self.invasion_time()))
    }

    pub(super) fn reset_invasion_input(&mut self) {
        self.event_watch.ammo = None;
        self.event_watch.reaction = None;
        self.event_watch.thrown_at = None;
        self.event_watch.social_ready = 0;
        self.event_watch.treasure = None;
        self.event_watch.toppling = None;
    }

    pub(super) fn end_snowballs(&mut self, out: &mut Outcome) -> io::Result<()> {
        if let Some(ammo) = self.event_watch.ammo.take() {
            out.replies.push(crate::abilities::effect_packets::encode_remove_effect_tag(ammo.kind.tag()));
            out.replies.extend(self.ability_activation_for(self.profiles()?.active())?);
        }
        Ok(())
    }

    /// Resolve the public slot before the shared combat dispatcher turns 36/10
    /// into a weapon cast. A throw can never activate a pile or a different NPC.
    pub(super) fn snowball_cast(
        &mut self, inner: &[u8], character: &CharacterState, now: u64,
    ) -> io::Result<Option<Outcome>> {
        let Some(ammo) = self.event_watch.ammo else { return Ok(None) };
        if !inner.starts_with(&[36, 0, 10, 0])
            || le::i32(inner, 4) != Some(1) || le::i32(inner, 8) != Some(crate::power_ups::SLOT)
            || self.snowball_slot(self.profiles()?.active()).is_none()
        {
            return Ok(None);
        }
        let refused = || Outcome {
            replies: vec![crate::abilities::unsupported_cast_failure()], ..Outcome::default()
        };
        if crate::abilities::unsupported_cast(inner)?.is_some() || self.activity_busy() {
            return Ok(Some(refused()));
        }
        if character.zone_id != 0 || !self.snowballs_live(ammo, now) {
            let mut out = refused();
            self.end_snowballs(&mut out)?;
            return Ok(Some(out));
        }
        let target = le::u64(inner, 16).ok_or_else(|| invalid("missing snowball target"))?;
        if ammo.kind == Snowballs::Social {
            if target == 0 || target == character.guid || now < self.event_watch.social_ready {
                return Ok(Some(refused()));
            }
            // The host verifies the live peer before committing this cooldown.
            self.event_watch.social_ready = now.saturating_add(500);
            self.event_watch.thrown_at = Some(target);
            return Ok(Some(Outcome::default()));
        }
        if target == snowfall::BOSS {
            return self.hit_abominable(character, now).map(Some);
        }
        let Some((420986, at)) = self.npc_table().and_then(|view| view.actor_name_at(target)) else {
            return Ok(Some(refused()));
        };
        if !in_throw_range(character, at) { return Ok(Some(refused())); }
        let before = self.inventory.state().clone();
        let mut out = self.snowball_click(character, target, 420986, at, now)?;
        if !out.granted_items.is_empty() { self.npc_inventory_events(&before, &mut out)?; }
        Ok(Some(out))
    }

    pub fn invasion_time(&self) -> u64 {
        self.event_watch.clock.unwrap_or_else(unix_now_ms)
    }

    pub fn sample_invasion(
        &mut self, field: &snowfall::Snowfall, instance: i32, zone: u32, at: [f32; 3],
    ) -> Option<snowfall::Scene> {
        let scene = if zone == 0 && (at[0] - 220.).abs() < 220. && (at[2] - 390.).abs() < 220.
            && self.event_running("snow_days")
        {
            field.scene(instance, self.invasion_time())
        } else {
            snowfall::Scene::default()
        };
        if scene.chest.is_none() { self.clear_treasure_prompt(); }
        self.npc_visibility.as_mut()?.sample_snowfall(scene)
    }

    pub fn lend_invasion(&mut self, access: snowfall::Access) {
        self.event_watch.raid = access;
    }

    pub fn take_invasion(&mut self) -> Option<snowfall::Action> {
        let watch = &mut self.event_watch;
        let access = std::mem::take(&mut watch.raid);
        if std::mem::take(&mut watch.claimed) {
            return access.claim.map(|(run, _)| snowfall::Action::Claim { run });
        }
        if std::mem::take(&mut watch.hit) {
            return access.hit.map(|(run, age)| snowfall::Action::Hit { run, age });
        }
        None
    }

    pub(super) fn hit_abominable(&mut self, character: &CharacterState, now: u64) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        if self.event_watch.raid.hit.is_none() || self.event_watch.hit || character.zone_id != 0
            || !self.event_running("snow_days") || self.activity_busy()
        {
            return Ok(out);
        }
        let Some(at) = self.npc_table().and_then(|t| t.actor_position(snowfall::BOSS)) else {
            return Ok(out);
        };
        if !in_throw_range(character, at) {
            out.replies.push(chat::system("Move closer to the Abominable Snowman."));
            return Ok(out);
        }
        if !self.event_watch.ammo.is_some_and(|a| a.kind == Snowballs::AntiSnowman && now < a.until) {
            out.replies.push(chat::system("Grab Anti-Snowman Snowballs from a pile near the Gifting Tree."));
            return Ok(out);
        }
        self.event_watch.hit = true;
        let throw = crate::encounter::animation(character.guid, 6219, false);
        out.nearby.push(throw.clone());
        out.replies.push(throw);
        // 441317 counts hits, not kills. 421181 is the action's PC locale key,
        // used only by the journal; it is not a client combat cast identifier.
        self.npc_quest_event(crate::quest_engine::QuestEvent::UseAbility {
            ability_id: 421181, target_actor_kind_id: Some(1944),
        }, &mut out)?;
        Ok(out)
    }

    // Zk_zh3FS1_s 1:08–1:18: one or two coals at impact. No floor pickup.
    // (R) Buff lifetime, roll odds, throw motion and recovery times are inferred.
    pub(super) fn snowball_click(
        &mut self, character: &CharacterState, target: u64, name_id: i32, at: [f32; 3], now: u64,
    ) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        if character.zone_id != 0 || !self.event_running("snow_days")
            || (name_id != 421142 && !snowfall::attacking(self.invasion_time()))
        {
            return Ok(out);
        }
        let player = character.guid;
        if matches!(name_id, 421142 | 422872) {
            let (kind, duration, name) = if name_id == 421142 {
                let cast = crate::encounter::wire::cast(player, player, 4657);
                out.nearby.push(cast.clone());
                out.replies.push(cast);
                (Snowballs::Social, 60_000, 422856)
            } else {
                (Snowballs::AntiSnowman, AMMO_MS, 421164)
            };
            let old = self.event_watch.ammo.replace(Charge { kind, until: now.saturating_add(duration) });
            if let Some(previous) = old {
                out.replies.push(crate::abilities::effect_packets::encode_remove_effect_tag(previous.kind.tag()));
            }
            if old.is_none_or(|a| a.kind != kind) {
                out.replies.extend(self.ability_activation_for(self.profiles()?.active())?);
            }
            out.replies.push(crate::abilities::build_effect_tag(kind.tag(), duration, 26946, name));
            let burst = crate::abilities::effect_packets::encode_play_composite_effect(player, 5196, character.position);
            out.nearby.push(burst.clone());
            out.replies.push(burst);
            return Ok(out);
        }
        if !self.event_watch.ammo.is_some_and(|a| a.kind == Snowballs::AntiSnowman && now < a.until) {
            out.replies.push(chat::system("Grab Anti-Snowman Snowballs from a pile near the Gifting Tree."));
            return Ok(out);
        }
        if self.event_watch.toppling.is_some() {
            return Ok(out);
        }
        let mut roll = [0];
        getrandom::getrandom(&mut roll).map_err(|_| invalid("snowman drop unavailable"))?;
        let quantity = 1 + u32::from(roll[0] & 1);
        if !self.inventory.accepts_reward_bundle(&[(70454, quantity)]) {
            out.replies.push(chat::system("Make room in your bag for Snowman Coal."));
            return Ok(out);
        }
        // handle_npc_packet emits the inventory delta once, including Everett's credit.
        let grant = self.inventory.grant(0, 70454, quantity)?;
        let throw = crate::encounter::animation(player, 6219, false);
        out.nearby.push(throw.clone());
        out.replies.push(throw);
        out.replies.push(crate::abilities::effect_packets::encode_play_composite_effect(target, 5236, at));
        // Og-juPzCe08 36–38. snowman_present.adr binds com_death_01, slot 1151.
        out.replies.push(chat::string_say(target, 421169));
        out.replies.push(crate::encounter::animation(target, 1151, false));
        out.replies.extend(grant.replies);
        out.granted_items.extend(grant.granted);
        out.changed = true;
        self.event_watch.toppling = Some((target, now.saturating_add(700)));
        // One ordinary invader per knockout, not one per piece of Everett's coal.
        // Zk_zh3FS1_s 66–70s: the tracker advances once on both a two- and one-coal hit.
        self.npc_quest_event(crate::quest_engine::QuestEvent::KillActorKind {
            actor_kind_id: 1907,
            count: 1,
        }, &mut out)?;
        Ok(out)
    }

    /// Drained on the staged session. An invalid peer discards the whole cast.
    pub fn take_social_throw(&mut self) -> Option<(u64, u16)> {
        Some((self.event_watch.thrown_at.take()?, SOCIAL_THROW.range_m))
    }

    /// The reaction belongs to the recipient, not the thrower's connection.
    /// Overlapping throws cannot keep a player on the ground or prevent movement.
    pub fn receive_snowball(&mut self, player: u64, impact: u64) {
        self.event_watch.reaction.get_or_insert(Reaction { player, impact, down: false });
    }

    fn tick_reaction(&mut self, now: u64, out: &mut Outcome) {
        let Some(hit) = self.event_watch.reaction else { return };
        let recovered = now >= hit.impact.saturating_add(1_000);
        if recovered || self.activity_busy() {
            self.event_watch.reaction = None;
            if !hit.down { return; }
        } else if now < hit.impact || hit.down {
            return;
        } else {
            self.event_watch.reaction = Some(Reaction { down: true, ..hit });
        }
        let packet = crate::encounter::animation(hit.player, if hit.down { 1403 } else { 1402 }, false);
        out.nearby.push(packet.clone());
        out.replies.push(packet);
    }

    // Leave the invader in view for its death animation. The ordinary per-player
    // dressing cooldown then hides it and restores it only while in season.
    pub(super) fn tick_snowman(&mut self, now: u64, out: &mut Outcome) -> io::Result<()> {
        self.tick_reaction(now, out);
        if self.event_watch.ammo.is_some_and(|a| !self.snowballs_live(a, now)) {
            self.end_snowballs(out)?;
        }
        let Some((guid, due)) = self.event_watch.toppling else { return Ok(()) };
        if now >= due {
            self.event_watch.toppling = None;
            if let Some(view) = self.npc_visibility.as_mut() {
                view.pick(guid, now.saturating_add(4_000));
                out.replies.extend(view.refresh()?);
            }
        }
        Ok(())
    }

    pub(super) fn farm_utc_ms(&self) -> u64 {
        self.event_watch.clock.unwrap_or_else(unix_now_ms)
    }

    pub(super) fn farm_time(&self) -> u64 {
        self.farm_utc_ms() / 1000
    }

    /// Pin the clock seasonal content and event quests are judged at (`None`: the wall clock).
    pub fn set_event_clock(&mut self, unix_ms: Option<u64>) {
        self.event_watch.clock = unix_ms;
        if let Some(visibility) = self.npc_visibility.as_mut() {
            visibility.set_season_clock(unix_ms);
        }
        // Repeatable quests come due on the same clock (`quest_repeat.rs`).
        if let Some(engine) = self.npc_quests.as_mut() {
            engine.set_clock(unix_ms.map(|ms| ms / 1_000));
        }
    }

    /// Open the admin's events and the running calendar events, hold the seasons in the NPC
    /// view, and (on a tick, when `out` can carry the answer) clear what ended events left in
    /// the journal. Idempotent: it reads state, not transitions, so a character that was
    /// offline when an event ended is cleaned on its first tick. Returns whether the Atlas changed.
    fn apply_events(&mut self, unix_ms: u64, mut out: Option<&mut Outcome>) -> bool {
        let mut atlas_changed = false;
        self.follow_shop_events(unix_ms);
        let window = self.present_window(unix_ms);
        if let (Some((run, _)), Some(out)) = (window, out.as_deref_mut()) {
            self.reset_old_presents(run, out);
        }
        let watch = &mut self.event_watch;
        let mut open = watch.admin_open.clone();
        let mut ended = BTreeSet::new();
        let mut on_end = event_calendar::OnEnd::default();
        let mut winter_party = 0;
        if let Some(areas) = &watch.seasons {
            let calendar = areas.calendar();
            let mut gated = calendar.gated_quests();
            let mut running = calendar.open_quests(areas, unix_ms);
            if calendar.is_running("winter_party", areas, unix_ms) {
                // A dated run's end identifies the same party even after a server restart.
                winter_party = calendar.running_until("winter_party", areas, unix_ms).unwrap_or(u64::MAX);
            }
            // A quest row tagged with an event key asks the calendar's one gate (QF).
            for (id, key) in self.npc_quests.iter().flat_map(|engine| engine.event_quests()) {
                gated.insert(id);
                if key == presents::EVENT {
                    // Individual quest toggles cannot open a future day or a held-off event.
                    open.remove(&id);
                    running.remove(&id);
                    if presents::day(id).zip(window).is_some_and(|(day, (_, today))| day <= today) {
                        running.insert(id);
                    }
                } else if calendar.is_running(key, areas, unix_ms) {
                    running.insert(id);
                }
            }
            ended = &gated - &running;
            ended.retain(|id| !open.contains(id));
            on_end = areas.calendar().on_end();
            open.extend(running);
            if let Some(visibility) = self.npc_visibility.as_mut() {
                visibility.set_event_modes(areas.hand_modes().clone());
            }
            // Reconcile spawns only after the matching quest gates and journal have settled.
            let events: BTreeSet<String> = (areas.calendar().active_at(areas, unix_ms).into_iter())
                .map(str::to_owned)
                .collect();
            if let Some(nodes) = self.gathering_nodes.as_mut() {
                nodes.set_running_events(&events);
            }
            if !events.contains("snow_days") {
                watch.treasure = None;
            }
            if !events.contains("snow_days") || !snowfall::attacking(unix_ms) {
                watch.toppling = None;
            }
            atlas_changed = self.warp.set_running_events(&events);
        }
        let Some(engine) = self.npc_quests.as_mut() else {
            return atlas_changed;
        };
        engine.set_winter_party(winter_party);
        let ignored: Vec<u32> = (engine.set_open_events(&open).into_iter())
            .filter(|id| watch.admin_open.contains(id))
            .collect();
        if !ignored.is_empty() {
            npc_event(serde_json::json!({"event": "live_events_ignored", "ids": ignored}));
        }
        let Some(out) = out else {
            return atlas_changed;
        };
        let (mut dropped, mut forgot, mut waiting) = (Vec::new(), false, false);
        for id in ended {
            match engine.state().quests.get(&id).map(|progress| progress.status.clone()) {
                // A pending end normally survives a shutdown. Trina's receipts belong
                // to one window and cannot be redeemed on an out-of-season screen.
                Some(crate::quest_engine::QuestStatus::Active)
                    if engine.state().pending_turnin == Some(id) && presents::day(id).is_none()
                        && id != crate::quest_engine::WINTER_PARTY =>
                {
                    waiting = true;
                }
                Some(crate::quest_engine::QuestStatus::Active) if on_end.abandon_active => {
                    dropped.push((id, engine.abandon(id)));
                }
                Some(crate::quest_engine::QuestStatus::Completed) if on_end.forget_completed => {
                    forgot |= engine.forget_completed(id);
                }
                _ => {}
            }
        }
        self.event_watch.unsettled = waiting;
        out.changed |= forgot;
        for (id, result) in dropped {
            if (self.quest_conversation.as_ref()).is_some_and(|open| open.quest_id == id) {
                self.quest_conversation = None;
            }
            if let Err(error) = self.append_npc_quest_outcome(result, out) {
                npc_event(serde_json::json!({
                    "event": "event_quest_close_failed", "quest": id, "error": error.to_string(),
                }));
            }
        }
        atlas_changed
    }

    /// B2: event shop stock follows the same gate. The shop hears which of its `live_event` keys
    /// run (`EventCalendar::is_running`), each run named by the instant it ends (`shop_stock`'s
    /// per-event counters), so a closed event's rows leave the Coin Shop, the vendors and the
    /// Marketplace together. No calendar, no word: the shop then sells everything (as before).
    fn follow_shop_events(&mut self, unix_ms: u64) {
        let (Some(areas), Some(shop)) = (&self.event_watch.seasons, self.npc_coin_shop.as_mut())
        else {
            return;
        };
        let calendar = areas.calendar();
        if shop.follow_events(|key| {
            (calendar.is_running(key, areas, unix_ms))
                .then(|| calendar.running_until(key, areas, unix_ms).unwrap_or(0))
        }) {
            self.pets.follow_earn_seasons(|item| shop.in_season(item));
        }
    }

    /// FRX-7: whether calendar event `key` runs now for this session — the one shared gate
    /// (`EventCalendar::is_running`) behind the gift/codes shop, the activity portal, and the
    /// field battles tagged with an event. No live world loaded means no seasons and no event
    /// runs: the gate fails closed, so an event-only row stays closed until a world loads.
    pub(crate) fn event_running(&self, key: &str) -> bool {
        let unix_ms = self.event_watch.clock.unwrap_or_else(unix_now_ms);
        (self.event_watch.seasons.as_ref())
            .is_some_and(|areas| areas.calendar().is_running(key, areas, unix_ms))
    }

    /// FRX-7: an event's display name, from the calendar; without one, the key with `_` as
    /// spaces and each word capitalised (R).
    pub(crate) fn event_name(&self, key: &str) -> String {
        let hand = BTreeMap::new();
        let named = (self.event_watch.seasons.as_ref())
            .and_then(|areas| Some(areas.calendar().describe(key, &hand)?.0.to_owned()));
        named.unwrap_or_else(|| {
            let word = |w: &str| {
                let mut letters = w.chars();
                letters.next().map_or_else(String::new, |first| {
                    first.to_uppercase().chain(letters).collect::<String>()
                })
            };
            key.split('_').map(word).collect::<Vec<_>>().join(" ")
        })
    }

    /// gifts-codes: whether calendar event `key` runs now for this session, through the shared
    /// gate (`EventCalendar::is_running`) and the hand toggles this session follows.
    pub(crate) fn gift_event_running(&self, key: &str) -> bool {
        self.event_running(key)
    }

    /// Every calendar event running now, by the same gate, with its run: the local date the run
    /// ends, or `held` while a hand toggle holds it (what a limited gift's stock counts per).
    pub(crate) fn gift_running_events(&self) -> crate::gifts::Events {
        let Some(areas) = self.event_watch.seasons.as_ref() else {
            return crate::gifts::Events::new();
        };
        let unix_ms = self.event_watch.clock.unwrap_or_else(unix_now_ms);
        let calendar = areas.calendar();
        (calendar.keys())
            .filter(|key| self.gift_event_running(key))
            .map(|key| {
                let run = calendar.running_until(key, areas, unix_ms).map_or_else(
                    || "held".to_owned(),
                    |end| event_calendar::local_date(areas.local_minute(end)),
                );
                (key.to_owned(), run)
            })
            .collect()
    }

    fn events_path(&self) -> PathBuf {
        self.live_dir().join(EVENTS_FILE)
    }

    /// Read the open list now (catalogue bind, live folder change, own write),
    /// so an NPC Talk never waits for the first tick to see the file.
    pub(super) fn load_live_events(&mut self) {
        let clock = self.event_watch.clock;
        // The season table the NPC view reads (`Gameplay::load`), so both follow one calendar.
        let content = crate::content::npc_content(&self.content_dir);
        let seasons = match ClientAreas::load(&content) {
            Ok(areas) => Some(areas.watching(&self.live_dir())),
            Err(error) => {
                npc_event(serde_json::json!({
                    "event": "event_calendar_refused", "error": error.to_string(),
                }));
                None
            }
        };
        if let Some(engine) = self.npc_quests.as_mut() {
            engine.set_clock(clock.map(|ms| ms / 1_000));
            if let Some(areas) = &seasons {
                engine.gate_events(areas.calendar().gated_quests());
                // A key the calendar lacks never runs: its quest stays closed, said once here.
                let calendar = areas.calendar();
                let unknown: Vec<u32> = (engine.event_quests())
                    .filter(|(_, key)| !calendar.has_event(key))
                    .map(|(id, _)| id)
                    .collect();
                if !unknown.is_empty() {
                    npc_event(serde_json::json!({"event": "event_quest_unknown_key", "ids": unknown}));
                }
            }
        }
        *self.event_watch = EventWatch {
            seasons,
            clock,
            unsettled: true,
            ..EventWatch::default()
        };
        self.tick_live_events(0, None);
    }

    /// Only trade in the visit the scene has applied. A checkout can precede the next poll.
    /// Reject an expired purchase even between the boundary and the next scene poll.
    pub(super) fn current_visit(&self) -> Option<(u64, u32)> {
        let (phase, left) = merchant_phase(self.event_watch.clock.unwrap_or_else(unix_now_ms));
        (left > 0 && self.event_watch.merchant_phase == Some(phase)).then_some((phase / 2, left))
    }

    /// Apply a changed `events.json` to the quest engine, at most one stat per
    /// second. A refused file closes every event; it and any id that is not a
    /// live event are logged once per file version. World state only: no
    /// packet and no save for the admin's list; an idle tick is one comparison. The same
    /// second's poll follows the event calendar (see the module note).
    /// Returns whether the solo viewer needs a node refresh, including on a stationary tick.
    pub(super) fn tick_live_events(
        &mut self,
        now_ms: u64,
        viewer: Option<(u32, &mut Outcome)>,
    ) -> bool {
        if !self.event_watch.file.due(now_ms) {
            return false;
        }
        let (show_atlas, mut out) = match viewer {
            Some((zone, out)) => (zone == crate::world::OPEN_WORLD_ZONE, Some(out)),
            None => (false, None),
        };
        // The same second's check of repeatable quests coming due (`quest_repeat.rs`).
        if let Some(engine) = self.npc_quests.as_mut() {
            engine.tick_repeats();
        }
        let path = self.events_path();
        let mut moved = match self.event_watch.file.poll_with(&path, now_ms, read_events) {
            Ok(Some(open)) => {
                self.event_watch.admin_open = open;
                true
            }
            Ok(None) => false,
            Err(error) => {
                npc_event(serde_json::json!({
                    "event": "live_events_refused",
                    "error": error.to_string(),
                }));
                self.event_watch.admin_open.clear();
                true
            }
        };
        let unix_ms = self.event_watch.clock.unwrap_or_else(unix_now_ms);
        let (phase, left) = merchant_phase(unix_ms);
        let previous = self.event_watch.merchant_phase.replace(phase);
        let rotated = previous != Some(phase);
        let mut atlas_changed = false;
        if rotated {
            let stops = npc_interaction::MERCHANT_STOPS;
            let run = phase / 2;
            // (R) Vary the starting town each circuit, with no duplicate stops within it.
            let circuit = run / stops.len() as u64;
            let shift = circuit.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32;
            let stop = stops[((run + shift) % stops.len() as u64) as usize];
            // Actor zero matches no spawn. None is reserved for offline catalogue inspection.
            let (id, stone, town) = if left > 0 { stop } else { (0, 0, "") };
            let stall = self.npc_visibility.as_mut().and_then(|view| {
                view.merchant_visit(id);
                if id == 0 { None } else { view.actor_position(id) }
            });
            if let Some(menu) = self.npc_interaction.as_mut() {
                menu.merchant_visit(id);
            }
            if self.npc_coin_shop.as_mut().is_some_and(|shop| shop.expire_visit())
                && let Some(out) = out.as_deref_mut()
            {
                out.replies.push(vec![66, 0, 46, 0]);
            }
            atlas_changed = self.warp.merchant_visit(stone, stall);
            if left > 0 && previous.is_some() && let Some(out) = out.as_deref_mut() {
                out.replies.push(chat::broadcast(&format!(
                    "The Mysterious Merchant has appeared in {town}!"
                )));
            }
        }
        if let Some(areas) = self.event_watch.seasons.as_mut() {
            moved |= areas.poll(unix_ms);
            let day = areas.local_minute(unix_ms).div_euclid(1_440);
            if self.event_watch.local_day.replace(day) != Some(day) {
                moved |= areas.calendar().is_running(presents::EVENT, areas, unix_ms);
            }
        }
        let mut refresh = rotated;
        if moved || out.is_some() && self.event_watch.unsettled {
            atlas_changed |= self.apply_events(unix_ms, out.as_deref_mut());
            refresh |= self.sync_node_gates(true);
        }
        // A 57 replaces the entire table. Publish only the final state for this tick,
        // and only in the open world; returning there sends the current table on entry.
        if show_atlas && atlas_changed && let Some(out) = out {
            out.replies.push(self.warp.definitions_message());
        }
        refresh
    }

    /// The `realm event` arm. T458's `start <key>` and `stop <key>` only stage the world event
    /// for the host, which answers once the admin's transaction commits (`crate::world_events`);
    /// every other verb answers with one line here.
    pub(super) fn realm_event(&mut self, args: &[&str], out: &mut Outcome) -> io::Result<()> {
        match args {
            ["start", key] => out.world_event = Some(WorldEventCommand::Start(key.to_string())),
            ["stop", key] => out.world_event = Some(WorldEventCommand::Stop(key.to_string())),
            _ => {
                let before = self.npc_visibility_revision();
                out.replies.push(chat::system(&self.live_event_command(args)?));
                if self.npc_visibility_revision() != before
                    && let Some(view) = self.npc_visibility.as_mut()
                {
                    out.replies.extend(view.refresh()?);
                }
            }
        }
        Ok(())
    }

    /// `realm event open <id>`, `realm event close <id>` and `realm event list`.
    /// One chat line each; a refusal writes nothing and changes nothing.
    fn live_event_command(&mut self, args: &[&str]) -> io::Result<String> {
        if let ["season", rest @ ..] = args {
            return Ok(self.event_season_command(rest));
        }
        let Some(engine) = self.npc_quests.as_ref() else {
            return Ok("Live events need the quest catalogue.".into());
        };
        let mut live = engine.live_events();
        // A calendar event's quests follow their season; `realm event season` switches those.
        if let Some(areas) = &self.event_watch.seasons {
            let seasonal = areas.calendar().gated_quests();
            live.retain(|id, _| !seasonal.contains(id));
        }
        let (opening, id) = match args {
            ["list"] => {
                let ids = |open: bool| {
                    let ids: Vec<String> = live
                        .iter()
                        .filter(|(_, is_open)| **is_open == open)
                        .map(|(id, _)| id.to_string())
                        .collect();
                    if ids.is_empty() {
                        "none".to_owned()
                    } else {
                        ids.join(", ")
                    }
                };
                return Ok(format!(
                    "Open events: {}. Closed events: {}.",
                    ids(true),
                    ids(false)
                ));
            }
            [verb @ ("open" | "close"), id] => (*verb == "open", *id),
            _ => {
                return Ok(
                    "Usage: realm event open|close <quest id>, realm event list or realm event start|stop <world event key>."
                        .into(),
                );
            }
        };
        let Some(id) = id.parse::<u32>().ok().filter(|id| live.contains_key(id)) else {
            return Ok(format!(
                "{id} is not a live event quest; realm event list names them."
            ));
        };
        let path = self.events_path();
        let mut open = match read_events(&path) {
            Ok(open) => open,
            Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeSet::new(),
            Err(error) => {
                return Ok(format!(
                    "Could not read {EVENTS_FILE}: {error}. Nothing changed."
                ));
            }
        };
        let state = if opening { "open" } else { "closed" };
        let changed = if opening {
            open.insert(id)
        } else {
            open.remove(&id)
        };
        if !changed {
            return Ok(format!("Event {id} is already {state}."));
        }
        if open.len() > MAX_OPEN_EVENTS {
            return Ok(format!(
                "At most {MAX_OPEN_EVENTS} events can be open. Nothing changed."
            ));
        }
        let file = EventsFile {
            schema_version: 1,
            open,
        };
        let text = serde_json::to_string_pretty(&file).map_err(invalid)? + "\n";
        if let Err(error) = crate::character_store::replace_bytes(&path, text.as_bytes()) {
            return Ok(format!(
                "Could not save {EVENTS_FILE}: {error}. Nothing changed."
            ));
        }
        self.load_live_events(); // the acting session applies its own write at once
        Ok(format!("Event {id} is {state}."))
    }

    /// The words of an event toggle, whichever way it was typed (`lower`: the trimmed,
    /// lower-cased chat line): `realm event season <words>`, the short `realm <key> <words>`
    /// for every key of `event_calendar.json` (`realm halloween on`), and the slash forms
    /// `/event <words>` and `/<key> <words>` (`/halloween on`). The stock client runs a line
    /// that starts with `/` in its own console and answers an unknown one itself ("Command not
    /// supported", client 0x00a9e480 and 0x00a9e2d0), so only the `realm` forms leave it; the
    /// slash forms are for a client that sends them. `None`: not an event toggle.
    pub(super) fn season_args<'a>(&self, lower: &'a str) -> Option<Vec<&'a str>> {
        let calendar = self.event_watch.seasons.as_ref()?.calendar();
        let (slash, rest) = match lower.strip_prefix('/') {
            Some(rest) => (true, rest),
            None => (false, lower.strip_prefix("realm ")?),
        };
        let mut words = rest.split_whitespace();
        match words.next()? {
            "event" if slash => Some(words.collect()),
            "event" => (words.next() == Some("season")).then(|| words.collect()),
            key if calendar.has_event(key) => Some(std::iter::once(key).chain(words).collect()),
            _ => None,
        }
    }

    /// Chat's first stop: the realm router's role refusal for any command this account may not
    /// run, then the event toggles. Every form of a toggle is the realm command `season` to the
    /// role table (`account_store::can_run_realm_command` through `developer_command_denied`),
    /// so a refused toggle gets the same line, flag and security-log entry as any other.
    pub(super) fn event_command(&mut self, inner: &[u8], guid: u64) -> io::Result<Option<Outcome>> {
        if let Some(refused) = self.command_refusal(inner, guid)? {
            return Ok(Some(refused));
        }
        let Some(text) = chat::request(inner, guid)? else {
            return Ok(None);
        };
        let lower = text.trim().to_ascii_lowercase();
        let Some(args) = self.season_args(&lower) else {
            return Ok(None);
        };
        let reply = chat::system(&self.event_season_command(&args));
        Ok(Some(Outcome {
            replies: vec![reply],
            ..Outcome::default()
        }))
    }

    /// One event as an admin reads it: its mode, whether it runs, and until or from when.
    /// `until` is when its hand toggle lapses (the event's next calendar edge), if it does.
    fn event_line(areas: &ClientAreas, key: &str, until: Option<u64>, unix_ms: u64) -> String {
        let calendar = areas.calendar();
        let Some((name, mode)) = calendar.describe(key, areas.hand_modes()) else {
            return format!("{key} is not a calendar event");
        };
        let date = |ms: u64| event_calendar::local_date(areas.local_minute(ms));
        let running = calendar.active_at(areas, unix_ms).contains(&key);
        let state = match (mode, running, until) {
            (Mode::On, _, Some(until)) => {
                format!("on, running by hand until {}, then by its dates", date(until))
            }
            (Mode::Off, _, Some(until)) => {
                format!("off, not running by hand until {}, then by its dates", date(until))
            }
            (Mode::On, ..) => "on, running until an admin turns it off".to_owned(),
            (Mode::Off, ..) => "off, not running until an admin turns it on".to_owned(),
            (Mode::Calendar, true, _) => match calendar.running_until(key, areas, unix_ms) {
                Some(end) => format!("calendar, running until {}", date(end)),
                None => "calendar, running".to_owned(),
            },
            (Mode::Calendar, false, _) => match calendar.next_occurrence(key, areas, unix_ms) {
                Some(start) => format!("calendar, not running, next starts {}", date(start)),
                None => "calendar, not running".to_owned(),
            },
        };
        format!("{key} ({name}): {state}")
    }

    /// The event toggles, for admins only (owner 2026-11-09): list the calendar's events, show
    /// one, or set its hand toggle. `on` starts the event and its quests now, `off` ends it now
    /// by the calendar's end rules; either holds until the event's next calendar edge (the
    /// start or end its dates give it next), where the calendar takes over again, or until
    /// `default` clears it (`calendar` also returns it to its dates, over a content mode of on
    /// or off too). The write goes to the live world's `event_overrides.json`; every session
    /// and the gateway's shared world pick it up at their next one-second poll, this one
    /// included. Only the role table's `season` command may use it (admins: a tester's wide
    /// realm rights stop short of a switch that changes the world for every player), and a
    /// refused caller never reaches the file.
    fn event_season_command(&mut self, args: &[&str]) -> String {
        if !self.may_run("season") {
            return "Cannot do that: your account role does not allow this command.".into();
        }
        let Some(areas) = self.event_watch.seasons.as_ref() else {
            return "The event calendar is not loaded.".into();
        };
        let (live, unix_ms) = (self.live_dir(), self.event_watch.clock.unwrap_or_else(unix_now_ms));
        // The answer describes the toggles as the file now holds them, not the last poll.
        let view = |areas: &ClientAreas| {
            let mut view = areas.clone();
            let hands = areas.read_hands(&live, unix_ms).unwrap_or_else(|_| {
                event_calendar::Hands {
                    modes: view.hand_modes().clone(),
                    ..Default::default()
                }
            });
            view.set_hand_modes(hands.modes);
            (view, hands.until)
        };
        let line = |(view, until): &(ClientAreas, BTreeMap<String, u64>), key: &str| {
            Self::event_line(view, key, until.get(key).copied(), unix_ms)
        };
        let (key, mode) = match args {
            [] => {
                let view = view(areas);
                let lines: Vec<String> =
                    (view.0.calendar().keys()).map(|key| line(&view, key)).collect();
                if lines.is_empty() {
                    return "The event calendar is empty.".into();
                }
                return lines.join("; ") + ".";
            }
            [key] if areas.calendar().has_event(key) => return line(&view(areas), key) + ".",
            [key, "on"] => (*key, Some(Mode::On)),
            [key, "off"] => (*key, Some(Mode::Off)),
            [key, "calendar"] => (*key, Some(Mode::Calendar)),
            [key, "default"] => (*key, None),
            _ => {
                return "Usage: realm halloween on|off|calendar (any event key), or realm event season."
                    .into();
            }
        };
        if !areas.calendar().has_event(key) {
            return format!("{key} is not a calendar event; realm event season lists them.");
        }
        // On and off lapse at the event's next calendar edge; `calendar` has no edge to wait for.
        let toggle = mode.map(|mode| {
            let edge = || areas.calendar().next_edge(key, areas, unix_ms);
            (mode, (mode != Mode::Calendar).then(edge).flatten())
        });
        if let Err(error) = event_calendar::write_toggle(&live, key, toggle, unix_ms) {
            // An unreadable file may hold other events' toggles: it is never written over.
            return format!(
                "The event toggle was not saved: {error}. Nothing changed; repair or delete \
                 {} in the live world, then try again.",
                event_calendar::OVERRIDES_FILE
            );
        }
        let view = view(areas);
        let active = view.0.calendar().active_at(&view.0, unix_ms).join(", ");
        let active = if active.is_empty() { "nothing".to_owned() } else { active };
        format!("{}. Active now: {active}.", line(&view, key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("osfr-live-events-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_visit_closes_between_polls_and_the_next_waits_for_its_spawn() {
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let mut game = Gameplay::load(&content, None).unwrap();
        game.set_event_clock(Some(0));
        game.load_live_events();
        assert_eq!(game.current_visit(), Some((0, 7_200)));
        game.set_event_clock(Some(3_600_000));
        assert_eq!(game.current_visit(), Some((0, 3_600)));
        game.set_event_clock(Some(7_199_999));
        assert_eq!(game.current_visit(), Some((0, 1)));
        game.set_event_clock(Some(7_200_000));
        assert_eq!(game.current_visit(), None);
        game.tick_live_events(2_000, None);
        game.set_event_clock(Some(10_799_999));
        assert_eq!(game.current_visit(), None);
        game.set_event_clock(Some(10_800_000));
        assert_eq!(game.current_visit(), None);
        game.tick_live_events(4_000, None);
        assert_eq!(game.current_visit(), Some((1, 7_200)));
    }

    #[test]
    fn the_reader_refuses_everything_outside_the_bounds() {
        let dir = directory("bounds");
        let path = dir.join(EVENTS_FILE);
        let ids = |count: u32| (1..=count).map(|id| id.to_string()).collect::<Vec<_>>();
        let cases = [
            (r#"{"schema_version":1,"open":[3000200]}"#.to_owned(), true),
            (
                format!(r#"{{"schema_version":1,"open":[{}]}}"#, ids(64).join(",")),
                true,
            ),
            (
                format!(r#"{{"schema_version":1,"open":[{}]}}"#, ids(65).join(",")),
                false,
            ),
            (r#"{"schema_version":2,"open":[3000200]}"#.to_owned(), false),
            (
                r#"{"schema_version":1,"open":[3000200],"extra":1}"#.to_owned(),
                false,
            ),
            (r#"{"schema_version":1,"open":[-1]}"#.to_owned(), false),
            (r#"{"schema_version":1,"open":["#.to_owned(), false),
            (
                format!(
                    r#"{{"schema_version":1,"open":[3000200]}}{}"#,
                    " ".repeat(4096)
                ),
                false,
            ),
        ];
        for (text, accepted) in cases {
            fs::write(&path, &text).unwrap();
            assert_eq!(
                read_events(&path).is_ok(),
                accepted,
                "{}",
                &text[..text.len().min(60)]
            );
        }
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(read_events(&path).is_err(), "a directory is refused");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Only a start or stop touches `Outcome::world_event`; the other verbs leave a staged
    /// command alone.
    #[test]
    fn only_a_start_or_stop_stages_the_world_event() {
        let content = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../lab/references/rust-opening-cooking-original-assets");
        let mut game = Gameplay::load(&content, None).unwrap();
        let staged = Some(WorldEventCommand::Stop("kept".into()));
        let mut out = Outcome {
            world_event: staged.clone(),
            ..Outcome::default()
        };
        game.realm_event(&["list"], &mut out).unwrap();
        assert_eq!(out.world_event, staged, "event list leaves it staged");
        assert_eq!(out.replies.len(), 1, "and still answers");
        game.realm_event(&["start", "show"], &mut out).unwrap();
        assert_eq!(
            out.world_event,
            Some(WorldEventCommand::Start("show".into()))
        );
    }

    /// The tick logs a refused file when the poll errors; the watch's
    /// `Rejected` stamp makes that once per file version, not once per second.
    #[test]
    fn a_refused_file_is_reported_once_per_version() {
        let dir = directory("once");
        let path = dir.join(EVENTS_FILE);
        fs::write(&path, "{").unwrap();
        let mut watch = placement_watch::PlacementWatch::default();
        assert!(watch.poll_with(&path, 1_000, read_events).is_err());
        assert_eq!(watch.poll_with(&path, 2_000, read_events).unwrap(), None);
        assert_eq!(watch.poll_with(&path, 3_000, read_events).unwrap(), None);
        fs::remove_file(&path).unwrap();
        assert_eq!(
            watch.poll_with(&path, 4_000, read_events).unwrap(),
            Some(BTreeSet::new()),
            "a deleted file is a change to everything closed"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
