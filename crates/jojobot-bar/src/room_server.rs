//! Tests that grade a room need the binary carrying its compiled grader route.

use super::*;

pub(super) fn for_tests(log: &Path, cargo: &str, harness: bool) -> std::io::Result<(bool, String)> {
    let built = run_phase(
        log,
        "cargo build --workspace --locked",
        cargo,
        &["build", "--workspace", "--locked"],
    )?;
    if built.0 && harness {
        build(log, cargo)
    } else {
        Ok(built)
    }
}

/// **The packages a run tests, built and nothing else.** The harness build is
/// added when the server package or the exercise crate is among them.
pub(super) fn for_selected(
    log: &Path,
    cargo: &str,
    selected: &std::collections::BTreeSet<String>,
) -> std::io::Result<(bool, String)> {
    let mut args = vec!["build", "--locked"];
    for name in selected {
        args.extend(["-p", name.as_str()]);
    }
    let built = run_phase(log, "cargo build --locked -p <selected>", cargo, &args)?;
    // The exercise crate's cases start the `jojobot` binary and do not depend on
    // it, so selecting the crate builds the server too.
    if built.0 && (selected.contains("jojobot") || selected.contains("jojobot-exercise")) {
        if !selected.contains("jojobot") {
            args.extend(["-p", "jojobot"]);
        }
        args.push("--features=jojobot/room-harness");
        run_phase(
            log,
            "cargo build --locked -p <selected> --features=jojobot/room-harness",
            cargo,
            &args,
        )
    } else {
        Ok(built)
    }
}

pub(super) fn build(log: &Path, cargo: &str) -> std::io::Result<(bool, String)> {
    run_phase(
        log,
        "cargo build --workspace --locked --features=jojobot/room-harness",
        cargo,
        &[
            "build",
            "--workspace",
            "--locked",
            "--features=jojobot/room-harness",
        ],
    )
}

pub(super) fn bundle(
    log: &Path,
    cargo: &str,
    summary: &mut Summary,
) -> std::io::Result<Option<ExitCode>> {
    // Compiling the ordinary test lane can replace the profile's binary with
    // the default build. Select the room binary last, just before archiving.
    let (ok, _) = build(log, cargo)?;
    if ok {
        summary.phase_ok("harness-server", "compiled");
        Ok(None)
    } else {
        summary.phase_failed("harness-server", "see log");
        finish_bundle(summary, log);
        Ok(Some(ExitCode::FAILURE))
    }
}
