//! Seeded challenge layouts on the local height grid. The original implementation
//! adapted the Sanctuary fork's ChallengeLayout.cs (BubbaJoeX, AGPL-3.0; see NOTICE).
//! Races now visit a ring of reachable cells and finish near the course origin.

use super::Tuning;
use std::collections::{HashMap, VecDeque};

/// How many cells the walk goes out each way, whatever the content asks.
const MAX_WALK_CELLS: i32 = 256;

/// SplitMix64: a layout only needs spread, not secrecy, and a seed keeps a run reproducible.
#[derive(Clone, Debug)]
pub(super) struct Rng(u64);

impl Rng {
    pub(super) fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub(super) fn shuffle(&mut self, points: &mut [[f32; 3]]) {
        for i in (1..points.len()).rev() {
            points.swap(i, (self.unit() * (i + 1) as f32) as usize);
        }
    }

    /// A float in `[0, 1)`.
    pub(super) fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// The ground under a spot: `None` is a hole in a zone that has a height grid, so no point is
/// planted there.
pub(super) type Ground<'a> = &'a dyn Fn(f32, f32) -> Option<f32>;
/// Whether a placed prop stands between two points on the ground.
pub(super) type Blocked<'a> = &'a dyn Fn([f32; 3], [f32; 3]) -> bool;
/// The floor of a placed prop (a deck, a cave's floor) at (x, z) within a step of height `from`.
pub(super) type PropFloor<'a> = &'a dyn Fn(f32, f32, f32) -> Option<f32>;

/// Everything a point sampler needs besides the spot.
pub(super) struct Field<'a> {
    pub(super) center: [f32; 3],
    pub(super) ground: Ground<'a>,
    /// The zone has no height grid: every spot stands at the giver's height.
    pub(super) flat: bool,
    pub(super) tuning: &'a Tuning,
    /// The cells a player can walk to from the giver, with the floor height there. Empty on a
    /// flat zone, or where the walk could not leave the giver.
    walkable: HashMap<(i32, i32), f32>,
    blocked: Blocked<'a>,
    prop_floor: PropFloor<'a>,
}

impl<'a> Field<'a> {
    /// `radius` is the widest ring any spot may be asked of.
    pub(super) fn new(
        center: [f32; 3],
        ground: Ground<'a>,
        blocked: Blocked<'a>,
        prop_floor: PropFloor<'a>,
        flat: bool,
        tuning: &'a Tuning,
        radius: f32,
    ) -> Self {
        // A giver with no floor near it (the grid here is the hillside over its cave, and no
        // mesh has the cave's floor) has nothing to walk on.
        let flat = flat
            || floor_at(ground, prop_floor, center[0], center[2], center[1])
                .is_none_or(|height| (height - center[1]).abs() > tuning.max_rise);
        let mut walkable = if flat {
            HashMap::new()
        } else {
            walk_out(center, ground, blocked, prop_floor, tuning, radius * 1.25)
        };
        // Boxed in by props or a rough patch: a game with odd spots beats one that cannot start.
        let least = tuning.min_center_distance / tuning.walk_cell;
        if !(walkable.keys()).any(|(col, row)| (*col as f32).hypot(*row as f32) >= least) {
            walkable.clear();
        }
        Self {
            center,
            ground,
            flat,
            tuning,
            walkable,
            blocked,
            prop_floor,
        }
    }

    /// A random walkable-looking point within `radius` of `spot`. A spot whose ground is a hole or
    /// differs from the giver's by more than `max_rise` (a cliff, a valley) is refused.
    fn sample(&self, spot: [f32; 2], radius: f32, rng: &mut Rng) -> Option<[f32; 3]> {
        let angle = rng.unit() * std::f32::consts::TAU;
        let distance = radius * rng.unit().sqrt();
        let (x, z) = (
            spot[0] + angle.sin() * distance,
            spot[1] + angle.cos() * distance,
        );
        self.point(x, z)
    }

    /// Recheck authored sites against the same floors and obstacles as random sites.
    pub(super) fn point(&self, x: f32, z: f32) -> Option<[f32; 3]> {
        let y = if self.flat {
            self.center[1]
        } else {
            let walked = self.walkable.get(&cell_of(self.center, self.tuning, x, z));
            if walked.is_none() && !self.walkable.is_empty() {
                return None;
            }
            let from = walked.copied().unwrap_or(self.center[1]);
            let height = floor_at(self.ground, self.prop_floor, x, z, from)?;
            // The exact spot can fall off a ledge even inside a reachable grid cell.
            if (height - self.center[1]).abs() > self.tuning.max_rise
                || (walked.is_some() && (height - from).abs() > self.tuning.walk_step)
                || self.inside_a_prop([x, height, z])
            {
                return None;
            }
            height
        };
        Some([x, y, z])
    }

    #[cfg(test)]
    pub(super) fn walkable_is_filtering(&self) -> bool {
        !self.walkable.is_empty()
    }

    /// Whether a prop (a tree's trunk, a wall) stands right at `spot`.
    fn inside_a_prop(&self, spot: [f32; 3]) -> bool {
        const REACH: f32 = 1.5;
        [(REACH, 0.0), (-REACH, 0.0), (0.0, REACH), (0.0, -REACH)]
            .iter()
            .any(|(dx, dz)| (self.blocked)(spot, [spot[0] + dx, spot[1], spot[2] + dz]))
    }
}

/// What a player walking at height `from` stands on at (x, z): a prop's floor within a step, or
/// the height grid.
fn floor_at(ground: Ground, prop_floor: PropFloor, x: f32, z: f32, from: f32) -> Option<f32> {
    prop_floor(x, z, from).or_else(|| ground(x, z))
}

fn cell_of(center: [f32; 3], tuning: &Tuning, x: f32, z: f32) -> (i32, i32) {
    (
        ((x - center[0]) / tuning.walk_cell).round() as i32,
        ((z - center[2]) / tuning.walk_cell).round() as i32,
    )
}

/// Flood out from the giver over the height grid, one cell at a time, stopping at any step too
/// steep to walk (a rock's side, a wall). Height alone would plant things on top of rocks.
// ponytail: the grid has no navmesh or jump; a climb reachable only by jumping counts as blocked.
fn walk_out(
    center: [f32; 3],
    ground: Ground,
    blocked: Blocked,
    prop_floor: PropFloor,
    tuning: &Tuning,
    radius: f32,
) -> HashMap<(i32, i32), f32> {
    let limit = ((radius / tuning.walk_cell).ceil() as i32).min(MAX_WALK_CELLS);
    let start: (i32, i32) = (0, 0);
    let first = floor_at(ground, prop_floor, center[0], center[2], center[1]).unwrap_or(center[1]);
    let mut seen = HashMap::from([(start, first)]);
    let mut queue = VecDeque::from([(start, first)]);
    while let Some(((col, row), height)) = queue.pop_front() {
        for (dc, dr) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let next = (col + dc, row + dr);
            if next.0.abs() > limit || next.1.abs() > limit || seen.contains_key(&next) {
                continue;
            }
            let (x, z) = (
                center[0] + next.0 as f32 * tuning.walk_cell,
                center[2] + next.1 as f32 * tuning.walk_cell,
            );
            let here_at = [
                center[0] + col as f32 * tuning.walk_cell,
                height,
                center[2] + row as f32 * tuning.walk_cell,
            ];
            if let Some(there) = floor_at(ground, prop_floor, x, z, height)
                && (there - height).abs() <= tuning.walk_step
                && !blocked(here_at, [x, there, z])
            {
                seen.insert(next, there);
                queue.push_back((next, there));
            }
        }
    }
    seen
}

pub(super) fn flat_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

pub(super) fn scatter(field: &Field, radius: f32, count: u32, rng: &mut Rng) -> Vec<[f32; 3]> {
    let mut points = Vec::with_capacity(count as usize);
    fill(field, radius, count, rng, &mut points, None);
    points
}

/// Keep clearance from any reserved points while spending a shared search budget.
fn fill(
    field: &Field,
    radius: f32,
    count: u32,
    rng: &mut Rng,
    points: &mut Vec<[f32; 3]>,
    previous: Option<[f32; 3]>,
) {
    let [x, _, z] = field.center;
    let t = field.tuning;
    let mut candidates = (0..count.saturating_mul(t.attempts_per_point))
        .filter_map(|_| field.sample([x, z], radius, rng))
        .filter(|p| flat_distance(*p, field.center) >= t.min_center_distance);
    while points.len() < count as usize {
        let Some(next) = candidates.find(|p| {
            previous.is_none_or(|q| flat_distance(*p, q) >= t.min_spacing)
                && points.iter().all(|&q| flat_distance(*p, q) >= t.min_spacing)
        }) else {
            break;
        };
        points.push(next);
    }
}

/// (R) Reserve a reachable finish first. Pick the other flags from a single
/// terrain-aware scatter and sweep around the giver starting at the finish bearing.
pub(super) fn race_loop(
    field: &Field,
    radius: f32,
    count: u32,
    rng: &mut Rng,
    previous: Option<[f32; 3]>,
) -> Vec<[f32; 3]> {
    let [x, _, z] = field.center;
    let t = field.tuning;
    let finish_radius = (t.min_center_distance + t.flag_range).min(radius);
    let Some(finish) = (0..t.attempts_per_point)
        .filter_map(|_| field.sample([x, z], finish_radius, rng))
        .find(|p| flat_distance(*p, field.center) >= t.min_center_distance)
    else {
        return Vec::new();
    };
    let mut flags = Vec::with_capacity(count as usize);
    flags.push(finish);
    fill(field, radius, count, rng, &mut flags, previous);
    let bearing = |p: [f32; 3]| (p[2] - z).atan2(p[0] - x);
    let start = bearing(finish);
    let angle = |p| (bearing(p) - start).rem_euclid(std::f32::consts::TAU);
    flags[1..].sort_unstable_by(|&a, &b| angle(a).total_cmp(&angle(b)));
    flags.rotate_left(1);
    flags
}

/// Closest eligible waypoint in the horizontal plane.
pub(super) fn nearest(
    from: [f32; 3],
    points: &[[f32; 3]],
    open: impl Fn(usize) -> bool,
) -> Option<usize> {
    (0..points.len())
        .filter(|i| open(*i))
        .min_by(|a, b| flat_distance(from, points[*a]).total_cmp(&flat_distance(from, points[*b])))
}
