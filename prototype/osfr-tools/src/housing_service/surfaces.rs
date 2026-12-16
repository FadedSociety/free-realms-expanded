//! A finish is a reusable owned item, not an actor the player can place or pick up.
//! ScriptsBase.lua 33592–33617, 33748–33797: the tray supplies an inventory GUID,
//! or zero (None); the client sends the group of Floor, falling back to Exterior.
//! (R) One HUD group per house: change the interior, never a neighbouring building.

use super::*;
use crate::housing::{Surface, SurfaceFinish};

// 00c0b8d0 -> 00ac4400 -> 00abcce0; 00c0b990 -> 00ac44e0 -> 00ac0850.
// Match both length-prefixed strings in full. No arbitrary group, asset path or trailing data.
pub(super) fn decode(opcode: u16, body: &[u8]) -> Result<Request, RequestError> {
    let (instance_id, keys) = if opcode == 59 {
        let id = crate::le::u32(body, 0).ok_or(RequestError::Truncated)?;
        if id == 0 || creative::is_reserved_id(id) {
            return Err(RequestError::BodyRejected);
        }
        (Some(id), &body[4..])
    } else {
        (None, body)
    };
    let slot = match keys {
        b"\x08\0\0\0Exterior\x04\0\0\0Wall" => Surface::Wall,
        b"\x08\0\0\0Exterior\x05\0\0\0Floor" => Surface::Floor,
        _ => return Err(RequestError::BodyRejected),
    };
    Ok(Request::Finish { slot, instance_id })
}

// Item Type 17 -> CategoryId 51/59, IconData.Id -> Resources/Images/ImageSets.txt
// description + .dds (not the 32/64/128 icon), IconData.TintId. Each target ADR
// has material aliases customization and dyetint. No filenames come from the save.
fn material(item: i32) -> Option<(Surface, &'static str, i32)> {
    use Surface::{Floor, Wall};
    Some(match item {
        22945 => (Floor, "hsg_cust_floor_blackspore_tile_01.dds", 231),
        22946 => (Floor, "hsg_cust_floor_spooky_batcatghost_01.dds", 231),
        22947 => (Floor, "hsg_cust_floor_spooky_pumpkin_01.dds", 231),
        22948 => (Wall, "hsg_cust_wall_spooky_batcatghost_01.dds", 260),
        22949 => (Wall, "hsg_cust_wall_spooky_pumpkin_01.dds", 260),
        22950 => (Wall, "hsg_cust_wall_blackspore_01.dds", 260),
        22951 => (Wall, "hsg_cust_wall_skullsandbows_01.dds", 260),
        27959 => (Floor, "hsg_cust_floor_tile_houndstooth_01.dds", 233),
        27972 => (Wall, "hsg_cust_wall_houndstooth_01.dds", 261),
        76778 => (Floor, "hsg_cust_floor_stone_01.dds", 227),
        76779 => (Floor, "hsg_cust_floor_tile_01.dds", 231),
        76780 => (Floor, "hsg_cust_floor_wooddiagonal_01.dds", 232),
        76781 | 77424 => (Floor, "hsg_cust_floor_woodhorizontal_01.dds", 233),
        76782 => (Floor, "hsg_cust_floor_woodhorizontal_02.dds", 234),
        76787 => (Wall, "hsg_cust_wall_butterflies_01.dds", 258),
        76788 => (Wall, "hsg_cust_wall_flames_01.dds", 249),
        76789 => (Wall, "hsg_cust_wall_flowers_01.dds", 258),
        76790 => (Wall, "hsg_cust_wall_plainpaint_01.dds", 260),
        76791 => (Wall, "hsg_cust_wall_scales_01.dds", 262),
        76792 => (Wall, "hsg_cust_wall_shanty_01.dds", 234),
        76793 => (Wall, "hsg_cust_wall_space_01.dds", 235),
        76794 => (Wall, "hsg_cust_wall_splatters_01.dds", 237),
        76795 | 77425 => (Wall, "hsg_cust_wall_stars_01.dds", 243),
        76796 => (Wall, "hsg_cust_wall_stucco_01.dds", 245),
        76797 => (Wall, "hsg_cust_wall_verticalstripe_01.dds", 249),
        76798 => (Wall, "hsg_cust_wall_verticalstripe_02.dds", 256),
        76799 => (Wall, "hsg_cust_wall_victorian_01.dds", 256),
        911311 => (Wall, "hsg_cust_wall_waldostripe_01.dds", 0),
        _ => return None,
    })
}

pub(super) fn is_finish(item: i32) -> bool {
    material(item).is_some()
}

// Native GCNK runtime-object keys (world_objects.py), restricted to the house
// inside its build box. These are not Models.txt IDs. The client takes position
// and rotation from the existing object when binding it (00968c80).
pub(super) fn targets(scene: &str, slot: Surface) -> &'static [(i32, [f32; 4])] {
    use Surface::{Floor, Wall};
    const CONDO: [f32; 4] = [128.0, -0.97168, -28.0, 1.0];
    const BLACKSPORE: [f32; 4] = [541.169, 5.11, 548.528, 1.0];
    const DELUXE: [f32; 4] = [371.748, -0.552, 444.181, 1.0];
    const ECONOMY: [f32; 4] = [783.973, 0.0, 817.495, 1.0];
    const CLUB: [f32; 4] = [489.681, 99.834, 552.437, 1.0];
    const SNOWHILL: [f32; 4] = [380.0, -0.886, 420.0, 1.0];
    match (scene, slot) {
        ("hsg_hum_condo_w_lot", Wall) => &[(1325717266, CONDO)],
        ("hsg_hum_condo_w_lot", Floor) => &[
            (1325717272, [128.08, -0.89693, -27.97895, 1.0]),
            (1325717267, CONDO),
        ],
        ("hsg_hum_blackspore_01", Wall) => &[
            (1284400684, BLACKSPORE),
            (1284400690, BLACKSPORE),
            (1284400686, BLACKSPORE),
        ],
        ("hsg_hum_blackspore_01", Floor) => &[
            (1284400683, BLACKSPORE),
            (1284400691, BLACKSPORE),
            (1284400693, BLACKSPORE),
        ],
        ("hsg_hum_deluxe_01", Wall) => &[
            (1256342235, DELUXE),
            (1256342241, DELUXE),
            (1256342247, DELUXE),
        ],
        ("hsg_hum_deluxe_01", Floor) => &[
            (1256342233, DELUXE),
            (1256342239, DELUXE),
            (1256342245, DELUXE),
        ],
        ("hsg_hum_economy_01", Wall) => &[
            (1256244053, [783.973, 0.003, 817.495, 1.0]),
            (1256244057, ECONOMY),
        ],
        ("hsg_hum_economy_01", Floor) => &[(1256244049, ECONOMY), (1256244062, ECONOMY)],
        ("hsg_hum_sg_night_club_01", Wall) => {
            &[(1290623555, CLUB), (1290623563, CLUB), (1290624396, CLUB)]
        }
        ("hsg_hum_sg_night_club_01", Floor) => {
            &[(1290623547, CLUB), (1290623559, CLUB), (1290624392, CLUB)]
        }
        ("hsg_hum_snowhill_01", Wall) => &[
            (1313439490, [380.001, -0.886, 420.007, 1.0]),
            (1313439494, SNOWHILL),
            (1323904102, [380.0, -0.914, 420.0, 1.0]),
            (1323907853, [380.0, -0.921, 420.0, 1.0]),
        ],
        ("hsg_hum_snowhill_01", Floor) => &[
            (1313439474, SNOWHILL),
            (1313439476, SNOWHILL),
            (1313526687, SNOWHILL),
            (1313526689, SNOWHILL),
            (1313439478, SNOWHILL),
            (1313439480, SNOWHILL),
        ],
        _ => &[],
    }
}

// (R) Distinct from player furniture (0x7f); the same terrain object is only
// visible within its own house instance. Setting bit 55 still names its actor.
fn fixture_guid(object: i32) -> u64 {
    0x7e00_0000_0000_0000 | object as u64
}

// Lua 33783 returns before sending Floor without this structural record. Client
// 00ac8340 -> 00ab9400 registers (instance string, definition category); 00abae70
// unregisters it. No placement actions, bag item, extra model, or fixture charge.
pub(super) fn floor_group(
    scene: &str,
    lot: &LotSnapshot,
    stock: &dyn FurnitureStock,
    editing: bool,
) -> Option<HousingReply> {
    let &(id, position) = targets(scene, Surface::Floor).first()?;
    if !lot.surfaces.contains_key(&Surface::Floor)
        && !stock.instances().iter().any(|item| {
            matches!(material(item.definition_id), Some((Surface::Floor, ..)))
        })
    {
        return None;
    }
    let guid = fixture_guid(id);
    if !editing {
        return Some(HousingReply::FixtureRemove(FixtureRemove { fixture_guid: guid }));
    }
    Some(HousingReply::FixtureUpdate(FixtureUpdate {
        instance: WireFixtureInstance {
            guid,
            house_guid: lot.lot_guid,
            fixture_definition_id: id,
            position,
            npc_guid: fixture_actor_guid(guid),
            tilt: [0.0, 0.0, 1.0, 0.0],
            scale: 1.0,
            unknown11: "Exterior".into(),
            ..WireFixtureInstance::default()
        },
        info: fixture_info(guid, 0),
        definition: FixtureDefinition {
            id,
            category: "Floor".into(),
            unknown14: 1.0,
            unknown15: 1.0,
            ..FixtureDefinition::default()
        },
        unknown_guids: Vec::new(),
        words: [0; 3],
    }))
}

pub(super) fn valid(slot: Surface, finish: SurfaceFinish) -> bool {
    finish.tint_id >= 0 && material(finish.definition_id).is_some_and(|(kind, ..)| kind == slot)
}

fn update(
    actors: &mut Vec<FixtureActor>,
    scene: &str,
    slot: Surface,
    before: Option<SurfaceFinish>,
    after: Option<SurfaceFinish>,
) -> Result<(), ServiceError> {
    let objects = targets(scene, slot);
    if objects.is_empty() {
        return Err(ServiceError::NoSurface);
    }
    if before == after {
        return Ok(());
    }
    let texture = match after {
        Some(finish) => match material(finish.definition_id) {
            Some((kind, name, _)) if kind == slot && finish.tint_id >= 0 => name,
            _ => return Err(ServiceError::WrongSurface),
        },
        None => "",
    };
    for &(object, position) in objects {
        let guid = fixture_actor_guid(fixture_guid(object));
        if before.is_none() {
            // Bind the original mesh, never replace it with a model absent from Models.txt.
            actors.push(FixtureActor::Spawn(Box::new(NpcSpawn {
                actor_id: guid,
                terrain_object_id: object,
                position,
                hide_nameplate: 1,
                is_interactable: 0,
                interact_range: 0,
                movement_type: 0,
                rotation: [0.0, 0.0, 1.0, 0.0],
                ..world::content_spawn_template()
            })));
        }
        actors.push(FixtureActor::Customize {
            guid,
            remove: after.is_none(),
            detail: Box::new(Customization {
                kind: 2,
                texture_alias: "customization".into(),
                tint_alias: "dyetint".into(),
                tint_id: after.map_or(0, |f| f.tint_id),
                texture_override: texture.into(),
            }),
        });
        if after.is_none() {
            // Reset the palette before detaching the proxy (00972570).
            actors.push(FixtureActor::Remove(guid));
        }
    }
    Ok(())
}

pub(super) fn replay(
    actors: &mut Vec<FixtureActor>,
    scene: &str,
    lot: &LotSnapshot,
    entering: bool,
) -> Result<(), ServiceError> {
    for (&slot, &finish) in &lot.surfaces {
        update(
            actors,
            scene,
            slot,
            (!entering).then_some(finish),
            entering.then_some(finish),
        )?;
    }
    Ok(())
}

impl HousingService {
    pub(super) fn finish(
        &mut self,
        actor: u64,
        slot: Surface,
        instance_id: Option<u32>,
        stock: &dyn FurnitureStock,
    ) -> Result<ServiceOutcome, ServiceError> {
        let house = self.house_of(actor)?;
        self.require_edit_mode(actor)?;
        let (property, finishes) = self.housing.owner_surfaces(actor, house)?;
        let scene = self
            .house_definitions
            .get(&property)
            .and_then(|lot| lot.scene.as_ref())
            .ok_or(ServiceError::NoSurface)?;
        let after = if let Some(instance_id) = instance_id {
            let item = stock
                .instances()
                .into_iter()
                .find(|i| i.instance_id == instance_id && i.count != 0)
                .ok_or(ServiceError::UnknownInstance { instance_id })?;
            let (kind, _, tint) = material(item.definition_id).ok_or(ServiceError::WrongSurface)?;
            if kind != slot || item.tint_id < 0 {
                return Err(ServiceError::WrongSurface);
            }
            Some(SurfaceFinish {
                definition_id: item.definition_id,
                tint_id: if item.tint_id == 0 { tint } else { item.tint_id },
            })
        } else {
            None
        };
        let before = finishes.get(&slot).copied();
        let mut outcome = ServiceOutcome::default();
        update(&mut outcome.actors, &scene.name, slot, before, after)?;
        if before != after {
            if let Some(finish) = after {
                finishes.insert(slot, finish);
            } else {
                finishes.remove(&slot);
            }
            outcome.changed = true;
        }
        Ok(outcome)
    }
}
