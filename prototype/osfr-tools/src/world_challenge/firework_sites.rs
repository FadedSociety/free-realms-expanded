//! (R) Guest of Honor, Robgoblin Camp. Minimap fits from 6LcwfMc16UY
//! (4–98 s, crate 112–114 s), adjusted for FabledRealms placed collision.
//! A–F identify sites, not a collection order. Heights are bilinear zone_0.hgt
//! samples; the film does not establish exact spawns or thief paths.

use super::{Setup, flat_distance};

pub(super) const ROCKETS: [[f32; 3]; 6] = [
    [-468.3, 10.115003, 755.4],
    [-454.2, 9.5525055, 751.5],
    [-431.0, 9.575, 751.0],
    [-430.0, 8.0, 824.0],
    [-476.2, 12.898001, 835.6],
    [-499.4, 12.6550045, 817.5],
];

pub(super) const CRATE: [f32; 3] = [-484.8, 9.888998, 779.45];

// Include grid seams where a straight leg would cut through a rise or float
// over a dip. At F the giant tree blocks a loop: leave by the same skirt.
const LANES: [(&[[f32; 3]], usize); ROCKETS.len()] = [
    (
        &[
            [-463.0, 10.25, 752.0],
            [-464.0, 10.376673, 752.15556],
            [-467.5, 10.265002, 752.7],
            ROCKETS[0],
            [-473.0, 10.025, 753.0],
            [-480.0, 9.2, 749.0],
            [-488.0, 8.369995, 746.6],
            [-490.0, 8.5, 746.0],
            [-492.0, 8.409997, 746.2],
            [-495.0, 8.625, 746.5],
        ],
        3,
    ),
    (
        &[
            [-448.0, 10.25, 749.0],
            ROCKETS[1],
            [-456.0, 9.210352, 750.10345],
            [-460.0, 9.5, 747.0],
            [-456.0, 8.6, 743.0],
            [-455.0, 8.65, 742.0],
            [-451.0, 9.1, 741.0],
        ],
        1,
    ),
    (
        &[
            [-438.0, 10.3, 746.0],
            [-432.0, 9.6, 748.0],
            ROCKETS[2],
            [-430.0, 8.700001, 745.0],
            [-432.0, 9.270007, 743.8],
            [-435.0, 9.6, 742.0],
        ],
        2,
    ),
    (
        &[
            [-431.0, 7.7, 833.0],
            ROCKETS[3],
            [-427.0, 7.3999996, 823.0],
            [-426.0, 7.2, 830.0],
            [-432.0, 7.65, 837.0],
        ],
        1,
    ),
    (
        &[
            [-476.3, 12.009986, 830.0],
            [-476.2643, 12.720679, 832.0],
            ROCKETS[4],
            [-478.0, 14.0, 840.0],
        ],
        2,
    ),
    (
        &[
            [-505.4, 11.075036, 811.0],
            [-505.2298, 11.208105, 812.0],
            [-504.6, 10.948944, 815.7],
            [-503.0, 11.5875, 817.5],
            [-502.0, 12.175001, 817.5],
            ROCKETS[5],
            [-502.0, 12.175001, 817.5],
            [-503.0, 11.5875, 817.5],
            [-504.6, 10.948944, 815.7],
            [-505.2298, 11.208105, 812.0],
            [-505.4, 11.075036, 811.0],
        ],
        5,
    ),
];

/// Ingress and escape for rocket `i`, with the pickup vertex between them.
pub(super) fn lane(i: usize) -> (&'static [[f32; 3]], usize) {
    LANES[i]
}

/// Refuse the whole course rather than lose a pickup or strand its carrier.
pub(super) fn fits(setup: &Setup<'_>) -> bool {
    let valid = |&point: &[f32; 3]| {
        let [x, y, z] = point;
        flat_distance(setup.giver, point) <= 90.0
            && (setup.flat || (setup.ground)(x, z).is_some_and(|h| (h - y).abs() <= 0.25))
    };
    valid(&CRATE)
        && (setup.flat || !(setup.blocked)(setup.giver, CRATE))
        && LANES.iter().all(|&(points, _)| {
            points.iter().all(valid)
                && (setup.flat || points.windows(2).all(|leg| !(setup.blocked)(leg[0], leg[1])))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_distant_escape_can_put_an_otherwise_reachable_course_out_of_bounds() {
        let mut setup = Setup {
            instance: 7,
            zone_id: 0,
            giver: [-491.1717, 9.964384, 778.1584],
            recipients: Vec::new(),
            xp: 0,
            now_ms: 0,
            seed: 0,
            ground: &|_, _| None,
            blocked: &|_, _| false,
            prop_floor: &|_, _, _| None,
            flat: true,
        };
        assert!(fits(&setup));
        setup.giver[0] -= 10.0;
        assert!(ROCKETS.iter().all(|&p| flat_distance(setup.giver, p) < 90.0));
        assert!(!fits(&setup), "D's carrier would run out of bounds");
    }

    #[test]
    fn carriers_reach_their_rocket_and_clear_the_rise_beside_the_giant_tree() {
        for (i, rocket) in ROCKETS.iter().enumerate() {
            let (points, pickup) = lane(i);
            assert!(pickup > 0 && pickup + 1 < points.len());
            assert_eq!(&points[pickup], rocket);
            assert!(points.windows(2).all(|leg| flat_distance(leg[0], leg[1]) > 0.0));
        }
        // At x=-502 the surveyed grid rises to 12.175 m (z=817.5).
        // A chord from the bend at x=-503 to F buries the carrier by 29 cm.
        let (points, pickup) = lane(5);
        for side in [&points[..=pickup], &points[pickup..]] {
            let leg = side.windows(2).find(|leg| (leg[0][0] + 502.0) * (leg[1][0] + 502.0) <= 0.0)
                .expect("cross the root-side rise");
            let [x, y, _] = leg[0];
            let t = (-502.0 - x) / (leg[1][0] - x);
            assert!((y + t * (leg[1][1] - y) - 12.175).abs() < 0.1);
        }
    }
}
