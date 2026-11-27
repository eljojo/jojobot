//! **The kind set, in a process of its own.**
//!
//! A process parses the kinds it has seen declared: the shipped ones, always, and
//! those a store's declarations interned. Whether a kind is declared NOW is the
//! store's answer, asked of its own [`KindSet`](kinds::KindSet). The interner only
//! grows, so a case that interns a kind reaches every test beside it: these cases
//! each use a token of their own, and share one binary.

use jojobot_domain::mailbox::testing::InMemoryMailboxes;
use jojobot_domain::memory::kinds::{self, KindSet, NotAKind};
use jojobot_domain::memory::mention::{self, KindsUnloaded};
use jojobot_domain::memory::types::Origin;
use jojobot_domain::memory::{Boot, Entity, EntityId, EntityKind, validate_subject_in};

#[path = "support/claims_log.rs"]
mod claims_log;

/// A minimal entity a mention can resolve against.
fn thing(handle: &str, badge: Option<&str>) -> Entity {
    Entity {
        folded_names: Vec::new(),
        id: EntityId(handle.into()),
        merged_into: None,
        kind: EntityId(handle.into()).kind().expect("a parsed kind"),
        name: handle.into(),
        aliases: Vec::new(),
        source: "the roster".into(),
        crm: None,
        parent: None,
        boot: Boot::OnDemand,
        badge: badge.map(str::to_string),
        archived: None,
    }
}

/// **A shipped kind always parses, and a kind parses once a store declared it.**
/// A token nobody declared never does, and parsing it interns nothing.
#[test]
fn a_shipped_kind_always_parses_and_a_declared_one_parses_once_a_store_holds_it() {
    assert_eq!(
        EntityId("person:alpha".into()).kind(),
        Some(EntityKind::PERSON),
        "a shipped kind parses with no store loaded",
    );
    assert_eq!(
        EntityId("gadget-one:one".to_string()).kind(),
        None,
        "a kind no store declared does not parse",
    );
    assert!(
        kinds::parse("gadget-one").is_err() && !kinds::all().contains(&"gadget-one".to_string()),
        "and parsing it did not intern it",
    );

    let _store = KindSet::new(vec![("gadget-one".to_string(), Origin::Declared)]);
    assert_eq!(
        EntityId("gadget-one:one".to_string())
            .kind()
            .map(|k| k.as_token()),
        Some("gadget-one"),
        "a kind a store declares parses from then on",
    );
}

/// **A store with no kinds and an undeclared token are different refusals.**
///
/// Two failures with two repairs, and they must not arrive wearing one sentence: a
/// store that was never seeded refuses `person` exactly as it refuses a typo, and a
/// reader told "unknown kind" about the most ordinary handle in the system goes
/// hunting for a misspelling that is not there.
#[test]
fn an_empty_store_set_and_an_undeclared_token_are_different_refusals() {
    assert_eq!(
        KindSet::new(Vec::new()).standing("person"),
        Err(NotAKind::SetNeverLoaded),
        "a store that holds no kind was never seeded, and that is not the handle's fault",
    );

    let refused = KindSet::shipped()
        .standing("gadget-two")
        .expect_err("no kind is named gadget-two");
    match refused {
        NotAKind::NotDeclared { token, known } => {
            assert_eq!(token, "gadget-two");
            assert!(
                known.contains(&"person".to_string()),
                "the refusal carries the kinds that ARE here: {known:?}",
            );
        }
        other => panic!("a seeded set names what it does not hold: {other:?}"),
    }
}

/// **A refusal says which of the three things is wrong, and none of them
/// recites a hardcoded list of kinds.**
///
/// The set is data, so a sentence naming ten nouns goes stale the first time an
/// instance declares an eleventh — and a caller reading it about a kind their
/// own store holds is being told something false.
///
/// The three answers have three repairs, which is why one sentence cannot
/// serve them: fix the handle's shape, boot a process that seeded, or declare
/// the kind. **Only the last one names kinds, and it names the ones this
/// process actually loaded** — that is the way forward rule 68 asks for, and it
/// is a read of the set rather than a list somebody wrote down.
///
/// It lives here because it empties the set, which reaches every test beside it.
#[test]
fn a_refusal_says_which_thing_is_wrong_and_recites_no_written_list() {
    let shipped = KindSet::shipped();
    let shape = validate_subject_in(&shipped, &EntityId("not a handle".into()))
        .expect_err("a handle that is no handle is refused")
        .to_string();
    assert!(
        shape.contains("kind:slug"),
        "a malformed handle is told the grammar: {shape}",
    );

    let undeclared = validate_subject_in(&shipped, &EntityId("gadget-three:one".into()))
        .expect_err("a kind nobody declared is refused")
        .to_string();
    assert!(
        undeclared.contains("gadget-three") && undeclared.contains("person"),
        "the refusal names the token sent and the kinds the store holds: {undeclared}",
    );

    let unseeded = validate_subject_in(
        &KindSet::new(Vec::new()),
        &EntityId("gadget-three:one".into()),
    )
    .expect_err("a store that was never seeded cannot read a handle")
    .to_string();
    assert!(
        !unseeded.contains("no kind is named"),
        "an unseeded store does not blame the handle: {unseeded}",
    );

    // **Whole words, not substrings.** `nothing` carries `thing` inside it, and a
    // check that counted that would fail on a sentence naming no kind at all.
    for said in [&shape, &unseeded] {
        let named: Vec<&str> = EntityKind::ALL
            .into_iter()
            .map(|kind| kind.as_token())
            .filter(|token| {
                said.split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|word| word == *token)
            })
            .collect();
        assert!(
            named.is_empty(),
            "this refusal knows nothing about which kinds exist, so it must name none, and it \
             names {named:?}: {said}",
        );
    }
}

/// **A mailbox store holds no kinds, so building its double fills nothing.** The
/// shipped kinds parse in every process, so the double needs no seeding.
#[test]
fn a_bare_mail_double_parses_a_shipped_handle() {
    let _bare = InMemoryMailboxes::new();
    assert_eq!(
        EntityId("bot:gamma".into()).kind(),
        Some(EntityKind::BOT),
        "a handle naming a shipped kind parses with no store loaded",
    );
}

/// **A store that holds no kinds turns a mention from a rewrite into a refusal.**
///
/// A seeded store tells a real mention from an ordinary word by asking its kind set
/// (rule 68's own shape, one layer down). An empty one cannot ask anything, so
/// treating `@person:milhouse` as plain text would silently drop the very thing the
/// author asked jojobot to remember. This pins the refusal against the seeded column
/// as the control.
#[test]
fn an_empty_store_set_turns_a_mention_into_a_refusal_rather_than_leaving_it_as_words() {
    let known = [thing("person:milhouse", Some("k7h2mn"))];

    assert_eq!(
        mention::resolved(
            &kinds::KindSet::shipped(),
            "ask @person:milhouse about it",
            &known
        ),
        Ok("ask @#k7h2mn about it".to_string()),
        "on a seeded set the mention resolves — the control",
    );

    assert_eq!(
        mention::resolved(
            &kinds::KindSet::new(Vec::new()),
            "ask @person:milhouse about it",
            &known
        ),
        Err(KindsUnloaded),
        "on a set never seeded the same text is a refusal, not a silent no-op",
    );
}

/// **A reason that names a mention, over a State whose process set was never loaded,
/// answers `KindsNeverLoaded`.**
///
/// A reason is text a caller writes. `prepared_reason` resolves the mentions in it
/// against the roster the State serves, and an unloaded set cannot tell a mention from
/// a word, so the answer is a refusal, not the words as typed. The control is the same
/// reason over a loaded set, which resolves to the badge the thing wears. The State is
/// the one a write over the log reads: nothing in it names a kind.
#[test]
fn an_unloaded_set_refuses_a_reason_that_names_a_mention_rather_than_keeping_its_words() {
    use jojobot_domain::log::claims::{Reads, State, import};
    use jojobot_domain::memory::MemoryError;
    use std::sync::{Arc, Mutex};

    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime for this one case");
    let reads_over = |state: State| {
        Reads::new(
            Arc::new(Mutex::new(state)),
            Arc::new(|| Ok::<(), MemoryError>(())),
        )
    };
    let reason = "because @person:milhouse said so";

    let mut declaring = State::default();
    for event in import::reconcile_kinds(&declaring, &kinds::SHIPPED, &[]) {
        declaring.apply(&event);
    }
    let loaded = runtime
        .block_on(mention::prepared_reason(
            &reads_over(declaring),
            Some(reason),
            false,
        ))
        .expect("over a loaded set a reason that names nothing known is kept as written");
    assert_eq!(
        loaded.0.as_deref(),
        Some(reason),
        "the control: a handle the State does not hold stays the words typed"
    );

    let refused = runtime
        .block_on(mention::prepared_reason(
            &reads_over(State::default()),
            Some(reason),
            false,
        ))
        .map(|(stored, _)| stored);
    assert!(
        matches!(
            refused,
            Err(MemoryError::KindsNeverLoaded { attempted: None })
        ),
        "an unloaded set refuses the reason: {refused:?}"
    );
}

#[tokio::test]
async fn an_unloaded_set_refuses_a_retract_naming_a_mention_in_its_reason_rather_than_writing_it_silently()
 {
    use jojobot_domain::memory::{FactStatus, MemoryError, NewEntity, NewFact};
    let world = claims_log::World::new().await;
    let subject = EntityId("person:homer".into());
    let other = EntityId("person:milhouse".into());
    let mut mentioned_badge = None;
    for id in [&subject, &other] {
        let added = world
            .writes
            .add_entity(NewEntity::new(id.clone(), id.slug(), "test"))
            .await
            .expect("add_entity ok")
            .written()
            .expect("not blocked");
        if id == &other {
            mentioned_badge = added.badge;
        }
    }
    let first = world
        .writes
        .capture(NewFact::about(
            subject.clone(),
            "a claim to retract while loaded",
            jiff::civil::date(2026, 1, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked")
        .address();
    let second = world
        .writes
        .capture(NewFact::about(
            subject.clone(),
            "a claim to retract while unloaded",
            jiff::civil::date(2026, 1, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked")
        .address();
    let retracted = world
        .writes
        .retract(
            &first,
            Some("ask @person:milhouse about it"),
            jiff::civil::date(2026, 1, 2),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("retracts while loaded — the control");
    assert_eq!(
        retracted.retracted.status,
        jojobot_domain::memory::FactStatus::Archived,
        "a loaded process retracts the claim",
    );
    assert_eq!(
        world
            .reads
            .recall(&subject)
            .await
            .unwrap()
            .into_iter()
            .find(|fact| fact.id == first.local)
            .unwrap()
            .status,
        FactStatus::Archived
    );
    let stored = world
        .reads
        .at(|state| {
            let located = state.claim_at(&retracted.record.address().to_string())?;
            state.fact(&located.record).map(|fact| fact.content)
        })
        .expect("the State is readable")
        .expect("the retraction account is held");
    assert_eq!(
        stored,
        format!(
            "ask @#{} about it",
            mentioned_badge.expect("the mentioned entity has a badge")
        ),
        "the loaded control stores the mention as a stable identity"
    );
    let empty = world
        .reads
        .at(|state| jojobot_domain::log::claims::import::reconcile_kinds(state, &[], &[]))
        .unwrap();
    world.append(empty).await;
    let before = world
        .reads
        .at(|state| {
            let located = state.claim_at(&second.to_string())?;
            state.fact(&located.record)
        })
        .expect("the preceding claim lookup is healthy")
        .expect("the claim to retract is held");
    assert_eq!(before.status, FactStatus::Active);
    let refused = world
        .writes
        .retract(
            &second,
            Some("ask @person:milhouse about it"),
            jiff::civil::date(2026, 1, 2),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await;
    assert!(
        matches!(
            refused,
            Err(MemoryError::KindsNeverLoaded { attempted: None })
        ),
        "an unloaded process refuses the write rather than storing the mention as plain words: \
         {refused:?}",
    );
    let after = world
        .reads
        .at(|state| {
            let located = state.claim_at(&second.to_string())?;
            state.fact(&located.record)
        })
        .expect("the claim lookup stays healthy")
        .expect("the refused claim stays held");
    assert_eq!(after, before);
}
