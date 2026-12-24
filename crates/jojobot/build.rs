//! Find the user stories by their folder, so a new story file runs with no
//! other edit. `tests/user_stories.rs` includes the table this writes.
//!
//! **Each module names its file.** A test target's root file does not get the
//! `foo.rs` + `foo/` convention. rustfmt does not follow the include, so the
//! format check is given these files by name.

use std::{env, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("tests/user_stories");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files: Vec<_> = fs::read_dir(&root)
        .expect("the stories folder reads")
        .map(|entry| entry.expect("a story reads").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    files.sort();
    let mut source = String::new();
    for path in files {
        let name = path.file_stem().unwrap().to_str().unwrap();
        source.push_str(&format!("#[path = {path:?}]\nmod {name};\n"));
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("user_stories.rs"),
        source,
    )
    .expect("the stories table writes");
}
