//! Work completes on a server tick. Recheck range, tool, crop, stock and
//! capacity then; starting a cast is never a grant or a quest credit.
use super::*;
pub(super) type Event = (&'static str, i32, u32);
#[derive(Clone, Copy, Debug)]
pub(super) struct Job {
    pub id: u64,
    pub end: u64,
    action: i32,
    pub kind: Kind,
    pub tool: u32,
    pub seed: Option<i32>,
}

pub(super) fn draw() -> io::Result<u64> {
    let mut bytes = [0; 8];
    getrandom::getrandom(&mut bytes).map_err(|_| invalid("farm roll unavailable"))?;
    Ok(u64::from_le_bytes(bytes))
}
pub(super) fn can(tool: u32) -> Option<(i32, u32)> {
    match tool {
        // hDGrs8WcdBU 672–700: 0 → 3 → 1 → 0 uses. The 2011 footage
        // and the old “before each use” tooltip predate that change.
        1 => Some((15962, 3)),
        5 => Some((15969, 10)),
        12 => Some((15970, 20)),
        _ => None,
    }
}
pub(super) fn permit(field: &Farm, rank: u32, seed: i32) -> bool {
    crop(seed).is_some_and(|c| c.rank <= rank && (c.id != 1 || field.plot == 5))
}
fn charge(tool: u32) -> Option<(i32, u32)> {
    Some(match tool {
        1 | 5 | 12 => (can(tool)?.0, 434893),
        2 => (15968, 434894),
        3 => (15967, 434895),
        7 => (15963, 434897),
        9 => (15964, 434896),
        10 => (15966, 434898),
        11 => (SOIL, 434912),
        13 => (15965, 434899),
        _ => return None,
    })
}
fn needs(kind: Kind, tool: u32, now: u64) -> Result<i32, u32> {
    match kind {
        Soil if tool == 14 => Ok(13),
        // Player ADRs have no farm_waterpour; the well is a standing reach
        // (yoAEki9JiMM 0:58), not the watering motion used over a bed.
        Well if can(tool).is_some() => Ok(1),
        Well => Err(434901),
        Rock | LargeRocks | Stump | LargeStump if tool == 4 => Ok(3),
        Rock | LargeRocks | Stump | LargeStump => Err(434902),
        Tree if tool == 6 => Ok(5),
        // PC 435259: the chainsaw cuts both sizes. AnimationTypes has
        // farm_tree_saw for the small tree and farm_tree_saw_long for the big one.
        Tree if tool == 10 => Ok(6),
        Tree => Err(434903),
        LargeTree if tool == 10 => Ok(10),
        LargeTree => Err(434907),
        Boulder if tool == 8 => Ok(11), // farm_pick is the pickaxe swing
        Boulder => Err(434905),
        LargeBoulder if tool == 13 => Ok(3),
        LargeBoulder => Err(434908),
        Weed if tool == 0 => Ok(0), // farm_kneel, hDGrs8WcdBU 9:24
        Fallow if tool == 11 => Ok(2),
        Fallow if tool == 0 => Ok(3),
        Growing(_) if tool == 15 => Ok(14),
        Growing(p) if p.ripe(now) => {
            if tool == 0 {
                Ok(1) // standing hand harvest, yoAEki9JiMM 4:48
            } else {
                Err(434900)
            }
        }
        Growing(p) if tool == 3 => {
            if p.withered(now) || p.damage > 0 {
                Ok(17) // miraclesprayer.adr: farm_spray2
            } else {
                Err(434911)
            }
        }
        Growing(p) if p.withered(now) => Err(435235),
        Growing(p) if tool == 2 => {
            if p.fertilized {
                Err(434913)
            } else {
                Ok(7)
            }
        }
        Growing(p) if can(tool).is_some() && p.watered.is_none() => Ok(4),
        Growing(p) => match (p.trouble.map(Trouble::tool), tool) {
            (Some(0), 0) => Ok(8),
            // Match each prop's emitter track to a bound player slot.
            (Some(7), 7) => Ok(7),
            (Some(9), 9) => Ok(4),
            (Some(7), _) => Err(434904),
            (Some(9), _) => Err(434906),
            _ if p.watered.is_none() => Err(434901),
            _ => Err(434900),
        },
        _ => Err(434900),
    }
}
#[derive(Clone, Copy, Debug)]
pub(super) enum Work {
    Field(Job),
    Pest { guid: u64, action: i32, end: u64 },
}

// 36/18 hides local progress but only eases out the named animation
// (00958740 -> 00770270). Private douses have no viewer track to release.
pub(super) fn stop_action(actor: u64, clip: i32) -> Vec<u8> {
    let mut stop = Vec::with_capacity(16);
    stop.extend([36, 0, 18, 0]);
    stop.extend(actor.to_le_bytes());
    stop.extend(clip.to_le_bytes());
    stop
}

impl Outcome {
    pub(in crate::gameplay) fn stop_farm_action(&mut self, actor: u64, clip: i32) {
        show_action(self, stop_action(actor, clip));
    }
}

// Noninterruptible farm_dig lasts 5.83–5.93s across the player ADRs.
// Keep the mound and shovel through the third stroke, including on cold draws.
const CLEAR_SECONDS: u64 = 6;

pub(super) fn cast(
    at: &CharacterState, target: u64, anim: i32, ability: i32, seconds: u64, ms: u64, out: &mut Outcome,
) -> u64 {
    // 36/3 times the progress bar, not the clip. Leave its animation zero:
    // a positive ID queues another play with no explicit loop count (00a35cc0).
    let mut packet = crate::encounter::wire::cast(at.guid, target, ability);
    packet[32..36].copy_from_slice(&(seconds as f32).to_le_bytes());
    packet[36] = 1;
    out.replies.push(packet);
    show_action(out, farming::action_animation(at.guid, 3_900_000 + anim));
    ms.saturating_add(seconds * 1000)
}

impl Visit {
    pub(super) fn end_work(&mut self, out: &mut Outcome) {
        let action = match self.work.take() {
            // A cold shovel draw only attached the prop; no cast started yet.
            Some(Work::Field(Job { kind: Fallow, tool: 0, .. })) if !self.shovel_drawn => return,
            Some(Work::Field(Job { action, .. }) | Work::Pest { action, .. }) => action,
            None => return,
        };
        out.stop_farm_action(self.actor, 3_900_000 + action);
    }

    // 009e5800 changes the button and 00a724d0 the charge count. The
    // overhead bubble is separate. R: pair FactoryTools/FactoryBlueprints
    // notification types with their named NotificationImages rows.
    pub(super) fn update_tool_image(&mut self, bag: &Inventory, out: &mut Outcome) {
        use crate::npc_notifications::{self, Notification};
        let (kind, image_id, name_id) = if let Some(c) = self.seed.and_then(crop) {
            let kind = if c.id == 1 { 288 } else { 253 + c.id as i32 };
            (kind, kind + 42, c.name_id)
        } else if let Some(t) = self.tools(1).find(|t| t.id == self.tool) {
            let empty = t.fuel_notification != 0 && held(bag, t.consumable_id as i32) == 0;
            let kind = if empty { t.fuel_notification } else { t.notification } as i32;
            (kind, kind + if kind >= 254 { 42 } else { 64 }, t.name_id as i32)
        } else {
            (0, 0, 0)
        };
        let icon = (image_id != 0).then_some(Notification {
            kind, image_id, state: 1, name_id, subtext_id: 0, hide_overhead: false, enabled: true,
        });
        if self.tool_icon == icon {
            return;
        }
        if let Some(old) = self.tool_icon
            && let Some(packet) = crate::quest_markers::encode_remove_notifications(&[(self.actor, old.image_id)])
        {
            show_action(out, packet);
        }
        if let Some(icon) = icon
            && let Some(packet) = npc_notifications::encode_add(&[(self.actor, icon)])
        {
            show_action(out, packet);
        }
        self.tool_icon = icon;
    }


    pub(super) fn start(
        &mut self,
        at: &CharacterState,
        id: u64,
        target: u64,
        kind: Kind,
        bag: &Inventory,
        now: u64,
        ms: u64,
        out: &mut Outcome,
    ) {
        let anim = match needs(kind, self.tool, now) {
            Ok(v) => v,
            Err(code) => {
                out.replies.push(browser::add_failure(code));
                return;
            }
        };
        if kind == Well
            && let Some((water, max)) = can(self.tool)
            && held(bag, water) >= max
        {
            out.replies.push(browser::add_failure(434909));
            return;
        }
        if kind != Well
            && let Some((item, code)) = charge(self.tool)
            && held(bag, item) == 0
        {
            out.replies.push(browser::add_failure(code));
            return;
        }
        if kind == Soil && self.seed.is_none_or(|s| held(bag, s) == 0) {
            out.replies
                .push(chat::system("No more of that seed in your bag."));
            return;
        }

        let ability = if kind == Soil {
            self.seed.and_then(crop).map_or(0, |c| c.ability as i32)
        } else {
            0
        };
        // The original client streams the first shovel for ~3s. Starting the
        // dig in that same update can let even the unequip race the first draw.
        // Keep the draw interruptible and reuse the loaded model on later beds.
        let end = if kind == Fallow && self.tool == 0 && !self.shovel_drawn {
            ms.saturating_add(3_000)
        } else {
            let seconds = match (kind, anim) {
                (Fallow, 3) => CLEAR_SECONDS,
                // Starter can emits through 2.5s. All four farm_water clips
                // recover at 3s; spending the final charge also puts it away.
                (_, 4) if self.tool == 1 => 3,
                (_, 10 | 11) => 5,
                (_, 3 | 5) => 3,
                _ => 2,
            };
            cast(at, target, anim, ability, seconds, ms, out)
        };
        self.work = Some(Work::Field(Job {
            id, kind, tool: self.tool, seed: self.seed, action: anim, end,
        }));
    }
}
pub(super) fn treat(p: &mut Plant, tool: u32, now: u64) -> Option<&'static str> {
    if p.ripe(now) {
        return None;
    }
    match tool {
        3 if p.withered(now) || p.damage > 0 => {
            let revived = p.withered(now);
            p.damage = 0;
            p.trouble = None;
            if p.watered.is_none() {
                p.planted = now;
            }
            Some(if revived { "miracle" } else { "heal" })
        }
        _ if p.withered(now) => None,
        1 | 5 | 12 if p.watered.is_none() => {
            p.water(now);
            Some("water")
        }
        2 if !p.fertilized => {
            p.fertilize(now);
            Some("fertilize")
        }
        _ => {
            let pest = p.trouble.filter(|t| t.tool() == tool)?;
            p.trouble = None;
            Some(match tool {
                7 => "bug",
                9 => "fungus",
                _ if pest.bird() => "bird",
                _ => "critter",
            })
        }
    }
}
#[test]
fn farm_pests_respect_the_tools_available_after_membership_lapses() {
    let mut farm = Farm::start(3, 1, 0);
    farm.xp = 3330; // rank seven, both sprayers unlocked
    for (roll, pest) in [(5_000, Trouble::Mold), (7_500, Trouble::Aphids)] {
        for member in [false, true] {
            let mut plant = Plant::new(crop(38715).unwrap(), 0);
            plant.water(1);
            plant.check(101, farm.plot, farm.working_rank(member), roll);
            let actual = plant.trouble.unwrap();
            if member { assert_eq!(actual, pest); } else { assert_eq!(actual.tool(), 0); }
        }
    }
}
#[test]
fn pests_pause_when_ripe_and_fertilizer_only_accelerates_remaining_growth() {
    let mut p = Plant::new(crop(38715).unwrap(), 0);
    p.water(1);
    assert!(!p.check_due(100));
    assert!(p.check_due(101));
    p.check(101, 3, 7, 7_500);
    assert_eq!(p.trouble, Some(Trouble::Aphids));
    assert_eq!(treat(&mut p, 0, 101), None);
    assert_eq!(treat(&mut p, 7, 101), Some("bug"));
    assert_eq!(treat(&mut p, 2, 101), Some("fertilize"));
    assert_eq!(p.points(101), 100);
    assert!(!p.ripe(200));
    assert!(p.ripe(201));
    assert!(!p.check_due(201));
    assert_eq!(treat(&mut p, 2, 201), None);
}
#[cfg(test)]
#[test]
fn farm_healing_is_not_revival_before_the_wither_deadline() {
    let mut p = Plant::new(crop(38715).unwrap(), 10);
    p.damage = 1;
    assert_eq!(treat(&mut p, 3, 129), Some("heal"));
    assert_eq!(p.damage, 0);
    let mut dry = Plant::new(p.spec(), 10);
    assert_eq!(treat(&mut dry, 3, 129), None);
    assert_eq!(treat(&mut dry, 3, 130), Some("miracle"));
    assert!(!dry.withered(130));
    assert_eq!(treat(&mut dry, 3, 131), None);
}

// PC 435467–8: placing an active device protects existing crops too.
pub(super) fn protect(field: &mut Farm, device: Object, now: u64, events: &mut Vec<Event>) {
    let tool = match device.kind {
        Sprinkler(true) => 1,
        Scarecrow(true) => 0,
        _ => return,
    };
    for row in field.objects.values_mut() {
        if device.covers(*row)
            && let Growing(plant) = &mut row.kind
            && let Some(event) = treat(plant, tool, now)
        {
            events.push((event, plant.spec().seed, 1));
        }
    }
}

fn auto_water(field: &Farm, at: Object, p: &mut Plant, now: u64, events: &mut Vec<Event>) {
    if p.watered.is_none() && field.protecting_device(at, Sprinkler(true)).is_some() {
        p.water(now);
        events.push(("water", p.spec().seed, 1));
    }
}

// Keep objective credit in the transaction: no events escape an unpaid order.
pub(super) fn spray(
    field: &Farm,
    tool: u32,
    now: u64,
    bag: &mut Inventory,
) -> io::Result<(Farm, Vec<Event>)> {
    let price = if tool == 2 { 250 } else { 5 };
    if bag.state().coins < price {
        return Err(invalid("Not enough coins for that treatment."));
    }
    let mut next = field.clone();
    let mut events = vec![];
    for obj in next.objects.values_mut() {
        let at = *obj;
        if let Growing(p) = &mut obj.kind
            && let Some(event) = treat(p, tool, now)
        {
            events.push((event, p.spec().seed, 1));
            if tool == 3 {
                auto_water(field, at, p, now, &mut events);
            }
        }
    }
    if events.is_empty() {
        return Err(invalid("No crops need that treatment."));
    }
    bag.spend_coins(price)?;
    Ok((next, events))
}
enum Completion {
    Work,
    Grant(crate::inventory::InventoryOutcome),
    Uncovered(u64, treasure::Find),
}

impl Job {
    fn complete(
        self,
        field: &mut Farm,
        bag: &mut Inventory,
        now: u64,
        gender: i32,
        member: bool,
        events: &mut Vec<Event>,
    ) -> io::Result<Completion> {
        let Self { id, tool, kind, .. } = self;
        let mut result = Completion::Work;
        let obj = field.objects[&id];


        if kind != Well
            && let Some((item, _)) = charge(tool)
        {
            spend_one(bag, item)?;
        }
        let replacement = match kind {
            Well => {
                let (water, max) = can(tool).ok_or_else(|| invalid("Choose a watering tool."))?;
                let amount = max.saturating_sub(held(bag, water));
                if amount == 0 {
                    return Err(invalid("Your can is full."));
                }
                result = Completion::Grant(bag.grant(0, water, amount)?);
                events.push(("fill", 0, 1));
                Some(Well)
            }
            Soil => {
                let seed = self
                    .seed
                    .filter(|&s| permit(field, field.working_rank(member), s))
                    .ok_or_else(|| invalid("Choose an unlocked seed."))?;
                spend_one(bag, seed)?;
                let mut p = Plant::new(crop(seed).ok_or_else(|| invalid("unknown seed"))?, now);
                events.push(("plant", seed, 1));
                auto_water(field, obj, &mut p, now, events);
                Some(Growing(p))
            }
            Fallow if tool == 11 => {
                events.push(("till", 0, 1));
                Some(Soil)
            }
            Fallow => {
                events.push(("clear", 0, 1));
                None
            }
            Growing(_) if tool == 15 => Some(Fallow),
            Growing(p) if p.ripe(now) => {
                let spec = p.spec();
                let (item, n) = if spec.produce == 0 {
                    (
                        treasure::reward(bag, gender, true, draw()?)
                            .ok_or_else(|| invalid("No eligible Vaultberry prize."))?,
                        1,
                    )
                } else {
                    (
                        spec.produce,
                        spec.quantity.saturating_sub(p.damage.into()).max(1),
                    )
                };
                result = Completion::Grant(bag.grant(0, item, n)?);
                field.earn(spec.xp, member);
                events.push(("harvest", p.spec().seed, n));
                Some(Fallow)
            }
            Growing(mut p) => {
                let event = treat(&mut p, tool, now)
                    .ok_or_else(|| invalid("Your plant doesn't need that."))?;
                events.push((event, p.spec().seed, 1));
                if tool == 3 {
                    auto_water(field, obj, &mut p, now, events);
                }
                Some(Growing(p))
            }
            Weed | Tree | LargeTree | Rock | LargeRocks | Boulder | LargeBoulder | Stump | LargeStump => {
                let (event, points) = match kind {
                    Weed => ("weed", 1),
                    Tree | LargeTree => ("tree", 10),
                    Stump | LargeStump => ("tree", 5),
                    _ => ("rock", 10),
                };
                let (guid, find) = field.uncover(obj, bag, gender, draw()?);
                result = Completion::Uncovered(guid, find);
                field.earn(points, member);
                events.push((event, 0, 1));
                // Fanbyte Farming, Landscaping: boulders break into shovelable
                // rocks. Like stumps, give them a fresh ID so a late click or
                // the outgoing actor's delayed removal can't hit the new one.
                let remnant = match kind {
                    Tree => Some(Stump),
                    LargeTree => Some(LargeStump),
                    Boulder => Some(Rock),
                    LargeBoulder => Some(LargeRocks),
                    _ => None,
                };
                if let Some(kind) = remnant {
                    field.insert(Object { kind, ..obj });
                }
                None
            }
            _ => return Err(invalid("Choose another tool.")),
        };
        if let Some(kind) = replacement {
            field.objects.insert(id, Object { kind, ..obj });
        } else {
            field.objects.remove(&id);
        }
        Ok(result)
    }
}

impl Gameplay {
    // Select the prop before the first cast: a cold 35/6 issued alongside 35/8
    // leaves the old weapon in hand until the mesh loads. Never change the bag.
    pub(in crate::gameplay) fn sync_farm_visuals(
        &mut self, actor: u64, ms: u64, out: &mut Outcome,
    ) -> io::Result<()> {
        let visit = self.housing.as_mut().and_then(|s| s.farm.as_mut())
            .filter(|v| v.owner && v.ready());
        if self.plant_pick_until.is_some_and(|end| ms >= end)
            || out.zoning.is_some() || out.scene_zoning.is_some() || out.relocation.is_some()
        {
            self.plant_pick_until = None;
        }
        let mut bare = self.plant_pick_until.is_some();
        let shovel_drawn = visit.as_ref().is_some_and(|v| v.shovel_drawn);
        let mut tool = None;
        if let Some(v) = visit {
            // 009912f0/009921b0 refresh charges from the final inventory, including shop grants.
            if out.changed && charge(v.tool).is_some() {
                v.update_tool_image(&self.inventory, out);
            }
            // Chug 134969: dig up the spent mound. The player ADR binds farm_dig
            // to Farming_Shoveling. Borrow the mesh only for this cast; selecting
            // shovel 4 requires rank 3, whereas the first harvest does not.
            let prop = match v.work {
                Some(Work::Field(Job { kind: Fallow, tool: 0, .. })) => 4,
                _ => v.tool,
            };
            // iNTv2Ni8Yuw 132–162: crossed-out starter can (289), bare hands.
            // Draw at the Well and keep the can through the last pour.
            tool = if prop == 1 && v.work.is_none() && v.tool_icon.is_some_and(|i| i.kind == 289) {
                Some(0)
            } else {
                farming::tool_art(prop).map(|_| prop)
            };
            bare |= v.work.is_some();
        }
        if tool.is_none() && !bare && self.farm_hand.is_none() {
            return Ok(());
        }
        let Some(profiles) = &self.profiles else { return Ok(()) };
        let profile = profiles.shown();
        if profile != profiles.active() {
            // A staff outfit replaces the whole attachment group, not the carried inventory.
            self.farm_hand = None;
            return Ok(());
        }
        let weapon = self.inventory.state().equipped_weapon_item(profile);
        let hand = tool.or_else(|| (bare && weapon != 0).then_some(0)).map(|id| (profile, id));
        let outfit_changed = out.nearby.iter().any(|p| {
            matches!(p.get(..4), Some([35, 0, 6 | 7, 0])) && p.get(4..12) == Some(&actor.to_le_bytes()[..])
        });
        if self.farm_hand == hand && (hand.is_none() || !outfit_changed) {
            return Ok(());
        }
        let packet = match hand {
            // Clearing an empty slot cannot cancel a model still streaming into it.
            // Replace the pending group with the current outfit, never a saved one.
            None if !shovel_drawn && matches!(self.farm_hand, Some((_, 4))) => {
                self.profile_switch_packet(actor, &self.profile_attachments(profile)?)
            }
            Some((_, id)) => farming::tool_packet(actor, profile, id).unwrap(),
            None => {
                // Use the current weapon, not a stale snapshot from selection time.
                let item = self.inventory.attachment(weapon, 7);
                crate::inventory::equip_change_with_wield(
                    actor, weapon, item.as_ref(), 7, profile, self.inventory.equipped_wield_type(profile),
                )
            }
        };
        self.farm_hand = hand;
        if outfit_changed {
            show_action(out, packet);
        } else {
            // Bare hands must precede the one-shot for both owner and viewers.
            out.nearby.insert(0, packet.clone());
            out.replies.insert(0, packet);
        }
        Ok(())
    }

    pub(in crate::gameplay) fn tick_farm(
        &mut self,
        at: &CharacterState,
        ms: u64,
        out: &mut Outcome,
    ) -> io::Result<()> {
        if self.housing.as_ref().and_then(|s| s.farm.as_ref()).is_some_and(|v| v.ready() && v.owner) {
            let grant = self.farm_power_hour(ms);
            let visit = self.farm_visit_mut()?;
            visit.sync_power_hour(grant, false, out);
            // Never interrupt a conversation or queue the welcome behind it.
            if visit.welcome_at.take_if(|due| ms >= *due).is_some() {
                use crate::quest_engine::FARMER_CHUG;
                if self.npc_visibility.as_ref().is_some_and(|v| v.visible().contains(&FARMER_CHUG))
                    && !self.npc_interaction.as_ref().is_some_and(|menu| {
                        menu.in_reach_of_active(FARMER_CHUG, at.zone_id, at.position)
                    })
                    && self.npc_quests.as_ref().and_then(|q| q.pending_turnin_actor()) != Some(FARMER_CHUG)
                {
                    out.replies.push(chat::string_say(FARMER_CHUG, 436232));
                }
            }
        }
        if let Some(v) = self.housing.as_mut().and_then(|s| s.farm.as_mut())
            && v.loot.tick(ms, &mut out.replies)
        {
            self.collect_farm_drop(at, ms, None, out)?;
        }
        if let Some(v) = self.housing.as_mut().and_then(|s| s.farm.as_mut())
            && let Some(flight) = &mut v.flight
            && flight.finished(ms, &mut out.replies)
        {
            v.flight = None;
        }
        let Some((visit, field)) = self.current_farm(at) else {
            return Ok(());
        };
        let now = self.farm_time();
        if let Some(Work::Pest { guid, end, .. }) = visit.work {
            return self.tick_pest(at, guid, ms >= end, out);
        }
        if let Some(Work::Field(job)) = visit.work {
            let member = self.game_rules.membership.is_active_at(now);
            let locked = !member && visit.locked(field, field.working_rank(member));
            if locked || self.busy_outside_housing()
                || field
                    .objects
                    .get(&job.id)
                    .is_none_or(|o| !o.near(at.position) || o.kind != job.kind)
            {
                if locked {
                    let mut cancelled = visit.clone();
                    cancelled.release_locked(&mut self.inventory, out)?;
                    *self.farm_visit_mut()? = cancelled;
                } else {
                    self.farm_visit_mut()?.end_work(out);
                    out.replies.push(chat::system("Farm action interrupted."));
                }
                return Ok(());
            }
            if ms < job.end {
                return Ok(());
            }
            // Ripe and wilted states are clock-derived: the stored Kind can
            // still match while a bare-handed scare has become a harvest.
            if needs(job.kind, job.tool, now) != Ok(job.action) {
                self.farm_visit_mut()?.end_work(out);
                return Ok(());
            }
            if job.kind == Fallow && job.tool == 0 && !visit.shovel_drawn {
                let target = crate::housing_service::fixture_actor_guid(job.id);
                let end = cast(at, target, job.action, 0, CLEAR_SECONDS, ms, out);
                let visit = self.farm_visit_mut()?;
                visit.shovel_drawn = true;
                visit.work = Some(Work::Field(Job { end, ..job }));
                return Ok(());
            }
            let mut field = field.clone();
            let mut visit = visit.clone();
            visit.end_work(out);
            let mut bag = self.inventory.clone();
            let mut events = vec![];
            let result = job.complete(&mut field, &mut bag, now, self.gender, member, &mut events);
            let Some(completed) = result.ok().filter(|_| bag_room(&self.inventory, &bag)) else {
                out.replies.push(chat::system(
                    "Check your supplies and make room in your bag.",
                ));
                *self.farm_visit_mut()? = visit;
                return Ok(());
            };
            let mut private = Vec::new();
            match completed {
                Completion::Work => {}
                Completion::Grant(grant) => {
                    // NotificationHandler:ItemReceived shows type 4 above the
                    // avatar at the well; harvest receipts go to the top HUD.
                    let (source, kind) = if job.kind == Well {
                        (crate::housing_service::fixture_actor_guid(job.id), 4)
                    } else {
                        (job.id | farming::CROP_BIT, 0)
                    };
                    farming::item_notices(&bag, &grant.granted, source, at.guid, kind, &mut private)?;
                    out.granted_items.extend(grant.granted);
                }
                Completion::Uncovered(id, find) => {
                    find.draw(id, &mut private)?;
                    visit.loot.land(id, find.prize, ms, &mut private);
                }
            }
            self.apply_farm(at.guid, visit, field, Some(bag), events, out)?;
            out.replies.extend(private);
            return Ok(());
        }
        if now < visit.next_tick {
            return Ok(());
        }
        // Visitors advance the visible growth track only. Rolls, saves and
        // broadcasts require the owner, even when a timer expires mid-visit.
        if !visit.owner || (now < field.next_weeds && !field.objects.values().any(|o| {
            matches!(o.kind, Growing(p) if p.check_due(now))
        })) {
            field.refresh_crops(field, visit.last, now, &mut out.replies)?;
            let next_tick = field.next_tick(now, visit.owner);
            let visit = self.farm_visit_mut()?;
            visit.last = now;
            visit.next_tick = next_tick;
            return Ok(());
        }
        let mut next = field.clone();
        let rank = field.working_rank(self.game_rules.membership.is_active_at(now));
        if now >= next.next_weeds {
            if next.can_sprout() {
                next.sprout(draw()?);
            }
            next.next_weeds = now.saturating_add(240);
        }
        let mut scares = std::collections::BTreeSet::new();
        for obj in next.objects.values_mut() {
            let at = *obj;
            if let Growing(p) = &mut obj.kind
                && p.check_due(now)
            {
                p.check(now, field.plot, rank, draw()?);
                if p.trouble.is_some_and(|t| t.tool() == 0)
                    && let Some(id) = field.protecting_device(at, Scarecrow(true))
                {
                    p.trouble = None;
                    scares.insert(id);
                }
            }
        }
        for id in scares {
            let actor = crate::housing_service::fixture_actor_guid(id);
            show_action(out, farming::action_animation(actor, 3_900_008));
        }
        self.apply_farm(at.guid, visit.clone(), next, None, vec![], out)
    }
}
