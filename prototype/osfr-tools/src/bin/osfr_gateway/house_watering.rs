//! Only a mutual friend can water a real Jackpot Plant. Reuse the two-save
//! journal and recovery leases already used for player-to-player exchanges.
use super::*;
use osfr_tools::game_store::{check_pair_member, read_snapshot};

type Error = Box<dyn std::error::Error>;

fn refuse(me: &mut Session, reason: &str) -> Result<bool, Error> {
    me.queue_shared_message(&wrap_application(&osfr_tools::chat::system(reason)))?;
    Ok(true)
}

pub(super) fn route(me: &mut Session, inner: &[u8], options: &Options, world: &mut SharedWorld,
    sessions: &mut SessionMap) -> Result<bool, Error>
{
    let visitor = me.character_guid;
    if !me.selected_character || !me.gateway.is_world_loaded() || me.gateway.visiting_house().is_none() {
        return Ok(false);
    }
    let at = me.gateway.state();
    let Some((owner, fixture)) = me.gateway.gameplay().and_then(|game| game.jackpot_visit(inner, at)) else {
        return Ok(false);
    };
    if me.pending_housing.inspection.is_some() {
        return refuse(me, "Staff visits are read-only.");
    }
    const UNAVAILABLE: &str = "Only friends can water an active Jackpot Plant.";
    if at.guid != visitor || owner == visitor || world.active_sessions.get(&visitor) != Some(&me.id)
        || world.trade_recovery.contains_key(&owner) || world.trade_recovery.contains_key(&visitor)
    { return refuse(me, UNAVAILABLE); }
    let path = character_state_path(&options.state, owner);
    if !world.active_sessions.contains_key(&owner) && sessions.values().any(|s| s.plays(owner, false)) {
        return refuse(me, UNAVAILABLE);
    }
    let active = world.active_sessions.get(&owner).and_then(|id| world.session_keys.get(id))
        .and_then(|key| sessions.get_mut(key));
    let account = if let Some(host) = active.as_ref() {
        if !host.plays(owner, false) || host.state_path != path { return refuse(me, UNAVAILABLE); }
        host.account_guid
    } else {
        if world.active_sessions.contains_key(&owner) { return refuse(me, UNAVAILABLE); }
        let Some(id) = options.account_store.as_ref().and_then(|file| AccountStore::load(file).ok())
            .and_then(|store| store.character(owner).map(|row| row.owner_account_id))
        else { return refuse(me, UNAVAILABLE) };
        id
    };
    if account == me.account_guid || house_visits::relationship(world, &options.state, owner, account, visitor) != Some(true) {
        return refuse(me, UNAVAILABLE);
    }
    let mut source = match active.as_ref() {
        Some(host) => host.gateway.snapshot(),
        None => match read_snapshot(&path) {
            Ok(save) if save.character.guid == owner => save,
            _ => return refuse(me, UNAVAILABLE),
        },
    };
    let Some(state) = source.gameplay.as_mut() else { return refuse(me, UNAVAILABLE) };
    let Some(lots) = &mut state.housing else { return refuse(me, UNAVAILABLE) };
    if active.is_none() {
        let Some(restored) = me.gateway.gameplay().and_then(Gameplay::visit_catalog)
            .and_then(|catalog| catalog.stored_visit_lots(lots, &state.inventory, None))
        else { return refuse(me, UNAVAILABLE) };
        // Never drop disabled lots or normalize just one half of an ID repair.
        if restored.len() != lots.lots.len() || restored.iter().any(|lot| lot.owner_guid != owner) {
            return refuse(me, UNAVAILABLE);
        }
        lots.lots = restored;
    }
    let mut guest = me.gateway.clone();
    let out = match guest.gameplay_mut().unwrap().water_jackpot(lots, at, owner, fixture) {
        Ok(out) => out,
        Err(reason) => return refuse(me, reason),
    };
    let journal = path.with_file_name(format!("trade-water-{owner}-{visitor}.{TRADE_JOURNAL_EXTENSION}"));
    let entries = [TradeJournalEntry { path, snapshot: source },
        TradeJournalEntry { path: me.state_path.clone(), snapshot: guest.snapshot() }];
    if !trade_paths_match(&journal, &entries) || journal.exists()
        || entries.iter().any(|entry| check_pair_member(&entry.path, &entry.snapshot).is_err())
        || osfr_tools::character_store::replace_bytes(&journal, &serde_json::to_vec(&entries)?).is_err()
    { return refuse(me, "Watering could not be saved. Please try again."); }
    if let Err(error) = finish_trade_journal(&journal, &entries) {
        for id in [owner, visitor] { world.trade_recovery.insert(id, journal.clone()); }
        return Err(error.into());
    }
    let committed = entries[0].snapshot.gameplay.as_ref().unwrap().housing.as_ref().unwrap();
    if let Some(game) = active.and_then(|host| host.gateway.gameplay_mut()) {
        game.install_watered_plants(committed);
    }
    if let Some(lot) = committed.lots.iter().find(|lot| Some(lot.lot_guid) == me.gateway.visiting_house()) {
        for packet in &out.nearby {
            house_visits::watered(sessions, world, options, lot, account, fixture, packet);
        }
    }
    me.gateway = guest;
    for delivery in refresh_trade_player(world, me.id, &me.gateway) {
        queue_delivery(me, sessions, world, delivery)?;
    }
    for packet in out.replies { me.queue_shared_message(&wrap_application(&packet))?; }
    Ok(true)
}
