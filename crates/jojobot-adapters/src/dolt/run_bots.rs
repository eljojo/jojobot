//! The session rows that identify a claim writer until sessions use the log.
use super::memory_boot::store;
use jojobot_domain::memory::{EntityId, MemoryError};
use sqlx::AssertSqlSafe;
const RUN_BOTS: &str = "SELECT sid, SUBSTRING_INDEX(GROUP_CONCAT(bot \
         ORDER BY (state = 'active') DESC, started_at DESC, id ASC SEPARATOR ' '), ' ', 1) AS bot \
         FROM session WHERE sid IS NOT NULL GROUP BY sid";
pub(crate) async fn bots_of_the_runs_in(
    pool: &crate::writer::sql::Pool,
    asked: std::collections::BTreeSet<jojobot_domain::log::RunId>,
) -> Result<std::collections::BTreeMap<jojobot_domain::log::RunId, EntityId>, MemoryError> {
    let mut bots = std::collections::BTreeMap::new();
    if asked.is_empty() {
        return Ok(bots);
    }
    let marks = vec!["?"; asked.len()].join(", ");
    let mut asking = sqlx::query_as::<_, (String, String)>(AssertSqlSafe(format!(
        "SELECT sid, bot FROM ({}) r WHERE sid IN ({marks})",
        RUN_BOTS
    )));
    for run in &asked {
        asking = asking.bind(run.0.clone());
    }
    for (sid, bot) in asking.fetch_all(&**pool).await.map_err(store)? {
        bots.insert(jojobot_domain::log::RunId(sid), EntityId(bot));
    }
    Ok(bots)
}
