//! One audited admission to the home the selected player is actually hosting.
//! The panel cannot supply a lot id, visitor identity or destination coordinates.
use super::*;
use osfr_tools::world::InstanceKind;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Visit {
    account: u64,
    reason: String,
}

impl Visit {
    fn validate(&self, address: IpAddr, role: AccountRole) -> Result<(), Reply> {
        if !address.is_loopback() || role != AccountRole::Admin {
            return Err(error(403, "Private visits require a local admin panel."));
        }
        let reason = self.reason.trim();
        if self.account == 0 || reason.is_empty() || reason.chars().count() > 240
            || self.reason.chars().any(char::is_control)
        {
            return Err(error(400, "Select a player and enter a single-line reason (1–240 characters)."));
        }
        Ok(())
    }
}

pub(super) fn handle(shared: &Shared, caller: &Caller, request: &Request, id: &str) -> Answer {
    caller.need("move")?;
    let owner = character_id(id)?;
    let body: Visit = parse(request)?;
    body.validate(shared.address.ip(), caller.role)?;
    let staff = caller.staff();
    let queued = Instant::now();
    let lifetime = caller.expires_in.min(WORLD_WAIT);
    world(shared, move |server| {
        if queued.elapsed() >= lifetime {
            return Err(error(409, "Visit expired; refresh Players."));
        }
        visit(server, staff, owner, body)
    })?
}

/// A selected session alone can still be loading, kicked, or waiting for recovery.
fn ready(server: &Server, key: SessionKey, account: u64) -> Option<&Session> {
    let session = server.sessions.get(&key)?;
    let guid = session.character_guid;
    let world = &server.world;
    let player = world.players.get(session.id)?;
    let here = server.membership.player_location(guid)?;
    (session.selected_character && !session.kicked && session.account_guid == account
        && session.gateway.is_world_loaded() && session.gateway.state().guid == guid
        && world.active_sessions.get(&guid) == Some(&session.id)
        && world.joined.contains(&session.id) && !world.trade_recovery.contains_key(&guid)
        && player.character_guid == guid && player.account_guid == account
        && player.zone.zone_id == session.gateway.state().zone_id
        && here.ready && player.zone.world_instance_id().ok() == Some(here.instance_id))
        .then_some(session)
}

fn visit(server: &mut Server, staff: Staff, owner: u64, body: Visit) -> Answer {
    let path = server.options.account_store.as_deref().ok_or_else(|| error(503, "No account store."))?;
    let store = AccountStore::load(path).map_err(|_| error(503, "Account store unavailable."))?;
    if store.account_role(staff.account_id) != Some(AccountRole::Admin)
        || store.sanctions(staff.account_id).banned(unix_now())
    {
        return Err(error(403, "Staff access changed."));
    }
    let target = target(&store, owner).ok_or_else(|| error(404, "Unknown character."))?;
    if target.account_id != Some(body.account) || body.account == staff.account_id
        || store.sanctions(body.account).banned(unix_now())
    {
        return Err(error(409, "Select another account's character and refresh Players."));
    }
    let sign_in = || error(409, "Sign into the game locally on your admin account first.");
    let key = owning_session(&server.sessions, staff.account_id, 0).ok_or_else(sign_in)?;
    let actor = ready(server, key, staff.account_id).ok_or_else(sign_in)?;
    let visitor = actor.character_guid;
    if !actor.peer.ip().is_loopback()
        || store.character(visitor).map(|row| row.owner_account_id) != Some(staff.account_id)
    {
        return Err(error(403, "The local character must belong to the signed-in admin."));
    }
    let world = &server.world;
    if actor.gateway.state().zone_id != 0 || actor.gateway.visiting_house().is_some()
        || world.players.is_hidden(visitor) || world.gm.watching.contains_key(&visitor)
        || world.gm.held(visitor)
    {
        return Err(error(409, "Return to the open world, visible and free to move, before visiting."));
    }
    let unavailable = || error(409, "The player must be online and inside their own home.");
    let host = world.active_sessions.get(&owner).and_then(|id| world.session_keys.get(id))
        .and_then(|key| ready(server, *key, body.account))
        .filter(|s| s.character_guid == owner).ok_or_else(unavailable)?;
    let house = host.gateway.visiting_house().ok_or_else(unavailable)?;
    let room = server.membership.player_location(owner)
        .and_then(|here| server.membership.instance(here.instance_id)).ok_or_else(unavailable)?;
    if room.kind != (InstanceKind::House { house_guid: house }) {
        return Err(unavailable());
    }
    let source = host.gateway.gameplay().ok_or_else(unavailable)?;
    let lot = source.own_house_lot(house).filter(|lot| lot.owner_guid == owner).ok_or_else(unavailable)?;
    let models = source.own_visit_models(house);
    let audit_dir = audit::dir_for(path);
    let row = audit::Row {
        time: unix_now(), staff, action: "visit".into(), target,
        before: json!({"visitor": visitor, "zone": actor.gateway.state().zone_id}),
        after: json!({"visitor": visitor, "house": house, "access": "read-only admission"}),
        reason: Some(body.reason.trim().to_owned()), via: "panel".into(),
    };
    let now = u64::try_from(server.start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut actor = server.sessions.remove(&key).ok_or_else(sign_in)?;
    let result = gm_powers_routing::commit(
        &mut actor, &mut server.sessions, &mut server.world, &mut server.membership, now,
        |gateway| {
            let game = gateway.gameplay_mut().ok_or_else(|| invalid_io("Housing unavailable."))?;
            if !game.admit_foreign_lot(lot, visitor) {
                return Err(invalid_io("Cannot admit this visitor."));
            }
            game.project_visit(house, models);
            // Normal 127/19 entry captures the return pose and stages scene-ready packets.
            let mut enter = [0u8; 17];
            enter[..4].copy_from_slice(&[127, 0, 19, 0]);
            enter[4..12].copy_from_slice(&house.to_le_bytes());
            let outcome = gateway.handle_at(&wrap_application(&enter), now)
                .map_err(|_| invalid_io("The house could not be loaded."))?;
            if gateway.role() != AccountRole::Admin || !outcome.began_zoning
                || gateway.visiting_house() != Some(house)
            {
                return Err(invalid_io("Visit refused. Finish any active activity first."));
            }
            house_visits::settle(gateway);
            // Audit the admission before releasing any private scene data, even if the
            // HTTP client disconnects or sending the zone change subsequently fails.
            audit::record(&audit_dir, &row).map_err(|_| invalid_io("History unavailable; visit refused."))?;
            Ok(outcome)
        },
    );
    if actor.gateway.visiting_house() == Some(house) {
        actor.pending_housing = Default::default();
        actor.pending_housing.inspection = Some((owner, house));
    }
    server.sessions.insert(key, actor);
    result.map_err(|message| error(409, &message))?;
    Ok(json_reply(200, json!({"message": "Joining as a read-only visitor. Use Leave House to return."})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::super::moderation::tests::{ADA, MO, PIP, Files, Rig, account, guid};
    use super::super::super::tests::test_support::{self, Scratch};

    #[test]
    fn admin_visit_requires_local_authority_and_an_auditable_request() {
        let local = IpAddr::from([127, 0, 0, 1]);
        let mut body = Visit { account: account(PIP), reason: "Report".into() };
        assert!(body.validate(local, AccountRole::Admin).is_ok());
        assert_eq!(body.validate(local, AccountRole::Moderator).unwrap_err().status, 403);
        assert_eq!(body.validate(IpAddr::from([0; 4]), AccountRole::Admin).unwrap_err().status, 403);
        for reason in ["   ".to_owned(), "one\ntwo".into(), "x".repeat(241)] {
            body.reason = reason;
            assert_eq!(body.validate(local, AccountRole::Admin).unwrap_err().status, 400);
        }
        assert!(serde_json::from_value::<Visit>(json!({
            "account": account(PIP), "reason": "Report", "house": 42
        })).is_err());
    }

    fn request(rig: &mut Rig, actor: usize, target_account: u64, reason: &str) -> u16 {
        let staff = Staff { account_id: account(actor), name: "Staff".into() };
        let body = Visit { account: target_account, reason: reason.into() };
        visit(&mut rig.server, staff, guid(PIP), body).unwrap_or_else(|reply| reply).status
    }

    #[test]
    fn admin_visit_is_private_read_only_and_expires_on_leave() {
        if !test_support::bin_test_target("admin_visit") {
            return;
        }
        let files = Files::new("admin-visit");
        let options = test_support::options(files.dir().join("state.json"));
        if !test_support::fixtures_present(&options) {
            return;
        }
        let scratch = Scratch::new("admin-visit-content");
        let content = test_support::repo_and_runtime_content(&scratch, options.content.as_deref().unwrap());
        let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
        for file in ["item-table.json", "item-table-supplement.json"] {
            fs::copy(release.join(file), content.join(file)).unwrap();
        }
        let mut rig = Rig::new(&files);
        rig.server.options.content = Some(content);
        let host = rig.join(PIP).unwrap();
        let guest = rig.join(ADA).unwrap();
        let account_id = account(PIP);
        assert_eq!(request(&mut rig, MO, account_id, "Report"), 403);
        assert_eq!(request(&mut rig, ADA, account(MO), "Report"), 409);
        assert_eq!(request(&mut rig, ADA, account_id, "Report"), 409);

        let loaded = |rig: &mut Rig, key| {
            rig.say(key, &[13, 0]);
            rig.say(key, &[10, 0]);
            assert!(rig.server.sessions[&key].gateway.is_world_loaded());
        };
        rig.say(host, &[127, 0, 23, 0]);
        let house = rig.server.sessions[&host].gateway.gameplay().unwrap().own_house_lots()
            .into_iter().find(|lot| lot.property_id == 25).unwrap().lot_guid;
        let mut enter = vec![127, 0, 19, 0];
        enter.extend(house.to_le_bytes());
        enter.extend([0; 5]);
        rig.say(host, &enter);
        loaded(&mut rig, host);
        rig.say(host, &[127, 0, 11, 0]);
        let owned = |rig: &Rig, key| rig.server.sessions[&key].gateway.snapshot().gameplay.unwrap().housing;
        let original = owned(&rig, host);
        assert!(original.as_ref().unwrap().lots.iter().any(|lot| lot.lot_guid == house && lot.locked));
        let guest_lots = owned(&rig, guest);
        let origin = rig.server.sessions[&guest].gateway.state().clone();
        rig.say(guest, &enter);
        assert_eq!(rig.server.sessions[&guest].gateway.visiting_house(), None);
        rig.server.world.gm.frozen.insert(guid(ADA));
        assert_eq!(request(&mut rig, ADA, account_id, "Report"), 409);
        rig.server.world.gm.frozen.remove(&guid(ADA));

        let audit = audit::dir_for(&files.store());
        fs::write(&audit, b"not a directory").unwrap();
        assert_ne!(request(&mut rig, ADA, account_id, "Report"), 200);
        assert_eq!(rig.server.sessions[&guest].gateway.visiting_house(), None);
        fs::remove_file(&audit).unwrap();
        assert_eq!(request(&mut rig, ADA, account_id, " Report "), 200);
        rig.drain(guest);
        loaded(&mut rig, guest);
        let zone = |rig: &Rig, key| rig.server.world.players.get(rig.server.sessions[&key].id).unwrap().zone;
        assert_eq!(zone(&rig, host), zone(&rig, guest));
        assert_eq!(rig.server.sessions[&guest].gateway.visiting_house(), Some(house));
        rig.say(guest, &[127, 0, 6, 0, 1]);
        rig.say(guest, &[127, 0, 4, 0]);
        rig.say(guest, &[127, 0, 11, 0]);
        let game = rig.server.sessions[&guest].gateway.gameplay().unwrap();
        assert!(!game.visit_catalog().unwrap().editing());
        assert!(game.own_house_lot(house).is_none());
        assert_eq!(owned(&rig, guest), guest_lots);
        assert_eq!(owned(&rig, host), original);

        rig.say(guest, &[127, 0, 10, 0]);
        loaded(&mut rig, guest);
        assert_eq!(rig.server.sessions[&guest].gateway.state().position, origin.position);
        assert_ne!(zone(&rig, guest), zone(&rig, host));
        rig.say(guest, &enter);
        assert_eq!(rig.server.sessions[&guest].gateway.visiting_house(), None);
        let mut rows = Vec::new();
        audit::scan(&audit, |row| { rows.push(row); true }).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].target.character_id, Some(guid(PIP)));
        assert_eq!(rows[0].staff.account_id, account(ADA));
        assert_eq!(rows[0].after["house"], house);
        assert_eq!(rows[0].reason.as_deref(), Some("Report"));
    }
}
