//! Each 34/10 carries the full start matrix; native 34/18 returns the same car to that
//! matrix (009f39b0, 00c56c60, 00c5fd21). Only the assignment is reconstructed: deal the
//! arena's authored slots once, before any seat zones. Never shuffle bodies, drivers or keys.
use super::*;
use crate::power_ups::Rng;

fn column(slot: &[u32; 16]) -> [u32; 2] { [slot[12], slot[14]] }

fn gap2(a: [u32; 2], b: [u32; 2]) -> f32 {
    let [ax, az] = a.map(f32::from_bits);
    let [bx, bz] = b.map(f32::from_bits);
    (ax - bx).powi(2) + (az - bz).powi(2)
}

impl DrivingSurface {
    /// Markers supply the column and bearing. The surveyed surface already includes the
    /// settled chassis clearance; neither a terrain offset nor the marker's lift belongs here.
    pub(crate) fn support_start(&self, slot: &mut [u32; 16]) -> Result<(), DerbyError> {
        let [x, z] = column(slot).map(f32::from_bits);
        let rows = self.chassis_y.len() / self.columns;
        if ![x, z].into_iter().zip(self.origin_xz).zip([self.columns, rows])
            .all(|((v, origin), count)| (0.0..=(count - 1) as f32).contains(&((v - origin) / self.cell_m))) {
            return Err(DerbyError::InvalidField("derby start outside surveyed road"));
        }
        let [fx, fz] = [slot[8], slot[10]].map(f32::from_bits);
        let length = fx.hypot(fz);
        if !length.is_finite() || length < f32::EPSILON {
            return Err(DerbyError::InvalidField("derby start has no horizontal facing"));
        }
        let (fx, fz) = (fx / length, fz / length);
        let (y, [dx, dz]) = self.sample([x, 0.0, z]);
        let normal = [-dx, 1.0, -dz];
        let forward = [fx, fx * dx + fz * dz, fz];
        let unit = |[a, b, c]: [f32; 3]| {
            let length = a.hypot(b).hypot(c);
            [a / length, b / length, c / length]
        };
        let [ux, uy, uz] = unit(normal);
        let [fx, fy, fz] = unit(forward);
        *slot = [uy * fz - uz * fy, uz * fx - ux * fz, ux * fy - uy * fx, 0.0,
            ux, uy, uz, 0.0, fx, fy, fz, 0.0, x, y, z, 1.0].map(f32::to_bits);
        Ok(())
    }
}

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

    pub(crate) fn grid_column(&self, key: ParticipantKey) -> Option<[u32; 2]> {
        self.grid_transform(key).map(column)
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

    pub(crate) fn deal_grid(&mut self, mut grid: Vec<[u32; 16]>, rng: &mut Rng,
        previous: impl Fn(ParticipantKey) -> Option<[u32; 2]>) {
        for i in (1..grid.len()).rev() {
            grid.swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
        }
        // Randomize ties first. Returning drivers prefer the far half of the arena's
        // span from their last column, not just the adjacent marker on the same approach.
        let seats = self.humans.len().min(grid.len());
        // Do not always give the lowest participant key first pick of a short field.
        let first = if seats > 1 { (rng.next_u64() % seats as u64) as usize } else { 0 };
        let order = self.humans.iter().cycle().skip(first).take(seats);
        for (i, &key) in order.clone().enumerate() {
            let last = previous(key).filter(|p| grid.iter().any(|s| column(s) == *p));
            let far = last.map(|p| grid[i..].iter().map(|s| gap2(p, column(s)))
                .fold(0.0, f32::max) * 0.25);
            let rank = |s: &[u32; 16]| {
                let at = column(s);
                (last.zip(far).is_none_or(|(p, threshold)| gap2(p, at) >= threshold),
                 grid[..i].iter().map(|s| gap2(at, column(s))).fold(f32::INFINITY, f32::min).to_bits())
            };
            let pick = (i..grid.len()).max_by_key(|&j| rank(&grid[j])).unwrap_or(i);
            grid.swap(i, pick);
            // In a full human field only the last driver's old spot may be left.
            // Trade assignments if a previous seat can take it without a repeat.
            if last == Some(column(&grid[i])) && let Some(j) = order.clone().take(i)
                .position(|&other| previous(other) != last) {
                grid.swap(i, j);
            }
        }
        grid[..seats].rotate_right(first);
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
        // A short field should have rivals across the arena. Start opposite the seats,
        // then fill the biggest gaps between *rivals*, even if a human occupies that end.
        let fill = self.rules.max_drivers.saturating_sub(self.drivers.len()).min(grid.len());
        if fill == grid.len() { return grid.into_iter(); } // No subset to choose.
        for i in 0..fill {
            let rank = |s: &[u32; 16]| {
                let at = column(s);
                let rivals = grid[..i].iter().map(|s| gap2(at, column(s))).fold(f32::INFINITY, f32::min);
                let seats = self.drivers.values().map(|d| gap2(at, column(&d.vehicle.start_transform_bits)))
                    .fold(f32::INFINITY, f32::min);
                (rivals.to_bits(), seats.to_bits())
            };
            let pick = (i..grid.len()).max_by_key(|&j| rank(&grid[j])).unwrap_or(i);
            grid.swap(i, pick);
        }
        grid.into_iter()
    }

    /// A service assembled directly from fixed templates has no deal. Apply the same
    /// support rule before emitting its creates; absent legacy matrices retain ring placement.
    pub(super) fn support_fixed_starts(&mut self) -> Result<(), DerbyError> {
        let Some(surface) = self.driving_surface.as_deref().filter(|_| self.start_grid.is_empty()) else {
            return Ok(());
        };
        for (&key, d) in &mut self.drivers {
            if d.vehicle.start_transform_bits[15] == 1.0f32.to_bits() {
                surface.support_start(&mut d.vehicle.start_transform_bits)?;
                d.pose = Some(d.vehicle.grid_pose(key, 0));
            }
        }
        for v in &mut self.npc_vehicles {
            if v.start_transform_bits[15] == 1.0f32.to_bits() {
                surface.support_start(&mut v.start_transform_bits)?;
            }
        }
        Ok(())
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

    /// The sampled chassis height, including the car's settled clearance.
    pub fn road_height_at(&self, position: [f32; 3]) -> Option<f32> {
        self.driving_surface.as_ref().map(|surface| surface.sample(position).0)
    }

    fn occupies_grid(&self, [x, y, z]: [f32; 3], grid: [f32; 3]) -> bool {
        let radius = self.rules.contact_radius_m;
        (x - grid[0]).hypot(z - grid[2]) < radius && (y - grid[1]).abs() <= radius
    }

    pub(super) fn pending_reset_at(&self, at: [f32; 3], now_ms: u64) -> Option<[f32; 3]> {
        self.drivers.iter().find_map(|(&key, driver)| {
            if !matches!(driver.recovery, Some(Recovery::ResetAt(t)) if t <= now_ms) { return None; }
            self.grid_position(key).filter(|&grid| self.occupies_grid(at, grid))
        })
    }

    pub(super) fn grid_clear_for_reset(&self, key: ParticipantKey, now_ms: u64) -> bool {
        let Some(grid) = self.grid_position(key) else { return true };
        // ResetVehicle returns to the very same 34/10 chassis frame.
        !self.drivers.iter().any(|(&other, d)| {
            if other == key || d.state.health == 0 || !d.state.connected { return false; }
            // A missing client cannot hold a respawn hostage with one old pose. A driven
            // rival's last position, on the other hand, belongs to this simulation.
            if d.state.human && !d.pose_at_ms.is_some_and(|t| now_ms.saturating_sub(t) <= self.rules.max_pose_age_ms) {
                return false;
            }
            d.pose.as_ref().and_then(pose_position).is_some_and(|at| self.occupies_grid(at, grid))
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
        s.deal_grid(grid, &mut Rng::seeded(seed), |_| None);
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
    fn a_full_human_grid_can_change_every_seat_even_with_the_same_shuffle() {
        let keys = [HOST, GUEST, ParticipantKey(99)];
        let mut prior = BTreeMap::new();
        for _ in 0..8 {
            let mut s = DerbyService::new(3, 39, HOST, car(0), DerbyRules::default(), vec![]).unwrap();
            s.set_field(keys.len(), None);
            for key in [GUEST, keys[2]] { s.add_human(key, car(0)).unwrap(); }
            s.set_npc_vehicles(vec![car(1), car(2)]).unwrap();
            let grid = s.authored_grid(car(0).start_transform_bits).unwrap();
            s.deal_grid(grid, &mut Rng::seeded(7), |key| prior.get(&key).copied());
            for key in keys {
                let at = s.grid_column(key).unwrap();
                assert_ne!(prior.insert(key, at), Some(at));
            }
            assert_eq!(prior.values().collect::<BTreeSet<_>>().len(), keys.len());
        }
    }

    #[test]
    fn banked_creates_and_native_resets_share_the_supported_chassis_frame() {
        let mut s = DerbyService::new(3, 39, HOST, car(0), DerbyRules::default(), vec![]).unwrap();
        s.set_field(2, None);
        s.set_npc_vehicles(vec![car(1)]).unwrap();
        s.set_driving_surface(Arc::new(DrivingSurface { banks: vec![], origin_xz: [0.0; 2], cell_m: 40.0,
            columns: 2, chassis_y: vec![1.0, 5.0, 9.0, 13.0], barriers: vec![] })).unwrap();
        s.go();
        let cars = register(&mut s, HOST);
        assert_eq!(cars.len(), 2);
        assert!(s.drivers[&HOST].pose_at_ms.is_none(), "creation cannot authenticate a pose");
        for c in &cars {
            let m = c.start_transform_bits.map(f32::from_bits);
            let floor = 1.0 + 0.1 * m[12] + 0.2 * m[14];
            assert!((m[13] - floor).abs() < 1e-5);
            assert!(m[8] > 0.0 && m[10].abs() < 1e-6, "keep the authored +X bearing");
            for i in [0, 8] {
                assert!((m[i + 1] - 0.1 * m[i] - 0.2 * m[i + 2]).abs() < 1e-5);
                assert!((m[i].hypot(m[i + 1]).hypot(m[i + 2]) - 1.0).abs() < 1e-5);
            }
            assert!(m[5] > 0.0 && (m[4] / m[5] + 0.1).abs() < 1e-5 && (m[6] / m[5] + 0.2).abs() < 1e-5);
            let d = s.drivers.get_mut(&c.key).unwrap();
            d.state.health = 0;
            d.recovery = Some(Recovery::ResetAt(3_000));
            d.pose = Some(car(4).grid_pose(c.key, 2_000)); // wreck away from home
        }
        s.phase = DerbyPhase::Running;
        let cues = s.tick(3_000).unwrap();
        let release = s.tick(3_000 + RESET_ANIMATION_MS).unwrap();
        for c in cars {
            assert!(cues.iter().any(|a| matches!(decode_inner(&a.packet), Ok(DerbyMessage::ResetVehicle(k)) if k == c.key)));
            assert_eq!(s.driver_position(c.key), Some([12, 13, 14].map(|i| f32::from_bits(c.start_transform_bits[i]))));
            let remote = release.iter().find_map(|a| match decode_inner(&a.packet).ok()? {
                DerbyMessage::VehiclePose(p) if p.key == c.key => Some(p.transform_bits), _ => None,
            });
            assert_eq!(remote, (c.key != HOST).then_some(c.start_transform_bits));
        }
        assert!(s.drivers[&HOST].pose_at_ms.is_none(), "wait for the real local car");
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
