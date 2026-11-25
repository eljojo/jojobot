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

/// **A refusal says which of the three things is wrong, and none of them recites a
/// hardcoded list of kinds.** Only the undeclared-kind refusal names kinds, and it
/// names the ones the store holds.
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

/// **The same refusal, through a verb a caller actually calls.**
///
/// [`mention::resolved`] proves the discriminator; this proves it reaches a
/// real write. `retract` is the one that isolates it: unlike `capture`,
/// `update_fact`, `merge` and `set_prose` — which all validate their own
/// subject's kind before this text is ever reached, and so would refuse on
/// an unloaded set for a reason that has nothing to do with the mention in
/// its `reason` — `retract` resolves its address by a plain handle lookup
/// that does not ask the kind set anything. So this is the one call where a
/// green result actually depends on the mention fix rather than on a
/// different guard nobody touched agreeing by coincidence.
#[test]
fn an_unloaded_set_refuses_a_retract_naming_a_mention_in_its_reason_rather_than_writing_it_silently()
 {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime for this one case");

    let fake = std::sync::Arc::new(jojobot_domain::memory::testing::InMemoryMemory::booted());
    let store: std::sync::Arc<dyn jojobot_domain::memory::Memory> = fake.clone();
    let subject = EntityId("person:homer".into());
    let other = EntityId("person:milhouse".into());
    for id in [&subject, &other] {
        runtime
            .block_on(jojobot_domain::memory::Memory::add_entity(
                store.as_ref(),
                jojobot_domain::memory::NewEntity::new(id.clone(), id.slug(), "test"),
            ))
            .expect("add_entity ok")
            .written()
            .expect("not blocked");
    }
    let mentioning = mention::Mentioning::new(store.clone());
    // Two facts, one for each retract below — a second retract on the same
    // address would refuse as already-retracted, which is a different
    // failure than the one this case means to isolate.
    let capture = |content: &'static str| {
        runtime
            .block_on(jojobot_domain::memory::Memory::capture(
                &mentioning,
                jojobot_domain::memory::NewFact::about(
                    subject.clone(),
                    content,
                    jiff::civil::date(2026, 1, 1),
                ),
            ))
            .expect("capture ok")
            .written()
            .expect("not blocked")
            .address()
    };
    let first = capture("a claim to retract while loaded");
    let second = capture("a claim to retract while unloaded");

    let retracted = runtime
        .block_on(jojobot_domain::memory::Memory::retract(
            &mentioning,
            &first,
            Some("ask @person:milhouse about it"),
            jiff::civil::date(2026, 1, 2),
            &jojobot_domain::memory::EntityId("bot:sigma".into()),
            None,
        ))
        .expect("retracts while loaded — the control");
    assert_eq!(
        retracted.retracted.status,
        jojobot_domain::memory::FactStatus::Archived,
        "a loaded process retracts the claim",
    );

    fake.set_kinds(Vec::new());
    let refused = runtime.block_on(jojobot_domain::memory::Memory::retract(
        &mentioning,
        &second,
        Some("ask @person:milhouse about it"),
        jiff::civil::date(2026, 1, 2),
        &jojobot_domain::memory::EntityId("bot:sigma".into()),
        None,
    ));
    assert!(
        matches!(
            refused,
            Err(jojobot_domain::memory::MemoryError::KindsNeverLoaded { .. })
        ),
        "an unloaded process refuses the write rather than storing the mention as plain words: \
         {refused:?}",
    );
}
