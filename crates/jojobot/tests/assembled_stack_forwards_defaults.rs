//! **What the build supplies is served by a booted store.** The production boot,
//! `wiring::boot_store`, fills the claims State with the records and the field defaults
//! this build ships, and `Booted::reads` answers from it. This boots a real store and
//! asks for them: a supplied record's own field, the default a shipped bot carries under a
//! key, and which of a write's values are those defaults.
//!
//! **A test binary of its own, because `boot_store` seeds a process-wide kind set and
//! refuses a second call.**

use std::collections::BTreeMap;
use std::sync::Arc;

use jiff::civil::date;
use jojobot_adapters::dolt::mailboxes::DoltMailboxes;
use jojobot_adapters::dolt::sessions::DoltSessions;
use jojobot_adapters::owners::MemoryOwners;
use jojobot_adapters::served_state::ServedState;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::{EntityId, EntityPatch, FactPatch, FactStatus, NewEntity, NewFact};
use jojobot_domain::session::history::WriteStamp;
use jojobot_domain::session::{NewEntry, NewSession, Sid};

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

/// Judge PORT 243:224 (N11): the surviving assembled summary, history and companion reads.
#[tokio::test]
async fn the_stack_the_binary_builds_answers_what_the_layer_beneath_implements() {
    let path = jojobot_adapters::testing::scratch_path("jojobot-assembled-forwards");
    std::fs::create_dir_all(&path).expect("a scratch directory");
    let scratch = Scratch(path.clone());
    let booted = jojobot::wiring::boot_store(&path, free_port(), Clock::Real)
        .await
        .expect("the boot stands");
    let reads = booted.reads.clone();

    // A supplied record's own field is served by `fields`.
    let loops = reads
        .fields(&EntityId("view:loops".into()))
        .await
        .expect("the reads answer");
    assert_eq!(
        loops.get("selects").map(String::as_str),
        Some("rhythm"),
        "a supplied record's own field is served: {loops:?}"
    );

    // The default a shipped bot carries under a key is served, and a value equal to it is
    // the one `echoed_defaults` names; a value that differs is not. The second half is
    // what makes the first a measurement rather than "names everything".
    let defrag = EntityId(jojobot_mcp::seed::DEFRAG_BOT.to_string());
    let served = reads
        .fields(&defrag)
        .await
        .expect("the reads answer")
        .get("one_liner")
        .cloned()
        .expect("the shipped bot has a default under one_liner");
    assert_eq!(
        reads
            .echoed_defaults(&defrag, &fields(&[("one_liner", served.as_str())]))
            .await
            .expect("the reads answer"),
        vec!["one_liner".to_string()],
        "a value equal to a shipped default is named"
    );
    assert!(
        reads
            .echoed_defaults(&defrag, &fields(&[("one_liner", "something else")]))
            .await
            .expect("the reads answer")
            .is_empty(),
        "a value that is not today's default is never named"
    );
    assert_eq!(
        reads
            .echoed_defaults(
                &EntityId("view:loops".into()),
                &fields(&[("selects", "rhythm")]),
            )
            .await
            .expect("the reads answer"),
        vec!["selects".to_string()],
        "a shipped record's own field is named the same way"
    );

    // ── the fixture the families below share: two bots and two things, made through the
    //    writes the server serves with ──
    let created = |handle: &'static str, name: &'static str| {
        let writes = booted.writes.clone();
        async move {
            let id = EntityId(handle.into());
            writes
                .add_entity(NewEntity::new(id.clone(), name, "assembled-stack"))
                .await
                .expect("the entity is added")
                .written()
                .expect("nothing collides");
            id
        }
    };
    let gamma = created("bot:gamma", "Gamma").await;
    let piano = created("thing:piano", "Piano").await;

    let box_name = jojobot_domain::mailbox::MailboxName("gamma".into());
    booted
        .mailboxes
        .create_mailbox(&box_name, &gamma, None)
        .await
        .expect("the live mail handle opens the box")
        .written()
        .expect("the name is available");
    let posted = booted
        .mailboxes
        .post_message(jojobot_domain::mailbox::NewMessage {
            mailbox: box_name.clone(),
            body: "switchneedle".into(),
            subject: None,
            sender: "jojobot".into(),
            sent_at: booted.clock.now(),
            in_reply_to: None,
            supersedes: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
        })
        .await
        .expect("the production mail write lands")
        .written()
        .expect("the post is admitted");
    let families = booted.writer.family_port();
    assert!(families.lend(&mut |view| {
        assert!(
            view.mail.import_completed(),
            "boot activates the mail family"
        );
        assert!(
            view.mail.posted(&posted.id).is_some(),
            "the live write reaches State"
        );
    }));
    booted
        .mailboxes
        .read_message(
            &posted.id,
            jojobot_domain::mailbox::Acting::unnamed(booted.clock.now()),
        )
        .await
        .expect("the live delivery lands");
    booted
        .mailboxes
        .mark_processed(
            &posted.id,
            &box_name,
            Some("done"),
            jojobot_domain::mailbox::Acting::unnamed(booted.clock.now()),
        )
        .await
        .expect("the live closure lands");
    assert!(families.lend(&mut |view| {
        let history = view.mail.history(&posted.id);
        assert_eq!(history.len(), 2);
        assert!(history[0].position < history[1].position);
        assert_eq!(history[1].notes.as_deref(), Some("done"));
    }));

    // ── the session summaries: a renamed bot's runs, served by the store's cheap reads ──
    let began = |sid: &str, focus: String, at: &str| NewSession {
        bot: gamma.clone(),
        sid: Sid(sid.into()),
        focus,
        started_at: at.parse().expect("a fixed instant"),
        timezone: None,
        started_on: None,
        id: None,
        key_hash: None,
    };
    let busy = booted
        .sessions
        .begin(began(
            "pr01",
            format!("tuning @{piano}"),
            "2026-01-01T00:00:00Z",
        ))
        .await
        .expect("begin ok");
    booted
        .sessions
        .append(
            &busy.id,
            NewEntry::manual(
                "a beat",
                "2026-01-01T00:05:00Z".parse().expect("a fixed instant"),
                None,
            ),
        )
        .await
        .expect("append ok");
    let quiet = booted
        .sessions
        .begin(began(
            "pr02",
            "nothing journalled".to_string(),
            "2026-01-02T00:00:00Z",
        ))
        .await
        .expect("begin ok");

    let delta = EntityId("bot:delta".into());
    booted
        .writes
        .rename_entity(
            &gamma,
            &delta,
            None,
            date(2026, 9, 3),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("the rename is not blocked");

    for asked_as in [&gamma, &delta] {
        let mine = booted
            .sessions
            .summaries_of(asked_as)
            .await
            .expect("summaries answer");
        let ids: Vec<_> = mine.iter().map(|s| s.id.clone()).collect();
        assert_eq!(
            ids,
            vec![quiet.id.clone(), busy.id.clone()],
            "a renamed bot's runs are counted under either name ({asked_as}): {mine:?}"
        );
        assert!(
            mine.iter().all(|s| s.bot == delta),
            "a summary names the bot as it is called now: {mine:?}"
        );
        let busy_summary = mine.iter().find(|s| s.id == busy.id).expect("listed");
        assert_eq!(busy_summary.entry_count, 1, "{busy_summary:?}");
        assert_eq!(busy_summary.focus, "tuning @thing:piano");
        let quiet_summary = mine.iter().find(|s| s.id == quiet.id).expect("listed");
        assert_eq!(quiet_summary.entry_count, 0);
        assert_eq!(quiet_summary.focus, "nothing journalled");
    }
    let everyone = booted
        .sessions
        .all_summaries()
        .await
        .expect("all summaries answer");
    assert_eq!(everyone.len(), 2, "{everyone:?}");
    assert!(everyone.iter().all(|s| s.bot == delta), "{everyone:?}");
    let one = booted
        .sessions
        .summary_of(&busy.id)
        .await
        .expect("a summary answers")
        .expect("the run exists");
    assert_eq!(one.bot, delta, "{one:?}");
    assert!(
        one.focus.contains(piano.as_str()),
        "a mention in a focus reads as the handle, not a stored id: {one:?}"
    );
    assert_eq!(
        booted
            .sessions
            .run_counts()
            .await
            .expect("the counts answer"),
        [(delta.clone(), 2)].into_iter().collect(),
        "a renamed bot's runs are one count, under the handle it answers to now"
    );
    assert!(
        booted
            .sessions
            .write_summary()
            .await
            .expect("the signal answers")
            .is_some(),
        "the store offers a cheap change signal"
    );

    // A filled image can hide a fallback to full runs below it. Keep a second production
    // assembly unfilled so the real store's full-read counter observes every session route.
    let claims = ServedState::new(
        booted.writer.clone(),
        Arc::new(booted.served.heartbeat_home()),
    );
    let stamp = WriteStamp::new();
    let counted =
        Arc::new(DoltSessions::open(booted.store.pool().clone()).stamped_by(stamp.clone()));
    let owners = Arc::new(MemoryOwners::new(booted.reads.clone()));
    let observed = jojobot::wiring::assemble_ports(
        jojobot::wiring::assemble_index(&claims).expect("the production index opens"),
        Arc::new(booted.reads.clone()),
        Arc::new(DoltMailboxes::open(booted.store.pool().clone(), owners)),
        counted.clone(),
        stamp,
        Clock::Real,
    );
    let before = counted.full_reads();
    for asked_as in [&gamma, &delta] {
        let summaries = observed
            .sessions
            .summaries_of(asked_as)
            .await
            .expect("summaries");
        assert_eq!(
            summaries
                .iter()
                .map(|run| run.id.clone())
                .collect::<Vec<_>>(),
            vec![quiet.id.clone(), busy.id.clone()],
        );
        assert!(summaries.iter().all(|run| run.bot == delta));
        let run = summaries
            .iter()
            .find(|run| run.id == busy.id)
            .expect("the busy run");
        assert_eq!(
            (run.entry_count, run.focus.as_str()),
            (1, "tuning @thing:piano")
        );
    }
    let summaries = observed
        .sessions
        .all_summaries()
        .await
        .expect("all summaries");
    assert_eq!(summaries.len(), 2);
    assert!(summaries.iter().all(|run| run.bot == delta));
    let one = observed
        .sessions
        .summary_of(&busy.id)
        .await
        .expect("one summary")
        .expect("the run");
    assert_eq!(
        (one.bot, one.entry_count, one.focus.as_str()),
        (delta.clone(), 1, "tuning @thing:piano")
    );
    assert_eq!(
        observed.sessions.run_counts().await.expect("counts"),
        [(delta.clone(), 2)].into_iter().collect()
    );
    assert!(
        observed
            .sessions
            .write_summary()
            .await
            .expect("signal")
            .is_some()
    );
    assert_eq!(
        counted.full_reads(),
        before,
        "no assembled summary, count or change signal may read a full run"
    );

    let full = observed
        .sessions
        .sessions_of(&delta)
        .await
        .expect("full runs");
    assert_eq!(full.len(), 2);
    assert_eq!(
        counted.full_reads(),
        before + 2,
        "the full-run control reads both runs and proves the counter is live"
    );

    // ── the claim histories and the kept pages: a mention reads as the handle it answers to
    //    now, and the batched read renders what the single one does ──
    let kettle = created("thing:kettle", "Kettle").await;
    let tuned = booted
        .writes
        .capture(NewFact {
            fields: fields(&[("pitch", "low")]),
            sets: fields(&[("pitch", "low")]).into_keys().collect(),
            ..NewFact::about(delta.clone(), "delta tuned the piano", date(2026, 9, 4))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("nothing collides");
    let derived = booted
        .writes
        .capture(NewFact {
            derived_from: Some(tuned.address()),
            ..NewFact::about(
                delta.clone(),
                format!("delta boiled @{kettle}"),
                date(2026, 9, 5),
            )
        })
        .await
        .expect("capture ok")
        .written()
        .expect("nothing collides");
    let chains = booted
        .reads
        .claim_histories(&delta)
        .await
        .expect("claim_histories answers");
    assert_eq!(
        chains.get(&derived.id).map(Vec::len),
        Some(1),
        "a claim with one write has an entry with one element: {chains:?}"
    );
    booted
        .writes
        .update_fact(
            &derived.address(),
            FactPatch {
                content: Some("delta rinsed @thing:kettle".into()),
                ..Default::default()
            },
            &delta,
        )
        .await
        .expect("the second wording lands")
        .written()
        .expect("not blocked");
    let teapot = EntityId("thing:teapot".into());
    booted
        .writes
        .rename_entity(
            &kettle,
            &teapot,
            None,
            date(2026, 9, 6),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("rename ok")
        .written()
        .expect("the rename is not blocked");
    let chains = booted
        .reads
        .claim_histories(&delta)
        .await
        .expect("claim_histories answers");
    let content = &chains[&derived.id][0].content;
    assert_eq!(content, "delta boiled @thing:teapot");
    assert_eq!(
        chains[&derived.id]
            .iter()
            .map(|fact| fact.content.as_str())
            .collect::<Vec<_>>(),
        vec!["delta boiled @thing:teapot", "delta rinsed @thing:teapot"],
        "both kept wordings render the current handle"
    );
    let single = booted
        .reads
        .claim_history(&derived.address())
        .await
        .expect("claim_history answers");
    assert_eq!(
        single
            .iter()
            .map(|fact| fact.content.as_str())
            .collect::<Vec<_>>(),
        vec!["delta boiled @thing:teapot", "delta rinsed @thing:teapot"],
        "the single history has the same independently specified wordings"
    );
    booted
        .writes
        .set_prose(
            &piano,
            &format!("tuned by {}", delta.as_str().replace("bot:", "@bot:")),
            Some("hst1"),
        )
        .await
        .expect("a prose write");
    let versions = booted
        .reads
        .entity_history(&piano)
        .await
        .expect("entity_history answers");
    assert_eq!(
        versions.len(),
        2,
        "creation and the prose write: {versions:?}"
    );
    assert_eq!(versions[1].session.as_deref(), Some("hst1"));
    let page = &versions[1]
        .snapshot
        .as_ref()
        .expect("the version kept its row")
        .prose;
    assert_eq!(page, "tuned by @bot:delta");

    // ── a merge, and the companion of a retraction: the writes the server serves with ──
    let alpha = created("person:alpha", "Alpha").await;
    let beta = created("person:beta", "Beta").await;
    booted
        .writes
        .capture(NewFact {
            fields: fields(&[("due_on", "2026-09-14")]),
            derived: fields(&[("due_on", "2026-09-14")]).into_keys().collect(),
            ..NewFact::about(alpha.clone(), "alpha's own due date", date(2026, 9, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("nothing collides");
    assert_eq!(
        booted
            .reads
            .fields(&alpha)
            .await
            .expect("fields answer")
            .get("due_on")
            .map(String::as_str),
        Some("2026-09-14"),
        "the thing holds the key before the merge, which is what the negative below rests on"
    );
    booted
        .writes
        .merge(
            &alpha,
            &beta,
            Some("same thing"),
            date(2026, 9, 7),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("merge ok");
    assert_eq!(
        booted
            .reads
            .fields(&beta)
            .await
            .expect("fields answer")
            .get("due_on")
            .map(String::as_str),
        Some("2026-09-14"),
        "the survivor holds what moved"
    );
    // The merged-away handle answers as its survivor, from the one State: it serves what the
    // survivor holds and no copy of its own from before the merge.
    assert_eq!(
        booted
            .reads
            .fields(&alpha)
            .await
            .expect("the merged-away handle still answers"),
        booted.reads.fields(&beta).await.expect("fields answer"),
        "the merged-away handle answers as the survivor does"
    );
    let events = booted
        .reads
        .merge_events(Some(&beta))
        .await
        .expect("the events read");
    assert_eq!(events.len(), 1, "the event the merge kept: {events:?}");
    let withdrawn = booted
        .writes
        .capture(NewFact {
            fields: fields(&[("pair_note", "first")]),
            sets: fields(&[("pair_note", "first")]).into_keys().collect(),
            ..NewFact::about(piano.clone(), "a note to take back", date(2026, 10, 1))
        })
        .await
        .expect("capture ok")
        .written()
        .expect("nothing collides");
    let (taken_back, beside) = booted
        .writes
        .retract_with_claim(
            &withdrawn.address(),
            Some("written in error"),
            date(2026, 10, 2),
            &piano,
            Some("stack-run"),
            NewFact {
                fields: fields(&[("pair_note", "second")]),
                sets: fields(&[("pair_note", "second")]).into_keys().collect(),
                ..NewFact::about(piano.clone(), "the note, said again", date(2026, 10, 2))
            },
        )
        .await
        .expect("a claim is taken back and another written")
        .written()
        .expect("nothing blocks it");
    assert_eq!(taken_back.retracted.address(), withdrawn.address());
    assert_eq!(
        booted
            .reads
            .fields(&piano)
            .await
            .expect("fields")
            .get("pair_note")
            .map(String::as_str),
        Some("second"),
        "the served reads read the pair as one act: {beside:?}"
    );

    assert_eq!(taken_back.retracted.status, FactStatus::Archived);
    assert_eq!(beside.content, "the note, said again");
    let pair = booted.reads.recall(&piano).await.expect("the pair reads");
    assert!(
        pair.iter()
            .any(|claim| claim.id == withdrawn.id && claim.status == FactStatus::Archived)
    );
    assert!(pair.iter().any(|claim| claim.id == beside.id
        && claim.status == FactStatus::Active
        && claim.content == "the note, said again"));

    // The other surviving companion verbs return and serve both halves through the booted ports.
    let cart = EntityId("thing:handcart".into());
    let (made, first) = booted
        .writes
        .add_entity_with_first_claim(
            NewEntity::new(cart.clone(), "Handcart", "assembled-stack"),
            NewFact {
                fields: fields(&[("pair_note", "empty")]),
                sets: fields(&[("pair_note", "empty")]).into_keys().collect(),
                ..NewFact::about(cart.clone(), "the handcart starts empty", date(2026, 10, 3))
            },
        )
        .await
        .expect("creation and its claim land")
        .written()
        .expect("not blocked");
    assert_eq!(made.id, cart);
    assert_eq!(first.content, "the handcart starts empty");
    assert_eq!(
        booted
            .reads
            .fields(&cart)
            .await
            .expect("the first key reads")["pair_note"],
        "empty"
    );
    let (changed, next) = booted
        .writes
        .update_entity_with_claim(
            &cart,
            EntityPatch {
                name: Some("Loaded handcart".into()),
                ..Default::default()
            },
            NewFact {
                fields: fields(&[("pair_note", "loaded")]),
                sets: fields(&[("pair_note", "loaded")]).into_keys().collect(),
                ..NewFact::about(cart.clone(), "the handcart is loaded", date(2026, 10, 4))
            },
        )
        .await
        .expect("the edit and its claim land")
        .written()
        .expect("not blocked");
    assert_eq!(changed.name, "Loaded handcart");
    assert_eq!(next.content, "the handcart is loaded");
    let listed = booted
        .reads
        .list_entities(None)
        .await
        .expect("the edited thing reads");
    assert_eq!(
        listed
            .iter()
            .find(|entity| entity.id == cart)
            .expect("the cart")
            .name,
        "Loaded handcart"
    );
    assert_eq!(
        booted
            .reads
            .fields(&cart)
            .await
            .expect("the second key reads")["pair_note"],
        "loaded"
    );
    let claims = booted
        .reads
        .recall(&cart)
        .await
        .expect("both companions read");
    assert!(
        claims
            .iter()
            .any(|claim| claim.id == first.id && claim.content == "the handcart starts empty")
    );
    assert!(
        claims
            .iter()
            .any(|claim| claim.id == next.id && claim.content == "the handcart is loaded")
    );

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
}
