//! Regional key chests and the separate daily Snowhill Playground prize.
use super::*;
use crate::rewards::{GrantFailure, ItemGrant, apply_grant};

// Client GenderUsage filters each list. Ayani includes both Wristbands and boys' Gloves;
// Blackspore's two girls' Gloves have the same name but distinct definitions (SdVAc6iTuK4).
pub(super) enum Prize {
    Outfit(i32, &'static [i32]),
    Playground(u64),
}

pub(super) fn contents(guid: u64) -> Option<Prize> {
    Some(match guid {
        // Memorial Caves Treasure Chest — Keys (93).
        100_000_103_001 => Prize::Outfit(30550, &[15319, 16795, 18245, 16454, 17817, 16241, 17615, 16056, 17367, 15563, 17212]),
        // Snowhill Treasure Chest — Fancy Keys (94).
        100_000_103_345 => Prize::Outfit(30551, &[15334, 16810, 18260, 16469, 17832, 16256, 17630, 16071, 17382, 15578, 17226]),
        // Briarheart Treasure Chest — Everyday Keys (192).
        100_000_103_411 => Prize::Outfit(30552, &[15280, 16510, 18021, 16480, 17931, 16207, 17647, 15750, 17459, 15375, 17267]),
        // Blackspore Treasure Chest — Useful Keys (193).
        100_000_103_438 => Prize::Outfit(30553, &[15277, 16507, 18018, 16477, 17928, 1454, 16204, 17644, 15747, 17456, 15372, 17264]),
        // Seaside Treasure Chest — Special Keys (194).
        100_000_103_457 => Prize::Outfit(30554, &[15254, 16705, 18220, 17792, 16276, 17692, 15789, 17306, 15663, 17157]),
        // Ayani Treasure Chest — Sacred Keys (195).
        100_000_094_130 => Prize::Outfit(27925, &[15247, 16698, 18213, 17785, 16269, 17685, 15782, 17299, 15656, 17150]),
        snowhill_playground::SUMMIT => Prize::Playground(crate::station_cash::activity_day(current_unix_seconds())),
        _ => return None,
    })
}
const CANNOT: &str = "You cannot open that treasure right now.";

/// Only the receipt persists. The chest returns closed even for its owner.
#[derive(Clone, Copy)]
pub(super) struct Opening {
    guid: u64,
    start: u64,
    burst: bool,
}

impl Gameplay {
    pub(super) fn open_treasure(
        &mut self, character: &CharacterState, now: u64, guid: u64, prize: Prize,
    ) -> io::Result<Outcome> {
        let refuse = |line: &str| Ok(Outcome {
            replies: vec![chat::system(line)],
            ..Outcome::default()
        });
        if self.overworld_actor_distance_sq(character, guid).is_none() {
            return Ok(Outcome::default());
        }
        if self.activity_busy() {
            return refuse("Finish the active activity before opening the treasure.");
        }
        let mut grant = crate::progression_extras::empty_grant();
        grant.display.source_guid = guid;
        grant.display.player_guid = character.guid;
        match prize {
            Prize::Playground(day) => {
                // T4xFGJNlC40 110–120, Global.Text 430017. (R) Server UTC rollover.
                if self.progression_extras.playground_day.is_some_and(|last| last >= day) {
                    return refuse("You have already opened this chest today.");
                }
                grant.coins = 100; // FCZ8pjB5d60 78, independent of the Fancy Keys.
            }
            Prize::Outfit(key, pieces) => {
                // 427778: the receipt also covers a discarded key or outfit.
                if self.progression_extras.has_world_claim(guid) {
                    return refuse("You've already opened this chest and cannot open it again.");
                }
                // (R) Require the actual inventory key. No filmed key loss.
                if !self.inventory.state().items.iter().any(|item| {
                    item.definition_id == key && item.rental.is_none() && item.spendable() > 0
                }) {
                    return refuse("You must have a key to open this chest.");
                }
                if !matches!(self.gender, 1 | 2) {
                    return refuse(CANNOT);
                }
                grant.items = pieces.iter().map(|&definition_id| ItemGrant { definition_id, count: 1 }).collect();
            }
        }
        let rewards = self.reward_snapshot().with_gender(self.gender);
        let (next, replies) = match apply_grant(&rewards, &grant, &format!("explorer-{guid}")) {
            Ok(result) => result,
            Err(GrantFailure::BagFull) => return refuse("Your bag is full. Make room before opening the treasure."),
            Err(_) => return refuse(CANNOT),
        };
        let mut staged = self.clone();
        match prize {
            Prize::Playground(day) => staged.progression_extras.playground_day = Some(day),
            Prize::Outfit(..) if !staged.progression_extras.record_world_claim(guid) => return refuse(CANNOT),
            Prize::Outfit(..) => {}
        }
        let mut out = Outcome { replies, ..Outcome::default() };
        staged.adopt_reward_state(next, &mut out)?;
        out.replies.push(crate::encounter::animation(guid, 1111, false));
        staged.explorer_chests.push(Opening { guid, start: now, burst: false });
        *self = staged;
        Ok(out)
    }

    /// (R) xG-1pEdlvM0 26–30: open, bright gold, gone. rx96ukO5mnI 22: closed again.
    pub(super) fn tick_explorer_chest(
        &mut self, character: &CharacterState, now: u64, out: &mut Outcome,
    ) -> io::Result<()> {
        if self.explorer_chests.is_empty() { return Ok(()) }
        let Some(view) = self.npc_visibility.as_mut() else { return Ok(()) };
        let mut hide = false;
        self.explorer_chests.retain_mut(|opening| {
            let guid = opening.guid;
            let elapsed = now.saturating_sub(opening.start);
            if elapsed >= 4_000 {
                view.pick(guid, opening.start.saturating_add(15_000));
                hide = true;
                return false;
            }
            if !opening.burst && elapsed >= 1_500 {
                opening.burst = true;
                // Shared-field clients keep their known actor set in the gateway, not view.visible().
                if character.zone_id == 0 && let Some(at) = view.actor_position(guid)
                    && flat_distance(at, character.position) < 25.
                    && (at[1] - character.position[1]).abs() < 12.
                {
                    out.replies.push(crate::encounter::animation(guid, 1301, true));
                    out.replies.push(crate::abilities::effect_packets::encode_play_composite_effect(
                        guid, 5596, at,
                    ));
                }
            }
            true
        });
        if hide { out.replies.extend(view.refresh()?); }
        Ok(())
    }
}
