//! **What the build supplies is served by a booted store.** The production boot,
//! `wiring::boot_store`, fills the claims State with the records and the field defaults
//! this build ships, and `Booted::reads` answers from it. This boots a real store and
//! asks for them: a supplied record's own field, the default a shipped bot carries under a
//! key, and which of a write's values are those defaults.
//!
//! **A test binary of its own, because `boot_store` seeds a process-wide kind set and
//! refuses a second call.**

use std::collections::BTreeMap;

use jiff::civil::date;
use jojobot_adapters::testing::{Scratch, free_port};
use jojobot_domain::clock::Clock;
use jojobot_domain::memory::{EntityId, NewEntity, NewFact};
use jojobot_domain::session::{NewEntry, NewSession, Sid};

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[tokio::test]
async fn a_booted_store_serves_what_the_build_supplies() {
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
        assert!(
            busy_summary.focus.contains(piano.as_str()),
            "a mention in a focus reads as the handle, not a stored id: {busy_summary:?}"
        );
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

    let mut store = booted.store;
    store.stop().await;
    drop(scratch);
}
