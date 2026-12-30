//! Exercise the release item bar, then resolve its world actions through the shared field
//! or live prop registry. The bar's self-target template must work without a selected enemy.
#[path = "common/content_copy.rs"]
mod content_copy;
#[path = "common/field_battle_fixture.rs"]
mod field_battle_fixture;
#[path = "support/pickup_packets.rs"]
mod pickup_packets;
#[path = "support/scratch.rs"]
mod scratch;

use osfr_tools::{
    abilities::unsupported_cast_failure,
    character_store::CharacterState,
    chat,
    consumable_effects::Kind,
    encounter::{SharedFieldState, animation},
    gameplay::{Gameplay, Outcome},
    inventory::Inventory,
    item_bar::{Effect, EffectKind, Effects, use_wire},
    npc_interaction::NpcInteractRequest,
    placed_cakes::{Action, Catalogue, PlacedCakes, Refusal, Reward, Swarm},
    players::ZoneInstance,
    startup_world::parse_add_npc,
};
use std::collections::BTreeSet;

const PLAYER: CharacterState = CharacterState {
    guid: 1,
    zone_id: 0,
    position: [-440.0, 0.8, 1292.0],
    rotation: [0.0, 0.0, 1.0],
};
const HERE: ZoneInstance = ZoneInstance { zone_id: 0, instance_id: 1 };
const PATROL: u64 = 131_000_103_021;
const NEIGHBOUR: u64 = 131_000_103_022;
const BUZZUZ: u64 = 131_000_103_019;

fn held(game: &Gameplay, definition: i32) -> u32 {
    game.inventory_state().items.iter()
        .filter(|item| item.definition_id == definition)
        .map(|item| item.count)
        .sum()
}

fn press_once(
    game: &mut Gameplay,
    row: &Effect,
    now: u64,
    mut press: impl FnMut(&mut Gameplay, &[u8], bool, u64) -> Outcome,
) -> Outcome {
    let id = row.definition;
    let stack = game.inventory_state().items.iter().find(|item| item.definition_id == id)
        .unwrap_or_else(|| panic!("missing release stack {id}"));
    let bind = use_wire::encode_item_action_bar_assign(0, stack.id);
    assert!(game.handle_in_world(&bind, &PLAYER, now - 2).unwrap().changed, "bind {id}");
    let cast = use_wire::encode_client_request_start_ability(
        use_wire::ITEM_ACTION_BAR_ID, 0, use_wire::Target::Guid(PLAYER.guid),
    );
    let denied = |out: Outcome| {
        assert!(!out.changed && out.shared_cake.is_none(), "refused cast changed {id}");
        assert!(out.replies.contains(&unsupported_cast_failure()), "no refusal for {id}");
    };
    denied(press(game, &cast, false, now - 1));
    assert_eq!(held(game, id), 1 + u32::from(row.single_use), "illegal spend {id}");

    let used = press(game, &cast, true, now);
    let slot = used.replies.iter().filter_map(|p| use_wire::decode_slot_update(p))
        .find(|slot| slot.bar == use_wire::ITEM_ACTION_BAR_ID && slot.slot == 0)
        .unwrap_or_else(|| panic!("{id}: no bar refresh after legal use"));
    assert!(slot.server_enabled && !slot.is_empty, "{id}");
    assert_eq!((slot.quantity, slot.cast_age_ms), (1, 0), "{id}");
    assert_eq!(slot.total_refresh_time, row.cooldown_ms as i32, "{id}");
    assert_eq!(held(game, id), 1, "wrong spend {id}");
    denied(press(game, &cast, true, now + 1));
    assert_eq!(held(game, id), 1, "replay spent {id}");
    used
}

fn place(game: &mut Gameplay, row: &Effect, table: &Catalogue, now: u64) {
    let id = row.definition;
    let away = CharacterState { zone_id: 5, ..PLAYER };
    let used = press_once(game, row, now, |game, cast, legal, at| {
        game.handle_in_world(cast, if legal { &PLAYER } else { &away }, at).unwrap()
    });
    // Only the Sandscale firework is spent; even the other non-clickable displays are reusable.
    let expected = if id == 38825 { Action::PlaceOnce { row: id } } else { Action::Place { row: id } };
    assert_eq!(used.shared_cake, Some(expected), "{id}");
    assert_eq!(used.changed, id == 38825, "{id}");
    let prop = table.get(id).unwrap();
    let mut live = PlacedCakes::new(table.max_live());
    let placed = live.place(prop, PLAYER.guid, HERE, PLAYER.position, 0.0, now).unwrap();
    let npc = parse_add_npc(&placed.spawn[0]).unwrap();
    assert_eq!((npc.actor_id, npc.model_id), (placed.guid, prop.model_id), "{id}");
    assert_eq!(npc.position[..3], [-440.0, 0.8, 1293.5], "{id}: not in front of player");
    assert_eq!(npc.is_interactable, u8::from(!prop.outcomes.is_empty()), "{id}");
    match prop.swarm {
        Some(Swarm::Animals { count, model_id, .. }) => {
            let animals = placed.spawn[1..].iter().filter_map(|p| parse_add_npc(p).ok())
                .filter(|child| child.model_id == model_id).count();
            assert_eq!(animals, usize::from(count), "{id}");
        }
        Some(Swarm::Insects { composite_effect_id }) => assert_eq!(npc.composite_effect_id, composite_effect_id),
        None => {}
    }
    let guid = placed.guid;
    let click = |position, at| live.click(guid, PLAYER.guid, HERE, position, at);
    if prop.outcomes.is_empty() {
        assert_eq!(click(PLAYER.position, now + 2), Err(Refusal::NoOutcome), "{id}");
    } else {
        let request = NpcInteractRequest { target: guid, trailing_flag: false }.encode();
        let out = game.handle_in_world(&request, &PLAYER, now + 2).unwrap();
        assert_eq!(out.shared_cake, Some(Action::Click { guid }), "{id}");
        assert_eq!(click([0.0; 3], now + 2), Err(Refusal::Range), "{id}");
        let accepted = click(PLAYER.position, now + 2).unwrap();
        // A trial cannot start while a previous trial is still following this player.
        let mut visitor;
        let recipient = if matches!(accepted.reward, Reward::PetTrial { .. }) {
            visitor = game.clone();
            &mut visitor
        } else {
            &mut *game
        };
        let reward = recipient.take_placed_reward(PLAYER.guid, PLAYER.position, accepted.reward, now + 2)
            .unwrap_or_else(|why| panic!("{id}: {why}"));
        match accepted.reward {
            Reward::Timed(spec) => {
                assert!(reward.replies.iter().any(|p| p.starts_with(&[38, 0, 16, 0])), "{id}");
                let visual = recipient.consumable_effects().visual();
                match spec.kind {
                    Kind::Transform { model_id, .. } => assert_eq!(visual.temporary_model, model_id, "{id}"),
                    Kind::Aura { composite_effect_id, .. } => {
                        assert!(visual.auras.iter().any(|&(_, effect)| effect == composite_effect_id), "{id}");
                    }
                    other => panic!("{id}: unexpected cake effect {other:?}"),
                }
            }
            Reward::PetTrial { .. } => {
                let pet = recipient.pet_view(PLAYER.guid).unwrap();
                assert!(matches!((id, pet.model_id), (4828, 2151) | (9114, 1018)), "{id}");
                assert!(reward.replies.contains(&pet.spawn_packet().unwrap()), "{id}");
            }
            Reward::Item(item) => {
                assert!(matches!(item, 76628 | 76629), "{id}");
                assert_eq!(held(recipient, item), 1, "{id}: dispenser grant");
            }
        }
        live.commit_click(accepted);
        assert_eq!(live.click(guid, PLAYER.guid, HERE, PLAYER.position, now + 3), Err(Refusal::Window), "{id}");
    }
    let ended = live.tick(now + prop.lifetime_ms);
    assert!(ended.iter().any(|(_, _, packets)| pickup_packets::removed(packets, guid)), "{id}: no despawn");
}

fn battle(game: &mut Gameplay, row: &Effect, mut field: SharedFieldState, now: u64) {
    let id = row.definition;
    // Both patrolmen can pursue the caster; only the nearer one should take a single-target hit.
    let (target, known, position) = match row.effect {
        EffectKind::ThugawugDecoy {} => (PATROL, BTreeSet::from([PATROL]), field.position(PATROL).unwrap()),
        EffectKind::Strike { bixie_flee_ms: 1.., .. } => (BUZZUZ, BTreeSet::from([BUZZUZ]), field.position(BUZZUZ).unwrap()),
        _ => (PATROL, BTreeSet::from([PATROL, NEIGHBOUR]), [-1830.0, -34.8, -742.5]),
    };
    let near = CharacterState { position, ..PLAYER };
    let mut participant = game.field_participant(&near).unwrap();
    assert!(participant.combat, "Brawler should draw aggro");
    participant.known_npcs = Some(known);
    let players = [participant];
    let known = players[0].known_npcs.as_ref().unwrap();
    let before = [target, NEIGHBOUR].map(|guid| (field.position(guid).unwrap(), field.health(guid).unwrap()));
    let far = CharacterState { position: [5000.0, 0.0, 5000.0], ..PLAYER };
    let out = press_once(game, row, now, |game, cast, legal, at| {
        let who = if legal { &near } else { &far };
        let request = game.handle_in_world(cast, who, at).unwrap();
        assert!(!request.changed, "{id}: spent before field validation");
        let action = request.shared_field.unwrap_or_else(|| panic!("{id}: no shared field request"));
        game.handle_shared_field(&action, &mut field, known, who, at).unwrap()
    });
    assert_eq!(row.single_use, id != 77041, "only the Flute of Slumber is reusable");
    if let EffectKind::ThugawugDecoy {} = row.effect {
        assert!(out.replies.contains(&chat::string_say(PATROL, 5_100_908)));
        game.tick_shared_motion(&mut field, &players, now + 250, 250).unwrap();
        let decoy = field.target(PATROL).expect("patrolman switches to decoy");
        assert_ne!(decoy, PLAYER.guid);
        let npc = parse_add_npc(&field.initialization(decoy).unwrap()[0]).unwrap();
        assert_eq!((npc.actor_id, npc.model_id, npc.name_string_id), (decoy, 214, 442078));
        game.tick_shared_motion(&mut field, &players, now + 6_000, 250).unwrap();
        assert!(field.position(decoy).is_none());
        assert_eq!(field.target(PATROL), Some(PLAYER.guid));
        return;
    }
    let EffectKind::Strike { damage, radius, knockback, sleep_ms, stun_ms, root_ms, bixie_flee_ms } = row.effect else {
        unreachable!()
    };
    let hold = sleep_ms.max(stun_ms).max(root_ms);
    if hold > 0 {
        game.tick_shared_motion(&mut field, &players, now + hold - 1, 250).unwrap();
    }
    for (guid, (start, hp)) in [target, NEIGHBOUR].into_iter().zip(before) {
        let hit = guid == target || (radius > 0.0 && known.contains(&guid));
        let remaining = field.health(guid).unwrap();
        if damage > 0 && hit {
            assert!(hp - remaining >= damage.min(hp), "{id}: missing damage on {guid}");
        } else {
            assert_eq!(remaining, hp, "{id}: wrong damage target {guid}");
        }
        let at = field.position(guid).unwrap();
        if knockback > 0.0 && hit {
            let pushed = (start[0] - at[0]).hypot(start[2] - at[2]);
            assert!((pushed - knockback).abs() < 0.001, "{id}: push on {guid}");
            assert!(out.replies.contains(&animation(guid, 1402, false)), "{id}");
        } else if hold > 0 {
            assert_eq!(at == start, hit, "{id}: wrong hold target {guid}");
            assert_eq!(out.replies.contains(&animation(guid, 1401, false)), hit && root_ms == 0, "{id}");
        } else {
            assert_eq!(at, start, "{id}: displaced {guid}");
        }
    }
    if hold > 0 {
        game.tick_shared_motion(&mut field, &players, now + hold, 250).unwrap();
        assert_ne!(field.position(target).unwrap(), before[0].0, "{id}: hold never cleared");
    }
    if bixie_flee_ms > 0 {
        assert!(out.replies.contains(&animation(BUZZUZ, 3369, false)), "{id}: no fear");
        game.tick_shared_motion(&mut field, &players, now + 250, 250).unwrap();
        assert_ne!(field.position(BUZZUZ).unwrap(), before[0].0, "{id}: no flight");
    }
}

#[test]
fn every_release_prop_strike_and_decoy_works_from_the_item_bar() {
    let dir = scratch::Scratch::new("targeted-consumables");
    let root = dir.path();
    content_copy::copy_release(root);
    let effects = Effects::load(root).unwrap();
    let props = Catalogue::load(root).unwrap();
    let targeted = effects.rows().iter().filter(|row| matches!(row.effect,
        EffectKind::PlacedCake { .. } | EffectKind::Strike { .. } | EffectKind::ThugawugDecoy {}
    ));
    let grants: Vec<_> = targeted.clone().map(|row| (row.definition, 1 + u32::from(row.single_use))).collect();
    let mut game = Gameplay::load(root, None).unwrap();
    let mut bag = Inventory::load(root, Some(game.inventory_state().clone())).unwrap();
    bag.grant_bundle(0, &grants).unwrap();
    game.adopt_trade_inventory(bag.state().clone()).unwrap();
    let field = game.take_shared_fields().unwrap();
    game.initialize_world(&PLAYER, 0).unwrap();
    game.handle_in_world(&field_battle_fixture::switch_job(43), &PLAYER, 100).unwrap();
    let mut totals = [0; 3];
    let mut now = 60_000;
    for row in targeted {
        match row.effect {
            EffectKind::PlacedCake { .. } => {
                place(&mut game, row, &props, now);
                totals[0] += 1;
            }
            EffectKind::Strike { .. } | EffectKind::ThugawugDecoy {} => {
                // Reset the shared population, not the release content, between casts.
                battle(&mut game, row, field.clone(), now);
                totals[if matches!(row.effect, EffectKind::Strike { .. }) { 1 } else { 2 }] += 1;
            }
            _ => unreachable!(),
        }
        now += 20_000;
    }
    assert_eq!(totals, [34, 22, 1]);
}
