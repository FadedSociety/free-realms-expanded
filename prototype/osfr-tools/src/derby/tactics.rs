//! Reconstructed Derby target preferences. Distances and solid contacts are resolved separately.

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
