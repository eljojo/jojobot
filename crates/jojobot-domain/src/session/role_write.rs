//! The keys a claim or a release of a role writes together.

use std::collections::BTreeMap;

use jiff::Timestamp;

use super::{ROLE_CLAIMED_AT, ROLE_HOLDER};
use crate::memory::FactPatch;

/// A role's pointer to the agent hosting its holder.
pub const ROLE_AGENT: &str = "agent";

/// The two writes to a role's binding and lease. A renewal is neither: it writes no key (rule 743).
pub enum RoleWrite<'a> {
    /// Take the role with the agent the call names. A call that names none
    /// takes the agent the claiming run recorded at its boot, and a run that
    /// recorded none writes blank: the role names its holder's own agent or
    /// none (rule 788). It never takes the previous holder's agent.
    Claim {
        claimant: &'a str,
        now: Timestamp,
        agent: Option<&'a str>,
        runs_agent: Option<&'a str>,
    },
    /// Give up the holder and its agent together.
    Release { claimant: &'a str },
}

impl RoleWrite<'_> {
    /// The whole binding change, applied under the store's lease check. A blank agent wins over
    /// one written on a different claim.
    pub fn patch(&self) -> FactPatch {
        let (claimant, holder, moment, agent) = match *self {
            Self::Claim {
                claimant,
                now,
                agent,
                runs_agent,
            } => (
                claimant,
                claimant,
                now,
                agent.or(runs_agent).unwrap_or_default(),
            ),
            Self::Release { claimant } => (claimant, "", Timestamp::UNIX_EPOCH, ""),
        };
        let fields = BTreeMap::from([
            (ROLE_CLAIMED_AT.to_string(), moment.to_string()),
            (ROLE_HOLDER.to_string(), holder.to_string()),
            (ROLE_AGENT.to_string(), agent.to_string()),
        ]);
        FactPatch {
            derived: fields.keys().cloned().collect(),
            fields,
            released_by: matches!(self, Self::Release { .. }).then(|| claimant.to_string()),
            session: Some(claimant.to_string()),
            ..FactPatch::default()
        }
    }
}

#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use super::*;

    #[cfg_attr(test, test)]
    pub fn p1_role_pointer_value_table() {
        let now = Timestamp::UNIX_EPOCH;
        let rows = [
            (
                RoleWrite::Claim {
                    claimant: "gamma",
                    now,
                    agent: Some("gamma-agent"),
                    runs_agent: None,
                },
                Some("gamma-agent"),
                Vec::<String>::new(),
                Some("gamma"),
            ),
            (
                RoleWrite::Claim {
                    claimant: "gamma",
                    now,
                    agent: None,
                    runs_agent: None,
                },
                Some(""),
                vec![],
                Some("gamma"),
            ),
            (
                RoleWrite::Claim {
                    claimant: "gamma",
                    now,
                    agent: None,
                    runs_agent: Some("gamma-boot-agent"),
                },
                Some("gamma-boot-agent"),
                vec![],
                Some("gamma"),
            ),
            (
                RoleWrite::Claim {
                    claimant: "gamma",
                    now,
                    agent: Some("gamma-agent"),
                    runs_agent: Some("gamma-boot-agent"),
                },
                Some("gamma-agent"),
                vec![],
                Some("gamma"),
            ),
            (
                RoleWrite::Release { claimant: "gamma" },
                Some(""),
                vec![],
                Some(""),
            ),
        ];
        let mut failures = Vec::new();
        for (row, (write, agent, clear, holder)) in rows.into_iter().enumerate() {
            let patch = write.patch();
            if patch.fields.get(ROLE_AGENT).map(String::as_str) != agent
                || patch.fields.get(ROLE_HOLDER).map(String::as_str) != holder
                || patch.clear_fields != clear
            {
                failures.push(format!("row {row}: {patch:?}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
