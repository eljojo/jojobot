use super::*;

pub(crate) const TYPE_UNLOCKS_DOMAIN: &str = "type-unlocks:";

pub(crate) fn takes_a_check_in(subject: &EntityId) -> bool {
    subject.kind() == Some(EntityKind::RHYTHM)
}

pub(crate) struct OwedUnlock {
    pub(crate) key: String,
    pub(crate) sentence: String,
}

#[cfg(test)]
mod tests;
