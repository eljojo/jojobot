//! The existence gate that sits on [`decide_existing`]: the parent a write sits under.

use super::*;

/// The guard's decision on the entity a write wants to sit **under**.
///
/// Two refusals, in the order they can be answered.
///
/// **Nothing is its own parent.** A block naming the offender itself, with
/// [`MatchReason::SelfParent`] — see that variant for why the candidate is the
/// write rather than something it might have meant. Checked first because the
/// existence gate would otherwise answer it wrongly-but-plausibly: a fresh
/// entity naming itself has indeed not been created yet, so "no such entity"
/// is technically true and completely unhelpful.
///
/// **A parent must already exist.** Beyond that this is [`decide_existing`] and
/// nothing more: naming a parent is naming an entity, so it gets the same gate
/// as a capture's subject or an edge's object, with the same absence of a
/// override. Creation is an intentional act; a tree that grew its own
/// branches on the way past would be exactly the auto-provisioning that rule
/// exists to forbid.
///
/// **A deeper circle is not looked for here.** A new entity has no children yet, and a
/// move under a thing's own descendant is refused where the rename is decided. A log can
/// hold a circle made before that refusal, so every walk over parents stops at a thing it
/// has met.
///
/// Kinds are not consulted. The tree sorts by specificity, not taxonomy: a
/// detail under a project is the whole point of it.
pub fn decide_parent(child: &Entity, parent: &EntityId, index: &[Entity]) -> Decision {
    if parent == &child.id {
        return Decision::Block(vec![EntityMatch {
            handle: child.id.clone(),
            kind: child.kind,
            name: child.name.clone(),
            source: child.source.clone(),
            reason: MatchReason::SelfParent,
            told_apart_by: None,
        }]);
    }
    decide_existing(parent, index)
}
