//! The pages themselves — HTML written by hand, because a directory listing is
//! a heading and a table and nothing that needs a template engine.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use axum::{
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};

use jojobot_domain::actor::Actor;
use jojobot_domain::log::claims::{Dropped, Moment, Reached, Thing};
use jojobot_domain::memory::view_inputs;
use jojobot_domain::memory::{
    Damaged, Entity, EntityId, EntityKind, Fact, FieldAges, FieldBacking, MemoryError, entries,
    graph, kinds, mention, readiness, review,
};
use jojobot_domain::text;
use jojobot_query_api::{
    OperatorIs, RunsFailed, TickRead, ViewOutcome, declarations, left_out, run_view, runs_of,
};

use crate::{PageState, encode_component, home, org, shell, tree, typed};

/// `/` — the index of the roots: every entity that sits under nothing.
///
/// The roots are where the tree starts, so this is the top of the listing.
/// Descending is a link away and a level at a time, which is what the tree is
/// for: a page of everything jojobot knows is the silting the tree exists to
/// stop.
pub(crate) async fn index(
    State(state): State<PageState>,
    axum::extract::Query(sort): axum::extract::Query<home::Sort>,
) -> Response {
    let read = state
        .queries
        .moment()
        .and_then(|now| Ok((now.rows()?, now)));
    let (entities, now) = match read {
        Ok(read) => read,
        Err(err) => return unreadable(err),
    };
    let by_id: HashMap<&EntityId, &Entity> = entities.iter().map(|e| (&e.id, e)).collect();

    let mut unreachable: Vec<&Entity> = Vec::new();
    for entity in entities.iter().filter(|e| e.browsable()) {
        // It is filed under a handle no entity has, so it is nobody's child and
        // no descent from a root arrives at it. Listed here or listed nowhere.
        if entity
            .parent
            .as_ref()
            .is_some_and(|parent| !by_id.contains_key(parent))
        {
            unreachable.push(entity);
        }
    }
    unreachable.sort_by(|a, b| a.id.cmp(&b.id));

    let mut body = format!(
        "<h1>Index of /</h1>\n{}",
        home::body(&state, &now, &entities, &sort)
    );
    body.push_str(&damaged(&unreachable, &by_id));

    html(&shell::page("Index of /", "/", &body))
}

/// The entities that name a parent nobody has.
///
/// **Shown as damaged, not folded in with the roots.** Promoting one would
/// render a broken record as a normal one, and this is the only page that can
/// say the record is broken at all. The section is absent when there are none:
/// a standing "damaged" heading over an empty table on a healthy store teaches
/// a reader to skip it, which is what it costs when it matters.
fn damaged(unreachable: &[&Entity], by_id: &HashMap<&EntityId, &Entity>) -> String {
    if unreachable.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "<h2>Filed under something that is not there</h2>\n\
         <p>Each of these names a parent no entity has, so nothing below a root reaches it. \
         No jojobot write can produce this, so these records were changed elsewhere.</p>\n\
         <table id=\"unreachable\">\n\
         <tr><th>Name</th><th>Called</th><th>Filed under</th></tr>\n",
    );
    for entity in unreachable {
        let handle = escape(entity.id.as_str());
        out.push_str(&format!(
            "<tr><td><a href=\"{}\">{handle}/</a></td><td>{}</td><td>{} (not found)</td></tr>\n",
            escape(&tree::canonical_path(entity, by_id)),
            escape(&entity.name),
            escape(entity.parent.as_ref().map_or("", EntityId::as_str)),
        ));
    }
    out.push_str("</table>\n");
    out
}

/// One entity as a row: its handle, linking to where it lives, and the name it
/// goes by.
///
/// **The link is the ancestry walk, the same one the node page redirects to.**
/// A row that built the path from where it happened to be listed would be a
/// second answer to where a thing lives, and the two would disagree the first
/// time a record was damaged.
fn row(entity: &Entity, by_id: &HashMap<&EntityId, &Entity>) -> String {
    row_with(entity, by_id, &[])
}

/// A link to the page of a thing, labelled with its handle. A thing nothing answers to has no
/// page and is shown as its handle alone.
pub(crate) fn link_to(now: &Moment, id: &EntityId) -> String {
    let handle = escape(id.as_str());
    match tree::path_of(now, id) {
        Some(path) => format!("<a href=\"{}\">{handle}</a>", escape(&path)),
        None => handle,
    }
}

/// A row with a cell after the two every listing carries for each of `cells`,
/// already escaped. A view's `shows_keys` are those cells.
fn row_with(entity: &Entity, by_id: &HashMap<&EntityId, &Entity>, cells: &[String]) -> String {
    let handle = escape(entity.id.as_str());
    let extra: String = cells
        .iter()
        .map(|cell| format!("<td>{cell}</td>"))
        .collect();
    format!(
        "<tr><td><a href=\"{}\">{handle}/</a></td><td>{}</td>{extra}</tr>\n",
        escape(&tree::canonical_path(entity, by_id)),
        escape(&entity.name)
    )
}

/// **What a reader asked this page for beyond the node itself.**
///
/// A query string rather than a second URL: the node is the page, and opening
/// one of its keys is a way of looking at that page rather than a different
/// thing to look at. It is also the whole of the state — there is none in the
/// browser, and a reader who bookmarks the link gets the same page back.
#[derive(Debug, Default, serde::Deserialize)]
pub struct NodeQuery {
    /// A key to open: the page renders every write behind it, oldest first.
    /// **A field added here is a key a view's input can no longer have**, so its
    /// name goes in [`view_inputs::RESERVED_NAMES`] too.
    #[serde(default)]
    pub(crate) history: Option<String>,
    /// **The values of a view's inputs**, each under the input's own name: the
    /// form a view's page renders is a GET of these. `history` is this page's
    /// own, so an input named that cannot be filled from the URL.
    #[serde(flatten)]
    pub(crate) inputs: BTreeMap<String, String>,
}

/// **How much of what grows a page holds before it says what it left out.** A
/// page that listed everything would grow with the history of the thing it
/// shows; the newest of each is what a reader came to look at, and the rest is
/// one read away, which each section says.
const FIELDS_SHOWN: usize = 40;
/// The runs whose chronologies a bot's page writes out. The table above them
/// keeps a line for every run.
const RUNS_SHOWN: usize = 20;
/// The messages of one box a bot's page writes out.
const MAIL_SHOWN: usize = 20;

/// **The line a section ends with when it showed fewer than it holds.** The count
/// rides in an attribute so a reader of the markup, and a test, takes the number
/// from the structure and not from the sentence around it.
fn left_out_line(id: &str, left: usize, what: &str, where_read: &str) -> String {
    format!(
        "<p id=\"{id}\" data-left-out=\"{left}\">{left} {what} left out of this page. \
         {where_read}</p>\n"
    )
}

/// `/{path}` — one node: what sits below it, and the facts held there.
///
/// **The path is the entity's ancestry, so there is one URL per entity.** A
/// handle reached by any other path is the same entity somewhere it does not
/// live, and the browser is sent to where it does — a second URL serving the
/// same node is how two readers come to disagree about where something is.
pub(crate) async fn node(
    State(state): State<PageState>,
    Path(path): Path<String>,
    axum::extract::Query(asked): axum::extract::Query<NodeQuery>,
    axum::extract::RawQuery(raw_query): axum::extract::RawQuery,
) -> Response {
    let mail = state.mail.clone();
    let Some(handles) = tree::segments(&path) else {
        return not_found();
    };
    let read = state
        .queries
        .moment()
        .and_then(|now| Ok((now.rows()?, now)));
    let (entities, now) = match read {
        Ok(read) => read,
        Err(err) => return unreadable(err),
    };
    let by_id: HashMap<&EntityId, &Entity> = entities.iter().map(|e| (&e.id, e)).collect();

    let wanted = handles
        .last()
        .expect("segments never returns an empty path");
    let Some(entity) = by_id.get(wanted).copied() else {
        return not_found();
    };

    let canonical = tree::canonical_path(entity, &by_id);
    if canonical.trim_matches('/') != path.trim_matches('/') {
        // **The question goes with the browser**: a history key or a view's
        // inputs would otherwise be dropped by the redirect.
        let to = match raw_query.as_deref().filter(|query| !query.is_empty()) {
            Some(query) => format!("{canonical}?{query}"),
            None => canonical,
        };
        return Redirect::to(&to).into_response();
    }

    let mut children: Vec<&Entity> = entities
        .iter()
        .filter(|child| child.browsable() && child.parent.as_ref() == Some(&entity.id))
        .collect();
    children.sort_by(|a, b| a.id.cmp(&b.id));

    let read = now
        .thing(&entity.id)
        .and_then(|thing| Ok((thing.fields()?, thing.claims()?, thing)));
    let (mut held, mut facts, thing) = match read {
        Ok(read) => read,
        Err(err) => return unreadable(err),
    };
    held.retain(|key, _| !review::is_bookkeeping_key(key));
    facts.retain(|fact| {
        !review::is_review_mark(&fact.fields) && !review::is_release_notes_record(&fact.fields)
    });
    let ages = thing.ages();
    // **A part that cannot be read costs the page that part and nothing else**, and a section
    // says which part it is.
    let (backing, backing_unreadable) = match thing.backing() {
        Ok(backing) => (backing, None),
        Err(error) => (BTreeMap::new(), Some(error.to_string())),
    };
    let working_on_unknown = thing.hides_working_on();

    let mut typed_page = String::new();
    let mut generic = String::new();
    let mut body = format!(
        "<h1>Index of {}</h1>\n{}",
        escape(&canonical),
        trail(&handles)
    );
    generic.push_str(&about(entity));
    // **A project is a board**, its work in the project's own status columns.
    if entity.kind == EntityKind::PROJECT {
        typed_page.push_str(&typed::board(&state, &now, entity, &by_id));
        typed_page.push_str(&typed::project_rest(
            &held, &backing, &facts, &children, &by_id,
        ));
    }
    // **A piece of work is a task, a rhythm is a loop, a thread leads with what
    // was decided.** A kind with no rendering of its own is the generic page.
    match entity.kind {
        EntityKind::WORK => {
            let writes = thing
                .key_writes(kinds::STATUS)
                .map_err(|error| error.to_string());
            let writes = writes.as_deref().map_err(String::as_str);
            typed_page.push_str(&typed::work(entity, &held, &by_id, writes));
        }
        EntityKind::RHYTHM => typed_page.push_str(&typed::rhythm(&state, &thing, &held)),
        // **A thread or a topic leads with the decisions that stand**, as the verb puts them first.
        EntityKind::THREAD | EntityKind::TOPIC => {
            let mut decisions = thing.decisions();
            decisions.retain(|decision| decision.row.archived.is_none());
            typed_page.push_str(&typed::decisions(&decisions, &by_id));
            if entity.kind == EntityKind::THREAD {
                typed_page.push_str(&typed::claims(&facts, &by_id));
            }
        }
        _ => {}
    }
    // **A document's page shows the document**, above everything that is the
    // record-level view of it. The text is the one `read_document` serves.
    if entity.kind == EntityKind::DOCUMENT {
        generic.push_str(&crate::document::block(
            &entity.name,
            held.get("one_liner").map(String::as_str),
            &jojobot_query_api::words::live_text(&facts),
            &by_id,
        ));
    }
    generic.push_str(&fields_section(
        &held, &ages, &backing, &facts, &entity.id, &canonical,
    ));
    if let Some(error) = &backing_unreadable {
        generic.push_str(&blind(
            "Where the fields come from",
            "where the fields come from",
            error,
        ));
    }
    generic.push_str(&around_section(&thing, &facts, &by_id));
    if working_on_unknown {
        generic.push_str(
            "<p id=\"working-on-unknown\">What this bot is working on is unknown: the \
             session that wrote it is no longer live.</p>\n",
        );
    }
    // **Who works on a piece of work, and who has**, rolled up from everything
    // under it. Only work and projects carry it.
    if matches!(entity.kind, EntityKind::WORK | EntityKind::PROJECT) {
        generic.push_str(&working_on_section(&state, &thing, &by_id));
    }
    // **A bot's place in the org chart**: the chain it reports through and the
    // bots that report to it, read from the colleagues view.
    if entity.kind == EntityKind::BOT {
        generic.push_str(&org::bot_section(&state, &now, &entity.id));
    }
    // **A project's ready work is one link away**, the ready view with the
    // project as its input.
    if entity.kind == EntityKind::PROJECT {
        generic.push_str(&format!(
            "<p id=\"ready-work\"><a href=\"{}\">Ready work</a></p>\n",
            escape(&shell::view_url(
                "view:ready",
                &[("project", entity.id.as_str())]
            ))
        ));
    }
    // **A view is a question, so its page answers it.** It sits under the
    // definition rather than over it: a reader has to see which question they
    // asked before they read what it came back with.
    if entity.kind == EntityKind::VIEW {
        let answer = answer_named_view(&state, &now, entity.id.as_str(), &asked.inputs);
        generic.push_str(&answer.map_or_else(|page| page, |answer| answer_table(&answer, &by_id)));
    }
    generic.push_str(&history_section(&thing, asked.history.as_deref()));

    generic.push_str("<h2>Below here</h2>\n");
    if children.is_empty() {
        generic.push_str("<p>Nothing sits under this.</p>\n");
    } else {
        generic.push_str("<table id=\"children\">\n<tr><th>Name</th><th>Called</th></tr>\n");
        for child in children {
            generic.push_str(&row(child, &by_id));
        }
        generic.push_str("</table>\n");
    }

    generic.push_str(&facts_table(&facts, &by_id, working_on_unknown));

    match thing.prose() {
        Err(error) => {
            generic.push_str(&blind(
                "Prose",
                "the prose of this thing",
                &error.to_string(),
            ));
        }
        Ok(prose) if !prose.trim().is_empty() => generic.push_str(&format!(
            "<h2>Prose</h2>\n<pre>{}</pre>\n",
            linkify(&prose, &by_id)
        )),
        Ok(_) => {}
    }

    // The records that are not entities hang off the one entity that owns
    // them, so they are reached by walking from a handle like everything else.
    if entity.kind == EntityKind::BOT {
        generic.push_str(&mailbox_section(&mail, &entity.id).await);
        generic.push_str(&sessions_section(&now, &entity.id));
    } // **The operator's own box is on the operator's own page and nowhere else.**
    // Opening the page moves no mail: the listing is a GET, and a prefetch of it
    // must not mark anything seen.
    if entity.kind == EntityKind::PERSON {
        match mail.operator().await {
            Ok(OperatorIs::Person(operator)) if operator == entity.id => {
                generic.push_str(&operators_mailbox_section(&state, &mail, &entity.id).await);
            }
            Ok(_) => {}
            // A person's page cannot tell whether the box is theirs when the
            // record naming the operator cannot be read; say so (rule 130).
            Err(err) => {
                generic.push_str(&blind("Mailbox", "the instance's record", &err.to_string()))
            }
        }
    }
    // **The handle the record names as operator, when it is not a person**, says so
    // on its own page in the MCP side's words: no mail is finished from here.
    if entity.kind != EntityKind::PERSON
        && let Ok(OperatorIs::NotAPerson(held)) = mail.operator().await
        && held == entity.id
    {
        generic.push_str(&format!(
            "<h2>Operator</h2>\n<p id=\"operator-not-a-person\">{}</p>\n",
            escape(&jojobot_query_api::words::operator_is_not_a_person(&held))
        ));
    }

    // **A kind with a typed page shows that page, and the generic sections go
    // behind one closed ▸ at the bottom**, built by the same code. A kind with no
    // typed page is the generic page, unchanged.
    if typed_page.is_empty() {
        body.push_str(&generic);
    } else {
        body.push_str(&typed_page);
        body.push_str(&shell::fold("Everything held", &generic));
    }

    html(&shell::page(
        &format!("Index of {canonical}"),
        &canonical,
        &body,
    ))
}

/// **Who is working on this piece of work now, and who has been**, for a piece
/// of work or a project. A bot is on it when its live `working_on` points at it or
/// at anything under it; the runs that declared it and have ended are listed
/// below, dated, each linking to its row on the bot's page. Whether a
/// declaration is live is the one gate's answer ([`working_on_of`]); a bot that
/// only wrote to the work is not here, because only a declaration counts.
fn working_on_section(
    state: &PageState,
    thing: &Thing<'_>,
    by_id: &HashMap<&EntityId, &Entity>,
) -> String {
    let (declarations, unread) = match declarations(thing.now, &thing.and_all_below()) {
        Ok(found) => found,
        Err(error) => {
            return blind(
                "Working on this",
                "who is working on this",
                &error.to_string(),
            );
        }
    };
    let day_of = home::day_of_in_the_instance_zone(state, thing.now);
    let link = |id: &EntityId| match by_id.get(id) {
        Some(found) => format!(
            "<a href=\"{}\">{}/</a>",
            escape(&tree::canonical_path(found, by_id)),
            escape(id.as_str())
        ),
        None => escape(id.as_str()),
    };
    let session = |bot: &EntityId, run: &Option<String>| match (by_id.get(bot), run) {
        (Some(found), Some(run)) => format!(
            "<a href=\"{}#session-{}\">{}</a>",
            escape(&tree::canonical_path(found, by_id)),
            escape(run),
            escape(run)
        ),
        _ => String::new(),
    };

    let mut out = String::from("<h2>Working on this</h2>\n");
    let now: Vec<_> = declarations.iter().filter(|d| d.live).collect();
    if now.is_empty() {
        out.push_str("<p id=\"working-on-none\">Nobody is working on this now.</p>\n");
    } else {
        out.push_str(
            "<table id=\"working-on-now\">\n<tr><th>Bot</th><th>On</th><th>Session</th></tr>\n",
        );
        for d in now {
            out.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                link(&d.bot),
                link(&d.on),
                session(&d.bot, &d.run),
            ));
        }
        out.push_str("</table>\n");
    }
    let mut past: Vec<_> = declarations.iter().filter(|d| !d.live).collect();
    past.sort_by_key(|declaration| std::cmp::Reverse(declaration.at));
    if !past.is_empty() {
        out.push_str(
            "<h3>Past runs that declared it</h3>\n<table id=\"working-on-past\">\n\
             <tr><th>Day</th><th>Bot</th><th>On</th><th>Session</th></tr>\n",
        );
        for d in past {
            let day = d.at.map_or(String::new(), &day_of);
            out.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                escape(&day),
                link(&d.bot),
                link(&d.on),
                session(&d.bot, &d.run),
            ));
        }
        out.push_str("</table>\n");
    }
    if !unread.is_empty() {
        out.push_str(
            "<p id=\"working-on-incomplete\">The history of some bot's declarations could \
             not be read whole, so this list may be missing runs.</p>\n",
        );
    }
    out
}

/// The mailbox this bot owns, and the mail sitting in it.
///
/// **This read takes no delivery.** `list_mailboxes` and `scan_messages` move
/// nothing and mark nothing, which is what lets a window watch the mail rail
/// without changing it. The delivery verbs are not reachable from here and must
/// not become so: a page that marked a message read would take it out of the
/// waiting state its real consumer has never seen it in.
async fn mailbox_section(mail: &jojobot_query_api::MailHandle, bot: &EntityId) -> String {
    let boxes = match mail.boxes(&jojobot_domain::actor::Actor::Operator).await {
        Ok(boxes) => boxes,
        Err(err) => return blind("Mailbox", "the mail rail", &err.to_string()),
    };
    let owned: Vec<_> = boxes
        .into_iter()
        .filter(|box_| &box_.owner == bot)
        .collect();
    if owned.is_empty() {
        return "<h2>Mailbox</h2>\n<p>This bot owns no mailbox.</p>\n".to_string();
    }

    let mut out = String::new();
    for box_ in owned {
        out.push_str(&format!(
            "<h2>Mailbox {}</h2>\n<p>{} new, {} read, {} processed",
            escape(box_.name.as_str()),
            box_.counts.new,
            box_.counts.read,
            box_.counts.processed,
        ));
        if !box_.quarantined.is_empty() {
            // Invisible to every other verb, so this is the only place its
            // existence is stated at all.
            out.push_str(&format!(
                ", and {} jojobot cannot read",
                box_.quarantined.len()
            ));
        }
        out.push_str(".</p>\n");

        let operator = jojobot_domain::actor::Actor::Operator;
        let mut mail = match mail.messages(&operator, Some(&box_.name)).await {
            Ok(read) => read.messages,
            Err(err) => return blind("Mailbox", "the mail rail", &err.to_string()),
        };
        // **The newest first**, and the message's id breaks a tie so two
        // readings of one page agree.
        mail.sort_by(|a, b| {
            b.sent_at
                .cmp(&a.sent_at)
                .then_with(|| b.id.as_str().cmp(a.id.as_str()))
        });

        if mail.is_empty() {
            out.push_str("<p>Nothing has been left here.</p>\n");
            continue;
        }
        let left = mail.len().saturating_sub(MAIL_SHOWN);
        mail.truncate(MAIL_SHOWN);
        out.push_str(
            "<table id=\"mailbox\">\n<tr><th>Id</th><th>State</th><th>From</th><th>About</th>\
             <th>Sent</th><th>Outcome</th></tr>\n",
        );
        for message in mail {
            out.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n\
                 <tr><td colspan=\"6\">{}</td></tr>\n",
                escape(message.id.as_str()),
                escape(message.state.as_token()),
                escape(&message.sender),
                escape(message.subject.as_deref().unwrap_or("")),
                escape(&message.sent_at.to_string()),
                escape(message.notes.as_deref().unwrap_or("")),
                block(&message.body),
            ));
        }
        out.push_str("</table>\n");
        if left > 0 {
            out.push_str(&left_out_line(
                "mailbox-left-out",
                left,
                "older messages are",
                "`search` with include_mail reads them, whatever their state.",
            ));
        }
    }
    out
}

/// **The operator's mailbox, and the mail in it, with the two actions.**
///
/// **This read moves nothing.** It is a GET, so a prefetch of the page must not
/// mark mail seen. A new message shows its row, an Open button and a
/// mark-processed form, and no body, because a body shown here would be a
/// message read while it still says new. Opening is a POST that takes delivery
/// of that one message; marking it processed is a POST too, and it works from
/// `new` or `read`. A read or processed message shows its body.
///
/// **Only while the allowlist admits exactly one person.** A session carries no
/// subject, so with any other number of people admitted, anyone who logs in
/// would read the operator's mail; the section says so instead.
async fn operators_mailbox_section(
    state: &PageState,
    mail: &jojobot_query_api::MailHandle,
    operator: &EntityId,
) -> String {
    if !state.admits_exactly_one_person {
        return format!(
            "<h2>Mailbox</h2>\n<p id=\"mailbox-withheld\">{}</p>\n",
            escape(crate::mail::WITHHELD)
        );
    }
    let held = match crate::mail::operators_box(mail, operator).await {
        crate::mail::OperatorsBox::The(held) => held,
        crate::mail::OperatorsBox::None => {
            return "<h2>Mailbox</h2>\n<p>Nobody has written to this person yet.</p>\n".to_string();
        }
        // **Damage, said and not picked from**: the verbs refuse it the same way.
        crate::mail::OperatorsBox::Several(names) => {
            return format!(
                "<h2>Mailbox</h2>\n<p id=\"mailbox-damaged\">{}</p>\n",
                escape(&jojobot_query_api::words::operator_owns_several_boxes(
                    &names
                ))
            );
        }
        crate::mail::OperatorsBox::Unreadable => {
            return blind("Mailbox", "the mail rail", "the board could not be read");
        }
    };
    let operator = jojobot_domain::actor::Actor::Operator;
    let mut mail = match mail.messages(&operator, Some(&held.name)).await {
        Ok(read) => read.messages,
        Err(err) => return blind("Mailbox", "the mail rail", &err.to_string()),
    };
    mail.sort_by_key(|message| message.sent_at);

    let mut out = format!(
        "<h2>Mailbox {}</h2>\n<p>{} new, {} read, {} processed",
        escape(held.name.as_str()),
        held.counts.new,
        held.counts.read,
        held.counts.processed,
    );
    if !held.quarantined.is_empty() {
        out.push_str(&format!(
            ", and {} jojobot cannot read",
            held.quarantined.len()
        ));
    }
    out.push_str(".</p>\n");
    if mail.is_empty() {
        out.push_str("<p>Nothing has been left here.</p>\n");
        return out;
    }
    out.push_str(
        "<table id=\"mailbox\">\n<tr><th>Id</th><th>State</th><th>From</th><th>About</th>\
         <th>Sent</th><th>Outcome</th><th></th></tr>\n",
    );
    for message in mail {
        let state_token = message.state.as_token();
        let open_form = format!(
            "<form method=\"post\" action=\"/ui/mail/open\">\
             <input type=\"hidden\" name=\"id\" value=\"{}\">\
             <button type=\"submit\">Open</button></form>",
            escape(message.id.as_str()),
        );
        let mark_form = format!(
            "<form method=\"post\" action=\"/ui/mail/processed\">\
             <input type=\"hidden\" name=\"id\" value=\"{}\">\
             <input type=\"text\" name=\"note\" placeholder=\"note (optional)\">\
             <button type=\"submit\">Mark processed</button></form>",
            escape(message.id.as_str()),
        );
        // **Only Open sets `read`**, so a message can be finished from `new`
        // without its body ever having been shown.
        let action = match state_token {
            "new" => format!("{open_form}{mark_form}"),
            "read" => mark_form,
            _ => String::new(),
        };
        // **A message its sender replaced says so and names the replacement**, so
        // the operator reads the correction and knows the mistake for what it is.
        // It keeps its row and its state. It has no button: a superseded message is
        // final, so marking it processed would write nothing.
        let state_cell = match &message.superseded_by {
            Some(by) => format!(
                "<td data-replaced-by=\"{}\">{}, replaced by {}</td>",
                escape(by.as_str()),
                escape(state_token),
                escape(by.as_str()),
            ),
            None => format!("<td>{}</td>", escape(state_token)),
        };
        out.push_str(&format!(
            "<tr><td>{}</td>{}<td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            escape(message.id.as_str()),
            state_cell,
            escape(&message.sender),
            escape(message.subject.as_deref().unwrap_or("")),
            escape(&message.sent_at.to_string()),
            escape(message.notes.as_deref().unwrap_or("")),
            action,
        ));
        if state_token != "new" {
            out.push_str(&format!(
                "<tr><td colspan=\"7\">{}</td></tr>\n",
                block(&message.body)
            ));
        }
    }
    out.push_str("</table>\n");
    out
}

/// **One run's row of the runs table.** The row is an anchor, so a page that names
/// the run can link to it (the past runs on a piece of work's page do).
fn run_row(run: &jojobot_domain::log::sessions::Summary) -> String {
    let name = run.sid.as_deref().unwrap_or("");
    format!(
        "<tr id=\"session-{}\"><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
        escape(name),
        escape(name),
        escape(run.state.as_token()),
        escape(&run.focus),
        escape(&run.started_at.to_string()),
        run.entry_count,
    )
}

/// **A run whose imported record could not be read, named with why.** It shows no
/// moment and no beat count, because the cells that held them are damaged (rule 130).
fn unreadable_row(run: &jojobot_domain::log::sessions::Unreadable) -> String {
    format!(
        "<tr><td>{}</td><td>unreadable</td><td></td><td>unreadable: {}</td><td></td></tr>\n",
        escape(&run.run.0),
        escape(&run.why),
    )
}

/// Every run of this bot, newest first, each with the chronology it wrote.
///
/// This is a read: it begins nothing, closes nothing and sweeps
/// nothing. Booting is what starts a run, and this page is not a boot.
fn sessions_section(now: &Moment, bot: &EntityId) -> String {
    let read = match runs_of(now, &Actor::Operator, bot, RUNS_SHOWN) {
        Ok(read) => read,
        Err(RunsFailed::Unreadable(error)) => {
            return blind("Runs", "the session records", &error.to_string());
        }
        Err(RunsFailed::NotYours) => {
            return blind(
                "Runs",
                "the session records",
                "the operator may not read them",
            );
        }
    };
    let runs = read.summaries;
    if runs.is_empty() && read.unreadable.is_empty() {
        return "<h2>Runs</h2>\n<p>This bot has never run.</p>\n".to_string();
    }

    let mut out = String::from(
        "<h2>Runs</h2>\n<table id=\"sessions\">\n\
         <tr><th>Session</th><th>State</th><th>Working on</th><th>Started</th>\
         <th>Beats</th></tr>\n",
    );
    for run in &runs {
        out.push_str(&run_row(run));
    }
    for run in &read.unreadable {
        out.push_str(&unreadable_row(run));
    }
    out.push_str("</table>\n");

    // The chronology is the record of the run, so it is on the page rather
    // than a click away. A beat jojobot wrote is marked apart from one the
    // session wrote, because they are different kinds of evidence.
    for run in &read.chronologies {
        out.push_str(&format!(
            "<h3>Chronology of {}</h3>\n<table>\n<tr><th>When</th><th>Beat</th><th>Entry</th></tr>\n",
            escape(run.sid.as_deref().unwrap_or("")),
        ));
        for entry in &run.entries {
            out.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                escape(&entry.at.to_string()),
                escape(entry.beat.as_deref().unwrap_or("")),
                block(&entry.text),
            ));
        }
        out.push_str("</table>\n");
    }
    let with_beats = runs.iter().filter(|run| run.entry_count > 0).count();
    if with_beats > RUNS_SHOWN {
        out.push_str(&left_out_line(
            "sessions-left-out",
            with_beats - RUNS_SHOWN,
            "older chronologies are",
            "`recall` with kind session and prose reads them.",
        ));
    }
    out
}

/// A block somebody wrote — whole, and folded to its opening when it is long.
///
/// **Nothing of a block it writes is left out.** The full text is inside the
/// element, on this page: a window for reading your own instance that dropped
/// the end of a record would be the wrong tool, and the fold is about scanning
/// a page rather than about what it carries. So there is no marker saying where
/// to get the rest — the rest is here. Which records a section writes out at
/// all is a different question, and a section that leaves some out says so.
///
/// **The opening and the size are jojobot's existing answers, not new ones.**
/// `BODY_DIGEST` is the strategy every other surface uses for the opening of a
/// body it is not shipping up front, and the byte count beside it is what
/// `body_bytes` carries. A second convention invented in a rendering pass would
/// be a second answer to how much of a body is enough to recognize it by.
fn block(text: &str) -> String {
    let digest = text::BODY_DIGEST.render(text);
    // The ellipsis is what the strategy appends when it cuts — and it is also a
    // character people type, so on its own it folds a one-line message that
    // trails off, with nothing behind the fold. The strategy hands back a
    // string and no cut flag, so the other half of the question is asked of the
    // budget it cut against: below that, it cannot have cut, and the ellipsis
    // is the writer's own.
    if !digest.ends_with('…') || text.chars().count() <= text::BODY_DIGEST.budget {
        return format!("<pre>{}</pre>", escape(text));
    }
    shell::fold(
        &format!("{} ({} bytes)", escape(&digest), text.len()),
        &format!("<pre>{}</pre>", escape(text)),
    )
}

/// A section that could not be read.
///
/// **It says so rather than rendering as empty.** "Nothing is here" and
/// "jojobot could not look" are different claims, and the reader of this page
/// is reading it to debug the instance it serves: the first sends them to the
/// record, the second to the layer that would not answer. The store's own
/// words go to the log, not to the page: this text names jojobot's vocabulary,
/// never the storage product's furniture.
pub(crate) fn blind(heading: &str, what: &str, err: &str) -> String {
    tracing::warn!(error = %err, "the listing could not read {what}");
    format!(
        "<h2>{}</h2>\n<p id=\"{}\">jojobot could not read {}, so this section is missing \
         rather than empty.</p>\n",
        escape(heading),
        unreadable_id(what),
        escape(what),
    )
}

/// **The id a section that could not be read carries**, made from what was not
/// read: the same thing unread is the same id on every page, and a case pins
/// the id and not the sentence beside it.
fn unreadable_id(what: &str) -> String {
    let words: Vec<String> = what
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| word.to_ascii_lowercase())
        .collect();
    format!("unreadable-{}", words.join("-"))
}

/// The section a page shows when the writes behind a key cannot be read. **The
/// heading goes in unescaped**: [`blind`] escapes it, once.
fn blind_history(key: &str, err: &str) -> String {
    blind(&format!("Writes of {key}"), "the writes behind a key", err)
}

/// The path as links, one per ancestor, so any level is a click away.
fn trail(handles: &[EntityId]) -> String {
    let mut out = String::from("<p><a href=\"/\">/</a>");
    let mut so_far = String::from("/");
    for handle in handles {
        so_far.push_str(handle.as_str());
        so_far.push('/');
        out.push_str(&format!(
            "<a href=\"{}\">{}/</a>",
            escape(&so_far),
            escape(handle.as_str())
        ));
    }
    out.push_str("</p>\n");
    out
}

/// What the record itself says about this entity, beyond the facts on it.
fn about(entity: &Entity) -> String {
    let mut rows = format!(
        "<tr><td>name</td><td>{}</td></tr>\n<tr><td>kind</td><td>{}</td></tr>\n\
         <tr><td>source</td><td>{}</td></tr>\n",
        escape(&entity.name),
        escape(entity.kind.as_token()),
        escape(&entity.source),
    );
    if !entity.aliases.is_empty() {
        rows.push_str(&format!(
            "<tr><td>also called</td><td>{}</td></tr>\n",
            escape(&entity.aliases.join(", "))
        ));
    }
    if let Some(crm) = &entity.crm {
        rows.push_str(&format!("<tr><td>crm</td><td>{}</td></tr>\n", escape(crm)));
    }
    format!("<table>\n{rows}</table>\n")
}

/// **What the thing IS: one value per key, the newest write.**
///
/// A thing gets described a piece at a time, so this is the map every type
/// question is asked of — not a per-record scattering the reader has to merge
/// in their head.
///
/// **Asked of the store rather than folded from the records this page already
/// read**, because those two answers differ: a record has projected away which
/// of its writes was the newest on the thing and which key was taken off it, so
/// a page folding them for itself would show a value the store does not hold
/// and a key it has dropped.
///
/// **The heading stands even when there is nothing under it.** A section that
/// vanished would leave a reader unable to tell a thing with no fields from a
/// page that does not show them, which is the very confusion this section
/// exists to end.
fn fields_section(
    folded: &BTreeMap<String, String>,
    ages: &FieldAges,
    backing: &BTreeMap<String, FieldBacking>,
    facts: &[Fact],
    entity: &EntityId,
    canonical: &str,
) -> String {
    if folded.is_empty() {
        return "<h2>Fields</h2>\n<p>Nothing is recorded on this.</p>\n".to_string();
    }
    // **The newest write first, and a key with no moment after every key that
    // has one**: absence is the store's answer where no moment was observed, and
    // it is not turned into a day here. Ties fall to the key's name, so two
    // readings of one page agree.
    let mut keys: Vec<(&String, &String)> = folded.iter().collect();
    keys.sort_by(|(a, _), (b, _)| {
        ages.keys
            .get(*b)
            .cmp(&ages.keys.get(*a))
            .then_with(|| a.cmp(b))
    });
    let left = keys.len().saturating_sub(FIELDS_SHOWN);
    let mut out = String::from("<h2>Fields</h2>\n<table id=\"fields\">\n");
    for (key, value) in keys.into_iter().take(FIELDS_SHOWN) {
        // **The key is a link to its own writes.** What a key holds now is one
        // answer and how it got there is the other, and a page that showed
        // only the first is a page where the second cannot be asked for.
        out.push_str(&format!(
            "<tr><td><a href=\"{}?history={}\">{}</a></td><td>{}{}</td></tr>\n",
            escape(canonical),
            encode_component(key),
            escape(key),
            escape(value),
            how_known(facts, backing, key),
        ));
    }
    out.push_str("</table>\n");
    if left > 0 {
        out.push_str(&left_out_line(
            "fields-left-out",
            left,
            "older keys are",
            &format!(
                "`recall` on {} reads every key this holds.",
                escape(entity.as_str())
            ),
        ));
    }
    out
}

/// **How many neighbours each direction lists before it says how many it left
/// out.** The page never lists a hub's every link.
const AROUND_SHOWN: usize = 6;

/// **What is around a thing**: its parent, what it points at and what points at
/// it, each a link to that page. Neighbours are the ones the graph walk reaches
/// along an edge, one hop each way, through the same walk `recall` answers with
/// and with no asker. A link whose every claim was taken back says so beside the
/// name instead of vanishing.
fn around_section(
    thing: &Thing<'_>,
    facts: &[Fact],
    by_id: &HashMap<&EntityId, &Entity>,
) -> String {
    let link = |other: &Entity| {
        format!(
            "<a href=\"{}\">{}</a>",
            escape(&tree::canonical_path(other, by_id)),
            escape(other.id.as_str())
        )
    };
    let parent = thing
        .row
        .parent
        .as_ref()
        .and_then(|parent| by_id.get(parent).copied())
        .map_or("—".to_string(), link);
    let mut rows = format!("<tr><td>parent</td><td>{parent}</td></tr>\n");
    let mut damaged = Damaged::new();
    for (label, direction) in [
        ("points at", graph::Direction::Out),
        ("pointed at by", graph::Direction::In),
    ] {
        let follow = graph::Follow {
            direction: Some(direction),
            ..graph::Follow::hop()
        };
        let claims: Vec<&Fact> = facts.iter().collect();
        let mut met = BTreeSet::from([thing.object.clone()]);
        let mut reached = Vec::new();
        for (via, other) in thing.neighbours(&claims, &follow, &mut damaged) {
            match other.kept_by(&follow) {
                Ok(Reached::Kept) if met.insert(other.object.clone()) => {
                    reached.push((via.retracted, other.row));
                }
                Ok(_) => {}
                Err(damage) => damaged.extend(damage.named_from(other.row.id)),
            }
        }
        let shown: Vec<String> = reached
            .iter()
            .take(AROUND_SHOWN)
            .map(|(taken_back, other)| {
                format!(
                    "{}{}",
                    link(other),
                    if *taken_back { " (taken back)" } else { "" }
                )
            })
            .collect();
        let left = reached.len().saturating_sub(AROUND_SHOWN);
        let cell = if shown.is_empty() {
            "—".to_string()
        } else {
            let more = if left > 0 {
                format!(" · {left} more")
            } else {
                String::new()
            };
            format!("{}{more}", shown.join(" · "))
        };
        rows.push_str(&format!("<tr><td>{label}</td><td>{cell}</td></tr>\n"));
    }
    if !damaged.is_empty() {
        let named: Vec<_> = damaged.keys().map(|id| escape(id.as_str())).collect();
        rows.push_str(&format!(
            "<tr><td>cannot be read</td><td>{}</td></tr>\n",
            named.join(" · ")
        ));
    }
    format!("<h2>Around</h2>\n<table id=\"around\">\n{rows}</table>\n")
}

/// **How a key's value is known, behind a ▸**: said, read or worked out, the day
/// of the write holding it and whether it is settled. The write is the one the
/// domain's backing names, which is the one the fold took the value from. A key
/// the backing names no write for (a summing key, or a value the build
/// computes) says nothing rather than guess.
fn how_known(facts: &[Fact], backing: &BTreeMap<String, FieldBacking>, key: &str) -> String {
    let Some(held) = backing.get(key) else {
        return String::new();
    };
    let Some(write) = facts.iter().find(|fact| fact.id == held.fact) else {
        return String::new();
    };
    let how = match held.provenance {
        jojobot_domain::memory::Provenance::Testimony => "said".to_string(),
        jojobot_domain::memory::Provenance::Observation => {
            match write.fields.get(jojobot_domain::memory::READ_FROM) {
                Some(system) if !system.trim().is_empty() => {
                    format!("read from {}", escape(system.trim()))
                }
                _ => "read".to_string(),
            }
        }
        jojobot_domain::memory::Provenance::Inference => "worked out".to_string(),
    };
    shell::fold(
        "",
        &format!(
            "<small>{how} · {} · {}</small>",
            escape(&write.recorded_at.to_string()),
            escape(held.standing.as_token()),
        ),
    )
}

/// **What this view answers**: the view, run, by the one function that runs a view for a page.
/// The page text of why not when it has no answer.
///
/// ⛔️ **It writes nothing and takes no delivery.** Looking at a view cannot move a message, mark
/// anything read, or open a session. It reaches everything unowned and nothing owned.
pub(crate) fn answer_named_view<'m>(
    state: &PageState,
    now: &'m Moment,
    handle: &str,
    sent: &BTreeMap<String, String>,
) -> Result<Answered<'m>, String> {
    const HEADING: &str = "What this view answers";
    let unread = |error: MemoryError| blind(HEADING, "the records it selects", &error.to_string());
    let answer = run_view(now, &EntityId(handle.into()), sent, &state.clock).map_err(unread)?;
    let form = inputs_form(&answer.inputs, sent, &now.rows().map_err(unread)?);
    let (picked, dropped) = match answer.outcome {
        ViewOutcome::NeedsInputs => {
            return Err(format!(
                "<h2>{HEADING}</h2>\n{form}<p>Fill in the inputs above to ask this view.</p>\n"
            ));
        }
        ViewOutcome::Refused(words) => {
            return Err(format!(
                "<h2>{HEADING}</h2>\n{form}<p>This view cannot be run: {}</p>\n",
                escape(&words)
            ));
        }
        ViewOutcome::Unreadable(error) => return Err(unread(error)),
        ViewOutcome::Answered(picked, dropped) => (picked, dropped),
    };
    let unread = |error: MemoryError| blind(HEADING, "the records it selects", &error.to_string());
    let damaged = picked
        .unreadable
        .keys()
        .map(|thing| thing.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let not_read = match picked.unreadable.len() {
        0 => String::new(),
        count => left_out_line(
            "unreadable-things",
            count,
            "things that could not be read are",
            &escape(&damaged),
        ),
    };
    let omitted = left_out_lines(&dropped, answer.ready) + &not_read;
    let shown = |object| {
        let thing = now.one_of(object)?;
        let mut holds = thing.fields()?;
        holds.retain(|key, _| !review::is_bookkeeping_key(key));
        Ok(Found { holds, thing })
    };
    let found = picked
        .things
        .iter()
        .map(shown)
        .collect::<Result<_, _>>()
        .map_err(unread)?;
    Ok(Answered {
        form,
        found,
        omitted,
        unread: not_read,
        shown: answer.shown,
    })
}

/// **A view, run**: what it found, and what the page around the answer needs.
/// The page of a view renders it as a table; the org chart folds it into a tree.
pub(crate) struct Answered<'m> {
    form: String,
    pub(crate) found: Vec<Found<'m>>,
    /// What the view left out and what it could not read, as the lines a page ends with.
    pub(crate) omitted: String,
    /// What of that could not be read, for a box that counts what was found.
    pub(crate) unread: String,
    /// The keys the view shows.
    shown: Vec<String>,
}

/// A thing a view found, and what it holds.
pub(crate) struct Found<'m> {
    pub(crate) thing: Thing<'m>,
    pub(crate) holds: BTreeMap<String, String>,
}

fn answer_table(answer: &Answered<'_>, by_id: &HashMap<&EntityId, &Entity>) -> String {
    let Answered {
        form,
        found,
        omitted,
        shown,
        ..
    } = answer;
    if found.is_empty() {
        return format!(
            "<h2>What this view answers</h2>\n{form}\
             <p>This view matches nothing today. The question is a good one; \
             nothing here answers it.</p>\n{omitted}"
        );
    }
    // **The keys the view says it shows**, a column each, as `recall` narrows an
    // object's fields to them. A key an object does not hold is an empty cell.
    let mut out = format!(
        "<h2>What this view answers</h2>\n{form}<table id=\"answer\">\n\
         <tr><th>Name</th><th>Called</th>"
    );
    for key in shown {
        out.push_str(&format!("<th>{}</th>", escape(key)));
    }
    // **A view that lists lists adds what a list read says of its ticks**, the
    // two values `recall` gives the same lists.
    let lists = found.iter().any(|found| found.thing.is(EntityKind::LIST));
    if lists {
        out.push_str("<th>Ticked</th><th>Last ticked</th>");
    }
    out.push_str("</tr>\n");
    for Found { thing, holds } in found {
        let held = shown
            .iter()
            .map(|key| escape(holds.get(key).map_or("", String::as_str)));
        let mut cells: Vec<String> = held.collect();
        if lists {
            cells.extend(tick_cells(thing, holds));
        }
        out.push_str(&row_with(&thing.row, by_id, &cells));
    }
    out.push_str("</table>\n");
    out.push_str(omitted);
    out
}

/// What the ticks of a list come to, and the day of the last one. A list whose records cannot be
/// read says so in both cells, where a list nobody ticked leaves them empty.
fn tick_cells(thing: &Thing<'_>, holds: &BTreeMap<String, String>) -> [String; 2] {
    if !thing.is(EntityKind::LIST) {
        return Default::default();
    }
    match thing.claims() {
        Ok(claims) => {
            let ticks = TickRead::of(&claims, entries::Setting::of(holds));
            [
                escape(&ticks.ticked_in_words()),
                escape(&ticks.last_ticked_day()),
            ]
        }
        Err(error) => {
            tracing::warn!(%error, list = %thing.row.id, "the ticks of a list could not be read");
            [
                "unreadable: load the page again; if it stays, the server log names this list"
                    .into(),
                "unreadable".into(),
            ]
        }
    }
}

/// **The lines a view's page ends with when its questions left things out**, one
/// for what is owed and one for what is ready. The count and the call that lists
/// what was left out are the ones `recall` serves, built by the same functions.
fn left_out_lines(dropped: &Dropped, ask: Option<readiness::Ask>) -> String {
    let mut out = String::new();
    let because = left_out::overdue_excluded_because(&dropped.owes_nothing);
    if let Some(note) = because {
        let reasons = note["reasons"].as_object().expect("reasons are an object");
        let total: u64 = reasons
            .values()
            .map(|reason| reason["count"].as_u64().unwrap_or(0))
            .sum();
        let by_reason: Vec<String> = reasons
            .iter()
            .map(|(why, reason)| format!("{why} {}", reason["count"]))
            .collect();
        out.push_str(&left_out_line(
            "left-out-owed",
            usize::try_from(total).unwrap_or(usize::MAX),
            "things",
            &format!(
                "By reason: {}. {}",
                escape(&by_reason.join(", ")),
                escape(note["how_to_read"].as_str().unwrap_or_default())
            ),
        ));
    }
    if let Some(note) = left_out::ready_left_out(dropped.not_ready, ask) {
        out.push_str(&left_out_line(
            "left-out-ready",
            usize::try_from(note["count"].as_u64().unwrap_or(0)).unwrap_or(usize::MAX),
            "pieces of work",
            &escape(note["how_to_read"].as_str().unwrap_or_default()),
        ));
    }
    out
}

/// **The form a view's inputs make**: one labelled field to an input, named as the
/// input is named, and typed as it is: a handle is text offering the things of that
/// kind, a day is a date (kept as text when the URL holds a relative day, which a
/// date field cannot show), a number is a number, and words are text. A field is
/// required when its input is, and holds what the URL sent. Nothing for a view that
/// takes no inputs.
fn inputs_form(
    declared: &[view_inputs::InputDecl],
    sent: &BTreeMap<String, String>,
    known: &[Entity],
) -> String {
    if declared.is_empty() {
        return String::new();
    }
    let mut out = String::from("<form id=\"inputs\" method=\"get\" action=\"\">\n");
    for input in declared {
        let value = sent.get(&input.name).map_or("", String::as_str);
        let (kind, spelled, list) = match &input.ty {
            view_inputs::InputType::Kind(kind) => {
                let id = format!("inputs-{}", input.name);
                let mut options: Vec<&str> = known
                    .iter()
                    .filter(|entity| entity.id.kind().is_some_and(|k| k.as_token() == kind))
                    .map(|entity| entity.id.as_str())
                    .collect();
                options.sort_unstable();
                let options: String = options
                    .iter()
                    .map(|handle| format!("<option value=\"{}\">", escape(handle)))
                    .collect();
                (
                    "text",
                    format!("a {} (kind:slug)", escape(kind)),
                    Some((id, options)),
                )
            }
            view_inputs::InputType::Handle => ("text", "a handle (kind:slug)".to_string(), None),
            view_inputs::InputType::Date => (
                if value.is_empty() || value.parse::<jiff::civil::Date>().is_ok() {
                    "date"
                } else {
                    "text"
                },
                "a day".to_string(),
                None,
            ),
            view_inputs::InputType::Number => ("number", "a number".to_string(), None),
            view_inputs::InputType::Text => ("text", "words".to_string(), None),
        };
        out.push_str(&format!(
            "<p><label>{name} <small>({spelled}{optional})</small> <input type=\"{kind}\" \
             name=\"{name}\"{required}{step}{list_attr} value=\"{value}\"></label>{datalist}</p>\n",
            name = escape(&input.name),
            optional = if input.optional { ", optional" } else { "" },
            required = if input.optional || input.default.is_some() {
                ""
            } else {
                " required"
            },
            step = if kind == "number" {
                " step=\"any\""
            } else {
                ""
            },
            list_attr = list
                .as_ref()
                .map_or(String::new(), |(id, _)| format!(" list=\"{id}\"")),
            value = escape(value),
            datalist = list.as_ref().map_or(String::new(), |(id, options)| format!(
                "<datalist id=\"{id}\">{options}</datalist>"
            )),
        ));
    }
    out.push_str("<p><button type=\"submit\">Ask</button></p>\n</form>\n");
    out
}

/// **The writes behind one key, oldest first** — what the fold above projects
/// away.
///
/// **Absent unless a key was asked for.** Every page carrying an empty history
/// block would be a section a reader learns to skip, and the fold is the answer
/// nearly every time: this is the one-in-a-hundred read, and it is one click
/// from the value it explains.
///
/// **Nothing here writes.** It is a read of the same substrate the fold comes
/// from, so looking at the operator's own page cannot move a message, mark
/// anything read, or start a session.
fn history_section(thing: &Thing<'_>, key: Option<&str>) -> String {
    let key = match key.map(str::trim) {
        None | Some("") => return String::new(),
        Some(key) => key,
    };
    let writes = match thing.key_writes(key) {
        Ok(writes) => writes,
        Err(error) => return blind_history(key, &error.to_string()),
    };
    if writes.is_empty() {
        return format!(
            "<h2>Writes of {}</h2>\n<p>Nothing has been written under this key.</p>\n",
            escape(key)
        );
    }
    // **The last column is headed as the facts table heads the same axis.**
    // It carries the record's status, and "Standing" is spent one section down
    // on settled/open: one word over two axes on one page reads as either a
    // write that can be settled or a standing that can be retracted.
    let mut out = format!(
        "<h2>Writes of {}</h2>\n<table id=\"history\">\n\
         <tr><th>Value</th><th>When</th><th>Record</th><th>State</th></tr>\n",
        escape(key)
    );
    for write in &writes {
        out.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            // **A clear is a write, and it says so rather than rendering
            // blank.** An empty cell reads as a value somebody wrote.
            match &write.value {
                Some(value) => escape(value),
                None => "<em>taken off</em>".to_string(),
            },
            escape(&write.recorded_at.to_string()),
            escape(&write.fact.to_string()),
            escape(write.status.as_token()),
        ));
    }
    out.push_str("</table>\n");
    out
}

/// The facts held at this node.
///
/// **Every claim arrives with what qualifies it.** Who backs it and how settled
/// it is are what tell a claim from a hypothesis, so they are columns rather
/// than something a reader has to go and ask for.
fn facts_table(
    facts: &[Fact],
    by_id: &HashMap<&EntityId, &Entity>,
    working_on_stale: bool,
) -> String {
    if facts.is_empty() {
        return "<h2>Facts</h2>\n<p>Nothing is recorded here.</p>\n".to_string();
    }

    let mut out = String::from(
        "<h2>Facts</h2>\n<table>\n<tr><th>Claim</th><th>Backed by</th><th>Standing</th>\
         <th>State</th><th>Date</th><th>Relation</th><th>Address</th></tr>\n",
    );
    for fact in facts {
        // **Content and details are read as one text for what is code**, so a
        // handle inside a fence that opens on the content line is not a link.
        let (in_content, in_details) = mention::followable_words(
            &kinds_held_by(by_id),
            &fact.content,
            fact.details.as_deref(),
        );
        let claim = match &fact.details {
            // **The claim leads and its details sit behind a ▸**, collapsed until the
            // reader opens them, so a page of records reads as a list of claims.
            Some(details) if !details.trim().is_empty() => format!(
                "{}{}",
                linkify_spans(&fact.content, in_content, by_id),
                shell::fold(
                    "",
                    &format!(
                        "<small>{}</small>",
                        line_breaks(&linkify_spans(details, in_details, by_id))
                    )
                )
            ),
            _ => linkify_spans(&fact.content, in_content, by_id),
        };
        out.push_str(&format!(
            "<tr><td>{claim}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td>\
             <td>{}</td></tr>\n",
            escape(fact.provenance.as_token()),
            escape(fact.standing.as_token()),
            escape(fact.status.as_token()),
            escape(&fact.recorded_at.to_string()),
            relation(fact, by_id),
            escape(&fact.address().to_string()),
        ));
        out.push_str(&record_fields(fact, working_on_stale));
    }
    out.push_str("</table>\n");
    out
}

/// **The keys this one record carries**, on lines of their own under it: its own
/// fields, then what it set on its thing.
///
/// Not an eighth column. The seven columns are each one value and each present
/// on every row; a record's keys are a map of any size and are on few rows, so a
/// column would be empty almost everywhere and would push the address out of a
/// readable width when it was not. A line under the row keeps the columns
/// meaning what they say and puts the keys where the record is.
///
/// **Two lines, as every served read splits them.** A key the record set on its
/// thing is a property of the thing, and a key it kept as its own is a label on
/// this claim; one line for both let a reader take a label for a property.
///
/// Nothing for a record carrying no key, which is most of them, and no line for
/// a bag that holds none.
fn record_fields(fact: &Fact, working_on_stale: bool) -> String {
    let mut own: Vec<String> = Vec::new();
    let mut set: Vec<String> = Vec::new();
    for (key, value) in &fact.fields {
        let mut pair = format!("{} = {}", escape(key), escape(value));
        // **A `working_on` whose session is gone is marked as `recall` marks it**,
        // so the value a record still carries as history is not read as what the
        // bot is doing now.
        if working_on_stale
            && key == jojobot_domain::memory::kinds::WORKING_ON
            && fact.sets.contains(key)
        {
            pair.push_str(" (working_on_stale)");
        }
        if fact.sets.contains(key) {
            set.push(pair);
        } else {
            own.push(pair);
        }
    }
    let line = |class: &str, label: &str, pairs: &[String]| {
        if pairs.is_empty() {
            return String::new();
        }
        format!(
            "<tr class=\"{class}\"><td colspan=\"7\"><small>{label}: {}</small></td></tr>\n",
            pairs.join(" · ")
        )
    };
    format!(
        "{}{}",
        line("fields", "fields", &own),
        line("sets", "sets", &set)
    )
}

/// Details may hold paragraph breaks, and HTML collapses a newline to a space.
/// Each break becomes a `<br>`, so a blank line between paragraphs reads as one;
/// a `\r` is dropped so a Windows break is one break and not two.
fn line_breaks(escaped: &str) -> String {
    escaped.replace('\r', "").replace('\n', "<br>\n")
}

/// **A mention in served text becomes a link to that thing's own page.**
///
/// The text a reader sees is unchanged — today's handle, exactly as
/// `mention::rendered` already resolved it — and a followable span becomes
/// an anchor. **The two shapes that cannot be followed stay exactly as
/// served, never as a dead link**: `mention::followable` is the one place
/// that tells them apart, so this never has to.
pub(crate) fn linkify(text: &str, by_id: &HashMap<&EntityId, &Entity>) -> String {
    linkify_spans(
        text,
        mention::followable(&kinds_held_by(by_id), text),
        by_id,
    )
}

/// **The kinds the things on a page wear**, which is every kind a mention on the
/// page can follow: a mention only becomes a link when `by_id` holds the thing it
/// names, so a kind no thing here wears links nothing.
fn kinds_held_by(by_id: &HashMap<&EntityId, &Entity>) -> jojobot_domain::memory::kinds::KindSet {
    jojobot_domain::memory::kinds::KindSet::new(
        by_id
            .values()
            .map(|entity| entity.kind.as_token().to_string())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(|token| (token, jojobot_domain::memory::types::Origin::Declared))
            .collect(),
    )
}

/// [`linkify`] over spans the caller already found, for text whose code is
/// decided beside other text.
fn linkify_spans(
    text: &str,
    spans: mention::Followed,
    by_id: &HashMap<&EntityId, &Entity>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cut = 0;
    for (span, handle) in spans {
        out.push_str(&escape(&text[cut..span.start]));
        let written = escape(&text[span.clone()]);
        match tree::followed(&handle, by_id) {
            Some(entity) => out.push_str(&format!(
                "<a href=\"{}\">{written}</a>",
                escape(&tree::canonical_path(entity, by_id)),
            )),
            // **Followable and not on this page's listing.** `by_id` is every
            // entity `list_entities` returned, so this is a read that raced a
            // deletion rather than a scope this page never carries — rare
            // enough that the safe fallback is the plain text, not a link
            // that might not resolve.
            None => out.push_str(&written),
        }
        cut = span.end;
    }
    out.push_str(&escape(&text[cut..]));
    out
}

/// The relation a fact draws, as a link to where that entity lives.
///
/// The shape is named beside the link, because the shape IS what the link
/// means — and `connection` in particular says a link is there and that how it
/// relates was not recorded, which is a different claim from any of the others.
fn relation(fact: &Fact, by_id: &HashMap<&EntityId, &Entity>) -> String {
    let Some(edge) = &fact.edge else {
        return String::new();
    };
    let shape = escape(edge.shape.as_token());
    match by_id.get(&edge.object).copied() {
        Some(object) => format!(
            "{shape} → <a href=\"{}\">{}</a>",
            escape(&tree::canonical_path(object, by_id)),
            escape(edge.object.as_str())
        ),
        // The object of an edge must exist to be written, so a miss here is a
        // record edited outside jojobot. Naming it beats a dead link.
        None => format!("{shape} → {} (not found)", escape(edge.object.as_str())),
    }
}

/// Nothing is filed at that path. Public, because the gate answers with it too:
/// a path that is not a handle path is missing whether or not anybody is
/// logged in.
pub fn not_found() -> Response {
    crate::refuse(
        StatusCode::NOT_FOUND,
        "No entity has that handle. Nothing is filed at this path.",
    )
}

pub(crate) fn unreadable(err: jojobot_domain::memory::MemoryError) -> Response {
    tracing::warn!(error = %err, "the listing could not read the store");
    crate::refuse(
        StatusCode::BAD_GATEWAY,
        "jojobot could not read its own store, so this page would be empty rather than accurate.",
    )
}

/// A page with a sentence on it — a refusal, or anything else with nothing to
/// list.
pub fn plain_page(title: &str, message: &str) -> String {
    shell::page(
        title,
        "",
        &format!("<h1>{}</h1>\n<p>{}</p>\n", escape(title), escape(message)),
    )
}

/// Escape text for HTML. Handles are validated to a narrow alphabet, but a
/// name, a fact and a piece of prose are free text a person wrote.
pub fn escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for character in raw.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

pub(crate) fn html(body: &str) -> Response {
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        body.to_string(),
    )
        .into_response()
}

/// Renderer access for the composition root's log-backed fixtures.
#[cfg(feature = "testing")]
pub mod testing {
    use super::*;

    pub fn how_known(
        facts: &[Fact],
        backing: &BTreeMap<String, FieldBacking>,
        key: &str,
    ) -> String {
        super::how_known(facts, backing, key)
    }
}

#[cfg(test)]
mod inputs_form_tests;
#[cfg(test)]
mod linkify_tests;
#[cfg(test)]
mod run_row_tests;

#[cfg(test)]
mod tests {

    /// **The blind heading escapes the key once.** `blind` escapes its heading,
    /// so a caller that escaped the key first showed `&amp;amp;`.
    #[test]
    fn a_blind_history_heading_shows_the_key_escaped_once() {
        let section = blind_history("a&b", "the store is down");
        assert!(section.contains("<h2>Writes of a&amp;b</h2>"), "{section}");
        assert!(!section.contains("amp;amp;"), "{section}");
    }

    use super::{blind_history, block, escape};

    /// **A fold is a promise that there is more behind it.** The long half is
    /// the positive the short half depends on: without it, a `block` that never
    /// folded anything would pass the second assertion alone.
    #[test]
    fn a_block_folds_only_when_the_digest_left_something_out() {
        let long = "counted the crates. ".repeat(20);
        let folded = block(&long);
        assert!(
            folded.starts_with("<details>"),
            "a block past the digest's budget folds: {folded}"
        );
        assert!(
            folded.contains(&long),
            "and the whole text is behind the fold: {folded}"
        );

        // An ellipsis somebody typed is not the strategy saying it cut.
        let trails_off = "well, that settles it…";
        assert_eq!(
            block(trails_off),
            format!("<pre>{trails_off}</pre>"),
            "a short block that trails off has nothing to hide"
        );
    }

    #[test]
    fn a_name_a_person_wrote_cannot_close_a_tag() {
        assert_eq!(
            escape("<script>alert(\"x\")</script>"),
            "&lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt;"
        );
        assert_eq!(escape("Ampersand & co"), "Ampersand &amp; co");
    }

    /// **Every name a view cannot give an input is a key the page reads for
    /// itself**, so a link carrying it reaches the page and never an input.
    /// **Paired**: a name that is not reserved reaches the inputs, so the list is
    /// the page's own keys and not every key.
    #[test]
    fn the_names_an_input_cannot_have_are_the_pages_own_keys() {
        use jojobot_domain::memory::view_inputs::RESERVED_NAMES;
        let read = |key: &str| {
            axum::extract::Query::<super::NodeQuery>::try_from_uri(
                &format!("/view:ready/?{key}=x").parse().expect("a uri"),
            )
            .expect("a query")
            .0
        };
        for reserved in RESERVED_NAMES {
            assert!(
                read(reserved).inputs.is_empty(),
                "{reserved} is reserved but the page does not take it for itself"
            );
        }
        assert_eq!(read("project").inputs.len(), 1);
        assert_eq!(read("history").history.as_deref(), Some("x"));
    }
}
