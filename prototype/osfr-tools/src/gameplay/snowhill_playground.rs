//! The housing-built playground from LPKmYifczAU 68–116 and T4xFGJNlC40 56–120.
//! The 2014 terrain retains the camp, not the elevated deck. (R) Fit the climb to
//! the blue square on the original minimap and the ridge view in FCZ8pjB5d60.
use super::*;
use crate::{startup_world::NpcSpawn, world::{NpcVisibility, content_spawn_template}};

pub(super) const SUMMIT: u64 = 100_000_430_017;
const LOWER: u64 = SUMMIT + 1;
#[cfg(test)]
const UPPER: u64 = LOWER + 1;
const DECK: f32 = 106.;
const ENTRY: [f32; 3] = [140., 73.82, 222.];
const EXIT: [f32; 3] = lattice(0.25, 4.8, DECK);
const NORTH: [f32; 3] = lattice(0.3, -1.2, DECK);
const HILLSIDE: [f32; 3] = [254., 84.8, 150.];
pub(super) const RIDGE: [f32; 3] = [224.5, 98.45, 130.5];

struct Portal {
    from: [f32; 3],
    to: [f32; 3],
    facing: [f32; 3],
}

// T-gxBo8ImE4 2922–34: camp → deck, cross to a different disc → snow.
// (R) Land a few steps clear of each paired trigger, never in the other pair.
const PORTALS: [Portal; 4] = [
    Portal { from: ENTRY, to: lattice(1.8, 3.95, DECK + 0.5), facing: [0.8, 0., -0.6] },
    Portal { from: EXIT, to: [137., 74.6, 222.], facing: [-1., 0., 0.] },
    Portal { from: NORTH, to: [253., 84.7, 153.], facing: [-0.24, 0., 0.97] },
    Portal { from: HILLSIDE, to: lattice(1.8, -0.3, DECK + 0.5), facing: [-0.8, 0., -0.6] },
];

// Map north is +X, east +Z. The film's 46s view looks south, so the
// horizontal lattice axes on screen are west (right) and south (away).
const fn lattice(west: f32, south: f32, height: f32) -> [f32; 3] {
    [205.64 - south * 1.82, height, 131.36 - west * 1.82]
}
const MIDDLE: f32 = 123.04;
pub(super) const SIDE: [f32; 3] = lattice(-2.7, -2.9, MIDDLE);
pub(super) const CROWN: [f32; 3] = lattice(0., 0., 137.24);
pub(super) const CLOUD: [f32; 3] = [201.27, 151.44, 131.36];
const BLOCK: f32 = 1.47105; // hsg_block_01.cdt height, pivot at bottom
// Four discs, slab, four supports, eleven spans of seven pieces and three piers.
const FIRST_TILE: u64 = SUMMIT + 1 + PORTALS.len() as u64 + 1 + 4 + 11 * 7 + 3 * 4;

// (R) One bounded set of solid scenery. Never let an unrelated nearby actor
// evict a player's foothold. Includes the chest on the detached dark cloud.
pub(crate) const FIXTURES: std::ops::Range<u64> = SUMMIT..FIRST_TILE + 11 + 46 + 36 + 7;

struct Tile {
    top: [f32; 3],
    stone: bool,
}

// yM7bsex8Qag 26–60, 76–88, T4xFGJNlC40 56–98. (R) Fitted in blocks,
// looking south as at 46s: X west, Z south, height zero at the mixed deck.
// A dot leaves the notch clear for a flight. The twelfth step is part of the floor.
static TILES: std::sync::LazyLock<Vec<Tile>> = std::sync::LazyLock::new(|| {
    let mut tiles = Vec::new();
    let mut put = |x: i32, z: i32, h: i32, stone| {
        let top = lattice(x as f32, z as f32, MIDDLE + h as f32 * 1.42);
        tiles.push(Tile { top, stone });
    };
    let spiral = [(4,1), (4,0), (4,-1), (3,-1), (2,-1), (2,0), (2,1), (3,1)];
    for i in 0..11 {
        let (x, z) = spiral[i % spiral.len()];
        put(x, z, i as i32 - 11, true);
    }
    for (row, cells) in ["OOSSSSOO", "OOSOOSOO", "SSSSSSSS", "SSOSOSSS",
                         "..SSO...", "OOSSS...", "OOSSS.S."].iter().enumerate() {
        for (col, cell) in cells.bytes().enumerate() {
            if cell != b'.' {
                put(col as i32 - 3, 5 - row as i32, 0, cell == b'S');
            }
        }
    }
    for arm in [
        [(-2,1), (-3,1), (-4,1), (-4,2), (-4,3), (-3,3), (-2,3), (-2,2), (-2,1)],
        [(1,6), (0,6), (-1,6), (-1,5), (-1,4), (0,4), (1,4), (1,3), (1,2)],
        [(2,-1), (2,0), (2,1), (3,1), (4,1), (4,0), (4,-1), (3,-1), (2,-1)],
        [(-1,-2), (-1,-3), (-1,-4), (0,-4), (1,-4), (1,-3), (1,-2), (0,-2), (-1,-2)],
    ] {
        for (i, (x, z)) in arm.into_iter().enumerate() {
            put(x, z, i as i32 + 1, true);
        }
    }
    tiles
});

/// Contact with the top face, not an actor underneath a flight or on an orange rest tile.
pub fn stone_under([x, y, z]: [f32; 3]) -> Option<u64> {
    if !(107.0..136.1).contains(&y) || (x - CROWN[0]).abs() > 12. || (z - CROWN[2]).abs() > 8.2 {
        return None;
    }
    TILES.iter().position(|tile| {
        let [tx, ty, tz] = tile.top;
        tile.stone && (y - ty).abs() <= 0.15 && (x - tx).abs() <= 0.89 && (z - tz).abs() <= 0.895
    }).map(|i| FIRST_TILE + i as u64)
}

// (R) The replacement map has no fixture records here. Use the normal world
// interest list, never a private house session or a second set of terrain files.
pub(super) fn install(view: &mut NpcVisibility) {
    if view.model_of(SUMMIT).is_none() { return; }
    let mut id = SUMMIT;
    let mut place = |model_id, texture: &str, tint_id, position: [f32; 3], scale, yaw: f32| {
        id += 1;
        let [x, y, z] = position;
        let pad = model_id == 3176;
        let spawn = NpcSpawn {
            actor_id: id, model_id, scale,
            position: [x, y, z, 1.], rotation: [yaw.sin(), 0., yaw.cos(), 0.],
            has_tilt: 1, tilt: [yaw, 0., 0., 0.], movement_type: 0,
            hide_nameplate: 1, sub_text_name_string_id: 0,
            unknown_flag_33: 1, unknown_flag_34: 1, active_profile: 144, unknown_field_68: 0,
            // Keep the housing template's IsInteractable and clear DisableCollision.
            // Without both, the client draws the blocks but drops the player through
            // them (Sanctuary-BubbaJoeX Player.cs:1036, Npc.cs:563).
            texture_alias: texture.into(), tint_id,
            tint_alias: match model_id {
                3176 => "teleport-blue", 3066 => "orange", 3012 => "Orange", _ => "dyetint",
            }.into(),
            name_string_id: if pad { 5105 } else { 0 },
            ..content_spawn_template()
        };
        let name = if pad { "Two-Way Teleporter".into() } else { String::new() };
        view.add_prepared_actor(0, spawn, name, position);
    };
    for portal in &PORTALS {
        place(3176, "", 533, portal.from, 1., 0.);
    }
    // yM7bsex8Qag 22–34, LPKmYifczAU 72–92. The east edge is open in
    // the middle, facing the clouds. One blue slab keeps the seams walkable.
    place(1989, "fun-blockflatsquare-L1", 249, [202., DECK - 0.448, 131.], 7., 0.);
    for x in [191., 213.] {
        for z in [120., 142.] {
            place(1985, "fun-blockcylinder-L1", 237, [x, DECK - 10.82, z], 3., 0.);
        }
    }
    for side in 0..4 {
        let yaw = side as f32 * std::f32::consts::FRAC_PI_2;
        let (s, c) = yaw.sin_cos();
        let edge = |dx, y| [202. + 11.5 * s + dx * c, y, 131. + 11.5 * c - dx * s];
        for span in -1..=1 {
            if side == 0 && span == 0 { continue; }
            let center = span as f32 * 6.92;
            for offset in [-2.595, -0.865, 0.865, 2.595] {
                place(3066, "fun-block-L1", 231, edge(center + offset, DECK), 0.975, yaw);
            }
            // Arch origin is the left foot. Each foot rests on an extra block.
            for offset in [-2.38, 2.38] {
                place(3066, "fun-block-L1", 231, edge(center + offset, DECK + 1.43), 0.975, yaw);
            }
            place(1984, "fun-blockarch-L1", 237, edge(center - 2.38, DECK + 2.86), 1.10, yaw);
        }
    }
    // The staircase occupies the fourth corner underneath the mixed floor.
    for (west, south) in [(3.8, 5.), (-3.1, 5.1), (-3.1, -0.8)] {
        for i in 0..4 {
            let base = lattice(west, south, DECK + i as f32 * 4.26);
            place(1985, "fun-blockcylinder-L1", 237, base, 1.18, 0.);
        }
    }
    for tile in TILES.iter() {
        let [x, y, z] = tile.top;
        let (model, skin, dye) = if tile.stone {
            (1926, "fun-blockstone-L1", 253)
        } else {
            (3066, "fun-block-L1", 231)
        };
        place(model, skin, dye, [x, y - BLOCK, z], 1., 0.);
    }
    // Green target outside the north arches (T-gxBo8ImE4 2944–58).
    // hsg_trampoline_med_01.cdt has a -0.34 m offset along Z.
    let [x, y, z] = RIDGE;
    place(2068, "fun-trampolinelarge-L1", 243, [x + 0.09, y - 0.364, z + 0.34], 1., 0.);
    // Three orange puffs against the three orange corner patches, not four.
    // LPKmYifczAU 106–114 and yM7bsex8Qag 84–92 show a launch at the near one.
    for [x, y, z] in [SIDE, lattice(-5., 4.6, MIDDLE), lattice(3.5, 6.8, MIDDLE)] {
        place(2203, "fun-fluffycloudorange-L1", 232, [x, y - BLOCK * 1.55, z], 1.55, 0.);
    }
    // The bullseye shows through the puff (yM7bsex8Qag 58, 80, 96). Keep its
    // upper surface just above the cloud. The large pad pivot is off centre.
    let [x, y, z] = CROWN;
    place(2203, "fun-fluffycloudorange-L1", 232, [x, y - BLOCK * 2. - 0.1, z], 2., 0.);
    place(3012, "fun-trampolinesmall-L1", 231, [x, y - 0.35, z + 0.45], 0.8, 0.);
    let [x, y, z] = CLOUD;
    place(2187, "fun-clouddark02-L1", 0, [x, y - BLOCK * 2.2, z], 2.2, 0.);
    debug_assert_eq!(id + 1, FIXTURES.end);
}

impl Gameplay {
    /// Only the disc underfoot can be used, whether by walking or pressing X.
    pub(crate) fn playground_portal(
        &self, c: &CharacterState, target: Option<u64>,
    ) -> Option<dev_teleport::Relocation> {
        if c.zone_id != 0 { return None; }
        let reach = if target.is_some() { 3. } else { 1.35 };
        let (i, pad) = PORTALS.iter().enumerate().find(|(_, pad)| {
            (c.position[1] - pad.from[1]).abs() <= 1.5
                && flat_distance(c.position, pad.from) <= reach
        })?;
        let guid = LOWER + i as u64;
        if target.is_some_and(|id| id != guid)
            || self.npc_visibility.as_ref()?.model_of(guid) != Some(3176)
            || self.warp_blocker().is_some()
        {
            return None;
        }
        Some(dev_teleport::Relocation { position: pad.to, rotation: pad.facing })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::npc_interaction::NpcInteractRequest;

    fn player(position: [f32; 3]) -> CharacterState {
        CharacterState { guid: 1, zone_id: 0, position, rotation: [0., 0., 1.] }
    }

    fn interact(game: &mut Gameplay, c: &CharacterState, target: u64, now: u64) -> Outcome {
        let click = NpcInteractRequest { target, trailing_flag: false };
        game.handle_in_world(&click.encode(), c, now).unwrap()
    }

    #[test]
    fn snowhill_footholds_survive_a_crowd_and_are_visible_from_the_approach() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let view = game.npc_visibility.as_mut().unwrap();
        assert_eq!(view.actor_position(SUMMIT), Some(CLOUD));
        let mut known = std::collections::BTreeSet::new();
        for i in 0..70 {
            for (base, point) in [(130_000_000_000, CROWN), (131_000_000_000, ENTRY)] {
                view.add_static_actor(base + i, "", 0, 3, point, 0);
            }
        }
        for at in [ENTRY, EXIT, NORTH, HILLSIDE, RIDGE, SIDE, CROWN, CLOUD] {
            view.update(0, at).unwrap();
            let (wanted, _) = view.shared_view(0, at, &[], &known).unwrap();
            assert_eq!(view.visible(), &wanted);
            assert!(FIXTURES.clone().all(|g| wanted.contains(&g)), "missing scenery at {at:?}");
            assert_eq!(wanted.len() - wanted.range(FIXTURES).count(), 64);
            known = wanted;
        }
        let (away, _) = view.shared_view(0, [600., 50., 400.], &[], &known).unwrap();
        assert!(away.range(FIXTURES).next().is_none());
        for (i, tile) in TILES.iter().enumerate() {
            let guid = FIRST_TILE + i as u64;
            let [x, y, z] = tile.top;
            assert_eq!(view.actor_position(guid), Some([x, y - BLOCK, z]));
            assert_eq!(stone_under([x, y + 0.04, z]), tile.stone.then_some(guid));
            assert_eq!(stone_under([x, y - BLOCK / 2., z]), None);
        }
        assert_eq!(stone_under(CROWN), None);
        assert_eq!(stone_under(CLOUD), None);
    }

    #[test]
    fn snowhill_discs_require_the_matching_landing_and_do_not_bounce_back() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let mut c = player(ENTRY);
        game.update_npc_visibility(&c).unwrap();
        assert!(interact(&mut game, &c, UPPER, 10).relocation.is_none());
        let step = game.playground_portal(&c, None).unwrap();
        let clicked = interact(&mut game, &c, LOWER, 20).relocation.unwrap();
        assert_eq!(step.position, clicked.position);
        assert!((106.0..107.0).contains(&step.position[1]));
        c.position = clicked.position;
        assert!(game.playground_portal(&c, None).is_none());
        c.position = EXIT;
        c.zone_id = 1;
        assert!(game.playground_portal(&c, None).is_none());
        c.zone_id = 0;
        c.position[1] -= 10.;
        assert!(game.playground_portal(&c, None).is_none());
        c.position = EXIT;
        let down = interact(&mut game, &c, UPPER, 30).relocation.unwrap();
        assert!(flat_distance(down.position, ENTRY) < 4.);
        c.position = down.position;
        assert!(game.playground_portal(&c, None).is_none());

        // The second disc does not send the player back to Hetfield's camp.
        for (i, from, to) in [(2, NORTH, HILLSIDE), (3, HILLSIDE, NORTH)] {
            c.position = from;
            assert!(interact(&mut game, &c, UPPER, 40).relocation.is_none());
            let step = game.playground_portal(&c, None).unwrap();
            let click = interact(&mut game, &c, LOWER + i, 50).relocation.unwrap();
            assert_eq!(step.position, click.position);
            assert!((3.0..4.0).contains(&flat_distance(to, step.position)));
            assert!((step.position[1] - to[1]).abs() < 1.);
            c.position = step.position;
            assert!(game.playground_portal(&c, None).is_none());
        }
    }

    #[test]
    fn snowhill_daily_coins_survive_relog_and_never_pay_from_camp_or_evergreen() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        let floor = player([202., 95.98, 131.]);
        let tree = player([519.69, 50.145, 404.455]);
        let summit = player([CLOUD[0] + 1.61, CLOUD[1], CLOUD[2] + 1.63]);
        let before = game.state();
        let coins = before.inventory.coins;
        for (c, target) in [(&floor, SUMMIT), (&tree, SUMMIT), (&tree, 100_000_103_345)] {
            assert!(!interact(&mut game, c, target, 10).changed);
        }
        let mut full = before;
        full.inventory.coins = i32::MAX as u32 - 99;
        let mut packed = Gameplay::load(&content, Some(full)).unwrap();
        let old = packed.state();
        assert!(!interact(&mut packed, &summit, SUMMIT, 30).changed);
        assert_eq!(packed.state(), old);
        game.update_npc_visibility(&summit).unwrap();
        let opened = interact(&mut game, &summit, SUMMIT, 40);
        assert!(opened.changed);
        assert_eq!(game.inventory_state().coins, coins + 100);
        assert!(opened.replies.iter().any(|p| p.starts_with(&[38, 0, 19, 0])));
        let day = game.progression_extras.playground_day.unwrap();
        let saved = serde_json::to_vec(&game.state()).unwrap();
        let mut loaded = Gameplay::load(&content, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
        let daily = |day| explorer_chest::Prize::Playground(day);
        for d in [day, day - 1] {
            let denied = loaded.open_treasure(&summit, 86_400_040, SUMMIT, daily(d)).unwrap();
            assert!(!denied.changed);
            assert_eq!(denied.replies, [chat::system("You have already opened this chest today.")]);
        }
        assert!(loaded.open_treasure(&summit, 86_400_041, SUMMIT, daily(day + 1)).unwrap().changed);
        assert_eq!(loaded.inventory_state().coins, coins + 200);
    }
}
