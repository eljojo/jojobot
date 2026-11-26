//! **The state a served process keeps beside the claims State**: the gate that holds every
//! read while the rail is uncertain and the State is unfilled, and the load of the renewals
//! the heartbeat home holds (rule 130). No memory port stands anywhere in it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use async_trait::async_trait;
use jojobot_domain::log::claims::ClaimsLender;
use jojobot_domain::log::testing::InMemoryLog;
use jojobot_domain::memory::MemoryError;
use jojobot_domain::memory::filter::Test;
use jojobot_domain::session::LeaseRenewal;

use super::logstore_tests::booted;
use crate::served_state::{LeaseSource, ServedState};
use crate::writer::Writer;

/// A heartbeat home a case takes down and counts the reads of.
struct Home {
    down: Arc<AtomicBool>,
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl LeaseSource for Home {
    async fn renewals(&self) -> Result<Vec<LeaseRenewal>, MemoryError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match self.down.load(Ordering::SeqCst) {
            true => Err(MemoryError::Store("the heartbeat home is down".into())),
            false => Ok(Vec::new()),
        }
    }
}

async fn served() -> (ServedState, Arc<AtomicBool>, Arc<AtomicUsize>) {
    let log = InMemoryLog::default();
    let seam = booted(&log).await;
    let down = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(AtomicUsize::new(0));
    let state = ServedState::over_lender(
        Writer::default(),
        seam as Arc<dyn ClaimsLender>,
        Arc::new(Home {
            down: down.clone(),
            calls: calls.clone(),
        }),
    );
    (state, down, calls)
}

/// A read that is of roles, whatever kind it names.
async fn a_read_of_roles(state: &ServedState) -> Result<(), MemoryError> {
    state
        .reads()
        .keys_holding(jojobot_domain::session::ROLE_HOLDER, &Test::Exists, None)
        .await
        .map(|_| ())
}

/// **Every read is held while the rail is uncertain and the State is unfilled**, and
/// answers once a fill has marked it filled.
#[tokio::test]
async fn a_read_is_held_while_the_rail_is_uncertain_until_a_fill() {
    let (state, _down, _calls) = served().await;
    state.writer().mark_uncertain("memory");

    state
        .reads()
        .declared_types()
        .await
        .expect_err("an unfilled State on an uncertain rail is held");

    state.rebuild().await.expect("the fill reads nothing");
    state
        .reads()
        .declared_types()
        .await
        .expect("the filled State answers");
}

/// **A failed lease load holds the reads of roles and no other read** (rule 130): a role
/// read over a State without the renewals would serve a lapsed lease as live.
#[tokio::test]
async fn a_failed_lease_load_holds_the_reads_of_roles_and_no_other() {
    let (state, down, _calls) = served().await;
    state.rebuild().await.expect("the fill reads nothing");
    down.store(true, Ordering::SeqCst);

    state
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");

    a_read_of_roles(&state)
        .await
        .expect_err("a read of roles is held while the renewals are missing");
    state
        .reads()
        .declared_types()
        .await
        .expect("a read that is not of roles answers");
}

/// **A read of roles retries the load once the backoff has passed, and answers once it
/// succeeds with no write between.** Within the backoff it asks the home nothing.
#[tokio::test]
async fn a_read_of_roles_retries_the_load_and_answers_once_the_home_is_up() {
    let (state, down, calls) = served().await;
    state.rebuild().await.expect("the fill reads nothing");
    down.store(true, Ordering::SeqCst);
    state
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    a_read_of_roles(&state)
        .await
        .expect_err("held within the backoff");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "a read within the backoff asks the home nothing"
    );

    down.store(false, Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    a_read_of_roles(&state)
        .await
        .expect("the load succeeds and the read answers");
    assert_eq!(calls.load(Ordering::SeqCst), 2, "one reload");
}

/// **A fill after a failed load reads the home again**, and a failure there is the fill's.
#[tokio::test]
async fn a_fill_after_a_failed_load_reads_the_home_again() {
    let (state, down, calls) = served().await;
    down.store(true, Ordering::SeqCst);
    state
        .load_leases()
        .await
        .expect_err("the heartbeat home is down");

    state
        .rebuild()
        .await
        .expect_err("the fill owes the renewals and cannot read them");
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    down.store(false, Ordering::SeqCst);
    state.rebuild().await.expect("the fill reads the home");
    a_read_of_roles(&state)
        .await
        .expect("the renewals are laid, so a read of roles answers");
}
