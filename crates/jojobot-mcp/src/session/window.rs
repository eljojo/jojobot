//! **The clock's end of a wrap window.** A wrap hands back a code, and for
//! [`jojobot_domain::session::WRAP_WINDOW_HOURS`] after the wrap the run it closed
//! is a normal session:
//! the code reopens it and it takes every write a live run takes, a second wrap
//! not needed. The stores judge a window by what they hold and keep no clock, so
//! this layer ends a window the clock has run out, in the one place each verb
//! that writes to a run reaches, and says so in plain words.

use jojobot_domain::session::{SessionError, SessionId};

use crate::*;

/// **The refusal of a write over a run the store cannot read**: `person`. The
/// store answered and what it holds does not parse, so the same call meets the
/// same damage. The field is named; the damaged cell is not.
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, session-write guards.
pub(crate) fn run_unreadable(card: &SessionId, why: &str) -> CallToolResult {
    tracing::warn!(run = %card, why, "a run could not be read to judge a write");

    crate::answer::refuse(
        "Unreadable",
        crate::answer::WayForward::person(crate::boundary::damaged(
            "write",
            &format!("run {card}: {why}"),
        )),
        Some(serde_json::json!(card.as_str())),
        serde_json::json!({}),
    )
}

/// **A bot's runs that could not be listed, as the door answers it.** Stored
/// damage in any run is a refusal for a person, naming the field and the run the
/// list read stopped at; any other failure is the outage the door has always
/// answered, carrying `note`. A damaged run is never a store that was not reached.
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, start_here.
pub(crate) fn board_unread(
    e: &SessionError,
    bot: &EntityId,
    note: &str,
) -> Result<serde_json::Value, CallToolResult> {
    if let SessionError::Unreadable { what } = e {
        tracing::warn!(%bot, what, "a run of the bot could not be read to list its runs");

        return Err(crate::answer::refuse(
            "BoardUnread",
            crate::answer::WayForward::person(crate::boundary::damaged(
                "start_here",
                &format!("a run of {bot}: {what}"),
            )),
            Some(serde_json::json!(bot.as_str())),
            serde_json::json!({}),
        ));
    }
    tracing::warn!(error = %e, %bot, "the session world is not reachable");
    Ok(serde_json::json!({ "available": false, "note": note }))
}

/// The refusal of a write whose run's window could not be judged: `retry`.
// TEMPORARY(9.3.6) `q-936-answer-path` off the composer, session-write guards.
pub(crate) fn window_unjudged(card: &SessionId, what: &str) -> CallToolResult {
    crate::answer::refuse(
        "WindowUnjudged",
        crate::answer::WayForward::retry(format!(
            "Nothing was written. jojobot could not {what}, so it cannot tell whether \
         this run's wrap window is still open. Send the same call again."
        )),
        Some(serde_json::json!(card.as_str())),
        serde_json::json!({}),
    )
}

impl Jojobot {
    /// **The run a card holds, read whole from the sessions State.**
    pub(crate) fn run_of_card(&self, card: &SessionId) -> Result<Run, SessionError> {
        let named = jojobot_domain::log::SessionCardId(card.as_str().to_string());
        self.session_log
            .read(|view| {
                let mut run =
                    jojobot_domain::log::sessions::session_by_card(view.sessions, &named)?;
                // Stored as badges, served as the handles the things wear today.
                run.focus = jojobot_domain::session::mention::rendered_in(view.claims, &run.focus);
                for entry in &mut run.entries {
                    entry.text =
                        jojobot_domain::session::mention::rendered_in(view.claims, &entry.text);
                }
                Ok(run)
            })
            .unwrap_or_else(|| {
                Err(SessionError::Unreadable {
                    what: "the sessions State is not available".into(),
                })
            })
    }

    /// **The run a card belongs to**, by the card's id.
    pub(crate) fn run_id_of_card(&self, card: &SessionId) -> Option<jojobot_domain::log::RunId> {
        let named = card.as_str().to_string();
        self.session_log
            .read(|view| {
                jojobot_domain::log::sessions::summary_named(view.sessions, &named)
                    .ok()
                    .flatten()
                    .map(|summary| summary.run)
            })
            .flatten()
    }

    /// **The run a card belongs to, for a write.** A card an older build wrote has an id of its
    /// own; a card a boot wrote has the run's name as its id, and a run with no card yet goes by
    /// its name.
    pub(crate) fn run_for_card(&self, card: &SessionId) -> jojobot_domain::log::RunId {
        self.run_id_of_card(card)
            .unwrap_or_else(|| jojobot_domain::log::RunId(card.as_str().to_string()))
    }

    /// **When each of a bot's runs began and what state it reached**, the read the aging of a
    /// bot's thoughts counts runs by. A bot no object answers to has none.
    pub(crate) fn run_starts_of(
        &self,
        bot: &EntityId,
    ) -> Result<Vec<jojobot_domain::session::RunStart>, SessionError> {
        self.session_log
            .read(|view| match view.claims.resolve(bot.as_str()) {
                Some(owner) => {
                    jojobot_domain::log::sessions::run_starts(view.sessions, Some(owner))
                }
                None => Vec::new(),
            })
            .ok_or_else(|| SessionError::Unreadable {
                what: "the sessions State is not available".into(),
            })
    }

    /// **End the window of a wrapped run the clock has run out**, so the store's
    /// own check agrees with the clock. Returns whether it was ended.
    ///
    /// **It fails closed.** A run the store cannot read, or a lapsed window it
    /// will not end, refuses the write that asked, because a write let through
    /// either way lands after the window closed. Stored damage needs a person;
    /// a read or clear that fails can be retried.
    pub(crate) async fn end_a_lapsed_window(
        &self,
        card: &SessionId,
    ) -> Result<bool, CallToolResult> {
        // A run the store holds no record of has no window to judge.
        Ok(self
            .wrapped_run_for_write(card)
            .await?
            .is_some_and(|(_, lapsed)| lapsed))
    }

    /// **The run a write is judged against, read once.** A run that is not
    /// wrapped is judged by its state alone, which the one cheap summary read
    /// answers, so a write on a live run reads no chronology. A wrapped run is
    /// read in full once, and that read judges both the clock's end of its window
    /// and whether it still takes writes. `None` is a run the write is not
    /// refused over. An unreadable summary refuses the write with `person`,
    /// because a write let through then could land after the window. A read
    /// that fails is retried.
    pub(crate) async fn wrapped_run_for_write(
        &self,
        card: &SessionId,
    ) -> Result<Option<(Run, bool)>, CallToolResult> {
        let named = jojobot_domain::log::SessionCardId(card.as_str().to_string());
        let read = self.session_log.read(|view| {
            // A run that is not wrapped is judged by its state alone, so a write on a live run
            // reads no chronology.
            let summary = jojobot_domain::log::sessions::summary_named(view.sessions, &named.0)?;
            match summary {
                Some(summary)
                    if summary.state == jojobot_domain::session::SessionState::Wrapped =>
                {
                    jojobot_domain::log::sessions::session_by_card(view.sessions, &named).map(Some)
                }
                _ => Ok(None),
            }
        });
        let session = match read {
            Some(Ok(Some(session))) => session,
            Some(Ok(None)) | Some(Err(SessionError::UnknownSession { .. })) => return Ok(None),
            // **Damage the store names as a typed error is a person's** whichever
            // read met it; only a read that failed is retried.
            Some(Err(SessionError::Unreadable { what })) => {
                return Err(run_unreadable(card, &what));
            }
            Some(Err(e)) => {
                tracing::warn!(error = %e, run = %card, "a run could not be read to judge its wrap window");
                return Err(window_unjudged(card, "read this run"));
            }
            None => return Err(window_unjudged(card, "read this run")),
        };
        let lapsed = self.end_the_window_if_lapsed(card, &session).await?;
        Ok(Some((session, lapsed)))
    }

    /// [`Self::end_a_lapsed_window`] over a run the caller has already read, so a
    /// write that needs the run for more than this reads it once.
    pub(crate) async fn end_the_window_if_lapsed(
        &self,
        card: &SessionId,
        session: &Run,
    ) -> Result<bool, CallToolResult> {
        if !session.window_lapsed_at(self.clock().now()) {
            return Ok(false);
        }
        let ended = self
            .write_to_run(&session.run, |view, run, at| {
                let decided = jojobot_domain::log::sessions::prepare_wrap_window(
                    view.sessions,
                    run,
                    jojobot_domain::log::sessions::Window::Closed,
                    at,
                )?;
                Ok(jojobot_domain::log::command::Prepared {
                    events: decided.events,
                    answer: (),
                })
            })
            .await;
        match ended {
            Ok(()) => Ok(true),
            Err(e) => {
                tracing::warn!(error = %e, run = %card, "a lapsed wrap window could not be ended");
                Err(window_unjudged(
                    card,
                    "end the wrap window the clock has run out",
                ))
            }
        }
    }

    /// **When a window ends, in the run's own zone** (the instance's when the run
    /// stated none, UTC when the instance holds none), with the zone's name.
    pub(crate) async fn window_end_in_words(
        &self,
        timezone: Option<&str>,
        ends: jiff::Timestamp,
    ) -> String {
        let zone = match timezone.and_then(|name| jiff::tz::TimeZone::get(name).ok()) {
            Some(zone) => zone,
            None => self.unzoned_frame().await,
        };
        format!(
            "{} {}",
            ends.to_zoned(zone.clone()).strftime("%Y-%m-%d %H:%M"),
            zone.iana_name().unwrap_or("UTC")
        )
    }

    /// **The one sentence that says what a window is**, for every answer that
    /// hands a code back, takes one or refuses one: until when, what the run may
    /// do, and what ends it sooner.
    pub(crate) async fn window_sentence(&self, session: &Run, ends: jiff::Timestamp) -> String {
        let until = self
            .window_end_in_words(session.timezone.as_deref(), ends)
            .await;
        let hours = crate::windows::fill(crate::windows::WRAP);
        format!(
            "Until {until}, {hours} hours after the wrap, this run is a normal \
             session: it takes every write a live run takes, the closing story included, and \
             it need not wrap again. Wrapping again, or a newer run of this bot, closes the \
             window early."
        )
    }
}
