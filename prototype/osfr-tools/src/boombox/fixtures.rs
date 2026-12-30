//! A placed actor belongs to housing, not the item bar. Start and stop its
//! own animation without spawning another NPC, poofing, or removing furniture.
use super::*;

#[derive(Clone, Debug)]
pub struct FixtureMusic {
    pub(crate) house: u64,
    pub(crate) actor: u64,
    pub(crate) position: [f32; 3],
    pub(crate) action: Playback,
}

#[derive(Clone, Debug)]
pub(crate) enum Playback {
    Box(Arc<Boombox>),
    Piano,
    Radio { animation: i32, dance: Option<Arc<Boombox>> },
    Off,
}

impl Boomboxes {
    /// One sound source per lot (R). A second press toggles a box or piano;
    /// choosing a radio channel explicitly replaces the previous channel.
    pub fn play_fixture(&mut self, command: FixtureMusic, zone: ZoneInstance, now: u64, players: &PlayerRegistry) -> Sends {
        let FixtureMusic { house, actor, position, action } = command;
        let mut sends = Vec::new();
        if let Some(index) = self.live.iter().position(|p| p.zone == zone && p.fixture.is_some_and(|(lot, _)| lot == house)) {
            let same = self.live[index].guid == actor;
            if !same && matches!(action, Playback::Off) { return sends; }
            self.stop_fixture(index, players, &mut sends);
            if same && matches!(action, Playback::Box(_) | Playback::Piano) { return sends; }
        }
        let (start, stop, song, row) = match action {
            Playback::Off => return sends,
            Playback::Box(row) => {
                let effect = pick(&row.tints, &mut self.rng).map(|t| t.song_effect_id).filter(|id| *id > 0);
                // Chiller, Xmas, Totem, Ghettoblaster and Valentines use amb_loop_05
                // for a silent stand. loc_stand alone leaves the bump effects running.
                // Realm Shake also has loop 05, but binds its song to that slot.
                let off = match row.model_id {
                    1062 | 1661 | 1936 | 2059 | 2217 => 2140,
                    _ => IDLE_ANIMATION,
                };
                (BOX_ANIMATION, off, effect, Some(row))
            }
            Playback::Piano => (2100, 2110, None, None),
            Playback::Radio { animation, dance } => (animation, 2190, None, dance),
        };
        let duration = row.as_ref().map_or(180_000, |b| b.duration_ms);
        let mut placed = Placed {
            guid: actor, owner: 0, zone, position, tag: actor as i32, song,
            add: animation_packet(actor, start, true),
            fixture: Some((house, stop)),
            ends_ms: Some(now.saturating_add(u64::from(duration))),
            seen_by: BTreeSet::new(),
            priority: row.as_ref().map_or(0, |b| b.priority),
            range_m: row.as_ref().map_or(0., |b| b.range_m),
            transform: row.as_ref().filter(|b| b.kind == Kind::Transform).map(|b| Transform::new(b)),
            dance: row.and_then(Dance::new),
            live_event: None,
        };
        for viewer in players.nearby_sessions(zone, position) {
            placed.show(viewer, false, &mut sends);
        }
        self.live.push(placed);
        sends
    }

    fn stop_fixture(&mut self, index: usize, players: &PlayerRegistry, sends: &mut Sends) {
        let mut old = self.live.remove(index);
        self.released.extend(old.release());
        old.seen_by.retain(|viewer| players.get(*viewer).is_some_and(|p| p.zone == old.zone));
        old.end(sends);
    }

    /// A pickup stops playback; moving the furniture moves the dance area.
    pub fn refresh_fixtures(&mut self, lot: &crate::housing::LotSnapshot, players: &PlayerRegistry) -> Sends {
        let mut sends = Vec::new();
        for i in (0..self.live.len()).rev() {
            let b = &mut self.live[i];
            if !b.fixture.is_some_and(|(house, _)| house == lot.lot_guid) { continue; }
            if let Some(f) = lot.fixtures.iter().find(|f| crate::housing_service::fixture_actor_guid(f.fixture_guid) == b.guid) {
                b.position = f.transform.position;
            } else {
                self.stop_fixture(i, players, &mut sends);
            }
        }
        sends
    }
}
