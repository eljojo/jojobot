//! **A Memory that turns away a claim that breaks a type's `must` unless the call carries an
//! override that lifts it**, whatever the release's switch says, forwarding every other port
//! method to a real in-memory store (`jojobot-forward`). The rules are types the store
//! declares for the thing the claims are about, judged on each claim's own fields, with the
//! override the claim carries, by the domain's own judge, so an entry that meets its rules is
//! let through, a token lifts only the rules it answers for, and a verb's way of lifting a
//! rule is tested through the door and not through a store that has the rule switched off.

use super::*;

/// The first type whose rule the double enforces, and the rule as written.
pub(crate) const TYPE: &str = "tally";
pub(crate) const RULE: &str = "a";
/// The second type, declared after the first when the double is built with two rules.
/// It sorts after the first: the State lists declared types by name, and a token for the
/// second rule lifts the first only when the State lists the first first.
pub(crate) const SECOND_TYPE: &str = "vault";
pub(crate) const SECOND_RULE: &str = "b";

pub(crate) struct MustRefusing {
    inner: Arc<InMemoryMemory>,
    two_rules: bool,
}

impl MustRefusing {
    /// A store that enforces the one rule.
    pub(crate) fn new(inner: Arc<InMemoryMemory>) -> Self {
        MustRefusing {
            inner,
            two_rules: false,
        }
    }

    /// A store that enforces two rules, the first and then the second, so a claim that
    /// fails both is refused for them one at a time.
    pub(crate) fn with_two_rules(inner: Arc<InMemoryMemory>) -> Self {
        MustRefusing {
            inner,
            two_rules: true,
        }
    }

    fn types(&self) -> Vec<jojobot_domain::memory::types::DeclaredType> {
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
        if self.two_rules {
            types.push(carrying(SECOND_TYPE, "b", SECOND_RULE));
        }
        types
    }

    /// **Declare the rules in the store's own State**, where the Reads handle that a verb
    /// lifts a refusal through reads them. The double still judges every claim itself:
    /// the store's switch for a type's rule stays off.
    pub(crate) async fn declare_in_state(&self) {
        for declared in self.types() {
            self.inner
                .declare_type(declared, None)
                .await
                .expect("the type is declared");
        }
    }

    /// **The refusal a claim meets**, by the judge the stores use, with the override it
    /// carries: a claim that meets every rule, or whose override lifts each one it
    /// fails, meets none.
    fn judged(&self, fact: &NewFact) -> Result<(), MemoryError> {
        let named: Vec<String> = fact.fields.keys().cloned().collect();
        jojobot_domain::memory::must::guard_must(
            &self.types(),
            fact.subject.as_str(),
            None,
            &fact.fields,
            &named,
            fact.must_override.as_ref(),
            fact.must_day.unwrap_or(fact.recorded_at),
        )
        .map(|_| ())
    }
}

#[jojobot_domain::forward(jojobot_domain::forward_memory, via = inner)]
impl Memory for MustRefusing {
    async fn declared_types(
        &self,
    ) -> Result<Vec<jojobot_domain::memory::types::DeclaredType>, MemoryError> {
        let mut declared = self.inner.declared_types().await?;
        declared.extend(self.types());
        Ok(declared)
    }

    async fn capture(&self, fact: NewFact) -> Result<Guarded<Fact>, MemoryError> {
        self.judged(&fact)?;
        self.inner.capture(fact).await
    }

    async fn capture_many(
        &self,
        facts: Vec<NewFact>,
        continuation_of: std::collections::BTreeMap<usize, usize>,
    ) -> Result<Guarded<Vec<Fact>>, MemoryError> {
        for fact in &facts {
            self.judged(fact)?;
        }
        self.inner.capture_many(facts, continuation_of).await
    }
}
