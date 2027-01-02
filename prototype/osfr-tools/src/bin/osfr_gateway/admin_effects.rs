//! One temporary staff effect per selected game session. No character document changes.
use super::*;
use osfr_tools::consumable_effects::{StaffEffect, encode_update_scale};

pub(in super::super) type Effects = BTreeMap<SessionId, Live>;

#[derive(Clone, Copy, Debug)]
pub(in super::super) struct Live {
    op: StaffEffect,
    until_ms: u64,
    head_suspended: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    account: u64,
    #[serde(deserialize_with = "string_op")]
    op: StaffEffect,
    seconds: u32,
    reason: String,
}

// Serde enums also accept {"fast": null}; the wire contract only accepts a string.
fn string_op<'de, D: serde::Deserializer<'de>>(input: D) -> Result<StaffEffect, D::Error> {
    let op = String::deserialize(input)?;
    StaffEffect::deserialize(serde::de::value::StringDeserializer::new(op))
}

impl Body {
    fn validate(&self) -> Result<(), Reply> {
        let duration_ok = match self.op {
            StaffEffect::Reset => self.seconds == 0,
            _ => (5..=300).contains(&self.seconds),
        };
        if !duration_ok {
            return Err(error(400, "choose 5 to 300 seconds, or 0 for reset"));
        }
        if self.account == 0 {
            return Err(error(400, "select a player account"));
        }
        let text = self.reason.trim();
        if text.is_empty() || text.chars().count() > 160 || self.reason.chars().any(char::is_control) {
            return Err(error(400, "enter a printable reason of 1 to 160 characters"));
        }
        Ok(())
    }
}

pub(super) fn handle(shared: &Shared, caller: &Caller, request: &Request, id: &str) -> Answer {
    caller.need("powers")?;
    let guid = character_id(id)?;
    let body: Body = parse(request)?;
    body.validate()?;
    let staff = caller.staff();
    let audit_dir = shared.audit.clone();
    world(shared, move |server| apply(server, guid, staff, body, &audit_dir))?
}

fn authorize(store: &AccountStore, actor: u64, guid: u64, account: u64) -> Result<audit::Target, Reply> {
    if store.account_role(actor) != Some(AccountRole::Admin) || store.sanctions(actor).banned(unix_now()) {
        return Err(error(403, "only an active administrator can change effects"));
    }
    let recipient = target(store, guid).ok_or_else(|| error(404, "no such character"))?;
    if recipient.account_id != Some(account) {
        return Err(error(409, "the player account changed; refresh Players"));
    }
    if actor != account {
        rules::check_target(store, AccountRole::Admin, actor, account).map_err(refusal)?;
    }
    Ok(recipient)
}

fn apply(server: &mut Server, guid: u64, staff: Staff, body: Body, audit_dir: &Path) -> Answer {
    // Recheck on the single writer: a queued action must not survive staff demotion.
    let path = server.options.account_store.as_deref().ok_or_else(|| error(503, "no account store"))?;
    let store = AccountStore::load(path).map_err(|_| error(503, "account store unavailable"))?;
    let target = authorize(&store, staff.account_id, guid, body.account)?;
    let world = &mut server.world;
    let offline = || error(409, "the selected character must be online and loaded");
    let id = *world.active_sessions.get(&guid).ok_or_else(offline)?;
    let key = *world.session_keys.get(&id).ok_or_else(offline)?;
    let session = server.sessions.get(&key)
        .filter(|s| s.id == id && world.joined.contains(&id) && s.plays(guid, false)
            && s.account_guid == body.account && !s.kicked && s.gateway.is_world_loaded()
            && s.gateway.state().guid == guid)
        .ok_or_else(offline)?;
    let ready = world.players.get(id).is_some_and(|p| {
        p.character_guid == guid && p.account_guid == body.account
            && server.membership.player_location(guid).is_some_and(|location| {
                location.ready && Some(location.instance_id) == p.zone.world_instance_id().ok()
            })
    });
    if !ready {
        return Err(error(409, "wait for the character to finish zoning"));
    }
    let game = session.gateway.gameplay().ok_or_else(|| error(409, "gameplay is not loaded"))?;
    let op = body.op;
    if op.speed_factor() != 1.0 && !game.staff_speed_available() {
        return Err(error(409, "speed effects require a player on foot and a loaded ride catalogue"));
    }
    if is_head(op) && session.gateway.visiting_house().is_some() {
        return Err(error(409, "head size is controlled by the house; try outside"));
    }
    let old = world.staff_effects.get(&id).copied();
    if old.is_none() && op == StaffEffect::Reset {
        return Err(error(409, "this character has no active staff effect"));
    }
    let now_ms = server.start.elapsed().as_millis() as u64;
    let before = old.map(|live| json!({
        "op": live.op, "remaining_ms": live.until_ms.saturating_sub(now_ms),
    }));
    // The remaining transition is transient and infallible; refuse it if History is unavailable.
    audit::record(audit_dir, &audit::Row {
        time: unix_now(), staff, action: "effects".into(), target,
        before: before.unwrap_or(Value::Null),
        after: json!({"op": op, "seconds": body.seconds}),
        reason: Some(body.reason.trim().to_owned()), via: "panel".into(),
    }).map_err(|_| error(503, "History unavailable; effect not applied"))?;

    change(&mut server.sessions, &mut world.players, key, old, op);
    let message = if op == StaffEffect::Reset {
        world.staff_effects.remove(&id);
        "Staff effect cleared.".to_owned()
    } else {
        world.staff_effects.insert(id, Live {
            op, until_ms: now_ms.saturating_add(u64::from(body.seconds) * 1000), head_suspended: false,
        });
        let label = match op {
            StaffEffect::BigHead => "Big heads (player’s view only)",
            StaffEffect::SmallHead => "Small heads (player’s view only)",
            StaffEffect::Slow => "Slow run",
            StaffEffect::Fast => "Fast run",
            StaffEffect::Tiny => "Tiny",
            StaffEffect::Giant => "Giant",
            StaffEffect::Reset => unreachable!(),
        };
        format!("{label} applied for {} seconds.", body.seconds)
    };
    Ok(json_reply(200, json!({"message": message})))
}

fn is_head(op: StaffEffect) -> bool {
    matches!(op, StaffEffect::BigHead | StaffEffect::SmallHead)
}

// Housing 127/50 (gameplay/housing/reactions.rs): CuteMode takes tenths, not a GUID.
// Sending it to an observer would change every head in the observer's own view.
fn head(session: &mut Session, op: StaffEffect) {
    let tenths = match op {
        StaffEffect::BigHead => 32,
        StaffEffect::SmallHead => 4,
        _ => 10,
    };
    send(session, &wrap_application(&[127, 0, 50, 0, tenths, 0, 0, 0]));
}

fn send(session: &mut Session, packet: &[u8]) {
    if let Err(failure) = session.queue_shared_message(packet) {
        Server::refuse_field_delivery(session, failure);
    }
}

fn change(sessions: &mut SessionMap, players: &mut PlayerRegistry, key: SessionKey, old: Option<Live>, op: StaffEffect) {
    let Some(owner) = sessions.get_mut(&key) else { return };
    let (id, guid) = (owner.id, owner.character_guid);
    if (is_head(op) || old.is_some_and(|live| is_head(live.op)))
        && owner.gateway.visiting_house().is_none()
    {
        head(owner, op);
    }
    let Some(game) = owner.gateway.gameplay_mut() else { return };
    let speed = game.set_staff_effect(guid, op);
    let scale = if op.scale().is_some() || old.is_some_and(|live| live.op.scale().is_some()) {
        // Reveal the current food scale, not a potentially expired pre-effect snapshot.
        let visual = game.consumable_effects().visual();
        let packet = encode_update_scale(guid, visual.scale);
        players.set_consumable_visual(id, visual);
        Some(packet)
    } else {
        None
    };
    for inner in speed.into_iter().chain(scale) {
        let packet = wrap_application(&inner);
        for viewer in sessions.values_mut() {
            if viewer.id == id || players.knows_character(viewer.id, guid) {
                send(viewer, &packet);
            }
        }
    }
}

pub(in super::super) fn tick(server: &mut Server, now_ms: u64) {
    let world = &mut server.world;
    world.staff_effects.retain(|id, live| {
        let Some(&key) = world.session_keys.get(id) else { return false };
        if now_ms >= live.until_ms {
            change(&mut server.sessions, &mut world.players, key, Some(*live), StaffEffect::Reset);
            return false;
        }
        if is_head(live.op) {
            let Some(session) = server.sessions.get_mut(&key) else { return false };
            // A house supplies its own head size. Resume after leaving or reloading the zone.
            let suspend = !session.gateway.is_world_loaded() || session.gateway.visiting_house().is_some();
            if live.head_suspended && !suspend {
                head(session, live.op);
            }
            live.head_suspended = suspend;
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::super::moderation::tests::{ADA, Files, MO, PIP, Rig, account, guid};
    use super::super::super::tests::test_support;

    fn request(op: StaffEffect, seconds: u32) -> Body {
        Body { account: account(PIP), op, seconds, reason: "  spring festival  ".into() }
    }

    #[test]
    fn admin_effects_enforce_duration_and_reason_bounds() {
        for op in [json!({"fast": null}), json!("teleport")] {
            let data = json!({"account": 1, "op": op, "seconds": 30, "reason": "test"});
            assert!(serde_json::from_value::<Body>(data).is_err());
        }
        for seconds in [0, 4, 301, u32::MAX] {
            assert!(request(StaffEffect::Giant, seconds).validate().is_err());
        }
        assert!(request(StaffEffect::Reset, 5).validate().is_err());
        assert!(request(StaffEffect::Reset, 0).validate().is_ok());
        assert!(request(StaffEffect::BigHead, 5).validate().is_ok());
        let mut body = request(StaffEffect::Slow, 300);
        body.reason = "é".repeat(160);
        assert!(body.validate().is_ok());
        body.reason.push('x');
        assert!(body.validate().is_err());
        for reason in ["  ", "a\nb", "a\0b"] {
            body.reason = reason.to_owned();
            assert!(body.validate().is_err());
        }
    }

    #[test]
    fn admin_effects_bind_owner_and_refuse_equal_staff_but_allow_self() {
        let files = Files::new("effect-roles");
        let mut store = AccountStore::load(&files.store()).unwrap();
        let allowed = |store: &AccountStore, actor, target, owner| {
            authorize(store, account(actor), guid(target), account(owner)).is_ok()
        };
        assert!(allowed(&store, ADA, ADA, ADA));
        assert!(allowed(&store, ADA, MO, MO));
        assert!(!allowed(&store, ADA, PIP, ADA));
        assert!(!allowed(&store, MO, PIP, PIP));
        store.set_account_role_offline(account(MO), AccountRole::Admin).unwrap();
        assert!(!allowed(&store, ADA, MO, MO));
    }

    fn speed(messages: &[Vec<u8>], guid: u64) -> f32 {
        let packet = messages.iter().find_map(|packet| {
            let inner = packet.get(7..)?;
            (inner.starts_with(&[38, 0, 7, 0]) && inner[4..12] == guid.to_le_bytes()
                && inner[12..24] == [1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0])
                .then(|| f32::from_le_bytes(inner[24..28].try_into().unwrap()))
        });
        packet.expect("38/7 on-foot movement speed")
    }

    #[test]
    fn admin_effects_replace_restore_and_restrict_head_to_one_client() {
        if !test_support::bin_test_target("admin_effects") {
            return;
        }
        let files = Files::new("effect-wire");
        if !test_support::fixtures_present(&test_support::options(files.dir().join("state.json"))) {
            return;
        }
        let mut rig = Rig::new(&files);
        let owner = rig.join(PIP).unwrap();
        let viewer = rig.join(ADA).unwrap();
        let id = rig.server.sessions[&owner].id;
        let other = rig.server.sessions[&viewer].id;
        let player = guid(PIP);
        let history = audit::dir_for(&files.store());
        let cast = |rig: &mut Rig, op, seconds| {
            let staff = Staff { account_id: account(ADA), name: "Ada".into() };
            let reply = apply(&mut rig.server, player, staff, request(op, seconds), &history)
                .unwrap_or_else(|r| panic!("{}", String::from_utf8_lossy(&r.body)));
            assert_eq!(reply.status, 200);
        };
        let size = |factor| wrap_application(&encode_update_scale(player, factor));
        let look = |rig: &Rig| rig.server.world.players.presentation_of(other, player).unwrap().scale;
        let limits = |rig: &Rig| Gameplay::speed_modifiers(rig.server.sessions[&owner].gateway.gameplay());
        let normal = limits(&rig);

        // An existing file cannot become the History directory. No packet or timer
        // should be published when the audit write is refused.
        let staff = Staff { account_id: account(ADA), name: "Ada".into() };
        let refused = apply(&mut rig.server, player, staff, request(StaffEffect::Giant, 5), &files.store());
        assert_eq!(refused.err().unwrap().status, 503);
        assert!(!rig.server.world.staff_effects.contains_key(&id));
        assert_eq!(look(&rig), 1.0);
        assert!(!rig.drain(owner).contains(&size(2.0)));

        cast(&mut rig, StaffEffect::Tiny, 5);
        let old_deadline = rig.server.world.staff_effects[&id].until_ms;
        assert_eq!(look(&rig), 0.5);
        for key in [owner, viewer] {
            assert!(rig.drain(key).contains(&size(0.5)));
        }
        cast(&mut rig, StaffEffect::BigHead, 300);
        tick(&mut rig.server, old_deadline);
        assert_eq!(look(&rig), 1.0);
        let big = wrap_application(&[127, 0, 50, 0, 32, 0, 0, 0]);
        let normal_head = wrap_application(&[127, 0, 50, 0, 10, 0, 0, 0]);
        let me = rig.drain(owner);
        let them = rig.drain(viewer);
        assert!(me.contains(&big) && me.contains(&size(1.0)) && !me.contains(&normal_head));
        assert!(them.contains(&size(1.0)) && !them.contains(&big));

        cast(&mut rig, StaffEffect::Fast, 10);
        let me = rig.drain(owner);
        assert!(me.contains(&normal_head));
        let fast = speed(&me, player);
        assert_eq!(speed(&rig.drain(viewer), player), fast);
        assert!(limits(&rig).buff_multiplier > normal.buff_multiplier);
        cast(&mut rig, StaffEffect::Slow, 5);
        let slow = speed(&rig.drain(owner), player);
        assert!(limits(&rig).base_speed_per_second < normal.base_speed_per_second);
        let deadline = rig.server.world.staff_effects[&id].until_ms;
        tick(&mut rig.server, deadline - 1);
        assert!(limits(&rig).base_speed_per_second < normal.base_speed_per_second);
        tick(&mut rig.server, deadline);
        let restored = speed(&rig.drain(owner), player);
        assert_eq!((slow, fast), (restored * 0.5, restored * 1.75));
        assert_eq!(limits(&rig), normal);
        assert!(!rig.server.world.staff_effects.contains_key(&id));

        cast(&mut rig, StaffEffect::Giant, 5);
        assert_eq!(look(&rig), 2.);
        cast(&mut rig, StaffEffect::Reset, 0);
        assert_eq!(look(&rig), 1.);
        let filter = audit::Filter { action: Some("effects".into()), ..Default::default() };
        let (count, rows) = audit::page(&history, &filter, 1).unwrap();
        assert_eq!(count, 6);
        assert_eq!(rows[0].before["op"], "giant");
        assert_eq!(rows[0].after["op"], "reset");
        assert_eq!(rows[0].reason.as_deref(), Some("spring festival"));
        assert_eq!(rows[0].target.account_id, Some(account(PIP)));

        cast(&mut rig, StaffEffect::SmallHead, 30);
        assert!(rig.drain(owner).contains(&wrap_application(&[127, 0, 50, 0, 4, 0, 0, 0])));
        let leaving = rig.server.sessions.remove(&owner).unwrap();
        rig.server.end_session(owner, leaving, "test_leave");
        assert!(!rig.server.world.staff_effects.contains_key(&id));
    }
}
