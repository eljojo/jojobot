//! **The chart as an edit, a retraction and a merge judge it**, each over the
//! State it decides from. A manager is stored as the permanent id of the bot it
//! names, behind the mention mark, so every row reads an id and sends a handle.

use std::collections::{BTreeMap, BTreeSet};

use super::super::tests::{apply, archived, body, claim, clear, created, object, write};
use super::super::{ClaimBody, ClaimEvent, State};
use super::merge::{MergeRequest, prepare_merge};
use super::{Door, PatchRequest, Refusal, prepare_patch};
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
            creating: false,
        },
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
) -> Result<super::merge::MergePlan, MemoryError> {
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
        Err(MemoryError::ChartCycle { .. })
    ));
    merge(&state, "omega", "rho", "bot:rho").expect("two bots on no chain merge");
    assert!(matches!(
        merge(&state, "tau", "rho", "bot:delta"),
        Err(MemoryError::MergeCarriesGuardedKeys { .. })
    ));
    merge(&state, "tau", "rho", ASSISTANT).expect("the assistant adopts by merging");
}

use crate::memory::bot_request::{DESIRED, GENERATION, OBSERVED_STATE, TARGET_BOT};

/// A request `slug` holding one claim `f1` with `pairs` as its writes, and a link
/// value stored as the permanent id of the bot it names, as a store keeps it.
fn with_request(state: &mut State, slug: &str, pairs: &[(&str, &str)]) {
    let (home, handle) = (format!("q-{slug}"), format!("bot-request:{slug}"));
    apply(
        state,
        &ClaimEvent::ObjectCreated {
            object: object(&home),
            body: body("bot-request", slug),
        },
    );
    apply(
        state,
        &ClaimEvent::AddressBound {
            object: object(&home),
            address: handle,
        },
    );
    apply(state, &created("r-f1", inferred("f1", &home, "a request")));
    for (ordinal, (key, value)) in (1..).zip(pairs) {
        let stored = match *key {
            TARGET_BOT | REPORTS_TO => format!("{}o-{value}", crate::memory::mention::MARK),
            _ => value.to_string(),
        };
        apply(state, &write("r-f1", &home, key, ordinal, &stored));
    }
}

/// A claim an AI inferred, which a bot may rewrite as it may a chart's.
fn inferred(label: &str, home: &str, content: &str) -> ClaimBody {
    ClaimBody {
        provenance: Provenance::Inference,
        standing: Standing::Open,
        ..claim(label, home, content, 1)
    }
}

fn setting(key: &str, value: &str) -> FactPatch {
    FactPatch {
        fields: [(key.to_string(), value.to_string())].into(),
        sets: [key.to_string()].into(),
        ..FactPatch::default()
    }
}

/// **A request's spec is judged by the chain above its target.** `alpha` manages
/// the target `beta`; `gamma` is outside that chain. The manager writes the spec, an
/// outsider and the target do not, the target never moves, the status is no bot's,
/// and the same keys on an ordinary record are nobody's business.
#[test]
fn a_request_spec_is_judged_by_the_chain_above_its_target() {
    use Verdict::{Lands, NotYours};

    let mut state = chart(
        &["alpha", "beta", "gamma"],
        &[("beta", "f1", Some("alpha"))],
    );
    with_request(
        &mut state,
        "alpha",
        &[(TARGET_BOT, "beta"), (DESIRED, "running")],
    );
    apply(
        &mut state,
        &ClaimEvent::ObjectCreated {
            object: object("o-scrapbook"),
            body: body("topic", "scrapbook"),
        },
    );
    apply(
        &mut state,
        &ClaimEvent::AddressBound {
            object: object("o-scrapbook"),
            address: "topic:scrapbook".into(),
        },
    );
    apply(
        &mut state,
        &created("r-p1", inferred("f1", "o-scrapbook", "a note")),
    );
    let both = FactPatch {
        fields: [
            (DESIRED.to_string(), "x".to_string()),
            (OBSERVED_STATE.to_string(), "y".to_string()),
        ]
        .into(),
        sets: [DESIRED.to_string(), OBSERVED_STATE.to_string()].into(),
        ..FactPatch::default()
    };
    for (address, caller, patch, expected) in [
        (
            "bot-request:alpha#f1",
            "bot:gamma",
            setting(DESIRED, "stopped"),
            NotYours,
        ),
        (
            "bot-request:alpha#f1",
            "bot:beta",
            setting(DESIRED, "stopped"),
            NotYours,
        ),
        (
            "bot-request:alpha#f1",
            "bot:alpha",
            setting(DESIRED, "stopped"),
            Lands,
        ),
        (
            "bot-request:alpha#f1",
            "bot:alpha",
            setting(TARGET_BOT, "bot:gamma"),
            NotYours,
        ),
        (
            "bot-request:alpha#f1",
            "bot:gamma",
            setting(TARGET_BOT, "bot:gamma"),
            NotYours,
        ),
        (
            "bot-request:alpha#f1",
            "bot:alpha",
            setting(OBSERVED_STATE, "running"),
            NotYours,
        ),
        ("topic:scrapbook#f1", "bot:gamma", both, Lands),
    ] {
        let request = asked(address, caller, patch, false);
        assert_eq!(
            judged(&state, &request),
            expected,
            "{address} by {caller}: {:?}",
            request.patch
        );
    }
    let outsider = asked(
        "bot-request:alpha#f1",
        "bot:gamma",
        setting(DESIRED, "stopped"),
        false,
    );
    match prepare_patch(&state, &[], &outsider) {
        Err(Refusal::Unlicensed(MemoryError::KeyNotYours { allowed, .. })) => {
            assert_eq!(
                allowed,
                vec![bot("alpha").to_string()],
                "the refusal names the manager"
            );
        }
        other => panic!("the outsider's edit: {other:?}"),
    }
}

/// **The first target of a request is judged by the target's chain, not by a
/// manager the request already holds.** The request holds a `reports_to` under
/// `epsilon` and no target; `delta`, above `epsilon`, is not above the target `zeta`,
/// whose manager `eta` is.
#[test]
fn a_first_target_is_judged_by_the_target_and_not_a_held_manager() {
    use Verdict::{Lands, NotYours};

    let mut state = chart(
        &["delta", "epsilon", "eta", "zeta"],
        &[
            ("epsilon", "f1", Some("delta")),
            ("zeta", "f1", Some("eta")),
        ],
    );
    with_request(&mut state, "sigma", &[(REPORTS_TO, "epsilon")]);
    for (caller, expected) in [("bot:delta", NotYours), ("bot:eta", Lands)] {
        let request = asked(
            "bot-request:sigma#f1",
            caller,
            setting(TARGET_BOT, "bot:zeta"),
            false,
        );
        assert_eq!(judged(&state, &request), expected, "{caller}");
    }
}

/// **Nobody takes back a claim that sets only the generation of a request**, by
/// retraction or by archive, for the manager and the target alike. A claim that holds
/// a spec key beside the number is still the manager's to take back.
#[test]
fn a_claim_that_sets_only_the_generation_is_not_taken_back() {
    let mut state = chart(&["alpha", "beta"], &[("beta", "f1", Some("alpha"))]);
    with_request(
        &mut state,
        "omega",
        &[
            (TARGET_BOT, "beta"),
            (DESIRED, "running"),
            (GENERATION, "1"),
        ],
    );
    for (record, label, pairs) in [
        ("r-number", "f2", vec![(GENERATION, "3")]),
        (
            "r-spec",
            "f3",
            vec![(DESIRED, "stopped"), (GENERATION, "2")],
        ),
    ] {
        apply(
            &mut state,
            &created(record, inferred(label, "q-omega", "a spec")),
        );
        for (ordinal, (key, value)) in (1..).zip(pairs) {
            apply(&mut state, &write(record, "q-omega", key, ordinal, value));
        }
    }
    for caller in ["bot:alpha", "bot:beta"] {
        for retraction in [true, false] {
            let request = asked("bot-request:omega#f2", caller, archive(), retraction);
            assert!(
                matches!(
                    prepare_patch(&state, &[], &request),
                    Err(Refusal::Invalid(MemoryError::KeyNotYours { ref key, .. })) if key == GENERATION
                ),
                "{caller}, retraction {retraction}"
            );
        }
    }
    let request = asked("bot-request:omega#f3", "bot:alpha", archive(), true);
    assert_eq!(
        judged(&state, &request),
        Verdict::Lands,
        "a claim that carries a spec key is taken back"
    );
}

/// A topic `slug` whose one claim writes each of `writes` in order, a `None` being
/// a clear of the key.
fn with_topic(state: &mut State, slug: &str, writes: &[(&str, Option<&str>)]) {
    let (home, record) = (format!("t-{slug}"), format!("r-t-{slug}"));
    apply(
        state,
        &ClaimEvent::ObjectCreated {
            object: object(&home),
            body: body("topic", slug),
        },
    );
    apply(
        state,
        &ClaimEvent::AddressBound {
            object: object(&home),
            address: format!("topic:{slug}"),
        },
    );
    apply(state, &created(&record, inferred("f1", &home, "a note")));
    for (ordinal, (key, value)) in (1..).zip(writes) {
        let event = match value {
            Some(value) => write(&record, &home, key, ordinal, value),
            None => clear(&record, &home, key, ordinal),
        };
        apply(state, &event);
    }
}

fn fold(
    state: &State,
    folded: &str,
    survivor: &str,
    caller: &str,
) -> Result<super::merge::MergePlan, MemoryError> {
    prepare_merge(
        state,
        &[],
        &MergeRequest {
            folded: EntityId(folded.to_string()),
            survivor: EntityId(survivor.to_string()),
            reason: None,
            day: jiff::civil::date(2026, 10, 4),
            caller: EntityId(caller.to_string()),
            runs: Default::default(),
        },
    )
}

/// **A request's spec does not move onto another thing by a merge.** The survivor
/// of the merge is no request, so the keys of the spec would land unjudged: the
/// merge is refused for every caller, the manager included. **Paired**: an
/// ordinary record folds into the same survivor.
#[test]
fn a_bot_request_is_not_folded_into_another_thing() {
    let mut state = chart(
        &["alpha", "beta", "gamma"],
        &[("beta", "f1", Some("alpha"))],
    );
    with_request(
        &mut state,
        "alpha",
        &[(TARGET_BOT, "beta"), (DESIRED, "running")],
    );
    with_topic(&mut state, "alpha", &[]);
    with_topic(
        &mut state,
        "beta",
        &[(DESIRED, Some("x")), (OBSERVED_STATE, Some("y"))],
    );
    for caller in ["bot:gamma", "bot:alpha"] {
        assert!(
            matches!(
                fold(&state, "bot-request:alpha", "topic:alpha", caller),
                Err(MemoryError::MergeCarriesGuardedKeys { .. })
            ),
            "{caller}"
        );
    }
    fold(&state, "topic:beta", "topic:alpha", "bot:gamma")
        .expect("an ordinary record folds with the same words");
}

/// **A merge judges the keys a duplicate wrote, not only the keys it holds.** A
/// duplicate that set a guarded key and then cleared it holds nothing under it, but
/// the fold interleaves its whole history, so the clear would land on the survivor
/// and take the key off it. The merge is refused as if the duplicate still held the
/// key, for a spec key and a status key of a request and for a ceiling alike. It
/// lands once the claim that set the key is archived. **Paired**: a duplicate that
/// never wrote a guarded key folds into the same request.
#[test]
fn a_merge_judges_a_guarded_key_its_duplicate_set_and_cleared() {
    use crate::memory::THOUGHT_CAPACITY;

    let mut state = chart(
        &["alpha", "beta", "gamma", "delta"],
        &[("beta", "f1", Some("alpha"))],
    );
    with_request(
        &mut state,
        "alpha",
        &[(TARGET_BOT, "beta"), (DESIRED, "running")],
    );
    // (duplicate, key, value written then cleared, survivor, the caller who merges)
    for (duplicate, key, value, survivor, caller) in [
        (
            "alpha",
            DESIRED,
            "stopped",
            "bot-request:alpha",
            "bot:gamma",
        ),
        (
            "beta",
            OBSERVED_STATE,
            "bound",
            "bot-request:alpha",
            "bot:alpha",
        ),
        ("gamma", THOUGHT_CAPACITY, "9", "bot:delta", "bot:delta"),
    ] {
        with_topic(&mut state, duplicate, &[(key, Some(value)), (key, None)]);
        let folded = format!("topic:{duplicate}");
        match fold(&state, &folded, survivor, caller) {
            Err(MemoryError::MergeCarriesGuardedKeys { keys, .. }) => {
                assert!(keys.to_string().contains(key), "{key}: {keys}");
            }
            other => panic!("{key}: a clear of a guarded key landed unjudged: {other:?}"),
        }
        // The route the refusal names: archiving the claim that set the key takes
        // its writes out of the history.
        apply(
            &mut state,
            &archived(&format!("r-t-{duplicate}"), "f1", &format!("t-{duplicate}")),
        );
        fold(&state, &folded, survivor, caller).unwrap_or_else(|err| {
            panic!("{key}: an archived claim wrote nothing that counts: {err:?}")
        });
    }
    with_topic(&mut state, "delta", &[]);
    fold(&state, "topic:delta", "bot-request:alpha", "bot:gamma")
        .expect("a duplicate that never wrote a guarded key folds into the same request");
    // The number is read from the request alone, so a duplicate holding one of its
    // own is not folded in, whoever asks.
    with_topic(&mut state, "epsilon", &[(GENERATION, Some("9"))]);
    assert!(matches!(
        fold(&state, "topic:epsilon", "bot-request:alpha", "bot:alpha"),
        Err(MemoryError::MergeCarriesGuardedKeys { .. })
    ));
}
