//! **Who may write the operator key, proven over [`LogMemory`].**
//!
//! On the instance's own record, anybody names the operator while nobody is
//! named. Once somebody is, only the bot that heads the chart changes it or
//! takes it off, and a refusal names that bot, or says what makes one. On any
//! other record the key is nobody's business. Nobody merges into the record, so
//! no merge puts the key on it. The edit, the retraction and the merge each
//! read the chart inside their own transaction, so each is held here,
//! by the fake and by the real store alike. Every refusal sits beside the same
//! write made where it is allowed, so a store that refused every write of the key
//! would not pass.

use super::support::{add, capture, ensure, state, state_patch};
use super::*;
use crate::testing::*;

/// **The edit and the retraction answer to the chart, and a merge is refused.**
pub async fn the_operator_is_named_by_any_bot_and_changed_only_by_the_head_of_the_chart(
    store: &LogMemory,
) {
    let record = EntityId(crate::memory::INSTANCE_RECORD.into());
    let spare = EntityId("topic:contract-operator-spare".into());
    let second = EntityId("topic:contract-operator-second".into());
    let plain = EntityId("topic:contract-operator-plain".into());
    let one = EntityId("person:contract-operator-one".into());
    let two = EntityId("person:contract-operator-two".into());
    let head = EntityId("bot:contract-operator-head".into());
    let report = EntityId("bot:contract-operator-report".into());
    let other = EntityId("bot:contract-operator-other".into());
    let leaf = EntityId("bot:contract-operator-underling".into());
    let assistant = EntityId(crate::memory::ASSISTANT.into());
    ensure(store, &record).await;
    ensure(store, &assistant).await;
    for (id, name) in [
        (&spare, "Spare Carrier"),
        (&second, "Second Courier"),
        (&plain, "Ordinary Plank"),
        (&one, "Operator One"),
        (&two, "Operator Two"),
        (&head, "Operator Head"),
        (&report, "Operator Report"),
        (&other, "Operator Other"),
        (&leaf, "Bottom Rung"),
    ] {
        add(store, NewEntity::new(id.clone(), name, "contract-fixture")).await;
    }
    let naming = |who: &EntityId| -> std::collections::BTreeMap<String, String> {
        [(crate::memory::OPERATOR.to_string(), who.to_string())]
            .into_iter()
            .collect()
    };
    let edit = |who: &EntityId| state_patch(build_fact_patch().with_fields(naming(who)));
    let off = build_fact_patch().with_clear_fields(vec![crate::memory::OPERATOR.to_string()]);
    // The refusal, and the bots it names as the ones that may make the write.
    let refused = |err: MemoryError, what: &str| -> Vec<String> {
        assert!(
            err.says_no(
                "KeyNotYours",
                &["'operator' on", "only the bot that heads the chart"]
            ),
            "{what}: expected KeyNotYours for the operator key, got {err:?}"
        );
        crate::testing::who_may(&err)
    };
    let operator_of = |fold: std::collections::BTreeMap<String, String>| {
        fold.get(crate::memory::OPERATOR).map(|held| {
            held.trim_start_matches(crate::memory::mention::MARK)
                .to_string()
        })
    };
    let held_on =
        |id: EntityId| async move { operator_of(store.fields(&id).await.expect("readable")) };

    // A claim on the record that names nobody, and two carriers that each name
    // somebody. The carriers are other records, where the key is free.
    let claim = capture(
        store,
        build_new_fact(record.clone(), "who the operator is", date(2026, 10, 1)),
    )
    .await;
    for (carrier, who) in [(&spare, &one), (&second, &two)] {
        capture(
            store,
            state(
                build_new_fact(carrier.clone(), "who the operator is", date(2026, 10, 1))
                    .with_fields(naming(who)),
            ),
        )
        .await;
    }

    // ── nobody is named: no merge names the operator, and any bot's edit does ─
    let err = store
        .merge(&spare, &record, None, date(2026, 10, 2), &other, None)
        .await
        .expect_err("nothing is merged into the settings record");
    assert!(
        err.says_no("SettingsRecordStays", &[crate::memory::INSTANCE_RECORD]),
        "expected SettingsRecordStays, got {err:?}"
    );
    assert_eq!(held_on(record.clone()).await, None);
    store
        .update_fact(&claim.address(), edit(&one), &other)
        .await
        .expect("a bot names the operator while nobody is named")
        .written()
        .expect("nothing blocks it");
    assert_eq!(held_on(record.clone()).await, Some(one.to_string()));

    // ── a head appears: the top of the assistant's chain ────────────────────
    //
    // The assistant and report both report to head, and head reports to none.
    // Leaf reports to report, so report has a report of its own and still has a
    // manager above it: it is not the head.
    let placed = capture(
        store,
        state(
            build_new_fact(
                assistant.clone(),
                "the assistant reports to head",
                date(2026, 10, 3),
            )
            .with_fields(
                [(crate::memory::REPORTS_TO.to_string(), head.to_string())]
                    .into_iter()
                    .collect(),
            ),
        ),
    )
    .await;
    for (who, to, said) in [
        (&report, &head, "report reports to head"),
        (&leaf, &report, "leaf reports to report"),
    ] {
        capture(
            store,
            state(
                build_new_fact(who.clone(), said, date(2026, 10, 3)).with_fields(
                    [(crate::memory::REPORTS_TO.to_string(), to.to_string())]
                        .into_iter()
                        .collect(),
                ),
            ),
        )
        .await;
    }

    // ── named: a bot that is not the head cannot change it, and the refusal
    //    names the head ──────────────────────────────────────────────────────
    for who in [&other, &report] {
        let err = store
            .update_fact(&claim.address(), edit(&two), who)
            .await
            .expect_err("only the head changes a named operator");
        assert!(
            refused(err, &format!("an edit by {who}")).contains(&head.to_string()),
            "the refusal names the head"
        );
    }
    assert_eq!(held_on(record.clone()).await, Some(one.to_string()));

    // ── the head changes it ─────────────────────────────────────────────────
    store
        .update_fact(&claim.address(), edit(&two), &head)
        .await
        .expect("the head changes a named operator")
        .written()
        .expect("nothing blocks the head");
    assert_eq!(held_on(record.clone()).await, Some(two.to_string()));

    // ── a resend of the value it holds is not a change ──────────────────────
    //
    // A bot that heads nothing sends the operator the record already names. The
    // fold does not move, so the chart is not asked. Beside the refusal of a
    // different value above, or a store that let every edit through would pass.
    store
        .update_fact(&claim.address(), edit(&two), &other)
        .await
        .expect("a resend of the operator the record holds is not a change")
        .written()
        .expect("nothing blocks an unchanged resend");
    assert_eq!(held_on(record.clone()).await, Some(two.to_string()));

    // ── nor take it off, now that the record's own claim wrote it ───────────
    let err = store
        .update_fact(&claim.address(), off.clone(), &other)
        .await
        .expect_err("only the head takes a named operator off");
    refused(err, "taking it off");
    assert_eq!(held_on(record.clone()).await, Some(two.to_string()));

    // ── nor can another bot retract the record that now names it ────────────
    let err = store
        .retract(
            &claim.address(),
            Some("a mistake"),
            date(2026, 10, 4),
            &other,
            None,
        )
        .await
        .expect_err("only the head retracts the record that names the operator");
    refused(err, "a retraction");
    assert_eq!(held_on(record.clone()).await, Some(two.to_string()));

    // ── a merge cannot carry the key onto a record that holds it ────────────
    let err = store
        .merge(&second, &record, None, date(2026, 10, 5), &other, None)
        .await
        .expect_err("only the head merges a named operator onto a named record");
    assert!(
        err.says_no(
            "MergeCarriesGuardedKeys",
            &["carries operator", "only the bot that heads the chart"]
        ),
        "expected MergeCarriesGuardedKeys for the operator key, got {err:?}"
    );
    assert!(
        store
            .fields(&second)
            .await
            .expect("readable")
            .contains_key(crate::memory::OPERATOR),
        "the refused merge moved something off the duplicate"
    );

    // ── the head takes it off ───────────────────────────────────────────────
    store
        .update_fact(&claim.address(), off, &head)
        .await
        .expect("the head takes the operator off")
        .written()
        .expect("nothing blocks the head");
    assert_eq!(held_on(record.clone()).await, None);

    // ── on any other record the key is nobody's business ────────────────────
    //
    // Named, changed by a bot that heads nothing, in a store that has a head.
    let note = capture(
        store,
        build_new_fact(plain.clone(), "who runs it", date(2026, 10, 6)),
    )
    .await;
    store
        .update_fact(&note.address(), edit(&one), &other)
        .await
        .expect("a bot names it on an ordinary record")
        .written()
        .expect("nothing blocks it");
    store
        .update_fact(&note.address(), edit(&two), &other)
        .await
        .expect("and changes it, because it is not guarded there")
        .written()
        .expect("nothing blocks it");
    assert_eq!(held_on(plain).await, Some(two.to_string()));

    // ── the head's own merge onto the record is refused too ─────────────────
    //
    // Both records hold the key. The refusal above is for a bot that does not
    // head the chart; the head has that right, and the record still stays.
    capture(
        store,
        state(
            build_new_fact(record.clone(), "who the operator is", date(2026, 10, 7))
                .with_fields(naming(&one)),
        ),
    )
    .await;
    assert!(
        held_on(record.clone()).await.is_some() && held_on(second.clone()).await.is_some(),
        "both records hold the key before the merge"
    );
    let err = store
        .merge(&second, &record, None, date(2026, 10, 8), &head, None)
        .await
        .expect_err("the head merges nothing into the settings record");
    assert!(
        err.says_no("SettingsRecordStays", &[crate::memory::INSTANCE_RECORD]),
        "expected SettingsRecordStays, got {err:?}"
    );
    assert_eq!(held_on(record).await, Some(one.to_string()));
    assert!(
        store
            .list_entities(None)
            .await
            .expect("listable")
            .iter()
            .any(|entity| entity.id == second && entity.merged_into.is_none()),
        "the duplicate is still its own thing"
    );

    // The cases after this one share the store, so the assistant reports to
    // nobody again.
    let unplaced =
        build_fact_patch().with_clear_fields(vec![crate::memory::REPORTS_TO.to_string()]);
    store
        .update_fact(&placed.address(), unplaced, &head)
        .await
        .expect("the head takes the assistant's manager off")
        .written()
        .expect("nothing blocks the head");
}
