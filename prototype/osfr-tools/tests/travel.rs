//! Travel through the real `Gameplay` and `Gateway` with the shipped content: the Atlas table at
//! world entry, finding stones by walking, a teleport to every point of `data/content/travel.json`
//! that lands on walkable ground, the friend teleport's host lend, Teleport to Safety off the open
//! world, and the login that never refuses a pose (the stranding audit of the travel piece).
//!
//! Evidence for each rule is in `src/gameplay/travel.rs` and `src/restoration/piece_077.rs`.
//! Raw inner packets as the client sends them (op 56, 58, 90, 122); no player data.
#[path = "../src/restoration/piece_077.rs"]
#[allow(dead_code)]
mod piece_077;
#[path = "support/terrain.rs"]
mod terrain_support;

use osfr_tools::{
    character_store::CharacterState,
    gameplay::{FriendLend, Gameplay, Outcome},
    gateway::Gateway,
};
use piece_077::{PointOfInterestDefinition, decode_point_of_interest_message};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

fn content() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content")
}

fn points() -> Vec<Value> {
    let file: Value =
        serde_json::from_slice(&fs::read(content().join("travel.json")).unwrap()).unwrap();
    file["points"].as_array().unwrap().clone()
}

fn vec3(value: &Value) -> [f32; 3] {
    let v: Vec<f32> = (value.as_array().unwrap().iter())
        .map(|c| c.as_f64().unwrap() as f32)
        .collect();
    [v[0], v[1], v[2]]
}

fn at(position: [f32; 3]) -> CharacterState {
    CharacterState {
        guid: 1,
        zone_id: 0,
        position,
        rotation: [0.0, 0.0, 1.0],
    }
}

fn game() -> Gameplay {
    Gameplay::load(&content(), None).unwrap()
}

fn atlas(out: &Outcome) -> Vec<PointOfInterestDefinition> {
    let message = (out.replies.iter())
        .find(|reply| reply.starts_with(&[57, 0]))
        .expect("a 57 destination list");
    decode_point_of_interest_message(message).expect("the strict client framing")
}

fn op90(id: i64) -> Vec<u8> {
    [90u16.to_le_bytes().as_slice(), &(id as i32).to_le_bytes()].concat()
}

fn op58(guid: u64) -> Vec<u8> {
    [58u16.to_le_bytes().as_slice(), &guid.to_le_bytes()].concat()
}

fn text(out: &Outcome) -> String {
    (out.replies.iter())
        .map(|reply| String::from_utf8_lossy(reply).into_owned())
        .collect()
}

const START: [f32; 3] = [-1904.0, -42.0, 420.0];

/// Client 26/8 (`008b6bc0`): the actor guid and a zero flag. Pressing X on an actor sends it.
fn click(guid: u64) -> Vec<u8> {
    [&[26, 0, 8, 0][..], &guid.to_le_bytes(), &[0]].concat()
}

/// BaseUi 47/7 `Atlas.Show` with no ints: the answer Sanctuary's warpstone gives a click.
fn atlas_script() -> Vec<u8> {
    let mut packet = vec![47, 0, 7, 10, 0, 0, 0];
    packet.extend(b"Atlas.Show");
    packet.extend([0, 0, 0, 0]);
    packet
}

/// The shipped `npc_spawns_extra.json` rows of one model.
fn extra_rows(model_id: i64) -> Vec<Value> {
    let file: Value =
        serde_json::from_slice(&fs::read(content().join("npc_spawns_extra.json")).unwrap())
            .unwrap();
    (file["records"].as_array().unwrap().iter())
        .filter(|row| row["model_id"] == model_id)
        .cloned()
        .collect()
}

#[test]
fn world_entry_sends_the_whole_atlas_and_walking_to_a_stone_finds_it() {
    let mut game = game();
    // January 15: Cragara is trading; neither Halloween Harry nor Candi Ivy is present.
    let clock = Some(1_768_478_400_000);
    game.set_event_clock(clock);
    game.set_world_dir(None).unwrap();
    let entry = game.initialize_world(&at(START), 500).unwrap();
    let rows = atlas(&entry);
    assert!(!rows.iter().any(|r| matches!(r.id, 140 | 163)));
    // Thorny Tillage's bushel is a game entrance, not the Highroad Spiralmint patch.
    assert_eq!(rows.iter().find(|r| r.id == 25).unwrap().sub_name_id, 100_869);
    let year_round = points().iter().filter(|p| p.get("live_event").is_none()).count();
    assert_eq!(rows.len(), year_round);
    assert!(entry.changed);
    assert_eq!(
        rows.iter().filter(|r| r.notification_type == 7).map(|r| r.id).collect::<Vec<_>>(),
        [7],
        "the start is beside Cobblestone Village, not a grant of other stones"
    );
    assert_eq!(entry.replies.iter().filter(|p| p.starts_with(&[57, 0])).count(), 1);
    assert_eq!(
        rows.iter().filter(|row| row.notification_type == 8).count(),
        17
    );
    for atlas_name in ["sacredgrove", "sunstone"] {
        assert!(
            rows.iter().any(|row| row.atlas_name == atlas_name),
            "{atlas_name}"
        );
    }
    // The client's own scripts teleport to these ids, so they must be in its table.
    for id in [14, 16, 17, 153] {
        assert!(rows.iter().any(|row| row.id == id), "row {id}");
    }
    // Twenty metres from the Sanctuary stone's row (the bodies stand up to 17 m from their rows).
    let near = [-1414.636 + 20.0, -27.631, 351.567];
    let found = game.on_location(&at(near), 1_000).unwrap();
    assert!(found.changed, "a found stone is saved");
    assert!(text(&found).contains("attuned to the Sanctuary Warpstone"));
    let rows = atlas(&found);
    assert_eq!(
        rows.iter()
            .find(|row| row.id == 5)
            .unwrap()
            .notification_type,
        7
    );
    assert_eq!(
        rows.iter().filter(|row| row.notification_type == 8).count(),
        16
    );
    // It survives a relog, and 56 answers with the same list.
    let mut relogged = Gameplay::load(&content(), Some(game.state())).unwrap();
    relogged.set_event_clock(clock);
    relogged.set_world_dir(None).unwrap();
    let again = relogged
        .handle_in_world(&[56, 0], &at(START), 2_000)
        .unwrap();
    assert_eq!(atlas(&again), rows);
    // Choose the newly visited marker from the starting village, not at its own location.
    let to = relogged.handle_in_world(&op90(5), &at(START), 2_001).unwrap();
    assert_eq!(to.relocation.unwrap().position, [-1414.636, -27.631, 351.567]);
}

#[test]
fn a_season_and_merchant_change_refresh_only_the_open_world_atlas() {
    let mut game = game();
    game.set_event_clock(Some(1_768_478_400_000)); // January 15: neither seasonal NPC
    game.set_world_dir(None).unwrap();
    let mut scene = at(START);
    scene.zone_id = 77;
    game.set_event_clock(Some(1_793_448_000_000)); // October 31: Halloween
    let away = game.tick(&scene, 2_000).unwrap();
    assert!(!away.replies.iter().any(|p| p.starts_with(&[57, 0])));
    let back = game.handle_in_world(&[56, 0], &at(START), 3_000).unwrap();
    assert!(atlas(&back).iter().any(|row| row.id == 140));

    game.set_event_clock(Some(1_797_771_600_000)); // December 20: Snow Days
    let changed = game.tick(&at(START), 4_000).unwrap();
    assert_eq!(
        changed.replies.iter().filter(|p| p.starts_with(&[57, 0])).count(),
        1
    );
    let rows = atlas(&changed);
    assert!(rows.iter().any(|row| row.id == 163));
    assert!(!rows.iter().any(|row| row.id == 140));
}

#[test]
fn moving_merchant_updates_the_pin_and_announces_the_same_town_once() {
    let mut game = game();
    let sites = points();
    let here = at(START);
    // Start in the gap. The first circuit visits every town; later circuits vary.
    game.set_event_clock(Some(7_200_000));
    game.tick(&here, 2_000).unwrap();
    for (index, stone) in [13, 3, 4, 16, 14, 152].into_iter().enumerate() {
        // Leave a full event poll interval between departure and the next arrival.
        let now = 6_000 + index as u64 * 5_000;
        game.set_event_clock(Some(index as u64 * 10_800_000));
        let arrival = game.tick(&here, now).unwrap();
        let town = sites.iter().find(|p| p["id"] == stone).unwrap();
        let name = town["name"].as_str().unwrap();
        let notice = format!("The Mysterious Merchant has appeared in {name}!");
        assert_eq!(text(&arrival).matches(&notice).count(), 1);
        assert!(arrival.replies.iter().any(|p| p.starts_with(&[77, 0, 2, 0])
            && p.windows(notice.len()).any(|s| s == notice.as_bytes())));
        let rows = atlas(&arrival);
        let pin = rows.iter().find(|r| r.id == 155).unwrap();
        let expected = match stone {
            13 => game.npc_table().unwrap().actor_position(9_500_000_569).unwrap(),
            3 => vec3(&sites.iter().find(|p| p["id"] == 155).unwrap()["position"]),
            _ => vec3(&town["position"]),
        };
        assert_eq!([pin.x, pin.y, pin.z], expected);
        assert_eq!(pin.atlas_name, town["atlas"].as_str().unwrap());
        let quiet = game.tick(&here, now + 2_000).unwrap();
        assert!(!text(&quiet).contains(&notice));
        // A discovered stone would otherwise permit the old marker's teleport.
        game.on_location(&at(vec3(&town["position"])), now + 2_100).unwrap();
        game.set_event_clock(Some(index as u64 * 10_800_000 + 7_200_000));
        let away = game.tick(&here, now + 3_100).unwrap();
        assert!(!atlas(&away).iter().any(|r| r.id == 155));
        assert!(!text(&away).contains("The Mysterious Merchant has appeared"));
        let denied = game.handle_in_world(&op90(155), &here, now + 3_200).unwrap();
        assert!(denied.relocation.is_none());
    }
}

#[test]
fn seaside_teleport_is_offered_only_after_visiting_the_stone() {
    let mut game = game();
    let seaside = |out: &Outcome| {
        let row = atlas(out).into_iter().find(|r| r.id == 13).unwrap();
        (row.notification_type, row.sub_name_id)
    };
    // The Launch Pads are in Seaside, but still about 100 m from the stone.
    let pads = game.handle_in_world(&op90(123), &at(START), 1_000).unwrap();
    let here = at(pads.relocation.unwrap().position);
    let before = game.handle_in_world(&[56, 0], &here, 7_000).unwrap();
    assert_eq!(seaside(&before), (8, 6_100_301));
    let denied = game.handle_in_world(&op90(13), &here, 7_001).unwrap();
    assert!(denied.relocation.is_none() && text(&denied).contains("not attuned"));

    let stone = game.npc_table().unwrap().actor_position(100_000_002_164).unwrap();
    let found = game.on_location(&at(stone), 30_000).unwrap();
    assert_eq!(seaside(&found), (7, 382845));
    let mut relogged = Gameplay::load(&content(), Some(game.state())).unwrap();
    let again = relogged.handle_in_world(&[56, 0], &here, 31_000).unwrap();
    assert_eq!(seaside(&again), (7, 382845));
    let trip = relogged.handle_in_world(&op90(13), &here, 31_001).unwrap();
    assert_eq!(trip.relocation.unwrap().position, [-636.96, 9.31, -1041.615]);
}

#[test]
fn seaside_merchant_arrival_faces_the_shop_without_moving_the_town() {
    let mut game = game();
    game.set_event_clock(Some(0));
    game.set_world_dir(None).unwrap();
    let town = vec3(&points().iter().find(|p| p["id"] == 13).unwrap()["position"]);
    game.on_location(&at(town), 1_000).unwrap();
    let out = game.handle_in_world(&op90(155), &at(START), 7_000).unwrap();
    let arrival = out.relocation.unwrap();
    let shop = game.npc_table().unwrap().actor_position(9_500_000_569).unwrap();
    let dx = shop[0] - arrival.position[0];
    let dz = shop[2] - arrival.position[2];
    assert!((dx.hypot(dz) - 5.0).abs() < 0.01);
    assert!(dx * arrival.rotation[0] + dz * arrival.rotation[2] > 4.99);
    let ordinary = game.handle_in_world(&op90(13), &at(arrival.position), 13_000).unwrap();
    assert_eq!(ordinary.relocation.unwrap().position, town);
}

#[test]
fn frontier_markers_cross_the_barriers_and_allow_a_return_without_discovery() {
    let terrain = Arc::new(terrain_support::load());
    let grid = terrain.grid(0).unwrap();
    let mut game = game();
    game.set_terrain(Some(Arc::clone(&terrain)));
    let mut here = at(START);
    let rows = atlas(&game.initialize_world(&here, 500).unwrap());
    let pass = rows.iter().find(|r| r.id == 15).unwrap();
    assert_eq!((pass.name_id, pass.notification_type), (41393, 8));

    // Bounds bracket the surviving groves, far bank of the dam and valley north of the wall.
    let mut now = 1_000;
    for (name, page, xs, zs) in [
        (74160, "sacredgrove", -1520.0..-1400.0, 1523.0..1610.0),
        (1648, "sunstone", 930.0..1000.0, 2460.0..2510.0),
        (74161, "sacredgrove", -2300.0..-2150.0, -430.0..-350.0),
        (163, "sacredgrove", 680.0..760.0, 420.0..480.0),
    ] {
        let pin = rows.iter().find(|r| r.name_id == name).unwrap();
        assert_eq!(pin.atlas_name, page);
        assert_eq!((pin.notification_type, pin.sub_name_id), (6, 382845));
        if name == 74161 {
            // Stock Sacred Grove mapOffsets: leave room for the Pass icon and the marker.
            assert!(((pin.x - pass.x) * 0.215).hypot((pin.z - pass.z) * 0.206) > 24.0);
        }
        let trip = game.handle_in_world(&op90(i64::from(pin.id)), &here, now).unwrap();
        let [x, y, z] = trip.relocation.expect("no prior visit required").position;
        assert!(xs.contains(&x) && zs.contains(&z), "{name}: {x}, {z}");
        assert!((0.0..=1.0).contains(&(y - grid.height_at(x, z).unwrap())));
        for (sx, sz) in terrain_support::disc_points(x, z) {
            assert!(terrain_support::slope_degrees(grid, sx, sz) <= 25.0, "{name}");
        }

        // Use only the starting stone, never an admin move or a pre-attuned frontier stone.
        now += 6_000;
        let back = game.handle_in_world(&op90(7), &at([x, y, z]), now).unwrap();
        here = at(back.relocation.expect("return to Cobblestone Village").position);
        assert!((here.position[0] - START[0]).hypot(here.position[2] - START[2]) < 30.0);
        now += 6_000;
    }
    let locked = game.handle_in_world(&op90(15), &here, now).unwrap();
    assert!(locked.relocation.is_none() && text(&locked).contains("not attuned"));
}

/// The stranding audit for arrivals: every point, reached by the real request, puts the
/// character on the terrain or, for cave mouths, at the point's own floor.
#[test]
fn every_point_is_a_teleport_that_lands_on_walkable_ground() {
    let terrain = Arc::new(terrain_support::load());
    let grid = terrain.grid(0).expect("zone 0 heights");
    let tables = extra_rows(309); // sg_gametable_01.adr
    let mut game = game();
    game.set_terrain(Some(Arc::clone(&terrain)));
    // 2026-12-20 13:00 UTC: Snow Days is active and the merchant is at his captured Snowhill stop.
    game.set_event_clock(Some(1_797_771_600_000));
    game.set_world_dir(None).unwrap();
    let points = points();
    let mut now = 1_000;
    for point in points.iter().filter(|p| p["notification_type"] == 7) {
        let here = vec3(&point["position"]);
        game.on_location(&at(here), now).unwrap();
        now += 1;
    }
    let mut interiors = Vec::new();
    for point in points.iter().filter(|p| p["live_event"] != "halloween") {
        let (id, name) = (
            point["id"].as_i64().unwrap(),
            point["name"].as_str().unwrap(),
        );
        now += 6_000;
        let out = game.handle_in_world(&op90(id), &at(START), now).unwrap();
        // The Atlas offers no teleport for types 8, 10 and 11 (Precursor Ruins), nor does the server.
        if [8, 10, 11]
            .iter()
            .any(|kind| point["notification_type"] == *kind)
        {
            assert_eq!(id, 147, "{name}: only Precursor Ruins is unavailable");
            assert!(out.relocation.is_none(), "{id} {name}");
            continue;
        }
        let to = (out.relocation.clone()).unwrap_or_else(|| panic!("{id} {name}: {}", text(&out)));
        let spawn = vec3(point.get("spawn").unwrap_or(&point["position"]));
        assert_eq!(
            [to.position[0], to.position[2]],
            [spawn[0], spawn[2]],
            "{id} {name}"
        );
        assert!(
            to.position
                .iter()
                .chain(&to.rotation)
                .all(|v| v.is_finite()),
            "{id} {name}"
        );
        let facing = point
            .get("facing")
            .map(vec3)
            .unwrap_or_else(|| at(START).rotation);
        assert_eq!(to.rotation, facing, "{id} {name}: arrival facing");
        if matches!(name, "Spot the Difference" | "Checkers & Chess") {
            let [x, _, z] = to.position;
            let [tx, _, tz] = if name == "Checkers & Chess" {
                // The Atlas marker can be over a metre from the clickable actor.
                let [px, _, pz] = vec3(&point["position"]);
                let table = tables.iter().find(|row| {
                    let [tx, _, tz] = vec3(&row["position"]);
                    (tx - px).hypot(tz - pz) < 2.0
                }).unwrap_or_else(|| panic!("{id}: no board table at marker"));
                // Atlas-linked tables stand on the ground, unlike the two
                // unmapped boards on platforms. Marker Y is not the floor.
                let [tx, ty, tz] = vec3(&table["position"]);
                let gap = ty - grid.height_at(tx, tz).unwrap();
                assert!(gap.abs() < 0.1, "{id}: board base {gap:.3} m from ground");
                let actor = table["spawn_guid"].as_u64().unwrap();
                let menu = game.handle_in_world(&click(actor), &at(to.position), now + 1).unwrap();
                assert!(menu.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])
                    && p[4..12] == actor.to_le_bytes()), "{id}: table unreachable on arrival");
                [tx, ty, tz]
            } else {
                vec3(&point["position"])
            };
            // A ground-level arrival can still slide off a steep rock.
            let slope = terrain_support::slope_degrees(grid, x, z);
            assert!(slope <= 25.0, "{id}: {name} arrival on a {slope} degree slope");
            let [fx, _, fz] = to.rotation;
            assert!(
                (tx - x) * fx + (tz - z) * fz > 0.99 * (tx - x).hypot(tz - z),
                "{id}: arrival looks away from {name}"
            );
        }
        match grid.height_at(spawn[0], spawn[2]) {
            // Deeper than 3 m under the highest surface: a cave mouth, kept at its own floor.
            Some(ground) if ground - spawn[1] > 3.0 => {
                assert_eq!(to.position[1], spawn[1], "{id} {name}");
                assert_eq!(
                    point["notification_type"], 3,
                    "{id} {name}: only dungeon gates"
                );
                interiors.push(name);
            }
            Some(ground) => {
                let above = to.position[1] - ground;
                assert!(
                    (0.0..=10.0).contains(&above),
                    "{id} {name}: {above} m over the ground"
                );
            }
            // No terrain under the point: its own height.
            None => {
                assert_eq!(to.position[1], spawn[1], "{id} {name}");
                interiors.push(name);
            }
        }
        if point["notification_type"] == 7 {
            let over = to.position[1] - grid.height_at(spawn[0], spawn[2]).unwrap();
            assert!(
                (0.0..=3.0).contains(&over),
                "{id} {name}: a stone stands on the ground"
            );
        }
    }
    // Cracked Claw now lands on the outside approach. Halloween Harry (140) is closed here.
    assert_eq!(
        interiors.len(),
        7,
        "measured against the zone 0 grid; kept at their own height: {interiors:?}"
    );
}

#[test]
fn refused_atlas_travel_finishes_loading_in_place_without_spending_the_rescue() {
    let mut game = game();
    let mut here = at(START);
    here.rotation = [-1.0, 0.0, 0.0];
    for id in [16, 153, 147, 163, 99_999] {
        let refused = game.handle_in_world(&op90(id), &here, 10_000).unwrap();
        let mut updates = refused
            .replies
            .iter()
            .filter(|r| r.starts_with(&[38, 0, 12, 0]));
        let correction =
            piece_077::UpdateLocation::decode_message(&updates.next().unwrap()[2..]).unwrap();
        assert_eq!(correction.position, [START[0], START[1], START[2], 1.0]);
        assert_eq!(correction.rotation, [-1.0, 0.0, 0.0, 0.0]);
        assert!(correction.teleport && updates.next().is_none());
        assert!(refused.relocation.is_none() && refused.scene_zoning.is_none());
        assert!(game.state().warpstones.is_none(), "no discovery on refusal");
    }
    let rescue = game.handle_in_world(&[122, 0], &here, 10_000).unwrap();
    assert_eq!(
        rescue.relocation.unwrap().position,
        [-1904.46, -39.79, 413.316]
    );
    assert!(game.state().warpstones.unwrap().attuned.contains(&7));
}

#[test]
fn a_stone_not_found_yet_refuses_and_nothing_forged_moves_anyone() {
    let mut game = game();
    for (request, why) in [
        (op90(16), "Blackspore, not found"),
        (
            op90(153),
            "the comic alias, before the Sunstone Valley stone is found",
        ),
        (op90(147), "Precursor Ruins: no teleport on the Atlas"),
        (op90(99_999), "no such point"),
        (op58(7), "no host lend"),
        (op58(1), "yourself"),
    ] {
        let out = game.handle_in_world(&request, &at(START), 5_000).unwrap();
        assert!(
            out.relocation.is_none() && out.scene_zoning.is_none(),
            "{why}"
        );
        assert!(text(&out).contains("not attuned") || text(&out).contains("cannot teleport"));
    }
    assert!(
        game.handle_in_world(&[90, 0, 1], &at(START), 6_000)
            .is_err(),
        "a short body"
    );
}

/// Bug of 2026-11-10: X on a warpstone got no answer, because the click router dropped every
/// actor without a content key. Every stone row now opens the Atlas, and a row picked on it
/// travels through the same op 90.
#[test]
fn pressing_x_on_any_warpstone_opens_the_atlas_and_a_found_row_then_teleports() {
    let stones = extra_rows(280);
    assert_eq!(
        stones.len(),
        18,
        "the warpstone actors (sg_warpstone_01.adr)"
    );
    let mut game = game();
    let mut now = 1_000;
    for stone in &stones {
        let name = stone["name"].as_str().unwrap();
        assert!(
            stone["content_key"].is_null(),
            "{name}: no content key to route by"
        );
        let guid = stone["spawn_guid"].as_u64().unwrap();
        let spot = vec3(&stone["position"]);
        now += 6_000;
        // A refused click must not unlock anything, even before the first visit.
        let mut away = at(spot);
        away.zone_id = 77;
        for refused in [at([spot[0] + 13.0, spot[1], spot[2]]), away] {
            let out = game.handle_in_world(&click(guid), &refused, now).unwrap();
            assert!(out.replies.is_empty() && out.relocation.is_none() && !out.changed, "{name}");
        }
        let here = CharacterState {
            guid: 77,
            ..at([spot[0] + 3.0, spot[1], spot[2]])
        };
        let out = game.handle_in_world(&click(guid), &here, now).unwrap();
        assert!(out.changed && out.relocation.is_none(), "{name}");
        assert_eq!(out.replies.last(), Some(&atlas_script()), "{name}");
        let listed = atlas(&out);
        let stone = listed.iter().find(|r| {
            r.notification_type == 7 && (r.x - spot[0]).hypot(r.z - spot[2]) <= 30.0
        }).unwrap_or_else(|| panic!("missing unlock: {name}"));
        assert!(game.state().warpstones.unwrap().attuned.contains(&stone.id));
        let repeated = game.handle_in_world(&click(guid), &here, now).unwrap();
        assert_eq!(repeated.replies, [atlas_script()], "{name}");
        assert!(!repeated.changed);
        let request = op90(i64::from(stone.id));
        let out = game.handle_in_world(&request, &here, now).unwrap();
        let to = out.relocation.unwrap_or_else(|| panic!("no travel to {name}"));
        assert!((to.position[0] - spot[0]).hypot(to.position[2] - spot[2]) < 30.0);
        let cooldown = game.handle_in_world(&request, &here, now + 1).unwrap();
        assert!(cooldown.relocation.is_none() && text(&cooldown).contains("recharge"));
    }
    // A relog retains Seaside; a different character cannot use the same icon.
    let mut relogged = Gameplay::load(&content(), Some(game.state())).unwrap();
    let beside = CharacterState { guid: 77, ..at(START) };
    let out = relogged.handle_in_world(&op90(13), &beside, now + 3).unwrap();
    assert_eq!(out.relocation.unwrap().position, [-636.96, 9.31, -1041.615]);
    let mut other = Gameplay::load(&content(), None).unwrap();
    let refused = other.handle_in_world(&op90(13), &at(START), now + 3).unwrap();
    assert!(refused.relocation.is_none() && text(&refused).contains("not attuned"));
}

#[test]
fn a_keyless_actor_that_is_not_a_warpstone_is_still_dropped() {
    let mut game = game();
    let squirrel = &extra_rows(402)[0];
    assert!(squirrel["content_key"].is_null());
    let guid = squirrel["spawn_guid"].as_u64().unwrap();
    assert_eq!(game.npc_model(guid), Some(402), "a drawn, passive actor");
    let spot = vec3(&squirrel["position"]);
    let out = game
        .handle_in_world(&click(guid), &at([spot[0] + 3.0, spot[1], spot[2]]), 5_000)
        .unwrap();
    assert!(out.replies.is_empty() && out.relocation.is_none() && !out.changed);
}

#[test]
fn friend_teleport_moves_only_with_the_hosts_lend_for_that_guid() {
    let friend = [-1400.0, -27.0, 360.0];
    let mut game = game();
    // The host found the friend free in the open world.
    game.lend_friend(Some(FriendLend::Go {
        guid: 7,
        position: friend,
    }));
    let out = game.handle_in_world(&op58(7), &at(START), 10_000).unwrap();
    assert!(out.changed, "landing beside Sanctuary attunes it without another movement");
    assert!(atlas(&out).iter().any(|r| r.id == 5 && r.notification_type == 7));
    assert_eq!(out.relocation.expect("joins the friend").position, friend);
    // The lend is spent: the same request again is refused.
    let out = game.handle_in_world(&op58(7), &at(START), 20_000).unwrap();
    assert!(out.relocation.is_none(), "one lend, one teleport");
    // A lend for one guid never serves another.
    game.lend_friend(Some(FriendLend::Go {
        guid: 7,
        position: friend,
    }));
    let out = game.handle_in_world(&op58(8), &at(START), 30_000).unwrap();
    assert!(out.relocation.is_none());
    // A refusal is the host's own 74/8, sent alone; nobody moves.
    let packet = vec![74, 0, 8, 0, 11];
    game.lend_friend(Some(FriendLend::Refuse {
        guid: 7,
        packet: Some(packet.clone()),
    }));
    let out = game.handle_in_world(&op58(7), &at(START), 40_000).unwrap();
    assert!(out.relocation.is_none());
    assert_eq!(out.replies, [packet]);
    // From another zone (a house, an arena) the requester is refused, lend or not.
    game.lend_friend(Some(FriendLend::Go {
        guid: 7,
        position: friend,
    }));
    let mut away = at(START);
    away.zone_id = 77;
    let out = game.handle_in_world(&op58(7), &away, 50_000).unwrap();
    assert!(
        out.relocation.is_none() && text(&out).contains("open world"),
        "{}",
        text(&out)
    );
}

#[test]
fn teleport_to_safety_goes_to_a_found_stone_and_names_the_way_out_of_a_minigame() {
    let mut game = game();
    // Found: Snowhill only. Asked from beside the unfound Blackspore stone.
    game.on_location(&at([51.391, 30.987, 363.156]), 1_000)
        .unwrap();
    let out = game
        .handle_in_world(&[122, 0], &at([-2140.0, -32.9, 1040.0]), 10_000)
        .unwrap();
    let to = out.relocation.expect("the open world always has a way out");
    assert_eq!([to.position[0], to.position[2]], [51.391, 363.156]);
    // Off the open world with no house and no battle instance: the client's own wording.
    let mut scene = at(START);
    scene.zone_id = 77;
    let out = game.handle_in_world(&[122, 0], &scene, 400_000).unwrap();
    assert!(out.relocation.is_none() && out.scene_zoning.is_none());
    assert!(
        text(&out).contains("Exit the current minigame"),
        "{}",
        text(&out)
    );
}

/// The one way a player was stranded for good: a save in a zone nothing claims refused the
/// login. It now loads at the reference's open-world start.
#[test]
fn a_save_in_a_zone_nothing_claims_still_logs_in() {
    let reference = std::env::var_os("OSFR_GATEWAY_REFERENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../lab/references/rust-gateway-reference")
        });
    let start = Gateway::reference_state(&reference).expect("the private gateway reference");
    let mut lost = start.clone();
    lost.guid = 42;
    lost.zone_id = 4_242;
    lost.position = [9.0, 9.0, 9.0];
    let mut gateway = Gateway::load_gameplay(&reference, lost, &content(), None)
        .expect("a pose never refuses a login");
    // The host's L039 block sees the rescue, so it saves and logs it at once.
    assert_eq!(
        gateway.recover_login_pose().map(|(_, why)| why),
        Some("unclaimed_zone")
    );
    let state = gateway.state();
    assert_eq!((state.guid, state.zone_id), (42, start.zone_id));
    assert_eq!(state.position, start.position);
    // A pose in the open world is left alone.
    let mut fine = start.clone();
    fine.position[0] += 3.0;
    let mut gateway = Gateway::load_gameplay(&reference, fine.clone(), &content(), None).unwrap();
    assert_eq!(gateway.recover_login_pose(), None);
    assert_eq!(gateway.state(), &fine);
}

/// A88: a table teleport must not drop the player inside the chess / Spot-the-Difference /
/// cooking table, and a dungeon landing must be outside the gate but close enough to open its card.
#[test]
fn no_table_or_gate_teleport_lands_inside() {
    let points = points();
    let mut tables = Vec::new();
    for model in [309i64, 3836, 419] {
        tables.extend(extra_rows(model));
    }
    let table_pos: Vec<[f32; 3]> = tables.iter().map(|row| vec3(&row["position"])).collect();

    for point in points.iter().filter(|p| p["notification_type"] == 6) {
        let (id, name) = (
            point["id"].as_i64().unwrap(),
            point["name"].as_str().unwrap(),
        );
        let spawn = vec3(point.get("spawn").unwrap_or(&point["position"]));
        let nearest = table_pos
            .iter()
            .map(|t| ((spawn[0] - t[0]).powi(2) + (spawn[2] - t[2]).powi(2)).sqrt())
            .fold(f32::INFINITY, |m, d| m.min(d));
        assert!(
            nearest >= 2.0,
            "{id} {name}: lands {nearest:.2} m from a chess/spot/cooking table"
        );
    }

    for id in [60i64, 61, 62, 64, 71, 78, 82, 84, 86, 90, 119, 121] {
        let point = points
            .iter()
            .find(|p| p["id"].as_i64().unwrap() == id)
            .unwrap_or_else(|| panic!("row {id}"));
        let name = point["name"].as_str().unwrap();
        let spawn = vec3(point.get("spawn").unwrap_or(&point["position"]));
        let pos = vec3(&point["position"]);
        let d = ((spawn[0] - pos[0]).powi(2) + (spawn[2] - pos[2]).powi(2)).sqrt();
        assert!(d >= 2.0, "{id} {name}: lands {d:.2} m from its own gate");
        assert!(
            d.hypot(spawn[1] - pos[1]) <= 8.0,
            "{id} {name}: too far to open the gate"
        );
        if id == 64 {
            // The guard stands on the south side. A landing behind the fence can
            // pass the server's range test but traps the player on the wrong side.
            assert!(spawn[2] < pos[2]);
        }
        if id == 62 {
            // The path is on the +Z side of the hive steps.
            assert!(spawn[2] > pos[2]);
        }
        if matches!(id, 62 | 64 | 71 | 78 | 121) {
            // Facing away can leave the player in range but without an X prompt.
            assert!(d <= 7.0, "{name}: beyond interaction range");
            let facing = vec3(&point["facing"]);
            assert!((pos[0] - spawn[0]) * facing[0] + (pos[2] - spawn[2]) * facing[2] > 0.99 * d);
        }
    }
}
