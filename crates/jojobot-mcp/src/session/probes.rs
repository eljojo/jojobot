//! **What the sessions log holds, read for a case to assert on.** A case that has a verb write a
//! run reads the State back through the same door a verb reads it by.

use super::*;

/// The runs of `bot` (a handle such as `bot:gamma`), newest first. A bot no object answers to
/// has none.
pub(crate) fn runs_of(jojobot: &Jojobot, bot: &str) -> Vec<Run> {
    jojobot
        .session_log
        .read(|view| {
            let Some(owner) = view.claims.resolve(bot) else {
                return Vec::new();
            };
            jojobot_domain::log::sessions::summaries_of(view.sessions, owner)
                .expect("the runs read")
                .into_iter()
                .map(|summary| {
                    jojobot_domain::log::sessions::session(view.sessions, &summary.run)
                        .expect("the run reads")
                })
                .collect()
        })
        .expect("the State is lent")
}

/// Every run the log holds, whosever it is.
pub(crate) fn all_runs(jojobot: &Jojobot) -> Vec<Run> {
    jojobot
        .session_log
        .read(|view| {
            jojobot_domain::log::sessions::all_sessions(view.sessions).expect("the runs read")
        })
        .expect("the State is lent")
}

/// **A run on the log that has reached an end**, begun `hours_ago` hours ago: what a case that
/// writes to a stopped or told run needs. Its name is its card's id.
pub(crate) async fn seeded_closed(
    jojobot: &Jojobot,
    bot: &str,
    name: &str,
    focus: &str,
    to: jojobot_domain::session::SessionState,
    hours_ago: i64,
) -> SessionId {
    let began = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(hours_ago);
    let run = super::testing::seed_run(jojobot, bot, name, focus, began).await;
    // A run quiet for a day is abandoned for a write, a close included: close it inside
    // the day its start left it.
    let closed = (began + jiff::SignedDuration::from_hours(23)).min(jiff::Timestamp::now());
    super::testing::close_seeded(jojobot, &run, to, closed).await;
    SessionId(name.to_string())
}
