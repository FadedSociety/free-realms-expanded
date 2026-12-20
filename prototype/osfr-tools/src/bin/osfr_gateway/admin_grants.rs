//! A preview is a trial on a disposable copy. Confirmation spends one session-bound
//! ticket before queueing the write. Never retry an ambiguous world-loop timeout.
use super::*;
use osfr_tools::character_admin::Currency;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum RequestBody {
    Item { account: u64, item_id: i32, count: u32 },
    Credit { account: u64, currency: Currency, amount: u32, reason: String },
}

enum Grant {
    Item { item_id: i32, count: u32 },
    Credit { currency: Currency, before: u32, after: u32, reason: String },
}

pub(in super::super) struct Pending {
    confirmation: String,
    guid: u64,
    issued: Instant,
    recipient: audit::Target,
    grant: Grant,
    summary: String,
}

pub(in super::super) fn preview(shared: &Shared, caller: &Caller, request: &Request, id: &str) -> Answer {
    let guid = character_id(id)?;
    let body: RequestBody = parse(request)?;
    let (account, permission) = match &body {
        RequestBody::Item { account, .. } => (*account, "inventory"),
        RequestBody::Credit { account, .. } => (*account, "coins"),
    };
    caller.need(permission)?;
    let recipient = target(&load_store(shared)?, guid).ok_or_else(|| error(404, "unknown character"))?;
    if recipient.account_id != Some(account) {
        return Err(error(409, "the account does not match the character; refresh Players"));
    }
    let actor = editor(caller);
    let (grant, summary) = match body {
        RequestBody::Item { item_id, count, .. } => {
            let edit = Edit::AddItems { item_id, count, equip: false };
            edit.check().map_err(edit_error)?;
            world_within(shared, EDIT_WAIT, move |server| {
                let host = host(server);
                edits::preview(&host, &actor, guid, |game| {
                    game.admin_edit(&edit, guid, host.now_ms).map(|_| ())
                })
            })?.map_err(edit_error)?;
            (Grant::Item { item_id, count }, format!("Eligible to receive {count} × item #{item_id}. Not auto-equipped."))
        }
        RequestBody::Credit { currency, amount, reason, .. } => {
            let reason = admin::clean_text(Some(&reason)).map_err(refused)?
                .ok_or_else(|| error(422, "a reason is required"))?;
            let (before, after) = world_within(shared, EDIT_WAIT, move |server| {
                edits::preview(&host(server), &actor, guid, |game| {
                    game.admin_credit(currency, amount).map(|(_, before, after)| (before, after))
                })
            })?.map_err(edit_error)?;
            let label = match currency {
                Currency::Coins => "Coins",
                Currency::StationCash => "Station Cash",
            };
            (Grant::Credit { currency, before, after, reason }, format!("{label}: {before} → {after} (+{amount})"))
        }
    };
    let confirmation = random_hex(16)?;
    let mut reply = json!({ "confirmation": confirmation, "target": recipient, "summary": summary });
    if let Grant::Credit { currency, before, after, .. } = &grant {
        reply["currency"] = json!(currency);
        reply["before"] = json!(before);
        reply["after"] = json!(after);
    }
    let mut sessions = lock(&shared.sessions);
    let session = sessions.iter_mut().find(|s| s.digest == caller.digest && s.expires > Instant::now())
        .ok_or_else(|| error(401, "sign in first"))?;
    session.grant = Some(Pending { confirmation, guid, issued: Instant::now(), recipient, grant, summary });
    Ok(json_reply(200, reply))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirm {
    confirmation: String,
}

pub(in super::super) fn confirm(shared: &Shared, caller: &Caller, request: &Request, id: &str) -> Answer {
    let guid = character_id(id)?;
    let body: Confirm = parse(request)?;
    let pending = {
        let mut sessions = lock(&shared.sessions);
        let session = sessions.iter_mut().find(|s| s.digest == caller.digest && s.expires > Instant::now())
            .ok_or_else(|| error(401, "sign in first"))?;
        session.grant.take_if(|p| p.guid == guid && p.confirmation == body.confirmation)
            .ok_or_else(|| error(409, "preview missing or already used; check History"))?
    };
    caller.need(match &pending.grant {
        Grant::Item { .. } => "inventory",
        Grant::Credit { .. } => "coins",
    })?;
    let staff = caller.staff();
    let actor = editor(caller);
    let audit_dir = shared.audit.clone();
    // Check authority and recipient again on the single writer, not before waiting in its
    // queue. Record there too: a disconnected panel must not lose the audit row.
    world_within(shared, EDIT_WAIT, move |server| {
        if pending.issued.elapsed() > Duration::from_secs(120) {
            return Err(error(409, "grant preview expired; review again"));
        }
        let path = server.options.account_store.as_deref().ok_or_else(|| error(503, "no account store"))?;
        let store = AccountStore::load(path).map_err(|_| error(503, "account store unavailable"))?;
        if store.account_role(actor.account_id) != Some(actor.role) || store.sanctions(actor.account_id).banned(unix_now()) {
            return Err(error(403, "staff access changed"));
        }
        if target(&store, guid).as_ref() != Some(&pending.recipient) {
            return Err(error(409, "the recipient changed; refresh Players"));
        }
        let mut host = host(server);
        let (row, online) = match pending.grant {
            Grant::Item { item_id, count } => {
                let edit = Edit::AddItems { item_id, count, equip: false };
                let receipt = edits::add_items(&mut host, &actor, guid, item_id, count, false).map_err(edit_error)?;
                let row = edits::audit_row(staff, "panel", pending.recipient, &edit, &receipt);
                (row, receipt.online)
            }
            Grant::Credit { currency, before, after, reason } => {
                let key = match currency {
                    Currency::Coins => "coins",
                    Currency::StationCash => "station_cash",
                };
                // The wallet and History are separate atomic writes. An intent without a
                // matching receipt or refusal needs manual reconciliation, never replay.
                // Use a fresh reference, not the panel's confirmation token.
                let grant_id = random_hex(16)?;
                let mut row = audit::Row {
                    time: unix_now(), staff, action: "credit_intent".into(), target: pending.recipient,
                    before: json!({ "expected": before }),
                    after: json!({ "grant_id": grant_id, "currency": key, "proposed": after }),
                    reason: Some(reason), via: "panel".into(),
                };
                audit::record(&audit_dir, &row)
                    .map_err(|_| error(503, "History unavailable; credit not applied"))?;
                let result = edits::credit(&mut host, &actor, guid, currency, after - before, before);
                row.time = unix_now();
                let online = match result {
                    Ok(online) => online,
                    Err(AdminError::Failed(detail)) => {
                        return Err(error(500, &format!(
                            "{detail}; check History and balance for {grant_id}; do not repeat"
                        )));
                    }
                    Err(refusal) => {
                        row.action = "credit_refused".into();
                        row.after = json!({ "grant_id": grant_id, "currency": key, "summary": refusal.to_string() });
                        audit::record(&audit_dir, &row)
                            .map_err(|_| error(500, "credit refused but History update failed; credit not applied"))?;
                        return Err(edit_error(refusal));
                    }
                };
                row.action = key.into();
                row.before = json!({ (key): before });
                row.after = json!({ (key): after, "grant_id": grant_id, "summary": pending.summary, "online": online });
                (row, online)
            }
        };
        audit::record(&audit_dir, &row).map_err(|_| error(500, "grant applied but audit failed; do not repeat"))?;
        Ok(json_reply(200, json!({ "message": pending.summary, "online": online })))
    })?
}
