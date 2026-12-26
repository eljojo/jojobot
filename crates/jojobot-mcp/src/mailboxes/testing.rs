//! **Mailboxes' test fixtures** — the boxes a test needs standing, the mail it
//! needs sent, and the doubles that make a store fail on purpose.
//!
//! Named for the context they belong to. What builds a handler lives in
//! [`crate::harness`]; what is ABOUT mailboxes lives here.

use super::*;
use crate::harness::*;
use crate::memory::testing::SpySearch;

pub(crate) fn mailbox_handler() -> Jojobot {
    mailbox_world().0
}

pub(crate) fn mailbox_world() -> (Jojobot, Served) {
    let served = Served::bare();
    let handler = Jojobot::new(
        served.ports(),
        Arc::new(SpySearch::default()),
        served.mail.clone(),
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        crate::harness::seeded_registry(),
    )
    .with_reads(served.reads.clone())
    .with_writes(served.writes.clone());
    (handler, served)
}

/// What is waiting in this bot's own box, without taking delivery of any of
/// it.
///
/// **A fixture that counted through the delivery path would poison every test
/// that used it**: each call would quietly move the box's mail out of `new`,
/// and an assertion about counts would be measuring the fixture rather than
/// the code. It goes through the same `counts_only` a caller does.
pub(crate) async fn counts(jojobot: &Jojobot, bot: &str) -> serde_json::Value {
    let sid = as_bot(jojobot, bot);
    json_of(
        &jojobot
            .read_mailbox(Parameters(ReadMailboxArgs {
                counts_only: Some(true),
                new_only: None,
                sid: Some(sid),
            }))
            .await
            .expect("counting ok"),
    )
}

/// The bot whose box this is — because a box has no separate existence to
/// create. A fixture that wants a box named `n` is a fixture that wants the
/// bot `n`, and it gets both.
///
/// **`make_box_for` and `fixture_owner` are gone with it.** Both existed to
/// answer "whose is this one?" about a box minted on its own, and nothing
/// mints one on its own now: the owner is not chosen, it is the bot whose
/// name the box carries.
pub(crate) async fn make_box(jojobot: &Jojobot, name: &str) -> serde_json::Value {
    make_bot(jojobot, name).await;
    let listed = jojobot
        .mailboxes
        .list_mailboxes()
        .await
        .expect("list_mailboxes ok");
    let found = listed
        .into_iter()
        .find(|b| b.name.as_str() == name)
        .unwrap_or_else(|| panic!("the fixture box {name:?} was never opened"));
    mailbox_json(&found)
}

/// Post as a bot. `sender` is its bare slug now, not free text: the sender
/// recorded on the message is the identity behind the handle, so it lands
/// as `bot:<sender>`.
pub(crate) async fn send(
    jojobot: &Jojobot,
    mailbox: &str,
    sender: &str,
    body: &str,
) -> serde_json::Value {
    send_titled(jojobot, mailbox, sender, None, body).await
}

pub(crate) async fn send_titled(
    jojobot: &Jojobot,
    mailbox: &str,
    sender: &str,
    subject: Option<&str>,
    body: &str,
) -> serde_json::Value {
    ensure_bot(jojobot, sender).await;
    let result = jojobot
        .post_message(Parameters(PostMessageArgs {
            request_id: None,
            to: mailbox.into(),
            sid: as_bot(jojobot, sender),
            subject: subject.map(str::to_string),
            body: body.into(),
            in_reply_to: None,
            supersedes: None,
        }))
        .await
        .expect("post_message call ok");
    let body = json_of(&result);
    assert_ne!(body["status"], "blocked", "the guard blocked: {body}");
    body
}

/// A mail sender needs a claims object even when the case gives it no box or session card.
pub(crate) async fn ensure_bot(jojobot: &Jojobot, bot: &str) {
    let id = EntityId::new(EntityKind::BOT, bot);
    if jojobot
        .reads
        .list_entities(Some(EntityKind::BOT))
        .expect("fixture identities read")
        .iter()
        .any(|entity| entity.id == id)
    {
        return;
    }
    jojobot
        .writes
        .add_entity(jojobot_domain::memory::NewEntity::new(
            id,
            bot,
            "test-fixture",
        ))
        .await
        .expect("the fixture identity writes")
        .written()
        .expect("the fixture identity is admitted");
}

/// **A held-open message stops costing its full size on every poll — and is
/// never hidden.** The crash contract keeps a message unprocessed until the
/// work it asks for is done, which is correct; but every poll of that box
/// then re-delivered the whole multi-KB body flagged `seen_before`. Over a
/// long pickup loop that is the same message downloaded all night.
///
/// A bot that exists, owns the box named for it, and has a handle to call
/// with. **The box is not a second argument** — it never was a choice.
pub(crate) async fn owning(jojobot: &Jojobot, bot: &str) -> String {
    make_bot(jojobot, bot).await;
    as_bot(jojobot, bot)
}

/// A second box for a bot that already has one — **written straight to the
/// store**, because no verb on this surface can produce it: a box opens with
/// its bot, and nothing else opens one. One box per bot is what every read
/// path is entitled to assume, so this is the damage those paths must report.
pub(crate) async fn a_second_box(jojobot: &Jojobot, bot: &str, name: &str) {
    ensure_bot(jojobot, bot).await;
    let written = jojobot
        .mailboxes
        .create_mailbox(
            &MailboxName(name.into()),
            &EntityId::new(EntityKind::BOT, bot),
            None,
        )
        .await
        .expect("the store writes it");
    assert!(
        matches!(written, mailbox::Guarded::Written(_)),
        "the fixture second box {name:?} was never opened, so nothing below is damage"
    );
}

/// **The operator's box, opened the way a post opens it**: the person is named
/// as the operator and the box is opened through the same route the first post
/// takes. Returns the box's name. Every guard below is about a box that exists,
/// and this one exists by the real route.
pub(crate) async fn a_persons_box(jojobot: &Jojobot, person: &str) -> MailboxName {
    name_the_operator(jojobot, person).await;
    let owner = EntityId::new(EntityKind::PERSON, person);
    match jojobot.operators_box(&owner).await {
        Ok(name) => name,
        Err(refused) => panic!(
            "the fixture person box for {owner} was never opened, so nothing below is private: \
             {refused:?}"
        ),
    }
}

/// **Name the operator and permit the fixture's bots to post.** A policy case
/// writes its own list instead of using this general mail world.
pub(crate) async fn name_the_operator(jojobot: &Jojobot, person: &str) {
    name_the_operator_as(jojobot, crate::harness::TEST_SID, person).await;
}

/// [`name_the_operator`], written by the session `sid`. **Naming a different
/// operator once one is named is the head of the chart's to do**, so a test that
/// changes the operator writes it as the bot that heads one.
pub(crate) async fn name_the_operator_as(jojobot: &Jojobot, sid: &str, person: &str) {
    let handle = format!("person:{person}");
    crate::memory::testing::ensure(jojobot, &handle).await;
    crate::memory::testing::ensure(jojobot, "topic:instance").await;
    if !jojobot
        .instance_fields()
        .await
        .expect("instance fields read")
        .contains_key("operator_posters")
    {
        let bots = jojobot
            .reads
            .list_entities(Some(EntityKind::BOT))
            .expect("bots read");
        let mut setting = jojobot_domain::memory::NewFact::about(
            EntityId("topic:instance".into()),
            "fixture posting permission",
            jiff::civil::date(2026, 1, 1),
        );
        setting.fields.insert(
            "operator_posters".into(),
            bots.iter()
                .map(|bot| bot.id.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        );
        setting.sets.insert("operator_posters".into());
        // Other mail cases seed permission; policy cases exercise the guarded write.
        jojobot
            .writes
            .capture(setting)
            .await
            .expect("fixture permission is stored")
            .written()
            .expect("fixture permission is accepted");
    }
    crate::memory::testing::capture_ok(
        jojobot,
        CaptureArgs {
            sets: Some([("operator".to_string(), handle)].into()),
            provenance: Some("testimony".into()),
            sid: Some(sid.to_string()),
            ..crate::memory::testing::capture_args("topic:instance", "who the operator is")
        },
    )
    .await;
}

/// Every box a handle owns, from the store's own board read.
pub(crate) async fn boxes_owned_by(jojobot: &Jojobot, owner: &str) -> Vec<MailboxName> {
    jojobot
        .mailboxes
        .list_mailboxes()
        .await
        .expect("list_mailboxes ok")
        .into_iter()
        .filter(|held| held.owner.as_str() == owner)
        .map(|held| held.name)
        .collect()
}

/// What the store holds in a box, counted from the store's own board read and
/// not from any verb: the numbers a guard's refusal must leave exactly as they
/// were.
pub(crate) async fn store_counts(jojobot: &Jojobot, name: &MailboxName) -> (usize, usize, usize) {
    let board = jojobot
        .mailboxes
        .list_mailboxes()
        .await
        .expect("list_mailboxes ok");
    let held = board
        .iter()
        .find(|b| &b.name == name)
        .unwrap_or_else(|| panic!("no box {name:?} on the board"));
    (held.counts.new, held.counts.read, held.counts.processed)
}

/// Faults and read counts on the shared family port, over the real writer State.
/// No mailbox implementation or second projection stands behind this probe.
pub(crate) struct MailFaults {
    inner: Arc<dyn jojobot_domain::log::projection::FamilyPort>,
    reads: std::sync::atomic::AtomicUsize,
    fail_at: std::sync::atomic::AtomicUsize,
    down: std::sync::atomic::AtomicBool,
    refuse_writes: std::sync::atomic::AtomicBool,
    after_at: std::sync::atomic::AtomicUsize,
    after: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl MailFaults {
    pub(crate) fn over(served: &Served) -> Arc<Self> {
        Arc::new(Self {
            inner: served.writer().family_port(),
            reads: Default::default(),
            fail_at: Default::default(),
            down: Default::default(),
            refuse_writes: Default::default(),
            after_at: Default::default(),
            after: Default::default(),
        })
    }
    pub(crate) fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub(crate) fn fail_after_reads(&self, n: usize) {
        self.fail_at
            .store(self.reads() + n, std::sync::atomic::Ordering::SeqCst);
    }
    pub(crate) fn read_down(&self, on: bool) {
        self.down.store(on, std::sync::atomic::Ordering::SeqCst);
    }
    pub(crate) fn refuse_writes(&self, on: bool) {
        self.refuse_writes
            .store(on, std::sync::atomic::Ordering::SeqCst);
    }
    pub(crate) fn failure_pending(&self) -> bool {
        self.fail_at.load(std::sync::atomic::Ordering::SeqCst) != 0
    }
    fn after_reads(&self, n: usize, after: impl FnOnce() + Send + 'static) {
        *self.after.lock().expect("the read hook") = Some(Box::new(after));
        self.after_at
            .store(self.reads() + n, std::sync::atomic::Ordering::SeqCst);
    }
}

impl jojobot_domain::log::projection::FamilyLender for MailFaults {
    fn lend(&self, read: &mut dyn FnMut(jojobot_domain::log::projection::FamilyView<'_>)) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        let n = self.reads.fetch_add(1, SeqCst) + 1;
        if self.down.load(SeqCst) || self.fail_at.compare_exchange(n, 0, SeqCst, SeqCst).is_ok() {
            return false;
        }
        let lent = self.inner.lend(read);
        if lent && self.after_at.compare_exchange(n, 0, SeqCst, SeqCst).is_ok() {
            let after = self.after.lock().expect("the read hook").take();
            if let Some(after) = after {
                after();
            }
        }
        lent
    }
}

#[async_trait::async_trait]
impl jojobot_domain::log::projection::FamilyPort for MailFaults {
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
        if self.refuse_writes.load(std::sync::atomic::Ordering::SeqCst) {
            if let Some((held, _)) = receipt {
                held.failed();
            }
            return Err(jojobot_domain::log::LogError::Store(
                "the board refuses writes".into(),
            ));
        }
        self.inner.submit(receipt, members, at).await
    }
}

pub(crate) fn mail_with_faults(
    served: &Served,
    faults: Arc<MailFaults>,
) -> Arc<jojobot_domain::log::mail::Mail> {
    Arc::new(
        jojobot_domain::log::mail::Mail::over_log(faults, jojobot_domain::clock::Clock::Real)
            .serialised_by(served.writer().serial()),
    )
}

fn handler_over_mail(served: &Served, mail: Arc<jojobot_domain::log::mail::Mail>) -> Jojobot {
    Jojobot::new(
        served.ports(),
        Arc::new(SpySearch::default()),
        mail,
        Arc::new(jojobot_domain::teaching::testing::InMemoryTeachings::new()),
        crate::harness::seeded_registry(),
    )
    .with_reads(served.reads.clone())
    .with_writes(served.writes.clone())
}

pub(crate) fn handler_with_mailboxes_down(served: Served) -> Jojobot {
    let faults = MailFaults::over(&served);
    faults.down.store(true, std::sync::atomic::Ordering::SeqCst);
    handler_over_mail(&served, mail_with_faults(&served, faults))
}

pub(crate) fn handler_with_mail_writes_refused(served: Served) -> Jojobot {
    let faults = MailFaults::over(&served);
    faults
        .refuse_writes
        .store(true, std::sync::atomic::Ordering::SeqCst);
    handler_over_mail(&served, mail_with_faults(&served, faults))
}

pub(crate) fn counting_handler() -> (Jojobot, Arc<MailFaults>) {
    let served = Served::bare();
    let faults = MailFaults::over(&served);
    (
        handler_over_mail(&served, mail_with_faults(&served, faults.clone())),
        faults,
    )
}

pub(crate) struct Repointing {
    faults: Arc<MailFaults>,
    mail: Arc<jojobot_domain::log::mail::Mail>,
}
impl Repointing {
    pub(crate) fn arm(&self, from: &str, to: &str) {
        let (from, to, mail) = (
            EntityId(from.into()),
            EntityId(to.into()),
            self.mail.clone(),
        );
        self.faults.after_reads(1, move || {
            crate::harness::on_a_runtime(async move {
                mail.repoint_owner(&from, &to)
                    .await
                    .expect("the repoint commits")
                    .expect("the owner has a box");
            });
        });
    }
}

pub(crate) fn renaming_handler() -> (Jojobot, Arc<Repointing>) {
    let served = Served::bare();
    let faults = MailFaults::over(&served);
    let hook = Arc::new(Repointing {
        faults: faults.clone(),
        mail: served.mail.clone(),
    });
    (
        handler_over_mail(&served, mail_with_faults(&served, faults)),
        hook,
    )
}

pub(crate) struct Replacing {
    faults: Arc<MailFaults>,
    mail: Arc<jojobot_domain::log::mail::Mail>,
}
impl Replacing {
    pub(crate) fn arm(&self, id: &str) {
        let (id, mail) = (MessageId(id.into()), self.mail.clone());
        self.faults.after_reads(2, move || {
            crate::harness::on_a_runtime(async move {
                let original = mail
                    .message_by_id(&id)
                    .await
                    .unwrap()
                    .expect("the original is held");
                mail.post_message(NewMessage {
                    mailbox: original.mailbox,
                    body: "the sender replaced it".into(),
                    subject: None,
                    sender: original.sender,
                    sent_at: original.sent_at,
                    in_reply_to: None,
                    supersedes: Some(id),
                    sender_mail_waiting_at_send: None,
                    posted_by_session: None,
                })
                .await
                .unwrap()
                .written()
                .expect("the replacement commits");
            });
        });
    }
}

pub(crate) fn superseding_handler() -> (Jojobot, Arc<Replacing>) {
    let served = Served::bare();
    let faults = MailFaults::over(&served);
    let hook = Arc::new(Replacing {
        faults: faults.clone(),
        mail: served.mail.clone(),
    });
    (
        handler_over_mail(&served, mail_with_faults(&served, faults)),
        hook,
    )
}

pub(crate) struct Quarantining {
    faults: Arc<MailFaults>,
    mail: Arc<jojobot_domain::log::mail::Mail>,
}
impl Quarantining {
    /// Set `id` aside, as the owner of `mailbox`, after the `reads`th mail read from now.
    pub(crate) fn arm(&self, reads: usize, id: &str, mailbox: &str) {
        let (id, mailbox, mail) = (
            MessageId(id.into()),
            jojobot_domain::mailbox::MailboxName(mailbox.into()),
            self.mail.clone(),
        );
        self.faults.after_reads(reads, move || {
            crate::harness::on_a_runtime(async move {
                let acting = jojobot_domain::mailbox::Acting::unnamed(jiff::Timestamp::now());
                mail.quarantine(&id, &mailbox, "set aside", acting)
                    .await
                    .expect("the quarantine commits");
            });
        });
    }
}

pub(crate) fn quarantining_handler() -> (Jojobot, Arc<Quarantining>) {
    let served = Served::bare();
    let faults = MailFaults::over(&served);
    let hook = Arc::new(Quarantining {
        faults: faults.clone(),
        mail: served.mail.clone(),
    });
    (
        handler_over_mail(&served, mail_with_faults(&served, faults)),
        hook,
    )
}

/// Write a bot straight to Memory, with no box — the damage the heal exists
/// to repair. The surface cannot produce this state, which is the point.
pub(crate) async fn broken_bot(jojobot: &Jojobot, slug: &str) {
    jojobot
        .writes
        .add_entity(NewEntity {
            session: None,
            id: EntityId::new(EntityKind::BOT, slug),
            name: slug.into(),
            aliases: Vec::new(),
            source: "user-named".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            override_token: None,
            override_reason: None,
        })
        .await
        .expect("the store writes it");
}
