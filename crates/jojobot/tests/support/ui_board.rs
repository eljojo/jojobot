//! **The server the browser listing is tested against, and the data it is
//! tested over**, shared by every integration binary that drives the UI.
//!
//! Moved out of `ui.rs` verbatim. Each binary compiles this separately and
//! reaches for a different part of it.

#![allow(dead_code)]

use std::net::SocketAddr;
use std::sync::Arc;

use jiff::civil::Date;
use jojobot::auth::IssuerEndpoints;
use jojobot::config::UiConfig;
use jojobot::ui::Ui;
use jojobot::{AppState, build_app};
use jojobot_domain::log::mail::Mail;
use jojobot_domain::mailbox::{MailboxName, NewMessage};
use jojobot_domain::memory::search::Search;
use jojobot_domain::memory::types::{DeclaredType, Field, ValueType};
use jojobot_domain::memory::{Edge, EdgeShape, EntityId, NewEntity, NewFact, Provenance};
use tokio_util::sync::CancellationToken;

use super as support;
use super::browser;

pub const CLIENT_ID: &str = "jojobot-ui";
pub const READER: &str = "sub-reader";

/// A body past the budget the digest strategy declares, with a distinct opening
/// and a distinct last line — so a page can be asserted to carry both the
/// summary and the whole of it.
pub const LONG_BODY: &str = "The survey needs a second pair of eyes on the north section, because the \
counts taken there disagree with the ones from last season and nobody has said which of them is \
right. This closing sentence is the tail of the long body.";

/// The same, for a chronology beat.
pub const LONG_BEAT: &str = "Set out to reconcile the two counts and found that the disagreement is in \
the north section alone, which narrows it to one afternoon of records rather than the whole \
season. This closing sentence is the tail of the long beat.";

/// A fixed instant, so nothing here reads a clock.
pub const FIXED_INSTANT: jiff::Timestamp = jiff::Timestamp::constant(1_780_000_000, 0);

/// Markup somebody typed, in a value a page renders.
///
/// **One payload per field, named after the field**, so an assertion covers the
/// call site that renders *that* value: a corpus carrying a single shared
/// payload lets one escaped field stand in for every raw one beside it. `<b>`
/// is not in this listing's own vocabulary, so a `<b>` on a served page is the
/// writer's.
pub fn typed(field: &str) -> String {
    format!("<b>{field} & \"quoted\"</b>")
}

/// The same text as a page has to carry it: markup a person typed is **text**,
/// so it arrives as character references or it arrives as document. Spelled out
/// here from the encoding rather than borrowed from the renderer — an
/// expectation that called the code under test would agree with it by
/// construction.
pub fn as_text(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

// --- the server under test -------------------------------------------------

/// Two roots and one child under the first, so a page can be wrong in a way a
/// single entity would hide.
///
/// **Wrapped in `Mentioning`, exactly as production wires it** (rule 205): the
/// server resolves mentions above the store and below the index before either
/// the MCP surface or the browser listing ever sees a record, and a test
/// store that skipped this layer would carry no mention at all — unreachable
/// before it was ever unwritten.
/// **A fact whose fields are the state it sets on its thing**, as a verb's
/// `sets` would make them: every key is also named in the setting bag, which
/// reaches the thing whether or not own fields do.
pub fn set_on(mut fact: NewFact) -> NewFact {
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}

/// The roster every board starts from, written through the writes of the log, which is how a
/// served process writes.
pub async fn seed_over_writes(store: &jojobot_domain::log::claims::Writes) {
    for new in [
        NewEntity::new(
            EntityId("person:alpha".into()),
            "Alpha",
            "the fixture roster",
        ),
        NewEntity::new(
            EntityId("place:shelbyville".into()),
            // A name is free text a person wrote, and this one bites: it is
            // rendered in a root's row on the index and in the record table on
            // its own page.
            format!("Shelbyville {}", typed("place-name")),
            "the fixture roster",
        ),
    ] {
        store.add_entity(new).await.expect("the roster is written");
    }
    let mut child = NewEntity::new(
        EntityId("topic:widgets".into()),
        "Widgets",
        "the fixture roster",
    );
    child.parent = Some(EntityId("person:alpha".into()));
    store.add_entity(child).await.expect("the child is written");

    // A fact held at the child, drawing a relation out of the subtree — so a
    // page can be asserted to follow a relation somewhere its own branch does
    // not reach.
    let mut fact = NewFact::about(
        EntityId("topic:widgets".into()),
        "The widget stall runs on Thursdays",
        Date::constant(2026, 3, 4),
    );
    fact.provenance = Provenance::Testimony;
    fact.edge = Some(Edge::new(
        EdgeShape::Location,
        EntityId("place:shelbyville".into()),
    ));
    store.capture(fact).await.expect("the fact is written");

    // **Two records carrying one key each**, so the page has to fold them to
    // show what the thing is — which is the whole reason a thing's fields are
    // not the same as a record's.
    for (key, value, said) in [
        ("opens", "2026-03-05", "somebody wrote down when it opens"),
        ("pitch", "14", "and somebody else counted the pitches"),
    ] {
        let mut piece = NewFact::about(
            EntityId("topic:widgets".into()),
            said,
            Date::constant(2026, 3, 6),
        );
        piece.fields = [(key.to_string(), value.to_string())].into_iter().collect();
        piece.sets = [key.to_string()].into_iter().collect();
        store.capture(piece).await.expect("the field is written");
    }
    // **One key written twice, on two different days.** The fold shows what it
    // holds now; the writes behind it are what the history half of the page is
    // for, and a key written once cannot tell the two apart.
    for (value, said, day) in [
        ("40", "the stall took forty on the first day", 7),
        ("45", "and forty-five on the second", 8),
    ] {
        let mut takings = NewFact::about(
            EntityId("topic:widgets".into()),
            said,
            Date::constant(2026, 3, day),
        );
        takings.fields = [("takings".to_string(), value.to_string())]
            .into_iter()
            .collect();
        takings.sets = ["takings".to_string()].into_iter().collect();
        store.capture(takings).await.expect("the field is written");
    }
    // A type the fold makes the stall answer whole, which no one of its records
    // answers alone.
    store
        .declare_type(
            DeclaredType::new(
                "stall",
                vec![
                    Field::new("opens", ValueType::Date),
                    Field::new("pitch", ValueType::Number),
                ],
            ),
            None,
        )
        .await
        .expect("the type is declared");

    // A claim and a portrait are free text too, and they land in different
    // parts of a node page — the fact table and the prose block.
    store
        .capture(NewFact::about(
            EntityId("topic:widgets".into()),
            typed("fact-content"),
            Date::constant(2026, 3, 5),
        ))
        .await
        .expect("the markup-bearing fact is written");
    store
        .set_prose(
            &EntityId("topic:widgets".into()),
            &format!("What the stall is for {}", typed("prose")),
            None,
        )
        .await
        .expect("the prose is written");
}

/// **The mail and the runs of the board's bot**: the box it owns, three messages waiting in
/// `new`, one run of it and two beats in that run's chronology.
async fn seed_mail_and_runs(
    bot: &EntityId,
    mailboxes: &Mail,
    sessions: &jojobot_domain::log::command::Log,
) {
    let box_name = MailboxName("otto".to_string());
    mailboxes
        .create_mailbox(&box_name, bot, None)
        .await
        .expect("the box opens");
    mailboxes
        .post_message(NewMessage {
            mailbox: box_name,
            body: "The gorge inspection needs a second pair of eyes.".to_string(),
            subject: Some("A second pair of eyes".to_string()),
            sender: "bot:assistant".to_string(),
            sent_at: FIXED_INSTANT,
            in_reply_to: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
            supersedes: None,
        })
        .await
        .expect("the message is posted")
        .written()
        .expect("the message is admitted");

    mailboxes
        .post_message(NewMessage {
            mailbox: MailboxName("otto".to_string()),
            body: LONG_BODY.to_string(),
            subject: Some("The north section counts".to_string()),
            sender: "bot:assistant".to_string(),
            sent_at: FIXED_INSTANT,
            in_reply_to: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
            supersedes: None,
        })
        .await
        .expect("the long message is posted")
        .written()
        .expect("the long message is admitted");

    // Short, so the fold stays the long body's alone — this one is here for the
    // two free-text fields a message carries.
    mailboxes
        .post_message(NewMessage {
            mailbox: MailboxName("otto".to_string()),
            body: typed("message-body"),
            subject: Some(typed("message-subject")),
            sender: "bot:assistant".to_string(),
            sent_at: FIXED_INSTANT,
            in_reply_to: None,
            sender_mail_waiting_at_send: None,
            posted_by_session: None,
            supersedes: None,
        })
        .await
        .expect("the markup-bearing message is posted")
        .written()
        .expect("the markup-bearing message is admitted");

    seed_log_run(
        sessions,
        bot.as_str(),
        "pt1x",
        "Reading the survey",
        FIXED_INSTANT,
        &[
            ("Set out to read the survey end to end.", FIXED_INSTANT),
            (LONG_BEAT, FIXED_INSTANT),
            (&typed("chronology-beat"), FIXED_INSTANT),
        ],
    )
    .await;
}

/// **A run put onto the sessions log, with its beats**, as a boot and its journal leave it:
/// the run starts under `name`, which is also its card, and each beat is one entry.
pub async fn seed_log_run(
    log: &jojobot_domain::log::command::Log,
    bot: &str,
    name: &str,
    focus: &str,
    at: jiff::Timestamp,
    beats: &[(&str, jiff::Timestamp)],
) {
    use jojobot_domain::log::command::Prepared;
    use jojobot_domain::log::projection::Member;
    use jojobot_domain::log::sessions::{Started, prepare_append, prepare_start, session};
    use jojobot_domain::log::{LogError, RunId, SessionCardId};
    use jojobot_domain::session::{EntryId, NewEntry};
    let (handle, name, focus) = (bot.to_string(), name.to_string(), focus.to_string());
    let run = RunId(name.clone());
    log.execute(None, at, Member::Sessions, move |view| {
        let owner = view
            .claims
            .resolve(&handle)
            .cloned()
            .ok_or_else(|| LogError::Refused(format!("the world holds no {handle}")))?;
        let prepared = prepare_start(
            view.sessions,
            Started {
                run: RunId(name.clone()),
                card: SessionCardId(name),
                bot: owner,
                focus,
                started_at: at,
                timezone: None,
                started_on: None,
            },
        )
        .map_err(|e| LogError::Refused(e.to_string()))?;
        Ok::<_, LogError>(Prepared {
            events: prepared.events,
            answer: ((), "seeded run".to_string()),
        })
    })
    .await
    .expect("the run starts");
    for (text, written_at) in beats {
        let (run, text, written_at) = (run.clone(), text.to_string(), *written_at);
        log.execute(None, written_at, Member::Sessions, move |view| {
            let held = session(view.sessions, &run)
                .map_err(|e| LogError::Refused(e.to_string()))?
                .entries
                .len();
            let prepared = prepare_append(
                view.sessions,
                &run,
                EntryId(format!("e{}", held + 1)),
                NewEntry::manual(text, written_at, None),
            )
            .map_err(|e| LogError::Refused(e.to_string()))?;
            Ok::<_, LogError>(Prepared {
                events: prepared.events,
                answer: ((), "seeded beat".to_string()),
            })
        })
        .await
        .expect("the beat is recorded");
    }
}

/// **Characters served to a seeded run on a day**, as a served answer leaves them.
pub async fn seed_log_served(
    log: &jojobot_domain::log::command::Log,
    run: &str,
    day: Date,
    chars: u64,
) {
    use jojobot_domain::log::command::Prepared;
    use jojobot_domain::log::projection::Member;
    use jojobot_domain::log::{LogError, RunId};
    let run = RunId(run.to_string());
    log.execute(
        None,
        jiff::Timestamp::now(),
        Member::Sessions,
        move |view| {
            let prepared =
                jojobot_domain::log::sessions::prepare_served(view.sessions, &run, day, chars)
                    .map_err(|e| LogError::Refused(e.to_string()))?;
            Ok::<_, LogError>(Prepared {
                events: prepared.events,
                answer: ((), "seeded served".to_string()),
            })
        },
    )
    .await
    .expect("the served characters are counted");
}

/// **The board over the log**: the writes, the reads and the search index of one log stack,
/// with the mail and the runs the pages read. No memory port stands anywhere in it.
pub struct LogBoard {
    pub stack: support::log_stack::LogStack,
    pub mailboxes: Arc<Mail>,
    /// **Set to make the State unable to answer**: the reads of [`LogBoard::reads`] are lent
    /// no State while this is set.
    pub state_down: Arc<std::sync::atomic::AtomicBool>,
}

impl LogBoard {
    /// **Damage the merge chain of a thing as a log can hold it**: a merge whose folded and
    /// surviving objects are one. No verb makes one, so a case that wants a thing the State
    /// cannot serve stands it up here, as an event the verbs would not write.
    pub async fn damage_the_merge_chain_of(&self, entity: &EntityId) {
        let key = self
            .stack
            .harness
            .read_claims(|state| state.resolve(entity.as_str()).cloned())
            .expect("the thing is in the State");
        let event = jojobot_domain::log::claims::emit::merge(
            key.clone(),
            key,
            Vec::new(),
            Vec::new(),
            &Default::default(),
        );
        self.stack.harness.submit_events(vec![event]).await;
    }

    /// **The seeded roster plus one thing whose parent names nothing.** It is staged as events
    /// because that is the only way this state arises: `add_entity` refuses a parent that is
    /// not there, so a record holding one came from a hand edit outside jojobot rather than
    /// from a verb.
    pub async fn with_an_orphan(self) -> Self {
        use jojobot_domain::log::ObjectId;
        use jojobot_domain::log::claims::entity_change::{EntityChange, entity_change_events};
        use jojobot_domain::log::claims::import::EntityRow;
        let row = EntityRow {
            key: ObjectId("key-sigma".into()),
            handle: "thing:sigma".into(),
            kind: "thing".into(),
            name: "Sigma".into(),
            source: "the fixture roster".into(),
            boot: None,
            parent: Some(ObjectId("key-contract-ghost".into())),
            aliases: Vec::new(),
            crm: None,
            prose: String::new(),
            badge: Some("key-sigma".into()),
            archived: None,
            merged_into: None,
            taken_in: None,
        };
        let events = entity_change_events(&row, EntityChange::Created, FIXED_INSTANT, None);
        self.stack.harness.submit_events(events).await;
        self
    }

    /// **The seeded roster with one root and one child archived**, through the real verb:
    /// archiving is a write, not a shape this store would otherwise produce.
    pub async fn with_an_archived_entity(self) -> Self {
        for handle in ["place:shelbyville", "topic:widgets"] {
            self.stack
                .harness
                .writes
                .archive_entity(&EntityId(handle.into()), "a mistaken write", None)
                .await
                .expect("archive_entity ok");
        }
        self
    }

    /// The reads of the State, which answer nothing while `state_down` is set.
    pub fn reads(&self) -> jojobot_domain::log::claims::Reads {
        let writer = self.stack.harness.follower.writer();
        let lender = LentUnlessDown {
            port: writer.write_port(),
            down: self.state_down.clone(),
        };
        jojobot_adapters::follower::Follower::over_lender(writer, Arc::new(lender)).reads()
    }
}

/// The writer's own State, which is not lent while `down` is set, as the writer lends none
/// while its State is behind the log.
struct LentUnlessDown {
    port: Arc<dyn jojobot_domain::log::claims::WritePort>,
    down: Arc<std::sync::atomic::AtomicBool>,
}

impl jojobot_domain::log::claims::ClaimsLender for LentUnlessDown {
    fn lend(&self, read: &mut dyn FnMut(&jojobot_domain::log::claims::State)) -> bool {
        !self.down.load(std::sync::atomic::Ordering::SeqCst)
            && jojobot_domain::log::claims::ClaimsLender::lend(self.port.as_ref(), read)
    }
}

/// **The seeded board over the log**: the roster of [`seed_over_writes`] written through the writes of a
/// booted log stack, then the bot with its box, its messages and its run.
pub async fn seeded_log_board() -> LogBoard {
    seeded_log_board_at(jojobot_domain::clock::Clock::Real).await
}

/// [`seeded_log_board`] on a stated clock, for a case whose pages order by the day of a write.
pub async fn seeded_log_board_at(clock: jojobot_domain::clock::Clock) -> LogBoard {
    let board = otto_without_mail_over_the_log_at(clock).await;
    seed_mail_and_runs(
        &EntityId("bot:otto".into()),
        &board.mailboxes,
        &board.stack.harness.sessions,
    )
    .await;
    board
}

/// **Otto without a box**: the seeded roster and the bot, with no mailbox, no message and no
/// run, for a case that builds the bot's box up from nothing.
pub async fn otto_without_mail_over_the_log_at(clock: jojobot_domain::clock::Clock) -> LogBoard {
    let stack = support::log_stack::LogStack::boot(clock).await;
    let mailboxes = stack.harness.mail.clone();
    seed_over_writes(&stack.harness.writes).await;
    let bot = EntityId("bot:otto".into());
    stack
        .harness
        .writes
        .add_entity(NewEntity::new(bot.clone(), "Otto", "the fixture roster"))
        .await
        .expect("the bot is written");
    LogBoard {
        stack,
        mailboxes,
        state_down: Default::default(),
    }
}

/// A server over a [`LogBoard`]: the state the stack serves, behind the UI.
#[allow(clippy::too_many_arguments)]
pub async fn spawn_log_jojobot_clocked(
    endpoints: IssuerEndpoints,
    allowed: &[&str],
    idp: &support::TestIdp,
    board: &LogBoard,
    scheme: &str,
    mcp: Option<Arc<jojobot::auth::Validator>>,
    base_path: &str,
    clock: jojobot_domain::clock::Clock,
) -> (SocketAddr, CancellationToken) {
    spawn_log_jojobot_searching(
        endpoints, allowed, idp, board, scheme, mcp, base_path, clock, None,
    )
    .await
}

/// [`spawn_log_jojobot_clocked`] with **the search's memory index reported as behind the
/// store** when `behind` names how: the state a server is in until a read has filled the index.
#[allow(clippy::too_many_arguments)]
pub async fn spawn_log_jojobot_searching(
    endpoints: IssuerEndpoints,
    allowed: &[&str],
    idp: &support::TestIdp,
    board: &LogBoard,
    scheme: &str,
    mcp: Option<Arc<jojobot::auth::Validator>>,
    base_path: &str,
    clock: jojobot_domain::clock::Clock,
    behind: Option<jojobot_domain::memory::search::Behind>,
) -> (SocketAddr, CancellationToken) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let ui_cfg = UiConfig {
        client_id: CLIENT_ID.to_string(),
        base_url: format!("{scheme}://{addr}{base_path}"),
    };
    let ui = Ui::new(
        &ui_cfg,
        endpoints,
        idp.validator_for(CLIENT_ID, allowed),
        reqwest::Client::new(),
    );
    let served = board.stack.app_state(addr, board.mailboxes.clone(), clock);
    let search: Arc<dyn Search> = match behind {
        Some(behind) => Arc::new(BehindSearch {
            inner: served.search.clone(),
            behind,
        }),
        None => served.search.clone(),
    };
    let state = AppState {
        issuer: Some(support::ISS.to_string()),
        validator: mcp,
        reads: board.reads(),
        ui: Some(Arc::new(ui)),
        search,
        ..served
    };
    let ct = CancellationToken::new();
    let app = build_app(state, ct.child_token());
    let shutdown = ct.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move { shutdown.cancelled().await })
            .await
            .unwrap();
    });
    (addr, ct)
}

pub async fn spawn_jojobot(
    endpoints: IssuerEndpoints,
    allowed: &[&str],
    idp: &support::TestIdp,
) -> (SocketAddr, CancellationToken) {
    spawn_log_jojobot_clocked(
        endpoints,
        allowed,
        idp,
        &seeded_log_board().await,
        "http",
        None,
        "",
        jojobot_domain::clock::Clock::Real,
    )
    .await
}

/// **A search that answers as the real one does and reports its memory index as
/// behind the store.** The state a server is in until a read has filled the index.
struct BehindSearch {
    inner: Arc<dyn Search>,
    behind: jojobot_domain::memory::search::Behind,
}

#[async_trait::async_trait]
impl Search for BehindSearch {
    async fn search_page(
        &self,
        query: &jojobot_domain::memory::search::SearchQuery,
    ) -> Result<jojobot_domain::memory::search::RankedPage, jojobot_domain::memory::MemoryError>
    {
        self.inner.search_page(query).await
    }
    fn mail_coverage(&self) -> jojobot_domain::memory::search::Coverage {
        self.inner.mail_coverage()
    }
    fn session_coverage(&self) -> jojobot_domain::memory::search::Coverage {
        self.inner.session_coverage()
    }

    fn memory_coverage(&self) -> jojobot_domain::memory::search::Coverage {
        jojobot_domain::memory::search::Coverage::Partial(self.behind)
    }
}

/// Fetch a page as a logged-in browser.
pub async fn read(
    client: &reqwest::Client,
    jojobot: SocketAddr,
    path: &str,
    cookie: &str,
) -> reqwest::Response {
    client
        .get(format!("http://{jojobot}{path}"))
        .header(reqwest::header::COOKIE, cookie)
        .send()
        .await
        .unwrap()
}

/// What the operator cases read back: the id of the one message left in the
/// operator's box, and the id of one left in an ordinary bot's.
pub struct OperatorMail {
    pub to_the_operator: jojobot_domain::mailbox::MessageId,
    pub to_a_bot: jojobot_domain::mailbox::MessageId,
}

pub const OPERATOR_BODY: &str = "the operator-only figure is 4242";
pub const OPERATOR_SUBJECT: &str = "A report for the operator";

/// **The operator's box and two messages**: one to the operator and one to a bot.
async fn operator_mail(mailboxes: &Mail, operator: &EntityId) -> OperatorMail {
    let box_name = MailboxName::named_for(operator);
    mailboxes
        .create_mailbox(&box_name, operator, None)
        .await
        .expect("the operator's box opens");
    let post = |mailbox: MailboxName, subject: &str, body: &str| NewMessage {
        mailbox,
        body: body.to_string(),
        subject: Some(subject.to_string()),
        sender: "bot:otto".to_string(),
        sent_at: FIXED_INSTANT,
        in_reply_to: None,
        sender_mail_waiting_at_send: None,
        posted_by_session: None,
        supersedes: None,
    };
    let to_the_operator = mailboxes
        .post_message(post(box_name, OPERATOR_SUBJECT, OPERATOR_BODY))
        .await
        .expect("posted")
        .written()
        .expect("the post landed")
        .id;
    let to_a_bot = mailboxes
        .post_message(post(
            MailboxName("otto".to_string()),
            "A note for a bot",
            "the kiln is relined",
        ))
        .await
        .expect("posted")
        .written()
        .expect("the post landed")
        .id;
    OperatorMail {
        to_the_operator,
        to_a_bot,
    }
}

/// The seeded board plus an operator: the operator and the instance record are written
/// through the writes of the stack.
pub async fn with_an_operators_mail_over_the_log(board: &LogBoard) -> OperatorMail {
    let operator = EntityId("person:lisa".into());
    let writes = &board.stack.harness.writes;
    for new in [
        NewEntity::new(operator.clone(), "Lisa", "the fixture roster"),
        NewEntity::new(
            EntityId("person:milhouse".into()),
            "Milhouse",
            "the fixture roster",
        ),
        NewEntity::new(
            EntityId("topic:instance".into()),
            "This instance",
            "the fixture roster",
        ),
    ] {
        writes.add_entity(new).await.expect("written");
    }
    let mut naming = NewFact::about(
        EntityId("topic:instance".into()),
        "who the operator is",
        Date::constant(2026, 3, 4),
    );
    naming.provenance = Provenance::Testimony;
    naming
        .fields
        .insert("operator".to_string(), "person:lisa".to_string());
    naming.sets.insert("operator".to_string());
    writes.capture(naming).await.expect("the operator is named");
    operator_mail(&board.mailboxes, &operator).await
}

/// The Open button's POST the way the page's own form sends it.
pub async fn open_in_the_ui(
    addr: SocketAddr,
    cookie: &str,
    id: &str,
    origin: Option<&str>,
) -> reqwest::Response {
    let mut request = browser()
        .post(format!("http://{addr}/ui/mail/open"))
        .header(reqwest::header::COOKIE, cookie)
        .form(&[("id", id)]);
    if let Some(origin) = origin {
        request = request.header(reqwest::header::ORIGIN, origin);
    }
    request.send().await.unwrap()
}

use crate::support::log_in;
use crate::support::spawn_idp;

// Integration tests for the browser listing: the gate, the login round trip
// through an issuer, and the index of the roots.
//
// The issuer here is a real HTTP server that speaks the authorization-code
// flow — it holds the PKCE challenge it was sent and refuses to exchange a
// code against the wrong verifier. A login that never left this process would
// prove the handlers and not the flow.

/// **A server over a board over the log**, on the ordinary terms: the configured origin is
/// plain http, `/mcp` is open and the pages are served at the root.
pub(crate) async fn serve_over(
    endpoints: IssuerEndpoints,
    allowed: &[&str],
    idp: &support::TestIdp,
    board: &LogBoard,
) -> (SocketAddr, CancellationToken) {
    spawn_log_jojobot_clocked(
        endpoints,
        allowed,
        idp,
        board,
        "http",
        None,
        "",
        jojobot_domain::clock::Clock::Real,
    )
    .await
}

// --- a page holds the newest of what it lists, and says what it left out ------

/// A page of the browser as a logged-in reader sees it, over a board a case built, and nothing else.
pub(crate) async fn page_over_the_log(board: &LogBoard, path: &str) -> String {
    let (addr, ct, client, cookie) = signed_in_over_the_log(board).await;
    let response = read(&client, addr, path, &cookie).await;
    assert_eq!(response.status(), reqwest::StatusCode::OK, "{path}");
    let body = response.text().await.unwrap();
    ct.cancel();
    body
}

/// **The body of a page**, read with the session cookie.
pub(crate) async fn read_text(
    client: &reqwest::Client,
    addr: SocketAddr,
    path: &str,
    cookie: &str,
) -> String {
    read(client, addr, path, cookie).await.text().await.unwrap()
}

/// **A server over the ordinary board and a browser signed in to it**, for a case
/// that reads pages and needs nothing from the login but its cookie.
pub(crate) async fn signed_in() -> (SocketAddr, CancellationToken, reqwest::Client, String) {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_jojobot(endpoints, &[READER], &idp).await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    (addr, ct, client, cookie)
}

/// **A server over a board over the log and a browser signed in to it.**
pub(crate) async fn signed_in_over_the_log(
    board: &LogBoard,
) -> (SocketAddr, CancellationToken, reqwest::Client, String) {
    let idp = support::TestIdp::new();
    let (_, endpoints) = spawn_idp(idp.token_for(READER, CLIENT_ID)).await;
    let (addr, ct) = spawn_log_jojobot_clocked(
        endpoints,
        &[READER],
        &idp,
        board,
        "http",
        None,
        "",
        jojobot_domain::clock::Clock::Real,
    )
    .await;
    let client = browser();
    let cookie = log_in(&client, addr, "/").await;
    (addr, ct, client, cookie)
}
