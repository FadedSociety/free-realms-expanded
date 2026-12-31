//! Personal farms, independent of Chef's public Match Three boards. Saved with the
//! housing lot so that a visitor can see its crops without owning them or their XP.
pub(crate) mod browser;
pub(crate) mod crops;
pub(crate) mod market;
pub(crate) mod mixing;
pub(crate) mod plot;
#[path = "restoration/piece_039.rs"]
#[allow(dead_code)]
mod ranks;
pub(crate) mod treasure;
mod view;
pub(crate) use view::{Flight, exit_packet, tool_art, tool_packet};

use crate::{
    housing::{HousingError, LotSnapshot},
    inventory::{Inventory, InventoryItem},
};
use crops::{CROPS, Crop};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Public overlays applied after AddPc. A borrowed shovel has no shed icon,
/// and a selected tool without a mesh need not displace the weapon until work starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FarmVisuals {
    pub icon: Option<crate::npc_notifications::Notification>,
    /// None keeps the outfit, Some(0) clears slot 7, other IDs show a prop.
    pub hand: Option<u32>,
}

/// Play a farm action once, without changing the actor's base pose. The farm
/// slots are doNotInterrupt emotes (AnimationTypes.xml). In 0096c780 a zero
/// 35/8 count becomes -1 and relies on a transition rule for a finite lifetime;
/// 00787860 can then reject a replay while the old track is active.
pub fn action_animation(actor: u64, clip: i32) -> Vec<u8> {
    let mut packet = crate::encounter::animation(actor, clip, false);
    packet[16..20].copy_from_slice(&1_i32.to_le_bytes());
    packet
}

pub(crate) const WILDS_TRACTOR: i32 = 910_380;
// Vending Machine, rev 46940 (retail video, 0–12s): display order and
// minimum *farm* ranks. The two hat definitions share a slot in the list.
pub(crate) const FARM_GEAR: &[(i32, u32)] = &[
    (WILDS_TRACTOR, 20), (910_356, 19), (910_355, 18), (910_376, 16),
    (910_353, 15), (910_354, 15), (910_375, 13), (910_352, 11),
    (910_374, 9), (910_373, 7), (910_372, 5), (910_351, 4), (910_350, 2),
    (910_371, 1), (910_370, 1),
];

pub(crate) fn gear_rank(id: i32) -> Option<u32> {
    if !(910_350..=WILDS_TRACTOR).contains(&id) {
        return None;
    }
    FARM_GEAR.iter().find_map(|&(item, rank)| (item == id).then_some(rank))
}

// Use the same units for showing, selecting and debiting farm supplies.
// A hidden or rented row can precede a usable stack of the same definition.
pub(crate) fn available(item: &InventoryItem) -> u32 {
    if item.rental.is_some() { 0 } else { item.spendable().saturating_sub(item.consumed_count) }
}

pub(crate) fn stock(inventory: &Inventory, definition: i32) -> impl Iterator<Item = (i32, u32)> + '_ {
    inventory.state().items.iter().filter_map(move |item| {
        if item.definition_id != definition { return None; }
        let qty = available(item);
        (qty > 0).then_some((item.id, qty))
    })
}

// Each 50/1 receipt identifies the actual stack and only the units just added.
pub(crate) fn item_notices(
    bag: &Inventory, granted: &[(i32, u32)], source: u64, player: u64, kind: i32,
    out: &mut Vec<Vec<u8>>,
) -> std::io::Result<()> {
    for &(id, count) in granted {
        let item = bag.state().items.iter().find(|i| i.id == id)
            .ok_or_else(|| std::io::Error::other("missing farm reward stack"))?;
        let meta = bag.presentation(item.definition_id)?;
        out.push(crate::mystery_chest::item_bundle(
            kind, source, player, id, item.definition_id, count, item.tint,
            meta.icon_tint, meta.icon_id, meta.name_id,
        )?);
    }
    Ok(())
}

pub(crate) const SOIL: i32 = 77745;
pub(crate) const TRIAL_XP_LIMIT: u32 =
    ranks::FARM_RANKS_58[ranks::NON_MEMBER_RANK_CAP as usize].xp_required - 1;
// The first build drew a free-standing shop. Reserve the unused key just
// below its object range to make old lots editable without renumbering them.
pub(crate) const VENDING: u64 = 0x7200_0000_0000_0000;
const FIRST: u64 = VENDING + 1;
pub(crate) const MAX_OBJECTS: usize = 257; // includes the permanent vending machine
pub(crate) const CROP_BIT: u64 = 1 << 54;
const ANIMAL_BIT: u64 = 1 << 53;
pub(crate) const GROUND: f32 = 0.07196;

// FactoryPlots.txt columns 1 and 3, NOT interchangeable. The 58/63 assignment
// to the lots is reconstructed from FactoryTools and the Briarapple restriction.
pub(crate) fn plot_id(property: i32) -> Option<u32> {
    match property {
        34 => Some(3),
        33 => Some(5),
        _ => None,
    }
}
pub(crate) fn housing_id(property: i32) -> i32 {
    match property {
        34 => 58,
        33 => 63,
        _ => 0,
    }
}
pub(crate) fn count(lot: &LotSnapshot) -> u32 {
    lot.count
        .saturating_add(lot.farm.as_ref().map_or(0, |f| f.count()))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Farm {
    pub plot: u32,
    pub xp: u32,
    pub(crate) supplied: bool,
    next: u64,
    pub(crate) objects: BTreeMap<u64, Object>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) drops: BTreeMap<u64, treasure::Find>,
    pub(crate) next_weeds: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Object {
    pub x: i16,
    pub z: i16,
    pub yaw: f32,
    #[serde(default)]
    pub tint: i32,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Kind {
    Shed,
    Vending,
    Well,
    Machine,
    Market,
    Weed,
    Rock,
    LargeRocks,
    Boulder,
    LargeBoulder,
    Tree,
    LargeTree,
    Stump,
    LargeStump,
    Soil,
    Growing(Plant),
    Fallow,
    Sprinkler(bool),
    Scarecrow(bool),
    Duster,
}
use Kind::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Trouble {
    // Keep the original saved names for the two previously generic attacks.
    #[serde(rename = "Bird")]
    Crow,
    Pigeon,
    Rabbit,
    Groundhog,
    Toad,
    Snake,
    #[serde(rename = "Bugs")]
    Aphids,
    Locusts,
    Mold,
    Fungus,
}

impl Trouble {
    // FactoryMisfortuneGroups 4: four pairs, each 16 common / 9 rare.
    // (R) Normalize the identified pairs only (effect 499 has no identified
    // treatment). Gate diseases by the corresponding sprayer's working rank.
    // Fanbyte Farming, Fending Off Varmints: animals vary by farm.
    fn roll(plot: u32, rank: u32, roll: u64) -> Self {
        let total = match rank {
            0..=4 => 50,
            5..=6 => 75,
            _ => 100,
        };
        match roll % total {
            0..=15 => Self::Pigeon,
            16..=24 => Self::Crow,
            25..=40 => if plot == 5 { Self::Toad } else { Self::Rabbit },
            41..=49 => if plot == 5 { Self::Snake } else { Self::Groundhog },
            50..=65 => Self::Mold,
            66..=74 => Self::Fungus,
            75..=90 => Self::Aphids,
            _ => Self::Locusts,
        }
    }

    // ToolTipFactoryItem loads EffectIcon via ii://, without a tint or set
    // lookup (00a79250). Use the 32px Images.txt IDs, not ImageSets.
    pub fn status(self) -> (u32, u32) {
        match self {
            Self::Pigeon => (35591, 435831),
            Self::Crow => (35591, 435832),
            Self::Rabbit => (35594, 435830),
            Self::Groundhog => (35594, 435829),
            Self::Toad => (35594, 435779),
            Self::Snake => (35594, 435780),
            Self::Aphids => (35597, 16334),
            Self::Locusts => (35597, 16336),
            Self::Mold => (35350, 16338),
            Self::Fungus => (35350, 16340),
        }
    }

    pub fn tool(self) -> u32 {
        match self {
            Self::Aphids | Self::Locusts => 7,
            Self::Mold | Self::Fungus => 9,
            _ => 0,
        }
    }

    fn animal_model(self) -> Option<i32> {
        match self {
            Self::Pigeon => Some(3692),
            Self::Crow => Some(3693),
            Self::Rabbit => Some(3694),
            Self::Groundhog => Some(3695),
            Self::Snake => Some(3821),
            Self::Toad => Some(1962), // (R) toad_housing.adr; no farming-specific toad
            _ => None,
        }
    }

    pub fn bird(self) -> bool {
        matches!(self, Self::Pigeon | Self::Crow)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plant {
    #[serde(rename = "seed")]
    blueprint: Blueprint,
    pub planted: u64,
    pub watered: Option<u64>,
    pub fertilized: bool,
    // Older fertilized saves already have a shifted start: all of their
    // recorded time counts twice. The same holds for pre-water treatment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    single_points: Option<u32>,
    pub trouble: Option<Trouble>,
    pub next_check: u64,
    pub damage: u8,
}

// Persist the item ID, never an array offset. Resolve the definition once at
// load or planting, rejecting obsolete IDs before a tick can see the plant.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "i32", into = "i32")]
struct Blueprint(&'static Crop);

impl TryFrom<i32> for Blueprint {
    type Error = &'static str;
    fn try_from(id: i32) -> Result<Self, Self::Error> {
        crop(id).map(Self).ok_or("unknown farm seed")
    }
}
impl From<Blueprint> for i32 {
    fn from(value: Blueprint) -> Self {
        value.0.seed
    }
}

pub(crate) fn crop(seed: i32) -> Option<&'static Crop> {
    CROPS.iter().find(|c| c.seed == seed)
}
impl Plant {
    pub fn new(spec: &'static Crop, now: u64) -> Self {
        Self {
            blueprint: Blueprint(spec),
            planted: now,
            watered: None,
            fertilized: false,
            single_points: None,
            trouble: None,
            next_check: 0,
            damage: 0,
        }
    }
    pub fn spec(&self) -> &'static Crop {
        self.blueprint.0
    }
    pub fn withered(self, now: u64) -> bool {
        // SOE farming guide 2087: an unwatered seed withers after two minutes.
        self.spec().id != 21
            && (self.damage >= 4
                || self.watered.is_none() && now.saturating_sub(self.planted) >= 120)
    }
    // Keep the true watering time. An odd number of single-rate points cannot
    // be represented by shifting an integral start time at double speed.
    pub fn fertilize(&mut self, now: u64) {
        let grown = self.points(now);
        self.single_points = (grown != 0).then_some(grown);
        self.fertilized = true;
    }
    pub fn points(self, now: u64) -> u32 {
        let age = self.watered.map_or(0, |at| now.saturating_sub(at));
        let points = if self.fertilized {
            age.saturating_add(age.saturating_sub(u64::from(self.single_points.unwrap_or(0))))
        } else {
            age
        };
        if self.withered(now) {
            return points.clamp(4, u64::from(self.spec().seconds - 1)) as u32;
        }
        points.min(u64::from(self.spec().seconds)) as u32
    }
    pub fn ripe(self, now: u64) -> bool {
        self.points(now) == self.spec().seconds
    }
    pub fn seconds(self, now: u64) -> f32 {
        if self.watered.is_none() || self.withered(now) {
            return -1.0;
        }
        (self.spec().seconds - self.points(now)).div_ceil(if self.fertilized { 2 } else { 1 })
            as f32
    }
    // FactoryBlueprints: per-crop check seconds/chance. Vaultberries have no group.
    pub fn risk(self) -> (u64, u64) {
        match self.spec().id {
            2 => (100, 10),
            3 | 12 => (300, 15),
            11 => (600, 20),
            21 => (0, 0),
            _ => (900, 30),
        }
    }
    pub fn water(&mut self, now: u64) {
        self.watered = Some(now);
        self.next_check = now.saturating_add(self.risk().0);
    }
    // Deadlines use the same growth points as the client model thresholds.
    // No session ticks are needed for mature plants or permanently dry Vaultberries.
    fn next_change(self, now: u64, owner: bool) -> u64 {
        let Some(start) = self.watered else {
            return if self.spec().id != 21 && !self.withered(now) {
                self.planted.saturating_add(120)
            } else {
                u64::MAX
            };
        };
        let age = self.points(now);
        let quarter = self.spec().seconds / 4;
        let wilted = self.withered(now);
        if age >= if wilted { 3 * quarter } else { self.spec().seconds } {
            return u64::MAX;
        }
        let points = if age < 4 && !wilted {
            4 // FactoryBlueprintRanks: the first gain keeps the same mound
        } else if age < 10 && !self.fertilized && !wilted {
            10 // freshly watered effect ends before the first sprout
        } else {
            (age / quarter + 1) * quarter
        };
        // Invert points(): only the portion after treatment takes half time.
        let seconds = if self.fertilized {
            points - points.saturating_sub(self.single_points.unwrap_or(0)) / 2
        } else {
            points
        };
        let visible = start.saturating_add(u64::from(seconds));
        if owner && !wilted && self.risk().0 != 0 {
            visible.min(self.next_check)
        } else {
            visible
        }
    }

    pub fn check_due(self, now: u64) -> bool {
        self.watered.is_some()
            && now >= self.next_check
            && self.risk().0 > 0
            && !self.withered(now)
            && !self.ripe(now)
    }
    pub fn active_trouble(self, now: u64) -> Option<Trouble> {
        self.trouble.filter(|_| !self.withered(now) && !self.ripe(now))
    }
    pub fn check(&mut self, now: u64, plot: u32, rank: u32, roll: u64) {
        let (period, chance) = self.risk();
        // R: no retroactive burst of pests when a player returns after being away.
        self.next_check = now.saturating_add(period);
        if roll % 100 >= chance {
            return;
        }
        if self.trouble.is_some() {
            self.damage += 1;
            return;
        }
        self.trouble = Some(Trouble::roll(plot, rank, roll / 100));
    }
}

impl Kind {
    pub fn radius(self) -> i16 {
        // The obstacle CDTs and 2 x 2 m basic dirt square, not the 1 m snap spacing.
        match self {
            LargeBoulder | LargeRocks => 4,
            Shed | Market | Machine | LargeTree | LargeStump | Rock | Boulder | Duster => 2,
            _ => 1,
        }
    }
    pub fn item(self) -> Option<i32> {
        match self {
            Soil | Fallow | Growing(_) => Some(SOIL),
            Sprinkler(_) => Some(15972),
            Scarecrow(_) => Some(15971),
            Duster => Some(11494),
            _ => None,
        }
    }
    pub fn from_item(id: i32) -> Option<Self> {
        match id {
            SOIL => Some(Soil),
            15972 => Some(Sprinkler(true)),
            15971 => Some(Scarecrow(true)),
            11494 => Some(Duster),
            _ => None,
        }
    }
    pub fn permanent(self) -> bool {
        matches!(self, Shed | Well | Machine | Market | Vending)
    }
    pub fn movable(self) -> bool {
        self.permanent() || matches!(self, Soil | Sprinkler(_) | Scarecrow(_) | Duster)
    }
    pub fn bed(self) -> bool {
        matches!(self, Soil | Growing(_) | Fallow)
    }
}
impl Object {
    pub fn position(self) -> [f32; 4] {
        [self.x as f32, GROUND, self.z as f32, 1.0]
    }
    pub fn near(self, at: [f32; 3]) -> bool {
        let [x, y, z] = at;
        (x - self.x as f32).powi(2) + (y - GROUND).powi(2) + (z - self.z as f32).powi(2)
            <= (self.kind.radius() as f32 + 5.0).powi(2)
    }
    // Composite effects 16756 and 16757 name the radii (3 and 5).
    // R: square footprints on the placement grid, including the outermost row.
    pub(crate) fn covers(self, at: Self) -> bool {
        let r = match self.kind {
            Sprinkler(true) => 3,
            Scarecrow(true) => 5,
            _ => return false,
        };
        self.x.abs_diff(at.x) <= r && self.z.abs_diff(at.z) <= r
    }
    fn overlaps(self, other: Self) -> bool {
        let r = (self.kind.radius() + other.kind.radius()) as u16;
        self.x.abs_diff(other.x) < r && self.z.abs_diff(other.z) < r
    }
    fn inside(self) -> bool {
        let r = self.kind.radius();
        // The vendor's gate pad is just outside the tillable area.
        let gate = self.kind == Vending && (self.x, self.z) == (1404, 745);
        self.yaw.is_finite()
            && (gate || (1360 + r..=1402 - r).contains(&self.x)
                && (728 + r..=774 - r).contains(&self.z))
    }
}
impl Farm {
    pub(crate) fn start(plot: u32, house: u64, now: u64) -> Self {
        let mut f = Self {
            plot,
            xp: 0,
            supplied: false,
            next: FIRST,
            objects: BTreeMap::new(),
            drops: BTreeMap::new(),
            next_weeds: now.saturating_add(240),
        };
        // R: relative layout from xMpCcBmd3E0 144s and yoAEki9JiMM 4s. All four
        // structures and the vending machine move in Planning Mode (wiki 46940).
        f.install_vendor();
        for (kind, x, z, yaw) in [
            (Market, 1398, 760, std::f32::consts::PI),
            (Machine, 1393, 744, 0.0),
            (Shed, 1382, 752, std::f32::consts::FRAC_PI_2),
            (Well, 1382, 758, 0.0),
        ] {
            f.insert(Object { kind, x, z, yaw, tint: 0 });
        }
        for (kind, x, z) in [
            (LargeBoulder, 1366, 736),
            (Boulder, 1377, 769),
            (Tree, 1372, 743),
            (LargeTree, 1365, 766),
            (Tree, 1363, 753),
            (LargeTree, 1374, 761),
            (Boulder, 1382, 734),
            (Rock, 1395, 735),
            (Rock, 1390, 765),
            (Tree, 1374, 732),
        ] {
            f.insert(Object {
                kind,
                x,
                z,
                yaw: 0.0,
                tint: 0,
            });
        }
        // R: random weed positions per lot (Fanbyte Farming); unobstructed entry lane.
        for i in 0..26 {
            f.sprout(house.wrapping_add(i));
        }
        f
    }
    pub(crate) fn next_tick(&self, now: u64, owner: bool) -> u64 {
        let first = if owner { self.next_weeds } else { u64::MAX };
        self.objects.values().fold(first, |due, obj| match obj.kind {
            Growing(p) => due.min(p.next_change(now, owner)),
            _ => due,
        })
    }

    pub(crate) fn install_vendor(&mut self) {
        self.objects.entry(VENDING).or_insert(Object {
            kind: Vending, x: 1404, z: 745, yaw: 0., tint: 0,
        });
    }

    // FactoryPlots 3 and 5: 120 misfortunes, not 120 weeds on top of
    // the rocks, trees and stumps. Planted beds and equipment don't count.
    pub(crate) fn can_sprout(&self) -> bool {
        self.objects.len() < MAX_OBJECTS
            && self.objects.values().filter(|o| !o.kind.movable() && !o.kind.bed()).count() < 120
    }

    pub(crate) fn sprout(&mut self, mut random: u64) {
        for _ in 0..48 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            let x = 1362 + ((random >> 32) % 39) as i16;
            let z = 730 + ((random >> 16) % 43) as i16;
            if x > 1393 && (748..=754).contains(&z) {
                continue;
            }
            let weed = Object {
                kind: Weed,
                x,
                z,
                yaw: 0.0,
                tint: 0,
            };
            if self.fits(weed, None) {
                self.insert(weed);
                break;
            }
        }
    }
    pub fn rank(&self) -> u32 {
        ranks::rank_for_xp(&ranks::FARM_RANKS_58, self.xp.into())
    }
    // FactoryRanks: a lapsed member still owns their ranked plot. Only the
    // current tools, planting, orders and new pest rolls use the trial limit.
    pub(crate) fn working_rank(&self, member: bool) -> u32 {
        if member { self.rank() } else { self.rank().min(ranks::NON_MEMBER_RANK_CAP) }
    }
    pub(crate) fn capacity(&self) -> u32 {
        ranks::FARM_RANKS_58[self.rank() as usize - 1].item_cap
    }
    pub(crate) fn earn(&mut self, points: u32, member: bool) {
        // FactoryRanks marks rank 5 member-only; FarmingSidePanel shows the rank 4
        // upsell at 99%. A lapsed membership must never erase previously earned XP.
        let cap = if member { 90_000 } else { TRIAL_XP_LIMIT };
        if self.xp < cap {
            self.xp = self.xp.saturating_add(points).min(cap);
        }
    }
    pub(crate) fn count(&self) -> u32 {
        self.objects.values().filter(|o| o.kind.bed()).count() as u32
    }
    pub(crate) fn fits(&self, obj: Object, except: Option<u64>) -> bool {
        obj.inside()
            && self
                .objects
                .iter()
                .all(|(&id, &o)| Some(id) == except || !o.overlaps(obj))
    }
    pub(crate) fn insert(&mut self, obj: Object) -> u64 {
        let id = self.next;
        self.next += 1;
        self.objects.insert(id, obj);
        id
    }
    pub(crate) fn id_for(&self, actor: u64, now: u64) -> Option<u64> {
        let guid = actor & !((1 << 55) | CROP_BIT | ANIMAL_BIT);
        let o = self.objects.get(&guid)?;
        (actor == crate::housing_service::fixture_actor_guid(guid)
            || actor == (guid | CROP_BIT) && matches!(o.kind, Growing(_))
            || actor == (guid | ANIMAL_BIT) && matches!(o.kind,
                Growing(p) if p.active_trouble(now).and_then(Trouble::animal_model).is_some()))
        .then_some(guid)
    }
    pub(crate) fn protecting_device(&self, at: Object, kind: Kind) -> Option<u64> {
        self.objects.iter().find_map(|(&id, o)| (o.kind == kind && o.covers(at)).then_some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fertilizing_at_each_stage_keeps_growth_and_the_exact_next_deadline() {
        for spec in CROPS {
            let quarter = spec.seconds / 4;
            for target in [4, quarter, 2 * quarter, 3 * quarter, spec.seconds] {
                for left in [1, 2, 3] {
                    let mut p = Plant::new(spec, 0);
                    p.water(100);
                    let age = target - left;
                    let now = 100 + u64::from(age);
                    p.fertilize(now);
                    assert_eq!(p.points(now), age);
                    assert_eq!(p.points(now - 1), age - 1);
                    let due = now + u64::from(left.div_ceil(2));
                    assert_eq!(p.next_change(now, false), due);
                    assert!(p.points(due - 1) < target);
                    assert_eq!(p.points(due), (target + left % 2).min(spec.seconds));
                }
            }
        }
    }

    #[test]
    fn old_accelerated_saves_and_fertilizer_before_water_start_at_double_speed() {
        let old: Plant = serde_json::from_str(r#"{
            "seed":38715,"planted":1,"watered":100,"fertilized":true,
            "trouble":null,"next_check":200,"damage":0
        }"#).unwrap();
        let mut dry = Plant::new(old.spec(), 1);
        dry.fertilize(10);
        assert_eq!(dry.points(99), 0);
        dry.water(100);
        for p in [old, dry] {
            assert_eq!(p.points(137), 74);
            assert_eq!(p.next_change(137, false), 138);
            assert_eq!(p.points(138), 76);
            assert_eq!(p.seconds(249), 1.);
            assert!(p.ripe(250));
        }
    }

    #[test]
    fn ranked_misfortune_checks_select_only_treatable_attacks_and_wilt_after_four_hits() {
        use Trouble::*;
        for (plot, common, rare) in [(3, Rabbit, Groundhog), (5, Toad, Snake)] {
            let pairs = [(Pigeon, Crow), (common, rare), (Mold, Fungus), (Aphids, Locusts)];
            for (rank, types) in [(4, 2), (5, 3), (7, 4)] {
                let mut p = Plant::new(crop(38718).unwrap(), 0);
                p.water(0);
                for (index, &(first, second)) in pairs[..types].iter().enumerate() {
                    let mut hits = [0; 2];
                    for slot in 0..25 {
                        let roll = (index as u64 * 25 + slot) * 100;
                        p.check(900, plot, rank, roll + 30);
                        assert_eq!(p.trouble, None);
                        p.check(900, plot, rank, roll + 29);
                        match p.trouble.take().unwrap() {
                            t if t == first => hits[0] += 1,
                            t if t == second => hits[1] += 1,
                            t => panic!("unexpected attack {t:?} at rank {rank}"),
                        }
                    }
                    assert_eq!(hits, [16, 9]);
                }
                p.check(900, plot, rank, types as u64 * 2500);
                assert_eq!(p.trouble, Some(Pigeon));
                for n in 1..=4 {
                    let now = 900 * (n + 1);
                    assert!(!p.check_due(now - 1));
                    assert!(p.check_due(now));
                    p.check(now, plot, rank, 0);
                    assert_eq!(p.damage as u64, n);
                    assert_eq!(p.withered(now), n == 4);
                }
                assert!(!p.check_due(5_400));
                assert_eq!(p.active_trouble(5_400), None);
            }
        }
    }

    #[test]
    fn both_plots_count_obstacles_but_not_the_sprinkler_towards_regrowth() {
        for plot in [3, 5] {
            let mut farm = Farm::start(plot, 52, 0);
            farm.insert(Object { kind: Sprinkler(true), x: 1398, z: 751, yaw: 0., tint: 0 });
            for seed in 0..120 {
                if !farm.can_sprout() { break; }
                farm.sprout(seed);
            }
            assert!(!farm.can_sprout());
            assert_eq!(farm.objects.values().filter(|o| !o.kind.permanent() && o.kind != Sprinkler(true)).count(), 120);
            let tree = *farm.objects.iter().find(|(_, o)| o.kind == Tree).unwrap().0;
            farm.objects.remove(&tree);
            assert!(farm.can_sprout());
        }
    }
}

pub(crate) fn validate(lot: &LotSnapshot) -> Result<(), HousingError> {
    let Some(f) = lot.farm.as_deref() else {
        return Ok(());
    };
    if plot_id(lot.property_id) != Some(f.plot)
        || f.xp > 90_000
        || f.objects.len() > MAX_OBJECTS
        || f.drops.len() > treasure::MAX_FINDS
        || f.drops.iter().any(|(&id, d)| {
            !(FIRST..f.next).contains(&id) || f.objects.contains_key(&id) || !d.valid()
        })
        || f.objects.get(&VENDING).is_none_or(|o| o.kind != Vending)
        || f.count() > f.capacity()
        || !(FIRST..FIRST + (1 << 53)).contains(&f.next)
        || [Shed, Well, Market, Machine]
            .iter()
            .any(|&kind| f.objects.values().filter(|o| o.kind == kind).count() != 1)
    {
        return Err(HousingError::CorruptSnapshot);
    }
    for (&id, &obj) in &f.objects {
        if !(VENDING..f.next).contains(&id)
            || (obj.kind == Vending) != (id == VENDING)
            || obj.tint < 0 || (obj.tint != 0 && obj.kind.item().is_none())
            || !f.fits(obj, Some(id))
        {
            return Err(HousingError::CorruptSnapshot);
        }
        if let Growing(p) = obj.kind {
            let c = p.spec();
            if c.rank > f.rank()
                || c.id == 1 && f.plot != 5
                || p.damage > 4
                || p.watered.is_some_and(|t| t < p.planted)
                || p.single_points.is_some_and(|n| !p.fertilized || p.watered.is_none() || n >= c.seconds)
            {
                return Err(HousingError::CorruptSnapshot);
            }
        }
    }
    Ok(())
}
