use super::*;

impl Server {
    pub fn test_queues_idle(&self) -> bool {
        self.sessions.values().all(|s| s.sender.is_idle())
    }
    pub fn test_field_health(&self, guid: u64) -> Option<u32> {
        self.test_field_health_in(0, guid)
    }
    pub fn test_field_health_in(&self, instance: i32, guid: u64) -> Option<u32> {
        self.membership.field(instance)?.health(guid)
    }
    pub fn test_field_instances(&self) -> Vec<i32> {
        self.membership.field_instances()
    }
    pub fn test_known_npcs(&self, guid: u64) -> BTreeSet<u64> {
        let id = self.world.active_sessions[&guid];
        self.sessions[&self.world.session_keys[&id]]
            .known_npcs
            .clone()
    }
    pub fn test_pickup_count(&self, guid: u64) -> Option<usize> {
        let id = self.world.active_sessions.get(&guid)?;
        Some(
            self.sessions
                .get(self.world.session_keys.get(id)?)?
                .gateway
                .gameplay()?
                .pickup_count(),
        )
    }
    pub fn test_field_clock(&self, guid: u64) -> (u64, Option<u64>) {
        self.test_field_clock_in(0, guid)
    }
    pub fn test_field_clock_in(&self, instance: i32, guid: u64) -> (u64, Option<u64>) {
        (
            self.start.elapsed().as_millis() as u64,
            self.membership
                .field(instance)
                .and_then(|f| f.respawn_at(guid)),
        )
    }
    pub fn test_pc_interest_limit(&mut self, limit: usize) {
        assert!(self.sessions.is_empty());
        self.world.players = PlayerRegistry::new(InterestPolicy::new(100.0, limit).unwrap());
    }
    /// Test setup only: use the existing authorized teleport/commit path.
    pub fn test_observer_position(&mut self, guid: u64, position: [f32; 3]) {
        assert!(position.iter().all(|v| v.is_finite()));
        let id = self.world.active_sessions[&guid];
        let key = self.world.session_keys[&id];
        let mut session = self.sessions.remove(&key).unwrap();
        let mut staged = session.gateway.clone();
        let role = staged.role();
        let path = self.options.account_store.as_ref().unwrap();
        let mut accounts = AccountStore::load(path).unwrap();
        accounts
            .set_account_role_offline(
                session.account_guid,
                osfr_tools::account_store::AccountRole::Builder,
            )
            .unwrap();
        accounts.save(path).unwrap();
        staged.set_dev_tools(true);
        staged.set_role(osfr_tools::account_store::AccountRole::Builder);
        let request = osfr_tools::chat::local_request(&format!(
            "realm goto {} {} {}",
            position[0], position[1], position[2]
        ));
        let now = self.start.elapsed().as_millis() as u64;
        let result = staged.handle_at(&wrap_application(&request), now);
        accounts
            .set_account_role_offline(session.account_guid, role)
            .unwrap();
        accounts.save(path).unwrap();
        let outcome = result.unwrap();
        staged.set_role(role);
        staged.set_dev_tools(self.options.dev_tools);
        let previous = session.gateway.state().clone();
        assert!(
            session
                .commit_outcome(
                    staged,
                    previous,
                    outcome,
                    &mut self.world,
                    &mut self.membership,
                    &mut self.sessions,
                    now
                )
                .unwrap()
        );
        assert_eq!(session.gateway.state().position, position);
        self.sessions.insert(key, session);
    }
    // (R) Socket-test setup is host-only and absent from the shipped binary.
    pub fn test_child(&mut self) -> i32 {
        self.membership
            .register_runtime_zone(osfr_tools::content::Zone {
                id: 9600,
                name: 9600.to_string(),
                geometry_id: Some(9600),
                zone_type: Some(2),
                tutorial: Some(false),
                sky: Some(String::new()),
                source: Vec::new(),
            })
            .unwrap();
        self.membership
            .create_child_instance(
                0,
                9600,
                osfr_tools::world::InstanceKind::Encounter { encounter_id: 0 },
                self.start.elapsed().as_millis() as u64,
            )
            .unwrap()
    }

    pub fn test_location(&self, guid: u64) -> Option<(CharacterState, i32, bool, BTreeSet<u64>)> {
        let session_id = self.world.active_sessions.get(&guid)?;
        let key = self.world.session_keys.get(session_id)?;
        let session = self.sessions.get(key)?;
        let location = self.membership.player_location(guid)?;
        Some((
            session.gateway.state().clone(),
            location.instance_id,
            location.ready,
            self.membership
                .instance(location.instance_id)?
                .members
                .clone(),
        ))
    }

    pub fn test_transfer(&mut self, guid: u64, target: i32, fail_save: bool) -> Result<(), String> {
        let zone = self
            .membership
            .instance(target)
            .ok_or("unknown instance")?
            .zone_id;
        let id = self.world.active_sessions.get(&guid).ok_or("not joined")?;
        let key = *self.world.session_keys.get(id).ok_or("missing session")?;
        let mut session = self.sessions.remove(&key).ok_or("missing session")?;
        let original_path = session.state_path.clone();
        if fail_save {
            session.state_path = original_path.parent().unwrap().to_owned();
        }
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let mut staged = session.gateway.clone();
            let outcome = staged.stage_instance_transfer(
                ZoneInstance::from_world(zone, target)?,
                osfr_tools::encounter::ZoneTransition {
                    zone_id: zone,
                    name: zone.to_string(),
                    sky: String::new(),
                    geometry_id: zone as i32,
                    position: [1.0, 0.0, 0.0],
                    rotation: [0.0, 0.0, 1.0],
                    tutorial: false,
                },
                self.start.elapsed().as_millis() as u64,
            )?;
            let previous = session.gateway.state().clone();
            session
                .commit_outcome(
                    staged,
                    previous,
                    outcome,
                    &mut self.world,
                    &mut self.membership,
                    &mut self.sessions,
                    self.start.elapsed().as_millis() as u64,
                )
                .and_then(|committed| {
                    if committed {
                        Ok(())
                    } else {
                        Err("transfer refused before commit".into())
                    }
                })
        })();
        session.state_path = original_path;
        self.sessions.insert(key, session);
        result.map_err(|error| error.to_string())
    }
}
