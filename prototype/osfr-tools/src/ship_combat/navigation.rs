//! The gateway's own per-zone GCNK heights and placed-object meshes. A missing bake is
//! not evidence of land. Never substitute another arena's coastline or a dock's spawn Y.
use super::{Arena, Content, Whirlpool, battle, distance};
use crate::{obstacles::Obstacles, terrain::{HeightGrid, Terrain}};
use std::{cmp::Reverse, collections::{BinaryHeap, HashMap}};

#[derive(Clone, Copy, Default)]
pub(crate) struct Chart<'a> {
    pub(super) grid: Option<&'a HeightGrid>,
    pub(super) objects: Option<(&'a Obstacles, u32)>,
    pub(super) water: f32,
    pub(super) half_width: f32,
    /// None of the shortcuts goes back to a dock. Avoid all their entrances on a return leg.
    pub(super) avoid: &'a [Whirlpool],
}

/// Split the leg at grid lines. A fixed sampling interval can miss a narrow crest on
/// the plotted leg, then find it on every shorter sailing tick, even after replanning.
fn crosses_land(grid: &HeightGrid, a: [f32; 3], b: [f32; 3], water: f32) -> bool {
    let dx = b[0] - a[0];
    let dz = b[2] - a[2];
    let crossings = |start: f32, origin: f32, delta: f32| {
        if delta == 0.0 {
            return (f32::INFINITY, f32::INFINITY);
        }
        let cell = (start - origin) / grid.cell;
        let first = if delta > 0.0 { cell.floor() + 1.0 - cell } else { cell - cell.ceil() + 1.0 };
        let stride = grid.cell / delta.abs();
        (first * stride, stride)
    };
    let (mut tx, sx) = crossings(a[0], grid.min_x, dx);
    let (mut tz, sz) = crossings(a[2], grid.min_z, dz);
    let height = |t: f32| grid.height_at(a[0] + dx * t, a[2] + dz * t);
    let mut start = 0.0;
    let mut left = height(start);
    for _ in 0..4096 {
        let end = tx.min(tz).min(1.0);
        let right = height(end);
        if right.is_some_and(|h| h >= water) {
            return true;
        }
        // Within one cell bilinear height along a diagonal is quadratic. The
        // maximum can lie between two submerged edges, not at either crossing.
        if dx != 0.0 && dz != 0.0 {
            let mid = height((start + end) * 0.5);
            if mid.is_some_and(|h| h >= water) {
                return true;
            }
            if let (Some(l), Some(m), Some(r)) = (left, mid, right) {
                let bend = 4.0 * (m - (l + r) * 0.5);
                let rise = r - l;
                if rise.abs() < bend {
                    let peak = (start + end + (end - start) * (rise / bend)) * 0.5;
                    if height(peak).is_some_and(|h| h >= water) {
                        return true;
                    }
                }
            }
        }
        if end == 1.0 {
            return false;
        }
        if tx == end {
            tx += sx;
        }
        if tz == end {
            tz += sz;
        }
        start = end;
        left = right;
    }
    true
}

impl<'a> Chart<'a> {
    pub(crate) fn new(terrain: Option<&'a Terrain>, place: &Arena, content: &Content) -> Self {
        let zone = place.zone_id;
        Self {
            grid: terrain.and_then(|t| t.grid(zone)),
            objects: terrain.map(Terrain::obstacles).filter(|o| o.has(zone)).map(|o| (o, zone)),
            water: content.zone_config["WaterLevel"] as f32,
            half_width: content.ship.physics["Width"] as f32 * 0.5,
            avoid: &[],
        }
    }

    /// Check the keel and both sides for the whole leg, not just its destination.
    /// Captains plot and steer with the same clearance as human helms.
    pub(super) fn clear(self, a: [f32; 3], b: [f32; 3], height: f32) -> bool {
        if self.avoid.iter().any(|pool| battle::contact(a, b, pool.vortex, pool.radius).is_some()) {
            return false;
        }
        if self.grid.is_none() && self.objects.is_none() {
            return true;
        }
        let dx = b[0] - a[0];
        let dz = b[2] - a[2];
        let length = dx.hypot(dz);
        if length == 0.0 {
            return true;
        }
        if !self.line_clear(a, b, height) {
            return false;
        }
        let scale = self.half_width / length;
        [scale, -scale].into_iter().all(|offset| {
            let side = |[x, y, z]: [f32; 3]| [x - dz * offset, y, z + dx * offset];
            self.line_clear(side(a), side(b), height)
        })
    }

    fn line_clear(self, mut a: [f32; 3], mut b: [f32; 3], height: f32) -> bool {
        if self.grid.is_some_and(|grid| crosses_land(grid, a, b, self.water)) {
            return false;
        }
        // The placed-object mesh can include the horizontal water plane itself.
        a[1] = self.water.next_up();
        b[1] = a[1];
        !self.objects.is_some_and(|(objects, zone)| {
            height > 0.1 && objects.segment_blocked(zone, a, b, 0.0, height)
        })
    }

    /// A bounded search only when changing destination and blocked on the direct course.
    /// Keep the bends in reverse order so a captain can pop each one on arrival.
    pub(super) fn plot(
        self,
        from: [f32; 3],
        to: [f32; 3],
        step: f32,
        height: f32,
        course: &mut Vec<[f32; 3]>,
    ) {
        course.clear();
        if self.clear(from, to, height) {
            course.push(to);
            return;
        }
        let point = |(x, z): (i32, i32)| [from[0] + x as f32 * step, from[1], from[2] + z as f32 * step];
        let start = (0, 0);
        let mut via = HashMap::from([(start, (0_u32, start))]);
        let mut queue = BinaryHeap::from([Reverse((0, 0, start))]);
        while let Some(Reverse((_, cost, cell))) = queue.pop() {
            if via.len() > 4096 {
                break;
            }
            if cost != via[&cell].0 {
                continue;
            }
            let at = point(cell);
            if distance(at, to) <= step && self.clear(at, to, height) {
                let mut next = to;
                let mut node = cell;
                while node != start {
                    let prev = via[&node].1;
                    if !self.clear(point(prev), next, height) {
                        course.push(next);
                        next = point(node);
                    }
                    node = prev;
                }
                course.push(next);
                return;
            }
            for dx in -1..=1 {
                for dz in -1..=1 {
                    let adj = (cell.0 + dx, cell.1 + dz);
                    let travel = cost + if dx == 0 || dz == 0 { 10 } else { 14 };
                    if via.get(&adj).is_some_and(|&(best, _)| best <= travel)
                        || !self.clear(at, point(adj), height)
                    {
                        continue;
                    }
                    via.insert(adj, (travel, cell));
                    let remaining = (distance(point(adj), to) / step * 10.0) as u32;
                    queue.push(Reverse((travel.saturating_add(remaining), travel, adj)));
                }
            }
        }
    }
}
