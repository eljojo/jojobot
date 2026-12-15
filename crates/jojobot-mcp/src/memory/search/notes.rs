//! Teach the notes that actually ship, once for each session and wording.

use super::*;

pub use jojobot_query_api::words::not_listed_note;

pub(super) struct SearchPage {
    pub page: crate::answer::compose::Page,
    pub rendered: Vec<serde_json::Value>,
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
    notes: Vec<crate::answer::compose::TeachingNote>,
    displaced: Vec<crate::answer::compose::Layer>,
    source: SearchPage,
    recovery: &'static str,
) -> crate::answer::compose::Answer {
    use crate::answer::compose::{Answer, Kind, Layer, Tier};
    let serde_json::Value::Object(mut core) = body else {
        unreachable!()
    };
    let mut layers = Vec::new();
    for key in [
        "matching",
        "corpus",
        "memory",
        "mail",
        "sessions",
        "shares_a_word",
    ] {
        let Some(mut block) = core.remove(key) else {
            continue;
        };
        let Some(text) = block["note"].as_str().map(str::to_string) else {
            core.insert(key.to_string(), block);
            continue;
        };
        let domain = crate::teaching::ledger_key(crate::teaching::SEARCH_CAVEATS_DOMAIN, &text);
        block
            .as_object_mut()
            .expect("search coverage")
            .remove("note");
        if !block.as_object().expect("search coverage").is_empty() {
            core.insert(key.to_string(), block);
        }
        layers.push(
            Layer::new(
                key,
                Kind::Note,
                Tier::Medium,
                recovery,
                serde_json::json!({"note": text}),
            )
            .taught_once(domain)
            .merged()
            .when_page(|_| true),
        );
    }
    for key in ["read_the_document", "searched"] {
        let Some(text) = core.remove(key) else {
            continue;
        };
        let domain = crate::teaching::ledger_key(
            crate::teaching::SEARCH_CAVEATS_DOMAIN,
            text.as_str().expect("search note"),
        );
        layers.push(
            Layer::new(key, Kind::Note, Tier::Medium, recovery, text)
                .taught_once(domain)
                .when_page(|_| true),
        );
    }
    core.remove("results");
    let past_the_end = core.remove("past_the_end");
    let has_fallbacks = core
        .get("rank_fallbacks")
        .is_some_and(|value| !value.is_null());
    let SearchPage {
        page,
        rendered,
        fallbacks,
        hits,
    } = source;
    let page = Layer::items("results", Kind::Core, Tier::High, "search", page).with_frame(
        move |frame, selected| {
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
            let mut details = serde_json::json!({"results": rendered[..count]});
            for key in wire::DETAIL_NOTE_KEYS {
                frame.remove(*key);
            }
            for layer in wire::detail_layers(&mut details) {
                layer.write_scalar_into(frame);
            }
            // The continuation counts the rank prefix even when sections are grouped.
            let grouped: Vec<_> = grouped_order(&hits[..count])
                .into_iter()
                .map(|at| (*selected[at]).clone())
                .collect();
            frame.insert("results".into(), grouped.into());
        },
    );
    layers.push(
        Layer::new(
            "claims_note",
            Kind::Note,
            Tier::Medium,
            recovery,
            crate::teaching::CLAIMS_TEACHING.into(),
        )
        .taught_once(crate::teaching::CLAIMS_DOMAIN)
        .in_slot("teaching")
        .when_page(|items| items.iter().any(is_an_active_claim)),
    );
    let domain =
        crate::teaching::ledger_key(crate::teaching::SEARCH_CAVEATS_DOMAIN, READ_THE_DOCUMENT);
    layers.push(
        Layer::new(
            "read_the_document",
            Kind::Note,
            Tier::Medium,
            recovery,
            READ_THE_DOCUMENT.into(),
        )
        .taught_once(domain)
        .when_page(|items| items.iter().any(|hit| hit.get("document").is_some())),
    );
    layers.extend(notes.into_iter().map(|note| {
        Layer::new(note.name, Kind::Note, note.tier, recovery, note.text.into())
            .taught_once(note.domain)
            .in_slot("teaching")
            .when_page(|_| true)
    }));
    Answer::new(core.into(), vec![page])
        .with_notes(layers)
        .with_layers(&displaced)
}

/// **Every note these two functions can put in an answer**, each labelled with
/// the state that produces it — the input to the surface's checks on the words
/// an agent is handed.
///
/// Both axes are walked rather than listed (see [`walk`]), so a coverage state
/// or a query-driven exclusion added later fails to compile here instead of
/// quietly going unread.
#[cfg(test)]
pub(crate) fn coverage_notes() -> Vec<(String, String)> {
    let mut found = vec![(
        "search's unreadable token-saving setting".into(),
        crate::settings::SETTING_UNREADABLE.to_string(),
    )];
    // The query answers ahead of coverage, so these notes are the same whatever
    // the index holds. One pass, not one per coverage state.
    for left_out in walk(MailExcluded::NotAsked, MailExcluded::next) {
        found.push((
            format!("search's mail coverage note ({left_out:?})"),
            mail_coverage(&left_out.query(), Coverage::Loaded).to_string(),
        ));
    }
    for coverage in walk(Coverage::Unread, next_coverage) {
        found.push((
            format!("search's memory coverage note ({coverage:?})"),
            memory_coverage(coverage).to_string(),
        ));
        found.push((
            format!("search's mail coverage note ({coverage:?})"),
            mail_coverage(&asking_for_mail(), coverage).to_string(),
        ));
        found.push((
            format!("search's sessions coverage note ({coverage:?})"),
            session_coverage(coverage).to_string(),
        ));
    }
    found
}

#[cfg(test)]
mod tests {
    use crate::harness::*;
    use crate::memory::testing::*;
    use jojobot_domain::memory::{EntityId, EntityKind, words::sharing_a_word};
    use rmcp::handler::server::wrapper::Parameters;

    #[tokio::test]
    async fn a_parent_word_is_not_shared_evidence_but_an_own_word_is() {
        let jojobot = handler();
        ensure(&jojobot, "project:atlas").await;
        jojobot
            .add_entity(Parameters(
                serde_json::from_value(serde_json::json!({
                    "kind": "work", "handle": "atlas-x-donut-stand", "name": "Donut Stand",
                    "parent": "project:atlas", "source": "user-named", "sid": TEST_SID
                }))
                .unwrap(),
            ))
            .await
            .unwrap();
        let entities = jojobot
            .reads
            .list_entities(Some(EntityKind::WORK))
            .await
            .unwrap();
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
        let mut entities = jojobot
            .reads
            .list_entities(Some(EntityKind::WORK))
            .await
            .unwrap();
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
