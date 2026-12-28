//! **The kinds one store declares**, held by that store and asked of it.

use super::{NotAKind, standing_in};
use crate::memory::types::Origin;

/// What a store declares, as the store reports it. Two stores in one process
/// hold two of these, and each answers for itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KindSet(std::sync::Arc<Vec<(String, Origin)>>);

impl KindSet {
    /// **A store's declared kinds.** Each token is interned: a kind a store declares
    /// parses for the rest of the process, and a token nobody declared never does.
    pub fn new(held: Vec<(String, Origin)>) -> Self {
        super::intern_declared(held.iter().map(|(token, _)| token));
        KindSet(std::sync::Arc::new(held))
    }

    /// **The kinds this build ships and nothing else**, for a case that judges a
    /// handle against a store that was seeded and declared no kind of its own.
    pub fn shipped() -> Self {
        KindSet(std::sync::Arc::new(
            super::SHIPPED
                .iter()
                .map(|token| (token.to_string(), Origin::Shipped))
                .collect(),
        ))
    }

    /// **The declarations this set holds**, each kind with its origin.
    pub fn declared(&self) -> Vec<(String, Origin)> {
        self.0.as_ref().clone()
    }

    /// **The kind a declared token names**, or which kind of nothing it found: the
    /// answer [`resolve`](super::resolve) gives from the process set, asked of this
    /// store's own declarations. A token the store declares is interned for its life,
    /// as the process set interns one; a token nobody declared never is.
    pub fn resolve(&self, token: &str) -> Result<crate::memory::EntityKind, NotAKind> {
        self.standing(token)?;
        Ok(crate::memory::EntityKind::of(super::intern(token)))
    }

    /// **The kind a word of a call names.** The refusal carries the store's own answer, because
    /// the kinds are data and no list of them holds everywhere (rule 68).
    pub fn named(&self, word: &str) -> Result<crate::memory::EntityKind, String> {
        let refused = |why: &dyn std::fmt::Display| format!("kind '{word}': {why}");
        let token = super::KindToken::parse(word).map_err(|why| refused(&why))?;
        self.resolve(token.as_str()).map_err(|why| refused(&why))
    }

    /// Accepts a declared token; an empty set is a store that was never
    /// seeded, which is not the refusal a typo gets.
    pub fn standing(&self, token: &str) -> Result<(), NotAKind> {
        standing_in(&self.0, token)
    }
}
