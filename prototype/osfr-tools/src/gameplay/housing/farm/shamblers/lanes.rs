//! Private Briarwood NPCs walk on the lot's 1 m planning grid, not the
//! overworld terrain bake. Planning Mode retires the whole challenge.
use super::{Farm, GAS, GROUND, Point, Weed};

// Include the gate lane with Reginald at (1404,755) and the barrel at (1403,751).
const WIDTH: usize = 1404 - 1360 + 1;
const DEPTH: usize = 774 - 728 + 1;
const CELLS: usize = WIDTH * DEPTH;
const UNSEEN: u16 = u16::MAX;

#[derive(Clone, Debug)]
pub(super) struct Lanes([u64; DEPTH]);

fn cell(p: Point) -> usize {
    let x = (p[0].round() as usize).saturating_sub(1360).min(WIDTH - 1);
    let z = (p[2].round() as usize).saturating_sub(728).min(DEPTH - 1);
    z * WIDTH + x
}

fn centre(i: usize) -> Point {
    [(1360 + i % WIDTH) as f32, GROUND, (728 + i / WIDTH) as f32]
}

impl Lanes {
    pub(super) fn open() -> Self {
        Self([0; DEPTH])
    }

    pub(super) fn new(field: &Farm) -> Self {
        let mut lanes = Self::open();
        for o in field.objects.values() {
            // Weeds can sprout during a chase. They and planted beds are passable.
            if o.kind == Weed || o.kind.bed() { continue; }
            let r = o.kind.radius();
            for z in o.z - r..=o.z + r {
                let x = o.x - r - 1360;
                lanes.0[(z - 728) as usize] |= ((1 << (2 * r + 1)) - 1) << x;
            }
        }
        // A fenced-in patch can be empty but not reachable from the gas.
        let mut parent = [UNSEEN; CELLS];
        lanes.search(cell(GAS), None, &mut parent);
        for (i, via) in parent.into_iter().enumerate() {
            if via == UNSEEN { lanes.0[i / WIDTH] |= 1 << (i % WIDTH); }
        }
        lanes
    }

    pub(super) fn blocked(&self, p: Point) -> bool {
        let i = cell(p);
        self.0[i / WIDTH] & (1 << (i % WIDTH)) != 0
    }

    // Four-way steps cannot cut a blocked corner. The queue is bounded by
    // the grid and each cell enters it at most once.
    fn search(&self, start: usize, goal: Option<usize>, parent: &mut [u16; CELLS]) {
        let mut queue = [0u16; CELLS];
        parent[start] = start as u16;
        queue[0] = start as u16;
        let (mut head, mut end) = (0, 1);
        while head < end {
            let at = queue[head] as usize;
            if Some(at) == goal { break; }
            head += 1;
            let mut add = |i: usize| {
                if parent[i] == UNSEEN && self.0[i / WIDTH] & (1 << (i % WIDTH)) == 0 {
                    parent[i] = at as u16;
                    queue[end] = i as u16;
                    end += 1;
                }
            };
            if at % WIDTH > 0 { add(at - 1); }
            if at % WIDTH + 1 < WIDTH { add(at + 1); }
            if at >= WIDTH { add(at - WIDTH); }
            if at + WIDTH < CELLS { add(at + WIDTH); }
        }
    }

    // Test each crossed row of half-metre-padded fixture footprints. Both
    // ends of the segment in a row delimit all columns the actor traverses.
    fn clear(&self, mut a: Point, mut b: Point) -> bool {
        if a[2] > b[2] { std::mem::swap(&mut a, &mut b); }
        let first = cell(a) / WIDTH;
        let last = cell(b) / WIDTH;
        let mut x = cell(a) % WIDTH;
        for row in first..=last {
            let next = if row == last {
                cell(b) % WIDTH
            } else {
                let t = (728.5 + row as f32 - a[2]) / (b[2] - a[2]);
                cell([a[0] + (b[0] - a[0]) * t, GROUND, 0.]) % WIDTH
            };
            let mask = ((1u64 << (x.abs_diff(next) + 1)) - 1) << x.min(next);
            if self.0[row] & mask != 0 { return false; }
            x = next;
        }
        true
    }

    pub(super) fn steer(&self, from: Point, to: Point) -> Point {
        if self.clear(from, to) { return to; }
        let start = cell(from);
        let mut next = cell(to);
        let mut parent = [UNSEEN; CELLS];
        self.search(start, Some(next), &mut parent);
        // The player may be on top of equipment. Approach its near edge.
        if parent[next] == UNSEEN {
            next = (0..CELLS).filter(|&i| parent[i] != UNSEEN)
                .min_by_key(|&i| {
                    let dx = (i % WIDTH).abs_diff(next % WIDTH);
                    let dz = (i / WIDTH).abs_diff(next / WIDTH);
                    dx * dx + dz * dz
                }).unwrap_or(start);
        }
        while next != start && !self.clear(from, centre(next)) {
            next = parent[next] as usize;
        }
        centre(next)
    }
}
