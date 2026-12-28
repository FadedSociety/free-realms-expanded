//! Two moving files on the shared world clock. Only their clocks are viewer-local;
//! no path progress depends on arrival order, distance travelled or missed ticks.
use super::*;

struct Route {
    // Runtime actor, client model, delay behind the leader in ms.
    file: &'static [(u64, i32, u64)],
    points: &'static [(u64, [f32; 3])],
    phase_ms: u64,
    center: [f32; 3],
    radius: f64,
}

// (R) Sanctuary FabledRealms 3454–56, road 939–937 toward 936. vuhd_FeDKEs
// 26–34: ~3 intervals past the flower stakes in four seconds; a 3.24 m gap.
// Y follows terrain. The end turns and the other side of the road are inferred.
static ARCHERS: Route = Route {
    file: &[(100_000_003_454, 214, 0), (100_000_003_455, 214, 1350), (100_000_003_456, 214, 2700)],
    points: include!("../../data/content/greenwood_walk.in"),
    phase_ms: 7090, // the leader reaches the bend at the first call, t=1 s
    center: [-1942., -39., -481.],
    radius: 32.,
};

// (R) FabledRealms 1941/42 on the fenced descent, then 246–243 to 1586,
// the board rack and sand below the lookout. -KuE-ZQYjh0 422–428,
// zTAUhC0Rnqc 240, wI2eLQKFFHg 210–212. The links, pace, return and extent
// are estimates. The separate upper bridge sighting doesn't establish a join.
static SURFERS: Route = Route {
    file: &[(100_000_001_941, 311, 0), (100_000_001_942, 654, 1480)],
    points: include!("../../data/content/seaside_walk.in"),
    phase_ms: 480,
    center: [-547., -34., -1230.],
    radius: 50.,
};

#[derive(Clone, Copy)]
pub(super) struct March {
    route: &'static Route,
    tick: u64,
}

impl March {
    pub(super) fn pose(self, guid: u64) -> Option<WalkPose> {
        let &(_, _, delay) = self.route.file.iter().find(|row| row.0 == guid)?;
        let points = self.route.points;
        let period = points.last()?.0;
        let phase = (self.tick % period + self.route.phase_ms + period - delay) % period;
        Some(WalkPose::at(points, phase))
    }
}

impl NpcVisibility {
    pub(crate) fn sample_procession(&mut self, zone: u32, at: [f32; 3], now_ms: u64) -> bool {
        let tick = now_ms - now_ms % patrol::TICK_MS;
        let old = self.march;
        self.march = None;
        if zone != OPEN_WORLD_ZONE {
            return false;
        }
        for route in [&ARCHERS, &SURFERS] {
            if distance_squared(at, route.center) > (NPC_VISIBILITY_RADIUS + route.radius).powi(2) {
                continue;
            }
            // Never animate a replacement body or an incomplete fixture as this file.
            if route.file.iter().all(|&(guid, model, _)| {
                self.passive_row(zone, guid).is_some_and(|row| row.spawn.model_id == model)
            }) {
                self.march = Some(March { route, tick });
                return old.is_none_or(|m| m.tick != tick || !std::ptr::eq(m.route, route));
            }
        }
        false
    }

    /// Hearing follows the moving speaker, not the reference snapshot.
    pub fn procession_position(&self, guid: u64) -> Option<[f32; 3]> {
        Some(self.march?.pose(guid)?.position)
    }

    /// Skip the zone-wide diff on ordinary strides, but never at a visibility
    /// crossing or when a marcher could displace the 64th actor.
    pub fn procession_needs_view(&self, at: [f32; 3], known: &BTreeSet<u64>) -> bool {
        self.march.is_some_and(|march| march.route.file.iter().any(|&(guid, _, _)| {
            let pos = march.pose(guid).unwrap().position;
            let near = distance_squared(at, pos) <= NPC_VISIBILITY_RADIUS.powi(2);
            near != known.contains(&guid) || (near && known.len() == NPC_VISIBILITY_LIMIT)
        }))
    }

    pub fn procession_steps<'a>(&'a self, known: &'a BTreeSet<u64>, wanted: &'a BTreeSet<u64>)
        -> impl Iterator<Item = Vec<u8>> + 'a
    {
        self.march.into_iter().flat_map(move |march| {
            march.route.file.iter().filter_map(move |&(guid, _, _)| {
                if !known.contains(&guid) || !wanted.contains(&guid) {
                    return None;
                }
                let pose = march.pose(guid)?;
                Some(patrol::movement_packet(guid, pose.position, pose.heading))
            })
        })
    }
}
