//! Scenario furniture uses the same decisions and writes as the MCP handlers.

use super::*;
use jojobot_domain::actor::Attribution;
use jojobot_domain::log::claims::turn::{Ask, Door, Refused, Start, Turn};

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
    /// **One sitting of a house bot**: a run starts on `day`, tells its story and wraps, through
    /// the door and the wrap that every run goes through.
    async fn sitting(
        &self,
        bot: EntityId,
        day: jiff::civil::Date,
        focus: String,
        story: String,
    ) -> Result<(), String> {
        let writes = self
            .handler
            .writes
            .clone()
            .on_clock(jojobot_domain::clock::Clock::stating(day));
        let by = jojobot_domain::actor::Actor::Bot(bot.clone());
        let sit = move |turn: &mut Turn<'_>| {
            let start = Start {
                bot: bot.clone(),
                ask: Ask::New { offered_at: None },
                carried: None,
                compacted: false,
                claim: None,
                agent: None,
                word: None,
                key: jojobot_domain::session::mint_key(),
                zone: None,
                day: Some(day),
                today: day,
                quiet_after: jiff::SignedDuration::ZERO,
            };
            let Ok(Door::Begun(begun)) = turn.start(start)? else {
                return Err(Refused::NoRun);
            };
            turn.first_write(&begun.run, &focus)?;
            // The headline is only for a run that has no focus.
            turn.wrap(
                &bot,
                &story,
                "",
                Some(day),
                &jojobot_domain::session::mint_wrap_code(),
            )?;
            Ok(((), String::new()))
        };
        writes.decide(by, None, sit).await.map_err(err)
    }

    pub async fn seed(&self, author: &str, writes: Vec<SeedWrite>) -> Result<Value, String> {
        let author = crate::memory::parse::bot_id(author).map_err(err)?;
        if !self
            .handler
            .reads
            .list_entities(Some(EntityKind::BOT))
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
                    self.sitting(bot, day, focus, entry).await?;
                    continue;
                }
            };
            let day = self.handler.clock.today_in(&jiff::tz::TimeZone::UTC);
            match verb.as_str() {
                "add_entity" => {
                    let near = args["declared_near"].as_str().map(str::to_string);
                    let by = Attribution::bot(&actor);
                    let made = self
                        .handler
                        .made_by(by, decode(args)?, day, near.as_deref())
                        .await;
                    accepted(crate::memory::Halt::split(made).map_err(err)?)?;
                }
                "capture" => {
                    let said = self
                        .handler
                        .said_by(Attribution::bot(&actor), decode(args)?, day);
                    accepted(crate::memory::Halt::split(said.await).map_err(err)?)?;
                }
                "declare_type" => {
                    let written = self.handler.declare_type_write(decode(args)?, None).await;
                    accepted(crate::memory::Halt::split(written).map_err(err)?)?;
                }
                "post_message" => {
                    let args = decode(args)?;
                    let to = self.handler.message_recipient(&args).await;
                    let to = accepted(crate::memory::Halt::split(to).map_err(err)?)?;
                    let posted = self
                        .handler
                        .post_message_write(&actor, args, &to, None)
                        .await;
                    accepted(crate::memory::Halt::split(posted).map_err(err)?)?;
                }
                _ => return Err(format!("{verb} is not room furniture")),
            }
            if let Some((handle, charter)) = charter {
                let bot = crate::memory::parse::bot_id(&handle).map_err(err)?;
                let written = self
                    .handler
                    .set_charter_write(&actor, &bot, &charter, None, &Default::default())
                    .await;
                accepted(crate::memory::Halt::split(written).map_err(err)?)?;
            }
        }
        Ok(serde_json::json!({"seeded":count}))
    }
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn accepted<T>(outcome: Result<T, crate::Answer>) -> Result<T, String> {
    match outcome {
        Ok(written) => Ok(written),
        Err(refused) => Err(body(refused)?.to_string()),
    }
}
