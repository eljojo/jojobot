//! The format check reads the user stories, which no `mod` line names.

use std::fs;
use std::path::Path;
use std::process::Command;

fn check(root: &Path) -> std::process::Output {
    Command::new(env!("CARGO"))
        .args(jojobot_bar::static_checks::format_check_args(root).expect("the stories list"))
        .current_dir(root)
        .output()
        .expect("cargo fmt starts")
}

#[test]
fn an_unformatted_story_file_fails_the_format_check() {
    let root = std::env::temp_dir().join(jojobot_bar::scratch::name("jojobot-bar-story-format"));
    let stories = root.join("crates/jojobot/tests/user_stories");
    fs::create_dir_all(&stories).expect("the stories folder");
    fs::create_dir_all(root.join("src")).expect("the source folder");
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n",
    )
    .expect("the manifest");
    fs::write(root.join("src/lib.rs"), "pub fn sample() {}\n").expect("the library");

    fs::write(stories.join("loose.rs"), "fn   loose( ) {}\n").expect("a story");
    let loose = check(&root);
    fs::write(stories.join("loose.rs"), "fn loose() {}\n").expect("a story");
    let tidy = check(&root);
    fs::remove_dir_all(&root).expect("the sample is removed");

    assert!(!loose.status.success(), "an unformatted story passed");
    assert!(
        String::from_utf8_lossy(&loose.stdout).contains("loose.rs"),
        "the check does not name the story: {loose:?}"
    );
    assert!(tidy.status.success(), "a formatted story failed: {tidy:?}");
}
