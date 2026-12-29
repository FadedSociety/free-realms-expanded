//! L937: the in-world challenge through the real packet path: the giver's 26/8 menu, the 26/10
//! choice, the client's Go (39/5), clicks (26/8), the tick, and the end. The rules themselves are
//! tested in `crate::world_challenge`.
use super::super::t013_objective_events::{game, install};
use super::*;
use crate::{
    quest_engine::ObjectiveKind,
    startup_world::{NpcSpawn, parse_add_npc},
};

const LUGABOW: u64 = 9_000_000_387;
const SANCTUARY_POSTBOXES: u64 = 9_500_001_013;
const ARCHER: i32 = 35;
const POSTMAN: i32 = 4;
const ARCHER_TEST: u32 = 74;
const DELIVERY: u32 = 302;
/// P-quest-games: the Postman quest games. Honey's Bixie Bud Blitz (243: collect, then return)
/// and Loryn's Biting Back (301: catch the Tricksters).
const HONEY: u64 = 9_000_000_107;
const SNOWHILL_POSTBOXES: u64 = 9_500_005_990;
const BIXIE_BUD_BLITZ: u32 = 243;
const BITING_BACK: u32 = 301;
const T0: u64 = 1_000_000;

fn where_is(game: &Gameplay, npc: u64) -> CharacterState {
    let (_, position) = game
        .npc_interaction
        .as_ref()
        .and_then(|npcs| npcs.location(npc))
        .expect("the giver is NPC content");
    at(position)
}

fn at(position: [f32; 3]) -> CharacterState {
    CharacterState {
        guid: 1,
        zone_id: 0,
        position,
        rotation: [0.0, 0.0, 1.0],
    }
}

fn click(guid: u64) -> Vec<u8> {
    let mut packet = vec![26, 0, 8, 0];
    packet.extend(guid.to_le_bytes());
    packet.push(0);
    packet
}

fn lifecycle(sub: u8, instance: i32) -> Vec<u8> {
    let mut packet = vec![39, 0, sub];
    packet.extend(instance.to_le_bytes());
    packet.extend((-1_i32).to_le_bytes());
    packet.extend((-1_i32).to_le_bytes());
    packet
}

/// The menu row id whose label is `label`: 26/9 rows are 28 bytes from byte 17, id first and the
/// label dword at +8 (reader `00a9dca0`).
fn option(menu: &[u8], label: u32) -> i32 {
    let count = i32::from_le_bytes(menu[13..17].try_into().unwrap());
    (0..count as usize)
        .find_map(|i| {
            let row = &menu[17 + i * 28..];
            (u32::from_le_bytes(row[8..12].try_into().unwrap()) == label)
                .then(|| i32::from_le_bytes(row[..4].try_into().unwrap()))
        })
        .unwrap_or_else(|| panic!("the giver's menu has no row {label}"))
}

fn send(game: &mut Gameplay, character: &CharacterState, packet: &[u8], now: u64) -> Outcome {
    game.handle_in_world(packet, character, now)
        .expect("the packet is handled")
}

fn find<'a>(replies: &'a [Vec<u8>], prefix: &[u8]) -> Option<&'a Vec<u8>> {
    replies.iter().find(|p| p.starts_with(prefix))
}

fn position_of(replies: &[Vec<u8>], prefix: &[u8]) -> Option<usize> {
    replies.iter().position(|p| p.starts_with(prefix))
}

/// Both packets are there, `first` ahead of `second`.
fn before(replies: &[Vec<u8>], first: &[u8], second: &[u8]) -> bool {
    matches!(
        (position_of(replies, first), position_of(replies, second)),
        (Some(a), Some(b)) if a < b
    )
}

fn spawns(replies: &[Vec<u8>]) -> Vec<NpcSpawn> {
    replies
        .iter()
        .filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).expect("a decodable AddNpc"))
        .collect()
}

/// A player who has unlocked `job`, standing at the giver, with a quest waiting for `challenge`.
fn ready(job: i32, challenge: u32) -> Gameplay {
    let mut game = game();
    game.profiles.as_mut().unwrap().unlock(job).unwrap();
    install(
        &mut game,
        ObjectiveKind::FinishMinigame {
            minigame_id: challenge,
        },
        1,
    );
    game
}

/// Open the giver's menu, choose the challenge and return the 39/16's instance id.
fn offer(
    game: &mut Gameplay,
    giver: u64,
    name_id: u32,
    now: u64,
) -> (CharacterState, i32, Outcome) {
    let player = where_is(game, giver);
    // Extra spawns (e.g. the Power Source barrel) have a distinct client GUID.
    let table = game.npc_table().unwrap();
    let actor = if table.content_key(giver) == Some(giver) {
        giver
    } else {
        game.update_npc_visibility(&player).unwrap();
        let table = game.npc_table().unwrap();
        table.marker_targets(table.visible())
            .find_map(|(guid, key, _)| (key == giver).then_some(guid))
            .expect("the giver is visible to the player")
    };
    let menu = send(game, &player, &click(actor), now);
    let menu = find(&menu.replies, &[26, 0, 9, 0])
        .expect("the giver's menu")
        .clone();
    let choice = option(&menu, name_id);
    let mut select = vec![26, 0, 10, 0];
    select.extend(actor.to_le_bytes());
    select.extend(choice.to_le_bytes());
    let out = send(game, &player, &select, now + 1);
    let info = find(&out.replies, &[39, 0, 16]).expect("the start screen (39/16)");
    let instance = i32::from_le_bytes(info[3..7].try_into().unwrap());
    (player, instance, out)
}

#[test]
fn hedges_sentries_remain_usable_after_talk() {
    let mut game = game();
    for guard in [9_500_000_196_u64, 9_500_000_197] {
        let player = where_is(&game, guard);
        let menu = send(&mut game, &player, &click(guard), T0);
        let choice = option(find(&menu.replies, &[26, 0, 9, 0]).unwrap(), 3300);
        let mut select = vec![26, 0, 10, 0];
        select.extend(guard.to_le_bytes());
        select.extend(choice.to_le_bytes());
        send(&mut game, &player, &select, T0 + 1);
        assert!(game.npc_visibility.as_ref().unwrap().actor_position(guard).is_some());
        let again = send(&mut game, &player, &click(guard), T0 + 2);
        assert!(find(&again.replies, &[26, 0, 9, 0]).is_some());
    }
}

#[test]
fn a_use_challenge_plays_through_the_menu_pays_once_and_credits_the_quest() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let coins = game.inventory.state().coins;
    let (player, instance, offered) = offer(&mut game, LUGABOW, 22_102, T0);
    assert!(
        before(&offered.replies, &[26, 0, 4, 0], &[39, 0, 16]),
        "the dialog closes before the start screen"
    );
    assert!(
        game.activity_busy(),
        "the start screen blocks other activities"
    );

    let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    let things = spawns(&go.replies);
    assert_eq!(things.len(), 6, "the wiki's six target dummies");
    assert!(
        before(&go.replies, &[35, 0, 2, 0], &[47, 0, 1]),
        "things, then the tracker row"
    );
    assert!(
        before(&go.replies, &[47, 0, 1], &[39, 0, 17]),
        "the tracker row, then Go's ack"
    );
    assert!(
        before(&go.replies, &[39, 0, 17], &[47, 0, 10]),
        "the ack, then the timer"
    );
    assert!(find(&go.replies, &[45, 0, 1]).is_some() && find(&go.replies, &[47, 0, 14]).is_some());

    let mut last = Outcome::default();
    for (n, thing) in things.iter().enumerate() {
        let at_it = at([thing.position[0], thing.position[1], thing.position[2]]);
        last = send(
            &mut game,
            &at_it,
            &click(thing.actor_id),
            T0 + 1_000 + n as u64,
        );
    }
    let won = find(&last.replies, &[39, 0, 18]).expect("the result");
    assert_eq!(won[15], 1, "won");
    assert!(before(&last.replies, &[39, 0, 68], &[39, 0, 18]));
    assert!(before(&last.replies, &[39, 0, 18], &[39, 0, 19]));
    assert!(
        find(&last.replies, &[47, 0, 11]).is_some(),
        "the timer stops"
    );
    assert!(last.changed, "the payout is a save");
    assert_eq!(game.inventory.state().coins, coins + 70, "the row's coins");
    let xp = game
        .profiles
        .as_ref()
        .unwrap()
        .state()
        .experience
        .get(&ARCHER)
        .copied();
    assert_eq!(
        xp,
        Some(41),
        "a combat job keeps the row's XP (its rate is per kill)"
    );
    let quest = game.npc_quests.as_ref().unwrap().progress(1).unwrap();
    assert_eq!(quest.counts, vec![1], "FinishMinigame(74) credited");

    // Settled: a repeat click, a tick and the automatic 39/7 change nothing and pay nothing.
    let again = send(&mut game, &player, &click(things[0].actor_id), T0 + 2_000);
    assert!(again.replies.is_empty() && !again.changed);
    game.pet_tick(&player, T0 + 500_000).unwrap_or_default();
    send(&mut game, &player, &lifecycle(7, instance), T0 + 2_100);
    assert_eq!(game.inventory.state().coins, coins + 70, "paid once");
    assert!(!game.world_challenge.is_active());
    send(&mut game, &player, &[26, 0, 42, 0], T0 + 2_200);
    assert!(
        game.world_challenge.offered.is_none(),
        "closed with the end screen"
    );
    assert!(!game.activity_busy());
}

#[test]
fn a_player_without_the_job_is_refused_before_the_start_screen() {
    let mut game = game();
    let player = where_is(&game, LUGABOW);
    let menu = send(&mut game, &player, &click(LUGABOW), T0);
    let menu = find(&menu.replies, &[26, 0, 9, 0]).unwrap().clone();
    let mut select = vec![26, 0, 10, 0];
    select.extend(LUGABOW.to_le_bytes());
    select.extend(option(&menu, 22_102).to_le_bytes());
    let refused = send(&mut game, &player, &select, T0 + 1);
    assert!(
        find(&refused.replies, &[39, 0, 16]).is_none(),
        "no start screen"
    );
    assert!(
        find(&refused.replies, &[15, 0, 3]).is_some(),
        "one chat line"
    );
    assert!(!game.world_challenge.is_active());
}

#[test]
fn running_out_of_time_loses_and_pays_nothing() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let coins = game.inventory.state().coins;
    let (player, instance, _) = offer(&mut game, LUGABOW, 22_102, T0);
    send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    let out = game
        .pet_tick(&player, T0 + 100 + 91_000)
        .unwrap_or_default();
    let over = find(&out.replies, &[39, 0, 18]).expect("the result");
    assert_eq!(over[15], 0, "lost");
    assert!(
        find(&out.replies, &[45, 0, 4]).is_some() && find(&out.replies, &[39, 0, 19]).is_some()
    );
    assert!(
        find(&out.replies, &[39, 0, 68]).is_none(),
        "no reward update"
    );
    assert_eq!(game.inventory.state().coins, coins);
    assert_eq!(
        game.npc_quests
            .as_ref()
            .unwrap()
            .progress(1)
            .unwrap()
            .counts,
        vec![0]
    );
    assert_eq!(
        find(&out.replies, &[35, 0, 3, 0]).map(|_| ()),
        Some(()),
        "the targets are taken away"
    );
}

#[test]
fn leaving_the_game_removes_the_course_without_a_verdict_or_pay() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let coins = game.inventory.state().coins;
    let (player, instance, _) = offer(&mut game, LUGABOW, 22_102, T0);
    let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    let out = send(&mut game, &player, &lifecycle(6, instance), T0 + 200);
    let removed = out
        .replies
        .iter()
        .filter(|p| p.starts_with(&[35, 0, 3, 0]))
        .count();
    assert_eq!(removed, spawns(&go.replies).len());
    assert!(before(&out.replies, &[39, 0, 18], &[39, 0, 19]), "the HUD needs the verdict");
    assert_eq!(find(&out.replies, &[39, 0, 18]).unwrap()[15], 0, "lost");
    assert_eq!(game.inventory.state().coins, coins);
    assert!(!game.world_challenge.is_active());
}

#[test]
fn a_reconnect_drops_a_live_run_unpaid() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let coins = game.inventory.state().coins;
    let (player, instance, _) = offer(&mut game, LUGABOW, 22_102, T0);
    send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    assert!(game.world_challenge.is_active());
    game.reset_session();
    assert!(!game.world_challenge.is_active() && game.world_challenge.session.is_none());
    let out = game.pet_tick(&player, T0 + 500_000).unwrap_or_default();
    let ours =
        |p: &Vec<u8>| p.starts_with(&[39, 0]) || p.starts_with(&[45, 0]) || p.starts_with(&[47, 0]);
    assert!(
        !out.replies.iter().any(ours),
        "no verdict or HUD for a dropped run"
    );
    assert_eq!(game.inventory.state().coins, coins);
}

#[test]
fn pressing_go_away_from_the_giver_cancels_the_offer() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let (player, instance, _) = offer(&mut game, LUGABOW, 22_102, T0);
    let mut away = player.clone();
    away.position[0] += 200.0;
    let out = send(&mut game, &away, &lifecycle(5, instance), T0 + 100);
    assert!(
        find(&out.replies, &[35, 0, 2, 0]).is_none(),
        "nothing is laid out"
    );
    assert!(
        find(&out.replies, &[39, 0, 19]).is_some(),
        "the start screen closes"
    );
    assert!(!game.world_challenge.is_active());
}

#[test]
fn postboxes_have_no_talk_or_stale_talk_shortcut() {
    for (id, actor) in [(238, SANCTUARY_POSTBOXES), (301, 100_000_033_695)] {
        let mut game = ready(POSTMAN, id);
        let row = shipped_row(&game, id);
        let player = where_is(&game, row.giver);
        let clicked = send(&mut game, &player, &click(actor), T0);
        let menu = find(&clicked.replies, &[26, 0, 9, 0]).unwrap();
        let count = i32::from_le_bytes(menu[13..17].try_into().unwrap()) as usize;
        for item in menu[17..].chunks_exact(28).take(count) {
            assert_ne!(item[8..12], 3300_u32.to_le_bytes(), "Talk on {actor}");
        }
        let mut select = vec![26, 0, 10, 0];
        select.extend(actor.to_le_bytes());
        select.extend(1_i32.to_le_bytes());
        let stale = send(&mut game, &player, &select, T0 + 1);
        assert!(find(&stale.replies, &[26, 0, 3, 0]).is_none());
        assert!(find(&stale.replies, &[39, 0, 16]).is_none());
        assert!(!game.activity_busy());
        select[12..].copy_from_slice(&option(menu, row.name_id).to_le_bytes());
        let valid = send(&mut game, &player, &select, T0 + 2);
        assert!(find(&valid.replies, &[39, 0, 16]).is_some());
    }
}

#[test]
fn beach_buckets_require_their_own_quest_even_if_another_quest_names_the_game() {
    let mut game = ready(POSTMAN, 571);
    for (id, actor) in [(572, 100_000_001_954_u64), (571, 100_000_001_955), (573, 100_000_001_955)] {
        let row = shipped_row(&game, id);
        let player = where_is(&game, row.giver);
        let menu = send(&mut game, &player, &click(actor), T0);
        assert!(find(&menu.replies, &[26, 0, 9, 0]).is_none());
        let out = game.begin_world_challenge(id, row.giver, 0).unwrap();
        assert!(find(&out.replies, &[39, 0, 16]).is_none());
        assert!(!game.activity_busy());
    }
}

#[test]
fn brain_freeze_restarts_after_quit_and_timeout_without_carrying_credit() {
    let mut game = ready(POSTMAN, 249);
    let row = shipped_row(&game, 249);
    let coins = game.inventory.state().coins;
    let cherri = at(game.npc_table().unwrap().actor_position(100_000_001_859).unwrap());
    for (attempt, quit) in [true, false].into_iter().enumerate() {
        let now = T0 + attempt as u64 * 200_000;
        let (player, instance, _) = offer(&mut game, row.giver, row.name_id, now);
        assert!(game.blocks_exploration_coin());
        let start = now + 100;
        let go = send(&mut game, &player, &lifecycle(5, instance), start);
        assert!(game.activity_busy());
        assert!(!game.blocks_exploration_coin());
        assert!(go.replies.contains(&vec![47, 0, 10, 180, 0, 0, 0]));
        let pin = find(&go.replies, &[47, 0, 14, 1]).unwrap();
        assert_eq!(pin[12..16], 5_u32.to_le_bytes(), "Cherri is nearest, fourth in the HUD");
        assert_eq!(pin[16..24], 100_000_001_859_u64.to_le_bytes());
        let mut above = cherri.clone();
        above.position[1] += 10.56;
        for wrong in [above, where_is(&game, 9_500_000_616)] {
            let out = game.pet_tick(&wrong, start + 1_000).unwrap_or_default();
            assert!(find(&out.replies, &[47, 0, 3]).is_none());
        }
        let first = game.pet_tick(&cherri, start + 14_000).unwrap();
        assert!(first.replies.contains(&vec![47, 0, 3, 5, 0, 0, 0]));
        let again = game.pet_tick(&cherri, start + 179_999).unwrap_or_default();
        assert!(find(&again.replies, &[47, 0, 3]).is_none());
        assert!(game.world_challenge.playing());
        let lost = if quit {
            send(&mut game, &cherri, &lifecycle(6, instance), start + 179_999)
        } else {
            game.pet_tick(&cherri, start + 180_000).unwrap()
        };
        assert_eq!(find(&lost.replies, &[39, 0, 18]).unwrap()[15], 0);
        assert_eq!(lost.replies.iter().filter(|p| p.starts_with(&[47, 0, 4])).count(), 5);
        assert!(lost.replies.contains(&vec![47, 0, 14, 0]));
        assert!(!game.activity_busy());
        assert!(!game.blocks_exploration_coin());
        assert_eq!(game.inventory.state().coins, coins);
        assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [0]);
    }
}

#[test]
fn shift_swap_requires_each_tower_in_order_and_above_the_sand() {
    let mut game = ready(POSTMAN, 575);
    let row = shipped_row(&game, 575);
    let (player, instance, _) = offer(&mut game, row.giver, row.name_id, T0);
    let mut step = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    let decks = [100_000_002_026, 100_000_002_025, 100_000_002_024, 100_000_001_947]
        .map(|id| game.npc_table().unwrap().actor_position(id).unwrap());
    for (i, deck) in decks.into_iter().enumerate() {
        let goal = 2 + i as u32;
        let shown = find(&step.replies, &[47, 0, 1]).expect("next tower");
        assert_eq!(shown[11..15], (390_140 + 2 * i as u32).to_le_bytes());
        let mut sand = deck;
        sand[1] -= 5.5;
        let now = T0 + 10_000 * (i as u64 + 1);
        for (offset, miss) in [decks[(i + 1) % 4], sand].into_iter().enumerate() {
            let idle = game.pet_tick(&at(miss), now - 2 + offset as u64).unwrap_or_default();
            assert!(find(&idle.replies, &[45, 0, 3]).is_none());
            assert!(game.world_challenge.is_active());
        }
        step = game.pet_tick(&at(deck), now).expect("deck arrival");
        let done = find(&step.replies, &[45, 0, 3]).expect("tower complete");
        assert_eq!(done[3..7], goal.to_le_bytes());
        assert_eq!(find(&step.replies, &[39, 0, 18]).is_some(), i == 3);
    }
    assert_eq!(find(&step.replies, &[39, 0, 18]).unwrap()[15], 1);
}

#[test]
fn a_delivery_walks_to_the_named_people_and_pays_the_jobs_rate() {
    let mut game = ready(POSTMAN, DELIVERY);
    let coins = game.inventory.state().coins;
    let row = game
        .world_challenge
        .content
        .as_ref()
        .unwrap()
        .get(DELIVERY)
        .unwrap()
        .clone();
    let (player, instance, _) = offer(&mut game, SANCTUARY_POSTBOXES, row.name_id, T0);
    let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    assert!(
        spawns(&go.replies).is_empty(),
        "the people are already in the world"
    );
    let mut last = Outcome::default();
    let stops = &row.stages[0].recipients;
    for (n, stop) in stops.iter().enumerate() {
        let there = where_is(&game, *stop);
        last = game
            .pet_tick(&there, T0 + 1_000 + 500 * n as u64)
            .unwrap_or_default();
    }
    assert_eq!(
        find(&last.replies, &[39, 0, 18]).expect("the result")[15],
        1
    );
    assert_eq!(game.inventory.state().coins, coins + row.coins);
    let xp = game.challenge_xp(&row);
    assert_eq!(
        game.profiles
            .as_ref()
            .unwrap()
            .state()
            .experience
            .get(&POSTMAN)
            .copied(),
        Some(xp),
        "the job's activity rate, or the row's own XP without one"
    );
    assert_eq!(
        game.npc_quests
            .as_ref()
            .unwrap()
            .progress(1)
            .unwrap()
            .counts,
        vec![1]
    );
}

/// C9 (B3): a row whose source records its own XP (`pays_own_xp`, the wiki's figure) pays it in
/// every job; a row without the flag pays the job's `activity_xp` rate, its own XP the fallback.
#[test]
fn a_row_with_its_own_wiki_xp_pays_it_not_the_jobs_rate() {
    let game = ready(POSTMAN, DELIVERY);
    let content = game.world_challenge.content.as_ref().unwrap();
    let mut row = (**content.get(DELIVERY).unwrap()).clone();
    row.xp = 12_345;
    row.pays_own_xp = false;
    let rate = game.activity_xp(game.challenge_profile(&row), row.xp);
    assert_eq!(game.challenge_xp(&row), rate, "the job's rate");
    row.pays_own_xp = true;
    assert_eq!(game.challenge_xp(&row), 12_345, "the row's own XP, whatever the job's rate");
}

#[test]
fn closing_the_start_screen_answers_on_the_leave_not_the_close() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let (player, instance, _) = offer(&mut game, LUGABOW, 22_102, T0);
    let close = send(&mut game, &player, &[26, 0, 42, 0], T0 + 100);
    assert!(find(&close.replies, &[39, 0, 19]).is_none());
    assert!(game.world_challenge.is_active(), "still offered");
    let leave = send(&mut game, &player, &lifecycle(6, instance), T0 + 200);
    assert!(find(&leave.replies, &[39, 0, 19]).is_some());
    assert!(!game.world_challenge.is_active());
}

#[test]
fn zoning_away_drops_the_offer() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let (mut player, _, _) = offer(&mut game, LUGABOW, 22_102, T0);
    player.zone_id = 7;
    let out = game.pet_tick(&player, T0 + 100).unwrap_or_default();
    assert!(find(&out.replies, &[39, 0, 19]).is_some());
    assert!(!game.world_challenge.is_active());
}

#[test]
fn a_finished_run_whose_end_screen_was_never_closed_gives_way_to_the_next_offer() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let (player, first, _) = offer(&mut game, LUGABOW, 22_102, T0);
    send(&mut game, &player, &lifecycle(5, first), T0 + 100);
    game.pet_tick(&player, T0 + 100 + 91_000);
    assert!(
        !game.world_challenge.is_active(),
        "lost, waiting for the Close click"
    );
    let (_, second, again) = offer(&mut game, LUGABOW, 22_102, T0 + 200_000);
    assert_ne!(first, second, "a new instance");
    assert!(find(&again.replies, &[39, 0, 16]).is_some());
}

/// The shipped row of `challenge`, as the player's quest and payout read it.
fn shipped_row(game: &Gameplay, challenge: u32) -> std::sync::Arc<crate::world_challenge::Challenge> {
    game.world_challenge
        .content
        .as_ref()
        .expect("world_challenges.json is shipped")
        .get(challenge)
        .expect("the row is shipped")
        .clone()
}

/// Click every thing laid out at Go, standing at each; the last click's outcome.
fn take_every_thing(game: &mut Gameplay, things: &[NpcSpawn], from: u64) -> Outcome {
    let mut last = Outcome::default();
    for (n, thing) in things.iter().enumerate() {
        let at_it = at([thing.position[0], thing.position[1], thing.position[2]]);
        last = send(game, &at_it, &click(thing.actor_id), from + n as u64);
    }
    last
}

fn pursuit_target(step: &Outcome) -> NpcSpawn {
    let mut targets = spawns(&step.replies).into_iter()
        .filter(|npc| world_challenge::is_challenge_prop(npc.actor_id));
    let target = targets.next().expect("one pursuit target appeared");
    assert!(targets.next().is_none(), "no simultaneous copies");
    target
}

#[test]
fn nenjai_revisits_the_ridge_but_only_the_current_appearance_can_score() {
    let id = world_challenge::MASTERLESS_NINJA;
    let mut game = ready(2, id);
    game.profiles.as_mut().unwrap().activate(2).unwrap();
    let row = shipped_row(&game, id);
    let route = row.pursuit().unwrap();
    let summit = where_is(&game, row.giver);
    game.update_npc_visibility(&summit).unwrap();
    let table = game.npc_table().unwrap();
    let starter = table.marker_targets(table.visible())
        .find_map(|(guid, key, _)| (key == row.giver).then_some(guid)).unwrap();
    let (player, instance, _) = offer(&mut game, row.giver, row.name_id, T0);
    let start = T0 + 100;
    let go = send(&mut game, &player, &lifecycle(5, instance), start);
    let timer = find(&go.replies, &[47, 0, 10]).unwrap();
    assert_eq!(timer[3..7], row.time_limit_seconds.to_le_bytes());
    let mut goals = go.replies.iter().filter(|p| p.starts_with(&[47, 0, 1]));
    let catch = goals.next().unwrap();
    assert_eq!(catch[11..15], row.stages[0].name_id.to_le_bytes());
    assert_eq!(catch[catch.len() - 4..], row.stages[0].count.to_le_bytes());
    assert!(goals.next().is_none(), "one counter, not five goals");
    assert!(game.npc_table().unwrap().content_key(starter).is_none());
    assert!(!game.npc_table().unwrap().visible().contains(&starter));
    assert!(!game.shared_npc_view(&player, &[], &BTreeSet::from([starter])).unwrap().0.contains(&starter));

    let mut target = pursuit_target(&go);
    let mut previous = Vec::new();
    let mut revisited = false;
    let mut now = start;
    for (index, spot) in route.spots.iter().enumerate() {
        assert_eq!(target.name_string_id, row.stages[0].label_id);
        assert_eq!(target.model_id, row.stages[0].model_id);
        let here = at(target.position[..3].try_into().unwrap());
        assert_eq!([here.position[0], here.position[2]], [spot[0], spot[2]]);
        now += 1_000;
        let walked = game.pet_tick(&here, now).unwrap_or_default();
        assert!(find(&walked.replies, &[47, 0, 2]).is_none(), "standing here isn't a catch");
        let mut above = here.clone();
        above.position[1] += 30.0;
        let far = send(&mut game, &above, &click(target.actor_id), now);
        assert!(find(&far.replies, &[47, 0, 2]).is_none());
        for &(guid, position) in &previous {
            assert_ne!(guid, target.actor_id);
            revisited |= position == here.position;
            let stale = send(&mut game, &here, &click(guid), now);
            assert!(find(&stale.replies, &[47, 0, 2]).is_none());
        }
        previous.push((target.actor_id, here.position));
        let hit = send(&mut game, &here, &click(target.actor_id), now);
        let count = find(&hit.replies, &[47, 0, 2, 2, 0, 0, 0]).unwrap();
        assert_eq!(count[7..11], (index as u32 + 1).to_le_bytes());
        assert!(hit.replies.contains(&chat::string_say(target.actor_id, route.taunt_id)));
        let last = index + 1 == route.spots.len();
        assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [u32::from(last)]);
        assert_eq!(find(&hit.replies, &[39, 0, 18]).map(|p| p[15]), last.then_some(1));
        let again = send(&mut game, &here, &click(target.actor_id), now + 1);
        assert!(find(&again.replies, &[47, 0, 2]).is_none());
        assert!(find(&again.replies, &[39, 0, 18]).is_none());
        if last {
            let verdict = find(&hit.replies, &[39, 0, 18]).unwrap();
            assert_eq!(verdict[24..28], row.stages[0].count.to_le_bytes());
            assert!(spawns(&hit.replies).iter().any(|n| n.actor_id == starter));
            break;
        }
        let gone = game.pet_tick(&here, now + route.vanish_ms).unwrap();
        let remove = find(&gone.replies, &[35, 0, 3, 0]).unwrap();
        assert_eq!(remove[6..14], target.actor_id.to_le_bytes());
        assert_eq!(remove[23..27], row.stages[0].effect_id.to_le_bytes());
        assert!(i32::from_le_bytes(remove[27..31].try_into().unwrap()) > 0, "vanish fade");
        assert!(spawns(&gone.replies).is_empty());
        let hidden = game.pet_tick(&here, now + route.reappear_ms - 1).unwrap_or_default();
        assert!(spawns(&hidden.replies).is_empty());
        now += route.reappear_ms;
        target = pursuit_target(&game.pet_tick(&here, now).unwrap());
    }
    assert!(revisited);
    assert_eq!(game.npc_table().unwrap().content_key(starter), Some(row.giver));
    assert!(!game.world_challenge.playing());
}

#[test]
fn nenjai_rechecks_the_referral_and_restores_the_starter_for_a_fresh_attempt() {
    let id = world_challenge::MASTERLESS_NINJA;
    let mut game = ready(2, ARCHER_TEST);
    let row = shipped_row(&game, id);
    game.profiles.as_mut().unwrap().activate(2).unwrap();
    let early = game.begin_world_challenge(id, row.giver, 0).unwrap();
    assert!(find(&early.replies, &[39, 0, 16]).is_none(), "no referral");
    install(&mut game, ObjectiveKind::FinishMinigame { minigame_id: id }, 1);
    let (player, instance, _) = offer(&mut game, row.giver, row.name_id, T0);
    let profiles = game.profiles.as_mut().unwrap();
    profiles.unlock(ARCHER).unwrap();
    profiles.activate(ARCHER).unwrap();
    let refused = send(&mut game, &player, &lifecycle(5, instance), T0 + 10);
    assert!(find(&refused.replies, &[39, 0, 17]).is_none(), "not a Ninja at Go");
    assert!(!game.world_challenge.is_active());
    game.profiles.as_mut().unwrap().activate(2).unwrap();
    game.update_npc_visibility(&player).unwrap();
    let before = game.inventory.state().coins;
    let mut now = T0 + 100;
    let mut previous = None;
    for attempt in 0..3 {
        let (_, instance, _) = offer(&mut game, row.giver, row.name_id, now);
        now += 100;
        let go = send(&mut game, &player, &lifecycle(5, instance), now);
        let target = pursuit_target(&go);
        let here = at(target.position[..3].try_into().unwrap());
        if let Some(old) = previous {
            let stale = send(&mut game, &here, &click(old), now + 1);
            assert!(find(&stale.replies, &[47, 0, 2]).is_none());
        }
        previous = Some(target.actor_id);
        let first = send(&mut game, &here, &click(target.actor_id), now + 10);
        assert!(first.replies.contains(&vec![47, 0, 2, 2, 0, 0, 0, 1, 0, 0, 0]));
        let lost = match attempt {
            0 => send(&mut game, &here, &lifecycle(6, instance), now + 20),
            1 => {
                let mut away = here.clone();
                away.zone_id = 7;
                game.pet_tick(&away, now + 20).unwrap()
            }
            _ => {
                let wait = row.pursuit().unwrap().reappear_ms;
                let next = pursuit_target(&game.pet_tick(&here, now + 10 + wait).unwrap());
                let there = at(next.position[..3].try_into().unwrap());
                now += u64::from(row.time_limit_seconds) * 1_000;
                send(&mut game, &there, &click(next.actor_id), now)
            }
        };
        assert_eq!(find(&lost.replies, &[39, 0, 18]).unwrap()[15], 0);
        assert!(find(&lost.replies, &[47, 0, 11]).is_some());
        assert!(!game.world_challenge.playing());
        assert_eq!(game.inventory.state().coins, before);
        assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [0]);
        assert!(spawns(&lost.replies).iter().any(|n| {
            game.npc_table().unwrap().content_key(n.actor_id) == Some(row.giver)
        }));
        now += 100;
    }
}

/// Follow the actors in the actual Go/stage packets, not the planner's internal list.
/// The beach buckets have their own quest prerequisites and prop route in zone_quests_seaside.
#[test]
fn every_giver_course_quits_times_out_and_pays_the_displayed_boosted_reward() {
    use crate::consumable_effects::{Boosted, Kind::Boost, Spec};
    use crate::derby_gateway::DEMO_DERBY_DRIVER_PROFILE as DRIVER;
    use crate::world_challenge::Kind;

    let mut base = game();
    base.set_event_clock(Some(1_798_113_600_000)); // Both Snow Days gates open.
    base.load_live_events();
    for row in base.world_challenge.content.as_ref().unwrap().rows() {
        if world_challenge::bucket_quest(row.id).is_some() {
            continue;
        }
        eprintln!("course {}: {}", row.id, row.title);
        let mut game = base.clone();
        if row.id == world_challenge::FLU_SEASON {
            let profiles = game.profiles.as_mut().unwrap();
            profiles.unlock(11).unwrap();
            profiles.select(11, &game.inventory).unwrap();
            assert!(!game.challenge_available(row.id), "missing the mayor's list");
        }
        // The eight mailbox deliveries belong to Postman even when the player
        // arrives as a driver. Do not derive the expected payee from the row.
        let delivery = matches!(row.id, 14 | 238 | 239 | 240 | 248 | 263 | 266 | 270);
        let job = if delivery {
            let profiles = game.profiles.as_mut().unwrap();
            profiles.unlock(DRIVER).unwrap();
            profiles.activate(DRIVER).unwrap();
            let refused = game.begin_world_challenge(row.id, row.giver, 0).unwrap();
            assert!(find(&refused.replies, &[39, 0, 16]).is_none(), "untrained: {}", row.id);
            POSTMAN
        } else {
            game.challenge_profile(row)
        };
        game.profiles.as_mut().unwrap().unlock(job).unwrap();
        if row.id == world_challenge::MASTERLESS_NINJA {
            game.profiles.as_mut().unwrap().activate(job).unwrap();
        }
        install(&mut game, ObjectiveKind::FinishMinigame { minigame_id: row.id }, 1);
        if row.id == world_challenge::FLU_SEASON {
            let profiles = game.profiles.as_mut().unwrap();
            profiles.unlock(35).unwrap();
            profiles.select(35, &game.inventory).unwrap();
            assert!(!game.challenge_available(row.id), "Archer must not administer medicine");
            game.profiles.as_mut().unwrap().select(11, &game.inventory).unwrap();
        }
        let balance = |g: &Gameplay| g.inventory.state().coins;
        let experience = |g: &Gameplay, profile| g.profiles.as_ref().unwrap().state().experience
            .get(&profile).copied().unwrap_or_default();
        let xp = |g: &Gameplay| experience(g, job);
        let before = (balance(&game), xp(&game));
        let driver_before = delivery.then(|| experience(&game, DRIVER));
        let (player, instance, _) = offer(&mut game, row.giver, row.name_id, T0);
        for raises in [Boosted::Stars, Boosted::Coins] {
            game.apply_consumable_effect(player.guid, player.position, Spec {
                kind: Boost { raises, percent: 50 },
                duration_ms: 1_800_000,
                icon_id: 1,
                name_id: 1,
            }, T0 + 10).unwrap();
        }
        let mut now = T0 + 100;
        let mut step = send(&mut game, &player, &lifecycle(5, instance), now);
        assert!(find(&step.replies, &[39, 0, 17]).is_some());
        let timer = find(&step.replies, &[47, 0, 10]).expect("HUD countdown");
        assert_eq!(&timer[3..], &row.time_limit_seconds.to_le_bytes());
        for quit in [true, false] {
            let mut attempt = game.clone();
            let lost = if quit {
                send(&mut attempt, &player, &lifecycle(6, instance), now + 1)
            } else {
                let deadline = now + u64::from(row.time_limit_seconds) * 1_000;
                attempt.pet_tick(&player, deadline - 1);
                assert!(attempt.world_challenge.is_active());
                attempt.pet_tick(&player, deadline).unwrap()
            };
            assert_eq!(find(&lost.replies, &[39, 0, 18]).unwrap()[15], 0);
            assert!(find(&lost.replies, &[39, 0, 68]).is_none());
            assert!(!attempt.world_challenge.is_active());
            assert_eq!((balance(&attempt), xp(&attempt)), before);
            assert_eq!(attempt.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [0]);
        }

        for stage in &row.stages {
            let actors = spawns(&step.replies);
            let tick = |g: &mut Gameplay, who, t| g.pet_tick(&who, t).unwrap_or_default();
            match stage.kind {
                Kind::Catch if stage.pursuit.is_some() => {
                    let wait = stage.pursuit.as_ref().unwrap().reappear_ms;
                    for i in 0..stage.count {
                        let actor = pursuit_target(&step);
                        let target = at(actor.position[..3].try_into().unwrap());
                        now += 100;
                        step = send(&mut game, &target, &click(actor.actor_id), now);
                        if i + 1 < stage.count {
                            now += wait;
                            step = tick(&mut game, target, now);
                        }
                    }
                }
                Kind::Return => {
                    now += 100;
                    step = if let Some(&key) = stage.recipients.first() {
                        let at = where_is(&game, key);
                        let idle = tick(&mut game, at.clone(), now - 1);
                        assert!(find(&idle.replies, &[39, 0, 18]).is_none());
                        send(&mut game, &at, &click(key), now)
                    } else {
                        tick(&mut game, player.clone(), now)
                    };
                }
                Kind::Deliver => {
                    for &key in &stage.recipients {
                        let pos = game.npc_interaction.as_ref().unwrap().location(key)
                            .map(|(_, p)| p).or_else(|| game.npc_table()?.actor_position(key)).unwrap();
                        now += 100;
                        step = tick(&mut game, at(pos), now);
                    }
                }
                kind => {
                    let postal_label = match row.id {
                        262 => Some(101003), // Party Invitation
                        263 => Some(4095),   // Mailbox
                        _ => None,
                    };
                    if postal_label.is_some() {
                        assert_eq!(actors.len(), stage.count as usize, "partial course: {}", row.id);
                    }
                    for actor in &actors {
                        let target = at([actor.position[0], actor.position[1], actor.position[2]]);
                        if let Some(label) = postal_label {
                            assert_eq!(actor.name_string_id, label);
                            assert_eq!(actor.hide_nameplate, 0);
                        }
                        if matches!(row.id, 216 | 224 | 227 | 232 | 241 | 243 | 246 | 262 | 263 | 265 | 301 | 311) {
                            let idle = tick(&mut game, target.clone(), now + 1);
                            assert!(find(&idle.replies, &[35, 0, 3, 0]).is_none(), "walk-over: {}", row.id);
                            let mut above = target.clone();
                            above.position[1] += 50.0;
                            let miss = send(&mut game, &above, &click(actor.actor_id), now + 2);
                            assert!(find(&miss.replies, &[35, 0, 3, 0]).is_none(), "wrong floor: {}", row.id);
                            assert!(find(&miss.replies, &[45, 0, 3]).is_none(), "wrong floor credit: {}", row.id);
                        }
                        let throws = if kind == Kind::Volley { stage.count } else { 1 };
                        for _ in 0..throws {
                            now += if kind == Kind::Volley { 600 } else { 100 };
                            step = if kind == Kind::Race {
                                tick(&mut game, target.clone(), now)
                            } else {
                                send(&mut game, &target, &click(actor.actor_id), now)
                            };
                        }
                        if kind == Kind::Carry {
                            now += 100;
                            step = tick(&mut game, player.clone(), now);
                        }
                    }
                }
            }
        }
        let over = find(&step.replies, &[39, 0, 18]).expect("course completed");
        assert_eq!(over[15], 1);
        let coins = balance(&game) - before.0;
        let stars = xp(&game) - before.1;
        let raised = |n: u32| n + n.div_ceil(2);
        assert_eq!(coins, raised(row.coins + row.bonuses.iter().map(|b| b.coins).sum::<u32>()));
        assert_eq!(stars, raised(game.challenge_xp(row)));
        if let Some(before) = driver_before {
            assert!(stars > 0, "missing Postman XP on {}", row.id);
            assert_eq!(experience(&game, DRIVER), before, "delivery XP leaked to driver on {}", row.id);
        }
        assert_eq!(over[16..20], stars.to_le_bytes());
        let paid = find(&step.replies, &[39, 0, 68]).expect("paid reward bundle");
        // 15-byte header, six dwords, members-only byte, then the first reward bundle.
        assert_eq!(paid[40], 1);
        assert_eq!(paid[41..45], coins.to_le_bytes());
        assert_eq!(paid[45..49], stars.to_le_bytes());
        let goal = find(&step.replies, &[45, 0, 3, 1, 0, 0, 0]).unwrap();
        assert_eq!(goal[11..15], stars.to_le_bytes());
        send(&mut game, &player, &lifecycle(7, instance), now + 1);
        assert_eq!((balance(&game), xp(&game)), (before.0 + coins, before.1 + stars));
        assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [1]);
        eprintln!("course {} passed: +{coins} coins, +{stars} stars", row.id);
    }
}

#[test]
fn a_refused_grant_keeps_the_win_but_reports_no_earnings() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let cap = i32::MAX as u32;
    game.inventory.grant_coins(cap - game.inventory.state().coins).unwrap();
    let (player, instance, _) = offer(&mut game, LUGABOW, 22_102, T0);
    let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    let end = take_every_thing(&mut game, &spawns(&go.replies), T0 + 200);
    let verdict = find(&end.replies, &[39, 0, 18]).unwrap();
    assert_eq!(verdict[15], 1, "still a win");
    assert_eq!(verdict[16..20], 0_u32.to_le_bytes());
    assert!(find(&end.replies, &[39, 0, 68]).is_none());
    assert_eq!(game.inventory.state().coins, cap);
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [1]);
}

#[test]
fn snowball_quest_drops_stale_offers_and_hits_before_the_next_tick() {
    let mut game = game();
    game.set_event_clock(Some(1_798_113_600_000)); // Both Snow Days gates open.
    game.load_live_events();
    let row = shipped_row(&game, 733);
    install(&mut game, ObjectiveKind::FinishMinigame { minigame_id: row.id }, 1);

    // A timed quest id is not a team matchmaking queue, even at Calvin.
    let mut join = vec![141, 0, 3, 0];
    join.extend([0; 12]);
    join.extend(row.id.to_le_bytes());
    let at_calvin = where_is(&game, row.giver);
    let request = send(&mut game, &at_calvin, &join, T0 - 1);
    assert!(find(&request.replies, &[141, 0, 4, 0]).is_none());
    assert!(request.zoning.is_none() && request.scene_zoning.is_none());
    assert!(!game.world_challenge.is_active());
    let (player, instance, _) = offer(&mut game, row.giver, row.name_id, T0);

    let mut away = player.clone();
    away.zone_id = 7;
    let go = lifecycle(5, instance);
    let mut stale = game.clone();
    let refused = send(&mut stale, &away, &go, T0 + 100);
    assert!(find(&refused.replies, &[39, 0, 19]).is_some());
    assert!(find(&refused.replies, &[39, 0, 17]).is_none());
    assert!(!stale.world_challenge.is_active());

    let started = send(&mut game, &player, &go, T0 + 100);
    let gathered = take_every_thing(&mut game, &spawns(&started.replies), T0 + 500);
    let targets = spawns(&gathered.replies);
    let (last, others) = targets.split_last().unwrap();
    take_every_thing(&mut game, others, T0 + 1_000);
    away.position = [last.position[0], last.position[1], last.position[2]];
    let mut expired = game.clone();
    expired.set_event_clock(Some(1_798_286_400_000)); // December 26: Snow Days only.
    let closed = expired.pet_tick(&player, T0 + 2_000).unwrap();
    let departed = send(&mut game, &away, &click(last.actor_id), T0 + 2_000);
    for (attempt, out) in [(&game, departed), (&expired, closed)] {
        assert_eq!(find(&out.replies, &[39, 0, 18]).unwrap()[15], 0, "no win");
        assert!(before(&out.replies, &[47, 0, 11], &[39, 0, 19]), "timer and HUD close");
        assert!(!attempt.world_challenge.is_active());
        assert_eq!(attempt.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [0]);
    }
}

/// The three reconstructed Snow Days rounds are won by actual in-range interactions,
/// not by starting, gathering alone, replaying a used target or walking past the boss.
#[test]
fn trina_snowball_rounds_score_the_full_course_at_calvin_and_candi() {
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut base = Gameplay::load(&release, None).unwrap();
    base.set_event_clock(Some(1_798_113_600_000)); // December 24, 2026 12:00 UTC
    base.bind_npc_quest_catalogue(&crate::content::bundled_content(), 1).unwrap();
    for (id, quest, hits, model) in [
        (733, 3_958_512, 6, 140),
        (734, 3_958_516, 15, 1907),
        (735, 3_958_522, 10, 1944),
    ] {
        let mut game = base.clone();
        let row = shipped_row(&game, id);
        let npc = row.giver;
        let player = where_is(&game, npc);
        game.update_npc_visibility(&player).unwrap();
        let early = game.begin_world_challenge(id, npc, 0).unwrap();
        assert!(find(&early.replies, &[39, 0, 16]).is_none(), "no round without the quest");
        let engine = game.npc_quests.as_mut().unwrap();
        assert!(engine.offer(quest, 9_000_000_492).changed);
        let mut accept = vec![49, 0, 2, 0, 0, 0];
        accept.extend(quest.to_le_bytes());
        accept.push(1);
        send(&mut game, &player, &accept, T0 - 1);
        let (player, instance, _) = offer(&mut game, npc, row.name_id, T0);
        let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
        let piles = spawns(&go.replies);
        assert_eq!(piles.len(), hits);
        assert!(piles.iter().all(|p| p.model_id == 1757));
        let gathered = take_every_thing(&mut game, &piles, T0 + 500);
        assert!(find(&gathered.replies, &[39, 0, 18]).is_none());
        let targets = spawns(&gathered.replies);
        assert_eq!(targets.len(), if id == 735 { 1 } else { hits });
        assert!(targets.iter().all(|p| p.model_id == model));
        for i in 0..hits {
            let target = &targets[i % targets.len()];
            let player = at([target.position[0], target.position[1], target.position[2]]);
            let hit = send(&mut game, &player, &click(target.actor_id), T0 + 1_000 + i as u64 * 600);
            let won = find(&hit.replies, &[39, 0, 18]).is_some_and(|p| p[15] == 1);
            assert_eq!(won, i + 1 == hits, "game {id}, hit {}", i + 1);
        }
        assert_eq!(game.npc_quests.as_ref().unwrap().progress(quest).unwrap().counts, [1]);
    }
}

#[test]
fn soccer_barrel_requires_distinct_balls_before_reporting_to_eddie() {
    const QUEST: u32 = 3_140_017;
    const BARREL: u64 = 9_600_000_534;
    const EDDIE: u64 = 9_000_000_053;
    let id = world_challenge::MISSING_SOCCER_BALLS;
    let mut game = game();
    let profiles = game.profiles.as_mut().unwrap();
    profiles.unlock(52).unwrap();
    profiles.activate(52).unwrap();
    game.bind_npc_quest_catalogue(&crate::content::bundled_content(), 1).unwrap();
    let player = where_is(&game, BARREL);
    game.update_npc_visibility(&player).unwrap();
    let actor = 100_000_004_281;
    assert_eq!(game.npc_table().unwrap().content_key(actor), Some(BARREL));
    let early = send(&mut game, &player, &click(actor), T0);
    assert!(find(&early.replies, &[26, 0, 9, 0]).is_none());
    assert!(!game.challenge_available(id));
    let engine = game.npc_quests.as_mut().unwrap();
    assert!(engine.offer(QUEST, EDDIE).changed);
    assert!(engine.accept(QUEST).changed);
    let (player, instance, card) = offer(&mut game, BARREL, 415017, T0 + 100);
    let info = find(&card.replies, &[39, 0, 16]).unwrap();
    assert_eq!(&info[31..35], &8_i32.to_le_bytes(), "Soccer Star type, not job ID 52");
    let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 200);
    let goal = find(&go.replies, &[47, 0, 1]).unwrap();
    assert_eq!(&goal[11..15], &415123_u32.to_le_bytes());
    assert_eq!(&goal[17..21], &0_u32.to_le_bytes(), "no Secondary prefix");
    let balls: Vec<_> = spawns(&go.replies).into_iter()
        .filter(|n| world_challenge::is_challenge_prop(n.actor_id)).collect();
    assert_eq!(balls.len(), 8);
    assert!(balls.iter().all(|ball| ball.model_id == 487));
    let coins = game.inventory.state().coins;
    let touch = |game: &mut Gameplay, index: usize, second| {
        let position = balls[index].position[..3].try_into().unwrap();
        game.pet_tick(&at(position), T0 + second * 1_000_u64).unwrap_or_default()
    };
    for (second, index) in (1_u64..).zip([0, 0, 3, 4, 1, 5, 7, 6]) {
        touch(&mut game, index, second);
    }
    assert_eq!(game.inventory.state().coins, coins);
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(QUEST).unwrap().counts, [0, 0]);
    let mut abandoned = game.clone();
    abandoned.npc_quests = None;
    touch(&mut abandoned, 2, 9);
    assert!(!abandoned.world_challenge.is_active());
    assert_eq!(abandoned.inventory.state().coins, coins);

    let win = touch(&mut game, 2, 9);
    assert_eq!(find(&win.replies, &[39, 0, 18]).unwrap()[15], 1);
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(QUEST).unwrap().counts, [1, 0]);
    assert!(!game.challenge_available(id), "report to Eddie instead of farming the barrel");
    touch(&mut game, 2, 10);
    assert_eq!(game.inventory.state().coins, coins + 60);
}

#[test]
fn old_soccer_conversation_preserves_earned_rewards_only_at_eddie() {
    use crate::quest_engine::{QuestEngine, QuestProgress, QuestStatus};
    const ID: u32 = 3_140_017;
    let dir = crate::content::bundled_content();
    let engine = QuestEngine::from_split_content(&dir, 1, Default::default(), None).unwrap();
    for (status, pending, counts) in [
        (QuestStatus::Active, false, [0, 0]),
        (QuestStatus::Active, true, [1, 1]),
        (QuestStatus::Completed, false, [1, 1]),
    ] {
        let mut state = engine.state().clone();
        state.quests.insert(ID, QuestProgress { status: status.clone(), counts: vec![1] });
        state.pending_turnin = pending.then_some(ID);
        state.pending_turnin_actor = pending.then_some(9_500_003_335);
        let restored = QuestEngine::from_split_content(&dir, 1, Default::default(), Some(state)).unwrap();
        let progress = restored.progress(ID).unwrap();
        assert_eq!(progress.status, status);
        assert_eq!(progress.counts, counts);
        assert_eq!(restored.pending_turnin_actor(), pending.then_some(9_000_000_053));
    }
}

/// The keg starts the game. The ten mandatory and five optional flowers look identical.
#[test]
fn bixie_bud_blitz_collects_the_buds_and_returns_to_honey_for_the_postman_quest() {
    const KEG: u64 = 9_600_000_243;
    const SCENERY: u64 = 100_000_033_133;
    assert!(!game().challenge_available(BIXIE_BUD_BLITZ));
    let mut game = ready(POSTMAN, BIXIE_BUD_BLITZ);
    let coins = game.inventory.state().coins;
    let row = shipped_row(&game, BIXIE_BUD_BLITZ);
    let (player, instance, _) = offer(&mut game, KEG, row.name_id, T0);
    let scenery_visible = |g: &Gameplay| g.npc_table().unwrap().visible().contains(&SCENERY);
    assert!(scenery_visible(&game));
    let other = game.clone();
    let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    assert!(scenery_visible(&other) && !scenery_visible(&game));
    // A visibility refresh also draws unrelated actors which now fit the viewer cap.
    let added = spawns(&go.replies);
    assert!(added.iter().all(|npc| npc.name_string_id != 22612), "no scenery buds alongside the clickable ones");
    let mut buds: Vec<_> = added.into_iter()
        .filter(|npc| world_challenge::is_challenge_prop(npc.actor_id)).collect();
    assert_eq!(buds.len(), 15);
    assert!(buds.iter().all(|bud| bud.model_id == 256 && bud.hide_nameplate == 1));
    let mut quit = game.clone();
    send(&mut quit, &player, &lifecycle(6, instance), T0 + 200);
    assert!(scenery_visible(&quit));
    assert_eq!(quit.inventory.state().coins, coins);

    buds.reverse(); // Bonus GUIDs first must still advance the primary counter.
    let honey = where_is(&game, HONEY);
    take_every_thing(&mut game, &buds[..10], T0 + 1_000);
    let mut basic = game.clone();
    let hand_in = send(&mut basic, &honey, &click(HONEY), T0 + 2_000);
    assert_eq!(find(&hand_in.replies, &[39, 0, 18]).unwrap()[15], 1);
    assert_eq!(basic.inventory.state().coins, coins + 10);
    assert!(scenery_visible(&basic));

    let last = take_every_thing(&mut game, &buds[10..], T0 + 3_000);
    assert!(find(&last.replies, &[39, 0, 18]).is_none(), "return to Honey required");
    assert_eq!(game.inventory.state().coins, coins);
    let back = send(&mut game, &honey, &click(HONEY), T0 + 5_100);
    assert_eq!(find(&back.replies, &[39, 0, 18]).unwrap()[15], 1);
    assert!(back.changed && scenery_visible(&game));
    assert_eq!(game.inventory.state().coins, coins + 14);
    let quest = game.npc_quests.as_ref().unwrap().progress(1).unwrap();
    assert_eq!(quest.counts, vec![1], "FinishMinigame(243) credited");
    let _ = game.pet_tick(&honey, T0 + 6_000);
    assert_eq!(game.inventory.state().coins, coins + 14, "paid once");
    assert!(!game.world_challenge.is_active());
}

/// Postman: Biting Back starts at the Snowhill Postboxes, not on Loryn.
/// Eight Tricksters stand about; clicking each (the Mail Morph forms are not modelled, (R)) wins,
/// pays the row to the Postman and credits `FinishMinigame(301)`.
#[test]
fn biting_back_catches_the_tricksters_for_the_postman_quest() {
    let mut game = ready(POSTMAN, BITING_BACK);
    let coins = game.inventory.state().coins;
    let row = shipped_row(&game, BITING_BACK);
    assert_eq!(row.profile, POSTMAN, "a Postman game");
    let (player, instance, _) = offer(&mut game, SNOWHILL_POSTBOXES, row.name_id, T0);
    let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    let tricksters = spawns(&go.replies);
    assert_eq!(tricksters.len(), row.stages[0].count as usize, "the row's Tricksters");
    assert!(
        tricksters.iter().all(|t| t.model_id == row.stages[0].model_id),
        "every Trickster wears the row's model"
    );

    let last = take_every_thing(&mut game, &tricksters, T0 + 1_000);
    let won = find(&last.replies, &[39, 0, 18]).expect("the result");
    assert_eq!(won[15], 1, "won");
    assert!(last.changed, "the payout is a save");
    assert_eq!(game.inventory.state().coins, coins + row.coins, "the row's coins");
    assert_eq!(row.coins, 50, "(R) by difficulty 2");
    // The reference campaign has no `job_xp_curve.json`, so the row's own 35 XP is paid; a shipped
    // campaign pays the Postman's 93 per round instead (L927).
    assert_eq!(
        game.profiles
            .as_ref()
            .unwrap()
            .state()
            .experience
            .get(&POSTMAN)
            .copied(),
        Some(35),
        "the row's own XP to the Postman"
    );
    let quest = game.npc_quests.as_ref().unwrap().progress(1).unwrap();
    assert_eq!(quest.counts, vec![1], "FinishMinigame(301) credited");
    assert!(!game.world_challenge.is_active());
}

#[test]
fn packages_start_at_the_postboxes_and_go_to_vixie_in_one_trip() {
    let vixie = 9_000_000_174;
    let mut game = ready(POSTMAN, 246);
    let dest = where_is(&game, vixie);
    let row = shipped_row(&game, 246);
    let before = game.inventory.state().coins;
    let (boxes, instance, _) = offer(&mut game, 9_500_005_985, row.name_id, T0);
    let go = send(&mut game, &boxes, &lifecycle(5, instance), T0 + 100);
    let packages = spawns(&go.replies);
    let (last, others) = packages.split_last().unwrap();
    take_every_thing(&mut game, others, T0 + 200);
    let early = send(&mut game, &dest, &click(vixie), T0 + 300);
    assert!(find(&early.replies, &[39, 0, 18]).is_none());
    take_every_thing(&mut game, std::slice::from_ref(last), T0 + 400);
    let wrong = send(&mut game, &boxes, &click(100_000_002_297), T0 + 500);
    assert!(find(&wrong.replies, &[39, 0, 18]).is_none());
    assert_eq!(game.inventory.state().coins, before);
    let win = send(&mut game, &dest, &click(vixie), T0 + 600);
    assert_eq!(find(&win.replies, &[39, 0, 18]).unwrap()[15], 1);
    assert_eq!(game.inventory.state().coins, before + row.coins);
}

#[test]
fn ducks_speed_bonus_needs_two_minutes_one_second_left_not_a_two_minute_deadline() {
    let mut game = ready(48, 224);
    let row = shipped_row(&game, 224);
    let before = game.inventory.state().coins;
    let (player, instance, _) = offer(&mut game, row.giver, row.name_id, T0);
    let start = T0 + 100;
    let go = send(&mut game, &player, &lifecycle(5, instance), start);
    take_every_thing(&mut game, &spawns(&go.replies)[..10], start + 100);
    let waterwings = 9_000_000_233;
    let pier = where_is(&game, waterwings);
    for (elapsed, coins) in [(59_000, 3), (59_001, 2), (179_999, 2), (180_000, 0)] {
        let mut attempt = game.clone();
        let end = send(&mut attempt, &pier, &click(waterwings), start + elapsed);
        let verdict = find(&end.replies, &[39, 0, 18]).unwrap();
        assert_eq!(verdict[15], u8::from(coins != 0));
        assert_eq!(attempt.inventory.state().coins, before + coins, "elapsed {elapsed}");
    }
}

#[test]
fn nog_takes_roots_but_only_hogosh_can_finish_the_stew_delivery() {
    let mut game = ready(48, 209);
    let row = shipped_row(&game, 209);
    let before = game.inventory.state().coins;
    let hogosh = 9_500_000_909;
    let dest = where_is(&game, hogosh);
    let (barrel, instance, _) = offer(&mut game, row.giver, row.name_id, T0);
    let go = send(&mut game, &barrel, &lifecycle(5, instance), T0 + 100);
    take_every_thing(&mut game, &spawns(&go.replies), T0 + 200);
    let cook = 9_500_000_925;
    let nog = where_is(&game, cook);
    for (who, key, offset) in [(&dest, hogosh, 300), (&nog, cook, 400),
                                (&nog, cook, 500), (&nog, hogosh, 600)] {
        let out = send(&mut game, who, &click(key), T0 + offset);
        assert!(find(&out.replies, &[39, 0, 18]).is_none());
        assert_eq!(game.inventory.state().coins, before);
        assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [0]);
    }
    let idle = game.pet_tick(&dest, T0 + 700).unwrap_or_default();
    assert!(find(&idle.replies, &[39, 0, 18]).is_none());
    let end = send(&mut game, &dest, &click(hogosh), T0 + 800);
    assert_eq!(find(&end.replies, &[39, 0, 18]).unwrap()[15], 1);
    assert_eq!(game.inventory.state().coins, before + row.coins);
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [1]);
}

#[test]
fn identical_pickups_fill_the_required_goal_then_each_bonus_in_order() {
    // Take the last-spawned actors first. They look identical to the player.
    for (id, required, extra, payout) in [
        (224, 10, 0, 3),
        (224, 10, 4, 3),
        (224, 10, 5, 5),
        (224, 10, 10, 7),
        (216, 3, 0, 3),
        (216, 3, 3, 4),
        (232, 5, 5, 4),
        (215, 3, 3, 4),
    ] {
        let mut game = ready(48, id);
        let coins = game.inventory.state().coins;
        let row = shipped_row(&game, id);
        let (player, instance, _) = offer(&mut game, row.giver, row.name_id, T0);
        let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
        let mut actors = spawns(&go.replies);
        actors.reverse();
        take_every_thing(&mut game, &actors[..required + extra], T0 + 1_000);
        // Reclick the last pickup: it must not promote a partial bonus or pay early.
        take_every_thing(&mut game, &actors[required + extra - 1..required + extra], T0 + 2_000);
        assert_eq!(game.inventory.state().coins, coins);
        let back = if let Some(&npc) = row.stages[1].recipients.first() {
            let dest = where_is(&game, npc);
            send(&mut game, &dest, &click(npc), T0 + 3_000)
        } else {
            game.pet_tick(&player, T0 + 3_000).unwrap_or_default()
        };
        assert_eq!(find(&back.replies, &[39, 0, 18]).unwrap()[15], 1);
        assert_eq!(game.inventory.state().coins, coins + payout, "{id}: {extra} extra");
        let _ = game.pet_tick(&player, T0 + 4_000);
        assert_eq!(game.inventory.state().coins, coins + payout);
    }
}

/// A84 14.2: row 311, Crystal Collection, after its fix: eight orange crystals by click, a return
/// to the giver, and two collect bonuses (three blue and three green crystals) standing beside
/// the course for the whole run. Taking every one pays both bonuses' coins on top of the row's.
#[test]
fn crystal_collection_pays_its_blue_and_green_bonuses() {
    let mut game = ready(48, 311);
    let coins = game.inventory.state().coins;
    let row = shipped_row(&game, 311);
    let (player, instance, _) = offer(&mut game, row.giver, row.name_id, T0);
    let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    let things = spawns(&go.replies);
    assert_eq!(
        things.iter().filter(|t| t.model_id == 1076).count(),
        row.stages[0].count as usize,
        "the row's orange crystals"
    );
    let bonus_coins: u32 = row.bonuses.iter().map(|b| b.coins).sum();
    let mut expected = row.stages[0].count as usize;
    for bonus in &row.bonuses {
        let collect = bonus.collect.expect("a collect bonus");
        assert_eq!(
            things.iter().filter(|t| t.model_id == collect.model_id).count(),
            collect.count as usize,
            "bonus {}'s crystals are laid out",
            bonus.name_id
        );
        expected += collect.count as usize;
    }
    assert_eq!(things.len(), expected, "only the course and the bonuses stand");

    const WALKER: u64 = 9_500_000_950;
    let walker = where_is(&game, WALKER);
    let early = send(&mut game, &walker, &click(WALKER), T0 + 500);
    assert!(find(&early.replies, &[39, 0, 18]).is_none());
    let last = take_every_thing(&mut game, &things, T0 + 1_000);
    assert!(
        find(&last.replies, &[39, 0, 18]).is_none(),
        "the crystals and bonuses alone do not win: the return is still open"
    );
    let walk = game.pet_tick(&walker, T0 + 2_000).unwrap_or_default();
    assert!(find(&walk.replies, &[39, 0, 18]).is_none(), "walking by cannot finish the game");
    let mut far = walker.clone();
    far.position[0] += 30.0;
    let mut above = walker.clone();
    above.position[1] += 15.0;
    let mut zoned = walker.clone();
    zoned.zone_id += 1;
    for (at, target) in [(&walker, 100_000_003_014), (&far, WALKER), (&above, WALKER), (&zoned, WALKER)] {
        let mut attempt = game.clone();
        let out = send(&mut attempt, at, &click(target), T0 + 2_100);
        assert!(find(&out.replies, &[39, 0, 18]).is_none());
        assert_eq!(attempt.inventory.state().coins, coins);
    }
    let mut expired = game.clone();
    let timeout = T0 + 100 + u64::from(row.time_limit_seconds) * 1_000;
    let lost = send(&mut expired, &walker, &click(WALKER), timeout);
    assert_eq!(find(&lost.replies, &[39, 0, 18]).unwrap()[15], 0);
    assert_eq!(expired.inventory.state().coins, coins);
    let back = send(&mut game, &walker, &click(WALKER), T0 + 5_000);
    let won = find(&back.replies, &[39, 0, 18]).expect("the result on clicking T.R.");
    assert_eq!(won[15], 1, "won");
    assert!(back.changed, "the payout is a save");
    assert_eq!(
        game.inventory.state().coins,
        coins + row.coins + bonus_coins,
        "the row's coins and both bonuses, once"
    );
    let _ = game.pet_tick(&player, T0 + 6_000);
    assert_eq!(
        game.inventory.state().coins,
        coins + row.coins + bonus_coins,
        "paid once"
    );
    assert!(!game.world_challenge.is_active());
}
