//! `recall` — The graph query: say the shape you want, and get that shape back.
//!
//! One verb, one file: its arguments, the description a caller reads,
//! and an entrypoint that chains the systems below it.
//!
//! **It answers with objects, always** — one when a handle was named, several
//! when a filter chose them. A verb whose answer changed shape with its
//! arguments would make every caller branch on which question they had asked.

pub(crate) mod descriptions;

use jojobot_domain::attention;

use super::*;
use crate::answer::compose::{Answer, Kind, Layer, Page, PageItem, Tier};
use crate::memory::left_out;
use crate::session::{session_declined, session_declined_for};
use jojobot_domain::log::claims::{Passes, Reads};
use jojobot_domain::memory::{entitlement, filter, graph, readiness};
use jojobot_domain::text;
use jojobot_query_api::Question;
use serde_json::Value;

/// One key filter of a `recall` — a key, and optionally the value it holds.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct KeyFilterArgs {
    /// The key, exactly as it is spelled where it was written. Matching is
    /// structural, so nothing has to have declared it.
    ///
    /// ⚠️ **Omit it to ask about the VALUE under any key at all** — *is this
    /// held as a value anywhere*, as opposed to sitting in a claim's prose.
    /// That is the question when you know what was recorded and not where it
    /// went. A filter naming neither a key nor a value asks nothing and comes
    /// back blocked.
    #[serde(default)]
    pub(crate) key: Option<String>,
    /// The value it must hold. **Omit it to ask only that the key is there** —
    /// a different question, and the one to ask when you want everything that
    /// records a thing rather than everything that records it one way.
    #[serde(default)]
    pub(crate) value: Option<String>,
    /// **How the value is compared**, and what a key was DECLARED to hold is
    /// what licenses it. `equals` is the default and needs no declaration.
    /// `before` and `after` need a type declaring the key a `date`; `less` and
    /// `greater` need one declaring it a `number`. Asking for an ordering a
    /// declaration does not license comes back blocked, rather than quietly
    /// answering the equality question instead.
    #[serde(default)]
    pub(crate) compare: Option<String>,
    /// **What this filter is asked OF**, and it is two different questions.
    ///
    /// `thing` is the default: what the object HOLDS — the newest write of the
    /// key, or the total when the key was declared a counter. *Which friends
    /// have eaten three or more donuts* is this one, and it finds the friend
    /// with three separate claims of one as readily as the friend with one
    /// claim of three.
    ///
    /// `record` asks about the occasions instead: an object comes back when a
    /// single claim of its answers every `record` filter, and it arrives
    /// carrying the claims that answered. *Which visits cost more than fifty*
    /// is this one — it is about what happened, not about what anybody holds
    /// now, and no folding can answer it.
    ///
    /// ⚠️ **A key a claim holds as one of its own `fields` is held by no thing.**
    /// It stays on that claim, so the default `thing` scope never finds it: ask for
    /// it with `scope: record`. A key sent in `sets` is held by the thing and is
    /// found by either scope.
    ///
    /// ⚠️ **The two scopes combine in one list, and every `record` filter must
    /// hold on the SAME claim** — they describe a single claim rather than a
    /// list of separate questions.
    #[serde(default)]
    pub(crate) scope: Option<String>,
}

/// **What a walk keeps of what it reaches**: key filters, or one expression.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Keeping {
    /// One expression over keys, asked of what each reached thing holds.
    Expression(String),
    /// Key filters, each with its own scope.
    Filters(Vec<KeyFilterArgs>),
}

/// **The order the answer comes back in**: one key and a direction.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct OrderArgs {
    /// The key the things are ordered by, as it is spelled where it was
    /// written. A key declared a date or a number orders as one, so 2 comes
    /// before 10; any other key orders as text, so 10 comes before 2, and the
    /// answer says so when the values would have parsed.
    pub(crate) key: String,
    /// `ascending` (the default; smallest first) or `descending`. Things that
    /// hold no such key come last in either direction.
    #[serde(default)]
    pub(crate) direction: Option<String>,
}

#[doc = descriptions::follow_args!()]
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct FollowArgs {
    /// Narrow to one shape (`location` · `membership` · `attendance` · `about`
    /// · `connection`). These are the same words a write takes and a read serves.
    /// Omit for **any** edge — "whatever it is connected to"
    /// — which is also what reaches a mention, a ref or a field link; naming a shape here
    /// reaches edges of that shape alone.
    #[serde(default)]
    pub(crate) shape: Option<String>,
    /// **A declared relation to walk instead of an edge.** A relation is a KEY
    /// that some type declared to hold a `reference`: the declaration says the
    /// value must be an entity of a named kind, and that is what makes the key
    /// walkable by its name. A value that is a handle is a link under any key;
    /// an unscoped walk reaches it either way.
    ///
    /// **Name the key, and use `direction` to say which way.** `out` follows
    /// the key off this object's own fields — from a pet, `owner` reaches the
    /// person. `in` reaches every record pointing here through that key — from
    /// that person, `owner` reaches the pets.
    ///
    /// ⚠️ **Inbound is scoped by the KEY and by nothing else.** It reaches
    /// every record using that key, whatever the record otherwise is: a repair
    /// record carrying `owner` comes back beside the pets. If you want one kind
    /// of thing, select it — `kind` plus a `fields` filter on the key — rather
    /// than walking.
    ///
    /// A key may be spelled like an edge shape. Pass one or the other, never
    /// both.
    #[serde(default)]
    pub(crate) relation: Option<String>,
    /// **Which end of the edge to leave by**, and it is two different
    /// questions. `out` (the default) follows the edges this object's own
    /// claims draw — from a guest, the party they are attending. `in` follows
    /// the edges other objects draw AT this one — from the party, its guests.
    #[serde(default)]
    pub(crate) direction: Option<String>,
    /// How many hops: 1 is the neighbours, 2 is the neighbours' neighbours.
    /// Defaults to 1; 1 to 5 are accepted, and 0 or more than 5 is refused.
    #[serde(default)]
    pub(crate) depth: Option<u32>,
    /// **What the walk keeps of what it reaches.** The same key filters the
    /// selection takes, `scope` and all, applied at every hop rather than to
    /// the roots — so "this person's pets" narrows to "this person's pets born
    /// before a date". Omit to keep everything. An object kept by a `record`
    /// filter arrives carrying the claims that answered; one kept by a filter
    /// asked of the thing arrives whole, because the fold answered and no
    /// claim had to. An object reached and not kept leaves the object that
    /// points at it marked as having edges nobody followed.
    ///
    /// **It also takes one expression**, the same line a call's `where` takes
    /// (see there): `status != done && owner = bot:gamma`. The expression is
    /// asked of what each reached thing holds now, and of nothing else: a
    /// `scope: record` sent beside it is refused. To keep what a walk reaches by
    /// one claim, send `keeping` as a list of key filters, each with
    /// `scope: record`.
    #[serde(default)]
    pub(crate) keeping: Option<Keeping>,
    /// **Keep only what FITS this type**, by name — the objects carrying EVERY
    /// key the type names, counted across everything recorded about each one.
    ///
    /// ⚠️ **This is a different question from `answers_type` on the call
    /// itself, and the difference is the whole point of having two words.**
    /// `answers_type` selects objects carrying SOME of a type's keys and
    /// reports which each one lacks — it is for finding things worth looking
    /// at, gaps included. `fits_type` keeps only the objects with no gaps. Use
    /// `answers_type` to ask *which of these are described like a pet, and what
    /// is missing*; use `fits_type` to ask *which of these ARE pets*.
    ///
    /// It narrows a walk for a reason a partial match could not: a walk
    /// travelling one of a type's own keys reaches things that answer the type
    /// by construction, so admitting partials would exclude nothing.
    #[serde(default)]
    pub(crate) fits_type: Option<String>,
}

/// Arguments to `recall`.
#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
pub struct RecallArgs {
    /// One entity, as `kind:slug` (a bare handle is read as a person).
    ///
    /// **A member of a numbered collection answers to `<collection>/<N>`**, as
    /// `topic:contract-ordinances/32`: the descendant holding the number N under the key the
    /// collection numbers by. A number nobody holds comes back blocked with the
    /// numbers that exist. A collection says `next_number`, the number its next
    /// member takes.
    ///
    /// **A list answers `entries`**: its entries in order, each with its
    /// `address`, its `text`, its `link` when the entry draws an edge, and its
    /// `state`. An entry whose edge points at a piece of work also carries
    /// `linked`: that work's `status`, `owner` and `ready`, with `blocked_by`
    /// beside it when it is not ready, read now from the work (the same verdict
    /// the `ready` view gives). The list never skips a blocked entry or promotes a
    /// ready one. **It also answers `ticked`, how far along it is by its own
    /// ticks**: `done` out of `of` on a checklist, `done` and `open` on a queue and
    /// `turns` on a rotation, with nothing for a list with no entry that is not dropped. **A list whose
    /// entries link work also answers `progress`**, one block: `done` out of `of` pieces of linked work, with `reads` saying it; work archived before it finished counts in neither. The read of one piece of
    /// work answers `progress` too, as an array: one such block for each list directly under it
    /// whose entries link work, each naming its `list`. **A list that sets `covers` (a day, or an ISO week) is a plan**
    /// and also answers `plan`: its `from` and `to` days, what falls `due` in
    /// them, what is `overdue` (fell due before `from` and is still owed, with
    /// `overdue_by_days` at `from`) and which of that work is `ready`, worked out
    /// at the read by the due and ready views' own passes and stored nowhere. A
    /// thing the plan could not read is left out of it and named under the plan's
    /// `unreadable`, so a plan without that key is complete. To carry an entry
    /// to another plan, `capture` it there with `derived_from` naming the old
    /// entry. When that plan does not exist, first `add_entity` with `kind: list`
    /// and `sets.covers` for its day or ISO week. The new entry reads
    /// `carried_from`, and the old entry reads `carried_to`; it
    /// stays as it was. It is the list's own read, so no `facts` are needed for it.
    ///
    /// **A named subject comes back** even when the filters below keep none of
    /// its claims: naming a handle asks for that object, and a filter asks
    /// which objects. **`overdue` and `unreviewed` also filter a named subject**.
    /// A handle naming nothing is blocked with nearest handles, never an empty answer.
    /// A missing `work:q-N` offers work holding number N first.
    /// A single subject read offers up to three `related` things that share its
    /// rare words and are not linked to it; link one with `capture` using an edge
    /// or a ref.
    #[serde(default)]
    pub(crate) subject: Option<String>,
    #[doc = descriptions::kind!()]
    #[serde(default)]
    pub(crate) kind: Option<String>,
    /// **Only the direct children of this entity**, as `kind:slug` (a bare
    /// handle is read as a person). One level, never a subtree. It combines with
    /// `kind`: `kind: "role"` with a bot as `parent` is that bot's roles, each
    /// with its holder, the moment of its last claim or renewal and its agent, in
    /// one read.
    #[serde(default)]
    pub(crate) parent: Option<String>,
    /// **Objects that answer this type**, by name. Matching is STRUCTURAL — an
    /// object carrying the type's keys answers it whether or not anybody
    /// declared it one — and it is asked of the OBJECT: every write on it
    /// counts, so a thing described over two sittings answers a type that
    /// neither sitting answers alone.
    ///
    /// ⚠️ **Some of the keys is enough, and that is what separates this from
    /// `follow.fits_type`.** An object holding a few of them comes back saying
    /// which it lacks, because a filter that kept only whole ones would hide
    /// exactly the objects worth finding. `fits_type`, on a walk, keeps only
    /// the objects that hold EVERY key. Ask this one for *which of these are
    /// described like a service, and what is missing*; ask that one for *which
    /// of these ARE services*.
    ///
    /// A name no type answers to comes back blocked, naming the types that do
    /// exist.
    ///
    /// An answer that selects nothing still says what the type is: it carries
    /// `type_keys`, the type's keys and what each holds, so the spelling to write
    /// under it is in the empty answer. The first such answer in a session, under a
    /// type the software ships and with nothing else narrowing the read, also
    /// carries a teaching: reading again finds nothing, and what you worked out is
    /// kept by capturing under those keys. In `type_keys`, `required: true` marks a
    /// key the type counts as its floor and never means required to write: a thing
    /// that holds some of the keys is kept and found here, with what it lacks named.
    /// `fits_type` keeps only the things that hold every key, optional ones too.
    #[serde(default)]
    pub(crate) answers_type: Option<String>,
    /// **Which objects**, by a key and the value it holds. Omit a filter's
    /// value to ask only that the key is there.
    ///
    /// ⚠️ **Asked of the THING unless a filter says otherwise**, which is
    /// `scope` on the filter itself. Asked of the thing, a filter is answered
    /// by the FOLD — the newest write of the key — so a value some claim of an
    /// object still carries, and the object no longer holds, selects nothing.
    /// `scope: record` asks about the occasions instead, and **every `record`
    /// filter must hold on ONE claim**: those describe a single claim rather
    /// than separate questions.
    ///
    /// **Several filters asked of the thing must ALL hold on one thing.** The
    /// list is an AND, never an OR: an object comes back only when it holds every
    /// key the filters name, each at its own value. To ask for either of two
    /// values, make two calls.
    #[serde(default)]
    pub(crate) fields: Option<Vec<KeyFilterArgs>>,
    /// **Which things, in one short expression over keys**, for
    /// example `status != done && owner = bot:gamma`,
    /// `due <= today+7d`, `tags contains kitchen`. The words are `=`, `!=`, `<`,
    /// `<=`, `>`, `>=`, `in (a, b)` (any of), `contains` (a list holds an item),
    /// `&&`, `||`, `!` and parentheses; a bare key asks that it is there. There
    /// are no wildcards. Quote a value that holds spaces or operator characters.
    ///
    /// **It reaches keys only.** `subject`, `kind`, `parent`, `answers_type` and
    /// `follow` stay arguments beside it. It combines with `fields`: both must
    /// hold.
    ///
    /// **One `scope` covers the whole expression**: what each thing holds now
    /// (the default), or what one claim says. A negation keeps only things that
    /// hold the key: `status != done` is the things holding some other status,
    /// and a thing with no status is not among them; `!(status = done)` is the
    /// complement and does keep it. A comparison needs a declaration: `<`, `<=`,
    /// `>`, `>=` need a key declared a date or a number, and `contains` a key
    /// declared a list. A type named like a kind belongs to that kind, and its
    /// word on a key wins for things of that kind; a type under any other name
    /// licenses any thing carrying its key. Each thing is asked its own kind,
    /// named or not. A thing the declarations do not license does not match, and
    /// the answer counts what it left out by kind in `left_out_unlicensed`,
    /// saying which key and what to declare.
    /// `today`, `today+3d` and `today-2w` are dates relative to your day.
    ///
    /// A mistake is refused with the token, its position and the words accepted
    /// there; a key that nothing holds is refused with the keys that are held,
    /// rather than answering empty.
    #[serde(default, rename = "where")]
    pub(crate) expression: Option<String>,
    /// **What `where` is asked of**: `thing` (the default) is what each thing
    /// holds now, and `record` is what one claim says, so every term must hold
    /// on the same claim and the object arrives with the claims that answered.
    /// Names neither scope for `fields`, which carry their own.
    #[serde(default)]
    pub(crate) scope: Option<String>,
    /// **The order things come back in**, applied to the whole selection before
    /// the answer is cut to size, so each part you read on with `offset` is a
    /// part of that order. Things that hold no such key come last.
    #[serde(default)]
    pub(crate) order: Option<OrderArgs>,
    #[doc = descriptions::facts!()]
    #[serde(default)]
    pub(crate) facts: Option<bool>,
    /// **Whether each claim comes back with its details.** Off by default: a
    /// listing leads with each claim's one-line text, its address, provenance
    /// and standing, and the details (the reasons under a claim) are a paragraph
    /// the reader has not asked for. An answer that left details out says once,
    /// in `details_left_out`, how many it left out, the addresses of the first twenty, and how to ask. Send `true` to
    /// read them. Applies to every claim this call returns, `records` included.
    #[serde(default)]
    pub(crate) details: Option<bool>,
    /// **Serve a shape's sources alongside it**, on the same listing of
    /// `facts`. Off by default: a claim marked with `stands_for` already
    /// carries its sources' content in its own words, so the listing that
    /// also carries the shape leaves the named sources out and says how many
    /// and how to reach them. Ask for this when you need the sources
    /// themselves — their own wording, provenance or address — rather than
    /// the shape that already speaks for them.
    ///
    /// **Elision applies to the listing, never to a claim asked for by
    /// name.** `history_record` on a source's own address still serves it
    /// whole, whatever this argument says.
    #[serde(default)]
    pub(crate) stood_for: Option<bool>,
    /// **Whether `facts` lists a thing's review mark.** Off by default: the mark
    /// is the one claim defrag leaves on a thing it has reviewed, which is
    /// bookkeeping to every other reader. An object that has one says under
    /// `review_marks_left_out` how many the listing left out and how to read
    /// them. Send `true` to list it. `search` takes the same argument. A claim
    /// asked for by `history_record` or `records` is served whole either way.
    ///
    /// **It also lists a bot's record of the release notes it was told**, which
    /// jojobot keeps and a listing leaves out the same way, counted under
    /// `release_notes_record_left_out`.
    #[serde(default)]
    pub(crate) review_marks: Option<bool>,
    /// **Which claims `facts` lists: `active` or `archived`.** Left out, every
    /// claim comes back whatever its status — going straight to a known thing
    /// is the direct door, and a retired claim read that way is correct.
    /// `active` is the claims that still stand; the answer says how many
    /// retired ones it left out and which call returns them, so a narrowed read
    /// never passes for the whole of what a thing holds. `archived` is the
    /// other half. It narrows the claims of the objects the call selected.
    #[serde(default)]
    pub(crate) status: Option<String>,
    /// Whether each object's **prose** comes back — the human half of its page,
    /// whole. Off by default, because a page is bigger than a claim and shipping
    /// every one of them unasked is a cost the caller cannot decline. A run's
    /// chronology is its prose, and an answer that left some out says so once,
    /// under `prose_left_out`.
    ///
    /// **For a bot this is the instance's own layer**, which is what somebody
    /// wrote and what `set_charter` replaces. Ask for `charter` instead to read
    /// what that identity actually answers with.
    #[serde(default)]
    pub(crate) prose: Option<bool>,
    /// **A bot's charter, whole** — what that identity answers with.
    ///
    /// **This is how you read a colleague.** Booting as another bot would make
    /// you it, and that is the one act the rules refuse, so the whole charter
    /// is readable here — no session is created and no handle comes back.
    ///
    /// ⚠️ **Do not send a charter you read here back to `set_charter`.** Some
    /// of it may be text the software supplies rather than text anybody wrote,
    /// and a write repeating it comes back blocked. Send what you are writing.
    ///
    /// Objects that are not bots carry no charter at all.
    #[serde(default)]
    pub(crate) charter: Option<bool>,
    #[doc = descriptions::keys!()]
    #[serde(default)]
    pub(crate) keys: Option<Vec<String>>,
    /// **Which keys of each fact record come back, and only those**, as `keys` does
    /// for an object's fields. Name them as a record carries them (`content`,
    /// `provenance`, `standing`, `recorded_at`, `details`, `fields`, `sets`,
    /// `edge`, `refs` and the rest), and every fact record in the answer, on the
    /// objects a walk reaches too, carries its `address` and just those keys.
    /// Naming any asks for the records, so `facts: true` need not be sent, and
    /// naming `details` brings the details without `details: true`.
    ///
    /// **Eliding is never silent.** The answer says once, in `records_narrowed`,
    /// which keys the records it carries held and did not bring
    /// (`left_out_keys`); asking again with `facts: true` and `details: true`, without `record_keys`, reads them all. A
    /// key a record does not hold is simply not there. A review that needs a
    /// record's claim, who backs it, how sure anyone is and its day sends
    /// `content`, `provenance`, `standing` and `recorded_at`.
    #[serde(default)]
    pub(crate) record_keys: Option<Vec<String>>,
    /// **Bring the `held` block back on a read that names `keys`.** A read that
    /// names keys carries, on each object, its handle, name, the keys asked and what
    /// the read computes, and says once, for the answer, what the objects left out.
    /// Who holds what points at an object (`held`) is one of those: send `held: true`
    /// to have it on each object, or `facts: true`, which reads the claims the block
    /// is made of. A read that names no keys carries `held` as it always did.
    #[serde(default)]
    pub(crate) held: Option<bool>,
    #[doc = descriptions::history!()]
    #[serde(default)]
    pub(crate) history: Option<String>,
    #[doc = descriptions::history_record!()]
    #[serde(default)]
    pub(crate) history_record: Option<String>,
    /// **Claim addresses to read as they stand now**, `kind:slug#fN` each, on
    /// any subjects, in one call. Each comes back with its current wording, its
    /// address and subject, provenance, standing, the day it was recorded and how
    /// many times it has been written, and none of the writes behind it:
    /// `history_record` is the door for those. An address that names nothing is
    /// named as missing and the others are still served. A subject must spell
    /// every address's home; a bare person slug is also accepted. Former handles
    /// and collection/N subjects are not resolved for this comparison. Facts and
    /// details are accepted, and record_keys narrows each record. Other selections,
    /// including ticks and ticks_offset, refuse: records reads claims, while those
    /// arguments ask about a list's ticks. A long list stops at the
    /// answer ceiling; `not_shown` names the `offset` that reads on.
    #[serde(default)]
    pub(crate) records: Option<Vec<String>>,
    /// **How many of those writes come back**, newest kept. Twenty when
    /// you do not say.
    ///
    /// A key written a thousand times would otherwise be a thousand entries in
    /// an answer somebody asked one narrow question of. The answer always says
    /// how many writes exist and how many it left out, so raising this is how
    /// you reach the far end — deliberately, rather than by surprise.
    #[serde(default)]
    pub(crate) history_most: Option<u32>,
    /// **Read a list's ticks**, newest first: each says the entry ticked, the act,
    /// when, and which session. A list's ordinary answer never carries them, and
    /// says in `entries_left_out` how many done or dropped entries it left out.
    /// `history_most` counts the ticks of a part (twenty when you do not say) and
    /// `ticks_offset` reads on; the answer says how many are left.
    #[serde(default)]
    pub(crate) ticks: Option<bool>,
    /// **How many ticks of a list were already read**, newest first, when `ticks`
    /// reads on. `offset` pages the answer's objects and is not this.
    #[serde(default)]
    pub(crate) ticks_offset: Option<u32>,
    #[schemars(description = concat!(crate::arguments::clauses::offset_clause!(), " A call selecting ONE object counts its claims (`facts: true` on a subject with more than fit), or a list's entries; a call that selects several, a kind or a walk, counts the objects. One subject with more claims than fit is read the same way, `offset` counting them, and a list with more entries than fit pages its entries the same way, and a list read with `facts: true` counts its entries and then its claims; an object that cannot fit even first in its part carries `facts_not_shown`, or for a list `entries_not_shown`, naming that subject to recall alone, which reads them in parts, and a single claim larger than the ceiling still comes back whole. **On a session named as the subject with `history`, `offset` counts the changes or wordings of its history already read, newest first.** A run has no claims, so that call has one thing to read on through."))]
    #[serde(default)]
    pub(crate) offset: Option<u32>,
    #[schemars(description = concat!(crate::arguments::clauses::limit_clause!(), " `not_shown` names the `offset` that reads on. At least 1; omit it to serve whatever fits; count objects on several subjects, claims or list entries on one subject, and changes or wordings on a session with history. A read of several things serves the readable ones and names any it could not read under `unreadable`, each with the reason and `fix_by: person`; the rest of the answer is complete without them."))]
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub(crate) limit: Option<u32>,
    /// **Where each folded value came from**, and who backs it: the claim whose
    /// write won the key, its provenance and its standing, and `written_at`, the
    /// instant that claim was written.
    ///
    /// **Off by default because it is a second read of each object**, and most
    /// reads want the value rather than its pedigree. Ask for it when you are
    /// about to act on a value, or when you need to know whether the operator said
    /// it. A key whose writes are summed has no single winning claim and is not
    /// here.
    ///
    /// **It follows `keys`**, and names the ones it left out. A claim that
    /// backs several keys is named by each of them, and its note is shipped
    /// once, in `fields_backing_notes`, under that claim.
    #[serde(default)]
    pub(crate) backing: Option<bool>,
    /// **The claims worked out from one claim**, by its address
    /// `kind:slug#local-id` — lineage walked from the source's end.
    ///
    /// A claim names what it rests on; this asks the other way, which is the
    /// question somebody has the moment a claim is taken back. **Claims of
    /// every status come back**, because a claim that was itself withdrawn is
    /// part of the answer to *what did we build on this*.
    ///
    /// **The address is selection enough.** Send it on its own and the call
    /// answers about the thing the address names — you do not have to repeat
    /// the subject beside it. Name a `subject` as well and it has to be that
    /// same thing, or the call is refused: two arguments pointing at two
    /// things is a mistake worth hearing about rather than one jojobot picks
    /// between.
    #[serde(default)]
    pub(crate) built_on: Option<String>,
    /// **The values already recorded under one key**, across the objects this
    /// call selected, each with how many of them hold it — most used first.
    ///
    /// **A read, never a rule.** It says what is there so a caller can pick a
    /// spelling that is already in use instead of inventing a third one; a
    /// value nobody has used is still written, and nothing here refuses one.
    ///
    /// The values come from what each thing HOLDS — its folded fields — so a
    /// value that was written and later replaced is not in use, and a thing
    /// counts once however many times it was written. **The scope is the
    /// selection**: name a `kind` and you get that kind's values, and a
    /// `fields` filter naming the key alone is how you ask across everything
    /// carrying it.
    ///
    /// A key nobody has written comes back with nothing in use rather than as
    /// a refusal.
    #[serde(default)]
    pub(crate) values: Option<String>,
    /// **How many values come back**, most used kept. Twenty when you do not
    /// say. The answer always says how many exist and how many it left out.
    #[serde(default)]
    pub(crate) values_most: Option<u32>,
    #[doc = descriptions::overdue!()]
    #[serde(default)]
    pub(crate) overdue: Option<OverdueArgs>,
    /// **Only the things defrag has not reviewed**, oldest change first: a thing
    /// whose newest write is later than the stamp of defrag's add_entity, capture,
    /// update_fact or update_entity, or that has none. It names what to recall.
    /// Send `true`; the shipped view `unreviewed` asks the same.
    #[serde(default)]
    pub(crate) unreviewed: Option<bool>,
    /// **Only the roots**: the things with no parent, or filed under a handle
    /// nothing standing answers to. It names what to recall, and combines with
    /// `kind`. Send `true`; the index of the web UI asks the same.
    #[serde(default)]
    pub(crate) roots: Option<bool>,
    /// **Count what sits under each object, and say when it was last written.** Off by
    /// default. Each object that has something under it then carries `children` (its
    /// live children as `count`, its archived ones as `archived`, and every live thing
    /// under it as `subtree`); a thing with nothing under it carries none. Each object
    /// the store has a write moment for carries `written_at`, the moment of its newest
    /// write of any kind. It asks of any selection, and a subject read answers in the
    /// same shape.
    #[serde(default)]
    pub(crate) counted: Option<bool>,
    /// **What else was recorded around a day.** See [`NearArgs`].
    #[serde(default)]
    pub(crate) near: Option<NearArgs>,
    #[doc = descriptions::follow!()]
    #[serde(default)]
    pub(crate) follow: Option<FollowArgs>,
    #[doc = descriptions::view!()]
    #[serde(default)]
    pub(crate) view: Option<String>,
    /// **The values a view takes**, as `{name: value}`, beside `view`.
    ///
    /// A view is a saved question with typed inputs, and this is how you fill
    /// them: ask `view: "ready"` with `inputs: {project: "project:atlas"}` and it
    /// lists only the work under that project. **What a view takes is on the
    /// view**: recall it (`subject: "view:ready"`, or `kind: "view"` for all of
    /// them) and its `inputs` field reads `name: type`, where a type is `kind
    /// <kind>` (a handle of that kind), `handle` (a handle of any kind), `date`,
    /// `number` or `text`, and a `?` after it means the input may be left out. A
    /// value is checked as a write is: a handle must exist and be of the kind it
    /// names, a date takes the relative days `where` takes, a number must parse. An input left out takes its
    /// default when the view declares one (`by: date? = today+7d`) and otherwise
    /// drops the part of the question that uses it. **A call with a required input missing, an
    /// input the view does not declare, or a value of the wrong type is refused,
    /// and the refusal names every input the view takes**, so a view shows
    /// its shape.
    #[serde(default)]
    pub(crate) inputs: Option<std::collections::BTreeMap<String, serde_json::Value>>,
    #[schemars(description = crate::arguments::clauses::reship_clause!())]
    // Read from the raw arguments by the dispatch, which every verb passes.
    #[allow(dead_code)]
    #[serde(default)]
    pub(crate) reship: Option<bool>,
    #[schemars(description = crate::arguments::clauses::sid_clause!(read))]
    #[serde(default)]
    pub(crate) sid: Option<String>,
}

/// **The overdue question of a `recall`** — which things are owed, loops and
/// promises among them, as of a date.
///
/// It is a sub-object rather than a flag beside a date because the date only
/// means anything when the question is asked. Two flat arguments would admit a
/// call that names a day and filters nothing, which reads as an answer to a
/// question nobody asked.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct OverdueArgs {
    /// **The date the question is asked about**, `YYYY-MM-DD`. Omit it and
    /// the run's day answers: the day it stated, else today in its zone. The
    /// answer says which day it used.
    ///
    /// Naming a date is what makes *what has gone quiet by next Friday* a
    /// question this can be asked.
    #[serde(default)]
    pub(crate) as_of: Option<String>,
}

/// **How far either side counts as near when a caller says nothing.** A week:
/// long enough that a day's neighbours are what a person would call the same
/// stretch, short enough that the answer is still a neighbourhood.
const NEAR_WINDOW: u32 = 7;

/// A line that gives way when the answer is full.
fn note(name: &'static str, words: impl Into<String>) -> crate::answer::compose::Layer {
    use crate::answer::compose::{Kind, Layer, Tier};
    Layer::new(
        name,
        Kind::Note,
        Tier::Medium,
        "recall",
        words.into().into(),
    )
}

/// **A mark asked for by `keys` is not on the thing, and the answer says where it is.** The
/// describing keys stay on their claim, so a thing narrowed to one of them reads as holding
/// no such key.
fn keys_note(asked: &[String]) -> Option<crate::answer::compose::Layer> {
    let describing = crate::seed::describing_keys();
    let marks: Vec<_> = asked
        .iter()
        .filter(|key| describing.contains(*key))
        .collect();
    let named = marks
        .iter()
        .map(|key| format!("`{key}`"))
        .collect::<Vec<_>>()
        .join(", ");
    (!marks.is_empty()).then(|| {
        note("keys_note", format!(
            "{named} describe their own claim and never fold onto the thing, so no object carries \
             them under fields. Their values live on the claim: recall again with facts: true to \
             read them there, or filter with a fields entry whose scope is record."
        ))
    })
}

fn clock_word(clock: graph::Clock) -> &'static str {
    match clock {
        graph::Clock::RecordedOn => "recorded_on",
        graph::Clock::TakenIn => "taken_in",
        graph::Clock::HappenedAt => "happened_at",
    }
}

/// Which clock a neighbourhood read compares.
fn parse_clock(raw: Option<&str>) -> Result<graph::Clock, McpError> {
    filter_word(
        raw,
        |word| match word {
            "recorded_on" => Some(graph::Clock::RecordedOn),
            "taken_in" => Some(graph::Clock::TakenIn),
            "happened_at" => Some(graph::Clock::HappenedAt),
            _ => None,
        },
        "clock must be recorded_on, taken_in or happened_at",
    )
}

/// **The neighbourhood question of a `recall`** — what else was recorded
/// around a day.
///
/// A sub-object rather than flat arguments, for the same reason `overdue` is
/// one: a window and a clock mean nothing unless a day is named, and three
/// flat arguments would admit a call that names a clock and filters nothing.
///
/// ⛔️ **Not a query language and not inference.** A window over dates the
/// store already holds.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct NearArgs {
    /// **The day to read around**, `YYYY-MM-DD`. Omit it and jojobot uses
    /// today, and the answer says which day it used.
    #[serde(default)]
    pub(crate) day: Option<String>,
    /// **How many days either side count as near.** Symmetric, because what
    /// came just before a day and just after it are equally what surrounded
    /// it. Omit it for a week.
    #[serde(default)]
    pub(crate) within_days: Option<u32>,
    /// **Which clock to compare**: `recorded_on` — the day in a claim's
    /// `recorded_at`, the day it was made, the default — `taken_in`, the day jojobot took the claim in, or
    /// `happened_at`, the day the thing itself happened.
    ///
    /// ⚠️ **They answer different questions.** *What did Milhouse say back in
    /// August* asks the first. *What was filed that week* asks the second.
    /// *What was going on around then* asks the third — the day on the claim,
    /// not the day it was said or filed.
    ///
    /// 🚨 **A claim with nothing on the chosen clock carries none**, so a
    /// read on that clock cannot place it. Those are counted in
    /// `near_unplaced` rather than dropped: an answer that shrank silently
    /// would be indistinguishable from a day with nothing around it. Every
    /// claim carries a recorded day, so only `taken_in` and `happened_at`
    /// can be unplaceable.
    #[serde(default)]
    pub(crate) clock: Option<String>,
}

/// The key filters of a call, wherever they sit: a selection describes the
/// roots and a walk's describe what it reaches, and they are the same filter.
fn key_filters(args: &[KeyFilterArgs]) -> Result<Vec<graph::FieldFilter>, McpError> {
    args.iter()
        .map(|f| {
            Ok(graph::FieldFilter {
                key: f.key.as_ref().map(|k| k.trim().to_string()),
                value: f.value.as_ref().map(|v| v.trim().to_string()),
                compare: parse_compare(f.compare.as_deref())?,
                scope: parse_scope(f.scope.as_deref())?,
                tree: None,
            })
        })
        .collect()
}

/// **What is held that points at one thing, ranked and inside a budget.**
///
/// The read is targeted — the store answers who points at a handle without
/// reading every entity — and the ranking is the domain's, so what a reader is
/// told first is a claim with its own cases rather than an accident of how this
/// query was written.
fn held_json(held: &[entitlement::Held<'_>], as_of: jiff::civil::Date) -> serde_json::Value {
    let rendered: Vec<serde_json::Value> = held.iter().map(held_item).collect();
    let kept = text::HELD_CONTEXT.head(&rendered, |item| item.to_string().chars().count());
    let mut body = serde_json::json!({
        "as_of": as_of.to_string(),
        "count": held.len(),
        "left_out": kept.omitted(),
        "items": kept.kept(),
    });
    // **A cut block names the walk that reads it all, on every read.** Records
    // that only link are reached by following every link in, with no relation
    // named, which reaches a link held in a field.
    if kept.omitted() > 0 {
        let related_only = held
            .iter()
            .all(|h| h.standing == entitlement::Standing::Related);
        body["follow"] = if related_only {
            serde_json::json!({ "direction": "in" })
        } else {
            serde_json::json!({ "relation": "admits", "direction": "in" })
        };
    }
    body
}

/// **The notes a held block can call for**, each offered when a thing the page
/// keeps calls for it, and said once a session. A block with no record is read
/// as the call made it: a call that walks leaves the mentions out by choice, so
/// saying nothing points at the thing would be a claim nobody checked.
fn held_notes(walked: bool) -> [crate::answer::compose::ConditionalNote; 3] {
    let note = |name: &'static str, words: &'static str| {
        let domain = crate::teaching::ledger_key(crate::teaching::HELD_NOTE_DOMAIN, words);
        Layer::new(name, Kind::Note, Tier::Medium, "recall", words.into())
            .in_slot("held_note")
            .taught_once(domain)
            .outside_the_budget()
    };
    let (empty_name, empty_words) = if walked {
        ("held_note_walk", crate::teaching::HELD_WALK_TEACHING)
    } else {
        ("held_note_empty", crate::teaching::HELD_EMPTY_TEACHING)
    };
    [
        note(empty_name, empty_words).when_page(|objects| {
            objects
                .iter()
                .any(|object| object["held"]["count"].as_u64() == Some(0))
        }),
        note("held_note_related", crate::teaching::HELD_RELATED_TEACHING).when_page(|objects| {
            objects.iter().any(|object| {
                object["held"]["items"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item["liveness"] == "related"))
            })
        }),
        note("held_note_cut", crate::teaching::HELD_CUT_TEACHING).when_page(|objects| {
            objects
                .iter()
                .any(|object| object["held"]["left_out"].as_u64() > Some(0))
        }),
    ]
}

/// One record that points here, with what a reader acts on: who holds it, how
/// it stands, and **what backs it** — a pass somebody said they hold and one an
/// assistant inferred are not the same claim, and the consequence of reading
/// the second as the first is somebody turned away at a door.
fn held_item(held: &entitlement::Held<'_>) -> serde_json::Value {
    let field = |key: &str| held.fact.fields.get(key).cloned();
    let mut item = serde_json::json!({
        "holder": held.fact.subject.to_string(),
        // **Whether this record is in force on the day asked about**, which is
        // a different question from how sure anybody was — and it is spelled
        // differently for that reason. The two shared the word `standing` and
        // arrived in one body, so a reader had no way to tell which question an
        // answer was answering.
        //
        // `related` is not a weaker `live`: it is the answer that nothing
        // admits anybody at all, and this record points at the thing through
        // some other declared key. Said here because inferring that from the
        // token is how a reader gets it wrong.
        "liveness": match held.standing {
            entitlement::Standing::Live => "live",
            entitlement::Standing::Lapsed => "lapsed",
            entitlement::Standing::Related => "related",
        },
        "claim": held.fact.content,
        "provenance": held.fact.provenance.as_token(),
        // **How sure the operator was.** A pass somebody THINKS they hold and
        // one they confirmed are the same sentence otherwise — and this block is what a session reads to tell
        // them they are covered, so a lost hedge becomes a fact at the moment
        // somebody acts on it.
        "standing": held.fact.standing.as_token(),
        "address": held.fact.address().to_string(),
    });
    for key in [
        entitlement::ADMITS,
        entitlement::VALID_FROM,
        entitlement::VALID_UNTIL,
        "tier",
    ] {
        if let Some(value) = field(key) {
            item[key] = value.into();
        }
    }
    item
}

/// **The values one key already holds, on the wire.**
///
/// `distinct` is how many there are and `left_out` how many this answer does
/// not carry, so a caller who has to reach the far end knows there is one and
/// which argument gets there (rule 106).
fn values_json(in_use: &[graph::ValueInUse], key: &str, most: usize) -> serde_json::Value {
    let shown = in_use.len().min(most);
    let left_out = in_use.len() - shown;
    let mut body = serde_json::json!({
        "key": key.trim(),
        "distinct": in_use.len(),
        "left_out": left_out,
        "in_use": in_use
            .iter()
            .take(shown)
            .map(|v| serde_json::json!({ "value": v.value, "things": v.things }))
            .collect::<Vec<_>>(),
    });
    let note = if in_use.is_empty() {
        "nothing here holds that key yet, which is an answer rather than a refusal: write the \
         value you meant and it becomes the first one in use"
    } else if left_out > 0 {
        "the most used are here and the rest are not: raise values_most to reach them"
    } else {
        return body;
    };
    body["note"] = note.into();
    body
}

/// **The things a read could not read, each named with why**, in the shape
/// `list_runs` names a run it could not read: `unreadable` holds the reason and
/// `fix_by: person`, because stored damage is repaired by a person and no call a
/// session makes mends it.
pub(crate) fn unreadable_things_json(
    unreadable: &jojobot_domain::memory::Damaged,
) -> serde_json::Value {
    unreadable
        .iter()
        .map(|(handle, why)| {
            serde_json::json!({
                "handle": handle.as_str(),
                "unreadable": why.to_string(),
                // Stored damage is a person's to repair; an outage heals itself
                // and the same read may get past it.
                "fix_by": crate::memory::declined::memory_fix_by(why)
                    .unwrap_or(crate::answer::FixBy::Person)
                    .as_token(),
            })
        })
        .collect::<Vec<_>>()
        .into()
}

/// **The answer for stored damage the reader could name**: the damaged things
/// under `unreadable`, each with the error, and nothing else. `None` when the
/// error is no damage or names no thing, so the caller answers it as it
/// answers any other refusal.
fn damaged_things_unreadable(error: &MemoryError) -> Option<crate::answer::compose::Answer> {
    let MemoryError::StoredDamage { things, .. } = error else {
        return None;
    };
    let named = error.clone().named_from(things.first()?.clone());
    let named = Layer::core("unreadable", unreadable_things_json(&named));
    Some(Answer::new(
        serde_json::json!({ "count": 0, "objects": [] }),
        vec![named],
    ))
}

/// **The handle a view is named by**, whether the call sent the whole handle or
/// the bare slug.
fn view_handle(named: &str) -> EntityId {
    match named.trim().split_once(':') {
        Some((kind, _)) if kind == EntityKind::VIEW.as_token() => {
            EntityId(named.trim().to_string())
        }
        _ => EntityId::new(EntityKind::VIEW, named.trim()),
    }
}

/// **Why a view named in a call could not be filled.** A view the call
/// cannot use is an answer about the call; a store that could not be read is
/// an outage, and saying it is the call's fault sends the caller to change
/// something that was fine (rule 130).
enum ViewStop {
    /// The refusal to hand back as the answer.
    Said(Answer),
    /// A read the store could not serve.
    Outage(MemoryError),
}

impl Jojobot {
    /// **Read a view and fill the call it was named in.**
    ///
    /// A view is a record, so this is an ordinary read of its keys — and it is
    /// the ONE path, whether the record came from the store or from what the
    /// build supplies. That is what keeps a shipped view and the operator's own
    /// from needing two mechanisms (rule 106).
    ///
    /// **The caller's own arguments win.** A view says what to ask; a caller
    /// that also named a kind meant that kind.
    async fn asked_by_name(
        &self,
        named: &str,
        args: RecallArgs,
        today: jiff::civil::Date,
    ) -> Result<(RecallArgs, ViewDefaults), ViewStop> {
        let handle = view_handle(named);
        let refused = |nearest: &[_], words: String| {
            ViewStop::Said(blocked_body("AskedByName", &handle, nearest, words))
        };
        let cannot_run = |why: String| {
            let view = handle.as_str();
            refused(
                &[],
                format!("Nothing was read: the view '{view}' cannot be run{why}"),
            )
        };
        let stored = self
            .reads
            .fields(&handle)
            .and_then(|held| Ok(graph::asked_by_view(&held, &self.reads.recall(&handle)?)));
        let asked = match stored {
            Ok(asked) => asked,
            // **A read the store could not serve is not "no such view"**, and a view
            // run without its filters would answer with every thing it selects
            // (rules 130 and 473).
            Err(e) if super::declined::is_a_failed_read(&e) => return Err(ViewStop::Outage(e)),
            // The candidates are the views that exist, which is what a caller who
            // guessed a name needs.
            Err(_) => {
                let known = self
                    .reads
                    .list_entities(Some(EntityKind::VIEW))
                    .map_err(ViewStop::Outage)?;
                return Err(ViewStop::Said(no_such_view(&handle, &known)));
            }
        };
        let given = inputs_as_text(args.inputs.as_ref()).map_err(|words| refused(&[], words))?;
        let (asked, view_parent) = self
            .reads
            .at(|state| asked.filled(handle.as_str(), &given, state, today))
            .map_err(ViewStop::Outage)?
            .map_err(|stop| refused(&stop.nearest, stop.words))?;
        // **The view's own `where` has to read, unless the caller brought one.** One
        // that does not was stored before a cap, or by an edit outside jojobot, so
        // the refusal is about the view and not about the call.
        if args.expression.is_none()
            && let Some(line) = asked.expression.as_deref()
        {
            filter::expression::reads_saved(line).map_err(|why| {
                cannot_run(format!(
                    ", because its stored `where` does not read: {why}. Rewrite the view's \
                     `where` (capture on the view with `sets`, or update_fact on the record that \
                     holds it), or ask with a `where` of your own, which runs in its place."
                ))
            })?;
        }
        // A broken saved order still refuses even when the caller supplies one.
        let order = asked
            .ordering()
            .map_err(|why| cannot_run(format!(". {why}")))?;
        Ok((
            RecallArgs {
                // **The caller's own `where`, `scope` and `order` win whole**,
                // exactly as the arguments a view fills in always do.
                expression: args.expression.or(asked.expression),
                scope: args.scope.or(asked.scope),
                // **A readiness ask with no kind means the work kind**: a walk over every
                // kind would count a person as ready. A named subject keeps its own kind.
                kind: args.kind.or(asked.selects).or_else(|| {
                    (asked.ready.is_some() && args.subject.is_none())
                        .then(|| EntityKind::WORK.as_token().to_string())
                }),
                parent: args.parent.or(view_parent.map(|parent| parent.to_string())),
                facts: args.facts.or(asked.facts.then_some(true)),
                prose: args.prose.or(asked.prose.then_some(true)),
                charter: args.charter.or(asked.charter.then_some(true)),
                overdue: args
                    .overdue
                    .or(asked.overdue.then_some(OverdueArgs { as_of: asked.as_of })),
                unreviewed: args.unreviewed.or(asked.unreviewed.then_some(true)),
                answers_type: args.answers_type.or(asked.answers_type),
                keys: args.keys.or(asked.keys),
                follow: args.follow.or_else(|| {
                    asked.follow.map(|f| FollowArgs {
                        shape: f.shape,
                        relation: f.relation,
                        direction: f.direction,
                        depth: f.depth,
                        keeping: None,
                        fits_type: f.fits_type,
                    })
                }),
                ..args
            },
            // Whether they apply is decided once, where the query is built: the
            // caller's own `fields` replace them there.
            ViewDefaults {
                filters: asked.filters,
                order,
                ready: asked.ready,
                overdue: asked.overdue,
            },
        ))
    }
}

/// **A view read into the call it was named in** keeps its own filters, order,
/// readiness and due flag beside the call. The order has already been parsed.
#[derive(Default)]
struct ViewDefaults {
    filters: Vec<graph::FieldFilter>,
    order: Option<filter::Order>,
    ready: Option<readiness::Ask>,
    overdue: bool,
}

/// **The values of a call's `inputs` as the text a view reads them as.** A string
/// is itself and a number or a boolean is what it prints as; an object, a list
/// or null is no value for an input.
fn inputs_as_text(
    sent: Option<&std::collections::BTreeMap<String, serde_json::Value>>,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let mut text = std::collections::BTreeMap::new();
    for (name, value) in sent.into_iter().flatten() {
        let word = match value {
            Value::String(word) => word.clone(),
            Value::Number(_) | Value::Bool(_) => value.to_string(),
            _ => {
                return Err(format!(
                    "Nothing was read: the input '{name}' was sent as something other than text \
                     or a number. Send each input as a single value: `inputs: {{\"{name}\": \
                     \"...\"}}`"
                ));
            }
        };
        text.insert(name.clone(), word);
    }
    Ok(text)
}

/// **The keys an answer is narrowed to, and where they came from.** The source
/// decides what an object's note tells a reader to do: keys the caller named are
/// undone by asking again without them, and keys a view supplied are not,
/// because the view supplies them again.
#[derive(Clone, Copy)]
struct KeyNarrowing<'a> {
    keys: &'a [String],
    by_view: bool,
}

/// **The identity fields an object carries beside its handle and name**, which a
/// read that names its keys leaves out unless a key names them. `connected` is
/// left out with them when nothing was reached.
const IDENTITY: [&str; 8] = [
    "alternateName",
    "archived",
    "boot",
    "crm",
    "source",
    "type",
    "parent",
    "as_of",
];

impl KeyNarrowing<'_> {
    /// Whether `key` is one of the keys the read kept.
    fn wants(&self, key: &str) -> bool {
        self.keys.iter().any(|kept| kept == key)
    }
}

/// **Whether `key` comes back**: every key does when nothing narrowed the read.
/// The one test every place that narrows by keys asks.
///
/// **The review stamp is the exception**: jojobot's own bookkeeping stays out of
/// an ordinary read and comes back when a read names it.
fn wants_key(only: Option<KeyNarrowing<'_>>, key: &str) -> bool {
    match only {
        None => !jojobot_domain::memory::review::is_bookkeeping_key(key),
        Some(narrowing) => narrowing.wants(key),
    }
}

/// **Whether a read names its keys itself**, as opposed to a view that supplied
/// them. The caller who names keys has said which of an object it wants, so what
/// else rows would carry is left out and said once for the answer.
fn names_keys(narrowing: Option<KeyNarrowing<'_>>) -> bool {
    narrowing.is_some_and(|narrowing| !narrowing.by_view)
}

/// **Whether a row of this read carries its `held` block.** The one place that
/// decides it: a read that names no keys carries it as it always did, and a read
/// that names keys carries it only when asked, by `held: true` or by `facts:
/// true`.
fn ships_held(asked_held: Option<bool>, facts: bool, names_keys: bool) -> bool {
    !names_keys || asked_held == Some(true) || facts
}

/// **What a read that names keys left out, said once for the answer** instead of
/// on every row. Each sentence is present only when it is true of the answer, and
/// names the argument that returns what it left out.
fn narrowed_note(
    keys: &[String],
    identity_left_out: &[&str],
    left_out_keys: &std::collections::BTreeSet<String>,
    records_left_out: bool,
    held_left_out: bool,
    backing_left_out: bool,
) -> serde_json::Value {
    let mut note = serde_json::json!({ "keys": keys });
    if !identity_left_out.is_empty() {
        note["envelope"] = format!(
            "not here: {}, and connected where nothing was reached — ask again without keys to \
             read them, or name them in keys",
            identity_left_out.join(", ")
        )
        .into();
    }
    if !left_out_keys.is_empty() {
        // **A list's blocks are named** when one was left out: "ask again without
        // keys" sent a caller back to the full read, and never said that `entries`
        // is a key it could name.
        let a_list_block = left_out_keys.iter().any(|key| {
            matches!(
                key.as_str(),
                "entries" | "plan" | "progress" | "ticked" | "last_ticked" | "ticks"
            )
        });
        note["fields"] = match a_list_block {
            true => "every object carries only these keys; its other keys are not here — \
                     ask again without keys to read them all, or name them in keys (a list's \
                     entries, plan, progress, ticked, last_ticked and ticks are keys)"
                .into(),
            false => "every object carries only these keys; its other keys are not here — \
                      ask again without keys to read them all"
                .into(),
        };
        note["left_out_keys"] = serde_json::json!(left_out_keys);
    }
    if records_left_out {
        note["records"] = "the records behind each object are not here — ask again with facts: \
                           true to read them, each with the address that edits it"
            .into();
    }
    if held_left_out {
        note["held"] =
            "who holds each object is not here — ask again with held: true to read it".into();
    }
    if backing_left_out {
        note["backing"] = "who backs each value is not in this answer: ask again with backing: \
                           true and every key names the claim its value came from, with that \
                           claim's provenance and standing"
            .into();
    }
    note
}

/// The key a standing decision carries in an answer, naming its thread.
const STANDING_DECISION_OF: &str = "standing_decision_of";

/// **What the first object of a browse part says of the records it was cut
/// short of**: how many, and the call that reads them. `kept` is how many of its
/// `key` the part carries, which is where a list read alone starts on.
fn records_not_shown(id: &str, key: &str, count: usize, kept: usize) -> serde_json::Value {
    let how_to_proceed = if key == "entries" {
        format!("recall {id} alone with offset: {kept} reads its entries in parts that fit")
    } else {
        format!(
            "recall {id} alone with facts: true reads its facts in parts that fit, and a single \
             fact larger than the ceiling still comes back whole"
        )
    };
    serde_json::json!({"count": count, "how_to_proceed": how_to_proceed})
}

/// One object on the wire, and everything it reached.
///
/// **Absence means "not asked for"** on both halves that can be turned off:
/// `facts` and `prose` are missing when the caller declined them, rather than
/// rendered empty, so nothing has to tell an empty page from a page nobody
/// wanted.
/// **The frame a moment is read as a day in**: the server's clock and the zone
/// of the run asking, the same pair every other day-grained read uses.
#[derive(Clone, Copy)]
struct DayFrame<'a> {
    clock: jojobot_domain::clock::Clock,
    zone: &'a jiff::tz::TimeZone,
}

impl DayFrame<'_> {
    fn day(&self, at: jiff::Timestamp) -> jiff::civil::Date {
        self.clock.day_of(at, self.zone)
    }
}

/// **What a read narrowed by a view says an object left out**, with the way back.
/// The way back depends on who narrowed: keys the caller named come back by
/// asking again without them; keys a view supplied do not, because the view
/// supplies them again, so the advice would loop. The one sentence for an
/// object's fields and for a list's blocks, which are narrowed by the same keys.
fn fields_left_out_text(left_out: &[&str], only: Option<KeyNarrowing<'_>>) -> String {
    let way_back = if only.is_some_and(|narrowed| narrowed.by_view) {
        "the view named the ones it shows; ask again without view, sending its kind \
         yourself, or with keys naming these"
    } else {
        "ask again without keys to read them all"
    };
    format!(
        "{} of this object's keys are not here: {} — {way_back}",
        left_out.len(),
        left_out.join(", ")
    )
}

/// The graph query — objects, what is on them, and what they reach.
impl Jojobot {
    pub(crate) fn recall_router() -> crate::answer::routes::Router<Self> {
        crate::answer::routes::Router::new().with_route((Self::recall_tool_attr(), Self::recall))
    }

    #[tool]
    #[doc = descriptions::description!()]
    pub(crate) async fn recall(
        &self,
        Parameters(args): Parameters<RecallArgs>,
    ) -> Result<Answer, McpError> {
        // Resolved before the read runs — see [`Jojobot::attributable`]. This
        // verb publishes a `sid` and says it is what tells jojobot who is
        // asking, so a handle that addresses nothing is refused rather than
        // dropped.
        // **And the identity it resolves is KEPT**, because it is what says
        // which owned objects this read may reach. Deriving it here rather than
        // taking it as an argument is the whole of that rule: a caller cannot
        // ask for somebody else's, because there is nowhere to say so.
        let caller = match self.caller(args.sid.as_deref()) {
            Ok(caller) => caller,
            Err(refused) => return Ok(refused),
        };
        let asked_by = caller.as_ref().map(|caller| caller.bot.clone());
        if let Some(addresses) = args.records.as_deref() {
            return Halt::settle(self.recall_records(&args, addresses));
        }
        let question::Prepared {
            args,
            question,
            type_displaced,
            today,
            keys,
            keys_from_view,
            built_on_address,
            where_is_the_views,
        } = match Halt::split(self.prepare_recall_question(args).await)? {
            Ok(prepared) => prepared,
            Err(answer) => return Ok(answer),
        };
        let Question {
            query,
            passes,
            late_from,
        } = question;
        let day_zone = match caller.as_ref().and_then(Caller::zone) {
            Some(zone) => zone,
            None => self.unzoned_frame().await,
        };
        // Said after the data, so the budget ranks them.
        let displaced: Vec<Layer> = type_displaced
            .iter()
            .enumerate()
            .flat_map(|(at, (wanted, displaced))| {
                crate::answer::type_displaced_layers(
                    ["type_displaced_answers", "type_displaced_fits"][at.min(1)],
                    wanted,
                    displaced.as_ref(),
                    Tier::Medium,
                    "recall",
                )
            })
            .collect();
        // **The whole answer reads this one moment.**
        let now = self
            .reads
            .moment(self.clock().now(), caller.as_ref().and_then(|c| c.day));
        let now = match now {
            Ok(now) => now,
            Err(error) => return memory_declined("recall", error),
        };
        let select = &query.select;
        let named = select.subject.as_ref().map(|name| now.thing(name));
        let show = show::Show {
            now: &now,
            args: &args,
            asker: asked_by.as_ref(),
            select,
            include: query.include,
            keys: args.keys.as_deref().map(|keys| KeyNarrowing {
                keys,
                by_view: keys_from_view,
            }),
            named: named
                .as_ref()
                .and_then(|thing| Some(&thing.as_ref().ok()?.object)),
            follow: query.follow.as_ref(),
            trace: query.history.as_ref(),
            source: built_on_address.as_ref(),
            passes: &passes,
            late_from: late_from.or(passes.owed_on),
            finished: args
                .view
                .as_deref()
                .is_some_and(|view| view_handle(view).as_str() == "view:board"),
            links: &keys,
            today,
            day: passes.owed_on.unwrap_or(today),
            frame: DayFrame {
                clock: *self.clock(),
                zone: &day_zone,
            },
        };
        let known = query
            .validate()
            .and_then(|()| graph::check_declared(&now.kind_set(), &query, now.declared()))
            .and_then(|()| {
                query
                    .follow
                    .iter()
                    .try_for_each(|follow| now.know_the_walk(follow))
            });
        let of_runs = select
            .kind
            .or(select.subject.as_ref().and_then(EntityId::kind));
        if known.is_ok() && of_runs.is_some_and(EntityKind::is_projected) {
            return self.recall_runs(&show, displaced, caller.as_ref());
        }
        if let (Some(name), Ok(()), None, false) =
            (&select.subject, &known, passes.owed_on, passes.unreviewed)
        {
            return self.recall_one(&show, name, displaced).await;
        }
        let held = caller.as_ref().filter(|_| args.reship != Some(true));
        let held = held
            .map(|caller| self.registry.held_by(caller.sid.as_str()))
            .unwrap_or_default();
        let holds = held.into_iter().filter_map(|(what, _)| match what {
            crate::seen::Held::Entity(name) => Some(name),
            _ => None,
        });
        let picked = known.and_then(|()| match &select.subject {
            Some(name) => Ok(now.just(&now.thing(name)?)),
            None => now.pick(select),
        });
        match picked.and_then(|picked| show.kept(picked, &holds.collect())) {
            Ok(mut parts) => {
                parts.layers.extend(displaced);
                Ok(self.answered(&show, parts))
            }
            Err(damage) => match (damaged_things_unreadable(&damage), &args.view, damage) {
                (Some(answer), ..) => Ok(answer),
                (None, Some(view), MemoryError::InvalidQuery(words))
                    if where_is_the_views && args.expression.is_some() =>
                {
                    memory_declined(
                        "recall",
                        MemoryError::InvalidQuery(format!(
                            "the view '{view}' asks a question that cannot run: {words}. Send a where \
                         or a scope of your own beside the view, and it takes the place of the view's"
                        )),
                    )
                }
                (None, _, damage) => memory_declined("recall", damage),
            },
        }
    }
}

impl Jojobot {
    /// **Read records by address, each as it stands now** — the `records`
    /// argument.
    ///
    /// **The lookup is `history_record`'s**: `claim_history` answers from the
    /// fold, and the record as it stands is the newest of its writes. Nothing
    /// here reads a second way, and none of the writes behind the newest ride
    /// along. An address that names nothing is named in its own place in the
    /// list and the others are served.
    fn recall_records(&self, args: &RecallArgs, addresses: &[String]) -> Result<Answer, Halt> {
        let details_asked = args.details.unwrap_or(false) || args.record_keys.is_some();
        if let Some(refusal) = selection_beside_records(args, addresses) {
            return Err(refusal::invalid(refusal));
        }
        if addresses.is_empty() {
            return Err(refusal::invalid(
                "records names no address: send at least one, as kind:slug#fN, or leave \
                 records off",
            ));
        }
        let mut answered = Vec::with_capacity(addresses.len());
        let mut omitted = vec![wire::Omissions::default(); addresses.len()];
        for (asked, account) in addresses.iter().zip(&mut omitted) {
            let address = match FactAddress::parse(asked) {
                Ok(address) => address,
                Err(refused) => {
                    answered.push(missing_record(asked, &refused.to_string()));
                    continue;
                }
            };
            let record = match self.reads.claim_history(&address) {
                Ok(writes) => match writes.last() {
                    Some(newest) => {
                        record_json(&address, newest, writes.len(), details_asked, account)
                    }
                    None => missing_record(asked, "the record holds no write"),
                },
                Err(
                    miss @ (MemoryError::UnknownEntity { .. } | MemoryError::UnknownFact { .. }),
                ) => missing_record(asked, &miss.to_string()),
                // **A thing merged away that maps nothing at this address** is
                // named where it was asked, with the survivor to read, like a
                // thing that is not there. A looped chain is stored damage and
                // still refuses the call.
                Err(MemoryError::AlreadyMerged { attempted, into }) => missing_record(
                    asked,
                    &format!(
                        "'{attempted}' was merged into '{into}', and the merge maps no \
                         record to this address: read '{into}' for what it holds now"
                    ),
                ),
                Err(error) => return Err(refusal::query_error(error)),
            };
            answered.push(record);
        }
        if let Some(keys) = &args.record_keys {
            for (record, account) in answered.iter_mut().zip(&mut omitted) {
                wire::narrow_record(record, keys, &mut account.keys);
            }
        }
        Ok(records_answer(
            answered,
            omitted,
            args.offset.map_or(0, |offset| offset as usize),
        ))
    }
}

/// **The refusal for a conflicting selection beside `records`**, including a subject that
/// disagrees with any valid address. Compatible record shaping stays allowed.
fn selection_beside_records(args: &RecallArgs, addresses: &[String]) -> Option<String> {
    // **Every field is named here, so a field added to `RecallArgs` does not
    // compile until it is placed**: sent beside `records` and refused, or one of
    // those that belong with it. A list written apart from the struct would
    // let the new argument be dropped without a word.
    let RecallArgs {
        subject,
        kind,
        parent,
        answers_type,
        fields,
        expression,
        scope,
        order,
        facts: _,
        details: _,
        stood_for,
        review_marks,
        status,
        prose,
        charter,
        keys,
        record_keys: _,
        held,
        history,
        history_record,
        records: _,
        history_most,
        offset: _,
        limit,
        ticks,
        ticks_offset,
        backing,
        built_on,
        values,
        values_most,
        overdue,
        unreviewed,
        roots,
        counted,
        near,
        follow,
        view,
        inputs,
        sid: _,
        reship: _,
    } = args;
    if let Some(subject) = subject
        && let Some(home) = addresses
            .iter()
            .filter_map(|asked| FactAddress::parse(asked).ok())
            .map(|address| address.home)
            .find(|home| home != &EntityId::person(subject))
    {
        return Some(format!(
            "records subject '{subject}' disagrees with address home '{home}': send subject \
             '{home}' or drop subject"
        ));
    }
    [
        ("kind", kind.is_some()),
        ("parent", parent.is_some()),
        ("answers_type", answers_type.is_some()),
        ("fields", fields.is_some()),
        ("where", expression.is_some()),
        ("scope", scope.is_some()),
        ("order", order.is_some()),
        ("view", view.is_some()),
        ("inputs", inputs.is_some()),
        ("stood_for", stood_for.is_some()),
        ("review_marks", review_marks.is_some()),
        ("status", status.is_some()),
        ("prose", prose.is_some()),
        ("charter", charter.is_some()),
        ("keys", keys.is_some()),
        ("limit", limit.is_some()),
        ("ticks", ticks.is_some()),
        ("ticks_offset", ticks_offset.is_some()),
        ("follow", follow.is_some()),
        ("overdue", overdue.is_some()),
        ("unreviewed", unreviewed.is_some()),
        ("roots", roots.is_some()),
        ("counted", counted.is_some()),
        ("near", near.is_some()),
        ("history", history.is_some()),
        ("history_record", history_record.is_some()),
        ("history_most", history_most.is_some()),
        ("values", values.is_some()),
        ("values_most", values_most.is_some()),
        ("built_on", built_on.is_some()),
        ("backing", backing.is_some()),
        ("held", held.is_some()),
    ]
    .into_iter()
    .find_map(|(name, sent)| {
        sent.then(|| match name {
            "ticks" | "ticks_offset" => format!(
                "records reads claims; {name} asks about a list's ticks: remove {name} or records"
            ),
            _ => format!("records disagrees with {name}: remove {name} or records"),
        })
    })
}

/// **One record as it stands now**: its newest write, with how many writes it
/// has. The writes behind the newest are not here; `history_record` reads them.
fn record_json(
    address: &FactAddress,
    newest: &jojobot_domain::memory::ClaimWrite,
    revisions: usize,
    details_asked: bool,
    omitted: &mut wire::Omissions,
) -> serde_json::Value {
    let mut record = serde_json::json!({
        "address": address.to_string(),
        "subject": address.home.as_str(),
        "content": newest.content,
        "provenance": newest.provenance.as_token(),
        "standing": newest.standing.as_token(),
        "status": newest.status.as_token(),
        "recorded_at": newest.recorded_at.to_string(),
        "revisions": revisions,
    });
    // **The app that wrote the record**, by the one renderer a fact read uses.
    if let Some(stamp) = &newest.app_stamp {
        record["recorded_by"] = wire::recorded_by_json(stamp);
    }
    if let Some(details) = &newest.details {
        if details_asked {
            record["details"] = details.as_str().into();
        } else {
            omitted.details = 1;
            omitted.named.push(address.to_string());
        }
    }
    record
}

/// **An address that names nothing**, in the place it was asked, with the
/// reason the lookup gave.
fn missing_record(asked: &str, why: &str) -> serde_json::Value {
    serde_json::json!({ "address": asked, "missing": why })
}

/// **The records page, in the order asked.** `offset` is how many were already
/// read. The native page serves whole records under the answer ceiling and never
/// none, counts what it left out under `not_shown` with the `offset` that reads
/// on, and says `past_the_end` for an offset past the last record. **The notes
/// about details and record keys are said off the records the page kept.**
fn records_answer(
    answered: Vec<serde_json::Value>,
    omitted: Vec<wire::Omissions>,
    offset: usize,
) -> crate::answer::compose::Answer {
    let total = answered.len();
    let page = Page {
        items: answered
            .into_iter()
            .skip(offset)
            .map(PageItem::new)
            .collect(),
        what: "records",
        offset,
        limit: usize::MAX,
        total,
        not_shown: "not_shown",
        by_id: None,
    };
    let records =
        Layer::items("records", Kind::Core, Tier::High, "recall", page).with_count("count");
    let records = records.with_frame(move |fields, rows| {
        omitted
            .iter()
            .skip(offset)
            .take(rows.len())
            .sum::<wire::Omissions>()
            .write(fields);
    });
    Answer::new(serde_json::json!({}), vec![records])
}

mod refusal;
use refusal::no_such_view;
#[cfg(test)]
mod prose_unread;
#[cfg(test)]
mod routed;
#[cfg(test)]
mod story_only;
#[cfg(test)]
mod tests;
pub(crate) mod usage;

/// **What a caller with no identity is told about the runs or weeks it was
/// shown none of**: it owns none, and the way to read its own is the door.
fn no_sid_note(thing: &str) -> String {
    format!(
        "no sid was passed, so no {thing} here is yours: withheld counts the {thing}s that \
         exist and shows none of them. Boot with start_here as your bot and pass the sid it \
         returns on this call to read your own {thing}s"
    )
}

mod many;
mod one;
mod question;
mod runs;
mod show;
mod trail;

#[cfg(test)]
mod surface_tests;
