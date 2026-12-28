//! rc-0136 F4: world dressing that answers a click. Wild plants and holiday figures are extra
//! spawns with no content NPC row, so a click used to log `unknown_runtime_guid` and answer
//! nothing ("Gathering plants doesn't work at all"). Their `npc_presentation.json` row now says
//! what a click gets (`Click`): a plant gives its harvest item once per regrow time for this
//! player, a figure says its line. Range and busy follow the gathering nodes; a refusal or a
//! spent plant answers one chat line and changes nothing.
//!
//! A dig spawn opens its ordinary hunt through the Games window gates. Its bound NPC
//! still owns quest dialogue and the named board when that objective is actually open.
use super::*;
use crate::{
    activity_portal::Kind,
    harvest_nodes::{Denied, Gather},
    inventory::BAG_STACKS,
};

/// (R) Click reach for dressing, the gathering nodes' `interact_range`.
const REACH_M: f32 = 12.0;

impl Gameplay {
    pub(super) fn dressing_click_26_8(
        &mut self,
        inner: &[u8],
        character: &CharacterState,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        let (true, Some(target)) = (inner.starts_with(&[26, 0, 8, 0]), le::u64(inner, 4)) else {
            return Ok(None);
        };
        let key = self.content_npc_key(target);
        let in_reach = |at: [f32; 3]| {
            let reach = (at.iter().zip(character.position))
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f32>();
            character.zone_id == 0 && reach <= REACH_M * REACH_M
        };
        if let Some(game) = self.npc_interaction.as_ref().and_then(|table| table.dig_site_game(target)) {
            if let Some(key) = key {
                // A standalone NPC dig is menu-only. A bound prop has a second, distinct
                // row keyed by its runtime GUID for clicks outside the quest steps.
                if key == target || self.npc_quests.as_ref().is_some_and(|quests| {
                    crate::quest_markers::marker_for(quests, key).is_some()
                        || self.npc_interaction.as_ref()
                            .and_then(|table| table.dig_site_game(key))
                            .is_some_and(|named| quests.wants_minigame(named))
                }) {
                    return Ok(None);
                }
            }
            let Some(at) = self.npc_visibility.as_ref().and_then(|world| world.actor_position(target)) else {
                return Ok(None);
            };
            npc_interaction::decode_npc_interact_26_8(inner)
                .map_err(|_| invalid("invalid NPC interaction request"))?;
            if !in_reach(at) {
                return Ok(Some(Outcome {
                    replies: vec![chat::system(&Denied::TooFar.message())],
                    ..Outcome::default()
                }));
            }
            let hunt = Kind::Gather {
                gather: Gather::Artifact,
            };
            return self.begin_portal_game(game, hunt, character, now_ms).map(Some);
        }
        if key.is_some() {
            return Ok(None);
        }
        let Some((click, position, name, picked_until)) = self
            .npc_visibility
            .as_ref()
            .and_then(|visibility| visibility.dressing(target))
        else {
            return Ok(None);
        };
        npc_interaction::decode_npc_interact_26_8(inner)
            .map_err(|_| invalid("invalid NPC interaction request"))?;
        let mut out = Outcome::default();
        if !in_reach(position) {
            out.replies
                .push(chat::system(&Denied::TooFar.message()));
            return Ok(Some(out));
        }
        if self.activity_busy() {
            out.replies.push(chat::system(&Denied::Busy.message()));
            return Ok(Some(out));
        }
        if let Some((id @ (421142 | 422872 | 420986), _)) = self.npc_table().and_then(|v| v.actor_name_at(target)) {
            return self.snowball_click(character, target, id, position, now_ms).map(Some);
        }
        let name = name.as_deref().unwrap_or("plant");
        if let Some(line) = click.say_string_id {
            out.replies.push(chat::string_say(target, line));
        }
        let Some(item) = click.item_id else {
            // (R) rc-0136 F4 gather 2: a kind with no served item (Wildroot, Briarapple) still
            // answers, so the click is never silent.
            if click.say_string_id.is_none() {
                out.replies.push(chat::system(&format!(
                    "There is nothing to gather from the {name} right now."
                )));
            }
            return Ok(Some(out));
        };
        if now_ms < picked_until {
            out.replies.push(chat::system(&Denied::Gone.message()));
            return Ok(Some(out));
        }
        if self.opening_twins.contains(&target)
            && self.opening.as_ref().is_some_and(|o| o.wants_actor(target))
        {
            // One body, one payout route: the tutorial's menu and job check own this step.
            return Ok(None);
        }
        // USbT8xq59VY 1156–58 and T6Y-Ag98Oeg 960: the wild pick pays a
        // Chef bundle first, then three samples. Board and tutorial grants are separate.
        let grant: &[(i32, u32)] = match item {
            2880 => &[(item, 1), (38_751, 3)],
            2884 => &[(item, 1), (38_738, 3)],
            _ => &[(item, 1)],
        };
        let limit = self.inventory.state().bag_stacks().max(BAG_STACKS);
        let (bag, reward) = match self.inventory.staged_bundle(0, grant.iter().copied()) {
            Ok((bag, reward)) if bag.state().bag_stacks() <= limit => (bag, reward),
            _ => {
                out.replies.push(chat::system(
                    "Your bag is full. Make room before gathering.",
                ));
                return Ok(Some(out));
            }
        };
        out.replies.extend(reward.replies);
        if grant.len() > 1 {
            // Send the two receipts before goal updates, using the granted deltas
            // and actual instance IDs even when both stacks already existed.
            for (&(definition, _), &(instance, units)) in grant.iter().zip(&reward.granted) {
                out.replies.push(crate::mystery_chest::item_toast(
                    target, character.guid, instance, definition, units, 0, bag.presentation(definition)?,
                )?);
            }
        }
        out.granted_items = reward.granted;
        out.changed = reward.changed;
        let mut staged = self.clone();
        staged.inventory = bag;
        if let Err(error) = staged.npc_inventory_events(self.inventory.state(), &mut out) {
            npc_event(serde_json::json!({
                "event": "dressing_refused", "guid": target, "reason": error.to_string()
            }));
            let refused = chat::system("You cannot gather that right now.");
            return Ok(Some(Outcome {
                replies: vec![refused],
                ..Outcome::default()
            }));
        }
        staged.plant_picked(character.guid, target, now_ms, Some(click.regrow_seconds), &mut out)?;
        out.replies
            .push(chat::system(&format!("You gathered from the {name}.")));
        npc_event(serde_json::json!({
            "event": "dressing_harvest", "guid": target, "item": item
        }));
        *self = staged;
        Ok(Some(out))
    }

    /// A tutorial step may need several bundles from the same plant. Animate each
    /// credited pick, but start the ordinary cooldown only on the last bundle.
    pub(in crate::gameplay) fn plant_picked(
        &mut self,
        player: u64,
        target: u64,
        now_ms: u64,
        regrow_seconds: Option<u32>,
        out: &mut Outcome,
    ) -> io::Result<()> {
        // Resources/AnimationTypes.xml: farm_pick, a one-shot, not a base pose.
        let motion = crate::encounter::animation(player, 3_900_011, false);
        out.nearby.push(motion.clone());
        out.replies.push(motion);
        if let (Some(seconds), Some(view)) = (regrow_seconds, self.npc_visibility.as_mut()) {
            view.harvest_plant(target, now_ms, seconds);
            out.replies.extend(view.refresh()?);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wild_leaf_samples_and_bundle_fit_and_pay_together_once_per_regrow() {
        let release = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
        let mut base = Gameplay::load(&release, None).unwrap();
        // Leave room for the bundle but not the second stack.
        for tint in 1..BAG_STACKS as i32 {
            if base.inventory.state().bag_stacks() == BAG_STACKS - 1 {
                break;
            }
            base.inventory.grant_with_tint(0, 76_624, 1, tint).unwrap();
        }
        for (target, bundle, sample, sample_name, icon) in [
            (100_000_033_495_u64, 2880, 38_751, 148540, 7196),
            (100_000_001_694, 2884, 38_738, 148527, 7182),
        ] {
            let mut game = base.clone();
            let player = CharacterState {
                guid: 1,
                zone_id: 0,
                position: game.npc_table().unwrap().actor_position(target).unwrap(),
                rotation: [0.0, 0.0, 1.0],
            };
            game.update_npc_visibility(&player).unwrap();
            let packet = npc_interaction::NpcInteractRequest { target, trailing_flag: false }.encode();
            let pick = |game: &mut Gameplay, now| {
                game.dressing_click_26_8(&packet, &player, now).unwrap().unwrap()
            };
            let before = game.inventory.state().clone();
            let denied = pick(&mut game, 1_000);
            assert_eq!(denied.replies, [chat::system("Your bag is full. Make room before gathering.")]);
            assert!(!denied.changed && denied.nearby.is_empty());
            assert_eq!(game.inventory.state(), &before);

            game.inventory.consume_definition(76_624, 1).unwrap();
            for (now, picks) in [(2_000, 1), (302_000, 2)] {
                let paid = pick(&mut game, now);
                let bag = game.inventory.state();
                assert_eq!(bag.coins, before.coins);
                assert_eq!(bag.bag_stacks(), BAG_STACKS);
                let mut receipts = paid.replies.iter().filter(|p| p.starts_with(&[50, 0, 1, 1]));
                for (id, units) in [(bundle, 1), (sample, 3)] {
                    let stack = bag.items.iter().find(|row| row.definition_id == id).unwrap();
                    assert_eq!(stack.count, picks * units);
                    let toast = receipts.next().unwrap();
                    assert_eq!(le::i32(toast, 16), Some(3));
                    assert_eq!(le::u32(toast, 85), Some(units));
                    assert_eq!(le::i32(toast, 89), Some(id));
                    assert_eq!(le::i32(toast, 106), Some(stack.id));
                    if id == sample {
                        assert_eq!(le::i32(toast, 73), Some(icon));
                        assert_eq!(le::i32(toast, 81), Some(sample_name));
                    }
                }
                assert!(receipts.next().is_none());
                let after = bag.clone();
                let spent = pick(&mut game, now + 1);
                assert_eq!(spent.replies, [chat::system(&Denied::Gone.message())]);
                assert_eq!(game.inventory.state(), &after);
            }
        }
    }
}
