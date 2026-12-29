//! **What a search says beside its hits**: what it looked through and what it left out, and what
//! a reader of them should know. Each note is told once a run in the same words.

use jojobot_domain::mailbox::visibility::MailReader;
use jojobot_domain::memory::words::sharing_a_word;
use jojobot_query_api::words;

use super::*;
use crate::answer::compose::{Budget, LEFT_OUT_KEY, Layer, Weight, past_the_end};
use crate::settings::TokenSaving;
use crate::teaching;

/// How many things an answer without hits names that share a word with the question.
const SHARING_SHOWN: usize = 5;

/// A note under its own key.
fn note(name: &'static str, weight: Weight, text: &str, recovery: &'static str) -> Layer {
    let lesson = teaching::ledger_key(teaching::SEARCH_CAVEATS_DOMAIN, text);
    let note = Layer::note(name, text).weighing(weight);
    note.returned_by(recovery).taught_once(lesson)
}

/// A note about one part of what was searched, inside the block that part has.
fn note_in(key: &'static str, weight: Weight, text: &str, recovery: &'static str) -> Layer {
    let mut note = note(key, weight, text, recovery);
    note.body = json!({ "note": text });
    note.merged().under_object(key)
}

/// The call that returns a note a search left out. Under token saving a second search leaves it
/// out again, so the setting goes first.
pub(super) fn recovery(saving: &TokenSaving) -> &'static str {
    match saving.budget.layers < Budget::of_setting(false).layers {
        true => "capture sets setting_token_saving=off on the calling bot, then search",
        false => "search",
    }
}

impl Shown<'_> {
    /// The keys beside the hits, and the notes. What was not looked at is part of the answer, so
    /// it waits for no room.
    pub(super) fn said(&self, total: usize, saving: &TokenSaving) -> (Value, Vec<Layer>) {
        let query = self.query;
        let (no_mail, no_runs) = (self.no_mail(), self.no_runs());
        let by_event = query.clock == Some(RankClock::HappenedAt);
        let mut core = json!({
            "total": total,
            "rank_clock": if by_event { "happened_at" } else { "recorded_on" },
            "matching": { "exact": query.names_a_handle() },
            "memory": { "searched": true },
            "mail": {
                "searched": no_mail.is_none(),
                "not_searched": no_mail.is_none().then_some(MAIL_NEVER_SEARCHED),
            },
            "sessions": { "searched": no_runs.is_none() },
        });
        let recovery = recovery(saving);
        let corpus = if query.include_history {
            WITH_EARLIER_WORDINGS
        } else {
            CURRENT_WORDINGS
        };
        let looked_at = [
            ("mail", no_mail),
            ("sessions", no_runs),
            ("corpus", Some(corpus)),
        ];
        let looked_at = looked_at.into_iter();
        let mut layers: Vec<_> = looked_at
            .filter_map(|(key, text)| Some(note_in(key, Weight::Always, text?, recovery)))
            .collect();
        let matching = words::matching_note(query.names_a_handle());
        layers.push(note_in("matching", Weight::Medium, matching, recovery));

        let left_out = self.left_out();
        let offset = self.args.page().0;
        if total == 0 && offset > 0 {
            core["past_the_end"] = json!(past_the_end(offset, total, "hits"));
        } else if total == 0 {
            layers.extend(self.nothing_found(&left_out, &mut core, recovery));
        }
        let (lesson, text) = (teaching::CLAIMS_DOMAIN, teaching::CLAIMS_TEACHING);
        let claims = Layer::lesson("claims_note", lesson, text).weighing(Weight::Medium);
        let stands = |hit: &Value| hit["hit"] == "fact" && hit["status"] == "active";
        let claims = claims.returned_by(recovery);
        layers.push(claims.when_page(move |hits| hits.iter().any(stands)));
        let document = note(
            "read_the_document",
            Weight::Medium,
            READ_THE_DOCUMENT,
            recovery,
        );
        let sections = |hits: &[Value]| hits.iter().any(|hit| hit.get("document").is_some());
        layers.push(document.when_page(sections));
        // A page with hits says once a run what was left out. One without them always does: there
        // it tells what is absent from what was not looked at.
        if total <= offset {
            core["left_out"] = json!(left_out);
        } else if !left_out.is_empty() {
            let said = left_out.join("; ");
            let lesson = teaching::ledger_key(teaching::SEARCH_CAVEATS_DOMAIN, &said);
            let list = Layer::lesson("default_exclusions", lesson, left_out).returned_by(recovery);
            layers.push(list.in_slot(LEFT_OUT_KEY));
        }
        (core, layers)
    }

    /// **An answer without hits says what was looked through**, the things that share a word with
    /// the question, and the keys of the type it asked for.
    fn nothing_found(
        &self,
        left_out: &[&str],
        core: &mut Value,
        recovery: &'static str,
    ) -> Vec<Layer> {
        let (args, query) = (self.args, self.query);
        let mut layers = Vec::new();
        // A long question can miss a thing that one of its words names, and a caller who then
        // creates it makes a second.
        let things = self.now.listed(query.kind);
        let sharing = query.terms().map(|text| sharing_a_word(text, &things));
        let sharing = sharing.unwrap_or_default();
        if !sharing.is_empty() {
            let shown = sharing.iter().take(SHARING_SHOWN).map(|(thing, shares)| {
                json!({ "id": thing.id.as_str(), "name": thing.name, "shares": shares })
            });
            core["shares_a_word"] = json!({
                "things": shown.collect::<Vec<_>>(),
                "not_shown": sharing.len().saturating_sub(SHARING_SHOWN),
            });
            let weight = Weight::Medium;
            layers.push(note_in("shares_a_word", weight, SHARES_A_WORD, recovery));
        }
        let by = [
            ("kind", &args.kind),
            ("status", &args.status),
            ("provenance", &args.provenance),
            ("standing", &args.standing),
            ("subject", &args.subject),
            ("answers_type", &args.answers_type),
            ("fits_type", &args.fits_type),
        ];
        let by = by.into_iter();
        let mut by: Vec<_> = by
            .filter_map(|(word, said)| Some(format!("{word} {}", said.as_ref()?)))
            .collect();
        by.extend(
            args.edge
                .iter()
                .map(|edge| format!("an edge at {}", edge.object)),
        );
        if by.is_empty() {
            by.push("nothing but the words".into());
        }
        let mail = query.mail.as_ref().map_or("", |_| ", and mail");
        let looked = format!(
            "entities, claims and prose{mail}, narrowed by {}",
            by.join(", ")
        );
        let widen = "use fewer words, drop a filter, or name the left-out population above";
        core["searched"] = crate::answer::population_line(&looked, left_out, widen).into();
        if let Some((declared, false)) = &query.typed {
            core["type_keys"] = json!([wire::declared_type_json(declared)]);
            let alone = query.terms().is_none() && query.kind.is_none() && !query.is_fact_scoped();
            layers.extend(alone.then(|| teaching::empty_type_note(declared)).flatten());
        }
        layers
    }

    /// What this search did not look at, each with the argument that reads it. What the call
    /// narrowed to is its own choice and is not named.
    fn left_out(&self) -> Vec<&'static str> {
        let query = self.query;
        let parts = [
            (
                query.status.is_none(),
                "retracted claims, taken back as never true (status archived reads them)",
            ),
            (
                query.status == Some(FactStatus::Active),
                "archived claims, the retracted ones too (status archived reads them)",
            ),
            (
                !query.include_history,
                "earlier wordings (include_history reads them)",
            ),
            (
                !query.include_review_marks,
                "review marks and each bot's record of the release notes it was told, jojobot's \
                 bookkeeping (review_marks reads them)",
            ),
            (
                query.mail.is_none(),
                "mailbox messages (include_mail reads them)",
            ),
        ];
        let parts = parts.into_iter().filter(|(left, _)| *left);
        parts.map(|(_, part)| part).collect()
    }

    /// Why this search reached no past run: the first reason that holds.
    fn no_runs(&self) -> Option<&'static str> {
        let query = self.query;
        let reasons = [
            (query.asked_by.is_none(), NO_SID_NO_RUNS),
            (query.is_fact_scoped(), RUNS_ARE_NO_CLAIM),
            (matches!(query.typed, Some((_, true))), RUNS_FIT_NO_TYPE),
            (query.typed.is_some(), RUNS_HAVE_NO_KEYS),
            (query.kind.is_some(), RUNS_HAVE_NO_KIND),
        ];
        reasons
            .into_iter()
            .find(|(holds, _)| *holds)
            .map(|(_, reason)| reason)
    }

    /// Why this search reached no mail: the first reason that holds.
    fn no_mail(&self) -> Option<&'static str> {
        let query = self.query;
        let reasons = [
            (query.mail.is_none(), MAIL_NOT_ASKED),
            (
                matches!(query.mail, Some(MailReader::Nobody)),
                NO_SID_NO_MAIL,
            ),
            (query.is_fact_scoped(), MAIL_IS_NO_CLAIM),
            (matches!(query.typed, Some((_, true))), MAIL_FITS_NO_TYPE),
            (query.typed.is_some(), MAIL_HAS_NO_KEYS),
            (query.kind.is_some(), MAIL_HAS_NO_KIND),
        ];
        reasons
            .into_iter()
            .find(|(holds, _)| *holds)
            .map(|(_, reason)| reason)
    }
}

const MAIL_NOT_ASKED: &str = "mail was not searched, because this call did not ask for it — that \
    is the default. Pass include_mail: true to search messages too, which is how you find your \
    own outbox or a report in your own box or below you on the reports_to chain.";
const NO_SID_NO_MAIL: &str = "mail was not searched, because this call sent no sid, so no bot \
    is asking and there is no mail it may see. Send the sid that start_here returns.";
const NO_SID_NO_RUNS: &str = "past runs were not searched, because this call sent no sid, and a \
    search reads only the runs of the bot that asks. Send the sid that start_here returns.";
const RUNS_ARE_NO_CLAIM: &str = "past runs were not searched, because this query filters on a \
    property only a fact has (status, provenance, standing, subject or edge), and a run is no \
    fact. Drop the filter to search past runs too.";
const RUNS_HAVE_NO_KEYS: &str = "past runs were not searched, because this query names a type \
    with answers_type, and a run carries no keys. Drop answers_type to search past runs too.";
const RUNS_FIT_NO_TYPE: &str = "past runs were not searched, because this query names a type \
    with fits_type, and a run carries no keys. Drop fits_type to search past runs too.";
const RUNS_HAVE_NO_KIND: &str = "past runs were not searched, because this query narrows to one \
    entity kind, and a run belongs to no entity. Drop `kind` to search past runs too.";
const MAIL_IS_NO_CLAIM: &str = "this query filters on a property only a fact has (status, \
    provenance, standing, subject or edge), so it is a question about facts — messages, entities \
    and prose are all out of it.";
const MAIL_HAS_NO_KEYS: &str = "this query names a type with answers_type, which asks which \
    THINGS carry its keys — and a message is not a thing and carries none, so mail was left out \
    of it. Drop answers_type to search messages too.";
const MAIL_FITS_NO_TYPE: &str = "this query names a type with fits_type, which asks which THINGS \
    carry all its keys — and a message is not a thing and carries none, so mail was left out of \
    it. Drop fits_type to search messages too.";
const MAIL_HAS_NO_KIND: &str = "this query narrows to one entity kind, and a message belongs to \
    no entity, so mail was left out of it. Drop `kind` to search messages too.";
/// Said whenever mail was looked at: silence would read as no message says that.
const MAIL_NEVER_SEARCHED: &str = "mail left for the operator, and other senders' mail in a box \
    above or beside you on the reports_to chart, is never searched";

const CURRENT_WORDINGS: &str = "matching reaches only a claim's CURRENT wording unless \
    include_history is set. A claim written more than once may hold content that only an earlier \
    wording carried, so a thin or empty answer here can mean the words sit in a superseded \
    wording rather than that they were never recorded. Search again with include_history, or \
    recall the subject with history_record to read what a claim used to say.";
const WITH_EARLIER_WORDINGS: &str = "this search matched the earlier wordings of a claim as well \
    as its current one, because include_history was set. A hit that matched through an earlier \
    wording is the current record; recall the subject with history_record to read what a claim \
    used to say.";
const SHARES_A_WORD: &str = "nothing matched, but these share a word with the query, in the kind \
    asked for if one was. If one of them is what you are looking for, recall it by its id.";
const READ_THE_DOCUMENT: &str = "a hit with a `document` block is one section of that document. \
    read_document with the block's handle returns the whole document.";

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
        let entities = jojobot.reads.list_entities(Some(EntityKind::WORK));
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
        let mut entities = jojobot.reads.list_entities(Some(EntityKind::WORK));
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
