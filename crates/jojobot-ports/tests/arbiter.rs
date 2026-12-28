//! **The port arbiter, held against what it exists for.**
//!
//! Two runs on one machine must never be given the same port, and a run that
//! cannot be given one must be told so in words, not by a panic.

use std::collections::BTreeSet;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use jojobot_ports::{Allocator, END, FIRST, PortsError};

/// A directory of this case's own, so a case holds no claim another run needs,
/// **removed when the case ends however it ends**: a return, a failed
/// assertion and a panic all drop it. A case that made the directory
/// unwritable gets it back before the removal, because a directory nobody may
/// write cannot be emptied.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(jojobot_ports::scratch::name(&format!(
            "jojobot-ports-{tag}"
        )));
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        Scratch(dir)
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("could not remove {}: {e}", self.0.display());
        }
    }
}

fn scratch(tag: &str) -> Scratch {
    Scratch::new(tag)
}

/// **Concurrent claimers never share a port.** Eight threads each draw twelve
/// ports through an allocator of their own over one directory of claim files.
/// An independent open of a claim file contends even inside one process, so
/// this is the race between runs and not a stand-in for it. The count is the
/// control: every one of the ninety-six claims was granted, so a thread that
/// was simply refused cannot make the uniqueness below pass.
#[test]
fn claimers_with_their_own_allocators_never_share_a_port() {
    let dir = scratch("share");
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let dir = dir.to_path_buf();
            std::thread::spawn(move || {
                let allocator = Allocator::within(31_000, 31_400, dir);
                (0..12)
                    .map(|_| {
                        // Only the lock protects the port from here on: the
                        // listener is what a harness lets go of before it
                        // starts its server.
                        allocator
                            .claim()
                            .expect("a port is free")
                            .release_listener()
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let held: Vec<_> = handles
        .into_iter()
        .flat_map(|h| h.join().expect("a claimer thread"))
        .collect();
    let ports: BTreeSet<u16> = held.iter().map(|c| c.port()).collect();
    assert_eq!(held.len(), 96, "a claimer was refused a port");
    assert_eq!(ports.len(), held.len(), "two claimers were given one port");
    assert!(ports.iter().all(|p| (31_000..31_400).contains(p)));
}

/// **An exhausted range is a refusal that says so.** A range of eight ports is
/// claimed until the allocator has none left; the answer is the named error,
/// not a panic, and it names the range. Letting one claim go makes the next
/// succeed — the control that the refusal was about the range being full.
#[test]
fn an_exhausted_range_is_a_named_refusal_and_not_a_panic() {
    let dir = scratch("exhaust");
    let allocator = Allocator::within(31_900, 31_908, dir.to_path_buf());
    let mut held = Vec::new();
    let refusal = loop {
        match allocator.claim() {
            Ok(claim) => held.push(claim.release_listener()),
            Err(e) => break e,
        }
    };
    assert!(!held.is_empty(), "nothing in the range could be claimed");
    assert!(held.len() <= 8, "more claims than ports: {}", held.len());
    match &refusal {
        PortsError::Exhausted { first, end } => {
            assert_eq!((*first, *end), (31_900, 31_908));
            let said = refusal.to_string();
            assert!(
                said.contains("31900") && said.contains("31908"),
                "the refusal does not name the range: {said}"
            );
        }
        other => panic!("expected the range to be exhausted, got {other:?}"),
    }
    let released = held.pop().expect("a claim to release").port();
    // The lock alone, not a fresh bind: a process outside these harnesses can
    // take the port in the moment after the release, and that is no business of
    // the arbiter's lock.
    //
    // **Promptly, not instantly.** A lock belongs to an open file, and a
    // process being spawned on another thread of this binary holds a copy of
    // every open descriptor until it execs, so a release can land a few
    // milliseconds late. The sibling case below spawns processes at the same
    // time as this one runs.
    let mut again = false;
    for _ in 0..50 {
        if allocator
            .try_claim(released)
            .expect("the claim can be tried")
            .is_some()
        {
            again = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    assert!(
        again,
        "a released port could not be claimed again in two seconds"
    );
}

/// **A listener on a port no other process is handed.** A port the kernel
/// picks for the caller (`bind` to port 0) comes from the outgoing range, where
/// any process opening a connection can take it the moment this one lets go, so
/// a case that frees it and claims it again fails on a loaded machine. A port
/// below that range is taken only by a process that asks for it by number.
fn an_outsider_on_a_port_the_kernel_never_hands_out() -> (TcpListener, u16) {
    let span = u32::from(END - FIRST);
    let start = std::process::id().wrapping_mul(2_654_435_761);
    for step in 0..span {
        let port = FIRST + (start.wrapping_add(step) % span) as u16;
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
            return (listener, port);
        }
    }
    panic!("no port in the arbiter's own range was free to listen on");
}

/// **A port a process outside these harnesses holds is passed over.** The lock
/// keeps other claimers away; it says nothing about a process that does not
/// ask it, and the bind beside the lock is what covers that. The first range
/// is the one port an outsider is listening on, so the only honest answer is
/// that nothing can be claimed. The control is a wider range over the same
/// port, asked while the outsider still holds it: the allocator hands out one
/// of the other ports, never the held one. **The control does not release the
/// outsider and claim that port again**, which any other process can bind in
/// between; it needs one free port among sixty-three, and the held one is
/// never it.
#[test]
fn a_port_an_outsider_listens_on_is_passed_over() {
    let (outsider, held) = an_outsider_on_a_port_the_kernel_never_hands_out();
    assert!(
        held < 32_768,
        "the outsider is on a port from the outgoing range, so another process can take it \
         the moment it is freed",
    );
    let over_dir = scratch("outsider");
    let over_the_outsider = Allocator::within(held, held + 1, over_dir.to_path_buf());
    assert!(
        matches!(over_the_outsider.claim(), Err(PortsError::Exhausted { .. })),
        "a port an outsider was already bound to was handed out, so the store would fail to take it",
    );

    let around_dir = scratch("outsider-around");
    let around_the_outsider = Allocator::within(held, held + 64, around_dir.to_path_buf());
    let claimed = around_the_outsider
        .claim()
        .expect("a free port among the sixty-three the outsider is not on");
    assert_ne!(
        claimed.port(),
        held,
        "the port the outsider holds was handed out beside free ports",
    );
    drop(outsider);
}

/// **The range stays below the kernel's outgoing range**, where an ordinary
/// connection from any process can take a port out from under a claim.
#[test]
fn the_range_stays_below_the_outgoing_connection_range() {
    // Read through `black_box` so the assertion is over what the library says
    // and not over a constant the compiler can fold away.
    let (first, end) = (std::hint::black_box(FIRST), std::hint::black_box(END));
    assert!(first >= 20_000, "the range reaches into real services");
    assert!(end <= 32_768, "the range reaches the outgoing range");
}

/// **A port handed out for the life of the process can be bound, and stays
/// claimed.** Nothing is left listening on it, because the caller's server
/// binds it next; the claim is what keeps every other run off it.
#[test]
fn a_port_claimed_for_life_can_be_bound_and_stays_claimed() {
    let port = jojobot_ports::testing::claim_for_life().expect("a port");
    drop(TcpListener::bind(("127.0.0.1", port)).expect("the port is free to bind"));
    assert!(
        jojobot_ports::try_claim(port)
            .expect("the claim can be tried")
            .is_none(),
        "a port claimed for life was free for another claimer",
    );
}

/// **A port is known as handed out only if this process was handed it.** A caller
/// that replaces a taken port tells one it was given from one somebody configured.
#[test]
fn only_a_port_this_process_was_handed_is_claimed_for_life() {
    let port = jojobot_ports::testing::claim_for_life().expect("a port");
    assert!(jojobot_ports::testing::is_claimed_for_life(port));
    assert!(
        !jojobot_ports::testing::is_claimed_for_life(1),
        "a port nobody handed this process reads as claimed",
    );
}

/// The other process in the case below: told which port, it reports whether it
/// could claim it. Run on its own, with no port named, it does nothing.
#[test]
fn a_second_process_reports_whether_it_could_claim_the_port() {
    let Ok(port) = std::env::var("JOJOBOT_CLAIM_PROBE_PORT") else {
        return;
    };
    let port: u16 = port.parse().expect("a port number");
    // Told a directory, it claims from there; told none, from the shared one.
    let claimer = match std::env::var_os("JOJOBOT_CLAIM_PROBE_DIR") {
        Some(dir) => Allocator::within(port, port + 1, dir.into()),
        None => Allocator::shared(),
    };
    let said = match claimer.try_claim(port).expect("the claim can be tried") {
        Some(_) => "PROBE:claimed",
        None => "PROBE:held-elsewhere",
    };
    println!("{said}");
}

/// **A second process is refused a port this one holds and given it once this
/// one lets go**, whatever `between_halves` does with the freed port in the
/// moment between.
fn a_second_process_is_refused_a_held_port_and_given_it_once_released<G>(
    between_halves: impl FnOnce(u16) -> G,
) {
    // **A port no arbiter hands out, claimed in a directory of this case's
    // own.** The shared range and the shared directory belong to every suite on
    // the machine, and another suite's claim can take a port the moment it is
    // let go. Above the shared range and the kernel's outgoing range, in a
    // directory only this case and its probe open, nobody else claims it.
    let dir = scratch("release");
    let held = Allocator::within(61_000, 62_000, dir.to_path_buf())
        .claim()
        .expect("a port");
    let port = held.port();
    let probe = || {
        let out = std::process::Command::new(std::env::current_exe().expect("this binary"))
            .args([
                "--exact",
                "a_second_process_reports_whether_it_could_claim_the_port",
                "--nocapture",
            ])
            .env("JOJOBOT_CLAIM_PROBE_PORT", port.to_string())
            .env("JOJOBOT_CLAIM_PROBE_DIR", dir.as_os_str())
            .output()
            .expect("the second process runs");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let while_held = probe();
    assert!(
        while_held.contains("PROBE:held-elsewhere"),
        "a second process was given a port this one holds: {while_held}",
    );
    drop(held);
    let _between = between_halves(port);
    let after = probe();
    assert!(
        after.contains("PROBE:claimed"),
        "the port stayed claimed after its holder let go: {after}",
    );
}

/// **A claim reaches another PROCESS, and goes when its holder lets go.** A
/// real second process must be refused the port while this one holds it and
/// given it afterwards; the second answer is the control, since a probe that is
/// always refused would satisfy the first on its own.
#[test]
fn another_process_cannot_claim_a_held_port_and_can_once_it_is_released() {
    a_second_process_is_refused_a_held_port_and_given_it_once_released(|_| ());
}

/// **The control half does not depend on what other claimers take.** Between
/// the holder letting go and the second process asking, another suite's claim
/// can take the freed port, and the second process is then refused a port its
/// holder released. Here that claimer is made certain to arrive.
#[test]
fn the_release_is_seen_by_a_second_process_whatever_another_claimer_takes() {
    a_second_process_is_refused_a_held_port_and_given_it_once_released(|port| {
        jojobot_ports::try_claim(port)
            .expect("the claim can be tried")
            .expect("another claimer was given the freed port, or the case proves nothing")
    });
}

/// **Whether to skip a case that needs a write to be denied**, and the skip said
/// out loud. A process that is root, or that otherwise may write what has no
/// write bit, is never denied, so a case that sets a path read-only and expects
/// a refusal cannot run there. The probe tries the write the case's own claimer
/// would make: a file is opened for writing, and a directory gets a file made in
/// it. One helper, so the file case and the directory case cannot come to
/// disagree about what "denied" means.
fn skipping_because_a_write_is_never_denied(path: &std::path::Path, what: &str) -> bool {
    let attempt = if path.is_dir() {
        std::fs::write(path.join("probe"), b"")
    } else {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .map(|_| ())
    };
    if attempt.is_ok() {
        eprintln!("skipped: this process may write {what} with no write bit, as root may");
    }
    attempt.is_ok()
}

/// **A claim is released the moment it is dropped, even while a child that was
/// forked a moment ago still holds a copy of its descriptor.** A lock belongs to
/// the open file and not to one descriptor of it, so a thread that forks while
/// the claim is open gives its child a copy, and the child keeps the port
/// claimed until it execs. The child here is held in that window on purpose,
/// between the fork and the exec, so the case does not depend on timing. It
/// reports that it is there, the claim is dropped, and the port must be
/// claimable at once. Letting the child go afterwards is not part of the proof:
/// it only ends the child.
#[test]
fn a_claim_is_released_at_once_while_a_forked_child_holds_its_descriptor() {
    use std::os::unix::process::CommandExt as _;

    // A pipe is two descriptors: the end that reads and the end that writes.
    let pipe = || -> (i32, i32) {
        let mut ends = [0i32; 2];
        // SAFETY: `ends` holds the two descriptors `pipe` writes.
        assert_eq!(unsafe { libc::pipe(ends.as_mut_ptr()) }, 0, "a pipe");
        (ends[0], ends[1])
    };
    let (ready_r, ready_w) = pipe();
    let (release_r, release_w) = pipe();

    let forked_dir = scratch("forked");
    let allocator = Allocator::within(31_950, 31_960, forked_dir.to_path_buf());
    let claim = allocator.claim().expect("a port is free");
    let port = claim.port();

    // `spawn` returns only when the child has exec'd, so it runs on its own
    // thread while the child waits for the release below.
    let child = std::thread::spawn(move || {
        let mut command = std::process::Command::new("true");
        // SAFETY: the closure calls only `close`, `write` and `read`, which are
        // safe to call between the fork and the exec.
        unsafe {
            command.pre_exec(move || {
                // The child's copy of the writing end would keep the release
                // from ever reading as ended.
                libc::close(release_w);
                let said = 1u8;
                libc::write(ready_w, std::ptr::addr_of!(said).cast(), 1);
                let mut heard = 0u8;
                libc::read(release_r, std::ptr::addr_of_mut!(heard).cast(), 1);
                Ok(())
            });
        }
        command.spawn()?.wait()
    });

    // The child is now between the fork and the exec, holding the descriptor.
    let mut heard = 0u8;
    // SAFETY: one byte is read into a byte this function owns.
    let read = unsafe { libc::read(ready_r, std::ptr::addr_of_mut!(heard).cast(), 1) };
    assert_eq!(read, 1, "the child reported that it holds the descriptor");

    drop(claim);
    let reclaimed = allocator.try_claim(port).expect("the claim can be tried");

    // Let the child go, whatever the claim said: a held child is not a result.
    // SAFETY: these are descriptors this function made and still owns.
    unsafe {
        libc::close(release_w);
        libc::close(release_r);
        libc::close(ready_r);
        libc::close(ready_w);
    }
    child
        .join()
        .expect("the spawning thread")
        .expect("the child ran");
    assert!(
        reclaimed.is_some(),
        "a dropped claim stayed held by a child that had not exec'd yet",
    );
}

/// **A claim file the caller cannot open is a port held by somebody else.**
/// Another user's run leaves a claim file this one may not write, and that is
/// the same answer as a held lock: the port is not this claimer's, and the next
/// one may be. An error here would stop the whole claim while ports are free.
#[test]
fn a_claim_file_another_user_made_is_a_port_that_is_held() {
    use std::os::unix::fs::PermissionsExt;

    let dir = scratch("unwritable");
    let first = 31_900;
    let file = dir.join(first.to_string());
    std::fs::write(&file, b"").expect("a claim file");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444))
        .expect("a file nobody may write");
    if skipping_because_a_write_is_never_denied(&file, "a file") {
        return;
    }

    // The lock alone answers that the port is somebody's.
    let alone = Allocator::within(first, first + 1, dir.to_path_buf());
    assert!(
        alone.try_claim(first).expect("not an error").is_none(),
        "a claim file this claimer cannot open was treated as free or as a failure",
    );
    // A range of that one port is exhausted, in words, and not an I/O error.
    assert!(
        matches!(alone.claim(), Err(PortsError::Exhausted { .. })),
        "a port that cannot be claimed stopped the claim with another error",
    );
    // Beside ports that are free, no draw lands on it and none fails because of
    // it, wherever the search starts. The range is wide because a harness on
    // the same machine may be listening on any single port in it.
    for _ in 0..16 {
        let wide = Allocator::within(first, first + 40, dir.to_path_buf());
        let claim = wide.claim().expect("one of the other ports is free");
        assert_ne!(claim.port(), first, "the unwritable claim was handed out");
    }
}

/// **A claim directory nobody may write is an I/O error naming it, and not
/// every port held.**
///
/// Creating a claim file in a directory the claimer may not write is refused
/// with the same kind a single unwritable file is, and treating the two alike
/// reported a whole range as held while no port was. The answer has to name the
/// directory so a person can fix it, for the one port and for the range.
///
/// **It can only run where the process is denied a write**, which a root
/// process never is: the case probes first and says so when it cannot be
/// denied. The rule it exercises is held independently of that by the cases in
/// the library, which feed the classifier an error of the kind and so need no
/// permission at all.
#[test]
fn a_claim_directory_nobody_may_write_is_an_io_error_naming_it() {
    use std::os::unix::fs::PermissionsExt;

    let dir = scratch("unwritable-dir");
    let first = 32_100;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555))
        .expect("a directory nobody may write");
    if skipping_because_a_write_is_never_denied(&dir, "a directory") {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("restore");
        return;
    }

    let allocator = Allocator::within(first, first + 40, dir.to_path_buf());
    let one = allocator
        .try_claim(first)
        .err()
        .expect("a directory that cannot be written is an error and not a held port");
    let range = allocator
        .claim()
        .err()
        .expect("a range in a directory that cannot be written is not exhausted");
    for (what, err) in [("one port", one), ("the range", range)] {
        match err {
            PortsError::Io { what: said, .. } => assert!(
                said.contains(&dir.display().to_string()),
                "the error for {what} must name the directory: {said}",
            ),
            other => panic!("{what} answered {other} and not an I/O error"),
        }
    }

    // The positive the refusal is measured against: the same directory, once it
    // may be written, hands the port out.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("restore");
    assert!(
        allocator
            .try_claim(first)
            .expect("a writable directory is no error")
            .is_some(),
        "the port is free once the directory may be written",
    );
}

/// **A case that panics leaves no directory behind**, including one that made
/// its directory unwritable first. The directory is there while the case runs
/// and a claim file is in it, so a guard that removed nothing would not pass.
#[test]
fn a_scratch_directory_is_gone_after_a_case_that_panics() {
    use std::os::unix::fs::PermissionsExt;

    let seen: std::sync::Mutex<Option<(PathBuf, bool)>> = std::sync::Mutex::new(None);
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let dir = scratch("panics");
        std::fs::write(dir.join("31900"), b"").expect("a claim file");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555))
            .expect("a directory nobody may write");
        *seen.lock().expect("lock") = Some((dir.to_path_buf(), dir.exists()));
        panic!("the case fails");
    }));
    assert!(outcome.is_err(), "the case was meant to panic");
    let (path, existed) = seen.lock().expect("lock").take().expect("the case ran");
    assert!(existed, "the directory was there while the case ran");
    assert!(
        !path.exists(),
        "{} was left behind by a case that panicked",
        path.display()
    );
}
