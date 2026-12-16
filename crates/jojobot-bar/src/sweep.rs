//! **Scratch directories whose owner is gone.**
//!
//! A test process that is killed cannot remove the directories it made. Each
//! kind the tests make carries the number of its maker in its name, and this
//! reads that number strictly: a name it does not fully recognise is not
//! touched. A directory is removed only when the maker is certainly gone and no
//! live process still works inside it. Whatever is uncertain is kept, because a
//! kept directory costs disk and a removed one under a live process costs a
//! run.
//!
//! **A shell's own scratch directory is never removed here.** Its children are
//! reached, but nothing in its name says whether its shell has ended.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// What a sweep did.
#[derive(Debug, Default)]
pub struct Swept {
    /// The directories removed.
    pub removed: Vec<PathBuf>,
    /// The directories of a gone owner that a live process still works in, or
    /// may: the process table could not be listed whole, or the environment of
    /// one live process could not be told.
    pub in_use: Vec<PathBuf>,
    /// The directories that could not be removed, and are left as they were.
    pub failed: Vec<PathBuf>,
}

/// **Whether a process is certainly gone.** A signal of number 0 sends nothing
/// and reports whether the process exists: `ESRCH` is the one answer that says
/// it does not. Any other answer, including `EPERM` for a process of another
/// user, means it exists or cannot be told, and nothing is gone.
///
/// **This does not read `/proc`.** Where `/proc` is mounted with `hidepid`, a
/// process in a child user namespace (a job run through `scripts/ci-root`) sees
/// no entry for a process outside it, not even one of the same user, so an
/// absent entry there says nothing. The signal answers the same in every
/// namespace.
pub fn process_is_gone(pid: u32) -> bool {
    // A number that is zero or not a process number would address a process
    // group: that is not a question about one process.
    let Ok(number) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if number == 0 {
        return false;
    }
    // SAFETY: signal 0 is a check and sends nothing.
    let result = unsafe { libc::kill(number, 0) };
    let error = (result == -1)
        .then(|| std::io::Error::last_os_error().raw_os_error())
        .flatten();
    is_gone_by_signal(result, error)
}

/// **What the answer to a signal 0 says**: gone only for `ESRCH`.
pub fn is_gone_by_signal(result: i32, error: Option<i32>) -> bool {
    result == -1 && error == Some(libc::ESRCH)
}

/// **The number of the process that made a directory, read from its name.**
///
/// Names from [`jojobot_ports::scratch`] use its own parser. The older kinds
/// still made by other harnesses are also recognised:
///
/// - `jojobot-room-<pid>-<stamp>-<nth>`
/// - `jojobot-ports-<tag>-<pid>-<nanos>`, where the tag may hold hyphens
/// - `jojobot-dolt-<pid>-<what>-<nanos>`, where the part between may hold hyphens
/// - `jojobot-store-template-<pid>`
/// - `jojobot-bar-<pid>-<nanos>`, the directory a bar run gives its children
///   (see [`run_root_name`])
///
/// Anything else, including a name with a missing or non-numeric part, is
/// `None`.
fn owner_of(name: &str) -> Option<u32> {
    if let Some(pid) = jojobot_ports::scratch::owner(name) {
        return Some(pid);
    }
    let number = |part: &str| -> Option<u32> {
        (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    let all_digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = name.strip_prefix("jojobot-room-") {
        let parts: Vec<&str> = rest.split('-').collect();
        return match parts.as_slice() {
            [pid, stamp, nth] if all_digits(stamp) && all_digits(nth) => number(pid),
            _ => None,
        };
    }
    if let Some(rest) = name.strip_prefix("jojobot-ports-") {
        let mut from_the_right = rest.rsplitn(3, '-');
        let (nanos, pid, tag) = (
            from_the_right.next()?,
            from_the_right.next()?,
            from_the_right.next()?,
        );
        return (all_digits(nanos) && !tag.is_empty())
            .then(|| number(pid))
            .flatten();
    }
    if let Some(rest) = name.strip_prefix("jojobot-dolt-") {
        let (pid, rest) = rest.split_once('-')?;
        let (what, nanos) = rest.rsplit_once('-')?;
        return (all_digits(nanos) && !what.is_empty())
            .then(|| number(pid))
            .flatten();
    }
    if let Some(pid) = name.strip_prefix("jojobot-store-template-") {
        return number(pid);
    }
    if let Some(rest) = name.strip_prefix("jojobot-bar-") {
        let (pid, nanos) = rest.split_once('-')?;
        return all_digits(nanos).then(|| number(pid)).flatten();
    }
    None
}

/// **What the directory a bar run gives its children is called.** Everything a
/// run's test processes make in the temp directory goes under it, and the run
/// removes it when it ends. A run that is killed leaves it, and the name says
/// whose it was, so the next run's sweep can tell.
pub fn run_root_name(pid: u32, nanos: u128) -> String {
    format!("jojobot-bar-{pid}-{nanos}")
}

/// Every directory in `dir` that this sweep may judge, with its owner's number:
/// a real directory (a link is not followed) made by the same user as `dir`.
fn candidates_in(dir: &Path, user: u32, found: &mut Vec<(PathBuf, u32)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.path().symlink_metadata() else {
            continue;
        };
        if !meta.is_dir() || meta.uid() != user {
            continue;
        }
        let name = entry.file_name();
        if let Some(pid) = owner_of(&name.to_string_lossy()) {
            found.push((entry.path(), pid));
        }
    }
}

/// What every live process is working in or has been told about: its working
/// directory, each word of its command line and the temp directory it holds. A
/// server a run started keeps the temp directory that run gave it, and a build
/// fails once that directory is gone, so a directory held as one is in use
/// whatever its cwd and arguments say. One read of the process table, however
/// many directories are judged against it.
///
/// `None` when this cannot be told, so any directory may be held: the process
/// table cannot be listed, or a live process that may act as `user` has an
/// environment that reads empty or cannot be read. A process that is starting a
/// program reads that way, and so does one that is not dumpable.
fn where_processes_work(processes: &Path, user: u32) -> Option<Vec<String>> {
    let listing = std::fs::read_dir(processes).ok()?;
    places_of(listing.map(|entry| entry.map(|entry| entry.path())), user)
}

/// The places of the processes `entries` lists, or `None` as above. An entry
/// that cannot be read is a process nothing is known about.
fn places_of(
    entries: impl Iterator<Item = std::io::Result<PathBuf>>,
    user: u32,
) -> Option<Vec<String>> {
    let mut places = Vec::new();
    for entry in entries {
        let process = entry.ok()?;
        let is_process = process
            .file_name()
            .is_some_and(|name| name.to_string_lossy().bytes().all(|b| b.is_ascii_digit()));
        if !is_process {
            continue;
        }
        match std::fs::read(process.join("environ")) {
            Ok(environment) if !environment.is_empty() => {
                for variable in environment.split(|b| *b == 0) {
                    if let Some(held) = variable.strip_prefix(b"TMPDIR=") {
                        places.push(String::from_utf8_lossy(held).into_owned());
                    }
                }
            }
            _ if may_hold(&process, user) => return None,
            _ => {}
        }
        if let Ok(cwd) = std::fs::read_link(process.join("cwd")) {
            places.push(cwd.to_string_lossy().into_owned());
        }
        if let Ok(command) = std::fs::read(process.join("cmdline")) {
            for word in command.split(|b| *b == 0) {
                if !word.is_empty() {
                    places.push(String::from_utf8_lossy(word).into_owned());
                }
            }
        }
    }
    Some(places)
}

/// **Whether a process whose environment cannot be told may still hold a
/// directory of `user`.** Three answers rule it out: it has ended, none of its
/// four user numbers is `user`, or it has no memory of its own and no other
/// thread, as a kernel thread and a zombie do. A process whose main thread ended
/// reads with no memory while its other threads run, and they are not listed in
/// the process table.
fn may_hold(process: &Path, user: u32) -> bool {
    let status = match std::fs::read_to_string(process.join("status")) {
        Ok(status) => status,
        // A process that ends between the two reads answers one of these.
        Err(e) => {
            return e.kind() != std::io::ErrorKind::NotFound
                && e.raw_os_error() != Some(libc::ESRCH);
        }
    };
    // The real, effective, saved and filesystem numbers: a process acts as, or
    // can return to, any of them.
    let another_users = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .is_some_and(|numbers| {
            let numbers: Vec<_> = numbers.split_whitespace().map(str::parse::<u32>).collect();
            numbers.len() == 4 && numbers.iter().all(|n| matches!(n, Ok(n) if *n != user))
        });
    let threads = status
        .lines()
        .find_map(|line| line.strip_prefix("Threads:"))
        .and_then(|count| count.trim().parse::<u32>().ok());
    !another_users && (status.lines().any(|line| line.starts_with("VmSize:")) || threads != Some(1))
}

/// **Remove the scratch directories under `parent`, and one level inside each
/// `nix-shell.*` directory there, whose owner `gone` says is gone and that no
/// live process works in.**
pub fn sweep_orphans(parent: &Path, gone: &dyn Fn(u32) -> bool) -> Swept {
    match parent.metadata() {
        Ok(meta) => sweep_orphans_of(parent, meta.uid(), gone),
        Err(_) => Swept::default(),
    }
}

/// **The same sweep, for the directories `user` made.** A directory such as the
/// memory-backed one is owned by root and shared, so the user who made the
/// scratch directories in it is not the user who owns it.
pub fn sweep_orphans_of(parent: &Path, user: u32, gone: &dyn Fn(u32) -> bool) -> Swept {
    sweep_orphans_among(parent, user, gone, &process_table())
}

/// **The process table a run's sweep reads**: the kernel's, unless
/// `BAR_PROCESS_TABLE` names another. Over the kernel's, any same-user process
/// that is starting a program keeps every directory, so a case that drives the
/// bar binary names a table of its own.
fn process_table() -> PathBuf {
    std::env::var_os("BAR_PROCESS_TABLE").map_or_else(|| PathBuf::from("/proc"), PathBuf::from)
}

/// The same sweep over the process table at `processes`.
pub fn sweep_orphans_among(
    parent: &Path,
    user: u32,
    gone: &dyn Fn(u32) -> bool,
    processes: &Path,
) -> Swept {
    let mut swept = Swept::default();
    let mut found = Vec::new();
    candidates_in(parent, user, &mut found);
    if let Ok(entries) = std::fs::read_dir(parent) {
        for entry in entries.flatten() {
            let is_shell = entry
                .file_name()
                .to_string_lossy()
                .starts_with("nix-shell.");
            let real = entry
                .path()
                .symlink_metadata()
                .is_ok_and(|meta| meta.is_dir());
            if is_shell && real {
                candidates_in(&entry.path(), user, &mut found);
            }
        }
    }
    found.retain(|(_, pid)| gone(*pid));
    if found.is_empty() {
        return swept;
    }
    let Some(places) = where_processes_work(processes, user) else {
        swept.in_use = found.into_iter().map(|(dir, _)| dir).collect();
        return swept;
    };
    for (dir, _) in found {
        let shown = dir.to_string_lossy();
        if places.iter().any(|place| place.contains(shown.as_ref())) {
            swept.in_use.push(dir);
            continue;
        }
        // A directory a case made unwritable cannot be emptied until it can be.
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755));
        match std::fs::remove_dir_all(&dir) {
            // Another sweep, or its owner, got there first.
            Ok(()) => swept.removed.push(dir),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => swept.failed.push(dir),
        }
    }
    swept
}

#[cfg(test)]
mod listing_tests {
    use super::places_of;

    /// **An entry that cannot be read leaves the processes unknown.** A listing
    /// that fails part of the way has not named every process. The same listing
    /// without the failure is read.
    #[test]
    fn a_process_entry_that_cannot_be_read_leaves_the_places_unknown() {
        let failed = [Err(std::io::Error::from_raw_os_error(libc::EIO))];

        assert_eq!(places_of(failed.into_iter(), 1), None);
        assert_eq!(places_of(std::iter::empty(), 1), Some(Vec::new()));
    }
}

#[cfg(test)]
mod signal_tests {
    use super::is_gone_by_signal;

    /// **Only `ESRCH` is gone.** A process that exists answers 0, and one of
    /// another user answers `EPERM`: both are kept.
    #[test]
    fn only_a_no_such_process_answer_is_gone() {
        assert!(is_gone_by_signal(-1, Some(libc::ESRCH)));
        assert!(!is_gone_by_signal(0, None));
        assert!(!is_gone_by_signal(-1, Some(libc::EPERM)));
        assert!(!is_gone_by_signal(-1, None));
    }
}
