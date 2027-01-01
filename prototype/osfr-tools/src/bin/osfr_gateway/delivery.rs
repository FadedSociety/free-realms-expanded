//! Application-delivery framing for the gateway: one place that wraps an inner packet in
//! the 5/1 tunnel the client decodes, builds a chat refusal, fans a server notice out,
//! filters shared-field packets per recipient, or keeps the public look later AddPc
//! deliveries use.
use super::*;

/// One trade service message per recipient, wrapped in the application tunnel. Moved out of the
/// binary root unchanged; the trade lifecycle is `w163_trade_routing`'s subject.
pub(super) fn trade_deliveries(messages: Vec<TradeMessage>) -> Vec<Delivery> {
    messages
        .into_iter()
        .map(|message| Delivery {
            recipient: message.recipient,
            bytes: wrap_application(&message.bytes),
        })
        .collect()
}

/// (W163) Keep the trade service's copy of this character's inventory current. A character
/// whose inventory does not validate is not tradable: its trade ends as a plain cancel (the
/// player is still online, so nobody reads "left the game", T885), then it is unregistered.
pub(super) fn refresh_trade_player(
    world: &mut SharedWorld,
    session: SessionId,
    gateway: &Gateway,
) -> Vec<Delivery> {
    let Some(player) = world.players.get(session).cloned() else {
        return Vec::new();
    };
    let guid = player.character_guid;
    match gateway.trade_inventory() {
        Some(inventory) => {
            if world.trades.inventory(guid).is_some() {
                // A snapshot that fails the service's checks keeps the previous one (R).
                let _ = world.trades.sync_inventory(guid, inventory);
            } else {
                let _ = world.trades.register_player(&player, inventory);
            }
            // A battle or dungeon run ends a trade and blocks a new one.
            trade_deliveries(world.trades.set_away(guid, gateway.in_encounter()))
        }
        None => {
            let mut ended = world.trades.cancel_for(guid);
            ended.extend(world.trades.unregister_player(guid));
            trade_deliveries(ended)
        }
    }
}

/// L074: zoning is not leaving the game. The character's trade ends as a plain cancel (status 8)
/// before it leaves this zone's world, so the partner never reads "<name> left the game" while
/// they are online (T885 review 3aefe42); a disconnect still goes through `leave_player` alone.
pub(super) fn zone_out(world: &mut SharedWorld, session: SessionId) -> Vec<Delivery> {
    let mut deliveries = Vec::new();
    if let Some(player) = world.players.get(session) {
        let guid = player.character_guid;
        deliveries = trade_deliveries(world.trades.cancel_for(guid));
    }
    deliveries.extend(world.leave_player(session));
    deliveries
}

/// Queue one delivery: on the current session, or on the recipient's own session when it is
/// still connected (a recipient that left is skipped).
pub(super) fn queue_delivery(
    current: &mut Session,
    sessions: &mut SessionMap,
    world: &SharedWorld,
    delivery: Delivery,
) -> Result<(), Box<dyn std::error::Error>> {
    if delivery.recipient == current.id {
        current.sender.queue_message(&delivery.bytes)?;
    } else if let Some(key) = world.session_keys.get(&delivery.recipient) {
        if let Some(session) = sessions.get_mut(key) {
            session.sender.queue_message(&delivery.bytes)?;
        }
    }
    Ok(())
}

/// Inspect shows job ranks, equipped items and the selected title; no look
/// (no profiles loaded) means no Inspect entry.
pub(super) fn refresh_public_look(world: &mut SharedWorld, guid: u64, gateway: &Gateway) {
    match gateway.public_look() {
        Some(look) => {
            world.public_looks.insert(guid, look);
        }
        None => {
            world.public_looks.remove(&guid);
        }
    }
}

/// The character and whether it was added (true) or removed (false), for the registry's AddPc
/// (35/1) and RemovePlayer (35/3) tunnel frames; `None` for every other delivery.
pub(super) fn rider_event(frame: &[u8]) -> Option<(u64, bool)> {
    let inner = frame.get(7..)?;
    match inner.get(..4)? {
        [35, 0, 1, 0] => Some((u64::from_le_bytes(inner.get(4..12)?.try_into().ok()?), true)),
        // 35/3 carries a u16 submode before the GUID.
        [35, 0, 3, 0] => Some((
            u64::from_le_bytes(inner.get(6..14)?.try_into().ok()?),
            false,
        )),
        _ => None,
    }
}

/// Wrap one inner application packet in the 5/1 tunnel.
pub(super) fn wrap_application(inner: &[u8]) -> Vec<u8> {
    let mut out = vec![5, 0, 1];
    out.extend_from_slice(&(inner.len() as u32).to_le_bytes());
    out.extend_from_slice(inner);
    out
}

/// The 156/3 reply to the requesting session, or none when the Fotomat module refuses. The
/// caller returns these deliveries unchanged; a refusal stores nothing and sends nothing.
pub(super) fn fotomat_reply(
    session: &Session,
    inner: &[u8],
    world: &SharedWorld,
) -> Option<Vec<Delivery>> {
    let reply = osfr_tools::fotomat::request_with(
        inner,
        session.id,
        &world.players,
        world.portraits.as_deref(),
    )?;
    Some(vec![Delivery {
        recipient: session.id,
        bytes: wrap_application(&reply),
    }])
}

/// T008/F290: one opcode-164 jump body to the sessions whose directed view
/// contains the sender (the `ride_fanout` visibility rule). Called after the
/// commit succeeds, like the T199 broadcast; the sender never receives its own
/// jump. Each character has a relay budget: over budget the 164 is dropped
/// silently, while the accepted pose still fans out through the 125 path. The
/// budget uses the server's monotonic wall clock (`Instant::now()`), the
/// lead-accepted F290 behaviour; F309 briefly anchored it to the dispatch clock
/// and F323 reverted that unsigned clock change.
pub(super) fn jump_fanout(
    world: &SharedWorld,
    sender: SessionId,
    jump: Option<Vec<u8>>,
) -> Vec<Delivery> {
    let Some(jump) = jump else {
        return Vec::new();
    };
    let Some((zone, position, character)) = world
        .players
        .get(sender)
        .filter(|_| world.joined.contains(&sender))
        .map(|player| (player.zone, player.position, player.character_guid))
    else {
        return Vec::new();
    };
    let viewers = world
        .players
        .nearby_sessions(zone, position)
        .into_iter()
        .filter(|recipient| {
            *recipient != sender && world.players.knows_character(*recipient, character)
        })
        .collect::<Vec<_>>();
    if viewers.is_empty()
        || !world
            .security
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .jump_relays
            .allow(character, Instant::now())
    {
        return Vec::new();
    }
    let bytes = wrap_application(&jump);
    viewers
        .into_iter()
        .map(|recipient| Delivery {
            recipient,
            bytes: bytes.clone(),
        })
        .collect()
}

/// Queue the notices staged with a successful transaction: the T199 broadcast,
/// then the T008/F290 jump relay. The caller passes only a committed outcome, so
/// a refused or failed transaction queues neither.
pub(super) fn post_commit(
    session: &mut Session,
    sessions: &mut SessionMap,
    world: &mut SharedWorld,
    broadcast: Option<String>,
    jump: Option<Vec<u8>>,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(text) = broadcast {
        for delivery in broadcast_deliveries(&text, world) {
            queue_delivery(session, sessions, world, delivery)?;
        }
    }
    for delivery in jump_fanout(world, session.id, jump) {
        queue_delivery(session, sessions, world, delivery)?;
    }
    Ok(())
}

/// Drop a character's relay budget when its session ends.
pub(super) fn forget_jump_relay(world: &SharedWorld, character: u64) {
    world
        .security
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .jump_relays
        .remove(&character);
}

/// One client-refusal reply, or nothing when the error has no client form.
pub(super) fn chat_error_delivery(
    error: osfr_tools::social_chat::ChatError,
    recipient: SessionId,
) -> Vec<Delivery> {
    error
        .client_reply()
        .map(|bytes| {
            vec![Delivery {
                recipient,
                bytes: wrap_application(&bytes),
            }]
        })
        .unwrap_or_default()
}

/// T199: one wrapped 15/3 system line for every session that has entered the world
/// (`chat_sessions`), including the sender. Encoded once; each recipient gets its own
/// copy. The caller queues these only after `commit_outcome` succeeds; a recipient that
/// leaves before queueing is skipped by `queue_delivery`.
pub(super) fn broadcast_deliveries(text: &str, world: &SharedWorld) -> Vec<Delivery> {
    let bytes = wrap_application(&osfr_tools::world_notice::encode(text));
    world
        .chat_sessions
        .keys()
        .map(|recipient| Delivery {
            recipient: *recipient,
            bytes: bytes.clone(),
        })
        .collect()
}

// The authoritative enemy tick can show a green self-heal number. Do not
// forward personal 35/35 health statements from staged actions or job ticks.
pub(super) fn field_motion_packet(packet: &[u8]) -> bool {
    field_packet(packet) || (packet.len() == 34 && packet.starts_with(&[35, 0, 35, 0])
        && packet[20] == 1 && packet[4..12] == packet[12..20])
}

/// The inner packets that travel the shared-field fan-out, filtered by `field_packets_for`.
pub(super) fn field_packet(packet: &[u8]) -> bool {
    // Companion actors exist only in their summoner's session, not in the field
    // visibility registry. Keep their movement and damage feedback with AddNpc.
    let private = |offset: usize| packet.get(offset..offset + 8)
        .and_then(|b| b.try_into().ok()).map(u64::from_le_bytes)
        .is_some_and(osfr_tools::encounter::EncounterEngine::is_bear_guid);
    match packet {
        [125, 0, ..] if private(2) => return false,
        [35, 0, 5 | 8 | 16 | 41 | 42, 0, ..] if private(4) => return false,
        [32, 0, 7, 0, ..] if private(4) || private(20) => return false,
        _ => {}
    }
    packet.starts_with(&[125, 0])
        // Only the field attacker’s decoy bark is public. Normal dialogue,
        // including the scouts' reports, belongs to its own listener.
        || (packet.starts_with(&[15, 0, 4, 0]) && packet.len() == 43
            && packet[12..16] == 5_100_908_i32.to_le_bytes())
        || packet.get(..4).is_some_and(|h| {
            matches!(
                h,
                [35, 0, 5 | 8 | 16 | 41 | 42, 0] | [32, 0, 7, 0] | [36, 0, 3 | 4 | 14, 0]
            )
        })
}

pub(super) fn stage_field_replies(
    outcome: &mut GatewayOutcome,
    field_packets: &mut Vec<Vec<u8>>,
    result: osfr_tools::gameplay::Outcome,
) {
    outcome.state_changed |= result.changed;
    outcome.gameplay_changed |= result.changed;
    outcome.group_heal = result.group_heal.or(outcome.group_heal.take());
    // Field visuals are also in replies. Queue them once, with actor visibility.
    outcome.nearby.extend(result.nearby.into_iter().filter(|p| !field_packet(p)));
    for reply in result.replies {
        if field_packet(&reply) {
            field_packets.push(reply);
        } else {
            outcome.replies.push(wrap_application(&reply));
        }
    }
}

/// A cast may mention several actors. Only show it to a client that knows all of them.
fn field_packet_visible(packet: &[u8], known: impl Fn(u64) -> bool) -> bool {
    let actor = |at: usize| {
        packet.get(at..at + 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes).is_some_and(&known)
    };
    match packet {
        [125, 0, ..] => actor(2),
        [32, 0, 7, 0, ..] | [35, 0, 41, 0, ..] => actor(4) && actor(20),
        [36, 0, 3, 0, ..] => packet.len() == 37 && actor(4) && actor(12),
        [36, 0, 4, 0, ..] => {
            // LaunchAndLand: 32 bytes per target, then capture-specific effect data.
            // Even the shortest shipped zero-target launch has 244 fixed bytes.
            let Some(extra) = packet.len().checked_sub(244) else { return false };
            let Ok(count) = packet[12..16].try_into() else { return false };
            let count = u32::from_le_bytes(count) as usize;
            count <= extra / 32 && actor(4) && (0..count).all(|i| actor(36 + i * 32))
        }
        _ => actor(4),
    }
}

/// The field packets `recipient` may see: only in its own ready instance, and only about
/// characters or NPCs it already knows.
pub(super) fn field_packets_for(
    recipient: &Session,
    membership: &World,
    players: &PlayerRegistry,
    instance: i32,
    packets: &[Vec<u8>],
    known_npcs: &BTreeSet<u64>,
) -> Vec<Delivery> {
    if !field_recipient_matches(
        recipient.gateway.is_world_loaded(),
        membership
            .player_location(recipient.character_guid)
            .map(|l| (l.instance_id, l.ready)),
        instance,
    ) {
        return Vec::new();
    }
    let known = |guid| {
        guid == recipient.character_guid
            || known_npcs.contains(&guid)
            || players.knows_character(recipient.id, guid)
    };
    packets
        .iter()
        .filter(|packet| field_packet_visible(packet, known))
        .map(|packet| Delivery {
            recipient: recipient.id,
            bytes: wrap_application(packet),
        })
        .collect()
}

// (R) A server-owned membership, never the attacker's directed PC view,
// determines which ready instance may observe a field event.
pub(super) fn field_recipient_matches(
    loaded: bool,
    location: Option<(i32, bool)>,
    instance: i32,
) -> bool {
    #[cfg(test)]
    if std::env::var_os("OSFR_W127_CROSS_INSTANCE_CANARY").is_some() {
        return loaded; // Deliberate test-only broadcast mutation.
    }
    loaded && location.is_some_and(|(id, ready)| id == instance && ready)
}

/// Live appearance updates name a player and are safe only for viewers who
/// already received that player's AddPc.
pub(super) fn live_outfit_packet(packet: &[u8]) -> bool {
    // 35/7 reader 0x0091af50; 35/6 is T027's existing equipment-change prefix; 35/39 is a style
    // card's look change (reader 0x0091aff0); 35/40 sets or clears the actor's title.
    matches!(packet, [35, 0, 6 | 7 | 39 | 40, 0, ..])
}

impl Session {
    /// A party restore can arrive during input, before the simulation's first
    /// tick. Commit the recipient's food expiry and healing together.
    fn shared_resources(
        &mut self,
        now_ms: u64,
        heal: Option<&osfr_tools::encounter::GroupHeal>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut staged = self.gateway.clone();
        let expired = staged.gameplay_mut()
            .and_then(|game| game.expire_combat_food(self.character_guid, now_ms));
        let healed = heal.map(|effect| staged.receive_group_heal(effect)).transpose()?;
        if expired.iter().chain(&healed).any(|o| o.changed) {
            save(&self.state_path, &staged.snapshot())?;
        }
        if expired.is_some() || healed.as_ref().is_some_and(|o| o.changed) {
            self.gateway = staged;
        }
        for outcome in expired.into_iter().chain(healed) {
            for reply in outcome.replies {
                self.queue_shared_message(&wrap_application(&reply))?;
            }
        }
        Ok(())
    }
}

impl Server {
    /// Shared fields and arenas snapshot participant stats before personal ticks.
    pub(super) fn expire_shared_food(&mut self, now_ms: u64) {
        let mut failed = Vec::new();
        for (key, session) in &mut self.sessions {
            let food = session.gateway.gameplay().and_then(|g| g.consumable_effects().combat_buff());
            if food.is_some_and(|(_, _, end)| now_ms >= end)
                && let Err(error) = contain(|| session.shared_resources(now_ms, None))
            {
                failed.push((*key, error));
            }
        }
        for (key, error) in failed {
            if let Some(session) = self.sessions.remove(&key) {
                self.end_session(key, session, &error.to_string());
            }
        }
    }

    /// (R) A full reliable queue refuses that recipient only: the shared field
    /// and every other viewer keep ticking, and the next tick retries.
    pub(super) fn refuse_field_delivery(session: &Session, error: Box<dyn std::error::Error>) {
        event(json!({
            "event":"field_delivery_refused",
            "character":session.character_guid,
            "reason":error.to_string()
        }));
    }

    pub(super) fn queue_field_deliveries(&mut self, deliveries: Vec<Delivery>) {
        for delivery in deliveries {
            if let Some(session) = self
                .world
                .session_keys
                .get(&delivery.recipient)
                .and_then(|key| self.sessions.get_mut(key))
            {
                if let Err(error) = session.queue_shared_message(&delivery.bytes) {
                    Self::refuse_field_delivery(session, error);
                }
            }
        }
    }
}

impl SharedWorld {
    /// Relay a heart once per kill, or a weapon effect once per cast or periodic tick.
    /// The caster already received their share. Save each member before the heal shows.
    pub(super) fn heal_group(
        &self,
        caster: u64,
        zone: u32,
        heal: osfr_tools::encounter::GroupHeal,
        now_ms: u64,
        membership: &mut World,
        sessions: &mut SessionMap,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let Some(group) = self.social.group_of(caster) else {
            return Ok(());
        };
        // (R) One heal per kill per instance: a seeded field reuses kill ids.
        let Some(instance) = membership.claim_group_heal(caster, heal.kill) else {
            return Ok(());
        };
        let members = self.social.group_members(group).unwrap_or_default();
        for &guid in members.iter().filter(|&&g| g != caster) {
            let Some(session) = self
                .active_sessions
                .get(&guid)
                .and_then(|id| self.session_keys.get(id))
                .and_then(|key| sessions.get_mut(key))
            else {
                continue;
            };
            let same_place = session.gateway.state().zone_id == zone
                && membership.player_location(guid).is_some_and(|l| l.ready && l.instance_id == instance);
            if !same_place || !heal.reaches(session.gateway.state().position) {
                continue;
            }
            session.shared_resources(now_ms, Some(&heal))?;
        }
        Ok(())
    }

    /// W162: `packets` for other players in interest range of `session`. Live appearance updates
    /// also require the recipient's directed view to contain the actor. The registry position is
    /// read before a zone transfer removes the player.
    pub(super) fn ride_fanout(&self, session: SessionId, packets: &[Vec<u8>]) -> Vec<Delivery> {
        let is_joined = self.joined.contains(&session);
        // G5: a hidden staff character's emotes, ride and pet reach nobody.
        let shown = |player: &&osfr_tools::players::PlayerSession| {
            is_joined && !self.players.is_hidden(player.character_guid)
        };
        let Some(player) = self.players.get(session).filter(shown) else {
            return Vec::new();
        };
        let mut deliveries = Vec::new();
        for other in self.players.nearby_sessions(player.zone, player.position) {
            if other == session {
                continue;
            }
            let knows_character = self.players.knows_character(other, player.character_guid);
            for packet in packets {
                // A farmer's overhead icon refers to that player, not a field NPC.
                // Other notifications can belong to actors outside the player registry.
                let player_icon = !knows_character
                    && matches!(packet.as_slice(), [35, 0, 10 | 11, 0, 1, 0, 0, 0, ..])
                    && packet.get(8..16) == Some(&player.character_guid.to_le_bytes()[..]);
                if knows_character || !(live_outfit_packet(packet) || player_icon) {
                    deliveries.push(Delivery {
                        recipient: other,
                        bytes: wrap_application(packet),
                    });
                }
            }
        }
        deliveries
    }
}

#[cfg(test)]
mod field_visual_tests {
    use super::{field_motion_packet, field_packet, field_packet_visible};
    use osfr_tools::encounter::wire;

    #[test]
    fn druid_bear_motion_and_swings_stay_on_the_owners_connection() {
        let bear = 0x4245_4152_0000_0042u64;
        let motion = [125u16.to_le_bytes().as_slice(), &bear.to_le_bytes(), &[0; 25]].concat();
        assert!(!field_packet(&motion));
        assert!(!field_packet(&wire::animation(bear, 1001, false)));
        assert!(field_packet(&wire::animation(42, 1001, false)));
    }

    #[test]
    fn only_viewers_of_the_bandit_hear_its_decoy_bark() {
        let bark = osfr_tools::chat::string_say(75, 5_100_908);
        assert!(field_packet(&bark));
        assert!(field_packet_visible(&bark, |id| id == 75));
        assert!(!field_packet_visible(&bark, |_| false));
        assert!(!field_packet(&osfr_tools::chat::string_say(75, 4_420_145)));
    }

    #[test]
    fn observers_must_know_each_cast_and_launch_actor() {
        let cast = wire::cast(1, 2, 4899);
        assert!(field_packet(&cast) && field_packet_visible(&cast, |id| id <= 2));
        assert!(!field_packet_visible(&cast, |id| id == 1));
        let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let data = wire::WireData::load(&content).unwrap();
        let mut launch = data.launch("4899/4", 1, 2).unwrap();
        launch[132..140].copy_from_slice(&3_u64.to_le_bytes());
        assert!(field_packet(&launch) && field_packet_visible(&launch, |id| id <= 3));
        assert!(!field_packet_visible(&launch, |id| id != 3));
        assert!(!field_packet_visible(&launch, |id| id != 1));
        assert!(!field_packet_visible(&launch[..139], |_| true));
        launch[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(!field_packet_visible(&launch, |_| true));
        let mut burst = [0; 36];
        burst[..4].copy_from_slice(&[35, 0, 41, 0]);
        burst[4..12].copy_from_slice(&2_u64.to_le_bytes());
        burst[20..28].copy_from_slice(&1_u64.to_le_bytes());
        assert!(field_packet(&burst) && field_packet_visible(&burst, |id| id <= 2));
        assert!(!field_packet_visible(&burst, |id| id == 2));
        let heal = wire::hitpoints(2, 2, true, 760, 510, 55, false);
        assert!(field_motion_packet(&heal) && !field_packet(&heal));
        assert!(!field_packet_visible(&heal, |id| id == 1));
        assert!(!field_motion_packet(&wire::hitpoints(2, 2, false, 760, 510, 0, false)));
        assert!(!field_motion_packet(&wire::hitpoints(2, 1, true, 760, 510, 55, false)));
    }
}
