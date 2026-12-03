//! Reconstructed Derby target preferences. Distances and solid contacts are resolved separately.

use super::DrivingSurface;

pub(crate) const DEFAULT_AGGRESSION_PCT: u8 = 65;

/// A damaged driver takes fewer head-on chances. A shield protects the next exchange.
/// A cautious driver still races; zero aggression is not the switch for disabling AI.
pub(super) fn risk(percent: u8, health: u32, full: u32, protected: bool) -> f32 {
    let condition = if protected { 1.0 } else { health as f32 / full as f32 };
    f32::from(percent) * 0.01 * (0.35 + 0.65 * condition)
}

/// Equivalent extra approach distance in bumper radii. At low risk an exposed flank
/// beats trading noses. At high risk a finishable rival can be worth that exchange.
pub(super) fn matchup(risk: f32, opponent_health: f32, nose: f32, protected: bool) -> f32 {
    3.0 * risk * opponent_health + 3.0 * (1.0 - risk) * nose + if protected { 4.0 } else { 0.0 }
}

/// Does the nose's forward ray cross the observed bumper, rather than just point near it?
pub(super) fn bumper_line(from: [f32; 3], [sx, sz]: [f32; 2], to: [f32; 3], bumper: f32) -> bool {
    let (x, y, z) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
    x * sx + z * sz > 0.0 && (x * sz - z * sx).powi(2) + y * y < bumper * bumper
}

/// Some(true) is a useful powered climb; None means the proposed boost lacks support.
/// Inspect the route, not the target's altitude or a single uphill normal before a drop.
pub(super) fn climbing(surface: &DrivingSurface, from: [f32; 3], [sx, sz]: [f32; 2],
    distance: f32, bumper: f32, minimum_grade_pct: u8) -> Option<bool> {
    let end = [from[0] + sx * distance, from[1], from[2] + sz * distance];
    let rows = surface.chassis_y.len() / surface.columns;
    for (axis, index, cells) in [(0, 0, surface.columns), (2, 1, rows)] {
        let min = surface.origin_xz[index];
        let bounds = min..=min + (cells - 1) as f32 * surface.cell_m;
        if !bounds.contains(&from[axis]) || !bounds.contains(&end[axis]) { return None; }
    }
    let (start_y, [gx, gz]) = surface.sample(from);
    if !(-0.5..=1.0).contains(&(gx * sx + gz * sz)) { return None; }
    if (from[1] - start_y).abs() > bumper * 0.125 { return None; }
    // At most half a cell per sample. Decline an unverified run rather than skip
    // over a narrow hole or let an arbitrarily fine authored grid monopolize a tick.
    let steps = (2.0 * distance / surface.cell_m).ceil().max(1.0) as usize;
    if steps > 128 { return None; }
    let minimum_grade = f32::from(minimum_grade_pct) * 0.01;
    let mut rise = false;
    for i in 1..=steps {
        let d = distance * (i as f32 / steps as f32);
        let (y, [gx, gz]) = surface.sample([from[0] + sx * d, from[1], from[2] + sz * d]);
        let grade = gx * sx + gz * sz;
        if !(-0.5..=1.0).contains(&grade) { return None; }
        // A short bank followed by level supported road is useful too. Measure
        // a sustained rise, not an average diluted by the flat after the crest.
        rise |= minimum_grade_pct != 0 && d >= bumper && y - start_y >= minimum_grade * d;
    }
    Some(rise)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_changes_the_choice_between_a_finish_and_an_exposed_flank() {
        let prefer_finish = |risk| matchup(risk, 0.1, 1.0, false) < matchup(risk, 1.0, 0.0, false);
        assert!(prefer_finish(risk(90, 100, 100, false)));
        assert!(!prefer_finish(risk(90, 10, 100, false)));
        assert!(prefer_finish(risk(90, 10, 100, true)));
        assert!(!prefer_finish(risk(10, 100, 100, false)));
        assert!(matchup(1.0, 0.1, 0.0, true) > matchup(1.0, 1.0, 0.0, false));
    }
}

#[cfg(test)]
mod climb_tests {
    use super::*;

    #[test]
    fn grade_setting_selects_a_short_supported_bank_even_with_a_level_crest() {
        let surface = DrivingSurface { origin_xz: [0.0; 2], cell_m: 4.0, columns: 2,
            chassis_y: [0.0, 1.2, 2.4, 2.4, 2.4, 2.4, 2.4, 2.4, 2.4].into_iter()
                .flat_map(|y| [y; 2]).collect(), barriers: vec![] };
        let lane = |pct| climbing(&surface, [2.0, 0.0, 0.0], [0.0, 1.0], 32.0, 4.0, pct);
        assert_eq!(lane(20), Some(true), "the rise matters, not the flat beyond it");
        assert_eq!(lane(40), Some(false), "this row requires a steeper bank");
        assert_eq!(lane(0), Some(false), "an author can leave terrain boosting off");
        assert_eq!(climbing(&surface, [2.0, 0.0, 0.0], [0.0, 1.0], 40.0, 4.0, 20), None,
            "clamping the outermost grid node is not evidence of road beyond the crest");
    }
}
