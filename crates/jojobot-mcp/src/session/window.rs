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
pub(crate) fn run_unreadable(card: &SessionId, why: &str) -> Answer {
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

impl Jojobot {
    /// **The run a card holds, read whole from the sessions State.**
    pub(crate) fn run_of_card(&self, card: &SessionId) -> Result<Run, SessionError> {
        self.session_log.served(card).map(|(run, _)| run)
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
