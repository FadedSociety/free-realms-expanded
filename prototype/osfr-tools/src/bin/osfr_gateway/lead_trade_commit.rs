use super::tests::test_support::{self, Scratch};
use super::*;
use osfr_tools::inventory::InventoryState;
use osfr_tools::trade::{SettlementSide, TradeSettlement};

fn party(scratch: &Scratch, id: u64, guid: u64) -> Session {
    let options = test_support::options(scratch.state());
    let mut session = Session::new(
        SessionId(id),
        format!("127.0.0.1:{}", 20_000 + id).parse().unwrap(),
        SessionRequest {
            id: id as u32,
            crc_length: 3,
            buffer_size: 512,
        },
        &options,
        CRC_SEED,
        None,
        None,
    )
    .unwrap();
    let mut character = session.gateway.state().clone();
    character.guid = guid;
    session.state_path = scratch.path().join(format!("{guid}.json"));
    session.gateway = Box::new(load_gateway_from(&options, &session.state_path, character).unwrap());
    session.character_guid = guid;
    session.selected_character = true;
    session
}

fn with_coins(session: &mut Session, coins: u32) -> InventoryState {
    let mut state = session.gateway.inventory_state().unwrap().clone();
    state.coins = coins;
    session
        .gateway
        .adopt_trade_inventory(state.clone())
        .unwrap();
    state
}

/// A gives B 10 coins.
fn settlement(a: &InventoryState, b: &InventoryState) -> TradeSettlement {
    let side = |guid, before: &InventoryState, delta: i64| {
        let mut after = before.clone();
        after.coins = (i64::from(before.coins) + delta) as u32;
        SettlementSide {
            guid,
            before: before.clone(),
            after,
            gave: Vec::new(),
            received: Vec::new(),
        }
    };
    TradeSettlement {
        session_id: 7,
        sides: [side(101, a, -10), side(202, b, 10)],
    }
}

fn saved_coins(path: &Path) -> u64 {
    let document: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    document["gameplay"]["inventory"]["coins"].as_u64().unwrap()
}

fn leftovers(directory: &Path) -> Vec<String> {
    fs::read_dir(directory)
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("trade-"))
        .collect()
}

#[test]
fn a_settled_trade_moves_coins_in_both_saves_and_both_live_sessions() {
    if !super::tests::test_support::bin_test_target("lead-trade") {
        return;
    }
    let dir = Scratch::new("trade-ok");
    let mut a = party(&dir, 1, 101);
    let mut b = party(&dir, 2, 202);
    let before_a = with_coins(&mut a, 25);
    let before_b = with_coins(&mut b, 5);
    let key = SessionKey {
        peer: b.peer,
        connection_id: b.request.id,
    };
    let mut taken = vec![(key, b)];
    let deliveries = commit_trade_parties(&settlement(&before_a, &before_b), &mut a, &mut taken)
        .unwrap()
        .expect("a matching trade commits");
    assert_eq!(a.gateway.inventory_state().unwrap().coins, 15);
    assert_eq!(taken[0].1.gateway.inventory_state().unwrap().coins, 15);
    assert_eq!(saved_coins(&a.state_path), 15);
    assert_eq!(saved_coins(&taken[0].1.state_path), 15);
    // Each player is told their new balance (38/19); no journal is left behind.
    for id in [a.id, taken[0].1.id] {
        assert!(deliveries.iter().any(|delivery| delivery.recipient == id
            && delivery.bytes.windows(4).any(|w| w == [38, 0, 19, 0])));
    }
    assert!(
        leftovers(dir.path()).is_empty(),
        "{:?}",
        leftovers(dir.path())
    );
}

#[test]
fn a_stale_trade_moves_nothing_and_writes_nothing() {
    if !super::tests::test_support::bin_test_target("lead-trade") {
        return;
    }
    let dir = Scratch::new("trade-stale");
    let mut a = party(&dir, 3, 101);
    let mut b = party(&dir, 4, 202);
    let before_a = with_coins(&mut a, 25);
    let before_b = with_coins(&mut b, 5);
    // A spends coins after the offers were validated: the settlement is stale.
    with_coins(&mut a, 24);
    let saves =
        |a: &Session, b: &Session| [&a.state_path, &b.state_path].map(|path| fs::read(path).ok());
    let before_saves = saves(&a, &b);
    let key = SessionKey {
        peer: b.peer,
        connection_id: b.request.id,
    };
    let mut taken = vec![(key, b)];
    let result =
        commit_trade_parties(&settlement(&before_a, &before_b), &mut a, &mut taken).unwrap();
    assert!(result.is_none(), "a stale trade must be refused");
    assert_eq!(a.gateway.inventory_state().unwrap().coins, 24);
    assert_eq!(taken[0].1.gateway.inventory_state().unwrap().coins, 5);
    assert_eq!(saves(&a, &taken[0].1), before_saves);
    assert!(leftovers(dir.path()).is_empty());
    // Canary: the same settlement against the state it was made for does commit.
    with_coins(&mut a, 25);
    assert!(
        commit_trade_parties(&settlement(&before_a, &before_b), &mut a, &mut taken)
            .unwrap()
            .is_some()
    );
}

#[test]
fn an_interrupted_trade_is_finished_from_its_journal_at_start() {
    if !super::tests::test_support::bin_test_target("lead-trade") {
        return;
    }
    let dir = Scratch::new("trade-recover");
    let mut a = party(&dir, 5, 101);
    let mut b = party(&dir, 6, 202);
    with_coins(&mut a, 15);
    with_coins(&mut b, 15);
    // S17: A owns a pet, so its entry carries the roster; B's entry has none, which is the
    // pre-S17 journal shape and must still parse.
    let content = osfr_tools::pets::PetService::bundled_content().unwrap();
    let definition = content.definition(1_000_015).unwrap();
    let mut pets = osfr_tools::pets::PetService::new(content).unwrap();
    pets.adopt_vendor_grant(1, &definition, 0).unwrap();
    let roster = pets.document_value().unwrap();
    a.gateway.adopt_pets(Some(roster.clone())).unwrap();
    // The crash happened after the journal and before either save.
    let journal: Vec<TradeJournalEntry> = [&a, &b]
        .iter()
        .map(|party| TradeJournalEntry {
            path: party.state_path.clone(),
            snapshot: party.gateway.snapshot(),
        })
        .collect();
    let written = serde_json::to_value(&journal).unwrap();
    assert!(written[1]["snapshot"].get("pets").is_none());
    fs::write(
        dir.path()
            .join(format!("trade-7-1.{TRADE_JOURNAL_EXTENSION}")),
        serde_json::to_vec(&journal).unwrap(),
    )
    .unwrap();
    // A half-written journal means the trade never started writing saves.
    fs::write(dir.path().join("trade-8-2.tmp"), b"{ half").unwrap();
    let mut pending = BTreeMap::new();
    assert_eq!(recover_trade_journals(dir.path(), &mut pending).unwrap(), 1);
    assert!(pending.is_empty());
    assert_eq!(saved_coins(&a.state_path), 15);
    assert_eq!(saved_coins(&b.state_path), 15);
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(&a.state_path).unwrap()).unwrap();
    assert_eq!(saved["pets"], roster, "the journal carried the roster");
    assert!(
        leftovers(dir.path()).is_empty(),
        "{:?}",
        leftovers(dir.path())
    );
    // Running recovery again is harmless.
    assert_eq!(recover_trade_journals(dir.path(), &mut pending).unwrap(), 0);
}

#[test]
fn an_action_bar_binding_after_acceptance_reserves_the_last_usable_potion() {
    use osfr_tools::inventory::InventoryItem;
    use osfr_tools::trade::ItemMove;
    if !test_support::bin_test_target("lead-trade") {
        return;
    }
    let dir = Scratch::new("trade-bar");
    let mut a = party(&dir, 1, 101);
    let mut b = party(&dir, 2, 202);
    let mut stock = with_coins(&mut a, 25);
    let id = stock.items.iter().map(|row| row.id).max().unwrap_or(0) + 1_000;
    stock.next_instance_id = Some(i64::from(id) + 1);
    stock.items.push(InventoryItem {
        id,
        definition_id: 11_002,
        tint: 0,
        count: 2,
        consumed_count: 0,
        stored_count: 0,
        last_cast_time: i64::from(i32::MAX),
        rental: None,
        ability_count: 0,
        activate_enabled: false,
    });
    a.gateway.adopt_trade_inventory(stock.clone()).unwrap();
    let other = with_coins(&mut b, 5);
    let mut agreed = settlement(&stock, &other);
    let offer = ItemMove { item_id: id, definition_id: 11_002, tint: 0, count: 2 };
    assert!(a.gateway.trade_inventory().unwrap().permits(&offer));
    agreed.sides[0].gave.push(offer.clone());
    let mut transferred = agreed.sides[0].after.items.pop().unwrap();
    let target = &mut agreed.sides[1];
    transferred.id = target.after.items.iter().map(|row| row.id).max().unwrap_or(0) + 1_000;
    target.after.next_instance_id = Some(i64::from(transferred.id) + 1);
    target.received.push(ItemMove { item_id: transferred.id, ..offer });
    target.after.items.push(transferred);

    let character = a.gateway.state().clone();
    let mut bind = vec![42, 0, 6, 0];
    bind.extend(0i32.to_le_bytes());
    bind.extend(id.to_le_bytes());
    a.gateway.gameplay_mut().unwrap().handle_in_world(&bind, &character, 1_000).unwrap();
    let live = a.gateway.trade_inventory().unwrap();
    assert!(live.permits(&ItemMove { count: 1, ..offer }));
    assert!(!live.permits(&offer));
    assert_eq!(live.state, stock, "the binding is outside InventoryState");
    let key = SessionKey { peer: b.peer, connection_id: b.request.id };
    let mut taken = vec![(key, b)];
    assert!(commit_trade_parties(&agreed, &mut a, &mut taken).unwrap().is_none());
    assert_eq!(a.gateway.inventory_state(), Some(&stock));
    assert_eq!(taken[0].1.gateway.inventory_state(), Some(&other));
    assert!(leftovers(dir.path()).is_empty());
}

#[test]
fn a_second_save_failure_quarantines_only_the_pair_and_reconnect_replays_once() {
    use super::moderation::tests::{ADA, Files, MO, PIP, Rig, guid};
    use osfr_tools::inventory::InventoryItem;

    if !test_support::bin_test_target("lead-trade") {
        return;
    }
    let files = Files::new("trade-reconnect");
    let mut rig = Rig::new(&files);
    let a = rig.join(PIP).unwrap();
    let b = rig.join(ADA).unwrap();
    let other = rig.join(MO).unwrap();
    let (giver, buyer) = (guid(PIP), guid(ADA));
    let server = &mut rig.server;
    let world = &mut server.world;
    let mut id = 0;
    for (key, coins) in [(a, 5), (b, 25)] {
        let session = server.sessions.get_mut(&key).unwrap();
        let mut inventory = with_coins(session, coins);
        if key == a {
            // Simple Pet Shampoo, its catalogue tint, and one banked unit that must stay.
            id = inventory.items.iter().map(|row| row.id).max().unwrap_or(0) + 1_000;
            inventory.items.push(InventoryItem {
                id,
                definition_id: 1_836,
                tint: 244,
                count: 4,
                stored_count: 1,
                consumed_count: 0,
                last_cast_time: i64::from(i32::MAX),
                rental: None,
                ability_count: 0,
                activate_enabled: false,
            });
            inventory.next_instance_id = Some(i64::from(id) + 1);
            session.gateway.adopt_trade_inventory(inventory).unwrap();
        }
        save(&session.state_path, &session.gateway.snapshot()).unwrap();
        refresh_trade_player(world, session.id, &session.gateway);
    }

    let trades = &mut world.trades;
    let (players, social) = (&world.players, &world.social);
    trades.invite(players, social, giver, buyer, 0).unwrap();
    let trade = trades.session_id_for(giver).unwrap();
    trades.reply_invite(players, social, buyer, trade, true, 1).unwrap();
    trades.offer_item(players, social, giver, trade, id, 2).unwrap();
    trades.offer_coins(players, social, buyer, trade, 10).unwrap();
    let revision = trades.session_counter(trade).unwrap();
    for owner in [giver, buyer] {
        trades.set_lock(players, social, owner, trade, revision, true, 2).unwrap();
    }
    trades.accept(players, social, giver, trade, revision, 10_002).unwrap();
    let agreed = trades.accept(players, social, buyer, trade, revision, 10_002)
        .unwrap().settlement.unwrap();
    let expected = agreed.sides.each_ref().map(|side| side.after.clone());
    assert_eq!([expected[0].coins, expected[1].coins], [15, 15]);
    let kept = expected[0].items.iter().find(|row| row.id == id).unwrap();
    assert_eq!((kept.count, kept.stored_count, kept.tint), (2, 1, 244));
    assert_eq!((agreed.sides[1].received[0].count, agreed.sides[1].received[0].tint), (2, 244));
    world.trade_settlements.push(agreed);

    // Make the second destination unwritable *after* validation, leaving its old save intact.
    let first = server.sessions[&a].state_path.clone();
    let second = server.sessions[&b].state_path.clone();
    let parked = second.with_extension("parked");
    fs::rename(&second, &parked).unwrap();
    fs::create_dir(&second).unwrap();
    let mut current = server.sessions.remove(&b).unwrap();
    assert!(settle_trades(&mut current, &mut server.sessions, world).is_err());
    server.end_session(b, current, "trade recovery pending");
    assert_eq!(saved_coins(&first), 15, "disconnect must not save the stale gateway");
    assert_eq!(saved_coins(&parked), 25);
    assert!(!rig.live(a) && !rig.live(b) && rig.live(other));
    assert!(rig.join(PIP).is_err() && rig.join(ADA).is_err());
    assert_eq!(leftovers(first.parent().unwrap()).len(), 1);

    // A still-failing journal must not stop a new gateway or lock out an unrelated account.
    drop(rig);
    let mut rig = Rig::new(&files);
    rig.join(MO).unwrap();
    assert!(rig.join(PIP).is_err());
    fs::remove_dir(&second).unwrap();
    fs::rename(parked, &second).unwrap();
    let b = rig.join(ADA).unwrap();
    let a = rig.join(PIP).unwrap();
    for (key, after) in [(a, &expected[0]), (b, &expected[1])] {
        let owner = &rig.server.sessions[&key];
        assert_eq!(owner.gateway.inventory_state(), Some(after));
        assert_eq!(saved_coins(&owner.state_path), 15);
    }
    assert!(leftovers(first.parent().unwrap()).is_empty());
    // Even the ordinary corrupt-save fallback must not resurrect a pre-trade stack.
    drop(rig);
    fs::write(&first, b"{ truncated").unwrap();
    let mut rig = Rig::new(&files);
    for (index, after) in [(PIP, &expected[0]), (ADA, &expected[1])] {
        let key = rig.join(index).unwrap();
        assert_eq!(rig.server.sessions[&key].gateway.inventory_state(), Some(after));
    }
}
