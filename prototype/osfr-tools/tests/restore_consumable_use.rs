//! Exercise the release inventory, bar and gameplay clock, not just effect-table lookup.
#[path = "common/content_copy.rs"]
mod content_copy;
#[path = "support/scratch.rs"]
mod scratch;

use osfr_tools::{
    character_store::CharacterState,
    gameplay::{Gameplay, Outcome},
    inventory::Inventory,
    item_bar::{EffectKind, Effects, use_wire::{self, ImmediateActivation, Target}},
};

const PLAYER: CharacterState = CharacterState {
    guid: 1001,
    zone_id: 0,
    position: [-1904.883, -39.7098, 412.6024],
    rotation: [0., 0., 1.],
};

fn send(game: &mut Gameplay, packet: &[u8], at: u64) -> Outcome {
    game.handle_in_world(packet, &PLAYER, at).unwrap()
}

fn held(game: &Gameplay, id: i32) -> u32 {
    game.inventory_state().items.iter().find(|item| item.id == id)
        .map_or(0, |item| item.spendable() - item.consumed_count)
}

fn resource(out: &Outcome, sub: u8) -> Option<u32> {
    out.replies.iter().rev().find(|p| p.starts_with(&[38, 0, sub, 0]))
        .map(|p| u32::from_le_bytes(p[4..8].try_into().unwrap()))
}

#[test]
fn personal_health_potions_heal_the_drinker_with_mongo_selected() {
    let scratch = scratch::Scratch::new("ring-potions");
    let root = scratch.path();
    content_copy::copy_release(root);
    let mut game = Gameplay::load(root, None).unwrap();
    let mut player = CharacterState { position: [-1898.61, -43.63, 473.92], ..PLAYER };
    game.handle_in_world(&[26, 0, 13, 0, 43, 0, 0, 0], &player, 100).unwrap();
    game.initialize_world(&player, 200).unwrap();
    let mut bag = Inventory::load(root, Some(game.inventory_state().clone())).unwrap();
    let mut ids = Vec::new();
    for def in [3021, 2591, 77417] {
        ids.push(bag.grant(0, def, 2).unwrap().granted[0].0);
    }
    game.adopt_trade_inventory(bag.state().clone()).unwrap();
    for (slot, &id) in ids.iter().enumerate() {
        let assign = use_wire::encode_item_action_bar_assign(slot as i32, id);
        game.handle_in_world(&assign, &player, 300).unwrap();
    }
    let gate = [&[26, 0, 8, 0][..], &100_000_124_000_u64.to_le_bytes(), &[0]].concat();
    let screen = game.handle_in_world(&gate, &player, 500).unwrap();
    let details = screen.replies.iter().find(|p| p.starts_with(&[41, 0, 114, 0])).unwrap();
    let go = [&[41, 0, 108, 0][..], &details[4..12], &[0; 8]].concat();
    let zone = game.handle_in_world(&go, &player, 600).unwrap().zoning.unwrap();
    player.zone_id = zone.zone_id;
    player.position = zone.position;
    game.initialize_world(&player, 1000).unwrap();
    let max = game.startup_health().unwrap().1;
    game.receive_arena_damage(max * 4 / 5, 1200).unwrap();
    let hurt = game.startup_health().unwrap().0;
    for (slot, id) in ids.into_iter().enumerate() {
        let mut run = game.clone();
        let before = held(&run, id);
        let press = |guid| use_wire::encode_client_request_start_ability(2, slot as i32, Target::Guid(guid));
        let foreign = run.handle_in_world(&press(999), &player, 1220).unwrap();
        assert!(!foreign.changed && held(&run, id) == before);
        let cast = press(100_000_124_001);
        let used = run.handle_in_world(&cast, &player, 1250).unwrap();
        assert!(used.changed && used.group_heal.is_none());
        assert_eq!(held(&run, id), before - 1);
        let replay = run.handle_in_world(&cast, &player, 1300).unwrap();
        assert!(!replay.changed);
        assert_eq!(held(&run, id), before - 1);
        // Compare to an undosed run so passive regeneration can't hide a missed dose.
        let mut control = game.clone();
        for sec in 1..=5 {
            let time = 1250 + sec * 1000;
            let step = run.tick(&player, time).unwrap();
            control.tick(&player, time).unwrap();
            let undosed = control.startup_health().unwrap().0;
            let gain = if slot == 0 { max * 2 / 100 + max * 48 * sec as u32 / 500 } else { max * 15 * sec as u32 / 100 };
            let expected = (undosed + gain).min(max);
            assert!(expected > hurt);
            assert_eq!(resource(&step, 1), Some(expected), "slot {slot}, second {sec}");
            assert_eq!(run.startup_health().unwrap().0, expected);
        }
    }
}

#[test]
fn all_release_restores_reach_the_hud_and_spend_only_on_success() {
    let scratch = scratch::Scratch::new("release-restores");
    let root = scratch.path();
    content_copy::copy_release(root);
    let effects = Effects::load(root).unwrap();
    let mut base = Gameplay::load(root, None).unwrap();
    base.take_shared_fields();
    base.initialize_world(&PLAYER, 0).unwrap();
    let bag = Inventory::load(root, Some(base.inventory_state().clone())).unwrap();
    let (_, max) = base.startup_health().unwrap();
    base.receive_field_damage(max * 4 / 5, 900, true).unwrap();
    let (hurt, _) = base.startup_health().unwrap();
    assert!(hurt > 0 && hurt < max / 2);
    let hide = use_wire::encode_client_request_start_ability(1, 0, Target::Guid(PLAYER.guid));
    assert_eq!(resource(&send(&mut base, &hide, 1000), 13), Some(75));
    let cast = use_wire::encode_client_request_start_ability(2, 0, Target::Guid(PLAYER.guid));
    let mut totals = [0, 0];
    for row in effects.rows() {
        let (hp, energy, instant, duration, shared) = match row.effect {
            EffectKind::Heal { percent, instant_percent, over_ms } => {
                totals[0] += 1;
                (percent, 0, instant_percent, over_ms, false)
            }
            EffectKind::Restore { health_percent, energy_percent, instant_percent, over_ms, shared, .. } => {
                totals[1] += 1;
                (health_percent, energy_percent, instant_percent, over_ms, shared)
            }
            _ => continue,
        };
        let def = row.definition;
        let mut bag = bag.clone();
        let qty = if bag.trade_flags(def).unwrap().1 == Some(1) { 1 } else { 2 };
        let id = bag.grant(0, def, qty).unwrap().granted[0].0;
        let confirm = use_wire::encode_immediate_activation(ImmediateActivation::Use, id);
        for bar in [false, true] {
            let mut game = base.clone();
            game.adopt_trade_inventory(bag.state().clone()).unwrap();
            let before = held(&game, id);
            let request = if bar {
                send(&mut game, &use_wire::encode_item_action_bar_assign(0, id), 1050);
                cast.as_slice()
            } else {
                let check = use_wire::encode_immediate_activation(ImmediateActivation::Check, id);
                let prompt = send(&mut game, &check, 1050);
                assert!(prompt.replies.iter().any(|p| p.starts_with(&[38, 0, 30, 0])), "{def}: no dialog");
                confirm.as_slice()
            };
            assert_eq!(held(&game, id), before);
            let used = send(&mut game, request, 1100);
            let left = before - u32::from(row.single_use);
            assert_eq!(held(&game, id), left, "{def} bar={bar}");
            assert_eq!(used.group_heal.is_some(), shared, "{def}: group scope");
            let now = |amount: u32| if duration == 0 { amount } else { instant.min(amount) };
            let first = hurt + max * now(hp) / 100;
            assert_eq!(game.startup_health().unwrap().0, first.min(max), "{def}");
            if now(hp) > 0 { assert_eq!(resource(&used, 1), Some(first.min(max)), "{def}"); }
            if now(energy) > 0 { assert_eq!(resource(&used, 13), Some((75 + now(energy)).min(100)), "{def}"); }
            let replay = send(&mut game, request, 1150);
            assert!(!replay.changed && replay.group_heal.is_none(), "{def}: replay");
            assert_eq!(held(&game, id), left);
            if duration > 0 {
                // The first scheduled tick precedes idle regeneration. Check the real HUD,
                // then drain all remaining steps, including a delayed gateway tick.
                let step = game.tick(&PLAYER, 2100).unwrap();
                if hp > 0 {
                    assert!(resource(&step, 1).is_some_and(|v| v > first), "{def}: missing health tick");
                }
                if energy > 0 {
                    assert!(resource(&step, 13).is_some_and(|v| v > 75 + now(energy) + 4), "{def}: only regen");
                }
                let end = game.tick(&PLAYER, 1100 + duration).unwrap();
                if hp > 0 {
                    let after = game.startup_health().unwrap().0;
                    assert_eq!(resource(&end, 1), Some(after), "{def}");
                    assert!(after + (duration / 1000) as u32 >= (hurt + max * hp / 100).min(max), "{def}: incomplete heal");
                }
            }
        }
    }
    assert_eq!(totals, [4, 29]);
}
