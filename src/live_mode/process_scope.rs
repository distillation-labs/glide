//! Tracks a live session's descendants so cleanup avoids PID reuse and escaped children.
//!
//! On macOS, process start times augment PIDs to prevent a recycled PID from being
//! mistaken for a previously tracked descendant.

#[cfg(any(target_os = "macos", test))]
use std::collections::BTreeMap;
#[cfg(target_os = "macos")]
use std::collections::{HashSet, VecDeque};
use std::io;

#[cfg(any(target_os = "macos", test))]
/// Stable identity for a process across repeated PID lookups.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct ProcessIdentity {
    pid: i32,
    start_seconds: u64,
    start_microseconds: u64,
}

#[cfg(any(target_os = "macos", test))]
impl ProcessIdentity {
    fn matches(self, other: Self) -> bool {
        self == other
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(Default)]
struct TrackedProcesses {
    processes: BTreeMap<i32, ProcessIdentity>,
}

#[cfg(any(target_os = "macos", test))]
impl TrackedProcesses {
    fn record(&mut self, identity: ProcessIdentity) {
        self.processes.insert(identity.pid, identity);
    }

    fn contains_identity(&self, identity: ProcessIdentity) -> bool {
        self.processes
            .get(&identity.pid)
            .is_some_and(|tracked| tracked.matches(identity))
    }
}

/// The child process tree observed during one live session.
pub(super) struct ProcessScope {
    #[cfg(target_os = "macos")]
    root: Option<ProcessIdentity>,
    #[cfg(any(target_os = "macos", test))]
    tracked: TrackedProcesses,
}

impl ProcessScope {
    /// Captures the root identity used to discover descendants.
    pub(super) fn new(root_pid: u32) -> io::Result<Self> {
        #[cfg(target_os = "macos")]
        {
            let root_pid = i32::try_from(root_pid)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
            let root = process_info(root_pid)?.map(|root| root.identity);
            Ok(Self {
                root,
                tracked: TrackedProcesses::default(),
            })
        }

        #[cfg(not(target_os = "macos"))]
        {
            let _ = root_pid;
            Ok(Self {
                #[cfg(test)]
                tracked: TrackedProcesses::default(),
            })
        }
    }

    /// Expands the tracked tree while parent and child identities still match.
    pub(super) fn refresh(&mut self) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            let mut queue = VecDeque::new();
            if let Some(root) = self.root {
                queue.push_back(root.pid);
            }
            queue.extend(self.tracked.processes.keys().copied());
            let mut visited = HashSet::new();

            while let Some(parent_pid) = queue.pop_front() {
                if !visited.insert(parent_pid) {
                    continue;
                }
                let expected_parent = match self.root.filter(|root| parent_pid == root.pid) {
                    Some(root) => root,
                    None => {
                        let Some(identity) = self.tracked.processes.get(&parent_pid).copied()
                        else {
                            continue;
                        };
                        identity
                    }
                };
                let Some(parent) = process_info(parent_pid)? else {
                    continue;
                };
                if !parent.identity.matches(expected_parent) {
                    continue;
                }

                for child_pid in list_children(parent_pid)? {
                    let Some(child) = process_info(child_pid)? else {
                        continue;
                    };
                    if child.parent_pid != parent_pid
                        || self.root.is_some_and(|root| child.identity.pid == root.pid)
                    {
                        continue;
                    }
                    self.tracked.record(child.identity);
                    queue.push_back(child_pid);
                    if self.tracked.processes.len() > MAX_TRACKED_PROCESSES {
                        return Err(io::Error::new(
                            io::ErrorKind::OutOfMemory,
                            "interactive descendant limit exceeded",
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// Reports whether any tracked descendant still has its original identity.
    pub(super) fn has_live_descendants(&self) -> io::Result<bool> {
        #[cfg(target_os = "macos")]
        {
            for identity in self.tracked.processes.values().copied() {
                if process_info(identity.pid)?
                    .is_some_and(|current| self.tracked.contains_identity(current.identity))
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Signals descendants only after revalidating their process identities.
    pub(super) fn signal_tracked(&self, signal: i32, cleanup_errors: &mut Vec<String>) {
        #[cfg(target_os = "macos")]
        {
            for identity in self.tracked.processes.values().copied() {
                match process_info(identity.pid) {
                    Ok(Some(current)) if self.tracked.contains_identity(current.identity) => {}
                    Ok(_) => continue,
                    Err(error) => {
                        cleanup_errors.push(format!(
                            "failed to verify interactive descendant {}: {error}",
                            identity.pid
                        ));
                        continue;
                    }
                }
                let result = unsafe {
                    // SAFETY: the PID is signalled only after its current start time matches the tracked identity.
                    libc::kill(identity.pid, signal)
                };
                if result == -1 {
                    let error = io::Error::last_os_error();
                    if error.raw_os_error() != Some(libc::ESRCH) {
                        cleanup_errors.push(format!(
                            "failed to signal interactive descendant {}: {error}",
                            identity.pid
                        ));
                    }
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (signal, cleanup_errors);
        }
    }

    #[cfg(test)]
    fn record_for_test(&mut self, identity: ProcessIdentity) {
        self.tracked.record(identity);
    }
}

#[cfg(target_os = "macos")]
const MAX_TRACKED_PROCESSES: usize = 16_384;

#[cfg(target_os = "macos")]
struct ProcessInfo {
    identity: ProcessIdentity,
    parent_pid: i32,
}

#[cfg(target_os = "macos")]
/// Reads a process identity and parent PID from macOS process metadata.
fn process_info(pid: i32) -> io::Result<Option<ProcessInfo>> {
    use std::mem::{size_of, MaybeUninit};

    if pid <= 0 {
        return Ok(None);
    }

    let mut info = MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let result = unsafe {
        // SAFETY: info points to writable storage sized for PROC_PIDTBSDINFO.
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            i32::try_from(size_of::<libc::proc_bsdinfo>()).expect("process info size fits c_int"),
        )
    };
    if result == -1 {
        let error = io::Error::last_os_error();
        if matches!(error.raw_os_error(), Some(libc::ESRCH | libc::EINVAL)) {
            return Ok(None);
        }
        return Err(error);
    }
    if result == 0 {
        return Ok(None);
    }
    if result as usize != size_of::<libc::proc_bsdinfo>() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "process info returned an unexpected structure size",
        ));
    }
    let info = unsafe {
        // SAFETY: proc_pidinfo returned the full structure size.
        info.assume_init()
    };
    let info_pid = i32::try_from(info.pbi_pid)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if info_pid != pid {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "process info returned a different process id",
        ));
    }
    Ok(Some(ProcessInfo {
        identity: ProcessIdentity {
            pid: info_pid,
            start_seconds: info.pbi_start_tvsec,
            start_microseconds: info.pbi_start_tvusec,
        },
        parent_pid: i32::try_from(info.pbi_ppid)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
    }))
}

#[cfg(target_os = "macos")]
/// Lists bounded child PIDs, retrying as process fan-out changes.
fn list_children(parent_pid: i32) -> io::Result<Vec<i32>> {
    use std::mem::size_of;

    let hint = unsafe {
        // SAFETY: a null buffer with zero capacity requests the required child-list byte capacity.
        libc::proc_listchildpids(parent_pid, std::ptr::null_mut(), 0)
    };
    if hint == -1 {
        let error = io::Error::last_os_error();
        if matches!(error.raw_os_error(), Some(libc::ESRCH | libc::EINVAL)) {
            return Ok(Vec::new());
        }
        return Err(error);
    }
    let hinted_count = usize::try_from(hint)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
        / size_of::<libc::pid_t>();
    let mut pids = vec![0_i32; hinted_count.clamp(128, MAX_TRACKED_PROCESSES)];
    loop {
        let byte_count = pids
            .len()
            .checked_mul(size_of::<i32>())
            .and_then(|size| i32::try_from(size).ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "child list is too large"))?;
        let result = unsafe {
            // SAFETY: pids is writable storage and byte_count is its exact byte capacity.
            libc::proc_listchildpids(parent_pid, pids.as_mut_ptr().cast(), byte_count)
        };
        if result == -1 {
            let error = io::Error::last_os_error();
            if matches!(error.raw_os_error(), Some(libc::ESRCH | libc::EINVAL)) {
                return Ok(Vec::new());
            }
            return Err(error);
        }
        let count = usize::try_from(result)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if count < pids.len() {
            pids.truncate(count);
            return Ok(pids);
        }
        if pids.len() >= MAX_TRACKED_PROCESSES {
            return Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "interactive child list limit exceeded",
            ));
        }
        pids.resize((pids.len() * 2).min(MAX_TRACKED_PROCESSES), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::{ProcessIdentity, ProcessScope};

    fn identity(pid: i32, start_seconds: u64) -> ProcessIdentity {
        ProcessIdentity {
            pid,
            start_seconds,
            start_microseconds: 7,
        }
    }

    #[test]
    fn process_identity_rejects_reused_pid_with_a_different_start_time() {
        assert!(identity(42, 100).matches(identity(42, 100)));
        assert!(!identity(42, 100).matches(identity(42, 101)));
        assert!(!identity(42, 100).matches(identity(43, 100)));
    }

    #[test]
    fn descendant_tracking_is_by_identity_not_process_group_or_session() {
        let mut scope = ProcessScope {
            #[cfg(target_os = "macos")]
            root: Some(identity(10, 1)),
            tracked: super::TrackedProcesses::default(),
        };
        let moved_descendant = identity(42, 100);
        scope.record_for_test(moved_descendant);

        assert!(scope.tracked.contains_identity(moved_descendant));
        assert!(!scope.tracked.contains_identity(identity(42, 101)));
    }
}
