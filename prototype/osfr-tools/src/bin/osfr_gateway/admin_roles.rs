//! Account-wide roles. A character identifies the recipient; neither its owner nor the
//! previously displayed role is authority. Recheck both under the account writer lock.
use super::*;
use osfr_tools::account_store::AccountStoreLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    account: u64,
    role: String,
    expected: String,
    reason: String,
}

// There is no owner flag, and the first login need not be the owner. Protect all bootstrap
// admins: the panel can only withdraw its own grants, and only the issuing admin may do so.
fn granted_by(dir: &Path, account: u64, actor: u64) -> Result<bool, Reply> {
    let mut granted = false;
    audit::scan(dir, |row| {
        if row.action != "role" || row.target.account_id != Some(account) {
            return true;
        }
        granted = row.via == "panel" && row.staff.account_id == actor && row.after["role"] == "admin";
        false
    })
    .map_err(|_| error(503, "cannot verify who granted admin; no change made"))?;
    Ok(granted)
}

struct Applied {
    before: AccountRole,
    role: AccountRole,
    receipt: std::io::Result<()>,
}

fn save_role(
    path: &Path,
    audit_dir: &Path,
    sessions: &Mutex<Vec<StaffSession>>,
    caller: &Caller,
    guid: u64,
    body: &Body,
) -> Result<Applied, Reply> {
    let role = AccountRole::parse(&body.role).ok_or_else(|| error(400, "unknown role"))?;
    let before = AccountRole::parse(&body.expected).ok_or_else(|| error(400, "unknown expected role"))?;
    let reason = admin::clean_text(Some(&body.reason))
        .map_err(|message| error(400, message))?
        .ok_or_else(|| error(400, "a role change needs a reason"))?;
    let _writer = AccountStoreLock::acquire(path).map_err(|_| error(503, "the account store is busy"))?;
    let mut store = AccountStore::load(path).map_err(|_| error(503, "the account store is unreadable"))?;
    let now = unix_now();
    let active = |id| {
        !store.sanctions(id).banned(now) && store.public_keys(id).is_some_and(|keys| !keys.is_empty())
    };
    // A different, enabled admin must still be in control when the write commits. This
    // also rules out two simultaneous requests removing the last available admin.
    if store.account_role(caller.account) != Some(AccountRole::Admin) || !active(caller.account) {
        return Err(error(403, "admin access changed; sign in again"));
    }
    let target = target(&store, guid).ok_or_else(|| error(404, "no such character"))?;
    if target.account_id != Some(body.account) || store.account_role(body.account) != Some(before) {
        return Err(error(409, "the account or role changed; refresh Players"));
    }
    if body.account == caller.account {
        return Err(error(403, "you cannot change your own role"));
    }
    if role == before {
        return Err(error(409, "this account already has that role"));
    }
    if role != AccountRole::Player && !active(body.account) {
        return Err(error(409, "a banned or disabled account can only be reset to player"));
    }
    if before == AccountRole::Admin && !granted_by(audit_dir, body.account, caller.account)? {
        return Err(error(403, "you may only remove admin access you granted through this panel"));
    }
    store.set_account_role(caller.account, body.account, role).map_err(|_| error(403, "role change refused"))?;
    let mut sessions = lock(sessions);
    if !sessions.iter().any(|s| {
        s.account == caller.account && s.digest == caller.digest && s.expires > Instant::now()
    }) {
        return Err(error(401, "sign in again"));
    }
    // History and the account store are separate atomic files. As for wallet credits,
    // require a durable intent first; only a completed receipt establishes a grant.
    let mut row = audit::Row {
        time: now,
        staff: caller.staff(),
        action: "role_intent".into(),
        target,
        before: json!({"role": before}),
        after: json!({"role": role}),
        reason: Some(reason),
        via: "panel".into(),
    };
    audit::record(audit_dir, &row).map_err(|_| error(503, "History unavailable; role not changed"))?;
    let saved = store.save(path);
    if saved.is_ok() {
        // Includes every device and any pending grant previews, even on promotion.
        sessions.retain(|s| s.account != body.account);
    }
    drop(sessions);
    row.action = if saved.is_ok() { "role" } else { "role_refused" }.into();
    let receipt = audit::record(audit_dir, &row);
    saved.map_err(|_| error(503, "the role was not saved"))?;
    Ok(Applied { before, role, receipt })
}

pub(super) fn handle(shared: &Shared, caller: &Caller, request: &Request, id: &str) -> Answer {
    caller.need("role")?;
    let guid = character_id(id)?;
    let body: Body = parse(request)?;
    let Applied { before, role, receipt } = save_role(
        &shared.store, &shared.audit, &shared.sessions, caller, guid, &body,
    )?;
    let (actor, account) = (caller.account, body.account);
    let synced = world(shared, move |server| {
        for session in server.sessions.values_mut() {
            if session.selected_character && session.account_guid == account {
                // Never install a stale role if another writer has acted since the save.
                session.gateway.refresh_role();
                // Losing powers requires the normal saved disconnect: spectating, flight
                // and staff jobs can otherwise outlive the commands that enabled them.
                use AccountRole::*;
                if !matches!((before, role), (Player, _) | (_, Admin) | (Builder, Tester)) {
                    session.kicked = true;
                }
            }
        }
        if let Some(log) = lock(&server.world.security).log.as_mut()
            && let Err(failure) = log.record_role_change(actor, account, role)
        {
            eprintln!("security log: {failure}");
            return Err(error(500, "role saved but the security log was not written"));
        }
        Ok(())
    });
    receipt.map_err(|failure| {
        eprintln!("admin audit: {failure}");
        error(500, "role saved but History lacks the final receipt; do not repeat")
    })?;
    synced.map_err(|_| error(503, "role saved; live session refresh unconfirmed; do not repeat"))??;
    let message = format!("Account {account}: {} → {}. Staff panel sessions revoked.", body.expected, body.role);
    Ok(json_reply(200, json!({ "message": message })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moderation::tests::{ADA, Files, MO, PIP, account, guid};
    use ed25519_dalek::SigningKey;

    fn caller(index: usize) -> Caller {
        Caller {
            account: account(index), name: format!("staff{index}"), role: AccountRole::Admin,
            csrf: String::new(), expires_in: SESSION_TTL, digest: [index as u8; 32],
        }
    }

    fn session(index: usize) -> StaffSession {
        StaffSession {
            account: account(index), digest: [index as u8; 32], name: String::new(),
            csrf: String::new(), expires: Instant::now() + SESSION_TTL, grant: None,
        }
    }

    fn files(tag: &str) -> Files {
        let files = Files::new(tag);
        let mut store = AccountStore::load(&files.store()).unwrap();
        for index in [ADA, MO, PIP] {
            let key = SigningKey::from_bytes(&[index as u8 + 1; 32]).verifying_key();
            store.add_public_key(account(index), key.as_bytes()).unwrap();
        }
        store.save(&files.store()).unwrap();
        files
    }

    fn change(index: usize, expected: &str, role: &str) -> Body {
        Body {
            account: account(index), expected: expected.into(), role: role.into(),
            reason: "  Coverage change  ".into(),
        }
    }

    #[test]
    fn admin_grant_revokes_devices_protects_bootstrap_and_can_be_withdrawn() {
        let files = files("role-grant");
        let path = files.store();
        let dir = audit::dir_for(&path);
        let mut other = session(MO);
        other.digest = [99; 32];
        let sessions = Mutex::new(vec![session(ADA), session(MO), other]);
        let apply = |actor, index, from, to| {
            save_role(&path, &dir, &sessions, &caller(actor), guid(index), &change(index, from, to))
                .map_err(|reply| reply.status)
        };
        apply(ADA, MO, "moderator", "admin").unwrap().receipt.unwrap();
        assert_eq!(lock(&sessions).iter().map(|s| s.account).collect::<Vec<_>>(), [account(ADA)]);
        assert_eq!(apply(MO, PIP, "player", "tester").err(), Some(401));
        lock(&sessions).push(session(MO));
        assert_eq!(apply(MO, ADA, "admin", "player").err(), Some(403));
        apply(ADA, PIP, "player", "admin").unwrap().receipt.unwrap();
        assert_eq!(apply(MO, PIP, "admin", "player").err(), Some(403));
        apply(ADA, MO, "admin", "player").unwrap().receipt.unwrap();
        assert_eq!(apply(MO, PIP, "admin", "tester").err(), Some(403));
        let store = AccountStore::load(&path).unwrap();
        assert_eq!(store.account_role(account(MO)), Some(AccountRole::Player));
        assert_eq!(store.account_role(account(ADA)), Some(AccountRole::Admin));
        let filter = audit::Filter { action: Some("role".into()), ..Default::default() };
        let (count, rows) = audit::page(&dir, &filter, 1).unwrap();
        assert_eq!(count, 3);
        assert_eq!(rows[0].target.account_id, Some(account(MO)));
        assert_eq!(rows[0].before["role"], "admin");
        assert_eq!(rows[0].after["role"], "player");
        assert_eq!(rows[0].reason.as_deref(), Some("Coverage change"));
    }

    #[test]
    fn stale_owners_roles_invalid_input_and_unavailable_history_leave_access_unchanged() {
        let files = files("role-refusals");
        let path = files.store();
        let dir = audit::dir_for(&path);
        let sessions = Mutex::new(vec![session(ADA), session(MO)]);
        let refuse = |index, body: Body| {
            save_role(&path, &dir, &sessions, &caller(ADA), guid(index), &body).err().unwrap().status
        };
        assert_eq!(refuse(ADA, change(ADA, "admin", "player")), 403);
        assert_eq!(refuse(MO, change(PIP, "moderator", "admin")), 409);
        assert_eq!(refuse(MO, change(MO, "player", "admin")), 409);
        assert_eq!(refuse(MO, change(MO, "moderator", "moderator")), 409);
        assert_eq!(refuse(MO, change(MO, "moderator", "owner")), 400);
        for reason in [String::new(), "line\nbreak".into(), "x".repeat(501)] {
            assert_eq!(refuse(MO, Body { reason, ..change(MO, "moderator", "admin") }), 400);
        }
        assert_eq!(audit::page(&dir, &Default::default(), 1).unwrap().0, 0);
        fs::write(&dir, b"not an audit directory").unwrap();
        assert_eq!(refuse(MO, change(MO, "moderator", "admin")), 503);
        let store = AccountStore::load(&path).unwrap();
        assert_eq!(store.account_role(account(MO)), Some(AccountRole::Moderator));
        assert_eq!(store.account_role(account(ADA)), Some(AccountRole::Admin));
        assert_eq!(lock(&sessions).len(), 2);
    }
}
