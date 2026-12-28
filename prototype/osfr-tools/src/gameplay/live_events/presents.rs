//! FRX-120: the 2012 Big Present #3 (Polar Bear). Global.Text 441441, 441450,
//! 441932-441946 and 441965: release one challenge a day, allow catch-up, and
//! open presents at Trina on December 25. No native tracker packet is assumed.
use super::*;
use crate::{quest_engine::QuestStatus, rewards, station_cash};

#[cfg(test)]
mod tests;

pub(super) const EVENT: &str = "twelve_days";
const TRINA: u64 = 9_000_000_492;
const BEAR: i32 = 79_447;
const FIRST_BOW: i32 = 78_248;
const QUESTS: [u32; 12] = [
    3_958_511, 3_958_512, 3_958_513, 3_958_514, 3_958_515, 3_958_516,
    3_957_715, 3_958_518, 3_950_114, 3_958_520, 3_953_095, 3_958_522,
];
const ALL: u16 = (1 << QUESTS.len()) - 1;
const OPENING: u8 = 13;

/// A purchased bow, a traded present and a saved quest without a settled receipt
/// are not evidence of a turn-in. The permanent receipt lives in Wallet::earned_rides.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Presents {
    run: i64,
    earned: u16,
}

pub(super) fn day(id: u32) -> Option<u8> {
    QUESTS.iter().position(|&quest| quest == id).map(|i| i as u8 + 1)
}

impl Gameplay {
    pub(super) fn present_window(&self, now: u64) -> Option<(i64, u8)> {
        let areas = self.event_watch.seasons.as_ref()?;
        let (run, today) = areas.calendar().daily_window(EVENT, areas, now)?;
        // (R) An out-of-season hand opening or a rotation is a catch-up window:
        // all twelve can be earned, none is pre-completed or given a free late bow.
        Some((run, today.map_or(OPENING, |n| n.min(i64::from(OPENING)) as u8)))
    }

    fn presents_now(&self) -> Option<(i64, u8)> {
        self.present_window(self.event_watch.clock.unwrap_or_else(unix_now_ms))
    }

    /// A player can be offline from one December to the next, including on the
    /// end screen. Clear only Trina's old records, never unrelated event quests.
    pub(super) fn reset_old_presents(&mut self, run: i64, out: &mut Outcome) {
        if self.twelve_days.is_some_and(|book| book.run == run) {
            return;
        }
        let Some(engine) = &mut self.npc_quests else { return };
        let legacy = self.twelve_days.take().is_none();
        out.changed |= !legacy;
        let mut dropped = Vec::new();
        for id in QUESTS {
            if engine.giver_npc_id(id) != Some(TRINA) {
                continue;
            }
            if engine.progress(id).is_some_and(|p| p.status == QuestStatus::Active) {
                if legacy {
                    // Pre-receipt saves can have a live objective or a pending 49/14.
                    // Keep that progress, never infer a paid day from it. The calendar
                    // still closes any quest that isn't currently available.
                    self.twelve_days = Some(Presents { run, earned: 0 });
                    out.changed = true;
                } else {
                    dropped.push(engine.abandon(id));
                }
            } else {
                out.changed |= engine.forget_completed(id);
            }
        }
        for result in dropped {
            if let Err(error) = self.append_npc_quest_outcome(result, out) {
                npc_event(serde_json::json!({"event": "present_quest_close_failed", "error": error.to_string()}));
            }
        }
    }

    pub(in crate::gameplay) fn present_quest_available(&self, id: u32) -> bool {
        let Some(n) = day(id) else { return true };
        self.presents_now().is_some_and(|(run, today)| {
            n <= today && self.twelve_days.is_none_or(|book| {
                book.run == run && book.earned & (1 << (n - 1)) == 0
            })
        })
    }

    pub(in crate::gameplay) fn start_present_quest(&mut self, id: u32, out: &mut Outcome) {
        let Some(n) = day(id) else { return };
        let Some((run, _)) = self.presents_now() else { return };
        self.twelve_days.get_or_insert(Presents { run, earned: 0 });
        let hint = match n {
            2 => "Talk to Calvin Coldcastle in Snowhill to join Snowball Fighting. Stay until either team lands 80 hits, then return to Trina.",
            6 => "When Snowhill is attacked, take Anti-Snowman Snowballs from a pile and knock out 15 Snowman Invaders.",
            12 => "During the attack, hit the Abominable Snowman ten times with Anti-Snowman Snowballs. You don’t have to defeat him.",
            _ => return,
        };
        out.replies.push(chat::system(hint));
    }

    /// Recheck the live window at settlement, not just when drawing the offer.
    /// Err refuses a stale pending reply; Ok(None) is a normal or late hand-in.
    pub(in crate::gameplay) fn present_turnin(&self, id: u32) -> Result<Option<i32>, ()> {
        let Some(n) = day(id) else { return Ok(None) };
        let (run, today) = self.presents_now().ok_or(())?;
        let book = self.twelve_days.ok_or(())?;
        if book.run != run || n > today || book.earned & (1 << (n - 1)) != 0 {
            return Err(());
        }
        Ok((n == today).then_some(FIRST_BOW + i32::from(n - 1)))
    }

    /// Called only after the pending 49/14 transaction actually paid the daily present.
    pub(in crate::gameplay) fn finish_present_quest(&mut self, id: u32, out: &mut Outcome) {
        let Some(n) = day(id) else { return };
        let Some(book) = &mut self.twelve_days else { return };
        book.earned |= 1 << (n - 1);
        if book.earned == ALL {
            if self.presents_now().is_some_and(|(_, today)| today == OPENING) {
                self.open_big_present(TRINA, out);
            } else {
                out.replies.push(chat::system("All twelve challenges complete! Talk to Trina on present opening day."));
            }
        }
    }

    /// (R) On opening day the twelve earned turn-ins stand in for the retail
    /// tracker. No bow purchase is needed to receive the earned ride. A full bag
    /// leaves the receipt unspent: talk to Trina again after making room.
    pub(in crate::gameplay) fn open_big_present(&mut self, giver: u64, out: &mut Outcome) {
        if giver != TRINA {
            return;
        }
        let Some(book) = self.twelve_days else { return };
        if book.earned != ALL || self.presents_now() != Some((book.run, OPENING)) {
            return;
        }
        let Some(shop) = &mut self.npc_coin_shop else { return };
        if shop.sc_wallet().earned_rides.contains(&(BEAR as u32)) {
            return;
        }
        let Some(engine) = &self.npc_quests else { return };
        if !QUESTS.iter().all(|&id| {
            engine.giver_npc_id(id) == Some(TRINA)
                && engine.progress(id).is_some_and(|p| p.status == QuestStatus::Completed)
        }) || shop.sc_catalogue().earn_only_price(BEAR).is_none() {
            return;
        }
        let mut wallet = shop.sc_wallet().clone();
        wallet.record_earned_ride(BEAR as u32);
        if station_cash::owns_item(self.inventory.state(), BEAR) {
            // No duplicate and no SC alternative, even after trading the original away.
            shop.set_sc_wallet(wallet);
            out.changed = true;
            return;
        }
        let state = self.reward_snapshot();
        let grant = station_cash::Earned { ride: Some(BEAR), ..Default::default() }.grant();
        match rewards::apply_grant(&state, &grant, "twelve-days:big-present-3") {
            Ok((next, packets)) if station_cash::owns_item(next.inventory.state(), BEAR) => {
                // This item-only grant runs inside handle_npc_packet, which raises
                // inventory gains once for the whole action (including a daily gift).
                let Some(shop) = &mut self.npc_coin_shop else { return };
                shop.set_sc_wallet(wallet);
                self.inventory = next.inventory;
                out.changed = true;
                out.replies.extend(packets);
                out.replies.push(chat::system("Big Present 3: you earned the Polar Bear ride!"));
            }
            Err(rewards::GrantFailure::BagFull) => {
                out.replies.push(chat::system("Make room in your bag and talk to Trina again to collect your Polar Bear ride."));
            }
            other => {
                npc_event(serde_json::json!({"event": "big_present_refused", "error": other.err().map(|e| e.to_string())}));
                out.replies.push(chat::system("Trina could not deliver your Polar Bear ride. Please try again."));
            }
        }
    }
}
