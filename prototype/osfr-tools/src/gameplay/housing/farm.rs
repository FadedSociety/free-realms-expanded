//! The housing scene owns a transient selection. All valuable state (including
//! the growing crop) belongs to the lot, never to a tool or an open movie.
use super::*;
use crate::{
    farming::{
        self, Farm, GROUND,
        Kind::{self, *},
        Object, Plant, SOIL, Trouble, VENDING,
        browser::{self, Request as Browser},
        crop,
        crops::CROPS,
        market, mixing, treasure,
    },
    housing_native::{FixtureItemList, PlacementDenied},
    housing_service::{FurnitureStock, HouseBroadcast, WireTransform},
    npc_interaction as ni,
};
mod actors;
mod input;
mod pests;
mod loot;
mod shamblers;
mod work;
use work::*;

type Packets = Vec<Vec<u8>>;
#[derive(Clone, Debug)]
pub(super) struct Visit {
    house: u64,
    actor: u64,
    tool_icon: Option<crate::npc_notifications::Notification>,
    // Defer the 127/28 factory and its actors until this visit finishes zoning.
    entry: Option<Box<ServiceOutcome>>,
    owner: bool,
    briar: bool,
    last: u64,
    next_tick: u64,
    tool: u32,
    seed: Option<i32>,
    focus: Option<u64>,
    duster_order: Option<(i32, u32)>,
    market: Option<market::Menu>,
    power_day: Option<u64>,
    welcome_at: Option<u64>,
    work: Option<Work>,
    shovel_drawn: bool,
    pests: Vec<pests::Pest>,
    loot: loot::Effects,
    shamblers: shamblers::Scene,
    route_blocked: bool,
    flight: Option<farming::Flight>,
}
fn show_action(out: &mut Outcome, packet: Vec<u8>) {
    out.nearby.push(packet.clone());
    out.replies.push(packet);
}

fn held(bag: &Inventory, item: i32) -> u32 {
    farming::stock(bag, item).fold(0, |total, (_, n)| total.saturating_add(n))
}

fn spend_one(bag: &mut Inventory, item: i32) -> io::Result<crate::inventory::InventoryOutcome> {
    let (id, _) = farming::stock(bag, item).next().ok_or_else(|| invalid("No farm supplies left."))?;
    bag.consume(id, 1)
}

fn discard_water(state: &mut InventoryState, water: i32) {
    state.items.retain_mut(|item| {
        if item.definition_id == water {
            item.count -= farming::available(item);
        }
        item.count != 0
    });
}
fn bag_room(before: &Inventory, after: &Inventory) -> bool {
    after.state().bag_stacks()
        <= before
            .state()
            .bag_stacks()
            .max(crate::inventory::BAG_STACKS)
}
fn message(text: &str) -> Outcome {
    Outcome {
        replies: vec![chat::system(text)],
        ..Outcome::default()
    }
}
// 00ab9860 ignores the 127/53 string and always shows HousingMaxFixtures.
fn farm_full(text: &str) -> io::Result<Option<Outcome>> {
    let mut out = message(text);
    out.replies.push(
        HousingReply::PlacementDenied(PlacementDenied {
            message: text.to_owned(),
        })
        .encode_inner()?,
    );
    Ok(Some(out))
}
fn planning_list(bag: &Inventory, briar: bool) -> HousingReply {
    // Each 127/43 replaces the lookup used by the placement ray (00abf760,
    // 00aae6e0). Even with an empty bag, every fixture the mouse can hit
    // needs its definition. Only `items` supplies selectable stock.
    let definitions = [Vending, Market, Machine, Shed, Well, Soil, Sprinkler(true), Scarecrow(true), Duster]
        .into_iter()
        .map(|kind| kind.definition(briar))
        .collect();
    let items = bag.state().items.iter()
        .filter(|item| farming::available(item) != 0 && Kind::from_item(item.definition_id).is_some())
        .map(|item| crate::housing_service::fixture_info(item.id as u64, item.definition_id))
        .collect();
    HousingReply::FixtureItemList(FixtureItemList { items, definitions, words: vec![] })
}
impl Visit {
    fn focused(&self, field: &Farm, at: &CharacterState) -> Option<Kind> {
        let object = field.objects.get(&self.focus?)?;
        object.near(at.position).then_some(object.kind)
    }

    pub(super) fn ready(&self) -> bool {
        self.entry.is_none()
    }

    // Content startup contains the captured one-hour tag 2. Replace its stale
    // duration on entry; only the owner gets the timer, never the visitor feed.
    fn sync_power_hour(&mut self, grant: Option<(u64, u64)>, entering: bool, out: &mut Outcome) {
        use crate::abilities::effect_packets::{EffectTagPayload, encode_add_effect_tag, encode_remove_effect_tag};
        let day = grant.map(|g| g.0);
        if !entering && self.power_day == day {
            return;
        }
        self.power_day = day;
        let mut row = EffectTagPayload::captured_coin_boost();
        out.replies.push(encode_remove_effect_tag(row.unknown_1));
        if let Some((_, left)) = grant {
            // Retain the native definition, not the recording's owner or timestamps.
            row.unknown_9 = self.actor as i64;
            row.unknown_10 = 0;
            row.unknown_11 = 0;
            row.unknown_7 = left.div_ceil(1000) as i32;
            out.replies.push(encode_add_effect_tag(row.unknown_1, &row));
        }
    }

    pub(super) fn catch_up(
        &self, old: &Farm, broadcast: &HouseBroadcast, packets: &mut Packets,
    ) -> io::Result<()> {
        if let (Some(now), Some(field)) = (broadcast.farm_at, &broadcast.lot.farm)
            && now >= self.next_tick
        {
            field.refresh_crops(old, self.last, now, packets)?;
        }
        Ok(())
    }

    pub(super) fn observe(&mut self, broadcast: &HouseBroadcast) {
        if let (Some(now), Some(field)) = (broadcast.farm_at, &broadcast.lot.farm) {
            self.last = self.last.max(now);
            self.next_tick = field.next_tick(self.last, false);
        }
        if let Some(plane) = &broadcast.farm_flight {
            self.flight = Some(plane.clone());
        }
    }

    fn close(&mut self, out: &mut Outcome) {
        if let Some(menu) = self.market.take() {
            out.replies.extend(menu.close());
        }
        if self.duster_order.take().is_some() {
            out.replies.push(ni::encode_dialogue_close_26_4());
        }
        self.focus = None;
    }
    fn cancel_work(&mut self, out: &mut Outcome) {
        if self.work.is_some() {
            let mut stop = vec![36, 0, 18, 0];
            stop.extend(self.actor.to_le_bytes());
            stop.extend(0_u32.to_le_bytes());
            out.replies.push(stop);
            self.work = None;
        }
    }


    // The enclosing transaction publishes the inventory delta for edits, harvests
    // and exit. A direct switch publishes this delta itself.
    fn equip(
        &mut self,
        bag: &mut Inventory,
        tool: u32,
        seed: Option<i32>,
        out: &mut Outcome,
    ) -> io::Result<Packets> {
        let mut updates = Vec::new();
        if self.tool != tool
            && let Some((water, _)) = can(self.tool)
            && farming::stock(bag, water).next().is_some()
        {
            let mut state = bag.state().clone();
            discard_water(&mut state, water);
            updates = bag.adopt_state(state)?;
            out.changed = true;
        }
        self.tool = tool;
        self.seed = seed;
        self.cancel_work(out);
        out.replies.push(browser::equip_tool(true, tool));
        self.update_tool_image(bag, out);
        Ok(updates)
    }

    fn switch_tool(
        &mut self,
        inventory: &mut Inventory,
        tool: u32,
        seed: Option<i32>,
        out: &mut Outcome,
    ) -> io::Result<()> {
        let updates = self.equip(inventory, tool, seed, out)?;
        out.replies.extend(updates);
        Ok(())
    }

    fn locked(&self, field: &Farm, rank: u32) -> bool {
        if let Some(seed) = self.seed {
            !permit(field, rank, seed)
        } else {
            self.tool != 0 && !self.tools(rank).any(|t| t.id == self.tool && t.usable)
        }
    }

    fn release_locked(&mut self, inventory: &mut Inventory, out: &mut Outcome) -> io::Result<()> {
        self.switch_tool(inventory, 0, None, out)?;
        out.replies.push(browser::trial_end(browser::TrialEnd::MembershipExpired));
        Ok(())
    }

    pub(super) fn change_mode(
        &mut self,
        bag: &mut Inventory,
        editing: bool,
        out: &mut Outcome,
    ) -> io::Result<()> {
        self.cancel_work(out);
        self.shamblers.leave(out);
        self.dismiss_pests(out);
        self.route_blocked = false;
        self.close(out);
        if self.tool != 0 {
            self.equip(bag, 0, None, out)?;
        }
        if editing && self.owner {
            // Topsoil bags are the vendor goods; the placement selection is a
            // single topsoil stack. Open whole, unbanked bags atomically (R).
            for (item, size) in [(78660, 100), (78661, 500), (78662, 1000)] {
                let n = held(bag, item);
                if n == 0 {
                    continue;
                }
                let Some(total) = n.checked_mul(size) else {
                    continue;
                };
                let mut next = bag.clone();
                if farming::stock(bag, item).all(|(id, count)| next.consume(id, count).is_ok())
                    && next.grant(0, SOIL, total).is_ok()
                    && bag_room(bag, &next)
                {
                    *bag = next;
                    out.changed = true;
                } else {
                    out.replies
                        .push(chat::system("Make room for the topsoil in your bag."));
                }
            }
            out.replies
                .push(planning_list(bag, self.briar).encode_inner()?);
        }
        Ok(())
    }
    fn tools(&self, rank: u32) -> impl Iterator<Item = browser::Tool> + use<> {
        browser::tools(if self.briar { 63 } else { 58 }, rank)
    }
}
impl HousingSession {
    pub(super) fn end_farm(&mut self, bag: &mut Inventory, out: &mut Outcome) -> io::Result<()> {
        if let Some(mut visit) = self.farm.take() {
            visit.sync_power_hour(None, false, out);
            visit.change_mode(bag, false, out)?;
            visit.loot.tick(u64::MAX, &mut out.replies);
            if visit.flight.is_some() {
                farming::Flight::remove(&mut out.replies);
            }
            if visit.ready()
                && let Some(field) = self.service.housing.farm(visit.house)
            {
                field.leave(&mut out.replies, visit.last);
                if visit.owner {
                    for &id in field.drops.keys() {
                        out.replies.push(farming::exit_packet(id, 0));
                    }
                }
            }
        }
        Ok(())
    }
    pub(super) fn begin_lot(
        &mut self,
        house: u64,
        actor: u64,
        entry: ServiceOutcome,
        bag: &mut Inventory,
        now: u64,
        out: &mut Outcome,
    ) -> io::Result<Packets> {
        let lot = self
            .service
            .lot(house)
            .map_err(|_| invalid("unknown farm lot"))?;
        let Some(plot) = farming::plot_id(lot.property_id) else {
            return encode_replies(&entry);
        };
        let owner = self.service.has_own_lot(house);
        let created = lot.farm.is_none();
        let mut field = lot
            .farm
            .map_or_else(|| Farm::start(plot, house, now), |f| *f);
        if owner && !field.supplied && bag.has_definition(SOIL) && bag.has_definition(38715) {
            if let Ok((next, _)) = bag.staged_bundle(0, [(SOIL, 1), (38715, 1)].into_iter())
                && bag_room(bag, &next)
            {
                *bag = next;
                field.supplied = true;
                out.changed = true;
            } else {
                out.replies.push(chat::system(
                    "Make room in your bag and re-enter the farm for your starter supplies.",
                ));
            }
        }

        if owner && (created || out.changed) {
            self.service
                .housing
                .set_farm(house, actor, field)
                .map_err(|_| invalid("initial farm layout"))?;
            out.changed = true;
        }
        self.farm = Some(Visit {
            house,
            actor,
            tool_icon: None,
            entry: Some(Box::new(entry)),
            owner,
            briar: plot == 5,
            last: now,
            next_tick: u64::MAX,
            tool: 0,
            seed: None,
            focus: None,
            duster_order: None,
            work: None,
            shovel_drawn: false,
            pests: Vec::new(),
            loot: loot::Effects::default(),
            shamblers: Default::default(),
            route_blocked: false,
            flight: None,
            market: None,
            power_day: None,
                welcome_at: None,
        });
        Ok(Vec::new())
    }
}

impl Gameplay {
    /// The selected stack and quantity stay private. Wild picks have no farm visit.
    pub fn farm_visuals(&self, at: &CharacterState) -> farming::FarmVisuals {
        farming::FarmVisuals {
            icon: self.current_farm(at).and_then(|(visit, _)| visit.tool_icon),
            hand: self.farm_hand.map(|(_, tool)| tool),
        }
    }

    pub(crate) fn dancing_plants(&self, center: [f32; 3], radius: f32) -> Vec<u64> {
        let Some(field) = self.housing.as_ref().and_then(|s| {
            let v = s.farm.as_ref()?;
            if !v.ready() || s.house != Some(v.house) {
                return None;
            }
            s.service.housing.farm(v.house)
        }) else {
            return Vec::new();
        };
        field.dancing_plants(center, radius, self.farm_time())
    }
    pub(in crate::gameplay) fn farm_spray_blocked(&self) -> bool {
        self.housing.as_ref().is_some_and(|s| s.editing() || s.farm.as_ref().is_some_and(|v| {
            !v.ready() || v.work.is_some() || v.flight.is_some() || v.shamblers.active()
        }))
    }
    pub(in crate::gameplay) fn can_buy_at_market(&self, at: &CharacterState, instance: i32) -> bool {
        let Some((visit, field)) = self.current_farm(at) else { return false };
        let Some(menu) = &visit.market else { return false };
        let rank = field.working_rank(self.game_rules.membership.is_active_at(self.farm_time()));
        visit.owner && visit.focused(field, at) == Some(Market)
            && menu.actor == at.guid && menu.briarwood == visit.briar
            && !self.farm_spray_blocked() && !self.busy_outside_housing()
            && menu.can_fill(instance, rank, &self.inventory)
    }

    // A guest sees the same farmer GUID as at home. The guide can greet
    // visitors, but only the owner's copy can advance a lesson or pay it.
    pub(in crate::gameplay) fn needs_own_farm(&self, npc: u64) -> bool {
        let briar = match npc {
            crate::quest_engine::FARMER_CHUG => false,
            crate::quest_engine::FARM_REGINALD => true,
            _ => return false,
        };
        self.housing.as_ref().and_then(|s| s.farm.as_ref())
            .is_none_or(|v| !v.owner || v.briar != briar || !v.ready())
    }

    pub(in crate::gameplay) fn idle_farm_owner(&self, at: &CharacterState) -> bool {
        self.current_farm(at).is_some_and(|(v, _)| v.owner)
            && !self.farm_spray_blocked() && !self.busy_outside_housing()
    }
    pub(in crate::gameplay) fn farm_due(&self, ms: u64) -> bool {
        self.housing
            .as_ref()
            .and_then(|s| s.farm.as_ref())
            .is_some_and(|v| {
                v.ready() && (v.flight.is_some() || v.work.is_some() || v.loot.active() || v.shamblers.active()
                    || v.welcome_at.is_some_and(|due| ms >= due)
                    || self.farm_time() >= v.next_tick
                    || v.owner && v.power_day != self.farm_power_hour(self.power_hour.last_ms.unwrap_or(0)).map(|g| g.0))
            })
    }
    // FactoryTools.DeleteConsumablesOnUnequip: the selected tool never
    // survives a login, so neither may its temporary water stack.
    pub(in crate::gameplay) fn saved_inventory(&self) -> InventoryState {
        let mut saved = self.inventory.state().clone();
        if let Some((water, _)) = self
            .housing
            .as_ref()
            .and_then(|s| s.farm.as_ref())
            .and_then(|v| can(v.tool))
        {
            discard_water(&mut saved, water);
        }
        saved
    }

    pub(in crate::gameplay) fn in_briarwood_farm(&self) -> bool {
        self.housing.as_ref().and_then(|s| s.farm.as_ref()).is_some_and(|v| v.briar)
    }

    pub(in crate::gameplay) fn farm_rank(&self, plot: u32) -> u32 {
        let Some(session) = self.housing.as_ref() else {
            return 1;
        };
        session
            .service
            .housing
            .farms()
            .find(|(id, f)| f.plot == plot && session.service.has_own_lot(*id))
            .map_or(1, |(_, f)| f.rank())
    }
    pub(in crate::gameplay) fn farm_ready(
        &mut self,
        character: &CharacterState,
        ms: u64,
        out: &mut Outcome,
    ) -> io::Result<()> {
        let grant = self.farm_power_hour(ms);
        let now = self.farm_time();
        let Some(session) = self.housing.as_mut() else { return Ok(()) };
        let Some(visit) = session.farm.as_mut() else { return Ok(()) };
        let Some(mut entry) = visit.entry.take() else { return Ok(()) };
        let field = session.service.housing.farm(visit.house)
            .ok_or_else(|| invalid("missing farm on scene load"))?;
        for reply in &mut entry.replies {
            if matches!(reply, HousingReply::FixtureItemList(_)) {
                *reply = planning_list(&self.inventory, visit.briar);
            }
        }
        let actors = field.enter(visit.house, &mut entry.replies, now, &self.inventory)?;
        out.replies = encode_replies(&entry)?;
        if visit.owner {
            // ScriptsBase.lua 43438–43529: Hide alone cannot clear a locked
            // overworld prompt. Reset it after CanEdit and before adding any
            // targets. Enable without forceShow respects the tutorial arrow
            // and leaves selection to the native closest-target handler.
            out.replies.push(crate::base_ui::execute_script("InteractionPrompt.Disable", &[])?);
            out.replies.push(crate::base_ui::execute_script("InteractionPrompt.Enable", &[])?);
        }
        out.replies.extend(actors);
        if visit.owner {
            for (&id, &find) in &field.drops {
                find.draw(id, &mut out.replies)?;
            }
        }
        visit.last = now;
        visit.next_tick = field.next_tick(now, visit.owner);
        visit.sync_power_hour(if visit.owner { grant } else { None }, true, out);
        if visit.owner {
            if visit.briar {
                self.tick_shamblers(character, ms, out)?;
            } else {
                // E9qtViJ6DdA 16–20s, nsDhkn9N8K0 38–44s: Chug speaks a few
                // seconds after arrival, not as part of his Talk menu. (R) delay.
                visit.welcome_at = Some(ms.saturating_add(4_000));
                self.farm_event("enter", 0, 1, out)?;
                self.sync_farm_pests(out)?;
            }
        }
        Ok(())
    }
    fn farm_visit_mut(&mut self) -> io::Result<&mut Visit> {
        self.housing
            .as_mut()
            .and_then(|s| s.farm.as_mut())
            .ok_or_else(|| invalid("farm closed"))
    }

    // (R) Only point at a unique target in this owner's actual layout. A
    // water/harvest goal may have many valid beds, or none at all.
    pub(in crate::gameplay) fn farm_lot_pin(
        &self, at: &CharacterState, quest_id: u32, goal: &crate::quest_engine::QuestObjective,
    ) -> Option<crate::quest_journal::Pin> {
        use crate::quest_engine::{FARM_REGINALD, FARMER_CHUG, FarmAction, ObjectiveKind};
        let (visit, field) = self.current_farm(at)?;
        let farmer = if visit.briar { FARM_REGINALD } else { FARMER_CHUG };
        if !visit.owner || self.housing.as_ref()?.editing()
            || self.npc_quests.as_ref()?.farm_npc_id(quest_id) != Some(farmer)
        {
            return None;
        }
        let (guid, position) = match goal.kind {
            ObjectiveKind::TalkToNpc { npc_id } if npc_id == farmer => {
                (farmer, self.npc_interaction.as_ref()?.lot_position(farmer, at.zone_id)?)
            }
            ObjectiveKind::FarmAction { action: FarmAction::Barrel | FarmAction::Cure, .. } => {
                visit.shamblers.barrel_target()?
            }
            ObjectiveKind::FarmAction { action, .. } => {
                let kind = match action {
                    FarmAction::Can => Shed,
                    FarmAction::Fill => Well,
                    FarmAction::Machine | FarmAction::Seed | FarmAction::Mix | FarmAction::WildMix => Machine,
                    FarmAction::Wagon | FarmAction::Market | FarmAction::Simone => Market,
                    _ => return None,
                };
                let (&id, object) = field.objects.iter().find(|(_, o)| o.kind == kind)?;
                let [x, y, z, _] = object.position();
                (crate::housing_service::fixture_actor_guid(id), [x, y, z])
            }
            _ => return None,
        };
        Some(crate::quest_journal::Pin {
            quest_id, objective_id: goal.id, guid, zone_id: at.zone_id, position,
        })
    }

    fn current_farm(&self, at: &CharacterState) -> Option<(&Visit, &Farm)> {
        let s = self.housing.as_ref()?;
        let v = s.farm.as_ref()?;
        if !v.ready() || s.scene.as_ref()?.id != at.zone_id as i32 || s.house != Some(v.house) {
            return None;
        }
        Some((v, s.service.housing.farm(v.house)?))
    }
    fn apply_farm(
        &mut self,
        actor: u64,
        mut visit: Visit,
        field: Farm,
        bag: Option<Inventory>,
        events: Vec<Event>,
        out: &mut Outcome,
    ) -> io::Result<()> {
        let now = self.farm_time();
        let house = visit.house;
        let session = self
            .housing
            .as_mut()
            .ok_or_else(|| invalid("farm closed"))?;
        let old = session
            .service
            .housing
            .farm(house)
            .ok_or_else(|| invalid("farm closed"))?;
        let changed = *old != field;

        let vault_reward = events.contains(&("harvest", 78_035, 1));
        let mut packets = field.changes(old, house, visit.last, now, &self.inventory, vault_reward)?;
        let farm_flight = visit.flight.as_ref().filter(|_| {
            session.farm.as_ref().is_some_and(|v| v.flight.is_none())
        }).cloned();
        if let Some(plane) = &farm_flight {
            plane.draw(&mut packets)?;
        }
        // Show the owner the trial limit only on the crossing, not on
        // every later harvest, a member passing 1529, or a restored lot.
        let trial_ended = old.xp < farming::TRIAL_XP_LIMIT
            && field.xp == farming::TRIAL_XP_LIMIT
            && !self.game_rules.membership.is_active_at(now);
        let rank_up = (field.rank() > old.rank()).then(|| field.rank_up());
        if rank_up.is_some() {
            // GAIN_RANK_COMPOSITE_EFFECT on both sets of FactoryRanks.
            packets.push(crate::encounter::wire::attach(actor, 15_263, 15_263, actor));
        }
        out.replies.extend(packets.iter().cloned());
        if now >= visit.next_tick {
            field.refresh_crops(old, visit.last, now, &mut out.replies)?;
        }
        visit.next_tick = field.next_tick(now, true);
        if field.objects.len() < old.objects.len() {
            visit.route_blocked = false;
        }
        let count_changed = field.count() != old.count() || field.rank() != old.rank();
        if changed {
            session
                .service
                .housing
                .set_farm(house, actor, field)
                .map_err(|_| invalid("farm owner or plot changed"))?;
            out.changed = true;
        }
        if !packets.is_empty() {
            let lot = session
                .service
                .lot(house)
                .map_err(|_| invalid("farm closed"))?;
            if count_changed {
                out.replies.push(
                    HousingReply::HouseInfo(session.service.house_info(actor, &lot))
                        .encode_inner()?,
                );
            }
            out.house_broadcast = Some(HouseBroadcast {
                house_guid: house,
                lot,
                packets,
                farm_at: Some(now),
                farm_flight,
            });
        }
        out.replies.extend(rank_up);
        if trial_ended {
            out.replies.push(browser::trial_end(browser::TrialEnd::RankLimit));
        }
        visit.last = now;
        if let Some(bag) = bag
            && bag.state() != self.inventory.state()
        {
            out.replies
                .extend(self.inventory.adopt_state(bag.state().clone())?);
            out.changed = true;
            // PC 00a724d0 only updates charges for the selected tool. Send
            // the final seed debit before 188/23 clears the stamper.
            if let Some(seed) = visit.seed
                && held(&self.inventory, seed) == 0
            {
                visit.equip(&mut self.inventory, 0, None, out)?;
            }
        }
        session.farm = Some(visit);
        for (event, item, n) in events {
            self.farm_event(event, item, n, out)?;
        }
        Ok(())
    }
    fn plan(&mut self, at: &CharacterState, req: Request) -> io::Result<Option<Outcome>> {
        let Some((visit, field)) = self.current_farm(at) else {
            return Ok(Some(message("Wait for your farm to load.")));
        };
        if !visit.owner
            || !self.housing.as_ref().is_some_and(|s| s.editing())
            || self.busy_outside_housing()
        {
            return Ok(Some(message("Enter Planning Mode on your own farm first.")));
        }
        let slot = |id: u32| {
            self.inventory
                .state()
                .items
                .iter()
                .find(|i| i.id as u32 == id && farming::available(i) > 0)
                .and_then(|i| Kind::from_item(i.definition_id).map(|kind| (kind, i.tint)))
        };
        let bad = "Choose topsoil or farm equipment from your bag.";
        if let Request::PlaceFixtureRequest { selection_id, .. } = req {
            let Some((kind, tint)) = slot(selection_id) else {
                return Ok(Some(message(bad)));
            };
            return Ok(Some(Outcome {
                replies: vec![kind.preview(selection_id, visit.briar, &self.inventory, tint)?],
                ..Outcome::default()
            }));
        }
        let position = |kind, tint, t: WireTransform, moving: bool| {
            let [x, y, z, _] = t.position;
            (t.position.iter().chain(&t.rotation).all(|v| v.is_finite())
                && (y - GROUND).abs() <= 1.
                && (t.scale == 1. || moving && t.scale == 0.))
                .then_some(Object {
                    x: x.round() as i16,
                    z: z.round() as i16,
                    yaw: t.rotation[0],
                    tint,
                    kind,
                })
        };
        let mut field = field.clone();
        let mut bag = self.inventory.clone();
        let mut events = vec![];
        let blocked = || {
            let mut out = message("Choose a clear space inside your farm grid.");
            out.replies.push(browser::add_failure(419635)); // CantPlaceFixtureHere
            out
        };
        match req {
            Request::Place {
                selection_id,
                transform,
            } => {
                let Some((kind, tint)) = slot(selection_id) else {
                    return Ok(Some(message(bad)));
                };
                let Some(obj) = position(kind, tint, transform, false).filter(|o| field.fits(*o, None)) else {
                    return Ok(Some(blocked()));
                };
                if field.objects.len() >= farming::MAX_OBJECTS {
                    return farm_full("Make room on your farm first.");
                }
                if kind == Soil && field.count() >= field.capacity() {
                    return farm_full("Raise your farm rank to place more topsoil.");
                }
                if bag.consume(selection_id as i32, 1).is_err() {
                    return Ok(Some(message(bad)));
                }
                field.insert(obj);
                protect(&mut field, obj, self.farm_time(), &mut events);
                if kind == Soil {
                    events.push(("soil", 0, 1));
                }
            }
            Request::Move {
                fixture_guid,
                transform,
            } => {
                let Some(old) = field
                    .objects
                    .get(&fixture_guid)
                    .filter(|o| o.kind.movable())
                else {
                    return Ok(Some(message("This cannot be moved.")));
                };
                let Some(obj) = position(old.kind, old.tint, transform, true)
                    .filter(|o| field.fits(*o, Some(fixture_guid)))
                else {
                    let mut out = blocked();
                    old.restore_move(
                        &mut out.replies, visit.house, fixture_guid, visit.briar, self.farm_time(), &bag,
                    )?;
                    return Ok(Some(out));
                };
                field.objects.insert(fixture_guid, obj);
                protect(&mut field, obj, self.farm_time(), &mut events);
            }
            Request::Pickup { .. } | Request::PickupAll => {
                let mut refunds = vec![];
                field.objects.retain(|&id, obj| {
                    if (req == Request::PickupAll || req == Request::Pickup { fixture_guid: id })
                        && obj.kind.movable()
                        && let Some(item) = obj.kind.item()
                    {
                        refunds.push((item, obj.tint));
                        false
                    } else {
                        true
                    }
                });
                if refunds.is_empty() {
                    return Ok(Some(message("Only unused topsoil and equipment can be picked up.")));
                }
                if bag.return_instances(&refunds).is_err() {
                    return Ok(Some(message("Make room in your bag first.")));
                }
            }
            _ => return Ok(Some(message(bad))),
        }
        let mut out = Outcome::default();
        let list = planning_list(&bag, visit.briar).encode_inner()?;
        self.apply_farm(at.guid, visit.clone(), field, Some(bag), events, &mut out)?;
        out.replies.push(list);
        Ok(Some(out))
    }
}
