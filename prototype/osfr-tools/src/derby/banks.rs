//! A bounded survey over the coarse road. Outside the strip there is no implied
//! support: in particular, never interpolate a steep rim back down to the dirt.
use super::DrivingSurface;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrivingBank {
    pub slices: Vec<BankSlice>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BankSlice {
    pub z: f32,
    /// Corresponding [world X, chassis Y] stations on this section of road.
    pub samples: Vec<[f32; 2]>,
}

impl DrivingBank {
    pub(super) fn valid(&self) -> bool {
        (2..=128).contains(&self.slices.len()) && self.slices.windows(2).all(|s| s[1].z - s[0].z >= 0.001)
            && self.slices.iter().all(|s| s.z.abs() <= 1_000_000.0 && (2..=32).contains(&s.samples.len())
                && s.samples.len() == self.slices[0].samples.len()
                && s.samples.iter().flatten().all(|v| v.abs() <= 1_000_000.0)
                && s.samples.windows(2).all(|p| p[1][0] - p[0][0] >= 0.001))
    }

    pub(super) fn sample(&self, x: f32, z: f32) -> Option<(f32, [f32; 2])> {
        let rows = &self.slices;
        if z < rows.first()?.z || z > rows.last()?.z { return None; }
        let iz = rows.partition_point(|s| s.z <= z).clamp(1, rows.len() - 1) - 1;
        let (a, b) = (&rows[iz], &rows[iz + 1]);
        // Retain narrow survey stations even when interpolating far from the origin.
        let depth = f64::from(b.z) - f64::from(a.z);
        let t = (f64::from(z) - f64::from(a.z)) / depth;
        let mix = |u: f32, v: f32| f64::from(u) + t * (f64::from(v) - f64::from(u));
        let x = f64::from(x);
        let at_x = |i: usize| mix(a.samples[i][0], b.samples[i][0]);
        let last = a.samples.len() - 1;
        if x < at_x(0) || x > at_x(last) { return None; }
        let mut lo = 0;
        let mut hi = last;
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if x < at_x(mid) { hi = mid; } else { lo = mid; }
        }
        let left = at_x(lo);
        let width = at_x(hi) - left;
        let u = (x - left) / width;
        let h = mix(a.samples[lo][1], b.samples[lo][1]);
        let rise = mix(a.samples[hi][1], b.samples[hi][1]) - h;
        let dx = rise / width;
        // dY/dZ at fixed world X, not along a surveyed column that drifts in X.
        let along = |k: usize| (1.0 - u) * (f64::from(b.samples[lo][k]) - f64::from(a.samples[lo][k]))
            + u * (f64::from(b.samples[hi][k]) - f64::from(a.samples[hi][k]));
        Some(((h + u * rise) as f32, [dx as f32, ((along(1) - dx * along(0)) / depth) as f32]))
    }
}

impl DrivingSurface {
    pub(super) fn bank_sample(&self, [x, _, z]: [f32; 3]) -> Option<(f32, [f32; 2])> {
        self.banks.iter().find_map(|bank| bank.sample(x, z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skewed_survey_has_bounded_support_and_rejects_folded_or_ragged_rows() {
        let mut bank = DrivingBank { slices: vec![
            BankSlice { z: 0.0, samples: vec![[0.0, 2.0], [4.0, 10.0]] },
            BankSlice { z: 2.0, samples: vec![[2.0, 2.0], [6.0, 10.0]] },
        ]};
        assert!(bank.valid());
        // Face through (0,2,0), (4,10,0), (2,2,2): Y = 2 + 2X - 2Z.
        assert_eq!(bank.sample(3.0, 1.0), Some((6.0, [2.0, -2.0])));
        assert!(bank.sample(0.99, 1.0).is_none() && bank.sample(5.01, 1.0).is_none());
        assert!(bank.sample(3.0, 2.01).is_none());
        bank.slices[1].samples[0][0] = 6.0;
        assert!(!bank.valid());
        bank.slices[1].samples.remove(0);
        assert!(!bank.valid());
    }
}
