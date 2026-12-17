//! Mail search admission, payload and filtering.

use super::*;

/// **The write-only rail, opened.** A finding filed in a message comes back
/// in the same ranked list as the fact, entity and prose hits — which is the
/// whole slice: a later session finds context it did not know to look for.
/// And it arrives unmistakably as mail: its box, its state, its sender, and
/// the id `read_message` takes.
#[tokio::test]
async fn a_message_comes_back_in_the_same_ranked_list() {
    let index = index_of(vec![alpha_scan("runs the kiln on Tuesdays")]);
    index
        .mail(&[message(
            "42",
            "pm",
            "dev (implementer)",
            Some("the kiln slice"),
            "The kiln rebuild landed; the damper is still hand-cut.",
            MessageState::Read,
        )])
        .expect("ingest mail");

    let hits = index.search(&asking_for_mail("damper")).expect("search ok");
    let Some(Hit::Message { message, snippet }) =
        hits.iter().find(|h| matches!(h, Hit::Message { .. }))
    else {
        panic!("the message must be a hit: {hits:?}")
    };
    assert_eq!(
        message.id.as_str(),
        "42",
        "…carrying the id read_message takes"
    );
    assert_eq!(message.mailbox.as_str(), "pm", "…and which box it is in");
    assert_eq!(
        message.state,
        MessageState::Read,
        "…and what state it is in"
    );
    assert_eq!(message.sender, "dev (implementer)");
    assert_eq!(message.subject.as_deref(), Some("the kiln slice"));
    assert!(snippet.to_lowercase().contains("damper"), "got {snippet:?}");

    // One list: the same query reaches mail and memory together.
    let mixed = index.search(&asking_for_mail("kiln")).expect("search ok");
    assert!(
        mixed.iter().any(|h| matches!(h, Hit::Fact { .. })),
        "{mixed:?}"
    );
    assert!(
        mixed.iter().any(|h| matches!(h, Hit::Message { .. })),
        "{mixed:?}"
    );
}

/// **Every state is searchable, `processed` included** — an archive is
/// exactly where an old report lives, and the state is on the hit, so a
/// caller can tell live work from history without a second call.
#[tokio::test]
async fn mail_is_searchable_in_every_state_and_the_hit_says_which() {
    let index = index_of(Vec::new());
    index
        .mail(&[
            message(
                "1",
                "pm",
                "dev",
                None,
                "the crates are stacked",
                MessageState::New,
            ),
            message(
                "2",
                "pm",
                "dev",
                None,
                "the crates were counted",
                MessageState::Read,
            ),
            message(
                "3",
                "pm",
                "dev",
                None,
                "the crates went out",
                MessageState::Processed,
            ),
        ])
        .expect("ingest mail");

    let hits = index.search(&asking_for_mail("crates")).expect("search ok");
    let mut states: Vec<&str> = hits
        .iter()
        .filter_map(|h| match h {
            Hit::Message { message, .. } => Some(message.state.as_token()),
            _ => None,
        })
        .collect();
    states.sort_unstable();
    assert_eq!(
        states,
        vec!["new", "processed", "read"],
        "an archived message is still findable: {hits:?}"
    );
}

/// Mail is in by default and out when the caller says so — a parameter, not
/// a mode. Excluding it must not touch the memory half of the answer.
#[tokio::test]
async fn include_mail_is_a_filter_the_caller_holds() {
    let index = index_of(vec![alpha_scan("the shipment is late")]);
    index
        .mail(&[message(
            "7",
            "pm",
            "dev",
            None,
            "the shipment is late again",
            MessageState::New,
        )])
        .expect("ingest mail");

    // **Mail is opt-in.** A caller that has not asked for it does not get
    // somebody's message back from the verb the surface tells it to reach
    // for first (rule 62).
    let by_default = index
        .search(&SearchQuery::text("shipment"))
        .expect("search ok");
    assert!(
        !by_default.iter().any(|h| matches!(h, Hit::Message { .. })),
        "mail is not searched unless it is asked for: {by_default:?}"
    );
    assert!(
        by_default.iter().any(|h| matches!(h, Hit::Fact { .. })),
        "…and the memory half is untouched by that: {by_default:?}"
    );

    // Its pair: asked for, it is there. Without this the assertion above
    // passes on an index that cannot return a message at all.
    let asked = index
        .search(&asking_for_mail("shipment"))
        .expect("search ok");
    assert!(
        asked.iter().any(|h| matches!(h, Hit::Message { .. })),
        "asked for, mail is in the one list: {asked:?}"
    );
}

/// A fact-only filter still returns facts alone, and a kind filter is a
/// question about entities — a message has neither a lifecycle nor a kind,
/// so it is out of both answers exactly as nobody's prose is.
#[tokio::test]
async fn a_structural_filter_leaves_mail_out_the_way_it_leaves_prose_out() {
    let index = index_of(vec![scan(
        "doc-1",
        entity("person:alpha", "Alpha"),
        "Alpha wrote about the shipment.",
        vec![fact(
            "person:alpha",
            "f1",
            "the shipment is late",
            date(2026, 1, 1),
        )],
    )]);
    index
        .mail(&[message(
            "7",
            "pm",
            "dev",
            None,
            "the shipment is late",
            MessageState::New,
        )])
        .expect("ingest mail");

    let fact_scoped = index
        .search(&SearchQuery {
            provenance: Some(Provenance::Inference),
            ..SearchQuery::text("shipment")
        })
        .expect("search ok");
    assert!(!fact_scoped.is_empty());
    assert!(
        fact_scoped.iter().all(|h| matches!(h, Hit::Fact { .. })),
        "a fact-only filter must not surface mail either: {fact_scoped:?}"
    );

    let by_kind = index
        .search(&SearchQuery {
            kind: Some(EntityKind::PERSON),
            ..SearchQuery::text("shipment")
        })
        .expect("search ok");
    assert!(
        !by_kind.iter().any(|h| matches!(h, Hit::Message { .. })),
        "a message has no entity kind, so asking for one excludes it: {by_kind:?}"
    );
}

/// **The projection is a projection here too.** A re-ingest replaces the
/// mail half wholesale — a message that has since been processed must not
/// come back beside its own older copy — and it leaves memory alone.
#[tokio::test]
async fn re_ingesting_mail_replaces_it_and_leaves_memory_alone() {
    let index = index_of(vec![alpha_scan("keeps a ferret")]);
    index
        .mail(&[message(
            "1",
            "pm",
            "dev",
            None,
            "the shipment landed",
            MessageState::New,
        )])
        .expect("ingest mail");
    index
        .mail(&[message(
            "1",
            "pm",
            "dev",
            None,
            "the shipment landed",
            MessageState::Processed,
        )])
        .expect("re-ingest mail");

    let hits = index
        .search(&asking_for_mail("shipment"))
        .expect("search ok");
    let states: Vec<&str> = hits
        .iter()
        .filter_map(|h| match h {
            Hit::Message { message, .. } => Some(message.state.as_token()),
            _ => None,
        })
        .collect();
    assert_eq!(
        states,
        vec!["processed"],
        "one copy, saying the new thing: {hits:?}"
    );
    assert_eq!(
        index
            .search(&asking_for_mail("ferret"))
            .expect("search ok")
            .len(),
        1,
        "rebuilding the mail half must not evict memory"
    );
}

/// One message, re-indexed in place — the read-back that makes a posted
/// message findable on the next call rather than after a restart.
#[tokio::test]
async fn one_message_is_re_indexed_in_place() {
    let index = index_of(Vec::new());
    index
        .mail(&[message(
            "1",
            "pm",
            "dev",
            None,
            "the shipment landed",
            MessageState::New,
        )])
        .expect("ingest mail");
    let processed = message(
        "1",
        "pm",
        "dev",
        None,
        "the shipment landed",
        MessageState::Processed,
    );
    index
        .post(
            std::slice::from_ref(&processed),
            std::slice::from_ref(&processed),
        )
        .expect("ingest one");

    let hits = index
        .search(&asking_for_mail("shipment"))
        .expect("search ok");
    assert_eq!(hits.len(), 1, "one copy, not two: {hits:?}");
    assert!(
        matches!(hits.first(), Some(Hit::Message { message, .. }) if message.state == MessageState::Processed)
    );
}

/// **An index that read no mail says so**, and still answers a memory question. Paired with
/// an empty board that was read, which is a different answer.
#[tokio::test]
async fn an_index_with_no_mail_says_mail_is_not_searchable() {
    let index = index_of(vec![alpha_scan("keeps a ferret")]);
    assert_eq!(
        index.words_coverage(),
        Coverage::Unread,
        "nothing has loaded mail"
    );
    assert_eq!(
        index
            .search(&SearchQuery::text("ferret"))
            .expect("search ok")
            .len(),
        1,
        "the memory half still answers"
    );

    index.mail(&[]).expect("an empty board is still a board");
    assert_eq!(
        index.words_coverage(),
        Coverage::Loaded,
        "a board that was read and holds nothing is not the same as a board nobody read"
    );
}

/// **Rebuilding one half must not empty the other.** A memory rebuild once wiped the
/// whole index — mail included — while leaving the flag saying mail was
/// loaded, so a Memory rebuild silently emptied the mail half and then
/// vouched for it. Nothing but the boot ordering in `main.rs` stood between
/// that and production, and boot ordering is not an invariant.
///
/// Both orders, because the bug is exactly an order-dependence.
#[tokio::test]
async fn rebuilding_either_half_leaves_the_other_alone() {
    let mail = || {
        message(
            "1",
            "pm",
            "dev",
            None,
            "the shipment landed",
            MessageState::New,
        )
    };
    let docs = || vec![alpha_scan("keeps a ferret")];
    let both_survive = |index: &IndexOver, order: &str| {
        assert_eq!(
            index
                .search(&asking_for_mail("shipment"))
                .expect("search ok")
                .len(),
            1,
            "the mail half is gone after {order}"
        );
        assert_eq!(
            index
                .search(&asking_for_mail("ferret"))
                .expect("search ok")
                .len(),
            1,
            "the memory half is gone after {order}"
        );
        assert_eq!(
            index.words_coverage(),
            Coverage::Loaded,
            "…and the coverage claim still matches what is actually in there"
        );
    };

    let mail_first = index_of(vec![]);
    mail_first.mail(&[mail()]).expect("ingest mail");
    mail_first.hold(&docs()).expect("ingest docs");
    both_survive(&mail_first, "mail then memory");

    let memory_first = index_of(vec![]);
    memory_first.hold(&docs()).expect("ingest docs");
    memory_first.mail(&[mail()]).expect("ingest mail");
    both_survive(&memory_first, "memory then mail");
}
