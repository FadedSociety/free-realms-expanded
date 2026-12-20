use super::super::tests::test_support::{self, Scratch, Table};
use super::*;
use osfr_tools::guilds::{DEFAULT_INVITE_WINDOW_MS, GuildStore};
use osfr_tools::world::InstanceKind;

const VIEWER: u64 = 1;
const TARGET: u64 = 2;
const PUBLIC: ZoneInstance = ZoneInstance {
    zone_id: 0,
    instance_id: 0,
};

fn roster(scratch: &Scratch) -> u64 {
    let mut store = GuildStore::new();
    let guild = store
        .create_guild(VIEWER, "Lantern Guild", &NameData::new("Alpha", ""), true)
        .unwrap();
    store
        .invite(VIEWER, guild, TARGET, false, false, 0, 100)
        .unwrap();
    store
        .accept_invite(TARGET, guild, 1, false, &NameData::new("Beta", ""))
        .unwrap();
    store.save(&scratch.path().join("guilds.json")).unwrap();
    guild
}

fn friends(world: &mut SharedWorld) {
    for (guid, first, other, name) in [
        (VIEWER, "Alpha", TARGET, "Beta"),
        (TARGET, "Beta", VIEWER, "Alpha"),
    ] {
        let mut profile = SocialLists::new(SocialIdentity {
            account_id: 10_000 + guid,
            character_guid: guid,
            name: SocialName::new(first, "Fixture").unwrap(),
        })
        .unwrap();
        profile
            .friends
            .insert(other, SocialName::new(name, "Fixture").unwrap());
        world.social.register(profile).unwrap();
        world.social.login(guid).unwrap();
    }
}

fn request(guild: u64, players: &[u64]) -> Vec<u8> {
    let mut bytes = vec![129, 0, 15, 0];
    bytes.extend(guild.to_le_bytes());
    bytes.extend((players.len() as u32).to_le_bytes());
    bytes.extend(players.iter().flat_map(|guid| guid.to_le_bytes()));
    bytes
}

fn guild_reply(guild: u64, position: Option<[f32; 2]>) -> Vec<u8> {
    let mut bytes = vec![129, 0, 25, 0];
    bytes.extend(guild.to_le_bytes());
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(TARGET.to_le_bytes());
    bytes.push(u8::from(position.is_none()));
    let [x, z] = position.unwrap_or([0.0, 0.0]);
    bytes.extend(x.to_le_bytes());
    bytes.extend(z.to_le_bytes());
    bytes
}

#[test]
fn guild_map_is_roster_scoped_and_redacts_both_ignore_directions() {
    let scratch = Scratch::new("guild-map");
    let guild = roster(&scratch);
    let mut world = SharedWorld::new();
    world.guilds = t006_guilds::GuildWorld::load(&scratch.state(), DEFAULT_INVITE_WINDOW_MS).unwrap();
    friends(&mut world);
    let query = request(guild, &[TARGET, 999, VIEWER, TARGET]);
    let location = |_| Some([42.25, -87.5]);
    assert_eq!(
        guild_locations(VIEWER, &query, &world, location),
        Some(guild_reply(guild, Some([42.25, -87.5])))
    );
    assert_eq!(guild_locations(999, &query, &world, location), None);
    for bad in [
        request(guild + 1, &[TARGET]),
        request(guild, &[0]),
        query[..query.len() - 1].to_vec(),
        [query.clone(), vec![0]].concat(),
    ] {
        assert_eq!(guild_locations(VIEWER, &bad, &world, location), None);
    }
    let only_self = guild_locations(VIEWER, &request(guild, &[VIEWER]), &world, location).unwrap();
    assert_eq!(&only_self[12..], &0u32.to_le_bytes());
    for unavailable in [None, Some([f32::NAN, 7.0]), Some([8.0, 2_000_000.0])] {
        assert_eq!(
            guild_locations(VIEWER, &query, &world, |_| unavailable),
            Some(guild_reply(guild, None))
        );
    }
    for (owner, other) in [(TARGET, VIEWER), (VIEWER, TARGET)] {
        let name = world.social.profile(other).unwrap().name.clone();
        world
            .social
            .profile_mut(owner)
            .unwrap()
            .ignored
            .insert(other, name);
        assert_eq!(
            guild_locations(VIEWER, &query, &world, location),
            Some(guild_reply(guild, None))
        );
        world.social.profile_mut(owner).unwrap().ignored.clear();
    }
}

#[test]
fn map_requires_ready_public_membership_and_current_session_after_reconnect() {
    let mut world = SharedWorld::new();
    let mut membership = World::runtime();
    let old = SessionId(10);
    let new = SessionId(11);
    let enter = |world: &mut SharedWorld, session, x| {
        world
            .players
            .join(session, 12, TARGET, PUBLIC, [x, 0.0, 7.0], 0.0)
            .unwrap();
        world.joined.insert(session);
        world.active_sessions.insert(TARGET, session);
    };
    enter(&mut world, old, 123.0);
    let change = membership
        .prepare_membership(TARGET, 0, None, WorldPose::ORIGIN, false, 1)
        .unwrap();
    membership.commit_membership(change);
    assert!(public_player(&world, &membership, TARGET).is_none());
    membership.mark_zone_ready(TARGET, 0).unwrap();
    let target = public_player(&world, &membership, TARGET).unwrap();
    assert_eq!(target.position[0], 123.0);
    let elsewhere = ZoneInstance { zone_id: 8, ..PUBLIC };
    world.players.update_pose(old, elsewhere, [31.0; 3], 0.0).unwrap();
    assert!(public_player(&world, &membership, TARGET).is_none());
    world.players.update_pose(old, PUBLIC, [123.0; 3], 0.0).unwrap();
    for kind in [
        InstanceKind::Party { party_guid: 35 },
        InstanceKind::House { house_guid: 47 },
        InstanceKind::Encounter { encounter_id: 2 },
    ] {
        let child = membership.create_child_instance(0, 0, kind, 2).unwrap();
        let change = membership
            .prepare_membership(TARGET, 0, Some(child), WorldPose::ORIGIN, true, 3)
            .unwrap();
        membership.commit_membership(change);
        // Membership changed before the registry: the previous pose is no longer valid.
        assert!(public_player(&world, &membership, TARGET).is_none());
        let zone = ZoneInstance::from_world(0, child).unwrap();
        world
            .players
            .update_pose(old, zone, [400.0, 1.0, 302.5], 0.0)
            .unwrap();
        assert!(public_player(&world, &membership, TARGET).is_none());
    }
    world.leave_player(old);
    membership.leave(TARGET, 4);
    assert!(public_player(&world, &membership, TARGET).is_none());
    enter(&mut world, new, 211.0);
    assert!(public_player(&world, &membership, TARGET).is_none());
    let change = membership
        .prepare_membership(TARGET, 0, None, WorldPose::ORIGIN, true, 5)
        .unwrap();
    membership.commit_membership(change);
    let current = public_player(&world, &membership, TARGET).unwrap();
    assert_eq!((current.session_id, current.position[0]), (new, 211.0));
}

fn check_maps(table: &mut Table, guild: u64, now: u64, position: Option<[f32; 2]>) {
    let mut friend = vec![74, 0, 5, 1, 0, 0, 0];
    friend.extend(TARGET.to_le_bytes());
    friend.extend(0u32.to_le_bytes());
    friend.push(u8::from(position.is_none()));
    if let Some([x, z]) = position {
        friend.extend(x.to_le_bytes());
        friend.extend(z.to_le_bytes());
    }
    for (query, expected) in [
        (vec![26, 0, 21, 0], friend),
        (request(guild, &[TARGET]), guild_reply(guild, position)),
    ] {
        let replies = table.send(0, &query, now);
        let mut maps = replies
            .iter()
            .filter(|p| p.starts_with(&[74, 0, 5]) || p.starts_with(&[129, 0, 25, 0]));
        assert_eq!(maps.next(), Some(&expected));
        assert_eq!(maps.next(), None);
    }
}

#[test]
fn friend_and_guild_map_refresh_hide_staff_and_shared_private_party_positions() {
    if !test_support::bin_test_target("map_privacy") {
        return;
    }
    let scratch = Scratch::new("atlas-privacy");
    let options = test_support::options(scratch.state());
    if !test_support::fixtures_present(&options) {
        eprintln!("skip map_privacy: the private gateway fixtures are absent");
        return;
    }
    let guild = roster(&scratch);
    let content = options.content.as_ref().unwrap();
    let players = [VIEWER, TARGET].map(|guid| {
        let mut character = Gateway::reference_state(&options.reference).unwrap();
        character.guid = guid;
        character.zone_id = 0;
        let mut game = Gameplay::load(content, None).unwrap();
        game.initialize_world(&character, 0).unwrap();
        (character, game.state())
    });
    let mut table = Table::new(scratch, content, &options.reference, &players).unwrap();
    let world = &mut table.server.world;
    friends(world);
    let target = world.active_sessions[&TARGET];
    world
        .players
        .update_pose(target, PUBLIC, [415.25, 6.0, -713.0], 0.0)
        .unwrap();
    check_maps(&mut table, guild, 1_000, Some([415.25, -713.0]));
    table.server.world.players.set_hidden(TARGET, true);
    check_maps(&mut table, guild, 2_000, None);
    table.server.world.players.set_hidden(TARGET, false);
    let membership = &mut table.server.membership;
    let party = membership
        .create_child_instance(0, 0, InstanceKind::Party { party_guid: 42 }, 3_000)
        .unwrap();
    let zone = ZoneInstance::from_world(0, party).unwrap();
    for (guid, now) in [(TARGET, 4_000), (VIEWER, 5_000)] {
        let membership = &mut table.server.membership;
        let change = membership
            .prepare_membership(guid, 0, Some(party), WorldPose::ORIGIN, true, now)
            .unwrap();
        membership.commit_membership(change);
        let world = &mut table.server.world;
        let id = world.active_sessions[&guid];
        world
            .players
            .update_pose(id, zone, [67.0, 0.0, 88.0], 0.0)
            .unwrap();
        check_maps(&mut table, guild, now, None);
    }
}
