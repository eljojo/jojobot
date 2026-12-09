//! Fictional fixture names and their source classifier, shared by the local gate and CI.

mod cast;
mod ordinary;
mod scanner;

pub use cast::{GREEK, ROSTER};
pub use ordinary::{ORDINANCES, ORDINARY};
pub use scanner::{
    bare_slugs_in, commits_without_card_trailer, handles_in, is_listed_slug, off_roster_handles_in,
    two_part_handles_in, unlisted_slugs_under_a_declared_kind_in, violations_in,
};

pub const ROSTER_FILE: &str = "crates/jojobot-roster/src/cast.rs";
pub const LEGACY_ROSTER_FILE: &str = "crates/jojobot-domain/tests/fixture_roster.rs";
pub const ORDINARY_FILE: &str = "crates/jojobot-roster/src/ordinary.rs";

/// Messages up to this commit are outside the handle gate's audit: it is the commit
/// of the `deploy-9.3.5` tag, so no message it covers can be rewritten.
pub const COMMIT_HANDLE_CHECK_BOUNDARY: &str = "90682d5b5";

/// A commit after this one must end with a `Card: work:q-<slug>` trailer. The
/// commits up to it were made before the trailer was required.
pub const CARD_TRAILER_BOUNDARY: &str = "f209ecb7c6f2c24d48c2b489e9632737a8fa5174";

/// A domain test holds this copy equal to EntityKind::ALL.
pub const KINDS: &[&str] = &[
    "person",
    "project",
    "place",
    "event",
    "work",
    "thing",
    "org",
    "topic",
    "bot",
    "pet",
    "rhythm",
    "promise",
    "machine",
    "view",
    "session",
    "thread",
    "decision",
    "role",
    "voucher",
    "challenge",
    "document",
    "list",
    "usage",
    "trip",
    "bot-request",
];

/// Every explicitly listed handle, for the CI audits of the catalog.
pub fn listed() -> impl Iterator<Item = &'static str> {
    ROSTER.iter().copied().chain(ordinary())
}

/// Ordinary exceptions name nobody and remain subject to the unused-entry audit.
pub fn ordinary() -> Vec<&'static str> {
    ORDINARY.iter().chain(ORDINANCES).copied().collect()
}

pub fn is_listed(handle: &str) -> bool {
    handle
        .split_once(':')
        .is_some_and(|(kind, slug)| KINDS.contains(&kind) && GREEK.contains(&slug))
        || listed().any(|entry| entry == handle)
}

/// The same refusal appears in the local gate and the CI source check.
pub fn refusal(violations: &[String]) -> String {
    format!(
        "handles outside the fictional roster — if the name is openly fictional, \
         add it to ROSTER (a name from the shows) or ORDINARY (a handle that names nobody) in a conscious diff; if it names anything real from the \
         operator's life, it must not enter this repo at all:\n{}",
        violations.join("\n")
    )
}

/// The constructor refusal is shared with the CI gate.
pub fn bare_refusal(bare: &[String]) -> String {
    format!(
        "these hand a bare slug to a handle constructor, so the name never appears as \
         `kind:slug` and the roster gate above has never seen it — write the handle \
         whole:\n{}",
        bare.join("\n")
    )
}

/// Declared kinds still require a slug from the same catalog.
pub fn declared_refusal(refused: &[String]) -> String {
    format!(
        "these hand a slug that is on neither ROSTER nor ORDINARY to a handle constructor \
         under a kind the call does not write out. If the name is openly fictional, add a \
         handle with it to ROSTER (a name from the shows) or ORDINARY (a handle that names \
         nobody) in a conscious diff; otherwise use a slug that is already there:\n{}",
        refused.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_greek_letter_is_listed_under_every_known_kind() {
        let letters = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega";
        for letter in letters.split_whitespace() {
            assert!(is_listed_slug(letter), "{letter}");
            for kind in KINDS {
                let handle = format!("{kind}:{letter}");
                assert!(is_listed(&handle), "{handle}");
            }
        }
        assert!(!is_listed(&format!("not-a-kind:{}", "alpha")));
        assert!(!is_listed(&format!("project:{}", "homer")));
    }

    #[test]
    fn the_recurring_cast_is_typed_and_available_without_ordinary_exceptions() {
        for (kind, slug) in [
            ("person", "maggie"),
            ("person", "moe"),
            ("person", "kent-brockman"),
            ("person", "cartman"),
            ("person", "peter"),
            ("person", "bob"),
            ("pet", "brian"),
            ("place", "bobs-burgers"),
            ("org", "springfield-elementary"),
            ("org", "springfield-nuclear-plant"),
        ] {
            let handle = format!("{kind}:{slug}");
            assert!(is_listed(&handle), "{handle}");
            assert!(!ordinary().contains(&handle.as_str()), "{handle}");
        }
        assert!(!is_listed(&format!("person:{}", "brian")));
        assert!(!is_listed(&format!("person:{}", "bobs-burgers")));
    }

    #[test]
    fn a_handle_has_a_boundary_and_an_unlisted_one_is_refused() {
        let unlisted = ["person", ":", "not-on-the-roster"].concat();
        assert_eq!(handles_in(&unlisted), vec![unlisted.clone()]);
        assert!(handles_in(&format!("url{unlisted}")).is_empty());
        let commits = vec![("abc".into(), format!("{unlisted} person:homer"))];
        assert_eq!(
            off_roster_handles_in(&commits),
            vec![format!("abc: {unlisted}")]
        );
    }

    /// The spelling is built from two parts so this source holds no handle.
    fn card() -> String {
        ["work", ":q-alpha"].concat()
    }

    #[test]
    fn a_card_trailer_line_in_the_final_paragraph_is_not_read_as_a_handle() {
        let message = format!("Subject\n\nBody.\n\nCard: {}\n", card());
        assert!(off_roster_handles_in(&[("abc".into(), message)]).is_empty());
    }

    #[test]
    fn only_the_exact_trailer_shape_is_exempt_from_the_handle_scan() {
        for (name, message) in [
            (
                "extra words",
                format!("Subject\n\nCard: {} and more", card()),
            ),
            (
                "in the body",
                format!("Subject\n\nCard: {}\n\nMore body.", card()),
            ),
            (
                "other kind",
                format!("Subject\n\nCard: {}", card().replace("work", "topic")),
            ),
            ("quoted in text", format!("Subject\n\nSee Card: {}", card())),
        ] {
            let found = off_roster_handles_in(&[("abc".into(), message)]);
            assert!(!found.is_empty(), "{name} must stay under the scan");
        }
    }

    #[test]
    fn another_line_in_the_trailer_paragraph_stays_under_the_scan() {
        let unlisted = ["person", ":", "not-on-the-roster"].concat();
        let message = format!("Subject\n\nCard: {}\nSee: {unlisted}", card());
        assert_eq!(
            off_roster_handles_in(&[("abc".into(), message)]),
            vec![format!("abc: {unlisted}")]
        );
    }

    #[test]
    fn a_commit_needs_a_card_trailer_in_its_final_paragraph() {
        let good = (
            "good".to_string(),
            format!("Subject\n\nBody.\n\nCard: {}\n", card()),
        );
        let bare = ("bare".to_string(), "Subject\n\nBody.".to_string());
        let subject_only = ("subject".to_string(), format!("Card: {}", card()));
        let words = (
            "words".to_string(),
            format!("Subject\n\nCard: {} x", card()),
        );
        let body = (
            "body".to_string(),
            format!("Subject\n\nCard: {}\n\nBody.", card()),
        );
        let found = commits_without_card_trailer(&[good, bare, subject_only, words, body]);
        assert_eq!(found, vec!["bare", "body", "subject", "words"]);
    }
}

/// Ordinary exceptions absent from the source files that can use them.
pub fn orphaned_ordinary_in(files: &[std::path::PathBuf]) -> std::io::Result<Vec<String>> {
    let corpus: String = files
        .iter()
        .filter(|f| {
            f.file_name().is_some_and(|n| n != "fixture_roster.rs")
                && !f.ends_with(ROSTER_FILE)
                && !f.ends_with(ORDINARY_FILE)
        })
        .map(std::fs::read_to_string)
        .collect::<std::io::Result<Vec<_>>>()?
        .concat();
    let found = handles_in(&corpus);
    let built = two_part_handles_in(&corpus);
    Ok(ordinary()
        .into_iter()
        .filter(|handle| !found.iter().any(|f| f == handle) && !built.iter().any(|b| b == handle))
        .map(str::to_string)
        .collect())
}

#[cfg(test)]
mod orphan_tests {
    #[test]
    fn ordinary_reports_unused_and_keeps_used_handles() {
        let root = std::env::temp_dir().join(format!("roster-orphans-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let entries = crate::ordinary();
        let used = entries[0];
        let unused = entries[1];
        let ordinary = root.join(crate::ORDINARY_FILE);
        std::fs::create_dir_all(ordinary.parent().unwrap()).unwrap();
        std::fs::write(&ordinary, format!("{used} {unused}")).unwrap();
        let source = root.join("case.rs");
        std::fs::write(&source, used).unwrap();
        let found = super::orphaned_ordinary_in(&[ordinary, source]).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert!(found.iter().any(|handle| handle == unused), "{found:?}");
        assert!(!found.iter().any(|handle| handle == used), "{found:?}");
    }
}
