//! Teach the notes that actually ship, once for each session and wording.

use super::*;
use crate::caller::Caller;

pub use jojobot_query_api::words::not_listed_note;

pub(super) struct SearchPage<'a> {
    pub page: crate::answer::compose::Page,
    pub rendered: &'a [serde_json::Value],
    pub fallbacks: &'a [bool],
}

impl Jojobot {
    pub(super) async fn teach_search_notes(
        &self,
        body: &mut serde_json::Value,
        caller: Option<&Caller>,
        budget: crate::answer::compose::Budget,
        notes: Vec<crate::memory::receipt_owner::TeachingNote>,
        displaced: Vec<crate::answer::compose::Layer>,
        source: SearchPage<'_>,
    ) {
        use crate::answer::compose::{Kind, Layer, Page, Tier};
        use std::collections::BTreeSet;

        let taught = match caller {
            Some(caller) => self.taught(caller).await,
            None => Some(BTreeSet::new()),
        };
        let mut core = body.as_object().expect("search answer").clone();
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
            if taught
                .as_ref()
                .is_some_and(|taught| !taught.contains(&domain))
            {
                layers.push(
                    Layer::new(
                        key,
                        Kind::Note,
                        Tier::Medium,
                        "search",
                        serde_json::json!({"note":text}),
                    )
                    .taught_once(domain)
                    .merged()
                    .when_page(|_| true),
                );
            }
        }
        for key in ["read_the_document", "searched"] {
            let Some(text) = core.remove(key) else {
                continue;
            };
            let domain = crate::teaching::ledger_key(
                crate::teaching::SEARCH_CAVEATS_DOMAIN,
                text.as_str().expect("search note"),
            );
            if taught
                .as_ref()
                .is_some_and(|taught| !taught.contains(&domain))
            {
                layers.push(
                    Layer::new(key, Kind::Note, Tier::Medium, "search", text)
                        .taught_once(domain)
                        .when_page(|_| true),
                );
            }
        }
        core.remove("results");
        let has_fallbacks = core
            .get("rank_fallbacks")
            .is_some_and(|value| !value.is_null());
        let budget = crate::answer::compose::Budget {
            ceiling: crate::answer::read_ceiling(budget),
            ..budget
        };
        let SearchPage {
            page,
            rendered,
            fallbacks,
        } = source;
        let fixed = page.compose("results", core.into(), budget, |frame, selected| {
            let count = selected.len();
            frame.insert("count".into(), count.into());
            if has_fallbacks {
                frame.insert(
                    "rank_fallbacks".into(),
                    fallbacks[..count].iter().filter(|yes| **yes).count().into(),
                );
            }
            let mut details = serde_json::json!({"results": rendered[..count]});
            wire::say_details_left_out(&mut details, wire::Marks::Take);
            if let Some(account) = details.get("details_left_out") {
                frame.insert("details_left_out".into(), account.clone());
            } else {
                frame.remove("details_left_out");
            }
        });
        let kept = fixed.served["results"].as_array().expect("page prefix");
        if taught
            .as_ref()
            .is_some_and(|taught| !taught.contains(crate::teaching::CLAIMS_DOMAIN))
        {
            layers.push(
                Layer::new(
                    "claims_note",
                    Kind::Note,
                    Tier::Medium,
                    "search",
                    crate::teaching::CLAIMS_TEACHING.into(),
                )
                .taught_once(crate::teaching::CLAIMS_DOMAIN)
                .in_slot("teaching")
                .when_page(|items| items.iter().any(is_an_active_claim)),
            );
        }
        let domain =
            crate::teaching::ledger_key(crate::teaching::SEARCH_CAVEATS_DOMAIN, READ_THE_DOCUMENT);
        if taught
            .as_ref()
            .is_some_and(|taught| !taught.contains(&domain))
        {
            layers.push(
                Layer::new(
                    "read_the_document",
                    Kind::Note,
                    Tier::Medium,
                    "search",
                    READ_THE_DOCUMENT.into(),
                )
                .taught_once(domain)
                .when_page(|items| items.iter().any(|hit| hit.get("document").is_some())),
            );
        }
        layers.extend(displaced.into_iter().map(|layer| layer.when_page(|_| true)));
        for note in notes {
            if taught
                .as_ref()
                .is_some_and(|taught| !taught.contains(note.domain.as_ref()))
            {
                layers.push(
                    Layer::new(note.name, Kind::Note, note.tier, "search", note.text.into())
                        .taught_once(note.domain)
                        .in_slot("teaching")
                        .when_page(|_| true),
                );
            }
        }
        let mut spent = BTreeSet::new();
        loop {
            let composed =
                Page::with_notes("results", fixed.served.clone(), budget, layers.clone());
            let mut lost = BTreeSet::new();
            if let Some(caller) = caller {
                for candidate in &layers {
                    if !(candidate.trigger)(kept) {
                        continue;
                    }
                    let layer = &candidate.layer;
                    if composed
                        .left_out
                        .iter()
                        .any(|omitted| omitted.layer == layer.name)
                    {
                        continue;
                    }
                    if let Some(domain) = layer.domain.as_deref()
                        && !spent.contains(domain)
                    {
                        if self.first_contact(domain, Some(caller)).await {
                            spent.insert(domain.to_string());
                        } else {
                            lost.insert(domain.to_string());
                        }
                    }
                }
            }
            if lost.is_empty() {
                *body = composed.served;
                return;
            }
            layers.retain(|candidate| {
                candidate
                    .layer
                    .domain
                    .as_deref()
                    .is_none_or(|domain| !lost.contains(domain))
            });
        }
    }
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
