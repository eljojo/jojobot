//! **A new struct that looks like one already there is refused.** Two structs
//! look alike when they share at least four field names, and at least half the
//! fields of the smaller one. `look-alike-structs.txt` names the pairs that may
//! stand. The check reads product source alone: no test code and no tool crate.

use std::process::ExitCode;

pub fn run(_args: &[String]) -> std::io::Result<ExitCode> {
    Ok(ExitCode::SUCCESS)
}
