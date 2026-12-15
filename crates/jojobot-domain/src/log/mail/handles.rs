//! **Handles at read.** A mail event names a jojobot object by its permanent id, never
//! by its `kind:slug` handle, because a handle changes when the object is renamed. A read
//! that answers in handles asks the caller for them: the claims State owns the names.

use crate::log::ObjectId;
use crate::memory::EntityId;

/// The names of the objects mail points at, as of the moment of the read.
pub trait Handles {
    /// The handle an object answers to now, when it has one.
    fn handle_of(&self, id: &ObjectId) -> Option<EntityId>;
    /// The object's own handle, without following a merge to another owner.
    fn own_handle_of(&self, id: &ObjectId) -> Option<EntityId>;
    /// The object a handle names now, when it names one.
    fn id_of(&self, handle: &str) -> Option<ObjectId>;
}

impl<T: Handles> Handles for std::sync::Arc<T> {
    fn handle_of(&self, id: &ObjectId) -> Option<EntityId> {
        (**self).handle_of(id)
    }
    fn own_handle_of(&self, id: &ObjectId) -> Option<EntityId> {
        (**self).own_handle_of(id)
    }
    fn id_of(&self, handle: &str) -> Option<ObjectId> {
        (**self).id_of(handle)
    }
}

/// An object as a command needs it: the id the event keeps and the handle its guards judge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Party {
    pub id: ObjectId,
    pub handle: EntityId,
}

/// The text a read shows for an object: its handle, or its id when it has none.
pub(super) fn label(handles: &dyn Handles, id: &ObjectId) -> String {
    handles
        .handle_of(id)
        .map_or_else(|| id.0.clone(), |handle| handle.to_string())
}
