//! Pirate's Plunder's line in the shared world (`osfr_tools::ship_combat::Queue`). Play from
//! Games or a dock stand opens Quick Play / Invite Friends. The client's 141/3 stages a join;
//! after the commit the QuickMatch window gets its row (141/4), and a cancel (141/6) or the
//! match's start takes it away (141/5). Once a tick a line that is due forms its match: the World
//! owns the one table (`HostedTable::Pirates`), each player can accept or decline at the dock, and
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
        QueueRequest::Join if world.rooms.room_of(guid).is_some() || !session.gateway.can_sail() => {
            send(session, &osfr_tools::chat::system("Finish what you are doing before starting an activity."));
            return;
        }
        QueueRequest::Join => world.pirate_queue.join(guid, now_ms, unix).map(|row| (4, row)),
        QueueRequest::Cancel(request) => world.pirate_queue.cancel(guid, request).map(|row| (5, row)),
    };
    if let Some((sub_op, row)) = changed {
        send(session, &record(sub_op, &row, rules.queue_id));
    }
}

fn available(server: &Server, guid: u64) -> bool {
    server.world.rooms.room_of(guid).is_none()
        && group_arena::key_of(server, guid)
            .and_then(|key| server.sessions.get(&key))
            .is_some_and(|seat| seat.character_guid == guid && seat.gateway.is_world_loaded() && seat.gateway.can_sail())
}

// Lobby:FinishInviteOnSlot uses the ordinary social group. Only the leader
// can offer a berth to other members; each still has to press Go themselves.
// A sailor with a separate Quick Play request keeps their own place in line.
fn invitees(server: &Server, leader: u64) -> impl Iterator<Item = u64> + '_ {
    let social = &server.world.social;
    social.group_of(leader)
        .filter(|&group| social.group_leader(group) == Some(leader))
        .and_then(|group| social.group_members(group))
        .unwrap_or_default()
        .iter().copied()
        .filter(move |&guid| {
            guid != leader && !server.world.pirate_queue.contains(guid)
                && !social.ignores_either(leader, guid) && available(server, guid)
        })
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
        !available(server, guid)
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
    let Some(mut rules) = rules else {
        // A player whose session or content is gone leaves the line.
        server.world.pirate_queue.leave(first);
        return;
    };
    if invitees(server, first).count() >= rules.max_players {
        // A group can grow after the Lua size check in Lobby:EnterQueue.
        if let Some(row) = server.world.pirate_queue.leave(first)
            && let Some(key) = session(server, first)
            && let Some(seat) = server.sessions.get_mut(&key)
        {
            send(seat, &record(5, &row, rules.queue_id));
            send(seat, &osfr_tools::chat::system("Your group is too large for Pirate's Plunder."));
        }
        return;
    }
    // A party occupies several docks but only one queue request. Don't cut
    // through a party at the capacity boundary, or make a full party wait.
    let mut berths = 0;
    for (index, guid) in server.world.pirate_queue.waiting().enumerate() {
        let size = 1 + invitees(server, guid).count();
        if berths + size > rules.max_players {
            rules.max_players = index;
            break;
        }
        berths += size;
        if berths == rules.max_players {
            rules.max_players = index + 1;
            break;
        }
    }
    let due = server.world.pirate_queue.due(now_ms, &rules);
    if due.is_empty() {
        return;
    }
    let (mut players, mut keys) = (Vec::new(), Vec::new());
    for row in &due {
        let Some(key) = session(server, row.guid) else {
            continue;
        };
        if let Some(seat) = server.sessions.get_mut(&key) {
            send(seat, &record(5, row, rules.queue_id));
        }
        for guid in std::iter::once(row.guid).chain(invitees(server, row.guid)) {
            // `due` has just left the queue; don't invite one of its own rows twice.
            if guid != row.guid && due.iter().any(|r| r.guid == guid) {
                continue;
            }
            let Some(key) = session(server, guid) else {
                continue;
            };
            // Direct logins have no social profile. Their published avatar still
            // carries the name the client uses on its HUD.
            let name = if let Some(identity) = server.world.identities.get(&guid) {
                identity.name.display()
            } else {
                let Some(player) = server.sessions.get(&key).and_then(|s| server.world.players.get(s.id)) else {
                    continue;
                };
                let look = &player.presentation;
                if look.last_name.is_empty() {
                    look.first_name.clone()
                } else {
                    format!("{} {}", look.first_name, look.last_name)
                }
            };
            players.push((guid, name));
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
