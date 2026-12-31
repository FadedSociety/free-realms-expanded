//! Freestyle weapon keys, after bundle splitting and the normal combat budget.
//! A player-to-player spray is never an NPC attack or a change to the target's outfit.
use super::*;
use osfr_tools::encounter::wire;
use osfr_tools::gameplay::farm_spray::{RANGE, Spray};
use osfr_tools::item_bar::use_wire::{self, Target};
use osfr_tools::world::InstanceKind;

pub(super) fn route(
    owner: &mut Session,
    inner: &[u8],
    world: &mut SharedWorld,
    membership: &World,
    sessions: &mut SessionMap,
    now_ms: u64,
) -> bool {
    let Some(request) = use_wire::decode_client_request_start_ability(inner).filter(|r| r.bar == 1) else {
        return false;
    };
    let Some(spray) = owner.gateway.gameplay().and_then(|game| game.farm_spray(request.slot)) else {
        return false;
    };
    let caster = owner.character_guid;
    let target = match (request.slot, request.target) {
        // (R) The client's no-target form may use its already selected player (26/19).
        // Never infer a recipient from proximity or redirect an explicit NPC target.
        (0, Target::Guid(id)) if id == 0 || id == caster => owner.radial.menu_target(),
        (0, Target::Guid(id)) => Some(id),
        (1, Target::Guid(id)) if id == 0 || id == caster => Some(caster),
        _ => None,
    };
    if !target.is_some_and(|guid| cast(owner, guid, spray, world, membership, sessions, now_ms).is_some()) {
        send(owner, &osfr_tools::abilities::unsupported_cast_failure());
    }
    true
}

/// A live, ready, visible player. Registry membership alone is insufficient during zoning.
fn participant<'a>(
    session: &Session,
    guid: u64,
    world: &'a SharedWorld,
    membership: &World,
) -> Option<&'a osfr_tools::players::PlayerSession> {
    let player = world.players.get(session.id)?;
    let location = membership.player_location(guid)?;
    (session.plays(guid, false)
        && session.gateway.is_world_loaded()
        && session.gateway.state().guid == guid
        && player.character_guid == guid
        && world.active_sessions.get(&guid) == Some(&session.id)
        && world.joined.contains(&session.id)
        && location.ready && location.instance_id == player.zone.world_instance_id().ok()?
        && !world.players.is_hidden(guid)
        && !world.players.has_temporary_model(session.id)
        && player.presentation.temporary_model == 0 && player.presentation.scale == 1.0
        && session.gateway.gameplay()?.allows_farm_spray()).then_some(player)
}

fn cast(
    owner: &mut Session,
    guid: u64,
    spray: Spray,
    world: &mut SharedWorld,
    membership: &World,
    sessions: &mut SessionMap,
    now_ms: u64,
) -> Option<()> {
    let caster = owner.character_guid;
    let actor = participant(owner, caster, world, membership)?;
    let instance = membership.instance(actor.zone.world_instance_id().ok()?)?;
    if !matches!(instance.kind, InstanceKind::Public | InstanceKind::House { .. } | InstanceKind::Party { .. })
        || !owner.gateway.gameplay()?.farm_spray_ready(now_ms)
    {
        return None;
    }
    let (target, player) = if guid == caster {
        (&mut *owner, actor)
    } else {
        if !world.players.knows_character(owner.id, guid) || world.social.ignores_either(caster, guid) {
            return None;
        }
        let key = world.session_keys.get(world.active_sessions.get(&guid)?)?;
        let target = sessions.get_mut(key)?;
        let player = participant(target, guid, world, membership)?;
        let distance_squared = actor.position.iter().zip(player.position)
            .map(|(a, b)| (a - b).powi(2)).sum::<f32>();
        if player.zone != actor.zone || !distance_squared.is_finite() || distance_squared > RANGE * RANGE {
            return None;
        }
        (target, player)
    };

    // Only the live effect and the AddPc snapshot change. Cancellation, expiry and
    // disconnect follow the same paths as a transformation candy on this player.
    let id = target.id;
    let game = target.gateway.gameplay_mut()?;
    let effect = game.apply_consumable_effect(guid, player.position, spray.effect, now_ms).ok()?;
    world.players.set_consumable_visual(id, game.consumable_effects().visual());
    owner.gateway.gameplay_mut()?.note_farm_spray(now_ms);
    send(owner, &wire::cast(caster, caster, spray.ability));
    let motion = osfr_tools::farming::action_animation(caster, spray.animation);
    send(owner, &motion);
    let motions = world.ride_fanout(owner.id, &[motion]);
    let personal = effect.replies.iter().map(|packet| Delivery { recipient: id, bytes: wrap_application(packet) });
    let visuals = world.ride_fanout(id, &effect.nearby);
    let sees = |viewer, actor| world.players.knows_character(viewer, actor);
    for delivery in motions.into_iter().filter(|d| sees(d.recipient, caster))
        .chain(personal)
        .chain(visuals.into_iter().filter(|d| sees(d.recipient, guid)))
    {
        if let Err(error) = delivery::queue_delivery(owner, sessions, world, delivery) {
            event(json!({"event":"farm_spray_send_refused", "reason":error.to_string()}));
        }
    }
    Some(())
}

fn send(session: &mut Session, inner: &[u8]) {
    if let Err(error) = session.queue_shared_message(&wrap_application(inner)) {
        Server::refuse_field_delivery(session, error);
    }
}

#[cfg(test)]
#[path = "../../../tests/common/content_copy.rs"]
mod content_copy;

#[cfg(test)]
mod tests {
    use super::super::tests::test_support::{self, Scratch, Table, msg};
    use super::{Gateway, Gameplay, Target, content_copy, use_wire};
    use osfr_tools::consumable_effects::{
        encode_remove_temporary_appearance, encode_temporary_appearance, encode_update_scale,
    };
    use osfr_tools::inventory::{ITEM_ABILITY_BASE, Inventory};

    fn press(slot: i32, guid: u64) -> Vec<u8> {
        use_wire::encode_client_request_start_ability(1, slot, Target::Guid(guid))
    }

    fn word(packet: &[u8], at: usize) -> i32 {
        i32::from_le_bytes(packet[at..at + 4].try_into().unwrap())
    }

    fn has(replies: &[Vec<u8>], main: u8, sub: u8) -> bool {
        replies.iter().any(|packet| packet.starts_with(&[main, 0, sub, 0]))
    }

    fn tick_player(table: &mut Table, index: usize, now: u64) -> Vec<Vec<u8>> {
        let key = table.keys[index];
        let server = &mut table.server;
        let mut session = server.sessions.remove(&key).unwrap();
        session.tick(&server.options, now, &mut server.world, &mut server.membership, &mut server.sessions).unwrap();
        server.sessions.insert(key, session);
        table.drain(index, now)
    }

    #[test]
    fn farm_spray_equipped_keys_affect_only_the_chosen_player_until_expiry_or_strip() {
        if !test_support::bin_test_target("farm_spray") {
            return;
        }
        let scratch = Scratch::new("farm-spray");
        let reference = test_support::options(scratch.state()).reference;
        if !reference.join("manifest.json").is_file() {
            eprintln!("skip: the private gateway reference is absent");
            return;
        }
        let content = scratch.path().join("content");
        content_copy::copy_release(&content);
        let mut players = Vec::new();
        let mut instances = Vec::new();
        for (index, dx) in [0.0, 1.0, 30.0].into_iter().enumerate() {
            let mut at = Gateway::reference_state(&reference).unwrap();
            at.guid = index as u64 + 1;
            at.zone_id = 0;
            at.position = [-1383.2769 + dx, -29.53867, 214.16885];
            let mut game = Gameplay::load(&content, None).unwrap();
            game.initialize_world(&at, 0).unwrap();
            let mut saved = game.state();
            let profile = saved.profiles.as_mut().unwrap();
            profile.unlocked.insert(1);
            profile.active = 1;
            if index == 0 {
                let mut bag = Inventory::load(&content, Some(saved.inventory)).unwrap();
                for definition in 910370..=910373 {
                    bag.grant(0, definition, 1).unwrap();
                    instances.push(bag.state().items.iter().find(|i| i.definition_id == definition).unwrap().id);
                }
                saved.inventory = bag.state().clone();
            } else if index == 1 {
                let mut bag = Inventory::load(&content, Some(saved.inventory)).unwrap();
                bag.grant(0, 910373, 1).unwrap();
                bag.equip_owned_definition(910373, 1).unwrap();
                saved.inventory = bag.state().clone();
            }
            players.push((at, saved));
        }
        let mut table = Table::new(scratch, &content, &reference, &players).unwrap();
        table.tick(1_000);
        let viewer = table.server.sessions[&table.keys[0]].id;
        let original_bar = table.seen[0].iter().rposition(|p| p.starts_with(&[36, 0, 5, 0]) && word(p, 4) == 1)
            .expect("Adventurer toolbar at login");
        let snapshot = |t: &Table| t.server.sessions[&t.keys[1]].gateway.snapshot().gameplay.unwrap();
        let look = |t: &Table| {
            let p = t.server.world.players.presentation_of(viewer, 2).unwrap();
            (p.scale, p.temporary_model)
        };
        let equip = |t: &mut Table, index: usize, now| {
            t.send(0, &msg(42, 3, &[instances[index], 1, 7]), now)
        };

        // A shop tooltip resolves before ownership, but bar presses cannot equip an item.
        let rain = ITEM_ABILITY_BASE + 2 * 910372 + 1;
        let info = table.send(2, &msg(36, 12, &[rain]), 1_010);
        assert!(info.iter().any(|p| p.starts_with(&[36, 0, 13, 0]) && word(p, 10) == 436977));
        assert!(!has(&table.send(2, &press(1, 3), 1_020), 38, 16));
        assert!(!has(&table.send(0, &press(0, 2), 1_030), 36, 3));
        let bar = equip(&mut table, 2, 1_100);
        let keys = bar.iter().find(|p| p.starts_with(&[36, 0, 5, 0])).unwrap();
        assert_eq!((word(keys, 16), word(keys, 57)), (rain - 1, rain));
        assert!(bar.iter().any(|p| p.starts_with(&[36, 0, 13, 0]) && word(p, 10) == 436337));

        // No self-Spray, remote Rain, NPC hit, or out-of-reach player. A miss doesn't spend the cast.
        for request in [press(0, 1), press(1, 2), press(0, 100_000_033_110), press(0, 3)] {
            assert!(has(&table.send(0, &request, 1_200), 36, 1));
        }
        assert_eq!(look(&table), (1.0, 0));
        let before = snapshot(&table);
        let receipt = table.send(0, &press(0, 2), 1_300);
        let zombie = encode_temporary_appearance(71, 2);
        let water = osfr_tools::farming::action_animation(1, 3_900_004);
        assert!(has(&receipt, 36, 3) && receipt.contains(&water));
        assert!(receipt.contains(&zombie) && !has(&receipt, 38, 16));
        let affected = table.drain(1, 1_301);
        assert!(affected.contains(&zombie) && has(&affected, 38, 16));
        assert!(affected.contains(&water));
        assert_eq!(look(&table), (1.0, 71));
        assert_eq!(before, snapshot(&table), "a spray is never a save edit");
        assert!(has(&table.send(1, &press(1, 0), 1_350), 36, 1));
        assert_eq!(look(&table), (1.0, 71), "Spider Rain cannot overwrite a live zombie");

        // Changing the weapon cannot bypass the caster's cooldown. The recipient alone
        // ticks away the effect; observers and the next AddPc must then see the base look.
        equip(&mut table, 3, 1_400);
        assert!(has(&table.send(0, &press(1, 0), 1_500), 36, 1));
        let reverted = encode_remove_temporary_appearance(2);
        assert!(tick_player(&mut table, 1, 31_000).contains(&reverted));
        assert!(table.drain(0, 31_001).contains(&reverted));
        assert_eq!(look(&table), (1.0, 0));

        let spider = table.send(0, &press(1, 0), 32_000);
        assert!(spider.contains(&encode_temporary_appearance(412, 1)));
        let tag = spider.iter().find(|p| p.starts_with(&[38, 0, 16, 0])).unwrap();
        let cancel = table.send(0, &msg(35, 33, &[word(tag, 4)]), 32_100);
        assert!(cancel.contains(&encode_remove_temporary_appearance(1)));
        assert_eq!(look(&table), (1.0, 0));

        // The radial also selects a player for a no-target key press.
        equip(&mut table, 0, 62_000);
        let mut select = msg(26, 19, &[]);
        select.extend(1_u64.to_le_bytes());
        select.extend(2_u64.to_le_bytes());
        assert!(has(&table.send(0, &select, 62_010), 26, 9));
        assert!(has(&table.send(0, &press(0, 0), 62_020), 36, 3));
        assert!(look(&table).0 > 1.0);
        equip(&mut table, 1, 62_100);
        assert!(has(&table.send(1, &press(1, 0), 62_200), 36, 1));
        assert!(tick_player(&mut table, 1, 92_100).contains(&encode_update_scale(2, 1.0)));
        let again = table.send(0, &press(0, 2), 92_200);
        assert!(has(&again, 36, 3) && again.contains(&water));
        assert!(look(&table).0 < 1.0);
        let off = table.send(0, &msg(42, 2, &[7, 1]), 92_300);
        assert!(off.contains(&table.seen[0][original_bar]), "removing the sprayer restores the original job keys");
        assert!(tick_player(&mut table, 1, 122_000).contains(&encode_update_scale(2, 1.0)));
        assert!(!has(&table.send(0, &press(0, 2), 122_100), 36, 3));
        assert_eq!(look(&table), (1.0, 0));
    }
}
