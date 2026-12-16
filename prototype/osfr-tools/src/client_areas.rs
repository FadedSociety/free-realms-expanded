//! T457: opcode 89 `PacketSetClientArea`, the server's switch for the client areas that
//! FabledRealmsAreas.xml ships with `AreaEnabled="0"`: always-on areas, month/day seasons and
//! runtime event toggles. Content: `client_areas.json`; a missing file means no areas.
//!
//! Wire (client): case 89 of dispatcher 0x009471a0 (0x00948821) reads through 0x008f6c70 with
//! the trailing-bytes flag set, so reader 0x008d5c60 takes u16 opcode, i32 area id, u8 bool and
//! i32 elapsed. An area the client does not know is dropped (0x008b80a0). 0x00bead80 applies
//! the state only when it differs from the current one, and on enable sets
//! start = timeGetTime() - elapsed (milliseconds, 0x007027f0).

use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

const OPCODE: u16 = 89;
const MAX_AREA_IDS: usize = 256;
/// One bit per season in `ClientAreas::active`.
const MAX_SEASONS: usize = 64;
const DAYS_IN_MONTH: [u8; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    schema_version: u32,
    /// (R) One offset for the whole server; the season dates are local dates.
    #[serde(default)]
    utc_offset_minutes: i32,
    /// Every `AreaEnabled="0"` area in FabledRealmsAreas.xml: the only ids the server switches.
    switchable: Switchable,
    #[serde(default)]
    always_on: Vec<AlwaysOn>,
    #[serde(default)]
    seasons: Vec<Season>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Switchable {
    area_ids: Vec<i32>,
    source: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AlwaysOn {
    area_id: i32,
    source: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Season {
    name: String,
    start_month: u8,
    start_day: u8,
    end_month: u8,
    end_day: u8,
    /// May be empty: a season no client area belongs to still gates events (`is_season_active`).
    area_ids: Vec<i32>,
    source: String,
}

impl Season {
    /// Inclusive on both days; a start after the end wraps the year end.
    fn contains(&self, date: (u8, u8)) -> bool {
        let start = (self.start_month, self.start_day);
        let end = (self.end_month, self.end_day);
        if start <= end {
            start <= date && date <= end
        } else {
            date >= start || date <= end
        }
    }
}

fn valid_date(month: u8, day: u8) -> bool {
    (1..=12).contains(&month) && (1..=DAYS_IN_MONTH[usize::from(month) - 1]).contains(&day)
}

/// Positive, unique, at most `MAX_AREA_IDS`, and (when `within` is given) switchable.
fn valid_ids(ids: &[i32], within: Option<&[i32]>) -> bool {
    let mut seen = BTreeSet::new();
    ids.len() <= MAX_AREA_IDS
        && ids.iter().all(|id| {
            *id > 0 && seen.insert(*id) && within.is_none_or(|within| within.contains(id))
        })
}

impl Content {
    fn validate(&self) -> Result<(), &'static str> {
        let switchable = self.switchable.area_ids.as_slice();
        let mut names = BTreeSet::new();
        let always_on = self
            .always_on
            .iter()
            .map(|row| row.area_id)
            .collect::<Vec<_>>();
        if self.schema_version != 1 {
            Err("schema_version must be 1")
        } else if !(-720..=840).contains(&self.utc_offset_minutes) {
            Err("utc_offset_minutes must be in -720..=840")
        } else if !valid_ids(switchable, None) || self.switchable.source.trim().is_empty() {
            Err("switchable needs at most 256 unique positive area ids and a source")
        } else if !valid_ids(&always_on, Some(switchable))
            || self
                .always_on
                .iter()
                .any(|row| row.source.trim().is_empty())
        {
            Err("always_on rows need a unique switchable area id and a source")
        } else if self.seasons.len() > MAX_SEASONS {
            Err("at most 64 seasons")
        } else if !self.seasons.iter().all(|season| {
            !season.name.trim().is_empty()
                && names.insert(season.name.as_str())
                && valid_date(season.start_month, season.start_day)
                && valid_date(season.end_month, season.end_day)
                && valid_ids(&season.area_ids, Some(switchable))
                && !season.source.trim().is_empty()
        }) {
            Err("seasons need a unique name, valid dates, unique switchable area ids and a source")
        } else {
            Ok(())
        }
    }
}

/// The wall clock the season dates and event toggles use, in unix milliseconds.
pub fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// Client wire for one area: 11 bytes, reader 0x008d5c60. Elapsed past i32 saturates.
fn packet(area_id: i32, enabled: bool, elapsed_ms: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(11);
    out.extend(OPCODE.to_le_bytes());
    out.extend(area_id.to_le_bytes());
    out.push(u8::from(enabled));
    out.extend(i32::try_from(elapsed_ms).unwrap_or(i32::MAX).to_le_bytes());
    out
}

/// Nothing here is saved: a restart or reconnect recomputes from the clock, and event toggles
/// belong to the event that set them.
#[derive(Clone, Debug, Default)]
pub struct ClientAreas {
    content: Arc<Content>,
    /// Event toggles: area id to the unix ms it was switched on.
    toggles: BTreeMap<i32, u64>,
    /// Seasons active at the last `season_changes` evaluation, one bit per season index.
    active: u64,
    /// Unix minute of that evaluation; `None` until the first call records the baseline.
    checked_minute: Option<u64>,
    /// T775: whether the last `season_changes` call moved the active season set, even when those
    /// seasons hold no client area (so no packet was sent). Read with [`Self::season_changed`].
    season_changed: bool,
    /// Event calendar: the hand toggles (event key to mode) laid over the content's modes.
    modes: BTreeMap<String, crate::event_calendar::Mode>,
    /// The calendar read beside this file, and the live hand toggles it follows (if watched).
    calendar: crate::event_calendar::EventCalendar,
    /// Boxed: every session's `Gameplay` holds one of these tables by value.
    hand: Option<Box<crate::event_calendar::HandWatch>>,
    /// T900: each session's area-banner state (104 and 15/2); see [`crate::area_banner`].
    pub banners: crate::area_banner::AreaBanners,
}

impl ClientAreas {
    /// Reads `client_areas.json` from `directory`. A missing file means no areas; a malformed
    /// one is an error naming the file.
    pub fn load(directory: &Path) -> io::Result<Self> {
        let path = directory.join("client_areas.json");
        let named = |error: &dyn std::fmt::Display| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {error}", path.display()),
            )
        };
        let bytes = match std::fs::read(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(named(&error)),
            Ok(bytes) => bytes,
        };
        let content: Content = serde_json::from_slice(&bytes).map_err(|error| named(&error))?;
        content.validate().map_err(|error| named(&error))?;
        let calendar = crate::event_calendar::EventCalendar::load(directory)?;
        let known = |season: &str| content.seasons.iter().any(|row| row.name == season);
        if let Some(season) = calendar.seasons().find(|season| !known(season)) {
            return Err(named(&format!(
                "event_calendar.json names season {season:?}, which is not defined here"
            )));
        }
        Ok(Self {
            content: Arc::new(content),
            calendar,
            ..Self::default()
        })
    }

    /// The event calendar read beside `client_areas.json` (empty when the file is absent).
    pub fn calendar(&self) -> &crate::event_calendar::EventCalendar {
        &self.calendar
    }

    /// Follow the hand toggles in `live_dir` (`event_overrides.json`): [`Self::poll`] and
    /// [`Self::season_changes`] re-read the file when it changes or one of its toggles
    /// lapses (at its event's next calendar edge), at most once a second.
    pub fn watching(mut self, live_dir: &Path) -> Self {
        self.hand = Some(Box::new(crate::event_calendar::HandWatch::new(live_dir)));
        self
    }

    /// The hand toggles `live_dir` holds that are in force at `unix_ms`, each lapse worked out
    /// from this table's calendar ([`crate::event_calendar::read_hands`]).
    pub fn read_hands(
        &self,
        live_dir: &Path,
        unix_ms: u64,
    ) -> io::Result<crate::event_calendar::Hands> {
        let edge = |key: &str, since: u64| self.calendar.next_edge(key, self, since);
        crate::event_calendar::read_hands(live_dir, unix_ms, &edge)
    }

    /// The hand toggles in force: event key to mode.
    pub fn hand_modes(&self) -> &BTreeMap<String, crate::event_calendar::Mode> {
        &self.modes
    }

    /// Replace the hand toggles. True when they moved; the next [`Self::season_changes`] then
    /// re-evaluates at once instead of waiting for the minute to turn.
    pub fn set_hand_modes(&mut self, modes: BTreeMap<String, crate::event_calendar::Mode>) -> bool {
        if modes == self.modes {
            return false;
        }
        self.modes = modes;
        if self.checked_minute.is_some() {
            self.checked_minute = Some(u64::MAX);
        }
        true
    }

    /// Re-read the hand toggles when due, then report whether the active seasons moved (always
    /// true on the first call, so a caller applies its gates once at start).
    pub fn poll(&mut self, unix_ms: u64) -> bool {
        let first = self.checked_minute.is_none();
        self.season_changes(unix_ms);
        first || self.season_changed
    }

    /// Local minutes since the unix epoch: the clock the calendar's rotations count in.
    pub fn local_minute(&self, unix_ms: u64) -> i64 {
        // u64::MAX / 60_000 fits an i64, so neither the cast nor the offset can overflow.
        (unix_ms / 60_000) as i64 + i64::from(self.content.utc_offset_minutes)
    }

    /// The calendar's word first (a mode, a hand toggle or a rotation), else the season's dates.
    fn in_season(&self, season: &Season, unix_ms: u64) -> bool {
        (self.calendar)
            .held(&season.name, &self.modes, self.local_minute(unix_ms))
            .unwrap_or_else(|| season.contains(self.month_day(unix_ms)))
    }

    /// (month, day) of `unix_ms` after the UTC offset, by Howard Hinnant's public-domain
    /// `civil_from_days`.
    fn month_day(&self, unix_ms: u64) -> (u8, u8) {
        // u64::MAX / 60_000 fits an i64, so neither the cast nor the offset can overflow.
        let minutes = (unix_ms / 60_000) as i64 + i64::from(self.content.utc_offset_minutes);
        let day_of_era = (minutes.div_euclid(1440) + 719_468).rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        };
        (month as u8, day as u8)
    }

    fn active_mask(&self, unix_ms: u64) -> u64 {
        self.content
            .seasons
            .iter()
            .enumerate()
            .filter(|(_, season)| self.in_season(season, unix_ms))
            .fold(0, |mask, (index, _)| mask | 1 << index)
    }

    /// The fixed offset local time uses (no daylight saving).
    pub fn utc_offset_minutes(&self) -> i32 {
        self.content.utc_offset_minutes
    }

    /// The annual start (month, day) only inside the season's natural dates. The calendar
    /// distinguishes this schedule from a rotation or an out-of-season hand toggle.
    pub(crate) fn dated_start(&self, name: &str, unix_ms: u64) -> Option<(u8, u8)> {
        let season = self.content.seasons.iter().find(|s| s.name == name)?;
        season.contains(self.month_day(unix_ms)).then_some((season.start_month, season.start_day))
    }

    /// `None` for a season the content does not define.
    pub fn season_state(&self, name: &str, unix_ms: u64) -> Option<bool> {
        self.content
            .seasons
            .iter()
            .find(|season| season.name == name)
            .map(|season| self.in_season(season, unix_ms))
    }

    /// Unknown season names are never active.
    pub fn is_season_active(&self, name: &str, unix_ms: u64) -> bool {
        self.season_state(name, unix_ms) == Some(true)
    }

    /// Areas held on by always-on rows, the seasons in `seasons`, or an event toggle.
    fn held(&self, seasons: u64) -> BTreeSet<i32> {
        let mut held = self
            .content
            .always_on
            .iter()
            .map(|row| row.area_id)
            .collect::<BTreeSet<_>>();
        for (index, season) in self.content.seasons.iter().enumerate() {
            if seasons & 1 << index != 0 {
                held.extend(&season.area_ids);
            }
        }
        held.extend(self.toggles.keys());
        held
    }

    /// One enable per held area for a client that just loaded the world. Always-on and season
    /// areas start at elapsed 0 (R); a toggled area reports the time since its event began.
    pub fn world_ready_packets(&self, unix_ms: u64) -> Vec<Vec<u8>> {
        self.held(self.active_mask(unix_ms))
            .into_iter()
            .map(|id| {
                let since = self
                    .toggles
                    .get(&id)
                    .map_or(0, |at| unix_ms.saturating_sub(*at));
                packet(id, true, since)
            })
            .collect()
    }

    /// An event switches `area_id`. Returns the packet every loaded client needs, or `None` when
    /// clients see no change: an id that is not switchable (state untouched), a repeat, or an
    /// area an always-on row or an active season still holds (the toggle is still recorded).
    pub fn set_area(&mut self, area_id: i32, on: bool, now_ms: u64) -> Option<Vec<u8>> {
        let switchable = self.content.switchable.area_ids.contains(&area_id);
        if !switchable || self.toggles.contains_key(&area_id) == on {
            return None;
        }
        let seasons = self.active_mask(now_ms);
        let shown = self.held(seasons).contains(&area_id);
        if on {
            self.toggles.insert(area_id, now_ms);
        } else {
            self.toggles.remove(&area_id);
        }
        (self.held(seasons).contains(&area_id) != shown).then(|| packet(area_id, on, 0))
    }

    /// Enable/disable packets for areas whose season state changed since the last call.
    /// Evaluates at most once per wall-clock minute; the first call only records the baseline
    /// (clients that loaded before it got the clock's areas from `world_ready_packets`). A clock
    /// that moves backwards is just another date, so an area is never enabled twice in a row.
    /// No seasons: no work and no allocation. A boundary with no area to switch is reported by
    /// [`Self::season_changed`] instead, so seasonal content that is not a client area follows
    /// the same clock.
    pub fn season_changes(&mut self, unix_ms: u64) -> Vec<Vec<u8>> {
        self.season_changed = false;
        // The watch steps out while it polls, so a lapse can be asked of this table's calendar.
        if let Some(mut hand) = self.hand.take() {
            let edge = |key: &str, since: u64| self.calendar.next_edge(key, self, since);
            let modes = hand.poll(unix_ms, &edge);
            self.hand = Some(hand);
            if let Some(modes) = modes {
                self.set_hand_modes(modes);
            }
        }
        let minute = unix_ms / 60_000;
        if self.content.seasons.is_empty() || self.checked_minute == Some(minute) {
            return Vec::new();
        }
        let first = self.checked_minute.replace(minute).is_none();
        let active = self.active_mask(unix_ms);
        if first || active == self.active {
            self.active = active;
            return Vec::new();
        }
        self.season_changed = true;
        let (before, after) = (self.held(self.active), self.held(active));
        self.active = active;
        before
            .difference(&after)
            .map(|id| packet(*id, false, 0))
            .chain(after.difference(&before).map(|id| packet(*id, true, 0)))
            .collect()
    }

    /// T775: whether the last [`Self::season_changes`] call moved the active season set. The
    /// caller re-evaluates season-gated content when it did, even if no area changed.
    pub fn season_changed(&self) -> bool {
        self.season_changed
    }
}
