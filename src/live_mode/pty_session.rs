//! Owns a PTY session's terminal mode, event loop, child tree, and cleanup lifecycle.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossterm::terminal::{self, disable_raw_mode, enable_raw_mode};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

use super::input_parser::{self, InputAction, InputEvent, InputParser, InputPoll};
use super::line_state::LineTracker;
use super::process_scope::ProcessScope;
use super::termination_signals::{self, TerminationSignalGuard};
use super::ChildOutcome;
use crate::diagnostics::Error;
use crate::spell::SpellEngine;

const OUTPUT_DRAIN_TIMEOUT: Duration = Duration::from_millis(300);
const OUTPUT_JOIN_TIMEOUT: Duration = Duration::from_millis(300);
const CHILD_SIGNAL_GRACE: Duration = Duration::from_millis(150);
const CHILD_KILL_GRACE: Duration = Duration::from_millis(300);
const PROCESS_SCOPE_REFRESH_INTERVAL: Duration = Duration::from_millis(100);

/// Runs one PTY-backed child while forwarding terminal input and output.
pub(super) fn run(program: OsString, args: Vec<OsString>) -> Result<ChildOutcome, Error> {
    use std::io::IsTerminal;

    if !io::stdin().is_terminal() {
        return Err(Error::operation_message(
            "interactive stdin is not a terminal",
            "attach a terminal to stdin",
        ));
    }

    let _termination_signals = TerminationSignalGuard::install()?;
    let mut raw_mode = Some(RawModeGuard::acquire()?);
    let result = run_with_guard(program, args, &mut raw_mode);
    let restore_result = raw_mode.as_mut().map(RawModeGuard::restore).transpose();

    match (result, restore_result) {
        (Ok(outcome), Ok(_)) => Ok(outcome),
        (Ok(_), Err(restore_error)) => Err(restore_error),
        (Err(primary), Ok(_)) => Err(primary),
        (Err(primary), Err(restore_error)) => Err(Error::operation_message(
            "interactive operation failed and raw-mode restoration failed",
            format!("{primary}; cleanup: {restore_error}"),
        )),
    }
}

/// Performs session setup after terminal raw mode has been acquired.
fn run_with_guard(
    program: OsString,
    args: Vec<OsString>,
    raw_mode: &mut Option<RawModeGuard>,
) -> Result<ChildOutcome, Error> {
    let initial_size = current_pty_size()?;
    let pty_system = native_pty_system();
    let pair = pty_system.openpty(initial_size).map_err(|error| {
        Error::pty(
            "failed to open interactive PTY",
            error.into_boxed_dyn_error(),
        )
    })?;
    let portable_pty::PtyPair { master, slave } = pair;
    let reader = create_output_reader(master.as_ref())?;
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
    let child_pid = match validated_child_pid(child.as_ref()) {
        Ok(pid) => pid,
        Err(error) => {
            let mut child = child;
            let mut cleanup_errors = Vec::new();
            cleanup_unidentified_child(child.as_mut(), &mut cleanup_errors);
            return with_cleanup_errors(Err(error), cleanup_errors);
        }
    };
    let process_scope = match ProcessScope::new(child_pid as u32) {
        Ok(scope) => scope,
        Err(error) => {
            let mut child = child;
            let mut cleanup_errors = Vec::new();
            terminate_child_and_group(
                child.as_mut(),
                child_pid,
                Some(master.as_ref()),
                None,
                false,
                &mut cleanup_errors,
            );
            return with_cleanup_errors(
                Err(Error::operation(
                    "failed to track interactive descendants",
                    error,
                )),
                cleanup_errors,
            );
        }
    };

    let Some(raw_mode) = raw_mode.take() else {
        let mut child = child;
        let mut cleanup = Vec::new();
        terminate_child_and_group(
            child.as_mut(),
            child_pid,
            Some(master.as_ref()),
            Some(&process_scope),
            false,
            &mut cleanup,
        );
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
    let session = Session::new(
        child,
        child_pid,
        process_scope,
        master,
        writer,
        raw_mode,
        initial_size,
    );
    drop(slave);
    session.run(reader)
}

/// Resources and state whose ownership is finalized as a single cleanup lifecycle.
struct Session {
    child: Option<Box<dyn Child + Send + Sync>>,
    child_pid: ChildPid,
    child_reaped: bool,
    process_scope: ProcessScope,
    master: Option<Box<dyn MasterPty + Send>>,
    writer: Option<Box<dyn Write + Send>>,
    output_thread: Option<JoinHandle<io::Result<()>>>,
    output_cancelled: Arc<AtomicBool>,
    raw_mode: Option<RawModeGuard>,
    terminal_size: PtySize,
    tracker: LineTracker,
    parser: InputParser,
    spell_engine: SpellEngine,
}

impl Session {
    fn new(
        child: Box<dyn Child + Send + Sync>,
        child_pid: ChildPid,
        process_scope: ProcessScope,
        master: Box<dyn MasterPty + Send>,
        writer: Box<dyn Write + Send>,
        raw_mode: RawModeGuard,
        terminal_size: PtySize,
    ) -> Self {
        Self {
            child: Some(child),
            child_pid,
            child_reaped: false,
            process_scope,
            master: Some(master),
            writer: Some(writer),
            output_thread: None,
            output_cancelled: Arc::new(AtomicBool::new(false)),
            raw_mode: Some(raw_mode),
            terminal_size,
            tracker: LineTracker::default(),
            parser: InputParser::default(),
            spell_engine: SpellEngine::new(),
        }
    }

    fn run(mut self, reader: OutputReader) -> Result<ChildOutcome, Error> {
        let output_cancelled = Arc::clone(&self.output_cancelled);
        let output_thread = match thread::Builder::new()
            .name(String::from("glide-pty-output"))
            .spawn(move || copy_pty_output(reader, output_cancelled))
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

    fn event_loop(&mut self) -> Result<ChildOutcome, Error> {
        let mut last_scope_refresh = None;
        loop {
            if let Some(signal) = termination_signals::take_pending_signal() {
                return Err(termination_signals::termination_error(signal));
            }
            self.refresh_process_scope_if_due(&mut last_scope_refresh)?;
            match input_parser::poll_input()? {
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
                    if let Some(event) = self.parser.close() {
                        self.handle_event(event)?;
                    }
                    return Err(Error::operation_message(
                        "interactive host input closed",
                        String::from("stdin reached end of file"),
                    ));
                }
            }

            if let Some(signal) = termination_signals::take_pending_signal() {
                return Err(termination_signals::termination_error(signal));
            }
            self.resize_if_needed()?;
            if let Some(outcome) = self.poll_child()? {
                self.child_reaped = true;
                return Ok(outcome);
            }
            self.check_output_thread()?;
        }
    }

    fn refresh_process_scope_if_due(
        &mut self,
        last_refresh: &mut Option<Instant>,
    ) -> Result<(), Error> {
        if last_refresh.is_some_and(|refresh| refresh.elapsed() < PROCESS_SCOPE_REFRESH_INTERVAL) {
            return Ok(());
        }

        self.process_scope.refresh().map_err(|error| {
            Error::operation("failed to refresh interactive descendants", error)
        })?;
        *last_refresh = Some(Instant::now());
        Ok(())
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

    fn poll_child(&mut self) -> Result<Option<ChildOutcome>, Error> {
        #[cfg(unix)]
        {
            wait_for_child(self.child_pid, Duration::ZERO)
                .map_err(|error| Error::operation("failed to poll interactive child", error))
        }
        #[cfg(not(unix))]
        {
            self.child
                .as_mut()
                .ok_or_else(|| {
                    Error::operation_message(
                        "interactive session failed",
                        String::from("child process handle is unavailable"),
                    )
                })?
                .try_wait()
                .map(|status| {
                    status.map(|status| {
                        ChildOutcome::Exited(u8::try_from(status.exit_code()).unwrap_or(u8::MAX))
                    })
                })
                .map_err(|error| Error::operation("failed to poll interactive child", error))
        }
    }

    fn handle_event(&mut self, event: InputEvent) -> Result<(), Error> {
        match event.action {
            InputAction::Tab => {
                let tracker = &mut self.tracker;
                let writer = self
                    .writer
                    .as_mut()
                    .ok_or_else(|| {
                        Error::operation_message(
                            "writing to interactive child failed",
                            String::from("PTY writer is unavailable"),
                        )
                    })?
                    .as_mut();
                let spell_engine = &self.spell_engine;
                handle_tab_completion(event.bytes, tracker, writer, |prefix, context| {
                    spell_engine
                        .complete_prompt_word_in_context(prefix, context)
                        .map_err(|error| Error::operation("prompt word completion failed", error))
                })
            }
            InputAction::Space => {
                if let Some((start, end, word)) = self.tracker.current_word() {
                    let suggestion =
                        self.spell_engine
                            .suggest_prompt_word(&word)
                            .map_err(|error| {
                                Error::operation("prompt spelling suggestion failed", error)
                            })?;
                    if let Some(replacement) = suggestion.filter(|value| value != &word) {
                        let erase = pty_erase_bytes(
                            self.master.as_deref().ok_or_else(|| {
                                Error::operation_message(
                                    "reading PTY erase character failed",
                                    String::from("PTY master is unavailable"),
                                )
                            })?,
                            end - start,
                        )?;
                        let mut corrected = Vec::new();
                        corrected.extend(erase);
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
            InputAction::Ignore => {}
            InputAction::Tab => self.tracker.invalidate(),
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

    /// Drains output, restores terminal state, and terminates unreaped processes on error.
    fn complete(&mut self, result: Result<ChildOutcome, Error>) -> Result<ChildOutcome, Error> {
        let mut cleanup_errors = Vec::new();
        if let Some(raw_mode) = self.raw_mode.as_mut() {
            if let Err(error) = raw_mode.restore() {
                cleanup_errors.push(error.to_string());
            }
        }
        self.raw_mode.take();
        drop(self.writer.take());

        let output_drained = self.wait_for_output(OUTPUT_DRAIN_TIMEOUT);
        let scope_refresh_failed = match self.process_scope.refresh() {
            Ok(()) => false,
            Err(error) => {
                cleanup_errors.push(format!(
                    "failed to refresh interactive descendants: {error}"
                ));
                true
            }
        };
        let descendants_live = match self.process_scope.has_live_descendants() {
            Ok(live) => live,
            Err(error) => {
                cleanup_errors.push(format!(
                    "failed to inspect interactive descendants: {error}"
                ));
                true
            }
        };
        if result.is_err() || !output_drained || descendants_live || scope_refresh_failed {
            self.output_cancelled.store(true, Ordering::Release);
            self.terminate_and_reap(&mut cleanup_errors);
        }

        self.output_cancelled.store(true, Ordering::Release);
        self.master.take();

        if !self.wait_for_output(OUTPUT_JOIN_TIMEOUT) {
            cleanup_errors.push(String::from(
                "PTY output worker did not stop before the cleanup deadline",
            ));
        }
        if self
            .output_thread
            .as_ref()
            .is_some_and(JoinHandle::is_finished)
        {
            if let Some(output_thread) = self.output_thread.take() {
                match output_thread.join() {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => cleanup_errors.push(format!("PTY output failed: {error}")),
                    Err(_) => cleanup_errors.push(String::from("PTY output thread panicked")),
                }
            }
        } else {
            self.output_thread.take();
        }

        self.child.take();
        with_cleanup_errors(result, cleanup_errors)
    }

    fn wait_for_output(&self, timeout: Duration) -> bool {
        let Some(output_thread) = self.output_thread.as_ref() else {
            return true;
        };
        let deadline = Instant::now() + timeout;
        while !output_thread.is_finished() {
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
        true
    }

    fn terminate_and_reap(&mut self, cleanup_errors: &mut Vec<String>) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        self.child_reaped = terminate_child_and_group(
            child.as_mut(),
            self.child_pid,
            self.master.as_ref().map(|master| master.as_ref()),
            Some(&self.process_scope),
            self.child_reaped,
            cleanup_errors,
        );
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

/// Restores terminal raw mode exactly when this guard changed it.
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

#[cfg(unix)]
type ChildPid = libc::pid_t;
#[cfg(not(unix))]
type ChildPid = u32;

#[cfg(unix)]
type OutputReader = std::fs::File;
#[cfg(not(unix))]
type OutputReader = Box<dyn Read + Send>;

/// Validates that a portable-pty process ID is safe to wait for and signal.
fn validated_child_pid(child: &dyn Child) -> Result<ChildPid, Error> {
    let pid = child.process_id().ok_or_else(|| {
        Error::operation_message(
            "interactive child process id is unavailable",
            "cannot safely reap or signal the child",
        )
    })?;
    #[cfg(unix)]
    {
        let pid = libc::pid_t::try_from(pid)
            .map_err(|error| Error::operation("interactive child process id is invalid", error))?;
        let current_pid = unsafe {
            // SAFETY: getpid has no arguments and only reads the calling process id.
            libc::getpid()
        };
        if pid <= 0 || pid == current_pid {
            return Err(Error::operation_message(
                "interactive child process id is invalid",
                "refusing to reap or signal a non-child process",
            ));
        }
        Ok(pid)
    }
    #[cfg(not(unix))]
    {
        if pid == 0 {
            return Err(Error::operation_message(
                "interactive child process id is invalid",
                "refusing to reap or signal a non-child process",
            ));
        }
        Ok(pid)
    }
}

/// Duplicates the PTY master so output can be read on a dedicated thread.
fn create_output_reader(master: &(dyn MasterPty + Send)) -> Result<OutputReader, Error> {
    #[cfg(unix)]
    {
        use std::os::fd::FromRawFd;

        let fd = master.as_raw_fd().ok_or_else(|| {
            Error::operation_message(
                "failed to open PTY reader",
                "PTY master does not expose a file descriptor",
            )
        })?;
        let reader_fd = unsafe {
            // SAFETY: dup creates a new descriptor owned by the returned File.
            libc::dup(fd)
        };
        if reader_fd < 0 {
            return Err(Error::operation(
                "failed to open PTY reader",
                io::Error::last_os_error(),
            ));
        }
        Ok(unsafe {
            // SAFETY: reader_fd is a newly duplicated descriptor transferred to File.
            std::fs::File::from_raw_fd(reader_fd)
        })
    }
    #[cfg(not(unix))]
    {
        master
            .try_clone_reader()
            .map_err(|error| Error::pty("failed to open PTY reader", error.into_boxed_dyn_error()))
    }
}

#[cfg(unix)]
/// Reads the child's terminal erase control byte and repeats it for a correction.
fn pty_erase_bytes(master: &(dyn MasterPty + Send), scalar_count: usize) -> Result<Vec<u8>, Error> {
    use std::mem::MaybeUninit;

    let fd = master.as_raw_fd().ok_or_else(|| {
        Error::operation_message(
            "failed to read PTY erase character",
            "PTY master does not expose a file descriptor",
        )
    })?;
    let mut termios = MaybeUninit::<libc::termios>::uninit();
    let result = unsafe {
        // SAFETY: tcgetattr initializes the supplied termios struct when it succeeds.
        libc::tcgetattr(fd, termios.as_mut_ptr())
    };
    if result == -1 {
        return Err(Error::operation(
            "failed to read PTY erase character",
            io::Error::last_os_error(),
        ));
    }
    let termios = unsafe {
        // SAFETY: the successful tcgetattr call initialized termios.
        termios.assume_init()
    };
    let disabled = unsafe {
        // SAFETY: fpathconf only reads the queried property for this valid PTY descriptor.
        libc::fpathconf(fd, libc::_PC_VDISABLE)
    };
    if disabled < 0 {
        return Err(Error::operation_message(
            "failed to read PTY erase character",
            "PTY disabled-control-byte setting is unavailable",
        ));
    }
    let disabled = u8::try_from(disabled)
        .map_err(|error| Error::operation("failed to read PTY erase character", error))?;
    correction_erase_bytes(scalar_count, termios.c_cc[libc::VERASE], disabled)
}

#[cfg(not(unix))]
fn pty_erase_bytes(
    _master: &(dyn MasterPty + Send),
    _scalar_count: usize,
) -> Result<Vec<u8>, Error> {
    Err(Error::UnsupportedPlatform {
        operation: "PTY erase character lookup",
    })
}

fn correction_erase_bytes(scalar_count: usize, erase: u8, disabled: u8) -> Result<Vec<u8>, Error> {
    if erase == disabled {
        return Err(Error::operation_message(
            "PTY erase character is disabled",
            "refusing to erase corrected input with the wrong control byte",
        ));
    }
    Ok(vec![erase; scalar_count])
}

#[cfg(unix)]
/// Waits for the validated direct child without consuming unrelated children.
fn wait_for_child(pid: ChildPid, timeout: Duration) -> io::Result<Option<ChildOutcome>> {
    let deadline = Instant::now() + timeout;
    loop {
        let mut status = 0;
        let waited = unsafe {
            // SAFETY: pid was validated as the spawned direct child and status is writable.
            libc::waitpid(pid, &mut status, libc::WNOHANG)
        };
        if waited == pid {
            return child_outcome_from_wait_status(status).map(Some);
        }
        if waited < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                if Instant::now() >= deadline {
                    return Ok(None);
                }
                continue;
            }
            return Err(error);
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
fn child_outcome_from_wait_status(status: libc::c_int) -> io::Result<ChildOutcome> {
    if libc::WIFEXITED(status) {
        return Ok(ChildOutcome::Exited(libc::WEXITSTATUS(status) as u8));
    }
    if libc::WIFSIGNALED(status) {
        return Ok(ChildOutcome::Signaled(libc::WTERMSIG(status)));
    }
    Err(io::Error::other(
        "waitpid returned a child status that was neither exit nor signal",
    ))
}

/// Adds cleanup failures to the session result without discarding the primary outcome.
fn with_cleanup_errors(
    result: Result<ChildOutcome, Error>,
    cleanup_errors: Vec<String>,
) -> Result<ChildOutcome, Error> {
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

/// Completes the tracked trailing word, or forwards Tab and invalidates tracking.
fn handle_tab_completion(
    bytes: Vec<u8>,
    tracker: &mut LineTracker,
    writer: &mut dyn Write,
    complete_prompt_word: impl FnOnce(&str, &str) -> Result<Option<String>, Error>,
) -> Result<(), Error> {
    let Some((_, _, prefix, context)) = tracker.current_word_with_context() else {
        write_and_flush(writer, tracker, &bytes)?;
        tracker.invalidate();
        return Ok(());
    };

    let completion = complete_prompt_word(&prefix, &context)?;
    let suffix = completion
        .as_deref()
        .and_then(|completed| completed.strip_prefix(&prefix))
        .filter(|suffix| !suffix.is_empty() && suffix.is_ascii());
    if let Some(suffix) = suffix {
        write_and_flush(writer, tracker, suffix.as_bytes())?;
        for ch in suffix.chars() {
            tracker.insert(ch);
        }
    } else {
        write_and_flush(writer, tracker, &bytes)?;
        tracker.invalidate();
    }
    Ok(())
}

/// Writes input while invalidating line tracking if the complete write does not succeed.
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

#[cfg(unix)]
/// Copies PTY output until EOF or cooperative session cancellation.
fn copy_pty_output(mut reader: OutputReader, cancelled: Arc<AtomicBool>) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    let mut stdout = io::stdout().lock();
    let mut buffer = [0u8; 4096];
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut descriptor = libc::pollfd {
            fd: reader.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let poll_result = unsafe {
            // SAFETY: descriptor points to one initialized pollfd for the duration of poll.
            libc::poll(&mut descriptor, 1, 25)
        };
        if poll_result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if poll_result == 0 {
            continue;
        }
        if descriptor.revents & libc::POLLNVAL != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "PTY output descriptor became invalid",
            ));
        }
        if descriptor.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) == 0 {
            continue;
        }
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

#[cfg(not(unix))]
fn copy_pty_output(mut reader: OutputReader, cancelled: Arc<AtomicBool>) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    let mut buffer = [0u8; 4096];
    loop {
        if cancelled.load(Ordering::Acquire) {
            return Ok(());
        }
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
/// Signals only the foreground PTY process group, never the host's own group.
fn signal_pty_process_group(
    master: Option<&(dyn MasterPty + Send)>,
    signal: libc::c_int,
    cleanup_errors: &mut Vec<String>,
) -> bool {
    use std::io;

    let Some(fd) = master.and_then(|master| master.as_raw_fd()) else {
        return false;
    };
    let process_group = unsafe {
        // SAFETY: fd is borrowed from the live PTY master descriptor.
        libc::tcgetpgrp(fd)
    };
    let current_group = unsafe {
        // SAFETY: getpgrp has no arguments and only reads the calling process group.
        libc::getpgrp()
    };
    if process_group <= 0 || process_group == current_group {
        return false;
    }

    let result = unsafe {
        // SAFETY: the negative pid targets only the validated PTY process group.
        libc::kill(-process_group, signal)
    };
    if result == -1 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return true;
        }
        cleanup_errors.push(format!("failed to signal PTY process group: {error}"));
        return false;
    }
    true
}

/// Best-effort cleanup when a child has no trustworthy process ID.
fn cleanup_unidentified_child(child: &mut dyn Child, cleanup_errors: &mut Vec<String>) {
    if let Err(error) = child.kill() {
        cleanup_errors.push(format!(
            "failed to kill child without a usable pid: {error}"
        ));
    }
    let deadline = Instant::now() + CHILD_KILL_GRACE;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                cleanup_errors.push(String::from(
                    "child without a usable pid was not reaped before the cleanup deadline",
                ));
                return;
            }
            Err(error) => {
                cleanup_errors.push(format!(
                    "failed to reap child without a usable pid: {error}"
                ));
                return;
            }
        }
    }
}

/// Escalates signals and reaps the direct child and any tracked descendants.
fn terminate_child_and_group(
    child: &mut dyn Child,
    child_pid: ChildPid,
    master: Option<&(dyn MasterPty + Send)>,
    process_scope: Option<&ProcessScope>,
    already_reaped: bool,
    cleanup_errors: &mut Vec<String>,
) -> bool {
    #[cfg(unix)]
    {
        let _ = child;
        let mut reaped = already_reaped;
        if !reaped {
            match wait_for_child(child_pid, Duration::ZERO) {
                Ok(Some(_)) => reaped = true,
                Ok(None) => {}
                Err(error) => {
                    cleanup_errors.push(format!("failed to check child before cleanup: {error}"));
                }
            }
        }

        for signal in [libc::SIGHUP, libc::SIGTERM, libc::SIGKILL] {
            let _ = signal_pty_process_group(master, signal, cleanup_errors);
            if let Some(process_scope) = process_scope {
                process_scope.signal_tracked(signal, cleanup_errors);
            }
            if !reaped {
                signal_direct_child(child_pid, signal, cleanup_errors);
            }
            let grace = if signal == libc::SIGKILL {
                CHILD_KILL_GRACE
            } else {
                CHILD_SIGNAL_GRACE
            };
            if reaped {
                thread::sleep(grace);
            } else {
                match wait_for_child(child_pid, grace) {
                    Ok(Some(_)) => reaped = true,
                    Ok(None) => {}
                    Err(error) => {
                        cleanup_errors.push(format!("failed to reap interactive child: {error}"));
                        break;
                    }
                }
            }
        }
        if !reaped {
            cleanup_errors.push(String::from(
                "interactive child was not reaped before the cleanup deadline",
            ));
        }
        reaped
    }
    #[cfg(not(unix))]
    {
        let _ = (child_pid, master, process_scope);
        if already_reaped {
            return true;
        }
        if let Err(error) = child.kill() {
            cleanup_errors.push(format!("failed to kill interactive child: {error}"));
        }
        let deadline = Instant::now() + CHILD_KILL_GRACE;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return true,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                Ok(None) => {
                    cleanup_errors.push(String::from(
                        "interactive child was not reaped before the cleanup deadline",
                    ));
                    return false;
                }
                Err(error) => {
                    cleanup_errors.push(format!("failed to reap interactive child: {error}"));
                    return false;
                }
            }
        }
    }
}

#[cfg(unix)]
/// Signals a validated direct child while refusing invalid or host process IDs.
fn signal_direct_child(
    pid: ChildPid,
    signal: libc::c_int,
    cleanup_errors: &mut Vec<String>,
) -> bool {
    let current_pid = unsafe {
        // SAFETY: getpid has no arguments and only reads the calling process id.
        libc::getpid()
    };
    if pid <= 0 || pid == current_pid {
        cleanup_errors.push(String::from(
            "refusing to signal an invalid or non-child process id",
        ));
        return false;
    }
    let result = unsafe {
        // SAFETY: pid is the validated direct child returned by portable-pty.
        libc::kill(pid, signal)
    };
    if result == -1 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return true;
        }
        cleanup_errors.push(format!("failed to signal interactive child: {error}"));
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{correction_erase_bytes, handle_tab_completion, size_to_pty, write_and_flush};
    use crate::live_mode::line_state::LineTracker;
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
    fn tab_completion_passes_context_and_writes_only_suffix() {
        let mut tracker = LineTracker::default();
        for ch in "please hel".chars() {
            tracker.insert(ch);
        }
        let mut written = Vec::new();

        handle_tab_completion(
            b"\t".to_vec(),
            &mut tracker,
            &mut written,
            |prefix, context| {
                assert_eq!(prefix, "hel");
                assert_eq!(context, "please ");
                Ok(Some(String::from("hello")))
            },
        )
        .unwrap();

        assert_eq!(written, b"lo");
        assert_eq!(tracker.current_word(), Some((7, 12, String::from("hello"))));
    }

    #[test]
    fn missing_completion_forwards_original_tab_bytes_and_invalidates_tracking() {
        let mut tracker = LineTracker::default();
        for ch in "hel".chars() {
            tracker.insert(ch);
        }
        let mut written = Vec::new();

        handle_tab_completion(
            b"\x1b[9u".to_vec(),
            &mut tracker,
            &mut written,
            |prefix, context| {
                assert_eq!(prefix, "hel");
                assert_eq!(context, "");
                Ok(None)
            },
        )
        .unwrap();

        assert_eq!(written, b"\x1b[9u");
        assert_eq!(tracker.current_word(), None);
    }

    #[test]
    fn partial_tab_completion_write_invalidates_tracking() {
        let mut tracker = LineTracker::default();
        for ch in "hel".chars() {
            tracker.insert(ch);
        }
        let mut writer = PartialFailure {
            written: Vec::new(),
        };

        assert!(
            handle_tab_completion(b"\t".to_vec(), &mut tracker, &mut writer, |_, _| Ok(Some(
                String::from("hello")
            )),)
            .is_err()
        );
        assert_eq!(writer.written, b"l");
        assert_eq!(tracker.current_word(), None);
    }

    #[test]
    fn repeats_the_pty_erase_byte_once_per_original_scalar() {
        assert_eq!(
            correction_erase_bytes(3, 0x7f, 0xff).unwrap(),
            vec![0x7f, 0x7f, 0x7f]
        );
    }

    #[test]
    fn rejects_a_disabled_pty_erase_byte() {
        let error = correction_erase_bytes(2, 0xff, 0xff).unwrap_err();
        assert_eq!(
            error.to_string(),
            "PTY erase character is disabled: refusing to erase corrected input with the wrong control byte"
        );
    }

    #[cfg(unix)]
    #[test]
    fn decodes_normal_exit_and_signal_wait_statuses() {
        use super::child_outcome_from_wait_status;
        use crate::live_mode::ChildOutcome;

        assert_eq!(
            child_outcome_from_wait_status(37 << 8).unwrap(),
            ChildOutcome::Exited(37)
        );
        assert_eq!(
            child_outcome_from_wait_status(libc::SIGTERM).unwrap(),
            ChildOutcome::Signaled(libc::SIGTERM)
        );
    }

    #[cfg(unix)]
    #[test]
    fn output_worker_observes_cancellation_before_polling() {
        use super::copy_pty_output;
        use std::fs::File;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let cancelled = Arc::new(AtomicBool::new(true));
        assert!(copy_pty_output(File::open("/dev/null").unwrap(), cancelled.clone()).is_ok());
        assert!(cancelled.load(Ordering::Acquire));
    }
}
