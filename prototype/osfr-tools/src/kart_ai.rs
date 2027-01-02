//! C6: server-driven AI racers for the kart race (`data/content/kart_ai.json`).
//!
//! ORIGINAL facts this module implements (the retail capture `racing-*-op33-sub*.bin` and the client's
//! own readers; nothing else is named or invented):
//!
//! * the live server filled a race with seven AI racers: a `35/2` AddNpc (the driver's name and body),
//!   then `33/11` CreateProxiedVehicleRace, `33/5` and `33/14` per racer, ahead of `33/4` NpcCount 7 and
//!   `33/1` state 4 (the dispatcher `00ba74d0` case 0xb accepts a creation only while the state is
//!   below 4, and state 4 waits for as many loaded NPC racers as `33/4` names). The captured seven
//!   35/2 bodies (frames 16794-17349) name Lily Leadfoot 19358, Zoomer Rex 19359, Jet Swiftpass 19363,
//!   Layla Octane 19361, Mai Redline 19362, Connor Rush 19364 and Screamin' Steven 19344; they differ
//!   only in actor guid, name, model and grid position, so one captured body is the template.
//! * the AI vehicle block ends with `u64 racer guid | 3 x 3 f32 basis | 3 f32 position | u8 | u8 slot`
//!   (the tail is 58 bytes in all six captured blocks); the racer guid is `(slot * 0x10) << 32 |
//!   0x01700652`.
//! * a `33/5` pose of a non-local racer names its racer by the slot in bits 3-5 of its control byte
//!   (case 5 of `00ba74d0`); the captured AI frames carry `slot << 3 | 0x40` and a monotone clock tail.
//! * the place is not computed by the client: every `33/14` carries it. `i32 @0x08` is the racer's place
//!   (0 = first), `f32 @0x0c` its gap to the leader in metres, `f32 @0x10` its distance still to run
//!   (the racer's `+0x1614`, which the results sort reads), `f32 @0x1d` the racer's current-lap clock
//!   (it restarts when a lap closes) and the four
//!   `u64` at `@0x29..` the four leading racer guids in order. The local racer's card is read from its
//!   own `33/14`: the top three from the guid list, the rest from `i32 @0x08` (`00ba1ea0`).
//! * the live server sent all eight racers' `33/14` in place order about every 50 ms.
//! * `00ce3330` publishes the racer's Finished flag when `laps >= lap limit`; the board
//!   also lists unfinished racers (`00ba2700`, Lua `ScoreScreen`, tYpKJNMh5Ns 03:18).
//!
//! RECONSTRUCTED (R) here, all tunable in `kart_ai.json`: the AI follows the track's ordered gate
//! waypoints as a closed loop at `loop length / lap_seconds * pace`; a racer starts on its grid slot
//! (the captured grid offsets) and joins the loop over `join_ms`; the lap times per track, the per-slot
//! pace, the rival rows, and the driving line through the coverage-track gates.
//!
//! Traffic is reconstructed. The surveyed route still controls height and the configured pace
//! is the free-running schedule. Following loses ground; a clear straight lets a driver recover
//! that loss. Only real pickup boosts advance the schedule; missile hits cost time.
//! Actual crossings, not the schedule, close AI laps.
use crate::{
    content::{SourceTag, check_sources},
    derby::DrivingBank,
    kart_entry::{self, ProxiedVehicle},
    kart_pickups::{BOOST_ITEM_TYPE, MINE_ITEM_TYPE, MISSILE_ITEM_TYPE, PickupSet, SHIELD_ITEM_TYPE},
    kart_weapons::{Driver, Drivers, WeaponKind, WeaponObservation, WeaponPose, WeaponState},
    kart_progress_native::{self, ProgressPayload},
    kart_service::{GateRule, KartServiceContent, SHIELD_DURATION_MS, ScheduledFrame},
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read},
    path::Path,
    sync::Arc,
};

pub const FILE: &str = "kart_ai.json";
const MAX_FILE: usize = 256 * 1024;
/// ORIGINAL: the client keeps eight racer slots; slot 0 is the local racer.
pub const MAX_AI: usize = 7;
const MAX_BLOCK: usize = 8192;
/// ORIGINAL: bytes after the owner guid in a 33/11 block: guid + pose (48) + `u8` + `u8 slot`.
const BLOCK_TAIL: usize = 58;
const GUID_LOW: u64 = 0x0170_0652;
/// ORIGINAL: `FLT_MAX`, the captured not-yet-finished `33/14` distance and best lap.
const FLT_MAX_BITS: u32 = 0x7f7f_ffff;
/// (R) Base of the AI pose clock tail; the capture's is a client clock in the 2.88e9 range.
const CLOCK_BASE: u32 = 2_881_000_000;

// (R) A one-second look ahead and lane change. The speedster/zipster collision body is
// 2.10 x 3.68 m; the moving Wildwood 33/5s show aligned passes ~3 m apart (slots 2/3).
const PREVIEW_S: f64 = 1.0;
const LANE_M: f64 = 3.0;
const GAP_M: f64 = 4.0;
// Retail racing 33/5, frames 38225..38633: slot 2 switches from 0x40 to 0x44
// (apart from slot bits) for 2.49 s, 35 -> 37.5 m/s. Slot 6 also has 2.44 s runs.
const BOOST_MS: u64 = 2_500;
const BOOST_MPS: f64 = 2.5;
const BOOST_BIT: u8 = 4;
// (R) Contact effects ramp in/out over several pose updates, never move a kart directly.
pub(crate) const HIT_MS: u64 = 1_500;
const RAMP_MS: u64 = 350;

fn d_pose() -> u64 {
    50
}
fn d_board() -> u64 {
    500
}
fn d_join() -> u64 {
    6_000
}
fn d_true() -> bool {
    true
}

/// One AI racer's tunables. Slot 1..=7; the grid offset is metres to the right of and ahead of the
/// local racer's grid slot (the captured grid).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiRacerSpec {
    pub slot: u8,
    pub name_string_id: i32,
    pub model_id: i32,
    /// Fraction of the track's top lap speed.
    pub pace: f32,
    pub right_m: f32,
    pub ahead_m: f32,
    /// Index into `vehicles`: which captured kart body this racer drives.
    pub look: usize,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackPace {
    /// Seconds the pace-1.0 racer needs for one loop of the track's gate waypoints.
    pub lap_seconds: f32,
    /// `race_mini_map` initMap selector. Older track files keep the captured map.
    pub minimap: Option<u8>,
    /// One-based coverage leaves in driving order, starting at the end of the grid straight.
    #[serde(default)]
    pub drive_gates: Option<Vec<u32>>,
}

/// A race-specific driver using the grid position and kart of `slot`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowDriver {
    pub slot: u8,
    pub name_string_id: i32,
    pub model_id: i32,
    pub pace: f32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiRow {
    pub game_id: u32,
    /// Multiplies every AI pace on this row; unset is 1.
    #[serde(default)]
    pub pace_scale: Option<f32>,
    /// Highest occupied AI slot on a reduced starting grid (slot zero is the player).
    #[serde(default)]
    pub opponents: Option<u8>,
    /// Only a "place higher than" goal compares the finish to a single driver.
    #[serde(default)]
    pub rival: Option<RowDriver>,
    /// Championship opponents are part of the field, not individual win conditions.
    #[serde(default)]
    pub lineup: Vec<RowDriver>,
}

/// One captured AI kart body: the `33/11` name, its first attribute and the verbatim block.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiVehicleSpec {
    pub body_asset: String,
    pub first_attribute: f32,
    pub block_hex: String,
}

/// Gate-loop arc, chassis Y and optional signed right offset, all in metres.
#[derive(Clone, Copy, Debug, Deserialize)]
struct Station(f64, f64, #[serde(default)] f64);

/// Grid poses are spawn poses, not the moving vehicle's road clearance. The approach
/// starts at the grid and runs once; lap heights are keyed by horizontal arc metres.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Road {
    grid_y: Option<[f64; MAX_AI]>,
    approach: Vec<[f64; 3]>,
    heights: Vec<Station>,
    // Optional bounded world-space surveys, not a property of the lap profile.
    #[serde(skip)]
    banks: Arc<[DrivingBank]>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AiFile {
    schema_version: u32,
    #[serde(default = "d_pose")]
    pose_interval_ms: u64,
    #[serde(default = "d_board")]
    board_interval_ms: u64,
    #[serde(default = "d_join")]
    join_ms: u64,
    /// Send each racer's 35/2 AddNpc first (the driver's name); (R) from the capture's frame gaps.
    #[serde(default = "d_true")]
    driver_npcs: bool,
    /// One captured 35/2 AddNpc (334 bytes, the inner frame); a driver is this body with its guid,
    /// name, model and grid position replaced.
    driver_npc_hex: String,
    racers: Vec<AiRacerSpec>,
    tracks: BTreeMap<String, TrackPace>,
    #[serde(default)]
    roads: BTreeMap<String, Road>,
    rows: Vec<AiRow>,
    vehicles: Vec<AiVehicleSpec>,
    source: Vec<SourceTag>,
}

fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect()
}

/// The ORIGINAL racer guid of a slot.
pub fn racer_guid(slot: u8) -> u64 {
    ((u64::from(slot) * 0x10) << 32) | GUID_LOW
}

/// The loaded table: dormant (`None`) without `kart_ai.json`.
#[derive(Clone, Debug)]
pub struct KartAi {
    file: AiFile,
    shared: Arc<Shared>,
}

/// The captured bytes every field of a race reuses; shared, never copied per race.
#[derive(Debug)]
struct Shared {
    /// (body asset, first attribute) per captured kart.
    vehicles: Vec<(String, f32)>,
    blocks: Vec<Vec<u8>>,
    driver: Vec<u8>,
}

impl KartAi {
    pub(crate) fn minimap(&self, scene: &str) -> Option<u8> {
        self.file.tracks.get(scene)?.minimap
    }

    /// The grid and the moving field must use the same first straight. Collision leaves
    /// are not ordered, and some leaves belong to mutually exclusive branches.
    pub(crate) fn orient_grid(&self, track: &mut crate::kart_tracks::TrackPackage) -> io::Result<()> {
        let scene = &track.scene.scene;
        let Some(order) = self.file.tracks.get(scene).and_then(|p| p.drive_gates.as_ref()) else {
            return Ok(());
        };
        let race = &track.race;
        let bad = || invalid(format!("invalid kart AI drive_gates for {scene}"));
        let Some(GateRule::Coverage { finish_gate, min_gates }) = race.gate_rule else {
            return Err(bad());
        };
        if order.len() < (min_gates as usize + 1).max(3) || !order.contains(&finish_gate) {
            return Err(bad());
        }
        let mut seen = [false; crate::kart_service::MAX_GATES];
        for &gate in order {
            if gate == 0
                || gate as usize > race.gates.len()
                || gate as usize > seen.len()
                || std::mem::replace(&mut seen[gate as usize - 1], true)
            {
                return Err(bad());
            }
        }
        // The first lap gate may be around a bend or above the entrance tunnel.
        let [x, _, z] = self.file.roads.get(scene).map_or_else(
            || race.gates[order[0] as usize - 1].position.map(f64::from),
            |road| road.approach[1],
        );
        let [gx, _, gz] = race.start_position.map(f64::from);
        if (x - gx).hypot(z - gz) < 1.0 {
            return Err(bad());
        }
        track.heading_deg = (x - gx).atan2(z - gz).to_degrees() as f32;
        Ok(())
    }

    fn read_table(directory: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
        let path = directory.join(name);
        let metadata = match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
            Ok(m) => m,
        };
        if !metadata.is_file() {
            return Err(invalid(format!("{name} must be a regular file")));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take((MAX_FILE + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_FILE {
            return Err(invalid(format!("{name} exceeds 256 KiB")));
        }
        Ok(Some(bytes))
    }

    pub fn load(directory: &Path) -> io::Result<Option<Self>> {
        let Some(bytes) = Self::read_table(directory, FILE)? else { return Ok(None) };
        let mut file: AiFile = serde_json::from_slice(&bytes).map_err(invalid)?;
        if let Some(bytes) = Self::read_table(directory, "kart_banks.json")? {
            let banks: BTreeMap<String, Vec<DrivingBank>> = serde_json::from_slice(&bytes).map_err(invalid)?;
            for (scene, strips) in banks {
                let bad = || invalid(format!("invalid kart AI bank for {scene}"));
                let road = file.roads.get_mut(&scene).ok_or_else(bad)?;
                if strips.len() > 16 || strips.iter().any(|b| b.max_grip.is_some() || !b.valid()) {
                    return Err(bad());
                }
                road.banks = strips.into();
            }
        }
        let finite = |v: f32| v.is_finite();
        let mut slots = BTreeSet::new();
        if file.schema_version != 1
            || file.racers.is_empty()
            || file.racers.len() > MAX_AI
            || file.vehicles.is_empty()
            || file.vehicles.len() > MAX_AI
            || !(10..=5_000).contains(&file.pose_interval_ms)
            || !(20..=10_000).contains(&file.board_interval_ms)
            || file.join_ms > 60_000
            || file.rows.len() > 128
            || file.tracks.is_empty()
            || file.tracks.len() > 16
        {
            return Err(invalid("invalid kart ai file"));
        }
        for racer in &file.racers {
            if !(1..=MAX_AI as u8).contains(&racer.slot)
                || !slots.insert(racer.slot)
                || !(0.2..=1.5).contains(&racer.pace)
                || !finite(racer.right_m)
                || !finite(racer.ahead_m)
                || racer.right_m.abs() > 200.0
                || racer.ahead_m.abs() > 500.0
                || racer.look >= file.vehicles.len()
                || racer.name_string_id <= 0
                || racer.model_id <= 0
            {
                return Err(invalid(format!("invalid kart ai racer {}", racer.slot)));
            }
        }
        for pace in file.tracks.values() {
            if pace.minimap.is_some_and(|id| !(1..=7).contains(&id)) {
                return Err(invalid("kart minimap must name a client map (1-7)"));
            }
            if !(5.0..=600.0).contains(&pace.lap_seconds) {
                return Err(invalid("invalid kart ai lap seconds"));
            }
        }
        for (scene, road) in &file.roads {
            let h = &road.heights;
            if !file.tracks.contains_key(scene)
                || road.approach.len() < 2
                || road.approach.iter().flatten().chain(road.grid_y.iter().flatten())
                    .any(|v| !v.is_finite() || v.abs() > 20_000.0)
                || h.len() < 2
                || h.iter().any(|&Station(s, y, side)| {
                    !(0.0..=20_000.0).contains(&s) || y.abs() > 20_000.0 || !y.is_finite()
                        || !(-50.0..=50.0).contains(&side)
                })
                || h[0].0 != 0.0
                || h.windows(2).any(|w| w[0].0 >= w[1].0)
                || h[0].1 != h[h.len() - 1].1 || h[0].2 != h[h.len() - 1].2
            {
                return Err(invalid(format!("invalid kart AI road for {scene}")));
            }
        }
        let mut rows = BTreeSet::new();
        for row in &file.rows {
            let scale_ok = row.pace_scale.is_none_or(|s| (0.1..=2.0).contains(&s));
            let field_ok = row.opponents.is_none_or(|n| {
                n > 0 && (1..=n).all(|slot| slots.contains(&slot))
            });
            let mut occupied = [false; MAX_AI + 1];
            let drivers_ok = row.rival.iter().chain(&row.lineup).all(|r| {
                slots.contains(&r.slot)
                    && row.opponents.is_none_or(|n| r.slot <= n)
                    && !std::mem::replace(&mut occupied[r.slot as usize], true)
                    && (0.2..=1.5).contains(&r.pace)
                    && r.name_string_id > 0
                    && r.model_id > 0
            });
            if row.game_id == 0 || !rows.insert(row.game_id) || !scale_ok || !drivers_ok || !field_ok {
                return Err(invalid(format!("invalid kart ai row {}", row.game_id)));
            }
        }
        let mut blocks = Vec::new();
        for vehicle in &file.vehicles {
            let block = unhex(&vehicle.block_hex)
                .filter(|b| (BLOCK_TAIL..=MAX_BLOCK).contains(&b.len()))
                .ok_or_else(|| invalid("kart ai vehicle block"))?;
            if vehicle.body_asset.is_empty()
                || vehicle.body_asset.len() > 128
                || !vehicle.first_attribute.is_finite()
            {
                return Err(invalid("kart ai vehicle"));
            }
            blocks.push(block);
        }
        let driver = unhex(&file.driver_npc_hex)
            .filter(|d| d.len() >= 53 && d.len() <= 1024 && d[..4] == [35, 0, 2, 0])
            .ok_or_else(|| invalid("kart ai driver body"))?;
        let vehicles = file
            .vehicles
            .iter()
            .map(|v| (v.body_asset.clone(), v.first_attribute))
            .collect();
        check_sources("kart ai", &file.source).map_err(invalid)?;
        let shared = Arc::new(Shared {
            vehicles,
            blocks,
            driver,
        });
        Ok(Some(Self { file, shared }))
    }

    /// (R) Rest the local chassis on the same surveyed starting road as the AI.
    pub(crate) fn local_grid(
        &self,
        scene: &str,
        mut position: [f32; 3],
        basis: [f32; 9],
    ) -> Option<([f32; 3], [f32; 9])> {
        let road = self.file.roads.get(scene)?;
        position[1] = road.approach[0][1] as f32;
        let basis = road.banks.iter().find_map(|bank| bank.sample(position[0], position[2]))
            .map_or(basis, |(_, [gx, gz])| {
                let (x, z) = (f64::from(basis[6]), f64::from(basis[8]));
                let n = x.hypot(z).max(1e-9);
                road_basis(x / n, z / n, f64::from(gx), f64::from(gz))
            });
        Some((position, basis))
    }

    /// The field row `row` races against on `scene`, when the file names that track. `basis` is the
    /// track's start basis (row-major 3 x 3, forward in row 2) and `race.start_position` the local grid.
    pub fn field(
        &self,
        row: Option<u32>,
        scene: &str,
        race: &KartServiceContent,
        basis: [f32; 9],
    ) -> Option<AiField> {
        let pace = self.file.tracks.get(scene)?;
        let row_cfg = row.and_then(|id| self.file.rows.iter().find(|r| r.game_id == id));
        let scale = f64::from(row_cfg.and_then(|r| r.pace_scale).unwrap_or(1.0));
        let start = race.start_position.map(f64::from);
        let finish = match race.gate_rule {
            Some(GateRule::Coverage { finish_gate, .. }) => finish_gate,
            None => race.gates.len() as u32,
        };
        let (mut path, mut finish_index) = if let Some(order) = &pace.drive_gates {
            let finish_index = order.iter().position(|&id| id == finish)?;
            let points = order
                .iter()
                .map(|id| {
                    let gate = race.gates.get(id.checked_sub(1)? as usize)?;
                    Some(gate.position.map(f64::from))
                })
                .collect::<Option<Vec<_>>>()?;
            (Path3::new(points)?, finish_index)
        } else {
            let path = Path3::new(race.gates.iter().map(|g| g.position.map(f64::from)).collect())?;
            (path, finish.checked_sub(1)? as usize)
        };
        let road = self.file.roads.get(scene);
        let approach = if let Some(road) = road {
            (path, finish_index) = path.survey(&road.heights, finish_index)?;
            let mut points = Vec::with_capacity(road.approach.len() + 1);
            points.extend_from_slice(&road.approach);
            points.push(path.at(0.0));
            Some(Arc::new(Path3::open(points)?))
        } else if pace.drive_gates.is_some() {
            Some(Arc::new(Path3::open(vec![start, path.pts[0]])?))
        } else {
            None
        };
        let len = path.len;
        let s_finish = *path.cum.get(finish_index)?;
        let s_grid = approach.as_ref().map_or_else(
            || path.project(start),
            |line| -line.len,
        );
        // A finish at the end of the approach still needs a full circuit.
        let mut d0 = (s_finish - s_grid.max(0.0)).rem_euclid(len);
        if d0 < 0.5 * len {
            d0 += len;
        }
        d0 -= s_grid.min(0.0);
        let laps = race.laps.max(1);
        let total = d0 + f64::from(laps - 1) * len;
        let top_speed = len / f64::from(pace.lap_seconds);
        let right = [f64::from(basis[0]), f64::from(basis[2])];
        let fwd = [f64::from(basis[6]), f64::from(basis[8])];
        let limit = row_cfg.and_then(|cfg| cfg.opponents).unwrap_or(MAX_AI as u8);
        let mut racers = Vec::with_capacity(usize::from(limit).min(self.file.racers.len()));
        for spec in self.file.racers.iter().filter(|r| r.slot <= limit) {
            let rival = row_cfg
                .and_then(|r| r.rival.as_ref())
                .filter(|r| r.slot == spec.slot);
            let driver = rival.or_else(|| row_cfg?.lineup.iter().find(|r| r.slot == spec.slot));
            let (name_string_id, model_id, spec_pace) = match driver {
                Some(r) => (r.name_string_id, r.model_id, f64::from(r.pace)),
                None => (spec.name_string_id, spec.model_id, f64::from(spec.pace) * scale),
            };
            let (r_m, a_m) = (f64::from(spec.right_m), f64::from(spec.ahead_m));
            // The outer rear slot can fall beyond the edge of the starting
            // bank. Keep the captured spacing wherever the strip supports it.
            let mut inset = 0.0_f64;
            if a_m == 0.0 && let Some(bank) = road.and_then(|road| {
                road.banks.iter().find(|b| b.sample(start[0] as f32, start[2] as f32).is_some())
            }) {
                while inset.abs() < r_m.abs() * 0.5 {
                    let lane = r_m + inset;
                    if bank.sample((start[0] + right[0] * lane) as f32, (start[2] + right[1] * lane) as f32).is_some() {
                        break;
                    }
                    inset -= r_m.signum();
                }
            }
            let grid = [
                start[0] + right[0] * (r_m + inset) + fwd[0] * a_m,
                road.and_then(|r| r.grid_y.as_ref()).map_or(start[1], |ys| ys[spec.slot as usize - 1]),
                start[2] + right[1] * (r_m + inset) + fwd[1] * a_m,
            ];
            racers.push(Racer {
                slot: spec.slot,
                guid: racer_guid(spec.slot),
                name_string_id,
                model_id,
                speed: top_speed * spec_pace,
                drive: Drive::default(),
                preferred: 0.0,
                pose: None,
                pickup_sample: None,
                ahead: a_m,
                grid_lane: r_m,
                inset,
                grid,
                look: spec.look,
                rival: rival.is_some(),
            });
        }
        racers.sort_by_key(|r| r.slot);
        // (R) The quickest kart takes the surveyed line. The others keep some
        // of their grid side through the lap, reserving the shoulders for passes.
        let fastest = racers.iter().map(|r| r.speed).fold(0.0, f64::max);
        for r in &mut racers {
            // A central grid slot has no preferred side (f64::signum treats +0 as right).
            r.preferred = r.grid_lane.clamp(-1.0, 1.0) * ((1.0 - r.speed / fastest) * 8.0).min(1.2);
        }
        Some(AiField {
            shared: Arc::clone(&self.shared),
            driver_npcs: self.file.driver_npcs,
            racers,
            path: Arc::new(path),
            approach,
            banks: road.map(|r| Arc::clone(&r.banks)),
            s_grid,
            d0,
            total,
            laps,
            basis,
            join_s: self.file.join_ms as f64 / 1000.0,
            pose_interval_ms: self.file.pose_interval_ms,
            board_interval_ms: self.file.board_interval_ms,
            started_ms: None,
            simulated_ms: 0,
            max_race_ms: race.bounds.max_race_ms,
            max_speed: f64::from(race.bounds.max_speed_mps),
            local_traffic: None,
            local_sample: None,
            registered_ms: 0,
            next_pose_ms: 0,
            next_board_ms: 0,
            p_local: 0.0,
            laps_done: 0,
            local_lap_start_s: 0.0,
            finished: None,
        })
    }
}

#[derive(Clone, Debug)]
struct Path3 {
    pts: Vec<[f64; 3]>,
    /// Arc length at each point, including the final endpoint.
    cum: Vec<f64>,
    len: f64,
}

impl Path3 {
    fn new(mut pts: Vec<[f64; 3]>) -> Option<Self> {
        if pts.len() < 3 || pts.iter().flatten().any(|v| !v.is_finite()) {
            return None;
        }
        pts.push(pts[0]);
        Self::open(pts).filter(|path| path.len > 10.0)
    }

    fn open(pts: Vec<[f64; 3]>) -> Option<Self> {
        let mut cum = Vec::with_capacity(pts.len());
        let mut len = 0.0;
        cum.push(len);
        for pair in pts.windows(2) {
            len += dist2(pair[0], pair[1]);
            cum.push(len);
        }
        (len > 0.0 && len.is_finite()).then_some(Self { pts, cum, len })
    }

    // Bake the survey once. A signed offset is relative to the centred 30 m
    // chord, not the next gate (which would jump discontinuously at a turn).
    // Interpolate the world offsets across intervening gates, then remeasure
    // the driven line so a detour doesn't teleport through extra metres.
    fn survey(&self, stations: &[Station], finish: usize) -> Option<(Self, usize)> {
        let scale = self.len / stations.last()?.0;
        let mut pts = Vec::with_capacity(stations.len() + self.pts.len());
        let mut gate = 0;
        let mut finish_index = None;
        let mut prev = (0.0, [0.0; 3]);
        for &Station(s, y, side) in stations {
            let arc = (s * scale).min(self.len);
            let mut offset = [0.0, y, 0.0];
            if side != 0.0 {
                let a = self.at((arc - 15.0).rem_euclid(self.len));
                let b = self.at((arc + 15.0).rem_euclid(self.len));
                let k = side / dist2(a, b).max(1e-9);
                offset[0] = (b[2] - a[2]) * k;
                offset[2] = (a[0] - b[0]) * k;
            }
            while gate < self.cum.len() && self.cum[gate] <= arc {
                if gate == finish {
                    finish_index = Some(pts.len());
                }
                if self.cum[gate] < arc {
                    let t = (self.cum[gate] - prev.0) / (arc - prev.0);
                    let [x, _, z] = self.pts[gate];
                    let base = [x, 0.0, z];
                    pts.push(std::array::from_fn(|i| base[i] + prev.1[i] + t * (offset[i] - prev.1[i])));
                }
                gate += 1;
            }
            let [x, _, z] = self.at(arc);
            pts.push([x + offset[0], y, z + offset[2]]);
            prev = (arc, offset);
        }
        Some((Self::open(pts)?, finish_index?))
    }

    fn at(&self, arc: f64) -> [f64; 3] {
        let i = self.cum.partition_point(|&s| s <= arc).clamp(1, self.cum.len() - 1);
        let t = ((arc - self.cum[i - 1]) / (self.cum[i] - self.cum[i - 1]).max(1e-6)).clamp(0.0, 1.0);
        let (a, b) = (self.pts[i - 1], self.pts[i]);
        std::array::from_fn(|axis| a[axis] + (b[axis] - a[axis]) * t)
    }

    /// Compare decks in 3D; arc distance itself is still horizontal.
    fn project(&self, p: [f64; 3]) -> f64 {
        let mut best = (f64::MAX, 0.0);
        for (i, pair) in self.pts.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
            let l2 = (dx * dx + dz * dz).max(1e-9);
            let t = (((p[0] - a[0]) * dx + (p[2] - a[2]) * dz) / l2).clamp(0.0, 1.0);
            let d = distance_sq(p, std::array::from_fn(|j| a[j] + t * (b[j] - a[j])));
            if d < best.0 {
                best = (d, self.cum[i] + t * (self.cum[i + 1] - self.cum[i]));
            }
        }
        best.1
    }
}

fn distance_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

fn road_basis(sin: f64, cos: f64, gx: f64, gz: f64) -> [f32; 9] {
    let slope = gx * sin + gz * cos;
    let flat = 1.0 / slope.hypot(1.0);
    let (fx, fy, fz) = (sin * flat, slope * flat, cos * flat);
    let uy = 1.0 / (1.0 + gx * gx + gz * gz).sqrt();
    let (ux, uz) = (-gx * uy, -gz * uy);
    [
        uy * fz - uz * fy, uz * fx - ux * fz, ux * fy - uy * fx,
        ux, uy, uz,
        fx, fy, fz,
    ].map(|v| v as f32)
}

#[derive(Clone, Debug)]
struct Racer {
    slot: u8,
    guid: u64,
    name_string_id: i32,
    model_id: i32,
    /// Metres per second along the loop.
    speed: f64,
    drive: Drive,
    preferred: f64,
    /// Pose already sampled for the wire, and last contact check (race clock, XYZ).
    pose: Option<(u64, WeaponPose)>,
    pickup_sample: Option<(u64, [f32; 3])>,
    /// Metres ahead of the local grid slot at the start.
    ahead: f64,
    grid_lane: f64,
    inset: f64,
    grid: [f64; 3],
    look: usize,
    rival: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Drive {
    lost_m: f64,
    /// Signed item gain is independent of the recoverable traffic delay.
    item_m: f64,
    boost_until: u64,
    shield_until: u64,
    slow_until: u64,
    speed: f64,
    lane: f64,
    lateral_speed: f64,
    reserve_ms: u64,
    lap_start: f64,
    last_lap: f64,
    best: f64,
}

impl Drive {
    fn free_speed(&self, speed: f64, at_ms: u64) -> f64 {
        let ramp = |left: u64, duration: u64| {
            left.min(duration - left).min(RAMP_MS) as f64 / RAMP_MS as f64
        };
        if at_ms < self.slow_until {
            speed * (1.0 - 0.55 * ramp(self.slow_until - at_ms, HIT_MS))
        } else if at_ms < self.boost_until {
            speed + BOOST_MPS * ramp(self.boost_until - at_ms, BOOST_MS)
        } else {
            speed
        }
    }

    // (R) Blend the preferred line into a full pass. Ease the steering at
    // both ends instead of instantly changing lateral speed by a lane/sec.
    fn offset(&self, preferred: f64) -> f64 {
        let u = self.lane.abs() / LANE_M;
        // Ease the first and last 200 ms only. A full smoothstep falls short of
        // the reserved shoulder mid-pass when the kart ahead brakes.
        let edge = u.min(1.0 - u);
        let ease = edge * (1.0 - 5.0 * edge).max(0.0).powi(2);
        let blend = if u < 0.5 { u - ease } else { u + ease };
        preferred + (self.lane.signum() * LANE_M - preferred) * blend
    }
}

#[derive(Clone, Copy, Debug)]
struct Traffic {
    arc: f64,
    lane: f64,
    speed: f64,
}

#[derive(Clone, Copy, Debug)]
struct LocalTraffic {
    at_ms: u64,
    position: [f64; 3],
    kart: Traffic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Local,
    Ai(usize),
}

/// The local racer's result once its last lap is in.
#[derive(Clone, Copy, Debug)]
struct LocalFinish {
    at_ms: u64,
    place: u8,
}

/// What the local racer's own `33/14` carries beyond its lap data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalBoard {
    /// Place minus one.
    pub slot: i32,
    pub gap_m: f32,
    pub remaining_m: f32,
    pub clock_s: f32,
    pub leaders: [u64; 4],
}

/// One race's AI racers. Traffic and crossing times belong to this heat only.
#[derive(Clone, Debug)]
pub struct AiField {
    shared: Arc<Shared>,
    driver_npcs: bool,
    racers: Vec<Racer>,
    path: Arc<Path3>,
    approach: Option<Arc<Path3>>,
    banks: Option<Arc<[DrivingBank]>>,
    /// Projected grid arc, or minus the length of a separate starting straight.
    s_grid: f64,
    /// Metres of the first lap.
    d0: f64,
    /// Metres of the whole race for the local racer.
    total: f64,
    laps: u32,
    basis: [f32; 9],
    join_s: f64,
    pose_interval_ms: u64,
    board_interval_ms: u64,
    started_ms: Option<u64>,
    simulated_ms: u64,
    max_race_ms: u64,
    max_speed: f64,
    local_traffic: Option<LocalTraffic>,
    local_sample: Option<(u64, [f32; 3])>,
    registered_ms: u64,
    next_pose_ms: u64,
    next_board_ms: u64,
    /// The local racer's progress in metres since its grid slot.
    p_local: f64,
    laps_done: u32,
    /// Race second the local racer's current lap began.
    local_lap_start_s: f64,
    finished: Option<LocalFinish>,
}

fn basis_from_rows([a, b, c, d, e, f, g, h, i]: [f32; 9]) -> [[f32; 3]; 3] {
    [[a, b, c], [d, e, f], [g, h, i]]
}

fn f32le(out: &mut Vec<u8>, values: &[f32]) {
    for v in values {
        out.extend(v.to_le_bytes());
    }
}

impl AiField {
    /// Racers; the `33/4` count.
    pub fn count(&self) -> u32 {
        self.racers.len() as u32
    }

    /// The row's rival slot and name, when the row names one.
    pub fn rival_slot(&self) -> Option<u8> {
        self.racers.iter().find(|r| r.rival).map(|r| r.slot)
    }

    /// An unfinished driver's projection includes all delays and recovery to date.
    fn finish_s(&self, r: &Racer) -> f64 {
        ((self.total - r.ahead).max(1.0) + r.drive.lost_m - r.drive.item_m) / r.speed
    }

    fn progress(&self, r: &Racer, t_s: f64) -> f64 {
        if t_s >= self.finish_s(r) {
            self.total
        } else {
            r.ahead + r.speed * t_s.max(0.0) - r.drive.lost_m + r.drive.item_m
        }
    }

    /// Laps an AI has closed by progress `p`.
    fn laps_of(&self, p: f64) -> u32 {
        if p < self.d0 {
            0
        } else {
            (((p - self.d0) / self.path.len + 1e-9).floor() as u32 + 1).min(self.laps)
        }
    }

    /// Best, cumulative and current lap clocks. Only a results board projects unrun laps.
    fn times(&self, r: &Racer, t_s: f64, project: bool) -> (f64, f64, f64) {
        let d = r.drive;
        let done = self.laps_of(self.progress(r, t_s));
        if done == self.laps {
            return (d.best, d.lap_start, d.last_lap);
        }
        if !project {
            return (d.best, d.lap_start, (t_s - d.lap_start).max(0.0));
        }
        let finish = self.finish_s(r);
        let lap = self.path.len / r.speed;
        let full_laps = self.laps - done - 1;
        let next = finish - f64::from(full_laps) * lap - d.lap_start;
        let last = if full_laps == 0 { next } else { lap };
        let best = if done == 0 { next } else { d.best.min(next) };
        (best.min(last), finish, last)
    }

    /// Racer, crossing time (infinity while running), and progress at race second `t_s`.
    fn standings(&self, t_s: f64) -> Vec<(Who, f64, f64)> {
        let mut rows = Vec::with_capacity(self.racers.len() + 1);
        for (i, r) in self.racers.iter().enumerate() {
            let finish = self.finish_s(r);
            let (time, p) = if t_s >= finish {
                (finish, self.total)
            } else {
                (f64::INFINITY, self.progress(r, t_s).min(self.total))
            };
            rows.push((Who::Ai(i), time, p));
        }
        let (time, p) = match self.finished {
            Some(done) => (done.at_ms as f64 / 1000.0, self.total),
            None => (f64::INFINITY, self.p_local.min(self.total)),
        };
        rows.push((Who::Local, time, p));
        // Stable sort: equal-time AI slots precede the local racer, as in finish().
        rows.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.2.total_cmp(&a.2)));
        rows
    }

    fn guid_of(&self, who: Who, local_guid: u64) -> u64 {
        match who {
            Who::Local => local_guid,
            Who::Ai(i) => self.racers[i].guid,
        }
    }

    fn race_s(&self, now_ms: u64) -> f64 {
        self.started_ms
            .map_or(0.0, |s| now_ms.saturating_sub(s) as f64 / 1000.0)
    }

    /// The vehicle, grid pose and driver frames of the field, in the capture's order: for each racer
    /// the 35/2 AddNpc, 33/11, 33/5 and 33/14.
    pub fn intro_frames(&self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let basis = self.basis;
        for r in &self.racers {
            if self.driver_npcs {
                out.push(self.driver_frame(r));
            }
            let look = r.look.min(self.shared.vehicles.len() - 1);
            let spec = &self.shared.vehicles[look];
            let mut block = self.shared.blocks[look.min(self.shared.blocks.len() - 1)].clone();
            let at = block.len() - BLOCK_TAIL;
            block[at..at + 8].copy_from_slice(&r.guid.to_le_bytes());
            let mut pose = Vec::with_capacity(48);
            f32le(&mut pose, &basis);
            f32le(&mut pose, &[r.grid[0] as f32, r.grid[1] as f32, r.grid[2] as f32]);
            block[at + 8..at + 56].copy_from_slice(&pose);
            let n = block.len();
            block[n - 2] = 0;
            block[n - 1] = r.slot;
            let vehicle = ProxiedVehicle {
                body_asset: spec.0.clone(),
                first_attribute: spec.1,
                attribute_block: block,
            };
            out.push(kart_entry::encode_inner(
                kart_entry::CREATE_VEHICLE_SUBTYPE,
                &vehicle.encode(),
            ));
            out.push(kart_entry::encode_inner(
                kart_entry::CLIENT_DATA_SUBTYPE,
                &self.grid_pose(r, 0),
            ));
            out.push(kart_entry::encode_inner(
                kart_progress_native::PROGRESS_SUBTYPE,
                &kart_progress_native::encode_progress(&ProgressPayload {
                    racer_guid: r.guid,
                    slot: 0,
                    unknown_0c_bits: 0,
                    unknown_10_bits: FLT_MAX_BITS,
                    laps_completed: 0,
                    local_racer: 0,
                    lap_limit: self.laps as i32,
                    unknown_1d_bits: 0,
                    best_lap_bits: FLT_MAX_BITS,
                    total_time_bits: 0,
                    tail_0x29: 0,
                    tail_0x31: 0,
                    tail_0x39: 0,
                    tail_0x41: 0,
                }),
            ));
        }
        out
    }

    /// The captured AddNpc body with this racer's guid, name, model and grid position.
    fn driver_frame(&self, r: &Racer) -> Vec<u8> {
        let mut frame = self.shared.driver.clone();
        frame[4..12].copy_from_slice(&r.guid.to_le_bytes());
        frame[12..16].copy_from_slice(&r.name_string_id.to_le_bytes());
        frame[16..20].copy_from_slice(&r.model_id.to_le_bytes());
        for (axis, value) in r.grid.iter().enumerate() {
            let at = 37 + axis * 4;
            frame[at..at + 4].copy_from_slice(&(*value as f32).to_le_bytes());
        }
        frame
    }

    /// An 85-byte `33/5` pose; the control byte carries the slot in bits 3-5 and 0x40 while moving.
    fn pose_body(
        &self,
        pos: [f64; 3],
        basis: [f32; 9],
        velocity: [f32; 3],
        slot: u8,
        clock_ms: u64,
        controls: u8,
    ) -> Vec<u8> {
        let mut body = Vec::with_capacity(85);
        f32le(&mut body, &basis);
        f32le(&mut body, &[pos[0] as f32, pos[1] as f32, pos[2] as f32]);
        f32le(&mut body, &velocity);
        f32le(&mut body, &[0.0, 0.0, 0.0, 0.0]);
        body.push(slot << 3 | controls);
        body.extend(CLOCK_BASE.wrapping_add(clock_ms as u32).to_le_bytes());
        body.extend(1u32.to_le_bytes());
        body
    }

    // The client integrates remote vehicles even before Go, including downhill drift.
    // Keep the registration pose live, without starting the board or the lap clock.
    pub(crate) fn register(&mut self, now_ms: u64) {
        self.registered_ms = now_ms;
        self.next_pose_ms = now_ms.saturating_add(self.pose_interval_ms);
    }

    // Retain the lifted spawn in AddNpc and CreateVehicle. Repeating that
    // height in the live poses holds the wheels above the grid until Go.
    fn grid_pose(&self, r: &Racer, clock: u64) -> Vec<u8> {
        let (pos, basis, _) = self.pose_at(r, 0.0);
        self.pose_body(pos, basis, [0.0; 3], r.slot, clock, 0)
    }

    pub(crate) fn hold_grid(&mut self, now_ms: u64, replies: &mut Vec<Vec<u8>>) {
        if now_ms < self.next_pose_ms {
            return;
        }
        self.next_pose_ms = now_ms.saturating_add(self.pose_interval_ms);
        let clock = now_ms.saturating_sub(self.registered_ms);
        for r in &self.racers {
            let body = self.grid_pose(r, clock);
            replies.push(kart_entry::encode_inner(kart_entry::CLIENT_DATA_SUBTYPE, &body));
        }
    }

    /// Go: the clock starts and the first poses and board go out on the next tick.
    pub fn start(&mut self, now_ms: u64) {
        self.started_ms = Some(now_ms);
        self.simulated_ms = 0;
        self.local_traffic = None;
        self.local_sample = None;
        for r in &mut self.racers {
            r.drive = Drive { speed: r.speed, ..Drive::default() };
            r.pose = None;
            r.pickup_sample = None;
        }
        self.next_pose_ms = now_ms;
        self.next_board_ms = now_ms;
        self.p_local = 0.0;
        self.laps_done = 0;
        self.local_lap_start_s = 0.0;
        self.finished = None;
    }

    fn current_pose(&self, r: &Racer) -> WeaponPose {
        if let Some((at, pose)) = r.pose && at == self.simulated_ms {
            return pose;
        }
        let (position, basis, _) = self.pose_at(r, self.simulated_ms as f64 / 1000.0);
        WeaponPose { position: position.map(|v| v as f32), basis: basis_from_rows(basis) }
    }

    /// All legs use the same unwrapped distance as the standings, including the
    /// one-way start chute. The path, not a chord between karts, supplies height.
    pub(crate) fn road_at(&self, progress: f64) -> [f32; 3] {
        self.position_at(self.s_grid + progress).map(|v| v as f32)
    }

    pub(crate) fn local_shot(&self) -> (f64, Option<u8>) {
        let t = self.simulated_ms as f64 / 1000.0;
        let target = self.racers.iter().filter(|r| t < self.finish_s(r))
            .map(|r| (r.slot, self.progress(r, t)))
            .filter(|(_, progress)| *progress > self.p_local)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        (self.p_local, target.map(|(slot, _)| slot))
    }

    /// One coherent view of the heat for pickups, mine sweeps and missile guidance.
    pub(crate) fn drivers(&mut self, local: Option<(u64, WeaponObservation)>) -> Drivers {
        let mut drivers = [None; MAX_AI + 1];
        let at = self.simulated_ms;
        let t = at as f64 / 1000.0;
        let sample = |guid, progress, pose: WeaponPose, previous: &mut Option<(u64, [f32; 3])>| {
            let from = previous.replace((at, pose.position))
                .filter(|(last, p)| at - last <= 250 && distance_sq(p.map(f64::from),
                    pose.position.map(f64::from)) <= (self.max_speed * (at - last) as f64 / 1000.0 + 3.0).powi(2))
                .map_or(pose.position, |(_, p)| p);
            Some(Driver { guid, progress, pose, from })
        };
        if self.started_ms.is_none() || self.finished.is_some() {
            return drivers;
        }
        if let Some((guid, obs)) = local {
            let centre = self.road_at(self.p_local);
            let [x, y, z] = obs.pose.position;
            if (x - centre[0]).hypot(z - centre[2]) < 14.0 && (y - centre[1]).abs() < 5.0 {
                drivers[0] = sample(guid, self.p_local, obs.pose, &mut self.local_sample);
            }
        }
        if drivers[0].is_none() {
            self.local_sample = None;
        }
        for i in 0..self.racers.len() {
            let r = &self.racers[i];
            if t < self.finish_s(r) {
                let slot = r.slot as usize;
                drivers[slot] = sample(r.guid, self.progress(r, t), self.current_pose(r),
                    &mut self.racers[i].pickup_sample);
            }
        }
        drivers
    }

    /// A shield absorbs one contact without destroying the remaining protection.
    pub(crate) fn weapon_hit(&mut self, slot: u8, now_ms: u64) {
        let Some(start) = self.started_ms else { return };
        if self.finished.is_some() || now_ms < start.saturating_add(self.simulated_ms) {
            return;
        }
        self.advance(now_ms);
        let t = self.simulated_ms as f64 / 1000.0;
        let Some(i) = self.racers.iter().position(|r| r.slot == slot && t < self.finish_s(r)) else {
            return;
        };
        let d = &mut self.racers[i].drive;
        if self.simulated_ms >= d.shield_until && self.simulated_ms >= d.slow_until {
            d.boost_until = 0;
            d.slow_until = self.simulated_ms + HIT_MS;
        }
    }

    /// (R) Drive through boxes on the chosen line. A disappearing or respawning
    /// box never changes the steering. No player grant/use frames for remote AI.
    pub(crate) fn race_pickups(
        &mut self,
        pickups: &mut PickupSet,
        drivers: &Drivers,
        mut weapons: Option<&mut WeaponState>,
        now_ms: u64,
        race_end_ms: u64,
        replies: &mut Vec<Vec<u8>>,
    ) {
        let Some(start) = self.started_ms else { return };
        if self.finished.is_some() || now_ms > race_end_ms || now_ms < start.saturating_add(self.simulated_ms)
            || pickups.specs().is_empty()
        {
            return;
        }
        let at = self.simulated_ms;
        for r in &mut self.racers {
            let Some(driver) = drivers[r.slot as usize] else { continue };
            let d = &mut r.drive;
            if at < d.slow_until || at < d.boost_until || at < d.shield_until {
                continue;
            }
            let obs = WeaponObservation { pose: driver.pose, at_ms: now_ms };
            // Don't spend a box if there is no target or no room for its actor.
            let usable = |item| match item {
                BOOST_ITEM_TYPE | SHIELD_ITEM_TYPE => true,
                MISSILE_ITEM_TYPE | MINE_ITEM_TYPE => weapons.as_ref().is_some_and(|state| {
                    drivers.iter().flatten().any(|other| if item == MISSILE_ITEM_TYPE {
                        other.progress > driver.progress
                    } else {
                        other.progress < driver.progress
                    }) && state.status(r.guid, &obs, now_ms, race_end_ms).is_ok()
                }),
                _ => false,
            };
            match pickups.claim_for_ai(driver.from, driver.pose.position, now_ms, race_end_ms, replies, usable) {
                Some(BOOST_ITEM_TYPE) => d.boost_until = at + BOOST_MS,
                Some(SHIELD_ITEM_TYPE) => d.shield_until = at + SHIELD_DURATION_MS,
                Some(item) => {
                    let kind = if item == MISSILE_ITEM_TYPE { WeaponKind::Missile } else { WeaponKind::Mine };
                    let state = weapons.as_deref_mut().expect("weapon enabled at claim");
                    let target = drivers.iter().enumerate().filter_map(|(slot, other)| {
                        let p = other.as_ref()?.progress;
                        (p > driver.progress).then_some((slot as u8, p))
                    }).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(slot, _)| slot);
                    replies.extend(state.fire(kind, r.guid, &obs, now_ms, race_end_ms, Some((driver.progress, target)))
                        .expect("weapon capacity and pose checked before consuming the box"));
                }
                None => {}
            }
        }
    }

    fn position_at(&self, arc: f64) -> [f64; 3] {
        if arc < 0.0 && let Some(line) = &self.approach {
            return line.at(arc + line.len);
        }
        self.path.at(arc.rem_euclid(self.path.len))
    }

    // Only wrap distances between karts on the circuit. A driver in the entrance chute
    // isn't on the overpass or on the last leg of the previous lap.
    fn separation(&self, from: f64, to: f64) -> f64 {
        let delta = to - from;
        if from < 0.0 || to < 0.0 {
            delta
        } else {
            delta - (delta / self.path.len).round() * self.path.len
        }
    }

    // Passing and recovery still require a straight, shallow run of the racing
    // line. Check the intervening chords too, not just the exit heading.
    fn clear_straight(&self, arc: f64, speed: f64) -> bool {
        if arc < 0.0 || speed > self.max_speed {
            return false;
        }
        let mut a = self.position_at(arc - 3.0);
        let mut heading = None;
        let mut ahead = 3.0;
        loop {
            let b = self.position_at(arc + ahead);
            let (x, z) = (b[0] - a[0], b[2] - a[2]);
            let length = x.hypot(z);
            if length < 1e-6 || (b[1] - a[1]).abs() > 0.10 * length {
                return false;
            }
            let [hx, hz] = *heading.get_or_insert_with(|| [x / length, z / length]);
            if x * hx + z * hz < 0.96 * length {
                return false;
            }
            if ahead >= speed * PREVIEW_S {
                return true;
            }
            a = b;
            ahead += 6.0;
        }
    }

    fn grid_fade(&self, t: f64) -> f64 {
        if t >= self.join_s {
            return 0.0;
        }
        let x = t / self.join_s;
        1.0 - x * x * (3.0 - 2.0 * x)
    }

    fn plan(&self, r: &Racer, arc: f64, t: f64, step_ms: u64) -> Drive {
        let mut d = r.drive;
        let dt = step_ms as f64 / 1000.0;
        let pace = d.free_speed(r.speed, self.simulated_ms + step_ms / 2).min(self.max_speed);
        if self.banks.is_none() {
            d.speed = pace;
            return d;
        }
        let mut limit = (r.speed + BOOST_MPS).min(self.max_speed);
        let mut free = [true; 3]; // left, centre, right
        let mut catching = false;
        // Anticipate converging grid lanes, but don't steer away from the surveyed
        // approach or spend a boost while the starting offsets are still fading.
        let grid = self.grid_fade(t + PREVIEW_S);
        // Reserve by passing corridor. A driver's preferred line within the
        // centre lane must not occupy the neighbouring passing lane as well.
        let our_lane = d.lane + grid * r.grid_lane;
        let mut merge_limit = r.speed;
        let mut alongside = false;
        let mut inspect = |other: Traffic, slot: u8| {
            let gap = self.separation(arc, other.arc);
            // A tie must not make both drivers yield forever. The player is slot zero.
            if gap == 0.0 && slot > r.slot {
                return;
            }
            let future = gap + (other.speed - pace) * PREVIEW_S;
            if gap.min(future) > GAP_M + BOOST_MPS * PREVIEW_S || gap.max(future) < -GAP_M {
                return;
            }
            if gap.min(future) <= GAP_M {
                for (open, lane) in free.iter_mut().zip([-LANE_M, 0.0, LANE_M]) {
                    if (lane - other.lane).abs() < LANE_M {
                        *open = false;
                    }
                }
            }
            if other.lane.abs() < LANE_M {
                alongside |= gap < GAP_M;
                if gap >= 0.0 {
                    let follow = other.speed + (gap - GAP_M).max(0.0) / PREVIEW_S;
                    merge_limit = merge_limit.min(if gap < GAP_M {
                        (other.speed - GAP_M / PREVIEW_S).max(0.0)
                    } else {
                        follow
                    });
                }
            }
            if gap >= 0.0 && (other.lane - our_lane).abs() < LANE_M {
                limit = limit.min(other.speed + (gap - GAP_M).max(0.0) / PREVIEW_S);
                catching |= future < GAP_M;
            }
        };
        for other in &self.racers {
            if other.slot == r.slot || t >= self.finish_s(other) {
                continue;
            }
            inspect(
                Traffic {
                    arc: self.s_grid + self.progress(other, t),
                    lane: other.drive.lane + grid * other.grid_lane,
                    speed: other.drive.speed,
                },
                other.slot,
            );
        }
        if let Some(local) = self.local_traffic {
            let age = (self.simulated_ms - local.at_ms) as f64 / 1000.0;
            if age < PREVIEW_S {
                let mut kart = local.kart;
                kart.arc += age * kart.speed;
                inspect(kart, 0);
            }
        }

        let need_room = catching || d.lane != 0.0 || d.reserve_ms > 0;
        let straight = need_room && t >= self.join_s && self.clear_straight(arc, r.speed + BOOST_MPS);
        let target = if d.lane != 0.0 {
            // Hold the pass until the whole kart can merge, not just its nose.
            if free[1] {
                0.0
            } else if !straight && merge_limit < r.speed {
                // Follow at the slower driver's pace before merging back into a bend.
                limit = limit.min(merge_limit);
                if alongside { d.lane } else { 0.0 }
            } else {
                d.lane.signum() * LANE_M
            }
        } else if straight && catching {
            if free[0] && (!free[2] || r.slot % 2 == 0) {
                -LANE_M
            } else if free[2] {
                LANE_M
            } else {
                0.0
            }
        } else {
            0.0
        };
        let step = LANE_M * dt / PREVIEW_S;
        let before = d.lane;
        d.lane += (target - d.lane).clamp(-step, step);
        let old_line = r.drive.offset(r.preferred * (1.0 - self.grid_fade(t)));
        let new_line = d.offset(r.preferred * (1.0 - self.grid_fade(t + dt)));
        d.lateral_speed = (new_line - old_line) / dt;

        d.speed = pace.min(limit);
        if self.simulated_ms < d.slow_until || self.simulated_ms < d.boost_until {
            return d;
        }
        if d.speed < r.speed {
            // (R) A bounded recovery burst after yielding, not a free speed multiplier
            // or a claim on any of the local racer's item boxes.
            d.reserve_ms = BOOST_MS;
        } else if straight && before == 0.0 && target == 0.0 && limit >= r.speed + BOOST_MPS {
            let burst = d.reserve_ms.min(step_ms);
            let gain = BOOST_MPS * burst as f64 / 1000.0;
            d.speed += gain.min(d.lost_m) / dt;
            d.reserve_ms = if gain >= d.lost_m { 0 } else { d.reserve_ms - burst };
        }
        d
    }

    fn advance(&mut self, now_ms: u64) {
        let Some(start) = self.started_ms else { return };
        if self.finished.is_some() {
            return;
        }
        let end = now_ms.saturating_sub(start).min(self.max_race_ms);
        while self.simulated_ms < end {
            let step = (end - self.simulated_ms).min(d_pose());
            let dt = step as f64 / 1000.0;
            let t = self.simulated_ms as f64 / 1000.0;
            // Everyone makes their decision from the same snapshot, even on catch-up ticks.
            let mut next = [Drive::default(); MAX_AI];
            let mut running = false;
            for (r, d) in self.racers.iter().zip(&mut next) {
                let p = self.progress(r, t);
                if p >= self.total {
                    *d = r.drive;
                    continue;
                }
                running = true;
                *d = self.plan(r, self.s_grid + p, t, step);
                let to_finish = (self.total - p) / d.speed;
                let delta = (d.speed - r.speed) * dt.min(to_finish);
                if self.simulated_ms < d.slow_until || self.simulated_ms < d.boost_until {
                    d.item_m += delta;
                } else {
                    d.lost_m = (d.lost_m - delta).max(0.0);
                }
                if d.speed == 0.0 {
                    continue;
                }
                let done = self.laps_of(p);
                let until = if to_finish <= dt { self.laps } else { self.laps_of(p + dt * d.speed) };
                for k in done..until {
                    let line = self.d0 + f64::from(k) * self.path.len;
                    let at = t + (line - p) / d.speed;
                    d.last_lap = at - d.lap_start;
                    d.best = if k == 0 { d.last_lap } else { d.best.min(d.last_lap) };
                    d.lap_start = at;
                }
            }
            if !running {
                self.simulated_ms = end;
                break;
            }
            for (r, drive) in self.racers.iter_mut().zip(next) {
                r.drive = drive;
            }
            self.simulated_ms += step;
        }
    }

    // Fit the same six-metre chord on the actual driving line. A single face
    // normal can flip the kart in one tick at a seam. Outside a surveyed strip
    // keep the lap profile, including jumps and the lower deck of the tunnel.
    fn road_plane(
        &self,
        pos: [f64; 3],
        [a, center, b]: [[f64; 3]; 3],
        [gx, gz]: [f64; 2],
        merging: bool,
    ) -> (f64, f64, f64) {
        let Some(strips) = self.banks.as_deref().filter(|s| !s.is_empty()) else {
            return (pos[1], gx, gz);
        };
        let (mut height, mut dx, mut dz) = (pos[1], 0.0, 0.0);
        // Average grades rather than roll angles in five different headings.
        // Contact itself is at the chassis, not the average of nearby decks:
        // smoothing the height can pull a kart through a narrow crest.
        for (end, t) in [(a, 1.0), (a, 0.5), (center, 0.0), (b, 0.5), (b, 1.0)] {
            let at = |i: usize| pos[i] + (end[i] - center[i]) * t;
            let (x, z) = (at(0) as f32, at(2) as f32);
            // A passing lane can climb almost 4 m across a bank, but the
            // Tangletrack overpass is a different road about 10 m higher.
            // The opening grid is wider and has its own surveyed heights.
            if let Some((y, [sx, sz])) = strips.iter().find_map(|bank| {
                bank.sample(x, z).filter(|(y, _)| merging || (f64::from(*y) - at(1)).abs() <= 5.0)
            }) {
                if t == 0.0 {
                    height = f64::from(y);
                }
                dx += f64::from(sx) - gx;
                dz += f64::from(sz) - gz;
            }
        }
        (height, gx + dx / 5.0, gz + dz / 5.0)
    }

    /// The racer's pose at race second `t_s`: on the loop, plus the grid offset that fades over
    /// `join_s`, heading along the loop.
    fn pose_at(&self, r: &Racer, t_s: f64) -> ([f64; 3], [f32; 9], [f32; 3]) {
        let arc = self.s_grid + self.progress(r, t_s);
        let center = self.position_at(arc);
        let mut pos = center;
        let (a, b) = (self.position_at(arc - 3.0), self.position_at(arc + 3.0));
        let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
        let n = dx.hypot(dz).max(1e-9);
        let (sin, cos) = (dx / n, dz / n);
        let (mut merge_x, mut merge_z) = (0.0, 0.0);
        let merging = t_s < self.join_s;
        if merging {
            let grid = self.position_at(self.s_grid + r.ahead);
            let (mut x, mut z) = (r.grid[0] - grid[0], r.grid[2] - grid[2]);
            let fade = self.grid_fade(t_s);
            let u = t_s / self.join_s;
            let rate = -6.0 * u * (1.0 - u) / self.join_s;
            if r.inset != 0.0 {
                // Open back out to the normal lane on the first straight.
                let duration = self.join_s.min(0.5);
                let t = (t_s / duration).min(1.0);
                let spread = t * t * (3.0 - 2.0 * t);
                let derivative = 6.0 * t * (1.0 - t) / duration;
                let rx = r.inset * f64::from(self.basis[0]);
                let rz = r.inset * f64::from(self.basis[2]);
                x -= rx * spread;
                z -= rz * spread;
                merge_x = -rx * derivative * fade;
                merge_z = -rz * derivative * fade;
            }
            merge_x += x * rate;
            merge_z += z * rate;
            pos[0] += x * fade;
            pos[2] += z * fade;
            // The world-space grid offset is no longer perpendicular after a bend.
            pos[1] += (sin * x + cos * z) * fade * dy / n;
        }
        let joined = 1.0 - self.grid_fade(t_s);
        let line = r.drive.offset(r.preferred * joined);
        // (R) The surveyed waypoints include sharp corners at gates and boxes.
        // Round their XZ approach and exit, keeping the measured height profile.
        // Use a longer chord for the lane normal so adjacent lanes turn together.
        let entry = self.position_at(arc - 6.0);
        let exit = self.position_at(arc + 6.0);
        let dx = dx + joined * (0.5 * (exit[0] - entry[0]) - dx);
        let dz = dz + joined * (0.5 * (exit[2] - entry[2]) - dz);
        let width = dx.hypot(dz).max(1e-9);
        let (sin, cos) = (dx / width, dz / width);
        pos[0] += cos * line + (entry[0] + exit[0] - 2.0 * center[0]) * 0.25 * joined;
        pos[2] += -sin * line + (entry[2] + exit[2] - 2.0 * center[2]) * 0.25 * joined;
        let (height, gx, gz) = self.road_plane(pos, [a, center, b], [sin * dy / n, cos * dy / n], merging);
        pos[1] = height;
        let (speed, across) = if t_s >= self.finish_s(r) {
            (merge_x, merge_z) = (0.0, 0.0);
            (0.0, 0.0)
        } else if self.finished.is_some() {
            (r.speed, 0.0)
        } else {
            (r.drive.speed, r.drive.lateral_speed)
        };
        let vx = sin * speed + cos * across + merge_x;
        let vz = cos * speed - sin * across + merge_z;
        // Velocity and forward lie in the same tangent plane, even during a pass.
        let vy = gx * vx + gz * vz;
        let horizontal = vx.hypot(vz);
        let (sin, cos) = if horizontal > 0.0 {
            (vx / horizontal, vz / horizontal)
        } else {
            (sin, cos)
        };
        let basis = road_basis(sin, cos, gx, gz);
        // Progress and standings use horizontal distance, even on a grade.
        (pos, basis, [vx, vy, vz].map(|v| v as f32))
    }

    fn note_traffic(&mut self, position: [f64; 3], arc: f64) {
        // The service can repeat its cached observation between packets. A stale gate
        // must not park a phantom blocker on the road indefinitely.
        if self.local_traffic.is_some_and(|old| old.position == position) {
            return;
        }
        let centre = self.position_at(arc);
        if dist2(position, centre) > 2.0 * LANE_M || (position[1] - centre[1]).abs() > LANE_M {
            self.local_traffic = None;
            return;
        }
        let a = self.position_at(arc - 3.0);
        let b = self.position_at(arc + 3.0);
        let lane = ((position[0] - centre[0]) * (b[2] - a[2])
            - (position[2] - centre[2]) * (b[0] - a[0])) / dist2(a, b).max(1e-9);
        let speed = self.local_traffic.map_or(0.0, |old| {
            let dt = (self.simulated_ms - old.at_ms) as f64 / 1000.0;
            if dt > 0.0 && dt <= PREVIEW_S {
                (self.separation(old.kart.arc, arc) / dt).clamp(0.0, self.max_speed)
            } else {
                0.0
            }
        });
        self.local_traffic = Some(LocalTraffic {
            at_ms: self.simulated_ms,
            position,
            kart: Traffic { arc, lane, speed },
        });
    }

    /// Feeds the local racer's latest position and closed laps. Progress is the loop distance since
    /// the grid, on the branch nearest to the last one, held between the closed-lap bounds.
    pub fn observe_local(&mut self, position: [f32; 3], laps_done: u32, now_ms: u64) {
        if self.finished.is_some() {
            return;
        }
        self.advance(now_ms);
        if laps_done.min(self.laps) > self.laps_done {
            self.local_lap_start_s = self.race_s(now_ms);
        }
        let len = self.path.len;
        let p = position.map(f64::from);
        let s = self.path.project(p);
        // A driver still on the starting straight has not yet earned the distance to
        // the first gate, even if a later part of the circuit passes near the grid.
        if let Some(line) = &self.approach && laps_done == 0 && self.p_local < line.len {
            let straight = line.project(p);
            if distance_sq(p, line.at(straight)) <= distance_sq(p, self.path.at(s)) {
                self.p_local = straight;
                self.note_traffic(p, straight - line.len);
                return;
            }
        }
        self.note_traffic(p, s);
        // Progress candidates differ by whole loops; take the one nearest the last.
        let base = (s - self.s_grid).rem_euclid(len);
        let m = ((self.p_local - base) / len).round();
        let mut p = base + m * len;
        let k = laps_done.min(self.laps);
        if k >= 1 {
            p = p.max(self.d0 + f64::from(k - 1) * len);
        }
        if k < self.laps {
            p = p.min(self.d0 + f64::from(k) * len - 0.5);
        }
        self.laps_done = k;
        self.p_local = p.max(0.0);
    }

    /// The place of the local racer and its row of the board at race time `now_ms`.
    pub fn local_board(&self, now_ms: u64, local_guid: u64) -> LocalBoard {
        let t = self.race_s(now_ms);
        let rows = self.standings(t);
        let place = rows.iter().position(|r| r.0 == Who::Local).unwrap_or(0);
        let leader_p = rows.first().map_or(0.0, |r| r.2);
        let own_p = rows.get(place).map_or(0.0, |r| r.2);
        let leaders = std::array::from_fn(|i| {
            rows.get(i).map_or(0, |r| self.guid_of(r.0, local_guid))
        });
        LocalBoard {
            slot: place as i32,
            gap_m: (leader_p - own_p).max(0.0) as f32,
            remaining_m: (self.total - own_p).max(0.0) as f32,
            clock_s: (t - self.local_lap_start_s).max(0.0) as f32,
            leaders,
        }
    }

    /// The racer rows of a board update at `now_ms`.
    fn board_frames(&self, now_ms: u64, local_guid: u64) -> Vec<Vec<u8>> {
        let t = self.race_s(now_ms);
        let rows = self.standings(t);
        let leader_p = rows.first().map_or(0.0, |r| r.2);
        let leaders: [u64; 4] =
            std::array::from_fn(|i| rows.get(i).map_or(0, |r| self.guid_of(r.0, local_guid)));
        let mut out = Vec::new();
        for (place, (who, _, p)) in rows.iter().enumerate() {
            let Who::Ai(i) = *who else { continue };
            let r = &self.racers[i];
            let (best, total, clock) = self.times(r, t, false);
            out.push(self.ai_progress(
                r,
                place as i32,
                (leader_p - p).max(0.0),
                (self.total - p).max(0.0),
                clock,
                best,
                total,
                self.laps_of(self.progress(r, t)),
                leaders,
            ));
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn ai_progress(
        &self,
        r: &Racer,
        slot: i32,
        gap: f64,
        remaining: f64,
        clock_s: f64,
        best: f64,
        total: f64,
        laps: u32,
        leaders: [u64; 4],
    ) -> Vec<u8> {
        kart_entry::encode_inner(
            kart_progress_native::PROGRESS_SUBTYPE,
            &kart_progress_native::encode_progress(&ProgressPayload {
                racer_guid: r.guid,
                slot,
                unknown_0c_bits: (gap as f32).to_bits(),
                unknown_10_bits: (remaining as f32).to_bits(),
                laps_completed: laps as i32,
                local_racer: 0,
                lap_limit: self.laps as i32,
                unknown_1d_bits: (clock_s as f32).to_bits(),
                best_lap_bits: (best as f32).to_bits(),
                total_time_bits: (total as f32).to_bits(),
                tail_0x29: leaders[0],
                tail_0x31: leaders[1],
                tail_0x39: leaders[2],
                tail_0x41: leaders[3],
            }),
        )
    }

    /// Due poses and AI board rows at `now_ms`, and whether a board is due (the caller adds the
    /// local racer's own row). Silent until [`Self::start`].
    pub fn tick(&mut self, now_ms: u64, local_guid: u64, boards: bool) -> (Vec<Vec<u8>>, bool) {
        let mut out = Vec::new();
        let Some(started) = self.started_ms else {
            return (out, false);
        };
        self.advance(now_ms);
        let mut board_due = false;
        if now_ms >= self.next_pose_ms {
            self.next_pose_ms = now_ms.saturating_add(self.pose_interval_ms);
            let t = now_ms.saturating_sub(started) as f64 / 1000.0;
            let clock = now_ms.saturating_sub(self.registered_ms);
            for i in 0..self.racers.len() {
                let r = &self.racers[i];
                let (pos, basis, vel) = self.pose_at(r, t);
                let controls = if t >= self.finish_s(r) {
                    0
                } else if self.finished.is_none() && r.drive.speed > r.speed {
                    0x40 | BOOST_BIT
                } else {
                    0x40
                };
                let body = self.pose_body(pos, basis, vel, r.slot, clock, controls);
                self.racers[i].pose = Some((self.simulated_ms, WeaponPose {
                    position: pos.map(|v| v as f32),
                    basis: basis_from_rows(basis),
                }));
                out.push(kart_entry::encode_inner(kart_entry::CLIENT_DATA_SUBTYPE, &body));
            }
        }
        if boards && now_ms >= self.next_board_ms {
            self.next_board_ms = now_ms.saturating_add(self.board_interval_ms);
            out.extend(self.board_frames(now_ms, local_guid));
            board_due = true;
        }
        (out, board_due)
    }

    /// Freeze the local result once. The waiting board still shows unfinished racers'
    /// completed laps (P2SusMJ2_tQ 02:50, tYpKJNMh5Ns 03:18), not their future totals.
    pub fn finish(&mut self, now_ms: u64, local_guid: u64) -> (Vec<Vec<u8>>, u8, Option<bool>) {
        if let Some(done) = self.finished {
            return (Vec::new(), done.place, self.beat_rival());
        }
        self.advance(now_ms);
        let elapsed_ms = self.started_ms.map_or(0, |s| now_ms.saturating_sub(s));
        let local_s = elapsed_ms as f64 / 1000.0;
        let place = self.racers.iter().filter(|r| self.finish_s(r) <= local_s).count() as u8 + 1;
        self.finished = Some(LocalFinish { at_ms: elapsed_ms, place });
        (self.board_frames(now_ms, local_guid), place, self.beat_rival())
    }

    /// (R) At the end of the hold, complete outstanding rows at their projected free pace.
    pub(crate) fn remaining_results(&self, local_guid: u64) -> Vec<Vec<u8>> {
        let Some(done) = self.finished else { return Vec::new() };
        if usize::from(done.place) > self.racers.len() {
            return Vec::new();
        }
        let local_s = done.at_ms as f64 / 1000.0;
        let mut order = Vec::with_capacity(self.racers.len() + 1);
        order.extend(self.racers.iter().enumerate().map(|(i, r)| (Who::Ai(i), self.finish_s(r))));
        order.push((Who::Local, local_s));
        order.sort_by(|a, b| a.1.total_cmp(&b.1));
        let leaders: [u64; 4] =
            std::array::from_fn(|i| order.get(i).map_or(0, |r| self.guid_of(r.0, local_guid)));
        let mut out = Vec::new();
        for (place, (who, finish)) in order.iter().enumerate() {
            let Who::Ai(i) = *who else { continue };
            if *finish <= local_s {
                continue;
            }
            let r = &self.racers[i];
            let (best, total, clock) = self.times(r, local_s, true);
            out.push(self.ai_progress(
                r,
                place as i32,
                0.0,
                0.0,
                clock,
                best,
                total,
                self.laps,
                leaders,
            ));
        }
        out
    }

    /// The local racer's place (1-based) once it has finished.
    pub fn placement(&self) -> Option<u8> {
        self.finished.map(|f| f.place)
    }

    /// Whether the local racer beat the row's rival, once finished; `None` on a row with no rival.
    pub fn beat_rival(&self) -> Option<bool> {
        let done = self.finished?;
        let rival = self.racers.iter().find(|r| r.rival)?;
        Some(self.finish_s(rival) > done.at_ms as f64 / 1000.0)
    }

    /// Applies the field's place to the local racer's `33/14`.
    pub fn apply_local(&self, payload: &mut ProgressPayload, now_ms: u64) {
        // Use the same order as the other seven rows at the local crossing.
        let at = self.finished.map_or(now_ms, |done| {
            self.started_ms.unwrap_or(0).saturating_add(done.at_ms)
        });
        let board = self.local_board(at, payload.racer_guid);
        payload.slot = board.slot;
        payload.unknown_0c_bits = board.gap_m.to_bits();
        payload.unknown_10_bits = board.remaining_m.to_bits();
        payload.unknown_1d_bits = board.clock_s.to_bits();
        payload.tail_0x29 = board.leaders[0];
        payload.tail_0x31 = board.leaders[1];
        payload.tail_0x39 = board.leaders[2];
        payload.tail_0x41 = board.leaders[3];
    }
}

/// Sets every `33/4` step of the race schedule to the field's racer count, so the client waits for
/// exactly the racers the entry creates (the shipped schedule says 0).
pub fn set_npc_count(race: &mut KartServiceContent, count: u32) {
    for step in &mut race.schedule {
        if let ScheduledFrame::NpcCount(value) = &mut step.frame {
            *value = count;
        }
    }
}

#[test]
fn frost_crates_give_real_boost_distance_and_temporary_missile_protection() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let ai = KartAi::load(&dir).unwrap().unwrap();
    let scene = "sh_kt_track";
    let track = crate::kart_tracks::load(&dir).unwrap().remove(scene).unwrap();
    let mut field = ai.field(Some(37), scene, &track.race, track.start_basis()).unwrap();
    assert!(field.drivers(None).iter().all(Option::is_none));
    let start = 12_345;
    field.start(start);
    let mut clear = field.clone();
    let mut boxes = PickupSet::new(track.race.pickups.clone()).unwrap();
    let mut replies = Vec::new();
    let mut boosted = false;
    let mut protected = false;
    let position = |field: &AiField, slot| field.current_pose(
        field.racers.iter().find(|r| r.slot == slot).unwrap()).position;
    let distance = |a: [f32; 3], b: [f32; 3]| distance_sq(a.map(f64::from), b.map(f64::from)).sqrt();
    for now in (start..=start + 18_000).step_by(50) {
        field.tick(now, 42, false);
        clear.tick(now, 42, false);
        let drivers = field.drivers(None);
        field.race_pickups(&mut boxes, &drivers, None, now, start + 100_000, &mut replies);
        for frame in replies.drain(..) {
            let handle = u32::from_le_bytes(frame[4..8].try_into().unwrap());
            assert_eq!(frame, crate::kart_pickups::encode_destroy(handle));
            let spec = boxes.specs().iter().find(|s| s.handle == handle).unwrap();
            let (slot, pos) = drivers.iter().enumerate()
                .filter_map(|(slot, d)| Some((slot as u8, d.as_ref()?.pose.position)))
                .find(|(_, p)| distance(*p, spec.position) <= f64::from(spec.radius))
                .expect("a driver must actually touch the live box");
            match spec.item_type {
                BOOST_ITEM_TYPE => {
                    assert_eq!(position(&clear, slot), pos, "collection cannot teleport a racer");
                    let mut fast = field.clone();
                    let mut normal = clear.clone();
                    let speed = |frames: &[Vec<u8>]| {
                        let p = frames.iter().find(|p| (p[80] >> 3) & 7 == slot).unwrap();
                        let read = |i: usize| f32::from_le_bytes(p[i..i + 4].try_into().unwrap());
                        read(52).hypot(read(60))
                    };
                    let early = speed(&fast.tick(now + 50, 42, false).0)
                        - speed(&normal.tick(now + 50, 42, false).0);
                    let full = speed(&fast.tick(now + 500, 42, false).0)
                        - speed(&normal.tick(now + 500, 42, false).0);
                    assert!(early > 0.0 && early < full && (2.4..=2.51).contains(&full));
                    fast.tick(now + 3_000, 42, false);
                    normal.tick(now + 3_000, 42, false);
                    let gained = distance(position(&fast, slot), position(&normal, slot));
                    assert!((4.0..7.0).contains(&gained), "earned distance {gained}");
                    boosted = true;
                }
                SHIELD_ITEM_TYPE => {
                    let mut hit = field.clone();
                    hit.weapon_hit(slot, now);
                    hit.tick(now + 500, 42, false);
                    let mut clean = field.clone();
                    clean.tick(now + 500, 42, false);
                    assert_eq!(position(&hit, slot), position(&clean, slot));
                    let expiry = now + SHIELD_DURATION_MS;
                    hit.weapon_hit(slot, expiry);
                    clean.tick(expiry, 42, false);
                    assert_eq!(position(&hit, slot), position(&clean, slot));
                    hit.tick(expiry + 1_000, 42, false);
                    clean.tick(expiry + 1_000, 42, false);
                    assert!(distance(position(&hit, slot), position(&clean, slot)) > 8.0);
                    protected = true;
                }
                _ => panic!("AI consumed a player weapon"),
            }
        }
    }
    assert!(boosted && protected);
    field.tick(start + 300_000, 42, false);
    assert!(field.drivers(None).iter().all(Option::is_none), "finished karts are not targets");
}

#[test]
fn tangletrack_underpass_keeps_each_deck_on_its_own_road() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let ai = KartAi::load(&dir).unwrap().unwrap();
    let tracks = crate::kart_tracks::load(&dir).unwrap();
    let track = &tracks["bw_kt_track"];
    let field = ai.field(Some(38), "bw_kt_track", &track.race, track.start_basis()).unwrap();
    let plane = |x, y, z| {
        let p = [x, y, z];
        field.road_plane(p, [[x + 2.9, y, z + 0.8], p, [x - 2.9, y, z - 0.8]], [0.0, 0.0], false)
    };
    // Lower passing lane, including the two surrounding strips. Chassis
    // height is 0.11 m above the lower collision surface, not the roof.
    for (x, z, center, expected) in [
        (596.92, 407.06, 55.68, 55.955),
        (595.41, 406.63, 55.61, 55.888),
        (592.38, 405.75, 55.47, 55.754),
        (589.35, 404.89, 55.29, 55.553),
        (587.84, 404.46, 55.19, 55.434),
    ] {
        let y = plane(x, center, z).0;
        assert!((y - expected).abs() < 0.04, "lower deck at ({x}, {z}): {y}");
    }
    // Neither height nor tilt may leak from a survey on a different deck.
    assert_eq!(plane(592.38, 66.61, 405.75), (66.61, 0.0, 0.0));
    assert_eq!(plane(592.38, 42.0, 405.75), (42.0, 0.0, 0.0));
    assert_eq!(plane(0.0, 55.47, 0.0), (55.47, 0.0, 0.0));
}

#[test]
fn matching_a_rivals_time_is_not_placing_higher() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let scene = "sh_kt_track";
    let mut ai = KartAi::load(&dir).unwrap().unwrap();
    // Use the constant-speed path so the rival crosses at exactly 128 s.
    ai.file.roads.remove(scene);
    let track = crate::kart_tracks::load(&dir).unwrap().remove(scene).unwrap();
    let mut field = ai.field(Some(635), scene, &track.race, track.start_basis()).unwrap();
    let rival = racer_guid(field.rival_slot().unwrap());
    for r in &mut field.racers {
        r.speed = (field.total - r.ahead) / if r.rival { 128.0 } else { 256.0 };
    }
    let local = 42;
    for (ms, place, beat, leader) in [
        (127_999, 1, true, local),
        (128_000, 2, false, rival),
        (128_001, 2, false, rival),
    ] {
        field.start(0);
        let (_, rank, won) = field.finish(ms, local);
        assert_eq!((rank, won), (place, Some(beat)));
        assert_eq!((field.placement(), field.beat_rival()), (Some(place), Some(beat)));
        let board = field.local_board(ms, local);
        assert_eq!(board.leaders[0], leader);
        assert_eq!(board.slot + 1, i32::from(place));
        let remaining = field.remaining_results(local);
        let row = kart_progress_native::decode_progress(
            &remaining[0][4..],
            kart_progress_native::NonFinitePolicy::RefuseNaN,
        ).unwrap();
        assert_eq!(row.tail_0x29, leader);
        assert_eq!(row.slot, i32::from(place));
    }
}
