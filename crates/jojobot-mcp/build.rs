//! Stamp the running build's identity into the binary, for `ping` to report.
//!
//! `JOJOBOT_BUILD` from the environment, which is how the nix package supplies
//! it — a deployed binary is exactly the one nobody can inspect from the
//! outside. Otherwise `unknown`, which is a real answer: a build that cannot
//! say what it is says that, rather than reporting something plausible.
//!
//! Nothing here reaches the network, and nothing it emits describes anything
//! but jojobot's own binary.

fn main() {
    release_notes();
    skills();
    println!("cargo:rerun-if-env-changed=JOJOBOT_BUILD");

    let build = std::env::var("JOJOBOT_BUILD")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "unknown".to_string());

    println!("cargo:rustc-env=JOJOBOT_BUILD={build}");
}

// Numeric release order is newest first; file names within a release are ascending.
fn release_notes() {
    use std::{env, fs, path::PathBuf};

    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("release-notes");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut releases: Vec<_> = fs::read_dir(&root)
        .expect("the notes directory reads")
        .map(|entry| {
            let path = entry.expect("a deploy folder reads").path();
            let name = path.file_name().unwrap().to_str().unwrap();
            let version: Vec<u32> = name
                .strip_prefix("deploy-")
                .expect("a deploy folder")
                .split('.')
                .map(|part| part.parse().expect("a release number"))
                .collect();
            (version, path)
        })
        .collect();
    releases.sort_by(|a, b| b.0.cmp(&a.0));
    let mut source = String::from("pub(crate) const SHIPPED: &[(&str, &str)] = &[\n");
    for (_, folder) in releases {
        let mut files: Vec<_> = fs::read_dir(folder)
            .expect("a deploy folder reads")
            .map(|entry| entry.expect("a note reads").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
            .collect();
        files.sort();
        for path in files {
            let id = path.file_stem().unwrap().to_str().unwrap();
            source.push_str(&format!("({id:?}, include_str!({path:?})),\n"));
        }
    }
    source.push_str("];\n");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("release_notes.rs"),
        source,
    )
    .expect("the shipped notes table writes");
}

// Each page is one skill, named by its file. The header is read here and the
// rest of the file is the body, byte for byte.
fn skills() {
    use std::{env, fs, path::PathBuf};

    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("skills");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut pages: Vec<(u32, String, String)> = fs::read_dir(&root)
        .expect("the skills directory reads")
        .map(|entry| entry.expect("a skill page reads").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .map(|path| {
            let name = path.file_stem().unwrap().to_str().unwrap().to_string();
            let page = fs::read_to_string(&path).expect("a skill page is text");
            let (header, body) = page
                .strip_prefix("---\n")
                .and_then(|rest| rest.split_once("\n---\n"))
                .unwrap_or_else(|| panic!("{name}: a page opens with a header between --- lines"));
            let (mut position, mut when_to_use) = (None, None);
            let (mut covers, mut for_bots) = (String::new(), Vec::new());
            for line in header.lines() {
                let (key, value) = line
                    .split_once(": ")
                    .unwrap_or_else(|| panic!("{name}: `{line}` is not `key: value`"));
                match key {
                    "position" => position = Some(value.parse().expect("a position is a number")),
                    "when_to_use" => when_to_use = Some(value),
                    "offers" => {
                        let (act, line) = value.split_once(' ').expect("an act and its line");
                        covers.push_str(&format!("(Act::{act}, crate::teaching::{line}),"));
                    }
                    "for_bots" => for_bots.extend(value.split(", ")),
                    _ => panic!("{name}: `{key}` is not a key of a skill page"),
                }
            }
            let position = position.unwrap_or_else(|| panic!("{name}: no position"));
            let when_to_use = when_to_use.unwrap_or_else(|| panic!("{name}: no when_to_use"));
            let skill = format!(
                "Skill {{ name: {name:?}, when_to_use: {when_to_use:?}, body: {body:?}, \
                 covers: &[{covers}], for_bots: &{for_bots:?} }},\n"
            );
            (position, name, skill)
        })
        .collect();
    pages.sort();
    let mut source = String::from(
        "/// Every skill this build ships, in the order the index lists them.\n\
         pub const SKILLS: &[Skill] = &[\n",
    );
    source.extend(pages.into_iter().map(|(_, _, skill)| skill));
    source.push_str("];\n");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("skills.rs"),
        source,
    )
    .expect("the shipped skills table writes");
}
