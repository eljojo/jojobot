//! **Memory's test fixtures** — the arguments a verb takes, the entities a test
//! needs standing, and the doubles that make a store behave badly on purpose.
//!
//! Named for the context they belong to, mirroring `jojobot_domain::memory::
//! testing`. What builds a handler lives in [`crate::harness`]; what is ABOUT
//! Memory lives here.

use super::*;
use crate::harness::with_args;
use crate::harness::*;
use jojobot_domain::memory::search::{EntityRef, RankedPage};
use jojobot_domain::testing::*;
use serde_json::json;
use std::sync::Mutex;

impl Default for SpySearch {
    fn default() -> Self {
        SpySearch {
            seen: Mutex::new(None),
            hits: Mutex::new(Vec::new()),
            coverage: Coverage::Loaded,
            memory: Coverage::Loaded,
            session: Coverage::Loaded,
            related_fails: false,
        }
    }
}

impl SpySearch {
    /// A search port whose related-things read fails, as an index that cannot read does.
    pub(crate) fn failing_related() -> Self {
        SpySearch {
            related_fails: true,
            ..Default::default()
        }
    }

    pub(crate) fn answering(hits: Vec<Hit>) -> Self {
        SpySearch {
            hits: Mutex::new(hits),
            ..Default::default()
        }
    }

    /// A search port at a given mail coverage — the states a degraded index
    /// reports.
    pub(crate) fn covering(coverage: Coverage, hits: Vec<Hit>) -> Self {
        SpySearch {
            hits: Mutex::new(hits),
            coverage,
            ..Default::default()
        }
    }

    /// A search port whose MEMORY half is degraded — an index that could not
    /// re-read a document it wrote, or whose boot scan failed.
    pub(crate) fn over_memory(memory: Coverage, hits: Vec<Hit>) -> Self {
        SpySearch {
            hits: Mutex::new(hits),
            memory,
            ..Default::default()
        }
    }

    /// A search port whose mailbox world was never readable — the state an
    /// index is in when the boot scan of the board failed and nothing has
    /// indexed a message since.
    pub(crate) fn with_no_mail_indexed() -> Self {
        Self::covering(Coverage::Unread, Vec::new())
    }

    /// A search port whose SESSIONS half is degraded — a read that could not
    /// reach the store, with the last good index left standing.
    pub(crate) fn over_sessions(session: Coverage, hits: Vec<Hit>) -> Self {
        SpySearch {
            hits: Mutex::new(hits),
            session,
            ..Default::default()
        }
    }

    /// The hits this port answers with from now on, for a case whose hits are
    /// records the case itself has just written.
    pub(crate) fn answer_with(&self, hits: Vec<Hit>) {
        *self.hits.lock().unwrap() = hits;
    }

    pub(crate) fn query(&self) -> SearchQuery {
        self.seen
            .lock()
            .unwrap()
            .clone()
            .expect("search must have reached the port")
    }

    /// **Whether anything ever asked this port a question.** The same signal
    /// [`SpySearch::query`] leans on, without the panic — for a case whose
    /// whole point is that the port was never reached.
    pub(crate) fn reached(&self) -> bool {
        self.seen.lock().unwrap().is_some()
    }
}

#[async_trait::async_trait]
impl Search for SpySearch {
    async fn search_page(&self, query: &SearchQuery) -> Result<RankedPage, MemoryError> {
        *self.seen.lock().unwrap() = Some(query.clone());
        // The count describes every match; the page carries only its best hits.
        let hits = self.hits.lock().unwrap();
        Ok(RankedPage {
            total: hits.len(),
            hits: hits.iter().take(query.limit).cloned().collect(),
        })
    }

    async fn related(&self, _: &EntityId) -> Result<Vec<EntityRef>, MemoryError> {
        match self.related_fails {
            true => Err(MemoryError::Store("the index cannot be read".into())),
            false => Ok(Vec::new()),
        }
    }

    fn mail_coverage(&self) -> Coverage {
        self.coverage
    }

    fn memory_coverage(&self) -> Coverage {
        self.memory
    }

    fn session_coverage(&self) -> Coverage {
        self.session
    }
}

/// A [`Search`] double: it records the query it was handed and answers with
/// canned hits. On this path the MCP layer's whole job is translating
/// arguments into a query and hits into JSON, and that is exactly what this
/// pins — the ranking and matching are the index's tests, not these.
pub(crate) struct SpySearch {
    seen: Mutex<Option<SearchQuery>>,
    hits: Mutex<Vec<Hit>>,
    /// How much of the mail board this double claims to hold. Default
    /// loaded: an index that has read the board is the ordinary case, and
    /// the degraded ones are worth writing down at a call site.
    coverage: Coverage,
    /// The same, for the memory half.
    memory: Coverage,
    /// The same, for the sessions half.
    session: Coverage,
    /// Whether the related-things read fails.
    related_fails: bool,
}

pub(crate) fn capture_args(subject: &str, content: &str) -> serde_json::Value {
    json!({"subject": subject,"content": content,"sid": crate::harness::TEST_SID})
}

/// **The whole-page query**: one handle, its records, no walk. What `recall`
/// answered before it could walk, and still the commonest thing asked of it.
///
/// **It asks for the records explicitly**, since they are off by default: a
/// case that asserts on what a claim SAYS has to ask for the claim.
pub(crate) fn recall_args(subject: &str) -> serde_json::Value {
    json!({"subject": subject,"facts": true})
}

pub(crate) fn update_args(address: &str) -> serde_json::Value {
    json!({"address": address,"sid": crate::harness::TEST_SID})
}

/// Make sure a handle names an entity, so the write guard's **existence
/// gate** is not what a spec about something else trips over. Idempotent —
/// an add that comes back blocked means it is already there.
pub(crate) async fn ensure(jojobot: &Jojobot, handle: &str) {
    let id = EntityId::person(handle);
    let kind = id.kind().expect("test handles are well-formed");
    add_fixture(
        jojobot,
        json!({"kind": kind.as_token(),"handle": id.slug(),"name": id.slug(),"source": "test-fixture",// The handler's own registry, for the same reason `make_bot` uses
// it: a bare-registry test must be able to provision a subject.
"sid": crate::harness::writing_as(jojobot)}),
    )
    .await;
}

/// [`ensure`], attributed to a session. Beats are written for whoever the
/// session names, so a spec that reads them back must provision as that session.
pub(crate) async fn ensure_as(jojobot: &Jojobot, sid: &str, handle: &str) {
    let id = EntityId::person(handle);
    let kind = id.kind().expect("test handles are well-formed");
    add_fixture(
        jojobot,
        with_args(
            add_args(kind.as_token(), id.slug(), id.slug()),
            json!({"sid": sid.to_string()}),
        ),
    )
    .await;
}

/// **Create a fixture the way a bot that insists does.** A fixture's name is its
/// slug, so two of one family (`contract-view-filter-routine`,
/// `contract-view-filter-owner`) share rare words and the shared-word reason
/// refuses the second. No case that provisions this way is about that refusal,
/// so the refusal is lifted with the token it minted and a reason. Any other
/// refusal is left as it came: an add that comes back blocked means the thing
/// is already there.
pub(crate) async fn add_fixture(jojobot: &Jojobot, args: serde_json::Value) {
    let result = jojobot
        .call("add_entity", args.clone())
        .await
        .expect("add_entity call ok");
    let body = json_of(&result);
    let by_shared_words = body["status"] == "blocked"
        && body["candidates"].as_array().is_some_and(|found| {
            !found.is_empty() && found.iter().all(|c| c["reason"] == "shared-word")
        });
    if !by_shared_words {
        return;
    }
    let advice = body["how_to_proceed"].as_str().unwrap_or_default();
    let marker = "override_token: \"";
    let from = advice.find(marker).expect("the refusal names its token") + marker.len();
    let token = &advice[from..from + advice[from..].find('"').expect("the token ends")];
    jojobot
        .call("add_entity", with_args(args, json!({"override_token": token.to_string(),"override_reason": "a fixture of the same family"})))
        .await
        .expect("add_entity call ok");
}

/// [`capture_ok`], attributed to a session — same reason.
pub(crate) async fn capture_as(
    jojobot: &Jojobot,
    sid: &str,
    args: serde_json::Value,
) -> serde_json::Value {
    capture_ok(jojobot, with_args(args, json!({"sid": sid.to_string()}))).await
}

/// Capture through the handler, expecting the guard to wave it through —
/// provisioning the subject and any edge object first, because every write
/// that names an entity now requires one that exists.
pub(crate) async fn capture_ok(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
    ensure(jojobot, args["subject"].as_str().expect("a subject")).await;
    if let Some(object) = args["object"].as_str() {
        ensure(jojobot, object).await;
    }
    let result = jojobot.call("capture", args).await.expect("capture ok");
    let body = json_of(&result);
    assert_ne!(body["status"], "blocked", "the guard blocked: {body}");
    body
}

/// **The receipt, with the claim it names as the store holds it beside it.** A served receipt does
/// not echo what the caller sent. A caller reads that back with `recall`, and a case that asks
/// about the stored claim asks for it here. A case about what a receipt says does not.
pub(crate) fn with_stored_claim(
    jojobot: &Jojobot,
    mut answer: serde_json::Value,
) -> serde_json::Value {
    let claim = stored_claim(jojobot, &answer);
    for (key, value) in claim.iter().flat_map(|claim| claim.as_object()).flatten() {
        if answer.get(key).is_none() {
            answer[key] = value.clone();
        }
    }
    answer
}

/// [`with_stored_claim`] for a verb on a thing: the thing as the store holds it, with the claim
/// the write made under `part`.
pub(crate) fn with_stored_entity(
    jojobot: &Jojobot,
    mut answer: serde_json::Value,
    part: &str,
) -> serde_json::Value {
    let held = answer["id"].as_str().and_then(|id| {
        jojobot
            .reads
            .scan_entity(&EntityId(id.into()))
            .ok()
            .flatten()
    });
    let mut beside = held.and_then(|held| held.entity).map_or_else(
        || json!({}),
        |entity| crate::memory::wire::entity_json(&entity),
    );
    if let Some(claim) = stored_claim(jojobot, &answer) {
        beside[part] = claim;
    }
    for (key, value) in beside.as_object().into_iter().flatten() {
        if answer.get(key).is_none() {
            answer[key] = value.clone();
        }
    }
    answer
}

/// The claim the answer's `address` names as the store holds it, its words cut and its keys
/// counted.
fn stored_claim(jojobot: &Jojobot, answer: &serde_json::Value) -> Option<serde_json::Value> {
    const HOW: &str = "you wrote this claim. recall the subject to read it back, with its \
                       records and their addresses.";
    let address = jojobot_domain::memory::FactAddress::parse(answer["address"].as_str()?).ok()?;
    let held = jojobot.reads.recall(&address.home).ok()?;
    let fact = held.iter().find(|fact| fact.id == address.local)?;
    let today = jojobot.clock().today_in(&jiff::tz::TimeZone::UTC);
    let mut body = crate::memory::wire::fact_json(fact, today, None);
    crate::answer::elide_prose(&mut body, "content", &fact.content, HOW);
    if let Some(details) = &fact.details {
        crate::answer::elide_prose(&mut body, "details", details, HOW);
    }
    if let Some(fields) = body.as_object_mut() {
        fields.insert("fields".into(), serde_json::Value::Null);
        fields.insert("fields_elided".into(), true.into());
        let own = |key: &&String| !fact.sets.contains(*key);
        let own_count = fact.fields.keys().filter(own).count();
        let set_count = fact.fields.len() - own_count;
        fields.insert("fields_count".into(), own_count.into());
        if set_count > 0 {
            fields.insert("sets".into(), serde_json::Value::Null);
            fields.insert("sets_elided".into(), true.into());
            fields.insert("sets_count".into(), set_count.into());
        }
    }
    Some(body)
}

/// [`capture_ok`], with the stored claim beside the receipt.
pub(crate) async fn capture_held(jojobot: &Jojobot, args: serde_json::Value) -> serde_json::Value {
    with_stored_claim(jojobot, capture_ok(jojobot, args).await)
}

/// What a thing holds, folded, as `recall` renders it.
pub(crate) async fn fields_of(jojobot: &Jojobot, subject: &str) -> serde_json::Value {
    let body = json_of(
        &jojobot
            .call("recall", recall_args(subject))
            .await
            .expect("recall ok"),
    );
    body["objects"][0]["fields"].clone()
}

/// The `address` field of a rendered fact — every read carries one.
pub(crate) fn address_of(fact: &serde_json::Value) -> String {
    fact["address"]
        .as_str()
        .expect("every fact on the wire carries its address")
        .to_string()
}

pub(crate) fn add_args(kind: &str, handle: &str, name: &str) -> serde_json::Value {
    json!({"kind": kind,"handle": handle,"name": name,"source": "user-named","sid": crate::harness::TEST_SID})
}

pub(crate) fn search_args() -> serde_json::Value {
    json!({})
}

/// **Why a store write fails**, for [`Down::WritesAfter`]: a store that could not
/// be reached, stored damage a person must repair, or a write the store's
/// constraints refused. Each wears a different word.
#[derive(Clone, Copy)]
pub(crate) enum Cause {
    Outage,
    Refusal(&'static str),
    /// A write that met another at the same instant: the caller sends it again.
    Conflict,
}

/// **Which ONE read or write a pair of handlers cannot do.** One at a time, because a
/// port that failed wholesale could not say which read the surface under test
/// actually depends on.
pub(crate) enum Down {
    /// **Claim writes stop landing after a number of them**: the first `allowed`
    /// captures answer and every later one fails with a store error, while every
    /// read answers. A batch cut partway through is this. The third part is
    /// the cause of the failure.
    WritesAfter(usize, Cause),
    /// **A role cannot be released**: an edit that carries a release move fails
    /// with a store error, and every other read and write answers.
    RoleRelease,
    /// **Nothing fails.** The healthy half of a pair that needs both halves to
    /// be the same kind of store.
    Nothing,
}

/// **Two handlers over ONE store, the second with `down` failing.** They share
/// the store, the mail, the sessions and the registry, so a record the first
/// writes is the record the second is asked to take back — and a write the blind
/// one lets through is visible through the healthy one.
type Wrapper = Box<
    dyn FnOnce(
        Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    ) -> Arc<dyn jojobot_domain::log::projection::FamilyPort>,
>;

pub(crate) fn healthy_and_down(down: Down) -> (Jojobot, Jojobot) {
    use crate::harness::{FailsFromCommit, FailsRoleRelease, Served};
    // The faults a log commit can express run over a world: nothing down is a second
    // connection to the same world, every write failing is a port that refuses every commit,
    // and writes failing after some number of claims is a port that refuses the commits after.
    // The rest still run over the double of a store.
    let over_a_world = |wrap: Option<Wrapper>| {
        let world = Served::bare();
        let second = match wrap {
            Some(wrap) => world.over(wrap),
            None => world.clone(),
        };
        pair_over(&world, &second)
    };
    match down {
        Down::Nothing => over_a_world(None),
        Down::WritesAfter(allowed, cause) => over_a_world(Some(Box::new(
            FailsFromCommit::wrapping_for(allowed + 1, cause),
        ))),
        Down::RoleRelease => over_a_world(Some(Box::new(FailsRoleRelease::wrapping))),
    }
}

/// **Two handlers over two views of one world**, sharing the mail, the sessions, the teachings
/// and the registry, as two connections of one process do.
fn pair_over(
    first: &crate::harness::Served,
    second: &crate::harness::Served,
) -> (Jojobot, Jojobot) {
    let boxes = first.mail.clone();
    let teachings = first.teachings();
    let registry = seeded_registry();
    let on = |world: &crate::harness::Served| {
        Jojobot::new(
            world.ports(),
            Arc::new(SpySearch::default()),
            boxes.clone(),
            teachings.clone(),
            registry.clone(),
        )
    };
    (on(first), on(second))
}

/// **Two handlers over one store, the second unable to read a role**: every read of a role,
/// and the listing of roles, answers an error, and every other read answers as usual.
pub(crate) fn healthy_and_blind_to_roles() -> (Jojobot, Jojobot) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let reads = healthy.reads.clone().with_subject_fault(|read, subject| {
        if subject.starts_with("role:") || (read, subject) == ("list_entities", "role") {
            return Err(MemoryError::Store("the role cannot be read".into()));
        }
        Ok(())
    });
    (healthy, blind.with_reads(reads))
}

/// **The reads of `jojobot` with its read number `reads` failing and every other
/// answering**: its rail turns uncertain for one read. The one read fault a `Reads`
/// handle holds for the whole State, placed at a read of a case's choosing by counting
/// the reads asked from here on.
pub(crate) fn reads_failing_read(
    jojobot: &Jojobot,
    reads: usize,
) -> jojobot_domain::log::claims::Reads {
    reads_failing_read_with(jojobot, reads, || {
        MemoryError::Store("the rail turned uncertain".into())
    })
}

/// [`reads_failing_read`] with the fault of the failed read chosen: an outage, or a
/// read the State does not serve.
pub(crate) fn reads_failing_read_with(
    jojobot: &Jojobot,
    reads: usize,
    fault: fn() -> MemoryError,
) -> jojobot_domain::log::claims::Reads {
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    jojobot_domain::log::claims::Reads::new(
        jojobot
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        std::sync::Arc::new(move || {
            if asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == reads {
                Err(fault())
            } else {
                Ok(())
            }
        }),
    )
}

/// **Two handlers over one store, the second's State failing its read number `reads`
/// and answering every other.** See [`reads_failing_read`].
pub(crate) fn healthy_and_blind_at(reads: usize) -> (Jojobot, Jojobot) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let gated = reads_failing_read(&healthy, reads);
    (healthy, blind.with_reads(gated))
}

/// **Two handlers over one store, the second reading through a handle whose
/// State cannot answer**: its rail is uncertain and unfilled, so every read fails
/// as a whole. The fault a write verb's read can meet now that its reads go
/// through the handle.
pub(crate) fn healthy_and_blind() -> (Jojobot, Jojobot) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let blind = blind.with_reads(jojobot_domain::log::claims::Reads::new(
        healthy
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        Arc::new(|| {
            Err(jojobot_domain::memory::MemoryError::Store(
                "the rail is uncertain".into(),
            ))
        }),
    ));
    (healthy, blind)
}

/// **Two handlers over one store, the second reading through a handle whose gate
/// fails the reads `fails` names**, counted from zero across every read that handle
/// makes. A fault in `Reads` is a State that cannot answer, which fails a whole
/// call at its first read; this one fails the Nth read alone, or every read from
/// the Nth on, so a read a verb makes AFTER its write landed can be the one that
/// fails. The counter is the number of reads the handle has made.
pub(crate) fn healthy_and_failing_reads(
    fails: impl Fn(usize) -> bool + Send + Sync + 'static,
) -> (Jojobot, Jojobot, Arc<std::sync::atomic::AtomicUsize>) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = reads.clone();
    let blind = blind.with_reads(jojobot_domain::log::claims::Reads::new(
        healthy
            .reads
            .claims_lender()
            .expect("the fake lends a State"),
        Arc::new(
            move || match fails(counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst)) {
                true => Err(jojobot_domain::memory::MemoryError::Store(
                    "a read fails".into(),
                )),
                false => Ok(()),
            },
        ),
    ));
    (healthy, blind, reads)
}

/// **Two handlers over one store, the second reading through a handle that fails
/// every read of ONE name**: the `Reads` method that asks (`list_entities`,
/// `fields`), told to the handle by the method itself, so nothing depends on the
/// call stack or on what the compiler inlines. This fails the listing and leaves the
/// fields reads, or the reverse, which a count of reads cannot say without knowing
/// a verb's order.
pub(crate) fn healthy_and_failing_read_of(read: &'static str) -> (Jojobot, Jojobot) {
    let (healthy, blind) = healthy_and_down(Down::Nothing);
    let blind = blind.with_reads(
        jojobot_domain::log::claims::Reads::new(
            healthy
                .reads
                .claims_lender()
                .expect("the fake lends a State"),
            Arc::new(|| Ok(())),
        )
        .with_read_fault(move |asked| match asked == read {
            true => Err(jojobot_domain::memory::MemoryError::Store(
                "a read fails".into(),
            )),
            false => Ok(()),
        }),
    );
    (healthy, blind)
}

/// **The names a receipt's `reads_left` block says it could not work out**, or none
/// when the receipt carries no such block.
pub(crate) fn left_unworked(receipt: &serde_json::Value) -> Vec<String> {
    receipt["reads_left"]["not_worked_out"]
        .as_array()
        .map(|left| {
            left.iter()
                .filter_map(|entry| entry["what"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// **A role claim taken at the boot door**, and the address of the record that
/// carries its holder and claim moment — the record whose retraction or archive
/// would take both off the fold.
pub(crate) async fn a_claimed_role(jojobot: &Jojobot) -> String {
    make_bot(jojobot, "gamma").await;
    let booted = json_of(
        &jojobot
            .call(
                "start_here",
                json!({"claim": "dev-dispatch","bot": "gamma"}),
            )
            .await
            .expect("start_here ok"),
    );
    assert_eq!(booted["session"]["claim"]["status"], "taken", "{booted}");
    jojobot
        .reads
        .recall(&EntityId("role:dev-dispatch".into()))
        .expect("recall ok")
        .into_iter()
        .find(|fact| fact.fields.contains_key("holder"))
        .expect("the claim left a fact carrying its own fields")
        .address()
        .to_string()
}

/// **A role object that holds a claim and an ordinary claim, renamed since.**
/// Returns the address of the record that carries the role's holder and claim
/// moment and the address of the ordinary claim, both typed under the handle the
/// role object wore before the rename.
pub(crate) async fn a_role_and_an_ordinary_claim_under_a_former_handle(
    jojobot: &Jojobot,
) -> (String, String) {
    let claim = a_claimed_role(jojobot).await;
    let ordinary = address_of(
        &capture_ok(
            jojobot,
            capture_args("role:dev-dispatch", "an ordinary claim"),
        )
        .await,
    );
    // **Renamed by the bot that owns the role**: renaming a role object is the
    // owner's or the chart head's to do, whatever the rename changes.
    let owner = crate::harness::as_bot(jojobot, "gamma");
    let renamed = json_of(
        &jojobot
            .call(
                "rename_entity",
                json!({"handle": "role:dev-dispatch","to": "role:dev-desk","sid": owner}),
            )
            .await
            .expect("rename ok"),
    );
    assert_ne!(renamed["status"], "blocked", "{renamed}");
    (claim, ordinary)
}

/// **One listing of the entities that is held after it has read**, so a case can
/// land a write between that read and whatever the caller does with its answer.
/// Armed, it stops the next listing exactly once.
#[derive(Debug, Default)]
pub(crate) struct ListingPause {
    armed: std::sync::atomic::AtomicBool,
    reached: tokio::sync::Notify,
    release: tokio::sync::Notify,
}

impl ListingPause {
    /// Stop the next listing, once.
    pub(crate) fn arm(&self) {
        self.armed.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Wait until a listing has read and is held.
    pub(crate) async fn reached(&self) {
        self.reached.notified().await;
    }

    /// **Hold here, if armed, until the case lets go**: the armed pause stops this caller
    /// once, says it has been reached, and waits for [`ListingPause::release`].
    pub(crate) async fn hold(&self) {
        if self.armed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.reached.notify_one();
            self.release.notified().await;
        }
    }

    /// Let the held listing answer.
    pub(crate) fn release(&self) {
        self.release.notify_one();
    }
}

#[tokio::test]
async fn a_repeated_set_does_not_rewrite_a_shape_changed_between_its_reads() {
    let world = Served::plain();
    let jojobot = handler_on(&world);
    make_bot(&jojobot, "gamma").await;
    let sid = sid_of(&boot(&jojobot, "gamma").await).expect("gamma boots");
    ensure(&jojobot, "person:alpha").await;
    let setting = |agent: &str| {
        serde_json::from_value::<serde_json::Value>(serde_json::json!({
            "handle": "person:alpha", "sets": {"agent": agent}, "sid": sid
        }))
        .unwrap()
    };
    for agent in ["a0", "a1"] {
        let receipt = json_of(&jojobot.call("update_entity", setting(agent)).await.unwrap());
        assert_ne!(receipt["status"], "blocked", "{receipt}");
    }
    let before = world
        .reads
        .recall(&EntityId("person:alpha".into()))
        .unwrap();
    assert_eq!(before.len(), 1, "an unchanged own claim rewrites");
    let address = before[0].address();

    let moved = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let changed = moved.clone();
    let writes = world.writes.clone();
    let reads = world.reads.clone();
    let original_address = address.clone();
    let session = sid.clone();
    // The shape changes once the call has made its reads and before its own write enters the
    // queue, through a handle that has no hook.
    let hooked = jojobot.writes.clone().with_before_write(move || {
        let changed = changed.clone();
        let writes = writes.clone();
        let reads = reads.clone();
        let address = original_address.clone();
        let session = session.clone();
        async move {
            if !changed.swap(true, std::sync::atomic::Ordering::SeqCst) {
                let before = reads.recall(&address.home).unwrap();
                assert_eq!(before.len(), 1);
                assert_eq!(
                    before[0].fields.get("agent").map(String::as_str),
                    Some("a1")
                );
                writes
                    .update_fact(
                        &address,
                        build_fact_patch()
                            .with_fields(
                                [
                                    ("agent".into(), "a2".into()),
                                    ("seat".into(), "front".into()),
                                ]
                                .into(),
                            )
                            .with_sets(["agent".into(), "seat".into()].into())
                            .with_session(Some(session)),
                        &EntityId("bot:gamma".into()),
                    )
                    .await
                    .unwrap()
                    .written()
                    .unwrap();
            }
        }
    });
    let jojobot = jojobot.with_writes(hooked);
    let receipt = json_of(&jojobot.call("update_entity", setting("a3")).await.unwrap());
    assert_ne!(receipt["status"], "blocked", "{receipt}");
    assert!(moved.load(std::sync::atomic::Ordering::SeqCst));
    let after = world.reads.recall(&address.home).unwrap();
    assert_eq!(after.len(), 2, "the changed shape must append: {after:?}");
    let original = after.iter().find(|fact| fact.address() == address).unwrap();
    assert_eq!(original.fields.get("agent").map(String::as_str), Some("a2"));
    assert_eq!(
        original.fields.get("seat").map(String::as_str),
        Some("front")
    );
    let appended = after.iter().find(|fact| fact.address() != address).unwrap();
    assert_eq!(appended.fields.get("agent").map(String::as_str), Some("a3"));
}

/// **What a call said, whether it answered or refused.** A refusal is an error of the
/// protocol; its word and its message are what a caller reads, so they are read as a body.
pub(crate) fn told<T: crate::harness::TestReply>(
    answered: Result<T, rmcp::ErrorData>,
) -> serde_json::Value {
    match answered {
        Ok(result) => crate::harness::json_of(&result),
        Err(refused) => {
            let mut body = refused.data.clone().unwrap_or_default();
            body["how_to_proceed"] = refused.message.to_string().into();
            body
        }
    }
}
