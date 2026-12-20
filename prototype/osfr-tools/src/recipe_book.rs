//! Recipe-book start (client request 26/24) at a real crafting station, and the
//! recipe window a station interaction opens (server command 26/25, [`open_window`]).
//!
//! Recovered client facts: the recipe window calls `Ui.RecipeStart(recipe)`
//! (`ScriptsBase.lua:29430,29543,43142`), native `RequestRecipeStart 00c23970`
//! builds `CommandPacketRecipeStart` via `00c14b30` (command sub-opcode 0x18,
//! recipe dword at +0x10) and sends it through `00c22460`. Serializer
//! `00c21290` calls the command-header writer `0090ac70` for the family u16
//! (26) and sub u16 (24), then writes the dword at +0x10, and nothing else:
//! the body is exactly `26,0, 24,0, recipe:i32`. The client sends only the
//! recipe id; job, station, ingredients and rank are never client-supplied.
//!
//! Everything below the decode is reconstructed server policy (R): the
//! original station and learned-recipe rules were not recovered, so a start
//! needs a learned recipe, the matching active job, an idle crafting service,
//! a server-known station of that job within its interaction radius, and
//! `begin_recipe`'s own rank and exact-ingredient gate. Every refusal happens
//! before any state changes and carries a chat line for the player.
use crate::{
    chat,
    cooking::Cooking,
    forging::Forging,
    opening::{OpeningActor, OpeningTrigger},
    recipes::{CraftingJob, RecipeCatalog},
    smelting::Smelting,
};
use serde::Deserialize;
use std::{collections::BTreeSet, fs, io, path::Path};

pub const FAMILY: u16 = 26;
pub const SUB: u16 = 24;
/// 26/24 is family, sub and one i32.
const LEN: usize = 8;
const STATION_FILE: &str = "crafting_stations.json";
const MAX_STATION_FILE_BYTES: u64 = 64 * 1024;

/// Decode a 26/24 body. `Ok(None)` means another message; a recognised header
/// with any other length is malformed (hostile or corrupt).
pub fn decode(inner: &[u8]) -> io::Result<Option<i32>> {
    if inner.len() < 4 || inner[..2] != FAMILY.to_le_bytes() || inner[2..4] != SUB.to_le_bytes() {
        return Ok(None);
    }
    if inner.len() != LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "malformed recipe start request",
        ));
    }
    Ok(Some(i32::from_le_bytes(inner[4..8].try_into().unwrap())))
}

/// A crafting station the server knows about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Station {
    pub job: CraftingJob,
    pub zone_id: u32,
    pub position: [f32; 3],
    pub radius: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct CraftingStationFile {
    schema_version: u32,
    provenance: String,
    stations: Vec<WorldStationRule>,
}

/// A content model that acts as a crafting station wherever the world places it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct WorldStationRule {
    pub model_id: u32,
    pub job: CraftingJob,
    pub interact_range: f32,
    pub source: String,
}

/// Load the optional world-station model table. A missing file keeps the
/// opening stations available and leaves other world models inert.
pub fn load_world_station_rules(directory: &Path) -> io::Result<Vec<WorldStationRule>> {
    let path = directory.join(STATION_FILE);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    if fs::metadata(&path)?.len() > MAX_STATION_FILE_BYTES {
        return Err(invalid("crafting station file is too large"));
    }
    let file: CraftingStationFile =
        serde_json::from_slice(&fs::read(path)?).map_err(|error| invalid(error.to_string()))?;
    if file.schema_version != 1 || file.provenance.trim().is_empty() {
        return Err(invalid("invalid crafting station metadata"));
    }
    let mut models = BTreeSet::new();
    for station in &file.stations {
        if station.model_id == 0
            || !models.insert(station.model_id)
            || !station.interact_range.is_finite()
            || !(0.1..=100.0).contains(&station.interact_range)
            || station.source.trim().is_empty()
        {
            return Err(invalid("invalid world crafting station"));
        }
    }
    Ok(file.stations)
}

/// (R) Resolve placed world actors through the content's model table.
pub fn world_stations(
    rules: &[WorldStationRule],
    actors: impl IntoIterator<Item = (u32, u32, [f32; 3])>,
) -> Vec<Station> {
    let mut stations = Vec::new();
    for (zone_id, model_id, position) in actors {
        let Some(rule) = rules.iter().find(|rule| rule.model_id == model_id) else {
            continue;
        };
        if !position.iter().all(|value| value.is_finite()) {
            continue;
        }
        push_unique(
            &mut stations,
            Station {
                job: rule.job,
                zone_id,
                position,
                radius: rule.interact_range,
            },
        );
    }
    stations
}

/// Add `extra` to `stations`, retaining one entry per job, zone and position.
pub fn merge_stations(stations: &mut Vec<Station>, extra: impl IntoIterator<Item = Station>) {
    for station in extra {
        push_unique(stations, station);
    }
}

fn push_unique(stations: &mut Vec<Station>, station: Station) {
    if !stations.iter().any(|current| {
        current.job == station.job
            && current.zone_id == station.zone_id
            && current.position == station.position
    }) {
        stations.push(station);
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// (R) The job of an opening craft actor: objective ids 2001/2002/2003 are the
/// stove, furnace and anvil.
pub fn opening_job(recipe_id: u32) -> Option<CraftingJob> {
    [
        CraftingJob::Chef,
        CraftingJob::Blacksmith,
        CraftingJob::Miner,
    ]
    .into_iter()
    .find(|job| job.opening_recipe_id() == recipe_id)
}

/// The opening world's craft actors. `load_world_station_rules` adds the
/// ordinary world actors placed with the same client models.
pub fn stations(actors: &[OpeningActor]) -> Vec<Station> {
    actors
        .iter()
        .filter_map(|actor| {
            let Some(OpeningTrigger::Craft { recipe_id }) = &actor.action else {
                return None;
            };
            let job = opening_job(*recipe_id)?;
            Some(Station {
                job,
                zone_id: actor.zone_id,
                position: actor.position,
                radius: actor.interaction_radius,
            })
        })
        .collect()
}

/// Server-owned facts about the requesting player.
pub struct Player<'a> {
    pub zone_id: u32,
    pub position: [f32; 3],
    pub active_profile: i32,
    /// Rank of `active_profile`.
    pub job_rank: u8,
    pub learned: &'a BTreeSet<u32>,
    /// Owned, non-rental item totals.
    pub available: &'a [(i32, u32)],
    /// Any live activity that owns the character, including chess and battles.
    pub in_activity: bool,
    /// L098 (R): Play on the recipe's Games window row; no station needed (the live list made
    /// every recipe row joinable by rank, and the window works anywhere). Every other gate holds.
    pub anywhere: bool,
}

/// The three crafting services; `None` when that movie is not loaded.
pub struct Services<'a> {
    pub cooking: Option<&'a mut Cooking>,
    pub smelting: Option<&'a mut Smelting>,
    pub forging: Option<&'a mut Forging>,
}

/// Ingredients consumed and items, XP granted by one completed craft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftTransaction {
    pub consumes: Vec<(i32, u32)>,
    pub grants: Vec<(i32, u32)>,
    pub experience_points: u32,
}

/// The completion record shared by the three crafting movies.
#[derive(Default, Debug)]
pub struct CraftOutcome {
    pub replies: Vec<Vec<u8>>,
    pub transaction: Option<CraftTransaction>,
    pub completed: bool,
    pub changed: bool,
    /// A won craft's coins and wheel slot (`minigame_rewards.json`, C4/C9); the stars are the
    /// transaction's `experience_points`. `None` for a recipe the table does not list.
    pub payout: Option<crate::minigame::WinPayout>,
}

/// The started run. The caller applies it exactly like a tutorial start.
pub enum Started {
    Cooking(CraftOutcome),
    Smelting(CraftOutcome),
    Forging(CraftOutcome),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Busy,
    UnknownRecipe,
    NotLearned,
    WrongJob(CraftingJob),
    NoStation(CraftingJob),
    RankTooLow,
    MissingIngredients,
    Unavailable,
}

impl Refusal {
    pub fn message(&self) -> &'static str {
        match self {
            Self::Busy => "Finish what you are doing before you start crafting.",
            Self::UnknownRecipe => "That recipe is not available.",
            Self::NotLearned => "You have not learned that recipe yet.",
            Self::WrongJob(CraftingJob::Chef) => "Switch to Chef to make that recipe.",
            Self::WrongJob(CraftingJob::Blacksmith) => "Switch to Blacksmith to make that recipe.",
            Self::WrongJob(CraftingJob::Miner) => "Switch to Miner to make that recipe.",
            Self::NoStation(CraftingJob::Chef) => "Move closer to a cooking station.",
            Self::NoStation(CraftingJob::Blacksmith) => "Move closer to an anvil.",
            Self::NoStation(CraftingJob::Miner) => "Move closer to a furnace.",
            Self::RankTooLow => "Your job rank is too low for that recipe.",
            Self::MissingIngredients => "You do not have the ingredients for that recipe.",
            Self::Unavailable => "That recipe cannot be made right now.",
        }
    }

    /// Player-visible chat line (15/3 system message).
    pub fn feedback(&self) -> Vec<u8> {
        chat::system(self.message())
    }
}

/// (R) True when `position` is inside any station of `job` in `zone_id`.
/// NaN or infinite coordinates make this false.
pub fn near_any(stations: &[Station], job: CraftingJob, zone_id: u32, position: [f32; 3]) -> bool {
    stations.iter().any(|station| {
        station.job == job
            && station.zone_id == zone_id
            && station
                .position
                .iter()
                .zip(position)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f32>()
                <= station.radius.powi(2)
    })
}

/// The answer to client 26/8 on a station actor of `job`: the recipe window, or
/// the refusal line a 26/24 start there would give (no station in reach). Live
/// opened it on any job and switched at the offer (`-zp-94_-ImE_24.00`).
///
/// The window is server command 26/25 `CommandPacketShowRecipeWindow` (ctor
/// `00a987a0`, sub 0x19): family-26 dispatcher jump table `00aa2620` case 25
/// calls `00aa0920`, whose reader `00a9d110` takes the header and two i32 and
/// refuses unread bytes, so the body is exactly `26,0, 25,0, filter, 0`. A
/// non-zero filter lists the learned rows whose `RecipeData+0x24` (the filter
/// column, reader `0090a720`) equals it (`00c8cd70`), then Lua
/// `RecipeHandler:Show` opens the window.
pub fn open_window(
    job: CraftingJob,
    zone_id: u32,
    position: [f32; 3],
    stations: &[Station],
) -> Vec<u8> {
    if !near_any(stations, job, zone_id, position) {
        return Refusal::NoStation(job).feedback();
    }
    let mut packet = vec![26, 0, 25, 0];
    packet.extend(job.recipe_filter().to_le_bytes());
    packet.extend(0u32.to_le_bytes());
    packet
}

/// The catalog guarantees distinct ingredients; a player's stock can span stacks.
pub(crate) fn has_ingredients(
    mut required: impl Iterator<Item = (i32, u32)>,
    available: &[(i32, u32)],
) -> bool {
    required.all(|(definition, needed)| {
        let mut remaining = needed;
        available.iter().any(|&(id, count)| {
            if id == definition {
                remaining = remaining.saturating_sub(count);
            }
            remaining == 0
        })
    })
}

/// A repeated movie report may confirm a statistic, never revise it.
pub(crate) fn assign_stat(slot: &mut Option<f64>, value: f64) -> io::Result<()> {
    if slot.is_some_and(|old| old != value) {
        return Err(invalid("craft statistic replay changed value"));
    }
    *slot = Some(value);
    Ok(())
}

/// The job a recipe belongs to, when the catalogue has it.
pub fn job_of(catalog: &RecipeCatalog, recipe_id: i32) -> Option<CraftingJob> {
    let id = u32::try_from(recipe_id).ok()?;
    (catalog.records.iter())
        .find(|recipe| recipe.recipe_id == Some(id))
        .map(|recipe| recipe.job)
}

/// Start the recipe the client named. Validates in the order that reveals the
/// least (unknown before unlearned before location), then delegates to the
/// job service's own `begin_recipe`, which re-checks learned, rank and exact
/// ingredients. No state changes on any `Err`.
pub fn start(
    recipe_id: i32,
    catalog: &RecipeCatalog,
    player: &Player,
    stations: &[Station],
    services: Services,
) -> Result<Started, Refusal> {
    if player.in_activity {
        return Err(Refusal::Busy);
    }
    let recipe = u32::try_from(recipe_id)
        .ok()
        .and_then(|id| {
            catalog
                .records
                .iter()
                .find(|recipe| recipe.recipe_id == Some(id))
        })
        .ok_or(Refusal::UnknownRecipe)?;
    if !recipe
        .recipe_id
        .is_some_and(|id| player.learned.contains(&id))
    {
        return Err(Refusal::NotLearned);
    }
    if recipe.job.profile_id() != player.active_profile {
        return Err(Refusal::WrongJob(recipe.job));
    }
    let Services {
        cooking,
        smelting,
        forging,
    } = services;
    if cooking.as_deref().is_some_and(Cooking::active)
        || smelting.as_deref().is_some_and(Smelting::active)
        || forging.as_deref().is_some_and(Forging::active)
    {
        return Err(Refusal::Busy);
    }
    if !player.anywhere && !near_any(stations, recipe.job, player.zone_id, player.position) {
        return Err(Refusal::NoStation(recipe.job));
    }
    if recipe
        .required_job_rank
        .is_some_and(|required| player.job_rank < required)
    {
        return Err(Refusal::RankTooLow);
    }
    let required = recipe.ingredients.iter().map(|item| (item.definition_id, item.count));
    if !has_ingredients(required, player.available) {
        return Err(Refusal::MissingIngredients);
    }
    let profile = recipe.job.profile_id();
    let key = recipe.key.as_str();
    let (rank, available) = (player.job_rank, player.available);
    // `learned` is true: checked above against the same server-owned set.
    // Any service-side rejection (a recipe it does not carry) is Unavailable.
    let started = match recipe.job {
        CraftingJob::Chef => cooking
            .ok_or(Refusal::Unavailable)?
            .begin_recipe(profile, key, rank, true, available)
            .map(Started::Cooking),
        CraftingJob::Miner => smelting
            .ok_or(Refusal::Unavailable)?
            .begin_recipe(profile, key, rank, true, available)
            .map(Started::Smelting),
        CraftingJob::Blacksmith => forging
            .ok_or(Refusal::Unavailable)?
            .begin_recipe(profile, key, rank, true, available)
            .map(Started::Forging),
    };
    started.map_err(|_| Refusal::Unavailable)
}
