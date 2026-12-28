//! Shared test helper: copy a private content tree into a scratch directory.
//!
//! Include with `#[path = "common/content_copy.rs"] mod content_copy;`. Test-only; the production
//! path never copies content.
use std::fs;

pub fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The original opening pack predates instanced story fights. Stage their actors
/// and dependencies in scratch, keeping the private campaign and inventory.
#[allow(dead_code)] // used by gateway suites that enter authored fights
pub fn copy_with_fights(from: &std::path::Path, to: &std::path::Path) {
    let shipped = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    copy_tree(from, to);
    copy_tree(&shipped.join("fights"), &to.join("fights"));
    for file in [
        "behaviours.json", "attacks.json", "entrances.json", "power_ups.json",
        "field_kill_rewards.json", "loot_tables.json", "status_effects.json",
    ] {
        fs::copy(shipped.join(file), to.join(file)).unwrap();
    }
}

/// Stage release inputs without changing the checkout. The campaign and journal
/// digests bind to the LF bytes shipped in the archive, even on Windows.
#[allow(dead_code)] // only suites using the combined release overlay
pub fn copy_release(to: &std::path::Path) {
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    copy_tree(&data.join("content"), to);
    copy_tree(&data.join("release"), to);
    for name in ["opening.json", "cooking.json", "forging.json", "smelting.json"] {
        let path = to.join(name);
        let text = fs::read_to_string(&path).unwrap();
        if text.contains("\r\n") {
            fs::write(path, text.replace("\r\n", "\n")).unwrap();
        }
    }
}

/// Hard-link one file into place, copying only when the filesystem refuses the
/// link (a different volume, or a permission the sandbox withholds).
#[allow(dead_code)] // the field-battle suites link; the other includes use another helper
pub fn hard_link_or_copy(from: &std::path::Path, to: &std::path::Path) {
    if fs::hard_link(from, to).is_err() {
        fs::copy(from, to).unwrap();
    }
}

/// The opening reference (`lab/references/rust-opening-cooking-original-assets`) copied to
/// `CARGO_TARGET_TMPDIR/<name>`, with the release item table beside it as a release ships one:
/// the reference's own `inventory.json` lacks one of the Brawler's battle-96 prizes (rc-0137).
#[allow(dead_code)] // only the suites that start battle 96 on the opening reference
pub fn opening_with_release_items(name: &str) -> std::path::PathBuf {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let reference = manifest.join("../../../lab/references/rust-opening-cooking-original-assets");
    // Binary tests also include this module; only integration tests get Cargo's temp root.
    let tmp = option_env!("CARGO_TARGET_TMPDIR").expect("requires a Cargo integration test");
    let root = std::path::Path::new(tmp).join(name);
    let _ = fs::remove_dir_all(&root);
    copy_tree(&reference, &root);
    let table = manifest.join("data/release/item-table.json");
    hard_link_or_copy(&table, &root.join("item-table.json"));
    root
}

/// Copy every entry in `from` that `to` does not already supply, recursively.
/// The destination's existing files win, so a fixture's own profile/inventory
/// files survive an overlay of the repository content.
#[allow(dead_code)] // only the quest, reward and soccer fixtures overlay; other includes use `copy_tree`
pub fn copy_missing(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_missing(&entry.path(), &target);
        } else if !target.exists() {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}
