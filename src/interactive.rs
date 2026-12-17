mod input;
mod line_tracker;
mod session;
mod target;

use std::ffi::OsString;

use crate::error::Error;

pub(crate) fn run(
    program: OsString,
    args: Vec<OsString>,
) -> Result<portable_pty::ExitStatus, Error> {
    target::validate_program(&program)?;
    session::run(program, args)
}
