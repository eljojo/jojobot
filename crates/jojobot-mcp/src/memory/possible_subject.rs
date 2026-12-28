//! **A claim whose words name another known thing — said on the write that
//! filed it** (card 1833).
//!
//! A fact about an object can land on the company that services it, with the
//! object named only in the claim's own words. The write is not refused: the
//! claim may be exactly where it belongs. What the receipt owes the writer is
//! the other candidate and the route that moves a claim.

use super::written::Landed;
use super::*;
use crate::answer::compose::{Layer, Weight};
use crate::teaching::ledger_key;

/// The lesson a thing's note is, with the thing's permanent id behind it, so a rename between
/// two writes does not tell it again.
pub(super) const NOTED_DOMAIN: &str = "possible-subject:";

/// **How many things one note names.** A claim whose words carry a dozen rare
/// words would otherwise bury the receipt. Things past it are not named, so a later claim can
/// still name them.
const NAMED_AT_MOST: usize = 3;

/// **The words of a claim a reader could find a thing named in**: its content and
/// the values of its fields that do not describe it.
pub(super) fn claim_text(fact: &Fact) -> String {
    let describing = crate::seed::describing_keys();
    let mut text = fact.content.clone();
    for (key, value) in &fact.fields {
        if !describing.contains(key) {
            text.push('\n');
            text.push_str(value);
        }
    }
    text
}

/// **Whether the claim already points at `id`**: it is the subject, the subject's
/// parent, a ref, the edge's object, or a handle written into the words. The one
/// answer the possible-subject note and the missed-key sentence both ask.
pub(super) fn points_at(fact: &Fact, parent: Option<&EntityId>, text: &str, id: &EntityId) -> bool {
    id == &fact.subject
        || parent == Some(id)
        || fact.refs.contains(id)
        || fact.edge.as_ref().is_some_and(|edge| &edge.object == id)
        // A handle written into the words is a link to that thing.
        || text.contains(id.as_str())
}

impl Landed<'_> {
    /// **Name each known thing whose whole name or alias the words of `facts` say**, beside the
    /// claim that does not point at it already. Each is named once a run, and a note that does not
    /// ship leaves its things for a later write.
    ///
    /// One shared word is not enough: a claim with details holds hundreds of words, and nearly
    /// every one is rare in some kind of a small store.
    pub(super) fn possible_subject<'a>(
        &self,
        facts: impl IntoIterator<Item = &'a Fact>,
    ) -> Option<Layer> {
        let known = self.or_left("possible_subject_note", self.now.rows());
        let told = |lesson: &str| self.call.server.told(&self.call.caller, lesson);
        let (mut notes, mut lessons) = (Vec::new(), Vec::new());
        for fact in facts {
            let text = claim_text(fact);
            // **The subject's parent is where a claim on its child belongs**: a check-in on a
            // rhythm says what was done to the thing the rhythm keeps up. A parent's children are
            // not left out; a claim on the parent that names one may belong on the child.
            let subject = known.iter().find(|entity| entity.id == fact.subject);
            let parent = subject.and_then(|entity| entity.parent.as_ref());
            let named = jojobot_domain::memory::words::named_in_full(&text, &known).into_iter();
            let untold = named
                .filter(|entity| !points_at(fact, parent, &text, &entity.id))
                .filter_map(|entity| {
                    // A thing the build supplies has no permanent id: it is part of the software
                    // and not a place the operator's claim could belong.
                    let lesson = ledger_key(NOTED_DOMAIN, entity.badge.as_ref()?);
                    (!told(&lesson)).then_some((entity.id.as_str(), lesson))
                });
            let named: Vec<_> = untold.take(NAMED_AT_MOST).collect();
            let named: Vec<_> = named
                .into_iter()
                .filter(|(_, lesson)| !lessons.contains(lesson))
                .collect();
            let Some((first, _)) = named.first() else {
                continue;
            };
            let things: Vec<_> = named.iter().map(|(thing, _)| *thing).collect();
            notes.push(format!(
                "This claim is filed on {} and its content or fields also name {}. It is recorded \
                 where you filed it and nothing was refused. If it belongs on {first} instead, \
                 capture it there with derived_from {}, then archive this one with update_fact \
                 (status: archived).",
                fact.subject,
                things.join(", "),
                fact.address(),
            ));
            lessons.extend(named.into_iter().map(|(_, lesson)| lesson));
        }
        let note = Layer::note("possible_subject_note", notes.join("\n\n"));
        let mut note = note.weighing(Weight::Suggestion);
        note.lessons = lessons;
        (!notes.is_empty()).then_some(note)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::memory::testing::*;
    use serde_json::json;

    const WORDS: &str = "The furnace's service is due in March";

    /// A session that knows the furnace and the company that services it.
    async fn known(jojobot: &Jojobot) {
        ensure(jojobot, "thing:the-furnace").await;
        ensure(jojobot, "org:mr-plow").await;
    }

    /// A session that has been told its first-contact teaching. That teaching is
    /// outside the budget and crowds a suggestion out of a session's first
    /// receipt, so a case about the note starts from a session past it.
    async fn booted_taught(jojobot: &Jojobot, slug: &'static str) -> String {
        let sid = booted(jojobot, slug).await;
        capture_as(
            jojobot,
            &sid,
            capture_args("thing:the-furnace", "keeps the house warm"),
        )
        .await;
        sid
    }

    async fn capture_on(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
        let sid = args["sid"].as_str().map(str::to_string);
        let answer = jojobot.call("capture", args).await.expect("capture ok");
        delivered(jojobot, answer, sid.as_deref(), "capture").await
    }

    async fn capture_as(
        jojobot: &Jojobot,
        sid: &str,
        mut args: serde_json::Value,
    ) -> serde_json::Value {
        ensure(jojobot, args["subject"].as_str().expect("a subject")).await;
        if let Some(object) = args["object"].as_str() {
            ensure(jojobot, object).await;
        }
        args["sid"] = serde_json::json!(sid.to_string());
        capture_on(jojobot, args).await
    }

    async fn edited(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
        let sid = args["sid"].as_str().map(str::to_string);
        let answer = jojobot.call("update_fact", args).await.expect("update ok");
        delivered(jojobot, answer, sid.as_deref(), "update_fact").await
    }

    fn noted(receipt: &serde_json::Value) -> Option<&str> {
        receipt["possible_subject_note"].as_str()
    }

    /// **A claim filed on one thing that names another in its words says so.**
    /// `thing:the-furnace` is known and `org:mr-plow` holds the claim; the words
    /// carry `furnace`. The note names the furnace, carries the claim's address
    /// to move from, and the write still lands.
    ///
    /// Each negative sits beside this positive in the same read, on a fresh
    /// session each so that the once-per-session rule is not what silences it:
    /// the furnace as the claim's edge object, as a ref, as a mention in the
    /// words, as the subject itself, and words that match nothing.
    #[tokio::test]
    async fn a_claim_naming_another_thing_is_noted_unless_the_claim_already_points_at_it() {
        let jojobot = handler();
        known(&jojobot).await;
        for slug in [
            "gamma", "delta", "epsilon", "omega", "sigma", "psi", "kappa", "lambda",
        ] {
            make_bot(&jojobot, slug).await;
        }
        let session = |slug: &'static str| {
            let jojobot = &jojobot;
            async move { booted_taught(jojobot, slug).await }
        };

        let positive = session("gamma").await;
        let filed = capture_on(
            &jojobot,
            with_args(capture_args("org:mr-plow", WORDS), json!({"sid": positive})),
        )
        .await;
        assert_ne!(filed["status"], "blocked", "the write lands: {filed}");
        let note = noted(&filed).unwrap_or_else(|| panic!("a note names the furnace: {filed}"));
        assert!(note.contains("thing:the-furnace"), "{note}");
        let address = filed["address"].as_str().expect("an address");
        assert!(note.contains(address), "the note names the claim: {note}");
        assert!(note.contains("derived_from"), "the route is named: {note}");
        assert!(
            note.contains("archive"),
            "the route ends in archive: {note}"
        );

        // A field's value is read as the content is.
        let in_a_field = session("kappa").await;
        let filed = capture_on(
            &jojobot,
            with_args(
                capture_args("org:mr-plow", "Invoices are paid on the first of the month"),
                json!({"sid": in_a_field,"fields": {"next_visit": WORDS.to_string()}}),
            ),
        )
        .await;
        let note = noted(&filed).unwrap_or_else(|| panic!("a field names the furnace: {filed}"));
        assert!(note.contains("thing:the-furnace"), "{note}");

        let cases: Vec<(&str, serde_json::Value)> = vec![
            (
                "delta",
                with_args(
                    capture_args("org:mr-plow", WORDS),
                    json!({"shape": "about","object": "thing:the-furnace"}),
                ),
            ),
            (
                "epsilon",
                with_args(
                    capture_args("org:mr-plow", WORDS),
                    json!({"refs": ["thing:the-furnace"]}),
                ),
            ),
            (
                "omega",
                capture_args(
                    "org:mr-plow",
                    "@thing:the-furnace is due for service in March",
                ),
            ),
            ("sigma", capture_args("thing:the-furnace", WORDS)),
            (
                "psi",
                capture_args("org:mr-plow", "Invoices are paid on the first of the month"),
            ),
            // The details are not read, so a thing named only there is not noted.
            (
                "lambda",
                with_args(
                    capture_args("org:mr-plow", "Invoices are paid on the first of the month"),
                    json!({"details": WORDS}),
                ),
            ),
        ];
        for (slug, args) in cases {
            let sid = session(slug).await;
            let receipt = capture_on(&jojobot, with_args(args, json!({"sid": sid}))).await;
            assert_ne!(receipt["status"], "blocked", "{slug}: {receipt}");
            assert!(
                noted(&receipt).is_none(),
                "{slug} carries no note: {receipt}"
            );
        }
    }

    /// **A claim that shares only single words with other things is not noted.**
    /// A long look-back holds `chairs`, `kitchen`, `floor` and `springfield`, and
    /// a thing, a project and an org each wear one of them in their names. None is named in
    /// full, so no note. The positive sits in the same read: the same long claim
    /// with one thing's whole name added is noted for that thing alone.
    #[tokio::test]
    async fn a_long_claim_sharing_single_words_is_not_noted_and_one_naming_a_thing_is() {
        let jojobot = handler();
        for handle in [
            "thing:dining-chairs",
            "project:kitchen-floor",
            "org:springfield-movers",
            "org:mr-plow",
        ] {
            ensure(&jojobot, handle).await;
        }
        let words = "Looked back on the week: the chairs were scuffed, the kitchen is clean, the \
                     floor was waxed and Springfield was quiet.";
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;
        let single = booted_taught(&jojobot, "gamma").await;
        let receipt = capture_as(&jojobot, &single, capture_args("org:mr-plow", words)).await;
        assert_ne!(receipt["status"], "blocked", "{receipt}");
        assert!(
            noted(&receipt).is_none(),
            "single words draw no note: {receipt}"
        );

        let named = booted_taught(&jojobot, "delta").await;
        let said = format!("{words} The dining chairs are next.");
        let receipt = capture_as(&jojobot, &named, capture_args("org:mr-plow", &said)).await;
        let note = noted(&receipt).unwrap_or_else(|| panic!("the whole name is noted: {receipt}"));
        assert!(note.contains("thing:dining-chairs"), "{note}");
        assert!(!note.contains("org:springfield-movers"), "{note}");
        assert!(!note.contains("project:kitchen-floor"), "{note}");
    }

    /// **A thing is named once per session, and a new session is told again.**
    /// The second claim in the session names the furnace too and carries no
    /// note; a claim that names a different thing in the same session still
    /// does; another session meets the furnace's note afresh, because the
    /// ledger is the session's own.
    #[tokio::test]
    async fn a_thing_is_named_once_a_session() {
        let jojobot = handler();
        known(&jojobot).await;
        ensure(&jojobot, "pet:snowball").await;
        make_bot(&jojobot, "gamma").await;
        make_bot(&jojobot, "delta").await;
        let (first, second) = (
            booted_taught(&jojobot, "gamma").await,
            booted_taught(&jojobot, "delta").await,
        );
        let file = |sid: &str, words: &str| {
            let args = with_args(
                capture_args("org:mr-plow", words),
                json!({"sid": sid.to_string()}),
            );
            let jojobot = &jojobot;
            async move { capture_on(jojobot, args).await }
        };

        let once = file(&first, WORDS).await;
        assert!(noted(&once).is_some(), "the first claim is noted: {once}");
        let again = file(&first, "The furnace was cleaned in April").await;
        assert!(
            noted(&again).is_none(),
            "the furnace is not named twice: {again}"
        );
        let other = file(&first, "The snowball sleeps by the old stove").await;
        let other_note = noted(&other).unwrap_or_else(|| panic!("a new thing is named: {other}"));
        assert!(other_note.contains("pet:snowball"), "{other_note}");
        assert!(!other_note.contains("thing:the-furnace"), "{other_note}");

        let fresh = file(&second, WORDS).await;
        assert!(noted(&fresh).is_some(), "another session is told: {fresh}");
    }

    /// **New content on an existing claim is read the same way.** Another
    /// session filed the claim with the furnace in its words, so this session's
    /// ledger is unspent. An edit that leaves the content alone carries no note
    /// although the claim names the furnace; the edit that sends new content
    /// carries it.
    #[tokio::test]
    async fn an_edit_that_sends_content_is_noted_and_one_that_does_not_is_not() {
        let jojobot = handler();
        known(&jojobot).await;
        make_bot(&jojobot, "gamma").await;
        let filing = booted(&jojobot, "gamma").await;
        let filed = capture_as(&jojobot, &filing, capture_args("org:mr-plow", WORDS)).await;
        let address = filed["address"].as_str().expect("an address").to_string();

        let untouched = edited(
            &jojobot,
            with_args(
                update_args(&address),
                json!({"details": "A note about the invoices"}),
            ),
        )
        .await;
        assert_ne!(untouched["status"], "blocked", "{untouched}");
        assert!(noted(&untouched).is_none(), "no new content: {untouched}");

        let edited = edited(
            &jojobot,
            with_args(update_args(&address), json!({"content": "The furnace's service moved to April","provenance": "inference"})),
        )
        .await;
        let note = noted(&edited).unwrap_or_else(|| panic!("the edit is noted: {edited}"));
        assert!(note.contains("thing:the-furnace"), "{note}");
        assert!(note.contains(&address), "{note}");
    }

    /// **The things the build supplies are never named.** `view:ready` is known
    /// to the shipped handler and carries the rare word `ready`; a claim saying
    /// the order is ready names no place it could belong. The positive sits
    /// beside it: the same handler names a stored thing from the same kind of
    /// words.
    #[tokio::test]
    async fn a_thing_the_build_supplies_is_never_named() {
        let jojobot = handler_shipped();
        let listed = jojobot.reads.list_entities(None).expect("list");
        assert!(
            listed.iter().any(|e| e.id.as_str() == "view:ready"),
            "the build supplies view:ready: {listed:?}"
        );
        known(&jojobot).await;
        let supplied = capture_on(
            &jojobot,
            capture_args("org:mr-plow", "The order is ready for pickup"),
        )
        .await;
        assert_ne!(supplied["status"], "blocked", "{supplied}");
        assert!(noted(&supplied).is_none(), "{supplied}");
        let stored = capture_on(&jojobot, capture_args("org:mr-plow", WORDS)).await;
        assert!(
            noted(&stored).is_some(),
            "a stored thing is named: {stored}"
        );
    }

    /// **A claim on a child that names its parent is where it belongs.** A
    /// rhythm lives under the thing it keeps up, and a check-in says what was
    /// done to that thing. Over the rooms' seeded claims every note was this
    /// one. The negative sits beside its positives in the same read: the same
    /// words on an unrelated subject name the parent, and a claim on the parent
    /// that names a child still names it, because that claim may belong on the
    /// child.
    #[tokio::test]
    async fn a_claim_naming_its_subjects_parent_is_not_noted() {
        let jojobot = handler();
        ensure(&jojobot, "person:randy").await;
        ensure(&jojobot, "org:mr-plow").await;
        let created = json_of(
            &jojobot
                .call("add_entity", with_args(add_args("rhythm", "call-randy", "Call Randy"), json!({"parent": "person:randy","sets": ([
                            ("name", "Call Randy"),
                            ("cadence_days", "7"),
                            ("advances_from", "check_in_date"),
                            ("counts_from", "2025-12-30"),
                            ("last_check_in", "2025-12-30"),
                        ]
                        .into_iter()
                        .map(|(key, value)| (key.to_string(), value.to_string()))
                        .collect::<std::collections::BTreeMap<_, _>>()),"sid": writing_as(&jojobot)})))
                .await
                .expect("add ok"),
        );
        assert_ne!(created["status"], "blocked", "{created}");

        let words = "Called Randy about the schedule";
        let on_the_child = capture_on(&jojobot, capture_args("rhythm:call-randy", words)).await;
        assert_ne!(on_the_child["status"], "blocked", "{on_the_child}");
        assert!(noted(&on_the_child).is_none(), "{on_the_child}");

        let unrelated = capture_on(&jojobot, capture_args("org:mr-plow", words)).await;
        let note = noted(&unrelated).unwrap_or_else(|| panic!("an unrelated subject: {unrelated}"));
        assert!(note.contains("person:randy"), "{note}");

        let on_the_parent = capture_on(
            &jojobot,
            capture_args("person:randy", "The Call Randy loop is overdue"),
        )
        .await;
        let note =
            noted(&on_the_parent).unwrap_or_else(|| panic!("the child is named: {on_the_parent}"));
        assert!(note.contains("rhythm:call-randy"), "{note}");
    }

    /// **A wrong subject outranks the hint about a dependency that can never
    /// finish.** A receipt ships one suggestion, so a capture that earns both
    /// serves the note and names the hint as left out.
    #[tokio::test]
    async fn a_wrong_subject_outranks_the_hint_about_a_dependency_that_cannot_finish() {
        let jojobot = handler();
        known(&jojobot).await;
        ensure(&jojobot, "thing:beta").await;
        make_bot(&jojobot, "gamma").await;
        let sid = booted_taught(&jojobot, "gamma").await;

        let filed = capture_on(
            &jojobot,
            with_args(
                capture_args("org:mr-plow", WORDS),
                json!({"sid": sid,"sets": {"depends_on": "thing:beta"}}),
            ),
        )
        .await;

        assert!(
            noted(&filed).is_some(),
            "the wrong subject is told: {filed}"
        );
        assert!(filed.get("hint").is_none(), "{filed}");
        assert!(
            filed["left_out"].to_string().contains("\"hint\""),
            "the hint was earned and gave way: {filed}"
        );
    }
}

#[cfg(test)]
pub(crate) mod testing;
