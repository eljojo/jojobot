//! The directed image battery compares live Reads with a separate cold replay.
use jiff::civil::date;
use jojobot_domain::log::claims::{Reads, State, Writes};
use jojobot_domain::memory::testing::contract::{state, state_patch};
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{
    Edge, EdgeShape, EntityId, EntityKind, EntityPatch, FactAddress, FactId, FactPatch, Guarded,
    MemoryError, NewEntity, NewFact, Provenance,
};
use std::collections::BTreeMap;
use std::fmt::Debug;

/// Replay the durable member positions too: position zero would put native
/// writes before ImportCompleted and give their kept marks imported meaning.
pub async fn replayed_reads(pool: &sqlx::MySqlPool) -> Reads {
    let batches: Vec<(u64, Vec<u8>)> = sqlx::query_as(
        "SELECT first_position, payload FROM event_log WHERE first_position IS NOT NULL ORDER BY first_position",
    )
    .fetch_all(pool)
    .await
    .expect("the durable batches read");
    let mut state = State::default();
    for (first, payload) in batches {
        for (index, member) in jojobot_adapters::testing::stored_members(&payload)
            .iter()
            .enumerate()
        {
            if let Some(event) = jojobot_adapters::claims_log::codec::decode_own(member)
                .expect("a stored claims event reads")
            {
                state.apply_at(&event, jojobot_domain::log::Position(first + index as u64));
            }
        }
    }
    Reads::new(
        std::sync::Arc::new(std::sync::Mutex::new(state)),
        std::sync::Arc::new(|| Ok(())),
    )
}

pub struct ReplayProbe<'a> {
    pub writes: &'a Writes,
    pub reads: &'a Reads,
    pub pool: &'a sqlx::MySqlPool,
    /// The writer of the world, drained before a read is measured: the layers that follow
    /// a write (the heartbeat home, the follower) finish their statements first.
    pub writer: jojobot_adapters::writer::Writer,
}
impl ReplayProbe<'_> {
    async fn check<T: Debug>(
        &self,
        when: &str,
        name: &str,
        subject: &str,
        live: impl FnOnce() -> T,
        cold: impl FnOnce() -> T,
    ) {
        self.writer.drain().await;
        // Reacquiring the pool can open a connection and count its initialization
        // SET as the read's work. Both counter queries use this held connection.
        let mut counter = self.pool.acquire().await.expect("the counter connection");
        let before = super::answered(&mut counter).await;
        let from_live = format!("{:?}", live());
        let after = super::answered(&mut counter).await;
        assert_eq!(
            after,
            before + 1,
            "{when}: {name}({subject}) read the serving store"
        );
        let from_cold = format!("{:?}", cold());
        assert_eq!(
            from_live, from_cold,
            "{when}: {name}({subject}) differs from cold replay"
        );
    }
    pub async fn agree(&self, when: &str) {
        let cold = replayed_reads(self.pool).await;
        let f = self.reads;
        let d = &cold;

        let all = d.list_entities(None).expect("the store lists");
        let former = d.former_handles().expect("the store lists renames");
        let mut handles: Vec<EntityId> = all.iter().map(|e| e.id.clone()).collect();
        handles.extend(former.iter().map(|h| h.former.clone()));
        handles.push(EntityId("person:wendy".into()));
        handles.push(EntityId("work:xi".into()));
        handles.sort();
        handles.dedup();

        self.check(
            when,
            "list_entities",
            "None",
            || f.list_entities(None),
            || d.list_entities(None),
        )
        .await;
        let mut kinds: Vec<EntityKind> = all.iter().map(|e| e.kind).collect();
        kinds.sort_by_key(|k| k.to_string());
        kinds.dedup();
        for kind in kinds {
            self.check(
                when,
                "list_entities",
                &kind.to_string(),
                || f.list_entities(Some(kind)),
                || d.list_entities(Some(kind)),
            )
            .await;
        }
        self.check(
            when,
            "former_handles",
            "",
            || f.former_handles(),
            || d.former_handles(),
        )
        .await;
        self.check(
            when,
            "declared_types",
            "",
            || f.declared_types(),
            || d.declared_types(),
        )
        .await;
        self.check(
            when,
            "declared_kinds",
            "",
            || f.declared_kinds(),
            || d.declared_kinds(),
        )
        .await;
        self.check(when, "scan", "", || f.scan(), || d.scan()).await;
        for h in &handles {
            let s = h.as_str();
            self.check(when, "recall", s, || f.recall(h), || d.recall(h))
                .await;
            self.check(when, "fields", s, || f.fields(h), || d.fields(h))
                .await;
            self.check(
                when,
                "merge_events",
                s,
                || f.merge_events(Some(h)),
                || d.merge_events(Some(h)),
            )
            .await;
            self.check(
                when,
                "field_ages",
                s,
                || f.field_ages(h),
                || d.field_ages(h),
            )
            .await;
            self.check(
                when,
                "claim_histories",
                s,
                || sorted(f.claim_histories(h)),
                || sorted(d.claim_histories(h)),
            )
            .await;
            self.check(
                when,
                "scan_entity",
                s,
                || f.scan_entity(h),
                || d.scan_entity(h),
            )
            .await;
            // A forwarding document is empty. Recall follows it, so compare
            // those records with the survivor's document.
            if let (Ok(Some(mut doc)), Ok(recalled)) = (d.scan_entity(h), d.recall(h)) {
                while let Some(survivor) = doc.entity.as_ref().and_then(|e| e.merged_into.clone()) {
                    assert!(doc.facts.is_empty(), "{when}: forwarding facts at {s}");
                    assert!(doc.fields.is_empty(), "{when}: forwarding fields at {s}");
                    doc = d
                        .scan_entity(&survivor)
                        .expect("the survivor scan reads")
                        .expect("the survivor has a document");
                }
                assert_eq!(
                    format!("{:?}", doc.facts),
                    format!("{recalled:?}"),
                    "{when}: scan_entity({s}) and recall({s}) answer with different records"
                );
            }
            self.check(when, "backing", s, || f.backing(h), || d.backing(h))
                .await;
            self.check(
                when,
                "key_trails",
                s,
                || f.key_trails(h),
                || d.key_trails(h),
            )
            .await;
            self.check(
                when,
                "referring_to",
                s,
                || f.referring_to(h),
                || d.referring_to(h),
            )
            .await;
            self.check(when, "children", s, || f.children(h), || d.children(h))
                .await;
            self.check(
                when,
                "thought_writers",
                s,
                || f.thought_writers(h),
                || d.thought_writers(h),
            )
            .await;
            self.check(
                when,
                "entity_history",
                s,
                || f.entity_history(h),
                || d.entity_history(h),
            )
            .await;
            self.check(
                when,
                "composed_prose",
                s,
                || f.composed_prose(h, "own words"),
                || d.composed_prose(h, "own words"),
            )
            .await;

            let held = d.fields(h).unwrap_or_default();
            self.check(
                when,
                "echoed_defaults",
                s,
                || f.echoed_defaults(h, &held),
                || d.echoed_defaults(h, &held),
            )
            .await;

            let mut keys: Vec<String> = held.keys().cloned().collect();
            keys.push("note".into());
            keys.push("own_note".into());
            keys.push("blocks".into());
            keys.push("a-key-nobody-wrote".into());
            for key in &keys {
                let subject = format!("{s}, {key}");
                self.check(
                    when,
                    "history",
                    &subject,
                    || f.history(h, key),
                    || d.history(h, key),
                )
                .await;
            }

            let facts = d.recall(h).unwrap_or_default();
            let mut addresses: Vec<FactAddress> = facts.iter().map(|x| x.address()).collect();
            addresses.push(FactAddress {
                home: h.clone(),
                local: FactId("f-nobody-wrote-this".into()),
            });
            for address in &addresses {
                let subject = address.to_string();
                self.check(
                    when,
                    "claim_history",
                    &subject,
                    || f.claim_history(address),
                    || d.claim_history(address),
                )
                .await;
                {
                    self.check(
                        when,
                        "keys_kept_off_the_thing",
                        &subject,
                        || f.keys_kept_off_the_thing(address),
                        || d.keys_kept_off_the_thing(address),
                    )
                    .await;
                }
                self.check(
                    when,
                    "built_on",
                    &subject,
                    || f.built_on(address),
                    || d.built_on(address),
                )
                .await;
            }
        }
    }
}

fn sorted(
    read: Result<
        std::collections::HashMap<FactId, Vec<jojobot_domain::memory::ClaimWrite>>,
        MemoryError,
    >,
) -> Result<BTreeMap<String, String>, MemoryError> {
    Ok(read?
        .into_iter()
        .map(|(id, chain)| (id.to_string(), format!("{chain:?}")))
        .collect())
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.to_string())
}

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

async fn add(store: &Writes, handle: &str, name: &str, parent: Option<&str>) {
    let new = NewEntity {
        parent: parent.map(id),
        ..NewEntity::new(id(handle), name, "fold-battery")
    };
    match store.add_entity(new.clone()).await.expect("add_entity") {
        Guarded::Written(_) => {}
        Guarded::Blocked {
            attempted,
            candidates,
        } => {
            let token = jojobot_domain::memory::guard::override_token(&attempted, &candidates);
            store
                .add_entity(NewEntity {
                    override_token: Some(token),
                    override_reason: Some("a fixture sharing a name".into()),
                    ..new
                })
                .await
                .expect("add_entity over the screen")
                .written()
                .expect("blocked twice");
        }
    }
}

async fn say(
    store: &Writes,
    handle: &str,
    content: &str,
    pairs: &[(&str, &str)],
) -> jojobot_domain::memory::Fact {
    let mut fact = state(NewFact {
        fields: fields(pairs),
        ..NewFact::about(id(handle), content, date(2026, 9, 1))
    });
    fact.session = Some("fold-battery".into());
    store
        .capture(fact)
        .await
        .expect("capture")
        .written()
        .expect("capture blocked")
}

pub async fn walk_every_kind_of_write(p: &ReplayProbe<'_>) {
    let w = p.writes;
    let caller = id("bot:sigma");
    p.agree("an empty store").await;

    add(w, "thing:contract-moved-first", "Delta Station", None).await;
    add(w, "thing:contract-moved-second", "Epsilon Annex", None).await;
    add(w, "person:homer", "Homer", None).await;
    add(w, "person:bart", "Bart", None).await;
    add(w, "place:springfield", "Springfield", None).await;
    add(
        w,
        "work:gamma",
        "Gamma job",
        Some("thing:contract-moved-first"),
    )
    .await;
    add(
        w,
        "work:sigma",
        "Sigma job",
        Some("thing:contract-moved-first"),
    )
    .await;
    p.agree("after entities are added").await;

    let first = say(
        w,
        "work:gamma",
        "gamma is under way",
        &[("status", "now"), ("rank", "700")],
    )
    .await;
    say(
        w,
        "work:sigma",
        "sigma waits",
        &[("status", "waiting"), ("rank", "100")],
    )
    .await;
    say(w, "person:homer", "homer likes donuts", &[("donuts", "3")]).await;
    // A key written as the record's own, which stays on the record and never
    // reaches the thing: the case `keys_kept_off_the_thing` answers.
    let mut own = NewFact {
        fields: fields(&[("own_note", "stays here")]),
        ..NewFact::about(id("person:homer"), "homer keeps a note", date(2026, 9, 1))
    };
    own.session = Some("fold-battery".into());
    w.capture(own)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    p.agree("after claims are captured").await;

    let mut at = NewFact::about(id("person:homer"), "homer is in town", date(2026, 9, 2));
    at.edge = Some(Edge {
        shape: EdgeShape::Location,
        object: id("place:springfield"),
    });
    at.session = Some("fold-battery".into());
    w.capture(at)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    p.agree("after a claim draws an edge").await;

    let mut built = state(NewFact {
        fields: fields(&[("blocks", "work:sigma")]),
        derived_from: Some(first.address()),
        refs: vec![id("person:bart")],
        ..NewFact::about(id("work:gamma"), "gamma blocks sigma", date(2026, 9, 3))
    });
    built.session = Some("fold-battery".into());
    w.capture(built)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    p.agree("after a claim names another thing in a field, a ref and a source")
        .await;

    say(
        w,
        "person:homer",
        "homer blocks sigma too",
        &[("blocks", "work:sigma")],
    )
    .await;
    say(
        w,
        "thing:contract-moved-second",
        "epsilon blocks both",
        &[("blocks", "work:sigma,work:gamma")],
    )
    .await;
    say(
        w,
        "work:gamma",
        "gamma blocks sigma again",
        &[("blocks", "work:sigma")],
    )
    .await;
    p.agree("after several holders name one thing").await;

    let cleared = say(
        w,
        "work:sigma",
        "sigma had a note",
        &[("note", "keep"), ("rank", "100")],
    )
    .await;
    w.update_fact(
        &cleared.address(),
        state_patch(FactPatch {
            provenance: Some(Provenance::Inference),
            clear_fields: vec!["note".into()],
            ..Default::default()
        }),
        &caller,
    )
    .await
    .expect("update_fact")
    .written()
    .expect("not blocked");
    p.agree("after a key is taken off a record").await;

    w.update_fact(
        &first.address(),
        state_patch(FactPatch {
            content: Some("gamma is nearly done".into()),
            provenance: Some(Provenance::Inference),
            fields: fields(&[("status", "next"), ("rank", "710")]),
            ..Default::default()
        }),
        &caller,
    )
    .await
    .expect("update_fact")
    .written()
    .expect("not blocked");
    p.agree("after a claim is rewritten").await;

    w.set_prose(&id("person:homer"), "Homer, and what he is for.", None)
        .await
        .expect("set_prose");
    p.agree("after prose is set").await;

    w.update_entity(
        &id("work:sigma"),
        EntityPatch {
            name: Some("Sigma errand".into()),
            aliases: Some(vec!["the sigma thing".into()]),
            ..Default::default()
        },
    )
    .await
    .expect("update_entity")
    .written()
    .expect("not blocked");
    p.agree("after an entity is edited").await;

    w.declare_type(
        DeclaredType::new(
            "fold-ranked",
            vec![Field::required("rank", ValueType::Number)],
        ),
        None,
    )
    .await
    .expect("declare_type");
    p.agree("after a type is declared").await;

    w.declare_type(
        DeclaredType::new(
            "fold-kind",
            vec![Field::required("rank", ValueType::Number)],
        ),
        None,
    )
    .await
    .expect("the shared declaration lands");
    p.agree("after a kind is declared").await;

    w.rename_entity(
        &id("work:sigma"),
        &id("work:tau"),
        None,
        date(2026, 9, 4),
        jojobot_domain::memory::Override::none(),
        None,
    )
    .await
    .expect("rename_entity")
    .written()
    .expect("not blocked");
    p.agree("after a rename").await;

    w.archive_entity(&id("person:bart"), "not needed", None)
        .await
        .expect("archive_entity");
    p.agree("after an archive").await;
    w.restore_entity(&id("person:bart"), None, None)
        .await
        .expect("restore_entity");
    p.agree("after a restore").await;

    let doomed = say(
        w,
        "person:bart",
        "bart wrote it down wrong",
        &[("donuts", "9")],
    )
    .await;
    w.retract(
        &doomed.address(),
        Some("written wrong"),
        date(2026, 9, 5),
        &caller,
        Some("fold-battery"),
    )
    .await
    .expect("retract");
    p.agree("after a retraction").await;

    w.add_entity_with_first_claim(
        NewEntity::new(id("work:zeta"), "Zeta job", "fold-battery"),
        {
            let mut f = state(NewFact {
                fields: fields(&[("status", "someday")]),
                ..NewFact::about(id("work:zeta"), "zeta, born with a claim", date(2026, 9, 6))
            });
            f.session = Some("fold-battery".into());
            f
        },
    )
    .await
    .expect("add_entity_with_first_claim")
    .written()
    .expect("not blocked");
    p.agree("after a thing is made with its first claim").await;

    w.update_entity_with_claim(
        &id("work:zeta"),
        EntityPatch {
            name: Some("Zeta errand".into()),
            ..Default::default()
        },
        {
            let mut f = state(NewFact {
                fields: fields(&[("status", "next")]),
                ..NewFact::about(
                    id("work:zeta"),
                    "zeta is renamed with a claim",
                    date(2026, 9, 7),
                )
            });
            f.session = Some("fold-battery".into());
            f
        },
    )
    .await
    .expect("update_entity_with_claim")
    .written()
    .expect("not blocked");
    p.agree("after a thing is edited with a claim").await;

    w.merge(
        &id("person:bart"),
        &id("person:homer"),
        Some("the same person"),
        date(2026, 9, 8),
        &caller,
        Some("fold-battery"),
    )
    .await
    .expect("merge");
    p.agree("after a merge").await;

    say(
        w,
        "person:homer",
        "homer after the merge",
        &[("donuts", "4")],
    )
    .await;
    p.agree("after a claim on the survivor of a merge").await;

    // ── thoughts on a thread: who has written into it ─────────────────────────
    add(w, "thread:simpson-kitchen", "Kitchen line", None).await;
    for bot in ["bot:omega", "bot:psi", "bot:rho", "bot:upsilon"] {
        add(w, bot, bot, None).await;
    }
    p.agree("after a thread and four bots are added").await;
    for (bot, thought) in [
        ("bot:omega", "omega is thinking about the thread"),
        ("bot:psi", "psi is thinking about the thread"),
        ("bot:rho", "rho is thinking about the thread"),
    ] {
        thinks_about(w, bot, thought, "thread:simpson-kitchen").await;
    }
    // A claim that is not a connection, and a bot that wrote nothing: neither
    // is a writer.
    say(w, "bot:upsilon", "upsilon keeps to itself", &[]).await;
    p.agree("after bots write thoughts into a thread").await;

    w.archive_entity(&id("bot:psi"), "retired", Some("fold-battery"))
        .await
        .expect("archive");
    p.agree("after a writing bot is archived").await;

    w.merge(
        &id("bot:rho"),
        &id("bot:omega"),
        Some("the same bot"),
        date(2026, 9, 9),
        &caller,
        Some("fold-battery"),
    )
    .await
    .expect("merge bots");
    p.agree("after a writing bot is merged into another").await;

    w.rename_entity(
        &id("thread:simpson-kitchen"),
        &id("thread:milhouse-moves"),
        None,
        date(2026, 9, 10),
        jojobot_domain::memory::Override::none(),
        Some("fold-battery"),
    )
    .await
    .expect("rename the thread")
    .written()
    .expect("rename blocked");
    p.agree("after the thread is renamed").await;

    // A version names its parent by the handle the parent wears NOW, so renaming
    // a parent changes what its children's versions read as.
    w.rename_entity(
        &id("thing:contract-moved-first"),
        &id("thing:the-mailbox"),
        None,
        date(2026, 9, 11),
        jojobot_domain::memory::Override::none(),
        Some("fold-battery"),
    )
    .await
    .expect("rename the parent")
    .written()
    .expect("rename blocked");
    p.agree("after a parent is renamed").await;
}

async fn thinks_about(store: &Writes, bot: &str, thought: &str, thread: &str) {
    let mut fact = NewFact::about(id(bot), thought, date(2026, 9, 4));
    fact.edge = Some(Edge {
        shape: EdgeShape::Connection,
        object: id(thread),
    });
    fact.session = Some("fold-battery".into());
    store
        .capture(fact)
        .await
        .expect("capture a thought")
        .written()
        .expect("thought blocked");
}

pub async fn walk_a_merge_among_holders_of_one_name(p: &ReplayProbe<'_>) {
    let w = p.writes;
    let caller = id("bot:sigma");
    add(w, "work:zeta", "Zeta job", None).await;
    for handle in [
        "thing:contract-moved-third",
        "thing:contract-moved-fourth",
        "thing:contract-stored-holder",
    ] {
        add(w, handle, handle, None).await;
    }
    let listed = p.reads.list_entities(None).expect("the store lists");
    let mut keyed: Vec<(String, &str)> = [
        "thing:contract-moved-third",
        "thing:contract-moved-fourth",
        "thing:contract-stored-holder",
    ]
    .into_iter()
    .map(|handle| {
        let entity = listed
            .iter()
            .find(|entity| entity.id == id(handle))
            .expect("the holder is listed");
        (
            entity.badge.clone().unwrap_or_else(|| handle.to_string()),
            handle,
        )
    })
    .collect();
    keyed.sort();
    let [(_, folded_away), (_, between), (_, survivor)] = keyed[..] else {
        unreachable!("three holders");
    };
    for handle in [folded_away, survivor] {
        say(w, handle, "blocks the zeta job", &[("blocks", "work:zeta")]).await;
    }
    p.agree("with two holders of the zeta job").await;
    w.merge(
        &id(folded_away),
        &id(survivor),
        Some("the same holder"),
        date(2026, 9, 10),
        &caller,
        Some("fold-battery"),
    )
    .await
    .expect("merge");
    p.agree("after the least holder is folded into the greatest")
        .await;
    say(
        w,
        between,
        "blocks the zeta job too",
        &[("blocks", "work:zeta")],
    )
    .await;
    p.agree("after the holder between them names the zeta job")
        .await;
}

pub async fn the_fold_answers_who_points_at_every_name_as_the_store_does(
    folded: &Reads,
    direct: &Reads,
) -> usize {
    use jojobot_domain::memory::capacity::ENGINE_RECORD;
    use jojobot_domain::memory::{kinds::KindSet, validate_subject_in};
    let kinds = KindSet::new(direct.declared_kinds().expect("the store lists its kinds"));
    let mut every = std::collections::BTreeSet::new();
    let mut by_engine = std::collections::BTreeSet::new();
    for doc in direct.scan().expect("the store scans") {
        for fact in &doc.facts {
            let names: Vec<String> = fact
                .field_links
                .values()
                .flatten()
                .map(|id| id.to_string())
                .filter(|name| validate_subject_in(&kinds, &id(name)).is_ok())
                .collect();
            if fact.fields.contains_key(ENGINE_RECORD) {
                by_engine.extend(names.iter().cloned());
            }
            every.extend(names);
        }
    }
    assert!(
        every.len() > by_engine.len(),
        "the store points at {} names, {} of them from engine records: nothing for an ordinary \
         record to tell apart",
        every.len(),
        by_engine.len()
    );
    for name in &every {
        let asked = id(name);
        let from_the_fold = format!("{:?}", folded.referring_to(&asked));
        let from_the_store = format!("{:?}", direct.referring_to(&asked));
        assert_eq!(
            from_the_fold, from_the_store,
            "who points at {name} answered differently from the fold than from the store"
        );
    }
    by_engine.len()
}

pub async fn walk_a_merge_and_a_rename_among_holders(p: &ReplayProbe<'_>) {
    let w = p.writes;
    let caller = id("bot:sigma");
    add(w, "thing:contract-moved-first", "Theta Lodge", None).await;
    add(w, "thing:contract-moved-second", "Iota Lodge", None).await;
    add(
        w,
        "work:kappa",
        "Kappa job",
        Some("thing:contract-moved-first"),
    )
    .await;
    add(w, "person:marge", "Marge", None).await;
    add(w, "person:lisa", "Lisa", None).await;
    add(w, "person:eta", "Maggie", None).await;
    add(w, "work:lambda", "Lambda Annex", None).await;
    add(w, "place:shelbyville", "Shelbyville", None).await;
    let basis = say(
        w,
        "thing:contract-moved-first",
        "theta keeps a ledger",
        &[("rooms", "4")],
    )
    .await;
    say(
        w,
        "thing:contract-moved-second",
        "iota keeps a ledger",
        &[("rooms", "9")],
    )
    .await;
    say(w, "work:kappa", "kappa is under way", &[("status", "now")]).await;
    say(w, "place:shelbyville", "shelbyville is quiet", &[]).await;
    let mut at = NewFact::about(id("person:marge"), "marge stays at theta", date(2026, 9, 2));
    at.edge = Some(Edge {
        shape: EdgeShape::Connection,
        object: id("thing:contract-moved-first"),
    });
    at.session = Some("fold-battery".into());
    w.capture(at)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    say(
        w,
        "person:lisa",
        "lisa keeps keys",
        &[("lodge", "thing:contract-moved-first")],
    )
    .await;
    let mut refers = NewFact::about(id("person:eta"), "maggie draws on theta", date(2026, 9, 3));
    refers.refs = vec![id("thing:contract-moved-first")];
    refers.session = Some("fold-battery".into());
    w.capture(refers)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    let mut built = state(NewFact {
        derived_from: Some(basis.address()),
        ..NewFact::about(
            id("work:lambda"),
            "lambda is worked out from theta",
            date(2026, 9, 3),
        )
    });
    built.session = Some("fold-battery".into());
    w.capture(built)
        .await
        .expect("capture")
        .written()
        .expect("not blocked");
    p.agree("with the lodge and its holders in place").await;

    w.merge(
        &id("thing:contract-moved-first"),
        &id("thing:contract-moved-second"),
        Some("the same lodge"),
        date(2026, 9, 8),
        &caller,
        Some("fold-battery"),
    )
    .await
    .expect("merge");
    p.agree("after the lodge is folded into another").await;
    // **The two things the caller sees right after the merge, said outright**:
    // the folded handle answers as merged into the survivor, and the survivor
    // holds the claim the folded thing held.
    let listed = p.reads.list_entities(None).expect("the fold lists");
    let theta = listed
        .iter()
        .find(|entity| entity.id == id("thing:contract-moved-first"))
        .expect("the folded handle is still listed");
    assert_eq!(
        theta.merged_into,
        Some(id("thing:contract-moved-second")),
        "the folded handle does not answer as merged"
    );
    let kept = p
        .reads
        .recall(&id("thing:contract-moved-second"))
        .expect("the survivor reads");
    assert!(
        kept.iter()
            .any(|fact| fact.content == "theta keeps a ledger"),
        "the survivor does not hold the claim the folded thing held: {kept:?}"
    );

    say(
        w,
        "thing:contract-moved-second",
        "iota after the fold",
        &[("rooms", "10")],
    )
    .await;
    p.agree("after a claim on the survivor").await;

    w.rename_entity(
        &id("thing:contract-moved-second"),
        &id("place:gamma"),
        None,
        date(2026, 9, 9),
        jojobot_domain::memory::Override::none(),
        Some("fold-battery"),
    )
    .await
    .expect("rename")
    .written()
    .expect("rename blocked");
    p.agree("after the survivor is renamed into another kind")
        .await;

    w.rename_entity(
        &id("work:kappa"),
        &id("work:omicron"),
        Some(id("place:gamma")),
        date(2026, 9, 10),
        jojobot_domain::memory::Override::none(),
        Some("fold-battery"),
    )
    .await
    .expect("move the child")
    .written()
    .expect("move blocked");
    p.agree("after the child is renamed and moved under the renamed survivor")
        .await;
}
