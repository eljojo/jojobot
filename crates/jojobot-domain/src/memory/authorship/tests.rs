use super::*;
use crate::memory::{Fact, FactId, Provenance, Standing};
use crate::testing::*;

fn claim(edge: Option<Edge>, written_by_another: bool) -> Fact {
    let milhouse = EntityId("bot:milhouse".into());
    build_fact(
        FactId("f1".into()),
        milhouse,
        "keeps the ledger",
        jiff::civil::date(2026, 10, 16),
    )
    .with_written_by_another(written_by_another)
    .with_provenance(Provenance::Testimony)
    .with_standing(Standing::Settled)
    .with_edge(edge)
}

/// **What a claim on a bot is, by the edge it draws and who wrote it.** Every
/// row is asked of the one test and of the two partitions built on it.
#[test]
fn a_claim_on_a_bot_is_its_thought_or_its_rule_or_neither() {
    let object = EntityId("thing:the-fern".into());
    let edge = |shape| Some(Edge::new(shape, object.clone()));
    //   (edge, written by another, thought, rule)
    let table = [
        (None, false, false, true),
        (None, true, false, true),
        (edge(EdgeShape::About), false, false, true),
        (edge(EdgeShape::About), true, false, true),
        (edge(EdgeShape::Connection), false, true, false),
        (edge(EdgeShape::Connection), true, false, false),
    ];
    for (edge, another, thought, rule) in table {
        let fact = claim(edge, another);
        assert_eq!(
            is_thought_of(fact.edge.as_ref(), another),
            thought,
            "{fact:?}"
        );
        assert_eq!(crate::memory::is_thought(&fact), thought, "{fact:?}");
        assert_eq!(crate::memory::review::is_rule(&fact), rule, "{fact:?}");
        assert_eq!(
            crate::memory::rules_in_force(std::slice::from_ref(&fact)).len(),
            usize::from(rule),
            "{fact:?}"
        );
        assert_eq!(
            crate::memory::thought_room(std::slice::from_ref(&fact)).len(),
            usize::from(thought),
            "{fact:?}"
        );
    }
}
