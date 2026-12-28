//! T441 (Shared World slice 6): grouped players in one battle run share one arena, over real
//! sockets. The party is a real family-40 party; A starts battle 96 and B accepts the original
//! 41/102 prompt (T440). From then on the run has one summoner: one health, one minion set, one
//! driver tick for its enemies, one win; each member keeps their own health, knockout, results
//! and payout. Two parties at one marker, an ungrouped player, a disconnecting member and a
//! finished or abandoned run stay apart.
//!
//! Brawlers walk into melee range. The live 96 script moves the summoner and calls two
//! pairs of helpers before a player uses the exit. Client layouts: 36/10 writer `00a342e0`,
//! 35/5 enemy health, 35/2 AddNpc `00921a10`,
//! 32/7 attack processed, 39/18 game over, 39/45 prize wheel (see `encounter.rs`).
#[path = "../src/bin/osfr-bot.rs"]
#[allow(dead_code)]
mod bot;
#[path = "common/field_battle_fixture.rs"]
mod field_battle_fixture;
#[path = "../src/bin/osfr-gateway.rs"]
#[allow(dead_code)]
mod gateway_runner;
#[path = "common/group_battle_rig.rs"]
mod group_battle_rig;
#[path = "common/group_invite_wire.rs"]
mod group_invite_wire;
use field_battle_fixture::{Economy, assert_payout, economy, prize_ids};
use group_battle_rig::{A, B, BATTLE, BRAWLER, C, D, Rig, is_sub};
use osfr_tools::{
    encounter::{EncounterPhase, SharedArena},
    encounter_invite::Reply,
};
use std::{collections::BTreeSet, time::Duration};

// Fight 96 wire block: door, left, rage, right, scout, summoner (roster order).
const DOOR: u64 = 0x4647_0000_0000_6000;
const SUMMONER: u64 = DOOR + 5;
const SMALL: [u64; 2] = [DOOR + 2, DOOR + 4];
const GUARDIANS: [u64; 2] = [DOOR + 1, DOOR + 3];
/// The job XP one battle win pays (R, `BATTLE_JOB_XP`).
const WIN_XP: u32 = 50;

fn accept(who: u64) -> Reply {
    Reply {
        encounter: 0,
        run: 0,
        character: who,
        accept: true,
    }
}

fn arena_of(rig: &Rig, guid: u64) -> Option<(i32, SharedArena)> {
    rig.host(move |s| s.test_arena(guid))
}

fn health(arena: &SharedArena, guid: u64) -> u32 {
    arena
        .enemies()
        .iter()
        .find(|e| e.guid == guid)
        .unwrap()
        .health
}

/// Minions that are up and standing in the shared run.
fn awake(arena: &SharedArena) -> Vec<u64> {
    arena
        .enemies()
        .iter()
        .filter(|e| e.guid != SUMMONER && !e.dormant && e.health > 0)
        .map(|e| e.guid)
        .collect()
}

/// Hit the moving summoner until exactly the expected pair has emerged.
fn summon(rig: &mut Rig, pair: [u64; 2]) {
    for _ in 0..32 {
        let (_, arena) = arena_of(rig, A).unwrap();
        let up = awake(&arena);
        if !up.is_empty() {
            assert_eq!(up, pair);
            return;
        }
        rig.land(A, SUMMONER);
    }
    panic!("no summoning of {pair:?}");
}

fn clear_pair(rig: &mut Rig, pair: [u64; 2]) {
    summon(rig, pair);
    for target in pair {
        for _ in 0..16 {
            if health(&arena_of(rig, B).unwrap().1, target) == 0 {
                break;
            }
            rig.land(B, target);
        }
        assert_eq!(health(&arena_of(rig, A).unwrap().1, target), 0);
    }
}

fn call_and_clear_minions(rig: &mut Rig) {
    clear_pair(rig, SMALL);
    clear_pair(rig, GUARDIANS);
}

fn walk_to_exit(rig: &mut Rig) {
    for _ in 0..16 {
        if health(&arena_of(rig, A).unwrap().1, SUMMONER) == 0 {
            break;
        }
        rig.land(A, SUMMONER);
    }
    assert_eq!(health(&arena_of(rig, A).unwrap().1, SUMMONER), 0);
    rig.walk(A, [145.0, -0.35, 171.0]);
}

fn take_exit(rig: &mut Rig) {
    let click = [vec![26, 0, 8, 0], DOOR.to_le_bytes().to_vec(), vec![0]].concat();
    rig.bot(A).send_message(&bot::wrap(&click), "26/8").unwrap();
}

fn guid_at(message: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(message[at..at + 8].try_into().unwrap())
}

/// 35/2 AddNpc packets for `guid` in `messages`.
fn spawns(messages: &[Vec<u8>], guid: u64) -> usize {
    messages
        .iter()
        .filter(|m| is_sub(m, 35, 2) && guid_at(m, 4) == guid)
        .count()
}

/// The 35/5 health values sent for `guid`, in order.
fn hp_updates(messages: &[Vec<u8>], guid: u64) -> Vec<u32> {
    messages
        .iter()
        .filter(|m| is_sub(m, 35, 5) && guid_at(m, 4) == guid)
        .map(|m| u32::from_le_bytes(m[20..24].try_into().unwrap()))
        .collect()
}

/// 32/7 attack-processed packets whose attacker is `guid`.
fn swings_by(messages: &[Vec<u8>], guid: u64) -> usize {
    messages
        .iter()
        .filter(|m| is_sub(m, 32, 7) && guid_at(m, 4) == guid)
        .count()
}

fn game_overs(messages: &[Vec<u8>]) -> usize {
    messages
        .iter()
        .filter(|m| m.starts_with(&[39, 0, 18]))
        .count()
}

fn phase(rig: &Rig, guid: u64) -> Option<EncounterPhase> {
    rig.host(move |s| {
        s.test_gateway(guid)?
            .snapshot()
            .gameplay?
            .encounter?
            .active
            .map(|run| run.phase)
    })
}

fn econ(rig: &Rig, guid: u64, prizes: &BTreeSet<i32>) -> Economy {
    let prizes = prizes.clone();
    rig.host(move |s| economy(s.test_gateway(guid).unwrap(), &prizes))
}

/// `starter` starts the battle, `joiner` accepts the prompt and loads in: both are members of
/// one arena in the starter's run.
fn join(rig: &mut Rig, starter: u64, joiner: u64) -> i32 {
    let run = rig.starts_battle(starter);
    rig.pump(Duration::from_millis(600));
    rig.answers(joiner, accept(joiner));
    rig.until("the joiner in the run", |rig| {
        rig.host(move |s| s.test_location(joiner).is_some_and(|row| row.1 == run))
    });
    rig.ready(joiner);
    let messages = &rig.inbox[Rig::seat(joiner)];
    assert_eq!(spawns(messages, SUMMONER), 1, "missing or duplicate join burst");
    assert!(!hp_updates(messages, SUMMONER).is_empty(), "missing join health");
    let (instance, arena) = arena_of(rig, starter).expect("the accept opened a shared arena");
    assert_eq!(instance, run);
    assert_eq!(arena.members, BTreeSet::from([starter, joiner]));
    run
}

fn clear_inboxes(rig: &mut Rig) {
    for seat in 0..rig.bots.len() {
        rig.take(seat);
    }
}

#[test]
fn two_members_share_one_summoner_one_health_and_one_minion_set() {
    let mut rig = Rig::fighters(2, BRAWLER, 4);
    let run = rig.starts_battle(A);
    rig.pump(Duration::from_millis(600));

    // A hits once before B has joined: the run is still A's alone.
    rig.land(A, SUMMONER);
    let after_a = hp_updates(&rig.inbox[0], SUMMONER).last().copied().unwrap();
    assert!(
        arena_of(&rig, A).is_none(),
        "a lone run has no shared arena"
    );

    // B accepts. Gate 1: B gets the arena's current actors and health, and both are members.
    rig.take(1);
    rig.answers(B, accept(B));
    rig.until("B in the run", |rig| {
        rig.host(move |s| s.test_location(B).is_some_and(|row| row.1 == run))
    });
    rig.ready(B);
    // The late-join burst: the arena's actors at their current health.
    rig.until("B's late-join burst", |rig| {
        spawns(&rig.inbox[1], SUMMONER) > 0
            && hp_updates(&rig.inbox[1], SUMMONER).last() == Some(&after_a)
    });
    rig.pump(Duration::from_millis(300));
    let (instance_a, arena) = arena_of(&rig, A).expect("the accept opened a shared arena");
    let (instance_b, _) = arena_of(&rig, B).expect("B is a member");
    assert_eq!((instance_a, instance_b), (run, run));
    assert_eq!(arena.members, BTreeSet::from([A, B]));
    assert_eq!(
        health(&arena, SUMMONER),
        after_a,
        "the arena starts from A's run"
    );
    let burst = rig.take(1);
    assert_eq!(spawns(&burst, SUMMONER), 1, "B's burst spawns the summoner");
    assert_eq!(
        hp_updates(&burst, SUMMONER).last(),
        Some(&after_a),
        "at the health A left it"
    );

    // Gate 2: B and A hit alternately. One canonical health falls by every hit, and each hit
    // shows in the other member's view, until the first pair appears below 65%.
    clear_inboxes(&mut rig);
    let mut last = after_a;
    for round in 0..32 {
        if !awake(&arena_of(&rig, A).unwrap().1).is_empty() {
            break;
        }
        let (who, other) = if round % 2 == 0 { (B, 0) } else { (A, 1) };
        rig.land(who, SUMMONER);
        let now = health(&arena_of(&rig, A).unwrap().1, SUMMONER);
        assert!(
            now < last,
            "round {round}: {who}'s hit lowers the one health"
        );
        last = now;
        assert_eq!(
            hp_updates(&rig.inbox[other], SUMMONER).last(),
            Some(&now),
            "the other member sees the one health"
        );
    }
    let (_, arena) = arena_of(&rig, A).unwrap();
    let minions = awake(&arena);
    assert_eq!(minions, SMALL);
    for guid in &minions {
        for seat in 0..2 {
            assert_eq!(
                spawns(&rig.inbox[seat], *guid),
                1,
                "minion {guid} spawned once for member {seat}"
            );
        }
    }
}

#[test]
fn a_refused_hit_changes_nothing_in_the_shared_run() {
    let mut rig = Rig::fighters(2, BRAWLER, 16);
    join(&mut rig, A, B);
    rig.pump(Duration::from_millis(500));
    clear_inboxes(&mut rig);
    let (_, before) = arena_of(&rig, A).unwrap();
    // The spawn is 22 m from the summoner, outside Brawler melee reach.
    rig.hit(A, SUMMONER);
    rig.pump(Duration::from_millis(600));
    let (_, after) = arena_of(&rig, A).unwrap();
    let healths = |arena: &SharedArena| {
        arena
            .enemies()
            .iter()
            .map(|e| (e.guid, e.health))
            .collect::<Vec<_>>()
    };
    assert_eq!(healths(&after), healths(&before), "the refusal changed HP");
    assert_eq!(after.attack_clock(SUMMONER), before.attack_clock(SUMMONER));
    assert_eq!(after.members, before.members);
    assert_eq!(phase(&rig, A), Some(EncounterPhase::Fighting));
    for seat in 0..2 {
        assert!(
            hp_updates(&rig.inbox[seat], SUMMONER).is_empty(),
            "member {seat} was sent the refused hit"
        );
    }
}

#[test]
fn a_win_pays_every_member_once_and_a_close_returns_only_that_member() {
    let mut rig = Rig::fighters(2, BRAWLER, 12);
    let battles = field_battle_fixture::battles();
    let row = field_battle_fixture::battle(&battles, BATTLE).clone();
    let prizes = prize_ids(&row);
    let run = join(&mut rig, A, B);
    let (before_a, before_b) = (econ(&rig, A, &prizes), econ(&rig, B, &prizes));

    // A's hits call the minions in; B clears them; A lands the last hits. B never acts after
    // the minions fall.
    call_and_clear_minions(&mut rig);
    let (_, arena) = arena_of(&rig, A).unwrap();
    assert!(awake(&arena).is_empty() && health(&arena, SUMMONER) > 0);
    clear_inboxes(&mut rig);
    walk_to_exit(&mut rig);
    take_exit(&mut rig);
    rig.until("the win", |rig| {
        rig.host(move |s| s.test_arena(A).is_some_and(|(_, arena)| arena.won()))
    });
    rig.until("B's results", |rig| game_overs(&rig.inbox[1]) > 0);
    rig.pump(Duration::from_millis(500));
    let (a_inbox, b_inbox) = (rig.take(0), rig.take(1));
    for inbox in [&a_inbox, &b_inbox] {
        let updates: Vec<_> = inbox.iter().filter(|m| m.starts_with(&[39, 0, 68])).collect();
        assert_eq!(updates.len(), 1, "each winner gets one personal award card");
        // Header (15), six metadata words, member byte, first bundle's success byte.
        let update = updates[0];
        assert_eq!(field_battle_fixture::i32_at(update, 41) as u32,
            field_battle_fixture::u32_field(&row, "reward_coins"), "wheel coins counted twice");
        assert_eq!(field_battle_fixture::i32_at(update, 45) as u32, WIN_XP);
        assert!(field_battle_fixture::i32_at(update, 40 + 2 * 69 + 61) > 0, "lost wheel preview");
        assert!(inbox.iter().take_while(|m| !m.starts_with(&[39, 0, 18])).any(|m| m == update));
    }
    assert_eq!(game_overs(&a_inbox), 1, "A's results once");
    assert_eq!(
        game_overs(&b_inbox),
        1,
        "B's results once, though B did not act"
    );
    assert!(
        a_inbox.iter().any(|m| m.starts_with(&[39, 0, 45])),
        "A's prize wheel"
    );
    assert!(
        b_inbox.iter().any(|m| m.starts_with(&[39, 0, 45])),
        "B's prize wheel"
    );
    assert_eq!(phase(&rig, A), Some(EncounterPhase::Won));
    assert_eq!(phase(&rig, B), Some(EncounterPhase::Won));

    // Each member is paid exactly once: coins, one prize, the active job's XP.
    let (after_a, after_b) = (econ(&rig, A, &prizes), econ(&rig, B, &prizes));
    assert_payout(&before_a, &after_a, &row, &prizes, WIN_XP);
    assert_payout(&before_b, &after_b, &row, &prizes, WIN_XP);

    // A closes its results: only A returns. B is still in the run, still Won, unpaid again.
    rig.leaves_battle(A, run);
    let at_b = rig.host(|s| s.test_location(B).unwrap());
    assert_eq!((at_b.0.zone_id, at_b.1), (group_battle_rig::ZONE, run), "B stays in the run");
    assert_eq!(phase(&rig, B), Some(EncounterPhase::Won));
    // A replayed Close pays nothing and moves nobody.
    let settled = econ(&rig, A, &prizes);
    rig.leaves_battle(A, run);
    assert_eq!(econ(&rig, A, &prizes), settled);
    assert_eq!(econ(&rig, B, &prizes), after_b);
    rig.leaves_battle(B, run);
    assert_eq!(econ(&rig, B, &prizes), after_b, "closing pays nothing more");
    assert_eq!(econ(&rig, A, &prizes), settled);
}

/// F839: the win fan-out commits each member alone. B's save fails: B keeps nothing, sees no
/// results and the run is not frozen; once B's save works again, a later tick pays B once.
#[test]
fn a_member_whose_win_save_fails_is_paid_once_on_a_later_tick() {
    let mut rig = Rig::fighters(2, BRAWLER, 12);
    let battles = field_battle_fixture::battles();
    let row = field_battle_fixture::battle(&battles, BATTLE).clone();
    let prizes = prize_ids(&row);
    join(&mut rig, A, B);
    call_and_clear_minions(&mut rig);
    // Block only settlement, not combat autosaves while A is still fighting.
    walk_to_exit(&mut rig);
    let before_b = econ(&rig, B, &prizes);
    let real = rig.host(|s| {
        let path = s.test_state_path(B);
        let real = path.clone();
        *path = real.join("blocked.json"); // under B's save file: every save fails
        real
    });
    clear_inboxes(&mut rig);
    take_exit(&mut rig);
    rig.until("A's results", |rig| game_overs(&rig.inbox[0]) > 0);
    rig.pump(Duration::from_millis(500)); // several ticks; B's fan-out fails on each
    let pending = phase(&rig, B);
    let unpaid = econ(&rig, B, &prizes);
    let (_, arena) = arena_of(&rig, B).expect("B is still a member");
    rig.host(move |s| *s.test_state_path(B) = real);
    assert_eq!(game_overs(&rig.take(1)), 0, "B was shown a win it could not keep");
    assert_eq!(pending, Some(EncounterPhase::Fighting));
    assert_eq!(unpaid, before_b, "B's failed save changed B");
    assert!(arena.won() && !arena.faulted, "a save failure froze the run");
    rig.until("B's results", |rig| game_overs(&rig.inbox[1]) > 0);
    rig.pump(Duration::from_millis(500));
    assert_eq!(game_overs(&rig.take(1)), 1, "B's results once");
    assert_eq!(phase(&rig, B), Some(EncounterPhase::Won));
    assert_payout(&before_b, &econ(&rig, B, &prizes), &row, &prizes, WIN_XP);
}

#[test]
fn two_parties_at_one_marker_run_apart() {
    let mut rig = Rig::fighters(4, BRAWLER, 16);
    let first = join(&mut rig, A, B);
    let second = join(&mut rig, C, D);
    assert_ne!(first, second, "each party has its own run");
    assert_eq!(rig.host(|s| s.test_arena_count()), 2);
    let (_, one) = arena_of(&rig, A).unwrap();
    let (_, two) = arena_of(&rig, C).unwrap();
    assert!(one.members.is_disjoint(&two.members));
    assert_eq!(arena_of(&rig, B).unwrap().0, first);
    assert_eq!(arena_of(&rig, D).unwrap().0, second);
    let full = health(&two, SUMMONER);

    clear_inboxes(&mut rig);
    rig.land(A, SUMMONER);
    rig.pump(Duration::from_millis(800));
    let (_, one) = arena_of(&rig, B).unwrap();
    let (_, two) = arena_of(&rig, D).unwrap();
    assert!(
        health(&one, SUMMONER) < full,
        "the first run's summoner took the hit"
    );
    assert_eq!(health(&two, SUMMONER), full, "the second run's did not");
    // A late retransmit of its own scene load may still arrive: what must not is the new health.
    let hit = health(&one, SUMMONER);
    for seat in [2, 3] {
        assert!(
            !hp_updates(&rig.inbox[seat], SUMMONER).contains(&hit),
            "the other party saw nothing of it"
        );
    }
    assert_eq!(
        hp_updates(&rig.inbox[1], SUMMONER).last(),
        Some(&hit),
        "A's partner saw it"
    );
}

#[test]
fn a_disconnecting_member_leaves_the_fight_and_its_enemies_turn_on_the_other() {
    let mut rig = Rig::fighters(2, BRAWLER, 4);
    let run = join(&mut rig, A, B);
    // The first pair dies in one hit. Use the tougher guardians for a surviving target.
    clear_pair(&mut rig, SMALL);
    summon(&mut rig, GUARDIANS);
    let (_, arena) = arena_of(&rig, A).unwrap();
    let minion = (awake(&arena).into_iter())
        .max_by_key(|guid| (health(&arena, *guid), *guid))
        .expect("a minion is up");
    rig.land(B, minion);
    let (_, arena) = arena_of(&rig, B).unwrap();
    assert!(
        health(&arena, minion) > 0,
        "B's hit left the minion standing"
    );
    // It walks over and swings at B alone: A is never its target while B is.
    clear_inboxes(&mut rig);
    rig.until("the minion's swing at B", |rig| {
        swings_by(&rig.inbox[1], minion) > 0
    });
    assert_eq!(
        swings_by(&rig.inbox[0], minion),
        0,
        "A is not the minion's target"
    );

    // B drops its connection mid-fight: it leaves the arena, and the minion turns on A.
    rig.disconnect(B);
    rig.until("B out of the arena", |rig| {
        rig.host(|s| {
            s.test_arena(A)
                .is_some_and(|(_, arena)| arena.members.len() == 1)
        })
    });
    rig.take(0);
    rig.until("the minion turning on A", |rig| {
        swings_by(&rig.inbox[0], minion) > 0
    });
    // A is still in the fight: its next hit lands on the one summoner.
    let (_, arena) = arena_of(&rig, A).unwrap();
    let before = health(&arena, SUMMONER);
    rig.land(A, minion);
    assert!(health(&arena_of(&rig, A).unwrap().1, minion) < health(&arena, minion));
    assert_eq!(health(&arena_of(&rig, A).unwrap().1, SUMMONER), before);

    // B reconnects outside the run, at the safe pose the battle started from.
    rig.reconnect(B);
    let (state, location) = rig.host(|s| {
        (
            s.test_gateway(B).unwrap().state().clone(),
            s.test_location(B),
        )
    });
    assert_eq!(state.zone_id, 0, "B is back in the open world");
    assert_ne!(location.unwrap().1, run, "B is not in the run");
    assert!(arena_of(&rig, B).is_none(), "B is in no arena");
    let battles = field_battle_fixture::battles();
    let marker = field_battle_fixture::position(
        &field_battle_fixture::battle(&battles, BATTLE)["spawner"]["position"],
    );
    assert_eq!(state.position, marker, "B stands where the battle began");
    assert_eq!(rig.host(|s| s.test_arena(A).unwrap().1.members.len()), 1);
}

#[test]
fn a_knockout_is_personal_until_group_exhaustion_and_an_ex_member_gets_a_solo_run() {
    let mut rig = Rig::fighters(2, BRAWLER, 16);
    let run = join(&mut rig, A, B);
    clear_inboxes(&mut rig);
    let hp = |rig: &Rig, guid| rig.host(move |s| {
        s.test_gateway(guid).unwrap().snapshot().gameplay.unwrap().encounter.unwrap().player_health
    });
    // The first ten knockouts are recoverable and shared. Alternate who falls;
    // only that player needs to stand up. Drive damage beyond each revive grace.
    let mut revive = vec![41, 0, 122, 0];
    revive.extend([0; 9]);
    for n in 0..10 {
        let (down, other) = if n % 2 == 0 { (A, B) } else { (B, A) };
        rig.host(move |s| s.test_knock_out(down, 1_000_000 + n * 10_000));
        assert_eq!(hp(&rig, down), 0);
        assert!(hp(&rig, other) > 0);
        assert_eq!(phase(&rig, down), Some(EncounterPhase::Fighting));
        assert_eq!(phase(&rig, other), Some(EncounterPhase::Fighting));
        rig.bot(down).send_message(&bot::wrap(&revive), "41/122").unwrap();
        rig.until("the downed member to recover", |rig| hp(rig, down) > 0);
    }
    assert_eq!(game_overs(&rig.take(0)), 0);
    assert_eq!(game_overs(&rig.take(1)), 0);
    assert!(!arena_of(&rig, A).unwrap().1.lost());
    rig.host(|s| s.test_knock_out(B, 1_100_000));
    rig.until("the run lost", |rig| {
        rig.host(|s| s.test_arena(B).is_some_and(|(_, arena)| arena.lost()))
    });
    rig.until("both loss cards", |rig| rig.inbox.iter().all(|msgs| game_overs(msgs) > 0));
    for (seat, guid) in [(0, A), (1, B)] {
        assert_eq!(phase(&rig, guid), Some(EncounterPhase::Lost));
        assert_eq!(game_overs(&rig.take(seat)), 1);
    }
    assert!(!arena_of(&rig, B).unwrap().1.admits());

    // Both close; the arena goes with its members.
    rig.leaves_battle(A, run);
    rig.leaves_battle(B, run);
    rig.until("the arena gone", |rig| {
        rig.host(|s| s.test_arena_count()) == 0
    });
    // B, an ex-member, starts again: its own run, in an instance of its own, no arena.
    let again = rig.starts_battle(B);
    assert_ne!(again, run, "a new run, a new instance");
    assert!(arena_of(&rig, B).is_none(), "an ex-member's run is solo");
    clear_inboxes(&mut rig);
    rig.land(B, SUMMONER);
    assert!(
        rig.inbox[0].iter().all(|m| !is_sub(m, 35, 5)),
        "A sees none of B's run"
    );
    assert_eq!(rig.host(|s| s.test_arena_count()), 0);
}

/// What a hit itself answers with, minus what depends on where the kiting summoner stood: the
/// enemies' own motion and swings are not part of it, and positions are left out.
fn hit_answer(messages: &[Vec<u8>]) -> Vec<Vec<u8>> {
    messages
        .iter()
        .filter_map(|m| {
            let swing = |id: i32| [1112, 1404].contains(&id);
            let id = || i32::from_le_bytes(m[12..16].try_into().unwrap());
            if is_sub(m, 35, 2) || is_sub(m, 35, 16) {
                Some(m[..12].to_vec())
            } else if is_sub(m, 35, 5) || is_sub(m, 35, 12) {
                Some(m.clone())
            } else if is_sub(m, 32, 7) && guid_at(m, 4) == 1 {
                Some(m.clone())
            } else if is_sub(m, 35, 8) && (guid_at(m, 4) == 1 || swing(id())) {
                Some(m.clone())
            } else {
                None
            }
        })
        .collect()
}

/// A solo player's one hit, alone or with a grouped fight going on in another run.
fn solo_hit(grouped_fight: bool) -> Vec<Vec<u8>> {
    let mut rig = Rig::fighters(4, BRAWLER, 12);
    // C and D fight alone: the party is dissolved so that neither is invited or joined.
    rig.leave_party(C);
    if grouped_fight {
        join(&mut rig, A, B);
        summon(&mut rig, SMALL);
        rig.land(B, SMALL[0]);
    }
    rig.starts_battle(C);
    rig.pump(Duration::from_millis(600));
    clear_inboxes(&mut rig);
    for _ in 0..16 {
        rig.land(C, SUMMONER);
        if spawns(&rig.inbox[2], SMALL[0]) > 0 {
            break;
        }
    }
    for guid in SMALL {
        assert_eq!(spawns(&rig.inbox[2], guid), 1);
    }
    assert!(arena_of(&rig, C).is_none(), "C's run is solo");
    hit_answer(&rig.take(2))
}

#[test]
fn a_solo_run_answers_the_same_with_or_without_a_group_fight_elsewhere() {
    let alone = solo_hit(false);
    assert!(
        alone.len() >= 8,
        "the hit summoned the minions: {}",
        alone.len()
    );
    assert_eq!(solo_hit(true), alone);
}
