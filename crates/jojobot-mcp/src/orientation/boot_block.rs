//! Session boot envelopes and refusal words. Decisions and writes stay at the edge.

use super::*;

const AGAIN: &str = "Call start_here with your bot name and no resume to see what there is.";

impl Jojobot {
    /// **What the last sitting that closed properly left for this one.**
    ///
    /// 🚨 **Wrapping used to be how a run disappeared.** Only live and
    /// abandoned runs are offered, so the one sitting that told its story
    /// vanished from the next boot while every sitting that merely stopped
    /// stayed on the list. **Closing cleanly was how you became invisible**,
    /// and the measured behaviour followed it.
    ///
    /// ⛔️ **This is not a resume candidate and must never become one.**
    /// `wrapped` is terminal: nothing appends to it. It is here to be READ.
    /// Offering it as something to pick up would break the never-auto-wrap
    /// rule and the resume rule at once.
    ///
    /// **Present with nothing in it rather than absent.** Most sittings never
    /// wrap, so "nobody left you anything" is the ordinary answer — and a
    /// missing key would make that read the same as a build that cannot say.
    pub(crate) fn handover(wrapped: Option<&Run>) -> serde_json::Value {
        let Some(run) = wrapped else {
            return serde_json::json!({
                "story": serde_json::Value::Null,
                "note": "no run of this identity has been wrapped up, so nobody has left you a \
                         closing story. That is an empty board rather than a story jojobot could \
                         not read.",
            });
        };
        serde_json::json!({
            // **The entry the wrap closed the run with**, because wrapping folds
            // the still-open focus into the chronology as one final beat and that
            // entry IS the story. A run reopened for one last change takes entries
            // after it, so the newest entry is not the story. A run from before the
            // closing mark has no marked entry, but a wrap of it recorded the run's
            // focus on its closing entry, and that entry is its story; with no focus
            // to record, nothing marks it and its last entry is the story.
            "story": run
                .closing_entry()
                .or_else(|| run.entries.last())
                .map(|e| e.text.clone()),
            "working_on": run.focus,
            "session": run.id.0,
            "wrapped_at": run.wrapped_at().to_string(),
            "note": "the last run of this identity that was wrapped up. It is here to READ: a \
                     wrapped run is read-only unless you hold its wrap_code, and it cannot be \
                     resumed as a running session. Read it, then start your own.",
        })
    }

    /// **The frame this boot decided staleness in**, said where a caller meets
    /// the decision.
    ///
    /// 🚨 **A caller that does not know the frame is its to state never will.**
    /// It is handed a list of its own runs, cannot tell which are over, and has
    /// nothing saying the list was decided on a clock — so a run acting out
    /// months in minutes reads every sitting it ever had as still working. The
    /// one place it can learn otherwise is the answer that is wrong, which is
    /// this one.
    ///
    /// A caller that stated a day is told which day and nothing more: it does
    /// not need to be sold an argument it already sent.
    ///
    /// ⛔️ **A server acting out a day gets a third answer, and the reason is
    /// the advice.** Every word of the note below stays true on such a server —
    /// no day was stated and the server's clock decided it — but the way out it
    /// names does not apply, because the clock the sweep used is already the
    /// day the caller is in. **Advice naming a way through that does not apply
    /// is the shape a reader treats as a fault**, and this is the sentence a
    /// run acting out a year meets sixteen times.
    pub(super) fn frame(
        today: Option<jiff::civil::Date>,
        stated: Option<jiff::civil::Date>,
    ) -> serde_json::Value {
        match (today, stated) {
            (Some(day), _) => serde_json::json!({ "day": day.to_string() }),
            (None, Some(day)) => serde_json::json!({
                "day": day.to_string(),
                "note": format!(
                    "this server is acting out {day}, so that is the day your runs were judged \
                     quiet against. Your run stated no day of its own and does not need to: \
                     send `today` only if the day YOU are in differs from the server's."
                ),
            }),
            (None, None) => serde_json::json!({
                "day": serde_json::Value::Null,
                "note": "no day was stated, so runs were judged quiet on this server's clock. \
                         If your run is not happening now — catching up on an earlier day, or \
                         acting out a stretch of time — send the day you are in as `today` and \
                         the decision is made in that frame instead.",
            }),
        }
    }

    /// The block for a session with no card behind it yet — a first boot, or
    /// `new`, or a handle nothing has been written under.
    pub(crate) fn fresh_block(&self, run: sid::Minted) -> serde_json::Value {
        serde_json::json!({
            "available": true,
            "sid": run.key,
            "run": run.name.as_str(),
            "resumed": false,
            "session": serde_json::Value::Null,
            "note": "a fresh session. `sid` is its key: send it on every call and tell it to \
                     nobody. `run` is its name, which records may carry and which opens nothing. \
                     Only a note of the key is kept until the run writes — the record begins on \
                     your first journal entry or the first write you make.",
        })
    }

    pub(super) fn choice_block(
        &self,
        choices: Vec<serde_json::Value>,
        offer_code: String,
    ) -> serde_json::Value {
        // **Bound as it has always been, to the newest run.** This
        // round moves what the DOOR hands back; the write path still
        // resolves an unaddressed write to the live session, and
        // binding to nothing here would make the next bare write fork a
        // second card beside the one being offered.
        serde_json::json!({
            "available": true,
            // **No handle until the choice is answered.** Its absence
            // is the question: there is more than one thing this boot
            // could mean, and jojobot is not picking.
            "sid": serde_json::Value::Null,
            "resumed": false,
            "session": serde_json::Value::Null,
            "choices": choices,
            // **The proof that the caller holds this answer.** Sent
            // back beside `resume`, once, it is what lets the answer
            // leave out what this boot shipped.
            "offer_code": offer_code,
            "how_to_proceed": format!(
                "This identity has work already in flight. Call start_here \
                 again with resume: the name of the run you are picking up, \
                 or resume: \"new\" for a fresh session, and send \
                 offer_code beside it to get an answer that carries only \
                 what is new. Without the code the answer is the full boot. \
                 Only a run that has been quiet for {} \
                 can be picked up by its name; a run still writing \
                 is continued with its own key. Nothing was closed but the runs under \
                 `swept`; choosing new leaves the runs above \
                 running.",
                crate::windows::quiet(self.quiet_after),
            ),
        })
    }

    pub(super) fn resumed_block(
        session: &Run,
        bot: &EntityId,
        key: &str,
        handle: &sid::Sid,
        last_wrote: Option<jiff::Timestamp>,
    ) -> serde_json::Value {
        serde_json::json!({
            "available": true,
            "sid": key,
            "run": handle.as_str(),
            "resumed": true,
            "last_wrote": last_wrote.map(|at| at.to_string()),
            "session": session_json(session, bot),
            "note": "you are resuming a session already in flight — its \
                     chronology is above. Read it before you start: somebody \
                     (you, before a disconnect) was part way through something. \
                     `sid` is the run's new key; the one it had is closed.",
        })
    }
}

pub(super) fn mark_pickup(block: &mut serde_json::Value) {
    if let Some(obj) = block.as_object_mut() {
        obj.insert(
            "shown_and_taught".into(),
            "This run was taken over by its name, so what it was shown and taught \
                         before is forgotten: your answers from here teach and show as to a \
                         fresh session."
                .into(),
        );
    }
}

pub(super) fn reopened_layer(
    opened: &Run,
    bot: &EntityId,
    key: &str,
    name: &sid::Sid,
    window: &str,
) -> crate::answer::compose::Layer {
    crate::answer::compose::Layer::new(
        "session",
        crate::answer::compose::Kind::Core,
        crate::answer::compose::Tier::High,
        "start_here",
        serde_json::json!({
        "available": true,
        "sid": key,
        "run": name.as_str(),
        "resumed": true,
        "session": session_json(opened, bot),
        "note": format!(
            "This run was wrapped and is reopened. {window} A second wrap adds a closing \
             entry beside the first unless its story is identical to a closing story already told. No \
             role was taken and no lease was renewed."
        ),
        }),
    )
}

fn wrap_code_refused(bot: &EntityId, code: &str, why: &str) -> CallToolResult {
    handle_declined(
        code,
        format!(
            "{why} Nothing was reopened and nothing was written. To start a fresh run, \
                     call start_here with bot set to {} and no resume.",
            bot.as_str()
        ),
    )
}

pub(super) fn unknown_wrap_code(bot: &EntityId, code: &str) -> CallToolResult {
    wrap_code_refused(
        bot,
        code,
        "That code is spent or unknown: its run was wrapped a second time, or a newer \
                 run of this bot started, or it was never handed out.",
    )
}

pub(super) fn newer_run(bot: &EntityId, code: &str) -> CallToolResult {
    wrap_code_refused(
        bot,
        code,
        "A newer run of this bot has started, which ends the window for the run that \
                 wrapped.",
    )
}

pub(super) fn expired_wrap_code(bot: &EntityId, code: &str, closed: &str) -> CallToolResult {
    wrap_code_refused(
        bot,
        code,
        &format!(
            "The window for that run closed at {closed}: a wrap code reopens a run for {} \
                 hours after the wrap.",
            crate::windows::fill(crate::windows::WRAP)
        ),
    )
}

pub(super) fn window_not_opened(bot: &EntityId, code: &str) -> CallToolResult {
    wrap_code_refused(bot, code, "The window could not be opened just now.")
}

pub(super) fn vouchers_not_voided(handle: &sid::Sid) -> CallToolResult {
    handle_declined(
        "",
        format!(
            "No session was started, and run {handle} was not taken over: the \
                             vouchers it holds could not all be voided, so none was issued and \
                             the run is as it was. Try again, and if it persists a person has \
                             to look at the store."
        ),
    )
}

pub(super) fn teachings_not_forgotten(handle: &sid::Sid) -> CallToolResult {
    handle_declined(
        "",
        format!(
            "No session was started, and run {handle} was not taken over: what \
                             it was taught could not be forgotten, so the run is as it was. Try \
                             again, and if it persists a person has to look at the store."
        ),
    )
}

pub(super) fn invalid_run_name() -> CallToolResult {
    let again = AGAIN;
    handle_declined(
        "",
        format!(
            "No session was started. That is not a run name jojobot mints, and a name \
                 is not a key either. jojobot will not correct one, because correcting it \
                 means guessing which session you meant. {again}"
        ),
    )
}

pub(super) fn unknown_run() -> CallToolResult {
    let again = AGAIN;
    handle_declined(
        "",
        format!(
            "No session was started. No run goes by that name: this jojobot is not \
                 holding one, and a run that never wrote has nothing to be recovered from. \
                 The work itself is untouched and still readable. {again}"
        ),
    )
}

pub(super) fn foreign_run(bot: &EntityId) -> CallToolResult {
    handle_declined(
        "",
        format!(
            "No session was started. That run is not yours — a session is bound to \
                     its identity at boot and never switches. Call start_here as '{bot}' with \
                     no resume to see what is."
        ),
    )
}

pub(super) fn unwritten_run(name: &sid::Sid) -> CallToolResult {
    let again = AGAIN;
    handle_declined(
        "",
        format!(
            "No session was started. Run {name} has not written anything, so there is \
                     nothing to pick up and nothing says it went quiet. It is continued only \
                     with its own key. {again}"
        ),
    )
}

pub(super) fn missing_run(name: &sid::Sid) -> CallToolResult {
    let again = AGAIN;
    handle_declined(
        "",
        format!(
            "No session was started. Run {name} is held by this jojobot, but \
                             the session it names is not on the board any more. Nothing was \
                             changed. {again}"
        ),
    )
}

pub(super) fn store_refused() -> CallToolResult {
    handle_declined(
        "",
        "No session was started, and nothing was changed: the session store \
                         refused. This is not something your call can fix by being different — \
                         try again, and if it persists a person has to look at the store."
            .to_string(),
    )
}

pub(super) fn recent_run(
    name: &sid::Sid,
    wrote: jiff::Timestamp,
    free_at: jiff::Timestamp,
    quiet_after: jiff::SignedDuration,
) -> CallToolResult {
    let way = "only its key continues it";
    handle_declined(
        "",
        format!(
            "No session was started. Run {name} wrote at {wrote}, so it is still \
                     its own: {way}. A run quiet for {} can be picked up by its \
                     name, which for this one is from {free_at}.",
            crate::windows::quiet(quiet_after),
        ),
    )
}

pub(super) fn wrapped_run(name: &sid::Sid) -> CallToolResult {
    let again = AGAIN;
    handle_declined(
        "",
        format!(
            "No session was started. Run {name} is wrapped — its story has been told, \
                     so this end is the last word, except through the wrap_code its wrap handed \
                     back: pass that code as resume within {hours} hours of the wrap, and the run is a normal session again. Its chronology is the account of \
                     what happened. {again}",
            hours = crate::windows::fill(crate::windows::WRAP)
        ),
    )
}

pub(super) fn closed_run(name: &sid::Sid, state: SessionState) -> CallToolResult {
    let again = AGAIN;
    handle_declined(
        "",
        format!(
            "No session was started. Run {name} is {state} — its story has been told, \
                     so this end is the last word, except through the wrap_code its wrap handed \
                     back: pass that code as resume within {hours} hours of the wrap, and the run is a normal session again. {again}",
            hours = crate::windows::fill(crate::windows::WRAP)
        ),
    )
}

pub(super) fn missing_rekeyed_run(name: &sid::Sid) -> CallToolResult {
    let again = AGAIN;
    handle_declined(
        "",
        format!(
            "No session was started. Run {name} is held by this jojobot, but the \
                     session it names is not on the board any more. Its vouchers were voided \
                     and its key was replaced. {again}"
        ),
    )
}

pub(super) fn reopen_refused(name: &sid::Sid) -> CallToolResult {
    handle_declined(
        "",
        format!(
            "No session was started. Run {name} could not be reopened: the session \
                         store refused. Its vouchers were voided and its key was replaced, and \
                         the run is still stopped. Send the same call again, and if it persists \
                         a person has to look at the store."
        ),
    )
}

pub(super) fn unknown_key_run() -> CallToolResult {
    handle_declined(
        "",
        "No key was handed out: no run goes by that name in this jojobot, so a key for \
                 it would open nothing. Nothing was changed. Call start_here with your bot name \
                 and no resume to see what there is."
            .to_string(),
    )
}

pub(super) fn key_write_refused() -> CallToolResult {
    handle_declined(
        "",
        "No session was started, and no key was handed out: the session store \
                 refused the new key. Nothing was changed. Try again, and if it persists a \
                 person has to look at the store."
            .to_string(),
    )
}

pub(super) const BOARD_UNREACHABLE: &str = "the session world is not reachable right now, so jojobot cannot say \
                     whether you have a session in flight, and has not started one — a \
                     fresh session here could fork one that is already running. It will \
                     try again on your first write. Everything else here is unaffected; \
                     the session verbs will say why.";

pub(super) const WRAP_BOARD_UNREACHABLE: &str = "the session world is not reachable right now, so jojobot cannot \
                            say whether this code still reopens a run. Nothing was written.";
