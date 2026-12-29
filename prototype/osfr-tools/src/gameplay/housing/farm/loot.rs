//! A find belongs to the lot until collected. Only its effects live in the visit.
use super::*;
use crate::{
    abilities::effect_packets::encode_play_composite_effect,
    encounter::wire, farming::treasure::Prize,
};

// E9qtViJ6DdA 110–118: burst, item receipt and a closed chest still visible
// several seconds later. R: staging and clip lengths; the reward is already
// claimed by the time the lid opens, so closing the scene can't roll it again.
#[derive(Clone, Debug, Default)]
pub(super) struct Effects {
    landing: Option<(u64, u64, bool)>,
    opened: Vec<(u64, u64, bool)>,
}

impl Effects {
    pub(super) fn active(&self) -> bool {
        self.landing.is_some() || !self.opened.is_empty()
    }

    pub(super) fn land(&mut self, guid: u64, prize: Prize, ms: u64, out: &mut Packets) {
        if matches!(prize, Prize::Coins(_)) {
            // 15093 has a continuous second emitter; it must be tied to the pile.
            out.push(wire::attach(guid, 15093, 15093, guid));
        }
        self.landing = Some((guid, ms.saturating_add(500), matches!(prize, Prize::Coins(_))));
    }

    pub(super) fn tick(&mut self, ms: u64, out: &mut Packets) -> bool {
        self.opened.retain_mut(|(guid, opened, closed)| {
            let elapsed = ms.saturating_sub(*opened);
            if elapsed >= 5000 {
                out.push(farming::exit_packet(*guid, 0));
                return false;
            }
            if !*closed && elapsed >= 1800 {
                out.push(wire::animation(*guid, 1112, false));
                *closed = true;
            }
            true
        });
        let Some((id, until, coins)) = self.landing else { return false };
        if ms < until { return false; }
        self.landing = None;
        if coins {
            out.push(wire::detach(id, 15093));
        }
        true
    }
}



impl Gameplay {
    pub(in crate::gameplay) fn collect_farm_drop(
        &mut self, at: &CharacterState, ms: u64, clicked: Option<u64>, out: &mut Outcome,
    ) -> io::Result<()> {
        let Some((visit, field)) = self.current_farm(at) else { return Ok(()) };
        if !visit.owner || field.drops.is_empty() || visit.work.is_some()
            || visit.shamblers.active() || self.housing.as_ref().is_some_and(|s| s.editing())
            || self.busy_outside_housing()
        {
            return Ok(());
        }
        let house = visit.house;
        // Same walk-over semantics as encounter coins. An explicit X may
        // reach the full interaction distance, including across a stump.
        let radius = if clicked.is_some() { 6.0 } else { 1.5 };
        // A tree and its stump can leave two finds in the same spot. An
        // unclaimable prize must not mask the other on a walk-over. X still
        // targets exactly one actor, including when its grant is refused.
        let pickup = field.drops.iter().find_map(|(&id, find)| {
            let mut drop = *find;
            if clicked.is_some_and(|target| target != id)
                || visit.loot.landing.is_some_and(|(falling, ..)| id == falling)
                || !drop.near(at.position, radius)
            {
                return None;
            }
            // Leave the saved base roll untouched when the boosted payout won't fit.
            if let Prize::Coins(amount) = drop.prize {
                drop.prize = Prize::Coins(self.farm_boost(ms).coins(amount));
            }
            let staged = match drop.prize {
                Prize::Coins(amount) if !self.inventory.can_grant_coins(amount) => None,
                Prize::Coins(amount) => self.inventory.staged_bundle(amount, std::iter::empty()).ok(),
                Prize::Chest(item) => self.inventory.staged_bundle(0, std::iter::once((item, 1)))
                    .ok().filter(|(bag, _)| bag_room(&self.inventory, bag)),
            };
            if staged.is_none() && clicked.is_some() {
                out.replies.push(chat::system(match drop.prize {
                    Prize::Coins(_) => "Make room in your wallet to pick up these coins.",
                    Prize::Chest(_) => "Make room in your bag to open this chest.",
                }));
            }
            staged.map(|(bag, grant)| (id, drop, bag, grant))
        });
        let Some((id, drop, bag, grant)) = pickup else { return Ok(()) };
        let mut notices = Vec::new();
        if matches!(drop.prize, Prize::Chest(_)) {
            farming::item_notices(&bag, &grant.granted, id, at.guid, 0, &mut notices)?;
        }
        let session = self.housing.as_mut().ok_or_else(|| invalid("farm closed"))?;
        session.service.housing.claim_farm_drop(house, at.guid, id)
            .map_err(|_| invalid("farm treasure no longer available"))?;
        self.inventory = bag;
        out.changed = true;
        out.replies.extend(grant.replies);
        out.granted_items.extend(grant.granted);
        match drop.prize {
            Prize::Coins(amount) => {
                self.advance_playtime(ms);
                out.replies.push(crate::kart_rewards::reward_bundle_toast(id, at.guid, amount, 0)?);
                out.replies.push(farming::exit_packet(id, 15094));
            }
            Prize::Chest(_) => {
                out.replies.push(wire::animation(id, 1111, false));
                out.replies.push(encode_play_composite_effect(id, 5596, drop.position()));
                out.replies.extend(notices);
                self.farm_visit_mut()?.loot.opened.push((id, ms, false));
            }
        }
        Ok(())
    }
}
