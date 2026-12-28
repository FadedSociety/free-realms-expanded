//! Round70 gameplay with the shipped PC supplement, costume definitions and quest gift pools.
use std::{fs, path::{Path, PathBuf}};

pub struct Package(pub PathBuf);

impl Package {
    pub fn new(tag: &str) -> Self {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"));
        let source = base.join("../../../lab/reports/round70-native-20261016T061000Z/content");
        let package = Self(std::env::temp_dir().join(format!("osfr-{tag}-{}", std::process::id())));
        fs::create_dir(&package.0).unwrap();
        for file in fs::read_dir(source).unwrap().flatten() {
            let src = file.path();
            if !src.is_file() { continue; }
            let to = package.0.join(file.file_name());
            if fs::hard_link(&src, &to).is_err() { fs::copy(src, to).unwrap(); }
        }
        for file in ["item-table.json", "item-table-supplement.json", "mystery_chests.json"] {
            let src = base.join("data/release").join(file);
            let to = package.0.join(file);
            if !to.exists() { fs::copy(src, to).unwrap(); }
        }
        package
    }
}

impl Drop for Package {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}
