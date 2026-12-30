//! What a write verb does to the log, over the one writer.

use std::collections::BTreeMap;
use std::sync::Arc;

use jojobot_domain::actor::Actor;
use jojobot_domain::clock::Clock;
use jojobot_domain::log::claims::Writes;
use jojobot_domain::log::claims::job;
use jojobot_domain::log::testing::{Fault, FaultLog, InMemoryLog};
use jojobot_domain::log::{LogStore, Position};
use jojobot_domain::memory::kinds::bot_request::{DESIRED, GENERATION, MODEL, TARGET_BOT};
use jojobot_domain::memory::owned::Provisions;
use jojobot_domain::memory::{
    EntityId, FactAddress, Guarded, MemoryError, NewEntity, NewFact, REPORTS_TO,
};
use jojobot_domain::request::{Request, RequestId, Scope, within};
use jojobot_domain::session::role_write::RoleWrite;
use jojobot_domain::session::{ROLE_CLAIMED_AT, ROLE_HOLDER};
use jojobot_domain::testing::*;

use crate::testing::log_harness::LogHarness;

const CLAIMED: &str = "2026-11-25T01:00:00Z";
const RENEWED: &str = "2026-11-25T01:30:00Z";

fn day() -> jiff::civil::Date {
    jiff::civil::date(2026, 11, 25)
}

fn id(handle: &str) -> EntityId {
    EntityId(handle.into())
}

async fn batches(log: &InMemoryLog) -> usize {
    let read = log.read_from(Position(0), 1_000).await;
    read.expect("the log reads").len()
}

async fn add(writes: &Writes, handle: &str, name: &str, parent: Option<&str>) {
    let new = NewEntity {
        parent: parent.map(id),
        ..NewEntity::new(id(handle), name, "fixture")
    };
    let made = writes.add_entity(new).await.expect("the thing is added");
    assert!(made.written().is_some(), "{handle} is written");
}

/// A booted log holding a bot and a person.
async fn world() -> LogHarness {
    let world = LogHarness::boot(&Provisions::default(), &[]).await;
    add(&world.writes, "bot:homer", "Homer", None).await;
    add(&world.writes, "person:lisa", "Lisa", None).await;
    world
}

async fn say(writes: &Writes, subject: &str, words: &str) -> FactAddress {
    let fact = build_new_fact(id(subject), words, day());
    let written = writes.capture(fact).await.expect("the claim answers");
    written.written().expect("the claim is written").address()
}

fn stating(subject: &str, pairs: &[(&str, &str)], words: &str) -> NewFact {
    let mut fact = build_new_fact(id(subject), words, day());
    fact.fields = pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    fact.sets = fact.fields.keys().cloned().collect();
    fact
}

fn a_call(name: &str, verb: &str) -> Arc<Scope> {
    Scope::new(Request {
        bot: id("bot:homer"),
        id: RequestId::parse(name).expect("an id"),
        verb: verb.into(),
        digest: "the-same-call".into(),
    })
}

/// **A verb appends one batch**, with the receipt of the call inside it when the call has an id.
macro_rules! one_batch {
    ($world:ident, $verb:literal, $call:expr) => {{
        let before = batches($world.log()).await;
        let scope = a_call($verb, $verb);
        let answer = within(scope.clone(), $call)
            .await
            .unwrap_or_else(|error| panic!("{}: {error:?}", $verb));
        assert!(scope.spent().is_some(), "{}: the id is spent", $verb);
        assert_eq!(batches($world.log()).await, before + 1, "{}", $verb);
        answer
    }};
}

#[tokio::test]
async fn each_write_verb_appends_one_batch_with_the_receipt_of_its_call() {
    let world = world().await;
    let writes = &world.writes;
    let lisa = id("person:lisa");
    let caller = id("bot:homer");

    one_batch!(
        world,
        "add_entity",
        writes.add_entity(NewEntity::new(id("person:nelson"), "Nelson", "fixture"))
    );
    one_batch!(
        world,
        "set_prose",
        writes.set_prose(&lisa, "Lisa keeps bees.", None)
    );
    let fact = one_batch!(
        world,
        "capture",
        writes.capture(build_new_fact(lisa.clone(), "plays the sax", day()))
    )
    .written()
    .expect("the claim is written");
    one_batch!(
        world,
        "update_fact",
        writes.update_fact(
            &fact.address(),
            build_fact_patch()
                .with_content(Some("plays the baritone".into()))
                .with_provenance(Some(fact.provenance)),
            &caller,
        )
    );
    one_batch!(
        world,
        "retract",
        writes.retract(&fact.address(), Some("it was Bart"), day(), &caller, None)
    );
    one_batch!(
        world,
        "rename_entity",
        writes.rename_entity(
            &id("person:nelson"),
            &id("person:milhouse"),
            None,
            day(),
            Default::default(),
            None,
        )
    );
    one_batch!(
        world,
        "merge",
        writes.merge(&id("person:milhouse"), &lisa, None, day(), &caller, None)
    );
}

#[tokio::test]
async fn a_refused_write_appends_nothing() {
    let world = world().await;
    let writes = &world.writes;
    let caller = id("bot:homer");
    let nobody = id("person:maggie");
    let no_claim = FactAddress::parse("person:lisa#f9").expect("an address");
    let held = batches(world.log()).await;

    let page = writes.set_prose(&nobody, "words", None).await;
    assert!(page.is_err(), "a page for no thing: {page:?}");
    let claim = writes
        .capture(build_new_fact(nobody.clone(), "words", day()))
        .await;
    assert!(
        !matches!(claim, Ok(Guarded::Written(_))),
        "a claim of no thing: {claim:?}"
    );
    let patch = build_fact_patch().with_details(Some("words".into()));
    let edit = writes.update_fact(&no_claim, patch, &caller).await;
    assert!(
        !matches!(edit, Ok(Guarded::Written(_))),
        "an edit of no claim: {edit:?}"
    );
    let taken_back = writes.retract(&no_claim, None, day(), &caller, None).await;
    assert!(
        taken_back.is_err(),
        "a retraction of no claim: {taken_back:?}"
    );
    let near = writes
        .add_entity(NewEntity::new(id("person:patty"), "Lisa", "fixture"))
        .await;
    assert!(
        matches!(near, Ok(Guarded::Blocked { .. })),
        "a name that is held: {near:?}"
    );
    add(writes, "person:bart", "Bart", None).await;
    let held = held + 1;
    let renamed = writes
        .rename_entity(
            &id("person:bart"),
            &id("person:lisa"),
            None,
            day(),
            Default::default(),
            None,
        )
        .await;
    assert!(
        !matches!(renamed, Ok(Guarded::Written(_))),
        "a rename onto a held handle: {renamed:?}"
    );

    assert_eq!(batches(world.log()).await, held);
}

/// **A call whose answer was lost, sent again to the next server, is told that it landed** and
/// writes nothing.
#[tokio::test]
async fn a_write_with_a_lost_answer_is_not_written_again_after_the_next_start() {
    let world = world().await;
    let log = world.log().clone();
    let fact = || build_new_fact(id("person:lisa"), "plays the sax", day());

    log.inject(Fault::LandedWithNoFence).await;
    let first = a_call("alpha", "capture");
    let lost = within(first.clone(), world.writes.capture(fact())).await;
    assert!(matches!(lost, Err(MemoryError::Indeterminate)), "{lost:?}");
    assert!(first.spent().is_none(), "the lost call spent nothing");
    let held = batches(&log).await;

    let next = LogHarness::boot_over(log.clone(), &Provisions::default(), &[]).await;
    let resent = within(a_call("alpha", "capture"), next.writes.capture(fact())).await;
    assert!(matches!(resent, Err(MemoryError::Conflict)), "{resent:?}");
    let spent = next
        .writes
        .spent(&id("bot:homer"), &first.request().id)
        .await
        .expect("the receipt reads");
    assert!(spent.is_some(), "the id is held with what landed");
    assert_eq!(batches(&log).await, held);
}

/// **The number a merge gives a bot request rides on the account of the fold**, in the batch of
/// the merge, dated by the day the caller names and not by the day of the batch.
#[tokio::test]
async fn a_merge_into_a_bot_request_numbers_it_on_the_account_in_one_batch() {
    let batch_day = jiff::civil::date(2026, 11, 26);
    let world = world().await;
    let writes = world.writes_over(world.port(), Clock::stating(batch_day));
    let request = "bot-request:alpha";
    add(&writes, "bot:marge", "Marge", None).await;
    add(&writes, request, "alpha", None).await;
    add(&writes, "topic:gamma", "gamma", None).await;
    for fact in [
        stating("bot:marge", &[(REPORTS_TO, "bot:homer")], "reports"),
        stating(
            request,
            &[(TARGET_BOT, "bot:marge"), (DESIRED, "running")],
            "a spec",
        ),
        stating("topic:gamma", &[(MODEL, "model-b")], "a model"),
    ] {
        let written = writes.capture(fact).await.expect("captured");
        written.written().expect("admitted");
    }
    let held = batches(world.log()).await;

    let merged = writes
        .merge(
            &id("topic:gamma"),
            &id(request),
            None,
            day(),
            &id("bot:homer"),
            None,
        )
        .await
        .expect("the merge commits");

    assert_eq!(batches(world.log()).await, held + 1);
    assert_eq!(merged.record.recorded_at, day());
    let numbered: Vec<_> = world
        .reads
        .recall(&id(request))
        .expect("the State reads")
        .into_iter()
        .filter(|fact| fact.fields.get(GENERATION).is_some_and(|n| n == "2"))
        .map(|fact| fact.id)
        .collect();
    assert_eq!(numbered, vec![merged.record.id]);
}

/// A booted log holding a role.
async fn a_role() -> LogHarness {
    let world = world().await;
    add(&world.writes, "role:alpha", "alpha", Some("bot:homer")).await;
    world
}

fn a_claim() -> NewFact {
    let mut fact = build_new_fact(id("role:alpha"), "alpha claims the role", day());
    fact.fields = BTreeMap::from([
        (ROLE_HOLDER.to_string(), "alpha".to_string()),
        (ROLE_CLAIMED_AT.to_string(), CLAIMED.to_string()),
    ]);
    fact.derived = fact.fields.keys().cloned().collect();
    fact
}

async fn claim(writes: &Writes) -> FactAddress {
    let written = writes.capture(a_claim()).await.expect("the claim answers");
    written.written().expect("the claim is written").address()
}

fn moment(world: &LogHarness) -> Option<String> {
    let fields = world
        .reads
        .fields(&id("role:alpha"))
        .expect("the role reads");
    fields.get(ROLE_CLAIMED_AT).cloned()
}

/// What the next start serves as the lease's moment: the log is replayed, and the rows of the
/// home are laid over it.
async fn moment_after_a_start(world: &LogHarness) -> Option<String> {
    let next = LogHarness::boot_over(world.log().clone(), &Provisions::default(), &[]).await;
    next.read_claims(|state| world.lease_home().load_into(state));
    moment(&next)
}

/// **The claim of a seat is not retracted.** Another claim of the role is retracted as any claim
/// is.
#[tokio::test]
async fn the_claim_of_a_seat_cannot_be_retracted_and_an_ordinary_one_of_the_role_can() {
    let world = a_role().await;
    let writes = &world.writes;
    let seat = claim(writes).await;
    let note = say(writes, "role:alpha", "was handed over by mail").await;
    let held = batches(world.log()).await;
    let caller = id("bot:homer");

    writes
        .retract(&note, Some("it did not happen"), day(), &caller, None)
        .await
        .expect("an ordinary claim of a role is retracted");
    let refused = writes
        .retract(&seat, Some("clear the way"), day(), &caller, None)
        .await;

    assert!(refused.says_no("RoleFieldGuarded", &[]), "{refused:?}");
    assert_eq!(batches(world.log()).await, held + 1);
}

/// **A lease reads the same before and after a start**, after each write that can move it: a claim,
/// a renewal, a release, the claim of the next holder and a merge of the role. A renewal appends
/// nothing, and its row stays in the home when a later write moves the lease.
#[tokio::test]
async fn a_lease_reads_the_same_before_and_after_a_start() {
    const LATER: &str = "2026-11-25T02:00:00Z";
    const RELEASED: &str = "1970-01-01T00:00:00Z";
    let world = a_role().await;
    let writes = &world.writes;
    let reads = async |what: &str, expected: &str| {
        assert_eq!(moment(&world).as_deref(), Some(expected), "{what}");
        let after = moment_after_a_start(&world).await;
        assert_eq!(after.as_deref(), Some(expected), "{what}, after a start");
    };

    let seat = claim(writes).await;
    reads("a claim", CLAIMED).await;

    let held = batches(world.log()).await;
    let at = RENEWED.parse().expect("a moment");
    writes.renew_leases("alpha", at).await.expect("renewed");
    assert_eq!(world.lease_home().renewals(), 1);
    assert_eq!(batches(world.log()).await, held, "nothing is appended");
    reads("a renewal", RENEWED).await;

    let release = RoleWrite::Release { claimant: "alpha" }.patch();
    let engine = job::test_job(&Actor::System("role".into()));
    let caller = id("bot:homer");
    let released = job::within(engine, writes.update_fact(&seat, release, &caller)).await;
    let released = released.expect("the release answers");
    released.written().expect("released");
    reads("a release", RELEASED).await;

    let mut next_claim = a_claim();
    let taken = [(ROLE_HOLDER, "beta"), (ROLE_CLAIMED_AT, LATER)];
    let taken = taken.map(|(key, value)| (key.to_string(), value.to_string()));
    next_claim.fields.extend(taken);
    let claimed = writes.capture(next_claim).await.expect("the claim answers");
    claimed.written().expect("claimed");
    reads("the claim of the next holder", LATER).await;

    // The role is renewed again and then folded into a person, who holds the claim it made.
    let at = "2026-11-25T02:30:00Z".parse().expect("a moment");
    writes.renew_leases("beta", at).await.expect("renewed");
    let (role, lisa) = (id("role:alpha"), id("person:lisa"));
    let merged = writes.merge(&role, &lisa, None, day(), &caller, None).await;
    merged.expect("the merge lands");
    reads("a merge", LATER).await;
}

/// **A claim keeps its words and its details as they were sent**, through an edit and in its
/// history. The words are one line: more are refused and append nothing.
#[tokio::test]
async fn a_claim_keeps_its_words_and_details_and_refuses_words_of_two_lines() {
    let world = world().await;
    let lisa = id("person:lisa");
    let words = r#"reads a|b and c:\dir \"so\" café and a trailing \"#;
    let first = "Why.\n\n    an indented line\n\nWhat instead.";
    let mut fact = build_new_fact(lisa.clone(), format!("  {words}  "), day());
    fact.details = Some(first.into());
    let written = world.writes.capture(fact).await.expect("the claim answers");
    let written = written.written().expect("the claim is written");
    assert_eq!(written.content, words);
    assert_eq!(written.details.as_deref(), Some(first));

    let second = "Edited.\r\n\r\nA break above.";
    let patch = build_fact_patch().with_details(Some(format!("{second}\n")));
    let edited = world
        .writes
        .update_fact(&written.address(), patch, &id("bot:homer"))
        .await
        .expect("the edit answers");
    let edited = edited.written().expect("the edit is written");
    assert_eq!(edited.content, words);
    assert_eq!(edited.details.as_deref(), Some(second));

    let history = world
        .reads
        .claim_history(&written.address())
        .expect("the history reads");
    let details: Vec<_> = history
        .iter()
        .map(|write| write.details.as_deref())
        .collect();
    assert_eq!(details, vec![Some(first), Some(second)]);
    let held = batches(world.log()).await;
    let two_lines = world
        .writes
        .capture(build_new_fact(lisa, "a headline\nin two lines", day()))
        .await;
    assert!(
        matches!(two_lines, Err(MemoryError::InvalidFact(_))),
        "{two_lines:?}"
    );
    assert_eq!(batches(world.log()).await, held);
}

/// **A fill that the operator wrote inside a bot's run makes that bot a writer of the thread**, so
/// the bot may not raise the thread's ceiling and its manager may.
#[tokio::test]
async fn a_fill_written_inside_a_run_counts_the_runs_bot_among_the_writers() {
    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::claims::job;
    use jojobot_domain::testing::SaysNo;

    let shipped = jojobot_domain::memory::kinds::shipped_declarations();
    let world = LogHarness::boot(&Provisions::default(), &shipped).await;
    for handle in ["bot:marge", "bot:otto", "thread:milhouse-moves"] {
        let made = NewEntity::new(EntityId(handle.into()), handle, "fixture");
        let made = world.writes.add_entity(made).await.expect("added");
        assert!(made.written().is_some(), "{handle} is written");
    }
    let day = jiff::civil::date(2026, 12, 5);
    let as_operator = async |about: &str, key: &str, value: &str, run: Option<&str>| {
        let mut fact = build_new_fact(EntityId(about.into()), "a note", day);
        if !key.is_empty() {
            fact.fields = [(key.to_string(), value.to_string())].into();
            fact.sets = [key.to_string()].into();
        }
        fact.session = run.map(str::to_string);
        let capture = world.writes.capture(fact);
        let written = job::within(job::test_job(&Actor::Operator), capture).await;
        let written = written.expect("the capture lands").written();
        written.expect("not blocked").address()
    };
    as_operator("bot:marge", "reports_to", "bot:otto", None).await;
    let thread = "thread:milhouse-moves";
    let ceiling = as_operator(thread, "record_capacity", "3", None).await;
    crate::testing::start_run(&world.writer(), "run-marge", "bot:marge").await;
    as_operator(thread, "", "", Some("run-marge")).await;

    let raise = || {
        build_fact_patch()
            .with_fields([("record_capacity".to_string(), "50".to_string())].into())
            .with_sets(["record_capacity".to_string()].into())
    };
    let marge = EntityId("bot:marge".into());
    let refused = world.writes.update_fact(&ceiling, raise(), &marge).await;
    assert!(
        refused.says_no("KeyNotYours", &["record_capacity", "bot:otto"]),
        "{refused:?}"
    );
    let otto = EntityId("bot:otto".into());
    let admitted = world.writes.update_fact(&ceiling, raise(), &otto).await;
    assert!(admitted.is_ok(), "{admitted:?}");
}
