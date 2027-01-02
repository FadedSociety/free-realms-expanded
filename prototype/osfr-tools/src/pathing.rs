//! Answer to the client's path request (98/1): the objective breadcrumb and Take Me There.
//!
//! Evidence (FreeRealms.exe, `project/scripts/native_map/nmq.py`):
//! - Request: `RequestKynapsePath` `009cd010` builds `ClientPathRequestPacket` (ctor
//!   `008b7df0`, sub 1) and sends it with `BuildTunneledClientPacket` `0092a710`, whose
//!   writer `0091b8d0` fixes the layout: `u16 98`, `u8 1`, `u64` own actor handle
//!   (`0090b0f0`, `008fb810`), `u32 kind`, `u32 aux`, vec4 from, vec4 to (`0091a640`, four
//!   `f32` each), `u32` tail. 55 bytes. Kind 1 is the tracked objective's breadcrumb
//!   (`009cd010`). Kind 2 (aux 0) is Take Me There (`009ce560`), reached from
//!   `Ui.TakeMeToObjective` (`00c17c70` -> `008a8e50` -> `009cef10`) and
//!   `Ui.TakeMeToPointOfInterest` (`00c17c00` -> `008a8de0` -> `009ceee0`): from is the
//!   player, to is the objective (inside 50 m, or with no client route) or the first node of
//!   the client's own route to it. Its one shortcut is client-side: when a zone-hub POI (row
//!   notification type 7, row +0x28 per `00b98290`) shortens the route, the client sends the
//!   op-90 warpstone request (`00b991d0`) instead, which the warpstone code answers. Both
//!   kinds ask only when the squared 4D distance is at most `01810054` = 90000.0 (300 m),
//!   else kind 1 logs "too long. Not attempting"; neither sends anything then.
//! - Reply: dispatcher `009471a0` case 0x62 reads `i16 98`, `u8 sub` (`008f6a70`); sub 2 is
//!   the reply, read by `008faf30`: `u32 kind` (1 goes to `HandleKynapsePathReply`
//!   `009cd2f0`, 2 to `009cead0`), `u32 aux`, `i32 count`, `count` x vec4 (`008e7710`).
//!   `009cead0` reads only the count and nodes: it takes them, appends the rest of its own
//!   route, drops nodes behind the player (`010bba90`) and within 0.75 m of the next, and
//!   shows the trail; count 0 is its failure path too (state 3, one forced retry), and it
//!   asks again every 5 s while the route is open (`009ced20`).
//! - No reply: the request leaves state 1 (`+0xd0c`); after 10 s `UpdateBreadcrumbPathState`
//!   `009cd410` clears the breadcrumb target (kind 2: the same 10 s in `009ced20`). An
//!   empty (count 0) reply is the client's failure path: state 3, one immediate retry with
//!   the fallback flag, then it holds and asks again every 5 s once the player has moved
//!   10 m. A non-empty reply replaces the route with the nodes (start to goal) and the
//!   client re-requests as the player moves.
//!
//! Both kinds follow the same walkable route. Keep the client's requested destination:
//! it can be a splice point, not the quest pin. The controller can cancel a blocked walk
//! before the next refresh, so check the first answer as well as subsequent ones.
use crate::{road_graph::RoadGraph, terrain::Terrain};

mod detour;

const FAMILY: u16 = 98;
const REQUEST: u8 = 1;
const REPLY: u8 = 2;
/// The objective breadcrumb (`009cd010` writes 1) and Take Me There (`009ce560` writes 2).
const KINDS: [u32; 2] = [1, 2];
/// Bytes after the 3-byte header: handle 8, kind 4, aux 4, two vec4 32, tail 4.
const BODY: usize = 52;
/// The client's own limit: `01810054` = 90000.0 = 300 squared.
const MAX_RANGE_SQ: f32 = 90_000.0;
/// (R) Metres between samples. The client walks an effect along the polyline
/// (`009cbcf0`), so the shape matters more than the spacing.
pub const STEP: f32 = 5.0;
/// Hard cap on points per reply; 300 m / `STEP` + 1 = 61 never reaches it.
pub const MAX_POINTS: usize = 80;
/// (R) Answered requests per second per session. The client sends one every 5 s as the
/// player moves, plus one immediate retry after a failure.
pub const MAX_PER_SECOND: u32 = 4;
const WINDOW_MS: u64 = 1_000;

/// (R) Metres from the target that counts as arrived; a walker still beyond it has not
/// arrived. The tester asked the server to check the character really got there.
const ARRIVAL_M: f32 = 10.0;
/// (R) Metres of movement that counts as still moving. The client re-asks every 5 s while
/// the route is open, so a blocked walker moves less than this between asks.
const STALL_M: f32 = 2.0;
/// `009cead0` removes close pairs in XZ before walking. Check the resulting chords.
const MERGE_M: f32 = 0.75;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Malformed,
    NotFinite,
    TooFar,
    OutOfZone,
    TooFast,
}

/// Per-session request budget. Lives in `Gameplay`.
#[derive(Clone, Debug, Default)]
pub struct Pathing {
    window_start_ms: u64,
    used: u32,
    last_walk: Option<Box<LastWalk>>,
}

/// (R) The last kind-2 reply, so the next ask for the same target can tell a stalled
/// walker from one still moving. Reconstructed: no client message reports arrival, so the
/// server can only notice a stall on the next ask. Boxed on `Pathing` (DONT-DO 6).
#[derive(Clone, Debug)]
struct LastWalk {
    target: [f32; 4],
    player: [f32; 3],
    at_ms: u64,
    /// Alternate the side of the first step on an open-ground retry.
    stalls: u32,
}

struct Request {
    kind: u32,
    aux: u32,
    from: [f32; 4],
    to: [f32; 4],
}

fn parse(inner: &[u8]) -> Option<Request> {
    let body = inner.strip_prefix(&[FAMILY as u8, 0, REQUEST])?;
    if body.len() != BODY {
        return None;
    }
    let word = |at: usize| crate::le::u32(body, at);
    let vec4 = |at: usize| {
        let [x, y, z, w] = [at, at + 4, at + 8, at + 12].map(|at| word(at).map(f32::from_bits));
        Some([x?, y?, z?, w?])
    };
    Some(Request {
        kind: word(8)?,
        aux: word(12)?,
        from: vec4(16)?,
        to: vec4(32)?,
    })
}

fn reply(kind: u32, aux: u32, points: &[[f32; 4]]) -> Vec<u8> {
    let mut out = vec![FAMILY as u8, 0, REPLY];
    out.extend(kind.to_le_bytes());
    out.extend(aux.to_le_bytes());
    out.extend((points.len() as i32).to_le_bytes());
    out.extend(points.iter().flatten().flat_map(|v| v.to_le_bytes()));
    out
}

impl Pathing {
    /// `None`: not a 98/1 kind 1 or 2 request, the caller carries on. `Some(Err)`: refused,
    /// send nothing. `Some(Ok)`: the 98/2 reply, a path or the client's empty failure reply.
    /// `road` is the content set's road graph (`None`: straight lines).
    pub fn answer(
        &mut self,
        inner: &[u8],
        zone: u32,
        player: [f32; 3],
        terrain: Option<&Terrain>,
        road: Option<&RoadGraph>,
        now_ms: u64,
    ) -> Option<Result<Vec<u8>, Refusal>> {
        if !inner.starts_with(&[FAMILY as u8, 0, REQUEST]) {
            return None;
        }
        let Some(request) = parse(inner) else {
            return Some(Err(Refusal::Malformed));
        };
        if !KINDS.contains(&request.kind) {
            return None;
        }
        Some(self.breadcrumb(&request, zone, player, terrain, road, now_ms))
    }

    fn breadcrumb(
        &mut self,
        request: &Request,
        zone: u32,
        player: [f32; 3],
        terrain: Option<&Terrain>,
        road: Option<&RoadGraph>,
        now_ms: u64,
    ) -> Result<Vec<u8>, Refusal> {
        let (from, to) = (request.from, request.to);
        if !from.iter().chain(&to).all(|v| v.is_finite()) {
            return Err(Refusal::NotFinite);
        }
        let sq = |a: f32, b: f32| (a - b) * (a - b);
        // Same test as the client (4D, inclusive); `!(<=)` also refuses overflow to infinity.
        let reach: f32 = (0..4).map(|i| sq(from[i], to[i])).sum();
        if !(reach <= MAX_RANGE_SQ) {
            return Err(Refusal::TooFar);
        }
        if !(sq(from[0], player[0]) + sq(from[2], player[2]) <= MAX_RANGE_SQ) {
            return Err(Refusal::OutOfZone);
        }
        // Only an answered request spends budget: the gateway drops state for a silent
        // refusal, and silence costs nothing to send.
        if now_ms.saturating_sub(self.window_start_ms) >= WINDOW_MS {
            self.window_start_ms = now_ms;
            self.used = 0;
        }
        if self.used >= MAX_PER_SECOND {
            return Err(Refusal::TooFast);
        }
        let Some(terrain) = terrain.filter(|t| t.grid(zone).is_some() || t.obstacles().has(zone))
        else {
            self.used += 1;
            return Ok(reply(request.kind, request.aux, &[]));
        };
        let covered = |[x, y, z, _]: [f32; 4]| {
            terrain.height_at(zone, x, z).is_some()
                || terrain
                    .obstacles()
                    .room_floor(zone, [x, y, z], 2.0)
                    .is_some()
        };
        if !covered(from) || !covered(to) {
            return Err(Refusal::OutOfZone);
        }
        self.used += 1;
        let nodes = road
            .filter(|graph| graph.zone() == zone)
            .and_then(|graph| graph.route(xyz(from), xyz(to)));
        let stalled = request.kind == 2
            && self.last_walk.as_ref().is_some_and(|last| {
                let same_target = sq(to[0], last.target[0]) + sq(to[2], last.target[2]) <= 1.0;
                let not_arrived =
                    sq(player[0], to[0]) + sq(player[2], to[2]) > ARRIVAL_M * ARRIVAL_M;
                let barely_moved = sq(player[0], last.player[0]) + sq(player[2], last.player[2])
                    < STALL_M * STALL_M;
                // The request must not predate the remembered reply; a backwards clock makes
                // the remembered state unreliable.
                now_ms >= last.at_ms && same_target && not_arrived && barely_moved
            });
        let stalls = match self.last_walk.as_ref() {
            Some(last) if stalled => last.stalls.saturating_add(1),
            _ => 0,
        };
        let mut points = Vec::with_capacity(MAX_POINTS);
        if let Some(nodes) = &nodes
            && run(from, to) > MERGE_M
        {
            let mut anchors = Vec::with_capacity(nodes.len() + 2);
            anchors.push(from);
            for &[x, y, z] in nodes {
                let p = [x, y, z, 1.0];
                if run(*anchors.last().unwrap(), p) > MERGE_M {
                    anchors.push(p);
                }
            }
            // Preserve both ends even when the player is already on the road.
            while anchors.len() > 1 && run(*anchors.last().unwrap(), to) <= MERGE_M {
                anchors.pop();
            }
            anchors.push(to);
            // Two nearby points off the same stretch of road needn't walk to
            // it and back. A blocked connector still goes through local search.
            if anchors.len() > 2 && !(anchors.len() <= 4 && run(from, to) <= STEP) {
                sample(terrain, zone, &anchors, true, &mut points);
            }
        }
        // An off-road retry can step around a snag, but never move the destination
        // (possibly a client splice) or throw away a valid road for a blind shortcut.
        if points.is_empty() && stalled && nodes.is_none() && run(from, to) > STEP {
            let side = if stalls % 2 == 1 { 1.0 } else { -1.0 };
            let dx = (to[0] - from[0]) / run(from, to);
            let dz = (to[2] - from[2]) / run(from, to);
            let step = [
                from[0] + dx * 3.0 - dz * side * 2.0,
                from[1],
                from[2] + dz * 3.0 + dx * side * 2.0,
                1.0,
            ];
            sample(terrain, zone, &[from, step, to], false, &mut points);
        }
        if points.is_empty() {
            sample(terrain, zone, &[from, to], false, &mut points);
        }
        // Remember this kind-2 reply so the next ask can tell a stalled walker from one
        // still moving. Only a reply with nodes is worth remembering.
        if request.kind == 2 && !points.is_empty() {
            self.last_walk = Some(Box::new(LastWalk {
                target: to,
                player,
                at_ms: now_ms,
                stalls,
            }));
        }
        Ok(reply(request.kind, request.aux, &points))
    }
}

fn xyz([x, y, z, _]: [f32; 4]) -> [f32; 3] {
    [x, y, z]
}

fn run(a: [f32; 4], b: [f32; 4]) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// A height grid cannot distinguish stacked walkways. Use the closest dry floor
/// near the interpolated road elevation rather than the roof or the water below.
fn ground(terrain: &Terrain, zone: u32, p: [f32; 4], road: bool) -> Option<f32> {
    let [x, y, z, _] = p;
    let ground = terrain.height_at(zone, x, z);
    if !terrain.obstacles().has(zone) {
        return ground.map(|h| if road && h > y + 5.0 { y } else { h });
    }
    let floor = terrain.obstacles().room_floor(zone, xyz(p), 1.25);
    match (ground, floor) {
        (Some(h), Some(f)) if (y - h).abs() <= (y - f).abs() => Some(h),
        (_, Some(f)) => Some(f),
        (Some(h), None) if h <= y + 2.0 => Some(h),
        _ => None,
    }
}

/// Keep turns exactly: uniform samples across a bend can cut through the inside wall.
/// Thin only the intermediate samples on long routes, never the junctions.
fn sample(
    terrain: &Terrain,
    zone: u32,
    anchors: &[[f32; 4]],
    road: bool,
    points: &mut Vec<[f32; 4]>,
) {
    if anchors.len() > MAX_POINTS {
        return;
    }
    let total: f32 = anchors.windows(2).map(|w| run(w[0], w[1])).sum();
    let step = STEP.max(total / (MAX_POINTS - anchors.len()).max(1) as f32);
    points.push(anchors[0]);
    for pair in anchors.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let count = (run(a, b) / step).ceil().max(1.0) as usize;
        for i in 1..count {
            let t = i as f32 / count as f32;
            points.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t));
        }
        points.push(b);
    }
    let last = points.len() - 1;
    for i in 0..=last {
        let p = points[i];
        let Some(y) = ground(terrain, zone, p, road) else {
            // Some pins mark the centre of a solid prop, not a floor. Stop at
            // the supported approach, never drop to a different storey.
            if i == last
                && i > 1
                && run(points[i - 1], p) <= 3.0
                && (points[i - 1][1] - p[1]).abs() < 1.0
            {
                points.pop();
                break;
            }
            points.clear();
            return;
        };
        if (i != 0 && i != last) || (y - p[1]).abs() > 0.6 {
            points[i][1] = y;
        }
    }
    if !detour::repair(terrain, zone, points) {
        points.clear();
    } else if !terrain.obstacles().has(zone) {
        // A heightfield can check the grade, but not identify the client's deck.
        // Keep its exact splice coordinates when we have no collision to confirm Y.
        points[0] = anchors[0];
        *points.last_mut().unwrap() = *anchors.last().unwrap();
    }
}
