//! Process-scoped capture and restoration of live-session termination signals.

use std::io;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::diagnostics::Error;

static PENDING_SIGNAL: AtomicI32 = AtomicI32::new(0);

#[cfg(unix)]
const TERMINATION_SIGNALS: [libc::c_int; 4] =
    [libc::SIGHUP, libc::SIGINT, libc::SIGTERM, libc::SIGQUIT];

/// Restores prior Unix signal dispositions when the live session ends.
pub(super) struct TerminationSignalGuard {
    #[cfg(unix)]
    previous: Vec<PreviousDisposition>,
}

impl TerminationSignalGuard {
    /// Installs signal capture, rolling back dispositions installed before failure.
    pub(super) fn install() -> Result<Self, Error> {
        PENDING_SIGNAL.store(0, Ordering::Relaxed);

        #[cfg(unix)]
        {
            let mut action = unsafe {
                // SAFETY: zero is a valid starting representation for sigaction before its fields are initialized.
                std::mem::zeroed::<libc::sigaction>()
            };
            action.sa_sigaction = record_termination_signal as *const () as libc::sighandler_t;
            action.sa_flags = 0;
            let mask_result = unsafe {
                // SAFETY: action.sa_mask is writable and points to a valid sigset_t.
                libc::sigemptyset(&mut action.sa_mask)
            };
            if mask_result == -1 {
                return Err(Error::operation(
                    "failed to initialize interactive termination signal mask",
                    io::Error::last_os_error(),
                ));
            }

            let mut previous = Vec::with_capacity(TERMINATION_SIGNALS.len());
            for signal in TERMINATION_SIGNALS {
                let mut old_action = std::mem::MaybeUninit::<libc::sigaction>::uninit();
                let result = unsafe {
                    // SAFETY: action is initialized and old_action provides writable storage for the prior disposition.
                    libc::sigaction(signal, &action, old_action.as_mut_ptr())
                };
                if result == -1 {
                    let error = io::Error::last_os_error();
                    restore_dispositions(&previous);
                    return Err(Error::operation(
                        "failed to install interactive termination signal handler",
                        error,
                    ));
                }
                previous.push(PreviousDisposition {
                    signal,
                    action: unsafe {
                        // SAFETY: sigaction initialized old_action when it returned success.
                        old_action.assume_init()
                    },
                });
            }
            Ok(Self { previous })
        }

        #[cfg(not(unix))]
        {
            Ok(Self {})
        }
    }
}

impl Drop for TerminationSignalGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        restore_dispositions(&self.previous);
        PENDING_SIGNAL.store(0, Ordering::Relaxed);
    }
}

#[cfg(unix)]
struct PreviousDisposition {
    signal: libc::c_int,
    action: libc::sigaction,
}

#[cfg(unix)]
extern "C" fn record_termination_signal(signal: libc::c_int) {
    let _ = PENDING_SIGNAL.compare_exchange(0, signal, Ordering::Relaxed, Ordering::Relaxed);
}

#[cfg(unix)]
fn restore_dispositions(previous: &[PreviousDisposition]) {
    for disposition in previous.iter().rev() {
        unsafe {
            // SAFETY: the saved sigaction was returned by sigaction for this signal.
            libc::sigaction(
                disposition.signal,
                &disposition.action,
                std::ptr::null_mut(),
            );
        }
    }
}

/// Atomically takes the first signal recorded since installation or the last take.
pub(super) fn take_pending_signal() -> Option<i32> {
    let signal = PENDING_SIGNAL.swap(0, Ordering::Relaxed);
    (signal != 0).then_some(signal)
}

/// Converts a captured termination signal into a user-facing session error.
pub(super) fn termination_error(signal: i32) -> Error {
    let name = match signal {
        #[cfg(unix)]
        libc::SIGHUP => "SIGHUP",
        #[cfg(unix)]
        libc::SIGINT => "SIGINT",
        #[cfg(unix)]
        libc::SIGTERM => "SIGTERM",
        #[cfg(unix)]
        libc::SIGQUIT => "SIGQUIT",
        _ => "termination signal",
    };
    Error::operation_message(
        "interactive session terminated by signal",
        format!("received {name}"),
    )
}

#[cfg(test)]
mod tests {
    use super::termination_error;

    #[cfg(unix)]
    #[test]
    fn termination_diagnostic_names_each_handled_signal() {
        assert_eq!(
            termination_error(libc::SIGHUP).to_string(),
            "interactive session terminated by signal: received SIGHUP"
        );
        assert_eq!(
            termination_error(libc::SIGTERM).to_string(),
            "interactive session terminated by signal: received SIGTERM"
        );
        assert_eq!(
            termination_error(libc::SIGINT).to_string(),
            "interactive session terminated by signal: received SIGINT"
        );
        assert_eq!(
            termination_error(libc::SIGQUIT).to_string(),
            "interactive session terminated by signal: received SIGQUIT"
        );
    }

    #[test]
    fn unknown_termination_signal_has_a_diagnostic() {
        assert_eq!(
            termination_error(-1).to_string(),
            "interactive session terminated by signal: received termination signal"
        );
    }
}
