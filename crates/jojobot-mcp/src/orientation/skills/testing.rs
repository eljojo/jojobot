//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

/// **Skills for the cases that watch a scope**, which no shipped skill has: one
/// for every bot and one for `bot:gamma` alone, the second covering a project
/// write so its offer can be watched.
pub(crate) const PROBES: &[Skill] = &[
    Skill {
        name: "probe-for-everyone",
        when_to_use: "Probe line for every bot.",
        body: "PROBE BODY FOR EVERYONE",
        covers: &[],
        for_bots: &[],
    },
    Skill {
        name: "probe-for-gamma",
        when_to_use: "Probe line for one bot.",
        body: "PROBE BODY FOR GAMMA",
        covers: &[(Act::ProjectWrite, PROBE_OFFER)],
        for_bots: &["bot:gamma"],
    },
];

/// The line the scoped probe skill's act offers.
pub(crate) const PROBE_OFFER: &str = "Probe offer: read the \"probe-for-gamma\" skill.";
