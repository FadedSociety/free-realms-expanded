//! Queue 51: Quick Play and friend parties share one waiting line. As with
//! lobby rooms, application changes belong to the staged SharedWorld.
use super::*;
use osfr_tools::{
    matchmaking::{self, SnowRequest},
    snowfight::{self, line::Notice},
};

pub(super) fn packets(notices: Vec<Notice>) -> Vec<Addressed> {
    let mut out = Vec::new();
    for notice in notices {
        match notice {
            Notice::Joined { guid, request, unix } => out.push(Addressed {
                to: guid, bytes: matchmaking::snow_record(4, request, guid, unix),
            }),
            Notice::Removed { guid, request, unix } => {
                out.push(Addressed { to: guid, bytes: matchmaking::snow_dismiss(request) });
                out.push(Addressed { to: guid, bytes: matchmaking::snow_record(5, request, guid, unix) });
            }
            Notice::Invite { guid, request } => out.push(Addressed {
                to: guid, bytes: matchmaking::snow_invite(request),
            }),
            Notice::Launch { .. } => unreachable!("only tick forms matches"),
        }
    }
    out
}

fn free(world: &SharedWorld, guid: u64) -> bool {
    world.rooms.room_of(guid).is_none() && !world.pirate_queue.contains(guid)
        && world.active_sessions.get(&guid).is_some_and(|id| world.joined.contains(id))
}

pub(super) fn application(
    session: &Session, inner: &[u8], world: &mut SharedWorld, now: u64,
) -> Option<Vec<Delivery>> {
    if !inner.starts_with(&[141, 0]) { return None; }
    let guid = session.character_guid;
    let notices = match matchmaking::snow_request(inner)? {
        SnowRequest::Join { group_id } => {
            if !eligible(session) || !free(world, guid) { return Some(Vec::new()); }
            // Never accept a client roster or let a stranger queue somebody else.
            let single = [guid];
            let party = match (group_id, world.social.group_of(guid)) {
                (-1, _) | (0, None) => &single[..],
                (requested, Some(group)) if (requested == 0 || u32::try_from(requested) == Ok(group))
                    && world.social.group_leader(group) == Some(guid) => {
                    world.social.group_members(group).unwrap_or_default()
                }
                _ => &[],
            };
            if !(1..=4).contains(&party.len()) || !party.contains(&guid) || !party.iter().all(|&id| free(world, id)) {
                return Some(deliveries(world, vec![Addressed { to: guid, bytes: osfr_tools::chat::system(
                    "Join alone or have your group leader queue up to four available players.",
                ) }]));
            }
            world.snow_line.join(party, now, osfr_tools::client_areas::unix_now_ms() / 1000)
        }
        SnowRequest::Cancel(request) => world.snow_line.cancel(guid, request),
        SnowRequest::Answer { request, accept } => world.snow_line.answer(guid, request, accept, now),
    };
    Some(deliveries(world, packets(notices)))
}

fn eligible(session: &Session) -> bool {
    session.gateway.is_world_loaded() && session.gateway.state().zone_id == 0
        && session.gateway.gameplay().is_some_and(|game| game.can_queue_snowfight())
}

pub(super) fn tick(server: &mut Server, now: u64) {
    if server.world.snow_line.members().next().is_none() { return; }
    let stale: Vec<_> = server.world.snow_line.members().filter(|&guid| {
        !free(&server.world, guid) || !group_arena::key_of(server, guid)
            .and_then(|key| server.sessions.get(&key)).is_some_and(eligible)
    }).collect();
    for guid in stale {
        let notices = server.world.snow_line.leave(guid);
        tell(server, packets(notices));
    }
    let mut notices = server.world.snow_line.tick(now, osfr_tools::client_areas::unix_now_ms());
    notices.retain(|notice| {
        let Notice::Launch { id, players } = notice else { return true };
        // All members were validated immediately above, on this same server tick.
        if let Some(game) = snowfight::Match::new(*id, players, now) {
            for &(guid, _) in players {
                let key = group_arena::key_of(server, guid).expect("validated snowfight member");
                let session = server.sessions.get_mut(&key).expect("validated session");
                let origin = session.gateway.state().clone();
                session.gateway.gameplay_mut().expect("eligible gameplay").sit_snowfight(&game, origin);
            }
            server.world.tables.insert(*id, HostedTable::Snowfight(Box::new(game)));
        }
        false
    });
    tell(server, packets(notices));
}
