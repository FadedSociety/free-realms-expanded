//! Pirate's Plunder's line in the shared world (`osfr_tools::ship_combat::Queue`). Play on the
//! Games row, a dock stand and the client's own 141/3 stage a join; after the commit the line takes
//! the player and the client's QuickMatch window gets its row (141/4), and a cancel (141/6) or the
//! match's start takes it away (141/5). Once a tick a line that is due forms its match: the World
//! owns the one table (`HostedTable::Pirates`), each player's own tick zones them in, and
//! `room_routing` lends the table around every message and tick of theirs, as a lobby derby's.
use super::super::*;
use osfr_tools::hosted_table::HostedTable;
use osfr_tools::ship_combat::{QueueRequest, Waiting};

/// (R) Far above the lobby's room ids (from 1), so the two share `SharedWorld::tables`.
const FIRST_MATCH: u32 = 0x7000_0000;

fn record(sub_op: u16, row: &Waiting, queue_id: u32) -> Vec<u8> {
    osfr_tools::matchmaking::encode_request_record(sub_op, row.request, queue_id, row.guid, row.since_unix)
}

fn send(session: &mut Session, bytes: &[u8]) {
    if let Err(error) = session.queue_shared_message(&wrap_application(bytes)) {
        event(json!({"event": "pirates_send_refused", "reason": error.to_string()}));
    }
}

/// After a commit: the line change that transaction asked for.
pub(super) fn apply(session: &mut Session, world: &mut SharedWorld, now_ms: u64) {
    while let Some(request) = session.gateway.take_pirates_request() {
        commit_one(session, world, now_ms, request);
    }
}

fn commit_one(session: &mut Session, world: &mut SharedWorld, now_ms: u64, request: QueueRequest) {
    let Some(rules) = session.gateway.pirates_queue_rules() else {
        return;
    };
    let guid = session.character_guid;
    let unix = osfr_tools::client_areas::unix_now_ms() / 1000;
    let changed = match request {
        QueueRequest::Join if world.rooms.room_of(guid).is_some() || !session.gateway.can_sail() => return,
        QueueRequest::Join => world.pirate_queue.join(guid, now_ms, unix).map(|row| (4, row)),
        QueueRequest::Cancel(request) => world.pirate_queue.cancel(guid, request).map(|row| (5, row)),
    };
    if let Some((sub_op, row)) = changed {
        send(session, &record(sub_op, &row, rules.queue_id));
    }
}

/// Once a tick: a due line forms its match with the players in it who are still free to sail.
pub(super) fn tick(server: &mut Server, now_ms: u64) {
    // Every session loads the same content: the first player in line's says how the line fills.
    if server.world.pirate_queue.is_empty() {
        return;
    }
    let session = group_arena::key_of;
    // Count eligible sailors, not stale queue entries. A busy player must
    // not cause the others to launch early, or take a second lobby seat.
    let unavailable: Vec<_> = server.world.pirate_queue.waiting().filter(|&guid| {
        server.world.rooms.room_of(guid).is_some() || session(server, guid)
            .and_then(|key| server.sessions.get(&key))
            .is_none_or(|seat| !seat.gateway.can_sail())
    }).collect();
    for guid in unavailable {
        if let Some(row) = server.world.pirate_queue.leave(guid)
            && let Some(key) = session(server, guid)
            && let Some(seat) = server.sessions.get_mut(&key)
            && let Some(rules) = seat.gateway.pirates_queue_rules()
        {
            send(seat, &record(5, &row, rules.queue_id));
        }
    }
    let Some(first) = server.world.pirate_queue.first().map(|row| row.guid) else {
        return;
    };
    let rules = session(server, first)
        .and_then(|key| server.sessions.get(&key))
        .and_then(|session| session.gateway.pirates_queue_rules());
    let Some(rules) = rules else {
        // A player whose session or content is gone leaves the line.
        server.world.pirate_queue.leave(first);
        return;
    };
    let due = server.world.pirate_queue.due(now_ms, &rules);
    if due.is_empty() {
        return;
    }
    let (mut players, mut keys) = (Vec::new(), Vec::new());
    for row in due {
        let Some(key) = session(server, row.guid) else {
            continue;
        };
        let name = (server.world.identities.get(&row.guid))
            .map(|identity| format!("{} {}", identity.name.first, identity.name.last).trim().to_owned())
            .unwrap_or_default();
        let Some(session) = server.sessions.get_mut(&key) else {
            continue;
        };
        // The row leaves the client's QuickMatch window whether or not the player sails.
        send(session, &record(5, &row, rules.queue_id));
        if session.gateway.can_sail() {
            players.push((row.guid, name));
            keys.push(key);
        }
    }
    let Some(host) = keys.first().and_then(|key| server.sessions.get(key)) else {
        return;
    };
    let id = FIRST_MATCH.saturating_add(server.world.pirate_queue.next_match());
    let mut table = match host.gateway.host_pirates(id, &players) {
        Ok(table) => table,
        Err(error) => {
            event(json!({"event": "pirates_match_failed", "reason": error.to_string()}));
            return;
        }
    };
    // Bound the loading phase even if none of the clients ever presses Go.
    table.fleet.game.loaded(now_ms);
    for key in keys {
        if let Some(session) = server.sessions.get_mut(&key) {
            session.gateway.sit_pirates(id);
        }
    }
    server.world.tables.insert(id, HostedTable::Pirates(Box::new(table)));
}
