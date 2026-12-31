use super::*;
use fishing_packets::lifecycle;
use npc_quest_chain::{dialogue_line, objective_complete, said};
use osfr_tools::{
    consumable_effects::{encode_remove_temporary_appearance, encode_temporary_appearance},
    encounter::wire::animation,
    item_bar::use_wire::{Target, encode_client_request_start_ability},
    le,
};

#[allow(dead_code)]
#[path = "../../common/melee_pose.rs"]
mod melee_pose;

type Point = [f32; 3];

fn named(out: &Outcome, name: i32) -> impl Iterator<Item = NpcSpawn> + '_ {
    spawns(out).filter(move |a| a.name_string_id == name)
}

fn douses(run: &FarmRun) -> u32 {
    shipped().records[&run.id].objectives[0]["quantity"].as_u64().unwrap() as u32
}

fn movement(out: &Outcome, guid: u64) -> Option<Point> {
    out.replies.iter().filter_map(|p| melee_pose::pose(p))
        .find(|(id, ..)| *id == guid).map(|(_, pos, _)| pos)
}

// Let the patrol actually move between clicks; a single long tick is capped.
fn patrol(run: &mut FarmRun, guid: u64, ticks: usize) -> Point {
    for _ in 1..ticks {
        run.tick(300);
    }
    movement(&run.tick(300), guid).expect("walker position")
}

#[test]
fn reginald_detours_around_a_shed_blocking_the_gate_lane() {
    let mut r = FarmRun::from_save(3_960_103, &[], |housing| {
        let lot = housing.lots.iter_mut().find(|l| l.property_id == 33).unwrap();
        let mut saved = serde_json::to_value(&lot.farm).unwrap();
        let objects = saved["objects"].as_object_mut().unwrap();
        objects.retain(|_, o| o["kind"] != "Weed");
        let shed = objects.values_mut().find(|o| o["kind"] == "Shed").unwrap();
        shed["x"] = 1400.into();
        shed["z"] = 755.into();
        lot.farm = serde_json::from_value(saved).unwrap();
    });
    let mut last = r.client.at.position;
    let mut passed = false;
    for _ in 0..35 {
        let tick = r.tick(300);
        let Some(pos) = movement(&tick, REGINALD) else { continue };
        assert!((last[0] - pos[0]).hypot(last[2] - pos[2]) <= 0.751);
        assert!((pos[0] - 1400.).abs() >= 2.5 || (pos[2] - 755.).abs() >= 2.5,
                "movement packet entered shed: {pos:?}");
        last = pos;
        if pos[0] <= 1396. { passed = true; break; }
    }
    assert!(passed, "Reginald stuck at {last:?}");
    r.pose(last);
    r.click(REGINALD);
    assert_eq!(r.progress(), [1, 0]);
}
#[test]
fn shambler_madness_chases_reginald_then_returns_him_for_turn_in() {
    madness(&mut FarmRun::begin(3_960_103, &[]));
}

pub(super) fn madness(run: &mut FarmRun) {
    let home = run.client.at.position;
    let (_, reginald) = shipped().giver(CHARACTER, REGINALD).unwrap();
    let mut pos = patrol(run, reginald, 10);
    assert!(said(&run.click(reginald), "Move closer"));
    assert_eq!(run.progress(), [0, 0]);
    let needed = douses(run);
    for n in 1..=needed {
        run.pose(pos);
        let hit = run.click(reginald);
        assert!(hit.replies.contains(&osfr_tools::farming::action_animation(CHARACTER, 3_900_004)));
        // 35/16: the water effect must land at the moving actor, not his home.
        assert!(hit.replies.iter().any(|p| p.starts_with(&[35, 0, 16, 0])
            && le::u64(p, 4) == Some(reginald) && le::i32(p, 20) == Some(16298)
            && pos.iter().enumerate().all(|(i, &x)| le::f32(p, 32 + 4 * i) == Some(x))));
        assert_eq!(run.progress(), [n, 0]);
        if n == needed {
            assert_eq!(movement(&hit, reginald), Some(home));
            assert!(objective_complete(&hit, run.id, 1));
        } else {
            run.click(reginald);
            assert_eq!(run.progress(), [n, 0], "one click during cooldown");
            pos = patrol(run, reginald, 5);
        }
    }
    run.finish();
}

#[test]
fn cold_shower_douses_each_raging_shambler_once() {
    cold_shower(&mut FarmRun::begin(3_960_107, &[]));
}

pub(super) fn cold_shower(run: &mut FarmRun) {
    let targets: Vec<_> = named(&run.accepted, 435833).map(|a| a.actor_id).collect();
    assert_eq!(targets.len(), douses(run) as usize, "a distinct target for each douse");
    let mut last = None;
    for (i, guid) in targets.into_iter().enumerate() {
        let pos = patrol(run, guid, 5);
        if let Some(dead) = last {
            run.click(dead);
            assert_eq!(run.progress(), [i as u32, 0], "removed actor after cooldown");
        }
        run.pose(pos);
        let hit = run.click(guid);
        // 35/3 graceful removal: actor at 6, water composite at 23.
        assert!(hit.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0, 1, 0])
            && le::u64(p, 6) == Some(guid) && le::i32(p, 23) == Some(16298)));
        assert_eq!(run.progress(), [i as u32 + 1, 0]);
        last = Some(guid);
    }
    run.finish();
}

fn start(run: &mut FarmRun, barrel: u64) -> (i32, u32, Outcome) {
    let offer = run.click(barrel);
    assert!(offer.replies.iter().any(|p| p == &[47, 0, 14, 0]), "pause barrel directions");
    let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).expect("barrel card");
    let instance = le::i32(card, 3).unwrap();
    assert_eq!(le::i32(card, 11), Some(801));
    let prize = le::u32(card, 41).unwrap();
    assert!(prize > 0);
    assert_eq!(run.progress(), [1, 1, 0, 0]);
    let go = run.send(lifecycle(5, instance));
    assert!(go.replies.iter().any(|p| p.starts_with(&[39, 0, 17]) && p[3..15] == card[3..15]));
    assert!(go.replies.iter().any(|p| p.starts_with(&[36, 0, 5, 0])
        && le::i32(p, 12) == Some(3) && le::i32(p, 16) == Some(435839)), "Floren on key 1");
    (instance, prize, go)
}

fn result(out: &Outcome, instance: i32, won: bool, score: u32) {
    let end = out.replies.iter().find(|p| p.starts_with(&[39, 0, 18])).expect("verdict");
    assert_eq!(le::i32(end, 3), Some(instance));
    assert_eq!(end[15], u8::from(won));
    assert_eq!(le::u32(end, 24), Some(score));
    assert!(out.replies.iter().any(|p| p.starts_with(&[39, 0, 19]) && p[3..15] == end[3..15]));
    assert!(out.replies.contains(&encode_remove_temporary_appearance(CHARACTER)));
    assert!(out.replies.iter().any(|p| p.starts_with(&[36, 0, 5, 0])
        && le::i32(p, 16) != Some(435839)), "restore job toolbar");
}

// Approach the nearest remaining spawn from the gas, turn just inside lure
// range and run back at up to 5 m/s. Nearby walkers may join the same chase.
fn lure(run: &mut FarmRun, gas: Point, go: &Outcome, name: i32) -> (u32, Outcome) {
    let mut live: BTreeMap<u64, Point> = named(go, name)
        .map(|a| (a.actor_id, a.position[..3].try_into().unwrap())).collect();
    let goal = go.replies.iter().find(|p| p.starts_with(&[45, 0, 1])).expect("primary goal");
    let total = le::u32(goal, 7).unwrap();
    assert_eq!(live.len(), total as usize);
    let distance = |p: Point| (p[0] - gas[0]).hypot(p[2] - gas[2]);
    while let Some((&id, &target)) = live.iter().min_by(|a, b| {
        distance(*a.1).total_cmp(&distance(*b.1))
    }) {
        let before = live.len();
        let length = distance(target);
        let steps = ((length - 5.5) / 1.5).ceil() as usize;
        // Hold at the barrel until the stragglers arrive, not for a wall-clock delay.
        for step in (1..=steps).chain((0..steps).rev()).chain([0; 6]) {
            let fraction = (1. - 5.5 / length) * step as f32 / steps as f32;
            run.pose(std::array::from_fn(|i| gas[i] + (target[i] - gas[i]) * fraction));
            let tick = run.tick(200); // pose already advanced 100 ms
            if step == steps {
                assert!(movement(&tick, id).is_some(), "no pursuit from {target:?}");
            }
            assert!(!tick.replies.contains(&animation(CHARACTER, 1402, false)), "caught");
            let prior = live.len();
            for p in &tick.replies {
                if p.starts_with(&[35, 0, 3, 0, 1, 0]) && live.remove(&le::u64(p, 6).unwrap()).is_some() {
                    assert_eq!(le::i32(p, 23), Some(5386), "cure effect");
                }
            }
            if prior != live.len() {
                let cured = total - live.len() as u32;
                assert!(tick.replies.iter().any(|p| p.starts_with(&[47, 0, 2])
                    && p[3..7] == goal[3..7] && le::u32(p, 7) == Some(cured)));
                if live.is_empty() {
                    assert!(tick.replies.iter().any(|p| p.starts_with(&[45, 0, 3]) && p[3..7] == goal[3..7]));
                    return (cured, tick);
                }
            }
            if step == 0 && !live.keys().any(|&actor| movement(&tick, actor).is_some()) {
                break;
            }
        }
        assert!(live.len() < before, "no cure on trip to {target:?}");
    }
    panic!("no primary wave")
}

#[test]
fn do_florens_count_as_vegetables_requires_a_live_lure_and_barrel_win() {
    florens(&mut FarmRun::begin(3_960_109, &[]));
}

fn find_barrel(run: &mut FarmRun) -> NpcSpawn {
    run.track();
    run.loaded = run.visit(REGINALD);
    let farmer = spawns(&run.loaded).find(|s| s.actor_id == REGINALD).unwrap();
    run.check_pin(&run.loaded, 1, &farmer);
    let (_, reginald) = shipped().giver(CHARACTER, REGINALD).unwrap();
    let menu = run.click(reginald);
    let talk = run.send(npc_select(reginald, menu_option(&menu, TALK_LABEL)));
    let (line, rows) = dialogue_line(&talk.replies);
    assert_eq!(line, 435897);
    run.send(dialogue_choice(rows[0][0] as i32));
    assert_eq!(run.progress(), [1, 0, 0, 0]);
    let barrel = named(&talk, 435838).next().expect("gas barrel");
    let gas: Point = barrel.position[..3].try_into().unwrap();
    assert_eq!(barrel.composite_effect_id, 15919);
    run.check_pin(&talk, 2, &barrel);
    run.pose(gas);
    barrel
}

#[test]
fn last_wave_settles_and_returns_to_reginald_without_a_barrel_click() {
    let mut r = FarmRun::begin(3_960_109, &[]);
    let barrel = find_barrel(&mut r);
    let gas = r.client.at.position;
    let before = coins(&r.client.game);
    let (instance, prize, go) = start(&mut r, barrel.actor_id);
    let key = encode_client_request_start_ability(1, 0, Target::Guid(CHARACTER));
    assert!(r.send(key).replies.contains(&encode_temporary_appearance(134, CHARACTER)));
    let (first, second_wave) = lure(&mut r, gas, &go, 435852);
    let (second, third_wave) = lure(&mut r, gas, &second_wave, 435853);
    assert_eq!(coins(&r.client.game), before);
    assert_eq!(r.progress(), [1, 1, 0, 0]);
    let (third, won) = lure(&mut r, gas, &third_wave, 435854);
    result(&won, instance, true, first + second + third);
    assert!(objective_complete(&won, r.id, 3));
    assert!(npc_quest_chain::removed(&won, barrel.actor_id));
    let farmer = spawns(&r.loaded).find(|s| s.actor_id == REGINALD).unwrap();
    r.check_pin(&won, 4, &farmer);
    let idle = r.tick(300);
    assert!(!idle.replies.iter().any(|p| matches!(p.as_slice(), [47, 0, 14, ..] | [39, 0, 18, ..])));
    assert_eq!(coins(&r.client.game), before + prize);
    r.finish();

    // Fanbyte 7bfee1: the minigame remains playable after the errand.
    let xp = profile_xp(&r.client.game, ADVENTURER);
    let again = r.visit(REGINALD);
    let replay = named(&again, 435838).next().unwrap();
    assert_ne!(replay.actor_id, barrel.actor_id);
    r.pose(replay.position[..3].try_into().unwrap());
    let before = coins(&r.client.game);
    let card = r.click(replay.actor_id);
    let card = card.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
    let second = le::i32(card, 3).unwrap();
    assert_ne!(second, instance);
    let go = r.send(lifecycle(5, second));
    r.send(encode_client_request_start_ability(1, 0, Target::Guid(CHARACTER)));
    let (score, _) = lure(&mut r, gas, &go, 435852);
    let paid = r.click(replay.actor_id);
    result(&paid, second, true, score);
    assert_eq!(coins(&r.client.game), before + le::u32(card, 41).unwrap());
    assert_eq!(profile_xp(&r.client.game, ADVENTURER), xp);
    assert_eq!(quest_status(&r.client.game, r.id), QuestStatus::Completed);
    assert!(!objective_complete(&paid, r.id, 3));
    assert!(!npc_quest_chain::removed(&paid, replay.actor_id));
}

#[test]
fn only_a_live_floren_offer_sells_a_scroll_and_go_keeps_the_boosted_run() {
    use osfr_tools::station_cash::ORDER_SUCCESS;
    let mut r = FarmRun::begin(3_960_109, &[]);
    market::load_wallet(&mut r, 100);
    let barrel = find_barrel(&mut r);
    let gas = r.client.at.position;
    let open = |r: &mut FarmRun| {
        let mut out = r.click(barrel.actor_id);
        r.client.game.dress_offers(&mut out.replies, 0, <[u8]>::to_vec, false);
        let panel = out.replies.iter().find(|p| p.starts_with(&[39, 0, 44])).unwrap();
        assert_eq!(le::i32(panel, 11), Some(801));
        assert!(panel[23..].chunks_exact(4).any(|id| id == 81_u32.to_le_bytes()));
        le::i32(panel, 3).unwrap()
    };
    let buy = |r: &mut FarmRun, id| {
        let order = gateway_packets::marketplace_order(id, 81, 1, "0");
        gateway_packets::order_result(&r.send(order).replies)
    };
    let expired = open(&mut r);
    r.tick(3_600_000);
    assert_ne!(buy(&mut r, 1), ORDER_SUCCESS, "expired Power Hour");
    let denied = r.send(lifecycle(5, expired));
    assert!(said(&denied, "coin bonus changed"));
    let old = open(&mut r);
    r.pose([gas[0] + 30., gas[1], gas[2]]);
    assert_ne!(buy(&mut r, 2), ORDER_SUCCESS, "out of reach");
    r.pose(gas);
    r.send(lifecycle(6, old));
    assert_ne!(buy(&mut r, 3), ORDER_SUCCESS, "cancelled");
    let active = open(&mut r);
    r.send(lifecycle(5, old));
    r.send(lifecycle(6, old));
    assert_eq!(r.client.game.state().sc_wallet.unwrap().balance, 100);
    assert_eq!(buy(&mut r, 4), ORDER_SUCCESS);
    assert_eq!(r.client.game.consumable_effects().boost().coins, 50);
    let before = coins(&r.client.game);
    let go = r.send(lifecycle(5, active));
    let mut frames = go.replies.iter().filter(|p| p.starts_with(&[39, 0]));
    let update = frames.next().unwrap();
    assert!(update.starts_with(&[39, 0, 68]));
    assert_eq!((le::i32(update, 3), le::u32(update, 41)), (Some(active), Some(35)));
    assert!(frames.next().unwrap().starts_with(&[39, 0, 17]));
    assert_ne!(buy(&mut r, 5), ORDER_SUCCESS, "already running");
    r.send(encode_client_request_start_ability(1, 0, Target::Guid(CHARACTER)));
    let (score, _) = lure(&mut r, gas, &go, 435852);
    let won = r.click(barrel.actor_id);
    result(&won, active, true, score);
    assert_eq!(coins(&r.client.game), before + 35);
    assert_eq!(r.client.game.state().sc_wallet.unwrap().balance, 50);
    assert_eq!(r.held(81), 0);
    assert_eq!(r.progress(), [1, 1, 1, 0]);
}

#[test]
fn cancelling_the_card_restores_the_live_barrel_until_planning_or_abandon() {
    use npc_quest_chain::{quest_abandon, removed};
    let mut r = FarmRun::begin(3_960_109, &[]);
    let barrel = find_barrel(&mut r);
    let offer = r.click(barrel.actor_id);
    assert!(offer.replies.iter().any(|p| p.starts_with(&[39, 0, 16])));
    let closed = r.send(vec![26, 0, 42, 0]);
    r.check_pin(&closed, 3, &barrel);

    let house = r.client.game.visiting_house().unwrap();
    let reload = r.send(gateway_packets::enter_house(house));
    assert!(removed(&reload, barrel.actor_id));
    r.client.at.position = reload.scene_zoning.unwrap().position[..3].try_into().unwrap();
    r.client.now += 1_000;
    let load = r.client.game.initialize_world(&r.client.at, r.client.now).unwrap();
    let fresh = r.client.game.update_npc_visibility(&r.client.at).unwrap();
    assert_eq!(fresh.iter().filter_map(|p| parse_add_npc(p).ok())
        .filter(|a| a.actor_id == REGINALD).count(), 1);
    let barrel = named(&load, 435838).next().unwrap();
    r.check_pin(&load, 3, &barrel);
    assert_eq!(r.progress(), [1, 1, 0, 0]);
    let planning = r.send(vec![127, 0, 6, 0, 1]);
    assert!(removed(&planning, barrel.actor_id));
    assert!(planning.replies.iter().any(|p| p == &[47, 0, 14, 0]));
    let back = r.send(vec![127, 0, 6, 0, 0]);
    let next = named(&back, 435838).next().unwrap();
    assert_ne!(next.actor_id, barrel.actor_id);
    r.check_pin(&back, 3, &next);
    let exit = r.send(quest_abandon(r.id));
    assert!(removed(&exit, next.actor_id));
    assert!(exit.replies.iter().any(|p| p == &[47, 0, 14, 0]));
    assert!(!r.click(next.actor_id).replies.iter().any(|p| p.starts_with(&[39, 0, 16])));
}

pub(super) fn florens(run: &mut FarmRun) {
    let actor = find_barrel(run);
    let gas = run.client.at.position;
    let barrel = actor.actor_id;
    let before = coins(&run.client.game);
    let key = |slot| encode_client_request_start_ability(1, slot, Target::Guid(CHARACTER));
    let disguise = encode_temporary_appearance(134, CHARACTER);
    use osfr_tools::game_rules::{GameRuleSet, MembershipState};
    run.client.game.set_game_rules(GameRuleSet::new(MembershipState::new(false, None), Default::default()));
    let (first, base, _) = start(run, barrel);
    assert!(!run.send(key(1)).replies.contains(&disguise));
    assert!(run.send(key(0)).replies.contains(&disguise));
    let quit = run.send(lifecycle(6, first));
    result(&quit, first, false, 0);
    run.check_pin(&quit, 3, &actor);
    run.send(lifecycle(7, first));
    assert_eq!(coins(&run.client.game), before);
    assert_eq!(run.progress(), [1, 1, 0, 0], "quit cannot cure");

    run.client.game.set_game_rules(GameRuleSet::default());
    let (instance, prize, go) = start(run, barrel);
    let cart = run.fixture(3796);
    let blocked = run.click(cart.actor_id);
    assert!(said(&blocked, "exit the minigame first"));
    assert!(!blocked.replies.iter().any(|p| matches!(p.as_slice(), [47, 0, 5 | 7, ..] | [26, 0, 25, 0, ..])));
    assert_eq!(prize, base * 2);
    assert_ne!(instance, first);
    assert!(!run.click(barrel).replies.iter().any(|p| p.starts_with(&[39, 0, 18])));
    let walker = named(&go, 435852).next().unwrap();
    run.pose(walker.position[..3].try_into().unwrap());
    assert!(movement(&run.tick(300), walker.actor_id).is_none());
    assert!(run.send(key(0)).replies.contains(&disguise));
    let caught = run.tick(300);
    assert!(caught.replies.contains(&animation(walker.actor_id, 1001, false)));
    assert!(caught.replies.contains(&animation(CHARACTER, 1402, false)));
    assert!(caught.replies.contains(&encode_remove_temporary_appearance(CHARACTER)));
    assert!(!run.send(key(0)).replies.contains(&disguise), "still knocked down");
    run.pose(gas);
    run.tick(2_000);
    assert!(run.send(key(0)).replies.contains(&disguise));
    let (score, second_wave) = lure(run, gas, &go, 435852);
    assert!(named(&second_wave, 435853).next().is_some(), "second wave offered");
    assert_eq!(run.progress(), [1, 1, 0, 0], "primary goal is not a verdict");
    assert_eq!(coins(&run.client.game), before);
    let won = run.click(barrel);
    result(&won, instance, true, score);
    assert!(npc_quest_chain::removed(&won, barrel));
    let farmer = spawns(&run.loaded).find(|s| s.actor_id == REGINALD).unwrap();
    run.check_pin(&won, 4, &farmer);
    let receipt = won.replies.iter().find(|p| p.starts_with(&[50, 0, 1, 1])).unwrap();
    assert_eq!(le::u32(receipt, 4), Some(prize));
    assert!(objective_complete(&won, run.id, 3));
    assert_eq!(run.progress(), [1, 1, 1, 0]);
    assert_eq!(coins(&run.client.game), before + prize);
    for replay in [lifecycle(7, instance), lifecycle(5, instance), npc_interact(barrel)] {
        let out = run.send(replay);
        assert!(!out.replies.iter().any(|p| p.starts_with(&[39, 0, 18])));
        assert_eq!(coins(&run.client.game), before + prize);
        assert_eq!(run.progress(), [1, 1, 1, 0]);
    }
    run.finish();
}
