//! A narrow summary names the log that holds the probe's panic.

mod support;

use std::{fs, path::Path, process::Command};

#[test]
fn sabotage_probe_keeps_qualified_statements_and_skips_type_positions() {
    let root = std::env::temp_dir().join(jojobot_bar::scratch::name("sabotage-qualified"));
    fs::create_dir_all(&root).unwrap();
    let target = root.join("alpha.rs");
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/sabotage");
    let mut failures = Vec::new();
    for (source, old, new, verdict) in [
        (
            "#[test]\nfn alpha() {\n    {\n        //! Alpha.\n        std::mem::drop(1);\n    }\n}\n",
            "{\n        //! Alpha.\n        std::mem::drop(1);\n    }",
            "{\n        //! Alpha.\n        std::mem::drop(2);\n    }",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "#[test]\nfn alpha() {\n    {\n        /*! Alpha. */\n        std::mem::drop(1);\n    }\n}\n",
            "{\n        /*! Alpha. */\n        std::mem::drop(1);\n    }",
            "{\n        /*! Alpha. */\n        std::mem::drop(2);\n    }",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "macro_rules! alpha {\n    ($name:ident, $value:expr) => {\n        let $name = $value;\n    };\n}\n#[test]\nfn gamma() {\n    alpha! { beta, 1 }\n    std::mem::drop(beta);\n}\n",
            "alpha! { beta, 1 }",
            "alpha! { beta, 2 }",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "macro_rules! alpha {\n    ($name:ident, $value:expr) => {\n        let $name = $value;\n    };\n}\n#[test]\nfn gamma() {\n    alpha!(beta, 1);\n    std::mem::drop(beta);\n}\n",
            "alpha!(beta, 1);",
            "alpha!(beta, 2);",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "macro_rules! alpha {\n    ($name:ident, $value:expr) => {\n        let $name = $value;\n    };\n}\n#[test]\nfn gamma() {\n    alpha![beta, 1];\n    std::mem::drop(beta);\n}\n",
            "alpha![beta, 1];",
            "alpha![beta, 2];",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "macro_rules! alpha {\n    ($name:ident, $value:expr) => {\n        let $name = $value;\n    };\n}\nfn delta() {\n    alpha! { beta, 1 }\n    std::mem::drop(beta);\n}\n#[test]\nfn gamma() {}\n",
            "alpha! { beta, 1 }",
            "alpha! { beta, 2 }",
            "SABOTAGE PROBE: BLIND",
        ),
        (
            "#[test]\nfn alpha() {\n    #[cfg(any())]\n    std::mem::drop(1);\n}\n",
            "#[cfg(any())]\n    std::mem::drop(1);",
            "#[cfg(any())]\n    std::mem::drop(2);",
            "SABOTAGE PROBE: BLIND",
        ),
        (
            "#[test]\nfn alpha() {\n    #[cfg(any())]\n    let alpha = 41;\n}\n",
            "#[cfg(any())]\n    let alpha = 41;",
            "#[cfg(any())]\n    let alpha = 42;",
            "SABOTAGE PROBE: BLIND",
        ),
        (
            "#[test]\nfn alpha() {\n    #[cfg(any())]\n    {\n        std::mem::drop(1);\n    }\n}\n",
            "#[cfg(any())]\n    {\n        std::mem::drop(1);\n    }",
            "#[cfg(any())]\n    {\n        std::mem::drop(2);\n    }",
            "SABOTAGE PROBE: BLIND",
        ),
        (
            "#[test]\nfn alpha() {\n    {\n        #![allow(unused_variables)]\n        std::mem::drop(1);\n    }\n}\n",
            "{\n        #![allow(unused_variables)]\n        std::mem::drop(1);\n    }",
            "{\n        #![allow(unused_variables)]\n        std::mem::drop(2);\n    }",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "trait Alpha {\n    async fn alpha();\n}\n#[test]\nfn beta() {}\n",
            "async fn alpha();",
            "async fn beta();",
            "SABOTAGE PROBE SKIPPED:",
        ),
        (
            "trait Alpha {\n    unsafe fn alpha();\n}\n#[test]\nfn beta() {}\n",
            "unsafe fn alpha();",
            "unsafe fn beta();",
            "SABOTAGE PROBE SKIPPED:",
        ),
        (
            "#[test]\nfn alpha() {\n    std::println! { \"alpha\" }\n}\n",
            "std::println! { \"alpha\" }",
            "std::println! { \"beta\" }",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "fn beta() {\n    std::println! { \"alpha\" }\n}\n#[test]\nfn alpha() {}\n",
            "std::println! { \"alpha\" }",
            "std::println! { \"beta\" }",
            "SABOTAGE PROBE: BLIND",
        ),
        (
            "#[test]\nfn alpha() {\n    let alpha = 41;\n    std::mem::drop(alpha);\n}\n",
            "let alpha = 41;\n",
            "let alpha = 42;\n",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "#[test]\nfn alpha() {\n    let alpha /* = */ = 41;\n    std::mem::drop(alpha);\n}\n",
            "let alpha /* = */ = 41;",
            "let alpha /* = */ = 42;",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "#[test]\nfn alpha() {\n    let alpha = {\n        std::mem::drop(1);\n        41\n    };\n    std::mem::drop(alpha);\n}\n",
            "let alpha = {\n        std::mem::drop(1);\n        41\n    };",
            "let alpha = {\n        std::mem::drop(1);\n        42\n    };",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "#[test]\nfn alpha() {\n    std::mem::drop::<u8>(1);\n}\n",
            "std::mem::drop::<u8>(1);",
            "std::mem::drop::<u8>(2);",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "#[test]\nfn alpha() {\n    {\n        std::mem::drop(1);\n    }\n}\n",
            "{\n        std::mem::drop(1);\n    }",
            "{\n        std::mem::drop(2);\n    }",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "fn beta() {\n    {\n        panic!(\"alpha\");\n    }\n}\n#[test]\nfn alpha() {}\n",
            "{\n        panic!(\"alpha\");\n    }",
            "{\n        panic!(\"beta\");\n    }",
            "SABOTAGE PROBE: BLIND",
        ),
        (
            "#[test]\nfn alpha() {\n    let _ = match Some(1) {\n        Some(alpha) => alpha,\n        _ => 0,\n    };\n}\n",
            "Some(alpha) => alpha,",
            "Some(alpha) => alpha + 1,",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "#[test]\nfn alpha() {\n    let _ = match 1 {\n        1 | 2 => 41,\n        _ => 0,\n    };\n}\n",
            "1 | 2 => 41,",
            "1 | 2 => 42,",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "#[test]\nfn alpha() {\n    let _ = match Some(1) {\n        Some(alpha) if alpha > 0 => alpha,\n        _ => 0,\n    };\n}\n",
            "Some(alpha) if alpha > 0 => alpha,",
            "Some(alpha) if alpha > 0 => alpha + 1,",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "enum ImportedState { Read }\nenum Stored { New, Read }\n#[test]\nfn alpha() {\n    let _state = match ImportedState::Read {\n        ImportedState::Read => Stored::Read,\n    };\n}\n",
            "ImportedState::Read => Stored::Read,",
            "ImportedState::Read => Stored::New,",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "#[test]\nfn alpha() {\n    std::mem::drop(1);\n}\n",
            "std::mem::drop(1);",
            "std::mem::drop(2);",
            "SABOTAGE PROBE: DEPENDED ON",
        ),
        (
            "fn beta() {\n    std::mem::drop(1);\n}\n#[test]\nfn alpha() {}\n",
            "std::mem::drop(1);",
            "std::mem::drop(2);",
            "SABOTAGE PROBE: BLIND",
        ),
        (
            "fn beta(_: std::path::PathBuf) {}\n#[test]\nfn alpha() {}\n",
            "std::path::PathBuf",
            "String",
            "SABOTAGE PROBE SKIPPED:",
        ),
        (
            "#[test]\nfn alpha() {\n    std::mem::drop(1);\n}\n",
            "mem::drop",
            "mem::forget",
            "SABOTAGE PROBE SKIPPED:",
        ),
    ] {
        fs::write(&target, source).unwrap();
        let formatted = support::output_fenced(
            Command::new("rustfmt")
                .args(["--edition", "2024"])
                .arg(&target),
        )
        .unwrap();
        assert!(formatted.status.success(), "{formatted:?}");
        let source = fs::read_to_string(&target).unwrap();
        let ran = support::output_fenced(
            Command::new(&tool)
                .current_dir(&root)
                .env("SABOTAGE_STATE_DIR", root.join("state"))
                .args([target.to_str().unwrap(), old, new, "--"])
                .args([
                    "python3",
                    "-c",
                    r#"
import pathlib, subprocess, sys
source = pathlib.Path(sys.argv[1])
binary = source.with_suffix('')
formatted = subprocess.run(['rustfmt', '--edition', '2024', '--check', str(source)])
if formatted.returncode:
    sys.exit(formatted.returncode)
compiled = subprocess.run(['rustc', '--edition=2024', '--test', str(source), '-o', str(binary)])
if compiled.returncode:
    sys.exit(compiled.returncode)
sys.exit(subprocess.run([str(binary), '--nocapture']).returncode)
"#,
                ])
                .arg(&target),
        )
        .unwrap();
        let said = format!(
            "{}\n{}",
            String::from_utf8_lossy(&ran.stdout),
            String::from_utf8_lossy(&ran.stderr)
        );
        if !ran.status.success() || !said.contains("VERDICT GREEN") || !said.contains(verdict) {
            failures.push(format!("{old}: wanted {verdict}\n{said}"));
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), source);
    }
    fs::remove_dir_all(root).unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn sabotage_probe_reads_its_named_log_and_keeps_unmeasured_runs_unmeasured() {
    let root = std::env::temp_dir().join(format!("sabotage-probe-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let target = root.join("alpha.rs");
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/sabotage");
    let escaped = r#"Output { status: ExitStatus(unix_wait_status(25856)), stdout: "", stderr: "\nthread 'main' (2523820) panicked at crates/jojobot-bar/src/plan.rs:93:53:\nSABOTAGE-PROBE-REACHED-THIS-SITE\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n" }"#;
    let absent = escaped.replace("SABOTAGE-PROBE-REACHED-THIS-SITE", "no marker");
    let source = format!("123 | {escaped}");
    let prefixed = std::panic::catch_unwind(|| assert_eq!(escaped, "", "{escaped}"))
        .unwrap_err()
        .downcast::<String>()
        .unwrap();
    let prefixed_source = format!("123 | {prefixed}");
    for (body, kept, verdict) in [
        ("SABOTAGE-PROBE-REACHED-THIS-SITE\n", true, "DEPENDED ON"),
        ("build stopped\n", true, "NOT MEASURED"),
        ("SABOTAGE-PROBE-REACHED-THIS-SITE\n", false, "DEPENDED ON"),
        (escaped, true, "DEPENDED ON"),
        (escaped, false, "DEPENDED ON"),
        (prefixed.as_str(), true, "DEPENDED ON"),
        (prefixed.as_str(), false, "DEPENDED ON"),
        (prefixed_source.as_str(), true, "NOT MEASURED"),
        (absent.as_str(), true, "NOT MEASURED"),
        (source.as_str(), true, "NOT MEASURED"),
    ] {
        fs::write(&target, "let alpha = 1;\n").unwrap();
        let ran = support::output_fenced(
            Command::new(&tool)
                .current_dir(&root)
                .env("SABOTAGE_STATE_DIR", root.join("state"))
                .args([
                    target.to_str().unwrap(),
                    "let alpha = 1;",
                    "let alpha = 2;",
                    "--",
                ])
                .args([
                    "python3",
                    "-c",
                    r#"
import pathlib, sys
probe = 'panic!' in pathlib.Path(sys.argv[1]).read_text()
said = sys.argv[2] if probe else 'build stopped\n'
if sys.argv[3] == 'true':
    pathlib.Path('narrow alpha.log').write_text(said)
    print('log: narrow alpha.log (1 lines)')
else:
    print(said)
print('test result: FAILED. 0 passed; 1 failed;' if probe else 'test result: ok. 1 passed; 0 failed;')
sys.exit(101 if probe else 0)
"#,
                ])
                .arg(&target)
                .arg(body)
                .arg(kept.to_string()),
        )
        .unwrap();
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(
            ran.status.success(),
            "{said}\n{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        assert!(
            said.contains(&format!("SABOTAGE PROBE: {verdict}")),
            "{said}"
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "let alpha = 1;\n");
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn sabotage_reads_only_the_current_log_before_or_after_a_run_ends() {
    use std::os::unix::process::ExitStatusExt;

    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/sabotage");
    for (stop_at, stopped) in [("", false), ("clippy", false), ("build", true)] {
        let root = std::env::temp_dir().join(jojobot_bar::scratch::name("sabotage-current-log"));
        fs::create_dir_all(&root).unwrap();
        support::loop_repository(&root);
        let cargo = root.join("cargo");
        support::write_loop_cargo(
            &cargo,
            r#"#!/bin/sh
if [ "$1" = "$STOP_AT" ]; then
  kill -TERM "$PPID"
  exit 0
fi
case "$1" in
  test)
    case " $* " in
      *" --list "*)
        case " $* " in *" --ignored "*) ;; *) echo 'alpha::first: test' ;; esac
        exit 0 ;;
    esac
    echo 'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s' ;;
esac
exit 0
"#,
        );
        let log = root.join("target/bar/narrow-jojobot-bar.log");
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        fs::write(&log, "test result: ok. 99 passed; 0 failed;\n").unwrap();
        let ran = support::output_fenced(
            support::bar_in(&root)
                .args(["narrow", "--crate", "jojobot-bar", "--filter", "alpha"])
                .env("CARGO", &cargo)
                .env("STOP_AT", stop_at),
        )
        .unwrap();
        if stop_at.is_empty() {
            assert!(ran.status.success(), "{ran:?}");
        } else {
            assert_eq!(ran.status.signal(), Some(15), "{ran:?}");
        }
        let stdout = String::from_utf8(ran.stdout).unwrap();
        let current = fs::read_to_string(&log).unwrap();
        assert!(!current.contains("99 passed"), "{current}");
        let code = ran.status.code().unwrap_or(143);
        let read = support::output_fenced(
            Command::new("python3")
                .current_dir(&root)
                .args(["-c", r#"
import json, runpy, sys
g = runpy.run_path(sys.argv[1])
said = sys.argv[2]
read = g['bar_logs'](said)
print(json.dumps({'read': read, 'stopped': g['stopped_before_any_test'](int(sys.argv[3]), said + read)}))
"#])
                .arg(&tool)
                .arg(&stdout)
                .arg(code.to_string()),
        )
        .unwrap();
        assert!(read.status.success(), "{read:?}");
        let got: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
        assert_eq!(got["stopped"], stopped, "{stop_at}: {stdout}\n{current}");
        assert_eq!(got["read"], format!("\n{current}"), "{stop_at}: {stdout}");
        fs::remove_dir_all(root).unwrap();
    }
}
