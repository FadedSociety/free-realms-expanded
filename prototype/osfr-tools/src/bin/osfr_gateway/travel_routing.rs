//! Friend teleport (op 58): the host's side.
//!
//! The request names one character guid (`Ui.TeleportToFriend` `00c23b90`; the Atlas sends it for
//! a friend dot and a guild dot, the Friends window for a row). Only the host knows who that is
//! and where it stands, so before a session's message is handled each op 58 in it is resolved
//! here and the answer lent to that session's gameplay (`Gameplay::lend_friend`), which applies
//! its own rules (zone, cooldown, what the requester is doing) and moves the character.
//!
//! (R) Who may be joined: a mutual friend, a member of the same group or of the same guild, when
//! neither ignores the other. Both must be in the public open world, with the destination
//! visible on the Atlas (not necessarily nearby) and free by `Gameplay::travel_presence`.
//! Anything else is refused with the client's own wording, 74/8 code 4 (in combat), 11 (playing
//! a minigame) or 10 (cannot teleport to that player: offline, unknown, in a house, not a
//! friend), so a probing client learns no more than the friends list already shows.
use super::*;
use osfr_tools::gameplay::{FriendLend, Presence};
use osfr_tools::social_lists::FriendResultCode;

const OPEN_WORLD_ZONE: u32 = 0;

/// Resolve the op 58 requests in `message` for the staged gateway's character.
pub(super) fn lend(
    staged: &mut Gateway,
    sessions: &SessionMap,
    world: &SharedWorld,
    membership: &World,
    message: &[u8],
) {
    // A lend never outlives the message it was made for.
    if let Some(gameplay) = staged.gameplay_mut() {
        gameplay.lend_friend(None);
    }
    // Every message passes here, most of them movement: decode only one that may hold an op 58.
    if !message.windows(2).any(|w| w == [58, 0]) {
        return;
    }
    let requester = staged.state().guid;
    let Ok(requests) = staged.application_requests(message) else {
        return;
    };
    for inner in requests {
        let Some(([58, 0], guid)) = inner.split_first_chunk::<2>() else {
            continue;
        };
        let Ok(guid) = <[u8; 8]>::try_from(guid).map(u64::from_le_bytes) else {
            continue;
        };
        let target = destination(world, membership, sessions, requester, guid);
        let lend = resolve(requester, guid, related(world, requester, guid), target);
        let lend = match lend {
            Ok(position) => FriendLend::Go { guid, position },
            Err(code) => FriendLend::Refuse {
                guid,
                packet: world.social.teleport_refusal(code, guid),
            },
        };
        if let Some(gameplay) = staged.gameplay_mut() {
            gameplay.lend_friend(Some(lend));
        }
    }
}

/// Op 58 moves within the requester's instance; it cannot join a private visit. Use the
/// Atlas's live session binding, not a saved guid or a pose staged during a scene change.
fn destination<'a>(
    world: &'a SharedWorld,
    membership: &World,
    sessions: &'a SessionMap,
    requester: u64,
    guid: u64,
) -> Option<(&'a CharacterState, Presence)> {
    let viewer = friends_routing::public_player(world, membership, requester)?;
    let (_, session) =
        friends_routing::public_session(world, membership, sessions, viewer.zone, guid)?;
    Some((
        session.gateway.state(),
        session.gateway.gameplay()?.travel_presence(),
    ))
}

fn related(world: &SharedWorld, a: u64, b: u64) -> bool {
    let same = |x: Option<u64>, y: Option<u64>| x.is_some() && x == y;
    let group = |guid| world.social.group_of(guid).map(u64::from);
    let guild = |guid| world.guilds.store().guild_guid_for(guid);
    a != b
        && !world.social.ignores_either(a, b)
        && (world.social.house_friends(a, b)
            || same(group(a), group(b))
            || same(guild(a), guild(b)))
}

/// Where the requester arrives, or the refusal code.
fn resolve(
    requester: u64,
    guid: u64,
    related: bool,
    target: Option<(&CharacterState, Presence)>,
) -> Result<[f32; 3], FriendResultCode> {
    let refused = FriendResultCode::CannotTeleportPlayer;
    let (state, presence) = target
        .filter(|_| related && requester != guid)
        .ok_or(refused)?;
    match presence {
        Presence::Combat => Err(FriendResultCode::CannotTeleportCombat),
        Presence::Minigame => Err(FriendResultCode::CannotTeleportMiniGame),
        Presence::Free if state.zone_id == OPEN_WORLD_ZONE => Ok(state.position),
        _ => Err(refused),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(zone_id: u32) -> CharacterState {
        CharacterState {
            guid: 2,
            zone_id,
            position: [10.0, 5.0, -3.0],
            rotation: [0.0, 0.0, 1.0],
        }
    }

    #[test]
    fn atlas_friend_is_unavailable_until_world_entry() {
        use super::super::tests::test_support::{self, Scene, Scratch};
        if !test_support::bin_test_target("atlas_friend") {
            return;
        }
        let scratch = Scratch::new("atlas-friend");
        let options = test_support::options(scratch.state());
        if !test_support::fixtures_present(&options) {
            eprintln!("skip atlas-friend: the private lab fixtures are absent");
            return;
        }
        let mut scene = Scene::new(&options, 1);
        let guid = scene.session.character_guid;
        let id = scene.session.id;
        let key = SessionKey {
            peer: scene.session.peer,
            connection_id: scene.session.request.id,
        };
        scene.world.session_keys.insert(id, key);
        // A distant viewer at the open-world Royal Palace visit in opening.json.
        let viewer = 88;
        let public = ZoneInstance::from_world(0, 0).unwrap();
        let palace = [-1054.135, 4.629629, 305.7209];
        scene
            .world
            .players
            .join(SessionId(viewer), 188, viewer, public, palace, 0.0)
            .unwrap();
        scene.world.active_sessions.insert(viewer, SessionId(viewer));
        scene.world.joined.insert(SessionId(viewer));
        let pose = WorldPose {
            position: [palace[0], palace[1], palace[2], 1.0],
            ..WorldPose::ORIGIN
        };
        let joined = scene
            .membership
            .prepare_membership(viewer, 0, None, pose, true, 0)
            .unwrap();
        scene.membership.commit_membership(joined);
        let visit = |world: &SharedWorld, membership: &World, sessions: &SessionMap| {
            let target = destination(world, membership, sessions, viewer, guid);
            resolve(viewer, guid, true, target)
        };
        let refused = Err(FriendResultCode::CannotTeleportPlayer);
        scene.sessions.insert(key, scene.session);
        assert_eq!(visit(&scene.world, &scene.membership, &scene.sessions), refused);
        scene.session = scene.sessions.remove(&key).unwrap();
        test_support::enter_world(&mut scene, &options);
        let position = scene.session.gateway.state().position;
        scene.sessions.insert(key, scene.session);
        let (world, membership, sessions) =
            (&mut scene.world, &mut scene.membership, &mut scene.sessions);
        assert_eq!(visit(world, membership, sessions), Ok(position));
        world.players.set_hidden(guid, true);
        assert_eq!(visit(world, membership, sessions), refused);
        world.players.set_hidden(guid, false);
        sessions.get_mut(&key).unwrap().selected_character = false;
        assert_eq!(visit(world, membership, sessions), refused);
        sessions.get_mut(&key).unwrap().selected_character = true;

        // A private venue shares zone 0, but neither guest nor host can use a friend dot
        // to bypass its doors. A return is not public until the client has loaded it.
        let target_pose = membership.player_location(guid).unwrap().pose;
        let party = osfr_tools::world::InstanceKind::Party { party_guid: 7 };
        let private = membership.create_child_instance(0, 0, party, 1).unwrap();
        for (instance, ready, expected) in [
            (private, true, refused),
            (0, false, refused),
            (0, true, Ok(position)),
        ] {
            let change = membership
                .prepare_membership(guid, 0, Some(instance), target_pose, ready, 2)
                .unwrap();
            membership.commit_membership(change);
            let zone = ZoneInstance::from_world(0, instance).unwrap();
            world.players.update_pose(id, zone, position, 0.0).unwrap();
            assert_eq!(visit(world, membership, sessions), expected);
        }
        world.active_sessions.remove(&guid);
        assert_eq!(visit(world, membership, sessions), refused);
    }

    #[test]
    fn only_a_related_free_player_in_the_open_world_can_be_joined() {
        let here = at(0);
        let free = Some((&here, Presence::Free));
        assert_eq!(resolve(1, 2, true, free), Ok(here.position));
        let player = Err(FriendResultCode::CannotTeleportPlayer);
        // A stranger, yourself, someone offline, in another scene or in a house.
        assert_eq!(resolve(1, 2, false, free), player);
        assert_eq!(resolve(2, 2, true, free), player);
        assert_eq!(resolve(1, 2, true, None), player);
        assert_eq!(resolve(1, 2, true, Some((&at(7), Presence::Free))), player);
        assert_eq!(resolve(1, 2, true, Some((&here, Presence::Away))), player);
        // The client words these two itself.
        assert_eq!(
            resolve(1, 2, true, Some((&here, Presence::Combat))),
            Err(FriendResultCode::CannotTeleportCombat)
        );
        assert_eq!(
            resolve(1, 2, true, Some((&here, Presence::Minigame))),
            Err(FriendResultCode::CannotTeleportMiniGame)
        );
        // A stranger in a minigame still reads as "cannot teleport to that player".
        assert_eq!(resolve(1, 2, false, Some((&here, Presence::Minigame))), player);
    }
}
