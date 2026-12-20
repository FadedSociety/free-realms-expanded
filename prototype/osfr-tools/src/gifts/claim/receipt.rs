//! The final atomic replace (character save, or inbox for an item code) commits the payout.
//! Before debiting anything, preserve just the files we would have to undo. The journal never
//! contains a character save or a path supplied by a player. All writers use the gift lock,
//! and a code writer takes the code lock first.
use crate::{
    account_store::{AccountStoreLock, STAFF_LOCK_WAIT},
    character_store::replace_bytes,
    game_store::{self, Snapshot},
    gifts::{self, GiftBox, Stock, box_path, codes_path, guard, invalid, read_bounded},
    mail,
    redeem_codes::{Codes, MAX_FILE_BYTES},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, io, path::{Path, PathBuf}, sync::Arc};

const JOURNAL: &str = "claim-undo.json";

#[cfg(test)]
mod tests;

pub(crate) fn ensure_box_clear(path: &Path) -> io::Result<()> {
    if path.with_file_name(JOURNAL).try_exists()? {
        return Err(io::Error::other("a claim needs recovery"));
    }
    Ok(())
}

pub(crate) fn ensure_clear(store: &Path) -> io::Result<()> {
    ensure_box_clear(&Stock::path(store))
}

#[derive(Clone, Serialize, Deserialize)]
enum Debit {
    Codes,
    Gifts(u64),
    Mail(u64),
    Stock,
}

impl Debit {
    fn path(&self, store: &Path) -> PathBuf {
        match self {
            Self::Codes => codes_path(store),
            Self::Gifts(account) => box_path(store, *account),
            Self::Mail(guid) => mail::mailbox_path(store, *guid),
            Self::Stock => Stock::path(store),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Change {
    debit: Debit,
    before: Option<String>,
    after: [u8; 32],
    #[serde(skip)]
    bytes: Vec<u8>,
}

impl Change {
    fn new(store: &Path, debit: Debit, bytes: Vec<u8>) -> io::Result<Self> {
        let before = read_bounded(&debit.path(store), MAX_FILE_BYTES)?
            .map(String::from_utf8).transpose().map_err(io::Error::other)?;
        Ok(Self { debit, before, after: digest(&bytes), bytes })
    }

    // Under the shared lock, merge any arrivals since staging. Never apply the
    // grant for a different attachment, even if the original id still exists.
    fn mail(store: &Path, guid: u64, id: u32, expected: &mail::Attachments) -> io::Result<Self> {
        let mut mailbox = mail::load(&mail::mailbox_path(store, guid))?;
        let message = mailbox.mark_claimed(id).map_err(io::Error::other)?;
        if &message.attachments != expected {
            return Err(invalid("mail attachments changed before settlement"));
        }
        Self::new(store, Debit::Mail(guid), encoded(&mailbox)?)
    }

    fn original(&self) -> Option<&[u8]> {
        self.before.as_deref().map(str::as_bytes)
    }
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn fingerprint(path: &Path) -> io::Result<Option<[u8; 32]>> {
    Ok(read_bounded(path, MAX_FILE_BYTES)?.as_deref().map(digest))
}

fn encoded(value: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    bytes.push(b'\n');
    if bytes.len() as u64 > gifts::MAX_BOX_BYTES {
        return Err(invalid("gift file too large"));
    }
    Ok(bytes)
}

#[derive(Serialize, Deserialize)]
enum Payout {
    Character(u64),
    Inbox(u64),
}

#[derive(Serialize, Deserialize)]
struct Undo {
    payout: Payout,
    prior: Option<[u8; 32]>,
    changes: Vec<Change>,
}

impl Undo {
    // Check *all* files before restoring any. A leftover journal must never roll back a
    // later delivery, stock update or admin edit. Interrupted recovery itself is repeatable.
    fn rollback(&self, store: &Path) -> io::Result<()> {
        for change in &self.changes {
            let current = read_bounded(&change.debit.path(store), MAX_FILE_BYTES)?;
            if current.as_deref() != change.original()
                && current.as_deref().map(digest) != Some(change.after)
            {
                return Err(invalid("claim debit changed since settlement"));
            }
        }
        for change in &self.changes {
            let path = change.debit.path(store);
            if fingerprint(&path)? == Some(change.after) {
                match change.original() {
                    Some(bytes) => replace_bytes(&path, bytes)?,
                    None => fs::remove_file(&path)?,
                }
            }
        }
        Ok(())
    }
}

fn transact(
    store: &Path,
    payout: Payout,
    path: &Path,
    changes: Vec<Change>,
    pay: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    ensure_clear(store)?;
    // Gameplay and the host commit are separated by validation and other packet handlers.
    for change in &changes {
        if read_bounded(&change.debit.path(store), MAX_FILE_BYTES)?.as_deref() != change.original() {
            return Err(invalid("claim changed before settlement"));
        }
    }
    let undo = Undo { payout, prior: fingerprint(path)?, changes };
    let dir = gifts::gifts_dir(store);
    fs::create_dir_all(&dir)?;
    let journal = dir.join(JOURNAL);
    gifts::write_json(&journal, &undo)?;
    let result = undo.changes.iter().try_for_each(|change| {
        replace_bytes(&change.debit.path(store), &change.bytes)
    }).and_then(|()| pay());
    if result.is_err() {
        undo.rollback(store)?;
    }
    // A cleanup failure after commit cannot be reported as a refused payout: the character
    // has already changed. Further writes stay blocked until startup resolves the receipt.
    if let Err(error) = fs::remove_file(&journal) {
        eprintln!("claim receipt cleanup failed: {error}");
    }
    result
}

/// Called at startup, before sessions or gift writers can see the realm. A later character
/// save is never replaced: only an unchanged payout file allows the debits to be undone.
pub fn recover(store: &Path, character_path: impl FnOnce(u64) -> PathBuf) -> io::Result<()> {
    let _guard = guard();
    let path = gifts::gifts_dir(store).join(JOURNAL);
    let Some(bytes) = read_bounded(&path, 3 * MAX_FILE_BYTES)? else { return Ok(()) };
    let undo: Undo = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    let payout = match undo.payout {
        Payout::Character(guid) => character_path(guid),
        Payout::Inbox(account) => box_path(store, account),
    };
    for change in &undo.changes {
        if let Debit::Mail(guid) = change.debit
            && (undo.changes.len() != 1
                || !matches!(undo.payout, Payout::Character(owner) if owner == guid)
                || game_store::read_snapshot(&payout)?.character.guid != guid)
        {
            return Err(invalid("mail receipt does not match its character"));
        }
    }
    if fingerprint(&payout)? == undo.prior {
        undo.rollback(store)?;
    }
    fs::remove_file(path)
}

#[derive(Clone)]
enum Pending {
    Files(Vec<Change>),
    Mail { id: u32, attachments: mail::Attachments },
}

/// In-memory only: dropping a rejected gateway transaction spends nothing.
#[derive(Clone)]
pub struct Settlement {
    store: PathBuf,
    character: u64,
    pending: Arc<Pending>,
}

impl Settlement {
    pub(super) fn claim(
        store: &Path,
        account: u64,
        character: u64,
        gifts: &GiftBox,
        stock: Option<&Stock>,
    ) -> io::Result<Self> {
        let mut changes = vec![Change::new(store, Debit::Gifts(account), encoded(gifts)?)?];
        if let Some(stock) = stock {
            changes.push(Change::new(store, Debit::Stock, encoded(stock)?)?);
        }
        Ok(Self { store: store.to_owned(), character, pending: Arc::new(Pending::Files(changes)) })
    }

    pub(super) fn coins(store: &Path, character: u64, codes: &Codes) -> io::Result<Self> {
        let debit = Change::new(store, Debit::Codes, codes.encoded()?)?;
        Ok(Self { store: store.to_owned(), character, pending: Arc::new(Pending::Files(vec![debit])) })
    }

    pub(crate) fn mail(store: &Path, character: u64, id: u32, attachments: mail::Attachments) -> Self {
        Self {
            store: store.to_owned(),
            character,
            pending: Arc::new(Pending::Mail { id, attachments }),
        }
    }

    pub fn commit(self, path: &Path, snapshot: &Snapshot) -> io::Result<()> {
        if snapshot.character.guid != self.character {
            return Err(invalid("claim belongs to another character"));
        }
        let pending = Arc::unwrap_or_clone(self.pending);
        let _code_lock = if matches!(&pending, Pending::Files(changes)
            if changes.iter().any(|change| matches!(change.debit, Debit::Codes))) {
            Some(AccountStoreLock::acquire_within(&codes_path(&self.store), STAFF_LOCK_WAIT)?)
        } else {
            None
        };
        let _guard = guard();
        let changes = match pending {
            Pending::Files(changes) => changes,
            Pending::Mail { id, attachments } => {
                if snapshot.gameplay.is_none() || game_store::read_snapshot(path)?.character.guid != self.character {
                    return Err(invalid("mail payout does not match the saved character"));
                }
                vec![Change::mail(&self.store, self.character, id, &attachments)?]
            }
        };
        transact(&self.store, Payout::Character(self.character), path, changes, || {
            game_store::save(path, snapshot)
        })
    }
}

/// The caller holds the code lock. An item code is complete once its inbox row is durable;
/// claiming it into the character is a separate transaction, possibly on a later login.
pub(super) fn deliver(store: &Path, account: u64, codes: &Codes, parcel: gifts::Parcel) -> Result<(), gifts::GiftError> {
    let _guard = guard();
    let path = box_path(store, account);
    let mut gifts = gifts::load(&path)?;
    gifts::push(&mut gifts, parcel, gifts::unix_now())?;
    let bytes = encoded(&gifts)?;
    let debit = Change::new(store, Debit::Codes, codes.encoded()?)?;
    transact(store, Payout::Inbox(account), &path, vec![debit], || replace_bytes(&path, &bytes))?;
    Ok(())
}
