//! Teach the notes that actually ship, once for each session and wording.

use super::*;
use crate::answer::compose::{Layer, Rows, Weight};

pub use jojobot_query_api::words::not_listed_note;

pub(super) struct SearchPage {
    pub page: Rows,
    pub omitted: Vec<wire::Omissions>,
    pub fallbacks: Vec<bool>,
    pub hits: Vec<Hit>,
}

/// The call that returns a note the answer left out. Under token saving a
/// repeated search leaves the note out again, so the setting write comes first.
pub(super) fn note_recovery(saving: &crate::settings::TokenSaving) -> &'static str {
    let normal = crate::answer::compose::Budget::of_setting(false);
    if saving.budget.layers < normal.layers {
        "capture sets setting_token_saving=off on the calling bot, then search"
    } else {
        "search"
    }
}

pub(super) fn selection(
    body: serde_json::Value,
    notes: Vec<Layer>,
    source: SearchPage,
    recovery: &'static str,
) -> crate::answer::compose::Answer {
    let serde_json::Value::Object(mut core) = body else {
        unreachable!()
    };
    // Each is said once for each wording. What the search did not look at is part of its answer,
    // so it never waits for room.
    let caveat = |name, weight, text: &str, body: serde_json::Value| {
        let caveats = crate::teaching::SEARCH_CAVEATS_DOMAIN;
        let lesson = crate::teaching::ledger_key(caveats, text);
        Layer::note(name, body)
            .weighing(weight)
            .returned_by(recovery)
            .taught_once(lesson)
    };
    let mut layers = Vec::new();
    for (key, weight) in [
        ("memory", Weight::Always),
        ("mail", Weight::Always),
        ("corpus", Weight::Always),
        ("matching", Weight::Medium),
        ("shares_a_word", Weight::Medium),
    ] {
        let Some(block) = core.get_mut(key).and_then(serde_json::Value::as_object_mut) else {
            continue;
        };
        let Some(serde_json::Value::String(text)) = block.remove("note") else {
            continue;
        };
        if block.is_empty() {
            core.remove(key);
        }
        let note = caveat(key, weight, &text, serde_json::json!({"note": text}));
        layers.push(note.merged().under_object(key));
    }
    // The page says these of the hits it keeps.
    for key in ["results", "count"] {
        core.remove(key);
    }
    let past_the_end = core.remove("past_the_end");
    let has_fallbacks = core
        .remove("rank_fallbacks")
        .is_some_and(|value| !value.is_null());
    let SearchPage {
        page,
        omitted,
        fallbacks,
        hits,
    } = source;
    let page = page.with_frame(move |frame, selected| {
        let count = selected.len();
        frame.insert("count".into(), count.into());
        if let Some(note) = &past_the_end {
            frame.insert("past_the_end".into(), note.clone());
        }
        if has_fallbacks {
            frame.insert(
                "rank_fallbacks".into(),
                fallbacks[..count].iter().filter(|yes| **yes).count().into(),
            );
        }
        omitted[..count]
            .iter()
            .sum::<wire::Omissions>()
            .write(frame);
        // The continuation counts the rank prefix even when sections are grouped.
        let grouped: Vec<_> = grouped_order(&hits[..count])
            .into_iter()
            .map(|at| (*selected[at]).clone())
            .collect();
        frame.insert("results".into(), grouped.into());
    });
    let claims = Layer::lesson(
        "claims_note",
        crate::teaching::CLAIMS_DOMAIN,
        crate::teaching::CLAIMS_TEACHING,
    );
    let claims = claims.weighing(Weight::Medium).returned_by(recovery);
    layers.push(claims.when_page(|items| items.iter().any(is_an_active_claim)));
    let document = caveat(
        "read_the_document",
        Weight::Medium,
        READ_THE_DOCUMENT,
        READ_THE_DOCUMENT.into(),
    );
    layers.push(document.when_page(|items| items.iter().any(|hit| hit.get("document").is_some())));
    layers.extend(notes);
    crate::Answer::new(core.into(), layers).with_rows(page)
}

#[cfg(test)]
mod tests {
    use crate::harness::*;
    use crate::memory::testing::*;
    use jojobot_domain::memory::{EntityId, EntityKind, words::sharing_a_word};

    #[tokio::test]
    async fn a_parent_word_is_not_shared_evidence_but_an_own_word_is() {
        let jojobot = handler();
        ensure(&jojobot, "project:atlas").await;
        jojobot
            .call(
                "add_entity",
                serde_json::json!({
                    "kind": "work", "handle": "atlas-x-donut-stand", "name": "Donut Stand",
                    "parent": "project:atlas", "source": "user-named", "sid": TEST_SID
                }),
            )
            .await
            .unwrap();
        let entities = jojobot.reads.list_entities(Some(EntityKind::WORK)).unwrap();
        assert!(sharing_a_word("atlas schedule rota budget", &entities).is_empty());
        let own = sharing_a_word("donut schedule rota budget", &entities);
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].0.id, EntityId("work:atlas-x-donut-stand".into()));
        assert_eq!(own[0].1, ["donut"]);
    }

    #[tokio::test]
    async fn a_common_word_names_nothing_and_a_rare_word_still_names_its_thing() {
        let jojobot = handler();
        for slug in [
            "alpha", "omega", "kappa", "sigma", "theta", "lambda", "epsilon", "iota", "tau",
        ] {
            ensure(&jojobot, &format!("work:{slug}")).await;
        }
        let mut entities = jojobot.reads.list_entities(Some(EntityKind::WORK)).unwrap();
        for entity in &mut entities {
            entity.name = if entity.id.slug() == "tau" {
                "Tau kwikmart".into()
            } else {
                format!("{} with batter", entity.id.slug())
            };
        }
        assert!(sharing_a_word("commute bridge subway with", &entities).is_empty());
        let rare = sharing_a_word("commute bridge subway kwikmart", &entities);
        assert_eq!(rare.len(), 1);
        assert_eq!(rare[0].0.id, EntityId("work:tau".into()));
        assert_eq!(rare[0].1, ["kwikmart"]);
    }
}
