//! The session lookup shared by the heartbeat and migration seeders.

/// **One run per sid, so a write comes back once.** A sid is unique only among
/// the runs that are active, so a wrapped run and a later one can share it, and a
/// join by sid alone would return the write once for each. The run that answers
/// is the active one, else the latest to start, else the lowest id. The table is
/// grouped once for the whole read, where a join by sid with no index on it
/// would scan the runs for every key write.
pub(super) const RUN_BOTS: &str = "SELECT sid, SUBSTRING_INDEX(GROUP_CONCAT(bot \
         ORDER BY (state = 'active') DESC, started_at DESC, id ASC SEPARATOR ' '), ' ', 1) AS bot \
         FROM session WHERE sid IS NOT NULL GROUP BY sid";

#[cfg(any(test, feature = "testing"))]
pub(super) use super::seed_write_origin::{ORIGIN_COLUMNS, origin_joins, origin_of};
