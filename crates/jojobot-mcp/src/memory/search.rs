//! `search`: the front door, one ranked list over things, claims, pages, runs and mail.
//!
//! A call is one question, asked of one moment of the memory, and every row and every note of
//! the answer is read from that moment.

use jojobot_domain::log::claims::Moment;
use serde_json::{Map, Value, json};

use super::*;
use crate::answer::compose::{Answer, Rows};

mod args;
#[path = "search/lean_tests.rs"]
#[cfg(test)]
mod lean_tests;
mod notes;
mod row;
pub use args::{EdgeFilterArgs, SearchArgs};

impl Jojobot {
    pub(crate) fn search_router() -> crate::answer::routes::Router<Self> {
        crate::answer::routes::Router::new().with_route((Self::search_tool_attr(), Self::search))
    }

    #[tool]
    #[doc = descriptions::description!()]
    pub(crate) async fn search(
        &self,
        Parameters(args): Parameters<SearchArgs>,
    ) -> Result<Answer, McpError> {
        Halt::settle(self.searched(args).await)
    }

    async fn searched(&self, args: SearchArgs) -> Result<Answer, Halt> {
        let refused = |error| Halt::declined("search", error);
        let caller = self.caller(args.sid.as_deref())?;
        let caller = caller.as_ref();
        let asker = caller.map(|caller| caller.bot.clone());
        let now = self.moment(caller).map_err(refused)?;
        let mail = args.include_mail == Some(true);
        let mail = mail.then(|| self.mail_reader(&now, asker.as_ref()));
        let mail = mail.transpose().map_err(crate::answer::lane_error)?;
        let (some, every) = (args.answers_type.as_ref(), args.fits_type.as_ref());
        if some.and(every).is_some() {
            let words = format!("{BOTH_TYPES}. {}", now.types_there_are());
            return Err(refused(MemoryError::InvalidQuery(words)));
        }
        let typed = some.or(every).map(|name| now.type_named(name));
        let typed = typed.transpose().map_err(refused)?;
        let displaced = typed.as_ref().and_then(|typed| {
            let was = now.displaced_type(&typed.name)?;
            Some(crate::answer::type_displaced(&typed.name, &was))
        });
        let typed = typed.map(|typed| (typed, every.is_some()));
        let query = args.question(&now.kind_set(), asker, typed, mail)?;
        let found = now.search(&query).map_err(refused)?;
        let (offset, limit) = args.page();
        let hits: Vec<Hit> = found.hits.into_iter().skip(offset).collect();
        let shown = Shown {
            now: &now,
            args: &args,
            query: &query,
            as_of: self.dated_as(caller, None).await?,
        };
        let rows: Vec<Value> = hits.iter().map(|hit| shown.row(hit)).collect();
        let saving = self.call_budget(caller);
        let (core, mut layers) = shown.said(found.total, &saving);
        layers.extend(displaced.map(|note| note.returned_by(notes::recovery(&saving))));

        let (details, event) = (args.details == Some(true), query.clock);
        let frame = move |frame: &mut Map<String, Value>, shown: &[&Value]| {
            let claims = || hits[..shown.len()].iter().filter_map(Hit::claim);
            if event == Some(RankClock::HappenedAt) {
                let undated = claims().filter(|claim| claim.attributes.happened_at.is_none());
                frame.insert("rank_fallbacks".into(), undated.count().into());
            }
            let mut left_out = wire::Omissions::default();
            left_out.records(claims(), details);
            left_out.write(frame);
            frame.insert("results".into(), row::grouped(shown));
        };
        let rows = Rows::new("results", "hits", rows).page(offset, limit, found.total);
        let mut answer = Answer::new(core, layers).with_rows(rows.counted().with_frame(frame));
        let reship = args.reship == Some(true);
        answer.shelf = caller.map(|caller| self.shelf(caller, "search", reship, now.clone()));
        Ok(answer)
    }
}

/// What the parts of an answer read: the question, and the moment it was asked of.
struct Shown<'a> {
    now: &'a Moment,
    args: &'a SearchArgs,
    query: &'a SearchQuery,
    /// The day it is for the run that asks, which says whether a claim is stale.
    as_of: jiff::civil::Date,
}

const BOTH_TYPES: &str = "ask answers_type or fits_type, not both: one keeps the things carrying \
    some of a type's keys and says what each lacks, and the other keeps only the things carrying \
    every key";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::with_args;
    use crate::harness::*;
    use crate::memory::testing::*;
    use jojobot_domain::testing::*;
    use serde_json::json;

    /// **Each query-driven exclusion is reachable, and by the query the note
    /// gathering uses to reach it.**
    ///
    /// The gathering serves every note through `mail_searched`, the path a
    /// caller travels, rather than reading the sentence out of `note`. That is
    /// only worth anything while each reason's query really reaches that
    /// reason: a query that drifted would gather one reason's note twice and
    /// drop another, and the entry count would look exactly the same.
    #[test]
    fn every_query_driven_exclusion_is_reached_by_its_own_query() {
        for left_out in super::testing::walk(MailExcluded::NotAsked, MailExcluded::next) {
            assert_eq!(
                MailExcluded::of(&left_out.query()),
                Some(left_out),
                "the query written for {left_out:?} reaches a different reason"
            );
        }
        // The positive half's pair: an unnarrowed query holds none of these
        // reasons, so the walk above is not simply matching everything.
        assert_eq!(
            MailExcluded::of(&super::testing::asking_for_mail()),
            None,
            "a query that asks for mail and narrows nothing holds none of these reasons"
        );
    }

    /// **The note names every filter that can reach it.** A caller reading
    /// "this query filters on a property only a fact has" and then a list
    /// without the filter they passed is told their answer was narrowed by
    /// something they never sent — and goes looking for it.
    ///
    /// A type filter is NOT one of them, and gets a reason of its own: it asks
    /// which THINGS carry a type's keys, so mail is out because a message is
    /// not a thing rather than because the question is about rows.
    #[test]
    fn the_fact_scoped_note_names_every_filter_that_reaches_it() {
        let served = mail_searched(&SearchQuery {
            status: Some(FactStatus::Archived),
            ..super::testing::asking_for_mail()
        });
        let note = served["note"].as_str().expect("a note");
        for filter in ["status", "provenance", "subject", "edge"] {
            assert!(
                note.contains(filter),
                "the note leaves out {filter}, which is one of the filters that reaches it: {note}"
            );
        }
        assert!(
            !note.contains("answers_type"),
            "a type filter does not reach this reason, so naming it here would send a \
             caller looking for a narrowing that is not theirs: {note}"
        );

        let by_type = SearchQuery {
            answers_type: Some(DeclaredType::new("kiln-firing", Vec::new())),
            ..super::testing::asking_for_mail()
        };
        assert_eq!(
            MailExcluded::of(&by_type),
            Some(MailExcluded::TypeFiltered),
            "a type filter has a reason of its own"
        );
        let typed = mail_searched(&by_type);
        let note = typed["note"].as_str().expect("a note");
        assert!(
            note.contains("answers_type"),
            "…and the reason names the argument the caller actually passed: {note}"
        );
    }

    /// 🚨 **A search naming a displaced type does not match silently against
    /// the wrong shape.** Before this, `answers_type`/`fits_type` resolved
    /// straight to the type the software ships now, with no trace of what a
    /// caller's own declaration under that name used to hold.
    ///
    /// **Once per answer, not per hit.** Asserted with the search port
    /// answering nothing at all, so the note cannot be riding on a hit.
    #[tokio::test]
    async fn a_search_naming_a_displaced_type_names_it_once_in_the_answer() {
        let jojobot = handler();
        jojobot
            .writes
            .declare_type(
                DeclaredType::new(
                    "roster",
                    vec![Field::new("shift_lead", ValueType::Reference)],
                ),
                None,
            )
            .await
            .expect("the caller's own declaration lands");
        jojobot
            .writes
            .declare_type(
                DeclaredType::shipped("roster", vec![Field::new("starts", ValueType::Date)]),
                None,
            )
            .await
            .expect("the software's own write replaces a caller's");

        let found = json_of(
            &jojobot
                .call(
                    "search",
                    with_args(search_args(), json!({"answers_type": "roster"})),
                )
                .await
                .expect("search ok"),
        );
        let notes = found["type_displaced"]
            .as_array()
            .unwrap_or_else(|| panic!("names what the query's own type displaced: {found}"));
        assert_eq!(notes.len(), 1, "once per answer, not per hit: {found}");
        assert!(
            notes[0].as_str().unwrap_or_default().contains("shift_lead"),
            "names the caller's own key: {found}"
        );
    }

    /// **The positive above rests on this**: a type never displaced names
    /// nothing. Without it, an answer that always carried something under
    /// `type_displaced` would pass the case above for the wrong reason.
    #[tokio::test]
    async fn a_search_naming_a_type_never_displaced_names_nothing() {
        let jojobot = handler();
        jojobot
            .writes
            .declare_type(
                DeclaredType::shipped(
                    "always-shipped-search",
                    vec![Field::new("starts", ValueType::Date)],
                ),
                None,
            )
            .await
            .expect("the software declares its own types");

        let found = json_of(
            &jojobot
                .call(
                    "search",
                    with_args(
                        search_args(),
                        json!({"answers_type": "always-shipped-search"}),
                    ),
                )
                .await
                .expect("search ok"),
        );
        assert!(
            found.get("type_displaced").is_none(),
            "nothing was ever a caller's under this name, so nothing is named: {found}"
        );
    }

    async fn add_place(jojobot: &Jojobot, slug: &str, name: &str) {
        jojobot
            .writes
            .add_entity(jojobot_domain::memory::NewEntity::new(
                EntityId(format!("place:{slug}")),
                name,
                "user-named",
            ))
            .await
            .expect("the log takes the place")
            .written()
            .expect("the place is not blocked");
    }

    /// A handler that holds `count` claims a search for the meeting finds.
    async fn meetings(count: usize) -> Jojobot {
        ranked("committee meets", count, 0).await
    }

    /// A handler that holds `count` claims that say `words`, ranked in the order of their
    /// numbers, each with `details` characters of details.
    async fn ranked(words: &str, count: usize, details: usize) -> Jojobot {
        let jojobot = handler();
        claims_by_day(&jojobot, "person:alpha", words, count, details).await;
        jojobot
    }

    /// An answer of exactly `n` hits, from a session that is `sid`.
    async fn searched_with(jojobot: &Jojobot, sid: &str) -> serde_json::Value {
        let answer = jojobot
            .call(
                "search",
                with_args(
                    search_args(),
                    json!({"query": "committee meets","sid": sid}),
                ),
            )
            .await
            .expect("search ok");
        delivered(jojobot, answer, Some(sid), "search").await
    }

    fn carries_the_notes(body: &serde_json::Value) -> bool {
        body["matching"]["note"].is_string() && body["corpus"]["note"].is_string()
    }

    /// The caveats are taught once, including when the answer is thin or empty.
    #[tokio::test]
    async fn the_search_caveats_ride_once_a_session_even_on_thin_answers() {
        assert_eq!(
            THIN_ANSWER, 3,
            "the number a thin answer is measured against"
        );

        // ── a full answer: the first search of a session carries them, the
        //    second does not ────────────────────────────────────────────────
        let jojobot = meetings(3).await;
        let sid = writing_as(&jojobot);
        let first = searched_with(&jojobot, &sid).await;
        assert_eq!(first["count"], 3, "{first}");
        assert!(
            carries_the_notes(&first),
            "the first search teaches them: {first}"
        );
        let second = searched_with(&jojobot, &sid).await;
        assert_eq!(second["count"], 3, "{second}");
        assert!(
            second["matching"]["note"].is_null() && second["corpus"].is_null(),
            "the second full search does not repeat them: {second}"
        );
        assert!(
            second["matching"]["exact"].is_boolean(),
            "what the query was is still said: {second}"
        );

        // ── a fresh session is taught again ──────────────────────────────────
        let other = as_bot(&jojobot, "delta");
        let fresh = searched_with(&jojobot, &other).await;
        assert!(
            carries_the_notes(&fresh),
            "a new session learns them: {fresh}"
        );

        // ── thin and empty answers teach once too ───────────────────────────
        let thin_jojobot = meetings(2).await;
        let thin_sid = writing_as(&thin_jojobot);
        for which in ["first", "second"] {
            let answer = searched_with(&thin_jojobot, &thin_sid).await;
            assert_eq!(answer["count"], 2, "{answer}");
            assert_eq!(
                carries_the_notes(&answer),
                which == "first",
                "the {which} thin answer: {answer}"
            );
        }

        // ── and an empty one ─────────────────────────────────────────────────
        let empty_jojobot = handler();
        let empty_sid = writing_as(&empty_jojobot);
        for which in ["first", "second"] {
            let answer = searched_with(&empty_jojobot, &empty_sid).await;
            assert_eq!(answer["count"], 0, "{answer}");
            assert_eq!(
                carries_the_notes(&answer),
                which == "first",
                "the {which} empty answer: {answer}"
            );
        }
    }

    /// A caller with no identity cannot be tracked, so it is never told "once":
    /// every full answer it gets carries the caveats.
    #[tokio::test]
    async fn an_anonymous_full_search_always_carries_the_caveats() {
        let jojobot = meetings(3).await;
        for which in ["first", "second"] {
            let answer = json_of(
                &jojobot
                    .call(
                        "search",
                        with_args(search_args(), json!({"query": "committee meets"})),
                    )
                    .await
                    .expect("search ok"),
            );
            assert!(
                carries_the_notes(&answer),
                "the {which} anonymous search: {answer}"
            );
        }
    }

    /// 🚨 **A search over mail says whose mail it never reaches.** A person's
    /// box, the operator's, is kept out of the index, so a hit list over mail is
    /// a list over every OTHER box. An answer that said only `searched: true`
    /// read as "no message says that", including a message to the operator. The
    /// mail field names the exclusion beside the coverage, and a search that did
    /// not ask for mail carries no such claim, since it searched none.
    #[tokio::test]
    async fn a_mail_search_says_which_boxes_it_never_searches() {
        let ask = |include_mail: bool| {
            with_args(
                search_args(),
                json!({"query": "kiln","include_mail": include_mail}),
            )
        };
        let with_mail = json_of(
            &handler()
                .call("search", ask(true))
                .await
                .expect("search ok"),
        );
        assert_eq!(with_mail["mail"]["searched"], true, "{with_mail}");
        let note = with_mail["mail"]["not_searched"]
            .as_str()
            .unwrap_or_else(|| panic!("the exclusion is named: {with_mail}"));
        assert!(note.contains("operator"), "names whose box: {note}");
        assert!(
            note.contains("reports_to"),
            "names the chart that keeps other mail out: {note}"
        );
        assert!(
            note.contains("senders"),
            "scopes the chart's exclusion to mail somebody else sent: {note}"
        );
        assert!(
            !note.contains('\n') && !note.contains("  "),
            "one line: {note:?}"
        );

        // The other side: a search that did not ask for mail searched none, so
        // it claims nothing about whose box it left out.
        let without = json_of(
            &handler()
                .call("search", ask(false))
                .await
                .expect("search ok"),
        );
        assert_eq!(without["mail"]["searched"], false, "{without}");
        assert!(without["mail"]["not_searched"].is_null(), "{without}");
    }

    /// The query a `search` call with these arguments asks.
    fn query_of(arguments: serde_json::Value) -> SearchQuery {
        let args: SearchArgs = serde_json::from_value(arguments).expect("search arguments");
        let kinds = handler().reads.kind_set();
        prepared_query(&kinds, &args, None, MailReader::Nobody, None, None).expect("a query")
    }

    /// Every argument becomes the typed query it means — including the edge filter, which is
    /// the whole point of the verb.
    #[test]
    fn search_translates_every_argument_into_the_query() {
        let query = query_of(
            json!({"query": "winter","kind": "person","status": "archived","provenance": "testimony","standing": "open","subject": "person:alpha","edge": {"shape": "location","object": "place:shelbyville"},"include_mail": false,"include_history": false,"limit": 5,"clock": "happened_at"}),
        );

        assert_eq!(query.terms(), Some("winter"));
        assert!(!query.include_mail, "the caller's exclusion is kept");
        assert_eq!(query.kind, Some(EntityKind::PERSON));
        assert_eq!(query.status, Some(FactStatus::Archived));
        assert_eq!(query.provenance, Some(Provenance::Testimony));
        assert_eq!(query.standing, Some(Standing::Open));
        assert_eq!(
            query.subject.as_ref().map(|s| s.as_str()),
            Some("person:alpha")
        );
        let edge = query
            .edge
            .expect("the edge filter must survive translation");
        assert_eq!(edge.shape, Some(EdgeShape::Location));
        assert_eq!(edge.object.as_str(), "place:shelbyville");
        assert_eq!(query.limit, 5);
        assert_eq!(query.rank_clock, RankClock::HappenedAt);
    }

    /// **The edge filter takes the word a read served as well as the word a
    /// caller writes**: `relatedTo` and `connection` are the same shape. The unknown
    /// word is the negative half, in `malformed_search_filters_are_refused` above.
    #[test]
    fn the_edge_filter_takes_either_word_for_a_shape() {
        for word in ["connection", "relatedTo"] {
            let query = query_of(
                json!({"edge": {"shape": word,"object": "person:nelson"},"query": "winter"}),
            );
            let edge = query.edge.expect("the edge filter must survive");
            assert_eq!(edge.shape, Some(EdgeShape::Connection), "{word}");
        }
    }

    /// A call that names no limit asks for a page of the default size.
    #[test]
    fn a_call_with_no_limit_asks_for_the_default_page() {
        assert_eq!(query_of(json!({"query": "winter"})).limit, DEFAULT_LIMIT);
    }

    /// Neither text nor a filter is a request for everything, which is not a
    /// search — and it is the caller's mistake, whatever adapter is behind us.
    #[tokio::test]
    async fn search_with_neither_text_nor_a_filter_is_a_blocked_answer() {
        let body = blocked(
            &handler()
                .call("search", search_args())
                .await
                .expect("a caller mistake is an answer, not a protocol failure"),
        );
        assert_eq!(body["wrote"], false, "{body}");
        assert!(
            body["how_to_proceed"]
                .as_str()
                .is_some_and(|advice| !advice.is_empty()),
            "a refusal names a way forward: {body}"
        );
    }

    /// Bad tokens are client errors, not silent fallbacks: a mistyped `status`
    /// that quietly became `active` would answer a question about archived
    /// rows with the live ones and look like a straight answer.
    ///
    /// **Every case carries query text**, so the refusal can only be the bad
    /// token. Without it, an implementation that dropped the filter entirely
    /// would still error — as an unbounded search — and this would pass green
    /// over a `search` that ignored its filters.
    ///
    /// **Refused either way, and the CHANNEL splits on where the fault is
    /// decided.** A caller mistake the domain sees comes back as a blocked
    /// answer with a way forward (rule 68). A token the MCP edge cannot parse
    /// at all — one naming no kind, no status, no provenance, no shape — is
    /// refused before any domain error exists, so it never reaches that path
    /// and stays a protocol error.
    ///
    /// That split is a boundary rather than an oversight, and the two groups
    /// sit side by side here because it is what the boundary costs a caller:
    /// two shapes of refusal for two faults they cannot tell apart. Where a
    /// malformed argument is decided is its own question.
    #[tokio::test]
    async fn malformed_search_filters_are_refused() {
        let jojobot = handler();
        let searching = || with_args(search_args(), json!({"query": "winter"}));

        // Decided at the edge: still errors.
        let unparsable = [
            with_args(searching(), json!({"kind": "receipt"})),
            with_args(searching(), json!({"status": "retired"})),
            with_args(searching(), json!({"provenance": "maybe"})),
            with_args(
                searching(),
                json!({"edge": {"shape": "knows","object": "place:contract-x"}}),
            ),
            with_args(searching(), json!({"clock": "taken_in"})),
        ];
        for args in unparsable {
            let err = jojobot
                .call("search", args)
                .await
                .expect_err("a malformed filter must be refused");
            assert_eq!(err.code, ErrorCode::INVALID_PARAMS);
        }

        // Decided by the domain: blocked answers.
        let refused = [
            // A *bare* subject is read as a person, as everywhere else — so the
            // malformed case is one that can't be an id at all.
            with_args(searching(), json!({"subject": "person:contract-a|b"})),
            with_args(
                searching(),
                json!({"edge": {"object": "place:contract-a|b"}}),
            ),
            with_args(searching(), json!({"limit": 0})),
        ];
        for args in refused {
            let body = blocked(
                &jojobot
                    .call("search", args)
                    .await
                    .expect("a caller mistake is an answer, not a protocol failure"),
            );
            assert_eq!(body["wrote"], false, "{body}");
            assert!(
                body["how_to_proceed"]
                    .as_str()
                    .is_some_and(|advice| !advice.is_empty()),
                "a refusal names a way forward: {body}"
            );
        }
    }

    /// **Mail comes back in the one list, and unmistakably as mail.** A message
    /// hit says which box, which state, who sent it, and the id `read_message`
    /// takes — without those it is an anonymous paragraph and a reader cannot
    /// tell a live task from an archived report. The body is a snippet: taking
    /// the whole message is `read_message`'s job, and that is a deliberate act.
    /// 🚨 **An answer admits the WORDS may have missed, even when everything
    /// was searched.**
    ///
    /// Matching is loose now: stems, and most of a query's terms rather than
    /// all of them. **So a hit list is what the matcher FOUND, not everything
    /// that is there** — and an empty answer means the wording missed, never
    /// that nobody said it.
    ///
    /// ⛔️ **The coverage notes cannot carry this.** They answer *was
    /// everything searched*, and here everything WAS: `memory.searched` is
    /// true beside it. **A caller told the index is complete and nothing else
    /// reads an empty answer as never-recorded**, which is the fabrication
    /// shape this exists to stop.
    ///
    /// ⚠️ **Asserted on a fully-loaded index on purpose.** A case that only
    /// checked the note on a degraded one would pass against a build that
    /// folded this into coverage.
    #[tokio::test]
    async fn an_answer_says_the_wording_may_have_missed_even_when_all_was_searched() {
        let body = json_of(
            &handler()
                .call(
                    "search",
                    with_args(search_args(), json!({"query": "committee meets"})),
                )
                .await
                .expect("search ok"),
        );
        assert_eq!(body["count"], 0, "the empty answer is the case");
        assert_eq!(
            body["memory"]["searched"], true,
            "the point is that everything WAS searched and a miss is still possible",
        );
        assert_eq!(
            body["matching"]["exact"], false,
            "an answer over loose matching did not say it was loose",
        );
        let note = body["matching"]["note"]
            .as_str()
            .unwrap_or_else(|| panic!("the field is there and says nothing: {body}"));
        // ⚠️ **One clean line.** A wrapped literal that loses its continuation
        // renders runs of spaces, and this note is read by an agent — I shipped
        // exactly that for a few minutes and only a sabotage's own output
        // showed it.
        assert!(
            !note.contains('\n') && !note.contains("  "),
            "the note is not one clean line: {note:?}",
        );

        // ⭐ **And a handle is exempt and says so.** It is matched whole, so an
        // empty answer under one really does mean no such thing is held —
        // without this half, a build that called every query approximate would
        // pass.
        let handle = json_of(
            &handler()
                .call(
                    "search",
                    with_args(search_args(), json!({"query": "person:alpha"})),
                )
                .await
                .expect("search ok"),
        );
        assert_eq!(
            handle["matching"]["exact"], true,
            "a handle was reported as loosely matched: {handle}",
        );
    }

    /// 🚨 **A third axis, and it is not folded into either of the other two.**
    ///
    /// Coverage answers *was everything searched*. The matching note answers
    /// *did the query match what is there*. Neither answers *is there content
    /// this search does not look at* — matching reaches a claim's CURRENT wording
    /// unless `include_history` is set, so a claim written more than once may
    /// hold, in an earlier wording, content this search does not find regardless
    /// of how complete the index is or how well the query is worded.
    ///
    /// **Both halves in one read, on purpose.** A fully-loaded index means the
    /// note cannot be mistaken for a coverage gap; an exact-handle query means
    /// it cannot be mistaken for the relaxed-matching warning. The note
    /// survives both, which is what proves it is its own field rather than a
    /// clause folded into either neighbour.
    #[tokio::test]
    async fn a_search_answer_names_the_content_matching_never_reaches() {
        let body = json_of(
            &handler()
                .call(
                    "search",
                    with_args(search_args(), json!({"query": "person:alpha"})),
                )
                .await
                .expect("search ok"),
        );
        assert_eq!(
            body["memory"]["searched"], true,
            "a loaded index, so the note below cannot be the coverage gap: {body}",
        );
        assert_eq!(
            body["matching"]["exact"], true,
            "an exact handle, so the note below cannot be the relaxed-matching warning: {body}",
        );
        let note = body["corpus"]["note"]
            .as_str()
            .unwrap_or_else(|| panic!("the field is there and says nothing: {body}"));
        assert!(
            !note.contains('\n') && !note.contains("  "),
            "the note is not one clean line: {note:?}",
        );
        assert_ne!(
            Some(note),
            body["matching"]["note"].as_str(),
            "the corpus note is not the matching note wearing a new key: {body}",
        );
    }

    /// **The corpus note does not say search never looks at earlier wordings,
    /// because a search can be told to.** Asked without `include_history`, the
    /// note names the argument that reaches them; asked with it, the note says
    /// the earlier wordings were matched and does not tell the caller to ask
    /// again. Both halves, so a note that always sent a caller to
    /// `include_history` would fail the second.
    #[tokio::test]
    async fn the_corpus_note_follows_whether_a_search_reached_earlier_wordings() {
        let note_when = |asked: Option<bool>| async move {
            let body = json_of(
                &handler()
                    .call(
                        "search",
                        with_args(
                            search_args(),
                            json!({"query": "person:alpha","include_history": asked}),
                        ),
                    )
                    .await
                    .expect("search ok"),
            );
            body["corpus"]["note"]
                .as_str()
                .unwrap_or_else(|| panic!("the corpus note is there: {body}"))
                .to_string()
        };
        let without = note_when(None).await;
        assert!(
            without.contains("include_history") && without.contains("history_record"),
            "the note does not name both doors onto an earlier wording: {without}"
        );
        assert!(
            !without.contains("never looks"),
            "the note says search never looks at earlier wordings: {without}"
        );
        let with = note_when(Some(true)).await;
        assert!(
            !with.contains("never looks") && with.contains("history_record"),
            "the note for a search that matched earlier wordings is wrong: {with}"
        );
        assert!(
            !with.contains("Search again"),
            "the note sends a caller back to a search it already made: {with}"
        );
        assert!(
            !with.contains('\n') && !with.contains("  ") && !without.contains('\n'),
            "a note is one clean line"
        );
    }

    /// **A search that leaves mail out says why.** A call that did not ask for mail and a
    /// call about facts alone are two absences, and neither reads as "no message says that".
    #[tokio::test]
    async fn a_search_that_leaves_mail_out_says_why() {
        // The caller's own exclusion is a different absence, and says so.
        let excluded = json_of(
            &handler()
                .call(
                    "search",
                    with_args(
                        search_args(),
                        json!({"query": "damper","include_mail": false}),
                    ),
                )
                .await
                .expect("search ok"),
        );
        assert_eq!(excluded["mail"]["searched"], false);
        assert!(
            excluded["mail"]["note"]
                .as_str()
                .expect("a note")
                .contains("include_mail"),
            "an exclusion the caller asked for must not read as an outage: {excluded}"
        );

        // …and so is a query that is about facts to begin with.
        let fact_scoped = json_of(
            &handler()
                .call(
                    "search",
                    with_args(
                        search_args(),
                        json!({"query": "damper","provenance": "testimony","include_mail": true}),
                    ),
                )
                .await
                .expect("search ok"),
        );
        assert_eq!(fact_scoped["mail"]["searched"], false);
        assert!(
            fact_scoped["mail"]["note"]
                .as_str()
                .expect("a note")
                .contains("only a fact has"),
            "got {fact_scoped}"
        );
    }

    /// **A `kind` filter excludes every message, and the answer has to say so.**
    /// The exclusion is structural and silent — a message doc carries no `kind`
    /// field, so the filter's own MUST clause drops it, exactly as it drops
    /// prose in nobody's doc. The coverage block knew three reasons and not this
    /// one, so `kind`-filtered answers claimed `searched: true` while the tool
    /// description tells a caller to trust that field. A field worth reading is
    /// a field that has to be right in every case, not in most of them.
    #[tokio::test]
    async fn a_kind_filter_reports_that_mail_was_left_out() {
        let body = json_of(
            &handler()
                .call(
                    "search",
                    with_args(
                        search_args(),
                        json!({"query": "damper","kind": "person","include_mail": true}),
                    ),
                )
                .await
                .expect("search ok"),
        );
        assert_eq!(
            body["mail"]["searched"], false,
            "a kind filter leaves no message in the answer, so it cannot claim it searched them"
        );
        let note = body["mail"]["note"].as_str().expect("an absence says why");
        assert!(
            note.contains("kind"),
            "…and it says which filter did it, since the caller can drop that one: {note}"
        );

        // The tool description makes the same promise, so it names this case too.
        let tools = Jojobot::tool_router().list_all();
        let description = tools
            .iter()
            .find(|t| t.name == "search")
            .expect("search is a tool")
            .description
            .as_deref()
            .unwrap_or_default();
        assert!(
            description.contains("kind") && description.contains("mail"),
            "the description tells a caller kind and mail interact: {description}"
        );
    }

    /// **The description states a refusal rule, so it owes the list that rule
    /// runs on.**
    ///
    /// "A call with neither query nor one of those filters is refused" is a
    /// promise about what the validator does, and it is true only while the
    /// list beside it is the validator's own. A filter the validator accepts
    /// alone and the list leaves out is a caller told its call will be refused
    /// when it will not — so the caller invents a text query to get past a gate
    /// that was never there, and narrows an answer it wanted whole.
    ///
    /// **Both halves per filter**, because either alone passes on nothing: the
    /// validator really accepts that filter as a query's stand-in, and the
    /// description really names it. Matching a name the validator refuses would
    /// be pinning prose about a rule that does not exist.
    #[test]
    fn the_search_description_names_every_filter_that_stands_in_for_a_query() {
        let a_type = || DeclaredType::new("kiln-firing", vec![Field::new("cone", ValueType::Text)]);
        let alone = [
            (
                "kind",
                SearchQuery {
                    kind: Some(EntityKind::PERSON),
                    ..SearchQuery::default()
                },
            ),
            (
                "status",
                SearchQuery {
                    status: Some(FactStatus::Archived),
                    ..SearchQuery::default()
                },
            ),
            (
                "provenance",
                SearchQuery {
                    provenance: Some(Provenance::Testimony),
                    ..SearchQuery::default()
                },
            ),
            (
                "subject",
                SearchQuery {
                    subject: Some(EntityId("person:alpha".into())),
                    ..SearchQuery::default()
                },
            ),
            (
                "edge",
                SearchQuery {
                    edge: Some(EdgeFilter {
                        shape: Some(EdgeShape::Location),
                        object: EntityId("place:shelbyville".into()),
                    }),
                    ..SearchQuery::default()
                },
            ),
            (
                "answers_type",
                SearchQuery {
                    answers_type: Some(a_type()),
                    ..SearchQuery::default()
                },
            ),
            (
                "fits_type",
                SearchQuery {
                    fits_type: Some(a_type()),
                    ..SearchQuery::default()
                },
            ),
        ];

        let tools = Jojobot::tool_router().list_all();
        let description = tools
            .iter()
            .find(|t| t.name == "search")
            .expect("search is a tool")
            .description
            .as_deref()
            .unwrap_or_default()
            .to_string();

        for (name, query) in alone {
            assert!(
                query.text.is_none(),
                "{name} has to stand in for the query, so this case carries no text"
            );
            query.validate().unwrap_or_else(|e| {
                panic!(
                    "{name} alone is accepted as a query's stand-in, but the validator said: {e}"
                )
            });
            assert!(
                description.contains(name),
                "…and the description states the refusal without naming {name}, so a caller \
                 passing it alone reads that its call will be refused: {description}"
            );
        }
    }

    /// `search`'s description must never claim mail is unreachable from
    /// here — that is false, and it would send a caller to a second verb
    /// that does not exist. Pinned rather than fixed once, because the
    /// sentence is exactly the kind that survives a rewrite by being
    /// plausible.
    #[test]
    fn the_search_description_no_longer_says_mail_is_unsearchable() {
        let tools = Jojobot::tool_router().list_all();
        let search = tools
            .iter()
            .find(|t| t.name == "search")
            .expect("search is a tool");

        // **All three surfaces, not the one that was noticed.** The claim was
        // written down in three places — the tool description, the orientation
        // `start_here` hands over, and the server instructions every
        // client loads before it calls anything — and fixing one leaves a
        // session reading either of the others exactly as misinformed as before.
        let instructions = handler().get_info().instructions.unwrap_or_default();
        let essay = crate::orientation::essay::testing::orientation();
        for (surface, text) in [
            (
                "the search description",
                search.description.as_deref().unwrap_or_default(),
            ),
            ("the orientation", essay.as_str()),
            ("the server instructions", instructions.as_str()),
        ] {
            for stale in [
                "Messages and mailboxes are not searchable",
                "not searchable here",
                "sees memory only",
                "never messages",
            ] {
                assert!(
                    !text.contains(stale),
                    "{surface} still claims mail is out of reach ({stale:?})"
                );
            }
            assert!(
                text.contains("searchable") || text.contains("include_mail"),
                "{surface} has to say that mail IS reachable — silence reads as the old claim"
            );
        }
        assert!(
            search
                .description
                .as_deref()
                .unwrap_or_default()
                .contains("include_mail"),
            "…and the description has to name the parameter that takes mail back out"
        );
    }

    /// **One list, every hit typed — and none of them bare.** An entity, a fact
    /// and a prose match come back together, each saying what it is, carrying
    /// what makes it actionable, *and* carrying its surroundings: the fact names
    /// the entities it is about and sits on, the entity and the prose doc carry
    /// the edges that place them in the graph.
    #[tokio::test]
    async fn search_renders_a_mixed_list_of_typed_hits() {
        let jojobot = handler();
        for (handle, name) in [
            ("org:contract-guild", "Contract Guild"),
            ("work:first-mix", "Winter Mix"),
        ] {
            jojobot
                .writes
                .add_entity(jojobot_domain::memory::NewEntity::new(
                    EntityId(handle.into()),
                    name,
                    "user-named",
                ))
                .await
                .expect("the log takes the thing")
                .written()
                .expect("the thing is not blocked");
        }
        let guild = Edge::new(EdgeShape::Membership, EntityId("org:contract-guild".into()));
        let mut alpha = jojobot_domain::memory::NewEntity::new(
            EntityId::person("person:alpha"),
            "Alpha",
            "user-named",
        );
        alpha.aliases = vec!["Al".into()];
        jojobot
            .writes
            .add_entity(alpha)
            .await
            .expect("the log takes the person")
            .written()
            .expect("the person is not blocked");
        for (home, words) in [
            ("work:first-mix", "a first recording"),
            ("person:alpha", "spending the winter away"),
        ] {
            let mut claim =
                build_new_fact(EntityId(home.into()), words, jiff::civil::date(2026, 7, 1))
                    .with_edge(Some(guild.clone()));
            claim.details = Some("said so in June".into());
            claim.provenance = Provenance::Testimony;
            jojobot
                .writes
                .capture(claim)
                .await
                .expect("the claim is taken")
                .written()
                .expect("the claim is not blocked");
        }
        jojobot
            .writes
            .set_prose(
                &EntityId::person("person:alpha"),
                "In winter, allergic to penicillin.",
                None,
            )
            .await
            .expect("the prose is stored");

        let body = json_of(
            &jojobot
                .call(
                    "search",
                    with_args(
                        search_args(),
                        json!({"query": "winter",// The case compares the whole hit, details included.
"details": true,"include_links": true}),
                    ),
                )
                .await
                .expect("search ok"),
        );
        // The claim on the work matches too, by the name of the work.
        assert_eq!(body["count"], 4, "{body}");
        let results = body["results"].as_array().expect("a list of results");
        // The ranking is not what this case is about, so each hit is found by what it is.
        let of = |kind: &str| {
            results
                .iter()
                .find(|hit| hit["hit"] == kind)
                .unwrap_or_else(|| panic!("no {kind} hit: {body}"))
        };
        let claim = results
            .iter()
            .find(|hit| hit["address"] == "person:alpha#f1")
            .unwrap_or_else(|| panic!("no claim on the person: {body}"));
        let results = [of("entity"), claim, of("prose")];

        assert_eq!(results[0]["hit"], "entity");
        assert_eq!(results[0]["id"], "work:first-mix");
        assert_eq!(results[0]["type"], "CreativeWork", "the schema.org name");
        // **And no id of the thing it was stored in.** It was the one place a
        // caller could learn that an entity has a document behind it, and it
        // addressed nothing — every verb here takes a handle or a fact address.
        assert!(
            results[0]["doc"].is_null(),
            "an entity hit says where it sits in the graph, never where it sits in a store"
        );
        assert_eq!(
            results[0]["edges"][0]["type"], "membership",
            "where it sits in the graph"
        );
        assert_eq!(results[0]["edges"][0]["object"], "org:contract-guild");

        assert_eq!(results[1]["hit"], "fact");
        assert_eq!(
            results[1]["address"], "person:alpha#f1",
            "a fact hit is editable"
        );
        assert!(
            results[1].get("subject").is_none(),
            "the parent names this subject"
        );
        assert_eq!(results[1]["content"], "spending the winter away");
        assert_eq!(results[1]["details"], "said so in June");
        assert_eq!(results[1]["provenance"], "testimony");
        assert_eq!(results[1]["status"], "active");
        assert_eq!(results[1]["recorded_at"], "2026-07-01");
        assert_eq!(results[1]["edge"]["type"], "membership");
        assert_eq!(results[1]["edge"]["object"], "org:contract-guild");
        // …and the surroundings, resolved: who this is about, and whose page it
        // sits on. A handle alone costs the reader a call to find out.
        assert_eq!(results[1]["parent"]["id"], "person:alpha");
        assert_eq!(results[1]["parent"]["type"], "Person");
        assert_eq!(results[1]["parent"]["name"], "Alpha");
        // …under the same key an entity hit uses, so one shape means one thing.
        assert_eq!(
            results[1]["parent"]["alternateName"][0], "Al",
            "a search on the nickname has to show the linkage on the hit itself"
        );

        assert_eq!(results[2]["hit"], "prose");
        assert!(
            results[2]["doc"].is_null(),
            "…and neither does a stretch of prose: what a caller can act on is its entity"
        );
        assert!(
            results[2].get("title").is_none(),
            "the entity already carries this name"
        );
        assert_eq!(results[2]["entity"]["id"], "person:alpha");
        assert_eq!(results[2]["entity"]["name"], "Alpha");
        assert_eq!(
            results[2]["entity"]["alternateName"][0], "Al",
            "the names it answers to come with it"
        );
        assert_eq!(results[2]["edges"][0]["object"], "org:contract-guild");
        assert!(
            results[2]["snippet"]
                .as_str()
                .is_some_and(|snippet| snippet.contains("penicillin")),
            "{body}"
        );
    }

    /// **`parse_rank_clock` pinned directly**: the default, both named words,
    /// and a refusal that names both words a caller could have meant — so a
    /// caller who typos `clock` is told the two it can be, not just that it
    /// was wrong.
    #[test]
    fn parse_rank_clock_defaults_to_recorded_on_and_names_both_words_on_refusal() {
        assert_eq!(parse_rank_clock(None).unwrap(), RankClock::RecordedAt);
        assert_eq!(parse_rank_clock(Some("")).unwrap(), RankClock::RecordedAt);
        assert_eq!(
            parse_rank_clock(Some("recorded_on")).unwrap(),
            RankClock::RecordedAt
        );
        assert_eq!(
            parse_rank_clock(Some("happened_at")).unwrap(),
            RankClock::HappenedAt
        );
        let err = parse_rank_clock(Some("taken_in")).expect_err("not one of the two words");
        assert_eq!(err.code, ErrorCode::INVALID_PARAMS);
        assert!(
            err.message.contains("recorded_on") && err.message.contains("happened_at"),
            "the refusal names both words a caller could have meant: {}",
            err.message
        );
    }

    /// **`clock` becomes the `rank_clock` it names**, on the query the ranking is made by
    /// and not just on the answer's echo. The default is `recorded_on`.
    #[test]
    fn clock_becomes_the_named_rank_clock_of_the_query() {
        for (asked, wanted) in [
            (None, RankClock::RecordedAt),
            (Some("recorded_on"), RankClock::RecordedAt),
            (Some("happened_at"), RankClock::HappenedAt),
        ] {
            let query = query_of(json!({"query": "damper","clock": asked}));
            assert_eq!(query.rank_clock, wanted, "clock: {asked:?}");
        }
    }

    /// Two claims with no `happened_at` and one that holds it — asymmetric on purpose, so
    /// counting the wrong side would not land on the same number as counting the right one.
    async fn claims_missing_and_holding_happened_at() -> Jojobot {
        let jojobot = handler();
        claims_by_day(&jojobot, "person:alpha", "a claim", 2, 0).await;
        let mut dated = build_new_fact(
            EntityId::person("person:alpha"),
            "a claim with its day",
            jiff::civil::date(2026, 7, 1),
        );
        dated.attributes.happened_at = Some(jiff::civil::date(2026, 6, 1));
        jojobot
            .writes
            .capture(dated)
            .await
            .expect("the claim is taken")
            .written()
            .expect("the claim is not blocked");
        jojobot
    }

    /// **`rank_clock` echoes the query on every answer, and `rank_fallbacks`
    /// is the honest half of ranking by `happened_at`**: null when nobody
    /// asked for it — the question was not asked, never a silent zero — and,
    /// when asked, the exact count of facts that had no `happened_at` to rank
    /// by and fell back to `recorded_at`. Two undated facts against one dated
    /// one is what proves the count is the undated side, not the dated one,
    /// nor 0, nor the whole list.
    #[tokio::test]
    async fn rank_clock_and_fallbacks_are_reported_on_the_answer() {
        let jojobot = claims_missing_and_holding_happened_at().await;

        let default_clock = json_of(
            &jojobot
                .call(
                    "search",
                    with_args(search_args(), json!({"query": "claim"})),
                )
                .await
                .expect("search ok"),
        );
        assert_eq!(default_clock["rank_clock"], "recorded_on");
        assert!(
            default_clock["rank_fallbacks"].is_null(),
            "ranking by recorded_on never asked the happened_at question, so the count is \
             null rather than a silent zero: {default_clock}"
        );

        let by_happened_at = json_of(
            &jojobot
                .call(
                    "search",
                    with_args(
                        search_args(),
                        json!({"query": "claim","clock": "happened_at"}),
                    ),
                )
                .await
                .expect("search ok"),
        );
        assert_eq!(by_happened_at["rank_clock"], "happened_at");
        assert_eq!(
            by_happened_at["rank_fallbacks"], 2,
            "two of the three facts had no happened_at: {by_happened_at}"
        );
    }

    /// **Search's session route, travelling the caller's own path**: the guard that keeps a
    /// bot's runs to itself holds through `Jojobot::search`, the surface a caller calls.
    ///
    /// Three assertions from one query, sharing one corpus, so each is
    /// meaningful rather than merely true: otto finds its own beat (the
    /// corpus is real and matchable), otto does not find milhouse's beat
    /// (owner scoping, not an empty index), and an anonymous caller finds
    /// neither (the constraint applies with no identity at all, which the
    /// first assertion already proved is not the same as nothing being
    /// there).
    #[tokio::test]
    async fn search_finds_a_bots_own_run_never_anothers_and_never_anonymously() {
        let jojobot = handler_on(&crate::harness::Served::bare());

        let otto_sid = writing_as(&jojobot);
        crate::session::testing::journal_entry(
            &jojobot,
            &otto_sid,
            "otto's own beat: the damper is hand-cut",
        )
        .await;

        let milhouse_sid = key_of_a_run(&jojobot, "bot:milhouse");
        crate::session::testing::journal_entry(
            &jojobot,
            &milhouse_sid,
            "milhouse's own beat: the damper is hand-cut",
        )
        .await;

        let session_owners = |answer: &serde_json::Value| -> Vec<String> {
            answer["results"]
                .as_array()
                .expect("a results array")
                .iter()
                .filter(|hit| hit["hit"] == "session")
                .map(|hit| hit["bot"].as_str().expect("a bot handle").to_string())
                .collect()
        };

        let query =
            |sid: Option<String>| with_args(search_args(), json!({"query": "damper","sid": sid}));

        let mine = json_of(
            &jojobot
                .call("search", query(Some(otto_sid)))
                .await
                .expect("search answers rather than failing the protocol"),
        );
        let owners = session_owners(&mine);
        assert!(
            owners.contains(&"bot:otto".to_string()),
            "a bot must find its own run: {mine}"
        );
        assert!(
            !owners.contains(&"bot:milhouse".to_string()),
            "another bot's run is not this bot's to read: {mine}"
        );

        let anonymous = json_of(
            &jojobot
                .call("search", query(None))
                .await
                .expect("search answers rather than failing the protocol"),
        );
        assert!(
            session_owners(&anonymous).is_empty(),
            "a caller with no identity must find no session hits at all, not merely fewer: \
             {anonymous}"
        );
    }

    /// **What a search returned is what the session was shown.**
    ///
    /// The search verb is one of the three read sites the creation question
    /// reads from. Its hit is a place; a creation beside it that lands carries
    /// the question naming it. Paired with the same creation by a session that
    /// ran no search, which is asked nothing.
    #[tokio::test]
    async fn a_thing_a_search_returned_is_a_thing_a_later_creation_is_asked_about() {
        let jojobot = handler();
        add_place(&jojobot, "wonder-wharf", "Wonder Wharf").await;
        let sid = writing_as(&jojobot);
        let quiet = key_of_a_run(&jojobot, "bot:otto");
        let create = |sid: String| {
            let jojobot = jojobot.clone();
            async move {
                json_of(
                    &jojobot
                        .call(
                            "add_entity",
                            with_args(
                                add_args("place", "contract-wonder-road", "Wharf Road"),
                                json!({"sid": sid}),
                            ),
                        )
                        .await
                        .expect("add ok"),
                )
            }
        };
        let answer = jojobot
            .call(
                "search",
                with_args(search_args(), json!({"query": "wharf","sid": sid.clone()})),
            )
            .await
            .expect("search ok");
        delivered(&jojobot, answer, Some(&sid), "search").await;

        let unasked = create(quiet).await;
        assert!(
            !unasked.to_string().contains("place:wonder-wharf"),
            "a session that ran no search was asked: {unasked}",
        );
        let asked = {
            // The same handle cannot be created twice, so the asked session
            // creates beside the same hit under another handle.
            json_of(
                &jojobot
                    .call(
                        "add_entity",
                        with_args(
                            add_args("place", "contract-wonder-lane", "Wharf Lane"),
                            json!({"sid": sid}),
                        ),
                    )
                    .await
                    .expect("add ok"),
            )
        };
        assert!(
            asked.to_string().contains("place:wonder-wharf"),
            "a thing the search returned was not asked about: {asked}",
        );
    }
    /// 🚨 **An empty search names the population it looked through.** The
    /// matching note says the wording may have missed; this says what was
    /// searched at all: the kind and the status the call narrowed to, that
    /// earlier wordings and mail were left out, and the way to widen. Added
    /// only to an answer that returned nothing.
    #[tokio::test]
    async fn an_empty_search_names_what_it_looked_through_and_a_hit_carries_no_such_line() {
        let empty = json_of(
            &handler()
                .call(
                    "search",
                    with_args(
                        search_args(),
                        json!({"query": "committee meets","kind": "place"}),
                    ),
                )
                .await
                .expect("search ok"),
        );
        assert_eq!(empty["count"], 0, "{empty}");
        let line = empty["searched"]
            .as_str()
            .expect("an empty search names its population");
        assert!(!line.contains('\n'), "one line: {line}");
        assert!(line.contains("place"), "names the kind: {line}");
        assert!(
            !line.contains("committee"),
            "the line does not echo the caller's own words back: {line}"
        );
        assert!(
            line.contains("archived"),
            "names the status it left out: {line}"
        );
        assert!(
            line.contains("include_mail"),
            "names the mail it left out: {line}"
        );
        assert!(
            line.contains("include_history"),
            "names the earlier wordings it left out: {line}"
        );

        // The positive: the same call with one hit returns it and no line.
        let held = handler();
        add_place(&held, "wonder-wharf", "Wonder Wharf").await;
        claims_by_day(&held, "place:wonder-wharf", "committee meets", 1, 0).await;
        let full = json_of(
            &held
                .call(
                    "search",
                    with_args(
                        search_args(),
                        json!({"query": "committee meets","kind": "place"}),
                    ),
                )
                .await
                .expect("search ok"),
        );
        assert_eq!(full["count"], 1, "{full}");
        assert!(full["searched"].is_null(), "a hit needs no line: {full}");
    }

    /// A handler with `count` claims a search for `kiln` ranks in the order of their
    /// numbers, each with `details` characters of details.
    async fn kiln_claims(count: usize, details: usize) -> Jojobot {
        ranked("kiln", count, details).await
    }

    /// One call of `search` for `kiln`, read as the body it served.
    async fn searched_over(handler: &Jojobot, limit: u32, offset: u32) -> serde_json::Value {
        let answer = handler
            .call(
                "search",
                with_args(
                    search_args(),
                    json!({"query": "kiln","limit": limit,"offset": offset,"details": true}),
                ),
            )
            .await
            .expect("search ok");
        let answer = handler
            .finish_answer(answer, &handler.call_context(None, "search", false))
            .await;
        let crate::CallToolResponse::Complete(answer) = answer else {
            panic!("a complete search answer")
        };
        json_of(&answer)
    }

    /// The ranks a body's results carry, read from the number each claim says.
    fn ranks_of(body: &serde_json::Value) -> Vec<usize> {
        body["results"]
            .as_array()
            .expect("a list of results")
            .iter()
            .map(|hit| {
                hit["content"]
                    .as_str()
                    .and_then(|content| content.rsplit(' ').next())
                    .and_then(|rank| rank.parse().ok())
                    .unwrap_or_else(|| panic!("a claim that says its rank: {hit}"))
            })
            .collect()
    }

    /// **An answer of ranked hits stops at the ceiling, whole hits only, in rank
    /// order, and says how many it left out and where the rest begins.** A hundred
    /// hits of a thousand characters each is far past the ceiling, so the answer
    /// is the best of them that fit. The count it states is the number it left
    /// out of the hundred, and the offset it names is the first rank it did not
    /// carry.
    #[tokio::test]
    async fn an_answer_of_ranked_hits_stops_at_the_ceiling_and_says_what_it_left_out() {
        let whole = searched_over(&kiln_claims(100, 1_000).await, 100, 0).await;
        let size = whole.to_string().chars().count();
        assert!(
            size <= jojobot_domain::text::ANSWER_CEILING,
            "the answer is {size} characters"
        );
        let ranks = ranks_of(&whole);
        assert!(
            ranks.len() > 10 && ranks.len() < 100,
            "some of the hundred, not all and not a handful: {}",
            ranks.len()
        );
        assert_eq!(
            ranks,
            (0..ranks.len()).collect::<Vec<_>>(),
            "the best hits, in rank order"
        );
        assert_eq!(whole["count"], ranks.len(), "{whole}");
        assert_eq!(whole["not_shown"]["count"], 100 - ranks.len(), "{whole}");
        assert_eq!(whole["not_shown"]["offset"], ranks.len(), "{whole}");
    }

    #[tokio::test]
    async fn a_search_page_uses_the_call_ceiling_and_keeps_its_first_hit_whole() {
        let page = crate::settings::CALL_BUDGET
            .scope(
                crate::settings::TokenSaving::with_budget(crate::answer::compose::Budget {
                    layers: 0,
                    ceiling: 1,
                }),
                searched_over(&kiln_claims(100, 1_000).await, 100, 0),
            )
            .await;
        assert_eq!(ranks_of(&page), [0], "{page}");
        assert_eq!(page["results"][0]["details"], "x".repeat(1_000));
        assert_eq!(page["not_shown"]["offset"], 1, "{page}");
        assert_eq!(page["not_shown"]["count"], 99, "{page}");
        assert!(page["over_budget"].is_number(), "{page}");
    }

    #[tokio::test]
    async fn a_search_page_spends_no_room_on_notes_the_layer_budget_drops() {
        let budget = crate::answer::compose::Budget {
            layers: 0,
            ..crate::answer::compose::Budget::of_setting(false)
        };
        let held = kiln_claims(100, 300).await;
        let mut page = crate::settings::CALL_BUDGET
            .scope(
                crate::settings::TokenSaving::with_budget(budget),
                searched_over(&held, 100, 0),
            )
            .await;
        let shown = page["results"].as_array().unwrap().len();
        assert!(shown > 1 && shown < 100, "{page}");
        assert!(page["matching"].get("note").is_none(), "{page}");
        assert!(crate::answer::served_len(&page) <= budget.ceiling);
        let next = crate::settings::CALL_BUDGET
            .scope(
                crate::settings::TokenSaving::with_budget(budget),
                searched_over(&held, 100, shown as u32),
            )
            .await;
        page["results"]
            .as_array_mut()
            .unwrap()
            .push(next["results"][0].clone());
        page["count"] = (shown + 1).into();
        page["not_shown"]["offset"] = (shown + 1).into();
        page["not_shown"]["count"] = (99 - shown).into();
        assert!(
            crate::answer::served_len(&page) > budget.ceiling,
            "the next whole hit fits after the optional notes were dropped: {page}"
        );
    }

    /// **Continuing until the end returns every hit exactly once.** The same call
    /// with the offset each answer names walks the whole ranking, no hit comes
    /// back twice, none is missed, and the count each part states as left out is
    /// what the parts after it return.
    #[tokio::test]
    async fn continuing_with_the_named_offset_returns_every_hit_exactly_once() {
        let mut seen: Vec<usize> = Vec::new();
        let mut parts = 0;
        let mut offset = 0u32;
        let mut left_out_by_the_last: Option<u64> = None;
        let held = kiln_claims(100, 1_000).await;
        loop {
            let part = searched_over(&held, 100, offset).await;
            parts += 1;
            assert!(parts < 100, "the walk never ends");
            let ranks = ranks_of(&part);
            assert!(!ranks.is_empty(), "a part carries at least one hit: {part}");
            if let Some(promised) = left_out_by_the_last {
                let returned_from_here =
                    ranks.len() as u64 + part["not_shown"]["count"].as_u64().unwrap_or(0);
                assert_eq!(
                    promised, returned_from_here,
                    "what the last part left out is what this one and the rest return"
                );
            }
            seen.extend(ranks);
            match part["not_shown"]["offset"].as_u64() {
                Some(next) => {
                    left_out_by_the_last = part["not_shown"]["count"].as_u64();
                    offset = next as u32;
                }
                None => break,
            }
        }
        assert!(parts > 2, "the hundred hits took several parts: {parts}");
        assert_eq!(
            seen,
            (0..100).collect::<Vec<_>>(),
            "each hit once, in order"
        );
    }

    /// **The pair: an answer that fits says nothing was left out.** Three small
    /// hits come back whole with no `not_shown` at all, and a hit larger than the
    /// whole ceiling is still served whole rather than leaving an empty answer.
    #[tokio::test]
    async fn an_answer_that_fits_leaves_nothing_out_and_one_oversized_hit_is_still_served() {
        let small = searched_over(&kiln_claims(3, 100).await, 20, 0).await;
        assert_eq!(small["count"], 3, "{small}");
        assert!(small.get("not_shown").is_none(), "{small}");

        let oversized = searched_over(&kiln_claims(3, 40_000).await, 20, 0).await;
        assert_eq!(ranks_of(&oversized), vec![0], "the first, whole");
        assert_eq!(oversized["not_shown"]["count"], 2, "{oversized}");
        assert_eq!(oversized["not_shown"]["offset"], 1, "{oversized}");
    }

    /// **`limit` is the size of a page and `offset` is where the next one
    /// starts.** Forty-five hits read twenty at a time come back as three pages
    /// that tile the ranking: the second begins at the twenty-first hit, which
    /// is the meaning `list_sent` gives the same two words, and the last is the
    /// five that remain.
    #[tokio::test]
    async fn a_second_page_of_a_search_starts_where_the_first_ended() {
        let mut seen: Vec<usize> = Vec::new();
        let mut offset = 0u32;
        let mut sizes: Vec<usize> = Vec::new();
        let held = kiln_claims(45, 100).await;
        loop {
            let page = searched_over(&held, 20, offset).await;
            if page["count"] == 0 {
                assert!(page["past_the_end"].is_string(), "{page}");
                break;
            }
            let ranks = ranks_of(&page);
            sizes.push(ranks.len());
            offset += ranks.len() as u32;
            seen.extend(ranks);
            assert!(sizes.len() < 10, "the walk never ends");
        }
        assert_eq!(sizes, vec![20, 20, 5], "pages of twenty, then what remains");
        assert_eq!(seen, (0..45).collect::<Vec<_>>(), "each hit once, in order");
    }

    /// **The query asks for the whole window.** A page that starts at twenty and holds
    /// twenty needs the best forty, and the verb skips the first twenty of them.
    #[test]
    fn the_query_asks_for_everything_up_to_the_end_of_the_page() {
        let query = query_of(json!({"query": "kiln","limit": 20,"offset": 20}));
        assert_eq!(query.limit, 40);
    }

    /// **An offset past the last hit says so instead of describing an empty
    /// search.** The query matched; the caller has read it all.
    #[tokio::test]
    async fn an_offset_past_the_last_hit_says_it_is_past_the_end() {
        let past = searched_over(&kiln_claims(5, 100).await, 20, 50).await;
        assert_eq!(past["count"], 0, "{past}");
        assert!(past["past_the_end"].is_string(), "{past}");
        assert!(past.get("searched").is_none(), "{past}");
    }

    #[tokio::test]
    async fn an_offset_past_a_zero_total_search_keeps_its_explanation() {
        let past = searched_over(&handler(), 20, 50).await;
        assert_eq!(past["count"], 0, "{past}");
        assert!(past["results"].as_array().unwrap().is_empty(), "{past}");
        assert!(past["past_the_end"].is_string(), "{past}");
        assert!(past.get("searched").is_none(), "{past}");
    }
}

#[cfg(test)]
mod surface_tests;

mod descriptions;

#[cfg(test)]
pub(crate) mod testing;
