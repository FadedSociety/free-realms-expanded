use super::super::tests::test_support::{self, Scratch, Table};
use super::*;

const HOST: Viewer = Viewer { character: 1, account: 101, visiting: Some(41) };
const GUEST: Viewer = Viewer { character: 2, account: 102, visiting: Some(41) };

fn source(guid: u64) -> Option<Owner> {
    (guid == HOST.character).then(|| Owner {
        account: HOST.account,
        name: "Alice Oak".into(),
        friend: false,
        open: BTreeMap::from([(41, 1), (42, 2)]),
    })
}

fn publish(house: u64) -> Request<'static> {
    Request::Publish {
        house,
        owner: HOST.character,
        name: if house == 41 { "Seaside" } else { "Hideaway" },
        description: "Tree house",
        keywords: "forest",
    }
}

fn vote(voter: u64, stars: u8) -> Request<'static> {
    Request::Vote { house: 41, voter, stars }
}

fn browse(mode: Browse) -> Request<'static> {
    Request::Browse { mode, previous: Vec::new() }
}

fn probe() -> Request<'static> {
    Request::Info { correlation: 123, owner: HOST.character, house: Some(41) }
}

fn candidate(replies: &[Vec<u8>]) -> CandidateRatingInfo {
    let mut reply = replies.iter().find_map(|p| CandidateInfoReply::decode(p)).expect("candidate reply");
    assert_eq!(reply.candidates.len(), 1);
    reply.candidates.pop().unwrap()
}

#[test]
fn account_vote_is_durable_and_cannot_be_replaced_by_retry_or_another_character() {
    let scratch = Scratch::new("house-vote");
    let state = scratch.state();
    let mut directory = load(&state).unwrap();
    let (published, _) = handle(&mut directory, HOST, publish(41), source).unwrap();
    assert!(!candidate(&published).can_vote);
    let (available, _) = handle(&mut directory, GUEST, probe(), source).unwrap();
    assert!(candidate(&available).can_vote);
    for (actor, voter) in [
        (HOST, HOST.character),
        (Viewer { account: HOST.account, ..GUEST }, GUEST.character),
        (GUEST, 88),
        (Viewer { visiting: Some(42), ..GUEST }, GUEST.character),
    ] {
        let (reply, changed) = handle(&mut directory, actor, vote(voter, 1), source).unwrap();
        assert!(!changed);
        assert_eq!(reply, [vote_reply(actor.character, false)]);
    }
    let (accepted, changed) = handle(&mut directory, GUEST, vote(2, 5), source).unwrap();
    assert!(changed);
    assert_eq!(accepted[0], vote_reply(GUEST.character, true));
    assert!(!candidate(&accepted).can_vote);
    persist(&state, &directory).unwrap();
    let mut restored = load(&state).unwrap();
    let alt = Viewer { character: 3, ..GUEST };
    for actor in [GUEST, alt] {
        let (reply, changed) = handle(&mut restored, actor, vote(actor.character, 1), source).unwrap();
        assert!(!changed);
        assert_eq!(reply, [vote_reply(actor.character, false)]);
    }
    let other = Viewer { character: 4, account: 104, ..GUEST };
    handle(&mut restored, other, vote(4, 2), source).unwrap();
    let (replay, changed) = handle(&mut restored, HOST, publish(41), source).unwrap();
    assert!(!changed);
    let after = candidate(&replay);
    assert_eq!((after.votes, after.rating), (2, 3.5));
    persist(&state, &restored).unwrap();
    let (loaded, _) = handle(&mut load(&state).unwrap(), alt, probe(), source).unwrap();
    let rated = candidate(&loaded);
    assert_eq!((rated.votes, rated.rating, rated.can_vote), (2, 3.5, false));
}

#[test]
fn private_lots_are_absent_even_for_direct_links_and_unpublishing_resets_votes() {
    let scratch = Scratch::new("house-unpublish");
    let state = scratch.state();
    let mut directory = Directory::new();
    let locked = |guid| source(guid).map(|mut owner| {
        owner.open.remove(&41);
        owner
    });
    assert!(!handle(&mut directory, HOST, publish(41), locked).unwrap().1);
    assert!(!handle(&mut directory, GUEST, publish(41), source).unwrap().1);
    handle(&mut directory, HOST, publish(41), source).unwrap();
    let remove = || Request::Remove { house: 41 };
    assert!(!handle(&mut directory, GUEST, remove(), source).unwrap().1);
    for resolve in [locked as fn(u64) -> Option<Owner>, |_| None, |guid| {
        source(guid).map(|mut owner| { owner.account += 1; owner })
    }] {
        for request in [
            probe(), browse(Browse::Popular), browse(Browse::New),
            Request::Search { query: "seaside", correlation: 12 },
            Request::Featured { correlation: 13 }, vote(2, 4),
        ] {
            let (reply, changed) = handle(&mut directory, GUEST, request, resolve).unwrap();
            assert!(!changed);
            assert!(reply.iter().all(|bytes| !bytes.windows(7).any(|s| s == b"Seaside")));
        }
    }
    handle(&mut directory, GUEST, vote(2, 5), source).unwrap();
    persist(&state, &directory).unwrap();
    assert_eq!(owner(&state, 41), Some(HOST.character));
    let (removed, changed) = handle(&mut directory, HOST, remove(), locked).unwrap();
    assert!(changed);
    assert!(!candidate(&removed).has_rating);
    persist(&state, &directory).unwrap();
    assert_eq!(owner(&state, 41), None);
    let mut restored = load(&state).unwrap();
    let (stale, _) = handle(&mut restored, GUEST, probe(), source).unwrap();
    assert!(CandidateInfoReply::decode(&stale[0]).unwrap().candidates.is_empty());
    handle(&mut restored, HOST, publish(41), source).unwrap();
    let (fresh, _) = handle(&mut restored, GUEST, probe(), source).unwrap();
    let row = candidate(&fresh);
    assert_eq!((row.votes, row.rating, row.can_vote), (0, 0.0, true));
}

#[test]
fn published_permission_is_bound_to_the_current_lot_and_fails_closed_on_corruption() {
    let scratch = Scratch::new("house-directory-access");
    let state = scratch.state();
    let mut directory = Directory::new();
    handle(&mut directory, HOST, publish(41), source).unwrap();
    persist(&state, &directory).unwrap();
    let mut lot = LotSnapshot {
        owner_guid: HOST.character,
        property_id: 1,
        lot_guid: 41,
        zone_id: 1,
        name_id: 1,
        max_fixtures: 1,
        max_landmarks: 0,
        count: 0,
        build_areas: Vec::new(),
        fixtures: Vec::new(),
        surfaces: Default::default(),
        farm: None,
        permissions: Vec::new(),
        locked: false,
    };
    let permitted = publications(&state);
    assert!(permitted(&lot, HOST.account));
    assert!(!permitted(&lot, GUEST.account));
    lot.locked = true;
    assert!(!permitted(&lot, HOST.account));
    lot.locked = false;
    lot.property_id = 2;
    assert!(!permitted(&lot, HOST.account));
    lot.property_id = 1;
    lot.owner_guid = GUEST.character;
    assert!(!permitted(&lot, HOST.account));
    lot.owner_guid = HOST.character;
    fs::write(path(&state), b"{").unwrap();
    assert!(!publications(&state)(&lot, HOST.account));
    assert_eq!(owner(&state, 41), None);
    assert_eq!(fs::read(path(&state)).unwrap(), b"{");
}

#[test]
fn popular_and_featured_track_votes_new_tracks_publication_and_search_checks_all_fields() {
    let mut directory = Directory::new();
    for id in [41, 42] {
        let viewer = Viewer { visiting: Some(id), ..HOST };
        handle(&mut directory, viewer, publish(id), source).unwrap();
    }
    let first = |directory: &mut Directory, mode| {
        let (reply, _) = handle(directory, GUEST, browse(mode), source).unwrap();
        // Header, guid, Housing string, count, first key and string length.
        reply[0][34..36].to_vec()
    };
    handle(&mut directory, GUEST, vote(2, 3), source).unwrap();
    assert_eq!(first(&mut directory, Browse::Popular), b"41");
    assert_eq!(first(&mut directory, Browse::New), b"42");
    let guest = Viewer { visiting: Some(42), ..GUEST };
    let better = Request::Vote { house: 42, voter: 2, stars: 5 };
    handle(&mut directory, guest, better, source).unwrap();
    assert_eq!(first(&mut directory, Browse::Popular), b"42");
    let featured = Request::Featured { correlation: 8 };
    let (reply, _) = handle(&mut directory, guest, featured, source).unwrap();
    assert_eq!(&reply[0][26..28], b"42");
    assert!(reply[0].windows(9).any(|part| part == b"yacht_lot"));
    for (query, expected) in [("ALICE", 2), ("tree", 2), ("FoReSt", 2), ("ideaw", 1), ("absent", 0)] {
        let request = Request::Search { correlation: 17, query };
        let (reply, _) = handle(&mut directory, guest, request, source).unwrap();
        assert_eq!(&reply[0][22..26], &i32::to_le_bytes(expected));
    }
    let friends = || browse(Browse::Friends);
    let (empty, _) = handle(&mut directory, guest, friends(), source).unwrap();
    assert_eq!(&empty[0][22..26], &0i32.to_le_bytes());
    let (both, _) = handle(&mut directory, guest, friends(), |who| {
        source(who).map(|mut owner| { owner.friend = true; owner })
    }).unwrap();
    assert_eq!(&both[0][22..26], &2i32.to_le_bytes());
}

#[test]
fn my_houses_and_in_zone_vote_authority_do_not_follow_each_other() {
    let mut directory = Directory::new();
    for id in [41, 42] {
        handle(&mut directory, Viewer { visiting: Some(id), ..HOST }, publish(id), source).unwrap();
    }
    for (viewer, count) in [(HOST, 2), (GUEST, 0)] {
        let request = Request::Info { correlation: 7, owner: viewer.character, house: None };
        let (reply, _) = handle(&mut directory, viewer, request, source).unwrap();
        let info = CandidateInfoReply::decode(&reply[0]).unwrap();
        assert_eq!(info.candidates.len(), count);
        assert!(info.candidates.iter().all(|row| !row.can_vote));
    }
    for visiting in [None, Some(42), Some(41)] {
        let viewer = Viewer { visiting, ..GUEST };
        let (reply, _) = handle(&mut directory, viewer, probe(), source).unwrap();
        assert_eq!(candidate(&reply).can_vote, visiting == Some(41));
    }
}

#[test]
fn more_advances_through_visible_pages_and_search_is_not_just_page_one() {
    let mut directory = Directory::new();
    let owners = |guid| source(guid).map(|mut owner| {
        owner.open = (100..=201).map(|id| (id, 1)).collect();
        owner
    });
    for id in 100..=201 {
        handle(&mut directory, Viewer { visiting: Some(id), ..HOST }, publish(id), owners).unwrap();
    }
    let visible = |guid| owners(guid).map(|mut owner| {
        owner.open.remove(&105);
        owner
    });
    let mut previous = Vec::new();
    for (first, count) in [(100u64, 50), (151, 50), (201, 1), (100, 50)] {
        let request = Request::Browse { mode: Browse::Popular, previous };
        let (reply, _) = handle(&mut directory, GUEST, request, visible).unwrap();
        let packet = &reply[0];
        assert_eq!(&packet[22..26], &i32::to_le_bytes(count));
        assert_eq!(&packet[34..37], first.to_string().as_bytes());
        assert_eq!(&packet[packet.len() - 4..], &101i32.to_le_bytes());
        previous = (first..=201).filter(|&id| id != 105).take(count as usize).collect();
        previous.reverse();
    }
    let stale = Request::Browse { mode: Browse::New, previous };
    let (reply, _) = handle(&mut directory, GUEST, stale, visible).unwrap();
    assert_eq!(&reply[0][34..37], b"201");
    let query = Request::Search { query: "forest", correlation: 7 };
    let (reply, _) = handle(&mut directory, GUEST, query, visible).unwrap();
    assert_eq!(&reply[0][22..26], &101i32.to_le_bytes());
}

#[path = "../../../tests/common/round70_content.rs"]
#[allow(dead_code)]
mod round70_content;

#[path = "../../../tests/common/gateway_packets.rs"]
#[allow(dead_code)]
mod packets;

const TOGGLE: &[u8] = &[127, 0, 11, 0];
const PICKUP: &[u8] = &[127, 0, 4, 0];
const EDIT: &[u8] = &[127, 0, 6, 0, 1];

fn camera() -> [u8; 26] {
    let mut bytes = [0; 26];
    bytes[0] = 126;
    bytes
}

fn combined(table: &mut Table, index: usize, now: u64, children: &[&[u8]]) -> Vec<Vec<u8>> {
    let message = packets::bundle(&children.iter().map(|p| packets::wrap(p)).collect::<Vec<_>>());
    let server = &mut table.server;
    let key = table.keys[index];
    let mut session = server.sessions.remove(&key).unwrap();
    session.dispatch_message(&message, &server.options, now, &mut server.world,
        &mut server.membership, &mut server.sessions, None).unwrap();
    server.sessions.insert(key, session);
    table.drain(index, now)
}

fn text(value: &str) -> Vec<u8> {
    let mut bytes = (value.len() as u32).to_le_bytes().to_vec();
    bytes.extend(value.as_bytes());
    bytes
}

fn request(sub: u8, id: u64) -> Vec<u8> {
    let mut bytes = vec![174, 0, sub];
    bytes.extend(text("Housing"));
    bytes.extend(text(&id.to_string()));
    bytes
}

fn publication(id: u64) -> Vec<u8> {
    named_publication(id, "Tree House")
}

fn named_publication(id: u64, name: &str) -> Vec<u8> {
    let mut packet = request(6, id);
    packet.extend(text("Impostor"));
    packet.extend(text(name));
    packet.extend(1u64.to_le_bytes());
    packet.extend([0; 12]);
    packet
}

fn ballot(house: u64) -> Vec<u8> {
    let mut vote = request(8, house);
    vote.extend(text(""));
    vote.extend(text("2"));
    vote.extend(4f32.to_le_bytes());
    vote
}

fn visit(table: &mut Table, house: u64, index: usize, now: u64) -> Vec<Vec<u8>> {
    let packets = table.exchange_complete(index, &packets::enter_house(house), now);
    assert!(packets.iter().any(|p| p.starts_with(&[31, 0])));
    table.exchange_complete(index, &[13, 0], now + 10);
    table.exchange_complete(index, &[10, 0], now + 20)
}

fn leave(table: &mut Table, index: usize, now: u64) {
    let replies = table.exchange_complete(index, &[127, 0, 10, 0], now);
    assert!(replies.iter().any(|p| p.starts_with(&[31, 0])));
    table.exchange_complete(index, &[13, 0], now + 10);
    table.exchange_complete(index, &[10, 0], now + 20);
    let gateway = &table.server.sessions[&table.keys[index]].gateway;
    assert!(gateway.is_world_loaded());
    assert_eq!(gateway.visiting_house(), None);
}

fn starter_condo(table: &mut Table, index: usize, now: u64) -> u64 {
    table.exchange_complete(index, &[127, 0, 23, 0], now);
    let game = table.server.sessions[&table.keys[index]].gateway.gameplay().unwrap();
    let lots = game.own_house_lots();
    let lot = lots.iter().find(|lot| lot.name_id == 296).unwrap();
    assert_eq!(lot.property_id, 25);
    lot.lot_guid
}

/// Host and a stranger with no relationship or explicit visitor grant.
fn hosts(full_bag: bool, creative: bool) -> Option<(Table, u64)> {
    house_table(full_bag, creative, false)
}

fn housing_sessions(count: u64, full_bag: bool, creative: bool, legacy_plant: bool) -> Option<Table> {
    if !test_support::bin_test_target("housing_directory")
        || !round70_content::reference().join("manifest.json").is_file()
        || !round70_content::source().is_dir()
    {
        return None;
    }
    let scratch = Scratch::new("housing-directory-gateway");
    let content = test_support::repo_and_runtime_content(&scratch, &round70_content::source());
    if creative {
        fs::write(content.join("housing_settings.json"),
            r#"{"schema_version":1,"creative_catalog":true}"#).unwrap();
    }
    let players: Vec<_> = (1..=count).map(|guid| {
        let mut character = Gateway::reference_state(&round70_content::reference()).unwrap();
        character.guid = guid;
        character.zone_id = 0;
        let mut gameplay = Gameplay::load(&content, None).unwrap();
        gameplay.initialize_world(&character, 0).unwrap();
        if legacy_plant && guid == 1 {
            gameplay.handle_in_world(&[127, 0, 23, 0], &character, 1).unwrap();
            let mut saved = gameplay.state();
            let starter = saved.housing.as_mut().unwrap().lots.iter_mut().find(|lot| lot.name_id == 296).unwrap();
            let plant = &mut starter.fixtures[0];
            plant.fixture_definition_id = 4977;
            plant.transform.position = [88., 0., -31.];
            return (character, saved);
        }
        if full_bag && guid == 1 {
            gameplay.handle_in_world(&[127, 0, 23, 0], &character, 1).unwrap();
            let mut saved = gameplay.state();
            let bag = &mut saved.inventory;
            let chicken = bag.items.iter().rfind(|i| i.definition_id == 70_429).unwrap().clone();
            let mut id = bag.next_instance_id.unwrap();
            for _ in bag.bag_stacks()..osfr_tools::inventory::BAG_STACKS {
                let mut item = chicken.clone();
                item.id = i32::try_from(id).unwrap();
                bag.items.push(item);
                id += 1;
            }
            bag.next_instance_id = Some(id);
            return (character, saved);
        }
        (character, gameplay.state())
    }).collect();
    Some(Table::new(scratch, &content, &round70_content::reference(), &players).unwrap())
}

fn house_table(full_bag: bool, creative: bool, legacy_plant: bool) -> Option<(Table, u64)> {
    let mut table = housing_sessions(2, full_bag, creative, legacy_plant)?;
    register_house_players(&mut table);
    let house = starter_condo(&mut table, 0, 1000);
    Some((table, house))
}

fn register_house_players(table: &mut Table) {
    for (guid, first) in [(1, "Alice"), (2, "Bob"), (3, "Carol")].into_iter().take(table.keys.len()) {
        let identity = SocialIdentity {
            account_id: 10_000 + guid,
            character_guid: guid,
            name: SocialName::new(first, "Tester").unwrap(),
        };
        let world = &mut table.server.world;
        world.identities.insert(guid, identity.clone());
        world.social.register(SocialLists::new(identity).unwrap()).unwrap();
        world.social.login(guid).unwrap();
    }
}

#[test]
fn start_gate_challenges_only_group_members_already_near_the_gate() {
    use osfr_tools::housing_native::{FixtureItemList, FixtureUpdate};
    let Some((mut table, house)) = hosts(false, true) else { return };
    let loaded = visit(&mut table, house, 0, 1100);
    let row = loaded.iter().find(|p| p.starts_with(&[127, 0, 43, 0])).unwrap();
    let list = FixtureItemList::decode(&row[2..]).unwrap();
    let gate = list.items.iter().find(|r| r.item_definition_id == 10398).unwrap();
    table.send(0, EDIT, 1150);
    let mut actors = [0; 2];
    for (actor, (time, x)) in actors.iter_mut().zip([(1160, 88f32), (1170, 95f32)]) {
        let mut place = vec![127, 0, 2, 0];
        place.extend((gate.fixture_guid as u32).to_le_bytes());
        for val in [x, 0., -31., 1., 0., 0., 0., 0., 1.] { place.extend(val.to_le_bytes()); }
        let placed = table.exchange_complete(0, &place, time);
        let update = placed.iter().find(|p| p.starts_with(&[127, 0, 40, 0])).unwrap();
        *actor = FixtureUpdate::decode(&update[2..]).unwrap().instance.npc_guid;
    }
    assert_ne!(actors[0], actors[1]);
    table.send(0, &[127, 0, 6, 0, 0], 1180);
    table.send(0, &publication(house), 1200);
    let other = starter_condo(&mut table, 1, 1250);
    assert_ne!(other, house);
    visit(&mut table, house, 1, 1300);
    let click = packets::interact(actors[0]);
    let go = osfr_tools::chat::system("Go! Pass through the green checkpoint.");
    let challenge = osfr_tools::chat::system("Alice Tester started a group race!");
    let attempt = |table: &mut Table, now, lot, x, expected| {
        let position = [x, 0., -31.];
        table.exchange_complete(1, &packets::move_to(2, position), now);
        let guest = &table.server.sessions[&table.keys[1]].gateway;
        let host = &table.server.sessions[&table.keys[0]].gateway;
        assert!(guest.is_world_loaded() && host.is_world_loaded());
        assert_eq!(guest.visiting_house(), Some(lot));
        assert_eq!(guest.state().zone_id, host.state().zone_id);
        assert_eq!(guest.state().position, position);
        let started = table.exchange_complete(0, &click, now + 10);
        assert_eq!(started.iter().filter(|p| **p == go).count(), 1, "host at {now}");
        let replies = table.drain(1, now + 20);
        for message in [&challenge, &go] {
            assert_eq!(replies.iter().filter(|p| *p == message).count(), expected, "lot {lot}, x={x}, at {now}");
        }
    };
    attempt(&mut table, 1360, house, 93., 0); // ungrouped, in range
    let w = &mut table.server.world;
    let guest = w.social.profile(2).unwrap().name.clone();
    let invitations = w.social.invite_to_group(1, &guest, &IdentityLookup(&w.identities), 1420).unwrap();
    let popup = &invitations.iter().find(|m| m.recipient_guid == 2).unwrap().bytes;
    let at = popup.len() - 6 * 4;
    let token = u32::from_le_bytes(popup[at..at + 4].try_into().unwrap());
    w.social.respond_group_invite(2, token, true, 1430).unwrap();
    assert!(w.social.group_of(2).is_some());
    assert_eq!(w.social.group_of(1), w.social.group_of(2));
    visit(&mut table, other, 1, 1500);
    attempt(&mut table, 1600, other, 93., 0); // same scene, different instance
    visit(&mut table, house, 1, 1700);
    attempt(&mut table, 1800, house, 93.01, 0);
    attempt(&mut table, 1900, house, 93., 1);
    attempt(&mut table, 2000, house, 93., 0); // active runner
    eprintln!("DIRECTORY23_RACE item=10398 house={house} other={other} actors={actors:?} ungrouped=0 other=0 5.01m=0 5m=1 active=0");
}
fn save_house_players(table: &mut Table) -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    for &key in &table.keys {
        let session = table.server.sessions.get_mut(&key).unwrap();
        let path = character_state_path(&table.server.options.state, session.character_guid);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        save(&path, &session.gateway.snapshot()).unwrap();
        session.state_path = path.clone();
        paths.push(path);
    }
    paths
}

fn plant_clock(table: &mut Table, index: usize, hours: u64) {
    table.server.sessions.get_mut(&table.keys[index]).unwrap().gateway.gameplay_mut().unwrap()
        .set_event_clock(Some((1_700_000_000 + hours * 3600) * 1000));
}

fn fixture_models(packets: &[Vec<u8>]) -> BTreeMap<u64, i32> {
    packets.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| osfr_tools::startup_world::parse_add_npc(p).unwrap())
        .map(|npc| (npc.actor_id, npc.model_id)).collect()
}

#[test]
fn late_visitor_sees_owner_day_one_plant_not_guest_time_or_stock() {
    use osfr_tools::{consumable_effects::encode_temporary_appearance, housing_service::fixture_actor_guid};
    let Some((mut table, house)) = house_table(false, false, true) else { return };
    plant_clock(&mut table, 0, 0);
    let initial = fixture_models(&visit(&mut table, house, 0, 1100));
    let lot = table.server.sessions[&table.keys[0]].gateway.gameplay().unwrap().own_house_lot(house).unwrap();
    let actor = fixture_actor_guid(lot.fixtures.iter().find(|f| f.fixture_definition_id == 4977).unwrap().fixture_guid);
    assert_eq!(initial[&actor], 2173);
    table.send(0, &publication(house), 1200);
    let click = packets::interact(actor);
    for (hour, time, model) in [(0, 1300, 2173), (12, 1400, 2177), (24, 1500, 2166)] {
        plant_clock(&mut table, 0, hour);
        assert!(table.exchange_complete(0, &click, time).contains(&encode_temporary_appearance(model, actor)));
    }
    // The same validated canonical save must project the same model if the
    // owner signs off. Neither path may use the visitor's day-30 clock.
    save_house_players(&mut table);
    plant_clock(&mut table, 1, 720);
    let guest = &table.server.sessions[&table.keys[1]].gateway;
    let before = guest.snapshot().gameplay.unwrap().housing;
    let (lots, clocks) = house_visits::offline_lots(
        guest.gameplay().unwrap(), &table.server.options.state, 1, Some(house),
    ).unwrap();
    let plant = lots[0].fixtures.iter().find(|f| f.fixture_definition_id == 4977).unwrap();
    assert_eq!(clocks.visit_models(house, 1_700_000_000 + 86_400)[&plant.fixture_guid], 2166);
    // A busy owner may not be served from that valid save.
    table.server.world.trade_recovery.insert(1, table.server.options.state.clone());
    let denied = table.exchange_complete(1, &packets::enter_house(house), 1550);
    assert!(!denied.iter().any(|p| p.starts_with(&[31, 0])));
    assert!(denied.iter().any(|p| p.starts_with(&[127, 0, 46, 0])));
    table.server.world.trade_recovery.remove(&1);
    let late = fixture_models(&visit(&mut table, house, 1, 1600));
    assert_eq!(late[&actor], 2166);
    let mut ordinary = 0;
    for f in &lot.fixtures {
        let id = fixture_actor_guid(f.fixture_guid);
        if id != actor {
            assert_eq!(late[&id], initial[&id]);
            ordinary += 1;
        }
    }
    assert!(ordinary > 0);
    assert_eq!(table.server.sessions[&table.keys[1]].gateway.snapshot().gameplay.unwrap().housing, before);
    eprintln!("TIMED28 day1=2166 guest_hour=720 stock_unchanged={ordinary}");
}

#[test]
fn watering_refreshes_owner_and_other_viewer_only_after_commit() {
    use osfr_tools::{consumable_effects::encode_temporary_appearance, housing_service::fixture_actor_guid};
    let Some(mut table) = housing_sessions(3, false, false, true) else { return };
    register_house_players(&mut table);
    let house = starter_condo(&mut table, 0, 1000);
    save_house_players(&mut table);
    plant_clock(&mut table, 0, 0);
    visit(&mut table, house, 0, 1100);
    let lot = table.server.sessions[&table.keys[0]].gateway.gameplay().unwrap().own_house_lot(house).unwrap();
    let actor = fixture_actor_guid(lot.fixtures.iter().find(|f| f.fixture_definition_id == 4977).unwrap().fixture_guid);
    let click = packets::interact(actor);
    table.send(0, &publication(house), 1200);
    assert!(table.exchange_complete(0, &click, 1250).contains(&encode_temporary_appearance(2173, actor)));
    visit(&mut table, house, 1, 1300);
    visit(&mut table, house, 2, 1400);
    plant_clock(&mut table, 1, 12);
    let update = encode_temporary_appearance(2177, actor);
    let social = &mut table.server.world.social;
    for (a, b) in [(1,2), (2,1)] {
        let name = social.profile(b).unwrap().name.clone();
        social.profile_mut(a).unwrap().friends.insert(b, name);
    }
    table.server.world.trade_recovery.insert(1, table.server.options.state.clone());
    assert!(!table.exchange_complete(1, &click, 1500).contains(&update));
    for i in [0, 2] { assert!(!table.drain(i, 1510).contains(&update)); }
    table.server.world.trade_recovery.remove(&1);
    let credit = osfr_tools::chat::system("You watered a friend's Jackpot Plant and received 50 coins!");
    let reply = table.exchange_complete(1, &click, 1600);
    assert!(reply.contains(&credit) && reply.contains(&update));
    for i in [0, 2] {
        let seen = table.drain(i, 1610);
        assert!(seen.contains(&update), "viewer {i}");
        assert!(!seen.contains(&credit));
    }
    table.exchange_complete(1, &click, 1700);
    for i in [0, 2] { assert!(!table.drain(i, 1710).contains(&update)); }
    eprintln!("TIMED28 busy=denied water=2177 seen=owner+friend+observer replay=denied");
}

#[test]
fn friend_watering_commits_both_characters_and_cannot_be_replayed() {
    use osfr_tools::{game_store::read_snapshot, housing_service::fixture_actor_guid};
    let Some((mut table, house)) = house_table(false, false, true) else { return };
    let paths = save_house_players(&mut table);
    visit(&mut table, house, 0, 1100);
    let lot = table.server.sessions[&table.keys[0]].gateway.gameplay().unwrap().own_house_lot(house).unwrap();
    let plant = lot.fixtures.iter().find(|f| f.fixture_definition_id == 4977).unwrap();
    let click = packets::interact(fixture_actor_guid(plant.fixture_guid));
    table.send(0, &publication(house), 1200);
    visit(&mut table, house, 1, 1300);
    let states = || paths.iter().map(|path| read_snapshot(path).unwrap().gameplay.unwrap()).collect::<Vec<_>>();
    let old = states();
    table.exchange_complete(1, &click, 1400);
    assert_eq!(states()[1].inventory.coins, old[1].inventory.coins, "public does not mean friend");
    let social = &mut table.server.world.social;
    for (a, b) in [(1,2), (2,1)] {
        let name = social.profile(b).unwrap().name.clone();
        social.profile_mut(a).unwrap().friends.insert(b, name);
    }
    table.exchange_complete(1, &click, 1500);
    let after = states();
    assert_eq!(after[1].inventory.coins, old[1].inventory.coins + 50);
    for i in 0..2 {
        let state = after[i].housing.as_ref().unwrap();
        assert!(!state.timed.is_empty());
        assert_eq!(state.schema_version, 4);
        assert_eq!(table.server.sessions[&table.keys[i]].gateway.gameplay().unwrap().state().housing, after[i].housing);
        assert_eq!(read_snapshot(&paths[i].with_extension("json.last-good")).unwrap().gameplay.unwrap().housing, after[i].housing);
    }
    table.exchange_complete(1, &click, 1600);
    assert_eq!(states()[1].inventory.coins, after[1].inventory.coins);
}
#[test]
fn direct_login_can_find_and_enter_its_own_listed_condo_without_a_social_identity() {
    let Some((mut table, house)) = hosts(false, false) else { return };
    let owner_name = |table: &Table| {
        let server = &table.server;
        let me = &server.sessions[&table.keys[0]];
        let lookup = resolve(me, me.gateway.gameplay().unwrap(), &server.options, &server.world, &server.sessions);
        lookup(1).map(|owner| owner.name)
    };
    assert_eq!(owner_name(&table).as_deref(), Some("Alice Tester"));
    let me = table.server.sessions.get_mut(&table.keys[0]).unwrap();
    me.account_guid = me.character_guid;
    let avatar = me.gateway.gameplay().unwrap().session_avatar_name().to_owned();
    assert!(!avatar.is_empty());
    assert_eq!(owner_name(&table), None, "a conflicting social record cannot fall back");
    table.server.world.identities.remove(&1);
    table.server.options.identity = Some(table.server.options.state.with_extension("identity"));
    assert_eq!(owner_name(&table), None, "a configured identity is required");
    table.server.options.identity = None;
    assert_eq!(owner_name(&table), Some(avatar.clone()));
    let listing = Listing {
        owner: 1, account: 1, property: 25, published: 1, name: "Wilds Studio".into(),
        keywords: "wilds".into(), description: "Model home".into(), votes: BTreeMap::new(),
    };
    let mut search = vec![174, 0, 12];
    search.extend(17u64.to_le_bytes());
    search.extend(text("Housing"));
    search.extend(text("wilds"));
    let page = |packets: Vec<Vec<u8>>| packets.into_iter().find(|p| p.starts_with(&[174, 0, 13])).unwrap();
    let empty = page(table.send(0, &search, 1200));
    assert_eq!(&empty[22..26], &[0; 4]);
    let mut seed = BTreeMap::from([(house, listing)]);
    for (now, owner, account, property) in [(4100, 2, 1, 25), (7100, 1, 9, 25), (10100, 1, 1, 34)] {
        let row = seed.get_mut(&house).unwrap();
        (row.owner, row.account, row.property) = (owner, account, property);
        persist(&table.server.options.state, &seed).unwrap();
        assert_eq!(page(table.send(0, &search, now)), empty);
    }
    seed.get_mut(&house).unwrap().property = 25;
    persist(&table.server.options.state, &seed).unwrap();
    let rows = table.send(0, &search, 13100);
    let page = rows.iter().find(|p| p.starts_with(&[174, 0, 13])).unwrap();
    for field in [avatar.as_str(), "Wilds Studio", "condo_lot"] {
        let expected = text(field);
        assert!(page.windows(expected.len()).any(|part| part == expected));
    }
    let loaded = visit(&mut table, house, 0, 13200);
    let zone = loaded.iter().find(|p| p.starts_with(&[127, 0, 45, 0])).unwrap();
    let entry = osfr_tools::housing_native::ZoneData::decode(&zone[2..]).unwrap().instance;
    assert_eq!(entry.house_name, "Wilds Studio");
    assert!(!entry.can_vote);
    let other = table.send(1, &search, 13300);
    assert!(other.iter().any(|p| *p == empty));
}

#[test]
fn direct_solo_publishes_finds_visits_and_removes_own_condo() {
    let Some(mut table) = housing_sessions(1, false, false, false) else { return };
    let me = table.server.sessions.get_mut(&table.keys[0]).unwrap();
    me.account_guid = me.character_guid;
    assert!(me.social_identity.is_none() && table.server.world.identities.is_empty());
    assert!(table.server.options.account_store.is_none() && table.server.options.identity.is_none());
    let avatar = me.gateway.gameplay().unwrap().session_avatar_name().to_owned();
    assert!(!avatar.is_empty());
    let house = starter_condo(&mut table, 0, 1000);
    visit(&mut table, house, 0, 1100);
    assert!(load(&table.server.options.state).unwrap().is_empty());
    let published = candidate(&table.send(0, &publication(house), 1200));
    assert_eq!(published.candidate_id, house.to_string());
    assert_eq!(published.owner_name, avatar);
    assert_eq!(published.house_name, "Tree House");
    assert!(published.has_rating && !published.can_vote);
    let ledger = load(&table.server.options.state).unwrap();
    let row = &ledger[&house];
    assert_eq!((row.owner, row.account, row.property), (1, 1, 25));
    assert_eq!(row.name, published.house_name);
    leave(&mut table, 0, 1300);

    let search = |table: &mut Table, now, correlation: u64, listed: Option<bool>| {
        let mut query = vec![174, 0, 12];
        query.extend(correlation.to_le_bytes());
        query.extend(text("Housing"));
        query.extend(text("tReE hOu"));
        let replies = table.exchange_complete(0, &query, now);
        let mut pages = replies.iter().filter(|p| p.starts_with(&[174, 0, 13]));
        if let Some(listed) = listed {
            let mut expected = vec![174, 0, 13];
            expected.extend(correlation.to_le_bytes());
            expected.extend(text("Housing"));
            expected.extend(i32::from(listed).to_le_bytes());
            if listed {
                expected.extend(text(&house.to_string()));
                expected.extend(text(&avatar));
                expected.extend(text("Tree House"));
                expected.extend(1u64.to_le_bytes());
                expected.extend(text("condo_lot"));
                expected.extend([0; 16]); // empty keywords/description, zero rating/votes
            }
            assert_eq!(pages.next(), Some(&expected));
        }
        assert!(pages.next().is_none(), "unexpected search response at {now}");
    };
    search(&mut table, 1400, 17, Some(true));
    search(&mut table, 3899, 18, None);
    search(&mut table, 3900, 19, Some(true));
    let loaded = visit(&mut table, house, 0, 4000);
    let zone = loaded.iter().find(|p| p.starts_with(&[127, 0, 45, 0])).unwrap();
    let entry = osfr_tools::housing_native::ZoneData::decode(&zone[2..]).unwrap().instance;
    assert_eq!(entry.instance_guid, house);
    assert_eq!(entry.owner_name, avatar);
    assert_eq!(entry.house_name, published.house_name);
    assert!(entry.has_rating && !entry.can_vote);
    let removed = candidate(&table.send(0, &request(7, house), 4100));
    assert_eq!(removed.candidate_id, published.candidate_id);
    assert!(!removed.has_rating);
    assert!(load(&table.server.options.state).unwrap().is_empty());
    search(&mut table, 6400, 20, Some(false));
    eprintln!("DIRECTORY23_SOLO house={house} property=25 preview=condo_lot 2499ms=suppressed 2500ms=listed visited=1 removed=1 fresh_rows=0");
}

#[test]
fn retained_guest_selection_checks_current_publication_not_the_last_search() {
    let Some((mut table, house)) = hosts(false, false) else { return };
    visit(&mut table, house, 0, 1100);
    assert!(candidate(&table.send(0, &publication(house), 1200)).has_rating);

    let search = |table: &mut Table, now: u64, query: &str, hit: bool| {
        let mut request = vec![174, 0, 12];
        request.extend(now.to_le_bytes());
        request.extend(text("Housing"));
        request.extend(text(query));
        let replies = table.exchange_complete(1, &request, now);
        let mut pages = replies.iter().filter(|p| p.starts_with(&[174, 0, 13]));
        let mut expected = vec![174, 0, 13];
        expected.extend(now.to_le_bytes());
        expected.extend(text("Housing"));
        expected.extend(i32::from(hit).to_le_bytes());
        if hit {
            expected.extend(text(&house.to_string()));
            expected.extend(text("Alice Tester"));
            expected.extend(text("Tree House"));
            expected.extend(1u64.to_le_bytes());
            expected.extend(text("condo_lot"));
            expected.extend([0; 16]);
        }
        assert_eq!(pages.next(), Some(&expected), "search {query} at {now}");
        assert!(pages.next().is_none());
    };
    let enter = |table: &mut Table, now, title: &str| {
        let loaded = visit(table, house, 1, now);
        let packet = loaded.iter().find(|p| p.starts_with(&[127, 0, 45, 0])).unwrap();
        let row = osfr_tools::housing_native::ZoneData::decode(&packet[2..]).unwrap().instance;
        assert_eq!(row.instance_guid, house);
        assert_eq!(row.house_name, title);
        assert!(row.has_rating && row.can_vote);
    };

    // The movie can retain a previous selection. Enter contains the lot GUID, not a query.
    search(&mut table, 1300, "tReE", true);
    search(&mut table, 3800, "lantern", false);
    enter(&mut table, 3900, "Tree House");
    leave(&mut table, 1, 4000);
    search(&mut table, 6300, "tree", true);
    enter(&mut table, 6400, "Tree House");
    leave(&mut table, 1, 6500);

    assert!(!candidate(&table.send(0, &request(7, house), 6600)).has_rating);
    let refused = table.exchange_complete(1, &packets::enter_house(house), 6700);
    assert!(refused.iter().any(|p| p.starts_with(&[127, 0, 46, 0])));
    assert!(!refused.iter().any(|p| p.starts_with(&[31, 0])));
    assert_eq!(table.server.sessions[&table.keys[1]].gateway.visiting_house(), None);

    let relisted = named_publication(house, "Wilds Lantern");
    assert!(candidate(&table.send(0, &relisted, 6800)).has_rating);
    search(&mut table, 8800, "tree", false);
    enter(&mut table, 8900, "Wilds Lantern");
    eprintln!("SELECTION25 house={house} hit=1 miss=0 retained=public rehit=1 visit=1 removed=127/46 relisted=Wilds-Lantern");
}

#[test]
fn housing_directory_gateway_visits_get_the_vote_panel_and_old_links_stop_working() {
    let Some((mut table, house)) = hosts(false, false) else { return };
    let game = table.server.sessions[&table.keys[0]].gateway.gameplay().unwrap();
    let farm = game.own_house_lots().iter().find(|lot| lot.property_id == 34).unwrap().lot_guid;
    visit(&mut table, house, 0, 1100);
    table.send(0, TOGGLE, 1160);
    table.send(0, &publication(house), 1180);
    assert_eq!(owner(&table.server.options.state, house), None);
    let position = table.server.sessions[&table.keys[0]].gateway.state().position;
    table.send(0, &packets::move_to(1, position), 1190);
    let replies = table.send(0, TOGGLE, 1200);
    assert_eq!(candidate(&replies).owner_name, "Alice Tester");
    let loaded = visit(&mut table, house, 1, 1300);
    let packet = loaded.iter().find(|p| p.starts_with(&[127, 0, 45, 0])).unwrap();
    let row = osfr_tools::housing_native::ZoneData::decode(&packet[2..]).unwrap().instance;
    assert_eq!(row.house_name, "Tree House");
    assert!(row.can_vote);
    let accepted = candidate(&table.send(1, &ballot(house), 1400));
    assert_eq!((accepted.rating, accepted.votes, accepted.can_vote), (4.0, 1, false));
    table.send(1, &request(7, house), 1450);
    assert_eq!(owner(&table.server.options.state, house), Some(1));
    leave(&mut table, 1, 1460);
    assert!(!candidate(&table.send(0, &request(7, house), 1500)).has_rating);
    assert_eq!(owner(&table.server.options.state, house), None);
    let refused = table.exchange_complete(1, &packets::enter_house(house), 1600);
    assert!(refused.iter().any(|p| p.starts_with(&[127, 0, 46, 0])));
    assert!(!refused.iter().any(|p| p.starts_with(&[31, 0])));
    assert_eq!(table.server.sessions[&table.keys[1]].gateway.visiting_house(), None);

    assert_eq!(candidate(&table.send(0, &publication(house), 1620)).votes, 0);
    table.send(0, &[127, 0, 4, 0], 1625);
    assert_eq!(owner(&table.server.options.state, house), Some(1), "refused pickup keeps listing");
    table.send(0, &[127, 0, 6, 0, 1], 1630);
    assert!(!candidate(&table.send(0, &[127, 0, 4, 0], 1640)).has_rating);
    assert_eq!(owner(&table.server.options.state, house), None);
    let retry = table.send(0, &request(7, house), 1660);
    assert!(!retry.iter().any(|p| p.starts_with(&[174, 0, 17])));

    visit(&mut table, farm, 0, 1700);
    let gateway = &table.server.sessions[&table.keys[0]].gateway;
    assert_eq!(gateway.visiting_house(), Some(farm));
    assert!(gateway.gameplay().unwrap().own_house_lot(farm).unwrap().farm.is_some());
    table.send(0, &publication(farm), 1800);
    assert_eq!(owner(&table.server.options.state, farm), None);
    eprintln!("DIRECTORY23_GUEST house={house} vote=4 guest_remove=denied owner_remove=accepted stale=127/46 transition=0");
}

#[test]
fn expired_or_cancelled_publication_does_not_follow_a_later_unlock() {
    let Some((mut table, house)) = hosts(false, false) else { return };
    visit(&mut table, house, 0, 1100);
    table.send(0, TOGGLE, 1200);
    table.send(0, &publication(house), 1210);
    let position = table.server.sessions[&table.keys[0]].gateway.state().position;
    table.send(0, &packets::move_to(1, position), 1300);
    table.send(0, TOGGLE, 3211);
    assert_eq!(owner(&table.server.options.state, house), None);
    table.send(0, TOGGLE, 3300);
    table.send(0, &publication(house), 3310);
    table.send(0, &request(7, house), 3320);
    table.send(0, TOGGLE, 3330);
    assert_eq!(owner(&table.server.options.state, house), None);
}

#[test]
fn refused_pickup_keeps_the_furniture_bag_listing_and_votes_for_both_native_deliveries() {
    for full in [false, true] {
        let Some((mut table, house)) = hosts(full, false) else { return };
        visit(&mut table, house, 0, 1100);
        table.send(0, &publication(house), 1200);
        visit(&mut table, house, 1, 1300);
        assert_eq!(candidate(&table.send(1, &ballot(house), 1400)).votes, 1);
        if full {
            table.send(0, EDIT, 1410);
        }
        let host = &table.server.sessions[&table.keys[0]].gateway;
        let game = host.gameplay().unwrap();
        assert_eq!(game.visit_catalog().unwrap().editing(), full);
        assert!(!game.own_house_lot(house).unwrap().fixtures.is_empty());
        let before = host.snapshot().gameplay.unwrap();
        if full {
            assert!(before.inventory.bag_stacks() >= osfr_tools::inventory::BAG_STACKS);
        }
        let state = table.server.options.state.clone();
        let directory = fs::read(path(&state)).unwrap();
        let remove = request(7, house);
        for bundled in [false, true] {
            let reply = if bundled {
                combined(&mut table, 0, 1500, &[PICKUP, &remove])
            } else {
                let mut replies = table.send(0, PICKUP, 1440);
                replies.extend(table.send(0, &remove, 1450));
                replies
            };
            assert!(reply.iter().any(|p| p.starts_with(&[15, 0])), "pickup denial");
            assert!(!reply.iter().any(|p| p.starts_with(&[174, 0, 17])));
            let after = table.server.sessions[&table.keys[0]].gateway.snapshot().gameplay.unwrap();
            assert_eq!(before.inventory, after.inventory);
            assert_eq!(before.housing, after.housing);
            assert_eq!(fs::read(path(&state)).unwrap(), directory);
        }
        assert!(!candidate(&table.send(0, &remove, 1510)).has_rating, "a new removal still works");
    }
}

#[test]
fn ordered_directory_children_commit_and_roll_back_with_the_gameplay_bundle() {
    let Some((mut table, house)) = hosts(false, false) else { return };
    visit(&mut table, house, 0, 1100);
    let state = table.server.options.state.clone();
    let publish = publication(house);
    let mut info = request(16, house);
    info.extend(1u64.to_le_bytes());
    info.extend(123u64.to_le_bytes());
    let mut browse = vec![174, 0, 3];
    browse.extend(text("Housing"));
    browse.extend([0; 8]);
    let camera = camera();
    // Leaving clears Ready. A stale camera may be ignored during opening, but
    // Loaded without Ready must refuse the entire transaction in every scene.
    let loaded = [10, 0];
    let leave = [127, 0, 10, 0];
    table.send(0, TOGGLE, 1200);
    let denied = combined(&mut table, 0, 1220, &[&publish, &camera, TOGGLE, &info, &browse, &leave, &loaded]);
    assert!(!denied.iter().any(|p| p.starts_with(&[174, 0])));
    assert_eq!(owner(&state, house), None);
    assert!(table.server.sessions[&table.keys[0]].gateway.gameplay().unwrap().own_house_lot(house).unwrap().locked);
    let replies = combined(&mut table, 0, 1240, &[&publish, &camera, TOGGLE, &camera, &info, &browse]);
    assert_eq!(owner(&state, house), Some(1));
    let rows: Vec<_> = replies.iter().filter_map(|p| CandidateInfoReply::decode(p)).collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].correlation, 123);
    assert_eq!(rows[1].candidates[0].house_name, "Tree House");
    let page = replies.iter().find(|p| p.starts_with(&[174, 0, 5])).unwrap();
    assert_eq!(&page[22..26], &1i32.to_le_bytes());

    visit(&mut table, house, 1, 1300);
    let vote = ballot(house);
    let denied = combined(&mut table, 1, 1400, &[&info, &camera, &vote, &browse, &leave, &loaded]);
    assert!(!denied.iter().any(|p| p.starts_with(&[174, 0])));
    assert!(load(&state).unwrap()[&house].votes.is_empty());
    let replies = combined(&mut table, 1, 1410, &[&info, &camera, &vote, &camera, &info, &browse]);
    assert!(replies.contains(&vote_reply(2, true)));
    let votes: Vec<_> = replies.iter().filter_map(|p| CandidateInfoReply::decode(p))
        .map(|info| info.candidates[0].votes).collect();
    assert_eq!(votes, [0, 1, 1]);
    assert_eq!(load(&state).unwrap()[&house].votes[&10_002], 4);
    table.send(0, EDIT, 1450);
    combined(&mut table, 0, 1460, &[PICKUP, &camera, &request(7, house), &leave, &loaded]);
    assert_eq!(load(&state).unwrap()[&house].votes[&10_002], 4);
    let replies = combined(&mut table, 0, 1470, &[PICKUP, &camera, &request(7, house)]);
    assert!(!candidate(&replies).has_rating);
    assert_eq!(owner(&state, house), None);
}

#[test]
fn withdrawn_visit_retires_interactive_actors_without_refreshing_the_pass() {
    use osfr_tools::housing_native::{FixtureItemList, FixtureUpdate};
    use osfr_tools::housing_service::{FixtureActor, fixture_actor_guid};

    let Some((mut table, house)) = hosts(false, true) else { return };
    let loaded = visit(&mut table, house, 0, 1100);
    let list = loaded.iter().find(|p| p.starts_with(&[127, 0, 43, 0])).unwrap();
    let list = FixtureItemList::decode(&list[2..]).unwrap();
    let lamp = list.items.iter().find(|item| item.item_definition_id == 36_196).unwrap();
    table.send(0, EDIT, 1150);
    let mut place = vec![127, 0, 2, 0];
    place.extend(u32::try_from(lamp.fixture_guid).unwrap().to_le_bytes());
    let position = [100f32, 0., -30.];
    for value in position.into_iter().chain([1., 0., 0., 0., 0., 1.]) {
        place.extend(value.to_le_bytes());
    }
    let placed = table.exchange_complete(0, &place, 1160);
    let update = placed.iter().find(|p| p.starts_with(&[127, 0, 40, 0])).unwrap();
    let fixture = FixtureUpdate::decode(&update[2..]).unwrap().instance.guid;
    let actor = fixture_actor_guid(fixture);
    table.send(0, &publication(house), 1200);
    visit(&mut table, house, 1, 1300);
    // Keep the click at the same in-range pose on both sides of the actual owner commit.
    let click = |table: &Table| {
        let mut guest = table.server.sessions[&table.keys[1]].gateway.clone();
        let mut at = guest.state().clone();
        at.position = position;
        guest.gameplay_mut().unwrap().handle_in_world(&packets::interact(actor), &at, 1600)
            .unwrap().replies
    };
    let lit = osfr_tools::encounter::animation(actor, 2100, true);
    assert!(click(&table).contains(&lit));
    assert!(!candidate(&table.send(0, PICKUP, 1400)).has_rating);
    let removed = table.drain(1, 1410);
    assert!(removed.contains(&FixtureActor::Remove(actor).encode_inner().unwrap()));
    let guest = table.server.sessions[&table.keys[1]].gateway.gameplay().unwrap();
    assert!(guest.visit_catalog().unwrap().lot(house).unwrap().fixtures.is_empty());
    assert!(!click(&table).contains(&lit));
    let refused = table.exchange_complete(1, &packets::enter_house(house), 1700);
    assert!(refused.iter().any(|p| p.starts_with(&[127, 0, 46, 0])));
}

#[cfg(windows)]
#[test]
fn denied_directory_replacement_neither_unlocks_nor_empties_a_saved_lot() {
    use std::os::windows::fs::OpenOptionsExt;
    use osfr_tools::game_store::read_snapshot;

    let Some((mut table, house)) = hosts(false, false) else { return };
    visit(&mut table, house, 0, 1100);
    let state = table.server.options.state.clone();
    let character = table.server.sessions[&table.keys[0]].state_path.clone();
    persist(&state, &Directory::new()).unwrap();
    let deny = |table: &mut Table, inner: &[u8], now| {
        let before = read_snapshot(&character).unwrap();
        let live = table.server.sessions[&table.keys[0]].gateway.snapshot();
        let ledger = fs::read(path(&state)).unwrap();
        // Read access succeeds, but FILE_SHARE_DELETE is absent during the atomic rename.
        let reader = fs::OpenOptions::new().read(true).share_mode(3).open(path(&state)).unwrap();
        let replies = table.send(0, inner, now);
        drop(reader);
        assert!(!replies.iter().any(|p| p.starts_with(&[174, 0])
            || p.starts_with(&[127, 0, 41, 0]) || p.starts_with(&[127, 0, 44, 0])));
        assert_eq!(read_snapshot(&character).unwrap(), before);
        assert_eq!(table.server.sessions[&table.keys[0]].gateway.snapshot(), live);
        assert_eq!(fs::read(path(&state)).unwrap(), ledger);
        assert!(!journal(&state).exists());
    };
    table.send(0, TOGGLE, 1200);
    table.send(0, &publication(house), 1210);
    deny(&mut table, TOGGLE, 1220);
    assert!(load(&state).unwrap().is_empty());
    assert!(candidate(&table.send(0, TOGGLE, 1230)).has_rating);
    visit(&mut table, house, 1, 1300);
    table.send(1, &ballot(house), 1350);
    table.send(0, EDIT, 1400);
    deny(&mut table, PICKUP, 1410);
    table.send(0, &request(7, house), 1420);
    assert_eq!(load(&state).unwrap()[&house].votes[&10_002], 4);
    assert!(!candidate(&table.send(0, PICKUP, 1430)).has_rating);
}

#[test]
fn character_failure_and_interrupted_house_commits_restore_only_unfinished_writes() {
    let scratch = Scratch::new("house-rollback");
    let state = scratch.state();
    let options = test_support::options(state.clone());
    let mut saved = osfr_tools::game_store::Snapshot {
        character: CharacterState { guid: 1, zone_id: 0, position: [1., 2., 3.], rotation: [0., 0., 1.] },
        gameplay: None, pets: None,
    };
    save(&state, &saved).unwrap();
    let mut listings = Directory::new();
    handle(&mut listings, HOST, publish(41), source).unwrap();
    handle(&mut listings, GUEST, vote(2, 4), source).unwrap();
    let publish = Write { state: state.clone(), listings };
    publish.begin(1, &state, true).unwrap();
    recover(&options).unwrap();
    assert!(!path(&state).exists(), "an interrupted first publication is undone");
    persist(&state, &publish.listings).unwrap();
    let withdraw = || Write { state: state.clone(), listings: Directory::new() };
    let before = fs::read(&state).unwrap();
    let mut invalid = saved.clone();
    invalid.character.position[0] = f32::NAN;
    assert!(withdraw().commit(1, &state, true, || save(&state, &invalid)).is_err());
    assert_eq!(fs::read(&state).unwrap(), before);
    assert_eq!(load(&state).unwrap()[&41].votes[&102], 4);
    withdraw().begin(1, &state, true).unwrap();
    recover(&options).unwrap();
    assert_eq!(load(&state).unwrap()[&41].votes[&102], 4);
    withdraw().begin(1, &state, true).unwrap();
    saved.character.position[0] = 5.;
    save(&state, &saved).unwrap();
    recover(&options).unwrap();
    assert!(load(&state).unwrap().is_empty());
    assert_eq!(osfr_tools::game_store::read_snapshot(&state).unwrap(), saved);
}
