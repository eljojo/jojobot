use super::*;

pub(crate) fn takes_a_check_in(subject: &EntityId) -> bool {
    subject.kind() == Some(EntityKind::RHYTHM)
}

#[cfg(test)]
mod tests;
