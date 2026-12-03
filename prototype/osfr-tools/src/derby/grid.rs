//! Each 34/10 carries the full start matrix; native 34/18 returns the same car to that
//! matrix (009f39b0, 00c56c60, 00c5fd21). Only the assignment is reconstructed: deal the
//! arena's authored slots once, before any seat zones. Never shuffle bodies, drivers or keys.
use super::*;
use crate::power_ups::Rng;

impl DerbyService {
    /// The actual placement sent with the car, available even before its 34/6 registration.
    pub(crate) fn grid_transform(&self, key: ParticipantKey) -> Option<&[u32; 16]> {
        let bits = &self.drivers.get(&key)?.vehicle.start_transform_bits;
        (bits[15] == 1.0f32.to_bits()).then_some(bits)
    }

    pub(super) fn grid_position(&self, key: ParticipantKey) -> Option<[f32; 3]> {
        let bits = self.grid_transform(key)?;
        Some([12, 13, 14].map(|i| f32::from_bits(bits[i])))
    }

    pub(crate) fn authored_grid(&self, first: [u32; 16]) -> Result<Vec<[u32; 16]>, DerbyError> {
        let mut grid = Vec::new();
        for slot in std::iter::once(first).chain(self.npc_vehicles.iter().map(|v| v.start_transform_bits)) {
            // Legacy in-place packages can have no placement matrices at all.
            if slot[15] != 1.0f32.to_bits() { continue; }
            let [x, z] = [12, 14].map(|i| f32::from_bits(slot[i]));
            if grid.iter().any(|other: &[u32; 16]| {
                (f32::from_bits(other[12]) - x).hypot(f32::from_bits(other[14]) - z) < self.rules.contact_radius_m
            }) {
                return Err(DerbyError::InvalidField("overlapping derby start slots"));
            }
            grid.push(slot);
        }
        if !grid.is_empty() && grid.len() < self.rules.max_drivers.max(self.humans.len()) {
            return Err(DerbyError::InvalidField("not enough distinct derby start slots"));
        }
        Ok(grid)
    }

    pub(crate) fn deal_grid(&mut self, mut grid: Vec<[u32; 16]>, rng: &mut Rng) {
        for i in (1..grid.len()).rev() {
            grid.swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
        }
        for ((&key, human), &slot) in self.drivers.iter_mut().zip(&grid) {
            human.vehicle.start_transform_bits = slot;
            human.pose = Some(human.vehicle.grid_pose(key, 0));
            // This is a placement, not an authenticated movement report. It has no pose_at_ms.
        }
        // Keep the entire deal until registration. A seat may disappear before then; its
        // slot becomes available to the fill car, without moving anyone who already zoned.
        self.start_grid = grid;
    }

    pub(super) fn remaining_grid(&mut self) -> std::vec::IntoIter<[u32; 16]> {
        let mut grid = std::mem::take(&mut self.start_grid);
        grid.retain(|slot| !self.drivers.values().any(|driver| driver.vehicle.start_transform_bits == *slot));
        grid.into_iter()
    }

    /// During the native reset animation the wreck is not where its car will land. Treat the
    /// assigned column as occupied even before the new pose arrives.
    pub(super) fn grid_reserved(&self, key: ParticipantKey) -> Option<[f32; 3]> {
        let driver = self.drivers.get(&key)?;
        match driver.recovery {
            Some(Recovery::ReleaseAt(_) | Recovery::AwaitingGridPoseUntil(_)) => self.grid_position(key),
            None if driver.state.human && driver.pose_at_ms.is_none() => self.grid_position(key),
            _ => None,
        }
    }

    /// The arena's sampled chassis height at a world position, not the lifted 34/10 marker.
    pub fn road_height_at(&self, position: [f32; 3]) -> Option<f32> {
        self.driving_surface.as_ref().map(|surface| surface.sample(position).0)
    }

    pub(super) fn grid_clear_for_reset(&self, key: ParticipantKey, now_ms: u64) -> bool {
        let Some(grid) = self.grid_position(key) else { return true };
        let floor = self.road_height_at(grid).unwrap_or(grid[1]);
        let radius = self.rules.contact_radius_m;
        !self.drivers.iter().any(|(&other, d)| {
            if other == key || d.state.health == 0 || !d.state.connected { return false; }
            // A missing client cannot hold a respawn hostage with one old pose. A driven
            // rival's last position, on the other hand, belongs to this simulation.
            if d.state.human && !d.pose_at_ms.is_some_and(|t| now_ms.saturating_sub(t) <= self.rules.max_pose_age_ms) {
                return false;
            }
            d.pose.as_ref().and_then(pose_position).is_some_and(|[x, y, z]| {
                (x - grid[0]).hypot(z - grid[2]) < radius
                    && y >= floor.min(grid[1]) - radius && y <= floor.max(grid[1]) + radius
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: ParticipantKey = ParticipantKey(903);
    const GUEST: ParticipantKey = ParticipantKey(41);

    fn car(slot: u8) -> DerbyVehicleTemplate {
        let x = f32::from(slot) * 20.0;
        DerbyVehicleTemplate {
            name: vec![slot], definition: vec![slot], unknown_flag: false, unknown_value_bits: 0,
            start_transform_bits: [0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0,
                1.0, 0.0, 0.0, 0.0, x, 3.0, 10.0, 1.0].map(f32::to_bits),
        }
    }

    fn room(seats: usize, seed: u64) -> DerbyService {
        let mut s = DerbyService::new(3, 39, HOST, car(0), DerbyRules::default(), vec![]).unwrap();
        s.add_human(GUEST, car(0)).unwrap();
        s.set_field(seats, None);
        s.set_npc_vehicles((1..5).map(car).collect()).unwrap();
        let grid = s.authored_grid(car(0).start_transform_bits).unwrap();
        s.deal_grid(grid, &mut Rng::seeded(seed));
        assert!(s.go());
        s
    }

    fn register(s: &mut DerbyService, key: ParticipantKey) -> Vec<VehicleCreate> {
        let packet = encode_inner(&DerbyMessage::RegisterPlayer { key, unknown_key: 0 }).unwrap();
        s.handle_client(key, &packet, 500).unwrap().iter().filter_map(|action| {
            match decode_inner(&action.packet).ok()? {
                DerbyMessage::CreateVehicle(v) => Some(v), _ => None,
            }
        }).collect()
    }

    #[test]
    fn humans_and_fill_car_each_draw_from_the_entire_authored_grid() {
        let authored: BTreeSet<_> = (0..5).map(|i| car(i).start_transform_bits).collect();
        let mut drawn = BTreeMap::<ParticipantKey, BTreeSet<_>>::new();
        for seed in 0..128 {
            let mut s = room(3, seed);
            let arrivals = [HOST, GUEST].map(|key| (key, s.driver_position(key).unwrap()));
            assert!(register(&mut s, GUEST).is_empty());
            let cars = register(&mut s, HOST);
            let mut unused = authored.clone();
            assert_eq!(cars.len(), 3);
            for car in cars {
                let slot = car.start_transform_bits;
                assert!(unused.remove(&slot), "foreign or reused slot at seed {seed}");
                let at = [12, 13, 14].map(|i| f32::from_bits(slot[i]));
                assert_eq!(s.driver_position(car.key), Some(at));
                if let Some((_, arrival)) = arrivals.iter().find(|(key, _)| *key == car.key) {
                    assert_eq!(*arrival, at, "zoning and registration must use the same deal");
                } else {
                    assert_eq!(car.definition, [1], "placement must not shuffle the AI roster");
                }
                drawn.entry(car.key).or_default().insert(slot);
            }
        }
        assert_eq!(drawn.len(), 3);
        for slots in drawn.values() {
            assert_eq!(slots, &authored, "even a short field draws from every marker");
        }
    }

    #[test]
    fn losing_a_seat_before_registration_reuses_its_slot_without_moving_the_guest() {
        let mut s = room(5, 8);
        let guest = *s.grid_transform(GUEST).unwrap();
        let released = *s.grid_transform(HOST).unwrap();
        s.drop_human(HOST, 100).unwrap();
        let cars = register(&mut s, GUEST);
        let distinct: BTreeSet<_> = cars.iter().map(|c| c.start_transform_bits).collect();
        assert_eq!(distinct.len(), 5);
        assert_eq!(cars.iter().find(|c| c.key == GUEST).unwrap().start_transform_bits, guest);
        assert!(cars.iter().any(|c| c.key != GUEST && c.start_transform_bits == released));
    }

    #[test]
    fn an_authored_grid_must_fit_the_field_without_stacking_chassis() {
        let mut s = room(3, 2);
        s.set_npc_vehicles(vec![car(1)]).unwrap();
        assert!(s.authored_grid(car(0).start_transform_bits).is_err(), "field larger than grid");
        let mut overlap = car(1);
        overlap.start_transform_bits[13] = 20.0f32.to_bits();
        s.set_npc_vehicles(vec![car(1), overlap]).unwrap();
        assert!(s.authored_grid(car(0).start_transform_bits).is_err(), "one drop column, not two");
    }
}
