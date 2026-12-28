//! Change notices use the same versions and histories as a held-change answer.
//! The cursor belongs to the harness, so reading it records nothing here.

use super::*;
use jojobot_domain::log::mail::Post;

impl Jojobot {
    pub(crate) async fn harness_changes(&self, position: Value) -> Result<Value, String> {
        let starting = position.is_null();
        let previous: Vec<(Held, Version)> = if starting {
            Vec::new()
        } else {
            serde_json::from_value(position).map_err(|error| error.to_string())?
        };
        let now = self.reads.moment(self.clock().now(), None);
        let now = now.map_err(|error| error.to_string())?;
        let things = Reads::list_entities_from(&now, None).map_err(|error| error.to_string())?;
        let mut wanted: Vec<Held> = things
            .into_iter()
            .map(|entity| Held::Entity(entity.id.to_string()))
            .collect();
        let post = Post::from(now.view());
        let mail = post.mail.all().into_iter();
        wanted.extend(
            mail.filter(|letter| post.mail.state_of(letter).is_some())
                .map(|letter| Held::Message(letter.posted.message.0.clone())),
        );
        for (what, _) in &previous {
            if !wanted.contains(what) {
                wanted.push(what.clone());
            }
        }
        let mut current = Vec::with_capacity(wanted.len());
        let mut notices = Vec::new();
        for what in wanted {
            let stand = readable(&what, stands(&now, &what))
                .ok_or_else(|| format!("the observed version of {what:?} could not be read"))?;
            match previous.iter().find(|(held, _)| held == &what) {
                Some((_, was)) if was != &stand => {
                    let notice = readable(&what, news_of(&now, &what, was, &stand, ""));
                    notices.extend(notice.map(|notice| (what.clone(), notice)));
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
            current.push((what, stand));
        }
        Ok(
            serde_json::json!({"position":current,"notices":notices_to_send(&notices.iter().map(|(what, notice)| (what, notice)).collect::<Vec<_>>())}),
        )
    }
}
