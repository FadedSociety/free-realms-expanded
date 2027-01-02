//! FabledRealms road graph: the client's own `FabledRealms.map`, for 98/1 path replies.
//!
//! The client ships its road graph and routes click-to-move over it; the breadcrumb and
//! Take Me There reply now follows the same roads instead of a straight line. The derived
//! data is `data/content/road_graph.json`:
//! - asset: the client's `FabledRealms.map`, sha256
//!   `edd298b4341a367a5d0e3e19d3e2de04f63911de4c12bc5dcacb1e75bae75565`, zone 0
//!   (FabledRealms; `scripts/build_terrain.py:49`);
//! - decoded at `lab/reports/stage7-route-geometry`, supplemented with walkable cave ramps
//!   and side passages from placed collision;
//! - shape: `{schema_version, source, zone, snap_radius_m, max_route_m,
//!   nodes: [[id, x, y, z, [neighbour ids]]]}`; node ids are `0..n` in array order.
//!
//! At load we recompute every edge length from the positions and refuse a non-finite
//! position or length, a missing neighbour, or a one-way edge. The two tuned values must
//! stay inside their bounds. (R) The server's route is a reconstruction: each end snaps to
//! the nearest road segment in 3D within `snap_radius_m`. A* runs between these projections
//! so a moving player need not walk back to the last junction on each refresh.
use serde::Deserialize;
use std::{
    cmp::Ordering,
    collections::BinaryHeap,
    fs,
    io::{self, Read},
    path::Path,
};

pub const CONTENT_FILE: &str = "road_graph.json";
/// The derived file stays under 1 MiB; the shipped graph is about 98 KiB.
const MAX_FILE: u64 = 1 << 20;
/// (R) Bounds on the two tuned values in the data.
const SNAP_RADIUS_M: std::ops::RangeInclusive<f32> = 5.0..=200.0;
const MAX_ROUTE_M: std::ops::RangeInclusive<f32> = 50.0..=5000.0;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContentFile {
    schema_version: u32,
    /// Provenance for readers; never gameplay input.
    #[serde(default, rename = "source")]
    _source: Option<serde_json::Value>,
    zone: u32,
    snap_radius_m: f32,
    max_route_m: f32,
    /// `[id, x, y, z, [neighbour ids]]`; the id is the row's index.
    nodes: Vec<(u32, f32, f32, f32, Vec<u32>)>,
}

#[derive(Debug)]
struct Node {
    position: [f32; 3],
    /// Neighbour index and its 3D length, recomputed at load.
    edges: Vec<(u32, f32)>,
}

/// The zone's road graph. Content, not character state: loaded once per session and never
/// saved. The pets walkability work reuses [`RoadGraph::load`] rather than reading the map
/// a second way.
#[derive(Debug)]
pub struct RoadGraph {
    zone: u32,
    snap_radius_m: f32,
    max_route_m: f32,
    nodes: Vec<Node>,
}

/// Queue entry ordered by f-score; ties break on the lower node index so runs repeat
/// exactly across sessions and machines.
struct Queue {
    estimate: f32,
    node: u32,
}

impl PartialEq for Queue {
    fn eq(&self, other: &Self) -> bool {
        self.estimate == other.estimate && self.node == other.node
    }
}

impl Eq for Queue {}

impl PartialOrd for Queue {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Queue {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .estimate
            .total_cmp(&self.estimate)
            .then_with(|| other.node.cmp(&self.node))
    }
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

/// Euclidean 3D length of a road edge, recomputed from its end positions.
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

struct Snap {
    edge: [u32; 2],
    point: [f32; 3],
    approach: f32,
}

impl RoadGraph {
    /// `road_graph.json` in `directory`, `Ok(None)` when the content set has no graph.
    /// A malformed or out-of-bounds file refuses the content load.
    pub fn load(directory: &Path) -> io::Result<Option<Self>> {
        let mut text = String::new();
        match fs::File::open(directory.join(CONTENT_FILE)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            file => file?.take(MAX_FILE + 1).read_to_string(&mut text)?,
        };
        if text.len() as u64 > MAX_FILE {
            return Err(invalid("road graph content exceeds 1 MiB"));
        }
        let file: ContentFile = serde_json::from_str(&text).map_err(|e| invalid(e.to_string()))?;
        Self::from_content(file).map(Some)
    }

    fn from_content(file: ContentFile) -> io::Result<Self> {
        if file.schema_version != 1 {
            return Err(invalid("unsupported road graph content version"));
        }
        if !SNAP_RADIUS_M.contains(&file.snap_radius_m) {
            return Err(invalid("road graph snap radius is outside 5..=200 m"));
        }
        if !MAX_ROUTE_M.contains(&file.max_route_m) {
            return Err(invalid("road graph route limit is outside 50..=5000 m"));
        }
        let mut positions = Vec::with_capacity(file.nodes.len());
        let mut adjacency = Vec::with_capacity(file.nodes.len());
        for (index, (id, x, y, z, neighbours)) in file.nodes.into_iter().enumerate() {
            if id as usize != index {
                return Err(invalid("road graph node ids must be 0..n in array order"));
            }
            if ![x, y, z].iter().all(|v| v.is_finite()) {
                return Err(invalid(format!(
                    "road graph node {id} has a non-finite position"
                )));
            }
            positions.push([x, y, z]);
            adjacency.push(neighbours);
        }
        let mut nodes: Vec<Node> = positions
            .iter()
            .map(|position| Node {
                position: *position,
                edges: Vec::new(),
            })
            .collect();
        for (index, neighbours) in adjacency.iter().enumerate() {
            for &neighbour in neighbours {
                let Some(target) = positions.get(neighbour as usize) else {
                    return Err(invalid(format!(
                        "road graph node {index} names missing neighbour {neighbour}"
                    )));
                };
                let length = distance(positions[index], *target);
                if !length.is_finite() {
                    return Err(invalid(format!(
                        "road graph edge {index}-{neighbour} has a non-finite length"
                    )));
                }
                nodes[index].edges.push((neighbour, length));
            }
        }
        for (index, node) in nodes.iter().enumerate() {
            for &(neighbour, _) in &node.edges {
                if !nodes[neighbour as usize]
                    .edges
                    .iter()
                    .any(|&(back, _)| back as usize == index)
                {
                    return Err(invalid(format!(
                        "road graph edge {index}-{neighbour} is one-way"
                    )));
                }
            }
        }
        Ok(Self {
            zone: file.zone,
            snap_radius_m: file.snap_radius_m,
            max_route_m: file.max_route_m,
            nodes,
        })
    }

    pub fn zone(&self) -> u32 {
        self.zone
    }

    /// Include the approach and exit in the distance limit, but return only the road.
    pub fn route(&self, from: [f32; 3], to: [f32; 3]) -> Option<Vec<[f32; 3]>> {
        let start = self.nearest(from)?;
        let goal = self.nearest(to)?;
        let budget = self.max_route_m - start.approach - goal.approach;
        if start.edge == goal.edge {
            return (distance(start.point, goal.point) <= budget)
                .then(|| vec![start.point, goal.point]);
        }
        self.astar(start, goal, budget)
    }

    fn nearest(&self, point: [f32; 3]) -> Option<Snap> {
        let mut best = None;
        let mut limit = self.snap_radius_m;
        for (i, node) in self.nodes.iter().enumerate() {
            let a = node.position;
            let mut consider = |j, p| {
                let d = distance(p, point);
                if d < limit || (best.is_none() && d == limit) {
                    limit = d;
                    best = Some(Snap {
                        edge: [i as u32, j],
                        point: p,
                        approach: d,
                    });
                }
            };
            if node.edges.is_empty() {
                consider(i as u32, a);
            }
            for &(j, length) in &node.edges {
                if j < i as u32 {
                    continue;
                }
                let b = self.nodes[j as usize].position;
                let dot: f32 = (0..3).map(|k| (point[k] - a[k]) * (b[k] - a[k])).sum();
                let t = if length > 0.0 {
                    (dot / (length * length)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                consider(j, std::array::from_fn(|k| a[k] + t * (b[k] - a[k])));
            }
        }
        best
    }

    // A projection connects to both ends of its edge. The straight-line heuristic
    // is exact on the goal edge, so the first endpoint popped is the best exit.
    fn astar(&self, start: Snap, goal: Snap, budget: f32) -> Option<Vec<[f32; 3]>> {
        let position = |id: u32| self.nodes[id as usize].position;
        let mut cost = vec![f32::INFINITY; self.nodes.len()];
        let mut came_from = vec![u32::MAX; self.nodes.len()];
        let mut closed = vec![false; self.nodes.len()];
        let mut queue = BinaryHeap::new();
        for node in start.edge {
            let initial = distance(start.point, position(node));
            cost[node as usize] = initial;
            queue.push(Queue {
                estimate: initial + distance(position(node), goal.point),
                node,
            });
        }
        while let Some(entry) = queue.pop() {
            if entry.estimate > budget {
                return None;
            }
            let mut node = entry.node;
            if goal.edge.contains(&node) {
                let mut path = vec![goal.point];
                while node != u32::MAX {
                    path.push(position(node));
                    node = came_from[node as usize];
                }
                path.push(start.point);
                path.reverse();
                path.dedup_by(|a, b| distance(*a, *b) < 0.001);
                return Some(path);
            }
            if std::mem::replace(&mut closed[node as usize], true) {
                continue;
            }
            for &(next, length) in &self.nodes[node as usize].edges {
                let candidate = cost[node as usize] + length;
                if candidate < cost[next as usize] {
                    cost[next as usize] = candidate;
                    came_from[next as usize] = node;
                    queue.push(Queue {
                        estimate: candidate + distance(position(next), goal.point),
                        node: next,
                    });
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(nodes: Vec<(u32, f32, f32, f32, Vec<u32>)>) -> ContentFile {
        ContentFile {
            schema_version: 1,
            _source: None,
            zone: 0,
            snap_radius_m: 40.0,
            max_route_m: 600.0,
            nodes,
        }
    }

    #[test]
    fn non_finite_positions_and_lengths_are_refused() {
        // JSON cannot carry NaN or infinity, so this rule is tested on the parsed form.
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(
                RoadGraph::from_content(content(vec![
                    (0, bad, 0.0, 0.0, vec![1]),
                    (1, 0.0, 0.0, 0.0, vec![0]),
                ]))
                .is_err(),
                "{bad}"
            );
        }
        // Finite positions whose recomputed edge length overflows.
        assert!(
            RoadGraph::from_content(content(vec![
                (0, 1e38, 0.0, 0.0, vec![1]),
                (1, -1e38, 0.0, 0.0, vec![0]),
            ]))
            .is_err()
        );
    }
}
