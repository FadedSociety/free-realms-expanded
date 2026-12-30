//! Follow the shipped entrance menus from an actual AddNpc, not a regional reference point.
//! Gates can share a menu, and several different actors can share the same content key.
#[path = "common/content_copy.rs"]
mod content_copy;
#[allow(dead_code)] // Only the login writer; npc_quest_chain frames the subsequent requests.
#[path = "common/gateway_packets.rs"]
mod gateway_packets;
#[path = "common/gateway_reference.rs"]
mod gateway_reference;
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/scratch.rs"]
mod scratch;

use npc_quest_chain::{
    CHARACTER, character_at, dialogue_choice, dialogue_line, gateway_send, interact, menu_option_opt,
    npc_interact, npc_select, read_json, send, visible_npcs,
};
use osfr_tools::{
    character_store::CharacterState,
    derby_gateway::DerbyGateway,
    gameplay::{Gameplay, GameplayState, Outcome},
    gateway::Gateway,
    inventory::Inventory,
    kart_gateway::KartGateway,
    kart_rows::KartRows,
    mail::{LIMITS, chat},
    mail_sorting::POSTMAN_PROFILE_ID,
    music_game::MusicContent,
    profiles, recipe_book,
    recipes::CraftingJob,
    ship_combat, soccer_entry,
    spot_game::SpotContent,
    startup_world::parse_add_npc,
    sword_game::SwordContent,
    tower_defense::TdContent,
    vehicle_parts::GarageContent,
    world_challenge::Challenges,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

// 7 July 2026 UTC, inside Seaside Summer Splash: its cooking table must work too.
const SUMMER: u64 = 1_783_382_400_000;

fn player(root: &Path) -> GameplayState {
    let mut state = Gameplay::load(root, None).unwrap().state();
    let jobs = state.profiles.as_mut().unwrap();
    jobs.unlocked.extend(CraftingJob::ALL.map(CraftingJob::profile_id));
    jobs.unlocked.insert(POSTMAN_PROFILE_ID);
    let curves = profiles::load_curves(root).unwrap();
    jobs.experience.insert(POSTMAN_PROFILE_ID, curves[&POSTMAN_PROFILE_ID].xp_for(20));
    let garage = GarageContent::load(root).unwrap().unwrap();
    let car = &garage.first_cars[0];
    jobs.unlocked.insert(car.job);
    let mut bag = Inventory::load(root, Some(state.inventory)).unwrap();
    bag.grant(0, car.item, 1).unwrap();
    state.inventory = bag.state().clone();
    state
}

fn away(at: &CharacterState) -> CharacterState {
    let mut far = at.clone();
    far.position[0] += 200.0;
    far
}

fn refused(out: Outcome, actor: u64) {
    assert!(!out.changed && out.scene_zoning.is_none() && out.open_lobby.is_none(), "remote admission at {actor}");
    assert!(!out.replies.iter().any(|p| matches!(p.as_slice(),
        [26, 0, 3 | 9 | 25, 0, ..] | [39, 0, 16, ..] | [41, 0, 114, 0, ..]
    )), "remote window at {actor}");
}

fn offered(packets: &[Vec<u8>], game: u32, actor: u64) {
    let mut offers = packets.iter().filter(|p| p.starts_with(&[39, 0, 16]));
    let offer = offers.next().unwrap_or_else(|| panic!("no offer of {game} at {actor}"));
    assert_eq!(offer[11..15], game.to_le_bytes(), "wrong game at {actor}");
    assert!(offers.next().is_none(), "multiple offers at {actor}");
}

fn menu(packets: &[Vec<u8>], actor: u64) -> &[u8] {
    packets.iter().find(|p| p.starts_with(&[26, 0, 9, 0]) && p[4..12] == actor.to_le_bytes())
        .unwrap_or_else(|| panic!("no menu on drawn actor {actor}"))
}

fn select(menu: &[u8], actor: u64, label: u32) -> Vec<u8> {
    let choice = menu_option_opt(menu, label)
        .unwrap_or_else(|| panic!("missing label {label} on actor {actor}"));
    npc_select(actor, choice)
}

enum Entry {
    Offer(u32),
    Lobby(u32),
    Arena(u32),
    Pirates(u32),
    Race(u32, String),
    Garage,
}

type Menus = BTreeMap<u64, Vec<(u32, Entry)>>;

fn arcades(root: &Path, menus: &mut Menus) {
    let td = TdContent::load(root).unwrap();
    for table in &td.tables {
        let menu = menus.entry(table.npc).or_default();
        for &id in &table.games {
            let game = td.games.iter().find(|g| g.game_id as u32 == id).unwrap();
            menu.push((game.name_id as u32, Entry::Offer(id)));
        }
    }
    let music = MusicContent::load(root).unwrap();
    for stand in &music.stands {
        menus.entry(stand.npc).or_default().extend(
            music.games.iter().map(|g| (g.name_id as u32, Entry::Offer(g.game_id as u32))),
        );
    }
    let spot = SpotContent::load(root).unwrap();
    for telescope in &spot.telescopes {
        menus.entry(telescope.npc).or_default().extend(
            spot.games.iter().map(|g| (g.name_id as u32, Entry::Offer(g.game_id as u32))),
        );
    }
    let sword = SwordContent::load(root).unwrap();
    for dummy in &sword.dummies {
        menus.entry(dummy.npc).or_default().push((sword.name_id as u32, Entry::Offer(sword.game_id as u32)));
    }
    let boards = read_json(&root.join("board_tables.json"));
    let pairs = |name: &str| Vec::<(u32, u32)>::deserialize(&boards[name]).unwrap();
    let games = pairs("games");
    let lobbies = pairs("lobbies");
    for table in boards["tables"].as_array().unwrap() {
        let menu = menus.entry(table["npc"].as_u64().unwrap()).or_default();
        menu.extend(games.iter().map(|&(id, label)| (label, Entry::Offer(id))));
        menu.extend(lobbies.iter().map(|&(id, label)| (label, Entry::Lobby(id))));
    }
}

fn sports(root: &Path, ships: &ship_combat::Content, menus: &mut Menus) {
    let kart = KartGateway::load(root, None).unwrap().unwrap();
    let scenes = kart.scenes().into_iter().map(str::to_owned).collect();
    let rows = KartRows::load(root, scenes).unwrap().unwrap();
    for &npc in kart.gate_npcs() {
        let id = kart.gate_row(npc).or_else(|| kart.minigame_id()).unwrap();
        let race = Entry::Race(id, rows.track(id).unwrap().to_owned());
        menus.entry(npc).or_default().push((kart.menu_string_id(), race));
    }
    let garage = kart.garage_content().unwrap();
    for gate in &garage.gate_npcs {
        menus.entry(gate.npc_id).or_default().push((garage.menu_string_id, Entry::Garage));
    }
    let derby = DerbyGateway::load(root, None).unwrap().unwrap();
    let room = derby.lobby().unwrap();
    for &npc in derby.gate_npcs() {
        let solo = derby.rows_for(npc).find(|row| row.package().goal.is_none()).unwrap();
        let menu = menus.entry(npc).or_default();
        menu.push((room.menu_string_id, Entry::Lobby(room.lobby_type)));
        menu.push((room.solo_menu_string_id, Entry::Arena(solo.game_id() as u32)));
    }
    let soccer = soccer_entry::Content::load(&root.join("soccer.json")).unwrap();
    let matches = soccer.gate_rows();
    for &npc in soccer.gate_npcs() {
        let menu = menus.entry(npc).or_default();
        menu.extend(matches.iter().map(|&(id, label)| (label, Entry::Arena(id))));
        menu.push((3212, Entry::Lobby(soccer_entry::SOCCER_LOBBY)));
    }
    for stand in &ships.stands {
        menus.entry(stand.npc).or_default().push((stand.label_id, Entry::Pirates(stand.arena)));
    }
}

/// Branch from the same opened menu for each choice. Distance must be checked again
/// even after a valid click, and a refused answer must not launch a different activity.
fn enter(
    game: &Gameplay,
    at: &CharacterState,
    actor: u64,
    answer: &[u8],
    entry: &Entry,
    ships: &ship_combat::Content,
) {
    refused(send(&mut game.clone(), &away(at), answer, 1_200), actor);
    let mut branch = game.clone();
    let out = send(&mut branch, at, answer, 1_200);
    match entry {
        Entry::Offer(id) => offered(&out.replies, *id, actor),
        Entry::Lobby(id) => assert_eq!(out.open_lobby, Some(*id), "wrong lobby on {actor}"),
        Entry::Race(id, track) => {
            assert_eq!(&out.scene_zoning.unwrap().scene, track, "track on {actor}");
            assert!(out.replies.iter().any(|p| p.starts_with(&[41, 0, 114, 0])), "race details on {actor}");
            assert_eq!(branch.state().kart_entry.unwrap().active.unwrap().row, Some(*id), "race on {actor}");
        }
        Entry::Garage => {
            assert!(out.replies.iter().any(|p| p.starts_with(&[41, 0, 114, 0])
                && p.windows(9).any(|w| w == [12, 0, 0, 0, 0, 0, 0, 0, 1])), "garage details on {actor}");
            assert!(out.replies.iter().any(|p| p.starts_with(&[41, 0, 107, 0])), "garage ready on {actor}");
        }
        Entry::Arena(id) => {
            assert!(out.scene_zoning.is_some(), "no scene for {id} on {actor}");
            offered(&branch.initialize_world(at, 1_300).unwrap().replies, *id, actor);
        }
        Entry::Pirates(map) => {
            // Standalone sessions admit the random-map row directly instead of queueing.
            let scene = out.scene_zoning.unwrap().scene;
            let index = ships.arenas.iter().position(|row| row.scene == scene).unwrap();
            assert!(*map == 0 || index as u32 + 1 == *map, "wrong map on {actor}");
            let loaded = branch.initialize_world(at, 1_300).unwrap();
            offered(&loaded.replies, ships.arenas[index].minigame_id, actor);
        }
    }
}

fn entrances(root: &Path, base: &Gameplay) {
    let ships = ship_combat::Content::load(root).unwrap().unwrap();
    let mut menus = Menus::new();
    arcades(root, &mut menus);
    sports(root, &ships, &mut menus);
    let world = base.npc_table().unwrap();
    let mut missing: BTreeSet<_> = menus.keys().copied().collect();
    for (zone, spawn) in world.drawn_spawns() {
        let actor = spawn.actor_id;
        let Some(key) = world.content_key(actor) else { continue };
        let Some(rows) = menus.get(&key) else { continue };
        missing.remove(&key);
        let [x, y, z, _] = spawn.position;
        let at = character_at(zone, [x - 1.0, y, z]);
        let mut game = base.clone();
        assert!(visible_npcs(&mut game, &at).iter().any(|n| n.actor_id == actor && n.is_interactable != 0),
            "no interactable AddNpc for {actor} (key {key})");
        refused(interact(&mut game, &away(&at), actor, 1_000), actor);
        let clicked = interact(&mut game, &at, actor, 1_100);
        let options = menu(&clicked.replies, actor);
        for (label, entry) in rows {
            enter(&game, &at, actor, &select(options, actor, *label), entry, &ships);
        }
    }
    assert!(missing.is_empty(), "no drawn placements for keys {missing:?}");
}

fn stations(root: &Path, base: &Gameplay) {
    let rules = recipe_book::load_world_station_rules(root).unwrap();
    let mut jobs = BTreeSet::new();
    for (zone, spawn) in base.npc_table().unwrap().drawn_spawns() {
        let Some(rule) = rules.iter().find(|rule| rule.model_id == spawn.model_id as u32) else {
            continue;
        };
        let actor = spawn.actor_id;
        let [x, y, z, _] = spawn.position;
        let at = character_at(zone, [x - 1.0, y, z]);
        let mut game = base.clone();
        let drawn = visible_npcs(&mut game, &at).into_iter().find(|n| n.actor_id == actor)
            .unwrap_or_else(|| panic!("missing station {actor}"));
        assert_ne!(drawn.is_interactable, 0, "station {actor}");
        assert_eq!(drawn.unknown_float_51, rule.interact_range, "prompt on {actor}");
        refused(interact(&mut game, &away(&at), actor, 1_000), actor);
        let book = interact(&mut game, &at, actor, 1_100);
        let filter = rule.job.recipe_filter() as u8;
        let mut windows = book.replies.iter().filter(|p| p.starts_with(&[26, 0, 25, 0]));
        assert_eq!(windows.next().map(Vec::as_slice), Some([26, 0, 25, 0, filter, 0, 0, 0, 0, 0, 0, 0].as_slice()), "station {actor}");
        assert!(windows.next().is_none(), "duplicate recipe book at {actor}");
        jobs.insert(rule.job.profile_id());
    }
    assert_eq!(jobs, BTreeSet::from(CraftingJob::ALL.map(CraftingJob::profile_id)));
}

#[test]
fn every_world_gate_arcade_and_crafting_station_answers_its_own_actor() {
    let scratch = scratch::Scratch::new("physical-minigames");
    let root = scratch.path();
    content_copy::copy_release(root);
    let mut base = Gameplay::load(root, Some(player(root))).unwrap();
    base.bind_npc_quest_catalogue(root, CHARACTER).unwrap();
    base.set_event_clock(Some(SUMMER));
    entrances(root, &base);
    stations(root, &base);
}

/// An Atlas icon marks a venue, not necessarily the person who starts the game.
/// Exercise the short approaches after 90, without moving the player to the NPC.
#[test]
fn atlas_arrivals_face_a_visible_usable_minigame_entrance() {
    let scratch = scratch::Scratch::new("atlas-entrances");
    let root = scratch.path();
    content_copy::copy_release(root);
    // Only private clients with the paired movie can play Treasure War.
    let file = root.join("treasure_war.json");
    let mut treasure = read_json(&file);
    treasure["open"] = true.into();
    std::fs::write(file, serde_json::to_vec(&treasure).unwrap()).unwrap();
    let mut base = Gameplay::load(root, Some(player(root))).unwrap();
    base.bind_npc_quest_catalogue(root, CHARACTER).unwrap();
    let race = KartGateway::load(root, None).unwrap().unwrap().menu_string_id();
    let fish = read_json(&root.join("fishing_spots.json"))["menu_string_id"].as_u64().unwrap() as u32;
    let soccer = soccer_entry::Content::load(&root.join("soccer.json")).unwrap();
    let world = base.npc_table().unwrap();
    let visit = |id: i32, key: u64| {
        let mut game = base.clone();
        let request = [&[90, 0][..], &id.to_le_bytes()].concat();
        let from = character_at(0, [-1000.0, 0.0, 0.0]);
        let travel = send(&mut game, &from, &request, 6_000);
        let to = travel.relocation.unwrap();
        let at = character_at(0, to.position);
        let npc = travel.replies.iter()
            .filter_map(|packet| parse_add_npc(packet).ok())
            .find(|n| n.is_interactable != 0 && world.content_key(n.actor_id).unwrap_or(n.actor_id) == key)
            .unwrap_or_else(|| panic!("{id}: missing usable actor {key}"));
        let dx = npc.position[0] - at.position[0];
        let dz = npc.position[2] - at.position[2];
        let [fx, _, fz] = to.rotation;
        assert!((1.5..=3.5).contains(&dx.hypot(dz)), "{id}: not beside the entrance");
        assert!(dx * fx + dz * fz > 0.99 * dx.hypot(dz), "{id}: facing away");
        if id == 132 {
            // A direct click succeeds even when X targets Jolly Roger instead of the book.
            for other in travel.replies.iter().filter_map(|p| parse_add_npc(p).ok()) {
                if other.is_interactable != 0 && other.actor_id != npc.actor_id {
                    let x = other.position[0] - at.position[0];
                    let z = other.position[2] - at.position[2];
                    assert!(dx.hypot(dz) < x.hypot(z), "dock prompt stolen by {}", other.actor_id);
                }
            }
        }
        let clicked = interact(&mut game, &at, npc.actor_id, 6_100);
        (npc, clicked)
    };
    for (id, key, label) in [
        (32_i32, 9_000_000_273, race),
        (33, 9_500_000_759, race),
        (34, 9_000_000_039, race),
        (35, 100_000_002_783, 14909),
        (36, 100_000_033_383, 14913),
        (37, 100_000_033_710, 14908),
        (38, 100_000_003_227, 14910),
        (39, 9_500_000_630, race),
        (117, 9_500_001_022, soccer.gate_rows()[0].1),
        (120, 9_000_000_181, fish),
        (127, 9_000_000_194, fish),
        (128, 9_000_000_377, fish),
        (129, 9_600_000_321, fish),
        (130, 9_500_005_569, fish),
        (132, 100_000_095_462, 427834),
        (133, 100_000_002_504, 6949),
    ] {
        let (npc, clicked) = visit(id, key);
        let options = menu(&clicked.replies, npc.actor_id);
        assert!(menu_option_opt(options, label).is_some(), "{id}: no game option {label}");
    }
    // Crafting stations open the filtered recipe book directly, without a radial.
    let rules = recipe_book::load_world_station_rules(root).unwrap();
    for (id, actor) in [
        (11, 100_000_095_454),
        (94, 100_000_004_062),
        (95, 100_000_002_417),
        (96, 100_000_033_482),
        (97, 100_000_003_472),
        (98, 100_000_095_456),
        (99, 100_000_033_636),
        (100, 100_000_002_216),
        (101, 100_000_095_457),
        (102, 100_000_095_458),
        (103, 100_000_095_459),
        (114, 100_000_095_460),
        (149, 100_000_090_114),
        (150, 100_000_090_116),
    ] {
        let (npc, clicked) = visit(id, actor);
        let station = rules.iter().find(|s| s.model_id == npc.model_id as u32).unwrap();
        let filter = station.job.recipe_filter() as u8;
        assert!(clicked.replies.iter().any(|p| p.starts_with(&[26, 0, 25, 0, filter])),
            "{id}: missing recipe book for {actor}");
    }
}

/// W149: ordinary 26/8 → 26/9 → 26/10 admission and native 39/7 cancellation.
/// A trainer's content key is not necessarily the actor the client clicks, and its
/// racing choice can move when jobs, quests or another game share the same menu.
#[test]
fn ordinary_players_can_enter_and_cancel_every_speedway_from_its_gate() {
    use osfr_tools::account_store::AccountRole;
    use npc_quest_chain::character_at_for;

    let scratch = scratch::Scratch::new("speedway-menus");
    let root = scratch.path();
    content_copy::copy_release(root);
    let reference = gateway_reference::Reference::new(gateway_packets::DEFAULT_CLIENT_VERSION, Some(root));
    let state = player(root);
    assert_ne!(state.profiles.as_ref().unwrap().active, 48);
    let kart = KartGateway::load(root, None).unwrap().unwrap();
    let mut base = Gameplay::load(root, Some(state.clone())).unwrap();
    base.bind_npc_quest_catalogue(root, 1).unwrap();
    let world = base.npc_table().unwrap();
    let mut missing: BTreeSet<_> = kart.gate_npcs().iter().copied().collect();
    assert!(!missing.is_empty());
    let connect = |at: &CharacterState, actor: u64| {
        let mut g = Gateway::load_gameplay(&reference.directory, at.clone(), root, Some(state.clone())).unwrap();
        g.set_dev_tools(false);
        g.set_role(AccountRole::Player);
        g.gameplay_mut().unwrap().bind_npc_quest_catalogue(root, at.guid).unwrap();
        g.handle_at(&gateway_packets::login(at.guid), 0).unwrap();
        gateway_send(&mut g, &[13, 0], 100);
        let loaded = gateway_send(&mut g, &[10, 0], 200);
        assert!(loaded.iter().any(|p| p.starts_with(&[35, 0, 2, 0]) && p[4..12] == actor.to_le_bytes()),
            "missing gateway AddNpc for kart gate {actor}");
        g
    };
    let mut sample = None;
    for (zone, spawn) in world.drawn_spawns() {
        let actor = spawn.actor_id;
        let Some(key) = world.content_key(actor) else { continue };
        if !kart.gate_npcs().contains(&key) { continue; }
        missing.remove(&key);
        let [x, y, z, _] = spawn.position;
        let at = character_at_for(1, zone, [x - 1.0, y, z]);
        let mut g = connect(&at, actor);
        let job = |g: &Gateway| g.snapshot().gameplay.unwrap().profiles.unwrap().active;
        let entry = |g: &Gateway| g.snapshot().gameplay.unwrap().kart_entry.unwrap();
        gateway_send(&mut g, &gateway_packets::chat("realm race"), 250);
        assert!(entry(&g).active.is_none(), "developer command admitted an ordinary player");
        let other = gateway_send(&mut g, &npc_interact(9_000_000_048), 265);
        assert!(!other.iter().filter(|p| p.starts_with(&[26, 0, 9, 0]))
            .any(|p| menu_option_opt(p, kart.menu_string_id()).is_some()));
        let shown = gateway_send(&mut g, &npc_interact(actor), 300);
        let choice = menu_option_opt(menu(&shown, actor), kart.menu_string_id()).unwrap();
        for (target, forged) in [(actor, 0), (actor, 9), (actor, 99), (actor, -1), (actor, i32::MAX), (actor + 1, choice)] {
            let mut stale = g.clone();
            gateway_send(&mut stale, &npc_select(target, forged), 350);
            assert!(entry(&stale).active.is_none(), "gate {actor} accepted {target}/{forged}");
        }
        let select = npc_select(actor, choice);
        let replies = gateway_send(&mut g, &select, 400);
        let started = entry(&g);
        let active = started.active.as_ref().unwrap();
        assert_eq!(active.row, kart.gate_row(key).or_else(|| kart.minigame_id()), "gate {actor}");
        assert_eq!(active.previous_job, None);
        assert_eq!(job(&g), 48);
        assert!(replies.iter().any(|p| p.starts_with(&[41, 0, 114, 0])));
        gateway_send(&mut g, &select, 450);
        assert_eq!(entry(&g).next_instance, started.next_instance);
        gateway_send(&mut g, &[13, 0], 500);
        gateway_send(&mut g, &[10, 0], 600);
        assert!(entry(&g).active.is_some());
        let coins = g.snapshot().gameplay.unwrap().inventory.coins;
        let mut close = vec![39, 0, 7];
        close.extend(active.context.encounter_id.to_le_bytes());
        close.extend([255; 8]);
        gateway_send(&mut g, &close, 700);
        assert!(entry(&g).active.is_none());
        assert_eq!(job(&g), 48, "an ordinary exit keeps Kart Driver");
        assert_eq!(g.state().zone_id, at.zone_id);
        assert_eq!(g.state().position, at.position);
        assert_eq!(g.snapshot().gameplay.unwrap().inventory.coins, coins);
        sample = Some((at, actor, select));
    }
    assert!(missing.is_empty(), "unreachable speedway gates: {missing:?}");

    // A former gate must neither advertise nor accept its previous race action.
    let (at, actor, select) = sample.unwrap();
    std::fs::remove_file(root.join("kart_gates.json")).unwrap();
    let mut g = connect(&at, actor);
    let shown = gateway_send(&mut g, &npc_interact(actor), 300);
    assert!(!shown.iter().filter(|p| p.starts_with(&[26, 0, 9, 0]))
        .any(|p| menu_option_opt(p, kart.menu_string_id()).is_some()));
    gateway_send(&mut g, &select, 400);
    assert!(g.snapshot().gameplay.unwrap().kart_entry.unwrap().active.is_none());
}

#[test]
fn gateway_postboxes_keep_sorting_and_their_own_challenge_menu_in_reach() {
    let scratch = scratch::Scratch::new("physical-postboxes");
    let root = scratch.path();
    content_copy::copy_release(root);
    let state = player(root);
    let reference = gateway_reference::Reference::new(gateway_packets::DEFAULT_CLIENT_VERSION, Some(root));
    let challenges = Challenges::load(root).unwrap().unwrap();
    for postbox in &LIMITS.mailboxes {
        let actor = postbox.guid;
        let at = character_at(0, postbox.position);
        let mut gateway = Gateway::load_gameplay(&reference.directory, at.clone(), root, Some(state.clone())).unwrap();
        let game = gateway.gameplay_mut().unwrap();
        game.bind_npc_quest_catalogue(root, CHARACTER).unwrap();
        game.set_event_clock(Some(SUMMER));
        gateway.handle_at(&gateway_packets::login(CHARACTER), 0).unwrap();
        gateway_send(&mut gateway, &[13, 0], 100);
        let loaded = gateway_send(&mut gateway, &[10, 0], 200);
        let npc = loaded.iter().filter_map(|p| parse_add_npc(p).ok())
            .find(|npc| npc.actor_id == actor).unwrap_or_else(|| panic!("missing postbox {actor}"));
        assert_ne!(npc.is_interactable, 0, "postbox {actor}");
        assert_eq!(npc.position[..3], postbox.position);
        let key = gateway.gameplay().unwrap().npc_table().unwrap().content_key(actor);
        let routes: Vec<_> = challenges.rows().filter(|row| Some(row.giver) == key).collect();
        if postbox.game == 378 {
            assert_eq!(npc.terrain_object_id, 1_254_787_385, "bind the existing Wugachug group");
        } else {
            assert!(!routes.is_empty(), "missing postal routes for {}", postbox.town);
        }
        let other = LIMITS.mailboxes.iter().find(|p| p.guid != actor).unwrap();
        let remote = gateway_send(&mut gateway, &npc_interact(other.guid), 300);
        assert!(!remote.iter().any(|p| p.starts_with(&[26, 0, 3, 0])));
        let prompt = gateway_send(&mut gateway, &npc_interact(actor), 400);
        let (body, choices) = dialogue_line(&prompt);
        assert_eq!(body, chat::MAILBOX_TEXT_ID);
        let answer = |label| dialogue_choice(choices.iter().find(|row| row[2] == label)
            .unwrap_or_else(|| panic!("postbox {actor} has no response {label}"))[0] as i32);
        // No account store: Read mail must release the conversation camera, not
        // leave an invisible dialog swallowing the next interaction.
        let read = gateway_send(&mut gateway, &answer(chat::READ_MAIL_TEXT_ID), 425);
        assert_eq!(read.iter().filter(|p| p.starts_with(&[26, 0, 4, 0])).count(), 1);
        assert!(!read.iter().any(|p| p.starts_with(&[26, 0, 3, 0])));
        let reopened = gateway_send(&mut gateway, &npc_interact(actor), 450);
        assert_eq!(dialogue_line(&reopened).1, choices);
        let sort = answer(chat::MAIL_SORTING_TEXT_ID);
        assert_eq!(choices.iter().any(|row| row[2] == chat::MAIL_DELIVERY_TEXT_ID), !routes.is_empty());
        let next = (!routes.is_empty()).then(|| answer(chat::MAIL_DELIVERY_TEXT_ID));
        let mut wrong_zone = at.clone();
        wrong_zone.zone_id += 1;
        for stale in [away(&at), character_at(0, other.position), wrong_zone] {
            let mut game = gateway.gameplay().unwrap().clone();
            refused(send(&mut game, &stale, &sort, 500), actor);
            if let Some(next) = &next {
                refused(send(&mut game, &stale, next, 500), actor);
            }
        }
        let sorting = gateway_send(&mut gateway.clone(), &sort, 500);
        offered(&sorting, postbox.game as u32, actor);
        let Some(next) = next else { continue };
        let page = gateway_send(&mut gateway, &next, 500);
        assert!(page.iter().any(|p| p.starts_with(&[26, 0, 4, 0])));
        let options = menu(&page, actor);
        // Mail Delivery: 26/4 echo, then 26/10 (automatic for a single route).
        gateway_send(&mut gateway, &[26, 0, 4, 0], 525);
        let mut dismissed = gateway.clone();
        gateway_send(&mut dismissed, &[26, 0, 4, 0], 550);
        for challenge in routes {
            let choice = select(options, actor, challenge.name_id);
            let closed = gateway_send(&mut dismissed.clone(), &choice, 600);
            assert!(!closed.iter().any(|p| p.starts_with(&[39, 0, 16])), "dismissed route at {actor}");
            refused(send(&mut gateway.gameplay().unwrap().clone(), &away(&at), &choice, 600), actor);
            let admission = gateway_send(&mut gateway.clone(), &choice, 600);
            offered(&admission, challenge.id, actor);
        }
    }
}
