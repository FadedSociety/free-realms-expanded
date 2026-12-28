//! Snowhill's instanced rink, in `sh_snowball_battle_4_0` coordinates (Y up).

use super::{Special, Team, ZONE};
use crate::zone_transition::ZoneTransition;

// (R) Projected from the fort bases in H_KE9TDWTU4 0,96,104,122s and
// 6mlYpIzNXhM 0,2,158,174s. Red's labels aren't visible: mirror Blue's
// left/right assignment. Heights here and below are from the chunk triangles.
pub const PILES: [(Special, [f32; 3]); 4] = [
    (Special::Power, [112.0, 21.999, 379.0]),
    (Special::Freezing, [93.0, 22.142, 379.0]),
    (Special::Power, [97.0, 21.882, 416.0]),
    (Special::Freezing, [118.0, 22.133, 414.0]),
];

// (R) Midfield door (6mlYpIzNXhM 198s); referees beyond the low-X rail
// (22s, H_KE9TDWTU4 136s), each nearer their own end.
pub const EXIT: [f32; 3] = [105.3, 21.899, 396.3];
pub const REFS: [[f32; 3]; 2] = [[82.0, 22.66, 396.0], [83.0, 22.746, 401.0]];

/// (R) Staggered starts behind the three blue flags (H_KE9TDWTU4 0s),
/// mirrored at the other end of the ice.
pub fn spawn(team: Team, seat: usize) -> [f32; 3] {
    match (team, seat) {
        (Team::Blue, 0) => [102.0, 22.034, 373.0],
        (Team::Blue, _) => [103.5, 21.954, 370.5],
        (Team::Red, 0) => [108.0, 21.867, 421.0],
        (Team::Red, _) => [106.5, 21.935, 423.5],
    }
}

pub fn scene(team: Team, seat: usize) -> ZoneTransition {
    let [x, y, z] = spawn(team, seat);
    let [tx, _, tz] = spawn(team.other(), seat);
    let distance = (tx - x).hypot(tz - z);
    // (R) Instance envelope as for the fishing holes. Op31 takes XYZ facing, W=0.
    ZoneTransition {
        envelope_flag: 1,
        scene: "sh_snowball_battle".into(),
        type_id: 2,
        position: [x, y, z, 1.0],
        rotation: [(tx - x) / distance, 0.0, (tz - z) / distance, 0.0],
        unknown: 1,
        id: ZONE as i32,
        geometry_id: 214,
        override_update_radius: true,
        ..ZoneTransition::default()
    }
}

// sh_snowball_battle.gzne, invisible wall 1, bottom posts in order.
// Close the 22 cm gap between the last post and the first.
const FENCE: [[f32; 2]; 12] = [
    [129.792, 424.324],
    [127.428, 403.896],
    [125.632, 386.343],
    [122.059, 367.265],
    [104.546, 368.555],
    [82.413, 369.966],
    [85.427, 398.871],
    [87.527, 413.885],
    [89.716, 426.320],
    [107.127, 426.466],
    [130.011, 424.286],
    [129.792, 424.324],
];

// Chunk surface samples every 6 m east and 8 m along the field, from
// (84,370). Interpolate landings rather than carrying a jump Y into a push.
fn ground(x: f32, z: f32) -> f32 {
    const ICE: [[f32; 9]; 8] = [
        [22.46, 22.31, 22.23, 22.05, 21.97, 22.00, 22.11, 22.31, 23.23],
        [22.26, 22.20, 22.12, 22.00, 21.97, 22.00, 22.01, 22.36, 23.62],
        [22.25, 21.85, 21.97, 21.99, 21.99, 21.99, 22.07, 22.42, 23.25],
        [22.38, 21.97, 21.86, 21.93, 21.93, 22.04, 22.28, 22.42, 22.64],
        [22.61, 21.91, 21.87, 21.85, 21.84, 21.96, 22.35, 22.50, 22.59],
        [22.89, 22.07, 21.86, 21.82, 21.80, 21.93, 22.29, 22.46, 22.67],
        [23.35, 22.24, 21.95, 21.85, 21.82, 21.87, 22.22, 22.34, 22.66],
        [25.16, 23.19, 22.39, 22.08, 21.99, 22.05, 22.25, 22.48, 23.00],
    ];
    let u = ((x - 84.0) / 6.0).clamp(0.0, 8.0);
    let v = ((z - 370.0) / 8.0).clamp(0.0, 7.0);
    let i = (u as usize).min(7);
    let j = (v as usize).min(6);
    let row = |r: &[f32; 9]| r[i] + (r[i + 1] - r[i]) * (u - i as f32);
    let start = row(&ICE[j]);
    start + (row(&ICE[j + 1]) - start) * (v - j as f32)
}

fn inside([x, y]: [f32; 2], polygon: &[[f32; 2]]) -> bool {
    let mut odd = false;
    for edge in polygon.windows(2) {
        let [ax, ay] = edge[0];
        let [bx, by] = edge[1];
        if (ay > y) != (by > y) && x < ax + (bx - ax) * (y - ay) / (by - ay) {
            odd = !odd;
        }
    }
    odd
}

/// Allow jumps and knock-ups, but not poses below the ice or over the fence.
pub fn contains([x, y, z]: [f32; 3]) -> bool {
    x.is_finite()
        && z.is_finite()
        && inside([x, z], &FENCE)
        && (-0.6..=4.0).contains(&(y - ground(x, z)))
}

// First crossing as a fraction of the segment, including either endpoint.
fn crossing([x, y]: [f32; 2], [tx, ty]: [f32; 2], polygon: &[[f32; 2]]) -> Option<f32> {
    let (dx, dy) = (tx - x, ty - y);
    let mut first = None;
    for edge in polygon.windows(2) {
        let [ax, ay] = edge[0];
        let (ex, ey) = (edge[1][0] - ax, edge[1][1] - ay);
        let det = dx * ey - dy * ex;
        if det == 0.0 {
            continue;
        }
        let t = ((ax - x) * ey - (ay - y) * ex) / det;
        let u = ((ax - x) * dy - (ay - y) * dx) / det;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            first = Some(t.min(first.unwrap_or(1.0)));
        }
    }
    first
}

struct Fort {
    origin: [f32; 3],
    inverse: [[f32; 3]; 3],
}

impl Fort {
    const fn upright(origin: [f32; 3], sin: f32, cos: f32) -> Self {
        Self { origin, inverse: [[cos, 0.0, -sin], [0.0, 1.0, 0.0], [sin, 0.0, cos]] }
    }

    fn local(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let [ox, oy, oz] = self.origin;
        self.inverse.map(|[a, b, c]| a * (x - ox) + b * (y - oy) + c * (z - oz))
    }
}

// Precomputed inverse rotations from the six snowfort chunk placements.
// The last two have pitch and roll in addition to their yaw.
const FORTS: [Fort; 6] = [
    Fort::upright([95.3946, 22.0155, 384.6571], 0.422618, 0.906308),
    Fort::upright([104.0288, 21.9864, 387.7202], 0.156435, 0.987688),
    Fort::upright([111.3802, 21.9972, 382.8602], 0.258820, -0.965925),
    Fort::upright([98.9630, 21.8201, 411.0096], 0.292372, -0.956305),
    Fort {
        origin: [105.9486, 21.8095, 405.1316],
        inverse: [
            [0.992696, -0.003356, -0.120596],
            [0.005719, 0.999798, 0.019250],
            [0.120507, -0.019799, 0.992515],
        ],
    },
    Fort {
        origin: [114.8732, 22.0349, 407.7889],
        inverse: [
            [-0.819154, -0.037538, 0.572344],
            [-0.014604, 0.998898, 0.044612],
            [-0.573388, 0.028186, -0.818799],
        ],
    },
];

// Both snowfort collision shapes extrude the same notched face along local Z.
const DEPTH: [f32; 2] = [-0.278, 0.141];
const FACE: [[f32; 2]; 19] = [
    [-2.040, 0.0],
    [-2.293, 1.510],
    [-2.392, 1.663],
    [-1.563, 1.781],
    [-1.563, 1.701],
    [-1.084, 1.857],
    [-1.084, 1.933],
    [-0.333, 2.018],
    [-0.333, 1.907],
    [0.342, 1.920],
    [0.342, 2.050],
    [1.029, 1.933],
    [1.029, 1.831],
    [1.492, 1.737],
    [1.492, 1.831],
    [2.277, 1.669],
    [2.277, 1.510],
    [1.986, 0.0],
    [-2.040, 0.0],
];

// Restrict the segment's parameter interval to the part inside one slab.
fn clip(span: &mut [f32; 2], a: f32, b: f32, low: f32, high: f32) -> bool {
    if a == b {
        return (low..=high).contains(&a);
    }
    let t = (low - a) / (b - a);
    let u = (high - a) / (b - a);
    span[0] = span[0].max(t.min(u));
    span[1] = span[1].min(t.max(u));
    span[0] <= span[1]
}

/// Trace from throwing hand to upper body (R: 1.25 m above each foot pose).
/// Clip to the wall thickness before testing height, so a jump helps only
/// where the snowball actually passes the rampart.
pub fn clear(mut a: [f32; 3], mut b: [f32; 3]) -> bool {
    if !contains(a) || !contains(b) {
        return false;
    }
    a[1] += 1.25;
    b[1] += 1.25;
    for fort in &FORTS {
        let [x, y, z] = fort.local(a);
        let [tx, ty, tz] = fort.local(b);
        let mut span = [0.0, 1.0];
        if clip(&mut span, z, tz, DEPTH[0], DEPTH[1]) {
            let [start, end] = span.map(|t| [x + t * (tx - x), y + t * (ty - y)]);
            if inside(start, &FACE) || crossing(start, end, &FACE).is_some() {
                return false;
            }
        }
    }
    true
}

/// Stop at the first rail or fort, even when the unimpeded landing is beyond it.
pub fn pushed(from: [f32; 3], at: [f32; 3], meters: f32) -> [f32; 3] {
    if !contains(at) || !contains(from) || !meters.is_finite() || meters <= 0.0 {
        return at;
    }
    let [x, _, z] = at;
    let (dx, dz) = (x - from[0], z - from[2]);
    let len = dx.hypot(dz);
    if len == 0.0 {
        return at;
    }
    // No rink chord is 80 m long. Bound arithmetic even for huge impulses.
    let distance = meters.min(80.0);
    let (dx, dz) = (dx / len * distance, dz / len * distance);
    let mut stop = 1.0;
    const RADIUS: f32 = 0.35; // (R) character clearance
    if let Some(t) = crossing([x, z], [x + dx, z + dz], &FENCE) {
        stop = (t - RADIUS / distance).max(0.0);
    }
    for fort in &FORTS {
        let h = fort.origin[1] + 1.0;
        let [sx, _, sz] = fort.local([x, h, z]);
        let [ex, _, ez] = fort.local([x + dx, h, z + dz]);
        // A player already against cover can still be pushed away from it.
        if (sz > DEPTH[1] && ez >= sz)
            || (sz < DEPTH[0] && ez <= sz)
            || (sx > 2.277 && ex >= sx)
            || (sx < -2.392 && ex <= sx)
        {
            continue;
        }
        let mut span = [0.0, stop];
        if clip(&mut span, sz, ez, DEPTH[0] - RADIUS, DEPTH[1] + RADIUS)
            && clip(&mut span, sx, ex, -2.392 - RADIUS, 2.277 + RADIUS)
        {
            stop = span[0];
        }
    }
    let (x, z) = (x + stop * dx, z + stop * dz);
    [x, ground(x, z), z]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teams_arrive_on_the_ice_facing_each_other() {
        for team in [Team::Blue, Team::Red] {
            assert_ne!(spawn(team, 0), spawn(team, 1));
            for seat in 0..2 {
                let zone = scene(team, seat);
                let [x, y, z, _] = zone.position;
                let [tx, _, tz] = spawn(team.other(), seat);
                let [fx, _, fz, _] = zone.rotation;
                assert!(contains([x, y, z]));
                assert!(((tx - x) * fx + (tz - z) * fz) / (tx - x).hypot(tz - z) > 0.999);
            }
        }
        assert!(contains(EXIT));
        assert!(PILES.iter().all(|&(_, p)| contains(p)));
        assert!(REFS.iter().all(|&p| !contains(p)));
    }

    #[test]
    fn rejects_cut_corners_and_impossible_poses() {
        for p in [
            [128.0, 22.0, 374.0],
            [84.0, 22.0, 418.0],
            [105.0, 18.0, 396.0],
            [105.0, 35.0, 396.0],
            [105.0, f32::NAN, 396.0],
            [f32::INFINITY, 22.0, 396.0],
            [105.0, 22.0, f32::NAN],
        ] {
            assert!(!contains(p));
            assert!(!clear(EXIT, p));
        }
    }

    #[test]
    fn angled_fort_and_jump_height_at_the_crossing_matter() {
        assert!(!clear([97.1, 22.0, 383.3], [97.1, 22.0, 384.3]));
        assert!(clear([97.1, 22.0, 384.5], [97.1, 22.0, 385.3]));
        assert!(!clear([104.0, 22.0, 389.0], [104.0, 23.5, 382.0]));
        assert!(clear([104.0, 23.5, 389.0], [104.0, 22.0, 382.0]));
        assert!(!clear([106.0, 22.0, 402.0], [106.0, 22.0, 410.0]));
    }

    #[test]
    fn pushes_land_and_cannot_tunnel_through_cover_or_a_rail() {
        let [x, y, z] = pushed([105.0, 22.0, 396.0], [108.0, 23.8, 400.0], 5.0);
        assert!((x - 111.0).abs() < 0.001 && (z - 404.0).abs() < 0.001);
        assert!((y - 21.83).abs() < 0.2);
        let wall = pushed([104.0, 22.0, 393.0], [104.0, 22.0, 390.0], 10.0);
        assert!((388.0..389.0).contains(&wall[2]));
        let away = pushed([104.0, 22.0, 387.0], wall, 2.0);
        assert!(away[2] > 390.0);
        let edge = pushed([104.0, 22.0, 396.0], [108.0, 22.0, 396.0], f32::MAX);
        assert!(contains(edge) && edge[0] > 125.0);
        assert_eq!(pushed(EXIT, EXIT, 5.0), EXIT);
    }
}
