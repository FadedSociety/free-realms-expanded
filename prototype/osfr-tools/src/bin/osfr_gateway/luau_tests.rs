//! A public Luau is paid for on the wire, not by installing a run in the test.
use super::*;
use osfr_tools::{
    npc_interaction::{MerchantBuyRequestV2, NpcAction, NpcInteraction, decode_merchant_list_66_42, encode_merchant_buy_66_43},
    world_events::{WorldEvents, luau},
};
#[path = "../../../tests/common/adventurer.rs"]
mod adventurer;
#[path = "../../../tests/common/gateway_vendor.rs"]
mod packets;
#[path = "../../../tests/common/luau_content.rs"]
mod luau_content;

// The 66/5 that installs a display pack spans several reliable fragments.
fn received(server: &mut Server, key: SessionKey, at: u64) -> Vec<Vec<u8>> {
    let session = server.sessions.get_mut(&key).unwrap();
    super::super::f120_fishing_hour_reconnect::drain(session, at, true).into_iter()
        .filter(|p| p.starts_with(&[5, 0, 1])).map(|p| {
            assert_eq!(u32::from_le_bytes(p[3..7].try_into().unwrap()) as usize, p.len() - 7);
            p[7..].to_vec()
        }).collect()
}

fn send(server: &mut Server, key: SessionKey, inner: &[u8], at: u64)
    -> Result<Vec<Vec<u8>>, Box<dyn std::error::Error>>
{
    let mut session = server.sessions.remove(&key).unwrap();
    let result = session.dispatch_message(&wrap_application(inner), &server.options, at,
        &mut server.world, &mut server.membership, &mut server.sessions, None);
    server.sessions.insert(key, session);
    result?;
    Ok(received(server, key, at))
}

#[test]
fn luau_checkout_commit_draw_order_merchant_replay_and_expiry() {
    if !super::super::tests::test_support::bin_test_target("luau")
        || !super::super::t020_group_routing::fixtures_present() { return; }
    let (mut server, keys, scratch) = super::super::t020_group_routing::server_rig("luau");
    let package = luau_content::Package::new("luau-session");
    server.options.content = Some(package.0.clone());
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let mut service = NpcInteraction::load(&data.join("npcs"), &data.join("stores.json")).unwrap();
    let site = luau::SITES[2];
    let host = site.host();
    let (_, near) = service.location(host).unwrap();
    let (_, far) = service.location(luau::SITES[1].host()).unwrap();
    let option = service.interact(host, 0, near, None).unwrap().options.into_iter()
        .find(|row| row.action == NpcAction::Shop).unwrap().id;
    let manifest = json::read(&server.options.reference.join("manifest.json"));
    for (&key, at) in keys.iter().zip([near, near, far]) {
        load_world_view(&mut server, key, at, manifest["client_version"].as_str().unwrap());
        register_pose(&mut server, key, at);
    }
    let [buyer, friend, away] = keys;
    let gateway = &mut server.sessions.get_mut(&buyer).unwrap().gateway;
    let mut state = gateway.gameplay().unwrap().state();
    state.inventory.coins = 60_000;
    let wallet = state.sc_wallet.get_or_insert_with(Default::default);
    wallet.balance = 500;
    wallet.welcomed = true;
    gateway.enable_gameplay(&package.0, Some(state)).unwrap();
    let mut identity = adventurer::identity(&package.0);
    identity.gender = 1;
    identity.guid = gateway.state().guid;
    gateway.set_identity(identity).unwrap();
    let snapshot = |server: &Server| server.sessions[&buyer].gateway.gameplay().unwrap().state();
    let initial = snapshot(&server);
    let click = packets::interact(host);
    send(&mut server, buyer, &click, 2000).unwrap();
    let window = send(&mut server, buyer, &packets::select(host, option as u32), 2001).unwrap();
    let row = window.iter().find_map(|p| osfr_tools::npc_interaction::decode_coin_merchant_list_165_10(p).ok()).unwrap();
    assert_eq!(row.entries.len(), 1);
    assert_eq!((row.entries[0].item_id, row.entries[0].icon_id), (910231, 4869));
    let ticket = packets::coin_buy_packet(host, row.fields[0], luau::TICKET, 1);
    for (merchant, count) in [(0, 1), (host, 2), (luau::SITES[0].host(), 1)] {
        let invalid = packets::coin_buy_packet(merchant, row.fields[0], luau::TICKET, count);
        send(&mut server, buyer, &invalid, 2010).unwrap();
        assert_eq!(snapshot(&server).inventory.coins, 60_000);
    }
    // The alternate merchant opcode is subject to the same price and one pending activation.
    let player = server.sessions[&buyer].gateway.state().clone();
    let mut alternate = server.sessions[&buyer].gateway.gameplay().unwrap().clone();
    let events = &server.world.world_events;
    let access = events.luau_access(server.sessions[&buyer].id, luau::PUBLIC, 2011);
    alternate.lend_luaus(events.parties(), access);
    let mut low = alternate.clone();
    let mut bag = low.inventory_state().clone();
    bag.coins = 19_999;
    low.adopt_trade_inventory(bag.clone()).unwrap();
    let other_buy = packets::vendor_buy_packet(200, luau::TICKET, 1);
    low.handle_in_world(&other_buy, &player, 2011).unwrap();
    assert_eq!(low.inventory_state(), &bag);
    assert!(low.take_luau().is_none());
    alternate.handle_in_world(&other_buy, &player, 2012).unwrap();
    alternate.handle_in_world(&other_buy, &player, 2013).unwrap();
    assert_eq!(alternate.inventory_state().coins, 40_000);
    assert_eq!(alternate.take_luau(), Some(site));
    assert!(alternate.take_luau().is_none());
    // A failed save must not create a free party, nor consume the merchant window.
    let block = scratch.join("not-a-directory");
    fs::write(&block, b"block").unwrap();
    let saved = std::mem::replace(&mut server.sessions.get_mut(&buyer).unwrap().state_path, block.join("save"));
    let refused = send(&mut server, buyer, &ticket, 2020).unwrap_err();
    assert!(refused.is::<io::Error>(), "expected a disk write refusal: {refused}");
    assert_eq!(snapshot(&server).inventory.coins, 60_000);
    assert_eq!(server.world.world_events.parties().run(site), 0);
    server.sessions.get_mut(&buyer).unwrap().state_path = saved;
    let start = 2100;
    let paid = send(&mut server, buyer, &ticket, start).unwrap();
    assert_eq!(packets::completions(&paid)[0].result, 1);
    let after = snapshot(&server);
    assert_eq!(after.inventory.coins, 40_000);
    assert_eq!(after.inventory.items, initial.inventory.items);
    let run = server.world.world_events.parties().run(site);
    assert_ne!(run, 0);
    let tick = |s: &mut Server, at| {
        world_event_routing::tick(&mut s.world, &mut s.sessions, at, at);
        keys.map(|key| received(s, key, at))
    };
    let [local, other, remote] = tick(&mut server, start);
    let spawned = |packets: &[Vec<u8>]| packets.iter().filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok())
        .filter(|actor| WorldEvents::is_event_guid(actor.actor_id)).collect::<Vec<_>>();
    let scene = spawned(&local);
    assert_eq!(scene.len(), 31);
    assert_eq!(spawned(&other).len(), scene.len());
    assert!(remote.is_empty());
    assert_eq!(scene.iter().map(|a| a.model_id).take(9).collect::<Vec<_>>(),
        [1797, 1795, 1811, 1791, 1792, 1796, 1812, 1793, 1782]);
    assert_eq!(scene.iter().filter(|a| a.model_id == 1783).count(), 6);
    assert_eq!(scene.iter().filter(|a| a.model_id == 1785).count(), 16);
    assert_eq!(local.iter().filter(|p| p.starts_with(&[35, 0, 10, 0])).count(), 8);
    send(&mut server, buyer, &ticket, 2200).unwrap();
    assert_eq!(snapshot(&server).inventory.coins, 40_000);
    assert_eq!(server.world.world_events.parties().run(site), run);
    // Select another outfit first. Opening an SC window triggers a wallet
    // request, which replaces the client's store before the buyer clicks Buy.
    let open = |server: &mut Server, index: usize, now| {
        let guid = scene[index].actor_id;
        let window = send(server, buyer, &packets::interact(guid), now).unwrap();
        let list = window.iter().find_map(|p| decode_merchant_list_66_42(p).ok()).unwrap();
        let [row] = list.group.entries.as_slice() else { panic!("expected one outfit") };
        let [stamp, _, _, low, high, _, _] = list.group.fields;
        assert_eq!(u64::from(low) | (u64::from(high) << 32), guid);
        assert_eq!(row.item_id, 910232 + index as u32);
        [low, high, stamp]
    };
    let stale = open(&mut server, 0, 2290);
    let current = open(&mut server, 2, 2300);
    let refresh = send(&mut server, buyer, &[66, 0, 10, 0], 2301).unwrap();
    let store = refresh.iter().find(|p| p.starts_with(&[66, 0, 5, 0])).unwrap();
    for sku in 910232u32..=910239 {
        let key = (u64::from(sku) * 0x1_0000_0001).to_le_bytes();
        assert_eq!(store.windows(8).filter(|w| *w == key).count(), 1, "missing or duplicate pack {sku}");
    }
    let mut details = vec![66, 0, 27, 0];
    for n in [1u32, 1, 910234, 0] { details.extend(n.to_le_bytes()); }
    let definitions = send(&mut server, buyer, &details, 2302).unwrap();
    assert!(definitions.iter().any(|p| p.starts_with(&[35, 0, 37, 0])));
    assert!(definitions.iter().any(|p| p.starts_with(&[66, 0, 28, 0]) && p[12..16] == 910234u32.to_le_bytes()));
    let buy = |context, sku, tracking| encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
        initial_dwords: [sku, 1], context_dwords: context, context_bytes: b"en_US".to_vec(),
        trailing_dwords: [0, 0, tracking],
    }).unwrap();
    send(&mut server, buyer, &buy(stale, 910232, 2999), 2303).unwrap();
    assert_eq!(snapshot(&server).sc_wallet.unwrap().balance, 500);
    let order = buy(current, 910234, 3000);
    // The film's shop gives the member discount. Apply it before the realm's price scale.
    let game = server.sessions[&buyer].gateway.gameplay().unwrap();
    let mut member = game.clone();
    let mut outside = game.clone();
    let player = server.sessions[&buyer].gateway.state().clone();
    let events = &server.world.world_events;
    let viewer = server.sessions[&buyer].id;
    outside.lend_luaus(events.parties(), events.luau_access(viewer, ZoneInstance { zone_id: 0, instance_id: 1 }, 2350));
    outside.handle_in_world(&order, &player, 2350).unwrap();
    assert_eq!(outside.state().sc_wallet.unwrap().balance, 500);
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};
    member.set_game_rules(GameRuleSet::new(MembershipState::new(true, None), RulePolicy::default()));
    member.lend_luaus(events.parties(), events.luau_access(viewer, luau::PUBLIC, 2350));
    member.handle_in_world(&order, &player, 2350).unwrap();
    assert_eq!(member.state().sc_wallet.unwrap().balance, 433);
    send(&mut server, buyer, &order, 2400).unwrap();
    let dressed = snapshot(&server);
    assert_eq!(dressed.sc_wallet.as_ref().unwrap().balance, 425);
    for id in [15714, 15732, 15717, 15719, 15731, 15718] {
        assert_eq!(packets::count_definition(&dressed.inventory, id), packets::count_definition(&initial.inventory, id) + 1);
    }
    send(&mut server, buyer, &order, 2500).unwrap();
    assert_eq!(snapshot(&server).sc_wallet, dressed.sc_wallet);
    register_pose(&mut server, friend, far);
    register_pose(&mut server, away, near);
    let [_, gone, late] = tick(&mut server, start + luau::DURATION_MS - 1);
    assert_eq!(spawned(&late).len(), scene.len());
    let removed = |ps: &[Vec<u8>]| ps.iter().filter(|p| p.starts_with(&[35, 0, 3, 0])).count();
    assert_eq!(removed(&gone), scene.len());
    let [expired, _, last] = tick(&mut server, start + luau::DURATION_MS);
    assert_eq!(removed(&expired), scene.len());
    assert_eq!(removed(&last), scene.len());
    assert_eq!(server.world.world_events.parties().run(site), 0);
    send(&mut server, buyer, &buy(current, 910234, 3001), start + luau::DURATION_MS + 1).unwrap();
    assert_eq!(snapshot(&server).sc_wallet, dressed.sc_wallet);
    drop(server);
    fs::remove_dir_all(scratch).unwrap();
}
