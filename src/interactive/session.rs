use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::thread::{self, JoinHandle};

use crossterm::terminal::{self, disable_raw_mode, enable_raw_mode};
use portable_pty::{native_pty_system, Child, CommandBuilder, ExitStatus, MasterPty, PtySize};

use super::input::{self, InputAction, InputEvent, InputParser, InputPoll};
use super::line_tracker::LineTracker;
use crate::error::Error;
use crate::spell::SpellEngine;

pub(super) fn run(program: OsString, args: Vec<OsString>) -> Result<ExitStatus, Error> {
    let mut raw_mode = Some(RawModeGuard::acquire()?);
    let result = run_with_guard(program, args, &mut raw_mode);
    let restore_result = raw_mode.as_mut().map(RawModeGuard::restore).transpose();

    match (result, restore_result) {
        (Ok(status), Ok(_)) => Ok(status),
        (Ok(_), Err(restore_error)) => Err(restore_error),
        (Err(primary), Ok(_)) => Err(primary),
        (Err(primary), Err(restore_error)) => Err(Error::operation_message(
            "interactive operation failed and raw-mode restoration failed",
            format!("{primary}; cleanup: {restore_error}"),
        )),
    }
}

fn run_with_guard(
    program: OsString,
    args: Vec<OsString>,
    raw_mode: &mut Option<RawModeGuard>,
) -> Result<ExitStatus, Error> {
    let initial_size = current_pty_size()?;
    let pty_system = native_pty_system();
    let pair = pty_system.openpty(initial_size).map_err(|error| {
        Error::pty(
            "failed to open interactive PTY",
            error.into_boxed_dyn_error(),
        )
    })?;
    let portable_pty::PtyPair { master, slave } = pair;
    let reader = master
        .try_clone_reader()
        .map_err(|error| Error::pty("failed to open PTY reader", error.into_boxed_dyn_error()))?;
    let writer = master
        .take_writer()
        .map_err(|error| Error::pty("failed to open PTY writer", error.into_boxed_dyn_error()))?;

    let mut command = CommandBuilder::new(program);
    command.args(args);
    let child = slave.spawn_command(command).map_err(|error| {
        Error::pty(
            "failed to spawn interactive program",
            error.into_boxed_dyn_error(),
        )
    })?;

    let Some(raw_mode) = raw_mode.take() else {
        let mut child = child;
        let mut cleanup = Vec::new();
        if let Err(error) = child.kill() {
            cleanup.push(format!("failed to kill child: {error}"));
        }
        if let Err(error) = child.wait() {
            cleanup.push(format!("failed to reap child: {error}"));
        }
        return Err(Error::operation_message(
            "interactive session initialization failed",
            if cleanup.is_empty() {
                String::from("raw mode guard was already transferred")
            } else {
                format!(
                    "raw mode guard was already transferred; {}",
                    cleanup.join("; ")
                )
            },
        ));
    };
    let session = Session::new(child, master, writer, raw_mode, initial_size);
    drop(slave);
    session.run(reader)
}

struct Session {
    child: Option<Box<dyn Child + Send + Sync>>,
    master: Option<Box<dyn MasterPty + Send>>,
    writer: Option<Box<dyn Write + Send>>,
    output_thread: Option<JoinHandle<io::Result<()>>>,
    raw_mode: Option<RawModeGuard>,
    terminal_size: PtySize,
    tracker: LineTracker,
    parser: InputParser,
    spell_engine: SpellEngine,
}

impl Session {
    fn new(
        child: Box<dyn Child + Send + Sync>,
        master: Box<dyn MasterPty + Send>,
        writer: Box<dyn Write + Send>,
        raw_mode: RawModeGuard,
        terminal_size: PtySize,
    ) -> Self {
        Self {
            child: Some(child),
            master: Some(master),
            writer: Some(writer),
            output_thread: None,
            raw_mode: Some(raw_mode),
            terminal_size,
            tracker: LineTracker::default(),
            parser: InputParser::default(),
            spell_engine: SpellEngine::new(),
        }
    }

    fn run(mut self, reader: Box<dyn Read + Send>) -> Result<ExitStatus, Error> {
        let output_thread = match thread::Builder::new()
            .name(String::from("glide-pty-output"))
            .spawn(move || copy_pty_output(reader))
        {
            Ok(thread) => thread,
            Err(error) => {
                return self.complete(Err(Error::operation(
                    "failed to start PTY output thread",
                    error,
                )));
            }
        };
        self.output_thread = Some(output_thread);

        let result = self.event_loop();
        self.complete(result)
    }

    fn event_loop(&mut self) -> Result<ExitStatus, Error> {
        loop {
            match input::poll_input()? {
                InputPoll::Bytes(bytes) => {
                    for byte in bytes {
                        for event in self.parser.push(byte) {
                            self.handle_event(event)?;
                        }
                    }
                }
                InputPoll::Timeout => {
                    if let Some(event) = self.parser.timeout() {
                        self.handle_event(event)?;
                    }
                }
                InputPoll::Closed => {
                    return Err(Error::operation_message(
                        "interactive host input closed",
                        String::from("stdin reached end of file"),
                    ));
                }
            }

            self.resize_if_needed()?;
            if let Some(status) = self
                .child
                .as_mut()
                .ok_or_else(|| {
                    Error::operation_message(
                        "interactive session failed",
                        String::from("child process handle is unavailable"),
                    )
                })?
                .try_wait()
                .map_err(|error| Error::operation("failed to poll interactive child", error))?
            {
                return preserve_child_status(status);
            }
            self.check_output_thread()?;
        }
    }

    fn check_output_thread(&mut self) -> Result<(), Error> {
        let finished = self
            .output_thread
            .as_ref()
            .is_some_and(JoinHandle::is_finished);
        if !finished {
            return Ok(());
        }

        match self.output_thread.take() {
            Some(output_thread) => match output_thread.join() {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(Error::operation("PTY output failed", error)),
                Err(_) => Err(Error::WorkerPanic {
                    worker: "PTY output",
                }),
            },
            None => Ok(()),
        }
    }

    fn handle_event(&mut self, event: InputEvent) -> Result<(), Error> {
        match event.action {
            InputAction::Space => {
                if let Some((start, end, word)) = self.tracker.current_word() {
                    let suggestion =
                        self.spell_engine
                            .suggest_prompt_word(&word)
                            .map_err(|error| {
                                Error::operation("prompt spelling suggestion failed", error)
                            })?;
                    if let Some(replacement) = suggestion.filter(|value| value != &word) {
                        let mut corrected = Vec::new();
                        corrected.extend(std::iter::repeat(0x08).take(end - start));
                        corrected.extend_from_slice(replacement.as_bytes());
                        corrected.push(b' ');
                        write_and_flush(
                            self.writer
                                .as_mut()
                                .ok_or_else(|| {
                                    Error::operation_message(
                                        "writing to interactive child failed",
                                        String::from("PTY writer is unavailable"),
                                    )
                                })?
                                .as_mut(),
                            &mut self.tracker,
                            &corrected,
                        )?;
                        self.tracker.replace_range(start, end, &replacement);
                        self.tracker.insert(' ');
                        return Ok(());
                    }
                }
                self.forward(event.bytes, InputAction::Space)
            }
            action => self.forward(event.bytes, action),
        }
    }

    fn forward(&mut self, bytes: Vec<u8>, action: InputAction) -> Result<(), Error> {
        write_and_flush(
            self.writer
                .as_mut()
                .ok_or_else(|| {
                    Error::operation_message(
                        "writing to interactive child failed",
                        String::from("PTY writer is unavailable"),
                    )
                })?
                .as_mut(),
            &mut self.tracker,
            &bytes,
        )?;

        match action {
            InputAction::Insert(ch) => self.tracker.insert(ch),
            InputAction::Space => self.tracker.insert(' '),
            InputAction::Enter | InputAction::CtrlC => self.tracker.reset(),
            InputAction::Backspace => self.tracker.backspace(),
            InputAction::Left => self.tracker.move_left(),
            InputAction::Right => self.tracker.move_right(),
            InputAction::Delete => self.tracker.delete(),
            InputAction::Home => self.tracker.home(),
            InputAction::End => self.tracker.end(),
            InputAction::Unknown => self.tracker.invalidate(),
        }
        Ok(())
    }

    fn resize_if_needed(&mut self) -> Result<(), Error> {
        let next_size = current_pty_size()?;
        if next_size != self.terminal_size {
            self.master
                .as_ref()
                .ok_or_else(|| {
                    Error::operation_message(
                        "resizing interactive PTY failed",
                        String::from("PTY master is unavailable"),
                    )
                })?
                .resize(next_size)
                .map_err(|error| {
                    Error::pty(
                        "failed to resize interactive PTY",
                        error.into_boxed_dyn_error(),
                    )
                })?;
            self.terminal_size = next_size;
        }
        Ok(())
    }

    fn complete(&mut self, result: Result<ExitStatus, Error>) -> Result<ExitStatus, Error> {
        let mut cleanup_errors = Vec::new();
        if result.is_err() {
            self.terminate_and_reap(&mut cleanup_errors);
        }

        drop(self.writer.take());
        if let Some(output_thread) = self.output_thread.take() {
            match output_thread.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => cleanup_errors.push(format!("PTY output failed: {error}")),
                Err(_) => cleanup_errors.push(String::from("PTY output thread panicked")),
            }
        }
        if let Some(raw_mode) = self.raw_mode.as_mut() {
            if let Err(error) = raw_mode.restore() {
                cleanup_errors.push(error.to_string());
            }
        }
        self.raw_mode.take();
        self.master.take();
        self.child.take();
        with_cleanup_errors(result, cleanup_errors)
    }

    fn terminate_and_reap(&mut self, cleanup_errors: &mut Vec<String>) {
        let Some(child) = self.child.as_mut() else {
            return;
        };

        let already_exited = match child.try_wait() {
            Ok(Some(_)) => true,
            Ok(None) => false,
            Err(error) => {
                cleanup_errors.push(format!("failed to check child before cleanup: {error}"));
                false
            }
        };
        let group_signalled = signal_pty_process_group(self.master.as_deref(), cleanup_errors);
        if !group_signalled {
            if already_exited {
                cleanup_errors.push(String::from(
                    "could not safely signal the PTY process group after child exit",
                ));
            } else {
                if let Err(error) = child.kill() {
                    cleanup_errors.push(format!("failed to kill interactive child: {error}"));
                }
            }
        }
        if !already_exited {
            if let Err(error) = child.wait() {
                cleanup_errors.push(format!("failed to reap interactive child: {error}"));
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.child.is_some()
            || self.master.is_some()
            || self.writer.is_some()
            || self.output_thread.is_some()
            || self.raw_mode.is_some()
        {
            let _ = self.complete(Err(Error::operation_message(
                "interactive session dropped before cleanup",
                String::from("best-effort cleanup was required"),
            )));
        }
    }
}

struct RawModeGuard {
    changed: bool,
}

impl RawModeGuard {
    fn acquire() -> Result<Self, Error> {
        let was_raw = terminal::is_raw_mode_enabled()
            .map_err(|error| Error::operation("failed to inspect terminal raw mode", error))?;
        if was_raw {
            return Ok(Self { changed: false });
        }
        enable_raw_mode()
            .map_err(|error| Error::operation("failed to enable terminal raw mode", error))?;
        Ok(Self { changed: true })
    }

    fn restore(&mut self) -> Result<(), Error> {
        if self.changed {
            disable_raw_mode()
                .map_err(|error| Error::operation("failed to restore terminal raw mode", error))?;
            self.changed = false;
        }
        Ok(())
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        if self.changed {
            let _ = disable_raw_mode();
            self.changed = false;
        }
    }
}

fn current_pty_size() -> Result<PtySize, Error> {
    terminal::size()
        .map(size_to_pty)
        .map_err(|error| Error::operation("failed to read terminal size", error))
}

fn size_to_pty((cols, rows): (u16, u16)) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn preserve_child_status(status: ExitStatus) -> Result<ExitStatus, Error> {
    Ok(status)
}

fn with_cleanup_errors(
    result: Result<ExitStatus, Error>,
    cleanup_errors: Vec<String>,
) -> Result<ExitStatus, Error> {
    if cleanup_errors.is_empty() {
        return result;
    }
    let cleanup = cleanup_errors.join("; ");
    match result {
        Ok(_) => Err(Error::operation_message(
            "interactive cleanup failed",
            cleanup,
        )),
        Err(primary) => Err(Error::operation_message(
            "interactive operation failed and cleanup reported additional errors",
            format!("{primary}; cleanup: {cleanup}"),
        )),
    }
}

fn write_and_flush(
    writer: &mut dyn Write,
    tracker: &mut LineTracker,
    bytes: &[u8],
) -> Result<(), Error> {
    let result = writer.write_all(bytes).and_then(|()| writer.flush());
    if let Err(error) = result {
        tracker.invalidate();
        return Err(Error::operation("failed to write input to PTY", error));
    }
    Ok(())
}

fn copy_pty_output(mut reader: Box<dyn Read + Send>) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    let mut buffer = [0u8; 4096];
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(error) if is_pty_eof(&error) => return Ok(()),
            Err(error) => return Err(error),
        };
        stdout.write_all(&buffer[..count])?;
        stdout.flush()?;
    }
}

#[cfg(unix)]
fn is_pty_eof(error: &io::Error) -> bool {
    error.raw_os_error() == Some(libc::EIO)
}

#[cfg(not(unix))]
fn is_pty_eof(_error: &io::Error) -> bool {
    false
}

#[cfg(unix)]
fn signal_pty_process_group(
    master: Option<&(dyn MasterPty + Send)>,
    cleanup_errors: &mut Vec<String>,
) -> bool {
    use std::io;

    let Some(process_group) = master.and_then(|master| master.process_group_leader()) else {
        return false;
    };
    let current_group = unsafe {
        // SAFETY: getpgrp has no arguments and only reads the calling process group.
        libc::getpgrp()
    };
    if process_group <= 0 || process_group == current_group {
        return false;
    }

    for (index, signal) in [libc::SIGHUP, libc::SIGTERM].into_iter().enumerate() {
        let result = unsafe {
            // SAFETY: the negative pid targets only the validated PTY process group.
            libc::kill(-process_group, signal)
        };
        if result == -1 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                cleanup_errors.push(format!("failed to signal PTY process group: {error}"));
                return false;
            }
            return index == 1;
        }
    }
    true
}

#[cfg(not(unix))]
fn signal_pty_process_group(
    _master: Option<&(dyn MasterPty + Send)>,
    _cleanup_errors: &mut Vec<String>,
) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::{preserve_child_status, size_to_pty, write_and_flush};
    use crate::interactive::line_tracker::LineTracker;
    use portable_pty::ExitStatus;
    use std::io::{self, Write};

    struct PartialFailure {
        written: Vec<u8>,
    }

    impl Write for PartialFailure {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.written.is_empty() {
                self.written.push(bytes[0]);
                Ok(1)
            } else {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "write stopped"))
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn maps_terminal_columns_and_rows_to_pty_size() {
        let size = size_to_pty((137, 42));
        assert_eq!(size.cols, 137);
        assert_eq!(size.rows, 42);
        assert_eq!(size.pixel_width, 0);
        assert_eq!(size.pixel_height, 0);
    }

    #[test]
    fn partial_input_failure_invalidates_tracking_and_is_not_retried() {
        let mut tracker = LineTracker::default();
        tracker.insert('a');
        let mut writer = PartialFailure {
            written: Vec::new(),
        };

        assert!(write_and_flush(&mut writer, &mut tracker, b"bc").is_err());
        assert_eq!(writer.written, b"b");
        assert_eq!(tracker.current_word(), None);
    }

    #[test]
    fn preserves_nonzero_child_exit_status() {
        let status = preserve_child_status(ExitStatus::with_exit_code(37)).unwrap();
        assert_eq!(status.exit_code(), 37);
        assert!(!status.success());
    }
}
