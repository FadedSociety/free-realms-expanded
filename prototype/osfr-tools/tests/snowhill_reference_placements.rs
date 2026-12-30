//! T695: Snowhill's remaining undrawn NPC rows stand at the one reference spawn that
//! names them.
//!
//! `lab/fleet/quests/talk_spawns.py` joins a regional NPC row to a FreeRealms-Legacy /
//! Sanctuary-main spawn by the client name the spawn's `Npcs.json` NameId resolves. The
//! rows this brief places (`PLACED`, by id) are `legacy_data` / `legacy_data_spawn`, the
//! only placement `world.rs` draws from `npcs/*.json`. They are sent as the ordinary
//! 35/2 AddNpc body: u64 actor, i32 name id, i32 model id, then the transform (client
//! reader `0x00921a10`). No new wire shape.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/placement.rs"]
mod placement;

use npc_quest_chain::{content_dir, read_json, seen_from};
use osfr_tools::{startup_world::NpcSpawn, world::NpcVisibility};
use placement::{distance, drawn_npcs};
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};

/// The six rows this brief placed, by npc_id (R: the data decides the spawn; the ids are
/// the brief's list, so a copy edit can never silently drop one from the check).
const PLACED: [u64; 6] = [
    9_000_000_020,
    9_500_000_729,
    9_000_000_069,
    9_000_000_115,
    9_500_000_766,
    9_000_000_201,
];

fn rows(path: &Path) -> Vec<Value> {
    read_json(path)["records"]
        .as_array()
        .unwrap_or_else(|| panic!("{}: records", path.display()))
        .clone()
}

fn position(row: &Value) -> [f32; 3] {
    serde_json::from_value(row["position"].clone())
        .unwrap_or_else(|error| panic!("NPC {}: position: {error}", row["npc_id"]))
}

/// The brief's rows: all six exist, are `legacy_data` and come from the Legacy spawn table.
fn placed_rows() -> Vec<Value> {
    let all = rows(&content_dir().join("npcs/snowhill.json"));
    PLACED
        .iter()
        .map(|id| {
            let row = all
                .iter()
                .find(|row| row["npc_id"].as_u64() == Some(*id))
                .unwrap_or_else(|| panic!("{id}: no Snowhill row"));
            assert_eq!(row["placement"], "legacy_data", "{id}: placement");
            assert_eq!(row["placement_source"], "legacy_data_spawn", "{id}: source");
            row.clone()
        })
        .collect()
}

#[test]
fn every_row_this_brief_placed_is_drawn_at_its_spawn_position() {
    let placed = placed_rows();
    let base = NpcVisibility::load(&content_dir()).unwrap();
    for row in &placed {
        let id = row["npc_id"].as_u64().unwrap();
        let owner = format!("{id} ({})", row["name"].as_str().unwrap_or("unnamed"));
        let expected = position(row);
        let seen = seen_from(&base, expected);
        let mine: Vec<&NpcSpawn> = seen.iter().filter(|npc| npc.actor_id == id).collect();
        assert_eq!(mine.len(), 1, "{owner}: drawn {} times", mine.len());
        let drawn_position = [
            mine[0].position[0],
            mine[0].position[1],
            mine[0].position[2],
        ];
        assert_eq!(drawn_position, expected, "{owner}: drawn position");
        assert_eq!(
            mine[0].model_id,
            row["model_id"].as_i64().unwrap() as i32,
            "{owner}: model id"
        );
        assert_eq!(
            mine[0].name_string_id,
            row["name_string_id"].as_i64().unwrap() as i32,
            "{owner}: name string id"
        );
        for other in &seen {
            if other.actor_id == id {
                continue;
            }
            let other_position = [other.position[0], other.position[1], other.position[2]];
            let gap = distance(other_position, expected);
            assert!(
                gap > 1.0,
                "{owner}: drawn actor {} stands {gap:.2} m away",
                other.actor_id
            );
        }
    }
}

#[test]
fn cronyn_stands_in_the_conveyor_room_on_the_walk_from_trixi() {
    use osfr_tools::terrain::Terrain;
    use std::sync::Arc;

    const CRONYN: u64 = 9_500_000_740;
    let snowhill = rows(&content_dir().join("npcs/snowhill.json"));
    let row = snowhill.iter().find(|r| r["npc_id"] == CRONYN).unwrap();
    let source = placement::cited_spawn(row["position_reason"].as_str().unwrap());
    assert_eq!(source.ref_id, 3679, "not the offshore model 37 namesake");
    let original = placement::reference_npcs_row(&source.source, source.ref_id);
    let terrain = Arc::new(Terrain::load(&placement::project_parent().join("lab/terrain")).unwrap());
    assert!(terrain.obstacles().has(0));
    let mut world = NpcVisibility::load(&content_dir()).unwrap();
    world.set_floor(Some(terrain.clone()));
    let mut bodies = world.drawn_spawns().filter(|(zone, actor)| {
        *zone == 0 && actor.name_string_id == original["NameId"].as_i64().unwrap() as i32
    });
    let (_, miner) = bodies.next().expect("Cronyn in FabledRealms");
    assert!(bodies.next().is_none(), "duplicate Cronyn");
    assert_eq!(miner.actor_id, CRONYN);
    assert_eq!(miner.model_id, original["ModelId"].as_i64().unwrap() as i32);
    let target = source.position.map(|n| n as f32);
    assert_eq!(miner.position[..3], target);
    let yaw = source.heading as f32;
    assert!((miner.rotation[0] - yaw.sin()).abs() < 0.001);
    assert!((miner.rotation[2] - yaw.cos()).abs() < 0.001);

    let trixi = position(snowhill.iter().find(|r| r["npc_id"] == 9_000_000_220u64).unwrap());
    let approach = [470.0, trixi[1], 227.4];
    assert!(distance(approach, target) < 2.0);
    assert!(!terrain.obstacles().segment_blocked(0, trixi, approach, 0.2, 1.85));
    for i in 0..=130 {
        let point = [0, 1, 2].map(|axis| trixi[axis] + (approach[axis] - trixi[axis]) * (i as f32 / 130.0));
        let floor = terrain.floor_at(0, point).expect("mine floor from Trixi");
        assert!((point[1] - floor).abs() < 0.1, "lost mine floor at {point:?}");
    }
    assert!((terrain.floor_at(0, target).unwrap() - target[1]).abs() < 0.1);
    let seen = seen_from(&world, approach);
    assert_eq!(seen.iter().filter(|actor| actor.actor_id == CRONYN).count(), 1);
    for other in seen.iter().filter(|actor| actor.actor_id != CRONYN) {
        let [x, y, z, _] = other.position;
        assert!(distance([x, y, z], target) > 1.0, "occupied by {}", other.actor_id);
    }
}

/// Every content-keyed NPC the loader draws (`legacy_data` regional rows and extras bodies
/// bound to a regional row) is a distinct actor and stands more than a metre from every
/// other. The set is the loader's own (`drawn_npcs`); unnamed scene props carry no key and
/// legitimately overlap.
#[test]
fn drawn_npc_rows_do_not_share_a_position() {
    let drawn: Vec<_> = drawn_npcs(&NpcVisibility::load(&content_dir()).unwrap())
        .into_iter()
        .filter(|npc| npc.content_key.is_some())
        .collect();
    for id in PLACED {
        assert!(
            drawn.iter().any(|npc| npc.actor == id),
            "{id}: the placement scan must include this brief's row"
        );
    }
    let actors: BTreeSet<_> = drawn.iter().map(|npc| npc.actor).collect();
    assert_eq!(actors.len(), drawn.len(), "an actor id is drawn twice");
    for (index, left) in drawn.iter().enumerate() {
        for right in &drawn[index + 1..] {
            let gap = distance(left.position, right.position);
            assert!(
                gap > 1.0,
                "actors {} and {} stand {gap:.2} m apart",
                left.actor,
                right.actor
            );
        }
    }
}
