//! **The legacy session rows a store kept before the sessions log, written straight to their
//! tables** for the import cases. The import reads these tables and nothing else writes them
//! any more, so a case states the rows it needs here.
//!
//! Every stored spelling is made by the domain's own functions (a change kind, a state, a wrap
//! window, a retired-by, a call outcome, an entry's text), never retyped, so the far side that
//! pins them is the import's reader. What is written here by hand is the ordinal of each record:
//! one more than the highest its owner holds.

use jiff::Timestamp;
use jiff::civil::Date;
use jojobot_domain::session::history::ChangeKind;
use jojobot_domain::session::{
    CharterChange, KeyTrail, MintedRun, NewEntry, SessionState, WrapWindow, normalize_entry,
};
use jojobot_domain::usage::CallKey;
use sqlx::MySqlPool;

/// **A run as it began**: the begin of the legacy adapter, less the card, which a case names.
pub struct LegacyRun<'a> {
    pub sid: &'a str,
    pub bot: &'a str,
    pub focus: &'a str,
    pub started_at: Timestamp,
    pub timezone: Option<&'a str>,
    pub started_on: Option<Date>,
    pub key_hash: Option<String>,
}

/// The writer of legacy rows, stamping the records it keeps at `at`.
#[derive(Clone)]
pub struct LegacyRows {
    pool: MySqlPool,
    at: Timestamp,
}

impl LegacyRows {
    pub fn new(pool: &MySqlPool, at: Timestamp) -> Self {
        Self {
            pool: pool.clone(),
            at,
        }
    }

    /// The same writer, stamping its records at another moment.
    pub fn at(&self, at: Timestamp) -> Self {
        Self {
            pool: self.pool.clone(),
            at,
        }
    }

    async fn run_sql(&self, sql: &str, binds: &[Option<String>]) {
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.to_string()));
        for bind in binds {
            query = query.bind(bind.clone());
        }
        query.execute(&self.pool).await.expect("a legacy row");
    }

    async fn highest(&self, table: &str, keys: &[(&str, &str)]) -> Option<usize> {
        let filter = keys
            .iter()
            .map(|(column, _)| format!("{column} = ?"))
            .collect::<Vec<_>>()
            .join(" AND ");
        let mut query = sqlx::query_scalar::<_, Option<i64>>(sqlx::AssertSqlSafe(format!(
            "SELECT MAX(ordinal) FROM {table} WHERE {filter}"
        )));
        for (_, value) in keys {
            query = query.bind(*value);
        }
        let held = query.fetch_one(&self.pool).await.expect("an ordinal");
        held.map(|n| n.max(0) as usize)
    }

    /// One record of the run's history, as the legacy adapter kept it for each change.
    async fn change(&self, card: &str, changed: ChangeKind, value: Option<String>) {
        let highest = self.highest("session_write", &[("session", card)]).await;
        self.run_sql(
            "INSERT INTO session_write (session, ordinal, written_at, changed, value) \
             VALUES (?, ?, ?, ?, ?)",
            &[
                Some(card.into()),
                Some((highest.unwrap_or(0) + 1).to_string()),
                Some(self.at.to_string()),
                Some(changed.as_token().to_string()),
                value,
            ],
        )
        .await;
    }

    /// One wording of an entry, holding the text the entry holds now.
    async fn wording(&self, card: &str, entry: &str) {
        let (text, touched): (String, Option<String>) =
            sqlx::query_as("SELECT text, touched FROM journal_entry WHERE session = ? AND id = ?")
                .bind(card)
                .bind(entry)
                .fetch_one(&self.pool)
                .await
                .expect("the entry");
        let highest = self
            .highest(
                "journal_entry_write",
                &[("session", card), ("entry", entry)],
            )
            .await;
        self.run_sql(
            "INSERT INTO journal_entry_write (session, entry, ordinal, text, touched, written_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
            &[
                Some(card.into()),
                Some(entry.into()),
                Some((highest.unwrap_or(0) + 1).to_string()),
                Some(text),
                touched,
                Some(self.at.to_string()),
            ],
        )
        .await;
    }

    /// A run begun under `card`, active, with the record of its begin.
    pub async fn run(&self, card: &str, run: LegacyRun<'_>) {
        let focus = run.focus.trim();
        self.run_sql(
            "INSERT INTO session (id, sid, key_hash, bot, focus, started_at, state, timezone, \
             started_on) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            &[
                Some(card.into()),
                Some(run.sid.into()),
                run.key_hash,
                Some(run.bot.into()),
                Some(focus.into()),
                Some(run.started_at.to_string()),
                Some(SessionState::Active.as_token().into()),
                run.timezone.map(str::to_string),
                run.started_on.map(|day| day.to_string()),
            ],
        )
        .await;
        self.change(card, ChangeKind::Begin, Some(focus.into()))
            .await;
    }

    /// An entry appended to the run under `entry`, with its first wording.
    pub async fn entry(&self, card: &str, entry: &str, new: NewEntry) {
        let highest = self.highest("journal_entry", &[("session", card)]).await;
        self.run_sql(
            "INSERT INTO journal_entry (session, id, ordinal, at, text, touched, beat, \
             happened_on, closing_focus, closing) VALUES (?, ?, ?, ?, ?, NULL, ?, ?, ?, ?)",
            &[
                Some(card.into()),
                Some(entry.into()),
                Some((highest.unwrap_or(0) + 1).to_string()),
                Some(new.at.to_string()),
                Some(normalize_entry(&new.text)),
                new.beat,
                new.on.map(|day| day.to_string()),
                new.closing_focus,
                Some(u8::from(new.closing).to_string()),
            ],
        )
        .await;
        self.change(card, ChangeKind::Entry, Some(entry.into()))
            .await;
        self.wording(card, entry).await;
    }

    /// The text of an entry rewritten, as an amend of the newest entry kept it.
    pub async fn reword(&self, card: &str, entry: &str, text: &str) {
        self.run_sql(
            "UPDATE journal_entry SET text = ? WHERE session = ? AND id = ?",
            &[
                Some(normalize_entry(text)),
                Some(card.into()),
                Some(entry.into()),
            ],
        )
        .await;
        self.change(card, ChangeKind::AmendLast, Some(entry.into()))
            .await;
        self.wording(card, entry).await;
    }

    /// The runtime agent that hosts the run.
    pub async fn agent(&self, card: &str, agent: &str) {
        self.run_sql(
            "UPDATE session SET agent = ? WHERE id = ?",
            &[Some(agent.into()), Some(card.into())],
        )
        .await;
        self.change(card, ChangeKind::Agent, Some(agent.into()))
            .await;
    }

    /// The run closed in `to`; a window it held goes with the close.
    pub async fn close(&self, card: &str, to: SessionState) {
        let window: Option<String> =
            sqlx::query_scalar("SELECT wrap_window FROM session WHERE id = ?")
                .bind(card)
                .fetch_one(&self.pool)
                .await
                .expect("the run");
        self.run_sql(
            "UPDATE session SET state = ?, wrap_window = NULL, displaced_by = NULL WHERE id = ?",
            &[Some(to.as_token().into()), Some(card.into())],
        )
        .await;
        self.change(card, ChangeKind::State, Some(to.as_token().into()))
            .await;
        if window.is_some() {
            self.change(card, ChangeKind::WrapWindow, None).await;
        }
    }

    /// The wrap window of a wrapped run, set or cleared.
    pub async fn window(&self, card: &str, window: Option<WrapWindow>) {
        self.run_sql(
            "UPDATE session SET wrap_window = ? WHERE id = ?",
            &[
                window.as_ref().map(WrapWindow::to_stored),
                Some(card.into()),
            ],
        )
        .await;
        let held = window.as_ref().map(|window| match window {
            WrapWindow::Offered(_) => "offered".to_string(),
            WrapWindow::Open(_) => "open".to_string(),
        });
        self.change(card, ChangeKind::WrapWindow, held).await;
    }

    /// The key the run holds and the trail of the one it gave up.
    pub async fn key_trail(&self, card: &str, hash: &str, trail: &KeyTrail) {
        self.run_sql(
            "UPDATE session SET key_hash = ?, retired_key_hash = ?, retired_at = ?, \
             retired_by = ?, taken_at = ?, displaced_by = ? WHERE id = ?",
            &[
                Some(hash.into()),
                trail.retired.as_ref().map(|r| r.hash.clone()),
                trail.retired.as_ref().map(|r| r.at.to_string()),
                trail.retired.as_ref().map(|r| r.by.as_token().to_string()),
                trail.taken_at.map(|at| at.to_string()),
                trail
                    .displaced_by
                    .as_ref()
                    .map(|by| by.as_str().to_string()),
                Some(card.into()),
            ],
        )
        .await;
        self.change(card, ChangeKind::Key, None).await;
    }

    /// A key a boot minted for a run that had not written yet.
    pub async fn minted(&self, run: &MintedRun) {
        self.run_sql(
            "INSERT IGNORE INTO session_key (name, key_hash, bot, zone, day, minted_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
            &[
                Some(run.name.as_str().into()),
                Some(run.key_hash.clone()),
                Some(run.bot.as_str().into()),
                run.zone.clone(),
                run.day.map(|day| day.to_string()),
                Some(run.minted_at.to_string()),
            ],
        )
        .await;
    }

    /// A rewrite of a bot's charter; one by another identity is the bot's newest notice.
    pub async fn charter(&self, bot: &str, change: CharterChange, by_session: Option<&str>) {
        let highest = self.highest("charter_change_write", &[("bot", bot)]).await;
        self.run_sql(
            "INSERT INTO charter_change_write (bot, ordinal, changed_by, changed_by_session, \
             changed_at) VALUES (?, ?, ?, ?, ?)",
            &[
                Some(bot.into()),
                Some((highest.unwrap_or(0) + 1).to_string()),
                Some(change.by.as_str().into()),
                by_session.map(str::to_string),
                Some(change.at.to_string()),
            ],
        )
        .await;
        if change.by.as_str() != bot {
            self.run_sql(
                "INSERT INTO charter_change (bot, changed_by, changed_at) VALUES (?, ?, ?) \
                 ON DUPLICATE KEY UPDATE changed_by = VALUES(changed_by), \
                 changed_at = VALUES(changed_at)",
                &[
                    Some(bot.into()),
                    Some(change.by.as_str().into()),
                    Some(change.at.to_string()),
                ],
            )
            .await;
        }
    }

    /// One call counted for its bot, or under no bot, and for its run when it names one.
    pub async fn call(&self, key: &CallKey) {
        let (outcome, fix_by, code) = key.outcome.tokens();
        self.run_sql(
            "INSERT INTO tool_call_count (bot_key, day, verb, outcome, fix_by, code, calls) \
             VALUES (?, ?, ?, ?, ?, ?, 1) ON DUPLICATE KEY UPDATE calls = calls + 1",
            &[
                Some(key.bot.as_ref().map_or("", |bot| bot.as_str()).into()),
                Some(key.day.to_string()),
                Some(key.verb.clone()),
                Some(outcome.into()),
                Some(fix_by.into()),
                Some(code.into()),
            ],
        )
        .await;
        if let Some(run) = &key.run {
            self.run_sql(
                "INSERT INTO run_call_count (run, verb, outcome, fix_by, code, calls) \
                 VALUES (?, ?, ?, ?, ?, 1) ON DUPLICATE KEY UPDATE calls = calls + 1",
                &[
                    Some(run.clone()),
                    Some(key.verb.clone()),
                    Some(outcome.into()),
                    Some(fix_by.into()),
                    Some(code.into()),
                ],
            )
            .await;
        }
    }

    /// Characters served to the run on `day`.
    pub async fn served(&self, card: &str, chars: u64, day: Date) {
        self.run_sql(
            "UPDATE session SET served_chars = served_chars + ? WHERE id = ?",
            &[Some(chars.to_string()), Some(card.into())],
        )
        .await;
        if chars > 0 {
            self.run_sql(
                "INSERT INTO served_day (session, day, chars) VALUES (?, ?, ?) \
                 ON DUPLICATE KEY UPDATE chars = chars + ?",
                &[
                    Some(card.into()),
                    Some(day.to_string()),
                    Some(chars.to_string()),
                    Some(chars.to_string()),
                ],
            )
            .await;
        }
    }

    /// The run's served total set back to nothing, with the record of what it held.
    pub async fn reset_served(&self, card: &str) {
        let total: i64 = sqlx::query_scalar("SELECT served_chars FROM session WHERE id = ?")
            .bind(card)
            .fetch_one(&self.pool)
            .await
            .expect("the run");
        self.run_sql(
            "UPDATE session SET served_chars = 0 WHERE id = ?",
            &[Some(card.into())],
        )
        .await;
        self.change(
            card,
            ChangeKind::ServedReset,
            Some(total.max(0).to_string()),
        )
        .await;
    }
}
