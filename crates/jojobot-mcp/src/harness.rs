//! **A `Jojobot` under test, and how to read what it answered.**
//!
//! Two halves, and they are one contract: build a handler wired to the doubles
//! a test needs, and decode the `CallToolResult` it hands back. Every context's
//! tests reach for both, which is what makes this a shared file rather than a
//! drawer — the fixtures that are ABOUT a context live in that context's own
//! `testing` module.
//!
//! Test-only, and declared by `lib.rs`.

use super::*;
use crate::memory::testing::{SpySearch, add_args};
use jojobot_domain::log::mail::Mail;
use jojobot_domain::testing::*;
use serde_json::json;

/// **The identity a fixture writes as.** Every memory write needs one now, and
/// nearly every test here performs a write as an ordinary identified caller —
/// so the argument builders carry this rather than making 140 call sites say
/// the same thing.
///
/// **A test that means ANONYMOUS says so explicitly**, by building its args
/// with `sid: None` instead of reaching for a builder. That is what keeps the
/// default honest: a case about anonymity that went through a builder would
/// carry an identity and pass while testing nothing.
pub(crate) const TEST_SID: &str = "sk-testtesttesttesttesttestte";

/// The public name of the run [`TEST_SID`] opens.
pub(crate) const TEST_RUN: &str = "tsttst";

/// What the process keeps beside the log, empty. The run of [`TEST_SID`] is in the log of every
/// world here ([`Served::of`]), so nothing has to exist in the store for a fixture to write.
pub(crate) fn seeded_registry() -> Arc<sid::SessionRegistry> {
    Arc::default()
}

thread_local! {
    /// The id the next thing made on this thread is given.
    static NEXT_ID: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// **Make `bot` under its handle as its id.** The run of [`TEST_SID`] is noted before its bot is
/// made, so the note names a bot nothing has made by the handle it will wear.
pub(crate) async fn made_by_its_handle<T>(
    bot: &EntityId,
    making: impl std::future::Future<Output = T>,
) -> T {
    NEXT_ID.set(Some(bot.0.clone()));
    let made = making.await;
    NEXT_ID.set(None);
    made
}

/// Whether a case has given `bot` a run and has not made it.
fn ran_before_it_was_made(jojobot: &Jojobot, bot: &EntityId) -> bool {
    let (now, bot) = (
        jojobot.clock().now(),
        jojobot_domain::log::ObjectId(bot.0.clone()),
    );
    let runs = |view: jojobot_domain::log::projection::FamilyView<'_>| {
        jojobot_domain::log::sessions::live_runs(view.sessions, &bot, now)
    };
    jojobot
        .session_log
        .read(runs)
        .is_some_and(|runs| !runs.is_empty())
}

/// Note a run and its key in `log`, as a boot does before the run writes.
fn note_run(log: &jojobot_domain::log::sessions::Sessions, run: &str, bot: &str, key: &str) {
    let (run, bot) = (jojobot_domain::log::RunId(run.into()), EntityId(bot.into()));
    on_a_runtime(log.stage_key(run, bot, key, jiff::Timestamp::now())).expect("the run is noted");
}

/// **The key of a fresh run of `bot`**, noted in this handler's log.
pub(crate) fn key_of_a_run(jojobot: &Jojobot, bot: &str) -> String {
    let (run, key) = (
        jojobot_domain::handle::draw(jojobot_domain::session::RUN_LEN),
        jojobot_domain::session::mint_key(),
    );
    note_run(&jojobot.session_log, &run, bot, &key);
    key
}

/// **One decision of this handler's own**, as jojobot makes it for itself.
pub(crate) async fn on_a_turn<T: Send + 'static>(
    jojobot: &Jojobot,
    decide: impl FnOnce(
        &mut jojobot_domain::log::claims::turn::Turn<'_>,
    ) -> Result<T, jojobot_domain::memory::MemoryError>
    + Send
    + 'static,
) -> Result<T, jojobot_domain::memory::MemoryError> {
    let job = crate::memory::capture_job::engine_capture_job(jojobot.clock());
    jojobot
        .decided(job, None, |turn| Ok((decide(turn)?, String::new())))
        .await
}

/// A voucher as the engine keeps one.
pub(crate) async fn issue_voucher(
    jojobot: &Jojobot,
    voucher: jojobot_domain::voucher::Voucher,
    today: jiff::civil::Date,
) -> EntityId {
    on_a_turn(jojobot, move |turn| {
        turn.keep(
            EntityKind::VOUCHER,
            voucher.fields(),
            "a voucher".into(),
            today,
        )
    })
    .await
    .expect("the voucher is kept")
}

/// The runs of `bot` whose key still opens them.
pub(crate) fn held_runs(
    jojobot: &Jojobot,
    bot: &EntityId,
) -> Vec<jojobot_domain::log::sessions::Held> {
    let now = jojobot.clock().now();
    let runs = jojobot.session_log.read(|view| {
        let bot = view.claims.resolve(bot.as_str())?;
        Some(jojobot_domain::log::sessions::live_runs(
            view.sessions,
            bot,
            now,
        ))
    });
    runs.expect("the State is lent").unwrap_or_default()
}

/// **The fixture handle, in whatever handler you hand it.**
pub(crate) fn writing_as(_: &Jojobot) -> String {
    TEST_SID.to_string()
}

/// **A key for a run of `bot`, in whatever handler you hand it**, noted in its log: deterministic,
/// idempotent, and with no session card, so a case that counts a bot's runs counts
/// none for it. For a case that has a bot write its own thoughts: a connection
/// claim another identity writes on a bot is an ordinary claim.
pub(crate) fn writing_as_bot(jojobot: &Jojobot, bot: &str) -> String {
    let alphabet = jojobot_domain::session::SID_ALPHABET;
    // **Every character of the handle goes into the draw**, so two bots whose
    // handles share a prefix still get different names.
    let mut state: u64 = bot.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let mut drawn = |len: usize| -> String {
        (0..len)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                alphabet[((state >> 33) as usize) % alphabet.len()] as char
            })
            .collect()
    };
    let key = format!("sk-{}", drawn(26));
    let run = drawn(6);
    if jojobot.run_opened(&key).is_none() {
        note_run(&jojobot.session_log, &run, bot, &key);
    }
    key
}

/// **The served stack's way of holding a thing, booted where a case has no runtime to
/// wait on**: `Writes` and `Reads` over one seam over an in-memory log, booted on a
/// thread of its own so a constructor stays a plain function. Nothing in the boot waits
/// on anything but the log in memory.
pub(crate) fn served(
    supplied: &jojobot_domain::memory::owned::Provisions,
) -> jojobot_adapters::testing::log_harness::LogHarness {
    let shipped: Vec<_> = jojobot_domain::memory::kinds::shipped_declarations()
        .into_iter()
        .chain(crate::seed::shipped_types())
        .collect();
    served_declaring(supplied, &shipped)
}

/// [`served`], declaring `shipped` and nothing else: the shipped kinds are declared by the
/// boot, and the keys they carry are what `shipped` says.
fn served_declaring(
    supplied: &jojobot_domain::memory::owned::Provisions,
    shipped: &[jojobot_domain::memory::types::DeclaredType],
) -> jojobot_adapters::testing::log_harness::LogHarness {
    use jojobot_adapters::testing::log_harness::LogHarness;
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a runtime for the boot")
                    .block_on(LogHarness::boot(supplied, shipped))
            })
            .join()
            .expect("the boot of the served stack does not panic")
    })
}

/// **One world a handler and its reconnections share**: the reads and the writes over one
/// seam over an in-memory log. Cloning it gives another handle on the same world, which is
/// what a second connection to the same store is.
#[derive(Clone)]
pub(crate) struct Served {
    pub(crate) reads: jojobot_domain::log::claims::Reads,
    pub(crate) writes: jojobot_domain::log::claims::Writes,
    pub(crate) mail: Arc<Mail>,
    pub(crate) sessions: jojobot_domain::log::sessions::Sessions,
    pub(crate) counting: Arc<dyn jojobot_domain::usage::Counter>,
    harness: Arc<jojobot_adapters::testing::log_harness::LogHarness>,
    /// The indexes built over this world, filled again after a staged write: a staged write
    /// is raw events in the log, which the write verbs' publication never tells them of.
    indexes: Arc<std::sync::Mutex<Vec<Arc<jojobot_adapters::search::IndexedMemory>>>>,
}

impl Served {
    pub(crate) async fn unreadable_mail(
        &self,
        name: &jojobot_domain::mailbox::MailboxName,
        id: &jojobot_domain::mailbox::MessageId,
        why: &str,
    ) {
        self.harness.unreadable_mail(name, id, why).await;
    }

    /// **Append mail events past the verbs**: how a case seeds imported mail.
    pub(crate) async fn submit_mail(&self, events: Vec<jojobot_domain::log::mail::MailEvent>) {
        self.harness.submit_mail(events).await;
    }

    /// The log this world writes to, so a case can read it or boot a second world over it.
    pub(crate) fn log(&self) -> &jojobot_domain::log::testing::InMemoryLog {
        self.harness.log()
    }

    /// The writer this world's verbs commit through.
    pub(crate) fn writer(&self) -> jojobot_adapters::writer::Writer {
        self.harness.writer()
    }

    /// **Append claims events as one batch**, past the verbs: how a case builds a
    /// world of production's size in one step rather than one write at a time.
    pub(crate) async fn submit_events(
        &self,
        events: Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>>,
    ) {
        self.harness.submit_events(events).await;
    }

    /// A world that declares the shipped kinds and no keys for them, as [`handler_bare`].
    pub(crate) fn bare() -> Served {
        Served::of(served_declaring(
            &jojobot_domain::memory::owned::Provisions::default(),
            &[],
        ))
    }

    /// A bare world whose sessions import has not completed: a case imports the runs an older
    /// build left with [`crate::session::testing::import_legacy_run`] and completes it.
    pub(crate) fn before_the_sessions_import() -> Served {
        use jojobot_adapters::testing::log_harness::LogHarness;
        Served::noting_no_run(std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .expect("a runtime for the boot")
                        .block_on(LogHarness::boot_before_the_sessions_import(
                            &jojobot_domain::memory::owned::Provisions::default(),
                            &[],
                        ))
                })
                .join()
                .expect("the boot of the served stack does not panic")
        }))
    }

    /// A world that declares the shipped kinds and no keys for them, and holds the records
    /// the build supplies, as a bare store that was told what the build supplies.
    pub(crate) fn bare_supplying(supplied: &jojobot_domain::memory::owned::Provisions) -> Served {
        Served::of(served_declaring(supplied, &[]))
    }

    /// The world the plain handler runs over: the shipped kinds with their keys and the
    /// shipped types.
    pub(crate) fn plain() -> Served {
        Served::of(served(&jojobot_domain::memory::owned::Provisions::default()))
    }

    pub(crate) fn of(harness: jojobot_adapters::testing::log_harness::LogHarness) -> Served {
        note_run(&harness.sessions, TEST_RUN, "bot:otto", TEST_SID);
        Served::noting_no_run(harness)
    }

    fn noting_no_run(harness: jojobot_adapters::testing::log_harness::LogHarness) -> Served {
        let drawn = || {
            NEXT_ID
                .take()
                .unwrap_or_else(|| jojobot_domain::handle::draw(16))
        };
        Served {
            reads: harness.reads.clone(),
            writes: harness.writes.clone().drawing(Arc::new(drawn)),
            mail: harness.mail.clone(),
            sessions: harness.sessions.clone(),
            counting: harness.counting.clone(),
            harness: Arc::new(harness),
            indexes: Default::default(),
        }
    }

    /// Fill the indexes built over this world from the State as it stands, after a write
    /// staged as raw events.
    fn reindex(&self) {
        let indexes = self
            .indexes
            .lock()
            .expect("the indexes are not poisoned")
            .clone();
        for index in indexes {
            on_a_runtime(index.rebuild()).expect("the index fills");
        }
    }

    /// **The permanent identity a handle's thing is stored under**: the id a stored mention of
    /// the thing carries behind its mark.
    pub(crate) fn key_of(&self, handle: &str) -> String {
        self.harness
            .read_claims(|state| state.resolve(handle).map(|object| object.0.clone()))
            .unwrap_or_else(|| panic!("the thing is held by the State: {handle}"))
    }

    /// **The index over this world's State**, filled from it now, and filled again after a
    /// staged write like the others a case builds.
    pub(crate) async fn indexed(&self) -> Arc<jojobot_adapters::search::IndexedMemory> {
        let indexed = Arc::new(self.harness.indexed().await);
        self.indexes
            .lock()
            .expect("the indexes are not poisoned")
            .push(indexed.clone());
        indexed
    }

    /// What each run was taught, as this world's log holds it.
    pub(crate) fn teachings(&self) -> Arc<dyn jojobot_domain::teaching::Teachings> {
        Arc::new(jojobot_adapters::teaching_log::LoggedTeachings::on_writer(
            self.writer(),
        ))
    }

    /// The two handles a handler is built over: this world's reads and writes.
    pub(crate) fn ports(&self) -> crate::MemoryPorts {
        crate::MemoryPorts {
            reads: self.reads.clone(),
            writes: self.writes.clone(),
            sessions: self.sessions.clone(),
            counting: self.counting.clone(),
        }
    }

    /// **The ledger of spent request ids over this world's State**, the port a handler is
    /// built with (`with_requests`) so a call sent again under an id finds what the writes
    /// of the world spent.
    pub(crate) fn requests(&self) -> Arc<jojobot_domain::request::Ledger> {
        self.harness.requests()
    }

    /// **How many renewals of a role's lease the world has kept in place**: a renewal
    /// appends nothing to the log, so this is where one is counted.
    pub(crate) fn lease_renewals(&self) -> usize {
        self.harness.lease_home().renewals()
    }

    /// **This world with its write verbs committing through a wrapped port**, so a case can
    /// make the commit give way or fail, as a store does. The reads, the State and the
    /// log are the same ones; only the port the verbs commit through changes.
    pub(crate) fn over(
        &self,
        wrap: impl FnOnce(
            Arc<dyn jojobot_domain::log::projection::FamilyPort>,
        ) -> Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    ) -> Served {
        let writes = jojobot_domain::log::claims::Writes::over_log(
            wrap(self.harness.port()),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(self.harness.writer().serial());
        Served {
            reads: self.reads.clone(),
            writes,
            mail: self.mail.clone(),
            sessions: self.sessions.clone(),
            counting: self.counting.clone(),
            harness: self.harness.clone(),
            indexes: self.indexes.clone(),
        }
    }

    /// **A type held as an older build kept it**, which no verb can declare now: the
    /// declaration enters the log as the event a declaration is, without the guard of the verb.
    /// **It is for standing up damage, never for convenience.**
    pub(crate) fn stored_type_past_the_guard(
        &self,
        declared: jojobot_domain::memory::types::DeclaredType,
    ) {
        let events = jojobot_domain::log::claims::type_change::type_declaration_events(
            None,
            &declared.normalized(),
            jiff::Timestamp::now(),
            None,
        );
        on_a_runtime(self.harness.submit_events(events));
    }

    /// **The records of a bot that the rules index is asked about**: two rules, a review mark, the
    /// working-on of the bot and a settings sentence, written through the verbs of this world.
    /// The fixture of the contract, over the log.
    pub(crate) async fn rules_index_records(&self) -> Vec<jojobot_domain::memory::Fact> {
        use jojobot_domain::memory::{EntityId, NewEntity};
        const BOT: &str = "bot:smithers";
        let bot = EntityId(BOT.into());
        for handle in ["work:delta", BOT] {
            self.writes
                .add_entity(NewEntity::new(EntityId(handle.into()), handle, "a fixture"))
                .await
                .expect("the entity is added")
                .written()
                .expect("the entity is not blocked");
        }
        let mut written = Vec::new();
        for (words, fields, sets) in [
            (
                "A carried rule".to_string(),
                vec![("starred", "true")],
                vec![],
            ),
            ("An unseated rule".to_string(), vec![], vec![]),
            (
                format!("Reviewed @{BOT}."),
                vec![("review_mark", "true")],
                vec![],
            ),
            (
                "What this bot is working on now".to_string(),
                vec![("working_on", "work:delta")],
                vec!["working_on"],
            ),
            (
                format!("Set example_mode on @{BOT}."),
                vec![("example_mode", "on")],
                vec!["example_mode"],
            ),
        ] {
            let fact = self
                .writes
                .capture(
                    build_new_fact(bot.clone(), words, jiff::civil::date(2026, 7, 1))
                        .with_fields(
                            fields
                                .into_iter()
                                .map(|(key, value)| (key.into(), value.into()))
                                .collect(),
                        )
                        .with_sets(sets.into_iter().map(String::from).collect()),
                )
                .await
                .expect("the record is captured")
                .written()
                .expect("the record is not blocked");
            written.push(fact.id.clone());
        }
        self.reads
            .recall(&bot)
            .expect("the bot reads")
            .into_iter()
            .filter(|fact| written.contains(&fact.id))
            .collect()
    }

    /// **The run each declaration of the type `name` was written under**, oldest first, as the
    /// event envelopes of the log say: `None` for a declaration with no run behind it. A
    /// declaration the State already held appends nothing, so it is not listed twice.
    pub(crate) fn runs_that_declared(&self, name: &str) -> Vec<Option<String>> {
        use jojobot_domain::log::claims::ClaimEvent;
        use jojobot_domain::log::{LogStore, Position};
        let batches = on_a_runtime(self.harness.log().read_from(Position(0), 100_000))
            .expect("the log reads");
        batches
            .iter()
            .flat_map(|batch| batch.members().iter())
            .filter_map(|member| jojobot_adapters::claims_log::codec::decode_own(member).ok()?)
            .filter_map(|event| match &event.payload {
                ClaimEvent::TypeDeclared { declaration, .. } if declaration.name == name => {
                    Some(event.run.as_ref().map(|run| run.0.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// **Damage the merge chain of a thing as a log can hold it**: a merge whose folded and
    /// surviving objects are one. No verb writes one, so a case that wants a thing the State
    /// cannot serve stands it up here. A read of the thing is the store's to answer, and
    /// the State has no store to ask.
    pub(crate) fn damage_the_merge_chain_of(&self, handle: &str) {
        let object = self.harness.read_claims(|state| {
            state
                .resolve(handle)
                .unwrap_or_else(|| panic!("the thing to damage is there: {handle}"))
                .clone()
        });
        let event = jojobot_domain::log::claims::emit::merge(
            object.clone(),
            object,
            Vec::new(),
            Vec::new(),
            &Default::default(),
        );
        on_a_runtime(self.harness.submit_events(vec![event]));
    }

    /// **Keys on a thing that no verb would write**, staged as one claim of the thing with a
    /// write of each key, the way the fake store staged them. The
    /// claim is an inference, so a case about the keys is not also a case about who may edit
    /// the operator's words. Each key is written as a setting on the thing, in the place
    /// after the writes the thing already holds.
    pub(crate) fn fields_past_the_guard(&self, handle: &str, fields: &[(&str, &str)]) {
        let events = staged_fields_events(&self.harness, handle, fields);
        on_a_runtime(self.harness.submit_events(events));
        self.reindex();
    }

    /// A browse fixture's object, bypassing name admission with the two events
    /// an admitted creation emits.
    pub(crate) async fn place_past_the_guard(&self, id: &EntityId) {
        use jojobot_domain::log::claims::import::live;
        use jojobot_domain::log::claims::{ClaimEvent, KindId, ObjectBody};
        let object = jojobot_domain::log::ObjectId(format!("staged-{id}"));
        let at = jiff::Timestamp::now();
        self.harness
            .submit_events(vec![
                live(
                    ClaimEvent::ObjectCreated {
                        object: object.clone(),
                        body: ObjectBody {
                            kind: KindId("place".into()),
                            parent: None,
                            name: id.slug().into(),
                            source: "user-named".into(),
                            aliases: Vec::new(),
                            boot: Some("on-demand".into()),
                            metadata: Default::default(),
                            archived: false,
                            bound_to: None,
                        },
                    },
                    at,
                    None,
                ),
                live(
                    ClaimEvent::AddressBound {
                        object,
                        address: id.to_string(),
                    },
                    at,
                    None,
                ),
            ])
            .await;
    }

    /// A historical claim under a folded identity, absent from its merge map.
    pub(crate) fn stray_claim_under(
        &self,
        folded: &EntityId,
        content: &str,
    ) -> jojobot_domain::memory::FactAddress {
        let home = self
            .harness
            .read_claims(|state| state.wearer_of(folded.as_str()).cloned())
            .expect("the folded identity exists");
        let mut events = staged_fields_events(&self.harness, folded.as_str(), &[]);
        let jojobot_domain::log::claims::ClaimEvent::RecordCreated { claim, .. } =
            &mut events[0].payload
        else {
            panic!("the staged claim starts with its creation");
        };
        claim.home = home;
        claim.label = "f101".into();
        claim.content = content.into();
        on_a_runtime(self.harness.submit_events(events));
        jojobot_domain::memory::FactAddress::new(
            folded.clone(),
            jojobot_domain::memory::FactId("f101".into()),
        )
    }

    /// **This world with a write of keys queued ahead of the next verb's work**, as a second
    /// session writing between what a verb read before it entered the writer and what the
    /// writer decides. The staged write is built over the State as it stands when the verb's
    /// work comes to the front of the queue, lands once, and the work then decides over the
    /// State it left. A write landing after the decision and before the commit is not a state
    /// the one writer produces, so there is no helper for it.
    pub(crate) fn racing_a_write_ahead_in_the_queue(
        &self,
        handle: &'static str,
        fields: &'static [(&'static str, &'static str)],
    ) -> Served {
        let harness = self.harness.clone();
        let queue = harness.writer().serial();
        let armed = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let raced: jojobot_domain::log::claims::Serial = {
            let harness = harness.clone();
            Arc::new(move |work| {
                let (queue, harness, armed) = (queue.clone(), harness.clone(), armed.clone());
                Box::pin(async move {
                    if armed.swap(false, std::sync::atomic::Ordering::SeqCst) {
                        harness
                            .submit_events(staged_fields_events(&harness, handle, fields))
                            .await;
                    }
                    queue(work).await
                })
            })
        };
        let writes = jojobot_domain::log::claims::Writes::over_log(
            self.harness.port(),
            jojobot_domain::clock::Clock::Real,
        )
        .serialised_by(raced);
        Served {
            reads: self.reads.clone(),
            writes,
            mail: self.mail.clone(),
            sessions: self.sessions.clone(),
            counting: self.counting.clone(),
            harness: self.harness.clone(),
            indexes: self.indexes.clone(),
        }
    }
}

/// **The events that stage keys on a thing**: one claim of the thing with a write of each
/// key, the way the fake store staged them.
fn staged_fields_events(
    harness: &jojobot_adapters::testing::log_harness::LogHarness,
    handle: &str,
    fields: &[(&str, &str)],
) -> Vec<jojobot_domain::log::Event<jojobot_domain::log::claims::ClaimEvent>> {
    use jojobot_domain::log::RecordId;
    use jojobot_domain::log::claims::import::live;
    use jojobot_domain::log::claims::{ClaimEvent, FieldValue, KeyId};
    use jojobot_domain::memory::WriteClass;

    let at = jiff::Timestamp::now();
    let (home, label, held) = harness.read_claims(|state| {
        let home = state
            .resolve(handle)
            .unwrap_or_else(|| panic!("the thing to stage keys on is there: {handle}"))
            .clone();
        let held: Vec<usize> = fields
            .iter()
            .map(|(key, _)| {
                state
                    .write_positions(&home, &KeyId((*key).to_string()))
                    .len()
            })
            .collect();
        // The label the next claim of the thing wears, so a case addresses it as it
        // would one a verb wrote.
        let label = format!("f{}", state.active_records(&home).len() + 1);
        (home, label, held)
    });
    let record = RecordId(format!("staged-{handle}-{}", at.as_nanosecond()));
    let mut events = vec![live(
        ClaimEvent::RecordCreated {
            record: record.clone(),
            claim: build_claim_body(
                label,
                home.clone(),
                "staged past the guard",
                jiff::civil::date(2026, 8, 1),
            )
            .with_inserted_at(Some(at)),
        },
        at,
        None,
    )];
    for ((key, value), held) in fields.iter().zip(held) {
        events.push(live(
            ClaimEvent::FieldWritten {
                record: record.clone(),
                subject: home.clone(),
                key: KeyId((*key).to_string()),
                ordinal: held as u64 + 1,
                class: WriteClass::Sets,
                write: FieldValue::Set((*value).to_string()),
                targets: Vec::new(),
            },
            at,
            None,
        ));
    }
    events
}

/// **A port that gives up the thread before it settles and before it submits**, so two verbs
/// started together both read the State before either has committed. It is the interleaving
/// two calls make when a verb waits on the store, made certain; the log-world twin of a store
/// that yields between its steps.
pub(crate) struct YieldsAround {
    inner: Arc<dyn jojobot_domain::log::projection::FamilyPort>,
}

impl YieldsAround {
    pub(crate) fn wrapping() -> impl FnOnce(
        Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    ) -> Arc<dyn jojobot_domain::log::projection::FamilyPort> {
        |inner| Arc::new(YieldsAround { inner })
    }
}

impl jojobot_domain::log::projection::FamilyLender for YieldsAround {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(self.inner.as_ref(), read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::projection::FamilyPort for YieldsAround {
    async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
        tokio::task::yield_now().await;
        self.inner.settle().await
    }

    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }

    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        members: Vec<jojobot_domain::log::projection::Member>,
        at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        tokio::task::yield_now().await;
        self.inner.submit(receipt, members, at).await
    }
}

/// **A port that holds the next commit on a gate the case keeps**, after the verb has decided
/// and before the commit lands: the log-world twin of a store call held between a read and the
/// write built on it. It yields like [`YieldsAround`], so a second verb can run meanwhile.
pub(crate) struct HoldsTheNextCommit {
    inner: Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    gate: Arc<crate::memory::testing::ListingPause>,
}

impl HoldsTheNextCommit {
    pub(crate) fn wrapping(
        gate: Arc<crate::memory::testing::ListingPause>,
    ) -> impl FnOnce(
        Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    ) -> Arc<dyn jojobot_domain::log::projection::FamilyPort> {
        move |inner| {
            Arc::new(HoldsTheNextCommit {
                inner: YieldsAround::wrapping()(inner),
                gate,
            })
        }
    }
}

impl jojobot_domain::log::projection::FamilyLender for HoldsTheNextCommit {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(self.inner.as_ref(), read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::projection::FamilyPort for HoldsTheNextCommit {
    async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.settle().await
    }

    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }

    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        members: Vec<jojobot_domain::log::projection::Member>,
        at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        self.gate.hold().await;
        self.inner.submit(receipt, members, at).await
    }
}

/// **A port that stops taking writes partway through a run of them**: the commits before
/// `fails_from` (counting from 1) land and every one from it on fails with a store error,
/// while every read and every settle answers. It is the log-world twin of a store that
/// stops taking writes: a commit is one append, so what is counted is commits, not claims.
pub(crate) struct FailsFromCommit {
    inner: Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    fails_from: usize,
    cause: crate::memory::testing::Cause,
    seen: std::sync::atomic::AtomicUsize,
}

impl FailsFromCommit {
    pub(crate) fn wrapping(
        fails_from: usize,
    ) -> impl FnOnce(
        Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    ) -> Arc<dyn jojobot_domain::log::projection::FamilyPort> {
        FailsFromCommit::wrapping_for(fails_from, crate::memory::testing::Cause::Outage)
    }

    /// [`FailsFromCommit::wrapping`], failing with the stated cause: an outage or
    /// a refusal by a rule.
    pub(crate) fn wrapping_for(
        fails_from: usize,
        cause: crate::memory::testing::Cause,
    ) -> impl FnOnce(
        Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    ) -> Arc<dyn jojobot_domain::log::projection::FamilyPort> {
        move |inner| {
            Arc::new(FailsFromCommit {
                inner,
                fails_from,
                cause,
                seen: Default::default(),
            })
        }
    }
}

impl jojobot_domain::log::projection::FamilyLender for FailsFromCommit {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(self.inner.as_ref(), read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::projection::FamilyPort for FailsFromCommit {
    async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.settle().await
    }

    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }

    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        members: Vec<jojobot_domain::log::projection::Member>,
        at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        let nth = self.seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        if nth >= self.fails_from {
            // A port that fails a commit tells the reservation, as the seam's port does: the
            // id stays unspent and a resend finds the part open.
            if let Some((reservation, _)) = receipt {
                reservation.failed();
            }
            return Err(match self.cause {
                crate::memory::testing::Cause::Outage => {
                    jojobot_domain::log::LogError::Store("the store stopped taking writes".into())
                }
                crate::memory::testing::Cause::Refusal(what) => {
                    jojobot_domain::log::LogError::Refused(what.into())
                }
                crate::memory::testing::Cause::Conflict => jojobot_domain::log::LogError::Conflict,
            });
        }
        self.inner.submit(receipt, members, at).await
    }
}

/// **A port that fails the commit that releases a role**, and passes the rest. A release is
/// the write that blanks the holder of a role. A refused commit tells its reservation, as the
/// seam's port does.
pub(crate) struct FailsRoleRelease {
    inner: Arc<dyn jojobot_domain::log::projection::FamilyPort>,
}

impl FailsRoleRelease {
    pub(crate) fn wrapping(
        inner: Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    ) -> Arc<dyn jojobot_domain::log::projection::FamilyPort> {
        Arc::new(FailsRoleRelease { inner })
    }
}

/// Whether the event blanks the holder of a role.
fn releases_a_role(member: &jojobot_domain::log::projection::Member) -> bool {
    use jojobot_domain::log::claims::{ClaimEvent, FieldValue};
    let jojobot_domain::log::projection::Member::Claims(event) = member else {
        return false;
    };
    let ClaimEvent::FieldWritten { key, write, .. } = &event.payload else {
        return false;
    };
    let blank = match write {
        FieldValue::Clear => true,
        FieldValue::Set(value) => value.is_empty(),
        FieldValue::Removed => false,
    };
    blank && key.0 == jojobot_domain::session::ROLE_HOLDER
}

impl jojobot_domain::log::projection::FamilyLender for FailsRoleRelease {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        jojobot_domain::log::projection::FamilyLender::lend(self.inner.as_ref(), read)
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::projection::FamilyPort for FailsRoleRelease {
    async fn settle(&self) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.settle().await
    }

    fn needs_the_writer(&self) -> bool {
        self.inner.needs_the_writer()
    }

    async fn submit(
        &self,
        receipt: Option<(jojobot_domain::request::Reservation, String)>,
        members: Vec<jojobot_domain::log::projection::Member>,
        at: jiff::Timestamp,
    ) -> Result<(), jojobot_domain::log::LogError> {
        if members.iter().any(releases_a_role) {
            if let Some((reservation, _)) = receipt {
                reservation.failed();
            }
            return Err(jojobot_domain::log::LogError::Store(
                "a role cannot be released".into(),
            ));
        }
        self.inner.submit(receipt, members, at).await
    }
}

/// **A plain handler over a world a case holds**, so a second connection to the same store
/// can differ from the first only by the port it commits through ([`Served::over`]).
pub(crate) fn handler_on(served: &Served) -> Jojobot {
    handler_over(&served, Arc::new(SpySearch::default()), seeded_registry())
}

/// [`handler_on`] over the registry the case gives it, so two connections that share one
/// registry share what hangs on it, as two connections of one process do.
pub(crate) fn handler_on_registry(
    served: &Served,
    registry: Arc<crate::sid::SessionRegistry>,
) -> Jojobot {
    handler_over(&served, Arc::new(SpySearch::default()), registry)
}

/// A handler over a world: its log, its mail and what it taught.
fn handler_over(
    served: &Served,
    search: Arc<dyn jojobot_domain::memory::search::Search>,
    registry: Arc<sid::SessionRegistry>,
) -> Jojobot {
    Jojobot::new(
        served.ports(),
        search,
        served.mail.clone(),
        served.teachings(),
        registry,
    )
}

/// [`handler_on`] with the search port a case gives it, so a type-only question is answered
/// by the port with the hits the case chose.
pub(crate) fn handler_on_searching(served: &Served, search: Arc<SpySearch>) -> Jojobot {
    handler_over(served, search, seeded_registry())
}

/// Run `future` to its end on a thread of its own, so a synchronous test constructor can
/// call an async harness verb inside or outside a runtime.
pub(crate) fn on_a_runtime<T: Send>(future: impl std::future::Future<Output = T> + Send) -> T {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a runtime for the staging")
                    .block_on(future)
            })
            .join()
            .expect("the staging does not panic")
    })
}

/// **The plain handler and the world it runs over**, so a case can stage a state the verbs
/// refuse to write ([`Served::fields_past_the_guard`]) and read it back through the handler.
pub(crate) fn handler_staged() -> (Jojobot, Served) {
    let served = Served::plain();
    let jojobot = handler_over(&served, Arc::new(SpySearch::default()), seeded_registry());
    (jojobot, served)
}

pub(crate) fn handler() -> Jojobot {
    let served = Served::plain();
    handler_over(&served, Arc::new(SpySearch::default()), seeded_registry())
}

/// **A handler over a store that declares no keys for the shipped kinds** — the
/// plain handler as it was before it was seeded. It enforces no vocabulary, so
/// it is for a case that is not about one and that a seeded store cannot hold
/// for a stated reason. Name that reason where it is used.
pub(crate) fn handler_bare() -> Jojobot {
    let served = Served::bare();
    handler_over(&served, Arc::new(SpySearch::default()), seeded_registry())
}

/// **A handler over a world that declares `shipped` and nothing else.** A type named for a
/// kind licenses that kind alone, and no caller can declare one, so a case about what a
/// kind's type licenses declares it here, as the build does.
pub(crate) fn handler_declaring(
    shipped: &[jojobot_domain::memory::types::DeclaredType],
) -> Jojobot {
    let supplied = jojobot_domain::memory::owned::Provisions::default();
    let served = Served::of(served_declaring(&supplied, shipped));
    handler_over(&served, Arc::new(SpySearch::default()), seeded_registry())
}

/// **A handler over a store with the mention layer in front of it**, which is how
/// `main` wires every store. A find and replace is applied by that layer and by
/// no other, so a case about one is built here: over the bare store it would be
/// handed an edit nothing applies.
pub(crate) fn handler_with_mentions() -> Jojobot {
    // The handle over the log runs the mention step itself, so this is the plain handler.
    handler()
}

/// **A handler wrapped in what this crate's OWN `provisions()` ships**, the
/// same decorator `main.rs` wraps the real store in.
///
/// [`handler`] never sees a shipped provision at all — its store declares the
/// shipped kinds' keys but holds no supplied record, so a shipped view or a
/// shipped charter is a stand-in the test declares for itself. That proves the mechanism a shipped provision runs through, never
/// the shipped data itself: a typo in `views.rs`'s handle, or a shipped
/// `shows` key nobody meant to ship, would still pass every case built on
/// [`handler`]. This is the one seam that can go red on the data.
pub(crate) fn handler_shipped() -> Jojobot {
    let served = Served::of(served(&crate::provisions()));
    handler_over(&served, Arc::new(SpySearch::default()), seeded_registry())
}

/// **[`handler_shipped`] over a store that already holds a row at each of these
/// handles the build supplies**: a record the store has adopted, which every verb
/// treats as a stored thing. **The served store
/// holds no row for a record the build still supplies**, so this is not the
/// shape of a freshly shipped record. The rows are written before the store is
/// told what the build supplies, the order a new build meets a row an earlier one
/// left.
pub(crate) async fn handler_shipped_over_stored_rows(handles: &[&str]) -> Jojobot {
    use jojobot_adapters::testing::log_harness::LogHarness;
    use jojobot_domain::memory::NewEntity;
    // **The served stack's own way of holding a thing: the log.** The rows go in through
    // the write verbs of a first boot that supplies nothing, and a second boot over the
    // same log is told what the build supplies, in the order a new build meets a row an
    // earlier one left.
    let shipped: Vec<_> = jojobot_domain::memory::kinds::shipped_declarations()
        .into_iter()
        .chain(crate::seed::shipped_types())
        .collect();
    let first = LogHarness::boot(
        &jojobot_domain::memory::owned::Provisions::default(),
        &shipped,
    )
    .await;
    for handle in handles {
        let id = jojobot_domain::memory::EntityId((*handle).to_string());
        let supplied = crate::provisions();
        let (entity, kept) = supplied
            .record_for(&id)
            .expect("the build supplies a record at the handle");
        first
            .writes
            .add_entity(NewEntity::new(id.clone(), entity.name.clone(), "the boot"))
            .await
            .expect("the log takes the entity")
            .written()
            .expect("the entity is not blocked");
        // **A row reads back only its own keys** (rule 508), so the row the boot
        // leaves holds the keys the build ships.
        let mut keys = build_new_fact(
            id,
            "Shipped with the build.",
            jiff::civil::date(2026, 11, 9),
        );
        keys.sets = kept.keys().cloned().collect();
        keys.fields = kept.clone();
        first
            .writes
            .capture(keys)
            .await
            .expect("the shipped keys are written")
            .written()
            .expect("the shipped keys are not blocked");
    }
    let harness = LogHarness::boot_over(first.log().clone(), &crate::provisions(), &shipped).await;
    handler_over(
        &Served::of(harness),
        Arc::new(SpySearch::default()),
        seeded_registry(),
    )
}

/// **A stack booted on the log the way the binary boots one**: the shipped kinds and
/// declarations, the records the build supplies, and then the startup seeding passes
/// (the shipped identities with their boxes, the instance record, the shipped types),
/// so a case that expects `bot:assistant` or `topic:instance` finds them. The
/// mailboxes are the ones the identities' boxes open in.
pub(crate) async fn log_booted(
    clock: jojobot_domain::clock::Clock,
) -> jojobot_adapters::testing::log_harness::LogHarness {
    let shipped: Vec<_> = jojobot_domain::memory::kinds::shipped_declarations()
        .into_iter()
        .chain(crate::seed::shipped_types())
        .collect();
    let harness = jojobot_adapters::testing::log_harness::LogHarness::boot_at(
        clock,
        &crate::provisions(),
        &shipped,
    )
    .await;
    crate::seed::startup_seeds(&harness.writes, &harness.reads, &harness.mail, &clock).await;
    harness
}

/// **[`handler_shipped`] with the real index in front of it**, in the order
/// `main.rs` wires them: the index over the store that already answers for
/// what the build supplies.
pub(crate) fn handler_shipped_indexed() -> Jojobot {
    let served = Served::of(served(&crate::provisions()));
    indexed_over(&served, jojobot_domain::attention::shipped())
}

/// **A handler wired with `mention::Mentioning` in front of memory**, the
/// same decorator `jojobot/src/wiring.rs` wraps the real store in.
///
/// [`handler`]'s store is bare: a mention written through it stores the raw
/// `@kind:slug` text a caller typed rather than the row's permanent badge,
/// so anything reading it back — including a `follow` walk's mention
/// reversal — sees ordinary words, not a link. That is the right store for
/// a case about something else; a case about mentions themselves needs this
/// one, or it is proving the mechanism against a store production never
/// runs.
pub(crate) fn handler_mentioning() -> Jojobot {
    // The handle over the log runs the mention step itself, so this is the plain handler.
    handler()
}

/// **A handler wrapped in one shipped field default of the test's own
/// choosing** — for a case about the mechanism, never the real shipped data
/// [`handler_shipped`] proves.
pub(crate) fn handler_field_provisioned(at: EntityId, key: &str, value: &str) -> Jojobot {
    let supplied = jojobot_domain::memory::owned::Provisions::new(vec![
        jojobot_domain::memory::owned::Provision::field(at, key, value),
    ]);
    let served = Served::of(served(&supplied));
    handler_over(&served, Arc::new(SpySearch::default()), seeded_registry())
}

/// [`handler_indexed_on`] reading through `reads`, a wrapped copy of the world's reads.
pub(crate) fn handler_indexed_reading(
    served: &Served,
    reads: jojobot_domain::log::claims::Reads,
) -> Jojobot {
    indexed_over_reads(served, reads, jojobot_domain::attention::shipped())
}

/// **The indexed handler over a world a case holds**: the search port is the real index over the
/// State of `served`, and a write through the world reaches it.
pub(crate) fn handler_indexed_on(served: &Served) -> Jojobot {
    indexed_over(served, jojobot_domain::attention::shipped())
}

/// An indexed handler over a world of its own, with the world beside it so a case can
/// stage a state the verbs refuse to write.
pub(crate) fn handler_indexed_staged() -> (Jojobot, Served) {
    let served = Served::plain();
    let jojobot = indexed_over(&served, jojobot_domain::attention::shipped());
    (jojobot, served)
}

/// [`handler_indexed_staged`] without the world.
pub(crate) fn handler_indexed() -> Jojobot {
    handler_indexed_staged().0
}

/// [`handler_indexed`] told which carriers answer for a due moment.
pub(crate) fn handler_indexed_with_carriers(
    carriers: Vec<Box<dyn jojobot_domain::attention::Carrier>>,
) -> Jojobot {
    indexed_over(&Served::plain(), carriers)
}

/// **A handler whose search port is the real index over the State of `served`**: a write of
/// the world's verbs reaches the index through the writer, as it does in `main`.
fn indexed_over(
    served: &Served,
    carriers: Vec<Box<dyn jojobot_domain::attention::Carrier>>,
) -> Jojobot {
    indexed_over_reads(served, served.reads.clone(), carriers)
}

/// [`indexed_over`], with the index and the handler reading the State through `reads`, so a
/// case can wrap the reads and see every read the query layer makes.
fn indexed_over_reads(
    served: &Served,
    reads: jojobot_domain::log::claims::Reads,
    carriers: Vec<Box<dyn jojobot_domain::attention::Carrier>>,
) -> Jojobot {
    use jojobot_adapters::search::{IndexedMemory, Retrieval};
    let indexed = Arc::new(
        IndexedMemory::over_reads(reads.clone(), served.harness.writer()).expect("the index opens"),
    );
    on_a_runtime(indexed.rebuild()).expect("the index fills");
    served
        .indexes
        .lock()
        .expect("the indexes are not poisoned")
        .push(indexed.clone());
    let search = Arc::new(Retrieval::new(indexed.index(), vec![indexed.clone()]));
    Jojobot::carrying(
        crate::MemoryPorts {
            reads,
            writes: served.writes.clone(),
            sessions: served.sessions.clone(),
            counting: served.counting.clone(),
        },
        search,
        served.mail.clone(),
        served.teachings(),
        seeded_registry(),
        carriers,
    )
}

/// A handler whose search port is a spy the test keeps a handle on.
pub(crate) fn handler_with(spy: Arc<SpySearch>) -> Jojobot {
    let served = Served::plain();
    handler_over(&served, spy, seeded_registry())
}

/// **A tool called by its name with JSON.** A case here names the tool and the
/// JSON a caller sends, and not the argument struct of the tool.
///
/// The argument gates of the dispatch run first, and the JSON is decoded as the
/// router decodes it. A call that the gates or the decoding turn back holds
/// something no caller can send, so it panics. The verb then answers as itself:
/// it is not handed the raw input, so its receipt is not narrowed to it, and the
/// layers the dispatch adds are not there. A case about those sends a whole request.
impl Jojobot {
    /// **The receipt a caller is served, with what the call wrote beside it as the store holds
    /// it.** A caller reads it back with `recall`; a case asks both at once.
    async fn with_what_it_wrote(
        &self,
        verb: &str,
        arguments: serde_json::Value,
    ) -> Result<Answer, McpError> {
        use jojobot_domain::memory::{EntityId, FactAddress};
        let sent = arguments.as_object().cloned().unwrap_or_default();
        let answer = Box::pin(self.call_with_input(verb, arguments, sent)).await?;
        let (body, mut beside) = (answer.core(), serde_json::json!({}));
        let address = body["address"]
            .as_str()
            .and_then(|named| FactAddress::parse(named).ok());
        let held = address.and_then(|named| {
            let held = self.reads.recall(&named.home).ok()?;
            held.into_iter().find(|fact| fact.id == named.local)
        });
        let today = self.clock().today_in(&jiff::tz::TimeZone::UTC);
        let claim = held.map(|fact| stored_claim(&fact, today));
        let part = match verb {
            "add_entity" => Some("first_claim"),
            "update_entity" => Some("claim"),
            _ => None,
        };
        if let (Some(_), Some(id)) = (part, body["id"].as_str()) {
            let held = self.reads.scan_entity(&EntityId(id.into())).ok().flatten();
            if let Some(entity) = held.and_then(|held| held.entity) {
                beside = crate::memory::wire::entity_json(&entity);
            }
        }
        match (part, claim) {
            (Some(part), Some(claim)) => beside[part] = claim,
            (None, Some(claim)) => beside = claim,
            _ => {}
        }
        Ok(answer.beside(beside))
    }

    /// One of the four writes that narrow their receipt, with the raw input
    /// the router records beside the decoded arguments.
    pub(crate) async fn call_with_input(
        &self,
        verb: &str,
        arguments: serde_json::Value,
        input: serde_json::Map<String, serde_json::Value>,
    ) -> Result<Answer, McpError> {
        match verb {
            "add_entity" => {
                let mut args: rmcp::handler::server::wrapper::Parameters<
                    crate::memory::add_entity::AddEntityArgs,
                > = decoded(verb, arguments);
                args.0.receipt_input = Some(input);
                Box::pin(self.add_entity(args)).await
            }
            "capture" => {
                let args: rmcp::handler::server::wrapper::Parameters<
                    crate::memory::capture::CaptureArgs,
                > = decoded(verb, arguments);
                crate::memory::Halt::settle(Box::pin(self.say(args.0, input)).await)
            }
            "update_fact" => {
                let args: rmcp::handler::server::wrapper::Parameters<
                    crate::memory::update_fact::UpdateFactArgs,
                > = decoded(verb, arguments);
                crate::memory::Halt::settle(Box::pin(self.edit(args.0, input)).await)
            }
            "update_entity" => {
                let mut args: rmcp::handler::server::wrapper::Parameters<
                    crate::memory::update_entity::UpdateEntityArgs,
                > = decoded(verb, arguments);
                args.0.receipt_input = Some(input);
                Box::pin(self.update_entity(args)).await
            }
            _ => panic!("{verb}: this verb takes no raw input"),
        }
    }

    pub(crate) async fn call(
        &self,
        verb: &str,
        arguments: serde_json::Value,
    ) -> Result<Answer, McpError> {
        let serde_json::Value::Object(map) = &arguments else {
            panic!("{verb}: a tool takes an object of arguments, not {arguments}");
        };
        let mut request = CallToolRequestParams::new(verb.to_string()).with_arguments(map.clone());
        arguments::aliases::accept_names(&mut request);
        if let Some(refused) = self
            .unimplemented_arguments(&request)
            .or_else(|| self.missing_arguments(&request))
        {
            panic!("{verb}: no caller can send this: {}", text_of(&refused));
        }
        let arguments = serde_json::Value::Object(request.arguments.unwrap_or_default());
        match verb {
            "ping" => Box::pin(self.ping(decoded("ping", arguments))).await,
            "start_here" => Box::pin(self.start_here(decoded("start_here", arguments))).await,
            "add_entity" if arguments["kind"] == "bot" => {
                let handle = arguments["handle"].as_str().unwrap_or_default().trim();
                let bot = EntityId::new(EntityKind::BOT, handle.trim_start_matches("bot:"));
                let made = self.with_what_it_wrote(verb, arguments);
                match ran_before_it_was_made(self, &bot) {
                    true => made_by_its_handle(&bot, made).await,
                    false => made.await,
                }
            }
            "add_entity" => self.with_what_it_wrote(verb, arguments).await,
            "capture" => self.with_what_it_wrote(verb, arguments).await,
            "recall" => Box::pin(self.recall(decoded("recall", arguments))).await,
            "search" => Box::pin(self.search(decoded("search", arguments))).await,
            "update_fact" => self.with_what_it_wrote(verb, arguments).await,
            "retract" => Box::pin(self.retract(decoded("retract", arguments))).await,
            "list_entities" => {
                Box::pin(self.list_entities(decoded("list_entities", arguments))).await
            }
            "update_entity" => self.with_what_it_wrote(verb, arguments).await,
            "archive_entity" => {
                Box::pin(self.archive_entity(decoded("archive_entity", arguments))).await
            }
            "merge_entities" => {
                Box::pin(self.merge_entities(decoded("merge_entities", arguments))).await
            }
            "rename_entity" => {
                Box::pin(self.rename_entity(decoded("rename_entity", arguments))).await
            }
            "declare_type" => Box::pin(self.declare_type(decoded("declare_type", arguments))).await,
            "set_charter" => Box::pin(self.set_charter(decoded("set_charter", arguments))).await,
            "put_document" => Box::pin(self.put_document(decoded("put_document", arguments))).await,
            "read_document" => {
                Box::pin(self.read_document(decoded("read_document", arguments))).await
            }
            "post_message" => Box::pin(self.post_message(decoded("post_message", arguments))).await,
            "read_mailbox" => Box::pin(self.read_mailbox(decoded("read_mailbox", arguments))).await,
            "read_message" => Box::pin(self.read_message(decoded("read_message", arguments))).await,
            "mark_processed" => {
                Box::pin(self.mark_processed(decoded("mark_processed", arguments))).await
            }
            "list_sent" => Box::pin(self.list_sent(decoded("list_sent", arguments))).await,
            "journal" => Box::pin(self.journal(decoded("journal", arguments))).await,
            "wrap_session" => Box::pin(self.wrap_session(decoded("wrap_session", arguments))).await,
            "amend_journal" => {
                Box::pin(self.amend_journal(decoded("amend_journal", arguments))).await
            }
            "list_runs" => Box::pin(self.list_runs(decoded("list_runs", arguments))).await,
            _ => panic!("{verb} is not a tool"),
        }
    }
}

/// One call through the router of `server`, as the wire sends it.
pub(crate) async fn through_the_router(
    server: &Jojobot,
    verb: &str,
    arguments: serde_json::Value,
) -> serde_json::Value {
    use rmcp::{RoleServer, model::*, service::serve_directly, transport::OneshotTransport};
    let request = serde_json::from_value(serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": verb, "arguments": arguments}
    }))
    .unwrap();
    let (transport, mut replies) = OneshotTransport::<RoleServer>::new(request);
    let running = serve_directly(server.clone(), transport, Some(ClientInfo::default()));
    let response = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let reply = replies.recv().await.expect("the router answers");
            let value = serde_json::to_value(reply).unwrap();
            if value.get("result").is_some() || value.get("error").is_some() {
                break value;
            }
        }
    })
    .await
    .expect("one in-memory call finishes");
    running.cancel().await.unwrap();
    response
}

/// The arguments a tool publishes to a caller.
pub(crate) fn published_schema(verb: &str) -> serde_json::Value {
    let tools = Jojobot::tool_router();
    let tool = tools
        .get(verb)
        .unwrap_or_else(|| panic!("{verb} is not a tool"));
    serde_json::to_value(&tool.input_schema).expect("the schema serialises")
}

fn decoded<T: serde::de::DeserializeOwned>(
    verb: &str,
    arguments: serde_json::Value,
) -> rmcp::handler::server::wrapper::Parameters<T> {
    rmcp::handler::server::wrapper::Parameters(
        serde_json::from_value(arguments)
            .unwrap_or_else(|error| panic!("{verb}: no caller can send this: {error}")),
    )
}

/// Unit assertions render native parts; served-call cases use the MCP transport.
pub(crate) trait TestReply {
    fn text(&self) -> String;
    fn is_error(&self) -> bool;
}

impl TestReply for CallToolResult {
    fn text(&self) -> String {
        self.content
            .first()
            .and_then(|block| block.as_text())
            .map(|text| text.text.clone())
            .expect("a tool text block")
    }

    fn is_error(&self) -> bool {
        self.is_error == Some(true)
    }
}

impl TestReply for Answer {
    fn text(&self) -> String {
        crate::answer::compose::compose(
            self,
            crate::settings::budget(),
            &std::collections::BTreeSet::new(),
        )
        .served
        .to_string()
    }

    fn is_error(&self) -> bool {
        false
    }
}

pub(crate) fn text_of(result: &impl TestReply) -> String {
    result.text()
}

/// A claim as the store holds it, its words cut and its keys counted.
fn stored_claim(
    fact: &jojobot_domain::memory::Fact,
    as_of: jiff::civil::Date,
) -> serde_json::Value {
    const HOW: &str = "you wrote this claim. recall the subject to read it back, with its \
                       records and their addresses.";
    let mut body = crate::memory::wire::fact_json(fact, as_of, None);
    crate::answer::elide_prose(&mut body, "content", &fact.content, HOW);
    if let Some(details) = &fact.details {
        crate::answer::elide_prose(&mut body, "details", details, HOW);
    }
    if let Some(fields) = body.as_object_mut() {
        fields.insert("fields".into(), serde_json::Value::Null);
        fields.insert("fields_elided".into(), true.into());
        let set_count = fact
            .fields
            .keys()
            .filter(|key| fact.sets.contains(*key))
            .count();
        let own_count = fact
            .fields
            .keys()
            .filter(|key| !fact.sets.contains(*key))
            .count();
        fields.insert("fields_count".into(), own_count.into());
        if set_count > 0 {
            fields.insert("sets".into(), serde_json::Value::Null);
            fields.insert("sets_elided".into(), true.into());
            fields.insert("sets_count".into(), set_count.into());
        }
    }
    body
}

/// The JSON body of a tool result.
pub(crate) fn json_of(result: &impl TestReply) -> serde_json::Value {
    serde_json::from_str(&text_of(result)).expect("tool results carry a JSON body")
}

/// Deliver native test candidates through the call's teaching and held owner.
pub(crate) async fn delivered(
    jojobot: &Jojobot,
    answer: Answer,
    sid: Option<&str>,
    verb: &str,
) -> serde_json::Value {
    let CallToolResponse::Complete(result) = jojobot
        .answer_call(answer, &jojobot.call_context(sid, verb, false))
        .await
    else {
        panic!("the native answer completes");
    };
    json_of(&result)
}

/// A tool result the guard blocked: a **successful** call whose body says
/// nothing was written. Returns the body.
pub(crate) fn blocked(result: &impl TestReply) -> serde_json::Value {
    assert!(
        !result.is_error(),
        "'needs confirmation' is an answer, not a protocol failure: {}",
        text_of(result)
    );
    let body = json_of(result);
    assert_eq!(body["status"], "blocked", "got {body}");
    assert_eq!(
        body["wrote"], false,
        "a blocked write says so in the body: {body}"
    );
    body
}

/// **A refusal and the word it wears.** The body is a blocked answer whose
/// `fix_by` is `word`, and the word sits ahead of the prose in the text a
/// caller reads, so it is read before `how_to_proceed`. `label` names the
/// refusal kind the row stands for.
pub(crate) fn assert_fix_by(label: &str, result: &impl TestReply, word: &str) {
    let body = blocked(result);
    assert_eq!(body["fix_by"], word, "{label}: {body}");
    let text = text_of(result);
    assert!(
        text.find("\"fix_by\"") < text.find("\"how_to_proceed\""),
        "{label}: the word must come before the prose: {text}"
    );
}

/// **A refusal and the word it may not wear**: with `Some(word)` this is
/// [`assert_fix_by`]; with `None` the answer is blocked and carries no
/// `fix_by` at all. A storage failure's word is `None` while the store-failure
/// switch is off, and its rows expect whatever the switch says.
pub(crate) fn assert_word(label: &str, result: &impl TestReply, word: Option<&str>) {
    match word {
        Some(word) => assert_fix_by(label, result, word),
        None => {
            let body = blocked(result);
            assert!(body.get("fix_by").is_none(), "{label}: {body}");
        }
    }
}

/// The same for a protocol error: the word rides in `data`, or there is none.
pub(crate) fn assert_error_word(label: &str, error: &McpError, word: Option<&str>) {
    let carried = error.data.as_ref().and_then(|data| data["fix_by"].as_str());
    assert_eq!(carried, word, "{label}: {error:?}");
}

// ── a handler under test, booted as somebody ────────────────────────────────
//
// **Here rather than in a context's own `testing`, because an identity is not
// one context's business.** Every context's tests need a caller: a memory write
// needs a `sid` to be attributed to, a mailbox read needs one to say whose box
// it opens, a session write needs one to address. What these build is a handler
// in a booted state, which is the same contract as the constructors above.

/// A handle bound to this bot, minted straight from the registry — the same
/// thing the door hands back, without the boot.
///
/// Every verb is addressed by handle now, so a spec about a mailbox still
/// needs one to call with. Booting for it would have to stand the bot up in
/// Memory first, which moves the entity counts other specs assert on and
/// would make these mailbox specs pay for an identity they never look at.
pub(crate) fn as_bot(jojobot: &Jojobot, bot: &str) -> String {
    key_of_a_run(jojobot, EntityId::new(EntityKind::BOT, bot).as_str())
}

/// Stand up a bot the way an operator would: an entity of kind `bot`, its
/// charter as prose, its rules as facts.
///
/// The box is not a parameter, because it is not a choice: a bot's box is
/// its handle, so standing the bot up IS opening it. A second string, next
/// to the handle, could name a different box than the bot's own — never
/// accept one.
pub(crate) async fn make_bot(jojobot: &Jojobot, slug: &str) {
    // **Minted from the handler's OWN registry**, not from the shared fixture
    // handle. A few tests here run against a bare registry because what they
    // are testing IS what a registry holds, and a helper that reached for a
    // constant could not write in those. Asking the handler in front of it
    // works in both.
    let sid = writing_as(jojobot);
    let result = jojobot
        .call(
            "add_entity",
            with_args(add_args("bot", slug, slug), json!({"sid": sid})),
        )
        .await
        .expect("add_entity call ok");
    // **A blocked write is a SUCCESSFUL result**, so `.expect` alone let a
    // refusal pass as a created bot — and a fixture that silently created
    // nothing makes every assertion built on it vacuous.
    let body = json_of(&result);
    assert_ne!(
        body["status"], "blocked",
        "the fixture bot {slug:?} was not created: {body}"
    );
    // The box rides with it, so a fixture cannot leave a bot that cannot be
    // written to — the state the operator said must not exist.
    assert_eq!(
        body["mailbox"], slug,
        "the fixture bot {slug:?} got no box: {body}"
    );
}

/// **Stand a bot up through the PORTS, leaving no session behind.**
///
/// `make_bot` goes through the gated verb, which is right for almost every
/// test — the write is attributed, so jojobot writes a beat for it and the
/// fixture identity gets a session card. That card is invisible to most tests
/// and fatal to the handful whose subject IS the session rail: they count
/// cards and recovered handles, and would be counting the fixture as much as
/// the thing under test.
///
/// So those use this. It is not a way around the gate — the gate is on the
/// surface, and this is below it, which is exactly what a fixture is allowed
/// to be.
/// Memory only: these callers are session tests and never touch a box.
pub(crate) async fn seed_bot_in(served: &Served, slug: &str) {
    let bot = EntityId::new(EntityKind::BOT, slug);
    let new = jojobot_domain::memory::NewEntity::new(bot.clone(), slug, "test-fixture");
    made_by_its_handle(&bot, served.writes.add_entity(new))
        .await
        .expect("add_entity ok")
        .written()
        .expect("the fixture bot is not blocked");
}

/// A boot that states the day its run is in, the way a run that is not
/// happening now does.
pub(crate) async fn boot_on(jojobot: &Jojobot, name: &str, today: &str) -> serde_json::Value {
    json_of(
        &jojobot
            .call("start_here", json!({"today": today,"bot": name}))
            .await
            .expect("the boot call is ok"),
    )
}

/// A boot that names its own zone, and a day when it has one: the call a client
/// that knows where it is makes.
pub(crate) async fn boot_in_zone(
    jojobot: &Jojobot,
    name: &str,
    timezone: &str,
    today: Option<&str>,
) -> serde_json::Value {
    json_of(
        &jojobot
            .call(
                "start_here",
                json!({"timezone": timezone,"today": today.map(str::to_string),"bot": name}),
            )
            .await
            .expect("the boot call is ok"),
    )
}

pub(crate) async fn boot(jojobot: &Jojobot, name: &str) -> serde_json::Value {
    json_of(
        &jojobot
            .call("start_here", json!({"bot": name}))
            .await
            .expect("the boot call is ok"),
    )
}

/// Answer the choice a boot handed back.
pub(crate) async fn boot_answering(
    jojobot: &Jojobot,
    name: &str,
    answer: &str,
) -> serde_json::Value {
    let answer = &resume_answer(jojobot, answer);
    json_of(
        &jojobot
            .call("start_here", json!({"bot": name,"resume": answer}))
            .await
            .expect("the boot call is ok"),
    )
}

/// **What a resume answer is, whichever the case gave.** A case holding the key
/// of the run it means to pick up names it by that key; a resume names a run by
/// its public name, so the key is turned into the name it opens. Every other
/// answer (`new`, a name, a wrap code) goes through as it is.
fn resume_answer(jojobot: &Jojobot, answer: &str) -> String {
    if jojobot_domain::session::is_key(answer)
        && let Some(held) = jojobot.run_opened(answer)
    {
        return held.sid.as_str().to_string();
    }
    answer.to_string()
}

/// Answer the choice a boot handed back, naming `today` and/or `timezone`
/// on this same call — what a resume that moves the day, the zone, or
/// neither actually sends.
pub(crate) async fn boot_answering_dated(
    jojobot: &Jojobot,
    name: &str,
    answer: &str,
    today: Option<&str>,
    timezone: Option<&str>,
) -> serde_json::Value {
    let answer = &resume_answer(jojobot, answer);
    json_of(
        &jojobot
            .call("start_here", json!({"timezone": timezone.map(str::to_string),"today": today.map(str::to_string),"bot": name,"resume": answer}))
            .await
            .expect("the boot call is ok"),
    )
}

/// The handle a boot handed back, or `None` when it handed none back.
pub(crate) fn sid_of(body: &serde_json::Value) -> Option<String> {
    body["session"]["sid"].as_str().map(str::to_string)
}

/// **The public name of the run a key opens**, for the cases that compare what a
/// record carries (a role's holder, a claim's session) with the run that wrote
/// it. A key is never what a record carries.
pub(crate) fn run_name(jojobot: &Jojobot, key: &str) -> String {
    jojobot
        .caller(Some(key))
        .ok()
        .flatten()
        .unwrap_or_else(|| panic!("the key opens no run"))
        .sid
        .to_string()
}

/// **A claim that found a fresh lease held by another run, of the same bot or
/// any other**: refused, with the run that holds the role named and nothing
/// taken from it.
pub(crate) fn assert_lease_was_held(body: &serde_json::Value, holder_run: &str) {
    let claim = &body["session"]["claim"];
    assert_eq!(claim["status"], "refused", "{body}");
    assert_eq!(claim["holder"], holder_run, "{body}");
    assert!(claim.get("took_over_from").is_none(), "{body}");
}

/// **A claim that found nothing to take over**: taken, naming no run. What a
/// claim on a lapsed or released lease shows.
pub(crate) fn assert_lease_had_lapsed(body: &serde_json::Value) {
    let claim = &body["session"]["claim"];
    assert_eq!(claim["status"], "taken", "{body}");
    assert!(claim.get("took_over_from").is_none(), "{body}");
}

/// The public name of the run a boot handed back, or `None` when it handed none.
pub(crate) fn run_of(body: &serde_json::Value) -> Option<String> {
    body["session"]["run"].as_str().map(str::to_string)
}

/// Boot as this bot and take the handle the door hands back.
pub(crate) async fn booted(jojobot: &Jojobot, name: &str) -> String {
    sid_of(&boot(jojobot, name).await).unwrap_or_else(|| panic!("{name} booted without a handle"))
}

/// **Boot a run that works in a named zone**, and take its handle.
///
/// `resume` answers the choice a second boot of one bot is handed: a bot may
/// have several runs at once, which is what lets one case hold two of them in
/// two zones.
pub(crate) async fn booted_in(
    jojobot: &Jojobot,
    name: &str,
    zone: &str,
    resume: Option<&str>,
) -> String {
    let resume = resume.map(|answer| resume_answer(jojobot, answer));
    let body = json_of(
        &jojobot
            .call(
                "start_here",
                json!({"timezone": zone,"bot": name,"brief": true,"resume": resume}),
            )
            .await
            .expect("the boot call is ok"),
    );
    sid_of(&body).unwrap_or_else(|| panic!("{name} booted in {zone} without a handle: {body}"))
}

#[cfg(test)]
mod log_boot_tests {
    use super::*;

    /// **A stack booted on the log holds what the startup passes seed.** The default
    /// identity, the defrag bot and the instance record are in the State, the shipped
    /// types are declared, and a second boot over the same seeds adds nothing.
    #[tokio::test]
    async fn a_stack_booted_on_the_log_holds_what_the_startup_passes_seed() {
        let harness = log_booted(jojobot_domain::clock::Clock::Real).await;
        let mailboxes = harness.mail.clone();
        let held: Vec<String> = harness
            .reads
            .list_entities(None)
            .expect("the list answers")
            .into_iter()
            .map(|entity| entity.id.to_string())
            .collect();
        for wanted in ["bot:assistant", "bot:defrag", "topic:instance"] {
            assert!(
                held.iter().any(|handle| handle == wanted),
                "{wanted} is seeded: {held:?}"
            );
        }
        let declared = harness.reads.declared_types();
        for shipped in crate::seed::shipped_types() {
            assert!(
                declared.iter().any(|held| held.name == shipped.name),
                "{} is declared",
                shipped.name
            );
        }

        let again = crate::seed::startup_seeds(
            &harness.writes,
            &harness.reads,
            &mailboxes,
            &jojobot_domain::clock::Clock::Real,
        )
        .await;
        assert!(
            again
                .identities
                .iter()
                .all(|(_, seeded)| *seeded == crate::seed::Seeded::AlreadyThere),
            "a second pass leaves the identities as they are: {again:?}"
        );
        assert_eq!(again.instance, crate::seed::Seeded::AlreadyThere);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::testing::*;

    /// **The shipped keys, asked of one handler**: a key that holds a handle
    /// refuses text that is no handle and nothing is written, and a handle that
    /// exists lands. A work item's status refuses nothing: a word outside the
    /// shipped five lands and the answer names it, and a word inside lands quiet.
    async fn holds_the_shipped_keys(jojobot: &Jojobot, label: &str) {
        ensure(jojobot, "work:phi").await;
        ensure(jojobot, "person:lisa").await;
        let said = |key: &str, value: &str| {
            with_args(
                capture_args("work:phi", "a value for the guard to judge"),
                json!({"provenance": "testimony","sets": {(key.to_string()): value.to_string()}}),
            )
        };
        let refused = jojobot
            .call("capture", said("owner", "not a handle"))
            .await
            .expect("capture call ok");
        let refused = json_of(&refused);
        assert_eq!(
            refused["status"], "blocked",
            "{label}: text that is no handle was accepted under a reference key: {refused}"
        );
        assert!(
            fields_of(jojobot, "work:phi").await.get("owner").is_none(),
            "{label}: a refused owner left a trace"
        );
        // The positive the refusal rests on: a handle that exists lands, so the
        // refusal above is about the value.
        capture_ok(jojobot, said("owner", "person:lisa")).await;
        assert_eq!(
            fields_of(jojobot, "work:phi").await["owner"],
            "person:lisa",
            "{label}"
        );
        // A status word outside the five lands, and the answer names it.
        let landed = json_of(
            &jojobot
                .call("capture", said("status", "nonsense"))
                .await
                .expect("capture call ok"),
        );
        assert!(
            landed["status_word_note"]
                .as_str()
                .is_some_and(|note| note.contains("nonsense")),
            "{label}: a status outside the vocabulary was not named: {landed}"
        );
        assert_eq!(
            fields_of(jojobot, "work:phi").await["status"],
            "nonsense",
            "{label}"
        );
        // One inside the five lands with nothing to say.
        let quiet = json_of(
            &jojobot
                .call("capture", said("status", "now"))
                .await
                .expect("capture call ok"),
        );
        assert!(quiet.get("status_word_note").is_none(), "{label}: {quiet}");
        assert_eq!(
            fields_of(jojobot, "work:phi").await["status"],
            "now",
            "{label}"
        );
    }

    /// **Every plain handler a verb test can reach holds the shipped keys.** The
    /// plain handler used to hold the shipped kinds with no keys, so a value a
    /// key does not hold was accepted with a write receipt and a test whose
    /// point was a kind's keys could not fail. Each constructor that builds its
    /// own store is asked, so one that falls back to a bare store reddens here by
    /// name.
    #[tokio::test]
    async fn every_plain_handler_holds_the_shipped_keys_and_lets_a_status_word_land() {
        for (label, jojobot) in plain_handlers() {
            holds_the_shipped_keys(&jojobot, label).await;
        }
    }

    /// **Every constructor that builds its own store**, by name.
    fn plain_handlers() -> Vec<(&'static str, Jojobot)> {
        vec![
            ("handler", handler()),
            ("handler_mentioning", handler_mentioning()),
            (
                "handler_field_provisioned",
                handler_field_provisioned(EntityId("work:sigma".into()), "note", "x"),
            ),
            ("handler_indexed", handler_indexed()),
            ("handler_with", handler_with(Arc::new(SpySearch::default()))),
        ]
    }

    /// One write on a project, carrying `fields`, as a caller sends it.
    async fn project_write(
        jojobot: &Jojobot,
        subject: &str,
        fields: &[(&str, &str)],
    ) -> serde_json::Value {
        let sent = with_args(
            capture_args(subject, "where the project stands"),
            json!({"provenance": "testimony","sets": (fields
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect::<std::collections::BTreeMap<_, _>>())}),
        );
        json_of(
            &jojobot
                .call("capture", sent)
                .await
                .expect("capture call ok"),
        )
    }

    /// **A project's own columns, asked of one handler.** A project filed under
    /// no project is governed by its own list: a word outside the shipped five
    /// lands and names the project until the project lists it, and one write
    /// can carry the list and a status that uses it. A project filed under it
    /// keeps that list, and a list of its own does not widen it.
    async fn holds_the_project_columns(jojobot: &Jojobot, label: &str) {
        ensure(jojobot, "project:atlas").await;
        let status_of = |subject: &'static str| async move {
            fields_of(jojobot, subject)
                .await
                .get("status")
                .and_then(|v| v.as_str().map(str::to_string))
        };

        // No list: the shipped five hold, and the note names the project whose
        // list a word is written on.
        let named = project_write(jojobot, "project:atlas", &[("status", "inbox")]).await;
        assert!(
            named["status_word_note"]
                .as_str()
                .is_some_and(|note| note.contains("project:atlas")),
            "{label}: a word no list names did not name the project that governs: {named}"
        );
        assert_eq!(
            status_of("project:atlas").await.as_deref(),
            Some("inbox"),
            "{label}: a word no list names did not land"
        );

        // One write carries the list and a status that uses it, and says nothing.
        let landed = project_write(
            jojobot,
            "project:atlas",
            &[
                ("columns", "inbox, someday, next, now, waiting, done"),
                ("status", "inbox"),
            ],
        )
        .await;
        assert_ne!(landed["status"], "blocked", "{label}: {landed}");
        assert!(
            landed.get("status_word_note").is_none(),
            "{label}: {landed}"
        );

        // A word the list does not name lands and the list is named; one it
        // does name lands with nothing to say.
        let outside = project_write(jojobot, "project:atlas", &[("status", "backlog")]).await;
        assert!(
            outside["status_word_note"]
                .as_str()
                .is_some_and(|note| note.contains("inbox")),
            "{label}: a word outside the list did not name the list: {outside}"
        );
        let kept = project_write(jojobot, "project:atlas", &[("status", "now")]).await;
        assert_ne!(kept["status"], "blocked", "{label}: {kept}");
        assert!(kept.get("status_word_note").is_none(), "{label}: {kept}");

        // A project filed under it is held to that list.
        jojobot
            .call(
                "add_entity",
                with_args(
                    add_args("project", "the-shed", "The Shed"),
                    json!({"parent": "project:atlas"}),
                ),
            )
            .await
            .expect("add_entity call ok");
        let inherited = project_write(jojobot, "project:the-shed", &[("status", "inbox")]).await;
        assert!(
            inherited.get("status_word_note").is_none(),
            "{label}: a project under atlas did not take atlas's list: {inherited}"
        );
        let widened = project_write(
            jojobot,
            "project:the-shed",
            &[
                ("columns", "inbox, someday, next, now, waiting, done, shed"),
                ("status", "shed"),
            ],
        )
        .await;
        assert!(
            widened["status_word_note"]
                .as_str()
                .is_some_and(|note| note.contains("project:atlas") && note.contains("inbox")),
            "{label}: a list of its own widened the parent's: {widened}"
        );
    }

    /// **Every plain handler holds a project to its own columns.** This asks the
    /// handlers a verb test defaults to, through the verbs a caller uses, so one
    /// that falls back to a store which declares no keys reddens by name.
    #[tokio::test]
    async fn every_plain_handler_holds_a_project_to_its_own_columns() {
        for (label, jojobot) in plain_handlers() {
            holds_the_project_columns(&jojobot, label).await;
        }
    }
}

/// `base` with the keys of `changes` in place of its own.
pub(crate) fn with_args(
    mut base: serde_json::Value,
    changes: serde_json::Value,
) -> serde_json::Value {
    let (Some(arguments), serde_json::Value::Object(changes)) = (base.as_object_mut(), changes)
    else {
        panic!("the arguments of a tool are an object");
    };
    arguments.extend(changes);
    base
}
