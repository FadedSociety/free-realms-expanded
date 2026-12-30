//! Version-seven character, gameplay, housing, pet and recipe snapshots, committed together.
//! Older envelopes migrate without changing character, gameplay or instance-counter state.
//! The pet roster rides in `Snapshot` (S17), so one `replace_bytes` carries it with the rest.
use crate::character_store::{CharacterState, replace_bytes};
use crate::gameplay::GameplayState;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const MAX_SNAPSHOT_BYTES: usize = 1024 * 1024;
// (R) Local JSON format version; no original client save schema was recovered.
pub const BASE_SCHEMA_VERSION: u32 = 5;
pub const PET_SCHEMA_VERSION: u32 = 6;
pub const SCHEMA_VERSION: u32 = 7;
pub const GAMEPLAY_SCHEMA_VERSION: u32 = SCHEMA_VERSION;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub character: CharacterState,
    #[serde(default)]
    pub gameplay: Option<GameplayState>,
    /// The saved pet roster (`pets::PetRoster`), written in the same atomic replace as the
    /// character and gameplay, so an adoption's spent item and its new pet land together or not
    /// at all. `None` keeps the roster already on disk (an empty live roster sends `None`); a
    /// future feature that can shrink a roster (release, trade away) must send `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pets: Option<Value>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    schema_version: Option<u32>,
    #[serde(default, skip_serializing)]
    version: Option<u32>,
    character: CharacterState,
    #[serde(default)]
    gameplay: Option<GameplayState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    housing: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pets: Option<Value>,
}

fn invalid(message: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Read only the current character save. Visiting another player's property must never
/// create, repair, or restore their file (a backup may also contain obsolete permissions).
pub fn read_snapshot(path: &Path) -> io::Result<Snapshot> {
    let (document, _) = read_document(path)?;
    Ok(Snapshot {
        character: document.character,
        gameplay: document.gameplay,
        pets: document.pets,
    })
}

/// Seed a first login from the matching legacy save, never over a character's
/// own recovery copy. Keep the source intact and commit its exact validated bytes.
pub fn adopt_legacy(
    legacy: &Path,
    path: &Path,
    guid: u64,
) -> io::Result<Option<CharacterState>> {
    if path.try_exists()? || sibling(path, ".last-good").try_exists()? {
        return Ok(None);
    }
    let (document, bytes) = match load_with_backup(legacy) {
        Ok(saved) => saved,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if document.character.guid != guid {
        return Ok(None);
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    replace_bytes(path, &bytes)?;
    Ok(Some(document.character))
}

pub fn load_or_create(path: &Path, initial: CharacterState) -> io::Result<Snapshot> {
    let document = match load_document(path) {
        Ok(document) => document,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let initial = Snapshot {
                character: initial,
                gameplay: None,
                pets: None,
            };
            save(path, &initial)?;
            return Ok(initial);
        }
        Err(error) => return Err(error),
    };
    Ok(Snapshot {
        character: document.character,
        gameplay: document.gameplay,
        pets: document.pets,
    })
}

/// Write the whole character document in one atomic replace. Housing is read back from disk
/// (it still saves read-modify-write), and so is the roster when `snapshot.pets` is `None`.
pub fn save(path: &Path, snapshot: &Snapshot) -> io::Result<()> {
    snapshot.character.validate()?;
    let (housing, pets, previous_wallet) = match load_document(path) {
        Ok(document) => (
            document.housing,
            snapshot.pets.clone().or(document.pets),
            document.gameplay.and_then(|game| game.sc_wallet),
        ),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (None, snapshot.pets.clone(), None),
        Err(error) => return Err(error),
    };
    let document = Document {
        // Keep legacy/housing-only saves on schema 5. Pet state requires schema 6.
        schema_version: Some(if snapshot.gameplay.is_some() {
            GAMEPLAY_SCHEMA_VERSION
        } else if pets.is_some() {
            PET_SCHEMA_VERSION
        } else {
            BASE_SCHEMA_VERSION
        }),
        version: None,
        character: snapshot.character.clone(),
        gameplay: snapshot.gameplay.clone(),
        housing,
        pets,
    };
    write_document(path, &document)?;
    // The sale is already committed. A failed merchandising update must never retry the grant.
    if let Some(wallet) = document.gameplay.as_ref().and_then(|game| game.sc_wallet.as_ref())
        && let Err(error) = crate::shop_stock::publish_sales(previous_wallet.as_ref(), wallet)
    {
        eprintln!("Marketplace sale not reflected in Top Sellers: {error}");
    }
    Ok(())
}

/// L043: rewrite only the saved character's position and rotation (`rotation` `None` keeps it),
/// for an admin moving a character no session owns. The save must exist and be in `zone_id`;
/// nothing is created. Gameplay and the pet roster are carried through unchanged into the
/// one atomic `save`. Returns the character before and after; a refusal or failure leaves the
/// file untouched.
pub fn replace_pose(
    path: &Path,
    zone_id: u32,
    position: [f32; 3],
    rotation: Option<[f32; 3]>,
) -> io::Result<(CharacterState, CharacterState)> {
    let document = load_document(path)?;
    if document.character.zone_id != zone_id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the saved character is in another zone",
        ));
    }
    let before = document.character;
    let after = CharacterState {
        position,
        rotation: rotation.unwrap_or(before.rotation),
        ..before.clone()
    };
    let snapshot = Snapshot {
        character: after.clone(),
        gameplay: document.gameplay,
        pets: document.pets,
    };
    save(path, &snapshot)?;
    Ok((before, after))
}

/// Load housing state from the same canonical save envelope. The caller supplies its own state
/// type so this module stays independent of the not-yet-routed housing service.
pub fn load_housing_state<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    load_document(path)?
        .housing
        .map(serde_json::from_value)
        .transpose()
        .map_err(invalid)
}

/// Atomically replace only the housing payload while preserving character, gameplay and counters.
pub fn save_housing_state<T: Serialize>(path: &Path, housing: &T) -> io::Result<()> {
    let mut document = load_document(path)?;
    document.housing = Some(serde_json::to_value(housing).map_err(invalid)?);
    document.schema_version = Some(if document.gameplay.is_some() {
        GAMEPLAY_SCHEMA_VERSION
    } else if document.pets.is_some() {
        PET_SCHEMA_VERSION
    } else {
        BASE_SCHEMA_VERSION
    });
    document.version = None;
    write_document(path, &document)
}

fn read_document(path: &Path) -> io::Result<(Document, Vec<u8>)> {
    let file = File::open(path)?;
    let mut bytes = Vec::new();
    file.take((MAX_SNAPSHOT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    Ok((document_from_bytes(&bytes)?, bytes))
}

/// The checks `read_document` applies to a save's bytes: the size cap, the JSON envelope, a
/// supported version and a valid character. The backup paths reuse it, so a `.last-good`
/// copy is only ever kept or restored for bytes that load cleanly.
fn document_from_bytes(bytes: &[u8]) -> io::Result<Document> {
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        return Err(invalid("gameplay snapshot exceeds 1 MiB"));
    }
    let document: Document = serde_json::from_slice(bytes).map_err(invalid)?;
    // Version 4 adds InventoryItem.stored_count, 5 housing, 6 pets, and 7
    // persisted NPC quest/learned-recipe state. Serde defaults migrate older
    // gameplay snapshots with empty new state (R); legacy counters stay intact.
    let supported = match (document.schema_version, document.version) {
        (Some(7 | 6 | 5 | 4 | 3), None) => true,
        (None, Some(2)) => true,
        (None, Some(1)) => document.gameplay.is_none(),
        _ => false,
    };
    if !supported {
        return Err(invalid("unsupported gameplay snapshot version"));
    }
    document.character.validate()?;
    Ok(document)
}

/// A two-character journal must not become authoritative if a participant
/// would exceed the per-character limit. Never recover an offline save here.
pub fn check_pair_member(path: &Path, snapshot: &Snapshot) -> io::Result<()> {
    snapshot.character.validate()?;
    let mut document = read_document(path)?.0;
    if document.character.guid != snapshot.character.guid {
        return Err(invalid("wrong character save"));
    }
    document.schema_version = Some(GAMEPLAY_SCHEMA_VERSION);
    document.version = None;
    document.character = snapshot.character.clone();
    document.gameplay.clone_from(&snapshot.gameplay);
    if snapshot.pets.is_some() { document.pets.clone_from(&snapshot.pets); }
    encode_document(&document).map(|_| ())
}

fn encode_document(document: &Document) -> io::Result<Vec<u8>> {
    // A furnished house has deeply nested transforms. Save the same JSON
    // schema without indentation rather than spend the byte limit on spaces.
    let furnished = document.gameplay.as_ref().is_some_and(|g| g.housing.is_some());
    let bytes = if furnished { serde_json::to_vec(document) } else { serde_json::to_vec_pretty(document) }
        .map_err(invalid)?;
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        return Err(io::Error::new(io::ErrorKind::FileTooLarge, "gameplay snapshot exceeds 1 MiB"));
    }
    Ok(bytes)
}

fn write_document(path: &Path, document: &Document) -> io::Result<()> {
    let bytes = encode_document(document)?;
    // A refused snapshot must not rotate away the previous rollback point.
    match read_document(path) {
        Ok((_, previous)) => replace_bytes(&sibling(path, ".last-good"), &previous)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    replace_bytes(path, &bytes)
}

fn load_document(path: &Path) -> io::Result<Document> {
    load_with_backup(path).map(|(document, _)| document)
}

/// Older recovery moved the damaged file away before replacing it. A crash in
/// that gap leaves only `.last-good`; only two missing files mean a new save.
fn load_with_backup(path: &Path) -> io::Result<(Document, Vec<u8>)> {
    use io::ErrorKind::{InvalidData, NotFound};

    let error = match read_document(path) {
        Ok(saved) => return Ok(saved),
        Err(error) if matches!(error.kind(), InvalidData | NotFound) => error,
        Err(error) => return Err(error),
    };
    let backup = match read_document(&sibling(path, ".last-good")) {
        Ok(saved) => saved,
        Err(_) if error.kind() == InvalidData => return Err(error),
        Err(backup_error) => return Err(backup_error),
    };
    let damaged = if error.kind() == InvalidData {
        Some(preserve_damaged(path)?)
    } else {
        None
    };
    if let Err(restore) = replace_bytes(path, &backup.1) {
        if let Some(copy) = damaged {
            fs::remove_file(copy)?;
        }
        return Err(restore);
    }
    eprintln!(
        "game store: {} failed to load ({error}); restored the last good save",
        path.display()
    );
    Ok(backup)
}

/// `path` with `suffix` appended to its file name, in the same directory.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Keep the original in place until atomic replacement. Stream even oversized
/// files, and never overwrite an earlier damaged copy from the same second.
fn preserve_damaged(path: &Path) -> io::Result<PathBuf> {
    let seconds = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut original = File::open(path)?;
    let mut candidate = sibling(path, &format!(".corrupt-{seconds}"));
    let mut index = 1;
    let mut copy = loop {
        match File::create_new(&candidate) {
            Ok(file) => break file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                candidate = sibling(path, &format!(".corrupt-{seconds}-{index}"));
                index += 1;
            }
            Err(error) => return Err(error),
        }
    };
    if let Err(error) = io::copy(&mut original, &mut copy).and_then(|_| copy.sync_all()) {
        drop(copy);
        fs::remove_file(candidate)?;
        return Err(error);
    }
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sibling_appends_the_suffix_to_the_whole_path() {
        assert_eq!(
            sibling(Path::new("dir/state.json"), ".last-good"),
            PathBuf::from("dir/state.json.last-good")
        );
        assert_eq!(
            sibling(Path::new("state.json"), ".last-good"),
            PathBuf::from("state.json.last-good")
        );
    }
}
