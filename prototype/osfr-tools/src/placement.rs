//! Authoring checks over the same JSON that Studio edits and the server loads.
//! Only open-world actors share this space. A scene, encounter or housing instance
//! can legitimately reuse both an origin and a terrain ID from another map.

use crate::terrain::Terrain;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const QUEST: &str = "quest_nodes.json";
const EXTRAS: &str = "npc_spawns_extra.json";
const CALENDAR: &str = "event_calendar.json";
/// An edit to any of these can invalidate a site in another file.
pub const FILES: [&str; 6] = [
    QUEST,
    "harvest_nodes.json",
    "mining_nodes.json",
    "collection_nodes.json",
    EXTRAS,
    CALENDAR,
];

#[derive(Debug)]
pub struct Problem {
    pub file: &'static str,
    pub pointer: String,
    pub message: String,
}

/// The full-size plank (156) spans 16 m. These substitutes must fit as pick-ups,
/// not as full-size scenery. Other models retain the loader's scale range.
pub fn max_scale(model: u64) -> f64 {
    match model {
        156 => 0.41,
        110 => 0.45,
        4022 => 0.5,
        _ => 100.0,
    }
}

fn rows<'a>(root: &'a Value, key: &str) -> &'a [Value] {
    root[key].as_array().map_or(&[], Vec::as_slice)
}

fn number(v: &Value) -> Option<f32> {
    Some(v.as_f64()? as f32).filter(|n| n.is_finite())
}

fn position(row: &Value, offset: f32) -> Option<[f32; 3]> {
    let [x, y, z] = rows(row, "position") else {
        return None;
    };
    let y = number(y)? + offset;
    y.is_finite().then_some([number(x)?, y, number(z)?])
}

/// Check a completed transaction, not its intermediate rows. `doc` supplies
/// borrowed JSON, including unsaved changes, for the files present in this world.
pub fn errors<'a>(doc: impl Fn(&str) -> Option<&'a Value>) -> Vec<Problem> {
    let mut errors = Vec::new();
    let mut bindings = HashMap::new();
    let calendar = doc(CALENDAR);
    for file in FILES.into_iter().filter(|f| *f != CALENDAR) {
        let Some(root) = doc(file) else { continue };
        let list = if file == EXTRAS { "records" } else { "spawns" };
        let mut bad = |array: &str, i: usize, field: &str, message: String| {
            errors.push(Problem {
                file,
                pointer: format!("/{array}/{i}/{field}"),
                message,
            });
        };
        let mut types = HashMap::new();
        for (i, t) in rows(root, "node_types").iter().enumerate() {
            let key = t["key"].as_str().unwrap_or_default();
            if key.trim().is_empty() || types.insert(key, t).is_some() {
                bad(
                    "node_types",
                    i,
                    "key",
                    format!("expected a unique non-empty type key, got {key:?}"),
                );
            }
            if number(&t["placement_y_offset"]).is_none() {
                bad(
                    "node_types",
                    i,
                    "placement_y_offset",
                    format!("{key}: use a finite height offset in metres"),
                );
            }
        }
        let mut pools = HashMap::new();
        for (i, pool) in rows(root, "pools").iter().enumerate() {
            let key = pool["key"].as_str().unwrap_or_default();
            if key.trim().is_empty() || pools.insert(key, (pool, 0_u64)).is_some() {
                bad(
                    "pools",
                    i,
                    "key",
                    format!("expected a unique non-empty pool key, got {key:?}"),
                );
            }
            if !pool["node_type"]
                .as_str()
                .is_some_and(|k| types.contains_key(k))
            {
                bad(
                    "pools",
                    i,
                    "node_type",
                    format!("{key}: unknown node type {}", pool["node_type"]),
                );
            }
        }
        let mut ids = HashSet::new();
        let mut sites = HashMap::new();
        let mut bound_types = HashMap::new();
        for (i, row) in rows(root, list).iter().enumerate() {
            if let Some(value) = row.get("terrain_object_id") {
                match value
                    .as_i64()
                    .and_then(|n| i32::try_from(n).ok())
                    .filter(|n| *n != 0)
                {
                    None => bad(
                        list,
                        i,
                        "terrain_object_id",
                        "use a nonzero signed 32-bit terrain ID or remove the binding".into(),
                    ),
                    Some(id) => {
                        if let Some((other, array, index)) = bindings.insert(id, (file, list, i)) {
                            bad(
                                list,
                                i,
                                "terrain_object_id",
                                format!(
                                    "terrain ID {id} is already bound at {other}/{array}/{index}; use one actor per scene object"
                                ),
                            );
                        }
                    }
                }
            }
            if file == EXTRAS {
                continue;
            }
            let id = &row["id"];
            if !id
                .as_u64()
                .is_some_and(|n| u32::try_from(n).is_ok() && ids.insert(n))
            {
                bad(
                    list,
                    i,
                    "id",
                    format!("expected a unique unsigned 32-bit spawn ID, got {id}"),
                );
            }
            if let Some(event) = row.get("live_event").filter(|v| !v.is_null()) {
                if !event.as_str().is_some_and(|k| {
                    !k.is_empty()
                        && calendar.is_some_and(|c| rows(c, "events").iter().any(|e| e["key"] == k))
                }) {
                    bad(
                        list,
                        i,
                        "live_event",
                        format!(
                            "spawn {id}: choose an event key from {CALENDAR} or remove the event gate"
                        ),
                    );
                }
            }
            let key = row["pool_key"].as_str().unwrap_or_default();
            let Some((pool, count)) = pools.get_mut(key) else {
                bad(
                    list,
                    i,
                    "pool_key",
                    format!("spawn {id}: unknown pool {key:?}"),
                );
                continue;
            };
            *count += 1;
            let pool = *pool;
            if row["zone_definition_id"] != pool["zone_definition_id"] {
                bad(
                    list,
                    i,
                    "zone_definition_id",
                    format!(
                        "spawn {id}: match pool {key} zone {}",
                        pool["zone_definition_id"]
                    ),
                );
            }
            let kind = pool["node_type"].as_str().unwrap_or_default();
            let Some(t) = types.get(kind) else { continue };
            let bound = row.get("terrain_object_id").is_some();
            if let Some(model) = row.get("terrain_model_id")
                && (!bound || !model.as_i64().is_some_and(|id| (1..=i32::MAX as i64).contains(&id)))
            {
                bad(list, i, "terrain_model_id", "bind a positive client model ID to a terrain object".into());
            }
            *bound_types.entry(kind).or_insert(true) &= bound;
            if (kind == "farm-plot" || (file == QUEST && t["model_id"] == 3915)) && !bound {
                bad(
                    list,
                    i,
                    "terrain_object_id",
                    format!(
                        "spawn {id}: bind {kind} to the existing scene object instead of drawing a copy"
                    ),
                );
            }
            let Some(offset) = number(&t["placement_y_offset"]) else {
                continue;
            };
            let Some(p) = position(row, offset) else {
                bad(
                    list,
                    i,
                    "position",
                    format!(
                        "spawn {id}: use finite [x, y, z] metres including the type's Y offset"
                    ),
                );
                continue;
            };
            // Compare actual f32 actor positions within the same scene,
            // including the offset and treating signed zeros as the same coordinate.
            if file == QUEST {
                let origin = p.map(|n| if n == 0.0 { 0 } else { n.to_bits() });
                let zone = pool["zone_definition_id"].as_u64();
                if let Some((other, pool)) = sites.insert((zone, origin), (id, key)) {
                    bad(
                        list,
                        i,
                        "position",
                        format!(
                            "spawn {id} ({key}) coincides with spawn {other} ({pool}) at {p:?}; move one site"
                        ),
                    );
                }
            }
        }
        // A bound actor uses the map's own scale. One unbound spot, even in
        // another pool of the same type, still draws the authored model.
        for (i, t) in rows(root, "node_types").iter().enumerate() {
            let key = t["key"].as_str().unwrap_or_default();
            let model = t["model_id"].as_u64().unwrap_or_default();
            let limit = if bound_types.get(key) == Some(&true) {
                100.0
            } else {
                max_scale(model)
            };
            if !t["scale"]
                .as_f64()
                .is_some_and(|v| v as f32 > 0.0 && v <= limit)
            {
                bad(
                    "node_types",
                    i,
                    "scale",
                    format!("{key}: model {model} needs scale above 0 and at most {limit}"),
                );
            }
        }
        for (i, pool) in rows(root, "pools").iter().enumerate() {
            let key = pool["key"].as_str().unwrap_or_default();
            let Some(&(_, count)) = pools.get(key) else {
                continue;
            };
            let cap = pool["max_active_nodes"].as_u64().unwrap_or(0);
            if cap == 0 || cap > count || (file == QUEST && cap != count) {
                let want = if file == QUEST {
                    "one active slot per spot"
                } else {
                    "between one and the number of spots"
                };
                bad(
                    "pools",
                    i,
                    "max_active_nodes",
                    format!("{key}: cap {cap} for {count} spots; provide {want}"),
                );
            }
        }
    }
    errors
}

/// Each road edge once. The nearest point can be far from both graph nodes.
fn edges(roads: &Value) -> Vec<([f32; 3], [f32; 3])> {
    let nodes = rows(roads, "nodes");
    let point = |v: &Value| Some([number(&v[1])?, number(&v[2])?, number(&v[3])?]);
    let mut edges = Vec::with_capacity(nodes.len());
    for (i, node) in nodes.iter().enumerate() {
        let Some(start) = point(node) else { continue };
        for end in node[4]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
        {
            if end > i as u64
                && let Some(end) = nodes.get(end as usize).and_then(point)
            {
                edges.push((start, end));
            }
        }
    }
    edges
}

fn route_gap([x, y, z]: [f32; 3], (a, b): &([f32; 3], [f32; 3])) -> Option<f32> {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let length2 = dx * dx + dz * dz;
    if length2 == 0.0 {
        return None;
    }
    let t = (((x - a[0]) * dx + (z - a[2]) * dz) / length2).clamp(0.0, 1.0);
    let d2 = (x - a[0] - t * dx).powi(2) + (z - a[2] - t * dz).powi(2);
    (d2 <= 1.0 && (y - a[1] - t * (b[1] - a[1])).abs() <= 1.5).then(|| d2.sqrt())
}

/// Advisory only: road edges are guides, and a grid can miss a cave, water or a deck.
/// The predicate selects affected spawn IDs, pool keys or type keys for interactive edits.
pub fn warnings(
    quest: &Value,
    roads: &Value,
    terrain: &Terrain,
    include: impl Fn(u64, &str, &str) -> bool,
) -> Vec<Problem> {
    let types: HashMap<_, _> = rows(quest, "node_types")
        .iter()
        .filter_map(|t| Some((t["key"].as_str()?, number(&t["placement_y_offset"])?)))
        .collect();
    let pools: HashMap<_, _> = rows(quest, "pools")
        .iter()
        .filter_map(|p| Some((p["key"].as_str()?, p["node_type"].as_str()?)))
        .collect();
    let edges = edges(roads);
    let mut result = Vec::new();
    for (i, row) in rows(quest, "spawns").iter().enumerate() {
        let Some(id) = row["id"].as_u64() else {
            continue;
        };
        let pool = row["pool_key"].as_str().unwrap_or_default();
        let Some(&kind) = pools.get(pool) else {
            continue;
        };
        // Roads and terrain here belong to the continent, not dungeon decks.
        if row["zone_definition_id"].as_u64().is_some_and(|z| z > 1) || !include(id, pool, kind) {
            continue;
        }
        let Some(&offset) = types.get(kind) else {
            continue;
        };
        let Some(p) = position(row, offset) else {
            continue;
        };
        let mut warn = |message| {
            result.push(Problem {
                file: QUEST,
                pointer: format!("/spawns/{i}/position"),
                message,
            })
        };
        if let Some(gap) = edges
            .iter()
            .filter_map(|e| route_gap(p, e))
            .min_by(f32::total_cmp)
        {
            warn(format!(
                "spawn {id} ({pool}) is {gap:.2} m from a route centerline; check clearance and move it to the verge if needed"
            ));
        }
        // The zone object owns its pivot; its top is not another support surface.
        if row["terrain_object_id"].as_i64().is_some_and(|id| id != 0) {
            continue;
        }
        let floor = terrain
            .floor_at(0, p)
            .or_else(|| terrain.height_at(0, p[0], p[2]));
        if let Some(y) = floor.filter(|y| (p[1] - y).abs() > 0.5) {
            warn(format!(
                "spawn {id} ({pool}) is {:+.2} m off the estimated floor {y:.2} after offset {offset:+.2}; check for a cave, water or deck before adjusting Y",
                p[1] - y
            ));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::HeightGrid;
    use serde_json::json;

    #[test]
    fn offset_and_cave_estimates_are_advisory_only() {
        let mut grid = HeightGrid::new([0.0; 2], [4.0; 2], 1.0).unwrap();
        grid.add_triangle([[0.0, 8.0, 0.0], [0.0, 8.0, 4.0], [4.0, 8.0, 0.0]]);
        let terrain = Terrain::from_grids([(0, grid)]);
        let q = json!({
            "node_types":[{"key":"ore","model_id":611,"placement_y_offset":1,"scale":1}],
            "pools":[{"key":"cave","node_type":"ore","max_active_nodes":2,"zone_definition_id":1}],
            "spawns":[
                {"id":1,"pool_key":"cave","zone_definition_id":1,"position":[1,7,1]},
                {"id":2,"pool_key":"cave","zone_definition_id":1,"position":[1,1,1]}
            ]
        });
        assert!(errors(|f| (f == QUEST).then_some(&q)).is_empty());
        let found = warnings(&q, &Value::Null, &terrain, |_, _, _| true);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pointer, "/spawns/1/position");
        assert!(found[0].message.contains("-6.00 m"));
    }
}
