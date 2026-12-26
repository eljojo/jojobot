//! What search finds after an edit: the current words and no old ones, and with
//! history asked for, a query may take one word from each wording.

use jojobot_domain::testing::*;

use super::*;

async fn facts_found(retrieval: &Retrieval, query: SearchQuery) -> usize {
    retrieval
        .search(&query)
        .await
        .expect("search answers")
        .iter()
        .filter(|hit| matches!(hit, Hit::Fact { .. }))
        .count()
}

async fn any_hit(retrieval: &Retrieval, word: &str) -> bool {
    !retrieval
        .search(&SearchQuery::text(word))
        .await
        .expect("search answers")
        .is_empty()
}

/// **A query with history asked for counts a word of the current wording and a
/// word of an earlier one together.** Two words of three are needed, one is
/// held by each wording, and without history the claim has only one of them.
#[tokio::test]
async fn one_query_takes_a_word_from_the_current_wording_and_one_from_history() {
    let (_world, store, retrieval) = an_index_over_the_log().await;
    let subject = EntityId::person("person:contract-bellringer");
    store
        .add_entity(NewEntity::new(subject.clone(), "Bell Ringer", "user-named"))
        .await
        .expect("adds")
        .written()
        .expect("lands");
    let claim = store
        .capture(build_new_fact(
            subject,
            "borrowed the drill on tuesday",
            date(2026, 7, 1),
        ))
        .await
        .expect("captures")
        .written()
        .expect("lands");
    store
        .update_fact(
            &claim.address(),
            build_fact_patch()
                .with_content(Some("returned the drill".into()))
                .with_provenance(Some(Provenance::Inference)),
            &EntityId("bot:sigma".into()),
        )
        .await
        .expect("edits")
        .written()
        .expect("lands");
    let asked = |include_history| SearchQuery {
        include_history,
        ..SearchQuery::text("returned tuesday saxophone")
    };

    assert_eq!(facts_found(&retrieval, asked(true)).await, 1);
    assert_eq!(facts_found(&retrieval, asked(false)).await, 0);
}

/// **A name and a page that were replaced are not found by their old words.**
#[tokio::test]
async fn an_old_name_and_old_prose_are_not_found() {
    let (_world, store, retrieval) = an_index_over_the_log().await;
    let pet = EntityId("pet:contract-quokka-kept".into());
    store
        .add_entity(NewEntity::new(pet.clone(), "Marmalade", "user-named"))
        .await
        .expect("adds")
        .written()
        .expect("lands");
    store
        .set_prose(&pet, "sleeps in the haystack", None)
        .await
        .expect("prose lands");
    for word in ["marmalade", "haystack"] {
        assert!(any_hit(&retrieval, word).await, "{word} before the edits");
    }

    store
        .update_entity(&pet, build_entity_patch().with_name(Some("Chutney".into())))
        .await
        .expect("edits")
        .written()
        .expect("lands");
    store
        .set_prose(&pet, "sleeps in the greenhouse", None)
        .await
        .expect("prose lands");

    for (word, held) in [
        ("marmalade", false),
        ("haystack", false),
        ("chutney", true),
        ("greenhouse", true),
    ] {
        assert_eq!(any_hit(&retrieval, word).await, held, "{word}");
    }
}

/// **A run is found by what it is working on now**, not by the focus it moved
/// off.
#[tokio::test]
async fn an_old_focus_is_not_found() {
    let _booted = crate::testing::log_harness::LogHarness::boot(
        &jojobot_domain::memory::owned::Provisions::default(),
        &jojobot_domain::memory::kinds::shipped_declarations(),
    )
    .await;
    let index = index_of(Vec::new());
    let working = |focus: &str| run("s-gamma", "bot:gamma", focus, "lit the burner");
    let before = working("relining the kiln");
    index
        .runs(std::slice::from_ref(&before))
        .expect("the run is taken in");
    assert!(finds(&index, "bot:gamma", "relining"));

    let after = working("glazing the pots");
    index
        .beat(std::slice::from_ref(&after), &after)
        .expect("the write is taken in");

    assert!(!finds(&index, "bot:gamma", "relining"));
    assert!(finds(&index, "bot:gamma", "glazing"));
}
