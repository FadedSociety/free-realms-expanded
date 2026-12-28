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
    /// None of the shortcuts goes back to a dock. Avoid all their entrances on a return leg.
    pub(super) avoid: &'a [Whirlpool],
}

impl<'a> Chart<'a> {
    pub(crate) fn new(terrain: Option<&'a Terrain>, place: &Arena, content: &Content) -> Self {
        let zone = place.zone_id;
        Self {
            grid: terrain.and_then(|t| t.grid(zone)),
            objects: terrain.map(Terrain::obstacles).filter(|o| o.has(zone)).map(|o| (o, zone)),
            water: content.zone_config["WaterLevel"] as f32,
            avoid: &[],
        }
    }

    /// Check the hull's centre line, from the waterline to the top of its physics body.
    /// Use the same test for route edges and actual turns: a turn can cut a corner.
    pub(super) fn clear(self, mut a: [f32; 3], mut b: [f32; 3], height: f32) -> bool {
        if self.avoid.iter().any(|pool| battle::contact(a, b, pool.vortex, pool.radius).is_some()) {
            return false;
        }
        if let Some(grid) = self.grid {
            let steps = (distance(a, b) / (grid.cell * 0.5)).ceil().clamp(1.0, 4096.0) as u32;
            for i in 1..=steps {
                let t = i as f32 / steps as f32;
                let x = a[0] + (b[0] - a[0]) * t;
                let z = a[2] + (b[2] - a[2]) * t;
                if grid.height_at(x, z).is_some_and(|y| y >= self.water) {
                    return false;
                }
            }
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
