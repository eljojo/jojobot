use super::*;
use crate::log::sessions::Run;
use crate::memory::search::DocScan;
use crate::memory::{Entity, EntityKind};

/// The key that holds the characters a run has been served since its last
/// compaction.
pub const SERVED_SINCE_COMPACTION: &str = "served_since_compaction";
/// The key that holds the characters a run has been served over its whole life.
pub const SERVED_LIFETIME: &str = "served_lifetime";
/// The key that holds how many compactions a run reported.
pub const COMPACTIONS: &str = "compactions";

/// **The days one run was served on, as the keys a read of that run carries**:
/// `served_<YYYY-MM-DD>` and the characters. A day on which nothing was served
/// has no key.
pub fn served_on_keys(days: impl IntoIterator<Item = (Date, u64)>) -> Vec<(String, String)> {
    days.into_iter()
        .map(|(day, chars)| {
            (
                format!("{}{day}", crate::usage::SERVED_ON),
                chars.to_string(),
            )
        })
        .collect()
}

/// **A run, as an object the graph query can select**, by the handle of its bot, which alone may
/// read it. The store holds no such thing: it is made at the read, and a write to its handle is
/// refused. `focus` and `state` are as a reader sees them, and what the run did is read apart.
pub fn projected(run: &Run, focus: &str, state: SessionState, bot: &EntityId) -> DocScan {
    let id = EntityId::new(EntityKind::SESSION, &run.card.0);
    let fields = [
        ("state", state.as_token().to_string()),
        ("started_at", run.started_at.to_string()),
        ("beats", run.entries.len().to_string()),
        ("sid", run.run.0.clone()),
        (SERVED_SINCE_COMPACTION, run.served.to_string()),
        (SERVED_LIFETIME, run.served_lifetime().to_string()),
        (COMPACTIONS, run.resets.len().to_string()),
    ];
    DocScan {
        doc_id: run.card.0.clone(),
        title: focus.to_string(),
        prose: String::new(),
        entity: Some(Entity {
            folded_names: Vec::new(),
            kind: EntityKind::SESSION,
            id,
            // What it works on is what tells two runs apart.
            name: focus.to_string(),
            aliases: Vec::new(),
            source: "jojobot".to_string(),
            crm: None,
            parent: Some(bot.clone()),
            boot: Default::default(),
            merged_into: None,
            badge: None,
            archived: None,
        }),
        facts: Vec::new(),
        fields: fields.map(|(key, value)| (key.to_string(), value)).into(),
        owner: Some(bot.clone()),
        field_links: Default::default(),
        unmapped: Vec::new(),
    }
}
