//! Owned furnishing clicks. Inventory and clocks live in the same staged character.
use super::*;
use crate::housing_service::{creative, fixture_actor_guid, timed::{Action, Clock, JACKPOT, PINATA, TREE, BASKET}};
use crate::consumable_effects::encode_temporary_appearance;

fn notice(text: &str) -> Outcome {
    Outcome { replies: vec![chat::system(text)], ..Outcome::default() }
}

// (R) Uniform among supported inventory rewards, not pet entitlements.
// Historical drop weights and complete pools are unknown.
fn gifts(item: i32) -> &'static [i32] {
    match item {
        TREE => &[76536,76537,76538,76539,76540,76541,76549,76550,76551,76552,
            76577,76578,76579,76580,76581,76582,76583,76584,76585,76586,76587,76588,
            76589,76590,76591,76592,76593,76594,76595,76596,76597,76598,76599,76600,
            76601,76602,76603,76604,76605,76606,79460,10383,17179,79440],
        BASKET => &[76825,76826,76827,76828,76829,76830,76467,76466,77323,76619,76468,
            76745,76808,76821,76822,76823,76824,76820,76617,76618,77329,77330,911279,911280],
        // 2011 Gifting Piñata (archived page 2444, Rewards): the nine birthday shirts.
        // The wheel and shop weapons and hats are not the documented gift editions.
        PINATA => &[9092, 9093, 9094, 9095, 9096, 9097, 9098, 77456, 77457],
        _ => &[],
    }
}

impl Gameplay {
    // Called only after the same actor, scene, editing and reach checks as a stereo.
    pub(super) fn timed_fixture(&mut self, actor: u64, item: i32, at: &CharacterState) -> io::Result<Option<Outcome>> {
        let now = self.farm_time();
        let Some(s) = self.housing.as_mut() else { return Ok(None) };
        let Some(house) = s.house else { return Ok(None) };
        let Some((pieces, _)) = s.service.housing.visit_fixtures(at.guid, house) else { return Ok(None) };
        let id = actor & !crate::housing_service::FIXTURE_ACTOR_BIT;
        let Some(piece) = pieces.get(&id) else { return Ok(None) };
        if !(1..creative::SELECTOR_BASE).contains(&piece.item_instance_id) {
            let mut out = notice("This catalog decoration does not give rewards. Place an owned item to activate it.");
            if let Some(models) = crate::housing_service::timed::crop(item) {
                let packet = s.reactions.preview_crop(actor, models);
                s.switch_changes.get_or_insert_default().push(packet.clone());
                out.replies.push(packet);
            }
            return Ok(Some(out));
        }
        if !s.service.has_own_lot(house) || s.service.housing.owner_of(house) != Some(at.guid) {
            return Ok(Some(notice("Only the owner can collect from this item.")));
        }
        // Older real placements start on their first use; never backdate a claim.
        let mut clock = s.service.timed.get(house, id).cloned().unwrap_or_else(|| Clock::new(item, now));
        let action = match clock.click(now, None) {
            Ok(action) => action,
            Err(message) => {
                let mut out = notice(message);
                if crate::housing_service::timed::crop(item).is_some() && s.service.timed.get(house, id).is_none() {
                    s.service.timed.set(house, id, clock);
                    out.changed = true;
                }
                return Ok(Some(out));
            }
        };
        let mut out = match action {
            Action::Retire => {
                let mut bag = self.inventory.clone();
                let change = match s.service.pickup(at.guid, id, &mut bag, now) {
                    Ok(change) => change,
                    Err(error) => return Ok(Some(notice(&error.denial_message()))),
                };
                let mut out = Outcome { changed: true, replies: encode_replies(&change)?,
                    house_broadcast: house_broadcast(s, &change)?, ..Outcome::default() };
                s.contacts.layout_changed();
                out.replies.extend(self.inventory.adopt_state(bag.state().clone())?);
                out.replies.push(chat::system("The 30 days are over. Your keepsake is in your inventory."));
                return Ok(Some(out));
            }
            Action::Water => notice("Your Jackpot Plant has been watered."),
            Action::Harvest(coins) => {
                if !self.inventory.can_grant_coins(coins) { return Ok(Some(notice("Make room for your coins before harvesting."))); }
                let mut out = notice(&format!("You harvested {coins} coins!"));
                self.grant_reward(coins, &[], &mut out)?;
                out
            }
            Action::Gift => {
                let pool = gifts(item);
                let choices = pool.iter().copied().filter(|&id|
                    self.inventory.reward_fits_gender(id, self.gender) && self.inventory.accepts_reward(id, 1));
                let count = choices.clone().count();
                if count == 0 { return Ok(Some(notice("No eligible gift is available. You can still claim it later."))); }
                let mut draw = [0; 4];
                getrandom::getrandom(&mut draw).map_err(|_| invalid("gift draw"))?;
                let gift = choices.skip(u32::from_le_bytes(draw) as usize % count).next().unwrap();
                let Ok((next, result)) = self.inventory.staged_bundle(0, std::iter::once((gift, 1))) else {
                    return Ok(Some(notice("Make room in your bag to collect your gift.")));
                };
                if next.state().bag_stacks() > self.inventory.state().bag_stacks().max(crate::inventory::BAG_STACKS) {
                    return Ok(Some(notice("Make room in your bag to collect your gift.")));
                }
                let before = std::mem::replace(&mut self.inventory, next);
                let mut out = notice("You received a gift! Come back in 24 hours.");
                out.replies.extend(result.replies);
                out.granted_items.extend(result.granted);
                self.npc_inventory_events(before.state(), &mut out)?;
                out
            }
        };
        let service = &mut self.housing.as_mut().unwrap().service;
        out.changed |= service.timed.get(house, id) != Some(&clock);
        service.timed.set(house, id, clock);
        if let Some(model) = service.timed.model(house, id, now) {
            let update = encode_temporary_appearance(model, actor);
            out.nearby.push(update.clone());
            out.replies.push(update);
        }
        Ok(Some(out))
    }
}

impl Gameplay {
    pub fn own_visit_models(&self, house: u64) -> BTreeMap<u64, i32> {
        self.visit_catalog().filter(|s| s.has_own_lot(house))
            .map(|s| s.timed.visit_models(house, self.farm_time())).unwrap_or_default()
    }

    pub fn project_visit(&mut self, house: u64, models: BTreeMap<u64, i32>) {
        if let Some(s) = &mut self.housing {
            s.service.project_visit(house, models);
        }
    }

    /// Recheck the viewer's actor and order updates after a pending scene spawn.
    pub fn deliver_plant_now(&mut self, owner: u64, house: u64, id: u64, packet: &[u8]) -> bool {
        let Some(s) = self.housing.as_mut() else { return false };
        if !s.in_house() || s.house != Some(house) || s.service.housing.owner_of(house) != Some(owner) {
            return false;
        }
        let Some((pieces, _)) = s.service.housing.visit_fixtures(owner, house) else { return false };
        let Some(piece) = pieces.get(&id) else { return false };
        if !s.service.config().row_for_item_definition(JACKPOT)
            .is_ok_and(|item| item.fixture_definition_id == piece.fixture_definition_id)
        { return false; }
        if !s.pending.is_empty() {
            s.pending.push(packet.to_vec());
            return false;
        }
        true
    }

    /// A guest copy identifies a candidate only. The gateway rechecks mutual
    /// friendship and supplies the current owner state, never a recovery save.
    pub fn jackpot_target(&self, inner: &[u8], player: u64) -> Option<(u64, u64)> {
        if !inner.starts_with(&[26, 0, 8, 0]) { return None; }
        let session = self.housing.as_ref()?;
        let house = session.house?;
        if !session.visiting_foreign_lot() { return None; }
        let target = npc_interaction::decode_npc_interact_26_8(inner).ok()?.target;
        let id = target & !crate::housing_service::FIXTURE_ACTOR_BIT;
        let (pieces, _) = session.service.housing.visit_fixtures(player, house)?;
        let fixture = pieces.get(&id)?;
        if fixture_actor_guid(id) != target || !(1..creative::SELECTOR_BASE).contains(&fixture.item_instance_id)
            || fixture.fixture_definition_id != session.service.config().row_for_item_definition(JACKPOT).ok()?.fixture_definition_id
        { return None; }
        Some((session.service.housing.owner_of(house)?, id))
    }

    pub fn jackpot_visit(&self, inner: &[u8], at: &CharacterState) -> Option<(u64, u64)> {
        let (owner, id) = self.jackpot_target(inner, at.guid)?;
        let session = self.housing.as_ref()?;
        if session.loading() || session.editing() || session.scene.as_ref()?.id as u32 != at.zone_id { return None; }
        session.service.reachable_fixture(at.guid, session.house?, fixture_actor_guid(id), at.position)?;
        Some((owner, id))
    }

    /// Operate on staged characters only. No field on a read-only copy of a
    /// visitor's lot is saved; the two canonical documents commit together.
    pub fn water_jackpot(&mut self, owner: &mut HousingServiceState, at: &CharacterState,
        owner_guid: u64, id: u64) -> Result<Outcome, &'static str>
    {
        const GONE: &str = "That Jackpot Plant is no longer available.";
        let now = self.farm_time();
        let session = self.housing.as_mut().ok_or(GONE)?;
        let house = session.house.ok_or(GONE)?;
        let (pieces, _) = session.service.housing.visit_fixtures(at.guid, house).ok_or(GONE)?;
        let fixture = pieces.get(&id).ok_or(GONE)?;
        let item = session.service.config().row_for_item_definition(JACKPOT).map_err(|_| GONE)?;
        if owner_guid == at.guid || !session.visiting_foreign_lot() || session.loading() || session.editing()
            || fixture.fixture_definition_id != item.fixture_definition_id || !(1..creative::SELECTOR_BASE).contains(&fixture.item_instance_id)
            || !owner.lots.iter().any(|l| l.owner_guid == owner_guid && l.lot_guid == house && l.fixtures.contains(fixture))
            || session.service.reachable_fixture(at.guid, house, fixture_actor_guid(id), at.position).is_none()
        { return Err(GONE); }
        let mut clock = owner.timed.get(house, id).cloned().unwrap_or_else(|| Clock::new(JACKPOT, now));
        if !matches!(clock.click(now, Some(at.guid))?, Action::Water) { return Err(GONE); }
        if !self.inventory.can_grant_coins(50) { return Err("Make room for your coins first."); }
        session.service.timed.water_friend(owner_guid, house, id, now)?;
        let credit = self.inventory.grant_coins(50).map_err(|_| "Could not credit your coins.")?;
        owner.timed.set(house, id, clock);
        owner.schema_version = owner.timed.version();
        let mut out = notice("You watered a friend's Jackpot Plant and received 50 coins!");
        out.changed = true;
        out.replies.extend(credit.replies);
        if let Some(model) = owner.timed.model(house, id, now) {
            let packet = encode_temporary_appearance(model, fixture_actor_guid(id));
            out.nearby.push(packet.clone());
            out.replies.push(packet);
        }
        Ok(out)
    }

    pub fn install_watered_plants(&mut self, state: &HousingServiceState) {
        if let Some(s) = &mut self.housing { s.service.timed.clone_from(&state.timed); }
    }
}
