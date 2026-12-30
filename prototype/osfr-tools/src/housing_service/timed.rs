//! Private housing v4: only bag-backed installations acquire an earned clock.
//! Saved with inventory; no timer is sent over the wire or imported from a guest copy.
use super::*;

pub(crate) const DAY: u64 = 86_400;
const LIFE: u64 = 30 * DAY;
pub(crate) const JACKPOT: i32 = 4977;
// Jackpot Plant: article 1468. (R) Same three size tiers for the older
// three-day Cashberry family (locale 28149–69); no separate payout table.
const HARVEST: [u32; 3] = [500, 700, 1000];

pub(crate) fn crop(item: i32) -> Option<[i32; 6]> {
    Some(match item {
        3067 => [2070, 2071, 2072, 2073, 2074, 2075],
        3068 => [2076, 2077, 2078, 2079, 2080, 2081],
        // Oak shares its fresh model with the shrub. Only the harvest models differ.
        3069 => [2070, 2091, 2072, 2092, 2074, 2093],
        _ => return None,
    })
}
pub(crate) const TREE: i32 = 911081;
pub(crate) const PINATA: i32 = 911272;
pub(crate) const BASKET: i32 = 911277;

pub(crate) fn souvenir(item: i32) -> Option<i32> {
    Some(match item {
        3067..=3069 => item,
        JACKPOT => 15914,
        TREE => 36209, // (R) regular Holiday Tree, not another Gifting Tree
        PINATA => 911273,
        BASKET => 911278,
        _ => return None,
    })
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timers {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    clocks: BTreeMap<u64, BTreeMap<u64, Clock>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    visits: Vec<Watering>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Watering { owner: u64, house: u64, fixture: u64, at: u64 }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Clock {
    item: i32,
    placed: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claimed: Option<u64>,
    #[serde(default)]
    harvests: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plant: Option<Plant>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plant {
    growing: u64,
    watered: u64,
    size: u8,
    friends: BTreeSet<u64>,
}

impl Timers {
    pub fn is_empty(&self) -> bool { self.clocks.is_empty() && self.visits.is_empty() }

    pub(crate) fn version(&self) -> u32 {
        if self.is_empty() { UNTIMED_SCHEMA_VERSION } else { SERVICE_SCHEMA_VERSION }
    }

    pub(super) fn validate(&self, version: u32, housing: &Housing, config: &FixtureConfig) -> Result<(), StateError> {
        let bad = StateError::Housing(HousingError::CorruptSnapshot);
        if version < SERVICE_SCHEMA_VERSION && !self.is_empty() || self.visits.len() > 25
            || self.visits.iter().any(|w| w.fixture == 0 || w.owner == 0 || w.house == 0)
            || self.clocks.values().any(BTreeMap::is_empty)
            || !self.visits.windows(2).all(|v| v[0].at <= v[1].at)
        { return Err(bad); }
        if self.clocks.is_empty() { return Ok(()); }
        let mut found = 0;
        for f in housing.fixtures() {
            let Some(clock) = self.get(f.house_guid, f.fixture_guid) else { continue };
            if !(1..creative::SELECTOR_BASE).contains(&f.item_instance_id) || !clock.valid()
                || config.row_for_fixture_definition(f.fixture_definition_id).ok().map(|r| r.item_definition_id) != Some(clock.item)
            { return Err(bad); }
            found += 1;
        }
        if found != self.clocks.values().map(BTreeMap::len).sum::<usize>() { return Err(bad); }
        Ok(())
    }

    pub(crate) fn get(&self, house: u64, fixture: u64) -> Option<&Clock> {
        self.clocks.get(&house)?.get(&fixture)
    }

    pub(crate) fn set(&mut self, house: u64, fixture: u64, clock: Clock) {
        self.clocks.entry(house).or_default().insert(fixture, clock);
    }

    pub(super) fn start(&mut self, house: u64, fixture: u64, item: i32, now: u64) {
        if souvenir(item).is_some() { self.set(house, fixture, Clock::new(item, now)); }
    }

    pub(super) fn forget(&mut self, house: u64, fixture: u64) {
        if let Some(clocks) = self.clocks.get_mut(&house) {
            clocks.remove(&fixture);
            if clocks.is_empty() { self.clocks.remove(&house); }
        }
    }

    pub(super) fn returned(&self, house: u64, fixture: u64, item: i32, now: u64) -> Result<i32, ServiceError> {
        let Some(clock) = self.get(house, fixture) else { return Ok(item) };
        if crop(item).is_some() { return Ok(item); }
        if !clock.expired(now) { return Err(ServiceError::StillGrowing); }
        souvenir(clock.item).ok_or(HousingError::InvalidPlacement.into())
    }

    /// Project only the visible models for a single visit, never clocks or friend IDs.
    pub fn visit_models(&self, house: u64, now: u64) -> BTreeMap<u64, i32> {
        self.clocks.get(&house).into_iter().flat_map(|clocks| clocks.keys())
            .filter_map(|&id| self.model(house, id, now).map(|model| (id, model)))
            .collect()
    }
    pub(crate) fn model(&self, house: u64, fixture: u64, now: u64) -> Option<i32> {
        let clock = self.get(house, fixture)?;
        if let Some(models) = crop(clock.item) {
            let ripe = now.saturating_sub(clock.claimed.unwrap_or(clock.placed)) >= DAY;
            return Some(models[(2 * usize::from(clock.harvests) + usize::from(ripe)).min(5)]);
        }
        if clock.expired(now) {
            return Some(match clock.item { JACKPOT => 2193, TREE => 1899, BASKET => 3431, PINATA => 3742, _ => return None });
        }
        let plant = clock.plant.as_ref()?;
        let dry = now.saturating_sub(plant.watered);
        let age = now.saturating_sub(plant.growing);
        let size = usize::from(plant.size);
        // Models.txt: small/medium/large; withered variants drop one size.
        if dry >= DAY { return Some(if size == 2 && dry < 2 * DAY { 2172 } else { 2179 }); }
        let base = [2173, 2166, 2160][size];
        let stage = if age >= DAY { 2 } else if age >= DAY / 2 { 4 } else { 0 };
        if dry >= 14 * 3600 {
            return Some(if stage == 2 { [2199, 2197, 2196][size] } else { [3000, 2198, 2195][size] });
        }
        Some(base + stage + i32::from(dry >= 4 * 3600))
    }

    pub(crate) fn water_friend(&mut self, owner: u64, house: u64, fixture: u64, now: u64) -> Result<(), &'static str> {
        // On the visitor, not the plant: the 25-water budget spans every house.
        self.visits.retain(|w| now.saturating_sub(w.at) < DAY);
        if self.visits.last().is_some_and(|w| w.at > now) || self.visits.iter().any(|w|
            w.owner == owner && w.house == house && w.fixture == fixture && now.saturating_sub(w.at) < 900)
        { return Err("Wait 15 minutes before watering this plant again."); }
        if self.visits.len() >= 25 { return Err("You can water 25 friends' plants in 24 hours."); }
        self.visits.push(Watering { owner, house, fixture, at: now });
        Ok(())
    }
}

pub(crate) enum Action { Water, Harvest(u32), Gift, Retire }

impl Clock {
    pub(crate) fn new(item: i32, now: u64) -> Self {
        let plant = (item == JACKPOT).then(|| Plant { growing: now, watered: now, size: 0, friends: BTreeSet::new() });
        Self { item, placed: now, claimed: None, harvests: 0, plant }
    }

    fn valid(&self) -> bool {
        if crop(self.item).is_some() {
            return self.plant.is_none() && self.harvests <= 3 && (self.harvests == 0) == self.claimed.is_none()
                && self.claimed.is_none_or(|at| at.saturating_sub(self.placed) >= u64::from(self.harvests) * DAY);
        }
        self.harvests == 0 && souvenir(self.item).is_some() && self.claimed.is_none_or(|at| at >= self.placed && !self.expired(at))
            && match &self.plant {
                None => self.item != JACKPOT,
                Some(p) => self.item == JACKPOT && p.size < 3 && p.growing >= self.placed && p.watered >= p.growing
                    && !self.expired(p.watered) && p.friends.len() <= 25 && !p.friends.contains(&0)
                    && self.claimed.is_none_or(|at| at <= p.growing),
            }
    }

    fn expired(&self, now: u64) -> bool { now.saturating_sub(self.placed) >= LIFE }

    pub(crate) fn click(&mut self, now: u64, friend: Option<u64>) -> Result<Action, &'static str> {
        if crop(self.item).is_some() {
            if friend.is_some() { return Err("Only the owner can tend this plant."); }
            let Some(&coins) = HARVEST.get(usize::from(self.harvests)) else {
                return Err("All three harvests are complete. Pick up the plant to grow it again.");
            };
            if now.saturating_sub(self.claimed.unwrap_or(self.placed)) < DAY {
                return Err("Your plant is growing. It produces one harvest every 24 hours.");
            }
            self.claimed = Some(now);
            self.harvests += 1;
            return Ok(Action::Harvest(coins));
        }
        if self.expired(now) { return Ok(Action::Retire); }
        if now < self.placed || self.claimed.is_some_and(|at| now < at) { return Err("That item is not ready."); }
        let Some(p) = &mut self.plant else {
            if friend.is_some() { return Err("Only the owner can open this gift."); }
            if self.claimed.is_some_and(|last| now - last < DAY) { return Err("A new gift is available every 24 hours."); }
            self.claimed = Some(now);
            return Ok(Action::Gift);
        };
        if now < p.watered { return Err("That plant is not ready."); }
        let dry_days = (now - p.watered) / DAY;
        if dry_days > 0 {
            p.size = p.size.saturating_sub(dry_days.min(2) as u8);
            p.growing = now;
            p.friends.clear();
        }
        p.watered = now;
        if let Some(id) = friend {
            if p.friends.len() < 25 { p.friends.insert(id); }
        } else if now - p.growing >= DAY {
            let base = HARVEST[usize::from(p.size)];
            let coins = base * (100 + p.friends.len() as u32) / 100;
            // (R) A successful harvest grows the next crop one size. No missed-day banking.
            p.size = (p.size + 1).min(2);
            p.growing = now;
            p.friends.clear();
            self.claimed = Some(now);
            return Ok(Action::Harvest(coins));
        }
        Ok(Action::Water)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_cycle_and_clock_rollback_do_not_create_bonus_coins() {
        let mut t = Timers::default();
        t.start(1, 3, JACKPOT, 500);
        t.start(2, 3, TREE, 500);
        assert_eq!(t.returned(2, 3, TREE, 500 + LIFE).unwrap(), 36209);
        assert_eq!(t.returned(1, 3, JACKPOT, 500 + LIFE).unwrap(), 15914);
        t.forget(2, 3);
        for (hours, model) in [(0,2173), (4,2174), (12,2178), (14,3000), (24,2179), (720,2193)] {
            assert_eq!(t.model(1, 3, 500 + hours * 3600), Some(model));
        }
        let c = t.clocks.get_mut(&1).unwrap().get_mut(&3).unwrap();
        for guest in 1..=26 { c.click(500 + DAY / 2, Some(guest)).unwrap(); }
        assert!(c.click(501, None).is_err());
        assert!(matches!(c.click(500 + DAY, None), Ok(Action::Harvest(625))));
        assert!(matches!(c.click(500 + DAY, None), Ok(Action::Water)));
        assert!(matches!(c.click(500 + 2 * DAY, None), Ok(Action::Water)));
        assert!(matches!(c.click(500 + LIFE, Some(100)), Ok(Action::Retire)));
    }

    #[test]
    fn visitor_budget_spans_houses_and_resets_on_a_rolling_day() {
        let mut t = Timers::default();
        for owner in 1..=25 { t.water_friend(owner, 1, 3, 123 + owner).unwrap(); }
        assert!(t.water_friend(50, 2, 40, DAY + 123).is_err());
        t.water_friend(50, 2, 40, DAY + 124).unwrap();
        assert!(t.water_friend(55, 2, 40, DAY + 124).is_err());
        assert!(t.water_friend(50, 2, 40, DAY + 125).is_err());
    }
}
