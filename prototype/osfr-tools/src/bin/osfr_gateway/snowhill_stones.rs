//! One fall-away clock per physical stone. A session remembers only what its
//! current AddNpc has been told, never when the stone should fall or return.
use super::*;
use osfr_tools::{encounter::animation, gameplay::snowhill_playground::stone_under};

// (R) Let the 0.9 s dust clip play, then most of the 1.67 s shrink before
// dropping support. The five-second gap follows the fallaway script precedent.
const SHRINK_MS: u64 = 900;
const DROP_MS: u64 = 2_400;
const RESET_MS: u64 = DROP_MS + 5_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Warning,
    Shrinking,
    Gap,
}

pub(super) type View = BTreeMap<u64, Phase>;

struct Contact {
    start: u64,
    last: u64,
}

impl Contact {
    fn phase(&self, now: u64) -> Option<Phase> {
        match now.saturating_sub(self.start) {
            ..SHRINK_MS => Some(Phase::Warning),
            SHRINK_MS..DROP_MS => Some(Phase::Shrinking),
            DROP_MS..RESET_MS => Some(Phase::Gap),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Stones(BTreeMap<i32, BTreeMap<u64, Contact>>);

impl Stones {
    // Called for all ready, loaded players before reconciling the first viewer.
    pub(super) fn contact(&mut self, instance: i32, gateway: &Gateway, now: u64) {
        let state = gateway.state();
        if state.zone_id == 0
            && let Some(id) = stone_under(state.position)
            && gateway.gameplay().and_then(|game| game.npc_model(id)) == Some(1926)
        {
            self.0.entry(instance).or_default().entry(id)
                .and_modify(|contact| contact.last = now)
                .or_insert(Contact { start: now, last: now });
        }
    }

    pub(super) fn finish_tick(&mut self, instances: &[i32], now: u64) {
        self.0.retain(|instance, field| {
            if !instances.contains(instance) {
                return false;
            }
            // Leaving never cancels a fall. Conversely, a stale standing pose
            // must not repeatedly re-arm the block without a fresh landing.
            field.retain(|_, c| c.phase(now).is_some() || c.last == now);
            !field.is_empty()
        });
    }

    pub(super) fn sync(&self, instance: i32, viewer: &mut Session, now: u64) {
        let field = self.0.get(&instance);
        // An expired stone may already be gone from the shared map if this
        // viewer's reliable queue refused the restore. Retry that viewer alone.
        let resets: Vec<_> = viewer.stone_view.keys().copied().filter(|id| {
            field.and_then(|f| f.get(id)).and_then(|c| c.phase(now)).is_none()
        }).collect();
        for id in resets {
            if let Err(error) = send(viewer, id, None) {
                Server::refuse_field_delivery(viewer, error);
                return;
            }
            viewer.stone_view.remove(&id);
        }
        let Some(field) = field else { return };
        for (&id, contact) in field {
            let Some(phase) = contact.phase(now) else { continue };
            if !viewer.known_npcs.contains(&id) || viewer.stone_view.get(&id) == Some(&phase) {
                continue;
            }
            if let Err(error) = send(viewer, id, Some(phase)) {
                Server::refuse_field_delivery(viewer, error);
                return;
            }
            viewer.stone_view.insert(id, phase);
        }
    }
}

// 35/50 SetCollidable uses the positive sense, unlike spawn DisableCollision.
fn collidable(id: u64, enabled: bool) -> [u8; 13] {
    let mut packet = [0; 13];
    packet[..4].copy_from_slice(&[35, 0, 50, 0]);
    packet[4..12].copy_from_slice(&id.to_le_bytes());
    packet[12] = u8::from(enabled);
    packet
}

fn send(viewer: &mut Session, id: u64, next: Option<Phase>) -> Result<(), Box<dyn std::error::Error>> {
    let previous = viewer.stone_view.get(&id).copied();
    let mut queue = |body: &[u8]| viewer.queue_shared_message(&wrap_application(body));
    if next.is_none() || previous == Some(Phase::Gap) {
        queue(&collidable(id, true))?;
        queue(&animation(id, 1, true))?;
    }
    match next {
        Some(Phase::Warning) => queue(&animation(id, 2801, false)),
        Some(Phase::Shrinking) => {
            queue(&animation(id, 104, true))?;
            queue(&animation(id, 2802, false))
        }
        Some(Phase::Gap) => {
            // A late AddNpc needs the collapsed pose, not old one-shots.
            if previous != Some(Phase::Shrinking) {
                queue(&animation(id, 104, true))?;
            }
            queue(&collidable(id, false))
        }
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{f120_fishing_hour_reconnect::drain_replies, tests::test_support};

    fn viewer(options: &Options, id: u32) -> Session {
        let mut session = test_support::enter(options, id);
        for op in [13, 10] {
            session.gateway.handle(&wrap_application(&[op, 0])).unwrap();
        }
        session
    }

    fn packets(session: &mut Session, now: u64) -> Vec<Vec<u8>> {
        drain_replies(session, now).into_iter().map(|p| p[7..].to_vec()).collect()
    }

    #[test]
    fn snowhill_stones_share_one_landing_clock_and_resync_a_late_view() {
        if !test_support::bin_test_target("snowhill_stones") { return; }
        let scratch = test_support::Scratch::new("snowhill-stones");
        let options = Options {
            reference: PathBuf::new(),
            content: Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content")),
            ..test_support::options(scratch.state())
        };
        let mut a = viewer(&options, 1);
        let mut b = viewer(&options, 2);
        // Derive a real tread from the shipped AddNpc, not a copy of the layout.
        let mut at = a.gateway.state().clone();
        at.position = [202., 119., 131.];
        let (_, spawns) = a.gateway.gameplay().unwrap()
            .shared_npc_view(&at, &[], &BTreeSet::new()).unwrap();
        let (id, top) = spawns.iter().find_map(|packet| {
            let row = osfr_tools::startup_world::parse_add_npc(packet).ok()?;
            let [x, y, z, _] = row.position;
            let top = [x, y + 1.47105 * row.scale, z];
            (row.model_id == 1926 && stone_under(top) == Some(row.actor_id))
                .then_some((row.actor_id, top))
        }).expect("an actual Snowhill stone top");
        a.gateway.stage_staff_pose(top, at.rotation, None, 1000).unwrap();
        a.known_npcs.insert(id);
        b.known_npcs.insert(id);
        let mut stones = Stones::default();
        stones.contact(0, &a.gateway, 1000);
        stones.sync(7, &mut b, 1000);
        assert!(packets(&mut b, 1000).is_empty());
        for viewer in [&mut a, &mut b] {
            stones.sync(0, viewer, 1000);
            assert_eq!(packets(viewer, 1000), [animation(id, 2801, false)]);
        }
        stones.contact(0, &a.gateway, 1899);
        for viewer in [&mut a, &mut b] {
            stones.sync(0, viewer, 1899);
            assert!(packets(viewer, 1899).is_empty());
            stones.sync(0, viewer, 1900);
            assert_eq!(packets(viewer, 1900), [animation(id, 104, true), animation(id, 2802, false)]);
            stones.sync(0, viewer, 3399);
            assert!(packets(viewer, 3399).is_empty());
        }
        b.known_npcs.clear();
        b.stone_view.clear();
        stones.sync(0, &mut a, 3400);
        stones.sync(0, &mut b, 3400);
        let mut off = vec![35, 0, 50, 0];
        off.extend(id.to_le_bytes());
        off.push(0);
        assert_eq!(packets(&mut a, 3400), [off.clone()]);
        assert!(packets(&mut b, 3400).is_empty());
        b.known_npcs.insert(id);
        stones.sync(0, &mut b, 4000);
        assert_eq!(packets(&mut b, 4000), [animation(id, 104, true), off.clone()]);
        off[12] = 1;
        for viewer in [&mut a, &mut b] {
            stones.sync(0, viewer, 8399);
            assert!(packets(viewer, 8399).is_empty());
            stones.sync(0, viewer, 8400);
            assert_eq!(packets(viewer, 8400), [off.clone(), animation(id, 1, true)]);
            stones.sync(0, viewer, 8450);
            assert!(packets(viewer, 8450).is_empty());
        }
        stones.finish_tick(&[0], 8450);
        stones.contact(0, &a.gateway, 8500);
        stones.sync(0, &mut a, 8500);
        assert_eq!(packets(&mut a, 8500), [animation(id, 2801, false)]);
        stones.finish_tick(&[], 8500);
        stones.sync(0, &mut b, 8500);
        assert!(packets(&mut b, 8500).is_empty(), "a collected instance cannot leak into its replacement");
    }
}
