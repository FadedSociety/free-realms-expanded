//! T557: the gateway side of `osfr_tools::placed_cakes`. A committed cake press puts the cake in
//! the shared world at the placer's registry pose and shows it to every session near it; a
//! committed click on a live cake rolls an outcome for the clicker and applies it through the
//! consumable effect stack; every tick despawns old cakes and plays the boss cakes' animations
//! for the sessions near each one. The rules (the roll, the window, the lifetime) live in the
//! library; this finds poses and recipients and queues packets.
//!
//! Item-bar props follow nearby viewers; venue cakes already arrive with the party snapshot.
//! A refused click is silent. The cap and the cake table are `placed_cakes.json`'s.
use super::*;
use osfr_tools::placed_cakes::{Action, Catalogue, Click, PlacedCakes, Placement};

/// The world's live cakes and the table they are placed from. Session-only: never saved.
#[derive(Clone, Debug, Default)]
pub(super) struct Cakes {
    pub(super) table: Catalogue,
    /// PB3: a party venue places its cakes here too (`party_routing`), so clicks reach them.
    pub(super) live: PlacedCakes,
}

/// `placed_cakes.json` from the NPC content set `Gameplay::load` binds (the item bar reads the
/// same file). No content means no cakes: nothing can name one.
pub(super) fn load(options: &Options) -> io::Result<Cakes> {
    let Some(dir) = options.content.as_deref() else {
        return Ok(Cakes::default());
    };
    let table = Catalogue::load(&osfr_tools::content::npc_content(dir))?;
    Ok(Cakes {
        live: PlacedCakes::new(table.max_live()),
        table,
    })
}

/// Queue one inner packet on `session`; a queue that refuses is logged and skips only it.
fn send(session: &mut Session, inner: &[u8]) -> bool {
    if let Err(error) = session.queue_shared_message(&wrap_application(inner)) {
        event(json!({
            "event": "cake_send_refused",
            "session": session.id.0,
            "reason": error.to_string()
        }));
        return false;
    }
    true
}

/// An aimed spray or throw must not consume an item for a stale or unknown actor.
pub(super) fn refuse_unseen_target(
    owner: &mut Session,
    inner: &[u8],
    world: &SharedWorld,
    now_ms: u64,
) -> bool {
    let Some(target) = owner.gateway.gameplay()
        .and_then(|game| game.aimed_party_target(inner, owner.character_guid))
    else {
        return false;
    };
    let knows = |guid| world.players.presentation_of(owner.id, guid).is_some();
    if let Some(player) = world.players.get(owner.id)
        && (knows(target)
            || owner.known_npcs.contains(&target)
            || world.cakes.live.visible_to(target, owner.id, player.zone, now_ms)
            || world.boomboxes.visible_to(target, owner.id, player.zone, now_ms)
            || world.pets.iter().any(|(&guid, pet)| pet.actor_guid == target && knows(guid))
            || world.rides.iter().any(|(&guid, ride)| ride.actor_guid == target && knows(guid)))
    {
        return false;
    }
    send(owner, &osfr_tools::abilities::unsupported_cast_failure());
    true
}

/// The session `id`: the one being dispatched (it is not in `sessions`) or a stored one.
fn session_of<'a>(
    owner: &'a mut Session,
    sessions: &'a mut SessionMap,
    world: &SharedWorld,
    id: SessionId,
) -> Option<&'a mut Session> {
    if owner.id == id {
        return Some(owner);
    }
    world
        .session_keys
        .get(&id)
        .and_then(|key| sessions.get_mut(key))
}

/// `owner`'s zone instance and position in the registry, never a packet's.
fn pose(owner: &Session, world: &SharedWorld) -> Option<(ZoneInstance, [f32; 3], f32)> {
    let player = world.players.get(owner.id);
    let player = player.filter(|_| world.joined.contains(&owner.id))?;
    Some((player.zone, player.position, player.heading))
}

pub(super) enum Staged {
    Place(i32),
    Display(ZoneInstance, Placement),
    Click(Click),
}

/// Inventory and companion changes belong to the clicker's normal save/queue transaction.
/// A refused grant, full bag or failed save must not burn the shared click window.
pub(super) fn stage(
    owner: &mut Session,
    gateway: &mut Gateway,
    outcome: &mut GatewayOutcome,
    world: &SharedWorld,
    now_ms: u64,
) -> Result<Option<Staged>, ()> {
    match outcome.shared_cake.take() {
        None => Ok(None),
        Some(Action::Place { row }) => Ok(Some(Staged::Place(row))),
        Some(Action::Click { guid }) => Ok(stage_click(owner, gateway, outcome, world, now_ms, guid)),
        Some(Action::PlaceOnce { row }) => {
            // A display spends a stack unit. Discard the whole staged request on refusal:
            // cancelling just the recast would lose the item and credit a use objective.
            let placement = pose(owner, world).zip(world.cakes.table.get(row))
                .and_then(|((zone, at, heading), prop)| {
                    let display = world.cakes.live
                        .prepare(prop, owner.character_guid, zone, at, heading, now_ms).ok()?;
                    Some(Staged::Display(zone, display))
                });
            if placement.is_none() {
                send(owner, &osfr_tools::abilities::unsupported_cast_failure());
                return Err(());
            }
            Ok(placement)
        }
    }
}

fn stage_click(
    owner: &Session,
    gateway: &mut Gateway,
    outcome: &mut GatewayOutcome,
    world: &SharedWorld,
    now_ms: u64,
    guid: u64,
) -> Option<Staged> {
    let (zone, at, _) = pose(owner, world)?;
    if !world.cakes.live.visible_to(guid, owner.id, zone, now_ms) {
        return None;
    }
    let who = owner.character_guid;
    let click = world.cakes.live.click(guid, who, zone, at, now_ms).ok()?;
    let game = gateway.gameplay_mut()?;
    let out = match game.take_placed_reward(who, at, click.reward, now_ms) {
        Ok(out) => out,
        Err(reason) => {
            outcome.replies.push(wrap_application(&osfr_tools::chat::system(reason)));
            return None;
        }
    };
    outcome.state_changed |= out.changed;
    outcome.gameplay_changed |= out.changed;
    outcome.replies.extend(out.replies.iter().map(|p| wrap_application(p)));
    outcome.nearby.extend(out.nearby);
    Some(Staged::Click(click))
}

/// A committed press or click. Everything here answers to the one session that acted; no error
/// reaches another session.
pub(super) fn apply(
    owner: &mut Session,
    sessions: &mut SessionMap,
    world: &mut SharedWorld,
    now_ms: u64,
    action: Option<Staged>,
) {
    match action {
        None => {}
        Some(Staged::Place(row)) => place(owner, sessions, world, now_ms, row),
        Some(Staged::Display(zone, display)) => {
            let placed = world.cakes.live.commit_place(display);
            show(owner, sessions, world, zone, placed);
        }
        Some(Staged::Click(click)) => world.cakes.live.commit_click(click),
    }
}

/// The press was committed and its recast stamped; a place the world cannot take (the cap, a
/// placer outside the registry) takes the recast back and answers with the bar's refusal.
fn place(
    owner: &mut Session,
    sessions: &mut SessionMap,
    world: &mut SharedWorld,
    now_ms: u64,
    row: i32,
) {
    let cake = world.cakes.table.get(row).cloned();
    let at = pose(owner, world).zip(cake);
    let placed = at.and_then(|((zone, at, heading), cake)| {
        let placer = owner.character_guid;
        let placed = world
            .cakes
            .live
            .place(&cake, placer, zone, at, heading, now_ms);
        placed.ok().map(|placed| (zone, placed))
    });
    let Some((zone, placed)) = placed else {
        let refused = owner
            .gateway
            .gameplay_mut()
            .map(|game| game.refuse_cake_place(row, now_ms));
        for packet in refused.and_then(Result::ok).unwrap_or_default() {
            send(owner, &packet);
        }
        return;
    };
    show(owner, sessions, world, zone, placed);
}

fn show(
    owner: &mut Session,
    sessions: &mut SessionMap,
    world: &mut SharedWorld,
    zone: ZoneInstance,
    placed: osfr_tools::placed_cakes::Placed,
) {
    let mut viewers = world.players.nearby_sessions(zone, placed.position);
    viewers.retain(|&id| {
        let Some(session) = session_of(owner, sessions, world, id) else { return false };
        if !send(session, &placed.spawn[0]) {
            return false;
        }
        for packet in &placed.spawn[1..] {
            send(session, packet);
        }
        true
    });
    world.cakes.live.track(placed, viewers);
}

/// Once per simulation tick. With no live cake the library returns at once.
pub(super) fn tick(world: &mut SharedWorld, sessions: &mut SessionMap, now_ms: u64) {
    let mut deliver = |id, packet: &[u8]| {
        world.session_keys.get(&id)
            .and_then(|key| sessions.get_mut(key))
            .is_some_and(|session| send(session, packet))
    };
    world.cakes.live.sync_views(&world.players, now_ms, &mut deliver);
    for (zone, at, packets) in world.cakes.live.tick(now_ms) {
        for id in world.players.nearby_sessions(zone, at) {
            for packet in &packets {
                deliver(id, packet);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_support::Rig;
    use super::*;
    use osfr_tools::item_bar::use_wire::NEVER_CAST_SENTINEL;
    use osfr_tools::npc_interaction::NpcInteractRequest;
    use osfr_tools::placed_cakes::{self, is_cake};

    const BOSS: i32 = 7974;
    /// The bundled files the rig's content directory needs for a cake: the item rows and the table.
    const FILES: [&str; 2] = ["consumables.json", "placed_cakes.json"];
    const RELEASE: [&str; 4] = [
        FILES[0],
        FILES[1],
        "../release/item-table.json",
        "../release/item-table-supplement.json",
    ];
    /// The boss cake's four outcomes (`placed_cakes.json`): models 2055, 1944, 1702 and (B1) 22.
    const BOSSES: [i32; 4] = [2055, 1944, 1702, 22];
    const CLICKER: u64 = 2;

    /// The owner holds the boss cake on bar slot 0, and the world has the table the startup
    /// load builds from the same content directory.
    fn rig(tag: &str) -> Option<Rig> {
        let mut rig = Rig::with_files(tag, BOSS, &FILES)?;
        rig.scene.world.cakes = load(&rig.options).unwrap();
        Some(rig)
    }

    /// The inner packets of a drained batch.
    fn inners(messages: &[Vec<u8>]) -> Vec<&[u8]> {
        messages.iter().filter_map(|m| m.get(7..)).collect()
    }

    fn sub(inner: &[u8]) -> u16 {
        u16::from_le_bytes([inner[2], inner[3]])
    }

    fn guid_at(inner: &[u8], at: usize) -> u64 {
        u64::from_le_bytes(inner[at..at + 8].try_into().unwrap())
    }

    /// The packets about a placed cake, as `(subtype, inner)`: AddNpc 35/2, its cursor entry
    /// 35/12, a composite effect 35/16 or an animation 35/8 naming a cake, and a removal 35/3.
    fn about_cake(messages: &[Vec<u8>]) -> Vec<(u16, Vec<u8>)> {
        let cake = |inner: &&[u8]| {
            if !inner.starts_with(&[35, 0]) || inner.len() < 16 {
                return false;
            }
            let at = match sub(inner) {
                2 | 16 | 8 => 4,
                12 => 8,
                3 => 6,
                _ => return false,
            };
            is_cake(guid_at(inner, at))
        };
        let mut found = inners(messages);
        found.retain(cake);
        found.into_iter().map(|p| (sub(p), p.to_vec())).collect()
    }

    fn subs(packets: &[(u16, Vec<u8>)]) -> Vec<u16> {
        packets.iter().map(|(sub, _)| *sub).collect()
    }

    /// The composite effect id of a 35/16 (client reader `008e5f50`; the writer puts it at 20).
    fn effect_id(inner: &[u8]) -> i32 {
        i32::from_le_bytes(inner[20..24].try_into().unwrap())
    }

    /// The `(model, guid)` of each 35/14 temporary appearance (reader `008d6890`).
    fn models(messages: &[Vec<u8>]) -> Vec<(i32, u64)> {
        let mut found = inners(messages);
        found.retain(|p| p.starts_with(&[35, 0, 14, 0]) && p.len() >= 16);
        let model = |p: &[u8]| i32::from_le_bytes(p[4..8].try_into().unwrap());
        found
            .into_iter()
            .map(|p| (model(p), guid_at(p, 8)))
            .collect()
    }

    fn count_of(messages: &[Vec<u8>], main: u8, sub: u8) -> usize {
        let mut found = inners(messages);
        found.retain(|p| p.starts_with(&[main, 0, sub, 0]));
        found.len()
    }

    fn click(guid: u64) -> Vec<u8> {
        NpcInteractRequest {
            target: guid,
            trailing_flag: false,
        }
        .encode()
    }

    /// The live cake's guid, from the placer's own AddNpc.
    fn cake_guid(placer: &[Vec<u8>]) -> u64 {
        let spawned = about_cake(placer);
        guid_at(&spawned.iter().find(|(sub, _)| *sub == 2).unwrap().1, 4)
    }

    #[test]
    fn frx123_a_pet_trial_follows_without_adoption_or_a_second_active_pet() {
        for (item, model) in [(4828, 2151), (9114, 1018)] {
            let Some(mut rig) = Rig::with_files("trial", item, &FILES) else { return };
            rig.scene.world.cakes = load(&rig.options).unwrap();
            let before = rig.scene.session.gateway.gameplay().unwrap().pets_document();
            let guid = cake_guid(&rig.press(3_000));
            let spawned = rig.exchange(&click(guid), 4_000);
            let trial = rig.scene.session.gateway.pet_view().unwrap();
            assert_eq!(trial.model_id, model);
            assert!(inners(&spawned).contains(&trial.spawn_packet().unwrap().as_slice()));
            assert_eq!(count_of(&spawned, 38, 16), 0);
            assert_eq!(rig.scene.session.gateway.gameplay().unwrap().pets_document(), before);
            let live = rig.scene.world.cakes.live.clone();
            let again = rig.exchange(&click(guid), 9_000);
            assert_eq!(count_of(&again, 35, 2), 0);
            assert_eq!(rig.scene.world.cakes.live, live, "a refusal must not close the window");
            rig.scene.tick(&rig.options, 303_999);
            assert!(rig.scene.session.gateway.pet_view().is_some());
            rig.drain_owner(303_999);
            rig.scene.tick(&rig.options, 304_000);
            let ended = rig.drain_owner(304_000);
            let remove = osfr_tools::pets::pet_removal_packet(trial.actor_guid);
            assert!(inners(&ended).contains(&remove.as_slice()));
            assert!(rig.scene.session.gateway.pet_view().is_none());
            assert_eq!(rig.count(item), Some(1));
            assert_eq!(rig.scene.session.gateway.gameplay().unwrap().pets_document(), before);
        }
    }

    #[test]
    fn frx123_dispenser_retries_a_failed_save_and_grants_just_one_per_window() {
        let Some(mut rig) = Rig::with_files("snow-machine", 76643, &RELEASE) else { return };
        rig.scene.world.cakes = load(&rig.options).unwrap();
        let guid = cake_guid(&rig.press(3_000));
        let before = rig.saved();
        let live = rig.scene.world.cakes.live.clone();
        rig.scene.break_next_save(&rig.options.state);
        let err = rig.scene.send(&rig.options, &click(guid), 4_000).unwrap_err();
        assert!(err.contains("os error"), "{err}");
        assert!(rig.drain_owner(4_000).is_empty());
        assert_eq!(rig.saved(), before);
        assert_eq!(rig.scene.world.cakes.live, live);
        rig.scene.repair_save(&rig.options.state);
        let total = |rig: &Rig| rig.count(76628).unwrap_or(0) + rig.count(76629).unwrap_or(0);
        let got = rig.exchange(&click(guid), 4_001);
        assert_eq!(count_of(&got, 38, 2), 1);
        assert_eq!(total(&rig), 1);
        assert_eq!(rig.count(76643), Some(1));
        rig.exchange(&click(guid), 9_000);
        assert_eq!(total(&rig), 1);
        rig.exchange(&click(guid), 9_001);
        assert_eq!(total(&rig), 2);
    }

    #[test]
    fn sandscale_firework_spends_only_when_the_display_can_be_published() {
        let files = [FILES[0], FILES[1], "../release/item-table-supplement.json"];
        let Some(mut rig) = Rig::with_files("cactus-firework", 38825, &files) else { return };
        rig.scene.world.cakes = load(&rig.options).unwrap();
        let before = rig.saved();
        let live = std::mem::take(&mut rig.scene.world.cakes.live);
        let refused = rig.press(3_000);
        assert_eq!(count_of(&refused, 36, 1), 1);
        assert!(about_cake(&refused).is_empty());
        assert_eq!(rig.saved(), before);

        rig.scene.world.cakes.live = live;
        let viewer = rig.viewer(2, 2.0);
        let owner = rig.press(3_001);
        assert_eq!(rig.count(38825), None);
        assert_eq!(count_of(&owner, 38, 4), 1);
        let display = about_cake(&owner);
        assert_eq!(subs(&display), [2]);
        assert_eq!(about_cake(&rig.drain(viewer, 3_001)), display);
    }

    #[test]
    fn frx276_full_bag_does_not_spend_the_dispenser_window_or_mint_a_hidden_reward() {
        use osfr_tools::inventory::BAG_STACKS;

        let Some(mut rig) = Rig::with_files("full-dispenser", 76643, &RELEASE) else { return };
        rig.scene.world.cakes = load(&rig.options).unwrap();
        let near = rig.player(2, CLICKER, 2.0);
        let game = rig.scene.session.gateway.gameplay_mut().unwrap();
        let mut bag = game.inventory_state().clone();
        let unit = bag.items.iter().find(|item| item.id == rig.instance).unwrap().clone();
        for _ in bag.bag_stacks()..BAG_STACKS {
            let next = bag.next_instance_id.unwrap();
            bag.items.push(osfr_tools::inventory::InventoryItem {
                id: i32::try_from(next).unwrap(),
                ..unit.clone()
            });
            bag.next_instance_id = Some(next + 1);
        }
        game.adopt_trade_inventory(bag).unwrap();
        let guid = cake_guid(&rig.press(3_000));
        rig.drain(near, 3_000);
        let before = rig.saved();
        let denied = rig.exchange(&click(guid), 4_000);
        let reason = b"Make room in your bag first.";
        assert!(denied.iter().any(|p| p.windows(reason.len()).any(|w| w == reason)));
        assert_eq!(rig.saved(), before);
        rig.send_as(near, &click(guid), 4_001).unwrap();
        assert_eq!(count_of(&rig.drain(near, 4_001), 38, 2), 1);
        rig.send_as(near, &click(guid), 4_002).unwrap();
        assert!(rig.drain(near, 4_002).is_empty());
        let game = rig.scene.sessions[&near].gateway.gameplay().unwrap();
        let balls = game.inventory_state().items.iter()
            .filter(|item| matches!(item.definition_id, 76628 | 76629))
            .map(|item| item.count).sum::<u32>();
        assert_eq!(balls, 1);
    }

    #[test]
    fn frx276_a_stored_slice_is_spent_once_and_its_effect_ends_after_one_minute() {
        let Some(mut rig) = Rig::with_files("stored-slice", 48104, &RELEASE) else { return };
        let near = rig.player(2, CLICKER, 2.0);
        rig.drain(near, 2_500);
        let first = rig.press(3_000);
        assert_eq!(count_of(&first, 38, 16), 1);
        assert_eq!(rig.count(48104), None);
        assert_eq!(models(&rig.drain(near, 3_000)), models(&first));
        assert_eq!(count_of(&rig.press(3_001), 38, 16), 0);
        rig.scene.tick(&rig.options, 62_999);
        assert_eq!(count_of(&rig.drain_owner(62_999), 38, 17), 0);
        rig.scene.tick(&rig.options, 63_000);
        assert_eq!(count_of(&rig.drain_owner(63_000), 38, 17), 1);
    }

    #[test]
    fn frx276_string_refuses_unseen_targets_without_spending_then_sprays_once() {
        use osfr_tools::item_bar::use_wire::{Target, encode_client_request_start_ability};

        let Some(mut rig) = Rig::with_files("aimed-string", 67962, &RELEASE) else { return };
        let near = rig.player(2, CLICKER, 2.0);
        let far = rig.viewer(3, 900.0);
        rig.drain_owner(2_500);
        rig.drain(near, 2_500);
        let aim = |guid| encode_client_request_start_ability(2, 0, Target::Guid(guid));
        let before = rig.saved();
        for target in [7_000_000_003, u64::MAX] {
            let denied = rig.exchange(&aim(target), 3_000);
            assert_eq!(count_of(&denied, 36, 1), 1);
            assert_eq!(rig.saved(), before);
        }
        let used = rig.exchange(&aim(CLICKER), 3_001);
        let seen = rig.drain(near, 3_001);
        for messages in [&used, &seen] {
            let beam = inners(messages).into_iter()
                .find(|p| p.starts_with(&[35, 0, 41, 0])).unwrap();
            assert_eq!(guid_at(beam, 4), CLICKER);
            assert_eq!(&beam[16..20], &15826_i32.to_le_bytes());
            assert_eq!(guid_at(beam, 20), rig.scene.session.character_guid);
        }
        assert_eq!(rig.count(67962), None);
        assert_eq!(count_of(&rig.drain(far, 3_001), 35, 41), 0);
        assert_eq!(count_of(&rig.exchange(&aim(CLICKER), 3_002), 35, 41), 0);
        rig.scene.tick(&rig.options, 8_001);
        assert_eq!(count_of(&rig.drain_owner(8_001), 35, 42), 1);
    }

    #[test]
    fn frx276_a_late_player_can_click_only_after_the_actor_arrives() {
        let Some(mut rig) = rig("late-click") else { return };
        let guid = cake_guid(&rig.press(3_000));
        let late = rig.player(2, CLICKER, 2.0);
        rig.drain(late, 3_100);
        rig.send_as(late, &click(guid), 3_200).unwrap();
        assert!(models(&rig.drain(late, 3_200)).is_empty());
        rig.tick(3_250);
        assert_eq!(subs(&about_cake(&rig.drain(late, 3_250))), [2, 12]);
        rig.send_as(late, &click(guid), 3_300).unwrap();
        assert_eq!(models(&rig.drain(late, 3_300)).len(), 1);
    }

    #[test]
    fn t557_a_press_shows_the_cake_to_the_placer_and_everyone_near_and_spends_nothing() {
        let Some(mut rig) = rig("t557-place") else {
            return;
        };
        let near = rig.player(2, CLICKER, 2.0);
        let far = rig.viewer(3, 900.0);
        let (saved, before) = (rig.saved(), rig.bar(2_100));
        rig.drain_owner(2_500);
        rig.drain(near, 2_500);

        let owner = rig.press(3_000);
        let neighbour = rig.drain(near, 3_000);
        for (who, got) in [("placer", &owner), ("neighbour", &neighbour)] {
            let cake = about_cake(got);
            // AddNpc, its cursor entry, then the two spawn effects of the boss cake.
            assert_eq!(subs(&cake), [2, 12, 16, 16], "{who}");
            assert_eq!(effect_id(&cake[2].1), 16372, "{who}");
            assert_eq!(effect_id(&cake[3].1), 16441, "{who}");
        }
        assert!(
            about_cake(&rig.drain(far, 3_000)).is_empty(),
            "out of range"
        );
        assert_eq!(count_of(&owner, 36, 1), 0, "no refusal");
        // The cake is not consumed and the item bar changed only by its recast.
        assert_eq!(rig.count(BOSS), Some(1));
        assert_eq!(rig.saved(), saved);
        assert_eq!(rig.scene.world.cakes.live.len(), 1);
        let after = rig.bar(3_100);
        assert_eq!(after.total_refresh_time, 60_000, "the cake row's recast");
        assert_ne!(after.cast_age_ms, before.cast_age_ms, "and it is running");

        // A press inside the recast is refused and changes nothing.
        let live = rig.scene.world.cakes.live.clone();
        let refused = rig.press(3_500);
        assert_eq!(count_of(&refused, 36, 1), 1);
        assert!(about_cake(&refused).is_empty());
        assert!(about_cake(&rig.drain(near, 3_500)).is_empty());
        assert_eq!(rig.scene.world.cakes.live, live);
        assert_eq!(rig.count(BOSS), Some(1));

        // Arrivals learn the same actor and cursor, without replaying the placement fireworks.
        let late = rig.viewer(4, 3.0);
        rig.tick(3_600);
        let show = about_cake(&rig.drain(late, 3_600));
        assert_eq!(show, about_cake(&owner)[..2]);
        rig.tick(3_650);
        assert!(about_cake(&rig.drain(late, 3_650)).is_empty());
        rig.move_viewer(late, 900.0);
        rig.tick(3_700);
        let gone = about_cake(&rig.drain(late, 3_700));
        assert_eq!(subs(&gone), [3]);
        assert_eq!(guid_at(&gone[0].1, 6), cake_guid(&owner));
        rig.move_viewer(late, 3.0);
        rig.tick(3_750);
        assert_eq!(about_cake(&rig.drain(late, 3_750)), show);
    }

    #[test]
    fn t557_a_neighbour_clicks_for_an_outcome_and_a_second_click_inside_five_seconds_does_nothing()
    {
        let Some(mut rig) = rig("t557-click") else {
            return;
        };
        let near = rig.player(2, CLICKER, 2.0);
        let owner = rig.press(3_000);
        let guid = cake_guid(&owner);
        rig.drain_owner(3_000);
        rig.drain(near, 3_000);

        rig.send_as(near, &click(guid), 4_000).unwrap();
        let got = rig.drain(near, 4_000);
        let first = models(&got);
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(
            BOSSES.contains(&first[0].0) && first[0].1 == CLICKER,
            "{first:?}"
        );
        // The poof on the clicker and the buff row, as for any transformation treat.
        let poof = inners(&got).into_iter().find(|p| {
            p.starts_with(&[35, 0, 16, 0]) && guid_at(p, 4) == CLICKER && effect_id(p) == 21
        });
        assert!(
            poof.is_some(),
            "the 35/16 poof (composite 21) on the clicker"
        );
        assert_eq!(count_of(&got, 38, 16), 1, "one buff row");
        // The placer sees the clicker change.
        assert_eq!(models(&rig.drain_owner(4_000)), first);

        // A second click inside the 5 s window: nothing is sent and nothing changes.
        let (effects, live) = (rig.effects(near), rig.scene.world.cakes.live.clone());
        rig.send_as(near, &click(guid), 8_999).unwrap();
        assert!(rig.drain(near, 8_999).is_empty());
        assert!(rig.drain_owner(8_999).is_empty());
        assert_eq!(rig.effects(near), effects);
        assert_eq!(rig.scene.world.cakes.live, live);

        // Once the window is over the roll excludes the last outcome, and a new transformation
        // replaces the live one.
        rig.send_as(near, &click(guid), 9_000).unwrap();
        let second = models(&rig.drain(near, 9_000));
        assert_eq!(second.len(), 1, "{second:?}");
        assert!(
            BOSSES.contains(&second[0].0) && second[0].0 != first[0].0,
            "{second:?}"
        );
    }

    #[test]
    fn t557_a_click_out_of_range_or_on_no_cake_is_silent_and_changes_nothing() {
        let Some(mut rig) = rig("t557-refused") else {
            return;
        };
        let near = rig.player(2, CLICKER, 2.0);
        let away = rig.player(3, 3, 40.0);
        let guid = cake_guid(&rig.press(3_000));
        rig.drain(near, 3_000);
        rig.drain(away, 3_000);
        let live = rig.scene.world.cakes.live.clone();
        let effects = rig.effects(away);

        // 40 m from the cake, a guid nobody placed, and a guid that is not a cake at all.
        for target in [guid, placed_cakes::GUID_TAG | 0x7fff, 1_234] {
            rig.send_as(away, &click(target), 4_000).unwrap();
            assert!(rig.drain(away, 4_000).is_empty(), "{target:x}");
        }
        assert_eq!(rig.scene.world.cakes.live, live);
        assert_eq!(rig.effects(away), effects);
        // The refused click did not use up the window: an in-range click at once works.
        rig.send_as(near, &click(guid), 4_001).unwrap();
        assert_eq!(models(&rig.drain(near, 4_001)).len(), 1);
    }

    #[test]
    fn t557_the_cake_goes_after_sixty_seconds_for_everyone_once_even_if_its_placer_left() {
        let Some(mut rig) = rig("t557-despawn") else {
            return;
        };
        let near = rig.player(2, CLICKER, 2.0);
        let owner = rig.press(3_000);
        let guid = cake_guid(&owner);
        rig.drain_owner(3_000);
        rig.drain(near, 3_000);
        // The one-shot animation may play on the way; the removal is the only 35/3.
        rig.tick(62_900);
        assert_eq!(count_of(&rig.drain(near, 62_900), 35, 3), 0, "not yet");
        rig.tick(63_000);
        for got in [rig.drain_owner(63_000), rig.drain(near, 63_000)] {
            let cake = about_cake(&got);
            let removed: Vec<_> = cake.iter().filter(|(s, _)| *s == 3).collect();
            assert_eq!(removed.len(), 1);
            assert_eq!(guid_at(&removed[0].1, 6), guid);
        }
        rig.tick(63_100);
        assert_eq!(count_of(&rig.drain(near, 63_100), 35, 3), 0, "only once");
        assert!(rig.scene.world.cakes.live.is_empty());

        // The placer logging out does not take the cake away: the neighbour still sees it go.
        rig.drain_owner(63_100);
        let guid = cake_guid(&rig.press(70_000));
        let id = rig.scene.session.id;
        rig.scene.world.leave_player(id);
        rig.drain(near, 70_000);
        rig.tick(130_000);
        let gone = about_cake(&rig.drain(near, 130_000));
        assert!(gone.iter().any(|(s, p)| *s == 3 && guid_at(p, 6) == guid));
    }

    #[test]
    fn t557_a_world_at_its_cap_refuses_the_place_and_the_recast_is_not_started() {
        let Some(mut rig) = rig("t557-full") else {
            return;
        };
        let near = rig.player(2, CLICKER, 2.0);
        let cap = rig.scene.world.cakes.live.clone();
        rig.scene.world.cakes.live = PlacedCakes::new(0);
        rig.drain_owner(2_500);
        rig.drain(near, 2_500);
        let saved = rig.saved();

        let refused = rig.press(3_000);
        assert_eq!(count_of(&refused, 36, 1), 1, "the bar's refusal");
        assert!(about_cake(&refused).is_empty());
        assert!(about_cake(&rig.drain(near, 3_000)).is_empty());
        assert_eq!(rig.saved(), saved);
        assert_eq!(rig.bar(3_050).cast_age_ms, NEVER_CAST_SENTINEL);
        // Canary: with room again the very next press places it.
        rig.scene.world.cakes.live = cap;
        let placed = rig.press(3_100);
        assert_eq!(subs(&about_cake(&placed)), [2, 12, 16, 16]);
    }
}
