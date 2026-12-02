//! Scenario furniture uses the same decisions and writes as the MCP handlers.

use super::*;
use jojobot_domain::actor::Attribution;
use jojobot_domain::log::command::Prepared;
use jojobot_domain::log::projection::Member;
use jojobot_domain::log::sessions as runs;
use jojobot_domain::session::{NewEntry, SessionState};

#[derive(serde::Deserialize)]
pub enum SeedWrite {
    AsTheOccupant(String, Value),
    HouseBot {
        handle: String,
        name: String,
        charter: String,
    },
    HouseSitting {
        bot: String,
        day: String,
        focus: String,
        entry: String,
    },
}

impl Harness {
    /// **One sitting of a house bot, written to the sessions log**: the run starts, tells its
    /// entry as the closing one, and wraps. Each step is decided over the State the step
    /// before it reached.
    async fn sitting(
        &self,
        run: &jojobot_domain::log::RunId,
        bot: &EntityId,
        day: jiff::civil::Date,
        at: jiff::Timestamp,
        focus: &str,
        entry: String,
    ) -> Result<(), String> {
        type Failed = jojobot_domain::session::SessionError;
        let (started, bot, focus) = (run.clone(), bot.clone(), focus.to_string());
        let log = &self.handler.session_log;
        log.execute(None, at, Member::Sessions, {
            let (run, focus) = (started.clone(), focus.clone());
            move |view| {
                let owner = view
                    .claims
                    .resolve(bot.as_str())
                    .cloned()
                    .ok_or_else(|| Failed::Refused(format!("no bot answers to {bot}")))?;
                let decided = runs::prepare_start(
                    view.sessions,
                    runs::Started {
                        card: jojobot_domain::log::SessionCardId(run.0.clone()),
                        run,
                        bot: owner,
                        focus,
                        started_at: at,
                        timezone: None,
                        started_on: Some(day),
                    },
                )?;
                Ok::<_, Failed>(Prepared {
                    events: decided.events,
                    answer: ((), "house sitting began".to_string()),
                })
            }
        })
        .await
        .map_err(err)?;
        log.execute(None, at, Member::Sessions, {
            let run = started.clone();
            move |view| {
                let decided = runs::prepare_append(
                    view.sessions,
                    &run,
                    super::session::fresh_entry_id(),
                    NewEntry::manual(entry, at, Some(day)).closing(Some(focus)),
                )?;
                Ok::<_, Failed>(Prepared {
                    events: decided.events,
                    answer: ((), "house sitting told".to_string()),
                })
            }
        })
        .await
        .map_err(err)?;
        log.execute(None, at, Member::Sessions, move |view| {
            let decided =
                runs::prepare_close(view.sessions, &started, SessionState::Wrapped, None, at)?;
            Ok::<_, Failed>(Prepared {
                events: decided.events,
                answer: ((), "house sitting wrapped".to_string()),
            })
        })
        .await
        .map_err(err)?;
        Ok(())
    }

    pub async fn seed(&self, author: &str, writes: Vec<SeedWrite>) -> Result<Value, String> {
        let author = crate::memory::parse::bot_id(author).map_err(err)?;
        if !self
            .handler
            .reads
            .list_entities(Some(EntityKind::BOT))
            .await
            .map_err(err)?
            .iter()
            .any(|bot| bot.id == author)
        {
            return Err(format!("the scenario's author {author} does not exist"));
        }
        let count = writes.len();
        let actor = jojobot_domain::actor::Actor::Bot(author.clone());
        for write in writes {
            let (verb, args, charter) = match write {
                SeedWrite::AsTheOccupant(verb, args) => (verb, args, None),
                SeedWrite::HouseBot {
                    handle,
                    name,
                    charter,
                } => (
                    "add_entity".into(),
                    serde_json::json!({"kind":"bot", "handle":handle, "name":name, "source":"the room"}),
                    Some((handle, charter)),
                ),
                SeedWrite::HouseSitting {
                    bot,
                    day,
                    focus,
                    entry,
                } => {
                    let bot = crate::memory::parse::bot_id(&bot).map_err(err)?;
                    let day: jiff::civil::Date = day.parse().map_err(err)?;
                    let at = jojobot_domain::clock::Clock::stating(day).now();
                    // This run is scenario history, never a harness login.
                    let run = jojobot_domain::log::RunId(sid::draw());
                    self.sitting(&run, &bot, day, at, &focus, entry).await?;
                    continue;
                }
            };
            let day = self.handler.clock.today_in(&jiff::tz::TimeZone::UTC);
            match verb.as_str() {
                "add_entity" => {
                    let near = args["declared_near"].as_str().map(str::to_string);
                    let added = accepted(
                        self.handler
                            .add_entity_write(
                                Attribution::bot(&actor),
                                decode(args)?,
                                day,
                                None,
                                near.as_deref(),
                            )
                            .await
                            .map_err(err)?,
                    )?;
                    if !added.complete() {
                        return Err(
                            "the bot was created but its mailbox could not be opened".into()
                        );
                    }
                }
                "capture" => {
                    accepted(
                        self.handler
                            .capture_write(
                                Attribution::bot(&actor),
                                decode(args)?,
                                day,
                                None,
                                &crate::memory::capture::Mode::default(),
                                None,
                            )
                            .await
                            .map_err(err)?,
                    )?;
                }
                "declare_type" => {
                    accepted(
                        self.handler
                            .declare_type_write(Some(&author), decode(args)?, None)
                            .await
                            .map_err(err)?,
                    )?;
                }
                "post_message" => {
                    let args = decode(args)?;
                    let recipient =
                        accepted(self.handler.message_recipient(&args).await.map_err(err)?)?;
                    let destination = accepted(
                        self.handler
                            .message_destination(&actor, &recipient)
                            .await
                            .map_err(err)?,
                    )?;
                    accepted(
                        self.handler
                            .post_message_write(
                                &actor,
                                args,
                                &recipient,
                                destination,
                                crate::mailboxes::post_message::write::MessageAudit::default(),
                            )
                            .await
                            .map_err(err)?,
                    )?;
                }
                _ => return Err(format!("{verb} is not room furniture")),
            }
            if let Some((handle, charter)) = charter {
                let bot = crate::memory::parse::bot_id(&handle).map_err(err)?;
                accepted(
                    self.handler
                        .set_charter_write(&actor, &bot, &charter, None)
                        .await
                        .map_err(err)?,
                )?;
            }
        }
        Ok(serde_json::json!({"seeded":count}))
    }
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn accepted<T>(outcome: Result<T, rmcp::model::CallToolResult>) -> Result<T, String> {
    match outcome {
        Ok(written) => Ok(written),
        Err(refused) => Err(body(refused)?.to_string()),
    }
}
