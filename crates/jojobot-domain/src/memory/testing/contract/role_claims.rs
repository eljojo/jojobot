//! **The claim's own exclusivity, proven against any [`Memory`] adapter.**
//!
//! A role is its own object, a child of the bot that holds it, and its holder
//! and claim moment are decided atomically inside the same write that lands
//! them — see [`crate::memory::refuses_role_write`] and
//! [`crate::session::claim_role`]. That is a property of the STORE, not of
//! the orientation door that calls it, so it belongs here rather than only
//! in an MCP-level test: the fake and the real adapter must both answer for
//! it, or a fake that only looks race-free is standing in for a real store
//! that still has one.
//!
//! **Only the role object is read.** A role claimed before the role became an
//! object lives in the bot's own `role/<role>/holder` and
//! `role/<role>/claimed_at`; the start's pass carries such a claim onto the
//! object and takes the keys off the bot, so the claim stays held.

use super::support::{add, capture, computed, computed_patch, ensure};
use super::*;
use crate::memory::testing::LogMemory;
use crate::testing::*;

/// A role object for one case, and the bot it is the child of. Each case has
/// its own pair, so no case reads another's lease.
struct Seat {
    /// The role object.
    role: EntityId,
    /// The role's name, which is the slug of its handle.
    name: String,
    /// The bot that holds it, and the caller the case writes as.
    bot: EntityId,
}

async fn a_seat(store: &LogMemory, bot: &str, role: &str) -> Seat {
    let bot = EntityId(bot.to_string());
    ensure(store, &bot).await;
    let role = EntityId(role.to_string());
    let name = role.as_str().trim_start_matches("role:").to_string();
    add(
        store,
        NewEntity {
            parent: Some(bot.clone()),
            ..NewEntity::new(role.clone(), name.as_str(), "contract-fixture")
        },
    )
    .await;
    Seat { role, name, bot }
}

fn role_fields(claimant: &str, at: jiff::Timestamp) -> std::collections::BTreeMap<String, String> {
    [
        (
            crate::session::ROLE_HOLDER.to_string(),
            claimant.to_string(),
        ),
        (crate::session::ROLE_CLAIMED_AT.to_string(), at.to_string()),
    ]
    .into_iter()
    .collect()
}

/// **A thing's folded fields, read the served way** — duplicated from
/// `base::thing_fields` rather than reused: that function is private to a
/// file this module does not edit, per the batch this shipped in.
pub(super) async fn folded_fields_of(
    store: &LogMemory,
    id: &EntityId,
) -> std::collections::BTreeMap<String, String> {
    crate::memory::testing::reads_of(store)
        .fields(id)
        .expect("a handle answers with what it holds")
}

/// **A second `capture` naming the same role, while the first claim is
/// fresh, is refused** — the capture-side atomic block, reached directly.
/// Every MCP-level claim test after the very first goes through
/// `update_fact` instead, because a claim record already exists by then;
/// this is the one path those tests never touch, on the fake or the real
/// store.
pub async fn a_second_capture_racing_the_first_is_refused(store: &LogMemory) {
    let seat = a_seat(
        store,
        "bot:contract-role-capture-race",
        "role:contract-capture-race",
    )
    .await;
    let now = jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant");

    capture(
        store,
        computed(
            build_new_fact(seat.role.clone(), "delta claims the role", date(2026, 7, 1))
                .with_fields(role_fields("delta", now)),
        ),
    )
    .await;

    let refused = store
        .capture(computed(
            build_new_fact(
                seat.role.clone(),
                "epsilon claims the role too",
                date(2026, 7, 1),
            )
            .with_fields(role_fields("epsilon", now)),
        ))
        .await;
    assert!(
        refused.says_no(
            "RoleTaken",
            &["Run 'delta' holds", &format!("'{}'", seat.name)]
        ),
        "a second capture while the lease is fresh must be refused, naming the first holder: \
         {refused:?}",
    );

    let fields = folded_fields_of(store, &seat.role).await;
    assert_eq!(
        fields.get(crate::session::ROLE_HOLDER),
        Some(&"delta".to_string()),
        "the refused second capture must not have moved the holder: {fields:?}",
    );
}

/// **Two captures on the same role, run genuinely concurrently, and at most
/// one wins.** `tokio::join!` polls both futures rather than awaiting one to
/// completion before starting the other — the shape that would surface a
/// lock dropped between the read and the write, where a sequential case
/// cannot: two callers awaited one after another never observe each other's
/// in-flight state, however the store is built.
///
/// **The loser's own error is one of two, both correct, and the difference
/// is the adapter's, not this test's.** Against the fake, a single
/// `std::sync::Mutex` serializes the two calls outright, so the second one
/// to acquire it already sees the first one's write and is told
/// `RoleTaken`. Against the real store, two transactions can both start
/// before either commits, so the database's own optimistic concurrency
/// (`MemoryError::Conflict`, SQLSTATE `40001`) can catch the collision
/// instead — a real, documented, non-error outcome that means "retry the
/// same call", not a defect in the atomic check.
pub async fn two_concurrent_captures_race_and_exactly_one_wins(store: &LogMemory) {
    let seat = a_seat(
        store,
        "bot:contract-role-concurrent-race",
        "role:contract-concurrent-race",
    )
    .await;
    let now = jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant");

    let (a, b) = tokio::join!(
        store.capture(computed(
            build_new_fact(
                seat.role.clone(),
                "delta races for the role",
                date(2026, 7, 1)
            )
            .with_fields(role_fields("delta", now))
        )),
        store.capture(computed(
            build_new_fact(
                seat.role.clone(),
                "epsilon races for the role",
                date(2026, 7, 1)
            )
            .with_fields(role_fields("epsilon", now))
        )),
    );
    let a_won = matches!(a, Ok(Guarded::Written(_)));
    let b_won = matches!(b, Ok(Guarded::Written(_)));
    assert!(
        !(a_won && b_won),
        "two concurrent captures on one role must never both be granted: a={a:?} b={b:?}"
    );
    assert!(
        a_won || b_won,
        "two concurrent captures on one role must grant at least one of them: a={a:?} b={b:?}"
    );
    let loser = if a_won { &b } else { &a };
    assert!(
        loser.says_no("RoleTaken", &[]) || matches!(loser, Err(MemoryError::Conflict)),
        "the side that did not win must be told RoleTaken or Conflict — the store's own \
         signal that a concurrent write landed on the same instant, asking the caller to \
         retry — never any other answer: {loser:?}",
    );
}

/// **Renewals keep the lease moment in the heartbeat home; they do not add to the claim's
/// history.** A renewal is machine state: the holder is alive, and the one
/// thing that changes is when. Twenty renewals leave the moment with the one
/// write the claim made, as the claim wrote it, and the newest moment in the
/// heartbeat home, and the claim with the one write it started with.
///
/// **Paired with the positive**, or a store that ignored renewals would pass:
/// the renewed moment is what a rival is refused against, so a claim made after
/// the ORIGINAL moment would have lapsed is still refused, and one made after
/// the renewed moment lapses is granted.
pub async fn many_renewals_leave_the_lease_moment_at_one_write(store: &LogMemory) {
    let seat = a_seat(
        store,
        "bot:contract-role-many-renewals",
        "role:contract-many-renewals",
    )
    .await;
    let t0 = jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant")
        + jiff::SignedDuration::from_secs(60);
    let claimed = capture(
        store,
        computed(
            build_new_fact(seat.role.clone(), "delta claims the role", date(2026, 7, 1))
                .with_fields(role_fields("delta", t0))
                .with_session(Some("delta".into())),
        ),
    )
    .await;

    let mut last = t0;
    for n in 1..=20 {
        last = t0 + jiff::SignedDuration::from_mins(5 * n);
        let renewed = store.renew_leases("delta", last).await;
        assert!(renewed.is_ok(), "renewal {n} must land: {renewed:?}");
    }

    let moment = store
        .history(&seat.role, crate::session::ROLE_CLAIMED_AT)
        .await
        .expect("history is readable");
    assert_eq!(
        moment.len(),
        1,
        "twenty renewals must leave the lease moment at the claim's one write: {moment:?}"
    );
    assert_eq!(moment[0].run.as_deref(), Some("delta"));
    assert_eq!(
        moment[0].value.as_deref(),
        Some(t0.to_string().as_str()),
        "the claim's write keeps the moment the claim made: {moment:?}"
    );
    let holder = store
        .history(&seat.role, crate::session::ROLE_HOLDER)
        .await
        .expect("history is readable");
    assert_eq!(holder.len(), 1, "a renewal rewrites no holder: {holder:?}");
    let writes = store
        .claim_history(&claimed.address())
        .await
        .expect("the claim's writes are readable");
    assert_eq!(
        writes.len(),
        1,
        "a renewal adds no write to the claim: {writes:?}"
    );

    let fields = folded_fields_of(store, &seat.role).await;
    assert_eq!(
        fields.get(crate::session::ROLE_CLAIMED_AT),
        Some(&last.to_string()),
        "the one write carries the newest moment: {fields:?}"
    );
    assert_eq!(
        fields.get(crate::session::ROLE_HOLDER),
        Some(&"delta".to_string()),
        "{fields:?}"
    );

    // The renewed moment is the lease: a rival one second past the ORIGINAL
    // lease is refused, and one second past the renewed lease is granted.
    let rival = |at| {
        computed_patch(
            build_fact_patch()
                .with_fields(role_fields("epsilon", at))
                .with_session(Some("epsilon".into())),
        )
    };
    let inside = t0 + crate::session::LEASE_FRESHNESS + jiff::SignedDuration::from_secs(1);
    let refused = store
        .update_fact(&claimed.address(), rival(inside), &seat.bot)
        .await;
    assert!(
        refused.says_no("RoleTaken", &["Run 'delta' holds"]),
        "the lease the renewals kept alive refuses a rival: {refused:?}"
    );
    let past = last + crate::session::LEASE_FRESHNESS + jiff::SignedDuration::from_secs(1);
    let taken = store
        .update_fact(&claimed.address(), rival(past), &seat.bot)
        .await;
    assert!(
        matches!(taken, Ok(Guarded::Written(_))),
        "a lease that lapsed without a renewal is takeable: {taken:?}"
    );
    let history = store
        .history(&seat.role, crate::session::ROLE_CLAIMED_AT)
        .await
        .unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1].run.as_deref(), Some("epsilon"));
}

/// **A renewal ages the lease moment as the renewal.** The renewal keeps the
/// moment in the heartbeat home, and the age of that key is the age of the
/// write holding it, so it has to read as the renewal and not as the claim. A
/// store that replaced the value and kept the stamp would report a lease moment
/// older than the renewal that wrote it, and a reader asking how long a thing has
/// gone untouched would count from the claim. The holder is not rewritten by a
/// renewal and keeps the age it had. The renewal is also a write on the thing:
/// its newest write is no older than the moment the renewal stamped.
pub async fn a_renewals_moment_ages_as_the_renewal(store: &LogMemory) {
    let seat = a_seat(store, "bot:contract-role-restamp", "role:contract-restamp").await;
    let t0 = "2026-07-01T00:00:00Z".parse::<jiff::Timestamp>().unwrap();
    capture(
        store,
        computed(
            build_new_fact(seat.role.clone(), "delta claims the role", date(2026, 7, 1))
                .with_fields(role_fields("delta", t0)),
        ),
    )
    .await;
    let before = store
        .field_ages(&seat.role)
        .await
        .expect("the role object has ages");
    let moment_then = *before
        .keys
        .get(crate::session::ROLE_CLAIMED_AT)
        .expect("the lease moment was stamped");
    let holder_then = *before
        .keys
        .get(crate::session::ROLE_HOLDER)
        .expect("the holder was stamped");

    // The stores stamp from their own clocks, so let one tick pass between the
    // claim and its renewal.
    std::thread::sleep(std::time::Duration::from_millis(20));
    store
        .renew_leases("delta", t0 + jiff::SignedDuration::from_mins(5))
        .await
        .expect("the renewal lands");
    let after = store
        .field_ages(&seat.role)
        .await
        .expect("the role object has ages");
    let fields = folded_fields_of(store, &seat.role).await;
    assert_eq!(
        fields[crate::session::ROLE_CLAIMED_AT],
        "2026-07-01T00:05:00Z"
    );
    assert_eq!(fields[crate::session::ROLE_HOLDER], "delta");
    assert!(
        after.keys[crate::session::ROLE_CLAIMED_AT] > moment_then,
        "the lease moment kept the age of the claim and not the renewal: {before:?} then {after:?}"
    );
    assert_eq!(
        after.keys[crate::session::ROLE_HOLDER],
        holder_then,
        "a renewal rewrites no holder, so its age does not move: {before:?} then {after:?}"
    );
    // The renewal is a write on the thing, so a reader asking when it last changed hears it.
    let newest = after.newest.expect("a written thing has a newest write");
    assert!(
        newest >= after.keys[crate::session::ROLE_CLAIMED_AT],
        "the renewal left the thing older than the moment it stamped: {after:?}"
    );
}

/// **Only a renewal's moment stays off the claim's writes.** Every other key on a role, and
/// the claim and the release, still append: a second key written twice has two
/// writes, and a claim, a release and a second claim leave the moment with three.
/// Without this, a store that kept every key of a role object in the home would pass the
/// case above.
pub async fn only_a_renewals_moment_stays_off_the_claims_writes(store: &LogMemory) {
    let seat = a_seat(
        store,
        "bot:contract-role-only-renewals",
        "role:contract-only-renewals",
    )
    .await;
    let t0 = "2026-07-01T00:00:00Z".parse::<jiff::Timestamp>().unwrap();
    let claimed = capture(
        store,
        computed(
            build_new_fact(seat.role.clone(), "delta claims the role", date(2026, 7, 1))
                .with_fields(role_fields("delta", t0)),
        ),
    )
    .await;

    for agent in ["first-agent", "second-agent"] {
        let wrote = store
            .capture(computed(
                build_new_fact(
                    seat.role.clone(),
                    "the line records its agent",
                    date(2026, 7, 1),
                )
                .with_fields(
                    [("agent".to_string(), agent.to_string())]
                        .into_iter()
                        .collect(),
                ),
            ))
            .await;
        assert!(matches!(wrote, Ok(Guarded::Written(_))), "{wrote:?}");
    }
    let agent = store.history(&seat.role, "agent").await.expect("history");
    assert_eq!(
        agent.len(),
        2,
        "a key that is not the lease moment appends: {agent:?}"
    );
    assert_eq!(
        agent
            .iter()
            .map(|write| write.value.as_deref())
            .collect::<Vec<_>>(),
        [Some("first-agent"), Some("second-agent")]
    );

    let released = store
        .update_fact(
            &claimed.address(),
            crate::session::role_write::RoleWrite::Release { claimant: "delta" }.patch(),
            &seat.bot,
        )
        .await;
    assert!(matches!(released, Ok(Guarded::Written(_))), "{released:?}");
    let taken = store
        .update_fact(
            &claimed.address(),
            computed_patch(build_fact_patch().with_fields(role_fields(
                "epsilon",
                t0 + jiff::SignedDuration::from_mins(1),
            ))),
            &seat.bot,
        )
        .await;
    assert!(matches!(taken, Ok(Guarded::Written(_))), "{taken:?}");

    let moment = store
        .history(&seat.role, crate::session::ROLE_CLAIMED_AT)
        .await
        .expect("history is readable");
    assert_eq!(
        moment.len(),
        3,
        "a claim, a release and a second claim each append: {moment:?}"
    );
    assert_eq!(
        moment
            .iter()
            .map(|write| write.value.as_deref())
            .collect::<Vec<_>>(),
        [
            Some("2026-07-01T00:00:00Z"),
            Some("1970-01-01T00:00:00Z"),
            Some("2026-07-01T00:01:00Z")
        ]
    );
}

/// The role of `seat` claimed at `at` by a run of its own, so that no renewal of one seat's run
/// reaches another seat.
async fn claimed_at(store: &LogMemory, seat: &Seat, at: jiff::Timestamp) -> Fact {
    capture(
        store,
        computed(
            build_new_fact(seat.role.clone(), "a run claims the role", date(2026, 7, 1))
                .with_fields(role_fields(&seat.name, at))
                .with_session(Some(seat.name.clone())),
        ),
    )
    .await
}

/// The moment a thing's lease reads.
async fn lease_moment(store: &LogMemory, thing: &EntityId) -> Option<String> {
    folded_fields_of(store, thing)
        .await
        .remove(crate::session::ROLE_CLAIMED_AT)
}

/// The run of `seat` renews its lease at `at`, and the role reads that moment.
async fn renewed_at(store: &LogMemory, seat: &Seat, at: jiff::Timestamp) {
    store
        .renew_leases(&seat.name, at)
        .await
        .expect("the renewal lands");
    assert_eq!(
        lease_moment(store, &seat.role).await,
        Some(at.to_string()),
        "the renewal is the lease"
    );
}

/// Merge `folded` into `survivor`, as the caller of `seat` does.
async fn merged(store: &LogMemory, seat: &Seat, folded: &EntityId, survivor: &EntityId) {
    store
        .merge(
            folded,
            survivor,
            Some("filed twice"),
            date(2026, 9, 3),
            &seat.bot,
            None,
        )
        .await
        .expect("the merge lands");
}

/// **A claim folded into a renewed role is the newer write of the moment.** The
/// survivor was renewed, then the folded role was claimed and never renewed, and
/// the folded role merged into the survivor: the newest write of the moment is the
/// folded role's claim, so that is the lease. A store that served the survivor's
/// renewal would let a rival take a live role early.
pub async fn a_claim_folded_in_after_the_survivors_renewal_is_the_lease(store: &LogMemory) {
    let alpha = a_seat(store, "bot:contract-fold-newer", "role:contract-fold-alpha").await;
    let beta = a_seat(store, "bot:contract-fold-newer", "role:contract-fold-beta").await;
    let t0 = jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant")
        + jiff::SignedDuration::from_secs(60);
    let t_beta = t0 + jiff::SignedDuration::from_mins(10);
    claimed_at(store, &alpha, t0).await;
    renewed_at(store, &alpha, t0 + jiff::SignedDuration::from_mins(5)).await;
    claimed_at(store, &beta, t_beta).await;
    let age_of_the_claim = store
        .field_ages(&beta.role)
        .await
        .expect("the ages are readable")
        .keys
        .get(crate::session::ROLE_CLAIMED_AT)
        .copied();

    merged(store, &alpha, &beta.role, &alpha.role).await;

    let fields = folded_fields_of(store, &alpha.role).await;
    assert_eq!(
        fields.get(crate::session::ROLE_CLAIMED_AT),
        Some(&t_beta.to_string()),
        "the folded role's later claim is the lease: {fields:?}"
    );
    // The age of the moment is the age of the write that holds it: the claim's, and
    // not the older renewal's.
    let age_after = store
        .field_ages(&alpha.role)
        .await
        .expect("the ages are readable")
        .keys
        .get(crate::session::ROLE_CLAIMED_AT)
        .copied();
    assert!(age_of_the_claim.is_some(), "the claim's moment is stamped");
    assert_eq!(
        age_after, age_of_the_claim,
        "the moment is as old as the claim that holds it"
    );

    // **The same merge with the folded claim written BEFORE the survivor's renewal leaves the
    // renewal the lease.** Without this a store that never served a renewal after a merge
    // passes the half above.
    let earlier = a_seat(
        store,
        "bot:contract-fold-older",
        "role:contract-fold-earlier",
    )
    .await;
    let survivor = a_seat(
        store,
        "bot:contract-fold-older",
        "role:contract-fold-survivor",
    )
    .await;
    let t_earlier = t0 + jiff::SignedDuration::from_secs(30);
    let t_renewed = t0 + jiff::SignedDuration::from_mins(5);
    claimed_at(store, &earlier, t_earlier).await;
    claimed_at(store, &survivor, t0).await;
    renewed_at(store, &survivor, t_renewed).await;
    merged(store, &survivor, &earlier.role, &survivor.role).await;
    assert_eq!(
        folded_fields_of(store, &survivor.role)
            .await
            .get(crate::session::ROLE_CLAIMED_AT),
        Some(&t_renewed.to_string()),
        "a folded claim older than the survivor's renewal leaves the renewal the lease"
    );
}

/// **A claim the survivor inherited through an earlier merge is a write of the
/// survivor's.** A renewed role is folded into a thing after another role's later
/// claim was, so the later claim is on the survivor by a merge and not under its
/// own key, and it is still the newer write of the moment.
pub async fn a_claim_inherited_through_an_earlier_merge_is_not_hidden_by_a_renewal(
    store: &LogMemory,
) {
    let alpha = a_seat(
        store,
        "bot:contract-fold-inherit",
        "role:contract-inherit-alpha",
    )
    .await;
    let beta = a_seat(
        store,
        "bot:contract-fold-inherit",
        "role:contract-inherit-beta",
    )
    .await;
    let homer = EntityId("person:contract-inherit-homer".to_string());
    ensure(store, &homer).await;
    let t0 = jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant")
        + jiff::SignedDuration::from_secs(60);
    let t_beta = t0 + jiff::SignedDuration::from_mins(10);
    claimed_at(store, &alpha, t0).await;
    renewed_at(store, &alpha, t0 + jiff::SignedDuration::from_mins(5)).await;
    claimed_at(store, &beta, t_beta).await;

    merged(store, &alpha, &beta.role, &homer).await;
    merged(store, &alpha, &alpha.role, &homer).await;

    let fields = folded_fields_of(store, &homer).await;
    assert_eq!(
        fields.get(crate::session::ROLE_CLAIMED_AT),
        Some(&t_beta.to_string()),
        "the claim the survivor inherited is the newest write: {fields:?}"
    );
}

/// **A release written through the role's handle after the role was merged into a
/// thing is the lease.** The role writer finds the claim record through the old
/// handle, which now answers as the survivor, so the release lands on a thing that
/// is no role. The merge dropped the folded role's renewal, so the survivor held the
/// claim's moment before the release, and the release, which writes the moment, is
/// the lease.
pub async fn a_release_after_a_merge_into_a_non_role_is_not_hidden_by_a_renewal(store: &LogMemory) {
    use crate::session::role_write::RoleWrite;
    let alpha = a_seat(
        store,
        "bot:contract-fold-release",
        "role:contract-release-alpha",
    )
    .await;
    let homer = EntityId("person:contract-release-homer".to_string());
    ensure(store, &homer).await;
    let t0 = jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant")
        + jiff::SignedDuration::from_secs(60);
    let claimed = claimed_at(store, &alpha, t0).await;
    renewed_at(store, &alpha, t0 + jiff::SignedDuration::from_mins(5)).await;
    merged(store, &alpha, &alpha.role, &homer).await;
    assert_eq!(
        lease_moment(store, &homer).await,
        Some(t0.to_string()),
        "the survivor holds the claim's moment, not the dropped renewal's"
    );

    store
        .update_fact(
            &claimed.address(),
            RoleWrite::Release {
                claimant: &alpha.name,
            }
            .patch(),
            &alpha.bot,
        )
        .await
        .expect("the release lands")
        .written()
        .expect("the release is not blocked");
    assert_eq!(
        lease_moment(store, &homer).await,
        Some(jiff::Timestamp::UNIX_EPOCH.to_string()),
        "the release is the newest write of the moment"
    );
}

/// **A merge drops the folded role's renewal and does not compare it with the
/// survivor's.** The survivor was renewed, then the folded role was claimed and renewed
/// after it, and the folded role merged into the survivor. The folded role's renewal is the
/// newest write of the moment and it is dropped; the survivor's is older than the claim it
/// inherited, so that claim is the lease. A store that carried the newest renewal over would
/// serve the folded role's. The survivor's run is renewed after that as before.
pub async fn a_merge_drops_the_folded_roles_renewal(store: &LogMemory) {
    let alpha = a_seat(
        store,
        "bot:contract-fold-keeps",
        "role:contract-keeps-alpha",
    )
    .await;
    let beta = a_seat(store, "bot:contract-fold-keeps", "role:contract-keeps-beta").await;
    let t0 = jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant")
        + jiff::SignedDuration::from_secs(60);
    let minute = |n| t0 + jiff::SignedDuration::from_mins(n);
    claimed_at(store, &beta, t0).await;
    renewed_at(store, &beta, minute(5)).await;
    claimed_at(store, &alpha, minute(10)).await;
    renewed_at(store, &alpha, minute(15)).await;

    merged(store, &alpha, &alpha.role, &beta.role).await;

    assert_eq!(
        lease_moment(store, &beta.role).await,
        Some(minute(10).to_string()),
        "the survivor serves the claim it inherited, not the folded role's renewal"
    );
    // The claim it inherited names the run that holds the role now.
    store
        .renew_leases(&alpha.name, minute(20))
        .await
        .expect("the renewal lands");
    assert_eq!(
        lease_moment(store, &beta.role).await,
        Some(minute(20).to_string()),
        "the holder renews the role it holds after the merge"
    );
}

/// **A run renews the roles it holds when the last renewal is old enough, and no other.** A
/// rival's role is left alone, a renewal inside the age is not made, and a run that gave its role
/// up renews nothing: the role would read as leased to it again.
pub async fn a_run_renews_what_it_holds_and_nothing_after_it_gave_it_up(store: &LogMemory) {
    use crate::session::role_write::RoleWrite;
    let first = a_seat(
        store,
        "bot:contract-role-heartbeat",
        "role:contract-heartbeat",
    )
    .await;
    let second = a_seat(
        store,
        "bot:contract-role-heartbeat",
        "role:contract-lease-companion",
    )
    .await;
    let rival = a_seat(
        store,
        "bot:contract-role-heartbeat",
        "role:contract-lease-turns",
    )
    .await;
    let t0 = jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant")
        + jiff::SignedDuration::from_secs(60);
    let after = |seconds| t0 + jiff::SignedDuration::from_secs(seconds);
    let mut held = Vec::new();
    for seat in [&first, &second] {
        let claim = build_new_fact(seat.role.clone(), "sigma claims the role", date(2026, 7, 1));
        held.push(capture(store, computed(claim.with_fields(role_fields("sigma", t0)))).await);
    }
    claimed_at(store, &rival, t0).await;

    let renews_after = crate::session::LEASE_RENEWS_AFTER.as_secs();
    for (at, reads) in [
        (after(renews_after - 1), t0),
        (after(renews_after), after(renews_after)),
    ] {
        store.renew_leases("sigma", at).await.expect("answers");
        for seat in [&first, &second] {
            let moment = lease_moment(store, &seat.role).await;
            assert_eq!(moment, Some(reads.to_string()), "{} at {at}", seat.role);
        }
    }
    assert_eq!(
        lease_moment(store, &rival.role).await,
        Some(t0.to_string()),
        "the rival's run did not renew"
    );

    store
        .update_fact(
            &held[0].address(),
            RoleWrite::Release { claimant: "sigma" }.patch(),
            &first.bot,
        )
        .await
        .expect("the release lands")
        .written()
        .expect("not blocked");
    let later = after(3 * renews_after);
    store.renew_leases("sigma", later).await.expect("answers");
    assert_eq!(
        lease_moment(store, &first.role).await,
        Some(jiff::Timestamp::UNIX_EPOCH.to_string()),
        "a role given up is not leased to the run again"
    );
    assert_eq!(
        lease_moment(store, &second.role).await,
        Some(later.to_string()),
        "the role it still holds is renewed"
    );
}

pub async fn run_all_role_claims(store: &LogMemory) {
    a_claim_folded_in_after_the_survivors_renewal_is_the_lease(store).await;
    a_claim_inherited_through_an_earlier_merge_is_not_hidden_by_a_renewal(store).await;
    p1_claim_replaces_or_clears_its_agent(store).await;
    p1_release_clears_its_agent(store).await;
    many_renewals_leave_the_lease_moment_at_one_write(store).await;
    a_renewals_moment_ages_as_the_renewal(store).await;
    only_a_renewals_moment_stays_off_the_claims_writes(store).await;
    a_second_capture_racing_the_first_is_refused(store).await;
    two_concurrent_captures_race_and_exactly_one_wins(store).await;
    a_release_after_a_merge_into_a_non_role_is_not_hidden_by_a_renewal(store).await;
    a_merge_drops_the_folded_roles_renewal(store).await;
    a_run_renews_what_it_holds_and_nothing_after_it_gave_it_up(store).await;
}

/// The store keeps the pointer in the same write as the holder, including a
/// takeover and a claim that supplies no agent.
pub async fn p1_claim_replaces_or_clears_its_agent(store: &LogMemory) {
    use crate::session::role_write::RoleWrite;
    let seat = a_seat(
        store,
        "bot:contract-role-agent",
        "role:contract-agent-claim",
    )
    .await;
    let now = jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant");
    let first = RoleWrite::Claim {
        claimant: "delta",
        now,
        agent: Some("delta-agent"),
        runs_agent: None,
    }
    .patch();
    let claimed = capture(
        store,
        computed(
            build_new_fact(
                seat.role.clone(),
                "the role and its runtime",
                date(2026, 7, 1),
            )
            .with_fields(first.fields),
        ),
    )
    .await;
    let fields = folded_fields_of(store, &seat.role).await;
    assert_eq!(
        fields.get("agent").map(String::as_str),
        Some("delta-agent"),
        "{fields:?}"
    );
    assert_eq!(
        store
            .claim_history(&claimed.address())
            .await
            .expect("claim history")
            .len(),
        1
    );
    // (agent the call names, agent the claiming run recorded at its boot, claimant,
    // moment, agent the role then names). A takeover that names none writes blank:
    // it never takes the previous holder's agent.
    for (agent, runs_agent, claimant, at, expected) in [
        (
            Some("epsilon-agent"),
            None,
            "epsilon",
            now + jiff::SignedDuration::from_hours(1),
            Some("epsilon-agent"),
        ),
        (
            None,
            Some("epsilon-boot-agent"),
            "epsilon",
            now + jiff::SignedDuration::from_hours(2),
            Some("epsilon-boot-agent"),
        ),
        (
            None,
            None,
            "epsilon",
            now + jiff::SignedDuration::from_hours(3),
            None,
        ),
        (
            Some("zeta-agent"),
            None,
            "zeta",
            now + jiff::SignedDuration::from_hours(4),
            Some("zeta-agent"),
        ),
        (
            None,
            None,
            "eta",
            now + jiff::SignedDuration::from_hours(5),
            None,
        ),
    ] {
        let before = store
            .claim_history(&claimed.address())
            .await
            .expect("claim history")
            .len();
        store
            .update_fact(
                &claimed.address(),
                RoleWrite::Claim {
                    claimant,
                    now: at,
                    agent,
                    runs_agent,
                }
                .patch(),
                &seat.bot,
            )
            .await
            .expect("claim lands")
            .written()
            .expect("claim is not blocked");
        let fields = folded_fields_of(store, &seat.role).await;
        assert_eq!(
            fields.get("holder").map(String::as_str),
            Some(claimant),
            "{fields:?}"
        );
        assert_eq!(
            fields.get("agent").map(String::as_str),
            expected,
            "{fields:?}"
        );
        assert_eq!(
            store
                .claim_history(&claimed.address())
                .await
                .expect("claim history")
                .len(),
            before + 1,
            "the binding takes one revision"
        );
        if expected.is_some() {
            capture(
                store,
                build_new_fact(
                    seat.role.clone(),
                    "a legacy agent recorded separately",
                    date(2026, 7, 1),
                )
                .with_sets(["agent".into()].into())
                .with_fields([("agent".into(), "delta-agent".into())].into()),
            )
            .await;
        }
    }
}

/// A legacy separate agent write must disappear with its holder.
pub async fn p1_release_clears_its_agent(store: &LogMemory) {
    use crate::session::role_write::RoleWrite;
    let seat = a_seat(
        store,
        "bot:contract-role-agent",
        "role:contract-agent-release",
    )
    .await;
    let now = jiff::Timestamp::from_second(1_780_000_000).expect("a fixed instant");
    let claimed = capture(
        store,
        computed(
            build_new_fact(
                seat.role.clone(),
                "the role and its runtime",
                date(2026, 7, 1),
            )
            .with_fields(role_fields("delta", now)),
        ),
    )
    .await;
    capture(
        store,
        build_new_fact(
            seat.role.clone(),
            "a legacy agent recorded separately",
            date(2026, 7, 1),
        )
        .with_sets(["agent".into()].into())
        .with_fields([("agent".into(), "delta-agent".into())].into()),
    )
    .await;
    let before = store
        .claim_history(&claimed.address())
        .await
        .expect("claim history")
        .len();
    store
        .update_fact(
            &claimed.address(),
            RoleWrite::Release { claimant: "delta" }.patch(),
            &seat.bot,
        )
        .await
        .expect("release lands")
        .written()
        .expect("release is not blocked");
    let fields = folded_fields_of(store, &seat.role).await;
    assert!(!fields.contains_key("holder"), "{fields:?}");
    assert!(!fields.contains_key("agent"), "{fields:?}");
    assert_eq!(
        store
            .claim_history(&claimed.address())
            .await
            .expect("claim history")
            .len(),
        before + 1,
        "the release takes one revision"
    );
}
