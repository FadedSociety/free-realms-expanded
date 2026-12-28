//! Mystery chest requests, answered before the shared 42 inventory branch, and the 35/6 an
//! equip change sends neighbours (moved out of the `gameplay.rs` hub).
use super::*;

impl Gameplay {
    /// PC text 7365/7366: the costumes' accessories conflict only while the
    /// Super Spooktacular runs. Owning both or wearing them on different jobs is fine.
    pub(super) fn spooktacular_refusal(&self, inner: &[u8]) -> Option<crate::inventory::InventoryOutcome> {
        const FANGS: i32 = 79_138;
        const TAIL: i32 = 79_514;
        let state = self.inventory.state();
        let (profile, slot) = match (inner, inner.len()) {
            ([42, 0, 3, 0, ..], 16) => (le::i32(inner, 8)?, le::i32(inner, 12)?),
            ([42, 0, 8, 0, ..], 20) => (le::i32(inner, 12)?, le::i32(inner, 16)?),
            _ => return None,
        };
        let (requested, opposite, other_slot) = match slot {
            1 => (FANGS, TAIL, 6),
            6 => (TAIL, FANGS, 1),
            _ => return None,
        };
        let id = le::i32(inner, 4)?;
        let tint = le::i32(inner, 8)?;
        let owned = state.items.iter().any(|item| {
            item.definition_id == requested && match inner[2] {
                3 => item.id == id,
                _ => id == requested && item.tint == tint,
            }
        });
        if !owned || !self.event_running("halloween") {
            return None;
        }
        let worn = state.equipment.iter().find(|entry| {
            entry.profile_id == profile && entry.slot == other_slot && entry.item_id != 0
        })?;
        state.items.iter().any(|item| item.id == worn.item_id && item.definition_id == opposite)
            .then(|| crate::inventory::InventoryOutcome {
                replies: vec![chat::system(
                    "You cannot wear Vampire Fangs and a Werewolf Tail together during the Super Spooktacular.",
                )],
                ..Default::default()
            })
    }

    pub(super) fn handle_mystery_chest(
        &mut self,
        inner: &[u8],
        player_guid: u64,
    ) -> io::Result<Option<Outcome>> {
        let Some(content) = &self.mystery_chests else {
            return Ok(None);
        };
        let Some(request) = mystery_chest::parse_request(inner)? else {
            return Ok(None);
        };
        let before = self.inventory.state().clone();
        let member = self
            .game_rules
            .membership
            .is_active_at(current_unix_seconds());
        let result = content.handle(
            &mut self.inventory,
            &mut self.pending_chest,
            request,
            player_guid,
            member,
            self.gender,
        )?;
        let mut out = Outcome {
            replies: result.replies,
            changed: result.changed,
            ..Outcome::default()
        };
        self.npc_inventory_events(&before, &mut out)?;
        Ok(Some(out))
    }

    /// QF: open each gift that reached the bag (`mystery_chests.json` `gifts`): a quest's Mystery
    /// Gift turns into its prize at once. Never fails the turn-in it follows.
    pub(super) fn open_gifts(&mut self, player_guid: u64, out: &mut Outcome) {
        let Some(table) = self.mystery_chests.clone() else {
            return;
        };
        let member = self.game_rules.membership.is_active_at(current_unix_seconds());
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |at| at.as_nanos());
        let draw = |instance, index| crate::mystery_chest_loot::gift_draw(player_guid, instance, index, nanos);
        let (replies, lines) = table.open_gifts(&mut self.inventory, player_guid, member, self.gender, &draw);
        out.changed |= !replies.is_empty();
        out.replies.extend(replies);
        out.replies.extend(lines.iter().map(|line| chat::system(line)));
    }
}

/// (R) 35/6 EquipItemChange a neighbour needs after an active-job equip or
/// unequip. Inventory content names its own player guid in the packet, so the
/// broadcast names the authenticated character instead. An empty model is the
/// client's removal path (`0092f460` case 6).
pub(super) fn item_change_packet(inner: &[u8], guid: u64, replies: &[Vec<u8>]) -> Option<Vec<u8>> {
    if inner.len() == 12 && inner.starts_with(&[42, 0, 2, 0]) {
        let slot = crate::le::i32(inner, 4)?;
        let profile = crate::le::i32(inner, 8)?;
        // The inventory owns the one 35/6 encoder; an empty attachment clears the slot.
        return Some(crate::inventory::equip_change_packet(
            guid, 0, None, slot, profile,
        ));
    }
    let packet = replies
        .iter()
        .find(|packet| packet.starts_with(&[35, 0, 6, 0]))?;
    let mut packet = packet.clone();
    packet.get_mut(4..12)?.copy_from_slice(&guid.to_le_bytes());
    Some(packet)
}

#[test]
fn spooktacular_refuses_the_second_accessory_by_record_or_instance_only_in_season() {
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut game = Gameplay::load(&release, None).unwrap();
    game.set_event_clock(Some(1_792_065_600_000)); // 2026-10-15
    game.load_live_events();
    game.inventory.grant(0, 79_138, 1).unwrap();
    game.inventory.grant_with_tint(0, 79_514, 1, 264).unwrap();
    let fangs = game.inventory.state().items.iter()
        .find(|item| item.definition_id == 79_138).unwrap().id;
    let packet = |opcode, fields: &[i32]| {
        let mut bytes = vec![42, 0, opcode, 0];
        bytes.extend(fields.iter().flat_map(|field| field.to_le_bytes()));
        bytes
    };
    let head = packet(3, &[fangs, 1, 1]);
    let tail = packet(8, &[79_514, 264, 1, 6]);
    assert!(game.handle_inventory(&head).unwrap().changed);
    let before = game.inventory.state().clone();
    let refused = game.handle_inventory(&tail).unwrap();
    assert!(!refused.changed && refused.replies[0].starts_with(&[15, 0, 3, 0]));
    assert_eq!(game.inventory.state(), &before);
    assert!(game.handle_inventory(&packet(2, &[1, 1])).unwrap().changed);
    assert!(game.handle_inventory(&tail).unwrap().changed);
    assert!(!game.handle_inventory(&head).unwrap().changed);
    game.set_event_clock(Some(1_784_116_800_000)); // 2026-07-15
    assert!(game.handle_inventory(&head).unwrap().changed);
}
