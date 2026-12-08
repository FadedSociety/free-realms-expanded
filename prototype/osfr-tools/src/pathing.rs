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
//! Route (T554): the client ships its own road graph (`FabledRealms.map`), and kind 1 and
//! kind 2 follow it on its zone (`road_graph`). Each end snaps to the nearest road node
//! within the graph's `snap_radius_m`; A* over the roads gives the polyline, resampled
//! every [`STEP`] metres and ground-snapped. An end with no node in range, no path, a
//! route longer than `max_route_m`, another zone, or no loaded graph falls back to the
//! straight line.
//!
//! Stall retry (A88 15.1, reconstructed — no client event reports arrival): after a kind-2
//! reply with nodes the server remembers the target, the player's position and the time. On
//! the next kind-2 ask for the same target (within 1 m) from a player still more than 10 m
//! short and barely moved (< 2 m), it answers with a different line: the straight route,
//! with the final anchor offset 3 m aside when that would repeat the last reply. Kind 1 is
//! unchanged.
//!
//! (R) Not recovered, chosen here: kind 2 gets the same path as kind 1; the reply echoes
//! the request's `kind` (the client routes the reply by it) and `aux`; the fallback is a
//! straight line sampled every [`STEP`] metres (no obstacle avoidance); road nodes in the
//! reply carry w = 1.0; the request handle and tail are ignored; the rate cap; "own zone"
//! means both points are covered by the zone's height grid and the start is within 300 m
//! of the server's position for the player.
use crate::{
    road_graph::RoadGraph,
    terrain::{HeightGrid, Terrain},
};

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
/// (R) A88 15.1 stall retry, reconstructed (no client event reports arrival). A kind-2
/// walker is stalled when it is still more than `ARRIVAL_M` from the remembered target and
/// has moved less than `STALL_M` since that reply; the retry then sends the straight route,
/// offsetting its final anchor `OFFSET_M` aside when that would repeat the last reply.
/// `SAME_TARGET_M` is how close a new ask's target must be to count as the same one.
const ARRIVAL_M: f32 = 10.0;
const STALL_M: f32 = 2.0;
const OFFSET_M: f32 = 3.0;
const SAME_TARGET_M: f32 = 1.0;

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
    /// (R) A88 15.1: the last kind-2 reply with nodes, for the stall retry. Boxed because
    /// `Pathing` sits inline in `Gameplay` and the gateway tests run near the 2 MB stack limit.
    last_walk: Option<Box<LastWalk>>,
}

/// (R) A88 15.1: what a kind-2 reply left behind, so the next ask can tell a stalled walker.
#[derive(Clone, Debug)]
struct LastWalk {
    /// The request's target (`to`).
    target: [f32; 4],
    /// The player's position when the reply was sent.
    player: [f32; 3],
    /// When the reply was sent.
    #[allow(dead_code)]
    at_ms: u64,
    /// The reply's nodes, to tell whether a retry would repeat it.
    points: Vec<[f32; 4]>,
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
        // refusal, and silence costs nothing to send. The stall state survives the reset.
        if now_ms.saturating_sub(self.window_start_ms) >= WINDOW_MS {
            self.window_start_ms = now_ms;
            self.used = 0;
        }
        if self.used >= MAX_PER_SECOND {
            return Err(Refusal::TooFast);
        }
        let Some(grid) = terrain.and_then(|t| t.grid(zone)) else {
            self.used += 1;
            return Ok(reply(request.kind, request.aux, &[]));
        };
        if grid.height_at(from[0], from[2]).is_none() || grid.height_at(to[0], to[2]).is_none() {
            return Err(Refusal::OutOfZone);
        }
        self.used += 1;
        // (R) A88 15.1: a stalled Take Me There walker gets a different line on the next ask.
        let stalled = request.kind == 2
            && self.last_walk.as_ref().is_some_and(|last| {
                let same_target = sq(last.target[0], to[0])
                    + sq(last.target[2], to[2])
                    <= SAME_TARGET_M * SAME_TARGET_M;
                let short = sq(player[0], to[0]) + sq(player[2], to[2]) > ARRIVAL_M * ARRIVAL_M;
                let barely_moved = sq(player[0], last.player[0])
                    + sq(player[2], last.player[2])
                    < STALL_M * STALL_M;
                same_target && short && barely_moved
            });
        let mut anchors = if stalled {
            route_anchors(None, zone, from, to)
        } else {
            route_anchors(road, zone, from, to)
        };
        let mut points = sample(grid, &anchors);
        // The straight retry would repeat the last reply: shift its final anchor aside so the
        // walker gets a genuinely different line.
        if stalled && self.last_walk.as_ref().is_some_and(|last| last.points == points) {
            if let Some(final_anchor) = anchors.last_mut() {
                let first = anchors.first().copied().unwrap_or([0.0; 4]);
                let (dx, dz) = (final_anchor[0] - first[0], final_anchor[2] - first[2]);
                let length = (dx * dx + dz * dz).sqrt();
                if length > 0.0 {
                    // Perpendicular to the line, in the x/z plane; the ground snaps its height.
                    let (px, pz) = (-dz / length, dx / length);
                    let x = final_anchor[0] + OFFSET_M * px;
                    let z = final_anchor[2] + OFFSET_M * pz;
                    let y = grid.height_at(x, z).unwrap_or(final_anchor[1]);
                    *final_anchor = [x, y, z, final_anchor[3]];
                }
            }
            points = sample(grid, &anchors);
        }
        if request.kind == 2 && !points.is_empty() {
            self.last_walk = Some(Box::new(LastWalk {
                target: to,
                player,
                at_ms: now_ms,
                points: points.clone(),
            }));
        }
        Ok(reply(request.kind, request.aux, &points))
    }
}

/// The polyline to sample: the road route for this zone when one applies, else the
/// straight line between the client's own two points.
fn route_anchors(
    road: Option<&RoadGraph>,
    zone: u32,
    from: [f32; 4],
    to: [f32; 4],
) -> Vec<[f32; 4]> {
    let nodes = road
        .filter(|graph| graph.zone() == zone)
        .and_then(|graph| graph.route([from[0], from[1], from[2]], [to[0], to[1], to[2]]));
    let Some(nodes) = nodes else {
        return vec![from, to];
    };
    let mut anchors = Vec::with_capacity(nodes.len() + 2);
    anchors.push(from);
    anchors.extend(nodes.into_iter().map(|p| [p[0], p[1], p[2], 1.0]));
    anchors.push(to);
    anchors
}

/// One point every [`STEP`] metres along the x/z polyline, with the ground height between
/// the client's own ends and the last height held across a hole in the grid.
fn sample(grid: &HeightGrid, anchors: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let run: f32 = anchors
        .windows(2)
        .map(|pair| ((pair[1][0] - pair[0][0]).powi(2) + (pair[1][2] - pair[0][2]).powi(2)).sqrt())
        .sum();
    let segments = ((run / STEP).ceil() as usize).clamp(1, MAX_POINTS - 1);
    let first = anchors.first().copied().unwrap_or([0.0; 4]);
    let last = anchors.last().copied().unwrap_or(first);
    let mut y = first[1];
    (0..=segments)
        .map(|i| {
            // The ends are the client's own points; between them follow the ground,
            // holding the last height across a hole in the grid.
            let mut point = match i {
                0 => first,
                _ if i == segments => last,
                _ => along(anchors, run * i as f32 / segments as f32),
            };
            if i != 0 && i != segments {
                y = grid.height_at(point[0], point[2]).unwrap_or(y);
                point[1] = y;
            }
            point
        })
        .collect()
}

/// The point `distance` metres along the polyline, clamped to its ends; zero-length
/// segments (a road node equal to a client point) are skipped.
fn along(anchors: &[[f32; 4]], distance: f32) -> [f32; 4] {
    let mut left = distance.max(0.0);
    for pair in anchors.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
        if length > 0.0 && left <= length {
            let t = left / length;
            return std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
        }
        left -= length;
    }
    anchors.last().copied().unwrap_or([0.0; 4])
}
