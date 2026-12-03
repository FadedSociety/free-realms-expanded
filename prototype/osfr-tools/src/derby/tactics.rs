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
    distance: f32, bumper: f32, minimum_grade_pct: u8, maximum_grade_pct: u8) -> Option<bool> {
    let end = [from[0] + sx * distance, from[1], from[2] + sz * distance];
    let rows = surface.chassis_y.len() / surface.columns;
    for (axis, index, cells) in [(0, 0, surface.columns), (2, 1, rows)] {
        let min = surface.origin_xz[index];
        let bounds = min..=min + (cells - 1) as f32 * surface.cell_m;
        if !bounds.contains(&from[axis]) || !bounds.contains(&end[axis]) { return None; }
    }
    let (start_y, [gx, gz]) = surface.sample(from);
    let safe_grade = -0.5..=f32::from(maximum_grade_pct) * 0.01;
    if !safe_grade.contains(&(gx * sx + gz * sz)) { return None; }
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
        if !safe_grade.contains(&grade) { return None; }
        // A short bank followed by level supported road is useful too. Measure
        // a sustained rise, not an average diluted by the flat after the crest.
        rise |= minimum_grade_pct != 0 && d >= bumper && y - start_y >= minimum_grade * d;
    }
    Some(rise)
}

/// Lower run-up and upper lip of a supported crossing. Keep the chosen side
/// while steering: choosing again at every pose makes the kart hunt at the face.
#[derive(Clone, Copy)]
pub(super) struct Shoulder {
    entry: Option<[f32; 3]>,
    exit: [f32; 3],
}

impl Shoulder {
    pub(super) fn rise_left(&self, y: f32) -> f32 { (self.exit[1] - y).max(0.0) }

    pub(super) fn via(&mut self, at: [f32; 3], bumper: f32) -> Option<[f32; 3]> {
        let near = |p: [f32; 3]| (p[0]-at[0]).hypot(p[2]-at[2]) <= bumper;
        if self.entry.is_some_and(near) { self.entry = None; }
        self.entry.or_else(|| (!near(self.exit) || at[1] + 0.25 * bumper < self.exit[1]).then_some(self.exit))
    }
}

/// Direct pursuit runs into a steep step. Find a lower shoulder along the same
/// ridge; both the run-up and crossing need continuous terrain and rail clearance.
pub(super) fn shoulder(s: &DrivingSurface, from: [f32; 3], goal: [f32; 3], bumper: f32, maximum_grade_pct: u8) -> Option<Shoulder> {
    let (x, z) = (goal[0] - from[0], goal[2] - from[2]);
    let gap = x.hypot(z);
    if gap <= bumper || s.sample(goal).0 - from[1] <= 0.5 * bumper { return None; }
    let (sx, sz) = (x / gap, z / gap);
    let look = gap.min(5.0 * bumper);
    let samples = (2.0 * look / s.cell_m).ceil() as usize;
    if samples == 0 || samples > 128 { return None; }
    let (face, nx, nz) = (0..=samples).find_map(|i| {
        let d = look * i as f32 / samples as f32;
        let at = [from[0] + sx * d, from[1], from[2] + sz * d];
        let (_, [gx, gz]) = s.sample(at);
        let g = gx.hypot(gz);
        (gx*sx + gz*sz > f32::from(maximum_grade_pct)*0.01).then(|| (at, gx / g, gz / g))
    })?;
    let supported = |a: [f32; 3], b: [f32; 3]| {
        let (x,z) = (b[0]-a[0], b[2]-a[2]);
        let len = x.hypot(z);
        if len < 0.001 { return true; }
        let dir = [x/len,z/len];
        climbing(s,a,dir,len,bumper,0,maximum_grade_pct).is_some()
            && super::barriers::sweep(&s.barriers,a,dir,len,0.5*bumper).is_none()
    };
    let placed = |side: f32, forward: f32| {
        let mut p = [face[0] + nz*side + nx*forward, 0.0, face[2] - nx*side + nz*forward];
        p[1] = s.sample(p).0;
        p
    };
    let distance = |a: [f32; 3], b: [f32; 3]| (a[0]-b[0]).hypot(a[2]-b[2]);
    let mut best = None;
    let mut cost = f32::INFINITY;
    for i in 1..=8 {
        for side in [-1.0, 1.0] {
            let offset = side * (2*i) as f32 * bumper;
            let entry = placed(offset,-2.0*bumper);
            let exit = placed(offset,2.0*bumper);
            let length = distance(from,entry) + distance(entry,exit) + distance(exit,goal);
            if length >= cost || exit[1] < from[1] + 0.5*bumper
                || !supported(from,entry) || !supported(entry,exit) { continue; }
            cost = length;
            best = Some(Shoulder { entry: Some(entry), exit });
        }
    }
    best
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
        let surface = DrivingSurface { banks: vec![], origin_xz: [0.0; 2], cell_m: 4.0, columns: 2,
            chassis_y: [0.0, 1.2, 2.4, 2.4, 2.4, 2.4, 2.4, 2.4, 2.4].into_iter()
                .flat_map(|y| [y; 2]).collect(), barriers: vec![] };
        let lane = |pct| climbing(&surface, [2.0, 0.0, 0.0], [0.0, 1.0], 32.0, 4.0, pct, 100);
        assert_eq!(climbing(&surface, [2.0, 0.0, 0.0], [0.0, 1.0], 32.0, 4.0, 12, 25), None,
            "a row that limits the climb to 25% must seek another approach to this 30% bank");
        assert_eq!(lane(20), Some(true), "the rise matters, not the flat beyond it");
        assert_eq!(lane(40), Some(false), "this row requires a steeper bank");
        assert_eq!(lane(0), Some(false), "an author can leave terrain boosting off");
        assert_eq!(climbing(&surface, [2.0, 0.0, 0.0], [0.0, 1.0], 40.0, 4.0, 20, 100), None,
            "clamping the outermost grid node is not evidence of road beyond the crest");
    }
}
