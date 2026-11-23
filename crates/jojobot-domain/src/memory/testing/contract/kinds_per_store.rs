use super::*;

/// **Admission asks the store that holds the call.** Two stores in one process
/// declare different kinds: the first holds `sloth` and the second `walrus`.
/// A store that answered from a set shared by the process would accept both,
/// or neither. A claim, an entity write and a read each
/// name a kind: the store that declares it gets past the kind check to the
/// next refusal, and the other store refuses the kind itself.
pub async fn two_stores_admit_only_the_kinds_they_declare<A: Memory, B: Memory>(
    first: &A,
    second: &B,
) {
    first
        .declare_kind("sloth", Origin::Declared, Vec::new())
        .await
        .expect("the first store declares its kind");
    second
        .declare_kind("walrus", Origin::Declared, Vec::new())
        .await
        .expect("the second store declares its kind");
    admits_only_its_own(first, "first", "sloth", "walrus").await;
    admits_only_its_own(second, "second", "walrus", "sloth").await;
}

async fn admits_only_its_own<M: Memory>(store: &M, name: &str, own: &str, other: &str) {
    use crate::memory::{FactAddress, FactId, MemoryError, NewFact};

    fn not_declared<T: std::fmt::Debug>(answer: Result<T, MemoryError>) -> bool {
        matches!(answer, Err(MemoryError::InvalidSubject(why)) if why.contains("no kind is named"))
    }
    let id = |kind: &str| EntityId(format!("{kind}:slow"));
    let claim = |kind: &str| NewFact::about(id(kind), "a claim", jiff::civil::date(2026, 8, 1));
    let address = |kind: &str| FactAddress::new(id(kind), FactId("f1".into()));

    assert!(
        !not_declared(store.capture(claim(own)).await),
        "{name} admits {own} in a claim"
    );
    assert!(
        not_declared(store.capture(claim(other)).await),
        "{name} refuses {other} in a claim"
    );
    assert!(
        !not_declared(store.archive_entity(&id(own), "done", None).await),
        "{name} admits {own} in an entity write"
    );
    assert!(
        not_declared(store.archive_entity(&id(other), "done", None).await),
        "{name} refuses {other} in an entity write"
    );
    assert!(
        !not_declared(store.built_on(&address(own)).await),
        "{name} admits {own} in a read"
    );
    assert!(
        not_declared(store.built_on(&address(other)).await),
        "{name} refuses {other} in a read"
    );
}

/// **A kind is declared under a name that could be a handle's kind**, the same
/// shape parsing accepts and spelled as a handle spells it, with no padding, so a
/// store never holds a kind no handle can wear.
pub async fn a_kind_declaration_is_checked_for_shape<M: Memory>(store: &M) {
    for token in [
        "",
        "two words",
        "person:homer",
        "a/b",
        " otter",
        "otter ",
        " otter ",
    ] {
        let refused = store
            .declare_kind(token, Origin::Declared, Vec::new())
            .await;
        assert!(
            matches!(refused, Err(MemoryError::InvalidType(_))),
            "{token:?} is not a kind's name: {refused:?}"
        );
    }
    let held = store.declared_kinds().await.expect("the store reads");
    assert!(
        held.iter()
            .all(|(held, _)| held != "two words" && held.trim() == held),
        "a refused declaration leaves no kind behind, padded or not"
    );
    store
        .declare_kind("otter", Origin::Declared, Vec::new())
        .await
        .expect("a well formed name is declared");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::testing::InMemoryMemory;

    #[tokio::test]
    async fn a_fake_checks_a_kind_declaration_for_shape() {
        a_kind_declaration_is_checked_for_shape(&InMemoryMemory::new()).await;
    }

    #[tokio::test]
    async fn two_fakes_admit_only_the_kinds_they_declare() {
        let (first, second) = (InMemoryMemory::new(), InMemoryMemory::new());
        two_stores_admit_only_the_kinds_they_declare(&first, &second).await;
    }
}
