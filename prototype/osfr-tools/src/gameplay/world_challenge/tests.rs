//! L937: the in-world challenge through the real packet path: the giver's 26/8 menu, the 26/10
//! choice, the client's Go (39/5), clicks (26/8), the tick, and the end. The rules themselves are
//! tested in `crate::world_challenge`.
use super::super::t013_objective_events::{game, install};
use super::*;
use crate::{
    item_bar::use_wire::{Target, encode_client_request_start_ability},
    quest_engine::ObjectiveKind,
    startup_world::{NpcSpawn, parse_add_npc},
};

const PRACTICE_DUMMY: u64 = 9_000_093_466;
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
const GUEST_QUEST: u32 = 3_080_013;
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

fn choose_challenge(
    game: &mut Gameplay,
    giver: u64,
    name_id: u32,
    now: u64,
) -> (CharacterState, Outcome) {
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
    (player, out)
}

/// Open the giver's menu, choose the challenge and return the 39/16's instance id.
fn offer(
    game: &mut Gameplay,
    giver: u64,
    name_id: u32,
    now: u64,
) -> (CharacterState, i32, Outcome) {
    let (player, out) = choose_challenge(game, giver, name_id, now);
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
fn agility_opens_six_ordinal_goals_under_one_clock_and_pays_only_on_the_last_touch() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let coins = game.inventory.state().coins;
    let xp = |g: &Gameplay| g.profiles.as_ref().unwrap().state().experience.get(&ARCHER).copied();
    let initial_xp = xp(&game);
    let (player, instance, offered) = offer(&mut game, PRACTICE_DUMMY, 22_102, T0);
    assert!(
        before(&offered.replies, &[26, 0, 4, 0], &[39, 0, 16]),
        "the dialog closes before the start screen"
    );
    assert!(
        game.activity_busy(),
        "the start screen blocks other activities"
    );

    let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    assert_eq!(find(&go.replies, &[47, 0, 10]).unwrap()[3..], 90_u32.to_le_bytes());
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
    let goals = [387_176_u32, 22_107, 22_109, 22_113, 22_115, 22_117];
    let mut last = go;
    let mut last_actor = 0;
    for (i, name) in goals.into_iter().enumerate() {
        let goal = 2 + i as u8; // Win is hidden at 1.
        let thing = single_target(&last);
        assert_eq!((thing.model_id, thing.name_string_id), (226, 22_127 + i as i32));
        let mut rows = last.replies.iter().filter(|p| p.starts_with(&[47, 0, 1]));
        let row = rows.next().expect("one new goal");
        assert!(rows.next().is_none());
        assert_eq!(row[3..7], u32::from(goal).to_le_bytes());
        assert_eq!(row[11..15], name.to_le_bytes());
        assert!(find(&last.replies, &[45, 0, 1, goal, 0, 0, 0, 1, 0, 0, 0]).is_some());
        assert!(find(&last.replies, &[47, 0, 14]).is_some(), "arrow to the active target");
        assert!(find(&last.replies, &[39, 0, 18]).is_none());
        assert_eq!(game.inventory.state().coins, coins);
        assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [0]);

        let here = at(thing.position[..3].try_into().unwrap());
        last_actor = thing.actor_id;
        last = game.pet_tick(&here, T0 + 1_000 + i as u64 * 15_000).unwrap();
        assert!(find(&last.replies, &[47, 0, 3, goal, 0, 0, 0]).is_some());
        assert!(find(&last.replies, &[47, 0, 10]).is_none(), "never restart the clock");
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
    assert_eq!(game.inventory.state().coins, coins + 20);
    assert_eq!(xp(&game), initial_xp, "no separate trial XP");
    assert_eq!(won[16..20], 0_u32.to_le_bytes());
    let quest = game.npc_quests.as_ref().unwrap().progress(1).unwrap();
    assert_eq!(quest.counts, vec![1], "FinishMinigame(74) credited");

    // Settled: a repeat click, a tick and the automatic 39/7 change nothing and pay nothing.
    let again = send(&mut game, &player, &click(last_actor), T0 + 77_000);
    assert!(again.replies.is_empty() && !again.changed);
    game.pet_tick(&player, T0 + 91_000).unwrap_or_default();
    send(&mut game, &player, &lifecycle(7, instance), T0 + 91_100);
    assert_eq!(game.inventory.state().coins, coins + 20, "paid once");
    assert!(!game.world_challenge.is_active());
    send(&mut game, &player, &[26, 0, 42, 0], T0 + 91_200);
    assert!(
        game.world_challenge.offered.is_none(),
        "closed with the end screen"
    );
    assert!(!game.activity_busy());
}

#[test]
fn a_player_without_the_job_is_refused_before_the_start_screen() {
    let mut game = game();
    let (_, refused) = choose_challenge(&mut game, PRACTICE_DUMMY, 22_102, T0);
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
    let (player, instance, _) = offer(&mut game, PRACTICE_DUMMY, 22_102, T0);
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
    let (player, instance, _) = offer(&mut game, PRACTICE_DUMMY, 22_102, T0);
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
    let (player, instance, _) = offer(&mut game, PRACTICE_DUMMY, 22_102, T0);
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
    let (player, instance, _) = offer(&mut game, PRACTICE_DUMMY, 22_102, T0);
    let mut away = player.clone();
    away.position[0] += 13.0;
    let out = send(&mut game, &away, &lifecycle(5, instance), T0 + 100);
    assert!(
        find(&out.replies, &[35, 0, 2, 0]).is_none(),
        "nothing is laid out"
    );
    assert!(before(&out.replies, &[39, 0, 18], &[39, 0, 47]));
    assert!(before(&out.replies, &[39, 0, 47], &[39, 0, 19]));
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
fn mail_marksman_requires_a_fresh_selection_and_an_explicit_throw() {
    use crate::item_bar::use_wire::decode_slot_update;

    let mut game = ready(POSTMAN, world_challenge::MAIL_MARKSMAN);
    let row = shipped_row(&game, world_challenge::MAIL_MARKSMAN);
    let (player, instance, card) = offer(&mut game, SANCTUARY_POSTBOXES, row.name_id, T0);
    let slot = |out: &Outcome| out.replies.iter().filter_map(|p| decode_slot_update(p))
        .find(|s| s.bar == 3 && s.slot == 0);
    assert!(slot(&card).is_none());
    let start = T0 + 100;
    let go = send(&mut game, &player, &lifecycle(5, instance), start);
    let button = slot(&go).unwrap();
    assert!(button.server_enabled && !button.is_empty);
    assert_eq!((button.name, button.icon), (103_920, 724));
    assert_eq!((button.selector_a, button.target_selector), (1, 2));
    assert!(before(&go.replies, &[38, 0, 25, 0, 3, 0, 0, 0], &[39, 0, 17]));
    let boxes = spawns(&go.replies);
    let a = &boxes[0];
    let b = &boxes[1];
    let here = at(a.position[..3].try_into().unwrap());
    let mut edge = at(b.position[..3].try_into().unwrap());
    edge.position[1] += 6.0;
    let mut above = edge.clone();
    above.position[1] += 0.1;
    let toss = encode_client_request_start_ability(3, 0, Target::Guid(player.guid));
    let reject = |out: Outcome| {
        assert!(find(&out.replies, &[36, 0, 1, 0]).is_some());
        assert!(find(&out.replies, &[47, 0, 2]).is_none());
    };
    let selected = |out: Outcome, id| {
        let pin = find(&out.replies, &[47, 0, 14, 1]).unwrap();
        assert_eq!(le::u64(pin, 16), Some(id));
        assert!(find(&out.replies, &[47, 0, 2]).is_none());
    };
    let idle = game.pet_tick(&here, start + 1).unwrap_or_default();
    assert!(find(&idle.replies, &[47, 0, 2]).is_none(), "walking over a box never delivers");
    reject(send(&mut game, &here, &toss, start + 1));
    send(&mut game, &above, &click(b.actor_id), start + 2);
    reject(send(&mut game, &edge, &toss, start + 3));
    selected(send(&mut game, &here, &click(a.actor_id), start + 4), a.actor_id);
    selected(send(&mut game, &edge, &click(b.actor_id), start + 5), b.actor_id);
    for wrong in [
        encode_client_request_start_ability(1, 0, Target::Guid(player.guid)),
        encode_client_request_start_ability(3, 1, Target::Guid(player.guid)),
        encode_client_request_start_ability(3, 0, Target::Guid(b.actor_id)),
        encode_client_request_start_ability(3, 0, Target::Position(b.position)),
        toss[..23].to_vec(),
    ] {
        reject(send(&mut game, &edge, &wrong, start + 6));
    }
    reject(send(&mut game, &above, &toss, start + 7));
    let first = send(&mut game, &edge, &toss, start + 8);
    assert_eq!(le::u32(find(&first.replies, &[47, 0, 2]).unwrap(), 7), Some(1));
    reject(send(&mut game, &edge, &toss, start + 9));
    send(&mut game, &edge, &click(b.actor_id), start + 10);
    reject(send(&mut game, &edge, &toss, start + 11));
    selected(send(&mut game, &here, &click(a.actor_id), start + 12), a.actor_id);

    let mut away = here.clone();
    away.zone_id = 7;
    let deadline = start + u64::from(row.time_limit_seconds) * 1_000;
    for lost in [
        send(&mut game.clone(), &away, &toss, start + 13),
        send(&mut game.clone(), &here, &toss, deadline),
        send(&mut game, &here, &lifecycle(6, instance), start + 13),
    ] {
        assert!(slot(&lost).unwrap().is_empty);
        assert_eq!(find(&lost.replies, &[39, 0, 18]).unwrap()[15], 0);
        assert!(find(&lost.replies, &[39, 0, 68]).is_none());
    }
    let (_, next, _) = offer(&mut game, row.giver, row.name_id, start + 100);
    send(&mut game, &player, &lifecycle(5, next), start + 200);
    send(&mut game, &here, &click(a.actor_id), start + 201);
    reject(send(&mut game, &here, &toss, start + 202));
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [0]);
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
        assert!(game.blocks_world_pickup());
        let start = now + 100;
        let go = send(&mut game, &player, &lifecycle(5, instance), start);
        assert!(game.activity_busy());
        assert!(!game.blocks_world_pickup());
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
        assert!(!game.blocks_world_pickup());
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
    let (player, instance, _) = offer(&mut game, PRACTICE_DUMMY, 22_102, T0);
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
    let (mut player, _, _) = offer(&mut game, PRACTICE_DUMMY, 22_102, T0);
    player.zone_id = 7;
    let out = game.pet_tick(&player, T0 + 100).unwrap_or_default();
    assert!(find(&out.replies, &[39, 0, 18]).is_none(), "no verdict before Go");
    assert!(find(&out.replies, &[39, 0, 19]).is_some());
    assert!(!game.world_challenge.is_active());
}

#[test]
fn a_finished_run_whose_end_screen_was_never_closed_gives_way_to_the_next_offer() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let (player, first, _) = offer(&mut game, PRACTICE_DUMMY, 22_102, T0);
    send(&mut game, &player, &lifecycle(5, first), T0 + 100);
    game.pet_tick(&player, T0 + 100 + 91_000);
    assert!(
        !game.world_challenge.is_active(),
        "lost, waiting for the Close click"
    );
    let (_, second, again) = offer(&mut game, PRACTICE_DUMMY, 22_102, T0 + 200_000);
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

fn single_target(step: &Outcome) -> NpcSpawn {
    let mut targets = spawns(&step.replies).into_iter()
        .filter(|npc| world_challenge::is_challenge_prop(npc.actor_id));
    let target = targets.next().expect("one challenge target appeared");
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

    let mut target = single_target(&go);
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
        target = single_target(&game.pet_tick(&here, now).unwrap());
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
    assert!(find(&refused.replies, &[47, 0, 10]).is_none(), "not a Ninja at Go");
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
        let target = single_target(&go);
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
                let next = single_target(&game.pet_tick(&here, now + 10 + wait).unwrap());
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

/// Only the preceding race is saved. Take Blammo's quest and answer Squee before
/// the cart click in `offer` can advance the journal and expose the game.
fn prepare_guest(game: &mut Gameplay, row: &Challenge) {
    const BLAMMO: u64 = 9_500_000_872;
    let cart = where_is(game, row.giver);
    game.saved_npc_quests = Some(serde_json::from_value(serde_json::json!({
        "version": 1, "character_id": cart.guid, "auto_switch_selected": false,
        "quests": {"3080012": {"status": "completed", "counts": [3, 1]}}
    })).unwrap());
    game.bind_npc_quest_catalogue(&crate::content::bundled_content(), cart.guid).unwrap();
    game.update_npc_visibility(&cart).unwrap();
    assert_eq!(game.npc_table().unwrap().content_key(world_challenge::FIREWORK_CART), Some(row.giver));
    let locked = send(game, &cart, &click(world_challenge::FIREWORK_CART), T0 - 100);
    assert!(find(&locked.replies, &[26, 0, 9, 0]).is_none());
    assert!(find(&locked.replies, &[39, 0, 16]).is_none());
    assert!(!game.challenge_available(row.id));

    let giver = where_is(game, BLAMMO);
    assert!(game.npc_quests.as_mut().unwrap().offer(GUEST_QUEST, BLAMMO).changed);
    let mut accept = vec![49, 0, 2, 0, 0, 0];
    accept.extend(GUEST_QUEST.to_le_bytes());
    accept.push(1);
    send(game, &giver, &accept, T0 - 90);
    let (at, mut page) = choose_challenge(game, world_challenge::SQUEE, 3300, T0 - 80);
    for (now, line) in [(T0 - 70, 394610_u32), (T0 - 60, 394612)] {
        assert_eq!(find(&page.replies, &[26, 0, 3, 0]).unwrap()[4..8], line.to_le_bytes());
        assert_eq!(game.npc_quests.as_ref().unwrap().progress(GUEST_QUEST).unwrap().counts, [0; 5]);
        page = send(game, &at, &[26, 0, 6, 0, 1, 0, 0, 0], now);
    }
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(GUEST_QUEST).unwrap().counts, [1, 0, 0, 0, 0]);
}

#[test]
fn refused_fireworks_go_closes_the_launch_and_allows_a_fresh_start() {
    let mut game = game();
    let row = shipped_row(&game, world_challenge::GUEST_OF_HONOR);
    let job = game.challenge_profile(&row);
    let profiles = game.profiles.as_mut().unwrap();
    profiles.unlock(job).unwrap();
    profiles.activate(job).unwrap();
    prepare_guest(&mut game, &row);
    let (player, id, _) = offer(&mut game, row.giver, row.name_id, T0);
    let prior = game.state();
    // Within the general course radius, but out of reach of the actual cart.
    let away = at([-472.5, 9.864, 758.19]);
    let denied = send(&mut game, &away, &lifecycle(5, id), T0 + 10);
    let terminal: Vec<_> = denied.replies.iter().filter(|p| p.starts_with(&[39, 0])).collect();
    assert_eq!(terminal.iter().map(|p| p[2]).collect::<Vec<_>>(), [17, 18, 47, 19]);
    for p in &terminal {
        assert_eq!(p[3..7], id.to_le_bytes());
        assert_eq!(p[11..15], row.id.to_le_bytes());
    }
    assert_eq!(terminal[1][15..], [0; 13], "no win, stars, time or score");
    assert!(find(&denied.replies, &[47, 0, 10]).is_none());
    assert!(find(&denied.replies, &[36, 0, 5, 0]).is_none());
    assert!(rocket_markers(&denied, 10).is_empty());
    assert_eq!(game.world_challenge.runs.state(id), Some(RunState::Cancelled));
    assert!(!game.world_challenge.is_active());
    let after = game.state();
    assert_eq!(after.inventory, prior.inventory);
    assert_eq!(after.profiles, prior.profiles);
    assert_eq!(after.npc_quests, prior.npc_quests);

    send(&mut game, &player, &lifecycle(7, id), T0 + 20);
    let (_, fresh, _) = offer(&mut game, row.giver, row.name_id, T0 + 30);
    assert_ne!(fresh, id);
    let start = send(&mut game, &player, &lifecycle(5, fresh), T0 + 40);
    assert!(find(&start.replies, &[39, 0, 17]).is_some());
    assert!(find(&start.replies, &[47, 0, 10]).is_some());
    assert_eq!(game.world_challenge.firework_profile(), Some(job));
}

// Ignore ordinary quest markers in the same reply. Do not deduplicate: a
// second add or clear for the same logical rocket must fail the comparison.
fn rocket_markers(out: &Outcome, sub: u8) -> Vec<u64> {
    let size = if sub == 10 { 39 } else { 16 };
    let mut ids = Vec::new();
    for p in out.replies.iter().filter(|p| p.starts_with(&[35, 0, sub, 0])) {
        assert_eq!(p.len(), 8 + size * le::u32(p, 4).unwrap() as usize);
        for row in p[8..].chunks_exact(size) {
            let id = le::u64(row, 0).unwrap();
            if !world_challenge::is_challenge_prop(id) { continue; }
            if sub == 10 {
                assert_eq!(row[8], 0, "full, not enemy");
                assert_eq!(le::i32(row, 9), Some(2));
                assert_eq!(le::i32(row, 17), Some(6));
                assert_eq!(le::i32(row, 25), Some(7616));
                assert_eq!(row[33], 1, "map only");
            } else {
                assert_eq!(le::i32(row, 8), Some(6));
            }
            ids.push(id);
        }
    }
    ids.sort_unstable();
    ids
}

#[test]
fn guest_rocket_markers_follow_the_theft_and_clear_before_restart() {
    let mut game = game();
    let row = shipped_row(&game, world_challenge::GUEST_OF_HONOR);
    let job = game.challenge_profile(&row);
    let profiles = game.profiles.as_mut().unwrap();
    profiles.unlock(job).unwrap();
    profiles.activate(job).unwrap();
    prepare_guest(&mut game, &row);
    let (cart, instance, card) = offer(&mut game, row.giver, row.name_id, T0);
    assert!(rocket_markers(&card, 10).is_empty());
    let start = T0 + 100;
    let go = send(&mut game, &cart, &lifecycle(5, instance), start);
    let actors = spawns(&go.replies);
    let rockets: Vec<_> = actors.iter().filter(|a| a.model_id == 1291 && a.name_string_id == 7616).collect();
    let mut ids: Vec<_> = rockets.iter().map(|a| a.actor_id).collect();
    ids.sort_unstable();
    assert_eq!(ids.len(), 6);
    assert_eq!(rocket_markers(&go, 10), ids);
    let batch = position_of(&go.replies, &[35, 0, 10, 0, 6, 0, 0, 0]).unwrap();
    let spawned = spawns(&go.replies[..batch]);
    assert!(ids.iter().all(|id| spawned.iter().any(|a| a.actor_id == *id)));
    let pin = |out: &Outcome| le::u64(find(&out.replies, &[47, 0, 14, 1]).unwrap(), 16).unwrap();
    assert!(batch < position_of(&go.replies, &[47, 0, 14, 1]).unwrap());
    let a = rockets[0];
    assert_eq!(pin(&go), a.actor_id);

    let mut watch = at(a.position[..3].try_into().unwrap());
    watch.position[2] += 10.0;
    game.pet_tick(&watch, start + 4_010);
    let theft = game.pet_tick(&watch, start + 5_700).unwrap();
    assert_eq!(rocket_markers(&theft, 11), [a.actor_id]);
    assert!(before(&theft.replies, &[35, 0, 11, 0], &[35, 0, 3, 0]));
    let guard = pin(&theft);
    assert!(actors.iter().any(|actor| actor.name_string_id == 70381 && actor.actor_id == guard));
    assert_eq!(rocket_markers(&theft, 10), [guard]);
    assert!(before(&theft.replies, &[35, 0, 10, 0], &[47, 0, 14, 1]));

    let mut outstanding = ids.clone();
    outstanding.retain(|id| *id != a.actor_id);
    outstanding.push(guard);
    outstanding.sort_unstable();
    let mut away = watch.clone();
    away.zone_id = 7;
    let mut switched = game.clone();
    let profiles = switched.profiles.as_mut().unwrap();
    profiles.unlock(ARCHER).unwrap();
    profiles.activate(ARCHER).unwrap();
    let mut abandon = vec![26, 0, 23, 0];
    abandon.extend(GUEST_QUEST.to_le_bytes());
    for exit in [
        game.clone().pet_tick(&away, start + 5_800).unwrap(),
        switched.pet_tick(&watch, start + 5_800).unwrap(),
        send(&mut game.clone(), &watch, &abandon, start + 5_800),
        game.clone().pet_tick(&watch, start + 120_000).unwrap(),
    ] {
        assert_eq!(rocket_markers(&exit, 11), outstanding);
        assert!(rocket_markers(&exit, 10).is_empty());
    }

    let fish = encode_client_request_start_ability(1, 0, Target::Guid(guard));
    send(&mut game, &watch, &fish, start + 5_800);
    let hit = game.pet_tick(&watch, start + 6_300).unwrap();
    assert!(rocket_markers(&hit, 11).is_empty());
    let here = at(a.position[..3].try_into().unwrap());
    let credit = send(&mut game, &here, &click(guard), start + 6_400);
    assert_eq!(rocket_markers(&credit, 11), [guard], "clear at credit, not on departure");
    let quit = send(&mut game, &here, &lifecycle(6, instance), start + 6_500);
    outstanding.retain(|id| *id != guard);
    assert_eq!(rocket_markers(&quit, 11), outstanding);

    let (cart, fresh, _) = offer(&mut game, row.giver, row.name_id, start + 7_000);
    let replay = send(&mut game, &cart, &lifecycle(5, fresh), start + 7_100);
    let new_ids = rocket_markers(&replay, 10);
    assert_eq!(new_ids.len(), 6);
    assert!(new_ids.iter().all(|id| !ids.contains(id) && *id != guard));
    let stale = send(&mut game, &here, &click(guard), start + 7_200);
    assert!(rocket_markers(&stale, 11).is_empty());
    let quit = send(&mut game, &cart, &lifecycle(6, fresh), start + 7_300);
    assert_eq!(rocket_markers(&quit, 11), new_ids);
}

fn toolbar(replies: &[Vec<u8>]) -> &[u8] {
    replies.iter().rev().find(|p| p.starts_with(&[36, 0, 5, 0])).expect("job toolbar")
}

const MAILBAG: u64 = 100_000_004_095;

// A starter must not intercept the previous hand-in. Follow Talk, Thanks and Yes.
fn prepare_chef_starter(game: &mut Gameplay, row: &Challenge) -> u32 {
    let (npc, starter, prior, quest, shard) = match row.id {
        world_challenge::PACKAGE_RECOVERY => (9_000_000_120, MAILBAG, 3_050_007_u32, 3_050_008_u32, 10856),
        world_challenge::HARVEST_HICCUP => (9_000_000_096, 9_600_000_540, 3_050_016, 3_050_017, 75665),
        _ => unreachable!(),
    };
    let player = where_is(game, row.giver);
    // The opening-only reference lacks the referral rewards.
    let release = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    game.inventory = crate::inventory::Inventory::load(&release, None).unwrap();
    game.profiles.as_mut().unwrap().unlock(45).unwrap();
    game.profiles.as_mut().unwrap().activate(45).unwrap();
    game.saved_npc_quests = Some(serde_json::from_value(serde_json::json!({
        "version": 1, "character_id": player.guid, "auto_switch_selected": false,
        "quests": {(prior.to_string()): {"status": "active", "counts": [0]}}
    })).unwrap());
    game.bind_npc_quest_catalogue(&crate::content::bundled_content(), player.guid).unwrap();
    game.open_quests_directly();
    game.update_npc_visibility(&player).unwrap();
    let visible = game.npc_table().unwrap().visible();
    assert!(visible.contains(&npc) && !visible.contains(&starter));
    let early = send(game, &player, &click(starter), T0 - 100);
    assert!(find(&early.replies, &[26, 0, 9, 0]).is_none());
    let (_, talk) = choose_challenge(game, npc, 3300, T0 - 90);
    assert!(find(&talk.replies, &[49, 0, 13, 0]).is_some());
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(prior.to_le_bytes());
    let paid = send(game, &player, &thanks, T0 - 80);
    assert!(game.inventory.state().items.iter().any(|i| i.definition_id == shard && i.count == 1));
    let next = find(&paid.replies, &[49, 0, 1, 0]).expect("Chef game offer");
    assert_eq!(crate::le::u32(next, 6), Some(quest));
    assert!(!game.npc_table().unwrap().visible().contains(&starter));
    assert!(!game.challenge_available(row.id), "offered is not accepted");
    let mut accept = vec![49, 0, 2, 0, 0, 0];
    accept.extend(quest.to_le_bytes());
    accept.push(1);
    let accepted = send(game, &player, &accept, T0 - 70);
    assert!(spawns(&accepted.replies).iter().any(|n| n.actor_id == starter));
    quest
}

#[test]
fn package_recovery_lists_five_goals_but_lights_and_credits_only_the_current_parcel() {
    let mut base = game();
    let row = shipped_row(&base, world_challenge::PACKAGE_RECOVERY);
    let quest = prepare_chef_starter(&mut base, &row);
    check_chef_collection(base, &row, 101999, [101661, 101664, 101666, 101668, 101670],
        (268, 101663), (9_000_000_120, quest));
}

#[test]
fn harvest_hiccup_uses_gavins_basket_and_pays_the_hat_only_on_return() {
    let mut base = game();
    let row = shipped_row(&base, world_challenge::HARVEST_HICCUP);
    let quest = prepare_chef_starter(&mut base, &row);
    check_chef_collection(base, &row, 116971, [116973, 116975, 116977, 116979, 116981],
        (274, 116966), (9_000_000_096, quest));
}

#[test]
fn harvest_hiccup_keeps_old_basket_credit_and_replays_without_a_second_report() {
    for (status, counts) in [("active", [1, 0, 0]), ("active", [1, 1, 0]), ("completed", [1, 1, 1])] {
        let mut game = game();
        let row = shipped_row(&game, world_challenge::HARVEST_HICCUP);
        let player = where_is(&game, row.giver);
        game.profiles.as_mut().unwrap().unlock(45).unwrap();
        game.profiles.as_mut().unwrap().activate(45).unwrap();
        game.saved_npc_quests = Some(serde_json::from_value(serde_json::json!({
            "version": 1, "character_id": player.guid, "auto_switch_selected": false,
            "quests": {"3050016": {"status": "completed", "counts": [1]},
                       "3050017": {"status": status, "counts": counts}}
        })).unwrap());
        game.bind_npc_quest_catalogue(&crate::content::bundled_content(), player.guid).unwrap();
        game.update_npc_visibility(&player).unwrap();
        let progress = |g: &Gameplay| g.npc_quests.as_ref().unwrap().progress(3_050_017).unwrap().counts.clone();
        let (_, instance, _) = offer(&mut game, row.giver, row.name_id, T0);
        assert_eq!(progress(&game), counts);
        let before = game.state();
        let mut step = send(&mut game, &player, &lifecycle(5, instance), T0 + 10);
        for i in 1..=5 {
            let pos = single_target(&step).position;
            step = game.pet_tick(&at(pos[..3].try_into().unwrap()), T0 + i * 8_000).unwrap();
        }
        assert_eq!(find(&step.replies, &[39, 0, 18]).unwrap()[15], 1);
        assert_eq!(progress(&game), [1, 1, counts[2]]);
        let after = game.state();
        assert_eq!(after.inventory.coins, before.inventory.coins + 1);
        assert_eq!(after.inventory.items, before.inventory.items);
        assert_eq!(after.profiles, before.profiles);
        if status == "completed" {
            assert_eq!(after.npc_quests, before.npc_quests);
        }
    }
}

#[test]
fn fireworks_frenzy_collects_loose_piles_and_pays_the_hat_only_at_ricardo() {
    let mut base = game();
    let row = shipped_row(&base, 539);
    let release = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    base.inventory = crate::inventory::Inventory::load(&release, None).unwrap();
    base.profiles.as_mut().unwrap().unlock(45).unwrap();
    base.profiles.as_mut().unwrap().activate(45).unwrap();
    base.saved_npc_quests = Some(serde_json::from_value(serde_json::json!({
        "version": 1, "character_id": 1, "auto_switch_selected": false,
        "quests": {"3050011": {"status": "completed", "counts": [1]},
                   "3050012": {"status": "active", "counts": [0, 0, 0]}}
    })).unwrap());
    base.bind_npc_quest_catalogue(&crate::content::bundled_content(), 1).unwrap();
    base.open_quests_directly();
    check_chef_collection(base, &row, 115750, [115752, 115754, 115756, 115758, 115760],
        (1291, 115749), (9_000_000_178, 3_050_012));
}

fn check_chef_collection(
    mut base: Gameplay, row: &Challenge, primary_name: u32, names: [u32; 5],
    pickup: (i32, i32), (giver, quest): (u64, u32),
) {
    use crate::{le, terrain::Terrain};
    let (player, instance, offered) = offer(&mut base, row.giver, row.name_id, T0);
    let info = find(&offered.replies, &[39, 0, 16]).unwrap();
    assert_eq!(le::i32(info, 35), Some(1), "in-world results presentation");
    let count = 40 + 3 * 69;
    assert_eq!(le::u32(info, count), Some(2), "Win and one Primary goal");
    let primary = count + 4 + 103;
    assert_eq!(le::u32(info, primary + 4), Some(primary_name));
    assert_eq!(le::u32(info, primary + 99), Some(1));
    assert_eq!(info[primary + 103 + 4], 1, "show results on 39/19");
    let rewards = |game: &Gameplay| {
        let xp = game.profiles.as_ref().unwrap().state().experience.get(&45).copied().unwrap_or_default();
        let bag = game.inventory.state();
        let hats = bag.items.iter().filter(|i| i.definition_id == 75919).map(|i| i.count).sum::<u32>();
        (bag.coins, xp, hats)
    };
    let (coins, xp, hats) = rewards(&base);
    let go = lifecycle(5, instance);
    // Check both installation layouts when the local zone survey is present.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../lab/terrain");
    if dir.join("zone_0.hgt").is_file() {
        let mut heights = base.clone();
        heights.set_terrain(Some(Arc::new(Terrain::load_heights(&dir).unwrap())));
        let start = send(&mut heights, &player, &go, T0 + 10);
        assert_eq!(single_target(&start).model_id, pickup.0);
        if dir.join("zone_0.obs").is_file() {
            let terrain = Terrain::load(&dir).unwrap();
            assert!(terrain.obstacles().has(0));
            base.set_terrain(Some(Arc::new(terrain)));
        }
    }
    let mut step = send(&mut base, &player, &go, T0 + 10);
    let rows = step.replies.iter().filter(|p| p.starts_with(&[47, 0, 1]));
    assert!(rows.map(|p| le::u32(p, 11).unwrap()).eq(names));
    assert_eq!(le::u32(find(&step.replies, &[47, 0, 10]).unwrap(), 3), Some(120));
    for i in 0..5 {
        let goal = 2 + i as u32;
        let target = single_target(&step);
        assert_eq!((target.model_id, target.name_string_id), pickup);
        let id = target.actor_id;
        let pin = find(&step.replies, &[47, 0, 14, 1]).unwrap();
        // A private prop has no minimap indicator; the arrow follows its position.
        assert_eq!((le::u32(pin, 12), le::u64(pin, 16)), (Some(goal), Some(0)));
        for (axis, value) in target.position[..3].iter().enumerate() {
            assert_eq!(pin[28 + 4 * axis..32 + 4 * axis], value.to_le_bytes());
        }
        let activations = step.replies.iter().filter(|p| p.starts_with(&[45, 0, 1]));
        let opened = activations.map(|p| (le::u32(p, 3).unwrap(), le::u32(p, 7).unwrap()));
        assert!(opened.eq((i == 0).then_some((2, 5))), "one aggregate result");
        let loop_fx = find(&step.replies, &[35, 0, 41, 0]).unwrap();
        assert_eq!((le::u64(loop_fx, 4), le::i32(loop_fx, 16)), (Some(id), Some(5192)));
        let here = at(target.position[..3].try_into().unwrap());
        let now = T0 + 8_000 * (i + 1);
        let mut above = here.clone();
        above.position[1] += 5.0;
        let miss = base.pet_tick(&above, now - 2).unwrap_or_default();
        assert!(find(&miss.replies, &[47, 0, 3]).is_none());
        if i == 1 {
            let mut attempt = base.clone();
            let lost = send(&mut attempt, &player, &lifecycle(6, instance), now - 1);
            assert_eq!(le::u64(find(&lost.replies, &[35, 0, 42, 0]).unwrap(), 4), Some(id));
            let failed = lost.replies.iter().filter(|p| p.starts_with(&[47, 0, 4]));
            assert!(failed.map(|p| le::u32(p, 3).unwrap()).eq([3]), "one failure notification");
            assert!(find(&lost.replies, &[45, 0, 4, 2, 0, 0, 0]).is_some());
            assert_eq!(rewards(&attempt), (coins, xp, hats));
        }
        step = base.pet_tick(&here, now).unwrap();
        assert!(before(&step.replies, &[35, 0, 42, 0], &[35, 0, 3, 0]));
        assert_eq!(le::u64(find(&step.replies, &[35, 0, 42, 0]).unwrap(), 4), Some(id));
        assert_eq!(le::i32(find(&step.replies, &[35, 0, 3, 0]).unwrap(), 23), Some(5386));
        assert!(find(&step.replies, &[47, 0, 1]).is_none(), "no duplicate rows");
        assert!(find(&step.replies, &[47, 0, 10]).is_none(), "one clock");
        assert_eq!(le::u32(find(&step.replies, &[47, 0, 3]).unwrap(), 3), Some(goal));
        let progress = find(&step.replies, &[45, 0, 2]).unwrap();
        assert_eq!((le::u32(progress, 3), le::u32(progress, 7)), (Some(2), Some(i as u32 + 1)));
        assert_eq!(find(&step.replies, &[45, 0, 3, 2, 0, 0, 0]).is_some(), i == 4);
        assert_eq!(find(&step.replies, &[39, 0, 18]).map(|p| p[15]), (i == 4).then_some(1));
    }
    assert_eq!(rewards(&base), (coins + 1, xp, hats));
    send(&mut base, &player, &lifecycle(7, instance), T0 + 41_000);
    let (npc, talk) = choose_challenge(&mut base, giver, 3300, T0 + 42_000);
    assert!(find(&talk.replies, &[49, 0, 13, 0]).is_some());
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(quest.to_le_bytes());
    for now in [T0 + 43_000, T0 + 44_000] {
        send(&mut base, &npc, &thanks, now);
        assert_eq!(rewards(&base), (coins + 1, xp + 125, hats + 1));
    }
}

#[test]
fn package_recovery_rechecks_abandonment_at_go_and_allows_completed_replays() {
    let mut game = game();
    for (id, starter) in [(world_challenge::PACKAGE_RECOVERY, MAILBAG),
                          (world_challenge::HARVEST_HICCUP, 9_600_000_540)] {
        let row = shipped_row(&game, id);
        let mut first = game.clone();
        let quest = prepare_chef_starter(&mut first, &row);
        let (at, instance, _) = offer(&mut first, row.giver, row.name_id, T0);
        let mut abandon = vec![26, 0, 23, 0];
        abandon.extend(quest.to_le_bytes());
        send(&mut first, &at, &abandon, T0 + 2);
        assert!(!first.npc_table().unwrap().visible().contains(&starter));
        let stale = send(&mut first, &at, &lifecycle(5, instance), T0 + 3);
        assert!(find(&stale.replies, &[47, 0, 10]).is_none());
        assert!(!first.world_challenge.is_active());
    }

    let row = shipped_row(&game, world_challenge::PACKAGE_RECOVERY);
    let at = where_is(&game, row.giver);

    game.saved_npc_quests = Some(serde_json::from_value(serde_json::json!({
        "version": 1, "character_id": at.guid, "auto_switch_selected": false,
        "quests": {"3050007": {"status": "completed", "counts": [1]},
                   "3050008": {"status": "completed", "counts": [1, 1, 1]}}
    })).unwrap());
    game.bind_npc_quest_catalogue(&crate::content::bundled_content(), at.guid).unwrap();
    let (_, instance, _) = offer(&mut game, row.giver, row.name_id, T0 + 10);
    let replay = send(&mut game, &at, &lifecycle(5, instance), T0 + 20);
    assert!(find(&replay.replies, &[47, 0, 10]).is_some());
}

/// Follow the actors in the actual Go/stage packets, not the planner's internal list.
/// The beach buckets have their own quest prerequisites and prop route in zone_quests_seaside.
#[test]
fn every_giver_course_quits_times_out_and_pays_the_displayed_boosted_reward() {
    use crate::consumable_effects::{Boosted, Kind::Boost, Spec};
    use crate::derby_gateway::DEMO_DERBY_DRIVER_PROFILE as DRIVER;
    use crate::world_challenge::Kind;

    let base = game();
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
        let chef_quest = world_challenge::chef_starter_gate(row.id)
            .map(|_| prepare_chef_starter(&mut game, row));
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
        let guest = row.id == world_challenge::GUEST_OF_HONOR;
        if guest || row.id == world_challenge::MASTERLESS_NINJA {
            game.profiles.as_mut().unwrap().activate(job).unwrap();
        }
        if guest {
            prepare_guest(&mut game, row);
        } else if chef_quest.is_none() {
            install(&mut game, ObjectiveKind::FinishMinigame { minigame_id: row.id }, 1);
        }
        if row.id == world_challenge::SHOOSHBOOMING {
            // An unrelated quest that happens to require the same game does not unlock
            // Tad's barrels. The shipped-quest path exercises both attempts and replays.
            assert!(!game.challenge_available(row.id));
            continue;
        }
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
        let normal = guest.then(|| game.ability_activation_for(job).unwrap());
        let check_exit = |g: &Gameplay, out: &Outcome, won: u32| {
            let quests = g.npc_quests.as_ref().unwrap();
            if row.id == world_challenge::MAIL_MARKSMAN {
                let clear = out.replies.iter().filter_map(|p| crate::item_bar::use_wire::decode_slot_update(p))
                    .find(|s| s.bar == 3 && s.slot == 0).unwrap();
                assert!(clear.is_empty && !clear.server_enabled);
            }
            if let Some(original) = &normal {
                assert_eq!(quests.progress(GUEST_QUEST).unwrap().counts, [1, 1, won, 0, 0]);
                assert_eq!(toolbar(&out.replies), toolbar(original), "restore the job bar on exit");
                assert_eq!(toolbar(&g.ability_activation_for(job).unwrap()), toolbar(original));
            } else if let Some(quest) = chef_quest {
                assert_eq!(quests.progress(quest).unwrap().counts, [1, won, 0]);
            } else {
                assert_eq!(quests.progress(1).unwrap().counts, [won]);
            }
        };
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
        if row.id == 238 || row.id == 240 {
            assert!(find(&step.replies, &[38, 0, 25, 0, 3, 0, 0, 0]).is_none(),
                "neighboring delivery games keep their ordinary mailbox clicks");
        }
        let timer = find(&step.replies, &[47, 0, 10]).expect("HUD countdown");
        assert_eq!(&timer[3..], &row.time_limit_seconds.to_le_bytes());
        if guest {
            let bar = toolbar(&step.replies);
            assert_eq!(bar[4..8], job.to_le_bytes());
            for (slot, icon) in [(0, 4941_i32), (1, 292)] {
                let definition = crate::abilities::slot_definition_as(&step.replies, slot, 1).unwrap();
                assert_eq!(definition[18..22], icon.to_le_bytes());
                let offset = 24 + slot as usize * 41;
                assert_eq!(bar[offset..offset + 4], icon.to_le_bytes());
            }
            assert_eq!(toolbar(&game.ability_activation_for(job).unwrap()), bar, "refresh while playing");
        }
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
            check_exit(&attempt, &lost, 0);
        }

        for stage in &row.stages {
            let actors = spawns(&step.replies);
            let tick = |g: &mut Gameplay, who, t| g.pet_tick(&who, t).unwrap_or_default();
            match stage.kind {
                Kind::Collect if guest => {
                    assert_eq!(actors.iter().filter(|a| a.name_string_id == 70381).count(), 2);
                    let rockets = actors.iter().filter(|a| a.model_id == 1291 && a.name_string_id == 7616);
                    let mut collected = 0;
                    for rocket in rockets {
                        now += 100; // finish before the thieves start moving
                        let here = at(rocket.position[..3].try_into().unwrap());
                        step = send(&mut game, &here, &click(rocket.actor_id), now);
                        assert_eq!(rocket_markers(&step, 11), [rocket.actor_id]);
                        assert!(self::before(&step.replies, &[35, 0, 11, 0], &[35, 0, 3, 0]));
                        assert!(rocket_markers(&step, 10).is_empty());
                        collected += 1;
                    }
                    assert_eq!(collected, 6);
                }
                Kind::Return if guest => {
                    now += 100;
                    let squee = where_is(&game, world_challenge::SQUEE);
                    step = tick(&mut game, squee, now);
                    assert!(step.replies.contains(&chat::string_say(world_challenge::SQUEE, 399506)));
                }
                Kind::Use if row.id == world_challenge::MAIL_MARKSMAN => {
                    let toss = encode_client_request_start_ability(3, 0, Target::Guid(player.guid));
                    for actor in &actors {
                        let here = at(actor.position[..3].try_into().unwrap());
                        now += 100;
                        let select = send(&mut game, &here, &click(actor.actor_id), now);
                        assert!(find(&select.replies, &[47, 0, 2]).is_none());
                        step = send(&mut game, &here, &toss, now + 1);
                    }
                }
                Kind::Use if guest => {
                    let crate_actor = actors.iter().find(|a| a.model_id == 946).expect("fireworks crate");
                    let here = at(crate_actor.position[..3].try_into().unwrap());
                    let light = encode_client_request_start_ability(1, 1, Target::Guid(crate_actor.actor_id));
                    let effect = crate::abilities::effect_packets::encode_play_composite_effect(
                        crate_actor.actor_id, stage.effect_id, here.position,
                    );
                    let clicked = send(&mut game, &here, &click(crate_actor.actor_id), now + 1);
                    assert!(find(&clicked.replies, &[39, 0, 18]).is_none());
                    assert!(!clicked.replies.contains(&effect));
                    assert_eq!((balance(&game), xp(&game)), before);

                    // A stale cast after zoning must lose even before the next tick.
                    let mut away = here.clone();
                    away.zone_id = 7;
                    let mut interrupted = game.clone();
                    let lost = send(&mut interrupted, &away, &light, now + 2);
                    assert_eq!(find(&lost.replies, &[39, 0, 18]).unwrap()[15], 0);
                    assert!(!lost.replies.contains(&effect));
                    assert_eq!((balance(&interrupted), xp(&interrupted)), before);
                    check_exit(&interrupted, &lost, 0);

                    now += 100;
                    step = send(&mut game, &here, &light, now);
                    assert!(step.replies.contains(&effect), "key 2 ignites the crate");
                }
                Kind::Catch if stage.pursuit.is_some() => {
                    let wait = stage.pursuit.as_ref().unwrap().reappear_ms;
                    for i in 0..stage.count {
                        let actor = single_target(&step);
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
                    let required = if stage.spawn_count.is_some() { stage.count as usize } else { actors.len() };
                    for actor in &actors[..required] {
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
                        now += 100;
                        step = if kind == Kind::Race {
                            tick(&mut game, target.clone(), now)
                        } else {
                            send(&mut game, &target, &click(actor.actor_id), now)
                        };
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
        if guest {
            assert_eq!(stars, 0, "Kart Driver XP belongs to the later quest hand-in");
        }
        assert_eq!(over[16..20], stars.to_le_bytes());
        let paid = find(&step.replies, &[39, 0, 68]).expect("paid reward bundle");
        // 15-byte header, six dwords, members-only byte, then the first reward bundle.
        assert_eq!(paid[40], 1);
        assert_eq!(paid[41..45], coins.to_le_bytes());
        assert_eq!(paid[45..49], stars.to_le_bytes());
        let goal = find(&step.replies, &[45, 0, 3, 1, 0, 0, 0]).unwrap();
        assert_eq!(goal[11..15], stars.to_le_bytes());
        check_exit(&game, &step, 1);
        send(&mut game, &player, &lifecycle(7, instance), now + 1);
        assert_eq!((balance(&game), xp(&game)), (before.0 + coins, before.1 + stars));
        eprintln!("course {} passed: +{coins} coins, +{stars} stars", row.id);
    }
}

/// Each successful contact reveals the next private actor, not a new attempt.
fn sixth_target(game: &mut Gameplay, mut step: Outcome) -> NpcSpawn {
    for i in 0..5 {
        let target = single_target(&step);
        let here = at(target.position[..3].try_into().unwrap());
        step = send(game, &here, &click(target.actor_id), T0 + 1_000 + i);
    }
    let last = single_target(&step);
    assert_eq!(last.name_string_id, 22_132);
    last
}

#[test]
fn a_refused_grant_keeps_the_win_but_reports_no_earnings() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let cap = i32::MAX as u32;
    game.inventory.grant_coins(cap - game.inventory.state().coins).unwrap();
    let (player, instance, _) = offer(&mut game, PRACTICE_DUMMY, 22_102, T0);
    let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    let target = sixth_target(&mut game, go);
    let here = at(target.position[..3].try_into().unwrap());
    let end = send(&mut game, &here, &click(target.actor_id), T0 + 2_000);
    let verdict = find(&end.replies, &[39, 0, 18]).unwrap();
    assert_eq!(verdict[15], 1, "still a win");
    assert_eq!(verdict[16..20], 0_u32.to_le_bytes());
    assert!(find(&end.replies, &[39, 0, 68]).is_none());
    assert_eq!(game.inventory.state().coins, cap);
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [1]);
}

#[test]
fn zoning_invalidates_go_and_the_last_click_before_the_next_tick() {
    let mut game = ready(ARCHER, ARCHER_TEST);
    let (player, instance, _) = offer(&mut game, PRACTICE_DUMMY, 22_102, T0);
    let mut away = player.clone();
    away.zone_id = 7;
    let go = lifecycle(5, instance);
    let mut stale = game.clone();
    let refused = send(&mut stale, &away, &go, T0 + 100);
    assert!(before(&refused.replies, &[39, 0, 18], &[39, 0, 19]));
    assert!(find(&refused.replies, &[47, 0, 10]).is_none(), "no timer in the wrong zone");
    assert!(!stale.world_challenge.is_active());

    let started = send(&mut game, &player, &go, T0 + 100);
    let last = sixth_target(&mut game, started);
    away.position = last.position[..3].try_into().unwrap();
    let mut late = game.clone();
    let coins = game.inventory.state().coins;
    let expired = send(&mut late, &at(away.position), &click(last.actor_id), T0 + 90_100);
    assert_eq!(find(&expired.replies, &[39, 0, 18]).unwrap()[15], 0, "deadline wins over click");
    assert_eq!(late.inventory.state().coins, coins);
    assert_eq!(late.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [0]);
    let departed = send(&mut game, &away, &click(last.actor_id), T0 + 2_000);
    assert_eq!(find(&departed.replies, &[39, 0, 18]).unwrap()[15], 0, "no win");
    assert!(before(&departed.replies, &[47, 0, 11], &[39, 0, 19]), "timer and HUD close");
    assert!(!game.world_challenge.is_active());
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [0]);
}

/// Calvin hosts a team match. Candi's two invasion goals are public world events.
/// None of Trina's three quests can start a private course.
#[test]
fn trina_snowball_quests_do_not_start_private_courses_at_calvin_or_candi() {
    use crate::snowfight;
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut base = Gameplay::load(&release, None).unwrap();
    base.set_event_clock(Some(1_798_113_600_000)); // December 24, 2026 12:00 UTC
    base.bind_npc_quest_catalogue(&crate::content::bundled_content(), 1).unwrap();
    for (id, quest, npc) in [
        (snowfight::GAME, 3_958_512, snowfight::CALVIN),
        (734, 3_958_516, 9_500_000_733),
        (735, 3_958_522, 9_500_000_733),
    ] {
        let mut game = base.clone();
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
        let engine = game.npc_quests.as_mut().unwrap();
        if id == snowfight::GAME {
            assert_eq!(engine.open_finish_minigame_ids(), [snowfight::GAME]);
            // The quest bridge is not a matchmaking queue, even at Calvin.
            let mut join = vec![141, 0, 3, 0];
            join.extend([0; 12]);
            join.extend(id.to_le_bytes());
            let request = send(&mut game, &player, &join, T0);
            assert!(find(&request.replies, &[141, 0, 4, 0]).is_none());
            assert!(request.zoning.is_none() && request.scene_zoning.is_none());
        } else {
            assert!(engine.open_finish_minigame_ids().is_empty());
            engine.on_event(crate::quest_engine::QuestEvent::FinishMinigame { minigame_id: id }).unwrap();
        }
        let stale = game.begin_world_challenge(id, npc, 0).unwrap();
        assert!(find(&stale.replies, &[39, 0, 16]).is_none());
        assert!(!game.world_challenge.is_active());
        let progress = game.npc_quests.as_ref().unwrap().progress(quest).unwrap();
        assert_eq!(progress.status, crate::quest_engine::QuestStatus::Active);
        assert_eq!(progress.counts, [0]);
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
/// Any five Tricksters win. Close clicks stand in for the missing Wolf and cower sequence.
#[test]
fn biting_back_catches_the_tricksters_for_the_postman_quest() {
    let mut game = ready(POSTMAN, BITING_BACK);
    let coins = game.inventory.state().coins;
    let row = shipped_row(&game, BITING_BACK);
    assert_eq!(row.profile, POSTMAN, "a Postman game");
    let (player, instance, _) = offer(&mut game, SNOWHILL_POSTBOXES, row.name_id, T0);
    let go = send(&mut game, &player, &lifecycle(5, instance), T0 + 100);
    let tricksters = spawns(&go.replies);
    assert_eq!(tricksters.len(), 8);
    let goal = find(&go.replies, &[47, 0, 1]).unwrap();
    assert_eq!(goal[goal.len() - 4..], 5_u32.to_le_bytes());
    assert!(
        tricksters.iter().all(|t| t.model_id == row.stages[0].model_id),
        "every Trickster wears the row's model"
    );

    let fourth = take_every_thing(&mut game, &tricksters[3..7], T0 + 1_000);
    assert_eq!(le::u32(find(&fourth.replies, &[47, 0, 2]).unwrap(), 7), Some(4));
    assert!(find(&fourth.replies, &[39, 0, 18]).is_none());
    let duplicate = take_every_thing(&mut game, &tricksters[6..7], T0 + 1_100);
    assert!(find(&duplicate.replies, &[47, 0, 2]).is_none());
    assert!(find(&duplicate.replies, &[39, 0, 18]).is_none());
    assert_eq!(game.inventory.state().coins, coins);
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(1).unwrap().counts, [0]);

    let last = take_every_thing(&mut game, &tricksters[7..], T0 + 1_200);
    let won = find(&last.replies, &[39, 0, 18]).expect("the result");
    assert_eq!(won[15], 1, "won");
    assert_eq!(le::u32(won, 24), Some(5));
    for unused in &tricksters[..3] {
        assert_eq!(last.replies.iter().filter(|p| p.starts_with(&[35, 0, 3, 0])
            && le::u64(p, 6) == Some(unused.actor_id)).count(), 1);
    }
    let stale = take_every_thing(&mut game, &tricksters[..1], T0 + 1_300);
    assert!(find(&stale.replies, &[47, 0, 2]).is_none());
    assert!(find(&stale.replies, &[39, 0, 18]).is_none());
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
