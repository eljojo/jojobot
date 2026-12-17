//! **A view's question, built once and answered once**, in one place.
//!
//! A view is answered twice: by the `recall` verb and by the page of the view
//! record. The two once ran their own copies of the passes after the selection
//! and disagreed, so a page listed work that could not start; then they built
//! their own selections and disagreed again, so a page listed what the view's
//! type left out. Both call these functions now, and neither keeps a second
//! copy (rule 444, rule 473).
//!
//! [`Question::new`] is the one place a selection becomes a query,
//! [`Question::of_view`] is the one reading of a stored view as a question
//! with no caller beside it, and [`select`] and [`narrow`] (which [`answer`]
//! runs in turn) are the one executor.
//!
//! What stays with each caller is what it does with the answer: the verb fits
//! the objects to its ceiling and renders them as JSON, and the page renders a
//! table. Nothing here reads a caller's arguments or writes a word of an answer.

use std::collections::BTreeMap;

use jojobot_domain::attention;
use jojobot_domain::log::claims::Reads;
use jojobot_domain::memory::entries;
use jojobot_domain::memory::graph;
use jojobot_domain::memory::search::DocScan;
use jojobot_domain::memory::{EntityId, EntityKind, MemoryError};

mod named;
pub(crate) use named::{board_of, read_view};

use super::list_ticks::TickRead;
use super::ready;
pub use jojobot_query_api::{
    Answered, Asks, DueMark, Failed, LeftOut, Narrowed, OwedPass, Question, Readiness, ReadyPass,
    TickCell, Verdict,
};

/// Build the read facade from the two read dependencies, without the MCP
/// handler, its teaching ledger, or the composition root's application state.
pub fn handle(
    reads: Reads,
    sessions: jojobot_domain::log::sessions::Sessions,
    search: std::sync::Arc<dyn jojobot_domain::memory::search::Search>,
) -> jojobot_query_api::QueryHandle {
    handle_on(
        reads,
        sessions,
        search,
        jojobot_domain::clock::Clock::default(),
    )
}

/// [`handle`] on the clock the server runs on, which says when a run went quiet.
pub fn handle_on(
    reads: Reads,
    sessions: jojobot_domain::log::sessions::Sessions,
    search: std::sync::Arc<dyn jojobot_domain::memory::search::Search>,
    clock: jojobot_domain::clock::Clock,
) -> jojobot_query_api::QueryHandle {
    struct Reader {
        clock: jojobot_domain::clock::Clock,
        reads: Reads,
        sessions: jojobot_domain::log::sessions::Sessions,
        search: std::sync::Arc<dyn jojobot_domain::memory::search::Search>,
        carriers: Vec<Box<dyn attention::Carrier>>,
    }
    #[async_trait::async_trait]
    impl jojobot_query_api::Answerer for Reader {
        async fn ask(
            &self,
            asker: &jojobot_domain::actor::Actor,
            mut question: Question,
        ) -> Result<Answered, Failed> {
            let runs = match &question.runs {
                Some(ask) => Some(read_runs(&self.sessions, asker, ask, self.clock.now()).await),
                None => None,
            };
            // **A question about runs and nothing else walks nothing.**
            if runs.is_some() && question.query.select.narrows_nothing() {
                return Ok(Answered {
                    backing: BTreeMap::new(),
                    stale_working_on: Default::default(),
                    selected: graph::Selected::default(),
                    narrowed: Narrowed {
                        owed: None,
                        ready: None,
                    },
                    ticks: Vec::new(),
                    runs,
                    view: None,
                });
            }
            let mut view = match question.view.take() {
                Some(request) => {
                    let prepared = named::prepare(&self.reads, request).await?;
                    question = prepared.0;
                    Some(prepared.1)
                }
                None => None,
            };
            if let Some(meta) = view.as_ref()
                && !matches!(meta.outcome, jojobot_query_api::ViewOutcome::Answered)
            {
                return Ok(Answered {
                    view,
                    runs,
                    selected: Default::default(),
                    backing: Default::default(),
                    stale_working_on: Default::default(),
                    narrowed: Narrowed {
                        owed: None,
                        ready: None,
                    },
                    ticks: Vec::new(),
                });
            }
            let stale = super::working_on::stale_working_on_bots(
                &self.reads,
                &self.sessions,
                self.clock.now(),
            )
            .await;
            question
                .query
                .masked
                .extend(super::working_on::masked_working_on(&stale));
            let instance = if question.asks.overdue.is_some() {
                crate::orientation::instance_zone::instance_fields_of(&self.reads)
                    .await
                    .map_err(|error| {
                        if view.is_some() {
                            Failed::Preparation("the operator's status words", error)
                        } else {
                            Failed::Selection(error)
                        }
                    })?
            } else {
                BTreeMap::new()
            };
            let carriers: Vec<&dyn attention::Carrier> =
                self.carriers.iter().map(AsRef::as_ref).collect();
            let mut read = answer(
                &self.reads,
                &question,
                &Context {
                    carriers: &carriers,
                    instance: &instance,
                },
            )
            .await?;
            if let Some(meta) = view.as_mut()
                && named::is_board(&question)
            {
                match board_of(
                    &self.reads,
                    question.query.select.parent.as_ref(),
                    &read.selected.objects,
                )
                .await
                {
                    Ok(board) => meta.board = Some(board),
                    Err(error) => {
                        meta.outcome = jojobot_query_api::ViewOutcome::Unreadable(
                            "the operator's status words",
                            error,
                        )
                    }
                }
            }
            read.view = view;
            read.stale_working_on = super::working_on::stale_in(&read.selected.objects, &stale);
            read.runs = runs;
            for object in &mut read.selected.objects {
                object
                    .fields
                    .retain(|key, _| !jojobot_domain::memory::review::is_bookkeeping_key(key));
                object.facts.retain(|fact| visible_fact(fact, false, false));
            }
            Ok(read)
        }

        async fn entity_index(
            &self,
            _asker: &jojobot_domain::actor::Actor,
        ) -> Result<Vec<jojobot_domain::memory::Entity>, MemoryError> {
            self.reads.list_entities(None).await
        }

        async fn counted(
            &self,
            _asker: &jojobot_domain::actor::Actor,
            things: &[EntityId],
        ) -> Result<std::collections::HashMap<EntityId, jojobot_query_api::Counts>, MemoryError>
        {
            Ok(self
                .reads
                .counted(things)
                .await?
                .into_iter()
                .map(|(thing, (written, children))| {
                    (thing, jojobot_query_api::Counts { written, children })
                })
                .collect())
        }

        async fn ancestries(
            &self,
            _asker: &jojobot_domain::actor::Actor,
            things: &[EntityId],
        ) -> Result<std::collections::HashMap<EntityId, Vec<EntityId>>, MemoryError> {
            self.reads.ancestries(things).await
        }

        async fn search(
            &self,
            asker: &jojobot_domain::actor::Actor,
            question: jojobot_query_api::SearchQuestion,
        ) -> Result<jojobot_query_api::Searched, MemoryError> {
            let args = super::search::SearchArgs {
                query: Some(question.words),
                ..Default::default()
            };
            let kinds = self.reads.kind_set().await?;
            let query = super::search::prepared_query(
                &kinds,
                &args,
                asker.bot().cloned(),
                Default::default(),
                None,
                None,
            )
            .map_err(|refused| MemoryError::InvalidQuery(refused.message.to_string()))?;
            query.validate()?;
            let hits = self.search.search(&query).await?;
            // What this search could not see, read after the search: the refresh it
            // took is what the coverage describes.
            let unseen = super::search::unseen_by(&query, &*self.search, hits.len());
            Ok(jojobot_query_api::Searched {
                hits,
                index_note: unseen.index,
                matching_note: unseen.matching,
            })
        }
    }
    jojobot_query_api::QueryHandle::from(std::sync::Arc::new(Reader {
        clock,
        reads,
        sessions,
        search,
        carriers: attention::shipped(),
    }) as std::sync::Arc<dyn jojobot_query_api::Answerer>)
}

pub(crate) fn visible_fact(fact: &jojobot_domain::memory::Fact, review: bool, notes: bool) -> bool {
    (review || !jojobot_domain::memory::review::is_review_mark(&fact.fields))
        && (notes || !jojobot_domain::memory::review::is_release_notes_record(&fact.fields))
}

pub(crate) async fn backing_of(
    reads: &Reads,
    objects: &[graph::Object],
    masked: &BTreeMap<EntityId, Vec<String>>,
) -> BTreeMap<EntityId, Result<jojobot_query_api::Backing, MemoryError>> {
    let mut all = BTreeMap::new();
    for object in objects {
        let backing = reads.backing(&object.entity.id).await.map(|mut backing| {
            for key in masked.get(&object.entity.id).into_iter().flatten() {
                backing.remove(key);
            }
            backing
        });
        all.insert(object.entity.id.clone(), backing);
    }
    all
}

/// **What the narrowings are read against**, which the caller supplies so no
/// answer here hardcodes the carriers a build ships.
pub struct Context<'a> {
    /// The carriers that say when a thing falls due.
    pub carriers: &'a [&'a dyn attention::Carrier],
    /// The operator's own status words. Read only for an overdue question.
    pub instance: &'a BTreeMap<String, String>,
}

/// **The selection, walked.** `sessions` are the runs the caller joins to the
/// walk, and `window` is the part of a browse the caller will serve.
pub async fn select(
    reads: &Reads,
    sessions: &[DocScan],
    query: &graph::GraphQuery,
    window: Option<graph::Window<'_>>,
) -> Result<graph::Selected, MemoryError> {
    graph::walk_in_window(reads, sessions, query, window).await
}

/// **The narrowings a selection cannot express**, run in the order the verb
/// has always run them: what is owed, then what is ready.
pub async fn narrow(
    memory: &Reads,
    found: &mut Vec<graph::Object>,
    asks: &Asks,
    context: &Context<'_>,
) -> Result<Narrowed, MemoryError> {
    let owed = asks.overdue.map(|as_of| {
        keep_owed(
            found,
            context.carriers,
            context.instance,
            as_of,
            asks.measure_from.unwrap_or(as_of),
        )
    });
    let mut ready = match &asks.ready {
        Some(asked) => Some(keep_ready(memory, found, asked).await?),
        None => None,
    };
    if asks.unreviewed {
        // The review pass drops and re-sorts objects, so the verdicts, one per
        // object in the readiness pass's order, are re-keyed by object.
        let held: Vec<EntityId> = found.iter().map(|o| o.entity.id.clone()).collect();
        keep_unreviewed(found);
        if let Some(pass) = ready.as_mut() {
            let mut by_object: BTreeMap<EntityId, Verdict> =
                held.into_iter().zip(pass.verdicts.drain(..)).collect();
            pass.verdicts = found
                .iter()
                .filter_map(|o| by_object.remove(&o.entity.id))
                .collect();
        }
    }
    Ok(Narrowed { owed, ready })
}

/// **The part of an already-narrowed answer a window serves**, cut where
/// [`graph::walk_in_window`] cuts it: both spend a [`graph::Room`].
///
/// A window cut during the walk is spent on what the selection found, and a
/// narrowing that runs after it removes objects the window already paid for:
/// a page of finished work crowds out the one ready piece behind it. When the
/// question narrows by readiness the walk is run whole, the narrowing runs, and
/// the window is applied here, so it is spent on the objects that remain.
///
/// `offset` objects stand before the window and are dropped. Of the rest each
/// adds `size_of` to the room, and the object that takes the total past the room
/// is kept, as the walk keeps it. `aligned` are lists with one entry per object,
/// cut the same way. Returns how many stood before the window and how many stand
/// after it.
pub fn cut_to_window<T>(
    found: &mut Vec<graph::Object>,
    aligned: &mut [&mut Vec<T>],
    window: &graph::Window<'_>,
) -> (usize, usize) {
    let sizes: Vec<usize> = found
        .iter()
        .map(|object| (window.size_of)(object))
        .collect();
    let total = sizes.len();
    let (skipped, passed) = graph::window_bounds(&sizes, window.offset, window.budget);
    found.truncate(passed);
    found.drain(..skipped);
    for list in aligned {
        list.truncate(passed);
        list.drain(..skipped);
    }
    (skipped, total - passed)
}

/// **Answer a question** as the page of a view does: the whole selection, no
/// window, no runs joined.
pub async fn answer(
    reads: &Reads,
    question: &Question,
    context: &Context<'_>,
) -> Result<Answered, Failed> {
    let mut selected = match question.asks.overdue {
        // The owed pass reads the kind and the fields of a thing and nothing else, so
        // what it will drop is not read whole first.
        Some(as_of) => {
            let drops = |kind: EntityKind, fields: &BTreeMap<String, String>| {
                !attention::owed_as(kind.as_token(), context.carriers, fields, context.instance)
                    .owed_on(as_of)
            };
            graph::walk_for_a_pass(reads, &question.query, &drops).await
        }
        None => select(reads, &[], &question.query, None).await,
    }
    .map_err(Failed::Selection)?;
    let narrowed = narrow(reads, &mut selected.objects, &question.asks, context)
        .await
        .map_err(Failed::Readiness)?;
    let mut ticks = Vec::with_capacity(selected.objects.len());
    for object in &selected.objects {
        let read = match object.entity.id.kind() == Some(EntityKind::LIST) {
            true => match reads.recall(&object.entity.id).await {
                Ok(held) => {
                    TickCell::Read(TickRead::of(&held, entries::Setting::of(&object.fields)))
                }
                Err(e) => {
                    tracing::warn!(error = %e, list = %object.entity.id, "the ticks of a list could not be read");
                    TickCell::Unreadable
                }
            },
            false => TickCell::NotAList,
        };
        ticks.push(read);
    }
    let backing = if question.asks.backing {
        backing_of(reads, &selected.objects, &question.query.masked).await
    } else {
        BTreeMap::new()
    };
    Ok(Answered {
        view: None,
        backing,
        stale_working_on: Default::default(),
        selected,
        narrowed,
        ticks,
        runs: None,
    })
}

/// **The runs a question asks for, as the asker may read them** (rule 444): the
/// one read of the session port that `recall` of kind session, `list_runs` and
/// the page of a bot all make, so none keeps a scoping of its own.
///
/// **A read: it begins nothing, closes nothing and sweeps nothing.** The
/// summaries are one line a run, and a run is read whole only when its
/// chronology is asked for, so a bot with a long history costs a line a run and
/// the chronologies of the newest few. They come in the one order of runs,
/// newest first, as the port returns them.
pub async fn read_runs(
    sessions: &jojobot_domain::log::sessions::Sessions,
    asker: &jojobot_domain::actor::Actor,
    ask: &jojobot_query_api::RunsAsk,
    now: jiff::Timestamp,
) -> Result<jojobot_query_api::Runs, jojobot_query_api::RunsFailed> {
    use jojobot_query_api::RunsFailed::Unreadable;
    sessions
        .read(|view| runs_in(view, asker, ask, now))
        .unwrap_or_else(|| {
            Err(Unreadable(
                jojobot_domain::session::SessionError::Unreadable {
                    what: "the sessions State is not available".into(),
                },
            ))
        })
}

fn runs_in(
    view: jojobot_domain::log::projection::FamilyView<'_>,
    asker: &jojobot_domain::actor::Actor,
    ask: &jojobot_query_api::RunsAsk,
    now: jiff::Timestamp,
) -> Result<jojobot_query_api::Runs, jojobot_query_api::RunsFailed> {
    use jojobot_domain::log::sessions as reads;
    use jojobot_query_api::RunsFailed::{NotYours, Unreadable};
    let mut read = jojobot_query_api::Runs::default();
    if ask.counts {
        for (bot, count) in reads::run_counts(view.sessions) {
            let handle = view
                .claims
                .handle(&bot)
                .unwrap_or_else(|| EntityId(bot.0.clone()));
            read.counts.insert(handle, count);
        }
    }
    let Some(bot) = ask.bot.as_ref() else {
        return Ok(read);
    };
    if !jojobot_query_api::may_read_runs(asker, bot) {
        return Err(NotYours);
    }
    let Some(owner) = view.claims.resolve(bot.as_str()) else {
        return Ok(read);
    };
    read.summaries = reads::summaries_of(view.sessions, owner).map_err(Unreadable)?;
    // Stored as badges, served as the handles the things wear today.
    for summary in &mut read.summaries {
        // A run that went quiet is served as abandoned, as every other reader reads it.
        summary.state = summary.read_state(now, None);
        summary.focus = jojobot_domain::session::mention::rendered_in(view.claims, &summary.focus);
    }
    read.unreadable = reads::unreadable_of(view.sessions, owner)
        .into_iter()
        .cloned()
        .collect();
    let held = |run: &jojobot_domain::log::RunId| read.summaries.iter().any(|s| &s.run == run);
    if ask.served {
        // The State keeps every run's days; the answer holds only the runs it returns.
        read.served = reads::served_days(view.sessions)
            .into_iter()
            .filter(|day| held(&day.run))
            .collect();
    }
    if ask.calls {
        for summary in &read.summaries {
            read.calls
                .extend(reads::run_calls(view.sessions, &summary.run).map_err(Unreadable)?);
        }
    }
    for summary in read
        .summaries
        .iter()
        .filter(|run| run.entry_count > 0)
        .take(ask.chronologies)
    {
        let mut run = reads::session(view.sessions, &summary.run).map_err(Unreadable)?;
        // Stored as badges, served as the handles the things wear today.
        jojobot_domain::session::mention::rendered_run(view.claims, &mut run);
        read.chronologies.push(run);
    }
    Ok(read)
}

/// **What an object owes, asked of its kind too**: a finished work item or
/// project owes nothing — see [`attention::owed_as`].
pub(crate) fn owed_by(
    carriers: &[&dyn attention::Carrier],
    object: &graph::Object,
    instance: &BTreeMap<String, String>,
) -> attention::Due {
    attention::owed_as(
        object.entity.kind.as_token(),
        carriers,
        &object.fields,
        instance,
    )
}

/// **Why an object that owes `owes` owes nothing on the day asked about.**
/// Asked of the objects the pass dropped only; the finished decision is
/// [`attention::owes_as`]'s, the same one the pass itself went through.
fn left_out_because(owes: attention::Owes) -> LeftOut {
    match owes {
        attention::Owes::Finished => LeftOut::Finished,
        attention::Owes::Due(attention::Due::On(_)) => LeftOut::NotDueYet,
        attention::Owes::Due(attention::Due::NotYetOpened) => LeftOut::NotYetOpened,
        attention::Owes::Due(attention::Due::Never) => LeftOut::NoSchedule,
        // `owed_on` keeps an unreadable thing, so the pass never drops one.
        attention::Owes::Due(attention::Due::Unreadable) => {
            unreachable!("an unreadable schedule is owed, so it is never left out")
        }
    }
}

/// **Keep what is owed on `as_of`, oldest due first.**
///
/// The pass compares a moment to a day and computes none of them: which moment
/// a thing falls due at is its carrier's answer, so a thing whose keys no carrier
/// speaks for owes nothing, which keeps a person who holds none of them out of
/// an answer about what is late. `instance` is the operator's own status words, so a word mapped to
/// `done` finishes a work item or project here as it does in the verbs.
/// **Keep what defrag has not reviewed, oldest change first.** The question is
/// the domain's one (`review::is_unreviewed`) asked of the two moments each
/// object's ages already hold; a thing the store holds no moments for (a run) is
/// not defrag's to review and is left out. A thing whose newest write is not
/// known sorts last.
pub fn keep_unreviewed(found: &mut Vec<graph::Object>) {
    found.retain(|object| {
        object
            .ages
            .as_ref()
            .is_some_and(jojobot_domain::memory::review::is_unreviewed)
    });
    found.sort_by_key(|object| {
        jojobot_domain::memory::review::oldest_change_first(object.ages.as_ref())
    });
}

pub fn keep_owed(
    found: &mut Vec<graph::Object>,
    carriers: &[&dyn attention::Carrier],
    instance: &BTreeMap<String, String>,
    as_of: jiff::civil::Date,
    measured_from: jiff::civil::Date,
) -> OwedPass {
    let before = found.len();
    // **Each object is asked what it owes once.** The marks, the reason an object
    // is left out, the order and the days all read this one answer, so none of
    // them can disagree with another.
    let asked: Vec<(graph::Object, attention::Owes)> = std::mem::take(found)
        .into_iter()
        .map(|object| {
            let owes = attention::owes_as(
                object.entity.kind.as_token(),
                carriers,
                &object.fields,
                instance,
            );
            (object, owes)
        })
        .collect();
    let due_of = |owes: attention::Owes| match owes {
        attention::Owes::Finished => attention::Due::Never,
        attention::Owes::Due(due) => due,
    };
    // **Marked before anything is dropped**, so a loop that is not yet due still
    // says when it will be.
    let marks = asked
        .iter()
        .map(|(object, owes)| {
            let due = due_of(*owes);
            let days_overdue = due.days_overdue(measured_from);
            (object.entity.id.clone(), DueMark { due, days_overdue })
        })
        .collect();
    let mut excluded_because: BTreeMap<LeftOut, BTreeMap<String, usize>> = BTreeMap::new();
    let mut kept: Vec<(graph::Object, attention::Due)> = Vec::with_capacity(asked.len());
    for (object, owes) in asked {
        let due = due_of(owes);
        if due.owed_on(as_of) {
            kept.push((object, due));
        } else {
            *excluded_because
                .entry(left_out_because(owes))
                .or_default()
                .entry(object.entity.kind.as_token().to_string())
                .or_default() += 1;
        }
    }
    let excluded = before - kept.len();
    // A stable sort, so objects that fall due on one day keep the selection's order.
    kept.sort_by_key(|(_, due)| due.staleness());
    let by_days = kept
        .iter()
        .map(|(object, due)| (object.entity.id.clone(), due.days_overdue(measured_from)))
        .collect();
    let unreadable_because = kept
        .iter()
        .filter_map(|(object, due)| {
            matches!(due, attention::Due::Unreadable)
                .then(|| attention::unreadable_because(carriers, &object.fields))
                .flatten()
                .map(|why| (object.entity.id.clone(), why))
        })
        .collect();
    found.extend(kept.into_iter().map(|(object, _)| object));
    OwedPass {
        excluded,
        excluded_because,
        by_days,
        unreadable_because,
        marks,
    }
}

/// **Keep the work the ask keeps**: what can be started, or the whole plan, see
/// [`readiness::Ask`]. Asked of the work the selection found, against the things
/// its `depends_on` names. Work the ask does not keep is left out and counted,
/// **except the one thing a call named**, which always comes back so a caller
/// can read why. There is one readiness question for both asks.
pub async fn keep_ready(
    memory: &Reads,
    found: &mut Vec<graph::Object>,
    asked: &Readiness,
) -> Result<ReadyPass, MemoryError> {
    let verdicts = {
        let asked: Vec<ready::Asked<'_>> = found
            .iter()
            .map(|object| ready::Asked {
                kind: object.entity.kind.as_token(),
                fields: &object.fields,
                archived: object.entity.archived.is_some(),
            })
            .collect();
        ready::verdicts_of(memory, &asked).await?
    };
    let mut kept = Vec::with_capacity(found.len());
    let mut kept_verdicts = Vec::with_capacity(found.len());
    let mut left_out = 0usize;
    for (object, verdict) in found.drain(..).zip(verdicts) {
        if asked.ask.keeps(verdict.ready, &verdict.blockers)
            || asked.named.as_ref() == Some(&object.entity.id)
        {
            kept.push(object);
            kept_verdicts.push(verdict);
        } else {
            left_out += 1;
        }
    }
    *found = kept;
    Ok(ReadyPass {
        verdicts: kept_verdicts,
        left_out,
    })
}

/// **What a view that narrows nothing is told**, as the verb answers it and the
/// page shows it: the view, every key that would narrow it, and what else
/// narrows the call. One function, so the page cannot word it differently
/// (rule 498). A key written `$name` narrows only when its input is sent.
pub fn narrows_nothing_words(view: &str) -> String {
    let refused = MemoryError::ViewNarrowsNothing {
        view: view.to_string(),
    };
    format!(
        "Nothing was read: {refused}. A view narrows by one of these keys: {}. A key \
         written `$name` narrows only when its input is sent. Or ask with a subject, \
         kind, parent, answers_type or fields of your own beside the view, which win \
         over it.",
        graph::Narrowing::view_keys().join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overdue_as_of(as_of: Option<&str>) -> Result<Question, MemoryError> {
        Question::of_view(
            &EntityId("view:my-week".into()),
            &graph::Asked {
                overdue: true,
                as_of: as_of.map(str::to_string),
                ..graph::Asked::default()
            },
            Some(EntityKind::RHYTHM),
            None,
            None,
            "2026-03-01".parse().expect("a day"),
        )
    }

    /// **A view's day that is no day is refused, as the verb refuses it.** The page
    /// runs this function, and it used to run the overdue list as of today and
    /// say nothing. Paired: a day that reads is the day asked, a blank day is the
    /// run's own (as the verb reads a blank), and a view with no day takes the run's.
    #[test]
    fn an_unreadable_day_is_refused_and_a_readable_or_blank_one_is_asked() {
        let refused = overdue_as_of(Some("2026-13-45"))
            .err()
            .expect("no day, no list");
        assert!(
            refused.to_string().contains("YYYY-MM-DD"),
            "the reason is the verb's: {refused}"
        );
        let march = overdue_as_of(Some("2026-03-10")).expect("a day that reads");
        assert_eq!(march.asks.overdue, "2026-03-10".parse().ok());
        for run_day in [overdue_as_of(None), overdue_as_of(Some("  "))] {
            let asked = run_day.expect("no day named is the run's day");
            assert_eq!(asked.asks.overdue, "2026-03-01".parse().ok());
        }
    }

    use crate::memory::testing::add_args;
    use rmcp::handler::server::wrapper::Parameters;

    /// **A State that cannot bind a view is a failure of the things it names, and one
    /// read gives both the choices and the values bound.** Each read of the question
    /// fails in turn, so a second read that gives the choices is a second failure.
    #[tokio::test]
    async fn one_read_binds_a_view_and_its_failure_names_what_could_not_be_read() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let handler = crate::harness::handler_shipped();
        handler
            .add_entity(Parameters(add_args("project", "project:alpha", "Alpha")))
            .await
            .expect("add ok");
        let mut unbound = Vec::new();
        for failing in 0.. {
            let seen = Arc::new(AtomicUsize::new(0));
            let gate = seen.clone();
            let reads = Reads::new(
                handler
                    .reads
                    .claims_lender()
                    .expect("the fake lends a State"),
                Arc::new(
                    move || match gate.fetch_add(1, Ordering::SeqCst) == failing {
                        true => Err(MemoryError::Store("that one read failed".into())),
                        false => Ok(()),
                    },
                ),
            );
            let answered = handle(reads, handler.session_log.clone(), handler.search.clone())
                .ask(
                    &jojobot_domain::actor::Actor::Operator,
                    Question::named_view(
                        EntityId("view:ready".into()),
                        [("project".into(), "project:alpha".into())].into(),
                        jojobot_domain::clock::Clock::default(),
                    ),
                )
                .await;
            if let Err(Failed::Preparation("the things it names", error)) = &answered {
                unbound.push((failing, error.to_string()));
            }
            if seen.load(Ordering::SeqCst) <= failing {
                let view = answered
                    .ok()
                    .and_then(|read| read.view)
                    .expect("the view is read");
                assert!(
                    view.choices
                        .iter()
                        .any(|e| e.id.as_str() == "project:alpha")
                );
                break;
            }
        }
        assert!(
            matches!(unbound.as_slice(), [(_, why)] if why.contains("that one read failed")),
            "one read binds the view: {unbound:?}"
        );
    }

    /// **A list whose records cannot be read is told apart from a list nobody
    /// ticked**: the page of a view reads the same answer. The list's merge chain
    /// is damaged in the State after the first read.
    #[tokio::test]
    async fn a_list_whose_records_cannot_be_read_is_not_a_list_with_no_ticks() {
        let (healthy, served) = crate::harness::handler_staged();
        healthy
            .add_entity(Parameters(add_args("list", "list:errands", "Errands")))
            .await
            .expect("add ok");
        let question = Question::new(
            graph::Selection {
                kind: Some(EntityKind::LIST),
                ..Default::default()
            },
            graph::Include::default(),
            None,
            None,
        );
        let context = Context {
            carriers: &[],
            instance: &BTreeMap::new(),
        };

        let read = answer(&healthy.reads, &question, &context)
            .await
            .unwrap_or_else(|_| panic!("the healthy store answers"));
        assert!(
            matches!(read.ticks.as_slice(), [TickCell::Read(_)]),
            "the list is read when its records can be"
        );

        served.damage_the_merge_chain_of("list:errands");
        let unread = answer(&healthy.reads, &question, &context)
            .await
            .unwrap_or_else(|_| panic!("the selection still answers"));
        assert_eq!(unread.selected.objects.len(), 1);
        assert!(
            matches!(unread.ticks.as_slice(), [TickCell::Unreadable]),
            "a list whose records failed to read is unreadable, not unticked"
        );
    }

    /// **A page of a view whose declared types the State does not serve is told as a
    /// failed read** (rule 130), not as a refusal of the view: the same page asked again
    /// meets the same answer, so it says what could not be read. The gate declines the
    /// last read the preparation makes, the declared types, which a view that names a
    /// type asks for.
    #[tokio::test]
    async fn a_page_whose_declared_types_the_state_does_not_serve_is_unreadable() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let healthy = crate::harness::handler();
        healthy
            .add_entity(Parameters(crate::AddEntityArgs {
                sets: Some(BTreeMap::from([(
                    "answers_type".to_string(),
                    "pet".to_string(),
                )])),
                ..add_args("view", "alpha", "Alpha")
            }))
            .await
            .expect("add ok");
        let (calls, fail_at) = (
            std::sync::Arc::new(AtomicUsize::new(0)),
            std::sync::Arc::new(AtomicUsize::new(usize::MAX)),
        );
        let reads = jojobot_domain::log::claims::Reads::new(
            healthy
                .reads
                .claims_lender()
                .expect("the fake lends a State"),
            {
                let (calls, fail_at) = (calls.clone(), fail_at.clone());
                std::sync::Arc::new(move || {
                    match calls.fetch_add(1, Ordering::SeqCst) == fail_at.load(Ordering::SeqCst) {
                        true => Err(MemoryError::Store("the view cannot be read".into())),
                        false => Ok(()),
                    }
                })
            },
        );
        let request = || jojobot_query_api::ViewRequest {
            view: EntityId("view:alpha".into()),
            inputs: Default::default(),
            clock: Default::default(),
        };

        // A first run counts the reads the preparation makes.
        named::prepare(&reads, request())
            .await
            .unwrap_or_else(|_| panic!("the preparation answers"));
        fail_at.store(calls.swap(0, Ordering::SeqCst) - 1, Ordering::SeqCst);

        let (_, page) = named::prepare(&reads, request())
            .await
            .unwrap_or_else(|_| panic!("the preparation answers"));
        assert!(
            matches!(
                page.outcome,
                jojobot_query_api::ViewOutcome::Unreadable(_, MemoryError::Store(_))
            ),
            "a read that failed was told as unreadable, not as a refusal of the view"
        );
    }
}
