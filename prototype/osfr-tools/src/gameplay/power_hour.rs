//! Locale 427339 / 431809: members earn 2x coins in the first hour of play
//! each day. (R) Use the character save and the Daily Wheel's UTC boundary.
//! Only online time advances the counter, never crop catch-up during logout.
use super::Gameplay;
use crate::consumable_effects::Boost;
use serde::{Deserialize, Serialize};

const DAY_MS: u64 = 86_400_000;
const HOUR_MS: u64 = 3_600_000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DailyPlay {
    day: u64,
    played_ms: u64,
}

#[derive(Clone, Default)]
pub(super) struct Clock {
    pub(super) saved: Option<DailyPlay>,
    pub(super) last_ms: Option<u64>,
}

impl Clock {
    fn at(&self, ms: u64, utc: u64) -> DailyPlay {
        let day = utc / DAY_MS;
        let elapsed = ms.saturating_sub(self.last_ms.unwrap_or(ms));
        let mut played = self.saved.unwrap_or(DailyPlay { day, played_ms: 0 });
        if day > played.day {
            // A live session crossed midnight: charge only the new day's part.
            played = DailyPlay { day, played_ms: elapsed.min(utc % DAY_MS) };
        } else {
            played.played_ms = played.played_ms.saturating_add(elapsed);
        }
        played.played_ms = played.played_ms.min(HOUR_MS);
        played
    }
}

impl Gameplay {
    /// Include idle world ticks in the next normal save, not a write per tick.
    pub(crate) fn advance_playtime(&mut self, ms: u64) {
        if self.housing.is_none() || self.power_hour.last_ms.is_some_and(|last| ms <= last) {
            return;
        }
        let play = self.power_hour.at(ms, self.farm_utc_ms());
        self.power_hour.saved = Some(play);
        self.power_hour.last_ms = Some(ms);
    }

    /// The day identifies a new grant even if the last hour was still running
    /// at midnight. Never issue a second grant on a backwards wall-clock jump.
    pub(super) fn farm_power_hour(&self, ms: u64) -> Option<(u64, u64)> {
        let utc = self.farm_utc_ms();
        let member = self.game_rules.membership;
        if !member.is_active_at(utc / 1000) {
            return None;
        }
        let played = self.power_hour.at(ms, utc);
        let mut left = HOUR_MS - played.played_ms;
        if let Some(end) = member.expires_at_unix_seconds {
            left = left.min(end.saturating_mul(1000).saturating_sub(utc));
        }
        (left > 0 && played.day == utc / DAY_MS).then_some((played.day, left))
    }

    pub(super) fn farm_boost(&self, ms: u64) -> Boost {
        let mut boost = self.consumable_effects.boost_at(ms);
        // (R) Both modifiers raise the same coin stat. Add before rounding.
        if self.farm_power_hour(ms).is_some() {
            boost.coins += 100;
        }
        boost
    }
}
