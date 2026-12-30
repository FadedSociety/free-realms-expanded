//! T889: what two clients on one shared gateway get from a field enemy click, from the derby
//! trainer, from the kart race NPC and from Pirate's Plunder's line. Every packet takes the socket path
//! (`Session::dispatch_message`, the shared-field step) through `test_support::Table`; nothing
//! calls an internal.
#[path = "fishing_fixtures.rs"]
#[allow(dead_code)] // the shared fixtures module also ships builders this test does not use
mod fixtures;
#[path = "../../../tests/support/pickup_packets.rs"]
mod pickup_packets;
#[path = "../../../tests/common/round70_content.rs"]
#[allow(dead_code)] // this test uses the paths, not the fixture builder
mod round70_content;
use super::test_support::{self, Scratch, Table};
use super::*;
use fixtures::{fish_option, npc};
use osfr_tools::{
    character_store::CharacterState,
    gameplay::{Gameplay, GameplayState},
};
use pickup_packets::said as says;

const HOOLIGAN: u64 = 100000004667;
const HOOLIGAN_AT: [f32; 3] = [-2033.0, -34.1, 634.0];
const ARCHER: u64 = 100000004675;
const ARCHER_AT: [f32; 3] = [-2090.0, -25.9, 694.0];
const WOLF: u64 = 131000102001;
const THUG: u64 = 100000003966;
const THUG_AT: [f32; 3] = [502.4146, 3.399731, 2168.283];
const MAD_JACK: u64 = 9000000391;
const MAD_JACK_AT: [f32; 3] = [-2253.199, -17.16412, 590.1331];
const JOHNNY: u64 = 9500000911;
const JOHNNY_AT: [f32; 3] = [-2255.642, -16.61412, 579.8773];
/// L096: the Wildwood Speedway turnstile actors the live server spawned (kart race, derby).
const KART_GATE: u64 = 9500001020;
const DERBY_GATE: u64 = 9500001021;
const TURNSTILE_AT: [f32; 3] = [-2268.808, -16.374, 586.806];
const BRAWLER: i32 = 43;
/// A job the opening ability table has no basic attack for (the starting job).
const NO_BASIC: i32 = 1;
/// "Demo Derby": the solo match's row on a gate that also lists the lobby (`derby_lobby.json`).
const DERBY_LABEL: u32 = 382_789;
/// "Demo Derby Lobby": the game lobby's row, lobby type 2.
const DERBY_LOBBY_LABEL: u32 = 3053;
const DERBY_LOBBY: u32 = 2;
const LEARN_LABEL: u32 = 412342;
const RACE_LABEL: u32 = 3052;
const MOVE_CLOSER: &str = "Move closer to attack.";
const SWITCH_JOB: &str = "Switch to a combat job before attacking.";

/// A fresh character (guid `guid`) standing at `at` in the open world on job `profile`.
fn player(
    content: &Path,
    guid: u64,
    at: [f32; 3],
    profile: i32,
) -> (CharacterState, GameplayState) {
    let mut character = Gateway::reference_state(&round70_content::reference()).unwrap();
    character.guid = guid;
    character.zone_id = 0;
    character.position = at;
    let mut game = Gameplay::load(content, None).unwrap();
    game.initialize_world(&character, 0).unwrap();
    let mut saved = game.state();
    let profiles = saved.profiles.as_mut().unwrap();
    profiles.unlocked.extend([NO_BASIC, BRAWLER, profile]);
    if profile == 35 {
        use osfr_tools::inventory::{EquippedItem, InventoryItem};
        // The Archer's bow in the Merry Vale native replay.
        let id = 760_000_001;
        saved.inventory.items.push(InventoryItem {
            id, definition_id: 75020, count: 1, tint: 0, consumed_count: 0, stored_count: 0,
            last_cast_time: 0, rental: None, ability_count: 0, activate_enabled: false,
        });
        saved.inventory.equipment.retain(|row| !(row.profile_id == profile && row.slot == 7));
        saved.inventory.equipment.push(EquippedItem { profile_id: profile, slot: 7, item_id: id, category: 7 });
        profiles.experience.insert(profile, 10_969);
    }
    profiles.active = profile;
    (character, saved)
}

/// Clients at `at`, one on each of `jobs`, entered and settled.
fn table<const N: usize>(tag: &str, at: [f32; 3], jobs: [i32; N]) -> Option<Table> {
    if !test_support::bin_test_target("t889") {
        return None;
    }
    let scratch = Scratch::new(tag);
    let content = test_support::repo_and_runtime_content(&scratch, &round70_content::source());
    let players: Vec<_> = jobs
        .iter()
        .enumerate()
        .map(|(index, job)| player(&content, index as u64 + 1, at, *job))
        .collect();
    let mut table = Table::new(scratch, &content, &round70_content::reference(), &players)?;
    table.tick(1_000);
    Some(table)
}

fn near_thug(metres: f32) -> [f32; 3] {
    [THUG_AT[0] + metres, THUG_AT[1], THUG_AT[2]]
}

fn menu(replies: &[Vec<u8>]) -> bool {
    replies
        .iter()
        .any(|reply| reply.starts_with(&[26, 0, 9, 0]))
}

fn health(table: &Table, guid: u64) -> u32 {
    table.field().health(guid).expect("the field enemy exists")
}

#[test]
fn raven_reveal_arms_the_field_and_accepts_a_real_attack_choice() {
    const RAVEN: u64 = 131000950336;
    let Some(mut table) = table("highroad", [-634., 2.45, 247.2], [BRAWLER]) else {
        return;
    };
    // A real login also ticks the player's own engine, preparing the dungeon
    // rosters after the shared field has taken ownership of the live enemies.
    tick_client(&mut table, 0, 1_100);
    for t in [5_500, 10_000, 14_500, 15_200, 15_350, 15_500] {
        table.tick(t);
    }
    let before = health(&table, RAVEN);
    assert!(table.server.sessions[&table.keys[0]].known_npcs.contains(&RAVEN));
    assert_eq!(table.field().target(RAVEN), Some(1));
    assert!(table.seen[0].iter().any(|p| p.starts_with(&[41, 0, 132, 0]) && p.last() == Some(&1)));
    let options = table.send(0, &npc(8, RAVEN, None), 15_600);
    assert!(menu(&options), "missing attack option: {options:?}");
    table.send(0, &npc(10, RAVEN, Some(103)), 15_700);
    assert!(health(&table, RAVEN) < before);
    table.tick(17_600);
    assert!(table.field().attack_clock(RAVEN).is_some());
    assert!(table.seen[0].iter().any(|p| p.starts_with(&[32, 0, 7, 0]) && p[4..12] == RAVEN.to_le_bytes()));
}

#[test]
fn both_clients_can_open_the_wolf_instance_but_neither_can_hit_its_starter() {
    let Some(mut table) = table("t889-fight", [-1898.204, -50.59, 307.902], [BRAWLER, BRAWLER]) else {
        return;
    };
    for index in 0..2 {
        let now = 2_000 + index as u64 * 1_000;
        let before = health(&table, WOLF);
        let opened = table.send(index, &npc(8, WOLF, None), now);
        assert!(!menu(&opened));
        assert!(opened.iter().any(|p| p.starts_with(&[41, 0, 107, 0])));
        table.send(index, &npc(10, WOLF, Some(103)), now + 100);
        assert_eq!(health(&table, WOLF), before, "a stale Attack must not hit a starter");
    }
}

#[test]
fn a_job_without_a_basic_attack_is_told_why_on_the_shared_field() {
    let Some(mut table) = table("t889-nobasic", near_thug(1.0), [BRAWLER, NO_BASIC]) else {
        return;
    };
    let before = health(&table, THUG);
    // Client 1 is on a job with no basic attack; it used to get silence for the Attack choice.
    assert!(menu(&table.send(1, &npc(8, THUG, None), 2_000)));
    let refused = table.send(1, &npc(10, THUG, Some(103)), 2_100);
    assert!(
        says(&refused, SWITCH_JOB),
        "the Attack choice says why: {refused:?}"
    );
    // The key-1 cast (36/10, bar 1, slot 0, kind 0, target) gets the client's cast failure.
    let mut cast = vec![36, 0, 10, 0];
    for word in [1_i32, 0, 0] {
        cast.extend(word.to_le_bytes());
    }
    cast.extend(THUG.to_le_bytes());
    let refused = table.send(1, &cast, 2_200);
    assert_eq!(
        refused,
        vec![osfr_tools::abilities::unsupported_cast_failure()],
        "the cast answers the client's own failure"
    );
    assert_eq!(
        health(&table, THUG),
        before,
        "a refused attack hurts nothing"
    );
    // The other client's fight is untouched by it.
    table.send(0, &npc(10, THUG, Some(103)), 3_000);
    assert!(health(&table, THUG) < before, "the brawler still fights in Sunstone");
}

#[test]
fn a_bow_click_auto_selects_attack_where_a_brawler_cannot_reach() {
    let Some(mut table) = table("bow-click", near_thug(8.0), [35, BRAWLER]) else { return };
    let before = health(&table, THUG);
    let melee = table.send(1, &npc(8, THUG, None), 2_000);
    assert!(!menu(&melee) && says(&melee, MOVE_CLOSER));
    let ranged = table.send(0, &npc(8, THUG, None), 2_100);
    let offer = ranged.iter().find(|p| p.starts_with(&[26, 0, 9, 0])).expect("bow in reach");
    assert_eq!(offer[12], 1, "the client automatically chooses Attack");
    assert_eq!(health(&table, THUG), before, "selection is not an extra swing");
    let choice = i32::from_le_bytes(offer[17..21].try_into().unwrap());
    table.send(0, &npc(10, THUG, Some(choice)), 2_200);
    let after = health(&table, THUG);
    assert!(after < before, "the selected enemy is hit");
    table.send(0, &npc(10, THUG, Some(choice)), 2_201);
    assert_eq!(health(&table, THUG), after, "same basic cooldown as key 1");
}
#[test]
fn a_click_beyond_reach_says_to_move_closer() {
    let Some(mut table) = table("t889-reach", near_thug(8.0), [BRAWLER, BRAWLER]) else {
        return;
    };
    for index in 0..2 {
        let replies = table.send(index, &npc(8, THUG, None), 2_000 + index as u64);
        assert!(!menu(&replies), "client {index}: no menu from 8 m");
        assert!(
            says(&replies, MOVE_CLOSER),
            "client {index}: told to move closer: {replies:?}"
        );
    }
}

#[test]
fn the_derby_trainer_grants_the_job_and_the_lobby_becomes_ready_for_both_clients() {
    let Some(mut table) = table("t889-derby", MAD_JACK_AT, [BRAWLER, BRAWLER]) else {
        return;
    };
    for index in 0..2 {
        let now = 2_000 + index as u64 * 10_000;
        let opened = table.send(index, &npc(8, MAD_JACK, None), now);
        let learn = fish_option(&opened, LEARN_LABEL).expect("the trainer offers the Learn row");
        let derby = fish_option(&opened, DERBY_LABEL).expect("the trainer offers the derby row");
        // "Become a Demo Derby driver" grants the job.
        let learned = table.send(index, &npc(10, MAD_JACK, Some(learn)), now + 100);
        assert!(
            says(&learned, "You learned the Demo Derby Driver job"),
            "{learned:?}"
        );
        // The lobby: the 39/16 offer, then the 41/107 that turns "Loading..." into Go.
        table.send(index, &npc(8, MAD_JACK, None), now + 200);
        let mut lobby = table.send(index, &npc(10, MAD_JACK, Some(derby)), now + 300);
        // L931: the choice zones into the arena; the offer waits for its load (Ready, Loaded).
        lobby.extend(table.send(index, &[13, 0], now + 301));
        lobby.extend(table.send(index, &[10, 0], now + 302));
        let offer = lobby
            .iter()
            .position(|reply| reply.starts_with(&[39, 0, 16]))
            .expect("the derby lobby offers its start dialog");
        let ready = lobby
            .iter()
            .position(|reply| reply.starts_with(&[41, 0, 107, 0]))
            .expect("the start dialog gets its ready signal");
        assert!(offer < ready, "the ready follows the offer");
        let (game, instance) = (&lobby[offer][11..15], &lobby[offer][3..7]);
        assert_eq!(
            &lobby[ready][4..8],
            game,
            "the ready names the offered game"
        );
        assert_eq!(
            &lobby[ready][8..12],
            instance,
            "the ready names the offered instance"
        );
        // Go is still answered (39/5 -> 39/17): the ready did not disturb the start.
        let mut go = vec![39, 0, 5];
        go.extend_from_slice(instance);
        go.extend((-1_i32).to_le_bytes());
        go.extend((-1_i32).to_le_bytes());
        let started = table.send(index, &go, now + 400);
        assert!(
            started.iter().any(|reply| reply.starts_with(&[39, 0, 17])),
            "{started:?}"
        );
    }
}

#[test]
fn the_kart_race_option_enters_the_race_zone_for_each_client() {
    let Some(mut table) = table("t889-race", TURNSTILE_AT, [BRAWLER, BRAWLER]) else {
        return;
    };
    for index in 0..2 {
        let now = 2_000 + index as u64 * 10_000;
        let opened = table.send(index, &npc(8, KART_GATE, None), now);
        let race = fish_option(&opened, RACE_LABEL).expect("the turnstile offers the race row");
        let entered = table.send(index, &npc(10, KART_GATE, Some(race)), now + 100);
        assert!(
            entered
                .iter()
                .any(|reply| reply.starts_with(&[31, 0, 11, 0])),
            "client {index}: the race zone load begins: {entered:?}"
        );
        assert!(
            entered
                .iter()
                .any(|reply| reply.starts_with(&[41, 0, 114, 0])),
            "client {index}: the kart session opens: {entered:?}"
        );
        let session = &table.server.sessions[&table.keys[index]];
        assert_eq!(session.gateway.state().zone_id, 48000001);
    }
}

/// L096 (owner 2026-11-01: the speedway gates, not NPCs, let you into the races): the two actors
/// the live server stood on the Wildwood turnstile offer the race and the derby; the racer who
/// stood in for the gate (Johnny Thunder) no longer offers the race.
#[test]
fn the_wildwood_turnstile_offers_the_race_and_the_derby() {
    let Some(mut gates) = table("t889-turnstile", TURNSTILE_AT, [BRAWLER, BRAWLER]) else {
        return;
    };
    let kart = gates.send(0, &npc(8, KART_GATE, None), 2_000);
    assert!(fish_option(&kart, RACE_LABEL).is_some(), "{kart:?}");
    let derby = gates.send(0, &npc(8, DERBY_GATE, None), 3_000);
    assert!(fish_option(&derby, DERBY_LABEL).is_some(), "{derby:?}");
    assert!(fish_option(&derby, RACE_LABEL).is_none());

    let Some(mut johnny) = table("t889-no-stand-in", JOHNNY_AT, [BRAWLER, BRAWLER]) else {
        return;
    };
    let menu = johnny.send(0, &npc(8, JOHNNY, None), 2_000);
    assert!(fish_option(&menu, RACE_LABEL).is_none(), "{menu:?}");
}

#[test]
fn both_clients_see_one_clickable_hooligan_per_body_without_field_health() {
    for (body, at) in [(HOOLIGAN, HOOLIGAN_AT), (ARCHER, ARCHER_AT)] {
        let Some(mut table) = table("t889-tent", [at[0] + 1.0, at[1], at[2]], [BRAWLER, BRAWLER])
        else {
            return;
        };
        table.tick(2_000);
        for index in 0..2 {
            let added: Vec<_> = table.seen[index]
                .iter()
                .filter(|reply| {
                    reply.starts_with(&[35, 0, 2, 0]) && reply[4..12] == body.to_le_bytes()
                })
                .collect();
            assert_eq!(added.len(), 1, "client {index} is shown {body} once");
            assert_eq!(
                i32::from_le_bytes(added[0][77..81].try_into().unwrap()),
                1,
                "client {index} should not see a hostile copy of {body}"
            );
            let now = 3_000 + index as u64 * 1_000;
            let before = health(&table, body);
            let opened = table.send(index, &npc(8, body, None), now);
            assert!(opened.iter().any(|p| p.starts_with(&[41, 0, 107, 0])));
            let card = opened.iter().find(|p| p.starts_with(&[41, 0, 114, 0])).unwrap();
            assert_eq!(&card[51..55], &674_i32.to_le_bytes(), "Hooligan panel for {body}");
            table.send(index, &npc(10, body, Some(103)), now + 100);
            assert_eq!(health(&table, body), before);
            assert!(!table.seen[index].iter().any(|p| {
                (p.starts_with(&[35, 0, 5, 0]) || p.starts_with(&[35, 0, 35, 0]))
                    && p[4..12] == body.to_le_bytes()
            }));
        }
    }
}

/// The sparkling plant near the Hooligan tent (collection spawn 830, `collection_nodes.json`):
/// each client within reach is shown it and a click gathers it. The server side of the click is
/// sound; whether the tent hides it from the pointer is a placement question for the client.
#[test]
fn the_collection_plant_near_the_hooligan_tent_is_shown_and_gathered_by_both_clients() {
    let at = [-2047.9564, -25.932749, 682.0194];
    let Some(mut table) = table("t889-plant", at, [BRAWLER, BRAWLER]) else {
        return;
    };
    table.tick(2_000);
    for index in 0..2 {
        let known = &table.server.sessions[&table.keys[index]].known_npcs;
        let plant = known
            .iter()
            .copied()
            .find(|guid| guid >> 40 == 0x4e_4f_44 && guid & 0xffff_ffff == 830)
            .expect("the plant is shown");
        let gathered = table.send(index, &npc(8, plant, None), 3_000 + index as u64 * 1_000);
        assert!(
            gathered
                .iter()
                .any(|reply| reply.starts_with(&[38, 0, 2, 0])),
            "client {index}: the click gathers the plant: {gathered:?}"
        );
    }
}

/// Opt-in, no timing assertions on a shared host. Includes one movement per client, staged
/// gameplay, interest, server-side saves, client ticks and queue drains; not kernel UDP latency.
#[test]
#[ignore = "private content load probe; use --nocapture --test-threads=1"]
fn busy_gateway_sweep() {
    use std::time::Instant;
    fn measure<const N: usize>() {
        let Some(mut clients) = table("busy-gateway", TURNSTILE_AT, [BRAWLER; N]) else {
            return;
        };
        let poses: Vec<_> = clients.keys.iter().map(|key| {
            let state = clients.server.sessions[key].gateway.state();
            [0.125, 0.0].map(|dx| {
                let mut body = vec![125, 0];
                body.extend(state.guid.to_le_bytes());
                let mut position = state.position;
                position[0] += dx;
                for value in position.into_iter().chain(state.rotation) {
                    body.extend(value.to_le_bytes());
                }
                body.extend([2, 255]);
                body
            })
        }).collect();
        let mut samples = Vec::with_capacity(40);
        for step in 0..42 {
            let now = 2_000 + step as u64 * 50;
            let start = Instant::now();
            for (index, frames) in poses.iter().enumerate() {
                clients.send(index, &frames[step % 2], now);
            }
            for index in 0..N {
                tick_client(&mut clients, index, now);
            }
            clients.tick(now);
            let elapsed = start.elapsed().as_micros();
            if step >= 2 {
                samples.push(elapsed);
            }
            for key in &clients.keys {
                let position = clients.server.sessions[key].gateway.state().position;
                assert_eq!(position[0], TURNSTILE_AT[0] + [0.125, 0.0][step % 2]);
            }
            for seen in &mut clients.seen {
                seen.clear();
            }
        }
        samples.sort_unstable();
        println!("busy clients={N} ticks={} p50_us={} p95_us={} max_us={} over_50ms={}",
            samples.len(), samples[19], samples[37], samples[39],
            samples.iter().filter(|&&us| us > 50_000).count());
    }
    measure::<2>();
    measure::<6>();
    measure::<16>();
}

#[test]
fn snowfight_calvin_full_lobby_requires_leader_and_four_personal_acceptances() {
    let at = [120.388, 22.07, 378.245];
    let Some(mut table) = table("snowfight-group", at, [BRAWLER; 4]) else { return };
    super::b1_event_effects::group_online_players(&mut table);
    for key in &table.keys {
        table.server.sessions.get_mut(key).unwrap().gateway.gameplay_mut().unwrap()
            .set_event_clock(Some(1_798_113_600_000));
    }
    let mut join = [0u8; 73];
    join[..4].copy_from_slice(&[141,0,3,0]);
    join[16..20].copy_from_slice(&51u32.to_le_bytes());
    join[20..28].copy_from_slice(&1u64.to_le_bytes());
    join[28..32].copy_from_slice(&table.server.world.social.group_of(1).unwrap().to_le_bytes());
    join[36..40].copy_from_slice(&369u32.to_le_bytes());
    table.send(3, &join, 1500);
    assert_eq!(table.server.world.snow_line.stats(), (0, 0));
    table.send(0, &join, 1600);
    assert_eq!(table.server.world.snow_line.stats(), (4, 0));
    room_routing::tick(&mut table.server, 1700);
    for i in 0..4 {
        assert!(table.server.world.tables.is_empty());
        let packets = table.drain(i, 1800 + i as u64);
        let invite = packets.iter().find(|p| p.starts_with(&[141,0,9,0])).expect("personal invite");
        let mut answer = vec![141,0,10,0];
        answer.extend_from_slice(&invite[4..12]);
        answer.push(1);
        answer.extend((i as u64 + 1).to_le_bytes());
        table.send(i, &answer, 1900 + i as u64);
        room_routing::tick(&mut table.server, 1900 + i as u64);
    }
    assert_eq!(table.server.world.tables.len(), 1);
    for i in 0..4 {
        tick_client(&mut table, i, 2000);
        assert_eq!(table.server.sessions[&table.keys[i]].gateway.state().zone_id, osfr_tools::snowfight::ZONE);
    }
    let location = |guid| table.server.membership.player_location(guid).unwrap().instance_id;
    assert!((2..=4).all(|guid| location(guid) == location(1)));
}

#[test]
fn snowfight_calvin_to_two_seat_queue_private_field_and_disconnect() {
    use osfr_tools::snowfight::{CALVIN, ZONE};
    let at = [120.388, 22.07, 378.245];
    let Some(mut table) = table("snowfight", at, [NO_BASIC, BRAWLER, NO_BASIC]) else { return };
    let mut join = [0u8; 73];
    join[..4].copy_from_slice(&[141,0,3,0]);
    join[16..20].copy_from_slice(&51u32.to_le_bytes());
    join[36..40].copy_from_slice(&369u32.to_le_bytes());
    let mut requests = Vec::new();
    for index in 0..2 {
        let guid = index as u64 + 1;
        let session = table.server.sessions.get_mut(&table.keys[index]).unwrap();
        session.gateway.gameplay_mut().unwrap().set_event_clock(Some(1_798_113_600_000));
        table.server.world.active_sessions.insert(guid, session.id);
        table.server.world.joined.insert(session.id);
        let menu = table.exchange_complete(index, &npc(8, CALVIN, None), 1500);
        let option = fish_option(&menu, 419545).expect("Calvin offers the match without Day 2");
        let list = table.exchange_complete(index, &npc(10, CALVIN, Some(option)), 1700);
        let row = list.iter().position(|p| p.starts_with(&[141,0,2,0])).unwrap();
        assert!(list[row+1..].iter().any(|p| p == &osfr_tools::matchmaking::snow_select()));
        join[20..28].copy_from_slice(&guid.to_le_bytes());
        let added = table.exchange_complete(index, &join, 2000);
        let ack = added.iter().find(|p| p.starts_with(&[141,0,4,0])).expect("queued");
        requests.push(ack[4..12].to_vec());
    }
    room_routing::tick(&mut table.server, 17_000);
    assert!(table.server.world.tables.is_empty(), "no implicit consent");
    for (i, request) in requests.into_iter().enumerate() {
        let asked = table.drain(i,17_000);
        assert!(asked.iter().any(|p| p.starts_with(&[141,0,9,0]) && p[4..12] == request));
        let mut answer = vec![141,0,10,0];
        answer.extend(request);
        answer.push(1);
        answer.extend(999u64.to_le_bytes()); // never authority for the answering character
        table.send(i, &answer, 17_100);
    }
    room_routing::tick(&mut table.server, 17_200);
    assert_eq!(table.server.world.tables.len(), 1);
    for i in 0..2 {
        tick_client(&mut table,i,17_300);
        assert_eq!(table.server.sessions[&table.keys[i]].gateway.state().zone_id, ZONE);
        assert_eq!(table.server.sessions[&table.keys[i]].gateway.snapshot().character.position, at);
        table.exchange_complete(i,&[13,0],17_410);
        let packets = table.exchange_complete(i,&[10,0],17_411);
        assert!(packets.iter().any(|p| p.starts_with(&[39,0,17])));
    }
    let instance = |guid| table.server.membership.player_location(guid).unwrap().instance_id;
    assert_eq!(instance(1),instance(2));
    assert_ne!(instance(1),instance(3));
    table.server.world.leave_rooms(2, 17_500);
    tick_client(&mut table,0,18_000);
    assert!(table.server.world.tables.is_empty());
    assert_eq!(table.server.sessions[&table.keys[0]].gateway.state().position, at);
}

/// One `Session::tick` of client `index`, as `Server::step` runs it.
pub(super) fn tick_client(table: &mut Table, index: usize, now: u64) {
    let key = table.keys[index];
    let server = &mut table.server;
    let mut session = server.sessions.remove(&key).unwrap();
    let result = session.tick(
        &server.options,
        now,
        &mut server.world,
        &mut server.membership,
        &mut server.sessions,
    );
    server.sessions.insert(key, session);
    result.unwrap();
}

fn lobby_request(sub: u8, words: &[u32]) -> Vec<u8> {
    let mut packet = vec![101, 0, sub];
    for word in words {
        packet.extend(word.to_le_bytes());
    }
    packet
}

/// Exercise the World loan and publication, not a pair of manually lent matches.
#[test]
fn treasure_war_quickplay_concession_settles_once_and_reopens_solo() {
    use osfr_tools::{
        hosted_table::TREASURE_WAR_LOBBY as KIND,
        kart_lobby_native::{TrailingBytes, decode_inner},
        minigame::movie_text,
    };
    const KEEPER: u64 = 100_000_002_504;

    fn movie(instance: i32, text: Option<&str>) -> Vec<u8> {
        let mut packet = vec![39, 0, if text.is_some() { 14 } else { 6 }];
        for word in [instance, -1, -1] {
            packet.extend(word.to_le_bytes());
        }
        if let Some(text) = text {
            packet.extend((text.len() as u32 + 1).to_le_bytes());
            packet.extend(text.as_bytes());
            packet.push(0);
        }
        packet
    }

    let runtime = round70_content::source();
    let reference = round70_content::reference();
    if !test_support::bin_test_target("treasure_war")
        || !runtime.join("inventory.json").is_file()
        || !reference.join("manifest.json").is_file()
    {
        return;
    }
    let scratch = Scratch::new("frx255");
    let content = test_support::repo_and_runtime_content(&scratch, &runtime);
    let file = content.join("treasure_war.json");
    let mut rules: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    rules["open"] = true.into();
    std::fs::remove_file(&file).unwrap();
    std::fs::write(&file, serde_json::to_vec(&rules).unwrap()).unwrap();
    let guids = [5308, 5309];
    let players = guids.map(|guid| player(&content, guid, [-1480.0, -39.5, -530.0], BRAWLER));
    let mut table = Table::new(scratch, &content, &reference, &players).unwrap();
    table.tick(1_000);
    for (index, guid) in guids.into_iter().enumerate() {
        // Direct world entry publishes the avatar without registering a social profile.
        let session = &table.server.sessions[&table.keys[index]];
        let id = session.id;
        let world = &mut table.server.world;
        let look = session.gateway.player_presentation(false).unwrap();
        world.players.set_presentation(id, look).unwrap();
        world.active_sessions.insert(guid, id);
        world.joined.insert(id);

        let catalog = table.exchange_complete(index, &[102, 0, 1, 0], 1_500);
        let body = catalog.iter().find_map(|p| decode_inner(p, TrailingBytes::Strict).ok()).unwrap().body;
        assert!(body.games.iter().any(|r| r.key == KIND && r.unknown == 727));
        assert!(body.display.iter().any(|r| r.key == 38 && r.locale_id == 6949 && r.text == b"727"));
        let opened = table.send(index, &npc(8, KEEPER, None), 2_000);
        let lobby = fish_option(&opened, 433324).expect("Jackson's Quickplay");
        let list = table.send(index, &npc(10, KEEPER, Some(lobby)), 2_100);
        assert!(list.iter().any(|p| p.starts_with(&[101, 0, 6]) && p.ends_with(&KIND.to_le_bytes())));
    }

    table.send(0, &lobby_request(5, &[1, 0, KIND, 1, 11, 3]), 2_900);
    assert!(table.server.world.rooms.room_of(guids[0]).is_none());
    let create = lobby_request(5, &[1, 0, KIND, 3, 11, 1, 20, 38, 13, 14]);
    table.send(0, &create, 2_920);
    let first = table.server.world.rooms.room_of(guids[0]).unwrap().id;
    let back = lobby_request(2, &[first, KIND]);
    let left = table.send(0, &back, 2_950);
    assert!(left.contains(&osfr_tools::lobby_wire::removed(first)));
    assert!(!left.iter().any(|p| p.starts_with(&[101, 0, 6])), "duplicate Show closes the list");
    assert!(table.drain(1, 2_960).contains(&osfr_tools::lobby_wire::removed(first)));
    let created = table.send(0, &create, 3_000);
    table.send(0, &back, 3_050); // A delayed Back must not remove the new room.
    let room = table.server.world.rooms.room_of(guids[0]).unwrap();
    assert_eq!(room.capacity, 2);
    assert!(!room.seats[0].first.is_empty());
    let joined = osfr_tools::lobby_wire::joined(room.id, KIND);
    let row = osfr_tools::lobby_wire::update(&room.row()).unwrap();
    let pos = |packet: &[u8]| created.iter().position(|p| p == packet).unwrap();
    assert!(pos(&joined) < pos(&row), "the row callback must see the creator's game id");
    let id = room.id;
    table.send(1, &lobby_request(1, &[id, KIND]), 3_100);
    room_routing::tick(&mut table.server, 8_300);
    let instances = [0, 1].map(|index| {
        assert_eq!(table.server.world.rooms.watching(guids[index]), None);
        assert_eq!(table.server.sessions[&table.keys[index]].gateway.hosted_table(), Some(u64::from(id)));
        let replies = table.drain(index, 8_350);
        let pos = |prefix: &[u8]| replies.iter().position(|p| p.starts_with(prefix)).unwrap();
        let offer = &replies[pos(&[39, 0, 16])];
        assert_eq!(&offer[11..15], &727i32.to_le_bytes());
        assert!(pos(&[39, 0, 17]) < pos(&[101, 0, 7]));
        i32::from_le_bytes(offer[3..7].try_into().unwrap())
    });
    let wallets = |t: &Table| [0, 1].map(|i| {
        t.server.sessions[&t.keys[i]].gateway.inventory_state().unwrap().coins
    });
    let [alpha, beta] = wallets(&table);
    let heard = |packets: &[Vec<u8>], text: &str| {
        packets.iter().any(|p| p.starts_with(&[39, 0, 14]) && movie_text(p).is_ok_and(|s| s.starts_with(text)))
    };
    let first = table.send(0, &movie(instances[0], Some("TW_Ready")), 8_400);
    assert!(heard(&first, "TW_Phase\twaiting\t"));
    let second = table.send(1, &movie(instances[1], Some("TW_Ready")), 8_500);
    assert!(heard(&second, "TW_Hand\t"));
    assert!(heard(&table.drain(0, 8_600), "TW_Hand\t"));
    table.send(0, &movie(instances[0], Some("TW_Play\t0")), 8_700);
    assert!(heard(&table.drain(1, 8_800), "TW_Duel\t-\t?\t0"));
    table.send(1, &movie(instances[1], None), 9_000);
    assert!(heard(&table.drain(0, 9_100), "TW_Phase\twon\t"));
    assert_eq!(wallets(&table), [alpha, beta]);
    let ack = movie(instances[0], Some("FRServer_GameOver"));
    for (now, count) in [(10_000, 1), (10_100, 0)] {
        let settled = table.send(0, &ack, now);
        assert_eq!(settled.iter().filter(|p| p.starts_with(&[39, 0, 18])).count(), count);
        assert_eq!(wallets(&table), [alpha + 5, beta]);
    }
    assert!(!table.server.world.tables.contains_key(&id));
    assert!(table.server.world.rooms.room(id).is_none());
    table.send(0, &[26, 0, 42, 0], 10_200);
    let mut play = vec![167, 0, 1, 2];
    play.extend(1078u32.to_le_bytes());
    play.extend(0u32.to_le_bytes());
    let replay = table.send(0, &play, 10_300);
    let offer = replay.iter().find(|p| p.starts_with(&[39, 0, 16])).expect("solo replay");
    assert_ne!(&offer[3..7], &instances[0].to_le_bytes());
    assert_eq!(&offer[11..15], &727i32.to_le_bytes());
}

#[test]
fn soccer_lobby_starts_one_match_with_two_or_six_players() {
    use osfr_tools::soccer_entry::SOCCER_LOBBY;

    fn start<const N: usize>() {
        let gate = 9_500_001_022;
        let Some(mut table) = table("frx243", [-154.305, -5.306, 248.930], [BRAWLER; N]) else {
            return;
        };
        for index in 0..N {
            let guid = index as u64 + 1;
            let id = table.server.sessions[&table.keys[index]].id;
            let first = ["April", "Beth", "Colin", "Dana", "Eli", "Fiona"][index];
            let world = &mut table.server.world;
            world.identities.insert(guid, SocialIdentity {
                account_id: guid + 10_000,
                character_guid: guid,
                name: SocialName::new(first, "Tester").unwrap(),
            });
            world.active_sessions.insert(guid, id);
            world.joined.insert(id);
            let opened = table.send(index, &npc(8, gate, None), 2_000);
            let lobby = fish_option(&opened, 3212).expect("Soccer Lobby");
            let list = table.send(index, &npc(10, gate, Some(lobby)), 2_100);
            assert!(list.iter().any(|r| r.starts_with(&[101, 0, 6])));
        }
        // Six seats, Snowhill, manual start (the captured 102/2 settings).
        let create = lobby_request(5, &[1, 0, SOCCER_LOBBY, 3, 16, 3, 17, 31, 13, 15]);
        table.send(0, &create, 3_000);
        let room = table.server.world.rooms.room_of(1).unwrap();
        let id = room.id;
        assert_eq!(room.capacity, 6);
        table.send(1, &lobby_request(1, &[id, DERBY_LOBBY]), 3_050);
        assert!(table.server.world.rooms.room_of(2).is_none());
        for index in 1..N {
            table.send(index, &lobby_request(1, &[id, SOCCER_LOBBY]), 3_100);
        }
        table.send(0, &lobby_request(3, &[id, SOCCER_LOBBY]), 3_200);
        room_routing::tick(&mut table.server, 8_300);
        for index in (0..N).rev() {
            let guid = index as u64 + 1;
            assert!(table.server.world.tables[&id].seated(guid));
            assert_eq!(table.server.world.rooms.watching(guid), None);
            tick_client(&mut table, index, 8_350);
            let zone = table.drain(index, 8_350);
            assert!(zone.iter().any(|p| p.starts_with(&[31, 0])), "seat {index}");
            table.send(index, &[13, 0], 8_400);
            let loaded = table.send(index, &[10, 0], 8_401);
            let offer = loaded.iter().find(|p| p.starts_with(&[39, 0, 16])).expect("soccer offer");
            assert_eq!(&offer[11..15], &43i32.to_le_bytes());
            assert_eq!(table.server.sessions[&table.keys[index]].gateway.hosted_table(), Some(u64::from(id)));
        }
        let membership = &table.server.membership;
        let arena = membership.player_location(1).unwrap().instance_id;
        assert_ne!(arena, 0);
        for guid in 1..=N as u64 {
            let member = membership.player_location(guid).unwrap();
            assert!(member.ready);
            assert_eq!(member.instance_id, arena, "one private pitch for the room");
        }
        table.server.world.leave_rooms(2, 8_500);
        let game = &table.server.world.tables[&id];
        assert!(!game.seated(2) && game.seated(1));
    }
    start::<2>();
    start::<6>();
}

/// The Demo Derby Lobby over the socket path: both clients open the list at the gate, one creates
/// a two-seat room, the other joins, the host starts, and after the countdown each client's own
/// tick zones it into the arena with one shared match. The cars are made for both when the second
/// client registers, and a client that leaves the world gives its car up to the other.
#[test]
fn two_clients_start_one_derby_from_the_lobby() {
    use osfr_tools::derby::{DerbyMessage, DerbyPhase, ParticipantKey, encode_inner};
    let Some(mut table) = table("t889-derby-room", MAD_JACK_AT, [BRAWLER, BRAWLER]) else {
        return;
    };
    let has = |replies: &[Vec<u8>], head: [u8; 3]| replies.iter().any(|r| r.starts_with(&head));
    // The rig's login stops short of `join_player`: name each character and its session, as the
    // world entry does, so the lobby can seat and reach them.
    for index in 0..2 {
        let (guid, id) = (index as u64 + 1, table.server.sessions[&table.keys[index]].id);
        let identity = SocialIdentity {
            account_id: guid + 10_000,
            character_guid: guid,
            name: SocialName::new(["Alpha", "Beta"][index], "Tester").unwrap(),
        };
        table.server.world.identities.insert(guid, identity);
        table.server.world.active_sessions.insert(guid, id);
        // Joined, as `join_player` leaves a session (the rig has its registry row already): a
        // zone change then runs `zone_out` and `leave_player`.
        assert!(table.server.world.players.get(id).is_some(), "the rig registered the player");
        table.server.world.joined.insert(id);
    }
    for index in 0..2 {
        let opened = table.send(index, &npc(8, MAD_JACK, None), 2_000);
        let lobby = fish_option(&opened, DERBY_LOBBY_LABEL).expect("the gate lists its lobby");
        let list = table.send(index, &npc(10, MAD_JACK, Some(lobby)), 2_100);
        assert!(has(&list, [101, 0, 6]), "client {index}: the lobby's list opens");
    }
    // Max Players 2, Enable AI yes, Total Time 120 s, as the panel's 101/5 carries them.
    let create = lobby_request(5, &[1, 0, DERBY_LOBBY, 3, 1, 1, 8, 14, 10, 19]);
    assert!(has(&table.send(0, &create, 3_000), [101, 0, 1]), "the host is seated");
    assert!(has(&table.drain(1, 3_000), [101, 0, 4]), "the other list gets the row");
    let id = table.server.world.rooms.room_of(1).unwrap().id;
    assert_eq!(table.server.world.rooms.room(id).unwrap().capacity, 2, "the host's Max Players");
    assert!(has(&table.send(1, &lobby_request(1, &[id, DERBY_LOBBY]), 3_100), [101, 0, 1]));
    assert!(has(&table.send(0, &lobby_request(3, &[id, DERBY_LOBBY]), 3_200), [101, 0, 3]));
    assert!(has(&table.drain(1, 3_200), [101, 0, 3]), "both seats count down");

    room_routing::tick(&mut table.server, 8_300);
    assert!(table.server.world.tables.contains_key(&id), "the countdown opened the match");
    let register = |guid: u64| {
        let key = ParticipantKey(guid);
        encode_inner(&DerbyMessage::RegisterPlayer { key, unknown_key: 0 }).unwrap()
    };
    let phase = |table: &Table| match table.server.world.tables.get(&id) {
        Some(osfr_tools::hosted_table::HostedTable::Derby(derby)) => Some(derby.service().phase()),
        _ => None,
    };
    // 101/7 destroys the object the stock launch callbacks test. Keep it through zoning.
    for index in 0..2 {
        let closed = table.drain(index, 8_300);
        assert!(!closed.contains(&osfr_tools::lobby_wire::close()));
        assert!(!closed.iter().any(|packet| packet.starts_with(&[31, 0])));
    }
    // The guest can load and register before the host even starts loading.
    let mut instances = Vec::new();
    for index in [1, 0] {
        tick_client(&mut table, index, 8_350);
        for guid in [1, 2] {
            let seated = table.server.world.tables[&id].seated(guid);
            assert!(seated, "client {index} zoning in: driver {guid} keeps the seat");
            assert_eq!(table.server.world.rooms.watching(guid), None, "the list stays closed");
        }
        assert_eq!(phase(&table), Some(DerbyPhase::Starting), "no setup before both registered");
        let mut start = table.drain(index, 8_350);
        assert!(start.iter().any(|packet| packet.starts_with(&[31, 0])), "the seat zones in");
        assert!(!has(&start, [39, 0, 16]), "the match state waits for Loaded");
        start.extend(table.send(index, &[13, 0], 8_400));
        assert!(!has(&start, [101, 0, 7]), "the lobby survives the zone transition");
        let loaded = table.send(index, &[10, 0], 8_401);
        let offer = loaded.iter().position(|r| r.starts_with(&[39, 0, 16])).expect("register state");
        let go = loaded.iter().position(|r| r.starts_with(&[39, 0, 17])).expect("GameIsLaunching");
        let close = loaded.iter().position(|r| r.as_slice() == [101, 0, 7]).expect("close list");
        assert!(offer < go && go < close,
            "client {index}: launch the registered game before destroying its lobby");
        assert_eq!(&loaded[go][3..15], &loaded[offer][3..15], "launch this instance, not another");
        instances.push(loaded[offer][3..7].to_vec());
        if index == 1 {
            table.send(1, &register(2), 8_500);
        }
    }
    assert_eq!(instances[0], instances[1], "one match");
    let heads = |replies: &[Vec<u8>]| -> Vec<Vec<u8>> {
        replies.iter().map(|reply| reply[..reply.len().min(3)].to_vec()).collect()
    };
    // The match is set up when the second client registers: state 3 goes to both, the sender in
    // its own replies and the client that waited through the relay.
    table.drain(1, 9_000);
    let own = table.send(0, &register(1), 9_100);
    assert_eq!(phase(&table), Some(DerbyPhase::WaitingForState(3)));
    assert_eq!(own.iter().filter(|r| r.starts_with(&[34, 0, 1])).count(), 1, "the sender's own setup, once: {:?}", heads(&own));
    let relayed = table.drain(1, 9_100);
    assert_eq!(relayed.iter().filter(|r| r.starts_with(&[34, 0, 1])).count(), 1, "the same for the client that waited, once: {:?}", heads(&relayed));
    // Each state gate takes both clients' acknowledgements, whichever comes last.
    let ack = |guid: u64| encode_inner(&DerbyMessage::PlayerPhase { key: ParticipantKey(guid), phase: 3 }).unwrap();
    table.send(1, &ack(2), 9_200);
    assert_eq!(phase(&table), Some(DerbyPhase::WaitingForState(3)));
    table.send(0, &ack(1), 9_300);
    assert_eq!(phase(&table), Some(DerbyPhase::WaitingForState(4)));

    // A client that leaves the world gives its car up; the other is told, and the room is its own.
    let gone = table.server.world.leave_rooms(2, 9_400);
    assert!(!gone.is_empty(), "the other driver hears the car go");
    assert!(table.server.world.tables.contains_key(&id));
    assert!(table.server.world.rooms.room_of(2).is_none());
    table.server.world.leave_rooms(1, 9_500);
    assert!(!table.server.world.tables.contains_key(&id), "the last driver out closes the match");
}

/// A room whose only driver never registers: the start times out on them in the real room tick,
/// the settled match leaves the World, and the driver's own next tick takes them out of the game
/// and the seat.
#[test]
fn a_start_that_times_out_on_its_only_driver_leaves_no_table_and_frees_them() {
    let Some(mut table) = table("t889-derby-timeout", MAD_JACK_AT, [BRAWLER, BRAWLER]) else {
        return;
    };
    let id = table.server.sessions[&table.keys[0]].id;
    let name = SocialName::new("Alpha", "Tester").unwrap();
    let identity = SocialIdentity { account_id: 10_001, character_guid: 1, name };
    table.server.world.identities.insert(1, identity);
    table.server.world.active_sessions.insert(1, id);
    let opened = table.send(0, &npc(8, MAD_JACK, None), 2_000);
    let lobby = fish_option(&opened, DERBY_LOBBY_LABEL).expect("the gate lists its lobby");
    table.send(0, &npc(10, MAD_JACK, Some(lobby)), 2_100);
    table.send(0, &lobby_request(5, &[1, 0, DERBY_LOBBY, 2, 1, 16, 8, 14]), 3_000);
    let room = table.server.world.rooms.room_of(1).unwrap().id;
    table.send(0, &lobby_request(3, &[room, DERBY_LOBBY]), 3_200);
    room_routing::tick(&mut table.server, 8_300);
    tick_client(&mut table, 0, 8_350);
    table.drain(0, 8_350);
    table.send(0, &[13, 0], 8_400);
    table.send(0, &[10, 0], 8_401);
    let gateway = |table: &Table| table.server.sessions[&table.keys[0]].gateway.clone();
    assert!(gateway(&table).gameplay().unwrap().derby_active());

    room_routing::tick(&mut table.server, 8_500);
    assert!(table.server.world.tables.contains_key(&room), "inside the deadline");
    room_routing::tick(&mut table.server, 8_500 + 120_000);
    assert!(!table.server.world.tables.contains_key(&room), "the settled match is removed");
    assert!(table.server.world.rooms.room(room).is_none(), "and its room");

    tick_client(&mut table, 0, 129_000);
    let out = table.drain(0, 129_000);
    assert!(out.iter().any(|reply| reply.starts_with(&[39, 0, 19])), "the client's game goes");
    assert!(!gateway(&table).gameplay().unwrap().derby_active(), "the driver is out");
    assert_eq!(gateway(&table).hosted_table(), None);
}

/// A client's UpdateShipPhysics (94/16, 113 bytes after the header): its ship at `at`, bow north,
/// standing still, as `00ca7350` writes it.
fn ship_report(guid: u64, at: [f32; 3]) -> Vec<u8> {
    let mut packet = vec![94, 0, 16, 0];
    packet.extend(guid.to_le_bytes());
    packet.extend([0; 9]);
    let rows = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    for value in rows.into_iter().chain([at[0], at[1], at[2], 1.0]) {
        packet.extend(f32::to_le_bytes(value));
    }
    packet.extend([0; 32]);
    packet
}

fn invited_pirates(tag: &str) -> (Table, osfr_tools::ship_combat::Content, u32) {
    let mut table = table(tag, MAD_JACK_AT, [BRAWLER; 2])
        .expect("the gateway reference is required for the two-sailor test");
    let content = osfr_tools::ship_combat::Content::load(
        &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content"),
    ).unwrap().expect("shipped Pirate arenas");

    // Direct test logins need social identities, but no pre-existing group.
    for (index, first) in ["Alpha", "Beta"].into_iter().enumerate() {
        let session = &table.server.sessions[&table.keys[index]];
        let identity = SocialIdentity {
            account_id: session.account_guid,
            character_guid: session.character_guid,
            name: SocialName::new(first, "").unwrap(),
        };
        let world = &mut table.server.world;
        world.identities.insert(session.character_guid, identity.clone());
        world.social.register(SocialLists::new(identity).unwrap()).unwrap();
        world.social.login(session.character_guid).unwrap();
        world.active_sessions.insert(session.character_guid, session.id);
        world.joined.insert(session.id);
        assert_eq!(world.social.group_of(session.character_guid), None);
    }
    let lobby = osfr_tools::base_ui::execute_script("Pirates.Play", &[]).unwrap();
    assert!(table.send(0, &test_support::portal_play(1059), 2_000).contains(&lobby));

    // Invite Friends sends an empty inviter and names the other player, not their guid.
    let mut invite = vec![40, 0, 1, 0];
    invite.extend([0; 28]); // inviter guid and empty NameData
    invite.extend([0; 20]); // invitee guid and three NameData fields
    invite.extend(4_u32.to_le_bytes());
    invite.extend(b"Beta");
    invite.extend([0; 28]); // empty last name, no group, five trailing dwords
    table.send(0, &invite, 2_010);
    let mut answer = table.drain(1, 2_020).into_iter()
        .find(|p| p.starts_with(&[40, 0, 1, 0])).expect("Beta received the invitation");
    // 40/4 echoes the actual 40/1 identity pair and token, then the accept byte.
    let tail = answer.len() - 20;
    let token = u32::from_le_bytes(answer[tail - 4..tail].try_into().unwrap());
    assert_ne!(token, 0);
    answer[2] = 4;
    answer.insert(tail, 1);
    table.send(1, &answer, 2_030);
    let social = &table.server.world.social;
    let group = social.group_of(1).expect("leader's group");
    assert_eq!(social.group_leader(group), Some(1));
    assert_eq!(social.group_of(2), Some(group));
    assert!(table.server.world.pirate_queue.is_empty());
    (table, content, token)
}

fn queue_invited_pirates(
    table: &mut Table,
    content: &osfr_tools::ship_combat::Content,
    queued: u64,
) -> (u32, [i32; 2], u64) {
    let rules = content.queue.as_ref().expect("shared Pirate queue");
    let has = |packets: &[Vec<u8>], head: &[u8]| packets.iter().any(|p| p.starts_with(head));
    let mut join = vec![141, 0, 3, 0];
    join.extend([0; 12]);
    join.extend(rules.queue_id.to_le_bytes());
    assert!(has(&table.send(0, &join, queued), &[141, 0, 4, 0]));
    assert!(table.server.world.pirate_queue.waiting().eq([1]));
    let formed = queued + u64::from(rules.wait_seconds) * 1_000;
    room_routing::tick(&mut table.server, formed);
    let world = &table.server.world;
    assert!(world.pirate_queue.is_empty());
    assert_eq!(world.tables.len(), 1);
    let (&id, hosted) = world.tables.iter().next().unwrap();
    assert!(hosted.seated(1) && hosted.seated(2));
    let osfr_tools::hosted_table::HostedTable::Pirates(game) = hosted else {
        panic!("expected a shared Pirate table");
    };
    let arena = &content.arenas[game.fleet.arena];
    let mut runs = [0; 2];
    for (i, run) in runs.iter_mut().enumerate() {
        tick_client(table, i, formed + 10);
        let replies = table.exchange_complete(i, &[141, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0], formed + 20);
        assert!(!has(&replies, &[31, 0]), "still at the dock before Go");
        let card = replies.iter().find(|p| p.starts_with(&[39, 0, 16])).expect("own offer");
        *run = i32::from_le_bytes(card[3..7].try_into().unwrap());
        assert_eq!(card[11..15], arena.minigame_id.to_le_bytes());
    }
    assert_ne!(runs[0], runs[1]);
    for (i, run) in runs.iter().enumerate() {
        let mut go = vec![39, 0, 5];
        go.extend(run.to_le_bytes());
        go.extend([255; 8]);
        let zoned = table.exchange_complete(i, &go, formed + 100);
        assert!(zoned.iter().any(|p| p.starts_with(&[31, 0])
            && p.windows(arena.scene.len()).any(|s| s == arena.scene.as_bytes())));
        let mut loaded = table.exchange_complete(i, &[13, 0], formed + 200);
        loaded.extend(table.exchange_complete(i, &[10, 0], formed + 201));
        let count = loaded.iter().find(|p| p.starts_with(&[94, 0, 7, 0])).unwrap();
        assert_eq!(count[4..8], 2_u32.to_le_bytes());
        assert_eq!(count[8..12], ((arena.docks.len() - 2) as u32).to_le_bytes());
    }

    let ready = [94, 0, 3, 0, 0x1a, 0, 0, 0];
    let countdown = [94, 0, 2, 0, 5, 0, 0, 0];
    assert!(!has(&table.send(0, &ready, formed + 300), &countdown));
    assert!(has(&table.send(1, &ready, formed + 400), &countdown));
    assert!(has(&table.drain(0, formed + 400), &countdown));
    let playing = formed + 500 + u64::from(content.countdown_seconds) * 1_000;
    for i in 0..2 {
        tick_client(table, i, playing);
        table.drain(i, playing);
    }
    // Observe each ship at its own dock and then underway from the other session.
    for step in 0..=1 {
        for i in 0..2 {
            let guid = i as u64 + 1;
            let mut at = arena.docks[i].bank;
            at[2] += step as f32 * 2.0;
            let now = playing + 100 + step * 500 + i as u64 * 10;
            table.send(i, &ship_report(guid, at), now);
            assert!(table.drain(1 - i, now).iter().any(|packet|
                osfr_tools::ship_combat::ship_position(packet) == Some((guid, at))
            ), "peer did not see ship {guid} at {at:?}");
        }
    }
    (id, runs, playing)
}

fn leave_invited_pirates(table: &mut Table, id: u32, runs: [i32; 2], playing: u64) {
    let has = |packets: &[Vec<u8>], head: &[u8]| packets.iter().any(|p| p.starts_with(head));
    for (i, run) in runs.iter().enumerate() {
        let now = playing + 1_000 + i as u64 * 4_000;
        let coins = table.server.sessions[&table.keys[i]].gateway.gameplay().unwrap().inventory_state().coins;
        let mut leave = vec![41, 0, 109, 0];
        leave.extend(0_u32.to_le_bytes());
        leave.extend(run.to_le_bytes());
        assert!(has(&table.send(i, &leave, now), &[41, 0, 121, 0]));
        table.send(i, &[26, 0, 42, 0], now + 50);
        tick_client(table, i, now + 3_000);
        let back = table.exchange_complete(i, &[13, 0], now + 3_100);
        assert!(has(&back, &[31, 0]), "ship {i} did not return to the world");
        table.exchange_complete(i, &[10, 0], now + 3_101);
        let gateway = &table.server.sessions[&table.keys[i]].gateway;
        assert!(gateway.hosted_table().is_none() && gateway.is_world_loaded());
        assert_eq!(gateway.gameplay().unwrap().inventory_state().coins, coins);
        assert!(!table.seen[i].iter().any(|p| p.starts_with(&[39, 0, 45])
            && p[3..7] == run.to_le_bytes()), "no wheel for a forfeit");
        if i == 0 {
            assert!(table.server.world.tables[&id].seated(2), "leader exit stranded the invitee");
        }
    }
    assert!(table.server.world.tables.is_empty() && table.server.world.pirate_queue.is_empty());
}

#[test]
fn pirates_invite_by_name_joins_two_moving_ships_from_one_request() {
    if !test_support::bin_test_target("t889") {
        return;
    }
    let (mut table, content, token) = invited_pirates("t889-pirates-invite");
    let (id, runs, playing) = queue_invited_pirates(&mut table, &content, 2_100);
    leave_invited_pirates(&mut table, id, runs, playing);
    for history in &table.seen {
        assert!(!history.iter().any(|p| p.starts_with(&[39, 0, 45])), "no wheel for a forfeit");
    }
    println!("PIRATES_INVITE_TWO_RETURNED token={token} table={id} runs={runs:?}");
}

#[test]
fn pirates_invited_pair_banks_sinks_settles_and_sails_again() {
    if !test_support::bin_test_target("t889") {
        return;
    }
    use osfr_tools::{hosted_table::HostedTable, ship_combat};
    let (mut table, content, token) = invited_pirates("t889-pirates-paid");
    let group = table.server.world.social.group_of(1).unwrap();
    let (id, runs, playing) = queue_invited_pirates(&mut table, &content, 2_100);
    let HostedTable::Pirates(game) = &table.server.world.tables[&id] else { unreachable!() };
    let arena = &content.arenas[game.fleet.arena];
    let home = arena.docks[0].bank;
    let chest = arena.pickups[0];
    let travel = |a: [f32; 3], b: [f32; 3]| {
        let metres = (a[0] - b[0]).hypot(a[2] - b[2]);
        ((metres / content.treasure.max_speed).ceil() as u64 + 1) * 1_000
    };
    let inventory = |t: &Table, i: usize| {
        let state = t.server.sessions[&t.keys[i]].gateway.gameplay().unwrap().inventory_state();
        let mut items = std::collections::BTreeMap::<i32, u32>::new();
        for item in &state.items {
            *items.entry(item.definition_id).or_default() += item.count;
        }
        (state.coins, items)
    };
    let mut expected = [inventory(&table, 0), inventory(&table, 1)];
    let mut now = playing + 1_000 + travel(home, chest);
    let gone = [94, 0, 29, 0, 1, 0, 0, 0];
    assert!(table.send(0, &ship_report(1, chest), now).iter().any(|p| p.starts_with(&gone)));
    assert!(table.drain(1, now).iter().any(|p| p.starts_with(&gone)));
    now += travel(chest, home);
    let value = content.treasure.value;
    assert_eq!(value, 3_250);
    let banked = ship_combat::player_gold(1, value, 0, value);
    assert!(table.send(0, &ship_report(1, home), now).contains(&banked));
    assert!(table.drain(1, now).contains(&banked));

    // Beta sinks Alpha off Alpha's pad. The kill breaks ties, not a lead in banked gold.
    let cave = arena.docks[0].enter;
    let abeam = [cave[0] - 30.0, cave[1], cave[2]];
    now += travel(home, cave).max(travel(arena.docks[1].bank, abeam));
    table.send(0, &ship_report(1, cave), now);
    table.send(1, &ship_report(2, abeam), now);
    let mut fire = vec![94, 0, 20, 0];
    fire.extend([0; 16]);
    fire.extend(1_u32.to_le_bytes());
    let limit = now + 60_000;
    let mut fired = false;
    let kill = ship_combat::player_gold(2, 0, 1, value);
    loop {
        fired |= table.send(1, &fire, now).iter().any(|p| p.starts_with(&[94, 0, 26, 0]));
        now += 1_000;
        tick_client(&mut table, 0, now);
        let hits = table.drain(0, now);
        let gunner = table.drain(1, now);
        if hits.contains(&kill) {
            assert!(fired && gunner.contains(&kill));
            assert!(hits.iter().any(|p| p.starts_with(&[94, 0, 17, 0])
                && p[4..12] == 1_u64.to_le_bytes() && p[16..20] == 0_i32.to_le_bytes()));
            break;
        }
        assert!(now < limit, "Beta's broadside did not sink Alpha");
    }
    now += ((content.zone_config["MaxSinkingTime"] + content.zone_config["RespawnTime"]) * 1000.0) as u64;
    tick_client(&mut table, 0, now);
    let reset = table.drain(0, now).into_iter().find(|p| p.starts_with(&[94, 0, 11, 0])
        && p[4..12] == 1_u64.to_le_bytes()).expect("Alpha refloated");
    assert_eq!(reset[60..64], home[0].to_le_bytes());
    assert_eq!(reset[68..72], home[2].to_le_bytes());
    assert!(table.drain(1, now).contains(&reset));
    now += 2_000;
    tick_client(&mut table, 0, now);
    assert!(table.drain(0, now).iter().any(|p| p.starts_with(&[94, 0, 17, 0])
        && p[4..12] == 1_u64.to_le_bytes()
        && p[16..20] == content.opening_ship().health.to_le_bytes()));
    table.drain(1, now);

    let over = playing + (content.zone_config["PlayTime"] * 1000.0) as u64;
    assert!(now < over);
    let from = [table.seen[0].len(), table.seen[1].len()];
    for i in 0..2 {
        assert_eq!(inventory(&table, i), expected[i], "no pay during play");
        tick_client(&mut table, i, over);
        table.drain(i, over);
    }
    let HostedTable::Pirates(game) = &table.server.world.tables[&id] else { unreachable!() };
    assert_eq!(game.fleet.game.state(), ship_combat::GAME_OVER);
    assert_eq!(game.fleet.plunder.placement(1), 1, "including AI ships");
    assert!(game.fleet.plunder.placement(2) > 1);
    let close = [94, 0, 3, 0, 0, 8, 0, 0];
    let word = |p: &[u8], at: usize| u32::from_le_bytes(p[at..at + 4].try_into().unwrap());
    let mut deltas = [0; 2];
    for (i, run) in runs.iter().enumerate() {
        let ended = table.exchange_complete(i, &close, over + 10);
        let mut results = ended.iter().filter(|p| p.starts_with(&[39, 0]));
        for sub in [14, 18, 47, 45, 19] {
            let packet = results.next().expect("missing result packet");
            assert_eq!(packet[2], sub);
            assert_eq!(packet[3..7], run.to_le_bytes());
            assert_eq!(word(packet, 11), arena.minigame_id);
            if sub == 14 {
                let verdict = b"OnGameWonMsg\0";
                assert_eq!(word(packet, 15) as usize, verdict.len());
                assert_eq!(&packet[19..], verdict);
            } else if sub == 18 {
                assert_eq!(packet[15], 1, "both finishers qualify for the wheel");
                assert_eq!(word(packet, 24), if i == 0 { value } else { 0 });
            }
        }
        assert!(results.next().is_none(), "unexpected extra result packet");
        table.send(i, &close, over + 20);
        let history = &table.seen[i];
        let offer = history.iter().find(|p| p.starts_with(&[39, 0, 16])
            && p[3..7] == run.to_le_bytes()).unwrap();
        let once = |head: &[u8]| {
            let mut packets = history[from[i]..].iter().filter(|p| p.starts_with(head));
            let p = packets.next().expect("missing settlement packet");
            assert!(packets.next().is_none(), "duplicate {head:?}");
            p
        };
        let wheel = once(&[39, 0, 45]);
        let bundle = &wheel[15..];
        let (coins, items) = &mut expected[i];
        deltas[i] = content.win_coins;
        match word(bundle, 61) {
            0 => {
                assert_eq!(word(bundle, 1), arena.wheel_coins);
                deltas[i] += arena.wheel_coins;
            }
            1 => {
                assert_eq!(word(bundle, 1), 0);
                assert_eq!(word(bundle, 65), 1);
                let row = &bundle[65..103];
                assert!(offer.windows(row.len()).any(|w| w == row), "own preview item and tint");
                let quantity = word(bundle, 82);
                let item = word(bundle, 86) as i32;
                assert!(arena.prizes.iter().any(|p| p.item_id == item && p.quantity == quantity));
                *items.entry(item).or_default() += quantity;
            }
            n => panic!("unexpected wheel item count {n}"),
        }
        *coins += deltas[i];
        assert_eq!(word(once(&[38, 0, 19, 0]), 4), *coins);
        let displayed = once(&[50, 0, 1]);
        assert_eq!(word(displayed, 4), deltas[i]);
        assert_eq!(displayed[48..56], (i as u64 + 1).to_le_bytes());
        assert_eq!(inventory(&table, i), expected[i]);
    }
    for i in 0..2 {
        table.send(i, &[26, 0, 42, 0], over + 30);
        tick_client(&mut table, i, over + 5_000);
        let back = table.exchange_complete(i, &[13, 0], over + 5_100);
        assert!(back.iter().any(|p| p.starts_with(&[31, 0])));
        table.exchange_complete(i, &[10, 0], over + 5_101);
        let gateway = &table.server.sessions[&table.keys[i]].gateway;
        assert!(gateway.hosted_table().is_none() && gateway.is_world_loaded());
        assert_eq!(table.server.world.social.group_of(i as u64 + 1), Some(group));
    }
    assert!(table.server.world.tables.is_empty() && table.server.world.pirate_queue.is_empty());
    let lobby = osfr_tools::base_ui::execute_script("Pirates.Play", &[]).unwrap();
    assert!(table.send(0, &test_support::portal_play(1059), over + 5_200).contains(&lobby));
    let (next, fresh, started) = queue_invited_pirates(&mut table, &content, over + 5_300);
    assert_ne!(next, id);
    assert!(fresh.iter().all(|run| !runs.contains(run)));
    leave_invited_pirates(&mut table, next, fresh, started);
    for i in 0..2 {
        assert_eq!(inventory(&table, i), expected[i], "replay must not pay again");
        assert_eq!(table.seen[i].iter().filter(|p| p.starts_with(&[39, 0, 45])).count(), 1);
    }
    println!("PIRATES_INVITE_TWO_PAID token={token} table={id} runs={runs:?} bank={value} kill=2->1 deltas={deltas:?} replay={next} fresh={fresh:?}");
}

#[test]
fn two_clients_sail_one_pirates_match_from_the_line() {
    sail_one_pirates_match::<2>("t889-pirates-partial");
}

#[test]
fn four_clients_sail_one_pirates_match_from_the_line() {
    sail_one_pirates_match::<4>("t889-pirates-four");
}

#[test]
fn five_clients_sail_one_pirates_match_from_the_line() {
    sail_one_pirates_match::<5>("t889-pirates-full");
}

/// A full queue starts immediately. A partial one waits; both run the real
/// shared gateway, character transactions, roster and per-session relays.
fn sail_one_pirates_match<const N: usize>(tag: &str) {
    let Some(mut table) = table(tag, MAD_JACK_AT, [BRAWLER; N]) else {
        return;
    };
    let mut names = Vec::with_capacity(N);
    let has = |replies: &[Vec<u8>], head: &[u8]| replies.iter().any(|r| r.starts_with(head));
    for index in 0..N {
        let (guid, id) = (index as u64 + 1, table.server.sessions[&table.keys[index]].id);
        if N == 4 && index == 1 {
            // Use the direct avatar's real name: gameplay commits republish this look.
            let look = table.server.sessions[&table.keys[index]].gateway.player_presentation(false).unwrap();
            assert!(!look.first_name.is_empty());
            names.push(format!("{} {}", look.first_name, look.last_name).trim_end().to_owned());
            table.server.world.players.set_presentation(id, look).unwrap();
        } else {
            let identity = SocialIdentity {
                account_id: guid + 10_000,
                character_guid: guid,
                name: SocialName::new(["Alpha", "Beta", "Gamma", "Delta", "Echo"][index], "Tester").unwrap(),
            };
            names.push(identity.name.display());
            table.server.world.identities.insert(guid, identity);
        }
        table.server.world.active_sessions.insert(guid, id);
        table.server.world.joined.insert(id);
    }
    let content = osfr_tools::ship_combat::Content::load(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content"))
        .unwrap()
        .expect("the shipped arenas");
    let rules = content.queue.clone().expect("the shipped queue");
    let mut request = vec![141, 0, 1, 0];
    request.extend(1_u64.to_le_bytes());
    let listed = table.exchange_complete(0, &request, 1_900);
    let headers = |packets: &[Vec<u8>]| packets.iter()
        .map(|p| (p.len(), p[..p.len().min(4)].to_vec())).collect::<Vec<_>>();
    let list = listed.iter().find(|p| p.starts_with(&[141, 0, 2, 0]))
        .unwrap_or_else(|| panic!("expected queue list, received {:?}", headers(&listed)));
    let list = osfr_tools::matchmaking::QueueListResponse::decode(list).unwrap();
    let slot = list.rows.iter().position(|row| row.queue_id() == rules.queue_id).expect("Plunder");
    let row = &list.rows[slot];
    // IZ4GPcc7vXk at 104 s: Room for 4 more; Min Players 1, Max Players 5.
    assert_eq!(row.wire_dwords[3..=4], [1, 5]);
    // z4ndzULrtQg at 32 s: the queue describes Quick Play and Invite Friends, not the arena goal.
    assert_eq!(row.wire_dwords[15], 420_998);
    let stats = |table: &mut Table, now| {
        use osfr_tools::matchmaking::{QueueStatsRequest, QueueStatsResponse};
        let request = QueueStatsRequest { session_key: 29 }.encode();
        let replies = table.exchange_complete(0, &request, now);
        let packet = replies.iter().find(|p| p.starts_with(&[141, 0, 14, 0])).expect("queue stats");
        let counts = QueueStatsResponse::decode(packet).unwrap();
        assert_eq!(counts.session_key, 29);
        // 141/14 sends Avg Wait first. The native roster renders the second array as Waiting.
        (counts.values_a[slot], counts.values_b[slot])
    };
    assert_eq!(stats(&mut table, 1_950), (0, 0), "no admissions and nobody in line");
    let lobby = osfr_tools::base_ui::execute_script("Pirates.Play", &[]).unwrap();
    let mut play = vec![141, 0, 3, 0];
    play.extend([0; 12]);
    play.extend(rules.queue_id.to_le_bytes());
    for index in 0..N {
        let opened = table.send(index, &test_support::portal_play(1059), 2_000 + index as u64);
        assert!(opened.contains(&lobby), "Quick Play / Invite Friends");
        assert!(!has(&opened, &[141, 0, 4, 0]), "no queue request before the player's choice");
        let joined = table.send(index, &play, 2_000 + index as u64);
        let row = joined.iter().find(|r| r.starts_with(&[141, 0, 4, 0]))
            .unwrap_or_else(|| panic!("expected join, received {:?}", headers(&joined)));
        assert_eq!(row[4 + 12..4 + 16], rules.queue_id.to_le_bytes(), "client {index}: the queue");
        assert_eq!(row[4 + 16..4 + 24], (index as u64 + 1).to_le_bytes(), "client {index}: its own");
        if index == 0 {
            let mut cancel = vec![141, 0, 6, 0];
            cancel.extend(&row[4..12]);
            assert!(!has(&table.send(1, &cancel, 2_000), &[141, 0, 5, 0]));
            assert!(has(&table.send(0, &cancel, 2_000), &[141, 0, 5, 0]));
            let again = table.send(0, &play, 2_000);
            let replacement = again.iter().find(|p| p.starts_with(&[141, 0, 4, 0])).unwrap();
            assert_ne!(replacement[4..12], row[4..12], "rejoin gets a new request");
        }
    }
    assert_eq!(stats(&mut table, 2_050), (0, N as u32), "busy line, no wait sample yet");
    let formed = if N == rules.max_players {
        2_100
    } else {
        let deadline = 2_000 + u64::from(rules.wait_seconds) * 1000;
        room_routing::tick(&mut table.server, deadline - 1);
        assert!(table.server.world.tables.is_empty(), "partial queue waits");
        deadline
    };
    room_routing::tick(&mut table.server, formed);
    assert!(table.server.world.pirate_queue.is_empty());
    let ids: Vec<u32> = table.server.world.tables.keys().copied().collect();
    assert_eq!(ids.len(), 1, "one match for both");
    let id = ids[0];
    for index in 0..N {
        assert!(has(&table.drain(index, formed), &[141, 0, 5, 0]), "client {index}: the row clears");
        assert!(table.server.world.tables[&id].seated(index as u64 + 1));
    }
    let arena = match table.server.world.tables.get(&id) {
        Some(osfr_tools::hosted_table::HostedTable::Pirates(pirates)) => pirates.fleet.arena,
        other => panic!("not a pirates match: {other:?}"),
    };
    let place = content.arenas[arena].clone();
    let scene = place.scene.as_bytes();
    let mut starts = Vec::new();
    let mut runs = Vec::new();
    let offer_at_dock = |table: &mut Table, index, now| {
        tick_client(table, index, now);
        // Reassemble the offer even when the prize list spans datagrams.
        let packets = table.exchange_complete(index, &request, now);
        assert!(!has(&packets, &[31, 0]), "no zoning before Go");
        let offer = packets.iter().find(|r| r.starts_with(&[39, 0, 16])).expect("offer at the dock");
        i32::from_le_bytes(offer[3..7].try_into().unwrap())
    };
    for index in 0..N {
        let run = offer_at_dock(&mut table, index, formed + 50);
        runs.push(run);
        let mut go = vec![39, 0, 5];
        go.extend(run.to_le_bytes());
        go.extend([255; 8]);
        let zoned = table.exchange_complete(index, &go, formed + 100);
        assert!(zoned.iter().any(|r| r.windows(scene.len()).any(|w| w == scene)), "client {index}: into {}", place.scene);
        assert!(!has(&zoned, &[94, 0]), "no ship processor before loading");
        let mut loaded = table.exchange_complete(index, &[13, 0], formed + 200);
        loaded.extend(table.exchange_complete(index, &[10, 0], formed + 201));
        assert!(has(&loaded, &[39, 0, 17]));
        starts.push(loaded);
    }
    for (index, start) in starts.iter().enumerate() {
        let first_ship = start.iter().position(|p| p.starts_with(&[94, 0, 9, 0])).expect("ship");
        let camera = start.iter().position(|p| p.starts_with(&[94, 0, 13, 0])).expect("CameraConfig");
        assert!(has(&start[..camera], &[35, 0, 20, 0]), "client {index}: activate ship combat first");
        assert!(camera < first_ship, "client {index}: configure the view before any crew member spawns");
        let ships: Vec<u64> = (start.iter().filter(|r| r.starts_with(&[94, 0, 9, 0])))
            .map(|r| u64::from_le_bytes(r[4..12].try_into().unwrap()))
            .collect();
        for guid in 1..=N as u64 {
            assert_eq!(ships.iter().filter(|&&ship| ship == guid).count(), 1, "client {index}: {ships:?}");
        }
        let tints = [0xffd7_7373_u32, 0xffa0_e1be, 0xff91_afe6, 0xffff_dca0, 0xffb4_a0d2];
        for (player, tint) in tints.iter().take(N).enumerate() {
            let guid = (player as u64 + 1).to_le_bytes();
            let card = start.iter().find(|p| p.starts_with(&[94, 0, 8, 0])
                && p[4..12] == guid && p[12..16] == 0x18_u32.to_le_bytes()).unwrap();
            assert!(card.ends_with(&tint.to_le_bytes()), "client {index}: player {player} tint");
            let name = &names[player];
            assert!(card.windows(name.len()).any(|s| s == name.as_bytes()), "client {index}: missing {name}");
        }
        let count = start.iter().find(|r| r.starts_with(&[94, 0, 7, 0])).expect("SetPlayerCount");
        assert_eq!(count[4..8], (N as u32).to_le_bytes(), "human players");
        assert_eq!(count[8..12], ((place.docks.len() - N) as u32).to_le_bytes(), "AI fill only vacant docks");
    }
    // No player can begin the countdown before the last report.
    let ready = [94, 0, 3, 0, 0x1a, 0, 0, 0];
    let state = |replies: &[Vec<u8>], value: u32| {
        let mut packet = vec![94, 0, 2, 0];
        packet.extend(value.to_le_bytes());
        replies.iter().any(|r| *r == packet)
    };
    for index in 0..N - 1 {
        let heard = table.send(index, &ready, formed + 300 + index as u64);
        assert!(!state(&heard, 5), "must wait for the last client");
    }
    let last = table.send(N - 1, &ready, formed + 400);
    assert!(state(&last, 5));
    for index in 0..N - 1 {
        assert!(state(&table.drain(index, formed + 400), 5), "client {index}: shared readiness");
    }
    let countdown = u64::from(content.countdown_seconds) * 1000;
    let playing = formed + 400 + countdown + 100;
    for index in 0..N {
        tick_client(&mut table, index, playing);
    }
    for index in 0..N {
        let heard = table.drain(index, playing);
        assert!(state(&table.seen[index], 10) || state(&heard, 10), "client {index}: Playing");
    }
    // Client 1 sails from its pad; client 2 sees the ship where client 1's client put it.
    let home = place.docks[0].bank;
    table.send(0, &ship_report(1, home), playing + 100);
    let seen = table.drain(1, playing + 100);
    let relayed = seen.iter().find(|r| r.starts_with(&[94, 0, 16, 0])).expect("client 2 hears client 1's ship");
    assert_eq!(relayed[4..12], 1_u64.to_le_bytes());
    let mut turn = ship_report(1, home);
    turn[53..57].copy_from_slice(&1.0_f32.to_le_bytes());
    turn[61..65].copy_from_slice(&0.0_f32.to_le_bytes());
    table.send(0, &turn, playing + 120);
    assert!(table.drain(1, playing + 120).iter().any(|p| p.starts_with(&[94, 0, 16, 0]) && p[53..65] == turn[53..65]), "stationary heading");
    turn[53..57].copy_from_slice(&f32::NAN.to_le_bytes());
    table.send(0, &turn, playing + 130);
    assert!(!has(&table.drain(1, playing + 130), &[94, 0, 16, 0, 1, 0, 0, 0]), "invalid basis stays local");
    table.send(1, &ship_report(2, place.docks[1].bank), playing + 150);
    // A chest client 1 takes is gone for client 2 too.
    let chest = place.pickups[0];
    let leg = (chest[0] - home[0]).hypot(chest[2] - home[2]) / content.treasure.max_speed;
    let later = playing + 100 + (leg.ceil() as u64 + 1) * 1000;
    let gone = |replies: &[Vec<u8>]| has(replies, &[94, 0, 29, 0, 1, 0, 0, 0]);
    let mut bad = ship_report(1, chest);
    bad[21..25].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(!gone(&table.send(0, &bad, later - 1)), "unrelayable report cannot take a shared chest");
    let took = table.send(0, &ship_report(1, chest), later);
    assert!(gone(&took), "client 1 takes chest 1");
    for index in 1..N {
        assert!(gone(&table.drain(index, later)), "client {index} sees the chest go");
    }
    let bank = later + (leg.ceil() as u64 + 1) * 1000;
    let gold = |packets: &[Vec<u8>]| {
        packets.iter().find(|p| p.starts_with(&[94, 0, 8, 0])
            && p[4..12] == 1_u64.to_le_bytes() && p[12..16] == 3_u32.to_le_bytes())
            .map(|p| u32::from_le_bytes(p[16..20].try_into().unwrap()))
    };
    assert_eq!(gold(&table.send(0, &ship_report(1, home), bank)), Some(content.treasure.value));
    assert_eq!(gold(&table.drain(1, bank)), Some(content.treasure.value));
    let cave = place.docks[0].enter;
    let approach = (cave[0] - home[0]).hypot(cave[2] - home[2]) / content.treasure.max_speed;
    let travel = (approach.ceil() as u64 + 1) * 1000;
    let mut now = bank;
    // Switch twice: the second choice is hull only, so the previous custom flag
    // and the banked chest must survive on both clients.
    for (key, flag) in [("Eel", "star"), ("Cutlass", "")] {
        now += travel;
        assert!(has(&table.send(0, &ship_report(1, cave), now), &[94, 0, 34, 0, 5, 0, 0, 0]));
        let mut select = vec![94, 0, 21, 0];
        for text in [key, flag] {
            select.extend((text.len() as u32).to_le_bytes());
            select.extend(text.as_bytes());
        }
        let mine = table.exchange_complete(0, &select, now + 1);
        let peer = table.exchange_complete(1, &ready, now + 1);
        for heard in [&mine, &peer] {
            assert_eq!(gold(heard), Some(content.treasure.value));
            assert!(heard.iter().any(|p| p.starts_with(&[94, 0, 8, 0])
                && p[4..12] == 1_u64.to_le_bytes() && p[12..16] == 0x18_u32.to_le_bytes()
                && p.windows(key.len()).any(|w| w == key.as_bytes())
                && p.windows(4).any(|w| w == b"star")));
        }
        assert!(!has(&table.send(0, &select, now + 2), &[94, 0, 10, 0]), "one swap per visit");
        now += 2_000;
        tick_client(&mut table, 0, now);
        assert!(has(&table.drain(0, now), &[94, 0, 17, 0, 1, 0, 0, 0]), "replacement is released");
    }
    if N == 2 {
        // Leave selection open, sink this ship with the other client's
        // broadside, and let the server return it to its own (not the gunner's) pad.
        let abeam = [cave[0] - 30.0, cave[1], cave[2]];
        let other = place.docks[1].bank;
        let leg = (abeam[0] - other[0]).hypot(abeam[2] - other[2]) / content.treasure.max_speed;
        now += travel + (leg.ceil() as u64 + 1) * 1000;
        assert!(has(&table.send(0, &ship_report(1, cave), now), &[94, 0, 34, 0, 5, 0, 0, 0]));
        table.send(1, &ship_report(2, abeam), now);
        let mut fire = vec![94, 0, 20, 0];
        fire.extend([0; 16]);
        fire.extend(1_u32.to_le_bytes());
        let limit = now + 60_000;
        loop {
            table.send(1, &fire, now);
            now += 1_000;
            tick_client(&mut table, 0, now);
            let volley = table.drain(0, now);
            if volley.iter().any(|p| p.starts_with(&[94, 0, 17, 0])
                && p[4..12] == 1_u64.to_le_bytes() && p[16..20] == 0_i32.to_le_bytes())
            {
                assert_eq!(gold(&volley), None, "the victim is not credited with the kill");
                assert!(volley.iter().any(|p| p.starts_with(&[94, 0, 8, 0])
                    && p[4..12] == 2_u64.to_le_bytes() && p[12..16] == 3_u32.to_le_bytes()
                    && p[32..36] == 1_u32.to_le_bytes()), "the gunner earned a kill");
                break;
            }
            assert!(now < limit, "the other client's broadside must sink the ship");
        }
        let down = content.zone_config["MaxSinkingTime"] + content.zone_config["RespawnTime"];
        now += (down * 1000.0) as u64;
        tick_client(&mut table, 0, now);
        let reset = table.drain(0, now);
        let ship = reset.iter().find(|p| p.starts_with(&[94, 0, 11, 0])
            && p[4..12] == 1_u64.to_le_bytes()).expect("refloated");
        assert_eq!(ship[60..64], home[0].to_le_bytes());
        assert_eq!(ship[68..72], home[2].to_le_bytes());
        assert!(table.drain(1, now).contains(ship), "same reset on the other client");
        let stale = [94, 0, 21, 0, 3, 0, 0, 0, b'E', b'e', b'l', 0, 0, 0, 0];
        assert!(!has(&table.send(0, &stale, now + 1), &[94, 0, 10, 0]), "pre-sink selection is stale");
        now += 2_000;
        tick_client(&mut table, 0, now);
        let released = table.drain(0, now);
        assert!(released.iter().any(|p| p.starts_with(&[94, 0, 17, 0])
            && p[4..12] == 1_u64.to_le_bytes()
            && p[16..20] == content.opening_ship().health.to_le_bytes()
            && p[24..28] == 0_u32.to_le_bytes()), "full health and empty hold");
    }
    let balance = |table: &Table, index: usize| {
        table.server.sessions[&table.keys[index]].gateway.gameplay().unwrap().inventory_state().coins
    };
    let before: Vec<_> = (0..N).map(|i| balance(&table, i)).collect();
    // Client 2 departs without ending the match for the others.
    let left = table.server.world.leave_rooms(2, later + 1);
    assert!(!left.is_empty(), "client 1 is told");
    assert!(table.server.world.tables[&id].seated(1));
    assert!(!table.server.world.tables[&id].seated(2));
    if N > 2 {
        // An attempted pickup at time-up beats the next tick. No extra chest,
        // and the other players can close before their own supervision tick.
        let over = playing + (content.zone_config["PlayTime"] * 1000.0) as u64;
        let end = table.exchange_complete(0, &ship_report(1, place.pickups[1]), over);
        assert!(!has(&end, &[94, 0, 29, 0, 2, 0, 0, 0]));
        for index in (0..N).filter(|&i| i != 1) {
            let results = if index == 0 { state(&end, 12) } else { state(&table.drain(index, over), 12) };
            assert!(results, "client {index}: results");
            let close = [94, 0, 3, 0, 0, 8, 0, 0];
            let ended = table.exchange_complete(index, &close, over + 10);
            let score = ended.iter().find(|p| p.starts_with(&[39, 0, 18])).expect("own result");
            assert_eq!(score[3..7], runs[index].to_le_bytes());
            let expected = if index == 0 { content.treasure.value } else { 0 };
            assert_eq!(score[24..28], expected.to_le_bytes(), "own bank, not the host's");
            let paid = balance(&table, index);
            assert!(paid >= before[index] + content.win_coins);
            assert!(state(&ended, 13), "client {index}: exiting");
            assert_eq!(ended.iter().filter(|p| p.starts_with(&[39, 0, 45])).count(), 1,
                       "client {index}: one wheel");
            assert!(!has(&table.send(index, &close, over + 20), &[39, 0, 45]));
            assert_eq!(balance(&table, index), paid, "duplicate results close cannot pay again");
            table.send(index, &[26, 0, 42, 0], over + 30);
            tick_client(&mut table, index, over + 5_000);
            assert!(table.server.sessions[&table.keys[index]].gateway.hosted_table().is_none());
        }
        assert!(!table.server.world.tables.contains_key(&id), "last close releases the fleet");
        // Back at the dock, the same session can request another match, without retaining a seat.
        table.exchange_complete(0, &[13, 0], over + 5_100);
        table.exchange_complete(0, &[10, 0], over + 5_101);
        let seconds = if N == rules.max_players { 0 } else { rules.wait_seconds };
        assert_eq!(stats(&mut table, over + 5_200), (seconds, 0), "empty line retains the mean wait");
        // Invite Friends uses the social group. Only the leader queues; the
        // invitee can decline the new offer without ever leaving the dock.
        let friend = N - 1;
        table.exchange_complete(friend, &[13, 0], over + 5_210);
        table.exchange_complete(friend, &[10, 0], over + 5_211);
        let world = &mut table.server.world;
        for guid in [1, N as u64] {
            if world.social.profile(guid).is_none() {
                world.social.register(SocialLists::new(world.identities[&guid].clone()).unwrap()).unwrap();
            }
            world.social.login(guid).unwrap();
        }
        let sent = world.social.invite_to_group(1, &world.identities[&(N as u64)].name,
            &IdentityLookup(&world.identities), over + 5_220).unwrap();
        let invite = sent.iter().find(|m| m.recipient_guid == N as u64
            && m.bytes.starts_with(&[40, 0, 1, 0])).unwrap();
        let at = invite.bytes.len() - 24;
        let invitation = u32::from_le_bytes(invite.bytes[at..at + 4].try_into().unwrap());
        world.social.respond_group_invite(N as u64, invitation, true, over + 5_230).unwrap();
        assert!(table.send(0, &test_support::portal_play(1059), over + 5_300).contains(&lobby));
        let replay = table.send(0, &play, over + 5_301);
        assert!(has(&replay, &[141, 0, 4, 0]), "can queue again after collecting the prize");
        assert_eq!(stats(&mut table, over + 5_400), (seconds, 1), "one request for the party");
        let reformed = over + 5_400 + u64::from(rules.wait_seconds) * 1000;
        room_routing::tick(&mut table.server, reformed);
        let second = offer_at_dock(&mut table, friend, reformed + 1);
        assert_ne!(second, runs[friend]);
        let mut decline = vec![39, 0, 6];
        decline.extend(second.to_le_bytes());
        decline.extend([255; 8]);
        let declined = table.send(friend, &decline, reformed + 2);
        assert!(has(&declined, &[39, 0, 19]));
        assert!(!has(&declined, &[41, 0, 121, 0]), "a client decline already cancels the offer");
        assert!(!has(&declined, &[31, 0]) && !has(&declined, &[39, 0, 45]));
        assert!(table.server.sessions[&table.keys[friend]].gateway.hosted_table().is_none());
        let offered = offer_at_dock(&mut table, 0, reformed + 3);
        assert_ne!(offered, runs[0]);
        let mut replay_go = vec![39, 0, 5];
        replay_go.extend(offered.to_le_bytes());
        replay_go.extend([255; 8]);
        assert!(has(&table.exchange_complete(0, &replay_go, reformed + 4), &[31, 0]));
        let mut loaded = table.exchange_complete(0, &[13, 0], reformed + 5);
        loaded.extend(table.exchange_complete(0, &[10, 0], reformed + 6));
        let count = loaded.iter().find(|p| p.starts_with(&[94, 0, 7, 0])).unwrap();
        assert_eq!(count[4..8], 1_u32.to_le_bytes(), "the declined berth is gone");
        let replay_balance = balance(&table, 0);
        let quit = table.send(0, &[26, 0, 42, 0], reformed + 100);
        assert!(state(&quit, 13));
        assert!(!has(&quit, &[39, 0, 45]));
        table.send(0, &[26, 0, 42, 0], reformed + 200);
        tick_client(&mut table, 0, reformed + 3_000);
        assert_eq!(balance(&table, 0), replay_balance, "abandoning the replay paid nothing");
        assert!(table.server.world.tables.is_empty());

        // A pending seat closes without manufacturing a start, score or wheel.
        let again = reformed + 3_100;
        table.exchange_complete(0, &[13, 0], again);
        table.exchange_complete(0, &[10, 0], again + 1);
        assert!(has(&table.send(0, &play, again + 2), &[141, 0, 4, 0]));
        let formed = again + 2 + u64::from(rules.wait_seconds) * 1000;
        room_routing::tick(&mut table.server, formed);
        let deadline = formed + u64::from(content.report_timeout_seconds) * 1000;
        let pending = [0, friend].map(|index| (index, offer_at_dock(&mut table, index, formed + 1)));
        let pending = if N == 5 {
            // The native X sends 26/42 before its 39/6. Local dismissal restores the HUD.
            let dismissed = table.send(friend, &[26, 0, 42, 0], formed + 2);
            assert!(has(&dismissed, &[39, 0, 19]) && !has(&dismissed, &[41, 0, 121, 0]));
            assert!(table.server.sessions[&table.keys[friend]].gateway.hosted_table().is_none());
            &pending[..1]
        } else {
            &pending[..]
        };
        for &(index, _) in pending {
            tick_client(&mut table, index, deadline - 1);
            let early = table.drain(index, deadline - 1);
            assert!(!has(&early, &[39, 0, 19]) && !has(&early, &[41, 0, 121, 0]));
        }
        for &(index, run) in pending {
            let paid = balance(&table, index);
            let start = table.seen[index].iter().find(|p| {
                p.starts_with(&[41, 0, 107, 0]) && p[8..12] == run.to_le_bytes()
            }).expect("this offer's encounter");
            let mut terminate = vec![41, 0, 121, 0];
            terminate.extend_from_slice(&start[4..12]);
            terminate.push(0);
            tick_client(&mut table, index, deadline);
            let expired = table.drain(index, deadline);
            let removed = expired.iter().position(|p| p.starts_with(&[39, 0, 19]) && p[3..7] == run.to_le_bytes())
                .expect("the expired card is removed");
            assert!(expired[..removed].contains(&terminate), "cancel before removing the pending game");
            assert_eq!(expired.iter().filter(|p| p.starts_with(&[41, 0, 121, 0])).count(), 1);
            assert!(!expired.iter().any(|p| matches!(p.as_slice(), [31, 0, ..] | [39, 0, 17 | 18 | 45 | 47, ..])));
            assert_eq!(balance(&table, index), paid);
            assert!(table.server.sessions[&table.keys[index]].gateway.hosted_table().is_none());
        }
        for &(index, _) in pending {
            tick_client(&mut table, index, deadline + 100);
            assert!(!has(&table.drain(index, deadline + 100), &[41, 0, 121, 0]));
        }
        let queued = deadline + 200;
        assert!(has(&table.send(0, &play, queued), &[141, 0, 4, 0]), "can requeue after expiry");
        let next = queued + u64::from(rules.wait_seconds) * 1000;
        room_routing::tick(&mut table.server, next);
        let fresh = offer_at_dock(&mut table, 0, next + 1);
        let expired_run = pending[0].1;
        assert_ne!(fresh, expired_run);
        // Late Go, cancel and removal acknowledgements from the expired card
        // must neither accept nor close the replacement.
        replay_go[3..7].copy_from_slice(&expired_run.to_le_bytes());
        for subtype in [5, 6, 7, 7] {
            replay_go[2] = subtype;
            let late = table.send(0, &replay_go, next + u64::from(subtype));
            assert!(!late.iter().any(|p| matches!(p.as_slice(), [31, 0, ..] | [39, 0, 17 | 19 | 45, ..] | [41, 0, 121, 0, ..])));
        }
        replay_go[2] = 5;
        replay_go[3..7].copy_from_slice(&fresh.to_le_bytes());
        assert!(has(&table.exchange_complete(0, &replay_go, next + 10), &[31, 0]));
        assert_eq!(balance(&table, 0), replay_balance);
        return;
    }
    // Leave via the actual client quit path. The last exit must not pay a wheel.
    for index in (0..N).rev().filter(|&i| i != 1) {
        let mut leave = vec![41, 0, 109, 0];
        leave.extend(0_u32.to_le_bytes());
        leave.extend(runs[index].wrapping_add(1).to_le_bytes());
        assert!(!state(&table.send(index, &leave, now + 90), 13), "wrong instance cannot quit the match");
        leave[8..12].copy_from_slice(&runs[index].to_le_bytes());
        let quit = table.send(index, &leave, now + 100);
        assert!(state(&quit, 13));
        assert!(has(&quit, &[41, 0, 121, 0]));
        tick_client(&mut table, index, now + 200);
        let heard = table.drain(index, now + 200);
        assert!(!has(&heard, &[39, 0, 45]));
        let Some(osfr_tools::hosted_table::HostedTable::Pirates(game)) = table.server.world.tables.get(&id) else { panic!("still on end screen") };
        assert!(!game.fleet.sailor(index as u64 + 1).unwrap().settled, "forfeit cannot settle");
        assert_eq!(balance(&table, index), before[index]);
        table.send(index, &[26, 0, 42, 0], now + 250);
        tick_client(&mut table, index, now + 3_000);
        assert!(table.server.world.tables.is_empty(), "last forfeit released the shared fleet");
    }
}
