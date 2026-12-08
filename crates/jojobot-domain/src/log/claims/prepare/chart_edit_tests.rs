//! **The chart as an edit, a retraction and a merge judge it**, each over the
//! State it decides from. A manager is stored as the permanent id of the bot it
//! names, behind the mention mark, so every row reads an id and sends a handle.

use std::collections::{BTreeMap, BTreeSet};

use super::super::tests::{apply, body, claim, created, object, write};
use super::super::{ClaimBody, ClaimEvent, State};
use super::merge::{MergeRequest, prepare_merge};
use super::{Declined, Door, PatchRequest, Refusal, prepare_patch};
use crate::actor::Actor;
use crate::memory::{
    ASSISTANT, EntityId, FactPatch, FactStatus, MemoryError, Provenance, REPORTS_TO, Standing,
};

fn bot(slug: &str) -> EntityId {
    EntityId(format!("bot:{slug}"))
}

/// The bots named, each under a permanent id that is not its handle, and one
/// claim for each `(bot, claim id, manager)`, written in the order given.
fn chart(bots: &[&str], claims: &[(&str, &str, Option<&str>)]) -> State {
    let mut state = State::default();
    super::super::tests::declare_shipped_kinds(&mut state);
    for slug in bots {
        let id = format!("o-{slug}");
        apply(
            &mut state,
            &ClaimEvent::ObjectCreated {
                object: object(&id),
                body: body("bot", slug),
            },
        );
        apply(
            &mut state,
            &ClaimEvent::AddressBound {
                object: object(&id),
                address: bot(slug).to_string(),
            },
        );
    }
    let mut ordinals = BTreeMap::<&str, u64>::new();
    for (slug, fact, manager) in claims {
        let home = format!("o-{slug}");
        let record = format!("r-{slug}-{fact}");
        let inferred = ClaimBody {
            provenance: Provenance::Inference,
            standing: Standing::Open,
            ..claim(fact, &home, "a claim", 1)
        };
        apply(&mut state, &created(&record, inferred));
        if let Some(manager) = manager {
            let ordinal = ordinals.entry(slug).or_default();
            *ordinal += 1;
            let stored = format!("{}o-{manager}", crate::memory::mention::MARK);
            apply(
                &mut state,
                &write(&record, &home, REPORTS_TO, *ordinal, &stored),
            );
        }
    }
    state
}

fn asked(address: &str, caller: &str, patch: FactPatch, retraction: bool) -> PatchRequest {
    PatchRequest {
        address: address.to_string(),
        patch,
        door: Door {
            actor: Actor::Bot(EntityId(caller.to_string())),
            owned_keys: BTreeSet::new(),
            owner_revoked: false,
            measures: Default::default(),
            runs: BTreeMap::new(),
            run: None,
            aged_before: None,
        },
        today: jiff::civil::date(2026, 11, 18),
        retraction,
    }
}

fn under(manager: &str) -> FactPatch {
    FactPatch {
        fields: [(REPORTS_TO.to_string(), bot(manager).to_string())].into(),
        sets: [REPORTS_TO.to_string()].into(),
        ..FactPatch::default()
    }
}

fn archive() -> FactPatch {
    FactPatch {
        status: Some(FactStatus::Archived),
        ..FactPatch::default()
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Verdict {
    Lands,
    NotYours,
    Cycle,
}

fn judged(state: &State, request: &PatchRequest) -> Verdict {
    match prepare_patch(state, &[], request) {
        Ok(_) => Verdict::Lands,
        Err(Refusal::Unlicensed(MemoryError::KeyNotYours { .. })) => Verdict::NotYours,
        Err(Refusal::Unlicensed(MemoryError::ChartCycle { .. })) => Verdict::Cycle,
        other => panic!("{}: {other:?}", request.address),
    }
}

/// **An edit or a retraction is judged against the chain the State holds.** The
/// chain above a bot moves it, a bot named as manager does not take it, only the
/// assistant places a bot with no manager, nobody closes a loop, a restated
/// manager is no change, and a chart that already loops still answers.
#[test]
fn an_edit_is_judged_against_the_chain_the_state_holds() {
    use Verdict::{Cycle, Lands, NotYours};

    let state = chart(
        &["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"],
        &[
            ("beta", "f1", Some("alpha")),
            ("gamma", "f1", Some("beta")),
            ("alpha", "f1", None),
            ("epsilon", "f1", None),
            ("zeta", "f1", Some("eta")),
            ("eta", "f1", Some("zeta")),
        ],
    );
    let (gamma, alpha, epsilon, zeta) = (
        "bot:gamma#f1",
        "bot:alpha#f1",
        "bot:epsilon#f1",
        "bot:zeta#f1",
    );
    for (address, caller, patch, retraction, expected) in [
        (gamma, "bot:delta", under("alpha"), false, NotYours),
        (gamma, "bot:gamma", under("alpha"), false, NotYours),
        (gamma, "bot:beta", under("alpha"), false, Lands),
        (gamma, "bot:alpha", under("alpha"), false, Lands),
        (gamma, "bot:delta", under("beta"), false, Lands),
        (alpha, "bot:gamma", under("gamma"), false, Cycle),
        (alpha, "bot:alpha", under("gamma"), false, Cycle),
        (alpha, "bot:delta", under("gamma"), false, Cycle),
        (epsilon, "bot:delta", under("beta"), false, NotYours),
        (epsilon, "bot:beta", under("beta"), false, NotYours),
        (epsilon, ASSISTANT, under("beta"), false, Lands),
        (gamma, "bot:delta", archive(), true, NotYours),
        (gamma, "bot:alpha", archive(), true, Lands),
        (gamma, "bot:delta", archive(), false, NotYours),
        (gamma, "bot:alpha", archive(), false, Lands),
        (zeta, "bot:delta", under("alpha"), false, NotYours),
    ] {
        let request = asked(address, caller, patch, retraction);
        assert_eq!(
            judged(&state, &request),
            expected,
            "{address} by {caller}, retraction {retraction}: {:?}",
            request.patch
        );
    }
}

/// **Taking back the newest manager is judged on the manager that comes back.**
/// `gamma` moved up to `alpha` and `beta` then went under `gamma`, so undoing the move,
/// by retraction or by archive, would close a loop.
#[test]
fn undoing_the_newest_manager_is_refused_when_the_older_one_closes_a_loop() {
    let state = chart(
        &["alpha", "beta", "gamma"],
        &[
            ("beta", "f1", Some("alpha")),
            ("gamma", "f1", Some("beta")),
            ("gamma", "f2", Some("alpha")),
            ("beta", "f2", Some("gamma")),
        ],
    );
    for retraction in [true, false] {
        let request = asked("bot:gamma#f2", "bot:alpha", archive(), retraction);
        assert_eq!(
            judged(&state, &request),
            Verdict::Cycle,
            "retraction {retraction}"
        );
    }
}

fn merge(
    state: &State,
    folded: &str,
    survivor: &str,
    caller: &str,
) -> Result<super::merge::MergePlan, Declined> {
    prepare_merge(
        state,
        &[],
        &MergeRequest {
            folded: bot(folded),
            survivor: bot(survivor),
            reason: None,
            day: jiff::civil::date(2026, 10, 2),
            caller: EntityId(caller.to_string()),
            runs: Default::default(),
        },
    )
}

/// **A manager folded into another still leads the chain on**, so the bot above
/// the survivor moves a report that names the duplicate.
#[test]
fn the_chain_goes_on_through_a_folded_manager() {
    let mut state = chart(
        &["alpha", "theta", "kappa", "gamma", "delta"],
        &[
            ("theta", "f1", Some("alpha")),
            ("gamma", "f1", Some("kappa")),
        ],
    );
    let plan = merge(&state, "kappa", "theta", "bot:alpha").expect("the fold lands");
    apply(
        &mut state,
        &ClaimEvent::ObjectsMerged {
            folded: plan.folded,
            survivor: plan.survivor,
            records: plan.records,
            writes: plan.writes,
        },
    );
    for (caller, expected) in [
        ("bot:delta", Verdict::NotYours),
        ("bot:alpha", Verdict::Lands),
    ] {
        let request = asked("bot:gamma#f1", caller, under("alpha"), false);
        assert_eq!(judged(&state, &request), expected, "{caller}");
    }
}

/// **A merge is judged against the chart too**: it may not leave the survivor
/// above itself, and it carries a manager only for a caller who may place the
/// survivor.
#[test]
fn a_merge_is_judged_against_the_chart() {
    let state = chart(
        &[
            "kappa", "lambda", "sigma", "omega", "rho", "tau", "beta", "delta",
        ],
        &[
            ("lambda", "f1", Some("kappa")),
            ("sigma", "f1", Some("lambda")),
            ("tau", "f1", Some("beta")),
        ],
    );
    assert!(matches!(
        merge(&state, "kappa", "sigma", "bot:sigma"),
        Err(Declined::Refused(MemoryError::ChartCycle { .. }))
    ));
    merge(&state, "omega", "rho", "bot:rho").expect("two bots on no chain merge");
    assert!(matches!(
        merge(&state, "tau", "rho", "bot:delta"),
        Err(Declined::Refused(
            MemoryError::MergeCarriesGuardedKeys { .. }
        ))
    ));
    merge(&state, "tau", "rho", ASSISTANT).expect("the assistant adopts by merging");
}
