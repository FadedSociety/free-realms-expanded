use super::*;
use osfr_tools::{boombox::Boomboxes, players::{InterestPolicy, PlayerRegistry, SessionId, ZoneInstance}};

#[path = "../common/gateway_packets.rs"]
#[allow(dead_code)]
mod packets;

fn click(actor: u64) -> Vec<u8> {
    let mut p = vec![26, 0, 8, 0];
    p.extend(actor.to_le_bytes());
    p.push(0);
    p
}

fn select(actor: u64, index: i32) -> Vec<u8> {
    let mut p = vec![26, 0, 10, 0];
    p.extend(actor.to_le_bytes());
    p.extend(index.to_le_bytes());
    p
}

fn here() -> CharacterState {
    CharacterState { zone_id: 25, position: [100., 0., -30.], ..character() }
}

fn install(game: &mut Gameplay, list: &FixtureItemList, item: i32) -> u64 {
    let selector = selector_of(list, item);
    let placed = game.handle_in_world(&place(selector), &here(), 5_000).unwrap();
    fixture_actor_guid(updates(&placed.replies)[0].instance.guid)
}

fn content() -> Content {
    let content = Content::with_catalog(true);
    fs::copy(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content/boomboxes.json"),
        content.0.join("boomboxes.json")).unwrap();
    content
}

fn audience(house: u64) -> (ZoneInstance, PlayerRegistry) {
    let zone = ZoneInstance { zone_id: 25, instance_id: house };
    let mut players = PlayerRegistry::new(InterestPolicy::new(80., 16).unwrap());
    for i in 1..=3 {
        let mut seen = zone;
        if i == 3 { seen.instance_id += 1; }
        players.join(SessionId(i), 100 + i, i, seen, here().position, 0.).unwrap();
    }
    (zone, players)
}

#[test]
fn clicking_the_shipped_variants_animates_the_placed_actor_for_owner_and_viewers() {
    use osfr_tools::encounter::animation;
    let content = content();
    let mut game = content.game();
    let (_, list) = decorating_with_list(&mut game);
    // (item, activation, subsequent click, base loop rather than one-shot).
    let mut cases = Vec::new();
    let mut add = |item, first, second, looping| {
        cases.push((item, install(&mut game, &list, item), first, second, looping));
    };
    for item in (36339..=36348).chain([911154, 911155]) { add(item, 2001, 2002, false); }
    for item in [2763, 15596, 15610, 16195, 16910, 36142, 36143, 36168, 36169, 36190, 36196, 36197, 36206, 36207] {
        add(item, 2100, 1, true);
    }
    for item in [15600, 15605, 36161, 36177] { add(item, 5, 2, true); }
    for item in [1179, 16893] { add(item, 2100, 2110, true); }
    for item in 911021..=911024 { add(item, 2110, 2100, true); }
    for item in [225, 2710, 2711, 16885, 911072] { add(item, 2001, 2002, false); }
    for item in [2737, 3018, 9046, 14305, 14306, 14307, 15613, 16848, 16905, 16908, 16909, 18096,
        18121, 18131, 18136, 36109, 36149, 36153, 36195, 36201, 36205, 10472, 16838, 16839,
        17753, 17755, 18128, 18132, 18133, 22941, 22943, 78582, 78583, 911029, 911037,
        2706, 16894, 16904, 36108, 911273].into_iter().chain(911073..=911080) {
        add(item, 2001, 2001, false);
    }
    game.handle_in_world(&edit(false), &here(), 5_001).unwrap();
    let mut now = 6_000;
    for (item, actor, first, second, looping) in cases {
        for anim in [first, second] {
            now += 1_000;
            let out = game.handle_in_world(&click(actor), &here(), now).unwrap();
            let expected = animation(actor, anim, looping);
            assert!(out.replies.contains(&expected), "owner: {item} slot {anim}");
            let lot = game.take_house_switch_change().unwrap();
            assert_eq!(out.nearby.iter().chain(&lot).filter(|p| **p == expected).count(), 1,
                "guest: {item} slot {anim}");
        }
    }
}

#[test]
fn tiki_torches_share_the_actor_loop_without_an_extra_lamp_effect() {
    use osfr_tools::encounter::animation;
    let content = content();
    let mut host = content.game();
    let (house, list) = decorating_with_list(&mut host);
    let torches = [16912, 36200].map(|item| (item, install(&mut host, &list, item)));
    assert_ne!(torches[0].1, torches[1].1);
    host.handle_in_world(&edit(false), &here(), 5_100).unwrap();
    let mut guest = content.game();
    assert!(guest.admit_foreign_lot(host.own_house_lot(house).unwrap(), VISITOR));
    guest.handle_in_world(&enter(house), &visitor(), 6_000).unwrap();
    let at = CharacterState { guid: VISITOR, ..here() };
    guest.initialize_world(&at, 6_100).unwrap();

    for (i, (item, actor)) in torches.into_iter().enumerate() {
        let now = 7_000 + i as u64 * 2_000;
        let on = guest.handle_in_world(&click(actor), &at, now).unwrap();
        assert_eq!(on.replies, [animation(actor, 2100, true)], "guest on: {item}");
        assert!(on.nearby.is_empty());
        assert_eq!(guest.take_house_switch_change().unwrap(), on.replies);
        assert_eq!(host.sync_house_switches(&guest, true), on.replies);

        let off = host.handle_in_world(&click(actor), &here(), now + 1_000).unwrap();
        assert_eq!(off.replies, [animation(actor, 1, true)], "owner off: {item}");
        assert!(off.nearby.is_empty());
        assert_eq!(host.take_house_switch_change().unwrap(), off.replies);
        assert!(guest.sync_house_switches(&host, true).is_empty());
        eprintln!("TORCH24 item={item} actor={actor} guest=2100 owner_replay=2100 owner=1 guest_replay=empty");
    }
}

#[test]
fn visiting_players_can_use_lights_and_music_only_in_a_loaded_lot_within_reach() {
    let content = content();
    let mut host = content.game();
    let (house, list) = decorating_with_list(&mut host);
    let lamp = install(&mut host, &list, 36196);
    let stereo = install(&mut host, &list, 16911);
    let mut guest = content.game();
    assert!(guest.admit_foreign_lot(host.own_house_lot(house).unwrap(), VISITOR));
    guest.handle_in_world(&enter(house), &visitor(), 6_000).unwrap();
    let mut at = CharacterState { guid: VISITOR, ..here() };
    let menu = |out: osfr_tools::gameplay::Outcome| out.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0]));
    assert!(!menu(guest.handle_in_world(&click(stereo), &at, 6_100).unwrap()));
    guest.initialize_world(&at, 6_200).unwrap();
    at.position[0] += 6.;
    assert!(!menu(guest.handle_in_world(&click(stereo), &at, 6_300).unwrap()));
    at.position[0] -= 6.;
    assert!(menu(guest.handle_in_world(&click(stereo), &at, 6_400).unwrap()));
    guest.handle_in_world(&select(stereo, 1), &at, 6_500).unwrap();
    assert!(guest.take_fixture_music().is_some());
    let lit = guest.handle_in_world(&click(lamp), &at, 6_600).unwrap();
    let changes = guest.take_house_switch_change().unwrap();
    assert!(changes.contains(&osfr_tools::encounter::animation(lamp, 2100, true)));
    assert!(changes.iter().all(|p| lit.replies.contains(p) && !lit.nearby.contains(p)));
    assert!(guest.take_house_switch_change().is_none());
    assert_eq!(host.sync_house_switches(&guest, true), changes);
    host.handle_in_world(&edit(false), &here(), 6_700).unwrap();
    let off = host.handle_in_world(&click(lamp), &here(), 6_800).unwrap();
    let changes = host.take_house_switch_change().unwrap();
    assert!(changes.contains(&osfr_tools::encounter::animation(lamp, 1, true)));
    assert!(changes.iter().all(|p| off.replies.contains(p) && !off.nearby.contains(p)));
    assert!(guest.sync_house_switches(&host, true).is_empty());
    assert!(guest.state().housing.is_none());
}

#[test]
fn lot_switches_share_ordered_transitions_and_pickup_resets_without_replaying_shots() {
    use osfr_tools::encounter::animation;
    let content = content();
    let mut host = content.game();
    let (house, list) = decorating_with_list(&mut host);
    let door = install(&mut host, &list, 36344);
    let head = install(&mut host, &list, 16904);
    let guid = standing(&host).into_iter().find(|f| fixture_actor_guid(f.fixture_guid) == head)
        .unwrap().fixture_guid;
    let mut guest = content.game();
    assert!(guest.admit_foreign_lot(host.own_house_lot(house).unwrap(), VISITOR));
    guest.handle_in_world(&enter(house), &visitor(), 6_000).unwrap();
    let at = CharacterState { guid: VISITOR, ..here() };
    guest.initialize_world(&at, 6_100).unwrap();
    let open = guest.handle_in_world(&click(door), &at, 6_200).unwrap();
    let big = guest.handle_in_world(&click(head), &at, 6_300).unwrap();
    let size = |value: u8| vec![127, 0, 50, 0, value, 0, 0, 0];
    let changes = guest.take_house_switch_change().unwrap();
    assert_eq!(changes, [open.replies, big.replies].concat());
    assert!(changes.contains(&animation(door, 2001, false)));
    assert!(changes.contains(&size(32)));
    assert!(changes.iter().all(|p| !open.nearby.contains(p) && !big.nearby.contains(p)));
    let replay = host.sync_house_switches(&guest, true);
    assert!(replay.contains(&animation(door, 2100, true)));
    assert!(replay.contains(&size(32)));
    assert!(!replay.contains(&animation(door, 2001, false)));
    let removed = host.handle_in_world(&pickup(guid), &here(), 6_400).unwrap();
    assert!(removed.replies.contains(&size(10)));
    assert!(!removed.nearby.contains(&size(10)));
    assert_eq!(host.take_house_switch_change().unwrap(), [size(10)]);
    assert!(!guest.sync_house_switches(&host, true).contains(&size(32)));
}

#[test]
fn guest_domino_wave_keeps_ticking_for_decorator_but_skips_a_moved_link() {
    use osfr_tools::encounter::animation;
    let content = content();
    let mut host = content.game();
    let (house, list) = decorating_with_list(&mut host);
    let first = install(&mut host, &list, 2713);
    let [moved, kept] = [100_f32, 101.].map(|x| {
        let mut packet = place(selector_of(&list, 2713));
        packet[8..12].copy_from_slice(&x.to_le_bytes());
        packet[16..20].copy_from_slice(&(-28_f32).to_le_bytes());
        let placed = host.handle_in_world(&packet, &here(), 5_100).unwrap();
        updates(&placed.replies)[0].instance.guid
    });
    let mut guest = content.game();
    assert!(guest.admit_foreign_lot(host.own_house_lot(house).unwrap(), VISITOR));
    guest.handle_in_world(&enter(house), &visitor(), 6_000).unwrap();
    let at = CharacterState { guid: VISITOR, ..here() };
    guest.initialize_world(&at, 6_100).unwrap();
    guest.handle_in_world(&click(first), &at, 6_200).unwrap();
    assert!(guest.take_house_switch_change().unwrap().contains(&animation(first, 1151, false)));
    host.sync_house_switches(&guest, false);
    let edit = housing_move::move_frame(moved, [110., 0., -28., 1.], [0.; 4]);
    let changed = host.handle_in_world(&edit, &here(), 6_300).unwrap();
    assert!(host.take_house_switch_change().unwrap().is_empty());
    guest.sync_house_switches(&host, false);
    guest.visit_update(&changed.house_broadcast.unwrap(), VISITOR).unwrap();
    for tick in [host.tick(&here(), 6_550).unwrap(), guest.tick(&at, 6_550).unwrap()] {
        assert!(tick.replies.contains(&animation(fixture_actor_guid(kept), 1151, false)));
        assert!(!tick.replies.contains(&animation(fixture_actor_guid(moved), 1151, false)));
    }
    let replay = guest.sync_house_switches(&host, true);
    assert!(replay.contains(&animation(fixture_actor_guid(kept), 1152, true)));
    assert!(!replay.contains(&animation(fixture_actor_guid(moved), 1152, true)));
}

#[test]
fn every_moving_block_and_second_fall_away_variant_use_their_own_actors() {
    let content = content();
    let mut game = content.game();
    let (_, list) = decorating_with_list(&mut game);
    // At 7.5s the short blocks are returning, the long blocks still outbound.
    // Start farther from the edge so even the 20m tracks fit in the Condo.
    let routes = [
        (10341, 5., 0.), (10396, 5., 0.), (16845, 5., 0.),
        (10342, 15., 0.), (10397, 15., 0.), (10343, 0., 5.),
        (10344, 0., 15.), (10345, 10.607, 10.607),
    ];
    let actors = routes.map(|(item, dy, dz)| {
        let mut p = place(selector_of(&list, item));
        p[16..20].copy_from_slice(&(-34_f32).to_le_bytes());
        let placed = game.handle_in_world(&p, &here(), 5_000).unwrap();
        (updates(&placed.replies)[0].instance.npc_guid, item, dy, dz)
    });
    let stone = install(&mut game, &list, 16895);
    game.handle_in_world(&edit(false), &here(), 5_100).unwrap();
    let foot = CharacterState { position: [100., 1.47, -30.], ..here() };
    let warning = game.on_location(&foot, 6_000).unwrap();
    assert!(warning.replies.contains(&osfr_tools::encounter::animation(stone, 2801, false)));
    let tick = game.tick(&foot, 7_500).unwrap();
    assert!(tick.replies.contains(&osfr_tools::encounter::animation(stone, 104, true)));
    let moves: Vec<_> = tick.replies.iter().filter(|r| subtype(r) == Some(51))
        .map(|r| PositionUpdate::decode(&r[2..]).unwrap()).collect();
    for (actor, item, dy, dz) in actors {
        let moved = moves.iter().find(|m| m.actor_guid == actor).unwrap();
        let [x, y, z, _] = moved.position;
        assert!((x-100.).abs() < 0.01 && (y-dy).abs() < 0.01 && (z+34.-dz).abs() < 0.01,
            "item {item} moved to {:?}", moved.position);
    }
    assert!(tick.relocation.is_none(), "not riding any moving block");
}

#[test]
fn placed_toxic_barrel_attaches_to_the_clicker_then_expires_without_a_grant() {
    let content = content();
    let mut game = content.game();
    let (_, list) = decorating_with_list(&mut game);
    let barrel = install(&mut game, &list, 78580);
    game.handle_in_world(&edit(false), &here(), 5_100).unwrap();
    let bag = game.state().inventory;
    let at = here();
    let out = game.handle_in_world(&click(barrel), &at, 6_000).unwrap();
    let aura = out.replies.iter().find(|r| r.starts_with(&[35, 0, 41, 0])).unwrap();
    assert_eq!(&aura[4..12], &at.guid.to_le_bytes());
    assert_eq!(&aura[16..20], &15974_i32.to_le_bytes());
    assert!(out.nearby.contains(aura));
    let expiry = [&[35, 0, 42, 0][..], &aura[4..16]].concat();
    assert!(!game.tick(&at, 1_805_999).unwrap().replies.contains(&expiry));
    assert!(game.tick(&at, 1_806_000).unwrap().replies.contains(&expiry));
    assert_eq!(game.state().inventory, bag);
}
#[test]
fn platform_updates_continue_but_cannot_replace_staff_motion() {
    use osfr_tools::{housing_service::creative::selector, movement::StaffMotion};
    let content = Content::with_catalog(true);
    let mut gateway = world_gateway(&content);
    let house = starter_record(&gateway_grant(&mut gateway, 11_000).records).instance_guid;
    let selection = selector(10343).unwrap();
    for packet in [
        enter(house), vec![13, 0], vec![10, 0], edit(true), ask(selection), place(selection), edit(false),
    ] {
        gateway.handle_at(&wrap(&packet), 19_000).unwrap();
    }
    let foot = [100., 0.85, -30.];
    let step = packets::move_to(gateway.state().guid, foot);
    gateway.handle_at(&wrap(&step), 20_000).unwrap();
    assert_eq!(gateway.state().position, foot);
    for motion in [StaffMotion::Held, StaffMotion::Driven, StaffMotion::Flight] {
        let mut held = gateway.clone();
        assert!(held.set_staff_motion(Some(motion)));
        let tick = held.tick_at(20_100).unwrap();
        assert!(tick.replies.iter().any(|p| subtype(packets::body(p)) == Some(51)));
        assert_eq!(held.state().position, foot);
        assert_eq!(held.staff_motion(), Some(motion));
    }
    gateway.tick_at(20_100).unwrap();
    assert!((gateway.state().position[2] + 29.8).abs() < 0.001);
}

#[test]
fn native_radio_menu_controls_seven_channels_and_off_only_for_the_open_actor() {
    let content = content();
    let mut game = content.game();
    let (house, list) = decorating_with_list(&mut game);
    let (zone, players) = audience(house);
    let mut boxes = Boomboxes::default();
    let actors = [1834, 16884, 16911, 36191, 77423, 2730, 11037, 16886]
        .map(|item| install(&mut game, &list, item));
    game.handle_in_world(&edit(false), &here(), 5_001).unwrap();
    let mut now = 6_000;
    for actor in actors {
        for index in 1i32..=8 {
            now += 100;
            let out = game.handle_in_world(&click(actor), &here(), now).unwrap();
            let menu = out.replies.iter().find(|p| p.starts_with(&[26, 0, 9, 0])).unwrap();
            assert_eq!(&menu[4..12], &actor.to_le_bytes());
            assert_eq!(menu[12], 0);
            assert_eq!(&menu[13..17], &8i32.to_le_bytes());
            let at = 17 + (index as usize - 1) * 28;
            assert_eq!(&menu[at..at + 4], &index.to_le_bytes());
            let selected = game.handle_in_world(&select(actor, index), &here(), now + 1).unwrap();
            assert!(!selected.changed);
            let sends = boxes.play_fixture(game.take_fixture_music().unwrap(), zone, now + 1, &players);
            let expected = osfr_tools::encounter::animation(actor, if index == 8 { 2190 } else { 2090 + index * 10 }, true);
            for id in [1, 2] { assert!(sends.contains(&(SessionId(id), expected.clone()))); }
            assert!(sends.iter().all(|(recipient, packet)| *recipient != SessionId(3)
                && !matches!(packet.get(..4), Some([35, 0, 2 | 3, 0]))));
        }
    }
    let stereo = actors[2];
    for (target, slot, offset, dx) in [(actors[3], 1, 1, 0.), (stereo, 9, 1, 0.), (stereo, 2, 30_001, 0.), (stereo, 3, 1, 6.)] {
        now += 40_000;
        game.handle_in_world(&click(stereo), &here(), now).unwrap();
        let mut at = here();
        at.position[0] += dx;
        game.handle_in_world(&select(target, slot), &at, now + offset).unwrap();
        assert!(game.take_fixture_music().is_none());
    }
}

#[test]
fn placed_boxes_and_pianos_act_in_place_for_guests_and_never_duplicate_the_prop() {
    let content = content();
    let mut game = content.game();
    let (house, list) = decorating_with_list(&mut game);
    let (zone, mut players) = audience(house);
    let mut boxes = Boomboxes::default();
    let actors = [
        (878, 2140), (1180, 1), (1913, 1), (8185, 2140), (35759, 1), (56774, 2140),
        (69825, 2140), (76928, 1), (76930, 1), (76933, 1), (76935, 1), (77329, 2140),
        (911034, 2110), (911042, 2110),
    ].map(|(item, off)| (install(&mut game, &list, item), off));
    let jingle = actors[0].0;
    game.handle_in_world(&click(jingle), &here(), 5_005).unwrap();
    assert!(game.take_fixture_music().is_none(), "editing");
    game.handle_in_world(&edit(false), &here(), 5_010).unwrap();
    let before = game.state();
    for (i, (actor, stop)) in actors.into_iter().enumerate() {
        let now = 6_000 + i as u64 * 200_000;
        game.handle_in_world(&click(actor), &here(), now).unwrap();
        let sends = boxes.play_fixture(game.take_fixture_music().unwrap(), zone, now, &players);
        let start = osfr_tools::encounter::animation(actor, 2100, true);
        for id in [1, 2] { assert!(sends.contains(&(SessionId(id), start.clone()))); }
        assert!(sends.iter().all(|(recipient, packet)| *recipient != SessionId(3)
            && !matches!(packet.get(..4), Some([35, 0, 2 | 3, 0]))));
        if i == 0 {
            players.join(SessionId(4), 104, 4, zone, here().position, 0.).unwrap();
            assert!(boxes.tick(now + 1, &mut players).contains(&(SessionId(4), start)));
        }
        let end = boxes.tick(now + 180_000, &mut players);
        let off = osfr_tools::encounter::animation(actor, stop, true);
        assert!(end.contains(&(SessionId(2), off)));
        assert!(!end.iter().any(|(_, p)| p.starts_with(&[35, 0, 3, 0])));
    }
    assert_eq!(game.state().inventory, before.inventory);
    assert_eq!(game.state().housing, before.housing);
    let mut now = 3_000_000;
    let silent = osfr_tools::encounter::animation(jingle, 2140, true);
    for (actor, stopped) in [(jingle, false), (jingle, true), (jingle, false), (actors[1].0, true), (jingle, false)] {
        now += 1_000;
        game.handle_in_world(&click(actor), &here(), now).unwrap();
        let sends = boxes.play_fixture(game.take_fixture_music().unwrap(), zone, now, &players);
        if stopped { // toggle off, then replace
            for viewer in [1, 2, 4] {
                assert!(sends.contains(&(SessionId(viewer), silent.clone())));
            }
            assert!(!sends.iter().any(|(_, p)| p.starts_with(&[35, 0, 3, 0])));
        }
    }
    // Chiller must leave its ghost loop on toggle; Realmshake must never play
    // its audible fifth loop as a stop. Keep Jingle active for pickup below.
    let (chiller, shake) = (actors[6].0, actors[10].0);
    for (actor, old, idle) in [(chiller, jingle, 2140), (chiller, chiller, 2140),
                               (shake, 0, 0), (jingle, shake, 1)] {
        now += 1_000;
        game.handle_in_world(&click(actor), &here(), now).unwrap();
        let sends = boxes.play_fixture(game.take_fixture_music().unwrap(), zone, now, &players);
        if old != 0 {
            assert!(sends.contains(&(SessionId(2), osfr_tools::encounter::animation(old, idle, true))));
        }
        assert_eq!(sends.contains(&(SessionId(2), osfr_tools::encounter::animation(actor, 2100, true))), old != actor);
    }
    game.handle_in_world(&edit(true), &here(), now + 1).unwrap();
    let piece = standing(&game).into_iter().find(|f| fixture_actor_guid(f.fixture_guid) == jingle).unwrap();
    let removed = game.handle_in_world(&pickup(piece.fixture_guid), &here(), now + 2).unwrap();
    let stop = boxes.refresh_fixtures(&removed.house_broadcast.unwrap().lot, &players);
    assert!(stop.contains(&(SessionId(2), silent)));
}
