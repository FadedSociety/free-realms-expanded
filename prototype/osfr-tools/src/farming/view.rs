//! A farm fixture is indexed twice by the client: the 127/40 housing record and
//! its 35/2 actor. The crop also has a separate actor for growth and notifications.
use super::*;
use crate::{
    encounter::wire,
    housing::{FixtureTransform, PlacedFixture},
    housing_native::*,
    housing_service::{HousingReply, HousingService, fixture_actor_guid},
    npc_notifications::{self, Notification},
    npc_presentation::{self, Cursor},
    inventory::Inventory,
    startup_world::{self, ActorLook, NpcSpawn},
    world,
};
use std::io;
type Packets = Vec<Vec<u8>>;

// A missing mesh rejects the whole attachment group. Use the packed steel
// shovel and iron pick instead of their absent farm skins; never attach a broken group.
pub(crate) fn tool_art(tool: u32) -> Option<(&'static str, &'static str)> {
    Some(match tool {
        1 => ("tool_ar_ag_weapon_wateringcan.adr", "freestyle-farming-M"),
        4 => ("tool_ar_ag_weapon_shovel.adr", "miner-steel-L2"),
        8 => ("tool_ar_ag_weapon_pickaxe.adr", "miner-iron-P"),
        13 => ("tool_ar_ag_weapon_dynamite.adr", "miner-bundle-L3"),
        _ => return None,
    })
}

pub(crate) fn tool_packet(actor: u64, profile: i32, tool: u32) -> Option<Vec<u8>> {
    if tool == 0 {
        return Some(crate::inventory::equip_change_packet(actor, 0, None, 7, profile));
    }
    let (model, texture) = tool_art(tool)?;
    let prop = startup_world::NpcAttachment {
        model_name: model.into(), texture_alias: texture.into(), slot: 7, ..Default::default()
    };
    Some(crate::inventory::equip_change_packet(actor, tool as i32, Some(&prop), 7, profile))
}

const WILBUR: u64 = 0x7100_0000_0000_0002;
const DUSTER: u64 = WILBUR + 1;

// One crossing of the field. The spray and its cost settle together at launch;
// this transient actor may safely disappear on zoning, including mid-flight.
#[derive(Clone, Debug)]
pub(crate) struct Flight {
    start: u64,
    step: u64,
    runway: u64,
    spray: i32,
}
impl Flight {
    pub(crate) fn start(runway: u64, tool: u32, ms: u64) -> io::Result<Self> {
        // farming_cropduster_01.adr: the six amb_oneshot clips supply both
        // wing streams and flight audio. Slot 02 is takeoff, not a spray.
        let spray = match tool {
            0 => 2005, // firecrackers
            7 => 2003, // pesticide
            1 => 2001, // water
            9 => 2004, // herbicide
            3 => 2007, // vitamins
            2 => 2006, // fertilizer
            _ => return Err(io::Error::other("invalid crop duster spray")),
        };
        Ok(Self { start: ms, step: 0, runway, spray })
    }
    pub(crate) fn draw(&self, out: &mut Packets) -> io::Result<()> {
        out.push(wire::animation(fixture_actor_guid(self.runway), 2801, false));
        ambient(out, DUSTER, 435708, 3780, [1381., 7., 714., 1.])?;
        out.push(wire::animation(DUSTER, self.spray, false));
        out.push(wire::speed(DUSTER, 14.8));
        Ok(())
    }
    pub(crate) fn finished(&mut self, ms: u64, out: &mut Packets) -> bool {
        let step = ms.saturating_sub(self.start) / 100;
        // Cross the same 74 m within the five-second spray clip.
        if step >= 50 {
            Self::remove(out);
            return true;
        }
        if step > self.step {
            self.step = step;
            out.push(crate::enemies::movement_packet(
                DUSTER,
                [1381., 7., 714. + 1.48 * step as f32],
                [0., 0., 1.],
            ));
        }
        false
    }
    pub(crate) fn remove(out: &mut Packets) {
        remove(out, DUSTER);
    }
}

fn ambient(
    out: &mut Packets,
    actor_id: u64,
    name_string_id: i32,
    model_id: i32,
    position: [f32; 4],

) -> io::Result<()> {
    let spawn = NpcSpawn {
        actor_id,
        model_id,
        name_string_id,
        position,

        rotation: [0., 0., 1., 0.],
        hide_nameplate: u8::from(actor_id != WILBUR),
        interact_range: 0,
        ..world::content_spawn_template()
    };
    out.push(world::unframe_tunnel(&startup_world::build_add_npc(
        &spawn,
    ))?);
    Ok(())
}

impl Plant {
    fn icon(self, now: u64) -> i32 {
        if self.active_trouble(now).is_some() || self.withered(now) {
            372
        } else if self.watered.is_none() {
            374
        } else {
            0
        }
    }
}

fn show(
    out: &mut Packets,
    guid: u64,
    name: i32,
    model: i32,
    at: [f32; 4],
    yaw: f32,
    effect: i32,
    icon: i32,
    look: ActorLook,
) -> io::Result<()> {
    let spawn = NpcSpawn {
        actor_id: guid,
        texture_alias: look.texture_alias,
        tint_alias: look.tint_alias,
        tint_id: look.tint_id,
        model_id: model,
        name_string_id: name,
        hide_nameplate: 1,
        position: at,
        rotation: [yaw.sin(), 0., yaw.cos(), 0.],
        interact_range: 6,
        movement_type: 0,
        sub_text_name_string_id: 0,
        active_profile: 144,
        unknown_field_68: 0,
        unknown_flag_33: 1,
        unknown_flag_34: 1,
        composite_effect_id: effect,
        ..world::content_spawn_template()
    };
    out.push(world::unframe_tunnel(&startup_world::build_add_npc(
        &spawn,
    ))?);
    out.push(npc_presentation::encode_cursors(&[(
        guid,
        Cursor {
            id: 18,
            flag: false,
        },
    )]));
    if icon != 0 {
        out.extend(npc_notifications::encode_add(&[(
            guid,
            Notification {
                kind: 1,
                image_id: icon,
                state: 1,
                name_id: name,
                subtext_id: 0,
                hide_overhead: false,
                enabled: true,
            },
        )]));
    }
    Ok(())
}
fn animate_exit(out: &mut Packets, actor: u64, clip: i32, delay: u32) {
    out.push(wire::animation(actor, clip, false));
    // The last word is a separate fade time (0096b520), required even
    // without a composite effect. Keep the full clip delay before fading.
    let exit = wire::templates::Death { animate: false, effect_id: 0, ..Default::default() };
    out.push(wire::death_with(&exit, actor, delay));
}
// 35/3 mode 0 unregisters synchronously (00930960 -> 00985550).
// Mode 1 leaves a despawning actor even at zero delay, so the client's
// AddNpc rejects the replacement when it reuses that GUID in this frame.
pub(crate) fn exit_packet(guid: u64, effect_id: i32) -> Vec<u8> {
    if effect_id != 0 {
        let exit = wire::templates::Death { animate: false, effect_id, ..Default::default() };
        return wire::death_with(&exit, guid, 0);
    }
    let mut packet = Vec::with_capacity(14);
    packet.extend([35, 0, 3, 0, 0, 0]);
    packet.extend(guid.to_le_bytes());
    packet
}
fn remove(out: &mut Packets, guid: u64) {
    out.push(exit_packet(guid, 0));
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_nearby_mature_plants_with_a_dance_slot_move() {
        let mut farm = Farm::start(3, 52, 0);
        let mut plant = Plant::new(crop(38733).unwrap(), 0);
        plant.watered = Some(1);
        let obj = Object {
            x: 1398,
            z: 751,
            yaw: 0.,
            tint: 0,
            kind: Growing(plant),
        };
        let id = farm.insert(obj);
        let center = [1398., GROUND, 751.];
        assert!(farm.dancing_plants(center, 5., 1).is_empty());
        assert_eq!(farm.dancing_plants(center, 5., 14401), [id | CROP_BIT]);
        assert!(
            farm.dancing_plants([1388., GROUND, 751.], 5., 14401)
                .is_empty()
        );
        farm.objects.insert(
            id,
            Object {
                kind: Fallow,
                ..obj
            },
        );
        assert!(farm.dancing_plants(center, 5., 14401).is_empty());
        for spec in CROPS {
            let mut p = Plant::new(spec, 0);
            p.water(1);
            farm.objects.insert(id, Object { kind: Growing(p), ..obj });
            for stage in 0..=4 {
                let now = 1 + u64::from(stage * (spec.seconds / 4));
                let dances = match stage {
                    3 => spec.id != 12,
                    4 => !matches!(spec.id, 3 | 10),
                    _ => false,
                };
                let actors = farm.dancing_plants(center, 5., now);
                assert_eq!(actors, if dances { vec![id | CROP_BIT] } else { vec![] },
                    "blueprint {}, stage {stage}", spec.id);
            }
        }
    }

    #[test]
    fn new_crop_attacks_animate_only_farming_models_and_only_once() {
        let id = 77;
        let mut plant = Plant::new(crop(38715).unwrap(), 100);
        plant.water(101);
        let old = Object { x: 1398, z: 751, yaw: 0., tint: 0, kind: Growing(plant) };
        for (plot, roll, arriving) in [
            (3, 0, true), (3, 1600, true), (3, 2500, true), (3, 4100, true),
            (5, 2500, false), (5, 4100, true), (3, 5000, false), (3, 7500, false),
        ] {
            let mut hit = plant;
            hit.check(201, plot, 7, roll);
            let obj = Object { kind: Growing(hit), ..old };
            let mut out = vec![];
            obj.update_crop(old, id, plot, 200, 201, &mut out).unwrap();
            let arrival = wire::animation(id | ANIMAL_BIT, 1404, false);
            assert_eq!(out.contains(&arrival), arriving, "{plot} / {roll}");
            hit.check(301, plot, 7, 0);
            let damaged = Object { kind: Growing(hit), ..obj };
            out.clear();
            damaged.update_crop(obj, id, plot, 300, 301, &mut out).unwrap();
            assert!(!out.contains(&arrival));
            assert_eq!(out.iter().filter(|p| p.starts_with(&[35, 0, 3, 0])).count(), 1);
        }
    }

    #[test]
    fn crop_duster_moves_once_per_step_then_leaves() {
        let mut packets = vec![];
        let mut plane = Flight::start(42, 1, 100).unwrap();
        plane.draw(&mut packets).unwrap();
        assert_eq!(packets[0], wire::animation(fixture_actor_guid(42), 2801, false));
        assert!(packets[1].starts_with(&[35, 0, 2, 0]));
        assert_eq!(packets[2], wire::animation(DUSTER, 2001, false));
        packets.clear();
        assert!(!plane.finished(200, &mut packets));
        assert!(!plane.finished(270, &mut packets));
        assert_eq!(
            packets,
            [crate::enemies::movement_packet(
                DUSTER,
                [1381., 7., 715.48],
                [0., 0., 1.]
            )]
        );
        assert!(plane.finished(5100, &mut packets));
        assert!(packets[1].starts_with(&[35, 0, 3, 0]));
    }
}

impl Kind {
    fn appearance(self, briar: bool) -> (i32, i32) {
        match self {
            Vending => (421, 3924),
            Market => (8311, if briar { 3796 } else { 3410 }),
            Machine => (8068, if briar { 3798 } else { 3412 }),
            Shed => (8305, if briar { 3799 } else { 3415 }),
            Well => (8306, if briar { 3800 } else { 3519 }),
            Weed => (148511, if briar { 3786 } else { 3424 }),
            Rock => (148514, if briar { 3789 } else { 3442 }),
            LargeRocks => (148514, if briar { 3788 } else { 3441 }),
            Boulder => (148515, if briar { 3784 } else { 3512 }),
            LargeBoulder => (148516, if briar { 3783 } else { 3511 }),
            Tree if briar => (148519, 3516),
            LargeTree if briar => (148520, 3514),
            Tree => (148517, 3575),
            LargeTree => (148518, 3573),
            Stump => (77075, if briar { 3517 } else { 3576 }),
            LargeStump => (77075, if briar { 3515 } else { 3574 }),
            Soil => (8070, 3416),
            // X can select the foundation under the crop. Both targets show
            // the crop name (yoAEki9JiMM 1:22; ljDRabG8Akk 5:18).
            Growing(p) => (p.spec().name_id, 3416),
            Fallow => (8070, 3453),
            Sprinkler(_) => (435464, 3777),
            Scarecrow(_) => (435463, 3779),
            Duster => (435708, 3795),
        }
    }
    pub(crate) fn definition(self, briar: bool) -> FixtureDefinition {
        let (_, model_id) = self.appearance(briar);
        let item = self.item().unwrap_or(0);
        // FactoryFoundations.txt 1 -> fixture 10226. The equipment's definition
        // numbers without a surviving item row use the static model as key (R).
        let id = if self.bed() {
            10226
        } else if item != 0 {
            item
        } else {
            model_id
        };
        FixtureDefinition {
            id,
            item_definition_id: item,
            unknown3: 1,
            model_id,
            flags: [false, false, false, true, false, false],
            category: if self.bed() {
                "301"
            } else if self.permanent() {
                "303"
            } else {
                "308"
            }
            .to_owned(),
            unknown14: 1.,
            unknown15: 1.,
            ..Default::default()
        }
    }
    fn look(self, bag: &Inventory, tint: i32) -> ActorLook {
        // Only these two use the bag model's dye channels. The duster's
        // fixture is a runway and the plane is a separate, transient actor.
        if matches!(self, Sprinkler(_) | Scarecrow(_))
            && let Some(look) = self.item().and_then(|id| bag.look(id))
        {
            return ActorLook {
                texture_alias: look.texture,
                tint_alias: look.tint_alias,
                tint_id: if tint == 0 { look.default_tint } else { tint },
            };
        }
        ActorLook::default()
    }
    pub(crate) fn preview(
        self, slot: u32, briar: bool, bag: &Inventory, tint: i32,
    ) -> io::Result<Vec<u8>> {
        let look = self.look(bag, tint);
        let definition = self.definition(briar);
        HousingReply::FixtureAsset(FixtureAsset {
            model_id: definition.model_id as u32,
            selection_id: slot,
            definition,
            texture_alias: look.texture_alias,
            tint_alias: look.tint_alias,
            tint_id: look.tint_id as u32,
            unknown_b: 0,
            bytes_c: String::new(),
            guids: vec![],
            unknown_c: 0,
            unknown_d: 0,
            flag: false,
        })
        .encode_inner()
    }
}
impl Trouble {
    // 35/3 animate selects com_death_01 (0096b520). These five farming ADRs
    // bind it to *_amb_reaction_despawn.gr2, not a combat death. Section 9,
    // tag 4 gives clip seconds; keep the actor through its last frame.
    pub(crate) fn flee(self, guid: u64) -> Vec<u8> {
        let delay = match self {
            Self::Crow | Self::Pigeon => 3000,
            Self::Rabbit | Self::Groundhog => 2634,
            Self::Snake => 2667,
            // toad_housing has only a real death, not a scare reaction.
            _ => return exit_packet(guid, 0),
        };
        let exit = wire::templates::Death { effect_id: 0, ..Default::default() };
        wire::death_with(&exit, guid, delay)
    }
}

impl Object {
    fn fixture(self, house: u64, id: u64, briar: bool) -> FixtureUpdate {
        let definition = self.kind.definition(briar);
        let placed = PlacedFixture {
            fixture_guid: id,
            house_guid: house,
            item_instance_id: 0,
            fixture_definition_id: definition.id,
            transform: FixtureTransform {
                position: [self.x as f32, GROUND, self.z as f32],
                rotation: [self.yaw, 0., 0., 0.],
                tint_id: self.tint,
                ..Default::default()
            },
        };
        let instance = HousingService::fixture_instance(&placed);
        let info = crate::housing_service::fixture_info(id, definition.item_definition_id);
        FixtureUpdate {
            instance,
            info,
            definition,
            unknown_guids: vec![],
            words: [0; 3],
        }
    }
    // The editor moves both the fixture and its actor before sending 127/5.
    // Reconcile only the editor: other visitors never saw the rejected move.
    pub(crate) fn restore_move(
        self, out: &mut Packets, house: u64, id: u64, briar: bool, now: u64, bag: &Inventory,
    ) -> io::Result<()> {
        remove(out, fixture_actor_guid(id));
        out.push(HousingReply::FixtureUpdate(self.fixture(house, id, briar)).encode_inner()?);
        self.draw(out, id, briar, now, bag)
    }

    fn foundation(self, id: u64, now: u64) -> plot::Foundation {
        plot::Foundation {
            guid: id,
            fixture: id,
            npc: fixture_actor_guid(id),
            position: self.position(),
            depleted: self.kind == Fallow,
            plant: match self.kind {
                Growing(p) => Some(plot::Plant {
                    blueprint: p.spec().id,
                    points: p.points(now),
                    // 01057b00 accepts one hover GUID. A notification targets the
                    // crop; without one the mouse hits the underlying bed. (R)
                    npc: if p.icon(now) == 0 { fixture_actor_guid(id) } else { id | CROP_BIT },
                    degraded: p.withered(now),
                }),
                _ => None,
            },
        }
    }
    // Scheduling the next roll alone shouldn't blink the bed or suppress
    // a simultaneous growth-stage effect on an owner's screen.
    fn same_view(mut self, other: Self) -> bool {
        if let (Growing(p), Growing(previous)) = (&mut self.kind, other.kind) {
            p.next_check = previous.next_check;
        }
        self == other
    }
    fn draw(self, out: &mut Packets, id: u64, briar: bool, now: u64, bag: &Inventory) -> io::Result<()> {
        let (name, model) = self.kind.appearance(briar);
        show(
            out,
            fixture_actor_guid(id),
            name,
            model,
            self.position(),
            self.yaw,
            0,
            0,
            self.kind.look(bag, self.tint),
        )?;
        // env_loop_02 rotates the head and emits particle 24031 itself.
        if self.kind == Sprinkler(true) {
            out.push(wire::animation(fixture_actor_guid(id), 2902, false));
        }
        self.draw_crop(out, id, now)?;
        if let Some((t, model)) = self.animal(now) {
            self.draw_animal(out, id, t, model)?;
        }
        Ok(())
    }
    fn animal(self, now: u64) -> Option<(Trouble, i32)> {
        let Growing(p) = self.kind else { return None };
        let t = p.active_trouble(now)?;
        Some((t, t.animal_model()?))
    }
    fn draw_animal(self, out: &mut Packets, id: u64, t: Trouble, model: i32) -> io::Result<()> {
        let mut at = self.position();
        if t.bird() { at[1] += 0.8; } else { at[0] += 0.7; }
        show(out, id | ANIMAL_BIT, t.status().1 as i32, model, at, 0., 0, 0, ActorLook::default())
    }
    fn draw_crop(self, out: &mut Packets, id: u64, now: u64) -> io::Result<()> {
        if let Growing(p) = self.kind {
            let trouble = p.active_trouble(now);
            show(
                out,
                id | CROP_BIT,
                p.spec().name_id,
                p.spec().model(p.points(now), p.withered(now)),
                self.position(),
                self.yaw,
                // ActorCompositeEffectDefinitions.xml: persistent disease and
                // fertilization visuals, not the instant leaf burst.
                if p.withered(now) {
                    16731
                } else if p.ripe(now) {
                    5595
                } else {
                    match trouble {
                        Some(Trouble::Mold) => 16750,
                        Some(Trouble::Fungus) => 16751,
                        Some(Trouble::Aphids) => 16752,
                        Some(Trouble::Locusts) => 16753,
                        _ if p.fertilized => 16737,
                        _ if p.watered.is_some() && p.points(now) < 10 => 16754,
                        _ => 0,
                    }
                },
                p.icon(now),
                ActorLook::default(),
            )?;
        }
        Ok(())
    }
    // Soil and its animal are independent actors. A new growth model must
    // not restart the animal's arrival, cancel its hover or replay its exit.
    fn update_crop(
        self, old: Self, id: u64, plot: u32, before: u64, now: u64, out: &mut Packets,
    ) -> io::Result<()> {
        let previous = old.animal(before);
        let current = self.animal(now);
        if previous != current && let Some((t, _)) = previous {
            out.push(t.flee(id | ANIMAL_BIT));
        }
        remove(out, id | CROP_BIT);
        out.push(plot::update(plot, &self.foundation(id, now)));
        self.draw_crop(out, id, now)?;
        if previous != current && let Some((t, model)) = current {
            self.draw_animal(out, id, t, model)?;
            if t != Trouble::Toad {
                out.push(wire::animation(id | ANIMAL_BIT, 1404, false)); // com_spawn
            }
        }
        Ok(())
    }
    fn hide(self, out: &mut Packets, id: u64, now: u64) {
        if self.animal(now).is_some() {
            remove(out, id | ANIMAL_BIT);
        }
        if matches!(self.kind, Growing(_)) {
            remove(out, id | CROP_BIT);
        }
        remove(out, fixture_actor_guid(id));
    }
}

// FactoryBlueprintRanks gives the same leaf burst for rank gain and
// completion. Play it once on the current actor, never on scene entry.
fn leaves(id: u64) -> Vec<u8> {
    let actor = id | CROP_BIT;
    crate::encounter::wire::attach(actor, 15743, 15743, actor)
}
impl treasure::Find {
    pub(crate) fn draw(self, id: u64, out: &mut Packets) -> io::Result<()> {
        // Models.txt loot_coins_01 and sg_treasure_chest_01 (open/close clips).
        let (name, model, sparkle) = match self.prize {
            treasure::Prize::Coins(_) => (435933, 841, 0),
            treasure::Prize::Chest(_) => (435861, 151, 5595),
        };
        let [x, y, z] = self.position();
        show(out, id, name, model, [x, y, z, 1.], 0., sparkle, 0, ActorLook::default())
    }
}

fn growth_step(from: u32, p: Plant, now: u64) -> bool {
    let quarter = p.spec().seconds / 4;
    let to = p.points(now);
    !p.withered(now) && ((from < 4 && to >= 4) || from / quarter < to / quarter)
}

impl Farm {
    pub(crate) fn dancing_plants(&self, [x, y, z]: [f32; 3], radius: f32, now: u64) -> Vec<u64> {
        // emo_dance_basic (3201) is declared by all mature and harvestable
        // ADRs except ripe Spiralmint/Starmint and mature Honeytwig. Use the
        // actor's bank, not the contents of one particular client cache.
        self.objects
            .iter()
            .filter_map(|(&id, o)| {
                let Growing(p) = o.kind else { return None };
                let [a, b, c, _] = o.position();
                let distance = (a - x).powi(2) + (b - y).powi(2) + (c - z).powi(2);
                if !(distance <= radius * radius) || p.withered(now) {
                    return None;
                }
                let points = p.points(now);
                (points >= 3 * (p.spec().seconds / 4)
                    && !matches!(p.spec().model(points, false), 3420 | 3484 | 3495))
                .then_some(id | CROP_BIT)
            })
            .collect()
    }
    fn beds(&self, now: u64) -> Vec<plot::Foundation> {
        self.objects
            .iter()
            .filter(|(_, o)| o.kind.bed())
            .map(|(&id, &o)| o.foundation(id, now))
            .collect()
    }
    pub(crate) fn enter(
        &self,
        house: u64,
        replies: &mut [HousingReply],
        now: u64,
        bag: &Inventory,
    ) -> io::Result<Packets> {
        let beds = self.beds(now);
        let mut out = vec![];
        // Owner edits during scene loading can change the number of beds.
        // Only ordinary fixtures are present in the service's initial record.
        let fixtures = replies.iter().find_map(|reply| match reply {
            HousingReply::InstanceData(data) => Some(data.fixtures.len()),
            _ => None,
        }).unwrap_or_default();
        let count = (fixtures + beds.len()) as u32;
        for reply in replies {
            match reply {
                HousingReply::ZoneData(zone) => zone.instance.fixture_count = count as i32,
                HousingReply::HouseInfo(info) => info.cur_fixture_count = count as i32,
                _ => {}
            }

            if let HousingReply::InstanceData(data) = reply {
                data.cur_fixture_count = count;
                data.factory = Some(plot::properties(house, self.plot, self.xp, &beds));
                for (&id, &obj) in &self.objects {
                    if obj.kind.movable() || obj.kind.bed() {
                        // Register each farm fixture once, through the same 127/40
                        // path as a new placement. With a duplicate 127/28 entry
                        // the client moves the actor but sends its old transform.
                        let f = obj.fixture(house, id, self.plot == 5);
                        out.push(HousingReply::FixtureUpdate(f).encode_inner()?);
                    }
                }
            }
        }
        out.push(plot::info(house, self.plot, self.xp, self.rank(), &beds));

        if self.plot == 3 {
            // Chug's pig (FR Mob:Wilbur), not the separate Sacred Glade tutorial.
            ambient(&mut out, WILBUR, 42017, 3286, [1405., GROUND, 757., 1.])?;
        }
        for (&id, &obj) in &self.objects {
            obj.draw(&mut out, id, self.plot == 5, now, bag)?;
        }
        Ok(out)
    }
    pub(crate) fn leave(&self, out: &mut Packets, now: u64) {

        if self.plot == 3 {
            remove(out, WILBUR);
        }
        for (&id, &obj) in &self.objects {
            obj.hide(out, id, now);
        }
    }
    // Growth is derived from UTC by each viewer, even without the owner online.
    // Only actual edits cross the gateway; do not respawn the underlying soil.
    pub(crate) fn refresh_crops(
        &self,
        old: &Farm,
        before: u64,
        now: u64,
        out: &mut Packets,
    ) -> io::Result<()> {
        for (&id, &obj) in &self.objects {
            let Growing(p) = obj.kind else { continue };
            let Some(&previous) = old.objects.get(&id) else { continue };
            let Growing(prior) = previous.kind else { continue };
            let (from, to) = (prior.points(before), p.points(now));
            let wilted = p.withered(now);
            // An edit already redraws that bed for everyone. Crossing a growth
            // threshold, however, depends on the last frame of this viewer.
            if obj.same_view(previous)
                && (p.spec().model(from, prior.withered(before)) != p.spec().model(to, wilted)
                    || (!p.fertilized && from < 10 && to >= 10))
            {
                obj.update_crop(obj, id, self.plot, before, now, out)?;
            }
            if growth_step(from, p, now) {
                out.push(leaves(id));
            }
        }
        Ok(())
    }
    pub(crate) fn changes(
        &self, old: &Farm, house: u64, before: u64, now: u64, bag: &Inventory, vault_reward: bool,
    ) -> io::Result<Packets> {
        let mut out = Vec::new();
        let mut snapshot = self.xp != old.xp;
        for (&id, &obj) in &old.objects {
            if !self.objects.contains_key(&id) {
                // Both farms' tree and boulder ADRs bind env_oneshot_01 (2801).
                // Tag 4: four seconds to fall, one to burst. Don't substitute
                // a death animation or run these on scene teardown.
                let delay = match obj.kind {
                    Tree | LargeTree => 4000,
                    Boulder | LargeBoulder => 1000,
                    _ => 0,
                };
                if delay != 0 {
                    animate_exit(&mut out, fixture_actor_guid(id), 2801, delay);
                } else {
                    obj.hide(&mut out, id, before);
                }
                if obj.kind.item().is_some() {
                    out.push(
                        HousingReply::FixtureRemove(FixtureRemove { fixture_guid: id })
                            .encode_inner()?,
                    );
                    snapshot = true;
                }
            }
        }
        for (&id, &obj) in &self.objects {
            let prior = old.objects.get(&id);
            if prior.is_some_and(|old| obj.same_view(*old)) {
                continue;
            }
            if let Some(old) = prior {
                if matches!((old.kind, obj.kind), (Growing(_), Growing(_))) {
                    obj.update_crop(*old, id, self.plot, before, now, &mut out)?;
                    continue;
                }
                if vault_reward && obj.kind == Fallow && matches!(old.kind, Growing(p) if p.spec().id == 21) {
                    // Model 3765: amb_oneshot_01 opens the gold-lit door. Only
                    // a committed prize, never scything or leaving the farm.
                    // Tilling and replanting take at least four seconds.
                    animate_exit(&mut out, id | CROP_BIT, 2001, 3334);
                    remove(&mut out, fixture_actor_guid(id));
                } else {
                    old.hide(&mut out, id, before);
                }
            }
            if obj.kind.movable() || obj.kind.bed() {
                if prior.is_none_or(|o| {
                    o.position() != obj.position()
                        || o.yaw != obj.yaw
                        || (o.kind == Fallow) != (obj.kind == Fallow)
                }) {
                    out.push(
                        HousingReply::FixtureUpdate(obj.fixture(house, id, self.plot == 5))
                            .encode_inner()?,
                    );
                    snapshot = true;
                }
                if obj.kind.bed() {
                    out.push(plot::update(self.plot, &obj.foundation(id, now)));
                }
            }
            obj.draw(&mut out, id, self.plot == 5, now, bag)?;
            if matches!(obj.kind, Growing(_)) && prior.is_some_and(|o| o.kind == Soil) {
                out.push(leaves(id));
            }
            if obj.kind == Scarecrow(true)
                && old.objects.values().any(|row| obj.covers(*row) && row.animal(now).is_some())
            {
                out.push(wire::animation(fixture_actor_guid(id), 3900008, false)); // farm_scare
            }
        }
        if snapshot {
            out.push(plot::info(
                house,
                self.plot,
                self.xp,
                self.rank(),
                &self.beds(now),
            ));
        }
        Ok(out)
    }
    // 009e5600 calls FactoryHandler:OnFactoryRankUp, which displays a personal
    // level-up panel. Visitors get the shared farm HUD, not that notification.
    pub(crate) fn rank_up(&self) -> Vec<u8> {
        let mut msg = vec![188, 0, 29, 0, 7, 0, 0, 0];
        msg.extend(b"FARMING");
        msg.extend(self.rank().to_le_bytes());
        msg.extend(ranks::progress(&ranks::FARM_RANKS_58, self.xp.into()).percent().to_le_bytes());
        msg.extend([1, 0]);
        msg
    }
}
