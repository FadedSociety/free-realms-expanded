//! Wild plants and the Farm-O-Matic. A chute holds a sample definition and a
//! count, never an inventory instance or a client-selected result.
use crate::inventory::{Inventory, InventoryOutcome};
use std::io;

const WILDROOT: i32 = 38_736;
const BRIARAPPLE: i32 = 14_262;

// Public plant's existing Chef drop -> farming sample. Two plants have only a
// sample. Fanbyte FR Item sample pages and PC 148542–560, 435444: the seven
// hybrid crops have no wild samples, even where a Chef bundle has the same name.
// (Chef drop, sample, seeds per sample). ZAM Category:Farming (FR),
// 2014-01-22, Seed Yield. NyY2qSeMFvc 290–292 shows repeated grants of
// three Wildroot Seeds rather than the guide's two.
const PLANTS: &[(i32, i32, u32)] = &[
    (2889, 38_734, 3), // Bumbleberry
    (2877, 38_735, 3), // Spiralmint
    (WILDROOT, WILDROOT, 3),
    (2876, 38_737, 1), // Snowberry
    (2884, 38_738, 1), // Rainleaf
    (2875, 38_739, 2), // Gummyfruit
    (2886, 38_741, 1), // Starnut
    (2885, 38_743, 3), // Stickfruit
    (2888, 38_745, 1), // Chugaroot
    (2878, 38_747, 2), // Moonbean
    (2883, 38_749, 2), // Briarmelon
    (2880, 38_751, 1), // Sunleaf
    (BRIARAPPLE, BRIARAPPLE, 2),
];

pub(crate) fn wild_sample(item: i32, actor: u64) -> Option<(i32, u32)> {
    let &(_, sample, _) = PLANTS.iter().find(|&&(drop, _, _)| drop == item)?;
    // Fanbyte: 3 per plant, except 1 or 3 for the three patch species.
    // (R) One in the Atlas patches (hDGrs8WcdBU 182–188), three elsewhere.
    let patch = matches!(actor,
        100_000_004_145..=100_000_004_151 | 100_000_004_867..=100_000_004_869
        | 100_000_095_500..=100_000_095_519
    );
    Some((sample, if patch { 1 } else { 3 }))
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}

fn ingredient((id, amount): (u32, u32)) -> io::Result<(i32, u32)> {
    // sampleList's SampleIncrementer starts at 1 and takes three digits.
    if !(1..=999).contains(&amount) {
        return Err(invalid("Choose between 1 and 999 samples per chute."));
    }
    PLANTS
        .iter()
        .find(|&&(_, sample, _)| sample as u32 == id)
        .map(|&(_, sample, units)| (sample, units))
        .ok_or_else(|| invalid("The Farm-O-Matic needs a wild plant sample."))
}

fn seed(sample: i32) -> i32 {
    // FactoryBlueprints 2–20 precede the sample block in the same order.
    if sample == BRIARAPPLE {
        14_261
    } else {
        sample - 19
    }
}

fn pair(a: i32, b: i32, units: u32) -> io::Result<(i32, u32)> {
    // ZAM: matching chutes yield as much as putting both samples into
    // one chute. PC 435133: Wildroot requires a different partner.
    if a == b {
        return if a == WILDROOT {
            Err(invalid("Mix Wildroot with a different plant sample."))
        } else {
            Ok((seed(a), 2 * units))
        };
    }
    match (a.min(b), a.max(b)) {
        // PC 434420–440 lists Wildroot's eleven partners. (R) One random
        // Wilds seed type per batch, never paid Vaultberry or Briarapple.
        (BRIARAPPLE, WILDROOT) => Err(invalid("Those samples don't mix.")),
        (WILDROOT, _) | (_, WILDROOT) => {
            let mut roll = [0; 4];
            getrandom::getrandom(&mut roll)
                .map_err(|_| io::Error::other("Wildroot draw unavailable"))?;
            Ok((38_715 + (u32::from_le_bytes(roll) % 19) as i32, 1))
        }
        // ZAM Hybrid Seeds table. w7V_ECFjhaU 18–74 shows six of the seven
        // receipts, including three Honeytwig for one pair.
        (38_738, 38_739) => Ok((38_721, 2)), // Rainleaf + Gummyfruit -> Gumdrop
        (38_735, 38_741) => Ok((38_723, 1)), // Spiralmint + Starnut -> Starmint
        (38_734, 38_743) => Ok((38_725, 3)), // Bumbleberry + Stickfruit -> Honeytwig
        (38_737, 38_745) => Ok((38_727, 1)), // Snowberry + Chugaroot -> Stainberry
        (38_739, 38_747) => Ok((38_729, 2)), // Gummyfruit + Moonbean -> Jellybean
        (38_737, 38_749) => Ok((38_731, 2)), // Snowberry + Briarmelon -> Winter Melon
        (38_738, 38_751) => Ok((38_733, 2)), // Rainleaf + Sunleaf -> Rainbowleaf
        _ => Err(invalid("Those samples don't mix.")),
    }
}

/// Commit both debits and the seed grant together.
pub(crate) fn combine(
    inventory: &mut Inventory,
    first: (u32, u32),
    second: Option<(u32, u32)>,
    rank: u32,
) -> io::Result<(i32, u32, InventoryOutcome)> {
    let (a, units) = ingredient(first)?;
    let b = second.map(ingredient).transpose()?.map(|(sample, _)| sample);
    let (result, per_batch) = if let Some(b) = b {
        // ScriptsBase.lua FarmOMatic:Show checks FactoryLevel, not job level.
        if rank < 5 {
            return Err(invalid("The second chute opens at farm rank 5."));
        }
        // (R) Match whole pairs; don't spend excess samples on one side.
        if second.is_some_and(|(_, n)| n != first.1) {
            return Err(invalid("Use the same number of samples in both chutes."));
        }
        pair(a, b, units)?
    } else {
        (seed(a), units)
    };
    let amount = first.1 * per_batch;
    let mut staged = inventory.clone();
    let mut packets = Vec::new();
    // The native list excludes banked and applied units. A definition can
    // span several stacks; never spend a rental or count one stack twice.
    let mut debit = |sample, mut need: u32| -> io::Result<()> {
        for (id, count) in super::stock(inventory, sample) {
            let take = need.min(count);
            packets.extend(staged.consume(id, take)?.replies);
            need -= take;
            if need == 0 {
                return Ok(());
            }
        }
        Err(invalid("You don't have enough samples in your bag."))
    };
    if let Some(b) = b {
        if a == b {
            debit(a, 2 * first.1)?;
        } else {
            debit(a, first.1)?;
            debit(b, first.1)?;
        }
    } else {
        debit(a, first.1)?;
    }
    let mut grant = staged.grant(0, result, amount)?;
    *inventory = staged;
    packets.append(&mut grant.replies);
    grant.replies = packets;
    Ok((result, amount, grant))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn bag() -> Inventory {
        Inventory::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release"),
            None,
        )
        .unwrap()
    }

    fn held(bag: &Inventory, id: i32) -> u32 {
        bag.state()
            .items
            .iter()
            .filter(|item| item.definition_id == id)
            .map(|item| item.spendable())
            .sum()
    }

    #[test]
    fn each_patch_pick_converts_into_three_seeds() {
        let mut bag = bag();
        for (plant, actor, seed) in [
            (2889, 100_000_004_145, 38_715),
            (2877, 100_000_095_500, 38_716),
            (WILDROOT, 100_000_095_510, 38_717),
        ] {
            let (sample, n) = wild_sample(plant, actor).unwrap();
            let before = held(&bag, seed);
            bag.grant(0, sample, n).unwrap();
            let (item, count, _) = combine(&mut bag, (sample as u32, n), None, 1).unwrap();
            assert_eq!((item, count, held(&bag, seed)), (seed, 3, before + 3));
        }
    }

    #[test]
    fn gumdrops_spend_matching_batches_in_either_order() {
        let mut bag = bag();
        for id in [38_738, 38_739] {
            bag.grant(0, id, 3).unwrap();
        }
        let before = held(&bag, 38_721);
        for (a, b, n) in [(38_738, 38_739, 1), (38_739, 38_738, 2)] {
            let (seed, amount, _) = combine(&mut bag, (a, n), Some((b, n)), 5).unwrap();
            assert_eq!((seed, amount), (38_721, 2 * n));
        }
        assert_eq!(held(&bag, 38_721), before + 6);
        assert_eq!((held(&bag, 38_738), held(&bag, 38_739)), (0, 0));
    }

    #[test]
    fn mixing_needs_a_record_for_new_seeds_and_never_spends_hidden_samples() {
        use crate::inventory::MAX_ITEMS;
        let mut bag = bag();
        bag.grant(0, 38_735, 4).unwrap();
        let mut saved = bag.state().clone();
        let samples = saved
            .items
            .iter_mut()
            .find(|r| r.definition_id == 38_735)
            .unwrap();
        samples.stored_count = 1;
        samples.consumed_count = 1;
        let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
        let mut bag = Inventory::load(&release, Some(saved)).unwrap();
        bag.fill_to(MAX_ITEMS, 1195);
        let before = bag.state().clone();
        assert!(combine(&mut bag, (38_735, 1), None, 1).is_err());
        assert_eq!(bag.state(), &before);
        bag.consume(before.items.last().unwrap().id, 1).unwrap();

        let before = bag.state().clone();
        assert!(combine(&mut bag, (38_735, 3), None, 1).is_err());
        assert_eq!(bag.state(), &before);
        combine(&mut bag, (38_735, 1), None, 1).unwrap();
        assert_eq!(bag.state().items.len(), MAX_ITEMS);
        assert_eq!(held(&bag, 38_716), 3);
        combine(&mut bag, (38_735, 1), None, 1).unwrap();
        assert_eq!(held(&bag, 38_716), 6);
        let samples = bag.state().items.iter().find(|r| r.definition_id == 38_735).unwrap();
        assert_eq!((samples.count, samples.stored_count, samples.consumed_count), (2, 1, 1));
    }

    #[test]
    fn invalid_mixes_and_overdraws_leave_even_the_first_stack_intact() {
        let mut bag = bag();
        for id in [38_736, 38_738, 38_739, 38_740, 38_753] {
            bag.grant(0, id, 2).unwrap();
        }
        let before = bag.state().clone();
        for (a, b, rank) in [
            ((38_738, 1), Some((38_739, 1)), 4),
            ((38_738, 2), Some((38_739, 1)), 5),
            ((38_738, 2), Some((38_738, 2)), 5),
            ((38_738, 1), Some((38_751, 1)), 5),
            ((38_736, 1), Some((38_736, 1)), 5),
            ((38_740, 1), None, 5),
            ((38_753, 1), None, 5),
            ((38_738, 0), None, 5),
            ((38_738, u32::MAX), None, 5),
        ] {
            assert!(combine(&mut bag, a, b, rank).is_err());
            assert_eq!(bag.state(), &before);
        }
        let (seed, amount, _) = combine(&mut bag, (38_739, 1), Some((38_739, 1)), 5).unwrap();
        assert_eq!(seed, 38_720);
        assert_eq!(amount, 4);
        assert_eq!(held(&bag, seed), 4);
        assert_eq!(held(&bag, 38_739), 0);
    }
}
