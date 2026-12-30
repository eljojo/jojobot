//! Test support for the whole domain. **Never shipped.**

mod build;
pub use build::*;
mod short;
pub use short::guard_fit;

/// **Whether an answer refuses under the word `code`** and says each of `words`.
pub trait SaysNo {
    fn refusal(&self) -> Option<&crate::memory::MemoryError>;

    fn says_no(&self, code: &str, words: &[&str]) -> bool {
        self.refusal().is_some_and(|refused| {
            let said = refused.to_string();
            refused.is(code) && words.iter().all(|word| said.contains(word))
        })
    }
}

impl SaysNo for crate::memory::MemoryError {
    fn refusal(&self) -> Option<&crate::memory::MemoryError> {
        Some(self)
    }
}

impl<T> SaysNo for Result<T, crate::memory::MemoryError> {
    fn refusal(&self) -> Option<&crate::memory::MemoryError> {
        self.as_ref().err()
    }
}

impl SaysNo for Option<crate::memory::MemoryError> {
    fn refusal(&self) -> Option<&crate::memory::MemoryError> {
        self.as_ref()
    }
}

/// **The bot that a case merges bots as**, when the case is not about who may merge. A merge of
/// two bots takes a right, and a case that names its own caller has to change each time that
/// right does.
pub fn bot_merger() -> crate::memory::EntityId {
    crate::memory::EntityId(crate::memory::ASSISTANT.into())
}

/// A numbering refusal in one line: which it is, the holder and the number.
pub fn numbering_said(refused: &crate::memory::MemoryError) -> String {
    let said = refused.to_string();
    let (word, before, between) = if refused.is("NumberTaken") {
        ("taken", "', and ", " already holds ")
    } else if refused.is("NumberFreed") {
        ("freed", "would leave ", " without ")
    } else {
        panic!("not a numbering refusal: {refused:?}")
    };
    let named = said
        .split_once(before)
        .and_then(|(_, rest)| rest.split_once(between));
    let (holder, rest) = named.expect(word);
    let (number, _) = rest.split_once(". ").expect(word);
    format!("{word} {holder} {number}")
}

/// The bots a refusal names as able to make the write.
pub fn who_may(refused: &crate::memory::MemoryError) -> Vec<String> {
    let crate::memory::MemoryError::Declined(declined) = refused else {
        return Vec::new();
    };
    match declined.shown.iter().find(|(shown, _)| *shown == "who_may") {
        Some((_, crate::memory::Shown::Words(bots))) => bots.clone(),
        _ => Vec::new(),
    }
}

/// The claims a refusal hands the caller under `key`.
pub fn claims_shown(refused: &crate::memory::MemoryError, key: &str) -> Vec<crate::memory::Fact> {
    let crate::memory::MemoryError::Declined(declined) = refused else {
        return Vec::new();
    };
    let shown = declined.shown.iter().find(|(shown, _)| *shown == key);
    match shown {
        Some((_, crate::memory::Shown::Claims(claims))) => claims.clone(),
        _ => Vec::new(),
    }
}
