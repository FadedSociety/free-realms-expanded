//! Use every timed consumable from an owned release stack. The other rows
//! (potions, throws, decoys and placed props) have different effect paths.
#[path = "common/content_copy.rs"]
mod content_copy;
#[allow(dead_code)]
#[path = "../src/bin/osfr_gateway/fishing_fixtures.rs"]
mod fishing;
#[path = "support/fishing_packets.rs"]
mod fishing_packets;
#[allow(dead_code)]
#[path = "../src/restoration/piece_056.rs"]
mod wire;
#[path = "support/scratch.rs"]
mod scratch;

use osfr_tools::{
    character_store::CharacterState,
    consumable_effects::{
        Boosted, COMBAT_STATS, FISHING_LUCK, encode_stat, encode_temporary_appearance,
        encode_update_scale,
    },
    fishing_service::{FISHERMAN_PROFILE, FishingSpots},
    gameplay::{Gameplay, Outcome},
    inventory::Inventory,
    item_bar::{Effect, EffectKind, Effects, use_wire::{self, ImmediateActivation, Target}},
};

const NOW: u64 = 10_000;
const SELVI: u64 = 9_000_000_194;
const PEER: u64 = 2;

fn send(game: &mut Gameplay, at: &CharacterState, packet: &[u8], time: u64) -> Outcome {
    game.handle_in_world(packet, at, time).unwrap()
}

fn start_fishing(game: &mut Gameplay, at: &mut CharacterState, label: u32) {
    let menu = send(game, at, &fishing::npc(8, SELVI, None), 2_000);
    let option = fishing::fish_option(&menu.replies, label).expect("Go fish! at Rainbow Lake");
    let trip = send(game, at, &fishing::npc(10, SELVI, Some(option)), 3_000);
    let scene = trip.scene_zoning.expect("enter Rainbow Lake");
    at.zone_id = scene.id as u32;
    at.position = scene.position[..3].try_into().unwrap();
    let loaded = game.initialize_world(at, 4_000).unwrap();
    let offer = loaded.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
    let instance = i32::from_le_bytes(offer[3..7].try_into().unwrap());
    let go = send(game, at, &fishing_packets::lifecycle(5, instance), 5_000);
    assert!(go.replies.iter().any(|p| p.starts_with(&[41, 0, 2])));
    assert_eq!(game.active_profile(), Some(FISHERMAN_PROFILE));
}

fn held(game: &Gameplay, id: i32) -> u32 {
    game.inventory_state().items.iter().find(|i| i.id == id)
        .map_or(0, |i| i.spendable() - i.consumed_count)
}

fn use_owned(game: &mut Gameplay, at: &CharacterState, row: &Effect, id: i32) -> Outcome {
    let def = row.definition;
    let before = held(game, id);
    let check = use_wire::encode_immediate_activation(ImmediateActivation::Check, id);
    let confirm = use_wire::encode_immediate_activation(ImmediateActivation::Use, id);
    let cast;
    let request = if matches!(row.effect, EffectKind::Burst { at_target: true, .. }) {
        let bind = use_wire::encode_item_action_bar_assign(0, id);
        send(game, at, &bind, NOW - 1);
        cast = use_wire::encode_client_request_start_ability(2, 0, Target::Guid(PEER));
        assert_eq!(game.aimed_party_target(&cast, at.guid), Some(PEER), "{def}");
        cast.as_slice()
    } else {
        let prompt = send(game, at, &check, NOW - 1);
        let expected = use_wire::encode_immediate_activation_check(
            id, 0, 0, row.name_id, row.description_id, true,
        );
        assert!(prompt.replies.contains(&expected), "{def}: no use confirmation");
        confirm.as_slice()
    };
    assert_eq!(held(game, id), before, "{def}: spent before activation");
    let used = send(game, at, request, NOW);
    let left = before - u32::from(row.single_use);
    assert_eq!(held(game, id), left, "{def}: wrong spend");
    assert!(!row.single_use || used.changed, "{def}: unsaved spend");
    assert!(used.group_heal.is_none(), "{def}: personal effect leaked to group");
    let effects = game.consumable_effects().clone();
    let again = send(game, at, request, NOW + 1);
    assert!(!again.changed && again.nearby.is_empty(), "{def}: repeated use");
    if left > 0 {
        let denied = send(game, at, &check, NOW + 2);
        assert!(!denied.replies.iter().any(|p| p.starts_with(&[38, 0, 30, 0])), "{def}: no recast");
    }
    assert_eq!(held(game, id), left, "{def}: repeated spend");
    assert_eq!(game.consumable_effects(), &effects, "{def}: replayed effect");
    used
}

fn both(out: &Outcome, packet: &[u8], def: i32) {
    for list in [&out.replies, &out.nearby] {
        assert_eq!(list.iter().filter(|p| p.as_slice() == packet).count(), 1, "{def}: {packet:?}");
    }
}

fn resource(out: &Outcome, sub: u8, def: i32) -> (u32, u32) {
    let p = out.replies.iter().rev().find(|p| p.starts_with(&[38, 0, sub, 0]))
        .unwrap_or_else(|| panic!("{def}: no 38/{sub}"));
    assert!(!out.nearby.contains(p), "{def}: private resource update");
    (u32::from_le_bytes(p[4..8].try_into().unwrap()), u32::from_le_bytes(p[8..12].try_into().unwrap()))
}

fn verify(game: &mut Gameplay, at: &CharacterState, row: &Effect, used: &Outcome, base_hp: u32) {
    let def = row.definition;
    let guid = at.guid;
    let (duration, icon) = match row.effect {
        EffectKind::Aura { duration_ms, icon_id, .. }
        | EffectKind::Transform { duration_ms, icon_id, .. }
        | EffectKind::Scale { duration_ms, icon_id, .. }
        | EffectKind::Stat { duration_ms, icon_id, .. }
        | EffectKind::NinjaVarnish { duration_ms, icon_id, .. }
        | EffectKind::Boost { duration_ms, icon_id, .. } => (duration_ms, icon_id),
        EffectKind::Burst { duration_ms, .. } => (duration_ms, 0),
        _ => panic!("{def}: expected timed effect"),
    };
    let end = NOW + duration;
    let mut tags = used.replies.iter().filter_map(|p| wire::decode_add_effect_tag(p).ok());
    let tag = if matches!(row.effect, EffectKind::Burst { .. }) {
        None
    } else {
        let (id, tag) = tags.next().unwrap_or_else(|| panic!("{def}: no buff"));
        assert_eq!((tag.name_id(), tag.icon_id(), tag.duration_seconds()),
            (row.name_id, icon, duration.div_ceil(1_000) as i32), "{def}");
        Some(id)
    };
    assert!(tags.next().is_none(), "{def}: unexpected buff");
    let mut world = None;
    match row.effect {
        EffectKind::Transform { model_id, poof_effect_id, .. } => {
            both(used, &wire::encode_play_composite_effect(guid, poof_effect_id, at.position), def);
            both(used, &encode_temporary_appearance(model_id, guid), def);
            assert_eq!(game.consumable_effects().visual().temporary_model, model_id, "{def}");
        }
        EffectKind::Scale { scale, .. } => {
            both(used, &encode_update_scale(guid, scale), def);
            assert_eq!(game.consumable_effects().visual().scale, scale, "{def}");
        }
        EffectKind::NinjaVarnish { poof_effect_id, .. } => {
            both(used, &wire::encode_play_composite_effect(guid, poof_effect_id, at.position), def);
            assert_eq!(game.field_participant(at).unwrap().ninja_concealment_until, end, "{def}");
        }
        EffectKind::Aura { composite_effect_id, .. } | EffectKind::Burst { composite_effect_id, .. } => {
            let delayed;
            let out = if let EffectKind::Aura { delay_ms, .. } = row.effect && delay_ms > 0 {
                assert!(game.consumable_effects().visual().auras.is_empty(), "{def}: early aura");
                delayed = game.tick(at, NOW + delay_ms).unwrap();
                &delayed
            } else { used };
            let target = if matches!(row.effect, EffectKind::Burst { at_target: true, .. }) { PEER } else { guid };
            let fx = out.replies.iter().filter_map(|p| wire::decode_add_composite_effect(p).ok())
                .find(|fx| fx.composite_effect_id == composite_effect_id)
                .unwrap_or_else(|| panic!("{def}: missing composite {composite_effect_id}"));
            both(out, &wire::encode_add_composite_effect(target, fx.tag_id, composite_effect_id, guid), def);
            world = Some((target, fx.tag_id));
        }
        EffectKind::Boost { raises, percent, .. } => {
            let boost = game.consumable_effects().boost();
            match raises {
                Boosted::Stars => assert_eq!((boost.stars(100), boost.coins(100)), (100 + percent, 100), "{def}"),
                Boosted::Coins => assert_eq!((boost.stars(100), boost.coins(100)), (100, 100 + percent), "{def}"),
                Boosted::Speed => {
                    let run = Gameplay::speed_modifiers(Some(game)).buff_multiplier;
                    assert!((run - 1.0 - percent as f32 / 100.0).abs() < 1e-5, "{def}: {run}");
                }
            }
        }
        EffectKind::Stat { stat_id, value, .. } if COMBAT_STATS.contains(&stat_id) => {
            assert_eq!(game.consumable_effects().combat_buff(), Some((stat_id, value, end)), "{def}");
            let actor = game.field_participant(at).unwrap();
            match stat_id {
                1 => {
                    let max = base_hp + value as u32;
                    assert_eq!((actor.health, actor.max_health), (max, max), "{def}");
                    assert_eq!(resource(used, 1, def), (max, max), "{def}");
                }
                5 => {
                    let max = 100 + value as u32;
                    assert_eq!(resource(used, 13, def), (max, max), "{def}");
                    // Adventurer's Hide costs 25. A cast at the deadline before
                    // the next tick and its regen must both use the original cap.
                    let mut caster = game.clone();
                    let hide = use_wire::encode_client_request_start_ability(1, 0, Target::Guid(guid));
                    let cast = send(&mut caster, at, &hide, end);
                    assert_eq!(resource(&cast, 13, def), (75, 100), "{def}");
                    let refill = caster.tick(at, end + 1_000).unwrap();
                    assert_eq!(resource(&refill, 13, def), (79, 100), "{def}");
                }
                18 => assert!((actor.mitigation - (1.0 - value as f32 / 100.0)).abs() < 1e-6, "{def}"),
                14 => assert!(!used.replies.contains(&encode_stat(guid, stat_id, value)),
                    "{def}: attack percentage replaced absolute weapon damage"),
                _ => panic!("{def}: unknown combat stat"),
            }
        }
        EffectKind::Stat { stat_id, value, .. } => {
            let stat = encode_stat(guid, stat_id, value);
            assert!(used.replies.contains(&stat) && !used.nearby.contains(&stat), "{def}: {stat_id}");
            assert_eq!(game.consumable_effects().has_lure(), stat_id == FISHING_LUCK, "{def}");
        }
        _ => panic!("{def}: no verification for {:?}", row.effect),
    }
    let ended = game.tick(at, end).unwrap();
    if let Some(tag) = tag {
        assert!(ended.replies.contains(&wire::encode_remove_effect_tag(tag)), "{def}: no expiry");
    }
    if let Some((target, tag)) = world {
        both(&ended, &wire::encode_remove_composite_effect(target, tag), def);
    }
    match row.effect {
        EffectKind::Stat { stat_id: 1, .. } => {
            assert_eq!(resource(&ended, 1, def), (base_hp, base_hp), "{def}");
            assert_eq!(game.startup_health(), Some((base_hp, base_hp)), "{def}");
        }
        EffectKind::Stat { stat_id: 5, .. } => assert_eq!(resource(&ended, 13, def), (100, 100), "{def}"),
        EffectKind::Stat { stat_id, .. } if !COMBAT_STATS.contains(&stat_id) => {
            assert!(ended.replies.contains(&encode_stat(guid, stat_id, 0)), "{def}: stat stayed live");
        }
        _ => {}
    }
}

#[test]
fn every_release_effect_activates_once_from_inventory_and_expires() {
    let scratch = scratch::Scratch::new("consumable-use");
    let root = scratch.path();
    content_copy::copy_release(root);
    let effects = Effects::load(root).unwrap();
    let label = FishingSpots::load(root).unwrap().unwrap().menu_string_id();
    let mut base = Gameplay::load(root, None).unwrap();
    base.set_event_clock(Some(1_783_382_400_000));
    let player = CharacterState {
        guid: 1,
        zone_id: 0,
        position: base.npc_table().unwrap().actor_position(SELVI).unwrap(),
        rotation: [0., 0., 1.],
    };
    base.initialize_world(&player, 0).unwrap();
    let base_hp = base.startup_health().unwrap().1;
    let inventory = Inventory::load(root, Some(base.inventory_state().clone())).unwrap();
    let mut counts = [0; 7];
    for row in effects.rows() {
        let index = match row.effect {
            EffectKind::Transform { .. } => 0,
            EffectKind::Aura { .. } => 1,
            EffectKind::Stat { .. } => 2,
            EffectKind::Burst { .. } => 3,
            EffectKind::Boost { .. } => 4,
            EffectKind::Scale { .. } => 5,
            EffectKind::NinjaVarnish { .. } => 6,
            EffectKind::Heal { .. } | EffectKind::Restore { .. } | EffectKind::Strike { .. }
            | EffectKind::PlacedCake { .. } | EffectKind::ThugawugDecoy {} => continue,
        };
        let def = row.definition;
        let mut game = base.clone();
        let mut at = player.clone();
        let mut bag = inventory.clone();
        let qty = if bag.trade_flags(def).unwrap().1 == Some(1) { 1 } else { 2 };
        let grant = bag.grant(0, def, qty).unwrap_or_else(|e| panic!("{def}: {e}"));
        let id = grant.granted[0].0;
        game.adopt_trade_inventory(bag.state().clone()).unwrap();
        if matches!(row.effect, EffectKind::Stat { stat_id: FISHING_LUCK, .. }) {
            let check = use_wire::encode_immediate_activation(ImmediateActivation::Check, id);
            let no = send(&mut game, &at, &check, 1_000);
            assert!(no.replies.iter().any(|p| String::from_utf8_lossy(p).contains("while you are fishing")), "{def}");
            assert_eq!(held(&game, id), qty, "{def}: spent before fishing");
            start_fishing(&mut game, &mut at, label);
        }
        let used = use_owned(&mut game, &at, row, id);
        verify(&mut game, &at, row, &used, base_hp);
        counts[index] += 1;
    }
    assert_eq!(counts, [142, 63, 62, 47, 15, 6, 1]);
}

#[test]
fn combat_food_cannot_spend_for_a_cosmetic_tag_without_an_encounter() {
    // The release overlay alone has the items but no encounters.json.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut game = Gameplay::load(&root, None).unwrap();
    let at = CharacterState { guid: 1, zone_id: 0, position: [0.; 3], rotation: [0., 0., 1.] };
    let mut bag = Inventory::load(&root, Some(game.inventory_state().clone())).unwrap();
    let id = bag.grant(0, 1146, 1).unwrap().granted[0].0;
    game.adopt_trade_inventory(bag.state().clone()).unwrap();
    let check = use_wire::encode_immediate_activation(ImmediateActivation::Check, id);
    let refused = send(&mut game, &at, &check, 100);
    assert!(refused.replies.iter().any(|p| String::from_utf8_lossy(p).contains("Combat boosts")));
    send(&mut game, &at, &use_wire::encode_item_action_bar_assign(0, id), 200);
    let cast = use_wire::encode_client_request_start_ability(2, 0, Target::Guid(at.guid));
    let failed = send(&mut game, &at, &cast, 300);
    assert!(failed.replies.iter().any(|p| p.starts_with(&[36, 0, 1, 0])));
    assert_eq!(held(&game, id), 1);
    assert!(game.consumable_effects().combat_buff().is_none());
}
