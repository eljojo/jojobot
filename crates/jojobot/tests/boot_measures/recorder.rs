use super::*;

/// How long a closed log waits for the process to be gone before the failure
/// calls it running. Only a failure reaches it.
const EXIT_GRACE: Duration = Duration::from_secs(10);

/// An early recorder exit exposes the child status and keeps its stderr after cleanup.
#[test]
fn early_recorder_exit_reports_status_and_stderr() {
    use std::os::unix::fs::PermissionsExt;
    for fails in [true, false] {
        let state = Scratch::new("recorder-alpha");
        let binary = state.0.join("recorder");
        let script = if fails {
            "#!/bin/sh\ni=0; while [ $i -lt 90 ]; do echo progress-$i >&2; i=$((i + 1)); done\necho recorder-alpha >&2\nexit 42\n"
        } else {
            "#!/bin/sh\necho 'serving http://127.0.0.1:1'\n"
        };
        std::fs::write(&binary, script).unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut running = spawn_binary(state, binary.to_str().unwrap(), 0, 0);
        let artifact = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/bar/boot-server-{}.stderr.log",
            running.pid
        ));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            running.wait_for_line("serving http://");
        }));
        drop(running);
        if fails {
            let panic = result.expect_err("the recorder exited before serving");
            let message = panic.downcast_ref::<String>().expect("a diagnostic");
            assert!(message.contains("exit status: 42"), "{message}");
            assert!(message.contains("recorder-alpha"), "{message}");
            assert!(!message.contains("progress-0\n"), "{message}");
            assert!(
                message.contains(&artifact.display().to_string()),
                "{message}"
            );
            let kept = std::fs::read_to_string(&artifact).expect("stderr survives Scratch cleanup");
            assert!(kept.starts_with("progress-0\n"), "{kept}");
            assert!(kept.ends_with("recorder-alpha\n"), "{kept}");
            std::fs::remove_file(artifact).unwrap();
        } else {
            assert!(result.is_ok(), "a ready recorder was refused");
            assert!(
                !artifact.exists(),
                "a healthy child left a failure artifact"
            );
        }
    }
}

/// **A recorder whose log closes before it is gone is reported by how it
/// exits.** The stand-in closes its standard output a second before it exits, so
/// the failure is built while the process is still there.
#[test]
fn early_recorder_exit_after_its_log_closes_reports_the_status() {
    use std::os::unix::fs::PermissionsExt;
    let state = Scratch::new("recorder-beta");
    let binary = state.0.join("recorder");
    let script = "#!/bin/sh\necho recorder-beta >&2\nexec >&-\nsleep 1\nexit 42\n";
    std::fs::write(&binary, script).unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut running = spawn_binary(state, binary.to_str().unwrap(), 0, 0);
    let artifact = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/bar/boot-server-{}.stderr.log",
        running.pid
    ));
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        running.wait_for_line("serving http://");
    }))
    .expect_err("the recorder exited before serving");
    drop(running);
    let message = panic.downcast_ref::<String>().expect("a diagnostic");
    assert!(message.contains("exit status: 42"), "{message}");
    std::fs::remove_file(artifact).unwrap();
}

impl Running {
    pub(super) fn startup_failure(
        &mut self,
        needle: &str,
        error: mpsc::RecvTimeoutError,
    ) -> String {
        // The log closes when the process closes its standard output, which can
        // come before the process is gone. So a closed log waits for the exit;
        // a server that said nothing is read once.
        let deadline = Instant::now()
            + match error {
                mpsc::RecvTimeoutError::Disconnected => EXIT_GRACE,
                mpsc::RecvTimeoutError::Timeout => Duration::ZERO,
            };
        let child = self
            .child
            .as_mut()
            .expect("the child has not been collected");
        let status = loop {
            match child.try_wait().expect("read the server's exit status") {
                Some(status) => break status.to_string(),
                None if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                None => break "still running".to_string(),
            }
        };
        // Scratch is removed during unwinding; the job must keep the full stderr.
        let artifact = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../target/bar/boot-server-{}.stderr.log",
            self.pid
        ));
        std::fs::create_dir_all(artifact.parent().expect("the artifact directory"))
            .expect("create the failure log directory");
        std::fs::copy(self.state.0.join("server.stderr"), &artifact)
            .expect("keep the server's stderr");
        let stderr = std::fs::read(&artifact).expect("read the kept stderr");
        let text = String::from_utf8_lossy(&stderr);
        let lines: Vec<_> = text.lines().collect();
        let tail = lines[lines.len().saturating_sub(80)..].join("\n");
        format!(
            "{error}: the server never said {needle:?}. Child status: {status}.\n\
             What it said (last 80 lines):\n{}\nStderr: {} (last 80 lines):\n{tail}",
            self.seen[self.seen.len().saturating_sub(80)..].join("\n"),
            artifact.display()
        )
    }
}

/// **The recorder's server starts when any port picked for it is taken.** A port
/// picked before the spawn is free for others until the server binds it. The
/// stand-in refuses such a port in the server's own words.
#[test]
fn the_recorder_starts_when_a_picked_port_is_taken() {
    use std::os::unix::fs::PermissionsExt;
    let state = Scratch::new("recorder-gamma");
    let binary = state.0.join("recorder");
    let script = "#!/bin/sh\n\
        case \"$JOJOBOT_BIND\" in\n\
        *:0) echo 'serving http://127.0.0.1:1/mcp' ;;\n\
        *) printf 'Error: binding %s\\n\\nCaused by:\\n    Address already in use (os error 98)\\n' \
        \"$JOJOBOT_BIND\" >&2; exit 1 ;;\n\
        esac\n";
    std::fs::write(&binary, script).unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    recording_from(state, binary.to_str().unwrap()).wait_for_line("serving http://");
}
