//! L081: `realm redeem [code]` for every player and `realm code ...` for admins: the GM panel's
//! `!redeem` and `!code` (Sanctuary PR #163 protocol). Codes live in `crate::redeem_codes`.
use super::*;
use crate::{
    account_store::{AccountStoreLock, STAFF_LOCK_WAIT},
    redeem_codes::{self, Codes},
};

use redeem_codes::{random_code, today};

impl Gameplay {
    // gifts-codes: what the Claim window's gift rows need from the session (`crate::gifts::claim`).

    pub fn take_gift_settlement(&mut self) -> Option<crate::gifts::claim::Settlement> {
        self.gift_settlement.take()
    }

    /// This character's own claim rows (achievement rewards), encoded for the 108/2 list.
    pub(crate) fn gift_claim_rows(&self) -> Vec<Vec<u8>> {
        self.progression_extras.claim_rows()
    }

    /// The folder `gift_catalog.json` is read from: the one the season table comes from.
    pub(crate) fn gift_content_dir(&self) -> PathBuf {
        crate::content::npc_content(&self.content_dir)
    }

    pub(crate) fn gift_presentation(&self, item: i32) -> Option<crate::inventory::ItemPresentation> {
        self.inventory.presentation(item).ok()
    }

    /// The serialized `ClientItemDefinition` a 108/6 carries.
    pub(crate) fn gift_definition(&self, item: i32) -> Option<Vec<u8>> {
        self.inventory.definition_record(item).map(<[u8]>::to_vec)
    }

    pub(crate) fn gift_member(&self) -> bool {
        self.game_rules.membership.is_active_at(current_unix_seconds())
    }

    /// Grant through mail's reward path (stacking, the item tables, pets settled).
    /// Run it on a copy; an error leaves that copy to be dropped.
    pub(crate) fn gift_grant(
        &mut self,
        coins: u32,
        items: &[(i32, u32)],
        now_ms: u64,
    ) -> io::Result<Vec<Vec<u8>>> {
        // A claim settles the entire parcel. Do not consume it and strand unadopted pets.
        let pets: u64 = items.iter()
            .filter(|(id, _)| self.pets.is_adoption_item(*id))
            .map(|(_, count)| u64::from(*count))
            .sum();
        if pets > self.pets.room() as u64 {
            return Err(io::Error::other(format!("this gift needs {pets} free pet slots")));
        }
        match self.mail_grant(coins, items, now_ms) {
            Ok(granted) => Ok(granted.replies),
            Err(error) if crate::inventory::is_full_error(&error) => {
                Err(io::Error::other("your bag is full, make room first"))
            }
            Err(error) => Err(error),
        }
    }

    /// Browse the reconstructed codes, without revealing private GM or event codes.
    pub(super) fn archive_gifts(&self, command: &str, out: &mut Outcome) -> io::Result<()> {
        const PAGE: usize = 8;
        let catalog = crate::gifts::Catalog::load(&self.gift_content_dir())?;
        let entries = catalog.gifts.iter()
            .filter(|gift| gift.enabled && gift.key.starts_with("restored-"))
            .filter_map(|gift| Some((gift.code.as_deref()?, gift.name.as_str())));
        let pages = entries.clone().count().div_ceil(PAGE);
        if pages == 0 {
            out.replies.push(chat::system("No archive gifts are available."));
            return Ok(());
        }
        let page = command.split_whitespace().nth(1)
            .and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).clamp(1, pages);
        out.replies.push(chat::system(&format!(
            "Archive {page}/{pages}: realm archive <page> to browse. Use realm redeem CODE, then Marketplace > Claim."
        )));
        for (code, name) in entries.skip((page - 1) * PAGE).take(PAGE) {
            out.replies.push(chat::system(&format!("{code}: {name}")));
        }
        Ok(())
    }

    pub(super) fn realm_redeem(
        &mut self,
        words: &[&str],
        character: &CharacterState,
        now_ms: u64,
        out: &mut Outcome,
    ) -> io::Result<bool> {
        let Some(path) = redeem_codes::store() else {
            out.replies
                .push(chat::system("This realm has no redeem codes."));
            return Ok(true);
        };
        // A bare `!redeem` (the gold hub tree) opens the panel's code box.
        let Some(code) = words.get(1) else {
            out.replies
                .push(chat::system(&crate::gm_panel::line(&["redeem", "open"])));
            return Ok(true);
        };
        let _lock = AccountStoreLock::acquire_within(path, STAFF_LOCK_WAIT)?;
        let mut codes = Codes::load(path)?;
        let member = self
            .game_rules
            .membership
            .is_active_at(current_unix_seconds());
        match codes.redeem(code, character.guid, member, today()) {
            Err(text) => out.replies.push(chat::system(text)),
            Ok((coins, items)) => {
                // Legacy standalone gateways have no account box. As on the account path,
                // don't install a trial grant if the bag refuses it or the code save fails.
                let mut trial = self.clone();
                let replies = trial.gift_grant(coins, &items, now_ms)?;
                codes.save(path)?;
                *self = trial;
                out.changed = true;
                out.replies.extend(replies);
                let name = redeem_codes::normalize(code);
                out.replies
                    .push(chat::system(&format!("Redeemed code {name}.")));
            }
        }
        Ok(true)
    }

    pub(super) fn realm_code(&mut self, words: &[&str], out: &mut Outcome) -> io::Result<bool> {
        let Some(path) = redeem_codes::store() else {
            out.replies
                .push(chat::system("This realm has no redeem codes."));
            return Ok(true);
        };
        let _lock = AccountStoreLock::acquire_within(path, STAFF_LOCK_WAIT)?;
        let mut codes = Codes::load(path)?;
        match codes.admin(&words[1..], today(), random_code) {
            Ok((lines, changed)) => {
                if changed {
                    codes.save(path)?;
                }
                out.replies
                    .extend(lines.iter().map(|line| chat::system(line)));
            }
            Err(text) => out.replies.push(chat::system(&text)),
        }
        Ok(true)
    }
}
