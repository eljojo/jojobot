//! Resolve recall arguments into the shared prepared question.

use super::refusal::{invalid, query_error};
use super::*;
use graph::Trace;

pub(super) struct Prepared {
    pub(super) args: RecallArgs,
    pub(super) question: view_run::Question,
    pub(super) a_whole_read: bool,
    pub(super) type_displaced: Vec<(String, Option<jojobot_domain::memory::types::Displaced>)>,
    pub(super) today: jiff::civil::Date,
    pub(super) keys: Vec<String>,
    pub(super) history_most: usize,
    pub(super) keys_from_view: bool,
    pub(super) built_on_address: Option<FactAddress>,
    pub(super) stale_working_on: std::collections::BTreeSet<EntityId>,
    pub(super) where_is_the_views: bool,
}

impl Jojobot {
    /// **The question an app's recall asks**, prepared by the function the verb runs
    /// with no asker, so the app reads what nobody owns and no second builder
    /// exists. Answers the question and the keys the call narrowed to.
    pub(crate) async fn app_recall_question(
        &self,
        args: RecallArgs,
    ) -> Result<Result<(view_run::Question, Option<Vec<String>>), Answer>, McpError> {
        Halt::split(
            self.prepare_recall_question(args, None)
                .await
                .map(|prepared| (prepared.question, prepared.args.keys)),
        )
    }

    pub(super) async fn prepare_recall_question(
        &self,
        args: RecallArgs,
        asked_by: Option<EntityId>,
    ) -> Result<Prepared, Halt> {
        // **Whether this read takes a whole kind**, judged on the call as it was sent,
        // before a view fills anything in.
        let a_whole_read = crate::teaching::is_a_whole_read(&args);
        // **A view fills the call in before anything reads it.** What the view
        // says is what this call asks; what the caller sent beside it wins, so
        // a view is a starting point rather than a cage. **Done before
        // anything below resolves a name to a declaration or a shape to a
        // link**, because those read `args` as the caller left it — a view
        // filling in `answers_type` or `follow` after that point would fill
        // in fields nothing downstream ever looks at again.
        //
        // **The view's own key filters ride separately from `args`**, because
        // `RecallArgs.fields` is the caller-facing shape (`KeyFilterArgs`) and
        // a view's are already the domain shape — carrying them through as
        // `RecallArgs` would mean converting them twice for no reason. Used
        // only when the caller named no `fields` of its own; a caller that did
        // meant that filter, exactly as every other view-filled argument works.
        // **Whether the caller named `keys` itself**, taken before a view fills
        // the call in: the note an object leaves when it is narrowed tells a
        // different way back for keys a view supplied.
        let caller_named_keys = args.keys.is_some();
        let caller_named_scope = args.scope.is_some();
        // **Whether the question's `where` is the view's own**: the caller named
        // none, and the view fills one in. A refusal of that question names the
        // view, because the caller never wrote the line it is about.
        let where_is_the_views = args.expression.is_none();
        let (args, view) = match args.view.clone() {
            None if args.inputs.is_some() => {
                return Err(invalid(
                    "inputs fill the inputs of a view, so send `view` beside them: recall \
                     a view's handle (`subject: \"view:ready\"`) to read what it takes",
                ));
            }
            None => (args, ViewDefaults::default()),
            Some(named) => {
                let day = self.dated(None, args.sid.as_deref()).await?;
                self.asked_by_name(&named, args, day)
                    .await
                    .map_err(|stop| match stop {
                        ViewStop::Said(answer) => Halt::Refused(answer),
                        ViewStop::Outage(error) => query_error(error),
                    })?
            }
        };
        // **The name is resolved to its declaration here, once**, exactly as
        // `search` resolves it: everything below takes the keys rather than
        // the name, and a name nobody declared is answered where the roster to
        // offer instead is in reach.
        let mut type_displaced = Vec::new();
        let mut resolve = async |name: Option<&str>, did| -> Result<Option<DeclaredType>, Halt> {
            let Some(name) = name else { return Ok(None) };
            let (declared, displaced) = self.declared(name, did).await??;
            type_displaced.push((name.to_owned(), displaced));
            Ok(Some(declared))
        };
        let answers_type = resolve(args.answers_type.as_deref(), "recalled").await?;
        // Resolved here for the same reason `answers_type` is, and separately
        // from it: the two narrow different halves of one call, and a name that
        // names no type has to be answered where the roster to offer instead is
        // in reach.
        let walk = args.follow.as_ref();
        let fits_type = resolve(walk.and_then(|f| f.fits_type.as_deref()), "walked to").await?;
        // **Two link vocabularies, and a call names one of them.** An edge
        // shape and a relation describe different things — a link nobody typed,
        // and a link a declaration made — so a call carrying both is refused
        // rather than one of them being picked.
        if walk.is_some_and(|f| f.shape.is_some() && f.relation.is_some()) {
            return Err(invalid(
                "follow a shape or a relation, not both: a shape is one of the five names for \
                 a link nobody typed, and a relation is a key some type declared to hold a \
                 reference",
            ));
        }
        // **The one clock read, taken here whether or not a question named a
        // day.** What is held is asked as of a day like everything else, so a
        // call that named one for `overdue` asks about the same day here, and
        // the answer says which day it used either way.
        let today = self.dated(None, args.sid.as_deref()).await?;
        // **An expression is read here, once, against the asker's day**, so a
        // relative date means that day and a mistake is refused before any read.
        let keeping_expression = match walk.and_then(|f| f.keeping.as_ref()) {
            Some(Keeping::Expression(text)) => {
                Some(filter::expression::parse(text, today).map_err(query_error)?)
            }
            _ => None,
        };
        let where_expression = match &args.expression {
            Some(text) => Some(
                self.parse_naming_members(text, today)
                    .map_err(query_error)?,
            ),
            None => None,
        };
        let where_scope = parse_scope(args.scope.as_deref())?;
        // **A `scope` the caller sent says how a `where` is asked**, so beside no
        // `where` (the view's own counts) it would be ignored without a word. A
        // walk's `keeping` expression has a refusal of its own just below.
        if caller_named_scope && where_expression.is_none() && keeping_expression.is_none() {
            return Err(invalid(
                "scope says how a where is asked, and this call has no where: send one, \
                 or leave scope off. fields carry a scope of their own",
            ));
        }
        // **A walk's expression is asked of what each reached thing holds now.**
        // The call's `scope` would be silently dropped beside it, so it is
        // refused, naming the form that does take a record scope.
        if keeping_expression.is_some() && where_scope == graph::Scope::Record {
            return Err(invalid(
                "a keeping expression is asked of what each reached thing holds now, and \
                 scope: record does not apply to it. To keep what a walk reaches by one \
                 record, send keeping as a list of key filters, each with scope: record",
            ));
        }
        let order = args
            .order
            .as_ref()
            .map(|order| filter::Order::asked(&order.key, order.direction.as_deref()))
            .transpose()
            .map_err(query_error)?
            .or(view.order);
        let follow = if let Some(f) = walk {
            Some(graph::Follow {
                along: match (&f.relation, &f.shape) {
                    (Some(relation), _) => graph::Along::Relation(relation.trim().to_string()),
                    (None, Some(shape)) => graph::Along::Edge(parse_shape_filter(shape)?),
                    (None, None) => graph::Along::AnyEdge,
                },
                // Kept as an Option all the way down, because a relation
                // already says which way it goes and the domain refuses the
                // pair — which it can only do if "unset" and "out" are
                // still telling apart by the time it looks.
                direction: f
                    .direction
                    .as_deref()
                    .map(|d| parse_direction(Some(d)))
                    .transpose()?,
                depth: f.depth.map_or(1, |d| d as usize),
                keeping: match (&f.keeping, keeping_expression) {
                    (Some(Keeping::Filters(named)), _) => key_filters(named)?,
                    (_, Some(tree)) => {
                        vec![graph::FieldFilter::expression(tree, graph::Scope::Thing)]
                    }
                    _ => Vec::new(),
                },
                fits_type,
            })
        } else {
            None
        };
        // **The one clock read, and only when the question needs it.** The
        // domain reads no clock at all: it is handed the date and stays a
        // function of its arguments, so *what is overdue as of next Friday* is
        // the same code path as *what is overdue now*.
        let as_of = match &args.overdue {
            None => None,
            Some(overdue) => Some(
                self.dated(overdue.as_of.as_deref(), args.sid.as_deref())
                    .await?,
            ),
        };
        // Every key some declaration made a reference — what makes a value a
        // link. Read once, here, so the ranking stays a function of what it is
        // handed.
        let keys = graph::reference_keys(&self.reads.declared_types());
        let history_most = args
            .history_most
            .map_or(graph::WRITES_SHOWN, |most| most as usize);
        // **Two words and nothing between them**, so a typo is refused rather
        // than read as "every record".
        let wanted_status = match args.status.as_deref().map(str::trim) {
            None | Some("") => None,
            Some("active") => Some(jojobot_domain::memory::FactStatus::Active),
            Some("archived") => Some(jojobot_domain::memory::FactStatus::Archived),
            Some(other) => {
                return Err(invalid(format!(
                    "status is active or archived, and '{other}' is neither — leave it out \
                     to read every record"
                )));
            }
        };
        if args.limit == Some(0) {
            return Err(invalid(
                "limit must be at least 1: it is the size of a page, and a page of nothing \
                 reads nothing — leave it out to read whatever fits",
            ));
        }
        // **A charter IS the page**, so asking for one asks the walk for prose
        // whether or not the caller wanted it under that name. What the caller
        // asked for is what is SHIPPED: the charter replaces the page rather
        // than arriving beside it, because a reader who did not ask for the
        // page would otherwise be sent the same text twice.
        let prose = args.prose == Some(true) || args.charter == Some(true);
        // **Which keys of each object's fields come back**, when the call or
        // the view it named said. Kept as sent: matching is by key name.
        let keys_from_view = !caller_named_keys && args.keys.is_some();
        // **Naming the keys of each record asks for the records.**
        let record_keys = args.record_keys.as_deref();
        let include = graph::Include {
            facts: args.facts.unwrap_or(false) || record_keys.is_some(),
            prose,
            stood_for: args.stood_for.unwrap_or(false),
            counted: args.counted.unwrap_or(false),
            status: wanted_status,
        };
        // **The same one clock read as `overdue`, and only when asked.** The
        // domain is handed the day and reads none itself.
        let near = match &args.near {
            None => None,
            Some(asked) => Some(graph::Nearness {
                day: self
                    .dated(asked.day.as_deref(), args.sid.as_deref())
                    .await?,
                within_days: asked.within_days.unwrap_or(NEAR_WINDOW),
                clock: parse_clock(asked.clock.as_deref())?,
            }),
        };
        // **One axis, two things it can trace.** Naming both asks two questions
        // of one answer, so it is refused rather than answered with whichever
        // the code happened to check first.
        let trace = match (args.history.as_deref(), args.history_record.as_deref()) {
            (Some(_), Some(_)) => {
                return Err(invalid(
                    "history names a KEY and history_record names a RECORD, and they are the \
                     same axis: a call can trace one or the other. Name whichever you meant \
                     and drop the other",
                ));
            }
            // Trimmed like every other key a caller names, so `donuts_eaten `
            // asks the question `donuts_eaten` answers.
            (Some(key), None) => Some(Trace::Key(key.trim().to_string())),
            // **A thing's own handle has no `#`**, and names the thing rather
            // than one of its records.
            (None, Some(handle)) if !handle.contains('#') => {
                Some(Trace::Entity(EntityId::person(handle.trim())))
            }
            (None, Some(address)) => Some(Trace::Record(
                FactAddress::parse(address).map_err(query_error)?,
            )),
            (None, None) => None,
        };
        // **Parsed here, once, so the fill below and the walk further down
        // share the same parse** — never a second `FactAddress::parse` of
        // the same string.
        let built_on_address = args
            .built_on
            .as_deref()
            .map(FactAddress::parse)
            .transpose()
            .map_err(query_error)?;
        // **A thing named for its history is the subject**, as an address is: a
        // `subject` beside it has to be the same thing.
        let mut subject = args.subject.as_deref().map(EntityId::person);
        if let Some(Trace::Entity(named)) = &trace {
            if let Some(asked) = &subject
                && asked != named
            {
                return Err(invalid(format!(
                    "history_record names {named}, a thing, and asks for {asked}. Drop the \
                     subject — the handle names its own — or name the thing you meant"
                )));
            }
            subject = Some(named.clone());
        }
        let kinds = self.reads.kind_set();
        let mut question = view_run::Question::new(
            graph::Selection {
                subject,
                kind: args
                    .kind
                    .as_deref()
                    .map(|kind| parse_kind(&kinds, kind))
                    .transpose()?,
                parent: args.parent.as_deref().map(EntityId::person),
                answers_type,
                fields: {
                    // **The caller's own `fields` win whole, never merged item
                    // by item.** A caller that named a filter meant that
                    // filter; the view's own is a starting point, not
                    // something to add to. This is the one place that decides.
                    let mut asked = match &args.fields {
                        Some(named) => key_filters(named)?,
                        None => view.filters,
                    };
                    asked.extend(
                        where_expression
                            .map(|tree| graph::FieldFilter::expression(tree, where_scope)),
                    );
                    asked
                },
                order,
                near,
                asked_by,
                owed: view.overdue,
                ready: view.ready.is_some(),
                unreviewed: args.unreviewed == Some(true),
                roots: args.roots == Some(true),
                ..Default::default()
            },
            include,
            follow,
            trace.map(|of| graph::History {
                of,
                most: history_most,
            }),
        );
        let query = &mut question.query;
        // **A bot's `working_on` is read through the one gate before the walk**, and
        // left out of what the walk reads for a bot whose session is gone, so a
        // filter, an order and the objects all see the same bot.
        let stale_working_on = self.stale_working_on_bots().await;
        query.masked = super::working_on::masked_working_on(&stale_working_on);
        fill_subject(query, built_on_address.as_ref())?;
        let select = &query.select;

        // **A view that narrows nothing is refused by name.** The call chose
        // nothing beside it either, so the whole store is what it asks for. The
        // generic refusal below lists `view` among the ways to choose, which sends
        // a caller who named a view round in a circle; this one names the view and
        // the keys that would narrow it. Checked after the address fill above, so
        // a view traced by a record's address is not refused.
        if let Some(named) = &args.view
            && select.narrows_nothing()
        {
            return Err(query_error(MemoryError::ViewNarrowsNothing {
                view: view_handle(named).to_string(),
            }));
        }

        question.asks = view_run::Asks {
            backing: args.backing.unwrap_or(false),
            overdue: as_of,
            measure_from: (view.overdue && as_of.is_some()).then_some(today),
            ready: view.ready.map(|ask| view_run::Readiness {
                ask,
                named: select.subject.clone(),
            }),
            unreviewed: select.unreviewed,
        };
        Ok(Prepared {
            args,
            question,
            a_whole_read,
            type_displaced,
            today,
            keys,
            history_most,
            keys_from_view,
            built_on_address,
            stale_working_on,
            where_is_the_views,
        })
    }
}

// 🚨 **An address is a selection.** A record's address contains its
// subject, and a call that named only a record — to trace, or to walk
// lineage from — was refused for naming nothing to recall, which is
// what the first callers of these arguments met on their first use
// (rule 236). The subject is filled in from the address when the
// call chose nothing else, and the condition is the refusal's own,
// so the two cannot come to disagree. `history_record` and
// `built_on` share this one path rather than each carrying a copy
// of it.
fn fill_subject(query: &mut graph::GraphQuery, built_on: Option<&FactAddress>) -> Result<(), Halt> {
    // **Whether `subject` is the caller's own word, or a fill this loop
    // is about to do itself.** The two read the same on `query.select`
    // once filled, and the refusal below has to tell them apart: a
    // caller-supplied subject disagreeing with an address is a caller
    // mistake worth naming as "asked for"; a subject THIS LOOP filled
    // from an earlier address disagreeing with a later one is a
    // different mistake — two addresses on two different things — and
    // saying the caller "asked for" the first address's entity would be
    // inventing a subject nobody sent.
    let record = match query.history.as_ref().map(|h| &h.of) {
        Some(Trace::Record(address)) => Some(address),
        _ => None,
    };
    let select = &mut query.select;
    let mut filled_by: Option<(&str, &FactAddress)> = None;
    for (arg_name, address) in [("history_record", record), ("built_on", built_on)] {
        let Some(address) = address else { continue };
        let Some(named) = &select.subject else {
            if select.narrows_nothing() {
                select.subject = Some(address.home.clone());
                filled_by = Some((arg_name, address));
            }
            continue;
        };
        // **The two DISAGREEING is the case worth a refusal.** A
        // caller whose arguments point at two different things has made
        // a mistake, and answering one of them quietly picks for them.
        if named == &address.home {
            continue;
        }
        if let Some((earlier_arg, earlier_address)) = filled_by {
            // **The disagreement is between two ADDRESSES, not between
            // an address and anything the caller sent.** Only an earlier
            // iteration could have filled the subject. Keep that address
            // as the evidence for the refusal so it names both arguments
            // in the order the selector applies them, even when neither
            // address has ever held a record.
            return Err(invalid(format!(
                "{earlier_arg} names {earlier_address}, a record on {}, and \
                 {arg_name} names {address}, a record on {} — two different things. \
                 Narrow to whichever record you meant, or send a subject naming the \
                 one you want",
                earlier_address.home, address.home,
            )));
        }
        return Err(invalid(format!(
            "{arg_name} names {address}, which is a record on {}, and asks for \
             {named}. Drop the subject — the address names its own — or name the \
             record you meant on {named}",
            address.home,
        )));
    }

    Ok(())
}
