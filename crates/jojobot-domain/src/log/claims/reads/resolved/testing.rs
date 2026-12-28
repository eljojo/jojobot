//! What only the cases call.

use super::*;

impl State {
    /// **The bots that wrote a thought into a thread**, each once, in the order
    /// the store keeps the bots' rows: by the key each is filed under, its badge or
    /// its handle when it has none. An archived bot writes nothing. A thread
    /// nothing answers to, and one folded into another, have none. Read from the
    /// claims each bot holds, in place: no document is built, and nothing for a
    /// thing that is no bot.
    pub fn thought_writers(&self, thread: &EntityId) -> Vec<EntityId> {
        let folded = self
            .addresses
            .get(&thread.0)
            .is_some_and(|own| self.redirects.contains_key(own));
        let Some(thread) = self.resolved_entity(thread).filter(|_| !folded) else {
            return Vec::new();
        };
        let Some(thread_object) = self
            .resolve(&thread.id.0)
            .map(|object| self.survivor(object))
        else {
            return Vec::new();
        };
        let mut bots: Vec<(&str, &ObjectId, &str)> = self
            .browse(Some(EntityKind::BOT))
            .map(|(object, handle)| {
                let filed_under = self
                    .objects
                    .get(object)
                    .and_then(|body| body.metadata.get("badge"))
                    .map_or(handle, String::as_str);
                (filed_under, object, handle)
            })
            .collect();
        bots.sort_by(|a, b| a.0.cmp(b.0));
        let mut writers: Vec<EntityId> = Vec::new();
        for (_, bot, handle) in bots {
            let home = EntityId(handle.to_string());
            let wrote = self.records_homed_on(bot).into_iter().any(|record| {
                let Some(held) = self.records.get(record) else {
                    return false;
                };
                let claim = &held.claim;
                let draws_at_the_thread = claim.home == *bot
                    && claim.edge.as_ref().is_some_and(|(shape, target)| {
                        shape == "connection" && self.survivor(target) == thread_object
                    });
                // A thought another bot filed on this bot's record is not this
                // bot's own: the first writer says whose it is.
                draws_at_the_thread
                    && !match &held.first_writer {
                        Some(crate::actor::Actor::Bot(writer)) => {
                            crate::memory::authorship::another_bots_claim(
                                &home,
                                Some(writer),
                                |named| {
                                    self.survivor(&ObjectId(named.0.clone())) == bot
                                        || self
                                            .resolve(&named.0)
                                            .is_some_and(|object| self.survivor(object) == bot)
                                },
                            )
                        }
                        _ => false,
                    }
            });
            if wrote && !writers.contains(&home) {
                writers.push(home);
            }
        }
        writers
    }
}
