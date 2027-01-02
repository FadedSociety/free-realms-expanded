//! Local collision repair for sampled 98/2 routes. Never search the whole zone.
use super::MAX_POINTS;
use crate::terrain::Terrain;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashSet},
};

type Point = [f32; 4];

// (R) Wider than the client's 0.75 m waypoint pruning. All repairs for one
// candidate share a budget of bucket queries, not a fresh budget per wall.
const CELL: f32 = 1.25;
const MAX_PROBES: usize = 2048;
const MAX_RUN: f32 = 48.0;

struct Walk<'a> {
    terrain: &'a Terrain,
    zone: u32,
    probes: usize,
}

fn distance(a: Point, b: Point) -> f32 {
    ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt()
}

fn steep(a: Point, b: Point) -> bool {
    (b[1] - a[1]).abs() > 0.6 + 0.75 * distance(a, b)
}

impl Walk<'_> {
    // Follow the current layer. A deck overhead isn't a step, and the bed
    // several metres below a bridge isn't a way around a railing.
    fn floor(&mut self, x: f32, y: f32, z: f32) -> Option<f32> {
        self.probes = self.probes.checked_sub(1)?;
        let ground = self
            .terrain
            .height_at(self.zone, x, z)
            .filter(|h| (*h - y).abs() <= CELL);
        let top = self
            .terrain
            .obstacles()
            .dry_surface_below(self.zone, x, z, y + 0.5, CELL + 0.5);
        ground.into_iter().chain(top).reduce(f32::max)
    }

    fn clear(&mut self, a: Point, b: Point) -> bool {
        let run = distance(a, b);
        if run > 12.0 || steep(a, b) {
            return false;
        }
        let dx = b[0] - a[0];
        let dz = b[2] - a[2];
        // Sweep the centre and shoulders: a clear ray alone can graze a
        // corner closely enough for the walker to get stuck on it.
        for side in [0.0, 0.3, -0.3] {
            if self.probes == 0 {
                return false;
            }
            self.probes -= 1;
            let scale = side / run.max(0.001);
            let offset = |p: Point| [p[0] - dz * scale, p[1], p[2] + dx * scale];
            if self
                .terrain
                .obstacles()
                .segment_blocked(self.zone, offset(a), offset(b), 0.5, 1.8)
            {
                return false;
            }
        }
        // Also check support between nodes, including chords made by smoothing.
        let steps = (run / CELL).ceil() as usize;
        (1..steps).all(|i| {
            let t = i as f32 / steps as f32;
            let y = a[1] + (b[1] - a[1]) * t;
            self.floor(a[0] + dx * t, y, a[2] + dz * t)
                .is_some_and(|h| (h - y).abs() <= 0.75)
        })
    }

    fn around(&mut self, start: Point, goal: Point, final_leg: bool, out: &mut Vec<Point>) -> bool {
        // Only an objective embedded in collision permits a stand-off. A
        // reachable point on the wrong side of a nearby wall isn't arrival.
        let embedded = final_leg
            && self.probes >= 2
            && [(0.005, 0.0), (0.0, 0.005)].into_iter().any(|(dx, dz)| {
                self.probes -= 1;
                let [x, y, z, _] = goal;
                self.terrain.obstacles().segment_blocked(
                    self.zone,
                    [x - dx, y, z - dz],
                    [x + dx, y, z + dz],
                    0.5,
                    1.8,
                )
            });
        // Bounded best-first search. Keep the first safe entrance to each
        // cell. Heap ties use insertion order, never hash iteration order.
        let mut nodes = vec![(start, (0, 0), 0.0, 0usize)];
        let mut seen = HashSet::from([(0, 0)]);
        let mut open = BinaryHeap::from([Reverse((0u32, 0usize))]);
        while let Some(Reverse((_, id))) = open.pop() {
            let (at, (col, row), cost, parent) = nodes[id];
            let d = distance(at, goal);
            let exact = (0.8..=3.0).contains(&d) && self.clear(at, goal);
            if exact || (embedded && id != 0 && d * d + (at[1] - goal[1]).powi(2) <= 4.0) {
                // Backtrack, keeping turns unless the longer edge is also safe.
                let mark = out.len();
                let (mut end, mut cursor) = if exact { (goal, id) } else { (at, parent) };
                out.push(end);
                while cursor != 0 {
                    let (p, _, _, prev) = nodes[cursor];
                    let from = nodes[prev].0;
                    if !(0.8..=5.0).contains(&distance(from, end)) || !self.clear(from, end) {
                        if out.len() == MAX_POINTS {
                            return false;
                        }
                        out.push(p);
                        end = p;
                    }
                    cursor = prev;
                }
                out[mark..].reverse();
                return true;
            }
            if self.probes == 0 {
                return false;
            }
            for dx in -1..=1 {
                for dz in -1..=1 {
                    let cell = (col + dx, row + dz);
                    if seen.contains(&cell) {
                        continue;
                    }
                    let travel = cost
                        + if dx == 0 || dz == 0 {
                            CELL
                        } else {
                            CELL * std::f32::consts::SQRT_2
                        };
                    if travel > MAX_RUN {
                        continue;
                    }
                    let x = start[0] + CELL * cell.0 as f32;
                    let z = start[2] + CELL * cell.1 as f32;
                    let Some(y) = self.floor(x, at[1], z) else {
                        continue;
                    };
                    let next = [x, y, z, 1.0];
                    if !self.clear(at, next) {
                        continue;
                    }
                    seen.insert(cell);
                    let score = travel + 1.5 * distance(next, goal);
                    open.push(Reverse(((score * 100.0) as u32, nodes.len())));
                    nodes.push((next, cell, travel, id));
                }
            }
        }
        false
    }
}

/// Keep clear routes allocation-free. On failure leave the candidate untouched;
/// the caller must try another route or send the client's failure reply.
pub(super) fn repair(terrain: &Terrain, zone: u32, points: &mut Vec<Point>) -> bool {
    if !(2..=MAX_POINTS).contains(&points.len()) {
        return false;
    }
    if !terrain.obstacles().has(zone) && points.windows(2).all(|p| !steep(p[0], p[1])) {
        return true;
    }
    let mut walk = Walk {
        terrain,
        zone,
        probes: MAX_PROBES,
    };
    let mut blocked = [false; MAX_POINTS];
    for (i, pair) in points.windows(2).enumerate() {
        blocked[i] = !walk.clear(pair[0], pair[1]);
    }
    let Some(mut i) = blocked.iter().position(|&hit| hit) else {
        return true;
    };
    let mut out = Vec::with_capacity(points.len());
    out.extend_from_slice(&points[..=i]);
    while i + 1 < points.len() {
        if out.len() == MAX_POINTS {
            return false;
        }
        if blocked[i] {
            // Look past both walls of a building, including clear-looking
            // samples inside it. Rejoin at an original node, never mid-edge.
            let last = (i + 8).min(points.len() - 1);
            let end = (i..last).rfind(|&j| blocked[j]).unwrap_or(i) + 1;
            if !walk.around(points[i], points[end], end + 1 == points.len(), &mut out) {
                return false;
            }
            i = end;
        } else {
            i += 1;
            out.push(points[i]);
        }
    }
    *points = out;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{obstacles::ZoneObstacles, terrain::HeightGrid};
    use std::fs;

    type Triangle = [[f32; 3]; 3];

    fn quad(a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]) -> [Triangle; 2] {
        [[a, b, c], [a, c, d]]
    }

    fn wall(x: f32, y: f32, lo: f32, hi: f32) -> [Triangle; 2] {
        quad([x, y, lo], [x, y, hi], [x, y + 3., hi], [x, y + 3., lo])
    }

    fn terrain(tag: &str, triangles: Vec<Triangle>) -> Terrain {
        let dir = std::env::temp_dir().join(format!("osfr-detour-{}-{tag}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut grid = HeightGrid::new([-32.; 2], [32.; 2], 2.).unwrap();
        for tri in quad(
            [-32., 0., -32.],
            [32., 0., -32.],
            [32., 0., 32.],
            [-32., 0., 32.],
        ) {
            grid.add_triangle(tri);
        }
        let mesh = ZoneObstacles::from_world_triangles(triangles, 8.).unwrap();
        fs::write(dir.join("zone_7.hgt"), grid.to_bytes()).unwrap();
        fs::write(dir.join("zone_7.obs"), mesh.to_bytes()).unwrap();
        let terrain = Terrain::load(&dir).unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(terrain.obstacles().has(7));
        terrain
    }

    fn assert_clear(t: &Terrain, path: &[Point]) {
        for pair in path.windows(2) {
            let xyz = |[x, y, z, _]: Point| [x, y, z];
            assert!(
                !t.obstacles()
                    .segment_blocked(7, xyz(pair[0]), xyz(pair[1]), 0.5, 1.8)
            );
            assert!(distance(pair[0], pair[1]) >= 0.75);
        }
    }

    #[test]
    fn bypasses_both_walls_and_samples_inside() {
        let mut mesh = wall(-5., 0., -3., 3.).to_vec();
        mesh.extend(wall(5., 0., -3., 3.));
        let t = terrain("walls", mesh);
        let original = [-8., -4., 0., 4., 8.].map(|x| [x, 0., 0., 1.]);
        let mut path = original.to_vec();
        assert!(repair(&t, 7, &mut path));
        assert_eq!(path.first(), original.first());
        assert_eq!(path.last(), original.last());
        assert_clear(&t, &path);
        assert!(path.iter().any(|p| p[2].abs() > 3.));
    }

    #[test]
    fn crosses_through_the_offset_gap() {
        let mut mesh = wall(0., 0., -50., 2.).to_vec();
        mesh.extend(wall(0., 0., 5., 50.));
        let t = terrain("gap", mesh);
        let mut path = vec![[-2.5, 0., 0., 1.], [2.5, 0., 0., 1.]];
        assert!(repair(&t, 7, &mut path));
        assert_clear(&t, &path);
        assert!(path.iter().any(|p| (2.0..5.0).contains(&p[2])));
        assert_eq!(path.last(), Some(&[2.5, 0., 0., 1.]));
    }

    #[test]
    fn dead_end_is_not_arrival_but_an_embedded_target_allows_standoff() {
        let t = terrain("sealed", wall(0., 0., -50., 50.).to_vec());
        let mut path = vec![[-4., 0., 0., 1.], [1., 0., 0., 1.]];
        assert!(!repair(&t, 7, &mut path));
        assert_eq!(path, [[-4., 0., 0., 1.], [1., 0., 0., 1.]]);
        path[1][0] = 0.;
        assert!(repair(&t, 7, &mut path));
        assert_clear(&t, &path);
        let end = *path.last().unwrap();
        assert!(end[0] < 0. && distance(end, [0.; 4]) <= 2.);
    }

    #[test]
    fn a_railing_detour_stays_on_the_dry_deck() {
        let mut mesh = wall(0., 6., -1., 1.).to_vec();
        mesh.extend(quad(
            [-6., 6., -4.],
            [6., 6., -4.],
            [6., 6., 4.],
            [-6., 6., 4.],
        ));
        let t = terrain("deck", mesh);
        let mut path = vec![[-2., 6., 0., 1.], [2., 6., 0., 1.]];
        assert!(repair(&t, 7, &mut path));
        assert_clear(&t, &path);
        assert!(
            path.iter()
                .all(|p| (p[1] - 6.).abs() < 0.01 && p[2].abs() <= 4.)
        );
        let under = [[-2., 0., 0., 1.], [2., 0., 0., 1.]];
        let mut path = under.to_vec();
        assert!(repair(&t, 7, &mut path));
        assert_eq!(path, under);
    }

    #[test]
    fn clear_short_replies_keep_the_requested_ends() {
        let t = terrain("near", wall(3., 0., -3., 3.).to_vec());
        for x in [0., 0.5] {
            let original = [[0., 0., 0., 1.], [x, 0., 0., 1.]];
            let mut path = original.to_vec();
            assert!(repair(&t, 7, &mut path));
            assert_eq!(path, original);
        }
    }

    #[test]
    fn never_truncates_a_detour_at_the_packet_limit() {
        let t = terrain("limit", wall(0., 0., -1., 1.).to_vec());
        let mut path: Vec<_> = (0..MAX_POINTS - 1)
            .rev()
            .map(|i| {
                let (row, col) = (i / 20, i % 20);
                let step = if row % 2 == 0 { col } else { 19 - col };
                [-2.5 - step as f32, 0., row as f32, 1.]
            })
            .collect();
        path.push([2.5, 0., 0., 1.]);
        let original = path.clone();
        assert!(!repair(&t, 7, &mut path));
        assert_eq!(path, original);
    }

    #[test]
    fn detours_around_a_height_only_spike() {
        let mut grid = HeightGrid::new([-8.; 2], [8.; 2], 1.).unwrap();
        for tri in quad([-8., 0., -8.], [8., 0., -8.], [8., 0., 8.], [-8., 0., 8.]) {
            grid.add_triangle(tri);
        }
        grid.add_triangle([[0., 6., 0.], [1., 0., 0.], [0., 0., 1.]]);
        let t = Terrain::from_grids([(7, grid)]);
        let mut path = vec![[-2.5, 0., 0., 1.], [0., 6., 0., 1.], [2.5, 0., 0., 1.]];
        assert!(repair(&t, 7, &mut path));
        assert!(path.iter().any(|p| p[2].abs() >= 1.));
        assert!(path.iter().all(|p| p[1] < 1.));
    }

    #[test]
    fn a_height_only_cliff_is_not_a_walk() {
        let mut grid = HeightGrid::new([-8.; 2], [8.; 2], 1.).unwrap();
        for (a, b, y) in [(-8., -1., 0.), (0., 8., 6.)] {
            for tri in quad([a, y, -8.], [b, y, -8.], [b, y, 8.], [a, y, 8.]) {
                grid.add_triangle(tri);
            }
        }
        let t = Terrain::from_grids([(7, grid)]);
        let mut path = vec![[-2., 0., 0., 1.], [2., 6., 0., 1.]];
        assert!(!repair(&t, 7, &mut path));
    }
}
