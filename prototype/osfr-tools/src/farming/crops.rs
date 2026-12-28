//! Field crops only. Client 0x01037730 loads FactoryBlueprints and 0x010379b0
//! loads FactoryBlueprintRanks. Production points are seconds of growth, not
//! ten-second update ticks: e.g. Bumbleberry completes at 300 (text 434679).

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crop {
    pub(crate) id: u32,
    pub(crate) seed: i32,
    pub(crate) name_id: i32,
    /// Farm produce, not a Chef bundle. Zero denotes a reward without produce.
    pub(crate) produce: i32,
    pub(crate) quantity: u32,
    /// Minimum farm rank to plant; not the plant's growth stage.
    pub(crate) rank: u32,
    pub(crate) seconds: u32,
    pub(crate) xp: u32,
    pub(crate) ability: u32,
    // Ranks 0–1 share a mound and rank 2 a sprout. Only the later models vary.
    models: [i32; 3],
    withered: Option<[i32; 2]>,
}

impl Crop {
    /// 0x01034240 chooses the highest threshold reached on the matching
    /// degradation track. 0x009e1590 reports model 0 when no row qualifies.
    pub(crate) fn model(&self, age_seconds: u32, withered: bool) -> i32 {
        let quarter = age_seconds / (self.seconds / 4);
        if withered {
            let Some([stalk, mature]) = self.withered else {
                return 0;
            };
            return match quarter {
                _ if age_seconds < 4 => 0,
                0 | 1 => 3563,
                2 => stalk,
                _ => mature,
            };
        }
        match quarter {
            0 => 3417,
            1 => 3562,
            2 => self.models[0],
            3 => self.models[1],
            _ => self.models[2],
        }
    }
}

// Blueprints 2–20 have parallel seed, name and planting ability ranges.
// (R) Extend the captured Bumbleberry produce ID in seed order, matching the
// farm-grown item descriptions. Completion reward sets 4196–4214 aren't items.
const fn crop(
    id: u16,
    rank: u32,
    seconds: u32,
    xp: u32,
    models: [i32; 3],
    withered: [i32; 2],
) -> Crop {
    let offset = id as i32 - 2;
    Crop {
        id: id as u32,
        seed: 38_715 + offset,
        name_id: 148_492 + offset,
        produce: 38_753 + offset,
        quantity: 5,
        rank,
        seconds,
        xp,
        ability: 505 + id as u32 - 2,
        models,
        withered: Some(withered),
    }
}

// Planting ranks: Fanbyte FR Item seed pages and FactoryBlueprints requirement
// IDs 968–987. Stars and harvest sizes: PC texts 434679–681, 434800–853,
// 435377–379 and 435428–430. (R) Pair the tooltip triples by blueprint order
// and duration; the 2011 pages predate hybrid XP changes and the swap of
// Spiralmint and Rainleaf growth times in the final client.
pub(crate) const CROPS: &[Crop] = &[
    // The old prototype slot is Briarwood's Briarapple (text 435443, model 3623).
    Crop {
        id: 1,
        seed: 14_261,
        name_id: 435_442,
        produce: 14_263, // (R) Seed, sample, produce; completion reward set 2774.
        quantity: 5,
        rank: 1,
        seconds: 21_600,
        xp: 85,
        ability: 525,
        models: [3464, 3642, 3623],
        withered: Some([3565, 3730]),
    },
    crop(2, 1, 300, 30, [3451, 3446, 3445], [3531, 3452]), // Bumbleberry
    crop(3, 1, 900, 34, [3475, 3419, 3420], [3567, 3421]), // Spiralmint
    crop(4, 1, 3_600, 50, [3492, 3491, 3490], [3493, 3493]), // Wildroot
    crop(5, 3, 86_400, 122, [3451, 3448, 3447], [3531, 3452]), // Snowberry
    crop(6, 5, 28_800, 80, [3464, 3462, 3461], [3565, 3463]), // Rainleaf
    crop(7, 7, 7_200, 56, [3475, 3506, 3505], [3567, 3507]), // Gummyfruit
    crop(8, 8, 2_700, 66, [3451, 3482, 3481], [3531, 3483]), // Gumdrop
    crop(9, 9, 172_800, 136, [3464, 3497, 3496], [3565, 3498]), // Starnut
    crop(10, 10, 57_600, 149, [3451, 3485, 3484], [3531, 3486]), // Starmint
    crop(11, 11, 1_800, 39, [3451, 3488, 3487], [3531, 3489]), // Stickfruit
    crop(12, 12, 900, 51, [3464, 3495, 3494], [3565, 3518]), // Honeytwig
    crop(13, 13, 57_600, 99, [3456, 3455, 3454], [3457, 3457]), // Chugaroot
    crop(14, 14, 72_000, 165, [3451, 3450, 3449], [3531, 3452]), // Stainberry
    crop(15, 15, 14_400, 63, [3468, 3503, 3502], [3566, 3504]), // Moonbean
    crop(16, 16, 7_200, 84, [3468, 3500, 3499], [3566, 3501]), // Jellybean
    crop(17, 17, 2_700, 44, [3475, 3470, 3469], [3567, 3471]), // Briarmelon
    crop(18, 18, 21_600, 107, [3475, 3509, 3508], [3567, 3510]), // Winter Melon
    crop(19, 19, 72_000, 110, [3464, 3466, 3465], [3565, 3467]), // Sunleaf
    crop(20, 20, 14_400, 95, [3464, 3459, 3458], [3565, 3460]), // Rainbowleaf
    Crop {
        id: 21,
        seed: 78_035,
        name_id: 435_382,
        produce: 0, // Vaultberry rolls reward set 1563, not an edible crop.
        quantity: 1,
        rank: 1,
        seconds: 86_400,
        xp: 122,
        ability: 524,
        models: [3767, 3766, 3765],
        withered: None,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bumbleberry_uses_elapsed_seconds_and_separate_withered_thresholds() {
        let berry = CROPS.iter().find(|c| c.seed == 38_715).unwrap();
        assert_eq!((berry.produce, berry.quantity, berry.xp), (38_753, 5, 30));
        for (age, live, wilted) in [
            (0, 3417, 0),
            (4, 3417, 3563),
            (74, 3417, 3563),
            (75, 3562, 3563),
            (150, 3451, 3531),
            (225, 3446, 3452),
            (299, 3446, 3452),
            (300, 3445, 3452),
            (u32::MAX, 3445, 3452),
        ] {
            assert_eq!(berry.model(age, false), live, "age {age}");
            assert_eq!(berry.model(age, true), wilted, "age {age}");
        }
    }

    #[test]
    fn final_client_spiralmint_matures_long_before_rainleaf() {
        let mint = CROPS.iter().find(|c| c.seed == 38_716).unwrap();
        let leaf = CROPS.iter().find(|c| c.seed == 38_719).unwrap();
        assert_eq!(mint.model(900, false), 3420);
        assert_eq!(leaf.model(900, false), 3417);
        assert_eq!(leaf.model(28_799, false), 3462);
        assert_eq!(leaf.model(28_800, false), 3461);
    }
}
