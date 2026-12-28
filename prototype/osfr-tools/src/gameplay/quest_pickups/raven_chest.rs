//! Raven's Treasure Chest: the owner clicks the open chest and gets the
//! three items in tS0B1efkBss, 128–132 s. (R) Reproduce that one observed
//! bundle; the odds and any other possible contents are unknown.
use super::*;
use crate::rewards::{RewardDisplay, encode_display_bundle};

const ITEMS: [(i32, u32); 3] = [(910_231, 1), (910_232, 1), (910_233, 1)];

impl Gameplay {
    pub(super) fn open_raven_chest(
        &mut self,
        inner: &[u8],
        character: &CharacterState,
        target: u64,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        let Some(admission) = self
            .encounter
            .as_ref()
            .and_then(|e| e.raven_chest(target, character, now_ms))
        else {
            return Ok(None);
        };
        npc_interaction::decode_npc_interact_26_8(inner)
            .map_err(|_| invalid("invalid treasure chest interaction request"))?;
        let refuse = |reply| {
            Ok(Some(Outcome {
                replies: vec![reply],
                ..Default::default()
            }))
        };
        if let Err(reply) = admission {
            return refuse(reply);
        }
        if self.activity_busy() {
            return refuse(chat::system(
                "Finish the active activity before opening the treasure.",
            ));
        }

        // Stage the entire bundle once, including its new instance IDs. Only
        // shown stacks take bag space; banked items don't crowd out the prize.
        let (inventory, grant) = match self.inventory.staged_bundle(0, ITEMS.into_iter()) {
            Ok(result) => result,
            Err(error) => {
                eprintln!("Raven chest {target} payout refused: {error}");
                return refuse(chat::system("You cannot open that treasure right now."));
            }
        };
        let room = self
            .inventory
            .state()
            .bag_stacks()
            .max(crate::inventory::BAG_STACKS);
        if inventory.state().bag_stacks() > room {
            return refuse(chat::system(
                "Your bag is full. Make room before opening the treasure.",
            ));
        }

        // Ordinary 50/1 item notifications, not the Mystery Chest panel. For
        // success=1 the base item row has one more i32 (reader 0103c5c0).
        let mut display = RewardDisplay {
            source_guid: target,
            player_guid: character.guid,
            reward_kind: 0,
            icon_id: 0,
            name_id: EncounterEngine::RAVEN_CHEST_NAME,
            rows: Vec::with_capacity(ITEMS.len()),
        };
        for ((item_id, _), &(instance, quantity)) in ITEMS.into_iter().zip(&grant.granted) {
            let item = inventory.presentation(item_id)?;
            let mut row = crate::minigame::WheelSlice {
                item_id,
                name_id: item.name_id,
                icon_id: item.icon_id,
                quantity,
                gender: 0,
            }
            .row();
            row.body.extend(instance.to_le_bytes());
            display.rows.push(row);
        }
        let mut staged = self.clone();
        staged.inventory = inventory;
        let mut out = Outcome {
            changed: grant.changed,
            replies: grant.replies,
            granted_items: grant.granted,
            ..Default::default()
        };
        out.replies
            .push(staged.encounter_mut()?.spend_raven_chest(target)?);
        out.replies.push(encode_display_bundle(
            0,
            0,
            display.rows.len() as i32,
            &display,
        )?);
        staged.npc_inventory_events(self.inventory.state(), &mut out)?;
        *self = staged;
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::BAG_STACKS;

    #[test]
    fn raven_chest_is_click_only_owner_bound_and_retryable_until_the_whole_bundle_fits() {
        let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
        let mut game = Box::new(Gameplay::load(&release, None).unwrap());
        let mut engine = EncounterEngine::load(crate::content::bundled_content(), None).unwrap();
        let owner = CharacterState {
            guid: 77,
            zone_id: 0,
            position: [-665., 2.405, 254.],
            rotation: [0.; 3],
        };
        engine.set_player_guid(owner.guid);
        let mut found = EncounterOutcome::default();
        engine.place_raven_chest(100, &mut found);
        let chest = crate::startup_world::parse_add_npc(&found.replies[0]).unwrap();
        assert_eq!(chest.position[..3], owner.position);
        assert_eq!(chest.name_string_id, 156_971);
        assert_eq!(chest.is_interactable, 1);
        let walked = engine.tick(owner.position, 2, 101).unwrap();
        assert!(walked.rewards.is_empty() && engine.pickup_count() == 1);
        game.encounter = Some(engine);
        let mut click = vec![26, 0, 8, 0];
        click.extend(chest.actor_id.to_le_bytes());
        click.push(1);
        let before = game.inventory.state().clone();
        for visitor in [
            CharacterState {
                guid: 78,
                ..owner.clone()
            },
            CharacterState {
                zone_id: 411,
                ..owner.clone()
            },
            CharacterState {
                position: [-665., 18., 254.],
                ..owner.clone()
            },
        ] {
            let denied = game.handle_in_world(&click, &visitor, 102).unwrap();
            assert!(!denied.changed && !denied.replies.is_empty());
        }
        assert!(game.handle_in_world(&click[..12], &owner, 103).is_err());
        let alive = game.encounter.clone();
        game.encounter_mut()
            .unwrap()
            .receive_field_damage(u32::MAX, 103, true);
        let knocked_out = game.handle_in_world(&click, &owner, 103).unwrap();
        assert!(!knocked_out.changed && knocked_out.granted_items.is_empty());
        assert_eq!(game.inventory.state(), &before);
        game.encounter = alive;

        // Leave room for two new stacks, not three. Even the first two
        // grants and their instance allocations must roll back on refusal.
        let mut bag = before;
        for slot in &mut bag.equipment {
            slot.item_id = 0;
        }
        bag.items.clear();
        bag.next_instance_id = None;
        game.inventory.adopt_state(bag).unwrap();
        game.inventory.grant(0, 75_122, 1).unwrap();
        let mut bag = game.inventory.state().clone();
        let filler = bag.items[0].clone();
        bag.next_instance_id = None;
        bag.items = (1..=(BAG_STACKS - 2) as i32)
            .map(|id| crate::inventory::InventoryItem {
                id,
                ..filler.clone()
            })
            .collect();
        game.inventory.adopt_state(bag.clone()).unwrap();
        let denied = game.handle_in_world(&click, &owner, 104).unwrap();
        assert!(!denied.changed && denied.granted_items.is_empty());
        assert_eq!(game.inventory.state(), &bag);
        game.inventory.consume(1, 1).unwrap();
        let opened = game.handle_in_world(&click, &owner, 105).unwrap();
        assert!(opened.changed && opened.nearby.is_empty());
        let bag = game.inventory.state().clone();
        assert_eq!(bag.bag_stacks(), BAG_STACKS);
        let toast = opened
            .replies
            .iter()
            .find(|p| p.starts_with(&[50, 0, 1, 1]))
            .unwrap();
        assert_eq!(crate::le::u64(toast, 40), Some(chest.actor_id));
        assert_eq!(crate::le::u64(toast, 48), Some(owner.guid));
        assert_eq!(crate::le::i32(toast, 64), Some(3));
        for (i, definition) in [910_231, 910_232, 910_233].into_iter().enumerate() {
            let item = bag
                .items
                .iter()
                .find(|v| v.definition_id == definition)
                .unwrap();
            assert_eq!(item.count, 1);
            assert_eq!(crate::le::i32(toast, 68 + 42 * i + 38), Some(item.id));
        }
        let replay = game.handle_in_world(&click, &owner, 106).unwrap();
        assert!(!replay.changed && replay.replies.contains(&chat::notice(715, 3)));
        assert_eq!(game.inventory.state(), &bag);
        let expired = game.handle_in_world(&click, &owner, 120_100).unwrap();
        assert!(!expired.changed && !expired.replies.contains(&chat::notice(715, 3)));
        assert_eq!(game.inventory.state(), &bag);
    }
}
