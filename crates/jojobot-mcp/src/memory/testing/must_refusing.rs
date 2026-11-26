//! **A world whose log turns away a claim that breaks a type's `must` unless the call carries
//! an override that lifts it**, whatever the release's switch says. The rules are types the
//! world declares for the thing the claims are about, judged on each claim's own fields, with
//! the override the claim carries, by the domain's own judge, so an entry that meets its rules
//! is let through, a token lifts only the rules it answers for, and a verb's way of lifting a
//! rule is tested through the door and not through a log that has the rule switched off.
//!
//! The judge is handed to the handle over the world's log
//! ([`jojobot_domain::log::claims::Writes::with_must_decision`]), so the refusal is the
//! capture's own, at the one place the log asks it, and the same one a rule gives.

use super::*;

use crate::harness::Served;

/// The first type whose rule the fixture enforces, and the rule as written.
pub(crate) const TYPE: &str = "tally";
pub(crate) const RULE: &str = "a";
/// The second type, declared after the first when the fixture holds two rules.
/// It sorts after the first: the State lists declared types by name, and a token for the
/// second rule lifts the first only when the State lists the first first.
pub(crate) const SECOND_TYPE: &str = "vault";
pub(crate) const SECOND_RULE: &str = "b";

fn types(two_rules: bool) -> Vec<jojobot_domain::memory::types::DeclaredType> {
    let carrying = |name: &str, key: &str, rule: &str| {
        jojobot_domain::memory::types::DeclaredType::new(
            name,
            vec![jojobot_domain::memory::types::Field::new(
                key,
                jojobot_domain::memory::types::ValueType::Text,
            )],
        )
        .with_must(rule)
    };
    let mut types = vec![carrying(TYPE, "a", RULE)];
    if two_rules {
        types.push(carrying(SECOND_TYPE, "b", SECOND_RULE));
    }
    types
}

/// **The world, with the rules declared in its State and its writes refusing a claim that
/// breaks one**, where the Reads handle that a verb lifts a refusal through reads them. The
/// judge is the domain's own, asked of every claim with the override it carries; the
/// release's switch for a type's rule stays off.
pub(crate) async fn refusing(world: &Served, two_rules: bool) -> Served {
    let declared = types(two_rules);
    for each in &declared {
        world
            .writes
            .declare_type(each.clone(), None)
            .await
            .expect("the type is declared");
    }
    let judged = declared;
    world.deciding(Arc::new(move |fact: &NewFact| {
        let named: Vec<String> = fact.fields.keys().cloned().collect();
        jojobot_domain::memory::must::guard_must(
            &judged,
            fact.subject.as_str(),
            None,
            &fact.fields,
            &named,
            fact.must_override.as_ref(),
            fact.must_day.unwrap_or(fact.recorded_at),
        )
        .map(|_| ())
    }))
}
