//! Owner-only farm encounters share the same field, actor IDs and interaction range.
use super::*;
use crate::{
    npc_presentation::{Cursor, encode_cursors},
    startup_world::{NpcSpawn, build_add_npc},
    world,
};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) type Point = [f32; 3];
pub(super) const REACH: f32 = 7.;
static NEXT_ACTOR: AtomicU64 = AtomicU64::new(0x7300_0000_0000_0001);

pub(super) fn near(a: Point, b: Point, radius: f32) -> bool {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>() <= radius * radius
}

// (R) Patrol the field in front of the shed, sampling clear tiles around the
// player's own movable equipment. Crops and dirt are walkable. Do not spawn
// a wave within lure range of a Floren just standing at the gas.
pub(super) fn route(
    field: &Farm,
    offset: i16,
    occupied: impl Fn(Point) -> bool,
    route: &mut [Point],
) -> bool {
    let pads = [
        (1396, 740),
        (1390, 740),
        (1386, 745),
        (1388, 750),
        (1386, 755),
        (1387, 761),
        (1393, 765),
        (1395, 756),
    ];
    for (i, (x, z)) in pads.into_iter().take(route.len()).enumerate() {
        let x = x + offset;
        let free = |&(x, z): &(i16, i16)| {
            let at = [x as f32, GROUND, z as f32];
            x <= 1396 && !occupied(at) && !route[..i].iter().any(|&p| near(p, at, 1.5))
                && field.objects.values().all(|o| {
                    o.kind.bed() || o.x.abs_diff(x).max(o.z.abs_diff(z)) > o.kind.radius() as u16
                })
        };
        let Some((x, z)) = [(0, 0), (2, 0), (-2, 0), (0, 2), (0, -2), (-2, -2), (-2, 2)]
            .into_iter()
            .map(|(dx, dz)| (x + dx, z + dz))
            .find(free)
            .or_else(|| {
                // A single shed can cover all seven local probes. Prefer the
                // nearest clear tile inside the plot to spawning in a wall.
                (1361..=1396).flat_map(|a| (729..=773).map(move |b| (a, b)))
                    .filter(free)
                    .min_by_key(|&(a, b)| (a - x).pow(2) + (b - z).pow(2))
            }) else { return false };
        route[i] = [x as f32, GROUND, z as f32];
    }
    true
}

pub(super) const NO_SPACE: &str =
    "Make room for the quest targets in Planning Mode, then return to your farm.";

pub(super) fn spawn(at: Point, name: i32, model: i32, clickable: bool, out: &mut Outcome) -> io::Result<u64> {
    let guid = NEXT_ACTOR.fetch_add(1, Ordering::Relaxed);
    let barrel = name == 435838;
    let stationary = barrel || matches!(name, 434502 | 434505);
    let actor = NpcSpawn {
        actor_id: guid,
        position: [at[0], at[1], at[2], 1.],
        rotation: [1., 0., 0., 0.],
        name_string_id: name,
        model_id: model,
        hide_nameplate: u8::from(!clickable || barrel),
        is_interactable: u8::from(clickable),
        interact_range: REACH as i32,
        unknown_float_51: REACH,
        walk_animation_id: 2,
        run_animation_id: 3,
        stand_animation_id: 1,
        movement_type: if stationary { 0 } else { 2 },
        composite_effect_id: match name {
            435838 => 15919, // green stench loop
            434505 => 16752, // crop infestation loop
            _ => 0,
        },
        ..world::content_spawn_template()
    };
    out.replies
        .push(world::unframe_tunnel(&build_add_npc(&actor))?);
    // Floren pursuers stay put until lured, then change speed on each turn.
    if !stationary && clickable {
        out.replies.push(crate::encounter::wire::speed(guid, 2.5));
    }
    if clickable {
        out.replies.push(encode_cursors(&[(
            guid,
            Cursor {
                id: 18,
                flag: false,
            },
        )]));
    }
    Ok(guid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_field_requires_space_and_never_stacks_targets_on_a_free_pad() {
        let mut field = Farm::start(5, 12, 0);
        field.objects.clear();
        for x in (1362..=1394).step_by(4) {
            for z in (731..=771).step_by(4) {
                let obj = Object { kind: Duster, x, z, yaw: 0., tint: 0 };
                assert!(field.fits(obj, None));
                field.insert(obj);
            }
        }
        let mut pads = [[0.; 3]; 8];
        assert!(!route(&field, 0, |_| false, &mut pads));
        field.objects.retain(|_, o| (o.x, o.z) != (1390, 739));
        assert!(!route(&field, 0, |_| false, &mut pads));
        let reserved = [1390., GROUND, 739.];
        field.objects.retain(|_, o| o.z != 739);
        assert!(route(&field, 0, |p| near(p, reserved, 1.5), &mut pads));
        for (i, &p) in pads.iter().enumerate() {
            assert!(p[0] <= 1396. && (p[2] - 739.).abs() < 2.);
            assert!(!near(p, reserved, 1.5));
            assert!(!pads[..i].iter().any(|&q| near(p, q, 1.5)));
        }
    }
}
