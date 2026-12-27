//! Change notices use the same versions and histories as a held-change answer.
//! The cursor belongs to the harness, so reading it records nothing here.

use super::*;

impl Jojobot {
    pub(crate) async fn harness_changes(&self, position: Value) -> Result<Value, String> {
        let starting = position.is_null();
        let previous: Vec<(Held, Version)> = if starting {
            Vec::new()
        } else {
            serde_json::from_value(position).map_err(|error| error.to_string())?
        };
        let mut wanted: Vec<Held> = self
            .reads
            .list_entities(None)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|entity| Held::Entity(entity.id.to_string()))
            .collect();
        let mail: Vec<_> = self
            .reads
            .mail(|post| {
                let state = |letter: &jojobot_domain::log::mail::Letter| {
                    Some((letter.posted.message.0.clone(), post.mail.state_of(letter)?))
                };
                post.mail.all().into_iter().filter_map(state).collect()
            })
            .map_err(|error| error.to_string())?;
        wanted.extend(mail.iter().map(|(id, _)| Held::Message(id.clone())));
        for (what, _) in &previous {
            if !wanted.contains(what) {
                wanted.push(what.clone());
            }
        }
        let messages = HeldMessages(mail.into_iter().collect());
        let mut current = Vec::with_capacity(wanted.len());
        let mut notices = Vec::new();
        for what in wanted {
            let now = self
                .version_of(&what, None, &messages)
                .ok_or_else(|| format!("the observed version of {what:?} could not be read"))?;
            match previous.iter().find(|(held, _)| held == &what) {
                Some((_, was)) if was != &now => {
                    match self.what_changed(&what, was, &now, "").await {
                        Changed::Told(notice) => notices.push((what.clone(), notice)),
                        Changed::Own => {}
                        Changed::Unread | Changed::UnreadWithNotice(_) => {
                            return Err(format!("the changes to {what:?} could not be read"));
                        }
                    }
                }
                None if !starting => {
                    let notice = match &what {
                        Held::Entity(handle) => serde_json::json!({"handle":handle,"created":true}),
                        Held::Message(id) => serde_json::json!({"message":id,"created":true}),
                        Held::Claim(_) => unreachable!("the cursor holds entities and mail"),
                    };
                    notices.push((what.clone(), notice));
                }
                _ => {}
            }
            current.push((what, now));
        }
        Ok(serde_json::json!({"position":current,"notices":notices_to_send(&notices)}))
    }
}
