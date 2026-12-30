//! Moving groups on the shared field clock. A late arrival samples the current
//! leg instead of restarting the route or replaying missed turns.
use super::*;

struct Walker {
    guid: u64,
    model: i32,
    delay: u64,
    points: &'static [(u64, [f32; 3])],
}

struct Route {
    file: &'static [Walker],
    phase_ms: u64,
    center: [f32; 3],
    radius: f64,
}

// jIehyPj4RWA 400–408: the bear bounds downhill as the rabbit springs toward it.
// (R) Short ground tracks along the two Legacy headings; exact pace, return and
// repeat interval unknown. Both have loc_run; rabbit_loc_run_hop is absent.
static SWEETWATER: Route = Route {
    center: [146., 38., -477.],
    radius: 6.,
    phase_ms: 0,
    file: &[
        Walker { guid: 100_000_003_778, model: 92, delay: 0, points: &[
            (0, [143.3173, 38.8325, -481.3941]), (600, [144.3692, 38.344, -479.6931]),
            (900, [144.8952, 38.184, -478.8426]), (2400, [144.8952, 38.184, -478.8426]),
            (2700, [144.3692, 38.344, -479.6931]), (3300, [143.3173, 38.8325, -481.3941]),
            (12000, [143.3173, 38.8325, -481.3941]),
        ] },
        Walker { guid: 100_000_001_664, model: 403, delay: 500, points: &[
            (0, [148.1768, 37.95842, -473.5395]), (400, [147.837, 37.956, -473.9063]),
            (1900, [147.837, 37.956, -473.9063]), (2300, [148.1768, 37.95842, -473.5395]),
            (12000, [148.1768, 37.95842, -473.5395]),
        ] },
    ],
};

// One quest-owned pickup on the shared clock. (R) Terrain north of Isabella;
// the original pages describe a wandering bear, not its pace or exact path.
static GOLDEN_BEAR: Route = Route {
    center: [-1610., -40., -441.],
    radius: 19.,
    phase_ms: 0,
    file: &[Walker {
        guid: crate::harvest_nodes::GOLDEN_BEAR,
        model: 91,
        delay: 0,
        points: &[
            (0, [-1628., -39.3, -444.]), (2300, [-1624., -39.8, -443.]),
            (4800, [-1620., -39.9, -441.]), (7000, [-1616., -39.975, -440.5]),
            (9200, [-1612., -39.8, -441.]), (11400, [-1608., -39.75, -441.]),
            (13700, [-1604., -39.8, -442.]), (15900, [-1600., -40.0, -442.]),
            (18200, [-1596., -40.0, -441.]), (20600, [-1593., -39.85, -438.]),
            (23600, [-1593., -39.85, -438.]), (26000, [-1596., -40.0, -441.]),
            (28300, [-1600., -40.0, -442.]), (30500, [-1604., -39.8, -442.]),
            (32800, [-1608., -39.75, -441.]), (35000, [-1612., -39.8, -441.]),
            (37200, [-1616., -39.975, -440.5]), (39400, [-1620., -39.9, -441.]),
            (41900, [-1624., -39.8, -443.]), (44200, [-1628., -39.3, -444.]),
            (47200, [-1628., -39.3, -444.]),
        ],
    }],
};

const GREENWOOD: &[(u64, [f32; 3])] = include!("../../data/content/greenwood_walk.in");
// (R) Sanctuary FabledRealms 3454–56, road 939–937 toward 936. vuhd_FeDKEs
// 26–34: ~3 intervals past the flower stakes in four seconds; a 3.24 m gap.
// Y follows terrain. The end turns and the other side of the road are inferred.
static ARCHERS: Route = Route {
    file: &[
        Walker { guid: 100_000_003_454, model: 214, delay: 0, points: GREENWOOD },
        Walker { guid: 100_000_003_455, model: 214, delay: 1350, points: GREENWOOD },
        Walker { guid: 100_000_003_456, model: 214, delay: 2700, points: GREENWOOD },
    ],
    phase_ms: 7090, // the leader reaches the bend at the first call, t=1 s
    center: [-1942., -39., -481.],
    radius: 32.,
};

const SEASIDE: &[(u64, [f32; 3])] = include!("../../data/content/seaside_walk.in");
// (R) FabledRealms 1941/42 on the fenced descent, then 246–243 to 1586,
// the board rack and sand below the lookout. -KuE-ZQYjh0 422–428,
// zTAUhC0Rnqc 240, wI2eLQKFFHg 210–212. The links, pace, return and extent
// are estimates. The separate upper bridge sighting doesn't establish a join.
static SURFERS: Route = Route {
    file: &[
        Walker { guid: 100_000_001_941, model: 311, delay: 0, points: SEASIDE },
        Walker { guid: 100_000_001_942, model: 654, delay: 1480, points: SEASIDE },
    ],
    phase_ms: 480,
    center: [-547., -34., -1230.],
    radius: 50.,
};

// uJeBKa0tAy4 46–86, 0-8dyaBN6rs 26/48: defenders move to opposite sides
// of the grass. Robbers approach empty, take a present and run back out.
// (R) Lanes from the two Legacy homes to either side of present 1259130192;
// terrain Y, paths, lap times, staging and the link to the ordinary pair inferred.
static TREE: Route = Route {
    center: [253., 27., 419.],
    radius: 34.,
    phase_ms: 0,
    file: &[
        Walker { guid: 100_000_031_443, model: 1907, delay: 0, points: &[
            (0, [229.882, 24.29, 400.234]), (1200, [232., 24.7, 402.]),
            (2600, [235., 25.25, 404.]), (4100, [238., 25.7, 406.]),
            (6000, [243., 26.45, 407.]), (7800, [243., 26.45, 407.]),
            (9600, [239., 25.85, 408.]), (11600, [234., 25.2, 407.]),
            (13200, [231., 24.6, 404.]), (15000, [229.882, 24.29, 400.234]),
        ] },
        Walker { guid: 100_000_031_445, model: 1907, delay: 7500, points: &[
            (0, [234.009, 24.3, 395.047]), (1500, [237., 25.15, 398.]),
            (3000, [237., 25.45, 402.]), (4400, [240., 25.9, 406.]),
            (6000, [243., 26.45, 405.]), (7800, [243., 26.45, 405.]),
            (9800, [242., 26.2, 402.]), (11400, [239., 25.575, 399.]),
            (13500, [236., 24.85, 397.]), (15000, [234.009, 24.3, 395.047]),
        ] },
        Walker { guid: 100_000_033_689, model: 571, delay: 0, points: &[
            (0, [237., 25.55, 415.]), (2000, [234., 25.05, 413.]),
            (3400, [233., 24.9, 412.]), (5100, [235., 25.35, 410.]),
            (6800, [237., 25.625, 413.]), (8500, [241., 26.25, 414.]),
            (10200, [241.303, 26.26, 416.647]), (12000, [237., 25.55, 415.]),
        ] },
        Walker { guid: 100_000_033_697, model: 222, delay: 0, points: &[
            (0, [242.06, 26.29, 418.806]), (2400, [246., 26.7, 416.]),
            (4600, [245., 26.75, 413.]), (6300, [242., 26.4, 413.]),
            (9200, [240., 26., 418.]), (11000, [242.06, 26.29, 418.806]),
        ] },
        // 0-8dyaBN6rs 114–130, 186–192: two boys run on the bank above
        // Freddy’s cart; the blond boy also stops. (R) Home loops and pauses.
        Walker { guid: 100_000_033_733, model: 9, delay: 0, points: &[
            (0, [269., 28.3, 437.]), (1100, [272., 28.55, 437.]),
            (1650, [274., 28.75, 437.]), (2200, [276., 28.6, 437.]),
            (3000, [276., 28., 439.]), (4500, [272., 28.4, 440.]),
            (6000, [268., 28.2, 438.]), (6900, [267., 28.05, 436.]),
            (7800, [269., 28.25, 434.]), (9000, [272., 28.7, 433.]),
            (10600, [271., 28.6, 434.]), (12000, [269., 28.3, 437.]),
        ] },
        Walker { guid: 100_000_033_734, model: 8, delay: 0, points: &[
            (0, [272., 28.55, 437.]), (1100, [272., 28.7, 434.]),
            (2300, [272., 28.7, 434.]), (3150, [274., 28.8, 436.]),
            (3600, [275., 28.675, 437.]), (4900, [277., 27.825, 439.]),
            (6200, [274., 28.4, 439.]), (7700, [270., 28.3, 439.]),
            (9000, [268., 28.25, 437.]), (10300, [269., 28.35, 436.]),
            (12000, [272., 28.55, 437.]),
        ] },
    ],
};

// snowman_present.adr (pack_10/001195): loc_run *without* present,
// amb_oneshot_01 picks it up, amb_loop_01 runs *with* it. No loc_walk.
const PICK_UP: i32 = 2001;
const CARRY: i32 = 2100;

impl Walker {
    fn phase(&self, tick: u64) -> u64 {
        let period = self.points.last().unwrap().0;
        (tick % period + period - self.delay) % period
    }

    fn next(&self, tick: u64) -> usize {
        let phase = self.phase(tick);
        self.points.partition_point(|&(at, _)| at <= phase)
    }

    fn clip(&self, tick: u64) -> i32 {
        if matches!(self.model, 8 | 9 | 91 | 92 | 403) {
            let next = self.next(tick);
            return if self.points[next - 1].1 == self.points[next].1 {
                patrol::ANIM_ID_STAND
            } else if self.model == 91 {
                patrol::ANIM_ID_WALK
            } else {
                patrol::ANIM_ID_RUN
            };
        }
        if self.model != 1907 {
            return patrol::ANIM_ID_WALK;
        }
        match self.phase(tick) {
            0..6000 => patrol::ANIM_ID_RUN,
            6000..7800 => PICK_UP,
            _ => CARRY,
        }
    }

    fn pose(&self, tick: u64) -> WalkPose {
        let mut pose = WalkPose::at(self.points, self.phase(tick));
        // At the home pause face the next leg, not away from the other actor.
        if pose.speed == 0. && pose.position == self.points[0].1 {
            pose.heading = WalkPose::at(self.points, 0).heading;
        }
        pose
    }
}

#[derive(Clone, Copy)]
pub(super) struct March {
    route: &'static Route,
    tick: u64,
    previous: Option<u64>,
    falling: Option<u64>,
}

impl March {
    fn walker(self, guid: u64) -> Option<&'static Walker> {
        self.route.file.iter().find(|w| w.guid == guid)
    }

    pub(super) fn contains(self, guid: u64) -> bool {
        self.walker(guid).is_some()
    }

    pub(super) fn pose(self, guid: u64) -> Option<WalkPose> {
        Some(self.walker(guid)?.pose(self.tick))
    }

    pub(super) fn initial_animation(self, guid: u64) -> Option<Vec<u8>> {
        let clip = self.walker(guid)?.clip(self.tick);
        Some(patrol::animation_packet(guid, clip, clip != PICK_UP))
    }
}

impl NpcVisibility {
    pub(crate) fn sample_procession(
        &mut self, zone: u32, at: [f32; 3], now_ms: u64, falling: Option<u64>,
    ) -> bool {
        let old = self.march;
        let route = [&ARCHERS, &SURFERS, &TREE, &SWEETWATER, &GOLDEN_BEAR].into_iter().find(|route| {
            zone == OPEN_WORLD_ZONE
                && distance_squared(at, route.center) <= (NPC_VISIBILITY_RADIUS + route.radius).powi(2)
                // A partial fixture or an inactive invasion must leave the residents at home.
                && route.file.iter().all(|w| self.passive_row(zone, w.guid).is_some_and(|row| {
                    row.spawn.model_id == w.model && (row.live_event.is_none()
                        || self.season_shown(row, self.season_now_ms()))
                }))
        });
        let previous = old.filter(|m| route.is_some_and(|r| std::ptr::eq(r, m.route)));
        if previous.is_none() && (old.is_some() || route.is_some()) {
            // Reconcile kept actors too: a standing resident needs a new base pose
            // when the invasion starts or stops under a stationary viewer.
            self.revision = self.revision.wrapping_add(1);
        }
        self.march = route.map(|route| March {
            route, tick: (now_ms - now_ms % patrol::TICK_MS).saturating_add(route.phase_ms),
            previous: previous.map(|m| m.tick), falling,
        });
        self.march.is_some_and(|m| m.previous != Some(m.tick))
    }

    /// Hearing and hit tests follow the moving speaker, not the reference snapshot.
    pub fn procession_position(&self, guid: u64) -> Option<[f32; 3]> {
        Some(self.march?.pose(guid)?.position)
    }

    /// Skip the zone-wide diff on ordinary strides, but never at a visibility
    /// crossing or when a marcher could displace the 64th actor.
    pub fn procession_needs_view(&self, at: [f32; 3], known: &BTreeSet<u64>) -> bool {
        if let Some(pose) = self.scene_pose(BOSS) {
            let near = distance_squared(at, pose.position) <= NPC_VISIBILITY_RADIUS.powi(2);
            if near != known.contains(&BOSS) || (near && crowd_full(known)) {
                return true;
            }
        }
        self.march.is_some_and(|m| m.route.file.iter().any(|w| {
            let near = distance_squared(at, w.pose(m.tick).position) <= NPC_VISIBILITY_RADIUS.powi(2);
            near != known.contains(&w.guid) || (near && crowd_full(known))
        }))
    }

    pub fn procession_steps<'a>(&'a self, known: &'a BTreeSet<u64>, wanted: &'a BTreeSet<u64>)
        -> impl Iterator<Item = Vec<u8>> + 'a
    {
        self.march.into_iter().flat_map(move |m| {
            m.route.file.iter().filter(move |w| {
                Some(w.guid) != m.falling && known.contains(&w.guid) && wanted.contains(&w.guid)
            }).flat_map(move |w| {
                let clip = w.clip(m.tick);
                let changed = m.previous.is_none_or(|last| w.clip(last) != clip);
                let stopped = matches!(clip, PICK_UP | patrol::ANIM_ID_STAND);
                // A slow tick can span the whole return between two standing poses.
                let displaced = || m.previous.is_some_and(|last| {
                    w.next(last) != w.next(m.tick)
                });
                let step = (changed || !stopped || displaced()).then(|| {
                    let pose = w.pose(m.tick);
                    patrol::movement_packet(w.guid, pose.position, pose.heading)
                });
                let animation = changed.then(|| patrol::animation_packet(w.guid, clip, clip != PICK_UP));
                step.into_iter().chain(animation)
            })
        })
    }
}
