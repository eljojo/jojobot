//! The watcher that stops its job as failed when a sibling job has failed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod support;

/// One job as the forge lists it, in the shape its jobs endpoint answered.
fn job(id: u32, attempt: u32, name: &str, status: &str) -> String {
    format!(
        "{{\"id\":{id},\"run_id\":1630,\"attempt\":{attempt},\"handle\":\"31a008c8\",\
         \"repo_id\":1,\"owner_id\":1,\"name\":\"{name}\",\"needs\":null,\
         \"runs_on\":[\"nix\"],\"task_id\":{},\"status\":\"{status}\"}}",
        id + 4000
    )
}

/// Run the watcher in job `rooms` over `jobs` and a command that lasts three
/// polls. Returns the posts the fake forge received (none are expected), what the
/// command printed, what the watcher said on stderr, and the exit code.
fn watched(tag: &str, jobs: &[String], command: &str) -> (String, String, String, i32) {
    watched_with_tasks(tag, jobs, None, command)
}

/// One task as the forge's tasks endpoint lists it: a flat object per job, with the
/// moment the job last changed.
fn task(run_number: u32, name: &str, status: &str, updated_at: &str) -> String {
    format!(
        "{{\"id\":{},\"name\":\"{name}\",\"run_number\":{run_number},\
         \"status\":\"{status}\",\"updated_at\":\"{updated_at}\"}}",
        run_number + 20000
    )
}

/// [`watched`], with the answer of the tasks endpoint. `None` answers what the jobs
/// endpoint answers, which holds no task of this run, as a forge that cannot be read
/// does.
fn watched_with_tasks(
    tag: &str,
    jobs: &[String],
    tasks: Option<&[String]>,
    command: &str,
) -> (String, String, String, i32) {
    let dir: PathBuf = std::env::temp_dir().join(format!("stop-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("bin")).unwrap();
    fs::write(dir.join("jobs.json"), format!("[{}]", jobs.join(","))).unwrap();
    match tasks {
        Some(tasks) => fs::write(
            dir.join("tasks.json"),
            format!("{{\"workflow_runs\":[{}]}}", tasks.join(",")),
        )
        .unwrap(),
        None => fs::copy(dir.join("jobs.json"), dir.join("tasks.json"))
            .map(drop)
            .unwrap(),
    }
    support::write_executable(
        &dir.join("bin/curl"),
        &format!(
            "#!/bin/sh\ncase \" $* \" in\n  *\" -X POST \"*) echo \"$*\" >> {0}/posts; sed 's/^/stdin: /' >> {0}/posts ;;\n  *actions/tasks*) cat {0}/tasks.json ;;\n  *) cat {0}/jobs.json ;;\nesac\n",
            dir.display()
        ),
    );
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/stop-with-siblings");
    let path = format!(
        "{}:{}",
        dir.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    let out = support::output_fenced(
        Command::new(tool)
            .args(["sh", "-c", command])
            .env("PATH", path)
            .env("TOKEN", "the-job-token")
            .env("GITHUB_API_URL", "http://forge.invalid/api/v1")
            .env("GITHUB_REPOSITORY", "homer/jojobot")
            .env("GITHUB_RUN_ID", "1630")
            .env("GITHUB_RUN_NUMBER", "1630")
            .env("GITHUB_JOB", "rooms")
            .env("STOP_POLL_SECONDS", "1"),
    )
    .unwrap();
    // A watcher that outlived the job would post within a poll of its end.
    std::thread::sleep(std::time::Duration::from_secs(2));
    let posts = fs::read_to_string(dir.join("posts")).unwrap_or_default();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    (posts, said, stderr, out.status.code().unwrap_or(-1))
}

#[test]
fn watcher_stops_its_job_as_failed_on_a_failed_sibling_and_cancels_nothing() {
    let jobs = [
        job(3209, 1, "report", "failure"),
        job(3210, 1, "rooms", "running"),
    ];
    let (posts, said, stderr, code) = watched("fresh", &jobs, "sleep 3; echo token=${TOKEN-unset}");
    assert_eq!(posts, "", "the run was cancelled: {posts:?}");
    assert_eq!(code, 75, "a stopped job ends with its own code: {stderr:?}");
    assert!(
        stderr.contains("stopped: report failed first; this job has no verdict of its own"),
        "the line does not name the sibling that failed first: {stderr:?}"
    );
    assert!(
        !said.contains("token="),
        "the command was not stopped before it finished: {said:?}"
    );
}

#[test]
fn watcher_names_the_first_failed_sibling_and_the_command_never_sees_the_token() {
    let jobs = [
        job(3208, 1, "check", "failure"),
        job(3209, 1, "report", "failure"),
        job(3210, 1, "rooms", "running"),
    ];
    let (_, _, stderr, code) = watched("first", &jobs, "sleep 3");
    assert_eq!(code, 75, "{stderr:?}");
    assert!(stderr.contains("stopped: check failed first"), "{stderr:?}");

    // No sibling has failed, so the command finishes with its own status.
    let jobs = [
        job(3209, 1, "report", "running"),
        job(3210, 1, "rooms", "running"),
    ];
    let (posts, said, stderr, code) = watched("quiet", &jobs, "echo token=${TOKEN-unset}; exit 3");
    assert_eq!(posts, "");
    assert!(
        said.contains("token=unset"),
        "the command saw the token: {said:?}"
    );
    assert_eq!(code, 3, "the command's own status is the job's: {stderr:?}");
}

#[test]
fn watcher_ignores_a_failure_an_earlier_attempt_left() {
    // A re-run of rooms alone: the forge resets rooms (attempt 2) and leaves
    // check, which failed in attempt 1, as it was.
    let jobs = [
        job(3209, 1, "check", "failure"),
        job(3210, 2, "rooms", "running"),
    ];
    let (posts, _, _, code) = watched("stale", &jobs, "sleep 3");
    assert_eq!(posts, "", "a stale failure cancelled the re-run: {posts:?}");
    assert_eq!(code, 0, "a stale failure stopped the re-run");
}

#[test]
fn watcher_ignores_its_own_jobs_failure() {
    let jobs = [job(3210, 1, "rooms", "failure")];
    let (posts, _, _, code) = watched("own", &jobs, "sleep 3");
    assert_eq!(
        posts, "",
        "a job cancelled the run for its own failure: {posts:?}"
    );
    assert_eq!(code, 0, "a job stopped itself for its own failure");
}

/// **A red own-crates job stops no sibling.** It runs a branch's touched crates
/// only, and the sibling that runs the whole report must still give its verdict
/// when own-crates is red. Memory is also independent. **Paired**: the same red
/// under `report` stops the job, as the first case above shows.
#[test]
fn watcher_does_not_stop_its_job_for_a_failed_own_crates_job() {
    for name in ["own-crates", "memory"] {
        let jobs = [
            job(3209, 1, name, "failure"),
            job(3210, 1, "rooms", "running"),
        ];
        let (posts, _, stderr, code) = watched(name, &jobs, "sleep 3");
        assert_eq!(posts, "", "the run was cancelled: {posts:?}");
        assert_eq!(
            code, 0,
            "a red {name} job stopped its sibling: {stderr:?}"
        );
    }
}

/// **A stop reaches what the command started, not only the command.** The wrapped
/// step is `make` under `nix develop`, so the process the watcher knows is far from
/// the test binaries that hold the step's output open. Here the command starts a
/// grandchild that sleeps well past the test and holds the output pipe; the job
/// must end at the stop and not when the grandchild does. **Paired**: the stop
/// itself is the first case above, with no grandchild.
#[test]
fn watcher_stops_the_grandchildren_of_the_command_too() {
    let jobs = [
        job(3209, 1, "report", "failure"),
        job(3210, 1, "rooms", "running"),
    ];
    let began = std::time::Instant::now();
    let (posts, _, stderr, code) = watched("group", &jobs, "sleep 40 & wait");
    assert_eq!(posts, "");
    assert_eq!(code, 75, "{stderr:?}");
    assert!(
        began.elapsed() < std::time::Duration::from_secs(20),
        "the job lasted until its grandchild ended: {:?}",
        began.elapsed()
    );
}

#[test]
fn watcher_dies_with_a_terminated_job() {
    // A sibling has failed, so a watcher left alive would cancel within a poll.
    let jobs = [
        job(3209, 1, "report", "failure"),
        job(3210, 1, "rooms", "running"),
    ];
    let (posts, _, _, code) = watched("term", &jobs, "kill -TERM $PPID; sleep 5");
    assert_eq!(posts, "", "the watcher outlived the job: {posts:?}");
    assert_eq!(code, 143, "a terminated job ends with the signal's status");
}

/// **A job the watcher stopped reads failed, and a later stopper does not name it.**
/// The watcher runs in `rooms`. The jobs endpoint lists `check` first, but `check` only
/// ended because `report` failed before it; the tasks endpoint says when each ended. The
/// job here names `report`, the root. **Paired**: when the tasks endpoint cannot say, the
/// first failed job the jobs endpoint lists is named, as it was.
#[test]
fn watcher_names_the_job_that_failed_first_and_not_one_that_was_only_stopped() {
    let jobs = [
        job(3208, 1, "check", "failure"),
        job(3209, 1, "report", "failure"),
        job(3210, 1, "rooms", "running"),
    ];
    let tasks = [
        task(1630, "check", "failure", "2026-11-25T12:41:30-05:00"),
        task(1630, "report", "failure", "2026-11-25T12:41:10-05:00"),
        task(1630, "rooms", "running", "2026-11-25T12:41:31-05:00"),
        // The same names in another run say nothing about this one.
        task(1629, "check", "failure", "2026-11-25T11:00:00-05:00"),
    ];
    let (posts, _, stderr, code) = watched_with_tasks("root", &jobs, Some(&tasks), "sleep 3");
    assert_eq!(posts, "", "the run was cancelled: {posts:?}");
    assert_eq!(code, 75, "{stderr:?}");
    assert!(
        stderr.contains("stopped: report failed first"),
        "a job that was only stopped was named: {stderr:?}"
    );

    let (_, _, stderr, code) = watched("unreadable", &jobs, "sleep 3");
    assert_eq!(code, 75, "{stderr:?}");
    assert!(
        stderr.contains("stopped: check failed first"),
        "without task times the first listed failure is named: {stderr:?}"
    );
}

/// **Two jobs that ended in the same second are named in the order the jobs endpoint
/// lists them**, not in the order of their names. `report` is listed before `check`.
#[test]
fn watcher_breaks_a_tie_of_task_times_by_the_order_of_the_jobs_list() {
    let jobs = [
        job(3208, 1, "report", "failure"),
        job(3209, 1, "check", "failure"),
        job(3210, 1, "rooms", "running"),
    ];
    let tasks = [
        task(1630, "report", "failure", "2026-11-25T12:41:10-05:00"),
        task(1630, "check", "failure", "2026-11-25T12:41:10-05:00"),
        task(1630, "rooms", "running", "2026-11-25T12:41:31-05:00"),
    ];
    let (_, _, stderr, code) = watched_with_tasks("tie", &jobs, Some(&tasks), "sleep 3");
    assert_eq!(code, 75, "{stderr:?}");
    assert!(
        stderr.contains("stopped: report failed first"),
        "a tie was broken by the job's name, not by the list: {stderr:?}"
    );
}

/// **Times are compared as moments, not as text.** `check` ended at 12:00 in a zone five
/// hours behind, which is 17:00 UTC; `report` ended at 16:01 UTC, an hour earlier. Text
/// order puts `check` first.
#[test]
fn watcher_orders_task_times_across_offsets_as_moments() {
    let jobs = [
        job(3208, 1, "check", "failure"),
        job(3209, 1, "report", "failure"),
        job(3210, 1, "rooms", "running"),
    ];
    let tasks = [
        task(1630, "check", "failure", "2026-11-25T12:00:00-05:00"),
        task(1630, "report", "failure", "2026-11-25T16:01:00Z"),
        task(1630, "rooms", "running", "2026-11-25T17:30:00Z"),
    ];
    let (_, _, stderr, code) = watched_with_tasks("offsets", &jobs, Some(&tasks), "sleep 3");
    assert_eq!(code, 75, "{stderr:?}");
    assert!(
        stderr.contains("stopped: report failed first"),
        "the later moment was named because its text sorts first: {stderr:?}"
    );
}
