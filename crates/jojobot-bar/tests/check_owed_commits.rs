//! **`scripts/check-owed-commits` lists every forge commit that names a release card
//! and whose patch is not on the trunk.**
//!
//! It reads the same release-item file as `scripts/check-landing`: `depends_on`
//! supplies the cards. A commit names its card in a `Card:` trailer. A commit is
//! landed when the trunk holds a commit with the same patch-id, never by ancestry:
//! a rebased landing changes the sha. Every case builds a scratch repository whose
//! history it knows, so the expected output is known before the tool runs.

use std::path::{Path, PathBuf};
use std::process::Command;

fn tool() -> PathBuf {
    PathBuf::new()
        .join(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/check-owed-commits")
}

fn git(dir: &Path, args: &[&str]) -> String {
    let ran = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Case")
        .env("GIT_AUTHOR_EMAIL", "case@example.invalid")
        .env("GIT_COMMITTER_NAME", "Case")
        .env("GIT_COMMITTER_EMAIL", "case@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        ran.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
    String::from_utf8_lossy(&ran.stdout).trim().to_string()
}

struct Forge {
    dir: PathBuf,
}

impl Forge {
    /// A repository whose `main` holds one base commit.
    fn new(tag: &str) -> Forge {
        let dir =
            std::env::temp_dir().join(jojobot_bar::scratch::name(&format!("jojobot-owed-{tag}")));
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("base.txt"), "base\n").unwrap();
        git(&dir, &["add", "base.txt"]);
        git(&dir, &["commit", "-q", "-m", "base"]);
        Forge { dir }
    }

    /// A commit that adds `file`, carrying `trailers` after a blank line.
    fn commit(&self, file: &str, subject: &str, trailers: &[&str]) -> String {
        std::fs::write(self.dir.join(file), format!("{file}\n")).unwrap();
        git(&self.dir, &["add", file]);
        let message = if trailers.is_empty() {
            subject.to_string()
        } else {
            format!("{subject}\n\n{}", trailers.join("\n"))
        };
        git(&self.dir, &["commit", "-q", "-m", &message]);
        git(&self.dir, &["rev-parse", "HEAD"])
    }

    fn branch(&self, name: &str, from: &str) {
        git(&self.dir, &["checkout", "-q", "-b", name, from]);
    }

    fn switch(&self, name: &str) {
        git(&self.dir, &["checkout", "-q", name]);
    }

    /// Land `sha` on main the way a carry does: a cherry-pick, so the sha changes
    /// and the patch does not.
    fn land(&self, sha: &str) {
        self.switch("main");
        git(&self.dir, &["cherry-pick", "-x", sha]);
    }

    /// Run the check; returns (exit code, stdout, stderr).
    fn check(&self, release: &str) -> (i32, String, String) {
        let file = self.dir.join("release.json");
        std::fs::write(&file, release).unwrap();
        let out = Command::new(tool())
            .args(["main", "--release"])
            .arg(&file)
            .current_dir(&self.dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .output()
            .expect("the check runs");
        std::fs::remove_file(&file).unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    }
}

impl Drop for Forge {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const CARD: &str = "work:alpha";
const RELEASE: &str = r#"{"depends_on": "work:gamma, work:alpha"}"#;

#[test]
fn card_admission_matches_the_inventory_trailer_language() {
    let card = ["work", ":q-alpha"].concat();
    for (tag, tail, admitted) in [
        ("valid", format!("Card: {card}"), true),
        ("other-trailer", format!("Card: {card}\nNote: alpha"), true),
        (
            "continuation",
            format!("Card: {card}\n continuation"),
            false,
        ),
        (
            "prose",
            format!("Card: {card}\nFirst line.\nSecond line.\nThird line."),
            false,
        ),
    ] {
        let forge = Forge::new(tag);
        forge.branch("lisa-one", "main");
        let sha = forge.commit("one.txt", "Add a donut", &[&tail]);
        let message = git(&forge.dir, &["show", "-s", "--format=%B", &sha]);
        let missing = jojobot_roster::commits_without_card_trailer(&[(sha.clone(), message)]);
        assert_eq!(missing.is_empty(), admitted, "{tag}: {missing:?}");
        let release = format!(r#"{{"depends_on": "{card}"}}"#);
        let (code, out, err) = forge.check(&release);
        if admitted {
            assert_eq!(code, 1, "{tag}: {out} {err}");
            assert!(
                out.contains(&card) && out.contains(&sha[..12]),
                "{tag}: {out}"
            );
        } else {
            assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""), "{tag}");
        }
    }
}

/// One card, two commits on two branches. The first lands by cherry-pick (a new
/// sha, the same patch); the second does not land.
fn two_commits() -> (Forge, String, String) {
    let forge = Forge::new("two");
    forge.branch("lisa-one", "main");
    let landed = forge.commit(
        "one.txt",
        "Add the first donut",
        &[&format!("Card: {CARD}")],
    );
    forge.branch("lisa-two", "main");
    let owed = forge.commit(
        "two.txt",
        "Add the second donut",
        &[&format!("Card: {CARD}")],
    );
    forge.land(&landed);
    (forge, landed, owed)
}

#[test]
fn names_the_commit_whose_patch_is_not_on_the_trunk_and_only_it() {
    let (forge, landed, owed) = two_commits();
    let (code, out, err) = forge.check(RELEASE);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains(CARD), "{out}");
    assert!(out.contains(&owed[..12]), "{out}");
    assert!(out.contains("second donut"), "{out}");
    // The landed commit's own sha is off the trunk, and the check must not name it.
    assert!(!out.contains(&landed[..12]), "{out}");
    assert!(!out.contains("first donut"), "{out}");
}

#[test]
fn prints_nothing_when_every_commit_has_landed() {
    let (forge, _landed, owed) = two_commits();
    forge.land(&owed);
    let (code, out, err) = forge.check(RELEASE);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
}

#[test]
fn a_landing_with_a_different_sha_and_base_still_counts_as_landed() {
    // The trunk moved on before the cherry-pick, so the landed commit has another
    // parent as well as another sha. Only the patch-id still matches.
    let forge = Forge::new("moved");
    forge.branch("lisa-one", "main");
    let sha = forge.commit(
        "one.txt",
        "Add the first donut",
        &[&format!("Card: {CARD}")],
    );
    forge.switch("main");
    forge.commit("other.txt", "Unrelated trunk work", &[]);
    forge.land(&sha);
    let (code, out, err) = forge.check(RELEASE);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
}

#[test]
fn a_commit_on_the_trunk_by_ancestry_is_not_owed() {
    let forge = Forge::new("ancestry");
    forge.commit(
        "one.txt",
        "Add the first donut",
        &[&format!("Card: {CARD}")],
    );
    let (code, out, err) = forge.check(RELEASE);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
}

#[test]
fn a_commit_the_release_drops_is_not_owed() {
    let (forge, _landed, owed) = two_commits();
    let release = format!(
        r#"{{"depends_on": "{CARD}", "dropped": "{}"}}"#,
        &owed[..10]
    );
    let (code, out, err) = forge.check(&release);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
}

#[test]
fn a_trunk_commit_that_replaces_the_commit_accounts_for_it() {
    // A squash: the trunk's patch differs, so the replacement names the sha.
    let (forge, _landed, owed) = two_commits();
    forge.switch("main");
    forge.commit(
        "squashed.txt",
        "Add the second donut, squashed",
        &[
            &format!("Card: {CARD}"),
            &format!("Replaces: {}", &owed[..12]),
        ],
    );
    let (code, out, err) = forge.check(RELEASE);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
}

#[test]
fn a_commit_naming_a_card_outside_the_release_is_ignored() {
    let forge = Forge::new("other-card");
    forge.branch("lisa-one", "main");
    forge.commit("one.txt", "Add a donut", &["Card: work:beta"]);
    let (code, out, err) = forge.check(RELEASE);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
}

#[test]
fn only_a_trailer_names_a_card_never_a_line_in_the_body() {
    let forge = Forge::new("body");
    forge.branch("lisa-one", "main");
    std::fs::write(forge.dir.join("one.txt"), "one\n").unwrap();
    git(&forge.dir, &["add", "one.txt"]);
    git(
        &forge.dir,
        &[
            "commit",
            "-q",
            "-m",
            &format!("Add a donut\n\nCard: {CARD}\n\nThis paragraph is the last one."),
        ],
    );
    let (code, out, err) = forge.check(RELEASE);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
}

#[test]
fn names_each_card_with_its_owed_commits() {
    let forge = Forge::new("two-cards");
    forge.branch("lisa-one", "main");
    let first = forge.commit(
        "one.txt",
        "Add the first donut",
        &[&format!("Card: {CARD}")],
    );
    forge.branch("lisa-two", "main");
    let second = forge.commit("two.txt", "Add a pie", &["Card: work:beta"]);
    let release = format!(r#"{{"depends_on": "{CARD}, work:beta"}}"#);
    let (code, out, err) = forge.check(&release);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains(CARD) && out.contains("work:beta"), "{out}");
    assert!(
        out.contains(&first[..12]) && out.contains(&second[..12]),
        "{out}"
    );
}

#[test]
fn a_release_that_cannot_be_read_is_exit_4() {
    let forge = Forge::new("unreadable");
    let (code, _out, err) = forge.check("not json");
    assert_eq!(code, 4, "{err}");
    let (code, _out, err) = forge.check(r#"{"depends_on": 7}"#);
    assert_eq!(code, 4, "{err}");
}

#[test]
fn landing_gate_inventory_requires_a_trunk_only_when_release_cards_are_named() {
    let forge = Forge::new("no-trunk");
    let file = forge.dir.join("release.json");
    for (release, expected) in [(RELEASE, 4), ("{}", 0)] {
        std::fs::write(&file, release).unwrap();
        let out = Command::new(tool())
            .args(["no-such-trunk", "--release"])
            .arg(&file)
            .current_dir(&forge.dir)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected), "{release}: {out:?}");
        if expected == 0 {
            assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
        }
    }
}

#[test]
fn landing_invokes_the_inventory_and_does_not_treat_owed_work_as_a_red_gate() {
    let script = tool().with_file_name("check-landing");
    let code = r#"
import importlib.machinery, importlib.util, sys, tempfile, json
loader=importlib.machinery.SourceFileLoader('landing', sys.argv[1])
spec=importlib.util.spec_from_loader('landing', loader)
m=importlib.util.module_from_spec(spec);loader.exec_module(m)
calls=[]
class Result:
    returncode=1
def run(args):
    calls.append(args)
    return Result()
m.subprocess.run=run
with tempfile.NamedTemporaryFile(mode='w', suffix='.json') as release:
    json.dump({}, release);release.flush()
    m.wr.API='fixture'
    m.head_omissions=lambda trunk, known: set()
    m.newest_verdict=lambda trunk: None
    m.wr.resolve=lambda trunk: (f'{trunk} at the forge', trunk)
    sys.argv=['check-landing','carry','--release',release.name]
    assert m.main()==0
    assert calls[0][2:]==['carry at the forge','--release',release.name], calls
assert calls[0][1].endswith('/check-owed-commits')
Result.returncode=4
try:
    m.owed_inventory('carry','release.json')
except ValueError:
    pass
else:
    raise AssertionError('an unreadable inventory must refuse')
"#;
    let ran = Command::new("python3")
        .args(["-c", code])
        .arg(script)
        .output()
        .unwrap();
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
}
