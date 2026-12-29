//! A sabotage a crash left applied stops the bar of its own checkout.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

mod support;

// A runner's parent can be a cleanup owner; the record names the tool to crash.
const KILL_TOOL: &str = r#"
import os, pathlib, signal
checkout = pathlib.Path.cwd()
state = pathlib.Path(os.environ.get('SABOTAGE_STATE_DIR', checkout/'.sabotage'))
records = [path.read_text().split('\t') for path in state.glob('run-*')]
owners = {int(row[1]) for row in records if row[0] == str(checkout)}
assert len(owners) == 1, f'expected one mutation owner, got {owners}'
os.kill(owners.pop(), signal.SIGKILL)
"#;

/// A checkout with its own copy of the tool, which names the checkout it lives
/// in. Every line shares the state directory `root/state`.
struct Line(PathBuf);

impl Line {
    fn new(tag: &str, root: &Path) -> Self {
        let dir = root.join(tag);
        fs::create_dir_all(dir.join("scripts")).unwrap();
        let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/sabotage");
        fs::copy(tool, dir.join("scripts/sabotage")).unwrap();
        fs::write(dir.join("t.txt"), "before\n").unwrap();
        Self(dir)
    }

    fn run(&self, program: &str, args: &[&str]) -> Command {
        let root = self.0.parent().unwrap();
        let mut cmd = Command::new(program);
        cmd.current_dir(&self.0).args(args).stdin(Stdio::null());
        cmd.env("SABOTAGE_STATE_DIR", root.join("state"));
        cmd.env("BAR_HISTORY_DIR", root.join("history"));
        cmd
    }

    /// Whether the bar got past its gate to its usage line, and what it said.
    fn bar(&self) -> (bool, String) {
        let out = self.run(env!("CARGO_BIN_EXE_jojobot-bar"), &[]);
        let out = support::output_fenced(&mut { out }).unwrap();
        let said = [out.stdout, out.stderr].map(|s| String::from_utf8_lossy(&s).into_owned());
        (said[1].contains("usage: bar"), said.concat())
    }

    fn text(&self) -> String {
        fs::read_to_string(self.0.join("t.txt")).unwrap()
    }

    /// The tool, hard-killed after it mutated the file: a real crash's record,
    /// which is then rewritten field by field by `edit`.
    fn crash(&self, edit: impl FnOnce(&mut Vec<String>)) {
        let then = ["python3", "-c", KILL_TOOL];
        let head = ["scripts/sabotage", "t.txt", "before", "after", "--"];
        let ran =
            support::output_fenced(&mut self.run("python3", &[&head[..], &then].concat())).unwrap();
        assert_eq!(
            ran.status.code(),
            None,
            "the tool itself must be killed: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
        assert_eq!(self.text(), "after\n");
        let state = self.0.parent().unwrap().join("state");
        let mine = |p: &PathBuf| {
            fs::read_to_string(p)
                .unwrap()
                .starts_with(self.0.to_str().unwrap())
        };
        let record = fs::read_dir(state)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(mine)
            .unwrap();
        let text = fs::read_to_string(&record).unwrap();
        let mut fields: Vec<String> = text.trim_end().split('\t').map(String::from).collect();
        edit(&mut fields);
        fs::write(record, fields.join("\t") + "\n").unwrap();
    }
}

fn root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gate-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("state")).unwrap();
    dir
}

#[test]
fn a_leftover_sabotage_stops_the_bar_and_names_how_to_put_it_back() {
    let line = Line::new("mine", &root("left"));
    line.crash(|_| {});
    let (ran, said) = line.bar();
    assert!(!ran && said.contains("\"before\""), "{said}");
    let restore = said.lines().find(|l| l.starts_with("cp ")).expect(&said);
    support::output_fenced(&mut line.run("sh", &["-c", restore])).unwrap();
    assert_eq!(line.text(), "before\n");
    assert!(line.bar().0, "the put-back did not clear the gate");
}

/// **A record whose recovery copy is gone still stops the bar.** Nothing then shows
/// that the file was put back, so a person says so by removing the record.
#[test]
fn a_lost_recovery_copy_refuses_the_gate() {
    let line = Line::new("mine", &root("lost-copy"));
    line.crash(|fields| fs::remove_file(&fields[3]).unwrap());
    let (ran, said) = line.bar();
    // The whole path: the name of the kept copy also ends in `t.txt`.
    let target = line.0.join("t.txt");
    assert!(!ran && said.contains(target.to_str().unwrap()), "{said}");
    let (ran, said) = line.bar();
    assert!(!ran, "the first refusal dropped the record: {said}");
    let remove = said.lines().find(|l| l.starts_with("rm ")).expect(&said);
    support::output_fenced(&mut line.run("sh", &["-c", remove])).unwrap();
    assert!(line.bar().0, "removing the record did not clear the gate");
}

/// The report a later run prints names the file and the `rm` that clears the record.
#[test]
fn a_lost_recovery_copy_is_reported_with_the_rm_that_clears_it() {
    let line = Line::new("mine", &root("lost-report"));
    fs::write(line.0.join("u.txt"), "free\n").unwrap();
    line.crash(|fields| fs::remove_file(&fields[3]).unwrap());
    let next = || {
        let args = [
            "scripts/sabotage",
            "u.txt",
            "free",
            "taken",
            "--",
            "sh",
            "-c",
            "echo 'test result: ok. 1 passed; 0 failed;'",
        ];
        let out = support::output_fenced(&mut line.run("python3", &args)).unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let said = next();
    let report = said
        .lines()
        .find(|line| line.starts_with("SABOTAGE OUTSTANDING"))
        .expect(&said);
    let target = line.0.join("t.txt");
    assert!(report.contains(target.to_str().unwrap()), "{report}");
    let (_, remove) = report.split_once("record with: ").expect(report);
    support::output_fenced(&mut line.run("sh", &["-c", remove])).unwrap();
    let said = next();
    assert!(!said.contains("SABOTAGE OUTSTANDING"), "{said}");
}

/// **A kill while a run tidies up leaves no record for a restored file.** The record goes
/// before the kept copy, so the worst left behind is a copy nobody names.
#[test]
fn a_kill_between_the_two_removals_does_not_refuse_the_gate() {
    let line = Line::new("mine", &root("kill-tidying"));
    let kill_after_first_removal = r#"
import os, runpy, signal, sys
unlink = os.unlink
def unlinking(path, *args, **kwargs):
    unlink(path, *args, **kwargs)
    if os.path.basename(str(path)).startswith(("run-", "sabotage-")):
        os.kill(os.getpid(), signal.SIGKILL)
os.unlink = unlinking
sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name="__main__")
"#;
    let args = [
        "-c",
        kill_after_first_removal,
        "scripts/sabotage",
        "t.txt",
        "before",
        "after",
        "--",
        "sh",
        "-c",
        "echo 'test result: ok. 1 passed; 0 failed;'",
    ];
    let ran = support::output_fenced(&mut line.run("python3", &args)).unwrap();
    assert_eq!(ran.status.code(), None, "the run was not killed");
    assert_eq!(line.text(), "before\n");
    let (passed, said) = line.bar();
    assert!(passed, "{said}");
}

#[test]
fn a_sabotage_still_running_does_not_stop_the_bar() {
    let line = Line::new("mine", &root("live"));
    let head = [
        "scripts/sabotage",
        "t.txt",
        "before",
        "after",
        "--",
        "sleep",
        "30",
    ];
    let mut running = support::fenced_spawn(&mut line.run("python3", &head)).unwrap();
    let until = Instant::now() + Duration::from_secs(30);
    while line.text() != "after\n" {
        assert!(Instant::now() < until, "the file was never mutated");
        std::thread::sleep(Duration::from_millis(25));
    }
    let (ran, said) = line.bar();
    running.kill().unwrap();
    running.wait().unwrap();
    assert!(ran, "a live sabotage stopped its own bar: {said}");
}

#[test]
fn another_checkouts_leftover_sabotage_does_not_stop_this_bar() {
    let root = root("other");
    let theirs = Line::new("theirs", &root);
    theirs.crash(|_| {});
    // A torn row that still names its checkout is theirs too.
    fs::write(
        root.join("state/run-torn"),
        format!("{}\tnot a pid\n", theirs.0.display()),
    )
    .unwrap();
    let (ran, said) = Line::new("mine", &root).bar();
    assert!(ran, "another checkout's break stopped this bar: {said}");
}

#[test]
fn a_sabotage_record_the_gate_cannot_read_stops_the_bar() {
    let root = root("unreadable");
    fs::write(root.join("state/run-damaged"), "not a record\n").unwrap();
    let (ran, said) = Line::new("mine", &root).bar();
    assert!(
        !ran && said.contains("run-damaged"),
        "an unreadable record passed: {said}"
    );
}

#[test]
fn an_old_format_sabotage_record_stops_only_its_own_checkout() {
    let root = root("old");
    let (mine, theirs) = (Line::new("mine", &root), Line::new("theirs", &root));
    for line in [&mine, &theirs] {
        line.crash(|fields| fields.truncate(4));
    }
    let (ran, said) = mine.bar();
    assert!(
        !ran && said.contains("mine/t.txt"),
        "an old leftover was not named: {said}"
    );
    assert!(
        !said.contains("theirs"),
        "another checkout's old leftover was named: {said}"
    );
}

#[test]
fn a_process_that_reused_the_number_of_a_dead_sabotage_does_not_hide_its_leftover() {
    let line = Line::new("mine", &root("reuse"));
    // The clock ticks every 10 ms, so the later process has to start a tick away.
    let mut later = None;
    line.crash(|fields| {
        std::thread::sleep(Duration::from_millis(50));
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        fields[1] = child.id().to_string();
        later = Some(child);
    });
    let (ran, said) = line.bar();
    let mut later = later.unwrap();
    later.kill().unwrap();
    later.wait().unwrap();
    assert!(!ran, "a reused process number hid the leftover: {said}");
}

/// **A second sabotage on a held file is refused.** It would keep the first
/// one's mutation as the original, and put that back after the first restored.
/// Another file is still free while the first runs.
#[test]
fn a_second_sabotage_on_a_held_file_is_refused() {
    let root = root("second-on-held");
    let line = Line::new("mine", &root);
    fs::write(line.0.join("u.txt"), "free\n").unwrap();
    // The outer run is GREEN on a text file, which takes no panic probe, so the script runs once.
    let inside = r#"
python3 scripts/sabotage t.txt after other -- true >held.log 2>&1; echo $? >held.code
python3 scripts/sabotage u.txt free taken -- true >free.log 2>&1; echo $? >free.code
echo 'test result: ok. 1 passed; 0 failed;'
"#;
    let head = ["scripts/sabotage", "t.txt", "before", "after", "--"];
    let ran = support::output_fenced(
        &mut line.run("python3", &[&head[..], &["sh", "-c", inside]].concat()),
    )
    .unwrap();

    let read = |name: &str| fs::read_to_string(line.0.join(name)).unwrap();
    assert_eq!(read("held.code").trim(), "2", "{}", read("held.log"));
    assert!(read("held.log").contains("REFUSED"), "{}", read("held.log"));
    assert_eq!(read("free.code").trim(), "0", "{}", read("free.log"));
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stdout)
    );
}

fn stopped_sabotage(case: &str) {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/sabotage");
    let ran = support::output_fenced(
        Command::new("python3").arg("-c").arg(r#"
import fcntl, os, pathlib, signal, subprocess, sys, tempfile, time
tool, case = str(pathlib.Path(sys.argv[1]).resolve()), sys.argv[2]
runner = '''
import fcntl, os, pathlib, subprocess, sys, time
root, phase = pathlib.Path(sys.argv[1]), sys.argv[2]
if phase in ('probe', 'probe_sessions', 'probe_exits') and 'panic!' not in (root/'alpha.rs').read_text():
    print('test result: ok. 1 passed; 0 failed;')
    sys.exit(0)
if phase == 'pipe':
    if os.fork():
        os._exit(0)
    os.close(1)
if phase in ('sessions', 'sessions_orphan', 'probe_sessions'):
    escaped = """import pathlib, subprocess, sys, time
root = pathlib.Path(sys.argv[1])
leaf = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)'], start_new_session=True)
(root/'leaf.partial').write_text(str(leaf.pid))
(root/'leaf.partial').replace(root/'escaped-leaf')
time.sleep(30)
"""
    child = subprocess.Popen([sys.executable, '-c', escaped, str(root)], start_new_session=True)
    (root/'parent.partial').write_text(str(child.pid))
    (root/'parent.partial').replace(root/'escaped-parent')
    until = time.monotonic() + 5
    while not (root/'escaped-leaf').exists():
        assert time.monotonic() < until, 'the escaped leaf did not start'
        time.sleep(0.005)
if phase in ('exits', 'probe_exits'):
    # A writer in its own session that holds none of the runner's pipes.
    writer = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)'],
        start_new_session=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL)
    (root/'writer.partial').write_text(str(writer.pid))
    (root/'writer.partial').replace(root/'escaped-writer')
    # A build daemon the runner starts, such as the compiler cache server, is not a
    # leftover writer. It is told apart by its process name.
    subprocess.Popen([sys.executable, '-c',
        "import ctypes, pathlib, sys, time; ctypes.CDLL(None).prctl(15, b'sccache', 0, 0, 0); "
        "root = pathlib.Path(sys.argv[1]); (root/'daemon.partial').write_text(str(__import__('os').getpid())); "
        "(root/'daemon.partial').replace(root/'daemon'); time.sleep(30)", str(root)],
        start_new_session=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL)
    until = time.monotonic() + 5
    while not (root/'daemon').exists():
        assert time.monotonic() < until, 'the build daemon did not start'
        time.sleep(0.005)
    (root/'spawn-earlier-descendant').touch()
    until = time.monotonic() + 5
    while True:
        assert time.monotonic() < until, 'the earlier descendant was not adopted by the tool'
        try:
            pid = (root/'earlier-descendant').read_text()
            state, parent, *_ = pathlib.Path('/proc', pid, 'stat').read_text().rsplit(')', 1)[1].split()
            if parent == (root/'tool-pid').read_text() and state not in ('Z', 'X'):
                break
        except (FileNotFoundError, ProcessLookupError):
            pass
        time.sleep(0.005)
(root/'ready.partial').write_text(str(os.getpgrp() if phase == 'pipe' else os.getpid()))
(root/'ready.partial').replace(root/'ready')
if phase == 'sessions_orphan':
    os._exit(0)
if phase in ('exits', 'probe_exits'):
    while not (root/'exit-runner').exists():
        time.sleep(0.005)
    print('running 1 test')
    print('test result: FAILED. 0 passed; 1 failed;', flush=True)
    sys.exit(1)
if phase == 'waiting':
    with (root/'slot').open() as slot:
        fcntl.flock(slot, fcntl.LOCK_EX)
elif phase != 'pipe':
    print('running 1 test', flush=True)
time.sleep(30)
'''
parent = '''
import pathlib, subprocess, sys, time
root = pathlib.Path(sys.argv[1])
with (root/'output').open('w') as output:
    child = subprocess.Popen(sys.argv[2:], stdout=output, stderr=output, start_new_session=True)
    print(child.pid, flush=True)
    while not (root/'exit-parent').exists():
        time.sleep(0.005)
'''
cleanup = '''
import pathlib, runpy, shutil, signal, sys, time
root = pathlib.Path(sys.argv[1])
copy = shutil.copyfile
def copying(source, target, *args, **kwargs):
    # Keep cleanup open until the controller observes the second handler return.
    if pathlib.Path(target) == root/'alpha.rs':
        (root/'restoring').touch()
        while not (root/'continue-restore').exists():
            time.sleep(0.005)
    return copy(source, target, *args, **kwargs)
shutil.copyfile = copying
install = signal.signal
def installing(number, handler):
    def asked(number, frame):
        handler(number, frame)
        if number == signal.SIGINT:
            (root/'repeat-handled').touch()
    return install(number, asked)
signal.signal = installing
sys.argv = sys.argv[2:]
runpy.run_path(sys.argv[0], run_name='__main__')
'''
watching = '''
import os, pathlib, runpy, shutil, subprocess, sys
root = pathlib.Path(sys.argv[1])
# A child the tool already had when it started, as a shell's `>(tee log)` leaves one.
earlier = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)'],
    start_new_session=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL)
(root/'earlier').write_text(str(earlier.pid))
# This earlier parent creates its leaf only after the runner starts, then exits.
prior = """
import os, pathlib, subprocess, sys, time
root = pathlib.Path(sys.argv[1])
until = time.monotonic() + 10
while not (root/'spawn-earlier-descendant').exists():
    if time.monotonic() >= until:
        sys.exit(0)
    time.sleep(0.005)
leaf = subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)'],
    start_new_session=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL)
(root/'earlier-descendant.partial').write_text(str(leaf.pid))
(root/'earlier-descendant.partial').replace(root/'earlier-descendant')
os._exit(0)
"""
earlier_parent = subprocess.Popen([sys.executable, '-c', prior, str(root)],
    start_new_session=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL)
(root/'earlier-parent').write_text(str(earlier_parent.pid))
(root/'tool-pid').write_text(str(os.getpid()))
copy = shutil.copyfile
def copying(source, target, *args, **kwargs):
    # The restore must find the leftover writer already stopped.
    if pathlib.Path(target) == root/'alpha.rs':
        for record in root.glob('escaped-*'):
            pid = record.read_text()
            try:
                state = pathlib.Path('/proc', pid, 'stat').read_text().rsplit(')', 1)[1].split()[0]
            except (FileNotFoundError, ProcessLookupError):
                state = 'X'
            if state not in ('Z', 'X'):
                (root/'alive-at-restore').touch()
    return copy(source, target, *args, **kwargs)
shutil.copyfile = copying
sys.argv = sys.argv[2:]
runpy.run_path(sys.argv[0], run_name='__main__')
'''
def gone(pid):
    # One read: the process can be reaped between a look and a read of its entry.
    try:
        stat = pathlib.Path('/proc', str(pid), 'stat').read_text()
    except (FileNotFoundError, ProcessLookupError):
        return True
    return stat.rsplit(')', 1)[1].split()[0] in ('Z', 'X')
def wait_for(check):
    until = time.monotonic() + 5
    while not check():
        assert time.monotonic() < until, 'the expected transition never happened'
        time.sleep(0.005)
rows = [(phase, number, group) for phase in ('waiting', 'running', 'probe')
        for number in (signal.SIGTERM, signal.SIGINT) for group in (False, True)]
if case == 'timeout_group':
    rows = [('waiting', signal.SIGTERM, True)] * 10 + [('running', signal.SIGINT, True)] * 10
elif case in ('parent', 'timeout'):
    rows = [(phase, signal.SIGTERM, False) for phase in ('waiting', 'running', 'probe')]
elif case == 'repeat':
    rows = [('running', signal.SIGTERM, False)]
elif case == 'off_main':
    rows = [('running', number, False) for number in (signal.SIGTERM, signal.SIGINT)]
elif case == 'pipes':
    rows = [('pipe', number, group) for number in (signal.SIGTERM, signal.SIGINT)
            for group in (False, True)]
elif case == 'pipe_parent':
    rows = [('pipe', signal.SIGTERM, False)]
elif case == 'escaped_sessions':
    rows = [('sessions', number, group) for number in (signal.SIGTERM, signal.SIGINT)
            for group in (False, True)]
elif case in ('escaped_timeout', 'escaped_parent'):
    rows = [('sessions', signal.SIGTERM, False)]
elif case == 'escaped_orphan':
    rows = [('sessions_orphan', signal.SIGTERM, False)]
elif case == 'escaped_runner':
    rows = [('sessions', signal.SIGKILL, False)]
elif case == 'escaped_probe_runner':
    rows = [('probe_sessions', signal.SIGKILL, False)]
elif case == 'exited_runner':
    rows = [('exits', None, False)]
elif case == 'exited_probe_runner':
    rows = [('probe_exits', None, False)]
victims = ('command', 'nearest', 'outermost') if case in ('escaped_runner', 'escaped_probe_runner') else ('command',)
if case == 'off_main':
    victims = ('tool', 'owner')
for attempt, (phase, number, group, victim) in enumerate(
        (phase, number, group, victim) for phase, number, group in rows for victim in victims):
    with tempfile.TemporaryDirectory() as folder:
        root = pathlib.Path(folder)
        target, ready, state = root/'alpha.rs', root/'ready', root/'state'
        before = b'let alpha = 41;\r\n' + b'// alpha\r\n' * 100_000
        target.write_bytes(before)
        env = dict(os.environ, SABOTAGE_STATE_DIR=str(state), TMPDIR=folder)
        slot = (root/'slot').open('w')
        fcntl.flock(slot, fcntl.LOCK_EX)
        command = [tool, str(target), 'let alpha = 41;', 'let alpha = 42;', '--', sys.executable, '-c', runner, folder, phase]
        if case in ('parent', 'pipe_parent', 'escaped_parent'):
            command = [sys.executable, '-c', parent, folder] + command
        elif case in ('timeout', 'escaped_timeout'):
            command = ['timeout', '5'] + command
        elif case == 'timeout_group':
            command = ['timeout', '30'] + command
        elif case == 'repeat':
            command = [sys.executable, '-c', cleanup, folder] + command
        elif case in ('exited_runner', 'exited_probe_runner', 'escaped_runner', 'escaped_probe_runner'):
            command = [sys.executable, '-c', watching, folder] + command
        child = subprocess.Popen(
            command,
            cwd=root, env=env, start_new_session=True,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        groups = {child.pid}
        try:
            wait_for(ready.exists)
            groups.add(int(ready.read_text()))
            escaped_pids = [int(p.read_text()) for p in root.glob('escaped-*')]
            groups.update(escaped_pids)
            if phase in ('sessions', 'sessions_orphan', 'probe_sessions'):
                assert len(escaped_pids) == 2
                assert len({os.getsid(pid) for pid in escaped_pids} | {int(ready.read_text())}) == 3
            if phase in ('exits', 'probe_exits'):
                assert len(escaped_pids) == 1
                spared = [int((root/name).read_text()) for name in ('daemon', 'earlier', 'earlier-descendant')]
                groups.update(spared)
            if phase == 'pipe':
                # Absence proves wait() reaped the leader before cancellation.
                wait_for(lambda: not pathlib.Path('/proc', ready.read_text()).exists())
            elif phase == 'sessions_orphan':
                # The leader is a zombie, or already reaped, once it has exited.
                wait_for(lambda: gone(ready.read_text()))
            applied = b'panic!' if phase in ('probe', 'probe_sessions', 'probe_exits') else b'42'
            assert applied in target.read_bytes(), 'the mutation must really be applied'
            if case in ('parent', 'pipe_parent', 'escaped_parent'):
                groups.add(int(child.stdout.readline()))
                (root/'exit-parent').touch()
                child.communicate(timeout=5)
                try:
                    wait_for(lambda: target.read_bytes() == before
                             and not list(state.glob('run-*'))
                             and 'SABOTAGE RESTORED' in (root/'output').read_text())
                except AssertionError:
                    raise AssertionError(f'parent exited but source stayed mutated: {(root/"output").read_text()}')
                out, err = (root/'output').read_text(), ''
            else:
                if case in ('exited_runner', 'exited_probe_runner'):
                    # The runner ends by itself with a failure; nothing gets a signal.
                    (root/'exit-runner').touch()
                elif case in ('escaped_runner', 'escaped_probe_runner'):
                    # Read the actual ancestry; an owner can die independently of its command.
                    command_pid = int(ready.read_text())
                    owners, parent_pid = [], command_pid
                    while True:
                        parent_pid = int(pathlib.Path('/proc', str(parent_pid), 'stat').read_text()
                            .rsplit(')', 1)[1].split()[1])
                        if parent_pid == child.pid:
                            break
                        assert parent_pid > 1, 'the command escaped the tool ancestry'
                        owners.append(parent_pid)
                    assert owners, 'the ownership boundary was not exercised'
                    if victim == 'outermost':
                        assert owners[0] != owners[-1], 'the two owner targets must differ'
                    groups.update(owners)
                    killed = command_pid if victim == 'command' else owners[0 if victim == 'nearest' else -1]
                    assert victim == 'command' or killed != command_pid
                    print(f'kill {victim}: command={command_pid}, owners={owners}, target={killed}', flush=True)
                    os.kill(killed, number)
                elif case == 'off_main':
                    # The kernel may give a signal to any thread of a process, and a
                    # main thread blocked in a read or a wait is not woken by it.
                    signalled = child.pid
                    if victim == 'owner':
                        signalled = int(pathlib.Path(f'/proc/{child.pid}/task/{child.pid}/children')
                            .read_text().split()[0])
                        groups.add(signalled)
                    def others():
                        return [int(t) for t in os.listdir(f'/proc/{signalled}/task') if int(t) != signalled]
                    wait_for(others)
                    # Let the main thread return to its blocking call.
                    time.sleep(0.5)
                    os.kill(max(others()), number)
                elif case not in ('timeout', 'escaped_timeout'):
                    (os.killpg if group else os.kill)(child.pid, number)
                if case == 'repeat':
                    wait_for((root/'restoring').exists)
                    os.kill(child.pid, signal.SIGINT)
                    wait_for(lambda: (root/'repeat-handled').exists() or child.poll() is not None)
                    (root/'continue-restore').touch()
                try:
                    out, err = child.communicate(timeout=8)
                except subprocess.TimeoutExpired:
                    raise AssertionError(f'the tool did not end: {case} {phase} signal {number} '
                                         f'group {group} to {victim}')
                expected = (1 if number is None else
                            124 if case in ('timeout', 'escaped_timeout') else 128 + number)
                if case == 'exited_probe_runner':
                    # The green run's own exit stands; the probe only reports.
                    expected = 0
                elif case == 'escaped_runner':
                    # The killed run printed no test count, so the tool refuses a verdict.
                    expected = 2
                elif case == 'escaped_probe_runner':
                    # The green run's own exit stands; the probe only reports.
                    expected = 0
                elif case == 'off_main' and victim == 'owner':
                    # Only the runner stopped, with no test count, so the tool refuses a verdict.
                    expected = 2
            assert target.read_bytes() == before, f'{case} {phase} attempt {attempt}: source stayed mutated\n{out}\n{err}'
            assert not list(state.glob('run-*')), f'own in-flight record survived\n{out}\n{err}'
            assert 'SABOTAGE RESTORED' in out, f'restore receipt missing\n{out}\n{err}'
            if case in ('escaped_runner', 'escaped_probe_runner'):
                assert not (root/'alive-at-restore').exists(), f'owned descendants outlived restoration after {victim}: {out!r} {err!r}'
                assert not gone((root/'earlier').read_text()), 'an unrelated earlier child was stopped'
            for pid in escaped_pids:
                try:
                    wait_for(lambda: gone(pid))
                except AssertionError:
                    raise AssertionError(f'owned descendant {pid} survived: {out!r} {err!r}')
            if case in ('exited_runner', 'exited_probe_runner'):
                assert not (root/'alive-at-restore').exists(), f'the writer outlived the restore\n{out}'
                assert not gone(spared[0]), f'the build daemon was stopped\n{out}\n{err}'
                assert not gone(spared[1]), f'an earlier child of the tool was stopped\n{out}\n{err}'
                assert not gone(spared[2]), f'an earlier child adopted leaf was stopped\n{out}\n{err}'
            if case not in ('parent', 'pipe_parent', 'escaped_parent'):
                assert child.returncode == expected, f'exit {child.returncode}, expected {expected}\n{out}\n{err}'
        finally:
            if phase in ('exits', 'probe_exits') or case in ('escaped_runner', 'escaped_probe_runner'):
                groups.update(int(p.read_text()) for name in ('earlier', 'earlier-parent', 'earlier-descendant')
                              if (p := root/name).exists())
            for pgid in groups:
                try:
                    os.killpg(pgid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            child.wait()
            slot.close()
            target.write_bytes(before)
"#).arg(tool).arg(case),
    )
    .unwrap();
    assert!(
        ran.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
}

#[test]
fn a_stopped_sabotage_restores_after_its_timeout_group_is_terminated() {
    stopped_sabotage("timeout_group");
}

#[test]
fn a_stopped_sabotage_restores_after_each_direct_signal() {
    stopped_sabotage("signals");
}

#[test]
#[cfg(target_os = "linux")]
fn a_stopped_sabotage_restores_when_a_signal_lands_off_its_main_thread() {
    stopped_sabotage("off_main");
}

#[test]
fn a_stopped_sabotage_restores_when_its_timeout_expires() {
    stopped_sabotage("timeout");
}

#[test]
fn a_stopped_sabotage_restores_when_its_parent_exits() {
    stopped_sabotage("parent");
}

#[test]
fn a_stopped_sabotage_restores_when_another_signal_arrives_during_cleanup() {
    stopped_sabotage("repeat");
}

#[test]
fn a_stopped_sabotage_restores_with_a_descendant_holding_stderr() {
    stopped_sabotage("pipes");
}

#[test]
fn a_stopped_sabotage_restores_after_parent_exit_with_a_descendant_holding_stderr() {
    stopped_sabotage("pipe_parent");
}

#[test]
#[cfg(target_os = "linux")]
fn a_stopped_sabotage_restores_and_stops_escaped_sessions() {
    stopped_sabotage("escaped_sessions");
}

#[test]
#[cfg(target_os = "linux")]
fn a_timed_out_sabotage_restores_and_stops_escaped_sessions() {
    stopped_sabotage("escaped_timeout");
}

#[test]
#[cfg(target_os = "linux")]
fn a_parentless_sabotage_restores_and_stops_escaped_sessions() {
    stopped_sabotage("escaped_parent");
}

#[test]
#[cfg(target_os = "linux")]
fn a_stopped_sabotage_restores_and_stops_orphaned_escaped_sessions() {
    stopped_sabotage("escaped_orphan");
}

#[test]
#[cfg(target_os = "linux")]
fn a_sabotage_whose_runner_is_killed_alone_restores_and_stops_escaped_sessions() {
    stopped_sabotage("escaped_runner");
}

#[test]
#[cfg(target_os = "linux")]
fn a_sabotage_whose_probe_runner_is_killed_alone_restores_and_stops_escaped_sessions() {
    stopped_sabotage("escaped_probe_runner");
}

#[test]
#[cfg(target_os = "linux")]
fn a_sabotage_whose_runner_exits_stops_the_writer_it_left_in_another_session() {
    stopped_sabotage("exited_runner");
}

#[test]
#[cfg(target_os = "linux")]
fn a_sabotage_whose_probe_runner_exits_stops_the_writer_it_left_in_another_session() {
    stopped_sabotage("exited_probe_runner");
}

#[test]
fn a_sabotage_keeps_its_copy_and_record_if_restored_bytes_differ() {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/sabotage");
    let ran = support::output_fenced(
        Command::new("python3").arg("-c").arg(r#"
import os, pathlib, subprocess, sys, tempfile
tool = str(pathlib.Path(sys.argv[1]).resolve())
corrupt_restore = '''
import pathlib, runpy, shutil, sys
copy = shutil.copyfile
target = pathlib.Path(sys.argv[2])
def copying(source, destination, *args, **kwargs):
    result = copy(source, destination, *args, **kwargs)
    if pathlib.Path(destination) == target:
        target.write_bytes(b'wrong bytes')
    return result
shutil.copyfile = copying
sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name='__main__')
'''
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder)
    target, state = root/'alpha.rs', root/'state'
    before = b'let alpha = 41;\r\n'
    target.write_bytes(before)
    env = dict(os.environ, SABOTAGE_STATE_DIR=str(state), TMPDIR=folder)
    ran = subprocess.run(
        [sys.executable, '-c', corrupt_restore, tool, str(target), '41', '42', '--',
         sys.executable, '-c', 'print("test result: ok. 1 passed; 0 failed;")'],
        cwd=root, env=env, capture_output=True, text=True, timeout=5)
    assert ran.returncode != 0, f'a corrupt restore was called successful: output={ran.stdout!r}, error={ran.stderr!r}'
    assert 'SABOTAGE RESTORED' not in ran.stdout
    assert target.read_bytes() == b'wrong bytes'
    records = list(state.glob('run-*'))
    assert len(records) == 1, f'the recovery record disappeared: {ran.stdout}'
    kept = pathlib.Path(records[0].read_text().split('\t')[3])
    assert kept.read_bytes() == before, 'the original bytes must remain recoverable'
    gate = subprocess.run([tool, '--gate'], cwd=root, env=env,
                          capture_output=True, text=True, timeout=5)
    assert gate.returncode == 1, f'the gate lost the failed restore: {gate.stdout}'
    assert str(target) in gate.stdout and str(kept) in gate.stdout
"#).arg(tool),
    )
    .unwrap();
    assert!(
        ran.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
}

#[test]
fn the_default_record_directory_survives_a_change_of_temporary_directory() {
    let root = root("different-temporaries");
    let line = Line::new("mine", &root);
    let first = root.join("first");
    let second = root.join("second");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    let mut crash = line.run(
        "python3",
        &[
            "scripts/sabotage",
            "t.txt",
            "before",
            "after",
            "--",
            "python3",
            "-c",
            KILL_TOOL,
        ],
    );
    crash.env_remove("SABOTAGE_STATE_DIR").env("TMPDIR", &first);
    let ran = support::output_fenced(&mut crash).unwrap();
    assert_eq!(
        ran.status.code(),
        None,
        "the tool itself must be killed: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(line.text(), "after\n");
    fs::remove_dir_all(&first).unwrap();
    let mut gate = line.run("python3", &["scripts/sabotage", "--gate"]);
    gate.env_remove("SABOTAGE_STATE_DIR").env("TMPDIR", &second);
    let out = support::output_fenced(&mut gate).unwrap();
    // **The first answer is judged last**, so that one run also shows that the printed
    // command restores the file and that a restored file clears the gate. A gate that
    // printed no command gets the text put back by hand.
    let said = String::from_utf8_lossy(&out.stdout);
    if let Some(restore) = said.lines().find(|line| line.starts_with("cp ")) {
        let kept = restore
            .split_whitespace()
            .nth(1)
            .expect("cp names the copy");
        // The record directory is in the checkout, which a restart does not empty.
        assert!(
            Path::new(kept).starts_with(line.0.join(".sabotage")),
            "{kept}"
        );
        let recovered = support::output_fenced(&mut line.run("sh", &["-c", restore])).unwrap();
        assert!(recovered.status.success(), "the recovery copy must survive");
    } else {
        fs::write(line.0.join("t.txt"), "before\n").unwrap();
    }
    assert_eq!(line.text(), "before\n");
    let restored = support::output_fenced(&mut gate).unwrap();
    assert!(restored.status.success(), "restoration must clear the gate");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        !out.status.success(),
        "a different temporary directory hid the mutation: {said}"
    );
    // The whole path: the name of the kept copy also ends in `t.txt`.
    let target = line.0.join("t.txt");
    assert!(
        said.contains(target.to_str().unwrap()),
        "the refusal names the mutation: {said}"
    );
}

/// **A run that ends while the gate reads its record is not reported.** The record is a
/// named pipe here, so the run can remove it between the read and the check of its copy,
/// which it has removed too.
#[test]
fn a_run_that_ends_during_the_read_is_not_reported() {
    let line = Line::new("mine", &root("ends-during-read"));
    let state = line.0.parent().unwrap().join("state");
    let record = state.join("run-ended");
    let made = support::output_fenced(Command::new("mkfifo").arg(&record)).unwrap();
    assert!(made.status.success(), "the pipe is made");
    let mut ended = Command::new("true").spawn().unwrap();
    ended.wait().unwrap();
    let fields = [
        line.0.clone(),
        ended.id().to_string().into(),
        line.0.join("t.txt"),
        state.join("removed-copy"),
    ]
    .map(|field| field.to_str().unwrap().to_string())
    .join("\t");
    let pipe = record.clone();
    std::thread::spawn(move || {
        // The open waits until the gate reads.
        let mut writing = fs::OpenOptions::new().write(true).open(&pipe).unwrap();
        fs::remove_file(&pipe).unwrap();
        writeln!(writing, "{fields}").unwrap();
    });
    let (ran, said) = line.bar();
    assert!(!record.exists(), "the gate did not read the record: {said}");
    assert!(ran, "a run that ended left a refusal: {said}");
}
