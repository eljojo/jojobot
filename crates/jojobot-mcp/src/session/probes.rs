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
