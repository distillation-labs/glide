//! Live terminal session facade for launching local programs through a PTY.

mod input_parser;
mod line_state;
mod process_scope;
mod pty_session;
mod termination_signals;

use std::ffi::OsString;

use crate::diagnostics::Error;

/// How the child process ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ChildOutcome {
    /// The child exited with this status code.
    Exited(u8),
    /// The child was terminated by this Unix signal.
    Signaled(i32),
}

/// Runs an interactive PTY session until the child exits.
pub(crate) fn run(program: OsString, args: Vec<OsString>) -> Result<ChildOutcome, Error> {
    pty_session::run(program, args)
}
