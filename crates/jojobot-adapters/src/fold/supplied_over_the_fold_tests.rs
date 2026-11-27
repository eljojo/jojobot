//! Scoped mention names and admission over the event log.
use crate::testing::log_harness::LogHarness;
use crate::testing::log_memory::LogMemory;
use jojobot_domain::log::claims::{Reads, Writes};
use jojobot_domain::memory::owned::{Provision, Provisions};
use jojobot_domain::memory::{Entity, EntityId, EntityKind, EntityPatch, NewEntity};
use std::sync::Arc;

struct Store {
    writes: Writes,
    reads: Reads,
    memory: LogMemory,
}
impl Store {
    fn of(harness: &LogHarness) -> Self {
        Self {
            writes: harness.writes.clone(),
            reads: harness.reads.clone(),
            memory: LogMemory::of(harness),
        }
    }
}

async fn the_mention_stack() -> (Store, (), Arc<Store>) {
    let harness = LogHarness::boot(&shipped(), &[]).await;
    (Store::of(&harness), (), Arc::new(Store::of(&harness)))
}
fn loops() -> EntityId {
    EntityId("view:loops".into())
}

fn shipped() -> Provisions {
    let record = Provision::record(
        Entity {
            folded_names: Vec::new(),
            id: loops(),
            kind: EntityKind::VIEW,
            name: "The shipped board".into(),
            aliases: Vec::new(),
            source: "jojobot".into(),
            crm: None,
            parent: None,
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        },
        std::collections::BTreeMap::from([("selects".to_string(), "work".to_string())]),
    );
    Provisions::new(vec![record])
}

fn named(rows: &[Entity], id: &EntityId) -> Vec<String> {
    rows.iter()
        .filter(|row| row.id == *id)
        .map(|row| row.name.clone())
        .collect()
}

fn spelled_thing(n: usize) -> EntityId {
    let mut state = (n as u64 + 1).wrapping_mul(6364136223846793005);
    let slug: String = (0..12)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (b'a' + ((state >> 33) % 26) as u8) as char
        })
        .collect();
    EntityId(format!("{}:{}", "thing", slug))
}

fn spelled_slug(n: usize) -> String {
    spelled_thing(n)
        .0
        .split_once(':')
        .expect("a handle")
        .1
        .to_string()
}

async fn add_things(layer: &Store, ids: &[&EntityId]) {
    for id in ids {
        layer
            .writes
            .add_entity(jojobot_domain::memory::NewEntity::new(
                (*id).clone(),
                &id.0,
                "fold-image",
            ))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }
}

async fn claim_key(layer: &Store, subject: &EntityId, words: &str, field: &str, value: &str) {
    use jojobot_domain::memory::NewFact;

    let mut fact = NewFact::about(subject.clone(), words, jiff::civil::date(2026, 9, 2));
    fact.session = Some("fold-image".into());
    fact.fields.insert(field.into(), value.into());
    fact.sets = std::collections::BTreeSet::from([field.to_string()]);
    layer
        .writes
        .capture(fact)
        .await
        .expect("captured")
        .written()
        .expect("not blocked");
}

async fn numbers_its_members(layer: &Store, container: &EntityId) {
    let key = jojobot_domain::memory::numbered::NUMBERS_BY;
    claim_key(layer, container, "numbers its members", key, "number").await;
}

async fn numbered_under(layer: &Store, container: &EntityId, members: &[(&EntityId, &str)]) {
    use jojobot_domain::memory::NewEntity;

    for (member, number) in members {
        layer
            .writes
            .add_entity(NewEntity {
                parent: Some(container.clone()),
                ..NewEntity::new((*member).clone(), &member.0, "fold-image")
            })
            .await
            .expect("add")
            .written()
            .expect("not blocked");
        claim_key(layer, member, "is a member", "number", number).await;
    }
}

async fn numbered_collection(layer: &Store, collection: &EntityId, members: &[(&EntityId, &str)]) {
    add_things(layer, &[collection]).await;
    numbers_its_members(layer, collection).await;
    numbered_under(layer, collection, members).await;
}

#[tokio::test]
async fn the_names_read_renders_and_resolves_as_the_whole_roster_does() {
    use jojobot_domain::memory::mention::{
        known_among_reads as known_among, render_roster, rendered, resolved,
        roster_for_reads as roster_for, roster_for_whole,
    };

    let (layer, _, provisioned) = the_mention_stack().await;
    let make = |n: usize| EntityId(format!("{}:{}", "person", spelled_slug(n)));
    let (renamed, merged_a, merged_b, merged_c, archived, plain) =
        (make(1), make(2), make(3), make(4), make(5), make(6));
    add_things(
        &layer,
        &[&renamed, &merged_a, &merged_b, &merged_c, &archived, &plain],
    )
    .await;
    let new_name = EntityId(format!("{}:{}", "person", spelled_slug(7)));
    layer
        .writes
        .rename_entity(
            &renamed,
            &new_name,
            None,
            jiff::civil::date(2026, 9, 3),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("renamed");
    for (gone, kept) in [(&merged_a, &merged_b), (&merged_b, &merged_c)] {
        layer
            .writes
            .merge(
                gone,
                kept,
                Some("filed twice"),
                jiff::civil::date(2026, 9, 3),
                &EntityId("bot:sigma".into()),
                None,
            )
            .await
            .expect("merged");
    }
    layer
        .writes
        .archive_entity(&archived, "done", None)
        .await
        .expect("archived");
    // A numbered collection and its members.
    let collection = EntityId(format!("{}:{}", "topic", spelled_slug(8)));
    let (first, second) = (
        EntityId(format!("{}:{}", "topic", spelled_slug(9))),
        EntityId(format!("{}:{}", "topic", spelled_slug(10))),
    );
    numbered_collection(&layer, &collection, &[(&first, "1"), (&second, "2")]).await;
    // Member 1 numbers members of its own, and a second collection is read by the
    // handle it gave up.
    let inner = EntityId(format!("{}:{}", "topic", spelled_slug(11)));
    numbers_its_members(&layer, &first).await;
    numbered_under(&layer, &first, &[(&inner, "3")]).await;
    let (before, after, kept) = (
        EntityId(format!("{}:{}", "topic", spelled_slug(12))),
        EntityId(format!("{}:{}", "topic", spelled_slug(13))),
        EntityId(format!("{}:{}", "topic", spelled_slug(14))),
    );
    numbered_collection(&layer, &before, &[(&kept, "1")]).await;
    layer
        .writes
        .rename_entity(
            &before,
            &after,
            None,
            jiff::civil::date(2026, 9, 3),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("renamed");

    let (folded_collection, surviving_collection, folded_member) = (
        EntityId(format!("{}:{}", "topic", spelled_slug(15))),
        EntityId(format!("{}:{}", "topic", spelled_slug(16))),
        EntityId(format!("{}:{}", "topic", spelled_slug(17))),
    );
    numbered_collection(&layer, &folded_collection, &[]).await;
    add_things(&layer, &[&surviving_collection]).await;
    numbers_its_members(&layer, &surviving_collection).await;
    layer
        .writes
        .merge(
            &folded_collection,
            &surviving_collection,
            Some("filed twice"),
            jiff::civil::date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("merged");
    numbered_under(&layer, &surviving_collection, &[(&folded_member, "1")]).await;

    // The texts: every kind of name, typed and as a stored mark.
    let whole = render_roster(&provisioned.memory)
        .await
        .expect("the roster");
    let badge_of = |id: &EntityId| {
        whole
            .iter()
            .find(|entity| entity.id == *id)
            .and_then(|entity| entity.badge.clone())
            .unwrap_or_else(|| panic!("{id:?} wears a badge"))
    };
    // Each text, and whether the names read answers every name it holds. A name that
    // is no thing is a miss, and a write of it takes the whole roster for the offers a
    // refusal carries; every other text is answered by the scoped read alone.
    let mut texts: Vec<(String, bool)> = Vec::new();
    for (handle, answered) in [
        (new_name.0.clone(), true),
        (renamed.0.clone(), true),
        (merged_a.0.clone(), true),
        (merged_b.0.clone(), true),
        (merged_c.0.clone(), true),
        (archived.0.clone(), true),
        (plain.0.clone(), true),
        (format!("{}/2", collection.0), true),
        (format!("{}/9", collection.0), false),
        // A slash and digits that are no number: the mention ends at the slash, and
        // the collection it ends at is what the text names.
        (format!("{}/01", collection.0), false),
        (format!("{}/0", collection.0), false),
        (format!("{}/99999999999999999999999", collection.0), false),
        (format!("{}/01", plain.0), false),
        (format!("{}/1/3", collection.0), true),
        (format!("{}/1/4", collection.0), false),
        (format!("{}/1", before.0), true),
        (format!("{}/9", before.0), false),
        (format!("{}/1", after.0), true),
        ("view:loops".to_string(), true),
        (format!("{}:{}", "person", spelled_slug(99)), false),
    ] {
        texts.push((format!("saw @{handle} again"), answered));
    }
    for id in [
        &new_name, &merged_a, &merged_b, &merged_c, &archived, &plain,
    ] {
        texts.push((format!("kept @#{} here", badge_of(id)), true));
    }
    texts.push(("a mark nothing wears @#zzzzzz here".to_string(), true));
    texts.push((
        format!("both @{} and @#{}", plain.0, badge_of(&merged_a)),
        true,
    ));

    for (text, answered) in &texts {
        let names = provisioned
            .reads
            .names(&jojobot_domain::memory::mention::wanted_by(
                &jojobot_domain::memory::kinds::KindSet::shipped(),
                &[text.as_str()],
            ))
            .await
            .expect("names")
            .expect("the stack answers a names read");
        assert_eq!(
            names.missed.is_empty(),
            *answered,
            "the names read answers every name of {text:?}: {:?}",
            names.missed
        );
        let scoped = known_among(&provisioned.reads, &[text.as_str()])
            .await
            .expect("names");
        // A render is held to what a store with no names read serves: the listing and
        // the markers of the collections that number, and no synthetic member.
        assert_eq!(
            rendered(
                &jojobot_domain::memory::kinds::KindSet::shipped(),
                text,
                &scoped
            ),
            rendered(
                &jojobot_domain::memory::kinds::KindSet::shipped(),
                text,
                &whole
            ),
            "a render of {text:?}"
        );
        let scoped = roster_for(&provisioned.reads, &[text.as_str()])
            .await
            .expect("a scoped roster");
        let reference = roster_for_whole(&provisioned.memory, &[text.as_str()])
            .await
            .expect("the whole roster");
        assert_eq!(
            resolved(
                &jojobot_domain::memory::kinds::KindSet::shipped(),
                text,
                &scoped.known
            ),
            resolved(
                &jojobot_domain::memory::kinds::KindSet::shipped(),
                text,
                &reference.known
            ),
            "a write of {text:?}"
        );
    }
    for address in [
        format!("{folded_collection}/1"),
        format!("{folded_collection}/9"),
        format!("{surviving_collection}/1"),
    ] {
        let text = format!("saw @{address} again");
        let scoped = known_among(&provisioned.reads, &[&text]).await.unwrap();
        assert_eq!(
            rendered(
                &jojobot_domain::memory::kinds::KindSet::shipped(),
                &text,
                &scoped
            ),
            rendered(
                &jojobot_domain::memory::kinds::KindSet::shipped(),
                &text,
                &whole
            ),
            "{text}"
        );
        let scoped = roster_for(&provisioned.reads, &[&text]).await.unwrap();
        let reference = roster_for_whole(&provisioned.memory, &[&text])
            .await
            .unwrap();
        assert_eq!(
            resolved(
                &jojobot_domain::memory::kinds::KindSet::shipped(),
                &text,
                &scoped.known
            ),
            resolved(
                &jojobot_domain::memory::kinds::KindSet::shipped(),
                &text,
                &reference.known
            )
        );
    }
    for (address, member) in [
        (format!("{collection}/2"), &second),
        (format!("{collection}/1/3"), &inner),
        (format!("{before}/1"), &kept),
        (format!("{after}/1"), &kept),
    ] {
        let text = format!("@{address}");
        let expression = format!("ruled_by = {address}");
        let scoped = roster_for(&provisioned.reads, &[&text]).await.unwrap();
        let reference = roster_for_whole(&provisioned.memory, &[&text])
            .await
            .unwrap();
        let named =
            jojobot_domain::memory::mention::roster::members_named(&expression, &scoped.known);
        assert_eq!(named, format!("ruled_by = {member}"));
        assert_eq!(
            named,
            jojobot_domain::memory::mention::roster::members_named(&expression, &reference.known)
        );
    }
}

#[tokio::test]
async fn the_names_read_under_an_archived_collection_renders_as_the_whole_roster() {
    use jojobot_domain::memory::mention::{
        known_among_reads as known_among, render_roster, rendered,
    };

    let (layer, _, provisioned) = the_mention_stack().await;
    let collection = EntityId(format!("topic:{}", spelled_slug(18)));
    numbered_collection(&layer, &collection, &[]).await;
    layer
        .writes
        .archive_entity(&collection, "done", None)
        .await
        .unwrap();
    let text = format!("@{collection}/99");
    let whole = render_roster(&provisioned.memory).await.unwrap();
    let scoped = known_among(&provisioned.reads, &[&text]).await.unwrap();
    assert_eq!(
        rendered(
            &jojobot_domain::memory::kinds::KindSet::shipped(),
            &text,
            &whole
        ),
        text
    );
    assert_eq!(
        rendered(
            &jojobot_domain::memory::kinds::KindSet::shipped(),
            &text,
            &scoped
        ),
        rendered(
            &jojobot_domain::memory::kinds::KindSet::shipped(),
            &text,
            &whole
        )
    );
}

#[tokio::test]
async fn a_mark_followed_through_a_long_chain_of_merges_reaches_the_survivor() {
    use jojobot_domain::memory::mention::{
        known_among_reads as known_among, render_roster, rendered,
    };

    let (layer, _, provisioned) = the_mention_stack().await;
    let chain: Vec<EntityId> = (1..=70)
        .map(|n| EntityId(format!("{}:{}", "person", spelled_slug(n))))
        .collect();
    add_things(&layer, &chain.iter().collect::<Vec<_>>()).await;
    for pair in chain.windows(2) {
        layer
            .writes
            .merge(
                &pair[0],
                &pair[1],
                Some("filed twice"),
                jiff::civil::date(2026, 9, 3),
                &EntityId("bot:sigma".into()),
                None,
            )
            .await
            .expect("merged");
    }
    let whole = render_roster(&provisioned.memory)
        .await
        .expect("the roster");
    let badge = whole
        .iter()
        .find(|entity| entity.id == chain[0])
        .and_then(|entity| entity.badge.clone())
        .expect("the first of the chain wears a badge");
    let text = format!("kept @#{badge} here");
    let scoped = known_among(&provisioned.reads, &[text.as_str()])
        .await
        .expect("names");
    assert_eq!(
        rendered(
            &jojobot_domain::memory::kinds::KindSet::shipped(),
            &text,
            &scoped
        ),
        rendered(
            &jojobot_domain::memory::kinds::KindSet::shipped(),
            &text,
            &whole
        )
    );
}

#[tokio::test]
async fn a_names_read_of_a_supplied_record_lists_nothing() {
    use jojobot_domain::log::claims::State;
    use jojobot_domain::memory::Wanted;

    let harness = LogHarness::boot(&shipped(), &[]).await;
    let stack = Store::of(&harness);
    let mut missing = Wanted::default();
    missing.handles.insert(EntityId("view:alpha".into()));
    State::reset_listings_examined();
    let missed = stack
        .reads
        .names(&missing)
        .await
        .expect("names")
        .expect("the State answers");
    assert!(
        !missed.missed.is_empty(),
        "the control names a missing handle"
    );
    assert!(
        State::listings_examined() > 0,
        "a miss lists suggestions, so the counter observes the names path"
    );
    let mut wanted = Wanted::default();
    wanted.handles.insert(loops());
    State::reset_listings_examined();
    let names = stack
        .reads
        .names(&wanted)
        .await
        .expect("names")
        .expect("the stack answers a names read");
    assert_eq!(named(&names.known, &loops()), ["The shipped board"]);
    assert!(names.missed.is_empty(), "{:?}", names.missed);
    assert_eq!(
        State::listings_examined(),
        0,
        "the names read builds no listing"
    );

    stack
        .writes
        .update_entity(
            &loops(),
            EntityPatch {
                name: Some("The operator's board".into()),
                ..Default::default()
            },
        )
        .await
        .expect("the operator names the record")
        .written()
        .expect("not blocked");
    State::reset_listings_examined();
    let names = stack
        .reads
        .names(&wanted)
        .await
        .expect("names")
        .expect("the stack answers a names read");
    assert_eq!(named(&names.known, &loops()), ["The operator's board"]);
    assert_eq!(
        State::listings_examined(),
        0,
        "the names read builds no listing"
    );

    // A row the store holds at the handle is the answer, and the shipped record is not.
    let historical = LogHarness::boot(&Provisions::default(), &[]).await;
    historical
        .writes
        .add_entity(NewEntity::new(loops(), "My rounds", "user-named"))
        .await
        .expect("the row is stored before the build supplies the handle")
        .written()
        .expect("not blocked");
    let supplied = LogHarness::boot_over(historical.log().clone(), &shipped(), &[]).await;
    let stack = Store::of(&supplied);
    State::reset_listings_examined();
    let names = stack
        .reads
        .names(&wanted)
        .await
        .expect("names")
        .expect("the stack answers a names read");
    assert_eq!(named(&names.known, &loops()), ["My rounds"]);
    assert_eq!(
        State::listings_examined(),
        0,
        "the names read builds no listing"
    );

    // **A row renamed away leaves the handle to the build.** The handle is a retired
    // address of the renamed row, so the fold answers it with that row and reports no
    // miss; the record the build supplies there is still what the listing serves.
    let renamed = EntityId("view:alpha".into());
    stack
        .writes
        .rename_entity(
            &loops(),
            &renamed,
            None,
            jiff::civil::date(2026, 9, 3),
            jojobot_domain::memory::Override::none(),
            None,
        )
        .await
        .expect("renamed");
    State::reset_listings_examined();
    let names = stack
        .reads
        .names(&wanted)
        .await
        .expect("names")
        .expect("the stack answers a names read");
    assert_eq!(named(&names.known, &renamed), ["My rounds"]);
    assert_eq!(named(&names.known, &loops()), ["The shipped board"]);
    assert_eq!(
        State::listings_examined(),
        0,
        "the names read builds no listing"
    );
}

#[tokio::test]
async fn a_handle_outside_code_only_when_content_and_details_are_read_together_is_named() {
    use jojobot_domain::memory::FactPatch;
    use jojobot_domain::memory::text_edit::{TextEdit, TextField};

    let world = World::new().await;
    let fence = "`".repeat(3);
    let opening = format!("{fence}text");
    // The details that close the fence the content opened, then hold the handle.
    let closing = |handle: &str| format!("{fence}\n@{handle}\n{fence}\n{fence}\n{fence}");
    let named = world.named.0.clone();

    let written = world
        .capture(&opening, Some(closing(&named)), "a capture of the pair")
        .await;
    let served = world
        .layer
        .reads
        .recall(&world.about)
        .await
        .expect("recalled");
    assert_eq!(served.len(), 1);
    assert_eq!(served[0].content, opening);
    assert_eq!(
        served[0].details, written.details,
        "a recall serves the write"
    );
    assert!(
        served[0]
            .details
            .as_deref()
            .is_some_and(|details| details.contains(&format!("@{named}"))),
        "{:?}",
        served[0].details
    );

    let plain = world
        .capture(&opening, Some("nothing here".into()), "a plain capture")
        .await;
    let patch = FactPatch {
        details: Some(closing(&named)),
        ..Default::default()
    };
    world
        .edit(&plain, patch, "an edit of the details alone")
        .await;

    let plain = world
        .capture(&opening, Some("nothing here".into()), "a plain capture")
        .await;
    let patch = FactPatch {
        text_edit: Some(TextEdit {
            field: TextField::Details,
            find: "nothing here".into(),
            replace: closing(&named),
        }),
        ..Default::default()
    };
    world.edit(&plain, patch, "a find and replace").await;

    // The pair exposes `/2` outside code and the details alone expose a `/01`, which names
    // nothing and sends the write to the whole roster.
    let c = &world.collection.0;
    let numbered = format!("{fence}\n@{c}/2\n{fence}\n@{c}/01\n{fence}\n{fence}");
    world
        .capture(
            &opening,
            Some(numbered),
            "the held member, through the fallback",
        )
        .await;
}

#[tokio::test]
async fn a_scan_of_an_edited_supplied_record_carries_the_shipped_fields_once() {
    let harness = LogHarness::boot(&shipped(), &[]).await;
    let stack = Store::of(&harness);
    use jojobot_domain::memory::NewFact;
    stack
        .writes
        .capture(NewFact::about(
            loops(),
            "is pinned",
            jiff::civil::date(2026, 9, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    let one = stack
        .reads
        .scan_entity(&loops())
        .await
        .expect("scan_entity")
        .expect("the record has a document");
    assert_eq!(
        one.fields.get("selects").map(String::as_str),
        Some("work"),
        "{one:?}"
    );
    assert!(one.facts.iter().any(|fact| fact.content == "is pinned"));
    let all = stack.reads.scan().await.expect("scan");
    let ours: Vec<_> = all
        .iter()
        .filter(|doc| doc.entity.as_ref().is_some_and(|e| e.id == loops()))
        .collect();
    assert_eq!(ours.len(), 1, "one document for the record: {ours:?}");
    assert_eq!(
        ours[0].fields.get("selects").map(String::as_str),
        Some("work")
    );
}

#[tokio::test]
async fn a_claim_a_write_returns_renders_the_marks_it_was_stored_with() {
    use jojobot_domain::memory::FactPatch;

    let world = World::new().await;
    let expected = format!("saw @{}", world.named.0);
    let caller = EntityId("bot:sigma".into());
    let day = jiff::civil::date(2026, 9, 3);
    let stored = world.capture(&expected, None, "captured").await;
    assert_eq!(stored.content, expected);

    let mut patch = FactPatch::default();
    patch.fields.insert("note".into(), "kept".into());
    let edited = world.edit(&stored, patch, "not blocked").await;
    assert_eq!(edited.content, expected, "a fields-only edit");

    let retraction = world
        .layer
        .writes
        .retract(&stored.address(), None, day, &caller, None)
        .await
        .expect("retracted");
    assert_eq!(retraction.retracted.content, expected, "a retraction");

    let second = world.capture(&expected, None, "captured").await;
    let mut claim = jojobot_domain::memory::NewFact::about(
        world.about.clone(),
        "a note that names nothing",
        day,
    );
    claim.session = Some("fold-image".into());
    let (retraction, _) = world
        .layer
        .writes
        .retract_with_claim(&second.address(), None, day, &caller, None, claim)
        .await
        .expect("retracted")
        .written()
        .expect("not blocked");
    assert_eq!(
        retraction.retracted.content, expected,
        "a retraction with a claim"
    );
}

#[tokio::test]
async fn a_search_by_the_operators_alias_finds_a_supplied_record_through_the_stack() {
    use crate::search::Retrieval;
    use jojobot_domain::memory::search::{Hit, Search, SearchQuery};
    let harness = LogHarness::boot(&shipped(), &[]).await;
    let indexed = Arc::new(harness.indexed().await);
    let stack = Store::of(&harness);
    let retrieval = Retrieval::new(indexed.index(), vec![indexed.clone()]);
    stack
        .writes
        .update_entity(
            &loops(),
            EntityPatch {
                name: Some("Weekly rounds".into()),
                aliases: Some(vec!["rounds".into()]),
                ..Default::default()
            },
        )
        .await
        .expect("the operator names the record")
        .written()
        .expect("not blocked");
    for word in ["Weekly", "rounds"] {
        let hits = retrieval
            .search(&SearchQuery::text(word))
            .await
            .expect("search ok");
        assert!(
            hits.iter()
                .any(|hit| matches!(hit, Hit::Entity { entity, .. } if entity.id == loops())),
            "a search for {word} finds the record: {hits:?}"
        );
    }
}

#[tokio::test]
async fn who_holds_a_key_through_the_supply_layer_is_who_the_full_read_finds() {
    use jojobot_domain::memory::filter::Test;
    use jojobot_domain::memory::holders::holding_by_reading;
    use jojobot_domain::memory::{NewEntity, NewFact};

    let (without_default, with_own, with_default, bare) = (
        spelled_thing(1),
        spelled_thing(2),
        spelled_thing(3),
        spelled_thing(4),
    );
    let mut supplied = shipped();
    supplied.extend(vec![
        Provision::field(with_default.clone(), "rank", "5"),
        Provision::field(with_own.clone(), "rank", "5"),
    ]);
    let harness = LogHarness::boot(&supplied, &[]).await;
    let stack = Store::of(&harness);
    // A role and a pair a merge joins: things the fold declines and reads from the store.
    let role = EntityId("role:kappa".into());
    let (survivor, folded_away) = (spelled_thing(5), spelled_thing(6));
    for id in [
        &without_default,
        &with_own,
        &with_default,
        &bare,
        &role,
        &survivor,
        &folded_away,
    ] {
        stack
            .writes
            .add_entity(NewEntity::new(id.clone(), &id.0, "fold-image"))
            .await
            .expect("add")
            .written()
            .expect("not blocked");
    }
    stack
        .writes
        .merge(
            &folded_away,
            &survivor,
            Some("filed twice"),
            jiff::civil::date(2026, 9, 3),
            &EntityId("bot:sigma".into()),
            None,
        )
        .await
        .expect("merged");
    for (id, value) in [
        (&without_default, "5"),
        (&with_own, "9"),
        (&role, "5"),
        (&survivor, "9"),
    ] {
        let mut fact = NewFact::about(id.clone(), "holds a rank", jiff::civil::date(2026, 9, 2));
        fact.session = Some("fold-image".into());
        fact.fields.insert("rank".into(), value.into());
        fact.sets.insert("rank".into());
        stack
            .writes
            .capture(fact)
            .await
            .expect("captured")
            .written()
            .expect("not blocked");
    }
    for (key, test) in [
        ("rank", Test::NotEquals(String::new())),
        ("rank", Test::Equals("5".into())),
        ("rank", Test::Equals("9".into())),
        ("rank", Test::Exists),
        ("selects", Test::NotEquals(String::new())),
        ("selects", Test::Equals("work".into())),
        ("name", Test::Exists),
    ] {
        for kind in [None, Some(EntityKind::ROLE)] {
            let forwarded = stack
                .reads
                .keys_holding(key, &test, kind)
                .await
                .expect("who holds");
            let read = holding_by_reading(&stack.memory, key, &test, kind)
                .await
                .expect("the full read");
            assert_eq!(forwarded, read, "{key} {test:?} {kind:?}");
        }
    }
    let rank = stack
        .reads
        .keys_holding("rank", &Test::Exists, None)
        .await
        .expect("who holds");
    assert!(rank.contains(&with_default), "the default holds: {rank:?}");
    assert!(rank.contains(&with_own), "its own value holds: {rank:?}");
    assert!(
        !rank.contains(&bare),
        "nothing holds for a bare thing: {rank:?}"
    );
}

#[tokio::test]
async fn a_supplied_record_the_operator_named_lists_and_scans_by_that_name_with_no_store_read() {
    let (stack, counted, _store) = observed_stack().await;
    stack
        .writes
        .update_entity(
            &loops(),
            EntityPatch {
                name: Some("Weekly rounds".into()),
                ..Default::default()
            },
        )
        .await
        .expect("the operator names the record")
        .written()
        .expect("not blocked");
    // **A write about another thing lists everything again**, and the listing the
    // fold reads from the State holds the record as the build ships it.
    stack
        .writes
        .add_entity(NewEntity::new(
            EntityId::person("person:alpha"),
            "Alpha",
            "user-named",
        ))
        .await
        .expect("add ok")
        .written()
        .expect("not blocked");
    counted.reset();
    let listed = stack.reads.list_entities(None).await.expect("lists");
    assert_eq!(named(&listed, &loops()), vec!["Weekly rounds".to_string()]);
    let scanned = stack.reads.scan().await.expect("scans");
    let scanned_names: Vec<String> = scanned
        .iter()
        .filter_map(|doc| doc.entity.as_ref())
        .filter(|entity| entity.id == loops())
        .map(|entity| entity.name.clone())
        .collect();
    assert_eq!(scanned_names, vec!["Weekly rounds".to_string()]);
    assert_eq!(
        counted.calls(),
        0,
        "the store was read: {:?}",
        counted.seen()
    );
}

#[tokio::test]
async fn a_per_thing_read_of_a_supplied_record_reads_no_store() {
    use jojobot_domain::memory::NewFact;
    let (stack, counted, _store) = observed_stack().await;
    stack
        .writes
        .capture(NewFact::about(
            loops(),
            "is pinned",
            jiff::civil::date(2026, 9, 1),
        ))
        .await
        .expect("capture ok")
        .written()
        .expect("not blocked");
    counted.reset();
    let fields = stack.reads.fields(&loops()).await.expect("fields");
    assert_eq!(fields.get("selects").map(String::as_str), Some("work"));
    assert!(
        fields.keys().all(|key| !key.starts_with("overlay")),
        "{fields:?}"
    );
    let claims = stack.reads.recall(&loops()).await.expect("recall");
    let direct = _store.reads.recall(&loops()).await.expect("direct recall");
    assert!(
        claims.iter().any(|fact| fact.content == "is pinned"),
        "fold {claims:?} direct {direct:?}"
    );
    assert_eq!(
        counted.calls(),
        0,
        "the store was read: {:?}",
        counted.seen()
    );
}

#[tokio::test]
async fn a_sets_only_edit_of_a_supplied_record_lands_through_the_fold_and_reads_back() {
    use jojobot_domain::actor::Actor;
    use jojobot_domain::log::claims::job;
    use jojobot_domain::memory::NewFact;
    let (stack, counted, _store) = observed_stack().await;
    let claim = NewFact {
        sets: ["note_9".to_string()].into(),
        fields: [("note_9".to_string(), "kept on top".to_string())].into(),
        ..NewFact::about(
            loops(),
            "Set note_9 on the shipped view.",
            jiff::civil::date(2026, 11, 9),
        )
    };
    job::within(
        job::test_job(&Actor::Operator),
        stack
            .writes
            .update_entity_with_claim(&loops(), EntityPatch::default(), claim),
    )
    .await
    .expect("the edit is a write the gate allows")
    .written()
    .expect("nothing blocks it");
    counted.reset();
    let fields = stack.reads.fields(&loops()).await.expect("fields");
    assert_eq!(
        fields.get("note_9").map(String::as_str),
        Some("kept on top")
    );
    assert_eq!(
        fields.get("selects").map(String::as_str),
        Some("work"),
        "what the build ships is still there under the edit: {fields:?}"
    );
    assert_eq!(
        counted.calls(),
        0,
        "the store was read: {:?}",
        counted.seen()
    );
}

struct ObservedLog {
    inner: jojobot_domain::log::testing::InMemoryLog,
    reads: std::sync::atomic::AtomicUsize,
}
impl ObservedLog {
    fn calls(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn reset(&self) {
        self.reads.store(0, std::sync::atomic::Ordering::SeqCst);
    }
    fn seen(&self) -> usize {
        self.calls()
    }
}
#[async_trait::async_trait]
impl jojobot_domain::log::LogStore for ObservedLog {
    async fn validity(
        &self,
    ) -> Result<jojobot_domain::log::Validity, jojobot_domain::log::LogError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.validity().await
    }
    async fn append(
        &self,
        head: jojobot_domain::log::Position,
        batch: &jojobot_domain::log::SealedBatch,
    ) -> Result<jojobot_domain::log::Append, jojobot_domain::log::LogError> {
        self.inner.append(head, batch).await
    }
    async fn read_from(
        &self,
        position: jojobot_domain::log::Position,
        bound: usize,
    ) -> Result<Vec<jojobot_domain::log::SealedBatch>, jojobot_domain::log::LogError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.read_from(position, bound).await
    }
    async fn load_snapshot(
        &self,
    ) -> Result<Option<jojobot_domain::log::ValidatedSnapshot>, jojobot_domain::log::LogError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.load_snapshot().await
    }
    async fn store_snapshot(
        &self,
        snapshot: &jojobot_domain::log::ValidatedSnapshot,
    ) -> Result<(), jojobot_domain::log::LogError> {
        self.inner.store_snapshot(snapshot).await
    }
}
async fn observed_stack() -> (Store, Arc<ObservedLog>, Store) {
    use jojobot_domain::log::LogStore;
    let observed = Arc::new(ObservedLog {
        inner: Default::default(),
        reads: Default::default(),
    });
    let harness = LogHarness::boot_over_store_at(
        jojobot_domain::clock::Clock::Real,
        observed.clone(),
        &shipped(),
        &[],
    )
    .await;
    observed.reset();
    observed
        .validity()
        .await
        .expect("the positive control reads the actual log");
    assert!(observed.calls() > 0, "the counter sees the log boundary");
    observed.reset();
    (Store::of(&harness), observed, Store::of(&harness))
}

struct World {
    layer: Store,
    about: EntityId,
    named: EntityId,
    collection: EntityId,
}

impl World {
    async fn new() -> World {
        let (layer, _, _) = the_mention_stack().await;
        let (about, named, collection, member) = (
            spelled_thing(1),
            spelled_thing(2),
            spelled_thing(3),
            spelled_thing(4),
        );
        add_things(&layer, &[&about, &named]).await;
        numbered_collection(&layer, &collection, &[(&member, "2")]).await;
        World {
            layer,
            about,
            named,
            collection,
        }
    }

    /// A claim about the thing; `what` names the write when it is refused.
    async fn capture(
        &self,
        content: &str,
        details: Option<String>,
        what: &str,
    ) -> jojobot_domain::memory::Fact {
        let mut fact = jojobot_domain::memory::NewFact::about(
            self.about.clone(),
            content,
            jiff::civil::date(2026, 9, 2),
        );
        fact.session = Some("fold-image".into());
        fact.details = details;
        let captured = self.layer.writes.capture(fact).await.expect("captured");
        captured.written().unwrap_or_else(|| panic!("{what}"))
    }

    async fn edit(
        &self,
        fact: &jojobot_domain::memory::Fact,
        patch: jojobot_domain::memory::FactPatch,
        what: &str,
    ) -> jojobot_domain::memory::Fact {
        let edited = self
            .layer
            .writes
            .update_fact(&fact.address(), patch, &EntityId("bot:sigma".into()))
            .await
            .expect("edited");
        edited.written().unwrap_or_else(|| panic!("{what}"))
    }
}
