use super::*;
use crate::encounter::{KillFact, Rank, SharedFieldAction, SharedFieldState};
use crate::item_bar::use_wire::{ImmediateActivation, encode_immediate_activation};
use crate::opening_abilities::{SPRAY, TRAINING_SLOT};
use crate::quest_engine::{QuestEvent, QuestProgress, QuestStatus};
use crate::quest_journal::Pin;

const LARKSPUR: u64 = 9_500_000_532;
const STRANGER: u64 = 100_000_060_037;
const CARAVAN: u32 = 3_000_066;
const SPRAY_AND_PLAY: u32 = 3_000_067;
const BOMB: i32 = 911_314;

fn player(guid: u64, position: [f32; 3]) -> CharacterState {
    CharacterState { guid, zone_id: 0, position, rotation: [1., 0., 0.] }
}

// Only completed history before the chosen stop is seeded. Subsequent offers,
// interactions, answers and claims go through gameplay.
fn bind_history(game: &mut Gameplay, guid: u64, next: u32) {
    let mut history: crate::quest_engine::QuestState = serde_json::from_value(serde_json::json!({
        "version": 1, "character_id": guid, "auto_switch_selected": false,
        "quests": {
            "3000064": {"status": "completed", "counts": [1]},
            "3000065": {"status": "completed", "counts": [9, 1]}
        }
    })).unwrap();
    for (id, counts) in [
        (CARAVAN, vec![1, 1, 3, 1]), (SPRAY_AND_PLAY, vec![5, 5, 1]),
        (3_000_068, vec![4, 1, 1]), (3_000_069, vec![1, 1, 1]),
        (3_000_070, vec![1]), (3_000_071, vec![1, 1, 1]), (3_000_072, vec![8, 1]),
        (3_000_073, vec![4, 1]), (3_000_074, vec![1, 1]), (3_000_075, vec![1, 1]),
        (3_000_076, vec![1, 1, 1, 1]), (3_000_077, vec![11, 1]),
        (3_000_078, vec![5, 1]), (3_000_079, vec![1, 1]),
        (3_000_080, vec![4, 1, 1]), (3_000_081, vec![1]), (3_000_082, vec![1, 1]),
        (3_000_083, vec![6, 1]), (3_000_084, vec![1, 1, 1, 1]),
        (3_000_085, vec![1, 3, 1]),
        (3_000_086, vec![1, 1, 1]),
        (3_000_087, vec![1]), (3_000_088, vec![1, 1, 1, 1, 1]),
        (3_000_089, vec![10, 1]),
        (3_000_090, vec![1, 1, 3, 3, 1, 1]),
        (3_000_091, vec![2, 1, 4, 1]), (3_000_092, vec![1, 1]),
    ] {
        if id == next { break; }
        history.quests.insert(id, QuestProgress { status: QuestStatus::Completed, counts });
    }
    game.saved_npc_quests = Some(history);
    game.bind_npc_quest_catalogue(&crate::content::bundled_content(), guid).unwrap();
}

fn counts(game: &Gameplay, id: u32) -> &[u32] {
    &game.npc_quests.as_ref().unwrap().progress(id).unwrap().counts
}

fn click(game: &mut Gameplay, who: &CharacterState, target: u64, now: u64) -> Outcome {
    let request = SharedFieldAction::Interact { target, flag: 0 }.request();
    game.handle_in_world(&request, who, now).unwrap()
}

fn talk(game: &mut Gameplay, who: &mut CharacterState, target: u64, now: u64) -> Outcome {
    who.position = game.npc_table().unwrap().actor_position(target).unwrap();
    let menu = click(game, who, target, now);
    let options = menu.replies.iter().find(|p| p.starts_with(&[26, 0, 9, 0])).unwrap();
    let row = options[17..].chunks_exact(28).find(|row| le::u32(row, 8) == Some(3300)).unwrap();
    let request = SharedFieldAction::Select { target, choice: le::i32(row, 0).unwrap() }.request();
    game.handle_in_world(&request, who, now + 1).unwrap()
}

fn accept(game: &mut Gameplay, who: &mut CharacterState, giver: u64, quest: u32) -> Outcome {
    let offer = talk(game, who, giver, 100);
    assert!(offer.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0]) && le::u32(p, 6) == Some(quest)));
    let mut yes = vec![49, 0, 2, 0, 0, 0];
    yes.extend(quest.to_le_bytes());
    yes.push(1);
    game.handle_in_world(&yes, who, 102).unwrap()
}

fn view(game: &Gameplay, who: &CharacterState) -> BTreeSet<u64> {
    game.shared_npc_view(who, &[], &BTreeSet::new()).unwrap().0
}

fn confront(game: &mut Gameplay, who: &mut CharacterState) -> Outcome {
    let warning = talk(game, who, STRANGER, 300);
    assert!(warning.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])
        && le::u32(p, 4) == Some(5_101_114) && le::u64(p, 12) == Some(STRANGER)));
    assert_eq!(counts(game, CARAVAN), [1, 0, 0, 0], "opening the warning is not a reply");
    game.handle_in_world(&[26, 0, 6, 0, 1, 0, 0, 0], who, 302).unwrap()
}

fn site_pin(out: &Outcome, sites: &BTreeMap<u64, [f32; 3]>, quest_id: u32, objective_id: u32) -> u64 {
    let packet = out.replies.iter().find(|p| p.starts_with(&[47, 0, 14, 1])).expect("pickup pin");
    let guid = le::u64(packet, 16).unwrap();
    let pin = Pin { quest_id, objective_id, guid, zone_id: 0, position: sites[&guid] };
    assert_eq!(*packet, Pin::encode(Some(&pin)));
    guid
}

#[test]
fn named_hunts_keep_their_region_when_the_first_target_is_done() {
    const GLUGMORT: u64 = 9_000_000_334;
    let content = crate::content::bundled_content();
    let base = Gameplay::load_session(&content, None).unwrap();
    for (id, giver, name_id, position, kind, count) in [
        (SPRAY_AND_PLAY, LARKSPUR, 442487, [-1479., -33.2, 255.], 944711, 5),
        (3_000_068, LARKSPUR, 442488, [-1440., -36.7, 91.], 944713, 4),
        (3_000_072, GLUGMORT, 442489, [-1742., -33., -709.], 944715, 8),
        (3_000_080, 9_500_000_312, 442492, [-1159.915, -22.925, -728.861], 944723, 4),
    ] {
        let mut who = player(113, [0.; 3]);
        let mut game = base.clone();
        bind_history(&mut game, who.guid, id);
        accept(&mut game, &mut who, giver, id);
        let mut select = vec![47, 0, 12];
        select.extend(id.to_le_bytes());
        let pin = |objective_id| Pin { quest_id: id, objective_id, guid: 0, zone_id: 0, position }.encode_named(name_id);
        let first = game.handle_in_world(&select, &who, 103).unwrap();
        assert!(first.replies.contains(&pin(1)), "quest {id} start");
        let mut out = Outcome::default();
        if id == SPRAY_AND_PLAY {
            for _ in 0..count {
                game.npc_quest_event(QuestEvent::UseAbility {
                    ability_id: SPRAY, target_actor_kind_id: Some(kind),
                }, &mut out).unwrap();
            }
        } else {
            game.npc_quest_event(QuestEvent::KillActorKind { actor_kind_id: kind, count }, &mut out).unwrap();
        }
        let next = game.handle_in_world(&select, &who, 200).unwrap();
        out.replies.extend(next.replies);
        if id == 3_000_072 {
            assert!(out.replies.iter().any(|p| p.starts_with(&[47, 0, 14, 1]) && le::u64(p, 16) == Some(GLUGMORT)));
        } else {
            assert!(out.replies.contains(&pin(2)), "quest {id} after the first counter");
        }
    }
}

#[test]
fn citadel_sensei_first_survives_relogin_and_only_shaggy_pays_the_referral() {
    const JOJO: u64 = 9_500_000_312;
    const SHAGGY: u64 = 9_500_000_424;
    const CITADEL: u32 = 3_000_080;
    const LEAD: u32 = 3_000_081;
    let content = crate::content::bundled_content();
    let mut game = Gameplay::load_session(&content, None).unwrap();
    let mut who = player(115, [0.; 3]);
    bind_history(&mut game, who.guid, CITADEL);
    accept(&mut game, &mut who, JOJO, CITADEL);
    let kill = |actor_kind_id, count| QuestEvent::KillActorKind { actor_kind_id, count };
    game.npc_quest_event(kill(944724, 1), &mut Outcome::default()).unwrap();
    game.npc_quest_event(kill(944722, 2), &mut Outcome::default()).unwrap();
    let saved = serde_json::to_vec(&game.state()).unwrap();
    game = Gameplay::load_session(&content, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
    game.bind_npc_quest_catalogue(&content, who.guid).unwrap();
    game.initialize_world(&who, 200).unwrap();
    assert_eq!(counts(&game, CITADEL), [0, 1, 0]);
    game.npc_quest_event(kill(944723, 4), &mut Outcome::default()).unwrap();
    talk(&mut game, &mut who, JOJO, 40_000);
    let earned = |g: &Gameplay| g.progression_extras.achievement_state_ref().completed.contains("wiki:achievement:246:jojo-s-mojo-dojo");
    assert!(!earned(&game));
    let before = game.inventory_state().coins;
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(CITADEL.to_le_bytes());
    let offer = game.handle_in_world(&thanks, &who, 40_010).unwrap();
    assert!(earned(&game));
    assert_eq!(game.inventory_state().coins, before + 104);
    assert!(offer.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0]) && le::u32(p, 6) == Some(LEAD)));
    let mut yes = vec![49, 0, 2, 0, 0, 0];
    yes.extend(LEAD.to_le_bytes());
    yes.push(1);
    game.handle_in_world(&yes, &who, 40_020).unwrap();
    assert_eq!(counts(&game, LEAD), [0]);
    let end = talk(&mut game, &mut who, SHAGGY, 80_000);
    assert!(end.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0])
        && le::u64(p, 6) == Some(SHAGGY) && le::u32(p, 14) == Some(LEAD)));
    assert_eq!(game.inventory_state().coins, before + 104);
    thanks[6..].copy_from_slice(&LEAD.to_le_bytes());
    let next = game.handle_in_world(&thanks, &who, 80_010).unwrap();
    const MYSTERY: u32 = 3_000_082;
    assert!(next.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0]) && le::u32(p, 6) == Some(MYSTERY)));
    game.handle_in_world(&thanks, &who, 80_020).unwrap();
    let paid = before + 104 + 24;
    assert_eq!(game.inventory_state().coins, paid);
    yes[6..10].copy_from_slice(&MYSTERY.to_le_bytes());
    game.handle_in_world(&yes, &who, 80_030).unwrap();
    let mut select = vec![47, 0, 12];
    select.extend(MYSTERY.to_le_bytes());
    let tracked = game.handle_in_world(&select, &who, 80_040).unwrap();
    let clue = [-917.7, -37.3, -680.38];
    let pin = Pin { quest_id: MYSTERY, objective_id: 1, guid: 0, zone_id: 0, position: clue };
    assert!(tracked.replies.contains(&pin.encode_named(441918)));
    // The scarf is across the bridge. Neither it nor the burning caravan is this search.
    for at in [[-870.93, -38.53, -709.67], [-1581.3, -29.86, 121.7]] {
        who.position = at;
        game.on_location(&who, 90_000).unwrap();
    }
    assert_eq!(counts(&game, MYSTERY), [0, 0]);
    who.position = clue;
    let found = game.on_location(&who, 100_000).unwrap();
    assert!(found.replies.iter().any(|p| p.starts_with(&[47, 0, 14, 1]) && le::u64(p, 16) == Some(SHAGGY)));
    assert_eq!(counts(&game, MYSTERY), [1, 0]);
    let saved = serde_json::to_vec(&game.state()).unwrap();
    game = Gameplay::load_session(&content, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
    game.bind_npc_quest_catalogue(&content, who.guid).unwrap();
    game.initialize_world(&who, 100_100).unwrap();
    let report = talk(&mut game, &mut who, SHAGGY, 140_000);
    assert!(report.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 18) == Some(441732)));
    assert_eq!(game.inventory_state().coins, paid);
    thanks[6..].copy_from_slice(&MYSTERY.to_le_bytes());
    for t in [140_010, 140_020] {
        game.handle_in_world(&thanks, &who, t).unwrap();
        assert_eq!(game.inventory_state().coins, paid + 41);
    }
}

#[test]
fn greenwood_reports_take_priority_and_notes_are_separate_from_the_camp_paper() {
    const GLUGMORT: u64 = 9_000_000_334;
    const SCOUTS: u32 = 3_000_071;
    const NOTES: u32 = 3_000_073;
    let content = crate::content::bundled_content();
    let base = Gameplay::load_session(&content, None).unwrap();
    let mut who = player(105, [0.; 3]);
    let mut game = base.clone();
    bind_history(&mut game, who.guid, SCOUTS);
    accept(&mut game, &mut who, GLUGMORT, SCOUTS);
    for (i, actor, text) in [(0_u32, 100_000_060_039, 4_420_145), (1, 100_000_060_040, 4_420_147)] {
        let dialogue = talk(&mut game, &mut who, actor, 200 + u64::from(i) * 100);
        assert!(dialogue.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0]) && le::u32(p, 4) == Some(text)));
        assert_eq!(counts(&game, SCOUTS), [1, i, 0]);
        game.handle_in_world(&[26, 0, 6, 0, 1, 0, 0, 0], &who, 202 + u64::from(i) * 100).unwrap();
    }
    talk(&mut game, &mut who, GLUGMORT, 400);
    let mut receipt = vec![49, 0, 14, 0, 0, 0];
    receipt.extend(SCOUTS.to_le_bytes());
    let next = game.handle_in_world(&receipt, &who, 402).unwrap();
    assert!(next.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0]) && le::u32(p, 6) == Some(3_000_072)));

    let mut game = base.clone();
    let mut other = base;
    let mut scout = player(106, [0.; 3]);
    for (session, character) in [(&mut game, &mut who), (&mut other, &mut scout)] {
        bind_history(session, character.guid, NOTES);
        accept(session, character, GLUGMORT, NOTES);
    }
    let nodes = game.gathering_nodes.as_ref().unwrap();
    let sites: Vec<_> = nodes.actors().filter(|n| nodes.pickup_kind(n.guid) == Some("quest-scouting-note-q3000073"))
        .map(|n| (n.guid, n.position)).collect();
    assert_eq!(sites.len(), 4);
    // Reverse the filmed route. Travelling outside the camp's interest radius
    // must not retire the objective, nor may repeating a paper stand in for it.
    for (i, &(guid, position)) in sites.iter().rev().enumerate() {
        let t = 500 + i as u64 * 35_000;
        who.position = position;
        game.on_location(&who, t).unwrap();
        assert!(view(&game, &who).contains(&guid));
        click(&mut game, &who, guid, t + 1);
        click(&mut game, &who, guid, t + 2);
        assert_eq!(counts(&game, NOTES), [i as u32 + 1, 0]);
        assert!(game.take_group_credits().is_empty());
        if i == 0 {
            scout.position = position;
            other.on_location(&scout, t).unwrap();
            assert!(!view(&game, &who).contains(&guid));
            assert!(view(&other, &scout).contains(&guid));
            assert_eq!(counts(&other, NOTES), [0, 0]);
            click(&mut other, &scout, guid, t + 3);
            assert_eq!(counts(&other, NOTES), [1, 0]);
            assert!(other.take_group_credits().is_empty());
        }
    }
    assert_eq!(counts(&other, NOTES), [1, 0]);
    let report = talk(&mut game, &mut who, GLUGMORT, 200_000);
    assert!(report.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 14) == Some(NOTES)));
}
#[test]
fn caravan_stranger_and_cargo_are_personal_and_the_remaining_pin_survives_relogin() {
    let content = crate::content::bundled_content();
    let mut alice = Gameplay::load_session(&content, None).unwrap();
    let mut bob = alice.clone();
    let wreck = [-1581.3, -29.86475, 121.7];
    let mut a = player(101, wreck);
    let mut b = player(102, wreck);
    let nodes = alice.gathering_nodes.as_ref().unwrap();
    let sites: BTreeMap<_, _> = nodes.actors()
        .filter(|n| nodes.pickup_kind(n.guid) == Some("quest-caravan-cargo-q3000066"))
        .map(|n| (n.guid, n.position)).collect();
    assert_eq!(sites.len(), 3);
    let (&early, &at) = sites.first_key_value().unwrap();
    for (game, who) in [(&mut alice, &mut a), (&mut bob, &mut b)] {
        bind_history(game, who.guid, CARAVAN);
        let before = view(game, who);
        assert!(!before.contains(&STRANGER) && sites.keys().all(|id| !before.contains(id)));
        accept(game, who, LARKSPUR, CARAVAN);
        let mut select = vec![47, 0, 12];
        select.extend(CARAVAN.to_le_bytes());
        game.handle_in_world(&select, who, 103).unwrap();
        who.position = wreck;
        game.on_location(who, 200).unwrap();
        let seen = view(game, who);
        assert!(seen.contains(&STRANGER) && sites.keys().all(|id| !seen.contains(id)));
        who.position = at;
        click(game, who, early, 201);
        assert_eq!(counts(game, CARAVAN), [1, 0, 0, 0]);
    }

    let cargo_pin = |out: &Outcome| site_pin(out, &sites, CARAVAN, 3);
    let first = cargo_pin(&confront(&mut alice, &mut a));
    let seen = view(&alice, &a);
    assert!(!seen.contains(&STRANGER) && sites.keys().all(|id| seen.contains(id)));
    let waiting = view(&bob, &b);
    assert!(waiting.contains(&STRANGER) && !waiting.contains(&first));
    a.position = sites[&first];
    let second = cargo_pin(&click(&mut alice, &a, first, 400));
    assert_ne!(first, second);
    assert!(!view(&alice, &a).contains(&first));
    // A pool respawn must not turn a spent site into another objective credit.
    alice.tick(&a, 60_400).unwrap();
    click(&mut alice, &a, first, 60_401);
    assert_eq!(counts(&alice, CARAVAN), [1, 1, 1, 0]);

    confront(&mut bob, &mut b);
    b.position = sites[&first];
    assert!(view(&bob, &b).contains(&first));
    click(&mut bob, &b, first, 400);
    assert_eq!(counts(&bob, CARAVAN), [1, 1, 1, 0]);
    a.position = sites[&second];
    let last = cargo_pin(&click(&mut alice, &a, second, 60_402));
    assert!(last != first && last != second);
    let saved = serde_json::to_vec(&alice.state()).unwrap();
    let mut resumed = Gameplay::load_session(&content, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
    resumed.bind_npc_quest_catalogue(&content, a.guid).unwrap();
    let login = resumed.initialize_world(&a, 70_000).unwrap();
    assert_eq!(cargo_pin(&login), last);
    let seen = view(&resumed, &a);
    assert!(!seen.contains(&STRANGER) && !seen.contains(&first) && !seen.contains(&second));
    assert!(seen.contains(&last));
    click(&mut resumed, &a, second, 70_001);
    assert_eq!(counts(&resumed, CARAVAN), [1, 1, 2, 0]);
    a.position = sites[&last];
    click(&mut resumed, &a, last, 70_002);
    assert_eq!(counts(&resumed, CARAVAN), [1, 1, 3, 0]);
    let seen = view(&resumed, &a);
    assert!(sites.keys().all(|id| !seen.contains(id)));
    let other = view(&bob, &b);
    assert!(other.contains(&second) && other.contains(&last));
    assert_eq!(counts(&bob, CARAVAN), [1, 1, 1, 0]);
}

#[test]
fn wilds_trophies_require_the_quest_receipt_not_the_defeat_or_pending_card() {
    let content = crate::content::bundled_content();
    let base = Gameplay::load_session(&content, None).unwrap();
    for (id, giver, badge) in [
        (3_000_069, LARKSPUR, "wiki:achievement:244:bixie-in-your-bonnet"),
        (3_000_075, 9_000_000_334, "wiki:achievement:245:thugawhomped"),
    ] {
        let mut who = player(111, [0.; 3]);
        let mut game = base.clone();
        bind_history(&mut game, who.guid, id);
        accept(&mut game, &mut who, giver, id);
        let mut out = Outcome::default();
        if id == 3_000_069 {
            game.npc_quest_event(QuestEvent::FightGoal {
                fight_id: 13003, goal: "queen_rescued".into(), done: 1, of: 1,
            }, &mut out).unwrap();
            game.npc_quest_event(QuestEvent::CompleteDungeon { encounter_id: 13003 }, &mut out).unwrap();
        } else {
            game.npc_quest_event(QuestEvent::KillActorKind { actor_kind_id: 930043, count: 1 }, &mut out).unwrap();
        }
        talk(&mut game, &mut who, giver, 1_000);
        assert_eq!(game.state().npc_quests.unwrap().pending_turnin, Some(id));
        let earned = |game: &Gameplay| game.progression_extras.achievement_state_ref().completed.contains(badge);
        assert!(!earned(&game));
        let mut thanks = vec![49, 0, 14, 0, 0, 0];
        thanks.extend(id.to_le_bytes());
        game.handle_in_world(&thanks, &who, 1_010).unwrap();
        assert!(earned(&game), "{badge}");
        let balance = game.inventory_state().coins;
        game.handle_in_world(&thanks, &who, 1_020).unwrap();
        assert_eq!(game.inventory_state().coins, balance);
    }
}

#[test]
fn summer_camp_requires_each_counselors_reply_and_jojo_opens_his_own_followup() {
    const DELIVERY: u32 = 3_000_076;
    const JOJO: u64 = 9_500_000_312;
    let content = crate::content::bundled_content();
    let mut game = Gameplay::load_session(&content, None).unwrap();
    let mut who = player(109, [0.; 3]);
    bind_history(&mut game, who.guid, DELIVERY);
    accept(&mut game, &mut who, 9_000_000_334, DELIVERY);
    for (i, (actor, line)) in [(9_500_000_294, 4_420_159), (9_500_000_318, 4_420_161),
        (9_500_000_295, 4_420_163)].into_iter().enumerate()
    {
        let now = 1000 + i as u64 * 40_000;
        let response = talk(&mut game, &mut who, actor, now);
        assert!(response.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])
            && le::u32(p, 4) == Some(line) && le::u64(p, 12) == Some(actor)), "counselor {actor}");
        assert_eq!(counts(&game, DELIVERY)[i], 0, "opening a panel is not answering");
        game.handle_in_world(&[26, 0, 6, 0, 1, 0, 0, 0], &who, now + 2).unwrap();
        assert_eq!(counts(&game, DELIVERY)[i], 1);
    }
    let report = talk(&mut game, &mut who, JOJO, 130_000);
    assert!(report.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 14) == Some(DELIVERY)));
    let before = game.inventory_state().coins;
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(DELIVERY.to_le_bytes());
    let next = game.handle_in_world(&thanks, &who, 130_010).unwrap();
    assert_eq!(game.inventory_state().coins, before + 52);
    assert!(next.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0]) && le::u32(p, 6) == Some(3_000_077)));
}

#[test]
fn five_obstacle_piles_advance_the_pin_even_after_relogin_and_pay_only_after_thanks() {
    const DOJO: u32 = 3_000_078;
    const JOJO: u64 = 9_500_000_312;
    let content = crate::content::bundled_content();
    let mut game = Gameplay::load_session(&content, None).unwrap();
    let mut who = player(110, [0.; 3]);
    bind_history(&mut game, who.guid, DOJO);
    accept(&mut game, &mut who, JOJO, DOJO);
    let mut select = vec![47, 0, 12];
    select.extend(DOJO.to_le_bytes());
    let mut next = game.handle_in_world(&select, &who, 103).unwrap();
    let nodes = game.gathering_nodes.as_ref().unwrap();
    let mut sites: BTreeMap<_, _> = nodes.actors()
        .filter(|n| nodes.pickup_kind(n.guid) == Some("quest-obstacle-course-q3000078"))
        .map(|n| (n.guid, n.position)).collect();
    let wallet = game.inventory_state().coins;
    for i in 1..=5 {
        let t = i as u64 * 40_000;
        let guid = site_pin(&next, &sites, DOJO, 1);
        who.position = sites.remove(&guid).unwrap();
        game.on_location(&who, t).unwrap();
        assert_eq!(counts(&game, DOJO), [i - 1, 0]);
        assert!(view(&game, &who).contains(&guid));
        next = click(&mut game, &who, guid, t + 1);
        if i == 2 {
            let saved = serde_json::to_vec(&game.state()).unwrap();
            game = Gameplay::load_session(&content, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
            game.bind_npc_quest_catalogue(&content, who.guid).unwrap();
            next = game.initialize_world(&who, t + 20_000).unwrap();
        }
        assert!(!view(&game, &who).contains(&guid));
        click(&mut game, &who, guid, t + 20_001);
        assert_eq!(counts(&game, DOJO), [i, 0]);
        assert!(game.take_group_credits().is_empty());
    }
    talk(&mut game, &mut who, JOJO, 250_000);
    assert_eq!(game.inventory_state().coins, wallet);
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(DOJO.to_le_bytes());
    let offer = game.handle_in_world(&thanks, &who, 250_010).unwrap();
    assert_eq!(game.inventory_state().coins, wallet + 104);
    assert!(offer.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0]) && le::u32(p, 6) == Some(3_000_079)));
}
#[test]
fn mayor_requires_an_answer_and_three_personal_seals_on_the_cave_floor() {
    const CASE: u32 = 3_000_085;
    const MAYOR: u64 = 9_500_000_405;
    let content = crate::content::bundled_content();
    let mut game = Gameplay::load_session(&content, None).unwrap();
    let mut who = player(114, [0.; 3]);
    bind_history(&mut game, who.guid, CASE);
    accept(&mut game, &mut who, 9_500_000_424, CASE);
    let nodes = game.gathering_nodes.as_ref().unwrap();
    let mut sites: BTreeMap<_, _> = nodes.actors()
        .filter(|n| nodes.pickup_kind(n.guid) == Some("quest-mysterious-artifact-q3000085"))
        .map(|n| (n.guid, n.position)).collect();
    let (&first, &at) = sites.first_key_value().unwrap();
    who.position = at;
    game.on_location(&who, 200).unwrap();
    assert!(!view(&game, &who).contains(&first));
    click(&mut game, &who, first, 220);
    let reply = talk(&mut game, &mut who, MAYOR, 500);
    assert!(reply.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])
        && le::u32(p, 4) == Some(4_420_191) && le::u64(p, 12) == Some(MAYOR)));
    assert_eq!(counts(&game, CASE), [0, 0, 0]);
    game.handle_in_world(&[26, 0, 6, 0, 1, 0, 0, 0], &who, 550).unwrap();
    let mut select = vec![47, 0, 12];
    select.extend(CASE.to_le_bytes());
    let mut next = game.handle_in_world(&select, &who, 600).unwrap();
    let wallet = game.inventory_state().coins;
    for i in 1..=3 {
        let t = i as u64 * 50_000;
        let guid = site_pin(&next, &sites, CASE, 2);
        let floor = sites.remove(&guid).unwrap();
        who.position = [floor[0], floor[1] + 23., floor[2]];
        game.on_location(&who, t).unwrap();
        click(&mut game, &who, guid, t + 1);
        who.position = floor;
        game.on_location(&who, t + 1000).unwrap();
        assert_eq!(counts(&game, CASE), [1, i - 1, 0]);
        assert!(view(&game, &who).contains(&guid));
        next = click(&mut game, &who, guid, t + 1001);
        if i == 2 {
            let saved = serde_json::to_vec(&game.state()).unwrap();
            game = Gameplay::load_session(&content, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
            game.bind_npc_quest_catalogue(&content, who.guid).unwrap();
            next = game.initialize_world(&who, t + 40_000).unwrap();
        }
        assert!(!view(&game, &who).contains(&guid));
        click(&mut game, &who, guid, t + 40_001);
        assert_eq!(counts(&game, CASE), [1, i, 0]);
        assert!(game.take_group_credits().is_empty());
    }
    let end = talk(&mut game, &mut who, MAYOR, 200_000);
    assert!(end.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 14) == Some(CASE)));
    assert_eq!(game.inventory_state().coins, wallet);
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(CASE.to_le_bytes());
    game.handle_in_world(&thanks, &who, 200_010).unwrap();
    game.handle_in_world(&thanks, &who, 200_020).unwrap();
    assert_eq!(game.inventory_state().coins, wallet + 25);
}
#[test]
fn unmasking_the_villain_requires_the_middle_passage_and_the_world_boss() {
    const CASE: u32 = 3_000_086;
    const LORD: u64 = 9_500_000_508;
    let content = crate::content::bundled_content();
    let mut game = Gameplay::load_session(&content, None).unwrap();
    let mut who = player(117, [0.; 3]);
    bind_history(&mut game, who.guid, CASE);
    let visitor = game.clone();
    accept(&mut game, &mut who, 9_500_000_405, CASE);
    let kill = |kind, zone, fight| QuestEvent::Kill { fact: KillFact {
        kind, guid: LORD, rank: Rank::Normal, tags: Vec::new(), zone, area: None,
        fight, solo: false, job: 11, ability: None, item: None,
    }};
    let mut out = Outcome::default();
    game.npc_quest_event(kill(930014, 0, None), &mut out).unwrap();
    for at in [[-808., -72.8305, -708.], [-813.64, -24.4144, -712.54],
               [-803.67, -51.34, -678.6], [-840.8241, -49.89272, -696.3012]] {
        who.position = at;
        game.on_location(&who, 200).unwrap();
        assert_eq!(counts(&game, CASE), [0, 0, 0]);
    }
    who.position = [-813.64, -48.7649, -712.54];
    game.on_location(&who, 300).unwrap();
    game.npc_quest_event(kill(930014, 13016, Some(13016)), &mut out).unwrap();
    game.npc_quest_event(kill(944726, 0, None), &mut out).unwrap();
    assert_eq!(counts(&game, CASE), [1, 0, 0]);
    let saved = serde_json::to_vec(&game.state()).unwrap();
    game = Gameplay::load_session(&content, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
    game.bind_npc_quest_catalogue(&content, who.guid).unwrap();
    let mut engine = EncounterEngine::load(&content, None).unwrap();
    engine.load_field_enemies(&content.join("field_enemies.json")).unwrap();
    engine.set_player_job(11, 20);
    engine.on_zone_ready(11, 0).unwrap();
    let mut field = engine.take_shared_fields().unwrap();
    let home = field.position(LORD).unwrap();
    let mut near = who.clone();
    near.position = home;
    field.set_active_quests(&visitor.active_field_quests(), &BTreeSet::new());
    assert!(!field.interest_candidates(false).iter().any(|npc| npc.guid == LORD));
    field.set_active_quests(&game.active_field_quests(), &BTreeSet::new());
    let candidates = field.interest_candidates(false);
    let known = |g: &Gameplay| g.shared_npc_view(&near, &candidates, &BTreeSet::new()).unwrap().0;
    assert!(known(&game).contains(&LORD));
    assert!(!known(&visitor).contains(&LORD), "someone else's passage is not an unlock");
    let mut now = 10_000;
    let slain = loop {
        let blows = engine.shared_attack(&mut field, who.guid, LORD, home, 11, now).unwrap();
        if let Some(fact) = blows.kills.into_iter().next() { break fact; }
        now += 3_000;
        assert!(now < 310_000, "field boss must be defeatable");
    };
    game.npc_quest_event(QuestEvent::Kill { fact: slain }, &mut out).unwrap();
    assert_eq!(counts(&game, CASE), [1, 1, 0]);
    let wallet = game.inventory_state().coins;
    let end = talk(&mut game, &mut who, 9_500_000_424, now + 10);
    assert!(end.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 14) == Some(CASE)));
    assert_eq!(game.inventory_state().coins, wallet);
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(CASE.to_le_bytes());
    game.handle_in_world(&thanks, &who, now + 20).unwrap();
    game.handle_in_world(&thanks, &who, now + 30).unwrap();
    assert_eq!(game.inventory_state().coins, wallet + 80);
    assert!(game.active_field_quests().contains(&CASE));
    assert!(known(&game).contains(&LORD), "a repeat visit does not require tracking the story");
}

#[test]
fn sanctuary_report_hands_off_to_five_distinct_seaside_speakers() {
    const REPORT: u32 = 3_000_087;
    const TIDES: u32 = 3_000_088;
    let content = crate::content::bundled_content();
    let mut game = Gameplay::load_session(&content, None).unwrap();
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    game.inventory = Inventory::load(&release, None).unwrap();
    let mut who = player(118, [0.; 3]);
    bind_history(&mut game, who.guid, REPORT);
    accept(&mut game, &mut who, 9_500_000_424, REPORT);
    let wallet = game.inventory_state().coins;
    let pairs = |game: &Gameplay| game.inventory_state().items.iter()
        .filter(|i| (911317..=911322).contains(&i.definition_id)).map(|i| i.count).sum::<u32>();
    game.npc_quest_event(QuestEvent::TalkToNpc { npc_id: 9_500_000_657 }, &mut Outcome::default()).unwrap();
    assert_eq!(counts(&game, REPORT), [0], "not Shrouded Glade's Captain");
    let report = talk(&mut game, &mut who, 9_500_000_565, 200);
    assert!(report.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 14) == Some(REPORT)));
    assert_eq!((game.inventory_state().coins, pairs(&game)), (wallet, 0));
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(REPORT.to_le_bytes());
    let offered = game.handle_in_world(&thanks, &who, 220).unwrap();
    assert_eq!((game.inventory_state().coins, pairs(&game)), (wallet + 100, 1));
    assert!(offered.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0]) && le::u32(p, 6) == Some(TIDES)));
    let mut yes = vec![49, 0, 2, 0, 0, 0];
    yes.extend(TIDES.to_le_bytes());
    yes.push(1);
    game.handle_in_world(&yes, &who, 240).unwrap();
    game.handle_in_world(&thanks, &who, 260).unwrap();
    game.npc_quest_event(QuestEvent::TalkToNpc { npc_id: 9_500_000_623 }, &mut Outcome::default()).unwrap();
    let mut progress = [0; 5];
    for (i, (speaker, line)) in [(9_500_000_598, 5101019), (9_500_000_576, 5101031),
        (9_500_000_548, 5101033), (9_500_000_600, 5101035)].into_iter().enumerate() {
        let t = 1_000 + i as u64 * 10_000;
        let answer = talk(&mut game, &mut who, speaker, t);
        assert!(answer.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])
            && le::u32(p, 4) == Some(line) && le::u64(p, 12) == Some(speaker)), "speaker {speaker}");
        assert_eq!(counts(&game, TIDES), progress, "talk alone cannot answer for the player");
        let okay = [26, 0, 6, 0, 1, 0, 0, 0];
        game.handle_in_world(&okay, &who, t + 100).unwrap();
        game.handle_in_world(&okay, &who, t + 110).unwrap();
        progress[i] = 1;
        assert_eq!(counts(&game, TIDES), progress);
    }
    let end = talk(&mut game, &mut who, 9_500_000_623, 42_000);
    assert!(end.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 14) == Some(TIDES)
        && le::u32(p, 27) == Some(73)));
    assert_eq!(game.inventory_state().coins, wallet + 100);
    thanks[6..].copy_from_slice(&TIDES.to_le_bytes());
    game.handle_in_world(&thanks, &who, 42_100).unwrap();
    game.handle_in_world(&thanks, &who, 42_200).unwrap();
    assert_eq!((game.inventory_state().coins, pairs(&game)), (wallet + 173, 1));
}

#[test]
fn seaspray_title_reports_only_the_selected_contract_and_waits_for_thanks() {
    const INN: u64 = 9_500_000_623;
    const SHORE: u32 = 3_000_089;
    const TASTY: u32 = 3_957_935;
    let content = crate::content::bundled_content();
    let mut who = player(121, [0.; 3]);
    let mut game = Gameplay::load_session(&content, None).unwrap();
    who.position = game.npc_table().unwrap().actor_position(INN).unwrap();
    let row = |page: &Outcome, title| {
        page.replies.iter().find(|p| p.starts_with(&[26, 0, 9, 0])).unwrap()[17..]
            .chunks_exact(28).find(|r| le::u32(r, 8) == Some(title)).and_then(|r| le::i32(r, 0))
    };
    for kills in [9, 10] {
        game.npc_quests = None;
        game.saved_npc_quests = Some(serde_json::from_value(serde_json::json!({
            "version": 1, "character_id": who.guid, "auto_switch_selected": false,
            "quests": {
                "3000089": {"status": "active", "counts": [kills, 0]},
                "3957935": {"status": "active", "counts": [1, 1, 0]}
            }
        })).unwrap());
        game.bind_npc_quest_catalogue(&content, who.guid).unwrap();
        let page = click(&mut game, &who, INN, kills * 1000);
        assert!(row(&page, 101053).is_some());
        assert_eq!(row(&page, 5100917).is_some(), kills == 10);
    }
    let menu = click(&mut game, &who, INN, 11_000);
    let request = |id| SharedFieldAction::Select { target: INN, choice: row(&menu, id).unwrap() }.request();
    let wallet = game.inventory_state().coins;
    for now in [11_100, 11_200] {
        let report = game.handle_in_world(&request(5100917), &who, now).unwrap();
        assert_eq!(report.replies.iter().filter(|p| p.starts_with(&[49, 0, 13, 0])
            && le::u32(p, 14) == Some(SHORE) && le::u32(p, 27) == Some(122)).count(), 1);
        assert_eq!(counts(&game, SHORE), [10, 1]);
        assert_eq!(counts(&game, TASTY), [1, 1, 0]);
        assert_eq!(game.inventory_state().coins, wallet);
    }
    game.handle_in_world(&request(101053), &who, 11_250).unwrap();
    assert_eq!(counts(&game, TASTY), [1, 1, 0]);
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(SHORE.to_le_bytes());
    for now in [11_300, 11_400] {
        game.handle_in_world(&thanks, &who, now).unwrap();
        assert_eq!(game.inventory_state().coins, wallet + 122);
    }
}
#[test]
fn seaspray_counts_ten_personal_shore_fights_but_not_cray_caves_or_the_king() {
    const QUEST: u32 = 3_000_089;
    const SEASPRAY: u64 = 9_500_000_623;
    const TROPHY: &str = "wiki:achievement:188:boiled-cray-i";
    let content = crate::content::bundled_content();
    let mut game = Gameplay::load_session(&content, None).unwrap();
    let mut who = player(119, [0.; 3]);
    let mut engine = EncounterEngine::load(&content, None).unwrap();
    engine.load_behaviours(&content.join("behaviours.json")).unwrap();
    engine.load_field_enemies(&content.join("field_enemies.json")).unwrap();
    engine.load_field_camps(&content).unwrap();
    engine.load_field_battles(&content.join("field_battles.json")).unwrap();
    engine.set_player_job(11, 20);
    engine.on_zone_ready(11, 0).unwrap();
    // The source-only package lacks the opening-scene feature switch. Install
    // the same engine, exclusions and camp gates as Gameplay::load before binding.
    let excluded = engine.field_guids();
    let mut field = engine.take_shared_fields().unwrap();
    game.npc_visibility.as_mut().unwrap().exclude_actor_guids(excluded.iter().copied());
    game.encounter = Some(engine.clone());
    bind_history(&mut game, who.guid, QUEST);
    let visitor = game.clone();
    accept(&mut game, &mut who, SEASPRAY, QUEST);
    let mut now = 10_000;
    field.set_active_quests(&game.active_field_quests(), &BTreeSet::new());
    let mut trophies = 0;
    for (i, suffix) in [4199, 4204, 4198, 4202, 4205, 4381, 4382, 4378, 4379, 4380, 4197].into_iter().enumerate() {
        let old = 100_000_000_000 + suffix;
        let target = old | (1 << 48);
        who.position = field.position(target).unwrap();
        let candidates = field.interest_candidates(false);
        let seen = |g: &Gameplay| g.shared_npc_view(&who, &candidates, &BTreeSet::new()).unwrap().0;
        let (mine, theirs) = (seen(&game), seen(&visitor));
        assert!(mine.contains(&target) && !mine.contains(&old), "story {suffix}");
        assert!(!theirs.contains(&target) && theirs.contains(&old), "visitor {suffix}");
        if suffix == 4204 {
            let mut p = engine.field_participant(who.guid, who.position, true);
            p.known_npcs = Some(BTreeSet::from([target]));
            p.position[0] += 1.;
            let party = [p];
            engine.shared_motion(&mut field, &party, now, 100).unwrap();
            engine.shared_motion(&mut field, &party, now + 372, 100).unwrap();
            let actors = field.interest_candidates(false);
            let ids = |g: &Gameplay| g.shared_npc_view(&who, &actors, &BTreeSet::new()).unwrap().0;
            let (here, away) = (ids(&game), ids(&visitor));
            let added: Vec<_> = here.difference(&mine).copied().collect();
            assert_eq!(added.len(), 4);
            assert!(added.iter().all(|id| !away.contains(id)));
            now += 3_000;
            engine.shared_motion(&mut field, &[], now, 100).unwrap();
        }
        game.note_achievement_region(&who);
        let kill = (0..50).find_map(|_| {
            now += 3_000;
            let mut attack = engine.shared_attack(&mut field, who.guid, target, who.position, 11, now).unwrap();
            let fact = attack.kills.pop()?;
            let payout = attack.rewards.iter().map(|r| r.coins).sum::<u32>();
            if suffix == 4197 { assert!(matches!(payout, 9 | 12), "King: {payout}"); }
            else { assert!((1..=3).contains(&payout), "shore: {payout}"); }
            Some(fact)
        }).expect("a visible enemy can be defeated in the shared field");
        assert_eq!((kill.zone, kill.fight), (0, None));
        let mut result = Outcome::default();
        game.npc_quest_event(QuestEvent::Kill { fact: kill }, &mut result).unwrap();
        assert_eq!(counts(&game, QUEST), [(i as u32 + 1).min(10), 0]);
        let state = game.progression_extras.achievement_state_ref();
        if i < 5 {
            assert_eq!(state.counters.get(TROPHY).copied(), Some((i + 1) as _));
        }
        for packet in result.replies.iter().filter(|p| p.starts_with(&[150, 0, 3, 0, 0, 0])) {
            if game.achievement_bindings.rules().iter().any(|rule| {
                rule.key == TROPHY && rule.client_id == le::u32(packet, 6)
            }) { trophies += 1; }
        }
        if i == 4 {
            assert_eq!(trophies, 1);
            let saved = serde_json::to_vec(&game.state()).unwrap();
            game = Gameplay::load_session(&content, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
            game.npc_visibility.as_mut().unwrap().exclude_actor_guids(excluded.iter().copied());
            game.encounter = Some(engine.clone());
            game.bind_npc_quest_catalogue(&content, who.guid).unwrap();
            let mut copy = game.clone();
            for (kind, zone, fight) in [(930008, 14006, Some(14006)), (930038, 0, Some(14006)), (944729, 0, None)] {
                let fact = KillFact { kind, guid: old, rank: Rank::Normal, tags: Vec::new(), zone, area: None,
                    fight, solo: false, job: 11, ability: None, item: None };
                copy.npc_quest_event(QuestEvent::Kill { fact }, &mut Outcome::default()).unwrap();
            }
            assert_eq!(counts(&copy, QUEST), [5, 0]);
        }
    }
    assert_eq!(trophies, 1);
    let wallet = game.inventory_state().coins;
    let end = talk(&mut game, &mut who, SEASPRAY, now + 100);
    assert!(end.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 14) == Some(QUEST)
        && le::u32(p, 27) == Some(122)));
    assert_eq!(game.inventory_state().coins, wallet);
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(QUEST.to_le_bytes());
    game.handle_in_world(&thanks, &who, now + 200).unwrap();
    game.handle_in_world(&thanks, &who, now + 300).unwrap();
    assert_eq!(game.inventory_state().coins, wallet + 122);
    assert!(!game.active_field_quests().contains(&QUEST));
}
#[test]
fn dojo_story_keeps_the_memory_the_mask_and_the_present_cave_separate() {
    use crate::encounter::FightFact;
    const CRAB: u64 = 9_500_000_568;
    const KAI: u64 = 9_500_000_592;
    const KOODINI: u64 = 9_500_000_634;
    const CAVE: u64 = 100_003_100_048;
    const PAST: u32 = 3_000_093;
    const GHOSTS: u32 = 3_000_094;
    const STONE: u32 = 3_000_095;
    const ORCHID: u32 = 3_000_096;
    let content = crate::content::bundled_content();
    let mut game = Gameplay::load_session(&content, None).unwrap();
    let mut who = player(123, [0.; 3]);
    let mut engine = EncounterEngine::load(&content, None).unwrap();
    engine.load_behaviours(&content.join("behaviours.json")).unwrap();
    engine.load_field_enemies(&content.join("field_enemies.json")).unwrap();
    engine.load_field_camps(&content).unwrap();
    engine.load_field_battles(&content.join("field_battles.json")).unwrap();
    engine.set_player_job(11, 20);
    engine.on_zone_ready(11, 0).unwrap();
    let view = game.npc_visibility.as_mut().unwrap();
    view.exclude_actor_guids(engine.field_guids());
    view.add_battle_spawners(&engine);
    game.encounter = Some(engine);
    let mut field = game.take_shared_fields().unwrap();
    bind_history(&mut game, who.guid, PAST);
    let mut visitor = game.clone();
    let lecture = |g: &mut Gameplay, c: &mut CharacterState, text, t| {
        let out = talk(g, c, KOODINI, t);
        assert!(out.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0]) && le::u32(p, 4) == Some(text)));
        assert!(g.quest_battle_locked(13135));
        g.handle_in_world(&[26, 0, 6, 0, 1, 0, 0, 0], c, t + 20).unwrap();
    };
    let report = |g: &mut Gameplay, c: &mut CharacterState, id: u32, payout, t| {
        let before = g.inventory_state().coins;
        let card = talk(g, c, KAI, t);
        assert!(card.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 14) == Some(id)));
        assert_eq!(g.inventory_state().coins, before);
        let mut thanks = vec![49, 0, 14, 0, 0, 0];
        thanks.extend(id.to_le_bytes());
        let next = g.handle_in_world(&thanks, c, t + 40).unwrap();
        assert_eq!(g.inventory_state().coins, before + payout);
        assert!(next.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0]) && le::u32(p, 6) == Some(id + 1)));
        let mut yes = vec![49, 0, 2, 0, 0, 0];
        yes.extend((id + 1).to_le_bytes());
        yes.push(1);
        g.handle_in_world(&yes, c, t + 80).unwrap();
    };
    let fact = |g: &mut Gameplay, event| {
        g.credit_combat(vec![], vec![], None, vec![], vec![event], &mut Outcome::default()).unwrap();
    };
    accept(&mut game, &mut who, CRAB, PAST);
    assert!(game.quest_battle_locked(13136));
    fact(&mut game, FightFact::Won { fight: 13135 });
    assert_eq!(counts(&game, PAST), [0, 0, 0]);
    lecture(&mut game, &mut who, 5101566, 200);
    assert!(!game.quest_battle_locked(13135));
    assert!(visitor.quest_battle_locked(13135));
    // The source-only fixture has no opening dispatcher; pass the unclaimed click on to combat.
    let handoff = click(&mut game, &who, KOODINI, 300);
    assert!(handoff.shared_field.is_none());
    assert!(!handoff.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])));
    let request = SharedFieldAction::Interact { target: KOODINI, flag: 0 }.request();
    let card = game.encounter.as_mut().unwrap().handle(&request, who.guid, who.position, 11, 300).unwrap();
    assert!(card.replies.iter().any(|p| p.starts_with(&[41, 0, 114, 0]) && le::u32(p, 4) == Some(13135)));
    fact(&mut game, FightFact::Won { fight: 13136 });
    fact(&mut game, FightFact::Cleared { fight: 13135 });
    assert_eq!(counts(&game, PAST), [1, 0, 0]);
    fact(&mut game, FightFact::Won { fight: 13135 });
    assert!(game.quest_battle_locked(13135));
    report(&mut game, &mut who, PAST, 122, 500);
    let mut now = 1_000;
    let mut defeat = |g: &mut Gameplay, c: &mut CharacterState, field: &mut SharedFieldState, target| {
        c.position = field.position(target).unwrap();
        let kill = (0..70).find_map(|_| {
            now += 3000;
            g.encounter.as_mut().unwrap().shared_attack(field, c.guid, target, c.position, 11, now).unwrap().kills.pop()
        }).expect("story opponent must fight on the approach");
        g.npc_quest_event(QuestEvent::Kill { fact: kill }, &mut Outcome::default()).unwrap();
    };
    let mut players = game.active_field_quests();
    players.insert(STONE); // another visitor may already be on the next leg
    field.set_active_quests(&players, &BTreeSet::new());
    let home = 100_000_004_231_u64;
    let ghost = home | (1 << 48);
    let revealed = home | (1 << 49);
    let inspect = |g: &Gameplay, c: &CharacterState, field: &SharedFieldState, expected| {
        let visible = g.shared_npc_view(c, &field.interest_candidates(false), &BTreeSet::new()).unwrap().0;
        let found: Vec<_> = [home, ghost, revealed].into_iter().filter(|id| visible.contains(id)).collect();
        assert_eq!(found, [expected]);
    };
    who.position = field.position(ghost).unwrap();
    inspect(&visitor, &who, &field, home);
    inspect(&game, &who, &field, ghost);
    for (i, suffix) in [4228, 4229, 4230, 4232, 4233, 4234, 4235, 4236, 4241, 4242].into_iter().enumerate() {
        defeat(&mut game, &mut who, &mut field, (100_000_000_000 + suffix) | (1 << 48));
        assert_eq!(counts(&game, GHOSTS), [i as u32 + 1, 0]);
    }
    assert!(!game.active_field_quests().contains(&GHOSTS));
    report(&mut game, &mut who, GHOSTS, 122, 3_000_000);
    who.position = field.position(ghost).unwrap();
    game.on_location(&who, 3_000_200).unwrap();
    assert_eq!(counts(&game, STONE), [0; 5]);
    lecture(&mut game, &mut who, 5101580, 3_000_500);
    assert_eq!(counts(&game, STONE), [1, 0, 0, 0, 0]);
    who.position = field.position(ghost).unwrap();
    game.on_location(&who, 3_001_000).unwrap();
    assert!(game.active_field_quests().contains(&STONE));
    inspect(&game, &who, &field, revealed);
    inspect(&visitor, &who, &field, home);
    for (i, suffix) in [4230, 4231, 4233].into_iter().enumerate() {
        defeat(&mut game, &mut who, &mut field, (100_000_000_000 + suffix) | (1 << 49));
        assert_eq!(counts(&game, STONE), [1, 1, i as u32 + 1, 0, 0]);
    }
    assert!(!game.active_field_quests().contains(&STONE));
    assert!(game.quest_battle_locked(13136));
    lecture(&mut game, &mut who, 5101582, 4_000_000);
    report(&mut game, &mut who, STONE, 147, 4_000_500);
    assert!(game.quest_battle_locked(13135));
    assert!(!game.quest_battle_locked(13136));
    who.position = [-1111.5, -14.606, -1211.];
    assert!(game.shared_npc_view(&who, &[], &BTreeSet::new()).unwrap().0.contains(&CAVE));
    assert!(!visitor.shared_npc_view(&who, &[], &BTreeSet::new()).unwrap().0.contains(&CAVE));
    let goal = |fight, name: &str| FightFact::Goal { fight, goal: name.into(), done: 1, of: 1 };
    fact(&mut game, goal(13135, "orchid_freed"));
    fact(&mut game, goal(13136, "nekark"));
    assert_eq!(counts(&game, ORCHID), [0, 0]);
    fact(&mut game, goal(13136, "orchid_freed"));
    assert_eq!(counts(&game, ORCHID), [1, 0]);
    assert!(game.quest_battle_locked(13136));
    fact(&mut game, FightFact::Won { fight: 13136 });
    report(&mut game, &mut who, ORCHID, 122, 5_000_000);
    const KRAKEN: u32 = 3_000_097;
    const REPORT: u32 = 3_000_098;
    const BODY: u64 = 100_000_003_839 | (1 << 48);
    assert_eq!(counts(&game, KRAKEN), [0, 0]);
    let mut time = 5_010_000;
    let release = content.with_file_name("release");
    game.inventory = Inventory::load(&release, None).unwrap();
    let avatar = serde_json::from_slice(&std::fs::read(content.join("startup/self_data.json")).unwrap()).unwrap();
    game.use_session_avatar(&avatar, None);
    field.set_active_quests(&game.active_field_quests(), &BTreeSet::new());
    let watching = BODY + 11;
    who.position = field.position(BODY).unwrap();
    let mut before = Outcome::default();
    game.tick_nekark_shore(&who, time, &mut before);
    let spawned = |out: &Outcome, id| out.replies.iter().filter_map(|p| crate::startup_world::parse_add_npc(p).ok())
        .any(|a| a.actor_id == id);
    assert!(spawned(&before, 100_003_100_050));
    assert!(!spawned(&before, nekark_treasure::CHEST));
    let view = |g: &Gameplay, f: &SharedFieldState, c: &CharacterState| {
        g.shared_npc_view(c, &f.interest_candidates(false), &BTreeSet::new()).unwrap().0
    };
    let original = 100_000_003_839;
    assert!(view(&visitor, &field, &who).contains(&original));
    assert!(!view(&visitor, &field, &who).contains(&watching));
    assert!(!view(&game, &field, &who).contains(&original));
    assert!(view(&game, &field, &who).contains(&watching));
    assert_eq!(field.initialization(watching).unwrap().len(), 1);
    let hp = field.health(BODY);
    game.encounter.as_mut().unwrap().shared_attack(&mut field, who.guid, BODY, who.position, 11, time).unwrap();
    assert_eq!(field.health(BODY), hp, "grey head before the arms are gone");
    let purse = game.inventory_state().coins;
    for phase in [&[3, 2, 1][..], &[5, 6, 7, 4], &[9, 10, 8], &[0]] {
        let current: BTreeSet<_> = field.interest_candidates(false).iter().map(|r| r.guid)
            .filter(|id| (BODY..watching).contains(id)).collect();
        assert_eq!(current, phase.iter().map(|n| BODY + n).collect());
        for &n in phase {
            let target = BODY + n;
            who.position = field.position(target).unwrap();
            let helper = who.guid + 1;
            field.set_parties(BTreeMap::from([(who.guid, (1, who.position)), (helper, (1, who.position))]), 15.);
            // Each attacker sees only one site. Other arms are alive even when masked.
            let known = BTreeSet::from([target]);
            let old = field.restrict_to(&known);
            let kill = (0..600).find_map(|_| {
                time += 3_000;
                let mut hit = game.encounter.as_mut().unwrap()
                    .shared_attack(&mut field, who.guid, target, who.position, 11, time).unwrap();
                let kill = hit.kills.pop()?;
                let expected = if n == 0 { 105 } else { 0 };
                assert_eq!(hit.rewards.iter().map(|r| r.job_xp).sum::<u32>(), expected);
                let other = visitor.encounter.as_mut().unwrap();
                let share = other.shared_effects(&mut field, helper, time + 1).unwrap();
                assert_eq!(share.rewards.iter().map(|r| r.job_xp).sum::<u32>(), expected);
                assert!(other.shared_effects(&mut field, helper, time + 2).unwrap().rewards.is_empty());
                Some(kill)
            }).unwrap_or_else(|| panic!("cannot finish site {n}: {:?}", field.health(target)));
            field.restore_presence(old);
            game.npc_quest_event(QuestEvent::Kill { fact: kill }, &mut Outcome::default()).unwrap();
            assert_eq!(counts(&game, KRAKEN), [u32::from(n == 0), 0]);
            if n != 0 { assert!(field.respawn_at(target).is_none()); }
            field.set_active_quests(&game.active_field_quests(), &BTreeSet::new());
        }
    }
    assert!((0..11).all(|n| field.respawn_at(BODY + n) == Some(time + 90_000)));
    assert!(!game.active_field_quests().contains(&KRAKEN));
    let mut victory = Outcome::default();
    game.tick_nekark_shore(&who, time, &mut victory);
    assert!(spawned(&victory, nekark_treasure::CHEST));
    let farewell = victory.replies.iter().find_map(|p| crate::social_chat::decode_packet_chat(p).ok()).unwrap();
    assert_eq!(farewell.sender_guid, 100_003_100_050);
    assert_eq!(farewell.message, "Good job New Player! If Nekark ever returns, so will I.");
    let mut later = Outcome::default();
    game.tick_nekark_shore(&who, time + 8_000, &mut later);
    assert!(later.replies.contains(&SharedFieldState::removal(100_003_100_050)));
    assert_eq!(game.inventory_state().coins, purse);
    let trophy = |g: &Gameplay, key: &str| g.progression_extras.achievement_state_ref().completed.contains(key);
    let kraken = "live:achievement:1041:let-s-get-kraken";
    let beach = "live:achievement:1042:beach-bum";
    assert!(!trophy(&game, kraken) && !trophy(&game, beach));
    report(&mut game, &mut who, KRAKEN, 122, time + 9_000);
    assert!(trophy(&game, kraken) && !trophy(&game, beach));
    assert_eq!(counts(&game, REPORT), [0]);
    let pants = |g: &Gameplay| g.inventory_state().items.iter().filter(|i| i.definition_id == 911336)
        .map(|i| i.count).sum::<u32>();
    let old = pants(&game);
    game.npc_quest_event(QuestEvent::TalkToNpc { npc_id: 9_500_000_657 }, &mut Outcome::default()).unwrap();
    assert_eq!(counts(&game, REPORT), [0]);
    talk(&mut game, &mut who, 9_500_000_565, time + 10_000);
    assert_eq!(pants(&game), old);
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(REPORT.to_le_bytes());
    game.handle_in_world(&thanks, &who, time + 10_050).unwrap();
    game.handle_in_world(&thanks, &who, time + 10_100).unwrap();
    assert_eq!(pants(&game), old + 1);
    assert!(trophy(&game, beach));
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(REPORT).unwrap().status, QuestStatus::Completed);
}

#[test]
fn crabcake_examines_samples_before_unlocking_personal_cleansing_and_the_king() {
    const CRAB: u64 = 9_500_000_568;
    const PEARLS: u32 = 3_000_091;
    const KING: u32 = 3_000_092;
    let content = crate::content::bundled_content();
    let mut game = Gameplay::load_session(&content, None).unwrap();
    let mut who = player(122, [0.; 3]);
    bind_history(&mut game, who.guid, PEARLS);
    accept(&mut game, &mut who, CRAB, PEARLS);
    let nodes = game.gathering_nodes.as_ref().unwrap();
    let sites = |kind| nodes.actors().filter(|n| nodes.pickup_kind(n.guid) == Some(kind))
        .map(|n| (n.guid, n.position)).collect::<BTreeMap<_, _>>();
    let mut samples = sites("quest-cray-pearl-q3000091");
    let mut dark = sites(crate::harvest_nodes::CLEANSE_PEARL);
    let (&sealed, &beach) = dark.first_key_value().unwrap();
    who.position = beach;
    game.on_location(&who, 200).unwrap();
    assert!(!view(&game, &who).contains(&sealed));
    click(&mut game, &who, sealed, 210);
    let mut select = vec![47, 0, 12];
    select.extend(PEARLS.to_le_bytes());
    let mut next = game.handle_in_world(&select, &who, 400).unwrap();
    let wallet = game.inventory_state().coins;
    for i in 1..=2 {
        let t = i as u64 * 50_000;
        let guid = site_pin(&next, &samples, PEARLS, 1);
        who.position = samples.remove(&guid).unwrap();
        game.on_location(&who, t).unwrap();
        next = click(&mut game, &who, guid, t + 10);
        assert_eq!(counts(&game, PEARLS), [i, 0, 0, 0]);
    }
    let inspect = talk(&mut game, &mut who, CRAB, 130_000);
    assert!(inspect.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0]) && le::u32(p, 4) == Some(5101416)));
    assert_eq!(counts(&game, PEARLS), [2, 0, 0, 0]);
    assert_eq!(game.inventory_state().coins, wallet);
    next = game.handle_in_world(&[26, 0, 6, 0, 1, 0, 0, 0], &who, 130_100).unwrap();
    let visitor = game.clone();
    let mut whites = Vec::new();
    for i in 1..=4 {
        let t = 150_000 + i as u64 * 60_000;
        let guid = site_pin(&next, &dark, PEARLS, 3);
        who.position = dark.remove(&guid).unwrap();
        game.on_location(&who, t).unwrap();
        let before = view(&game, &who);
        assert!(before.contains(&guid));
        next = click(&mut game, &who, guid, t + 1);
        let after = view(&game, &who);
        let white = *after.difference(&before).find(|&&id| game.npc_table().unwrap().model_of(id) == Some(4436)).unwrap();
        whites.push(white);
        assert!(Gameplay::personal_quest_actor(white));
        assert!(!after.contains(&guid));
        let other = view(&visitor, &who);
        assert!(other.contains(&guid) && !other.contains(&white));
        if i == 2 {
            let mut dropped = game.clone();
            let mut abandon = vec![26, 0, 23, 0];
            abandon.extend(PEARLS.to_le_bytes());
            dropped.handle_in_world(&abandon, &who, t + 2).unwrap();
            assert!(!view(&dropped, &who).contains(&white));
            let saved = serde_json::to_vec(&game.state()).unwrap();
            game = Gameplay::load_session(&content, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
            game.bind_npc_quest_catalogue(&content, who.guid).unwrap();
            next = game.initialize_world(&who, t + 40_000).unwrap();
            assert!(view(&game, &who).contains(&white));
        }
        click(&mut game, &who, guid, t + 40_010);
        click(&mut game, &who, white, t + 40_020);
        assert_eq!(counts(&game, PEARLS), [2, 1, i, 0]);
        assert!(game.take_group_credits().is_empty());
    }
    let end = talk(&mut game, &mut who, CRAB, 480_000);
    assert!(end.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 14) == Some(PEARLS)));
    assert_eq!(game.inventory_state().coins, wallet);
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(PEARLS.to_le_bytes());
    let offer = game.handle_in_world(&thanks, &who, 480_100).unwrap();
    assert!(offer.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0]) && le::u32(p, 6) == Some(KING)));
    assert!(whites.into_iter().all(|id| game.npc_table().unwrap().model_of(id).is_none()));
    game.handle_in_world(&thanks, &who, 480_200).unwrap();
    assert_eq!(game.inventory_state().coins, wallet + 147);

    let mut engine = EncounterEngine::load(&content, None).unwrap();
    engine.load_behaviours(&content.join("behaviours.json")).unwrap();
    engine.load_field_enemies(&content.join("field_enemies.json")).unwrap();
    engine.load_field_camps(&content).unwrap();
    engine.set_player_job(11, 20);
    engine.on_zone_ready(11, 0).unwrap();
    game.npc_visibility.as_mut().unwrap().exclude_actor_guids(engine.field_guids());
    let mut field = engine.take_shared_fields().unwrap();
    game.encounter = Some(engine.clone());
    let mut yes = vec![49, 0, 2, 0, 0, 0];
    yes.extend(KING.to_le_bytes());
    yes.push(1);
    game.handle_in_world(&yes, &who, 480_300).unwrap();
    field.set_active_quests(&game.active_field_quests(), &BTreeSet::new());
    let boss = 100_000_004_197 | (1 << 48);
    who.position = field.position(boss).unwrap();
    let mine = game.shared_npc_view(&who, &field.interest_candidates(false), &BTreeSet::new()).unwrap().0;
    assert!(mine.contains(&boss) && !mine.contains(&100_000_004_197));
    let tidal = |g: &Gameplay| g.progression_extras.achievement_state_ref().completed.contains("wiki:achievement:247:tidal-power");
    let kill = (0..50).find_map(|i| engine.shared_attack(&mut field, who.guid, boss, who.position, 11, 500_000 + i * 3_000)
        .unwrap().kills.pop()).expect("King present for Stemming the Tide");
    let mut wrong = kill.clone();
    wrong.kind = 944730;
    game.npc_quest_event(QuestEvent::Kill { fact: wrong }, &mut Outcome::default()).unwrap();
    assert_eq!(counts(&game, KING), [0, 0]);
    game.npc_quest_event(QuestEvent::Kill { fact: kill }, &mut Outcome::default()).unwrap();
    assert_eq!(counts(&game, KING), [1, 0]);
    assert!(!tidal(&game));
    talk(&mut game, &mut who, CRAB, 700_000);
    assert!(!tidal(&game));
    thanks[6..].copy_from_slice(&KING.to_le_bytes());
    for t in [700_100, 700_200] {
        game.handle_in_world(&thanks, &who, t).unwrap();
        assert!(tidal(&game));
        assert_eq!(game.inventory_state().coins, wallet + 147 + 122);
    }
    assert!(!game.active_field_quests().contains(&KING));
}
#[test]
fn meet_crabcake_discovers_below_the_boardwalk_then_diggy_cooks_real_bundles_once() {
    const QUEST: u32 = crate::quest_engine::MEET_CRABCAKE;
    const DIGGY: u64 = 9_000_000_070;
    const CRAB: u64 = 9_500_000_568;
    let content = crate::content::bundled_content();
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut game = Gameplay::load_session(&content, None).unwrap();
    game.inventory = Inventory::load(&release, None).unwrap();
    let mut who = player(120, [0.; 3]);
    bind_history(&mut game, who.guid, QUEST);
    let mut engine = EncounterEngine::load(&content, None).unwrap();
    engine.load_field_enemies(&content.join("field_enemies.json")).unwrap();
    engine.load_field_camps(&content).unwrap();
    engine.load_field_battles(&content.join("field_battles.json")).unwrap();
    game.npc_visibility.as_mut().unwrap().exclude_actor_guids(engine.field_guids());
    let mut field = engine.take_shared_fields().unwrap();
    game.encounter = Some(engine);
    game.bind_npc_quest_catalogue(&content, who.guid).unwrap();
    let visitor = game.clone();
    let mut rock = |game: &Gameplay, open: bool| {
        assert_eq!(game.active_field_quests().contains(&QUEST), open);
        // Another session keeps the three bodies resident even after this player is finished.
        field.set_active_quests(&BTreeSet::from([QUEST]), &BTreeSet::new());
        let candidates = field.interest_candidates(false);
        for guid in [100_000_004_200, 100_000_004_201, 100_000_004_203] {
            let battle = guid | (1 << 48);
            let at = player(120, field.position(battle).unwrap());
            let view = game.shared_npc_view(&at, &candidates, &BTreeSet::new()).unwrap().0;
            assert_eq!((view.contains(&guid), view.contains(&battle)), (!open, open));
        }
    };
    accept(&mut game, &mut who, 9_500_000_623, QUEST);
    rock(&game, false);
    let wallet = game.inventory_state().coins;
    let mut select = vec![47, 0, 12];
    select.extend(QUEST.to_le_bytes());
    game.handle_in_world(&select, &who, 150).unwrap();
    let below = game.npc_table().unwrap().actor_position(CRAB).unwrap();
    who.position = [below[0], -24.59381, below[2]];
    game.on_location(&who, 200).unwrap();
    assert_eq!(counts(&game, QUEST), [0; 6]);
    who.position = below;
    game.on_location(&who, 300).unwrap();
    assert_eq!(counts(&game, QUEST), [1, 0, 0, 0, 0, 0]);
    let ask = talk(&mut game, &mut who, DIGGY, 400);
    assert!(ask.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0]) && le::u32(p, 4) == Some(5101062)));
    game.handle_in_world(&[26, 0, 4, 0], &who, 430).unwrap();
    assert_eq!(counts(&game, QUEST), [1, 0, 0, 0, 0, 0]);
    talk(&mut game, &mut who, DIGGY, 1_000);
    let answer = [26, 0, 6, 0, 1, 0, 0, 0];
    let mut next = game.handle_in_world(&answer, &who, 1_100).unwrap();
    let sites: BTreeMap<_, _> = (100_000_060_100..=100_000_060_103)
        .map(|id| (id, game.npc_table().unwrap().actor_position(id).unwrap())).collect();
    let quantity = |g: &Gameplay, id| g.inventory_state().items.iter().filter(|i| i.definition_id == id)
        .map(|i| i.count).sum::<u32>();
    // Item events alone (including a farming sample) never stand in for supplies in the bag.
    for item_id in [38751, 38738, 2884, 2880] {
        game.npc_quest_event(QuestEvent::CollectItem { item_id, quantity: 9 }, &mut Outcome::default()).unwrap();
    }
    assert_eq!(counts(&game, QUEST), [1, 1, 0, 0, 0, 0]);
    rock(&game, true);
    rock(&visitor, false);
    for (i, guid) in [100_000_060_100, 100_000_060_101, 100_000_060_102, 100_000_060_103,
                     100_000_060_103, 100_000_060_103].into_iter().enumerate() {
        let now = 10_000 + 45_000 * i as u64 + 300_000 * i.saturating_sub(3) as u64;
        if i < 4 { assert_eq!(site_pin(&next, &sites, QUEST, if i < 3 { 4 } else { 3 }), guid); }
        if i > 3 { game.tick_gathering_nodes(now, &mut Outcome::default()).unwrap(); }
        who.position = sites[&guid];
        game.on_location(&who, now).unwrap();
        game.update_npc_visibility(&who).unwrap();
        next = click(&mut game, &who, guid, now + 10);
        click(&mut game, &who, guid, now + 20);
        let (sun, rain) = ((i as u32 + 1).min(3), (i as u32).saturating_sub(2));
        assert_eq!(counts(&game, QUEST), [1, 1, rain, sun, 0, 0]);
        assert_eq!((quantity(&game, 38751), quantity(&game, 38738)), (sun * 3, rain * 3));
    }
    rock(&game, false);
    let offer = talk(&mut game, &mut who, DIGGY, 900_000);
    assert!(offer.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0]) && le::u32(p, 4) == Some(5101332)));
    assert_eq!((quantity(&game, 2880), quantity(&game, 2884)), (3, 3));
    game.handle_in_world(&answer, &who, 900_100).unwrap();
    game.handle_in_world(&answer, &who, 900_200).unwrap();
    assert_eq!((quantity(&game, 2880), quantity(&game, 2884)), (0, 0));
    assert_eq!((quantity(&game, 38751), quantity(&game, 38738)), (9, 9));
    let saved = serde_json::to_vec(&game.state()).unwrap();
    game = Gameplay::load_session(&content, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
    assert_eq!((quantity(&game, 38751), quantity(&game, 38738)), (9, 9));
    game.bind_npc_quest_catalogue(&content, who.guid).unwrap();
    assert_eq!(counts(&game, QUEST), [1, 1, 3, 3, 1, 0]);
    let end = talk(&mut game, &mut who, CRAB, 920_000);
    assert!(end.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 14) == Some(QUEST)
        && le::u32(p, 27) == Some(147)));
    assert_eq!(game.inventory_state().coins, wallet);
    let mut thanks = vec![49, 0, 14, 0, 0, 0];
    thanks.extend(QUEST.to_le_bytes());
    game.handle_in_world(&thanks, &who, 920_100).unwrap();
    game.handle_in_world(&thanks, &who, 920_200).unwrap();
    assert_eq!(game.inventory_state().coins, wallet + 147);
}

#[test]
fn ancient_boots_use_each_jobs_own_model_texture_icon_and_feet_slot() {
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut bag = Inventory::load(&release, None).unwrap();
    for (i, (job, alias)) in [(35, "archer"), (43, "brawler"), (12, "caster"),
        (11, "medic"), (2, "ninja"), (32, "warrior")].into_iter().enumerate() {
        let id = 911317 + i as i32;
        let info = bag.presentation(id).unwrap();
        assert_eq!((info.icon_id, info.description_id), (8433 + i as i32, 442547));
        assert_eq!(bag.sale_flags(id), Some((false, 100)));
        let row = bag.admin_item_details(id, Some(job)).unwrap();
        assert!(row.members && row.slot == 5 && row.level == 2 && row.gender == 0);
        bag.grant(0, id, 1).unwrap();
        assert!(bag.equip_owned_definition(id, if job == 35 { 43 } else { 35 }).is_err());
        bag.equip_owned_definition(id, job).unwrap();
        let outfit = bag.profile_attachments(job).unwrap();
        let texture = format!("hero-{alias}-P");
        for label in ["herooflight_<race>_<gender>_feet_holboots.adr", texture.as_str()] {
            assert!(outfit.windows(label.len()).any(|s| s == label.as_bytes()), "missing {label}");
        }
    }
}
#[test]
fn explosive_expedition_shares_pondblasters_but_each_archer_must_sample_six_different_vats() {
    const EXPEDITION: u32 = 3_010_008;
    const HILFORN: u64 = 9_000_000_106;
    const SAP: &str = "quest-sap-samples-q3010008";
    let content = crate::content::bundled_content();
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut alice = Gameplay::load_session(&release, None).unwrap();
    alice.profiles_mut().unwrap().unlock(35).unwrap();
    alice.profiles_mut().unwrap().activate(35).unwrap();
    let mut bob = alice.clone();
    let mut a = player(107, [0.; 3]);
    let mut b = player(108, [0.; 3]);
    for (game, who) in [(&mut alice, &mut a), (&mut bob, &mut b)] {
        game.saved_npc_quests = Some(serde_json::from_value(serde_json::json!({
            "version": 1, "character_id": who.guid, "auto_switch_selected": false,
            "quests": {"3010007": {"status": "completed", "counts": [20, 1]}}
        })).unwrap());
        game.bind_npc_quest_catalogue(&content, who.guid).unwrap();
        accept(game, who, HILFORN, EXPEDITION);
    }

    let nodes = alice.gathering_nodes.as_ref().unwrap();
    let mut vats: BTreeMap<_, _> = nodes.actors().filter(|n| nodes.pickup_kind(n.guid) == Some(SAP))
        .map(|n| {
            assert_eq!((n.model_id, n.presentation.name_id), (265, Some(93_155)));
            (n.guid, n.position)
        }).collect();
    assert_eq!(vats.len(), 6);
    let (&early, &at) = vats.first_key_value().unwrap();
    // The group recipient also checks each defeat against the opening story.
    bob.opening = Some(OpeningEngine::load(&release, None).unwrap());
    for guid in 1..=30 {
        let kill = QuestEvent::Kill { fact: KillFact {
            kind: 1294, guid, rank: Rank::Normal, tags: Vec::new(), zone: 1243, area: None,
            fight: Some(14010), solo: false, job: 35, ability: None, item: None,
        }};
        alice.npc_quest_event(kill, &mut Outcome::default()).unwrap();
        for credit in alice.take_group_credits() {
            bob.receive_group_credit(credit, None).unwrap();
        }
        if guid == 29 {
            a.position = at;
            assert!(!view(&alice, &a).contains(&early));
            click(&mut alice, &a, early, 200);
            assert_eq!(counts(&alice, EXPEDITION), [29, 0, 0]);
            assert_eq!(counts(&bob, EXPEDITION), [29, 0, 0]);
        }
    }
    assert_eq!(counts(&alice, EXPEDITION), [30, 0, 0]);
    assert_eq!(counts(&bob, EXPEDITION), [30, 0, 0]);
    assert!(bob.take_group_credits().is_empty());

    let mut select = vec![47, 0, 12];
    select.extend(EXPEDITION.to_le_bytes());
    let mut next = alice.handle_in_world(&select, &a, 300).unwrap();
    for sample in 1..=6 {
        let guid = site_pin(&next, &vats, EXPEDITION, 2);
        a.position = vats.remove(&guid).unwrap();
        let t = u64::from(sample) * 40_000;
        alice.on_location(&a, t).unwrap();
        assert!(view(&alice, &a).contains(&guid));
        next = click(&mut alice, &a, guid, t + 1);
        assert_eq!(counts(&alice, EXPEDITION), [30, sample, 0]);
        assert!(!view(&alice, &a).contains(&guid));
        assert!(alice.take_group_credits().is_empty());
        if sample == 1 {
            click(&mut alice, &a, guid, t + 2);
            assert_eq!(counts(&alice, EXPEDITION), [30, 1, 0]);
            b.position = a.position;
            assert!(view(&bob, &b).contains(&guid));
            bob.receive_group_credit(QuestEvent::CollectNode { node_type: SAP.into() }, None).unwrap();
            assert_eq!(counts(&bob, EXPEDITION), [30, 0, 0]);
            click(&mut bob, &b, guid, t + 3);
            assert_eq!(counts(&bob, EXPEDITION), [30, 1, 0]);
            assert!(bob.take_group_credits().is_empty());
        }
        if sample == 3 {
            let remaining = site_pin(&next, &vats, EXPEDITION, 2);
            let saved = serde_json::to_vec(&alice.state()).unwrap();
            alice = Gameplay::load_session(&release, Some(serde_json::from_slice(&saved).unwrap())).unwrap();
            alice.bind_npc_quest_catalogue(&content, a.guid).unwrap();
            next = alice.initialize_world(&a, t + 35_000).unwrap();
            assert_eq!(site_pin(&next, &vats, EXPEDITION, 2), remaining);
            assert!(!view(&alice, &a).contains(&guid));
            click(&mut alice, &a, guid, t + 35_001);
            assert_eq!(counts(&alice, EXPEDITION), [30, 3, 0]);
        }
        if sample == 5 {
            let early_report = talk(&mut alice, &mut a, HILFORN, t + 2);
            assert!(!early_report.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0])));
            assert_eq!(counts(&alice, EXPEDITION), [30, 5, 0]);
        }
    }
    assert!(next.replies.iter().any(|p| p.starts_with(&[47, 0, 14, 1])
        && le::u32(p, 4) == Some(EXPEDITION) && le::u32(p, 12) == Some(3) && le::u64(p, 16) == Some(HILFORN)));
    let report = talk(&mut alice, &mut a, HILFORN, 250_000);
    assert!(report.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0])
        && le::u64(p, 6) == Some(HILFORN) && le::u32(p, 14) == Some(EXPEDITION)));
    let rewards = |game: &Gameplay| [75_002, 75_738].map(|id| game.inventory_state().items.iter()
        .filter(|item| item.definition_id == id).map(|item| item.count).sum::<u32>());
    let before = rewards(&alice);
    let coins = alice.inventory_state().coins;
    let mut receipt = vec![49, 0, 14, 0, 0, 0];
    receipt.extend(EXPEDITION.to_le_bytes());
    let claim = alice.handle_in_world(&receipt, &a, 250_002).unwrap();
    assert!(claim.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0]) && le::u32(p, 6) == Some(3_010_009)));
    assert_eq!(rewards(&alice), before.map(|n| n + 1));
    assert_eq!(alice.inventory_state().coins, coins);
    assert_eq!(counts(&bob, EXPEDITION), [30, 1, 0]);
}

fn shared(game: &mut Gameplay, field: &mut SharedFieldState, who: &CharacterState,
    known: &BTreeSet<u64>, request: &[u8], now: u64) -> Outcome {
    let action = game.handle_in_world(request, who, now).unwrap().shared_field.expect("host action");
    game.handle_shared_field(&action, field, known, who, now).unwrap()
}

#[test]
fn shared_sprayer_fears_without_damage_then_reward_bombs_spend_only_on_hits() {
    let content = crate::content::bundled_content();
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut game = Gameplay::load_session(&content, None).unwrap();
    // The public checkout ships character records and world combat in separate directories.
    game.inventory = Inventory::load(&release, None).unwrap();
    game.profiles = Some(Profiles::load(&release, None).unwrap());
    game.profiles_mut().unwrap().activate(43).unwrap();
    game.abilities = Some(OpeningAbilities::load(&content).unwrap());
    let mut engine = EncounterEngine::load(&content, None).unwrap();
    engine.load_field_enemies(&content.join("field_enemies.json")).unwrap();
    let site = |kind| engine.field_enemy_site(kind, None).unwrap().0;
    let (soldier, mage, pikeman, lieutenant) = (site(944711), site(944712), site(944713), site(944714));
    game.encounter = Some(engine);
    let mut field = game.take_shared_fields().unwrap();
    let mut who = player(101, [0.; 3]);
    bind_history(&mut game, who.guid, SPRAY_AND_PLAY);
    let accepted = accept(&mut game, &mut who, LARKSPUR, SPRAY_AND_PLAY);
    let slot = crate::abilities::slot_definition_as(&accepted.replies, TRAINING_SLOT, SPRAY).unwrap();
    assert_eq!(le::i32(&slot, 10), Some(SPRAY));
    let spray = SharedFieldAction::Ability { slot: TRAINING_SLOT, target: who.guid }.request();
    let untargeted = SharedFieldAction::Ability { slot: TRAINING_SLOT, target: 0 }.request();
    let wrong = SharedFieldAction::Ability { slot: TRAINING_SLOT, target: pikeman }.request();
    who.position = field.position(pikeman).unwrap();
    let hp = field.health(pikeman).unwrap();
    shared(&mut game, &mut field, &who, &BTreeSet::from([pikeman]), &wrong, 1_000);
    assert_eq!(field.health(pikeman), Some(hp));
    who.position = field.position(soldier).unwrap();
    shared(&mut game, &mut field, &who, &BTreeSet::new(), &spray, 6_000);
    who.position[2] += 25.;
    let (seen, _) = game.shared_npc_view(&who, &field.interest_candidates(false), &BTreeSet::new()).unwrap();
    assert!(seen.contains(&soldier));
    shared(&mut game, &mut field, &who, &seen, &untargeted, 11_000);
    assert_eq!(counts(&game, SPRAY_AND_PLAY), [0, 0, 0], "unseen, wrong-kind and distant targets");

    // Visit five distinct members of each shipped eastern group.
    let mut now = 16_000;
    for i in 0..5 {
        for target in [soldier + i, mage + i] {
            let at = field.position(target).unwrap();
            let health = field.health(target).unwrap();
            who.position = at;
            who.position[0] -= 1.;
            let known = BTreeSet::from([target]);
            let hit = shared(&mut game, &mut field, &who, &known, &spray, now);
            assert_eq!(field.health(target), Some(health));
            let done = i as u32 + 1;
            let mages = if target == mage + i { done } else { done - 1 };
            assert_eq!(counts(&game, SPRAY_AND_PLAY), [done, mages, 0]);
            if target == soldier {
                let mut participant = game.field_participant(&who).unwrap();
                participant.known_npcs = Some(known);
                game.tick_shared_motion(&mut field, &[participant], now + 200, 200).unwrap();
                assert!(field.position(target).unwrap()[0] > at[0], "flee away from the caster");
                assert_eq!(field.attack_clock(target), None);
            }
            if mages == 5 {
                assert!(hit.replies.iter().any(|p| p.starts_with(&[36, 0, 5, 0])));
                let restored = crate::abilities::slot_definition_as(&hit.replies, TRAINING_SLOT, SPRAY);
                assert_ne!(restored.as_deref().and_then(|p| le::i32(p, 10)), Some(SPRAY));
            }
            now += 5_000;
        }
    }
    let end = talk(&mut game, &mut who, LARKSPUR, now);
    assert!(end.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0]) && le::u32(p, 14) == Some(SPRAY_AND_PLAY)));
    let mut receipt = vec![49, 0, 14, 0, 0, 0];
    receipt.extend(SPRAY_AND_PLAY.to_le_bytes());
    game.handle_in_world(&receipt, &who, now + 2).unwrap();
    let stack = |game: &Gameplay| game.inventory_state().items.iter()
        .find(|item| item.definition_id == BOMB).map(|item| (item.id, item.count));
    let (id, count) = stack(&game).expect("Larkspur's Wild Bixie Bombs");
    assert_eq!(count, 3);
    let check = encode_immediate_activation(ImmediateActivation::Check, id);
    let launch = encode_immediate_activation(ImmediateActivation::Use, id);
    let known = BTreeSet::from([lieutenant]);
    who.position = field.position(lieutenant).unwrap();
    now += 5_000;
    shared(&mut game, &mut field, &who, &known, &check, now);
    let health = field.health(lieutenant).unwrap();
    shared(&mut game, &mut field, &who, &BTreeSet::new(), &launch, now + 1);
    assert_eq!(stack(&game), Some((id, 3)), "lost sight before confirmation");
    assert_eq!(field.health(lieutenant), Some(health));
    // A miss starts no clock. Alternate inventory and slot 5 on the same stack.
    use crate::item_bar::use_wire::{decode_slot_update, encode_item_action_bar_assign};
    game.handle_in_world(&encode_item_action_bar_assign(0, id), &who, now + 2).unwrap();
    let press = SharedFieldAction::Item { slot: 0, target: who.guid }.request();
    let confirmed = |out: &Outcome| out.replies.iter().any(|p| p.starts_with(&[38, 0, 30, 0]));
    now += 3;
    for left in (0..3).rev() {
        let before = field.health(lieutenant).unwrap();
        let ready = shared(&mut game, &mut field, &who, &known, &check, now);
        assert!(confirmed(&ready));
        assert_eq!(stack(&game), Some((id, left + 1)));
        let request = if left == 1 { press.as_slice() } else { &launch[..] };
        let hit = shared(&mut game, &mut field, &who, &known, request, now);
        let after = field.health(lieutenant).unwrap();
        assert!((1..before).contains(&after));
        assert_eq!(stack(&game), (left > 0).then_some((id, left)));
        if left == 0 { break; }
        let slot = hit.replies.iter().filter_map(|p| decode_slot_update(p))
            .find(|s| s.bar == 2 && s.slot == 0).unwrap();
        assert_eq!((slot.total_refresh_time, slot.cast_age_ms), (60_000, 0));

        now += 60_000;
        let early = shared(&mut game, &mut field, &who, &known, &check, now - 1);
        assert!(!confirmed(&early));
        // Even a confirmation staged before the bar press must respect the same expiry.
        shared(&mut game, &mut field, &who, &known, &launch, now - 1);
        shared(&mut game, &mut field, &who, &known, &press, now - 1);
        assert_eq!(stack(&game), Some((id, left)));
        assert_eq!(field.health(lieutenant), Some(after));
    }
}
