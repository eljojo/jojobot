//! **The one door through which jojobot writes a voucher.**
//!
//! A voucher is its own shipped kind and only the engine writes one: the
//! caller-facing verbs turn the write back (see
//! [`jojobot_domain::voucher::refuses_engine_only_write`]), and this function writes
//! through the `Memory` trait directly, the way [`super::role_write`] writes a
//! role. The object and its one claim are made in one act, so a voucher is never
//! stored without its keys.
//!
//! The operator's code writes the voucher a boot is given through it (see
//! [`super::challenge`]).

use jiff::civil::Date;
use jojobot_domain::memory::{
    EntityId, EntityKind, Guarded, Landed, MemoryError, NewEntity, NewFact, guard,
};
use jojobot_domain::voucher::{Voucher, refuses_unknown_right};

use crate::Jojobot;

/// How many characters the slug of a voucher's handle has.
const SLUG_LEN: usize = 8;

/// How many slugs are drawn before the write gives up. A draw collides only with
/// a voucher already stored, so reaching this means the store is nearly full of
/// them, which no instance is.
const DRAWS: usize = 8;

impl Jojobot {
    /// **Write one voucher, whole, and return its handle.** The handle is
    /// `voucher:` and a drawn slug, so it says nothing about what it grants.
    pub(crate) async fn issue_voucher(
        &self,
        voucher: &Voucher,
        today: Date,
    ) -> Result<EntityId, MemoryError> {
        // **A right no code knows is refused before anything is written.** No
        // read of an instance's own words exists yet, so only the shipped rights
        // are known.
        if let Some(refused) = refuses_unknown_right(&voucher.right, &[]) {
            return Err(refused);
        }
        self.issue_engine_record(
            EntityKind::VOUCHER,
            voucher.fields(),
            format!(
                "a voucher for {} on {}",
                voucher.right.as_str(),
                voucher.target.as_str()
            ),
            today,
        )
        .await
    }

    /// **Make an engine-only object and its one claim in one act.** The handle
    /// is the kind and a drawn slug. The creation is jojobot's own, so a near
    /// miss against another object of the kind is not a question for a caller:
    /// the token the guard minted answers it. A slug that is already taken
    /// cannot be forced, so it is drawn again.
    pub(crate) async fn issue_engine_record(
        &self,
        kind: EntityKind,
        fields: std::collections::BTreeMap<String, String>,
        content: String,
        today: Date,
    ) -> Result<EntityId, MemoryError> {
        Box::pin(jojobot_domain::log::claims::job::within(
            crate::memory::capture_job::engine_capture_job(self.clock()),
            async {
                for _ in 0..DRAWS {
                    let slug = jojobot_domain::handle::draw(SLUG_LEN);
                    let id = EntityId::new(kind, &slug);
                    let new = NewEntity::new(id.clone(), format!("{kind} {slug}"), "jojobot");
                    // **The record's keys are the engine record's own state**, so every one
                    // of them is a setting that reaches the thing.
                    let first = NewFact {
                        sets: fields.keys().cloned().collect(),
                        fields: fields.clone(),
                        ..NewFact::about(id.clone(), content.clone(), today)
                    };
                    // **A creation that landed behind the fold is a creation.** The error
                    // carries what was written, so it is read as the write it reports.
                    let attempt = match self
                        .writes
                        .add_entity_with_first_claim(new.clone(), first.clone())
                        .await
                    {
                        Err(MemoryError::FoldBehind {
                            landed: Landed::Creation(_),
                            ..
                        }) => return Ok(id),
                        other => other?,
                    };
                    match attempt {
                        Guarded::Written(_) => return Ok(id),
                        Guarded::Blocked {
                            attempted,
                            candidates,
                        } => {
                            // **A block on another handle is a pointer at nothing**: a
                            // target or a parent does not exist. Drawing again cannot
                            // change that, so it is the answer.
                            if attempted != id {
                                return Err(MemoryError::InvalidFact(format!(
                                    "a {kind} points at '{attempted}', which jojobot does not know"
                                )));
                            }
                            let token = guard::override_token(&attempted, &candidates);
                            let new = NewEntity {
                                override_token: Some(token),
                                // A resemblance of the name alone takes a reason (rule 498).
                                override_reason: Some(
                                    "an engine-written record is named for its holder".into(),
                                ),
                                ..new
                            };
                            match self.writes.add_entity_with_first_claim(new, first).await {
                                Ok(Guarded::Written(_))
                                | Err(MemoryError::FoldBehind {
                                    landed: Landed::Creation(_),
                                    ..
                                }) => return Ok(id),
                                Ok(Guarded::Blocked { .. }) => {}
                                Err(e) => return Err(e),
                            }
                        }
                    }
                }
                Err(MemoryError::InvalidFact(format!(
                    "no free handle could be drawn for a {kind}"
                )))
            },
        ))
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::*;
    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::claims::job;
    use jojobot_domain::memory::Memory;
    use jojobot_domain::voucher::VoucherState;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct PreparedMemory {
        inner: Arc<dyn Memory>,
        creates: AtomicUsize,
        captures: AtomicUsize,
        edits: AtomicUsize,
        actor: Actor,
    }

    impl PreparedMemory {
        fn check_job(&self) {
            let job = job::current().expect("bookkeeping reached the store without prepare's job");
            assert_eq!(job.actor, self.actor);
        }
    }

    #[jojobot_domain::forward(jojobot_domain::forward_memory, via = inner)]
    impl Memory for PreparedMemory {
        async fn add_entity(&self, new: NewEntity) -> Result<Guarded<Entity>, MemoryError> {
            self.check_job();
            self.creates.fetch_add(1, Ordering::SeqCst);
            self.inner.add_entity(new).await
        }

        async fn capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
            self.check_job();
            self.captures.fetch_add(1, Ordering::SeqCst);
            self.inner.capture(fact).await
        }

        async fn add_entity_with_first_claim(
            &self,
            new: NewEntity,
            first: NewFact,
        ) -> Result<Guarded<(Entity, Fact)>, MemoryError> {
            self.check_job();
            self.captures.fetch_add(1, Ordering::SeqCst);
            self.inner.add_entity_with_first_claim(new, first).await
        }

        async fn update_fact(
            &self,
            address: &FactAddress,
            patch: FactPatch,
            caller: &EntityId,
        ) -> Result<Guarded<Fact>, MemoryError> {
            self.check_job();
            self.edits.fetch_add(1, Ordering::SeqCst);
            self.inner.update_fact(address, patch, caller).await
        }
    }

    fn requiring_prepare(mut jojobot: Jojobot, actor: Actor) -> (Jojobot, Arc<PreparedMemory>) {
        let checked = Arc::new(PreparedMemory {
            inner: jojobot.memory.clone(),
            creates: AtomicUsize::new(0),
            captures: AtomicUsize::new(0),
            edits: AtomicUsize::new(0),
            actor,
        });
        jojobot.memory = checked.clone();
        jojobot.writes = jojobot_domain::log::claims::Writes::over(checked.clone());
        (jojobot, checked)
    }

    /// The engine's voucher creation carries the job the real store requires.
    #[tokio::test]
    async fn bookkeeping_voucher_writes_carry_the_engine_prepare_job() {
        let jojobot = handler();
        marge(&jojobot).await;
        let (jojobot, checked) = requiring_prepare(jojobot, Actor::System("jojobot".into()));
        let id = jojobot
            .issue_voucher(&root(VoucherState::Held), today())
            .await
            .expect("the voucher lands");
        assert_eq!(id.kind(), Some(EntityKind::VOUCHER));
        assert!(checked.captures.load(Ordering::SeqCst) > 0);
    }

    /// A first role claim and its release both enter the prepared write path.
    #[tokio::test]
    async fn bookkeeping_role_writes_carry_the_engine_prepare_job() {
        use crate::session::role_write::RoleWrite;
        let jojobot = handler();
        marge(&jojobot).await;
        let (jojobot, checked) = requiring_prepare(jojobot, Actor::System("jojobot".into()));
        let bot = EntityId("bot:marge".into());
        jojobot
            .write_role_keys(
                &bot,
                "alpha",
                RoleWrite::Claim {
                    claimant: "bk01",
                    now: "2026-10-09T00:00:00Z".parse().expect("a fixed moment"),
                    agent: None,
                    runs_agent: None,
                },
                today(),
            )
            .await
            .expect("the claim lands");
        jojobot
            .write_role_keys(
                &bot,
                "alpha",
                RoleWrite::Release { claimant: "bk01" },
                today(),
            )
            .await
            .expect("the release lands");
        assert!(checked.creates.load(Ordering::SeqCst) > 0);
        assert!(checked.captures.load(Ordering::SeqCst) > 0);
        assert!(checked.edits.load(Ordering::SeqCst) > 0);
    }

    #[tokio::test]
    async fn bookkeeping_revocation_writes_carry_the_engine_prepare_job() {
        let jojobot = handler();
        marge(&jojobot).await;
        let (jojobot, checked) = requiring_prepare(jojobot, Actor::System("jojobot".into()));
        let voucher = root(VoucherState::Held);
        let id = jojobot
            .issue_voucher(&voucher, today())
            .await
            .expect("issued");
        assert_eq!(
            jojobot
                .void_vouchers_held_by(&voucher.holder, &EntityId("bot:marge".into()))
                .await
                .expect("revoked"),
            1
        );
        assert_eq!(
            jojobot.reads.fields(&id).await.expect("fields")["state"],
            "void"
        );
        assert_eq!(checked.edits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn bookkeeping_working_on_writes_carry_the_callers_prepare_job() {
        use crate::memory::working_on::Declared;
        let jojobot = handler();
        marge(&jojobot).await;
        let key = writing_as_bot(&jojobot, "bot:marge");
        let caller = jojobot
            .caller(Some(&key))
            .expect("a caller")
            .expect("bound");
        let (jojobot, checked) = requiring_prepare(jojobot, Actor::Bot(caller.bot.clone()));
        jojobot
            .set_working_on(&caller, Declared::At(caller.bot.clone()), today())
            .await
            .expect("declared");
        assert_eq!(
            jojobot.reads.fields(&caller.bot).await.expect("fields")["working_on"],
            caller.bot.as_str()
        );
        jojobot
            .set_working_on(&caller, Declared::Nothing, today())
            .await
            .expect("cleared");
        assert!(checked.captures.load(Ordering::SeqCst) > 0);
        assert!(checked.edits.load(Ordering::SeqCst) > 0);
        let records = jojobot.reads.recall(&caller.bot).await.expect("records");
        let record = records
            .iter()
            .find(|record| record.content == jojobot_domain::memory::review::WORKING_ON_RECORD)
            .expect("the working-on record");
        let history = jojobot
            .reads
            .claim_history(&record.address())
            .await
            .expect("history");
        assert_eq!(
            history.last().expect("a write").session.as_deref(),
            Some(caller.sid.as_str())
        );
        assert!(
            !jojobot
                .reads
                .fields(&caller.bot)
                .await
                .expect("fields")
                .contains_key("working_on")
        );
    }

    fn root(state: VoucherState) -> Voucher {
        Voucher {
            right: "boot-as".into(),
            target: "bot:marge".into(),
            holder: "abcd".into(),
            issuer: "wxyz".into(),
            parent: None,
            state,
        }
    }

    async fn marge(jojobot: &Jojobot) {
        make_bot(jojobot, "marge").await;
    }

    fn today() -> Date {
        jiff::civil::date(2026, 10, 9)
    }

    /// **The engine writes a voucher in each of the five states, and each reads
    /// back whole.** The state is the stored word, the six keys are the declared
    /// ones, and the object is of the shipped kind. A caller's write of the same
    /// record is turned back (the story), so this is the only path that lands.
    #[tokio::test]
    async fn the_engine_writes_a_voucher_in_every_state_and_reads_it_back_whole() {
        let jojobot = handler();
        marge(&jojobot).await;
        for state in VoucherState::ALL {
            let id = jojobot
                .issue_voucher(&root(state), today())
                .await
                .unwrap_or_else(|e| panic!("{state:?}: {e}"));
            assert_eq!(id.kind(), Some(EntityKind::VOUCHER), "{state:?}: {id}");
            let fields = jojobot.reads.fields(&id).await.expect("fields ok");
            assert_eq!(
                fields.get("state").map(String::as_str),
                Some(state.as_token())
            );
            assert_eq!(fields.get("right").map(String::as_str), Some("boot-as"));
            assert_eq!(fields.get("target").map(String::as_str), Some("bot:marge"));
            assert_eq!(fields.get("holder").map(String::as_str), Some("abcd"));
            assert_eq!(fields.get("issuer").map(String::as_str), Some("wxyz"));
            assert!(
                !fields.contains_key("parent"),
                "a root has none: {fields:?}"
            );
        }
        let all = jojobot
            .reads
            .list_entities(Some(EntityKind::VOUCHER))
            .await
            .expect("list ok");
        assert_eq!(all.len(), VoucherState::ALL.len(), "{all:?}");
    }

    /// **A voucher passed down names the one it descends from, and the link is
    /// served as that voucher's handle.** The positive of the walk back towards
    /// the root; the negative is that a parent which does not exist is refused,
    /// because a pointer at nothing is never stored.
    #[tokio::test]
    async fn a_voucher_names_its_parent_and_a_parent_that_is_nothing_is_refused() {
        let jojobot = handler();
        marge(&jojobot).await;
        let first = jojobot
            .issue_voucher(&root(VoucherState::Held), today())
            .await
            .expect("the root is written");
        let child = Voucher {
            parent: Some(first.clone()),
            holder: "efgh".into(),
            issuer: "abcd".into(),
            ..root(VoucherState::Issued)
        };
        let passed = jojobot
            .issue_voucher(&child, today())
            .await
            .expect("the child is written");
        let fields = jojobot.reads.fields(&passed).await.expect("fields ok");
        assert_eq!(
            fields.get("parent").map(String::as_str),
            Some(first.as_str()),
            "{fields:?}",
        );

        let orphan = Voucher {
            parent: Some(EntityId("voucher:nothing".into())),
            ..root(VoucherState::Issued)
        };
        let refused = jojobot.issue_voucher(&orphan, today()).await;
        let refused = refused.expect_err("a parent that is nothing is stored");
        assert!(
            refused.to_string().contains("voucher:nothing"),
            "the refusal names the parent that is nothing: {refused}",
        );
        let all = jojobot
            .reads
            .list_entities(Some(EntityKind::VOUCHER))
            .await
            .expect("list ok");
        assert_eq!(all.len(), 2, "the refused one left nothing: {all:?}");
    }

    /// **A voucher for a right nothing implements is refused before anything is
    /// written, and every shipped right still issues.** The negative is the right
    /// `fly`, the word the served refusal uses as its sample; the positive it
    /// depends on is each of the shipped rights, so the guard is on the word and
    /// not on the voucher. The refusal names the rights that exist.
    #[tokio::test]
    async fn a_voucher_for_a_right_nothing_implements_is_refused_and_a_shipped_one_is_not() {
        let jojobot = handler();
        marge(&jojobot).await;
        for right in jojobot_domain::voucher::SHIPPED_RIGHTS {
            let shipped = Voucher {
                right: right.into(),
                ..root(VoucherState::Held)
            };
            jojobot
                .issue_voucher(&shipped, today())
                .await
                .unwrap_or_else(|e| panic!("{right}: {e}"));
        }
        // The five rights are stored on vouchers and nothing outside this process
        // declares their spelling, so the case pins the words.
        assert_eq!(
            jojobot_domain::voucher::SHIPPED_RIGHTS,
            [
                "boot-as",
                "claim-role",
                "change-charter",
                "create-bot",
                "root"
            ]
        );
        let count = |jojobot: &Jojobot| {
            let memory = jojobot.memory.clone();
            async move {
                memory
                    .list_entities(Some(EntityKind::VOUCHER))
                    .await
                    .expect("list ok")
                    .len()
            }
        };
        let before = count(&jojobot).await;
        assert_eq!(before, 5);

        let unknown = Voucher {
            right: "fly".into(),
            ..root(VoucherState::Held)
        };
        let refused = jojobot
            .issue_voucher(&unknown, today())
            .await
            .expect_err("a right nothing implements is stored");
        assert!(
            matches!(&refused, MemoryError::UnknownRight { right, known }
                if right == "fly" && known.len() == 5),
            "{refused:?}",
        );
        assert_eq!(
            count(&jojobot).await,
            before,
            "the refused one left nothing"
        );
    }
}
