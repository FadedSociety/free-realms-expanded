//! Farmer (wiki rev. 45266) and Adventurer (46030) list Vaultberry and farm
//! clothing separately. DO-UcK84ioY at 14s and 130s shows one pair of Orange-
//! Strapped Flip-Flops and one Filigree Long-Sleeve; E9qtViJ6DdA at 98–146s
//! shows coins or a chest (Grappling Hook Pants) from clearing the field.

use crate::inventory::Inventory;
use std::ops::RangeInclusive;

// (R) Match each listed style to a release item-table color run by NameId,
// slot, GenderUsage, model and texture. Earlier IDs add shades outside that
// run. Keep the two bodies' Hightops separate; never synthesize a dye or ID.
type Style = (RangeInclusive<i32>, &'static [i32]);

const BASEBALL_CAP: Style = (32817..=32850, &[223]);
const BOARD_SHORTS: Style = (33552..=33586, &[]);
const WILD_TEE: Style = (32540..=32574, &[]);
const SWIMMER: Style = (32576..=32610, &[]);
const FLANNEL: Style = (33868..=33902, &[]);
const BLOUSE_VEST: Style = (33623..=33657, &[]);
const PINK_SWEATER: Style = (33798..=33832, &[]);

// Unisex, boys, girls (as in the wiki and the item's GenderUsage).
const VAULTBERRY: [&[Style]; 3] = [
    &[
        BASEBALL_CAP,
        (58251..=58285, &[]),    // Sunglasses
        (32437..=32471, &[]),    // Heart T-Shirt
        (32472..=32505, &[]),    // Robgoblin T-Shirt
        (32506..=32539, &[248]), // Striped T-Shirt
        SWIMMER,
        WILD_TEE,
        BOARD_SHORTS,
        (17989..=18017, &[427, 979, 980, 981, 983]), // Bermuda Shorts
        (14925..=14953, &[966, 967, 968, 969]),      // Boot-Cut Pants
        (14954..=14982, &[392, 957, 958, 959]),      // Small Stitched Pants
        (32717..=32751, &[]),                        // Orange-Strapped Flip-Flops
        (50807..=50841, &[]),                        // Striped Sandals
    ],
    &[
        (17958..=17987, &[189, 1034, 1035, 1038]),  // Baggy Jeans
        (18178..=18207, &[1049, 1050, 1051, 1052]), // Cargo Shorts
        FLANNEL,
        (17324..=17353, &[423, 426, 975, 976]),    // Hightops
        (16996..=17025, &[199, 1024, 1025, 1027]), // Hoodie
        (17026..=17055, &[1040, 1041, 1043]),      // Layered Shirt
        (16937..=16966, &[391, 425, 949, 950]),    // Long-Sleeve Flared Shirt
        (33903..=33937, &[]),                      // One Stripe Shirt
        (17056..=17084, &[422, 971, 972, 973, 974]), // Striped Shirt
        (34008..=34042, &[]),                      // Striped Polo Shirt (Adventurer)
        (33938..=33972, &[]),                      // Short Sleeve Plaid Shirt
        (16967..=16995, &[2174, 2175, 2177, 2178, 2179]), // Short-Sleeve Flared Shirt
        (17085..=17114, &[419, 961, 964, 965]),    // Swirly Shirt
        (17426..=17455, &[201, 1044, 1045, 1048]), // Slipper Sandals
        (33973..=34007, &[]),                      // Three Quarter Plaid Shirt
        (17485..=17513, &[1029, 1032, 1033]),      // Work Boots
    ],
    &[
        BLOUSE_VEST,
        (16633..=16662, &[417, 944, 945, 947, 948]), // Boot-Cut Pointy Pants
        (15430..=15459, &[191, 999, 1000, 1001, 1002, 1003]), // Cardigan Sweater
        (15807..=15835, &[395, 1571, 1572, 1573, 1574]), // Closed-Toe Sandals
        (58047..=58081, &[]),                        // Cowboy Hat
        (15401..=15429, &[194, 1009, 1010, 1012, 1013]), // Dark Shouldered Midriff
        (15342..=15371, &[416, 939, 940, 941, 943]), // Filigree Long-Sleeve
        (16603..=16632, &[396, 919, 920, 921, 922]), // Flared Capris
        (16663..=16692, &[415, 934, 935, 937, 938]), // Flared Pants
        (15866..=15895, &[195, 1014, 1015, 1017, 1018]), // Hightops
        (16758..=16787, &[193, 1004, 1005, 1006, 1007]), // Layered Skirt
        (15460..=15489, &[394, 914, 915, 916, 917]), // One-Shoulder Shirt
        (16079..=16108, &[414, 929, 930, 931, 932, 933]), // Peep-Toe Pumps
        PINK_SWEATER,
        (15520..=15549, &[190, 985, 986, 987, 988]), // Rolled-Sleeve Hoodie
        (33693..=33727, &[]),                        // Ruffled Blouse
        (33763..=33797, &[]),                        // Small Sweater Blouse
        (16573..=16602, &[196, 1019, 1020, 1021]),   // Stitched Capris
        (15984..=16013, &[192, 1576, 1578, 1579, 1580]), // Strapped Shoes
        (33728..=33762, &[]),                        // Stripe Ruffled Blouse
        (16543..=16572, &[428, 995, 997, 998]),      // Striped Baggy Pants
        (15836..=15865, &[418, 1158, 1159, 1160, 1412]), // Sporty Sandals
        (15621..=15650, &[413, 924, 925, 926, 927]), // Striped Tank Top
        (33658..=33692, &[]),                        // Vest Blouse
    ],
];

// (R) Adventurer combines chest and market lists. Farmer identifies the Felt
// Beret as a wheel prize. No matching Gold-Trimmed Gloves, Green Rope Pants or
// plain Riding Pants definition; don't substitute unrelated treasure gear.
const OBSTACLE: [&[Style]; 3] = [
    &[
        (51542..=51576, &[]), // Astro Helmet
        (51227..=51261, &[]), // Jester Hat
        (56482..=56516, &[]), // Dobo Dankins' Sick Kicks
        (79361..=79366, &[]), // Kung-Fu Shirt, green and purple
        BASEBALL_CAP,
        BOARD_SHORTS,
        WILD_TEE,
        SWIMMER,
        (14298..=14298, &[]), // White-Stitched Fingerless Gloves
    ],
    &[
        (233..=233, &[]), // Bomber Jacket
        FLANNEL,
        (231..=231, &[]),     // Gold-Tipped Work Boots
        (232..=232, &[]),     // Grappling Hook Pants
        (230..=230, &[]),     // Beige-Strapped Fedora
        (17181..=17181, &[]), // Brown Rope Rolled-Sleeve Shirt
        (222..=222, &[]),     // Brown Rope Fedora
        (224..=224, &[]),     // White-Stitched Work Boots
        (221..=221, &[]),     // White-Stitched Boot-Cut Pants
    ],
    &[
        (220..=220, &[]), // Designer Gloves
        (216..=216, &[]), // Poofy Blouse Vest
        PINK_SWEATER,
        BLOUSE_VEST,
        (219..=219, &[]),     // Gold-Buckled Knee-High Boots
        (217..=217, &[]),     // Outback Hat
        (15496..=15496, &[]), // Orange Kerchief Midriff
        (16824..=16824, &[]), // Orange Belt Rider Pants
        (206..=206, &[]),     // Orange Strap Slouch Hat
        (208..=208, &[]),     // Orange Knee-High Boots
    ],
];

// (R) The footage shows both outcomes but not the server's drop rate.
const CHEST_ODDS: u64 = 20;

/// Draw one grantable clothing definition, leaving the bag transaction to the caller.
/// A Vaultberry never misses unless the loaded catalogue lacks any eligible prize.
pub(crate) fn reward(
    inventory: &Inventory,
    gender: i32,
    vaultberry: bool,
    roll: u64,
) -> Option<i32> {
    let (pool, draw) = if vaultberry {
        (&VAULTBERRY, roll)
    } else if roll.is_multiple_of(CHEST_ODDS) {
        (&OBSTACLE, roll / CHEST_ODDS)
    } else {
        return None;
    };
    let body = match gender {
        1 => pool[1],
        2 => pool[2],
        _ => &[],
    };
    // (R) Draw the style first so a lone pair of pants competes equally with
    // a 35-color shirt. Use the quotient for shade, not the same low bits.
    let count = pool[0].len() + body.len();
    let start = (draw % count as u64) as usize;
    let shade = draw / count as u64;
    let styles = pool[0].iter().chain(body);
    for (run, extra) in styles.cycle().skip(start).take(count) {
        // Some runs have holes (e.g. 16779). Search at most one turn through
        // this style, then the other styles if a partial catalogue lacks it.
        let variants = run.clone().count() + extra.len();
        let first = (shade % variants as u64) as usize;
        let colors = run.clone().chain(extra.iter().copied());
        if let Some(id) = colors.cycle().skip(first).take(variants).find(|&id| {
            inventory.definition_class(id) == Some(1) && inventory.reward_fits_gender(id, gender)
        }) {
            return Some(id);
        }
    }
    None
}

// A private ground find is not a fixture. Its roll survives zoning and failed
// pickups, and never occupies a bed or counts towards the furniture allowance.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Prize {
    Coins(u32),
    Chest(i32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Find {
    x: i16,
    z: i16,
    pub prize: Prize,
}

impl Find {
    pub fn position(self) -> [f32; 3] {
        [self.x as f32, super::GROUND, self.z as f32]
    }

    pub fn near(self, [x, y, z]: [f32; 3], reach: f32) -> bool {
        let [a, b, c] = self.position();
        (x - a).powi(2) + (y - b).powi(2) + (z - c).powi(2) <= reach * reach
    }

    pub(super) fn valid(self) -> bool {
        (1361..=1401).contains(&self.x) && (729..=773).contains(&self.z)
            && match self.prize {
                Prize::Coins(n) => matches!(n, 2..=7 | 10 | 25),
                Prize::Chest(id) => OBSTACLE.iter().flat_map(|styles| styles.iter())
                    .any(|(range, extra)| range.contains(&id) || extra.contains(&id)),
            }
    }
}

pub(crate) const MAX_FINDS: usize = 64;

impl super::Farm {
    pub(crate) fn uncover(
        &mut self, at: super::Object, bag: &Inventory, gender: i32, roll: u64,
    ) -> (u64, Find) {
        // E9qtViJ6DdA 94–198: 7, 3, Grappling Hook Pants, 3, 2, 3, 4.
        // R: uniform weed band and existing larger-obstacle denominations.
        let prize = match reward(bag, gender, false, roll) {
            Some(item) => Prize::Chest(item),
            None => Prize::Coins(match at.kind {
                super::Kind::Weed => 2 + ((roll / CHEST_ODDS) % 6) as u32,
                super::Kind::Stump | super::Kind::LargeStump => 10,
                _ => 25,
            }),
        };
        let find = Find { x: at.x, z: at.z, prize };
        let id = self.next;
        self.next += 1;
        self.drops.insert(id, find);
        (id, find)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::EquipContext;
    use std::{collections::BTreeSet, path::Path};

    fn release() -> Inventory {
        Inventory::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release"),
            None,
        )
        .unwrap()
    }

    #[test]
    fn vaults_always_pay_a_wearable_variant_and_only_chests_drop_grappling_pants() {
        let inventory = release();
        for gender in [0, 1, 2] {
            let mut vault = BTreeSet::new();
            let mut chests = BTreeSet::new();
            for draw in (0..1500).chain([u64::MAX / CHEST_ODDS]) {
                for (vaultberry, roll, ids) in [
                    (true, draw, &mut vault),
                    (false, draw * CHEST_ODDS, &mut chests),
                ] {
                    let id = reward(&inventory, gender, vaultberry, roll).unwrap();
                    assert!(inventory.accepts_reward(id, 1));
                    let required = inventory.definition_gender(id).unwrap();
                    assert!(
                        required == 0 || required == gender,
                        "item {id}, gender {gender}"
                    );
                    ids.insert(id);
                }
            }
            assert!(vault.contains(&32717) && vault.contains(&32718));
            assert_eq!(vault.contains(&17324), gender == 1);
            assert_eq!(vault.contains(&15866), gender == 2);
            if gender == 2 {
                let mut colors = BTreeSet::new();
                for id in 58047..=58081 {
                    assert!(vault.contains(&id));
                    let hat = inventory.presentation(id).unwrap();
                    assert_eq!((hat.name_id, hat.icon_id), (396867, 430));
                    colors.insert(hat.icon_tint);
                }
                assert!(colors.len() > 1);
            }
            assert_eq!(vault.contains(&16780), gender == 2); // past the missing color
            assert!(!vault.contains(&232) && !chests.contains(&32717));
            assert_eq!(chests.contains(&232), gender == 1);
            assert_eq!(chests.contains(&16824), gender == 2);
            assert!(chests.contains(&79361) && chests.contains(&79364));
        }
        assert!(reward(&inventory, 2, true, u64::MAX).is_some());
        assert_eq!(reward(&inventory, 2, false, 1), None);
        let empty = Inventory::without_content(None);
        assert_eq!(reward(&empty, 1, true, 0), None);
        assert_eq!(reward(&empty, 2, false, 0), None);
    }

    #[test]
    fn chest_pants_equip_as_freestyle_without_unlocking_other_treasure_gear() {
        let mut bag = release();
        assert_eq!(bag.item_facts(232), Some((1, 4, 1)));
        assert_eq!(bag.item_facts(228), Some((1, 4, 11))); // Black Bootcut Pants
        let instance = bag.grant(0, 232, 1).unwrap().granted[0].0;
        let request: Vec<_> = [0x0003_002a, instance, 1, 4]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect();
        let mut player = EquipContext {
            gender: 2,
            ..Default::default()
        };
        player.profile_ranks.insert(1, 1);
        assert!(!bag.handle_with(&request, &player).unwrap().changed);
        player.gender = 1;
        assert!(bag.handle_with(&request, &player).unwrap().changed);
        assert!(bag.state().equipment.iter().any(|entry| {
            entry.profile_id == 1 && entry.slot == 4 && entry.item_id == instance
        }));
    }
}
