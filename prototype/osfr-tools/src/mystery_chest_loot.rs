//! Local loot bindings; the original drop distribution was not supplied.
//! Presentation and inventory commits use the recovered chest protocol.
use crate::{
    chat,
    inventory::{BAG_STACKS, Inventory, InventoryOutcome},
    mystery_chest::{self, Request},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read},
    path::Path,
};

const KEY: i32 = 78137;
const MAX_CONTENT: usize = 256 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    definition_id: i32,
    rewards: Vec<Prize>,
    /// L093: content provenance; the server never reads it.
    #[serde(default)]
    #[allow(dead_code)]
    source: String,
}

/// One prize: coins (gifts only), a bare item id, or an item with rules (1 boy, 2 girl). Wiki
/// (Mystery Chest page): the Sci-Fi chest's Flying Saucer was a members' prize, and the Chest of Wonders held a
/// boys' Desert Traveler set and a girls' Elegant Desert set.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(untagged, deny_unknown_fields)]
enum Prize {
    Item(i32),
    Coins {
        coins: u32,
    },
    Ruled {
        item: i32,
        #[serde(default)]
        members: bool,
        #[serde(default)]
        gender: Option<i32>,
        /// QF: how many of the item one draw pays.
        #[serde(default = "one")]
        count: u32,
        /// QF: the prize's odds against the others (all 1: equal odds).
        #[serde(default = "one")]
        weight: u32,
    },
}

fn one() -> u32 {
    1
}

impl Prize {
    fn item(self) -> io::Result<(i32, u32)> {
        match self {
            Self::Item(item) => Ok((item, 1)),
            Self::Ruled { item, count, .. } => Ok((item, count)),
            Self::Coins { .. } => Err(invalid("expected an item prize")),
        }
    }

    fn weight(self) -> u32 {
        match self {
            Self::Item(_) | Self::Coins { .. } => 1,
            Self::Ruled { weight, .. } => weight,
        }
    }

    /// Whether this player may draw it. An unknown gender (0) draws no gendered prize.
    fn fits(self, member: bool, gender: i32) -> bool {
        match self {
            Self::Item(_) | Self::Coins { .. } => true,
            Self::Ruled {
                members,
                gender: only,
                ..
            } => (member || !members) && only.is_none_or(|only| only == gender),
        }
    }
}

/// One prize drawn by weight among those this player may draw; `draw` picks.
fn draw_prize(prizes: &[Prize], member: bool, gender: i32, draw: u64) -> Option<Prize> {
    let fits: Vec<Prize> = (prizes.iter().copied()).filter(|p| p.fits(member, gender)).collect();
    let total: u64 = fits.iter().map(|prize| u64::from(prize.weight())).sum();
    let mut pick = draw.checked_rem(total)?;
    for prize in fits {
        let weight = u64::from(prize.weight());
        if pick < weight {
            return Some(prize);
        }
        pick -= weight;
    }
    None
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    chests: Vec<Binding>,
    /// QF: gifts, opened the moment they reach the bag (no key, no Use).
    #[serde(default)]
    gifts: Vec<Gift>,
}

/// QF (owner 2026-11-11): a gift item that opens into one weighted draw of its prizes the moment
/// it reaches the bag. The stock client offers no Use for it: the inventory's Use button is drawn
/// only for item type 28 (`inventory` movie `DescriptionPane.equipItem` sends `useItem` for 28
/// only), and the Mystery Gifts are type 6, the type of the client's grab bags (R).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Gift {
    definition_id: i32,
    /// Shown in the chat line that names the opening.
    name: String,
    rewards: Vec<Prize>,
    #[allow(dead_code)]
    source: String,
}

pub struct MysteryChests {
    rewards: BTreeMap<i32, Vec<Prize>>,
    gifts: BTreeMap<i32, (String, Vec<Prize>)>,
}

/// Session-only: a Use can spend only the pair checked for this player. Both stack
/// counts participate in the draw, so changing either needs a fresh confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Confirmation {
    player_guid: u64,
    chest_id: i32,
    chest_definition: i32,
    chest_count: u32,
    chest_tint: i32,
    key_id: i32,
    key_count: u32,
    key_tint: i32,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// 1 to 64 distinct prizes: real items (no chest, no key), gender 1 or 2, count 1 to 1000,
/// weight at least 1. A gift can also have one coin prize that fits the wire balance.
fn check_prizes(inventory: &Inventory, prizes: &[Prize], mut allow_coins: bool) -> io::Result<()> {
    if prizes.is_empty() || prizes.len() > 64 {
        return Err(invalid("invalid chest or reward binding"));
    }
    let mut unique = std::collections::BTreeSet::new();
    for prize in prizes {
        if let Prize::Coins { coins } = prize {
            if !allow_coins || !(1..=i32::MAX as u32).contains(coins) {
                return Err(invalid("only a gift can have one positive i32 coin prize"));
            }
            allow_coins = false;
            continue;
        }
        if let Prize::Ruled { gender, count, weight, .. } = prize {
            if gender.is_some_and(|gender| !matches!(gender, 1 | 2)) {
                return Err(invalid("a chest prize's gender is 1 (boy) or 2 (girl)"));
            }
            if !(1..=1000).contains(count) || *weight == 0 {
                return Err(invalid("a prize's count is 1 to 1000 and its weight at least 1"));
            }
        }
        let (reward, _) = prize.item()?;
        let metadata = inventory.presentation(reward)?;
        if reward == KEY
            || metadata.item_type == 28
            || metadata.icon_id <= 0
            || metadata.name_id <= 0
            || !unique.insert(reward)
        {
            return Err(invalid("invalid chest reward definition"));
        }
    }
    Ok(())
}

impl MysteryChests {
    pub fn load(directory: &Path, inventory: &Inventory) -> io::Result<Option<Self>> {
        let path = directory.join("mystery_chests.json");
        let metadata = match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
            Ok(m) => m,
        };
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(invalid("chest content must be a regular file"));
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take((MAX_CONTENT + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_CONTENT {
            return Err(invalid("chest content exceeds 256 KiB"));
        }
        let document: Document = serde_json::from_slice(&bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if document.schema_version != 1
            || document.chests.len() + document.gifts.len() == 0
            || document.chests.len() > 64
            || document.gifts.len() > 64
        {
            return Err(invalid("invalid chest content version or count"));
        }
        if !document.chests.is_empty() {
            inventory.presentation(KEY)?;
        }
        let mut rewards = BTreeMap::new();
        for binding in document.chests {
            if inventory.presentation(binding.definition_id)?.item_type != 28
                || binding.definition_id == KEY
            {
                return Err(invalid("invalid chest or reward binding"));
            }
            check_prizes(inventory, &binding.rewards, false)?;
            if rewards
                .insert(binding.definition_id, binding.rewards)
                .is_some()
            {
                return Err(invalid("duplicate chest binding"));
            }
        }
        let mut gifts = BTreeMap::new();
        for gift in document.gifts {
            // A type-28 item would be a chest, with the key and the Use button.
            if inventory.presentation(gift.definition_id)?.item_type == 28
                || gift.definition_id == KEY
                || gift.name.trim().is_empty()
                || gift.source.trim().is_empty()
                || rewards.contains_key(&gift.definition_id)
            {
                return Err(invalid("a gift is a named, sourced item that is not a chest"));
            }
            check_prizes(inventory, &gift.rewards, true)?;
            if gifts.insert(gift.definition_id, (gift.name, gift.rewards)).is_some() {
                return Err(invalid("duplicate gift binding"));
            }
        }
        Ok(Some(Self { rewards, gifts }))
    }

    pub(crate) fn is_gift(&self, definition: i32) -> bool {
        self.gifts.contains_key(&definition)
    }

    /// QF: open every gift in `inventory`: each unit is consumed and replaced by one weighted
    /// draw of its prizes, with a 50/1 item panel or coin toast. `draw` gives the roll for an item
    /// instance and the opening's place in this call. Returns the client replies and one chat
    /// line per opening, per gift a full bag kept, or per opening that failed (a failure changes
    /// nothing). At most 100 openings a call (R).
    pub fn open_gifts(
        &self,
        inventory: &mut Inventory,
        player_guid: u64,
        member: bool,
        gender: i32,
        draw: &dyn Fn(i32, usize) -> u64,
    ) -> (Vec<Vec<u8>>, Vec<String>) {
        let (mut replies, mut lines) = (Vec::new(), Vec::new());
        let held: Vec<(i32, i32)> = (inventory.state().items.iter())
            .filter(|item| item.rental.is_none() && self.is_gift(item.definition_id))
            .flat_map(|item| {
                let units = (item.count).saturating_sub(item.consumed_count.saturating_add(item.stored_count));
                std::iter::repeat_n((item.id, item.definition_id), units as usize)
            })
            .take(100)
            .collect();
        for (index, (instance, definition)) in held.into_iter().enumerate() {
            let Some((name, prizes)) = self.gifts.get(&definition) else {
                continue;
            };
            let Some(prize) = draw_prize(prizes, member, gender, draw(instance, index)) else {
                continue;
            };
            match open_gift(inventory, instance, prize, player_guid) {
                Ok(Some(staged)) => {
                    lines.push(format!("You open the {name}."));
                    replies.extend(staged.1);
                    *inventory = staged.0;
                }
                Ok(None) => {
                    lines.push(format!("Make room in your bag to open your {name}."));
                    break;
                }
                Err(error) => lines.push(format!("Your {name} could not be opened: {error}.")),
            }
        }
        (replies, lines)
    }
}

/// One gift instance opened on a staged copy; `None` when the prize would overfill the bag
/// (`BAG_STACKS` shown stacks, or as many as the bag already shows).
fn open_gift(
    inventory: &Inventory,
    instance: i32,
    prize: Prize,
    player_guid: u64,
) -> io::Result<Option<(Inventory, Vec<Vec<u8>>)>> {
    let mut staged = inventory.clone();
    let mut outcome = staged.consume(instance, 1)?;
    let source = u64::try_from(instance).unwrap_or(0);
    if let Prize::Coins { coins } = prize {
        outcome.replies.extend(staged.grant_coins(coins)?.replies);
        outcome.replies.push(crate::kart_rewards::reward_bundle_toast(
            source, player_guid, coins, 0,
        )?);
        return Ok(Some((staged, outcome.replies)));
    }
    let (reward, count) = prize.item()?;
    let metadata = inventory.presentation(reward)?;
    let grant = staged.grant(0, reward, count)?;
    outcome.replies.extend(grant.replies);
    if staged.state().bag_stacks() > inventory.state().bag_stacks().max(BAG_STACKS) {
        return Ok(None);
    }
    for (granted, quantity) in grant.granted {
        let tint = (staged.state().items.iter()).find(|row| row.id == granted).map_or(0, |row| row.tint);
        outcome.replies.push(mystery_chest::item_reward(
            source,
            player_guid,
            granted,
            reward,
            quantity,
            tint,
            metadata.icon_tint,
            metadata.icon_id,
            metadata.name_id,
        )?);
    }
    Ok(Some((staged, outcome.replies)))
}

/// A gift's roll: unpredictable to the player, from the instance, its place in the call and the
/// clock.
pub fn gift_draw(player_guid: u64, instance: i32, index: usize, unix_nanos: u128) -> u64 {
    let digest = Sha256::new()
        .chain_update(player_guid.to_le_bytes())
        .chain_update(instance.to_le_bytes())
        .chain_update((index as u64).to_le_bytes())
        .chain_update(unix_nanos.to_le_bytes())
        .finalize();
    crate::le::u64(&digest, 0).unwrap_or(0)
}

impl MysteryChests {

    pub fn handle(
        &self,
        inventory: &mut Inventory,
        pending: &mut Option<Confirmation>,
        request: Request,
        player_guid: u64,
        member: bool,
        gender: i32,
    ) -> io::Result<InventoryOutcome> {
        // A Use for another instance must not cancel this chest's confirmation (W90).
        let (id, confirmed) = match request {
            Request::Check(id) => {
                *pending = None;
                (id, None)
            }
            Request::Use(id) => (id, pending.take_if(|checked| checked.chest_id == id)),
        };
        let mut held = inventory.state().items.iter().filter(|item| {
            item.rental.is_none() && item.spendable() > item.consumed_count
        });
        let chest = held.clone().find(|item| {
            item.id == id && self.rewards.contains_key(&item.definition_id)
        });
        let key = held.find(|item| {
            item.definition_id == KEY && confirmed.is_none_or(|checked| checked.key_id == item.id)
        });
        let (Some(chest), Some(key)) = (chest, key) else {
            let reply = match request {
                Request::Check(_) => mystery_chest::check_reply(id, false),
                Request::Use(_) => {
                    chat::system("Opening requires an owned Mystery Chest and Mystery Key.")
                }
            };
            return Ok(InventoryOutcome {
                replies: vec![reply],
                ..InventoryOutcome::default()
            });
        };
        let pair = Confirmation {
            player_guid,
            chest_id: id,
            chest_definition: chest.definition_id,
            chest_count: chest.count,
            chest_tint: chest.tint,
            key_id: key.id,
            key_count: key.count,
            key_tint: key.tint,
        };
        if matches!(request, Request::Use(_)) && confirmed != Some(pair) {
            return Ok(InventoryOutcome {
                replies: vec![chat::system("Confirm the Mystery Chest before opening it.")],
                ..InventoryOutcome::default()
            });
        }
        let prizes = &self.rewards[&chest.definition_id];
        if !prizes.iter().any(|prize| prize.fits(member, gender)) {
            return Ok(InventoryOutcome {
                replies: vec![chat::system("Nothing in this Mystery Chest can be yours.")],
                ..InventoryOutcome::default()
            });
        }
        if matches!(request, Request::Check(_)) {
            *pending = Some(pair);
            return Ok(InventoryOutcome {
                replies: vec![mystery_chest::check_reply(id, true)],
                ..InventoryOutcome::default()
            });
        }
        // ponytail: reproducible local selection; replace with recovered roll
        // rules when historical distribution and entropy behavior are known.
        let mut hash = Sha256::new();
        hash.update(player_guid.to_le_bytes());
        hash.update(chest.id.to_le_bytes());
        hash.update(chest.count.to_le_bytes());
        hash.update(key.id.to_le_bytes());
        hash.update(key.count.to_le_bytes());
        let digest = hash.finalize();
        let draw =
            crate::le::u64(&digest, 0).ok_or_else(|| invalid("chest draw digest is short"))?;
        // QF: by weight (equal odds when no prize names one, as before).
        let prize = draw_prize(prizes, member, gender, draw)
            .ok_or_else(|| invalid("chest draw found no prize"))?;
        let (reward, count) = prize.item()?;
        let metadata = inventory.presentation(reward)?;
        let mut staged = inventory.clone();
        let mut outcome = staged.consume(chest.id, 1)?;
        outcome.replies.extend(staged.consume(key.id, 1)?.replies);
        let grant = staged.grant(0, reward, count)?;
        // Only the final shown stacks matter: spending the last key or chest can
        // make room, and a prize may merge into an existing stack.
        if staged.state().bag_stacks() > inventory.state().bag_stacks().max(BAG_STACKS) {
            return Ok(InventoryOutcome {
                replies: vec![chat::system("Make room in your bag to open your Mystery Chest.")],
                ..InventoryOutcome::default()
            });
        }
        let &[(item_id, _)] = grant.granted.as_slice() else {
            return Err(invalid("chest grant missing from inventory"));
        };
        outcome.replies.extend(grant.replies);
        outcome.granted = grant.granted;
        outcome.replies.push(mystery_chest::item_reward(
            chest.id as u64,
            player_guid,
            item_id,
            reward,
            count,
            0, // Inventory::grant grants the untinted item.
            metadata.icon_tint,
            metadata.icon_id,
            metadata.name_id,
        )?);
        *inventory = staged;
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L086: members-only and gendered prizes are drawn only by the players they fit, in content order.
    #[test]
    fn prizes_fit_by_membership_and_gender() {
        let prizes: Vec<Prize> = serde_json::from_str(
            r#"[11, {"item": 12, "members": true}, {"item": 13, "gender": 1}, {"item": 14, "gender": 2, "members": true}]"#,
        )
        .unwrap();
        let draw = |member, gender, roll| {
            let (item, _) = draw_prize(&prizes, member, gender, roll).unwrap().item().unwrap();
            item
        };
        assert_eq!(draw(false, 1, 1), 13);
        assert_eq!(draw(true, 1, 1), 12);
        assert_eq!(draw(true, 1, 2), 13);
        assert_eq!(draw(true, 2, 2), 14);
        assert_eq!(draw(false, 0, 1), 11, "unknown gender draws no gendered prize");
    }
}
