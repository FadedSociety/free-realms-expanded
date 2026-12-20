//! Same-lot pad routing (R). The shipped fixture rows identify the blue, red and purple items;
//! pairing by fixture GUID, trigger distances and the half-unit lift are reconstructed policy.
//! Resolve against the live placements, not a persisted link or a visitor's inventory.

use super::{FixtureConfig, HousingService, SavedFixture, fixture_actor_guid};
use crate::dev_teleport::Relocation;

#[derive(Clone, Copy, Debug)]
enum Route {
    Pair,
    OneWay,
    Random,
}

#[derive(Clone, Debug)]
pub(crate) struct Teleporters {
    definitions: [(Option<i32>, Route); 3],
    /// Per visit, not per lot: another visitor can still travel.
    landing: Option<u64>,
}

impl Teleporters {
    pub(crate) fn new(config: &FixtureConfig) -> Self {
        // Item IDs are stable; the corresponding fixture IDs are configuration keys.
        let definition = |item| {
            config
                .row_for_item_definition(item)
                .ok()
                .map(|row| row.fixture_definition_id)
        };
        Self {
            definitions: [
                (definition(10358), Route::Pair),
                (definition(10362), Route::OneWay),
                (definition(10363), Route::Random),
            ],
            landing: None,
        }
    }

    pub(crate) fn clear_landing(&mut self) {
        self.landing = None;
    }

    pub(crate) fn travel(
        &mut self,
        service: &HousingService,
        house: u64,
        actor: u64,
        position: [f32; 3],
        target: Option<u64>,
    ) -> Option<Relocation> {
        if service.house_of(actor).ok()? != house || service.edit_mode.contains_key(&actor) {
            return None;
        }
        let (fixtures, property) = service.housing.visit_fixtures(actor, house)?;
        if let Some(landing) = self.landing {
            // Clicks never re-arm a pad. Require an accepted step clear of the landing,
            // even if another pad overlaps it. A picked-up endpoint no longer holds a lock.
            if let Some(pad) = fixtures.get(&landing) {
                let [x, _, z] = pad.transform.position;
                if target.is_some() || (position[0] - x).powi(2) + (position[2] - z).powi(2) <= 25.0 {
                    return None;
                }
            }
            self.clear_landing();
        }
        let (source, route) = fixtures.values().find_map(|pad| {
            let (_, route) = self.definitions.iter().find(|(id, _)| *id == Some(pad.fixture_definition_id))?;
            if pad.house_guid != house || target.is_some_and(|id| id != fixture_actor_guid(pad.fixture_guid)) {
                return None;
            }
            let [x, y, z] = pad.transform.position;
            let horizontal = (position[0] - x).powi(2) + (position[2] - z).powi(2);
            let vertical = (position[1] - y).abs();
            let scale = pad.transform.scale;
            let close = horizontal + vertical * vertical <= 25.0;
            let on_pad = horizontal <= (1.5 * scale).powi(2) && vertical <= 2.25 * scale;
            (close && (target.is_some() || on_pad) && property.contains(pad.transform.position))
                .then_some((pad, *route))
        })?;
        let peers = fixtures.values().filter(|pad| {
            pad.house_guid == house && pad.fixture_definition_id == source.fixture_definition_id
        });
        let destination = destination(peers, source.fixture_guid, route, random_index)?;
        let mut arrival = destination.transform.position;
        arrival[1] += 0.5;
        if !property.contains(destination.transform.position) || !property.contains(arrival) {
            return None;
        }
        let [x, y, z, _] = destination.transform.tilt;
        self.landing = Some(destination.fixture_guid);
        Some(Relocation {
            position: arrival,
            rotation: [x, y, z],
        })
    }
}

/// The lot's BTreeMap already orders these by GUID. An odd trailing pad has no partner.
fn destination<'a>(
    mut peers: impl Iterator<Item = &'a SavedFixture> + Clone,
    source: u64,
    route: Route,
    choose: impl FnOnce(usize) -> Option<usize>,
) -> Option<&'a SavedFixture> {
    if matches!(route, Route::Random) {
        let mut others = peers.filter(|pad| pad.fixture_guid != source);
        return others.nth(choose(others.clone().count())?);
    }
    loop {
        let first = peers.next()?;
        let second = peers.next()?;
        if first.fixture_guid == source {
            return Some(second);
        }
        if second.fixture_guid == source {
            return matches!(route, Route::Pair).then_some(first);
        }
    }
}

fn random_index(count: usize) -> Option<usize> {
    match count {
        0 => return None,
        1 => return Some(0),
        _ => {}
    }
    // Discard the short final bucket rather than favoring earlier GUIDs.
    let limit = usize::MAX - usize::MAX % count;
    loop {
        let mut bytes = [0; size_of::<usize>()];
        getrandom::getrandom(&mut bytes).ok()?;
        let value = usize::from_ne_bytes(bytes);
        if value < limit {
            return Some(value % count);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_routes_exclude_the_source_at_every_position() {
        let pads = [1, 2, 3, 4].map(|fixture_guid| SavedFixture {
            fixture_guid,
            house_guid: 7,
            item_instance_id: fixture_guid as u32,
            fixture_definition_id: 10363,
            transform: Default::default(),
            placed_by: 11,
        });
        for source in 1..=4 {
            let actual = [0, 1, 2].map(|index| {
                destination(pads.iter(), source, Route::Random, |bound| {
                    assert_eq!(bound, 3);
                    Some(index)
                })
                .unwrap()
                .fixture_guid
            });
            assert!(actual.into_iter().eq((1..=4).filter(|&id| id != source)));
        }
        assert!(destination(pads[..1].iter(), 1, Route::Random, random_index).is_none());
    }
}
