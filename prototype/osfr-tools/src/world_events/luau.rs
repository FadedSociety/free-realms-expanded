//! Public Luaus (wiki 10677/10777), unrelated to the invitation-only private venues.
//! Each site owns one timed run. Only the checkout commit starts it: a ticket is never a bag item.
use super::*;

pub const TICKET: i32 = 910_231; // (R) Global.Text 5102398/99, not an original server key.
pub const DURATION_MS: u64 = 20 * 60 * 1000;
pub const PUBLIC: ZoneInstance = ZoneInstance { zone_id: 0, instance_id: 0 };
pub const SITES: [Site; 3] = [Site(0), Site(1), Site(2)];
const FIRST_DISPLAY: i32 = TICKET + 1;
// yBwnL7jnweI 44–68s, looking inland. Each display opens its own Station Cash pack.
const DISPLAYS: [(i32, i32); 8] = [
    (1797, 42278), (1795, 420208), (1811, 151344), (1791, 151342),
    (1792, 156882), (1796, 156883), (1812, 156866), (1793, 156865),
];

pub(crate) fn display_sku(id: i32) -> bool {
    (FIRST_DISPLAY..FIRST_DISPLAY + DISPLAYS.len() as i32).contains(&id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site(usize);

impl Site {
    pub fn host(self) -> u64 {
        [9_500_000_069, 9_500_000_540, 9_500_001_540][self.0]
    }

    pub fn quest(self) -> u32 { 3_958_669 + self.0 as u32 }

    pub fn for_quest(id: u32) -> Option<Self> {
        SITES.get(id.checked_sub(3_958_669)? as usize).copied()
    }

    fn key(self) -> &'static str {
        ["luau_blackspore", "luau_sanctuary", "luau_seaside"][self.0]
    }

    fn scene(self) -> WorldEvent {
        // Client lines 419940, 419939 and 419938. (R) Nearby region, not all of zone 0.
        let region = ["Blackspore", "Sanctuary", "Seaside"][self.0];
        let positions = [BLACKSPORE, SANCTUARY, SEASIDE][self.0];
        let [dx, dz] = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0]][self.0];
        let mut actors = Vec::with_capacity(positions.len());
        let mut steps = Vec::with_capacity(positions.len() * 2 + 1);
        for (index, &position) in positions.iter().enumerate() {
            let (model_id, name_string_id) = match index {
                0..=7 => DISPLAYS[index],
                8 => (1782, 420624),
                9..=14 => (1783, 420622),
                _ => (1785, [420680, 420623, 420140][self.0]),
            };
            let display = index < DISPLAYS.len();
            let sign = if display { 1.0 } else { -1.0 };
            let [x, y, z] = position;
            let mut spawn = NpcSpawn {
                name_string_id, model_id,
                position: [x, y, z, 1.0], rotation: [sign * dx, 0.0, sign * dz, 0.0],
                hide_nameplate: u8::from(!display), is_interactable: u8::from(display),
                ..crate::world::content_spawn_template()
            };
            if !display { spawn.interact_range = 0; }
            actors.push(Actor { spawn, position, remove_effect: 0 });
            steps.push(Step { at_ms: 0, actor: index, op: Op::Spawn(0), branch: None });
        }
        steps.push(Step { at_ms: 0, actor: 0, op: Op::Broadcast(0), branch: None });
        steps.extend((0..actors.len()).map(|actor| Step {
            at_ms: DURATION_MS, actor, op: Op::Remove(0), branch: None,
        }));
        WorldEvent {
            key: self.key().to_owned(), actors, steps,
            broadcasts: vec![Broadcast {
                text: format!("A luau party has started in {region}!"), radius_m: Some(160.0),
            }],
            cycles: Vec::new(), branches: Vec::new(), schedule: None, dance_off: None,
        }
    }
}

/// A persisted errand must recognize its party on reconnect, not a recycled process-local guid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parties([u64; 3]);

impl Parties {
    pub fn run(self, site: Site) -> u64 { self.0[site.0] }
}

impl WorldEvents {
    /// Called by the single world owner immediately after the debit commits, with no intervening tick.
    pub fn start_luau(&mut self, site: Site, now_ms: u64) {
        assert!(self.start(site.scene(), PUBLIC, now_ms));
        self.runs.get_mut(site.key()).unwrap().luau = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos().max(1) as u64;
    }

    pub fn parties(&self) -> Parties {
        Parties(SITES.map(|site| self.runs.get(site.key()).map_or(0, |run| run.luau)))
    }

    /// Lend the staged gateway only what this player could see. No event state is mutated
    /// by opening a window, staging a purchase, or discarding a failed save.
    pub fn luau_access(&self, viewer: SessionId, zone: ZoneInstance, now_ms: u64) -> Access {
        let mut access = Access::default();
        if zone == PUBLIC {
            for site in SITES {
                let Some(run) = self.runs.get(site.key()) else {
                    access.available[site.0] = true;
                    continue;
                };
                if run.luau == 0 || now_ms.saturating_sub(run.started_ms) >= DURATION_MS { continue; }
                let mut seen = 0;
                for (index, actor) in run.actors.iter().take(DISPLAYS.len()).enumerate() {
                    if actor.live && actor.seen_by.contains(&viewer) { seen |= 1 << index; }
                }
                access.displays[site.0] = (run.serial, seen);
            }
        }
        access
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Access {
    available: [bool; 3],
    displays: [(u32, u8); 3],
}

impl Access {
    pub(crate) fn can_start(self, site: Site) -> bool { self.available[site.0] }

    pub(crate) fn attending(self, site: Site) -> bool { self.displays[site.0].0 != 0 }

    /// Recheck both the run serial and current pose on click and checkout, even within a batch.
    pub(crate) fn display(self, target: u64, position: [f32; 3]) -> Option<i32> {
        let (serial, index) = event_guid_parts(target)?;
        if index >= DISPLAYS.len() { return None; }
        let site = self.displays.iter().position(|&(run, seen)| run == serial && seen & (1 << index) != 0)?;
        let at = [BLACKSPORE, SANCTUARY, SEASIDE][site][index];
        within(position, at, 12.0, false).then_some(FIRST_DISPLAY + index as i32)
    }
}

// (R) Offsets fitted to zone_0.hgt around the registered Tiger positions. Eight mannequins,
// drummer, six hula penguins, then the torch perimeter. Seaside: yBwnL7jnweI 40–68, 212–218s.
// Sanctuary 34s confirms the raised display line; other placements there and the Blackspore
// arrangement are inferred. Both performers have their own hula loops in the client actors.
const BLACKSPORE: &[[f32; 3]] = &[
    [-1750.413, -33.307, 1044.6],
    [-1749.877, -33.525, 1046.7],
    [-1749.032, -33.55, 1048.8],
    [-1747.878, -33.152, 1050.9],
    [-1750.413, -32.883, 1039.4],
    [-1749.877, -32.775, 1037.3],
    [-1749.032, -32.667, 1035.2],
    [-1747.878, -32.557, 1033.1],
    [-1741.5, -31.631, 1043.5],
    [-1743.661, -32.403, 1038.4],
    [-1742.794, -32.211, 1040.1],
    [-1742.273, -31.973, 1041.8],
    [-1742.273, -32.112, 1045.2],
    [-1742.794, -32.626, 1046.9],
    [-1743.661, -33.026, 1048.6],
    [-1750.771, -33.252, 1043.5],
    [-1749.693, -33.57, 1047.75],
    [-1747.35, -32.697, 1052.0],
    [-1750.771, -33.01, 1040.5],
    [-1749.693, -32.739, 1036.25],
    [-1747.35, -32.505, 1032.0],
    [-1744.2, -32.2, 1035.0],
    [-1744.0, -33.1, 1051.0],
    [-1741.5, -32.175, 1037.0],
    [-1741.0, -32.7, 1049.5],
];
const SANCTUARY: &[[f32; 3]] = &[
    [-1316.733, -17.054, 306.7],
    [-1317.146, -17.002, 304.6],
    [-1317.798, -16.545, 302.5],
    [-1318.689, -15.971, 300.4],
    [-1316.733, -16.76, 311.9],
    [-1317.146, -16.372, 314.0],
    [-1317.798, -16.234, 316.1],
    [-1318.689, -16.329, 318.2],
    [-1328.0, -19.385, 308.3],
    [-1326.049, -18.7, 303.2],
    [-1326.772, -19.174, 304.9],
    [-1327.205, -19.311, 306.6],
    [-1327.205, -19.141, 310.0],
    [-1326.772, -18.917, 311.7],
    [-1326.049, -18.362, 313.4],
    [-1316.761, -16.909, 310.8],
    [-1317.593, -16.302, 315.05],
    [-1319.4, -16.316, 319.3],
    [-1316.761, -17.126, 307.8],
    [-1317.593, -16.881, 303.55],
    [-1319.4, -16.061, 299.3],
    [-1322.6, -17.191, 300.3],
    [-1322.1, -16.852, 317.7],
    [-1327.1, -18.985, 302.3],
    [-1328.1, -18.813, 313.6],
];
const SEASIDE: &[[f32; 3]] = &[
    [-262.0, -46.15, -1230.504],
    [-259.9, -46.009, -1230.063],
    [-257.8, -45.906, -1229.622],
    [-255.7, -45.677, -1229.181],
    [-267.2, -46.075, -1230.504],
    [-269.3, -45.875, -1230.063],
    [-271.4, -45.679, -1229.622],
    [-273.5, -45.533, -1229.181],
    [-264.1, -42.025, -1214.5],
    [-270.1, -42.956, -1216.64],
    [-268.1, -42.628, -1215.84],
    [-266.1, -42.412, -1215.36],
    [-262.1, -42.317, -1215.36],
    [-260.1, -42.441, -1215.84],
    [-258.1, -42.661, -1216.64],
    [-263.05, -46.267, -1231.324],
    [-258.85, -46.054, -1230.442],
    [-254.4, -45.726, -1229.508],
    [-266.15, -46.22, -1231.324],
    [-270.35, -45.827, -1230.442],
    [-274.8, -45.541, -1229.508],
    [-275.3, -45.08, -1226.3],
    [-275.3, -44.325, -1222.3],
    [-275.3, -43.39, -1218.3],
    [-253.9, -45.241, -1226.3],
    [-253.9, -44.285, -1222.3],
    [-253.9, -42.986, -1218.3],
    [-272.6, -41.645, -1213.5],
    [-268.1, -41.575, -1213.5],
    [-261.1, -41.5, -1213.5],
    [-256.6, -41.4, -1213.5],
];
