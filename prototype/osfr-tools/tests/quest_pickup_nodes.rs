//! T503: quest-only pickup nodes with a counted `collect_node` goal, proved end to end
//! by A Booming Problem (`3000361`, Heddy Heathcliff, 5 tin ore).
//!
//! Every test drives the production router: a 26/8 click through `Gameplay::handle_in_world`,
//! the split quest loader through `Fixture::game_as`, the offer/accept/turn-in packets of
//! `tests/support/npc_quest_chain.rs` (49/1, 49/2, 26/3/26/6, 49/13, 49/14) and the 49/9
//! objective update. The node content is `data/content/quest_nodes.json`, copied into the
//! private fixture so `GatheringNodes::load` reads it the way a session does.
//!
//! Client wire, unchanged (the pickup adds no packet):
//! - 26/8 interact: constructor `0x008b6bc0` (two caller words = u64 target, one flag byte),
//!   sender `0x0092efe0`; decoded by `decode_npc_interact_26_8`.
//! - 49/9 objective update: reader `0x00c7af60` reads quest, objective and current counters,
//!   then the progress float, a notification byte and one unresolved dword; encoded by
//!   `QuestMessage::encode_exact`.
//! - 35/2 add and 35/3 remove: the existing node visibility path (`NpcVisibility::refresh`).

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/pickup_packets.rs"]
mod pickup_packets;
#[path = "support/quest_marker_packets.rs"]
mod quest_marker_packets;

use npc_quest_chain::{
    CHARACTER, Fixture, accept, added, character_at_for, click_from, coins, collect, content_dir,
    content_position, counts, end_screen_reward, finish_quest, objective_update, offer,
    pending_turnin, pick, pickups, profile_xp, quest_abandon, quest_reply, quest_status,
    release_end_screen, removed, said, saved, seed_active_profile, seed_quest, send, shipped_nodes,
    talk, zone_player,
};
use osfr_tools::{
    gameplay::{Gameplay, Outcome},
    harvest_nodes::{GatheringNodes, NodeActor, NodeChange},
    mining::MINER_PROFILE_ID,
    quest_engine::{QuestEvent, QuestStatus},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const HEDDY: u64 = 9_500_000_588;
const QUEST: u32 = 3_000_361;
const ADVENTURER: i32 = 1;
/// A Booming Problem's fork reward (R): 40 coins and the T202 collect rung of 25 XP.
const COINS: u32 = 40;
const XP: u32 = 25;
const END_TEXT: u32 = 400_436;
const RESPAWN_MS: u64 = 30_000;
const OTHER: u64 = CHARACTER + 1;
static NEXT: AtomicU64 = AtomicU64::new(0);

fn fixture() -> Fixture {
    // The opening content is required by `Gameplay::load` whenever mining.json is
    // present (the busy case starts a real mining run), so this is `new`, not `minimal`.
    let fixture = Fixture::new();
    fixture.overlay_content(&content_dir());
    // This slice starts no Type8 harvesting, and the opening fixture's inventory has no
    // harvesting reward rows; drop the overlayed opt-in board instead of fabricating items.
    let harvesting = fixture.path().join("harvesting.json");
    if harvesting.is_file() {
        fs::remove_file(&harvesting).expect("drop the unused harvesting board");
    }
    fixture
}

fn node_named(name: &str) -> NodeActor {
    shipped_nodes()
        .actors()
        .find(|actor| actor.name == name)
        .unwrap_or_else(|| panic!("a {name} node is shipped"))
        .clone()
}

fn at(player: u64, npc: u64) -> osfr_tools::character_store::CharacterState {
    character_at_for(player, 0, content_position("seaside.json", npc))
}

/// QF: the wiki files A Booming Problem under Seaside Summer Splash (July 3-15), so its offer
/// waits for the event: the event clock is held inside it (2014-07-05 12:00 UTC).
const SUMMER_SPLASH_MS: u64 = 1_404_561_600_000;

fn open_summer_splash(game: &mut Gameplay, now: &mut u64) {
    *now += 1_100;
    game.set_event_clock(Some(SUMMER_SPLASH_MS + *now));
    tick(game, *now);
}

fn accept_booming(game: &mut Gameplay, player: u64, now: &mut u64) {
    open_summer_splash(game, now);
    let heddy = at(player, HEDDY);
    offer(game, &heddy, HEDDY, QUEST, *now);
    accept(game, &heddy, QUEST, *now + 2);
    *now += 20;
}

fn tick(game: &mut Gameplay, now: u64) -> Outcome {
    game.tick(&character_at_for(CHARACTER, 0, [0.0, 0.0, 0.0]), now)
        .unwrap_or_else(|error| panic!("tick at {now}: {error}"))
}

fn mining_active(game: &Gameplay) -> bool {
    serde_json::to_value(game.state()).unwrap()["mining"]["active"].is_object()
}

fn turn_in(game: &mut Gameplay, player: u64, now: u64) {
    let heddy = at(player, HEDDY);
    let talked = talk(game, &heddy, HEDDY, now);
    assert!(talked.changed, "the final Talk advances the talk step");
    assert_eq!(pending_turnin(game), Some(QUEST));
    let end = release_end_screen(game, &heddy, QUEST, HEDDY, END_TEXT, now + 2);
    assert_eq!(end_screen_reward(&end), (COINS, XP));
    finish_quest(game, &heddy, QUEST, ADVENTURER, COINS, XP, now + 4);
}

#[test]
fn wayward_worms_supports_either_approach_and_a_single_report_to_big_j() {
    const WORMS: u32 = 3_958_499;
    const BIG_J: u64 = 9_000_000_024;
    let fixture = Fixture::new().with_bulk_quests();
    let mut sites = pickups("quest-worm-q3958499");
    let bait_shop = character_at_for(CHARACTER, 0, content_position("snowhill.json", BIG_J));
    let hall = content_position("snowhill.json", 9_000_000_143);
    let north = sites.iter().filter(|n| n.position[0] > bait_shop.position[0] && n.position[0] < hall[0]);
    assert!(north.count() >= 6, "the search should be completable between Big J and town hall");
    for _ in 0..2 {
        let mut state = zone_player(&fixture, CHARACTER, ADVENTURER).state();
        seed_quest(&mut state, 3_958_496, QuestStatus::Completed, &[1]);
        let mut game = fixture.game(Some(state));
        offer(&mut game, &bait_shop, BIG_J, WORMS, 1_000);
        accept(&mut game, &bait_shop, WORMS, 1_100);
        let mut now = 1_200;
        for (i, node) in sites.iter().take(6).enumerate() {
            let picked = pick(&mut game, CHARACTER, node, &mut now);
            assert!(removed(&picked, node.guid));
            assert!(objective_update(&picked, WORMS, 1, i as u32 + 1));
            pick(&mut game, CHARACTER, node, &mut now);
            assert_eq!(counts(&game, WORMS), [i as u32 + 1, 0]);
        }
        game.update_npc_visibility(&bait_shop).unwrap();
        talk(&mut game, &bait_shop, BIG_J, now);
        release_end_screen(&mut game, &bait_shop, WORMS, BIG_J, 92602, now + 2);
        finish_quest(&mut game, &bait_shop, WORMS, ADVENTURER, 9, 0, now + 4);
        sites.reverse();
    }
}

#[test]
fn barrels_of_fun_requires_distinct_thistlerow_sites_even_after_relogin() {
    const BARRELS: u32 = 3_951_126;
    const BUBABA: u64 = 9_500_000_096;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    fixture.copy_content("quest_nodes.json");
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let cottage = character_at_for(CHARACTER, 0, content_position("briarwood.json", BUBABA));
    offer(&mut game, &cottage, BUBABA, BARRELS, 1_000);
    accept(&mut game, &cottage, BARRELS, 1_010);

    // Independent walking positions, not the actors' coordinates. The 2.5 m discs
    // lie inside clear zone_0.obs passages on the flat zone_0.hgt maze floor.
    // Search out of spawn order: center, south, northern exit, second north.
    let approaches = [(-803., 1773.), (-894., 1873.), (-683., 1800.), (-747., 1780.)];
    let mut barrels = pickups("quest-barrels-of-sasparilla");
    let mut now = 2_000;
    for (i, (x, z)) in approaches.into_iter().enumerate() {
        let index = barrels.iter().position(|node| {
            let [bx, by, bz] = node.position;
            (bx - x).hypot(bz - z) < 2.5 && (by + 50.).abs() < 0.5
        }).unwrap_or_else(|| panic!("missing reachable barrel near {x}, {z}"));
        let guid = barrels.swap_remove(index).guid;
        let here = [x, -50., z];
        let picked = click_from(&mut game, CHARACTER, guid, 0, here, now);
        assert!(removed(&picked, guid));
        assert!(objective_update(&picked, BARRELS, 1, i as u32 + 1));
        now += RESPAWN_MS + 10;
        if i == 0 {
            tick(&mut game, now);
            assert!(game.npc_model(guid).is_none(), "a lost barrel must not regrow");
            game = fixture.reload_serialized(&game);
            click_from(&mut game, CHARACTER, guid, 0, here, now + 1);
            assert_eq!(counts(&game, BARRELS), [1, 0], "same site after reconnect");
            now += 10;
        }
    }
    assert!(barrels.is_empty(), "no shortcut pickups at the cottage");
    game.update_npc_visibility(&cottage).unwrap();
    talk(&mut game, &cottage, BUBABA, now);
    assert_eq!(pending_turnin(&game), Some(BARRELS));
}

// ObjectiveTargetUpdate (47/14, reader 00a8b440): check the destination in
// the response that changes the selected task, not just the journal counter.
fn pickup_target(out: &Outcome, quest: u32, step: u32, actor: u64, position: [f32; 3]) {
    let pin = out.replies.iter().find(|p| p.starts_with(&[47, 0, 14, 1]))
        .unwrap_or_else(|| panic!("missing destination for {quest}.{step}"));
    assert_eq!(pin[4..8], quest.to_le_bytes());
    assert_eq!(pin[12..16], step.to_le_bytes());
    assert_eq!(pin[16..24], actor.to_le_bytes());
    assert_eq!(pin[28..40], position.map(f32::to_le_bytes).concat());
    assert_eq!(pin[44..48], 0u32.to_le_bytes(), "Pickup route is in the overworld");
}

#[test]
fn golden_bear_tracks_one_live_body_and_only_the_finder_gets_credit() {
    use npc_quest_chain::interact;
    use osfr_tools::startup_world::parse_add_npc;
    const QUEST_ID: u32 = 3_952_407;
    const ISABELLA: u64 = 9_500_000_310;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    fixture.copy_content("quest_nodes.json");
    let nodes = pickups("quest-golden-bear");
    let [bear] = nodes.as_slice() else { panic!("only one bear should wander north of camp") };
    let guid = bear.guid;
    let camp = character_at_for(CHARACTER, 0, content_position("greenwood_forest.json", ISABELLA));
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    assert_eq!(game.npc_model(guid), None);
    offer(&mut game, &camp, ISABELLA, QUEST_ID, 100);
    accept(&mut game, &camp, QUEST_ID, 150);
    let mut game = fixture.reload_serialized(&game);
    let observer = game.clone();
    assert!(game.sample_procession(0, camp.position, 9_200));
    let first = game.npc_table().unwrap().actor_position(guid).unwrap();
    assert!(first[0] > camp.position[0] + 20., "not on top of Isabella");
    let view = game.update_npc_visibility(&camp).unwrap();
    let body = view.iter().filter_map(|p| parse_add_npc(p).ok()).find(|n| n.actor_id == guid).unwrap();
    assert_eq!(body.position[..3], first);
    assert_eq!((body.name_string_id, body.is_interactable, body.hide_nameplate), (71599, 1, 0));
    assert!(quest_marker_packets::cursors(&view).contains(&(guid, Some(17), false)));
    assert!(quest_marker_packets::markers(&view).0.iter().any(|m| m.guid == guid && m.image == 6));
    let select = [&[47, 0, 12][..], &QUEST_ID.to_le_bytes()].concat();
    let selected = send(&mut game, &camp, &select, 9_210);
    pickup_target(&selected, QUEST_ID, 1, guid, first);
    game.sample_procession(0, camp.position, 21_000);
    let now = game.npc_table().unwrap().actor_position(guid).unwrap();
    assert!(now[0] > first[0] + 12.);
    let stale = character_at_for(CHARACTER, 0, first);
    let refused = interact(&mut game, &stale, guid, 21_010);
    assert!(said(&refused, "Move closer"));
    pickup_target(&refused, QUEST_ID, 1, guid, now);
    interact(&mut game, &character_at_for(CHARACTER, 1, now), guid, 21_020);
    assert_eq!(counts(&game, QUEST_ID), [0, 0]);
    let here = character_at_for(CHARACTER, 0, now);
    let found = interact(&mut game, &here, guid, 21_030);
    assert!(removed(&found, guid));
    assert!(game.take_group_credits().is_empty());
    assert_eq!(counts(&observer, QUEST_ID), [0, 0]);
    assert!(observer.npc_model(guid).is_some());
    pickup_target(&found, QUEST_ID, 2, ISABELLA, camp.position);
    interact(&mut game, &here, guid, 21_040);
    let loaded = fixture.reload_serialized(&game);
    assert_eq!(counts(&loaded, QUEST_ID), [1, 0]);
    assert_eq!(loaded.npc_model(guid), None);
}

#[test]
fn seaside_errands_track_one_pickup_then_the_return_speaker() {
    use npc_quest_chain::{interact, objective_activated, objective_complete, zone_player_with_quests};
    use osfr_tools::startup_world::parse_add_npc;

    const BOARD: u32 = 3_040_022;
    const MONTY: u64 = 9_500_000_604;
    const DELVIN: u64 = 9_500_000_572;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    fixture.copy_content("quest_nodes.json");
    let nodes = shipped_nodes();
    // Old generated spot, walkable approach and approximate actor centre/base
    // from the scene, independent of where the node file puts the target.
    for (quest, giver, key, model, name, wrong, approach, site) in [
        (3_953_159, 9_500_000_579, "quest-lotion", 861, 101941,
            [-401.55, -44.56, -1288.96], [-375.25, -24.72, -1249.6], [-375.3, -23.21, -1247.85]),
        (BOARD, 9_000_000_112, "quest-surfboard", 271, 115392,
            [-378.26, -24.8, -1231.9], [-464.56, -42.98, -1274.2], [-464.5, -42.67, -1272.3]),
        (3_953_188, 9_500_000_603, "quest-ball", 856, 102016,
            [-406.69, -17.84, -1207.82], [-940.0, -37.4, -1098.0], [-938.0, -37.26, -1098.0]),
    ] {
        let mut sites = nodes.actors().filter(|node| nodes.pickup_kind(node.guid) == Some(key));
        let guid = sites.next().expect("placed pickup").guid;
        assert!(sites.next().is_none(), "{key} has a second pickup site");
        let mut game = if quest == BOARD {
            zone_player_with_quests(&fixture, CHARACTER, 120, &[ADVENTURER], &[(3_040_021, &[1; 4])])
        } else {
            zone_player(&fixture, CHARACTER, ADVENTURER)
        };
        let start = at(CHARACTER, giver);
        offer(&mut game, &start, giver, quest, 1_000);
        accept(&mut game, &start, quest, 1_010);
        let (step, back) = if quest == BOARD {
            let line = talk(&mut game, &at(CHARACTER, MONTY), MONTY, 1_020);
            assert_eq!(npc_quest_chain::dialogue_body(&line), 115380);
            assert_eq!(counts(&game, quest), [1, 0, 0, 0, 0]);
            assert!(game.npc_model(guid).is_none(), "wait for Delvin");
            let delvin = at(CHARACTER, DELVIN);
            let line = talk(&mut game, &delvin, DELVIN, 1_030);
            assert_eq!(npc_quest_chain::dialogue_body(&line), 115385);
            assert_eq!(counts(&game, quest), [1, 1, 0, 0, 0]);
            assert!(said(&interact(&mut game, &delvin, guid, 1_040), "Move closer"));
            (3, MONTY)
        } else {
            assert_eq!(counts(&game, quest), [0, 0]);
            (1, giver)
        };

        let mut expected = counts(&game, quest);
        let refused = click_from(&mut game, CHARACTER, guid, 0, wrong, 1_050);
        assert!(said(&refused, "Move closer"), "{key} at the old spot");
        assert_eq!(counts(&game, quest), expected);
        let mut game = fixture.reload_serialized(&game);
        let select = [&[47, 0, 12][..], &quest.to_le_bytes()].concat();
        let selected = send(&mut game, &character_at_for(CHARACTER, 0, wrong), &select, 1_060);
        let here = character_at_for(CHARACTER, 0, approach);
        game.on_location(&here, 1_070).unwrap();
        let view = game.update_npc_visibility(&here).unwrap();
        let prop = view.iter().filter_map(|p| parse_add_npc(p).ok())
            .find(|p| p.actor_id == guid).unwrap_or_else(|| panic!("missing {key}"));
        assert_eq!((prop.model_id, prop.name_string_id), (model, name));
        assert_eq!(prop.terrain_object_id, 0, "do not consume the cafe or board scenery");
        assert_eq!((prop.is_interactable, prop.hide_nameplate), (1, 0));
        assert!((prop.scale - 1.0).abs() < 0.01);
        let [x, y, z, _] = prop.position;
        assert!((x - site[0]).hypot(z - site[2]) < 0.5 && (y - site[1]).abs() < 0.05,
            "{key} at {x}, {y}, {z}");
        assert!(quest_marker_packets::cursors(&view).contains(&(guid, Some(17), false)));
        assert!(quest_marker_packets::markers(&view).0.iter()
            .any(|m| m.guid == guid && m.name == name && m.image > 0));
        pickup_target(&selected, quest, step, guid, [x, y, z]);
        assert_eq!(counts(&game, quest), expected, "arrival alone cannot collect {key}");

        let picked = interact(&mut game, &here, guid, 1_080);
        assert!(removed(&picked, guid));
        assert!(objective_update(&picked, quest, step, 1));
        assert!(objective_complete(&picked, quest, step));
        assert!(objective_activated(&picked, quest, step + 1));
        pickup_target(&picked, quest, step + 1, back, at(CHARACTER, back).position);
        expected[step as usize - 1] = 1;
        assert_eq!(counts(&game, quest), expected);
        let repeat = interact(&mut game, &here, guid, 1_090);
        assert!(!repeat.changed && !objective_update(&repeat, quest, step, 1));
        let regrown = game.tick(&here, 1_100 + RESPAWN_MS).unwrap();
        assert!(!added(&regrown, guid) && game.npc_model(guid).is_none());
        assert_eq!(counts(&game, quest), expected);
    }
}

#[test]
fn a_booming_problem_end_to_end() {
    let fixture = fixture();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let (coins_before, xp_before) = (coins(&game), profile_xp(&game, ADVENTURER));
    let mut now = 1_000;
    accept_booming(&mut game, CHARACTER, &mut now);
    assert_eq!(counts(&game, QUEST), [0, 0]);

    collect(&mut game, CHARACTER, QUEST, 1, "tin-ore", 5, 2, &mut now);
    turn_in(&mut game, CHARACTER, now);

    assert_eq!(coins(&game), coins_before + COINS);
    assert_eq!(profile_xp(&game, ADVENTURER), xp_before + XP);
    assert_eq!(quest_status(&game, QUEST), QuestStatus::Completed);
}

#[test]
fn pickup_refused_when_not_needed() {
    let fixture = fixture();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let mut now = 1_000;
    let nodes = pickups("tin-ore");
    let first = &nodes[0];

    // 1. A guessed target before the quest is neither drawn nor collectible.
    let here = character_at_for(CHARACTER, 0, first.position);
    let initial = game.update_npc_visibility(&here).unwrap();
    assert!(!pickup_packets::added(&initial, first.guid));
    let shipped = shipped_nodes();
    for actor in shipped.actors() {
        if let Some(kind) = shipped.pickup_kind(actor.guid) {
            assert!(game.npc_model(actor.guid).is_none(), "{kind} drawn without a quest");
        }
    }
    let before = saved(&game);
    let refused = click_from(&mut game, CHARACTER, first.guid, 0, first.position, now);
    assert!(said(&refused, "You don't need that right now."));
    assert!(!removed(&refused, first.guid), "a refusal hid the node");
    assert_eq!(saved(&game), before, "the refusal changed the save");
    now += 10;

    // Neither an offer, a decline, nor a stale acceptance opens the pool.
    open_summer_splash(&mut game, &mut now);
    let heddy = at(CHARACTER, HEDDY);
    let offered = offer(&mut game, &heddy, HEDDY, QUEST, now);
    assert!(!added(&offered, first.guid));
    let declined = send(&mut game, &heddy, &quest_reply(QUEST, false), now + 3);
    assert!(!added(&declined, first.guid));
    let stale = send(&mut game, &heddy, &quest_reply(QUEST, true), now + 4);
    assert!(!added(&stale, first.guid));
    assert!(game.npc_model(first.guid).is_none());

    // A stationary viewer gets the actors with the acceptance, without another move.
    offer(&mut game, &heddy, HEDDY, QUEST, now + 10);
    let accepted = accept(&mut game, &heddy, QUEST, now + 13);
    assert!(added(&accepted, first.guid));
    let unchanged = game.update_npc_visibility(&here).unwrap();
    assert!(!pickup_packets::added(&unchanged, first.guid));
    now += 20;
    let picked = pick(&mut game, CHARACTER, first, &mut now);
    assert!(removed(&picked, first.guid));
    assert_eq!(counts(&game, QUEST)[0], 1);

    // 2. A full objective has no actors, even after the old cooldowns expire.
    for (index, node) in nodes.iter().enumerate().skip(1) {
        let clicked = pick(&mut game, CHARACTER, node, &mut now);
        assert!(
            objective_update(&clicked, QUEST, 1, index as u32 + 1),
            "pickup {} was not counted",
            index + 1
        );
    }
    assert_eq!(counts(&game, QUEST), [5, 0]);
    let regrown = tick(&mut game, now + RESPAWN_MS);
    for node in &nodes {
        assert!(!added(&regrown, node.guid));
        assert!(game.npc_model(node.guid).is_none());
    }
    let before = saved(&game);
    let full = click_from(
        &mut game,
        CHARACTER,
        first.guid,
        0,
        first.position,
        now + RESPAWN_MS + 10,
    );
    assert!(said(&full, "You don't need that right now."));
    assert!(!removed(&full, first.guid));
    assert_eq!(
        saved(&game),
        before,
        "the full-count refusal changed the save"
    );
    now += RESPAWN_MS + 20;

    // 3. Turn-in must not bring the actors back.
    turn_in(&mut game, CHARACTER, now);
    assert_eq!(quest_status(&game, QUEST), QuestStatus::Completed);
    assert!(nodes.iter().all(|node| game.npc_model(node.guid).is_none()));
    let second = &nodes[1];
    let before = saved(&game);
    let refused = click_from(
        &mut game,
        CHARACTER,
        second.guid,
        0,
        second.position,
        now + 30 + RESPAWN_MS,
    );
    assert!(said(&refused, "You don't need that right now."));
    assert!(!removed(&refused, second.guid));
    assert_eq!(
        saved(&game),
        before,
        "the completed-quest refusal changed the save"
    );
}

#[test]
fn pickup_refused_out_of_range_or_busy() {
    let fixture = fixture();
    let mut state = fixture.game_as(CHARACTER, None).state();
    seed_active_profile(&mut state, MINER_PROFILE_ID, &[ADVENTURER]);
    let mut game = fixture.game_as(CHARACTER, Some(state));
    let mut now = 1_000;
    accept_booming(&mut game, CHARACTER, &mut now);
    let node = pickups("tin-ore").remove(0);

    // Beyond interact_range 12.
    let far = [node.position[0] + 30.0, node.position[1], node.position[2]];
    let before = saved(&game);
    let refused = click_from(&mut game, CHARACTER, node.guid, 0, far, now);
    assert!(said(&refused, "Move closer to use that."));
    assert!(!removed(&refused, node.guid));
    assert_eq!(
        saved(&game),
        before,
        "an out-of-range refusal changed the save"
    );

    // Outside the open world (zone 0).
    let refused = click_from(&mut game, CHARACTER, node.guid, 2, node.position, now + 10);
    assert!(said(&refused, "Move closer to use that."));
    assert!(!removed(&refused, node.guid));
    assert_eq!(
        saved(&game),
        before,
        "a wrong-zone refusal changed the save"
    );

    // While another activity runs: a mining run starts on a copper vein (the same
    // production click path) and closes the shared busy gate.
    let vein = node_named("Copper Vein");
    let started = click_from(&mut game, CHARACTER, vein.guid, 0, vein.position, now + 20);
    assert!(started.changed, "the copper vein starts its Type8 run");
    assert!(mining_active(&game), "the mining run is the busy activity");
    let before = saved(&game);
    let refused = click_from(&mut game, CHARACTER, node.guid, 0, node.position, now + 30);
    assert!(said(&refused, "Finish what you are doing first."));
    assert!(!removed(&refused, node.guid));
    assert_eq!(saved(&game), before, "a busy refusal changed the save");
    assert!(
        mining_active(&game),
        "the refusal left the activity running"
    );
}

#[test]
fn picked_node_regrows_after_respawn() {
    let fixture = fixture();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let mut now = 1_000;
    accept_booming(&mut game, CHARACTER, &mut now);
    let node = pickups("tin-ore").remove(0);

    let picked_at = now + 1;
    let picked = pick(&mut game, CHARACTER, &node, &mut now);
    assert!(removed(&picked, node.guid));
    assert_eq!(counts(&game, QUEST)[0], 1);

    // A second click in the same moment is Gone, and changes nothing.
    let before = saved(&game);
    let again = click_from(&mut game, CHARACTER, node.guid, 0, node.position, now);
    assert!(said(&again, "already been gathered"));
    assert!(!removed(&again, node.guid));
    assert_eq!(saved(&game), before);

    // Not back one millisecond before the pool's respawn_seconds; back at it.
    let early = tick(&mut game, picked_at + RESPAWN_MS - 1);
    assert!(!added(&early, node.guid), "the node regrew too early");
    let back = tick(&mut game, picked_at + RESPAWN_MS);
    assert!(added(&back, node.guid), "the node regrows after 30 s");

    let second = pick(&mut game, CHARACTER, &node, &mut now);
    assert!(removed(&second, node.guid));
    assert!(objective_update(&second, QUEST, 1, 2));
    assert_eq!(counts(&game, QUEST), [2, 0]);
}

#[test]
fn count_survives_reconnect() {
    let fixture = fixture();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let mut now = 1_000;
    accept_booming(&mut game, CHARACTER, &mut now);
    let nodes = pickups("tin-ore");
    for node in nodes.iter().take(3) {
        pick(&mut game, CHARACTER, node, &mut now);
    }
    assert_eq!(counts(&game, QUEST), [3, 0]);

    let mut game = fixture.reload_serialized(&game);
    assert_eq!(quest_status(&game, QUEST), QuestStatus::Active);
    assert_eq!(counts(&game, QUEST), [3, 0], "the count is saved progress");

    // The calendar clock is session-local too. Once back in season a fresh login
    // sees still-needed nodes, including one depleted in the previous session.
    open_summer_splash(&mut game, &mut now);
    let picked_again = pick(&mut game, CHARACTER, &nodes[0], &mut now);
    assert!(removed(&picked_again, nodes[0].guid));
    assert_eq!(counts(&game, QUEST), [4, 0]);
    let last = pick(&mut game, CHARACTER, &nodes[3], &mut now);
    assert_eq!(counts(&game, QUEST), [5, 0]);
    assert!(removed(&last, nodes[3].guid));
    assert!(
        nodes.iter().all(|node| game.npc_model(node.guid).is_none()),
        "advancing retires even the unpicked siblings"
    );
    let mut game = fixture.reload_serialized(&game);
    open_summer_splash(&mut game, &mut now);
    assert!(nodes.iter().all(|node| game.npc_model(node.guid).is_none()));

    turn_in(&mut game, CHARACTER, now);
    assert_eq!(quest_status(&game, QUEST), QuestStatus::Completed);
}

#[test]
fn event_end_removes_visible_siblings_before_regrowth() {
    let fixture = fixture();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let mut now = 1_000;
    accept_booming(&mut game, CHARACTER, &mut now);
    let nodes = pickups("tin-ore");
    pick(&mut game, CHARACTER, &nodes[0], &mut now);
    let sibling = &nodes[1];
    let here = character_at_for(CHARACTER, 0, sibling.position);
    game.update_npc_visibility(&here).unwrap();
    assert!(game.npc_table().unwrap().visible().contains(&sibling.guid));

    game.set_event_clock(Some(SUMMER_SPLASH_MS + 31 * 86_400_000));
    let ended = game.tick(&here, now + RESPAWN_MS).unwrap();
    assert_eq!(quest_status(&game, QUEST), QuestStatus::Abandoned);
    assert!(removed(&ended, sibling.guid));
    assert!(!added(&ended, nodes[0].guid));
    assert!(nodes.iter().all(|node| game.npc_model(node.guid).is_none()));
    let before = saved(&game);
    now += RESPAWN_MS + 1;
    let refused = pick(&mut game, CHARACTER, sibling, &mut now);
    assert!(said(&refused, "You don't need that right now."));
    assert_eq!(saved(&game), before);
}

#[test]
fn shared_view_advances_only_the_credited_quest_and_diffs_abandonment() {
    const TOOLS: u32 = 3_000_342;
    const HOMEWORK: u32 = 3_000_302;
    let fixture = fixture();
    let mut state = fixture.game_as(CHARACTER, None).state();
    seed_active_profile(&mut state, ADVENTURER, &[ADVENTURER]);
    seed_quest(&mut state, 3_000_341, QuestStatus::Completed, &[1]);
    seed_quest(&mut state, 3_000_301, QuestStatus::Completed, &[1, 1]);
    seed_quest(&mut state, TOOLS, QuestStatus::Active, &[4, 0, 0]);
    seed_quest(&mut state, HOMEWORK, QuestStatus::Active, &[0, 0]);
    let mut game = fixture.game_as(CHARACTER, Some(state));
    game.take_shared_fields().expect("shared field runtime");
    let hammer = pickups("smashing-hammers").remove(0);
    let chisel = pickups("smashing-chisels").remove(0);
    let homework = pickups("hastis-homework").remove(0);
    let here = character_at_for(CHARACTER, 0, hammer.position);
    let (known, initial) = game.shared_npc_view(&here, &[], &BTreeSet::new()).unwrap();
    assert!(pickup_packets::added(&initial, hammer.guid));
    assert!(!known.contains(&chisel.guid));
    assert!(game.npc_model(chisel.guid).is_none());
    assert!(game.npc_model(homework.guid).is_some());

    // A group member finishes the first step while this viewer stays put.
    let credit = game
        .receive_group_credit(QuestEvent::CollectNode {
            node_type: "smashing-hammers".into(),
        }, None)
        .unwrap();
    assert!(objective_update(&credit, TOOLS, 1, 5));
    assert!(!removed(&credit, hammer.guid), "only the shared writer sends this diff");
    let (known, advanced) = game.shared_npc_view(&here, &[], &known).unwrap();
    assert!(pickup_packets::removed(&advanced, hammer.guid));
    assert!(game.npc_model(hammer.guid).is_none());
    assert!(game.npc_model(chisel.guid).is_some());
    let here = character_at_for(CHARACTER, 0, chisel.position);
    let (known, moved) = game.shared_npc_view(&here, &[], &known).unwrap();
    assert!(
        pickup_packets::added(&advanced, chisel.guid) || pickup_packets::added(&moved, chisel.guid)
    );

    let dropped = send(&mut game, &here, &quest_abandon(TOOLS), 2_000);
    assert_eq!(quest_status(&game, TOOLS), QuestStatus::Abandoned);
    assert!(!removed(&dropped, chisel.guid));
    let (known, hidden) = game.shared_npc_view(&here, &[], &known).unwrap();
    assert!(pickup_packets::removed(&hidden, chisel.guid));
    assert!(!known.contains(&chisel.guid));
    let later = game.tick(&here, 2_000 + RESPAWN_MS).unwrap();
    assert!(!added(&later, chisel.guid));
    let (_, stable) = game.shared_npc_view(&here, &[], &known).unwrap();
    assert!(!pickup_packets::added(&stable, chisel.guid));
    assert!(!pickup_packets::removed(&stable, chisel.guid));
    let there = character_at_for(CHARACTER, 0, homework.position);
    let (_, other) = game.shared_npc_view(&there, &[], &known).unwrap();
    assert!(pickup_packets::added(&other, homework.guid));
    assert_eq!(counts(&game, HOMEWORK), [0, 0]);
}

// Exercise the current reconstructed route, not a claim about retail search order.
// The alternative card sites satisfy one goal; the Planter conversation is not a node.
#[test]
fn poe_reopens_only_the_current_search_step_after_partial_relog() {
    use npc_quest_chain::objective_activated;

    const PLANTED: u32 = 3_040_010;
    const PLANTER: u64 = 9_500_001_011;
    let fixture = fixture().with_bulk_quests();
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, 120, &[ADVENTURER]);
    seed_quest(&mut state, 3_040_009, QuestStatus::Completed, &[1, 1]);
    seed_quest(&mut state, PLANTED, QuestStatus::Active, &[0; 7]);
    let mut game = fixture.game(Some(state));
    let nodes = shipped_nodes();
    let site = |key: &str| nodes.actors().find(|n| nodes.pickup_kind(n.guid) == Some(key)).unwrap();
    let card = site("quest-card");
    let first = site("quest-planter");
    let second = site("quest-planter-3");
    let third = site("quest-planter-4");
    let last = site("quest-planter-6");
    let mut now = 1_000;
    assert!(!pick(&mut game, CHARACTER, first, &mut now).changed);
    let found = pick(&mut game, CHARACTER, card, &mut now);
    assert!(objective_update(&found, PLANTED, 1, 1));
    assert!(objective_activated(&found, PLANTED, 2));
    assert!(nodes.actors().filter(|n| nodes.pickup_kind(n.guid) == Some("quest-card"))
        .all(|n| game.npc_model(n.guid).is_none()));
    let searched = pick(&mut game, CHARACTER, first, &mut now);
    assert!(objective_activated(&searched, PLANTED, 3));

    let mut game = fixture.reload_serialized(&game);
    let here = character_at_for(CHARACTER, 0, second.position);
    let login = game.initialize_world(&here, now).unwrap();
    assert!(objective_update(&login, PLANTED, 2, 1));
    assert!(objective_activated(&login, PLANTED, 3));
    assert!(!objective_activated(&login, PLANTED, 4));
    assert!(game.npc_model(second.guid).is_some());
    for node in [card, first, third, last] {
        assert!(game.npc_model(node.guid).is_none());
        assert!(!pick(&mut game, CHARACTER, node, &mut now).changed);
    }
    assert_eq!(counts(&game, PLANTED), [1, 1, 0, 0, 0, 0, 0]);
    let mut dropped = game.clone();
    send(&mut dropped, &here, &quest_abandon(PLANTED), now);
    assert_eq!(quest_status(&dropped, PLANTED), QuestStatus::Abandoned);
    assert!(dropped.npc_model(second.guid).is_none());

    for (node, next) in [(second, 4), (third, 5)] {
        let clicked = pick(&mut game, CHARACTER, node, &mut now);
        assert!(objective_activated(&clicked, PLANTED, next));
    }
    assert!(!pick(&mut game, CHARACTER, last, &mut now).changed);
    let pot = character_at_for(CHARACTER, 0, content_position("sanctuary.json", PLANTER));
    let talked = talk(&mut game, &pot, PLANTER, now);
    assert!(objective_activated(&talked, PLANTED, 6));
    now += 10;
    let searched = pick(&mut game, CHARACTER, last, &mut now);
    assert!(objective_activated(&searched, PLANTED, 7));
    assert_eq!(counts(&game, PLANTED), [1, 1, 1, 1, 1, 1, 0]);
    assert_eq!(pending_turnin(&game), None, "return to Poe is still required");
}

#[test]
fn ink_cannot_be_poured_from_the_public_boat_or_an_unloaded_bayou() {
    use npc_quest_chain::npc_interact;

    let fixture = fixture().with_bulk_quests();
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, 137, &[ADVENTURER]);
    seed_quest(&mut state, 3_070_021, QuestStatus::Active, &[1, 1, 0, 0]);
    let mut game = fixture.game(Some(state));
    let node = pickups("quest-pour-ink-q3070021").remove(0);
    assert_eq!(node.zone_id, 561);
    let click = npc_interact(node.guid);
    for (zone, position) in [(0, [-531.58, -75.55, 2024.15]), (561, node.position)] {
        let here = character_at_for(CHARACTER, zone, position);
        let seen = game.update_npc_visibility(&here).unwrap();
        assert!(!pickup_packets::added(&seen, node.guid));
        let denied = send(&mut game, &here, &click, 1_000);
        assert!(!denied.changed);
        assert!(!denied.replies.iter().any(|p| p.starts_with(&[35, 0, 16, 0])));
        assert_eq!(counts(&game, 3_070_021), [1, 1, 0, 0]);
    }
}

#[test]
fn rehearsing_cracked_claw_cannot_spend_a_live_quest_pickup() {
    use npc_quest_chain::npc_interact;
    use osfr_tools::{account_store::AccountRole, chat};

    const CRYSTALS: u32 = 3_957_936;
    let fixture = fixture().with_bulk_quests();
    fixture.copy_content("opening-abilities.json");
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, 43, &[ADVENTURER]);
    seed_quest(&mut state, CRYSTALS, QuestStatus::Active, &[2, 0]);
    let mut game = fixture.game(Some(state));
    game.set_dev_tools(true);
    game.set_role(AccountRole::Admin);
    let home = character_at_for(CHARACTER, 0, [17., 13., -25.]);
    let node = pickups("quest-fragments-of-crystal-q3957936").remove(0);
    let [x, y, z] = node.position;
    let command = chat::local_request(&format!("realm rehearsal 14007 {x} {y} {z}"));
    let zone = send(&mut game, &home, &command, 1_000).zoning.unwrap();
    assert_eq!(zone.zone_id, node.zone_id);
    let here = character_at_for(CHARACTER, zone.zone_id, zone.position);
    game.initialize_world(&here, 1_100).unwrap();
    assert!(game.in_rehearsal());
    game.update_npc_visibility(&here).unwrap();
    assert!(game.npc_model(node.guid).is_some());
    let denied = send(&mut game, &here, &npc_interact(node.guid), 1_200);
    assert!(said(&denied, "Finish what you are doing first."));
    assert!(!removed(&denied, node.guid));
    assert!(game.npc_model(node.guid).is_some());
    assert_eq!(counts(&game, CRYSTALS), [2, 0]);
}

#[test]
fn stoke_the_flames_draws_only_the_open_brazier_or_final_pair() {
    const STOKE: u32 = 3_955_927;
    let fixture = fixture().with_bulk_quests();
    let mut state = fixture.game_as(CHARACTER, None).state();
    seed_active_profile(&mut state, ADVENTURER, &[ADVENTURER]);
    let nodes = shipped_nodes();
    let braziers: Vec<_> = nodes.actors().filter(|node| {
        nodes.pickup_kind(node.guid).is_some_and(|key| key.starts_with("quest-brazier"))
    }).collect();
    let inactive = fixture.game_as(CHARACTER, Some(state.clone()));
    assert!(braziers.iter().all(|node| inactive.npc_model(node.guid).is_none()));
    seed_quest(&mut state, STOKE, QuestStatus::Active, &[0; 9]);
    let mut game = fixture.game_as(CHARACTER, Some(state));
    let mut now = 1_000;
    for step in 0..8 {
        let visible: Vec<_> = braziers.iter().copied()
            .filter(|node| game.npc_model(node.guid).is_some())
            .collect();
        assert_eq!(visible.len(), if step == 7 { 2 } else { 1 }, "step {}", step + 1);
        let clicked = pick(&mut game, CHARACTER, visible[0], &mut now);
        assert!(removed(&clicked, visible[0].guid));
        assert_eq!(counts(&game, STOKE)[step], 1);
        assert!(visible.iter().all(|node| game.npc_model(node.guid).is_none()));
        if step == 3 {
            game = fixture.game_as(CHARACTER, Some(game.state()));
            let mut dropped = game.clone();
            let here = character_at_for(CHARACTER, 0, visible[0].position);
            send(&mut dropped, &here, &quest_abandon(STOKE), now);
            assert_eq!(quest_status(&dropped, STOKE), QuestStatus::Abandoned);
            assert!(braziers.iter().all(|node| dropped.npc_model(node.guid).is_none()));
        }
    }
    tick(&mut game, now + RESPAWN_MS);
    assert!(braziers.iter().all(|node| game.npc_model(node.guid).is_none()));
}

#[test]
fn helgas_birthday_pickups_and_daily_reset_are_personal() {
    use npc_quest_chain::{assert_no_offer, assert_packet_changes_nothing, quest_end_reply};
    const HELGA: u64 = 9_500_000_495;
    const FEEDING: u32 = 3_954_573;
    const DAY: u64 = 86_400_000;
    const MAY_1: u64 = 1_777_593_600_000; // 2026-05-01 UTC, within Birthday Bash
    let fixture = fixture().with_bulk_quests();
    let twigs = pickups("quest-honeytwig");
    let berries = pickups("quest-bumbleberry");
    let at_helga = |id| character_at_for(id, 0, content_position("sanctuary.json", HELGA));
    let gifts = |game: &Gameplay| -> u32 {
        game.inventory_state().items.iter()
            .filter(|item| item.definition_id == 9100)
            .map(|item| item.count).sum()
    };
    let mut now = 2_000;
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let here = at_helga(CHARACTER);
    game.set_event_clock(Some(MAY_1 - 10 * DAY));
    game.tick(&here, now).unwrap();
    assert_no_offer(&mut game, &here, HELGA, &mut now, "before Birthday Bash");
    let before = gifts(&game);
    for run in 0..2 {
        now += 2_000;
        game.set_event_clock(Some(MAY_1 + run * DAY));
        game.tick(&here, now).unwrap();
        offer(&mut game, &here, HELGA, FEEDING, now);
        accept(&mut game, &here, FEEDING, now + 5);
        now += 10;
        assert_eq!(counts(&game, FEEDING), [0, 0, 0]);
        assert!(!pick(&mut game, CHARACTER, &berries[0], &mut now).changed);
        collect(&mut game, CHARACTER, FEEDING, 1, "quest-honeytwig", 5, 2, &mut now);
        for (i, berry) in berries.iter().take(5).enumerate() {
            let reply = pick(&mut game, CHARACTER, berry, &mut now);
            assert!(objective_update(&reply, FEEDING, 2, i as u32 + 1));
            assert!(!pick(&mut game, CHARACTER, berry, &mut now).changed);
        }
        assert_eq!(counts(&game, FEEDING), [5, 5, 0]);
        assert!(berries.iter().all(|node| game.npc_model(node.guid).is_none()));
        talk(&mut game, &here, HELGA, now);
        release_end_screen(&mut game, &here, FEEDING, HELGA, 428_091, now + 5);
        finish_quest(&mut game, &here, FEEDING, ADVENTURER, 5, 0, now + 10);
        assert_packet_changes_nothing(
            &mut game, &here, &quest_end_reply(FEEDING), now + 15, "duplicate gift",
        );
        assert_eq!(gifts(&game), before + run as u32 + 1);
        if run == 0 {
            game = fixture.reload_serialized(&game);
            now += 2_000;
            game.set_event_clock(Some(MAY_1 + DAY - 1));
            game.tick(&here, now).unwrap();
            assert_no_offer(&mut game, &here, HELGA, &mut now, "one ms before reset");
            let mut other = zone_player(&fixture, OTHER, ADVENTURER);
            let there = at_helga(OTHER);
            other.set_event_clock(Some(MAY_1));
            other.tick(&there, now).unwrap();
            offer(&mut other, &there, HELGA, FEEDING, now);
            accept(&mut other, &there, FEEDING, now + 5);
            now += 10;
            let picked = pick(&mut other, OTHER, &twigs[0], &mut now);
            assert!(objective_update(&picked, FEEDING, 1, 1));
        }
    }
}

#[test]
fn butterfly_fluttered_by_counts_each_personal_pick_once_and_returns_to_britta() {
    const QUEST_ID: u32 = 3_951_785;
    const BRITTA: u64 = 9_600_000_005;
    let fixture = fixture().with_bulk_quests();
    let mut state = fixture.game_as(CHARACTER, None).state();
    seed_active_profile(&mut state, ADVENTURER, &[ADVENTURER]);
    seed_quest(&mut state, QUEST_ID, QuestStatus::Active, &[0, 0]);
    let mut game = fixture.game_as(CHARACTER, Some(state));
    let butterflies = pickups("quest-butterflies-2");
    let unrelated = pickups("quest-butterflies");
    let mut now = 1_000;
    assert!(unrelated.iter().all(|node| game.npc_model(node.guid).is_none()));
    for (i, node) in butterflies.iter().take(12).enumerate() {
        let clicked = pick(&mut game, CHARACTER, node, &mut now);
        assert!(removed(&clicked, node.guid));
        assert!(objective_update(&clicked, QUEST_ID, 1, i as u32 + 1));
        assert!(!pick(&mut game, CHARACTER, node, &mut now).changed);
        if i == 5 {
            game = fixture.game_as(CHARACTER, Some(game.state()));
            assert_eq!(counts(&game, QUEST_ID), [6, 0]);
        }
    }
    assert_eq!(counts(&game, QUEST_ID), [12, 0]);
    assert!(butterflies.iter().all(|node| game.npc_model(node.guid).is_none()));
    let britta = character_at_for(CHARACTER, 0, content_position("sanctuary.json", BRITTA));
    talk(&mut game, &britta, BRITTA, now);
    assert_eq!(pending_turnin(&game), Some(QUEST_ID));
    release_end_screen(&mut game, &britta, QUEST_ID, BRITTA, 416_261, now + 2);
    send(&mut game, &britta, &npc_quest_chain::quest_end_reply(QUEST_ID), now + 4);
    assert_eq!(quest_status(&game, QUEST_ID), QuestStatus::Completed);
    tick(&mut game, now + RESPAWN_MS);
    assert!(butterflies.iter().all(|node| game.npc_model(node.guid).is_none()));
}

// Reconnect with the end screen open. Its actor must be the single newly drawn
// speaker, even when the saved quest uses a different content key.
fn resume_turnin(
    fixture: &Fixture,
    game: &Gameplay,
    here: &osfr_tools::character_store::CharacterState,
    quest: u32,
    actor: u64,
    name_id: i32,
) -> Gameplay {
    let mut resumed = fixture.save_and_reload(game, here);
    let packets = resumed.update_npc_visibility(here).unwrap();
    let mut speakers = packets.iter().filter_map(|packet| {
        let npc = osfr_tools::startup_world::parse_add_npc(packet).ok()?;
        (npc.name_string_id == name_id).then_some(npc.actor_id)
    });
    assert_eq!(speakers.next(), Some(actor));
    assert_eq!(speakers.next(), None);
    let mut screens = packets.iter().filter(|p| npc_quest_chain::has_family(p, 49, 13, Some(quest)));
    assert_eq!(screens.next().unwrap()[6..14], actor.to_le_bytes());
    assert!(screens.next().is_none());
    resumed
}

// Direct offers at a shared actor must not replace the active quest's conversation.
fn exchange(
    game: &mut Gameplay,
    here: &osfr_tools::character_store::CharacterState,
    actor: u64,
    quest: u32,
    lines: &[u32],
    now: u64,
) {
    use npc_quest_chain::{dialogue_body, dialogue_choice, dialogue_closed};
    let before = counts(game, quest);
    let mut reply = talk(game, here, actor, now);
    for (index, text) in lines.iter().enumerate() {
        assert_eq!(dialogue_body(&reply), *text, "actor {actor}");
        assert_eq!(counts(game, quest), before, "advanced before the final answer");
        reply = send(game, here, &dialogue_choice(1), now + 2 + index as u64);
    }
    assert!(dialogue_closed(&reply.replies));
}

#[test]
fn forgotten_food_belongs_to_cecelias_picnic_not_the_market_namesake() {
    use npc_quest_chain::{npc_interact, npc_select};

    const FOOD: u32 = 3_950_850;
    const BRYAN: u64 = 9_500_001_515;
    const PICNIC: u64 = 100_000_004_266;
    const MARKET: u64 = 100_000_002_404;
    const LUCCA: u64 = 9_000_000_133;
    let fixture = fixture().with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let here = character_at_for(CHARACTER, 0, content_position("quest_spawned.json", BRYAN));
    let market = character_at_for(CHARACTER, 0, [-1249.717, -14.2387, 154.8315]);
    let table = game.npc_table().unwrap();
    assert_eq!(table.content_key(PICNIC), Some(BRYAN));
    assert_eq!(table.content_key(MARKET), None);
    let actors = table.teleport_targets(0);
    let pos = |id| actors.iter().find(|a| a.guid == id).unwrap().position;
    assert_eq!(pos(MARKET), market.position[..3]);
    assert_eq!(pos(PICNIC), here.position[..3]);
    let cecelia = pos(100_000_004_267);
    assert!((cecelia[0] - here.position[0]).hypot(cecelia[2] - here.position[2]) < 4.0);

    let refuse_market = |game: &mut Gameplay, now| {
        let before = saved(game);
        let state = game.state();
        let menu = send(game, &market, &npc_interact(MARKET), now);
        let selected = send(game, &market, &npc_select(MARKET, 1), now + 1);
        for reply in [&menu, &selected] {
            assert!(!reply.changed, "the namesake must not change gameplay");
            for p in &reply.replies {
                assert!(!p.starts_with(&[26, 0, 9, 0]), "unexpected market menu");
                assert!(!p.starts_with(&[26, 0, 3, 0]), "unexpected market dialogue");
                assert!(!p.starts_with(&[49, 0]), "unexpected quest offer or credit");
            }
        }
        assert_eq!(game.state(), state);
        assert_eq!(saved(game), before, "the namesake must not offer or advance the quest");
    };
    refuse_market(&mut game, 980);
    offer(&mut game, &here, PICNIC, FOOD, 1_000);
    accept(&mut game, &here, FOOD, 1_004);
    let mut now = 1_010;
    pick(&mut game, CHARACTER, &pickups("quest-honey")[0], &mut now);
    let lucca = character_at_for(CHARACTER, 0, content_position("snowhill.json", LUCCA));
    talk(&mut game, &lucca, LUCCA, now);
    refuse_market(&mut game, now + 3);
    assert_eq!(counts(&game, FOOD), [1, 1, 0]);
    assert_eq!(pending_turnin(&game), None);
    talk(&mut game, &here, PICNIC, now + 6);
    release_end_screen(&mut game, &here, FOOD, PICNIC, 416_261, now + 8);
    let mut resumed = resume_turnin(&fixture, &game, &here, FOOD, PICNIC, 37_014);
    finish_quest(&mut resumed, &here, FOOD, ADVENTURER, 61, 0, now + 12);
}

#[test]
fn missing_marty_returns_to_the_same_cavern_actor_after_reload() {
    const QUEST_ID: u32 = 3_955_866;
    const EVAN: u64 = 9_500_000_474;
    const ZOBS: u64 = 9_500_000_545;
    const MARTY: u64 = 100_000_002_467;
    const MARTY_KEY: u64 = 9_500_004_525;
    let fixture = fixture().with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let evan = character_at_for(CHARACTER, 0, content_position("sanctuary.json", EVAN));
    let zobs = character_at_for(CHARACTER, 0, content_position("sanctuary.json", ZOBS));
    let marty = character_at_for(CHARACTER, 0, content_position("quest_spawned.json", MARTY_KEY));
    offer(&mut game, &evan, EVAN, QUEST_ID, 1_000);
    accept(&mut game, &evan, QUEST_ID, 1_004);
    game.open_quests_directly();
    exchange(&mut game, &marty, MARTY, QUEST_ID, &[21_804, 21_805], 1_010);
    exchange(&mut game, &zobs, ZOBS, QUEST_ID, &[21_787, 21_788], 1_020);
    assert_eq!(counts(&game, QUEST_ID), [1, 1, 0, 0, 0, 0]);
    let mut now = 1_030;
    pick(&mut game, CHARACTER, &pickups("quest-whirlygig")[0], &mut now);
    exchange(&mut game, &zobs, ZOBS, QUEST_ID, &[21_796], now);
    game = fixture.save_and_reload(&game, &zobs);
    game.on_location(&marty, now + 3).unwrap();
    assert_eq!(counts(&game, QUEST_ID), [1, 1, 1, 1, 1, 0]);
    talk(&mut game, &marty, MARTY, now + 5);
    release_end_screen(&mut game, &marty, QUEST_ID, MARTY, 21_801, now + 7);
    let mut resumed = resume_turnin(&fixture, &game, &marty, QUEST_ID, MARTY, 21_430);
    finish_quest(&mut resumed, &marty, QUEST_ID, ADVENTURER, 113, 0, now + 10);
}

#[test]
fn rider_request_leaves_the_concert_stage_clear_and_reveals_the_cup_at_carrie() {
    const RIDER: u32 = 3_955_903;
    const FLYNN: u64 = 9_500_000_747;
    const LUCCA: u64 = 9_000_000_133;
    let fixture = fixture().with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let flynn = content_position("snowhill.json", FLYNN);
    let stage = character_at_for(CHARACTER, 0, flynn);
    offer(&mut game, &stage, FLYNN, RIDER, 980);
    accept(&mut game, &stage, RIDER, 985);
    let carrie = content_position("snowhill.json", 9_500_000_734);
    let near = |node: &NodeActor, at: [f32; 3]| {
        node.position.iter().zip(at).map(|(p, x)| (p - x).powi(2)).sum::<f32>() <= 12.0 * 12.0
    };
    let penguins = pickups("quest-penguin");
    let cups = pickups("quest-cup-of-hot-chocolate");
    assert!(penguins.iter().chain(&cups).all(|node| !near(node, flynn)));
    let cup = cups.iter().find(|node| near(node, carrie)).expect("cup by Carrie");
    assert!(game.npc_model(cup.guid).is_none());
    let mut now = 1_000;
    assert!(removed(&pick(&mut game, CHARACTER, &penguins[0], &mut now), penguins[0].guid));
    assert!(game.npc_model(cup.guid).is_some());
    assert!(removed(&pick(&mut game, CHARACTER, cup, &mut now), cup.guid));
    assert_eq!(counts(&game, RIDER), [1, 1, 0, 0]);
    assert!(game.npc_model(cup.guid).is_none());

    let lucca = character_at_for(CHARACTER, 0, content_position("snowhill.json", LUCCA));
    game.open_quests_directly();
    exchange(&mut game, &lucca, LUCCA, RIDER, &[36_739], now);
    game = fixture.save_and_reload(&game, &lucca);
    assert_eq!(counts(&game, RIDER), [1, 1, 1, 0]);
    talk(&mut game, &stage, FLYNN, now + 3);
    release_end_screen(&mut game, &stage, RIDER, FLYNN, 416_261, now + 5);
    let mut resumed = resume_turnin(&fixture, &game, &stage, RIDER, FLYNN, 5_453);
    let glasses = |game: &Gameplay, paid: bool| {
        let album = game.state().progression_extras.unwrap_or_default().collections;
        assert_eq!(album.is_collected(334), paid, "Rockstar Pixie Doll");
        assert!(!album.is_collected(382), "Rockstar Human Doll");
        let count = |id| game.inventory_state().items.iter()
            .filter(|item| item.definition_id == id).map(|item| item.spendable()).sum::<u32>();
        assert_eq!(count(3402), u32::from(paid));
        assert_eq!(count(3450), 0);
    };
    glasses(&resumed, false);
    // The Sanctuary junkpile can already have filled 334 without putting glasses in the bag.
    let mut known = resumed.state();
    known.progression_extras.get_or_insert_with(Default::default).collections =
        serde_json::from_value(json!({"collected": [334], "completed": []})).unwrap();
    let mut prior = fixture.game(Some(known));
    let updates = |out: &Outcome| out.replies.iter().filter(|p| p.starts_with(&[38, 0, 10, 0])).count();
    let paid = finish_quest(&mut prior, &stage, RIDER, ADVENTURER, 38, 0, now + 10);
    assert_eq!(updates(&paid), 0);
    glasses(&prior, true);

    let paid = finish_quest(&mut resumed, &stage, RIDER, ADVENTURER, 38, 0, now + 10);
    assert_eq!(updates(&paid), 1);
    let mut reloaded = fixture.save_and_reload(&resumed, &stage);
    glasses(&reloaded, true);
    npc_quest_chain::assert_packet_changes_nothing(
        &mut reloaded, &stage, &npc_quest_chain::quest_end_reply(RIDER), now + 15, "duplicate glasses",
    );
}

// The offer and the end screen both carry the client 008e7930 bundle, not a bag
// instance. Check the name as well as the icon: both Kudzu variants use 1843.
fn collection_cards(offer: &Outcome, end: &[u8], coins: u32, icon: i32, name: i32, item: i32) {
    let packet = offer.replies.iter().find(|p| p.starts_with(&[49, 0, 1, 0])).unwrap();
    let card = osfr_tools::npc_interaction::decode_quest_offer_49_1(packet).unwrap();
    let bundle = card.reward_bundle_body;
    assert_eq!(&end[26..26 + bundle.len()], bundle.as_slice());
    assert_eq!(end_screen_reward(end), (coins, 0));
    let word = |offset| i32::from_le_bytes(bundle[offset..offset + 4].try_into().unwrap());
    assert_eq!((word(61), word(65)), (1, 1));
    assert_eq!((word(70), word(78), word(82), word(86)), (icon, name, 1, item));
}

fn held(game: &Gameplay, id: i32) -> u32 {
    game.inventory_state().items.iter().filter(|item| item.definition_id == id)
        .map(|item| item.spendable()).sum()
}

fn album_updates(out: &Outcome) -> usize {
    out.replies.iter().filter(|p| p.starts_with(&[38, 0, 10, 0])).count()
}

// One free stack fits the quest item but not the prize for the eighth entry.
// The refusal must leave the entire claim available, including after login.
fn last_entry_retry(
    fixture: &Fixture,
    pending: &Gameplay,
    here: &osfr_tools::character_store::CharacterState,
    collected: &[i32],
    coins: u32,
    now: u64,
) -> Gameplay {
    use npc_quest_chain::{assert_packet_changes_nothing, fill_bag, quest_end_reply};
    let quest = pending_turnin(pending).unwrap();
    let mut state = pending.state();
    state.progression_extras.get_or_insert_with(Default::default).collections =
        serde_json::from_value(json!({"collected": collected, "completed": []})).unwrap();
    fill_bag(&mut state);
    state.inventory.items.pop().unwrap();
    let mut blocked = fixture.game(Some(state));
    let receipt = quest_end_reply(quest);
    assert_packet_changes_nothing(&mut blocked, here, &receipt, now, "no room for album prize");
    let mut room = fixture.save_and_reload(&blocked, here).state();
    room.inventory.items.pop().unwrap();
    let mut retry = fixture.game(Some(room));
    let paid = finish_quest(&mut retry, here, quest, ADVENTURER, coins, 0, now + 5);
    assert_eq!(album_updates(&paid), 1);
    let mut reloaded = fixture.save_and_reload(&retry, here);
    assert_packet_changes_nothing(&mut reloaded, here, &receipt, now + 10, "duplicate album prize");
    reloaded
}

#[test]
fn beautiful_butterflies_peacepetal_hands_over_nectar_but_ginger_pays_once() {
    const QUEST_ID: u32 = 3_951_759;
    const GINGER: u64 = 9_600_000_004;
    const PEACEPETAL: u64 = 9_500_000_928;
    let fixture = fixture().with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let ginger = character_at_for(CHARACTER, 0, content_position("lakeshore.json", GINGER));
    let nursery = character_at_for(CHARACTER, 0, content_position("wilds.json", PEACEPETAL));
    let before = coins(&game);
    let card = offer(&mut game, &ginger, GINGER, QUEST_ID, 1_000);
    accept(&mut game, &ginger, QUEST_ID, 1_004);
    game.open_quests_directly();
    exchange(&mut game, &nursery, PEACEPETAL, QUEST_ID, &[20_198], 1_010);
    let mut game = fixture.save_and_reload(&game, &nursery);
    assert_eq!(counts(&game, QUEST_ID), [1, 0]);
    talk(&mut game, &ginger, GINGER, 1_020);
    let end = release_end_screen(&mut game, &ginger, QUEST_ID, GINGER, 9_730, 1_022);
    collection_cards(&card, &end, 24, 1965, 66_747, 23_134);
    let mut game = resume_turnin(&fixture, &game, &ginger, QUEST_ID, GINGER, 20_188);
    assert_eq!((coins(&game), held(&game, 23_134)), (before, 0));
    assert!(!game.state().progression_extras.unwrap_or_default().collections.is_collected(1009));
    let last = last_entry_retry(
        &fixture, &game, &ginger, &[1006, 1007, 1008, 1010, 1011, 1012, 1013], 24, 1_030,
    );
    assert!(last.state().progression_extras.unwrap().collections.is_completed(141));
    assert_eq!((held(&last, 23_134), held(&last, 55_421)), (1, 5));

    let paid = finish_quest(&mut game, &ginger, QUEST_ID, ADVENTURER, 24, 0, 1_030);
    assert_eq!(album_updates(&paid), 1);
    let mut game = fixture.save_and_reload(&game, &ginger);
    assert_eq!(held(&game, 23_134), 1);
    assert!(game.state().progression_extras.unwrap().collections.is_collected(1009));
    npc_quest_chain::assert_packet_changes_nothing(
        &mut game, &ginger, &npc_quest_chain::quest_end_reply(QUEST_ID), 1_040, "duplicate butterfly",
    );
}

#[test]
fn keep_your_friends_close_pays_kudzu_only_on_a_successful_grosh_claim() {
    use npc_quest_chain::{assert_packet_changes_nothing, fill_inventory_to, quest_end_reply};
    const QUEST_ID: u32 = 3_956_071;
    const GROSH: u64 = 9_000_000_335;
    const BIGGINS: u64 = 9_500_000_879;
    let fixture = fixture().with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let grosh = character_at_for(CHARACTER, 0, content_position("wilds.json", GROSH));
    let boss = character_at_for(CHARACTER, 0, content_position("wilds.json", BIGGINS));
    let receipt = quest_end_reply(QUEST_ID);
    let before = coins(&game);
    // Existing completed saves earned coins alone. Loading one must not issue a backpayment.
    let mut old = game.state();
    seed_quest(&mut old, QUEST_ID, QuestStatus::Completed, &[5, 1, 1]);
    old.inventory.coins += 15;
    let mut legacy = fixture.save_and_reload(&fixture.game(Some(old)), &grosh);
    assert_packet_changes_nothing(&mut legacy, &grosh, &receipt, 990, "old paid quest");
    assert_eq!((coins(&legacy), held(&legacy, 23_039)), (before + 15, 0));
    assert!(!legacy.state().progression_extras.unwrap_or_default().collections.is_collected(914));

    let card = offer(&mut game, &grosh, GROSH, QUEST_ID, 1_000);
    accept(&mut game, &grosh, QUEST_ID, 1_004);
    let mut now = 1_010;
    collect(&mut game, CHARACTER, QUEST_ID, 1, "quest-sunflower", 5, 2, &mut now);
    game.open_quests_directly();
    exchange(&mut game, &boss, BIGGINS, QUEST_ID, &[38_673], now);
    let mut game = fixture.save_and_reload(&game, &boss);
    assert_eq!(counts(&game, QUEST_ID), [5, 1, 0]);
    talk(&mut game, &grosh, GROSH, now + 5);
    let end = release_end_screen(&mut game, &grosh, QUEST_ID, GROSH, 38_764, now + 7);
    collection_cards(&card, &end, 15, 1843, 66_652, 23_039);
    let pending = resume_turnin(&fixture, &game, &grosh, QUEST_ID, GROSH, 20_955);
    let check = |game: &Gameplay, quantity: u32| {
        let album = game.state().progression_extras.unwrap_or_default().collections;
        assert_eq!(album.is_collected(914), quantity != 0);
        assert!(!album.is_collected(1832), "Snowhill Kudzu");
        assert_eq!((held(game, 23_039), held(game, 9203)), (quantity, 0));
    };
    assert_eq!(coins(&pending), before);
    check(&pending, 0);
    let last = last_entry_retry(
        &fixture, &pending, &grosh, &[907, 908, 909, 910, 911, 912, 913], 15, now + 10,
    );
    check(&last, 1);
    assert!(last.state().progression_extras.unwrap().collections.is_completed(123));
    assert_eq!(held(&last, 55_822), 1);

    let mut full = pending.state();
    fill_inventory_to(&mut full, osfr_tools::inventory::MAX_ITEMS);
    let mut blocked = fixture.game(Some(full));
    assert_packet_changes_nothing(&mut blocked, &grosh, &receipt, now + 10, "no room for Kudzu");
    let mut room = fixture.save_and_reload(&blocked, &grosh).state();
    assert_eq!(pending_turnin(&blocked), Some(QUEST_ID));
    room.inventory.items.pop().unwrap();
    let mut retry = fixture.game(Some(room));
    let paid = finish_quest(&mut retry, &grosh, QUEST_ID, ADVENTURER, 15, 0, now + 20);
    assert_eq!(album_updates(&paid), 1);
    let mut paid = fixture.save_and_reload(&retry, &grosh);
    check(&paid, 1);
    assert_packet_changes_nothing(&mut paid, &grosh, &receipt, now + 30, "duplicate Kudzu");

    // A previous find can already have credited 914. The item is still earned,
    // but this quest cannot announce or complete the same album entry again.
    let mut known = pending.state();
    known.progression_extras = paid.state().progression_extras;
    known.inventory.items.push(paid.inventory_state().items.iter()
        .find(|item| item.definition_id == 23_039).unwrap().clone());
    known.inventory.next_instance_id = paid.inventory_state().next_instance_id;
    let mut owner = fixture.game(Some(known));
    check(&owner, 1);
    let paid = finish_quest(&mut owner, &grosh, QUEST_ID, ADVENTURER, 15, 0, now + 20);
    assert_eq!(album_updates(&paid), 0);
    check(&fixture.save_and_reload(&owner, &grosh), 2);
}

#[test]
fn sharing_is_caring_credits_only_the_human_doll_at_brendans_receipt() {
    use npc_quest_chain::{assert_packet_changes_nothing, quest_end_reply};
    const TANNING: u32 = 3_953_159;
    const SHARING: u32 = 3_953_304;
    const ELLIE: u64 = 9_500_000_579;
    const BRENDAN: u64 = 9_500_000_561;
    let fixture = fixture().with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    let ellie = at(CHARACTER, ELLIE);
    let brendan = at(CHARACTER, BRENDAN);
    let before = coins(&game);
    offer(&mut game, &ellie, ELLIE, TANNING, 1_000);
    accept(&mut game, &ellie, TANNING, 1_005);
    let mut now = 1_010;
    collect(&mut game, CHARACTER, TANNING, 1, "quest-lotion", 1, 2, &mut now);
    talk(&mut game, &ellie, ELLIE, now);
    release_end_screen(&mut game, &ellie, TANNING, ELLIE, 101_946, now + 2);
    let returned = finish_quest(&mut game, &ellie, TANNING, ADVENTURER, 31, 0, now + 5);
    assert_eq!(album_updates(&returned), 0, "the table bottle is not a doll part");

    let card = offer(&mut game, &ellie, ELLIE, SHARING, now + 10);
    accept(&mut game, &ellie, SHARING, now + 15);
    talk(&mut game, &brendan, BRENDAN, now + 20);
    let end = release_end_screen(&mut game, &brendan, SHARING, BRENDAN, 101_978, now + 22);
    collection_cards(&card, &end, 30, 2072, 40584, 3416);
    let mut pending = resume_turnin(&fixture, &game, &brendan, SHARING, BRENDAN, 91_661);
    assert_eq!((coins(&pending), held(&pending, 3416)), (before + 31, 0));
    assert!(!pending.state().progression_extras.unwrap_or_default().collections.is_collected(348));

    // A Central Wilds junkpile can already have filled entry 348 without a bag item.
    let mut prior = pending.state();
    prior.progression_extras.get_or_insert_with(Default::default).collections =
        serde_json::from_value(json!({"collected": [348], "completed": []})).unwrap();
    let mut known = fixture.game(Some(prior));
    for (player, updates) in [(&mut pending, 1), (&mut known, 0)] {
        let claim = finish_quest(player, &brendan, SHARING, ADVENTURER, 30, 0, now + 30);
        assert_eq!(album_updates(&claim), updates);
        let mut game = fixture.save_and_reload(player, &brendan);
        let ledger = game.state().progression_extras.unwrap().collections;
        assert!(ledger.is_collected(348));
        assert!(!ledger.is_collected(300) && !ledger.is_collected(436));
        assert_eq!((held(&game, 3368), held(&game, 3416), held(&game, 3504)), (0, 1, 0));
        assert_packet_changes_nothing(
            &mut game, &brendan, &quest_end_reply(SHARING), now + 35, "duplicate lotion",
        );
    }
}

#[test]
fn two_players_do_not_share_nodes() {
    let fixture = fixture();
    let mut a = zone_player(&fixture, CHARACTER, ADVENTURER);
    let mut b = zone_player(&fixture, OTHER, ADVENTURER);
    let mut now = 1_000;
    accept_booming(&mut a, CHARACTER, &mut now);
    let nodes = pickups("tin-ore");
    let node = &nodes[0];
    assert!(a.npc_model(node.guid).is_some());
    assert!(b.npc_model(node.guid).is_none());
    accept_booming(&mut b, OTHER, &mut now);

    let b_before = saved(&b);
    let picked = pick(&mut a, CHARACTER, node, &mut now);
    assert!(removed(&picked, node.guid));
    assert_eq!(counts(&a, QUEST), [1, 0]);
    assert_eq!(counts(&b, QUEST), [0, 0], "A's pickup credited B");
    assert_eq!(saved(&b), b_before, "A's pickup changed B");

    // The node is still shown for B: B's own click is admitted and counts.
    let b_clicked = click_from(&mut b, OTHER, node.guid, 0, node.position, now);
    assert!(removed(&b_clicked, node.guid));
    assert!(objective_update(&b_clicked, QUEST, 1, 1));
    assert_eq!(counts(&b, QUEST), [1, 0]);
    assert_eq!(counts(&a, QUEST), [1, 0], "B's pickup credited A");

    let sibling = &nodes[1];
    let here = character_at_for(OTHER, 0, sibling.position);
    b.update_npc_visibility(&here).unwrap();
    let abandoned = send(&mut b, &here, &quest_abandon(QUEST), now + 10);
    assert!(removed(&abandoned, sibling.guid));
    assert!(b.npc_model(sibling.guid).is_none());
    assert!(a.npc_model(sibling.guid).is_some());
}

/// A scratch content directory holding only `quest_nodes.json`.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "osfr-t503-quest-nodes-{}-{name}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch content directory");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, content: &Value) -> io::Result<()> {
        self.write_file("quest_nodes.json", content)
    }

    fn write_file(&self, file: &str, content: &Value) -> io::Result<()> {
        fs::write(
            self.0.join(file),
            serde_json::to_vec(content).expect("node JSON"),
        )
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn node_file(drop_table: Value, pool_key: &str) -> Value {
    json!({
        "schema_version": 1,
        "node_types": [{
            "key": "tin-ore",
            "name": "Tin Ore",
            "model_id": 611,
            "scale": 1.0,
            "composite_effect_id": 5386,
            "interact_range": 12,
            "cursor_id": 17,
            "placement_y_offset": 0.0,
            "drop_table": drop_table,
        }],
        "pools": [{
            "key": "fixture-pool",
            "zone_definition_id": 1,
            "node_type": "tin-ore",
            "max_active_nodes": 1,
            "respawn_seconds": 30,
        }],
        "spawns": [{
            "id": 1,
            "pool_key": pool_key,
            "zone_definition_id": 1,
            "position": [0.0, 0.0, 0.0],
            "heading": 0.0,
        }],
    })
}

fn load_error(scratch: &Scratch, content: &Value) -> String {
    scratch.write(content).expect("scratch quest_nodes.json");
    GatheringNodes::load(scratch.path())
        .err()
        .expect("the bad quest node file must be refused")
        .to_string()
}

/// A spawn id is unique per node file, not across files: the tag byte gives each file its
/// own guid space. Before the base's tag byte was cleared, mining (2) and quest (3) spawn 1
/// both OR-ed to the same guid and `GatheringNodes::load` refused world entry.
#[test]
fn same_spawn_id_in_the_mining_and_quest_files_stays_distinct() {
    let mut mining = node_file(json!([]), "fixture-pool");
    mining["node_types"][0]["key"] = json!("copper");
    mining["node_types"][0]["name"] = json!("Copper Vein");
    mining["node_types"][0]["drop_table"] = json!([{"item_definition_id": 2739, "weight": 100}]);
    mining["pools"][0]["node_type"] = json!("copper");
    mining["spawns"][0]["position"] = json!([5.0, 0.0, 0.0]);
    let dir = Scratch::new("tag-space");
    dir.write_file("mining_nodes.json", &mining)
        .expect("scratch mining_nodes.json");
    dir.write(&node_file(json!([]), "fixture-pool"))
        .expect("scratch quest_nodes.json");
    let nodes = GatheringNodes::load(dir.path())
        .expect("a mining spawn 1 and a quest spawn 1 must not collide")
        .expect("both files place a node");
    assert_eq!(nodes.actors().count(), 2);
    let guids: BTreeSet<u64> = nodes.actors().map(|actor| actor.guid).collect();
    assert_eq!(guids.len(), 2, "two files' spawn 1 share one guid");
    let quest = nodes
        .actors()
        .find(|actor| actor.name == "Tin Ore")
        .expect("the quest pickup is placed")
        .guid;
    let mining = nodes
        .actors()
        .find(|actor| actor.name == "Copper Vein")
        .expect("the mining node is placed")
        .guid;
    assert_eq!(
        nodes.pickup_kind(quest),
        Some("tin-ore"),
        "the quest spawn is the pickup"
    );
    assert_eq!(
        nodes.pickup_kind(mining),
        None,
        "the mining spawn is a gather site"
    );
}

/// A pick of a node that is already hidden is "no change": it must not push the node's
/// return past the deadline set by the pick that actually hid it.
#[test]
fn repeated_pick_does_not_extend_the_hide() {
    let dir = Scratch::new("repeat-pick");
    dir.write(&node_file(json!([]), "fixture-pool"))
        .expect("scratch quest_nodes.json");
    let mut nodes = GatheringNodes::load(dir.path())
        .expect("valid quest nodes load")
        .expect("one quest node is placed");
    let guid = nodes.actors().next().expect("placed node").guid;
    assert!(nodes.sync(0, false).is_empty(), "no objective at load");
    nodes.set_pickup_objectives(BTreeSet::from(["tin-ore".to_owned()]));
    assert!(matches!(
        nodes.sync(0, false).as_slice(),
        [NodeChange::Show(_)]
    ));
    assert!(matches!(
        nodes.consume(guid, 1_000),
        Some(NodeChange::Hide {
            guid: hidden,
            companion: None
        }) if hidden == guid
    ));
    assert!(
        nodes.consume(guid, 20_000).is_none(),
        "a repeat pick reported a change"
    );
    assert!(
        nodes.sync(29_999, false).is_empty(),
        "the node regrew early"
    );
    let back = nodes.sync(31_000, false);
    assert!(
        matches!(back.as_slice(), [NodeChange::Show(actor)] if actor.guid == guid),
        "the repeat pick pushed the return past the pool's respawn time"
    );
}

#[test]
fn the_bog_log_draws_its_brown_cover_and_stars_only_for_the_active_objective() {
    use osfr_tools::{harvest_nodes::apply_node_changes, world::NpcVisibility};

    let mut nodes = shipped_nodes();
    let mut view = NpcVisibility::load(&content_dir()).unwrap();
    let key = "quest-block-loblog-bog-log";
    let book = nodes.actors().find(|a| nodes.pickup_kind(a.guid) == Some(key)).unwrap();
    let (guid, at) = (book.guid, book.position);
    apply_node_changes(&mut view, nodes.sync(0, false));
    assert!(view.model_of(guid).is_none());
    nodes.set_pickup_objectives(BTreeSet::from([key.to_owned()]));
    apply_node_changes(&mut view, nodes.sync(1, false));
    let book = npc_quest_chain::seen_from(&view, at)
        .into_iter()
        .find(|npc| npc.actor_id == guid)
        .expect("Bog Log in the Sinking Graveyard");
    assert_eq!(book.model_id, 797);
    assert_eq!(book.texture_alias, "Default0");
    assert_eq!(book.tint_alias, "brown");
    assert_eq!((book.name_string_id, book.hide_nameplate), (385051, 0));
    assert_eq!(book.unknown_float_51, 4.0, "no X prompt beyond the pickup reach");
    assert_eq!(book.composite_effect_id, 5192);
    assert_eq!(book.is_interactable, 1);
    nodes.set_pickup_objectives(BTreeSet::new());
    apply_node_changes(&mut view, nodes.sync(2, false));
    assert!(view.model_of(guid).is_none());
}

#[test]
fn quest_nodes_load_rejects_bad_rows() {
    // Control: the same shape loads one placed pickup.
    let good = Scratch::new("good");
    good.write(&node_file(json!([]), "fixture-pool"))
        .expect("scratch quest_nodes.json");
    let nodes = GatheringNodes::load(good.path())
        .expect("valid quest nodes load")
        .expect("one quest node is placed");
    assert_eq!(
        nodes.pickup_kinds().into_iter().collect::<BTreeSet<_>>(),
        BTreeSet::from(["tin-ore"])
    );
    assert_eq!(nodes.actors().count(), 1);

    let alias = Scratch::new("alias");
    let mut item = node_file(json!([]), "fixture-pool");
    item["node_types"][0]["tint_alias"] = json!("a".repeat(121));
    assert!(load_error(&alias, &item).contains("alias"));

    // A drop table would be a second, unaudited reward path.
    let drop = Scratch::new("drop");
    let error = load_error(
        &drop,
        &node_file(
            json!([{"item_definition_id": 11082, "weight": 100}]),
            "fixture-pool",
        ),
    );
    assert!(error.contains("drop table"), "{error}");

    // A spawn naming a pool the file does not define.
    let pool = Scratch::new("pool");
    let error = load_error(&pool, &node_file(json!([]), "missing-pool"));
    assert!(error.contains("unknown pool"), "{error}");

    // A pool naming an unknown node type.
    let kind = Scratch::new("kind");
    let mut content = node_file(json!([]), "fixture-pool");
    content["pools"][0]["node_type"] = json!("missing-node");
    let error = load_error(&kind, &content);
    assert!(error.contains("unknown node type"), "{error}");

    // The loader's 4 MiB file bound (1 MiB until L1202's quests passed it).
    let big = Scratch::new("big");
    fs::write(
        big.path().join("quest_nodes.json"),
        vec![b' '; (4 << 20) + 1],
    )
    .expect("scratch oversized file");
    let error = GatheringNodes::load(big.path())
        .err()
        .expect("an oversized quest node file must be refused")
        .to_string();
    assert!(error.contains("4 MiB"), "{error}");
}

/// Two wiring batches each made a `quest-crate` pool; the merge kept one pool of six for both
/// quests, so one quest's crates counted for the other and nine spots shared six live nodes.
/// Only Wintery Basin deliberately credits two quests for one personal blast.
#[test]
fn only_the_two_basin_quests_share_a_pickup_node_type() {
    let mut owners = std::collections::BTreeMap::<String, BTreeSet<u64>>::new();
    for entry in fs::read_dir(content_dir().join("quests")).expect("the shipped quest files") {
        let path = entry.expect("a quest file entry").path();
        let file: Value =
            serde_json::from_slice(&fs::read(&path).expect("a quest file")).expect("quest JSON");
        for quest in file["records"].as_array().expect("quest records") {
            for goal in quest["objectives"].as_array().expect("quest objectives") {
                if goal["kind"] == "collect_node" {
                    let node_type = goal["node_type"].as_str().expect("a node type");
                    let quest = quest["id"].as_u64().expect("a quest id");
                    owners.entry(node_type.to_owned()).or_default().insert(quest);
                }
            }
        }
    }
    // Not a pin: only proof that the walk above read the shipped pick-up steps.
    assert!(owners.len() >= 200, "only {} pick-up node types read", owners.len());
    owners.retain(|_, quests| quests.len() > 1);
    assert_eq!(
        owners.remove("quest-ice-hole-q3070038"),
        Some(BTreeSet::from([3_070_038, 3_958_668])),
        "only the crew and Breaking the Ice share the six holes",
    );
    assert!(owners.is_empty(), "pick-up node types shared between quests: {owners:?}");
}
