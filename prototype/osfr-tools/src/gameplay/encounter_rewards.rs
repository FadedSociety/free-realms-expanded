//! Encounter payout application: one reward at a time, with the live wallet
//! and active job deciding whether the pair can be represented.
//!
//! The developer `realm win`, `realm exit` and `realm retry` routes also need
//! the encounter engine; a content set without one gets one bounded line back
//! instead of an `unwrap` that would disconnect the session.
//!
//! A field kill or battle win is already a server-authoritative fact when its
//! payout is applied. A pair the wallet or the active job cannot take (the wire
//! coin field is `i32`, experience is `u32`) is therefore refused whole, logged
//! and answered with one system line instead of faulting the shared-field tick
//! for every other player. The refusal says the reward, any prize item and any
//! chance drop it carried were not granted, so a capped player knows where the
//! item went.
use super::*;

/// (R) Local copy: no recovered client locale row exists for this refusal.
const REWARD_UNREPRESENTABLE: &str = "This reward, any prize item and any chance drop it carried were not granted: your coin balance or active job is at its limit.";

/// (R) The same for a developer route that needs an encounter engine and has none.
const NO_ACTIVE_ENCOUNTER: &str = "No encounter is active.";

/// (R) The same refusal for a finished derby's flat completion payout (`derby_session.rs`). No
/// recovered client locale row names it either, so it uses one bounded local line.
pub(super) const DERBY_PAYOUT_REFUSED: &str = "Your demolition derby completion reward was not granted: your coin balance or Demo Derby Driver progress is at its limit.";

pub(super) struct PaidEncounterReward {
    pub coins: u32,
    pub stars: u32,
    pub items: Vec<crate::rewards::RewardBundleRow>,
}

impl Gameplay {
    /// The active encounter engine, or one bounded refusal. Every developer
    /// route that needs the engine goes through here instead of an `unwrap`.
    fn active_encounter(&mut self, out: &mut Outcome) -> Option<&mut EncounterEngine> {
        if self.encounter.is_none() {
            out.replies.push(chat::system(NO_ACTIVE_ENCOUNTER));
        }
        self.encounter.as_mut()
    }

    /// A40: coins this session picked up from enemies' coin piles (random, so a check of what a
    /// fight or quest pays subtracts them).
    pub fn pile_coins(&self) -> u32 {
        self.encounter.as_ref().map_or(0, EncounterEngine::pile_coins)
    }

    /// Apply the developer `realm win` route to the active encounter. A content
    /// set without an encounter engine refuses with feedback, never a panic.
    pub(super) fn developer_win(&mut self, now_ms: u64, out: &mut Outcome) -> io::Result<()> {
        let Some(encounter) = self.active_encounter(out) else {
            return Ok(());
        };
        let result = encounter.debug_win(now_ms)?;
        self.apply_encounter(result, out)
    }

    /// Apply the developer `realm exit` route to the active encounter. A content
    /// set without an encounter engine refuses with feedback, never a panic.
    pub(super) fn developer_exit(&mut self, out: &mut Outcome) -> io::Result<()> {
        let Some(encounter) = self.active_encounter(out) else {
            return Ok(());
        };
        let result = encounter.exit()?;
        self.apply_encounter(result, out)
    }

    /// Apply the developer `realm retry` route to a lost encounter. The engine
    /// ignores the job id today; pass the real active job if one is loaded.
    pub(super) fn developer_retry(&mut self, now_ms: u64, out: &mut Outcome) -> io::Result<()> {
        let active = self
            .profiles
            .as_ref()
            .map_or(0, |profiles| profiles.active());
        let Some(encounter) = self.active_encounter(out) else {
            return Ok(());
        };
        let result = encounter.retry(active, now_ms)?;
        self.apply_encounter(result, out)
    }

    /// Return settled coins and stars, after boosts. An unrepresentable reward is
    /// refused whole for this player and leaves the rest of the outcome alone;
    /// inventory/item refusals keep the existing atomic `grant_bundle` rule.
    pub(super) fn apply_encounter_reward(
        &mut self,
        reward: crate::encounter::EncounterReward,
        out: &mut Outcome,
    ) -> io::Result<Option<PaidEncounterReward>> {
        // L087: a live coin booster raises the coins here; `award_job_xp` raises the stars.
        let boost = self.consumable_effects.boost();
        let coins = boost.coins(reward.coins);
        // L927: a field kill pays the active job's per-kill `activity_xp` in place of its row's
        // XP; a row that pays none still pays none.
        let job_xp = match self.profiles.as_ref() {
            Some(profiles) if reward.kill_xp > 0 => {
                profiles
                    .kill_xp(profiles.active())
                    .map_or(reward.job_xp, |rate| {
                        reward
                            .job_xp
                            .saturating_sub(reward.kill_xp)
                            .saturating_add(rate)
                    })
            }
            _ => reward.job_xp,
        };
        let stars = boost.stars(job_xp);
        let coins_fit = self.inventory.can_grant_coins(coins);
        let xp_fit = job_xp == 0
            || self
                .profiles
                .as_ref()
                .is_some_and(|profiles| profiles.can_add_experience(stars));
        if !coins_fit || !xp_fit {
            eprintln!(
                "encounter reward refused: coins={} job_xp={}",
                reward.coins, job_xp
            );
            out.replies.push(chat::system(REWARD_UNREPRESENTABLE));
            return Ok(None);
        }
        let start = out.granted_items.len();
        self.grant_reward(coins, &reward.items, out)?;
        // The victory panel lists what this grant added, not the whole stack or a
        // second roll of the job bonus. The selected wheel slot has its own row.
        let mut items = Vec::new();
        if reward.victory_wheel_coins.is_some() {
            let granted = reward.items.iter().zip(&out.granted_items[start..]);
            for (index, (&(id, _), &(instance, quantity))) in granted.enumerate() {
                if Some(index) != reward.victory_wheel_item
                    && let Ok(item) = self.inventory.presentation(id)
                {
                    items.push(crate::rewards::granted_item(id, item, instance, quantity));
                }
            }
        }
        if job_xp > 0 {
            self.award_job_xp(job_xp, out)?;
        }
        if let Some((source, recipient)) = reward.reward_toast {
            if let Some(engine) = self.encounter.as_mut() {
                engine.record_paid_rewards(coins, stars, 0);
            }
            out.replies.push(crate::kart_rewards::reward_bundle_toast(source, recipient, coins, stars)?);
        }

        // A wheel prize and a power-up drop can both be immediate gifts. Only a
        // successful grant should trigger the bag scan, once for the whole payout.
        let mut gifted = self.mystery_chests.as_ref().is_some_and(|table| {
            reward.items.iter().any(|&(item, _)| table.is_gift(item))
        });
        // A chance drop lands only if the bag takes it whole; a full bag loses
        // the drop, never the win's coins, prize or XP (T658).
        for &(item, count) in &reward.bonus_items {
            // Apprentice Wizard Shoes share a name, not a wearable model. Resolve at
            // claim time: two contributors can need different fits for the same roll.
            let drop = match (item, self.gender) {
                (76379, 2) => (76380, count),
                _ => (item, count),
            };
            if self.inventory.accepts_reward_bundle(&[drop]) {
                self.grant_reward(0, &[drop], out)?;
                gifted |= self.mystery_chests.as_ref().is_some_and(|table| table.is_gift(drop.0));
            }
        }
        if gifted && let Some(engine) = &self.encounter {
            self.open_gifts(engine.me(), out);
        }
        Ok(Some(PaidEncounterReward { coins, stars, items }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::EncounterReward;

    #[test]
    fn victory_lists_paid_stacks_once_without_the_wheel_landing_or_refused_items() {
        use crate::le::{i32 as int, u32 as uint};

        let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
        let mut game = Box::new(Gameplay::load(&release, None).unwrap());
        let content = crate::content::bundled_content();
        let mut engine = EncounterEngine::load(&content, None).unwrap();
        engine.load_field_battles(&content.join("field_battles.json")).unwrap();
        engine.set_player_guid(77);
        engine.set_player_job(43, 20);
        let home = CharacterState { guid: 77, zone_id: 0, position: [0.; 3], rotation: [0., 0., 1.] };
        engine.begin(13076, home, 43).unwrap();
        engine.on_zone_ready(43, 2000).unwrap();
        game.encounter = Some(engine);
        let stack = game.inventory.grant(0, 38824, 1).unwrap().granted[0].0;
        let pay = |game: &mut Gameplay, coins, items, victory_wheel_item| {
            let win = EncounterReward {
                coins, items, victory_wheel_coins: Some(0), victory_wheel_item, ..Default::default()
            };
            let mut out = Outcome::default();
            game.apply_encounter(EncounterOutcome {
                rewards: vec![win], ..Default::default()
            }, &mut out).unwrap();
            out
        };
        // Precursor: two consumables and the job item. Even an item-only receipt
        // needs a card. Only newly granted units count, not the previous stack.
        let out = pay(&mut game, 0, vec![(38824, 2), (38825, 1), (75901, 1)], None);
        let card = out.replies.iter().find(|p| p.starts_with(&[39, 0, 68])).unwrap();
        assert_eq!(card[40], 1);
        assert_eq!(uint(card, 101), Some(3));
        assert_eq!(out.granted_items.len(), 3);
        assert_eq!(out.granted_items[0], (stack, 2));
        for (index, item) in [38824, 38825, 75901].into_iter().enumerate() {
            let at = 105 + index * 42;
            let (id, added) = out.granted_items[index];
            let art = game.inventory.presentation(item).unwrap();
            assert_eq!(int(card, at), Some(1));
            assert_eq!(int(card, at + 5), Some(art.icon_id));
            assert_eq!(int(card, at + 9), Some(art.icon_tint.max(0)));
            assert_eq!(int(card, at + 13), Some(art.name_id));
            assert_eq!(uint(card, at + 17), Some(added));
            assert_eq!(int(card, at + 21), Some(item));
            assert_eq!(int(card, at + 38), Some(id));
            let held = game.inventory.state().items.iter().find(|i| i.id == id).unwrap();
            assert_eq!((held.definition_id, held.count), (item, added + u32::from(id == stack)));
        }
        // A bonus can be the same definition as the landing. Omit that slot only.
        let mixed = pay(&mut game, 9, vec![(38825, 1), (38825, 2)], Some(0));
        let card = mixed.replies.iter().find(|p| p.starts_with(&[39, 0, 68])).unwrap();
        assert_eq!(uint(card, 41), Some(9));
        assert_eq!(uint(card, 101), Some(1));
        assert_eq!(uint(card, 122), Some(2));
        let refused = pay(&mut game, u32::MAX, vec![(38824, 1)], None);
        assert!(refused.granted_items.is_empty());
        assert!(!refused.replies.iter().any(|p| p.starts_with(&[39, 0, 68])));
    }

    #[test]
    fn apprentice_shoes_follow_the_claimant_not_the_killer() {
        let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
        for (gender, fitted) in [(1, 76379), (2, 76380)] {
            let mut game = Gameplay::load(&release, None).unwrap();
            game.gender = gender;
            let prize = EncounterReward { bonus_items: vec![(76379, 1)], ..Default::default() };
            game.apply_encounter_reward(prize, &mut Outcome::default()).unwrap();
            let bag = game.inventory_state();
            let shoes: Vec<_> = bag.items.iter().filter(|i| matches!(i.definition_id, 76379 | 76380))
                .map(|i| (i.definition_id, i.count)).collect();
            assert_eq!(shoes, [(fitted, 1)]);
            assert!(game.inventory.reward_fits_gender(fitted, gender));
        }
    }

    #[test]
    fn wheel_and_power_up_packs_open_for_the_acting_player_only_on_grant() {
        let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
        let mut game = Gameplay::load(&release, None).unwrap();
        let mut engine = EncounterEngine::load(&crate::content::bundled_content(), None).unwrap();
        engine.set_player_guid(77);
        game.encounter = Some(engine);
        let pack = (10_482, 1);
        for reward in [
            EncounterReward { items: vec![pack], ..Default::default() },
            EncounterReward { bonus_items: vec![pack], ..Default::default() },
        ] {
            let mut out = Outcome::default();
            game.apply_encounter_reward(reward, &mut out).unwrap();
            let mut toasts = out.replies.iter().filter(|p| p.starts_with(&[50, 0, 1]));
            let toast = toasts.next().expect("one gift opening");
            assert_eq!(crate::le::u64(toast, 48), Some(77));
            assert_eq!(crate::le::i32(toast, 85), Some(3));
            assert!(toasts.next().is_none());
        }

        // A gift left in the bag must not get a new roll on an unrelated drop.
        game.inventory.grant(0, pack.0, 1).unwrap();
        let mut out = Outcome::default();
        let other = EncounterReward { bonus_items: vec![(11_002, 1)], ..Default::default() };
        game.apply_encounter_reward(other, &mut out).unwrap();
        assert!(!out.replies.iter().any(|p| p.starts_with(&[50, 0, 1])));
    }
}
