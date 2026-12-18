#[cfg(target_os = "macos")]
use std::fs::File;
use std::io::Write;
#[cfg(target_os = "macos")]
use std::io::{self, Read};
#[cfg(target_os = "macos")]
use std::os::fd::{AsRawFd, FromRawFd};
#[cfg(target_os = "macos")]
use std::time::{Duration, Instant};

use std::process::{Command, Output, Stdio};

const HELP_TEXT: &str = "Glide\n\nUSAGE:\n  glide help\n  glide check --text \"...\"\n  glide suggest --text \"...\"\n  glide complete --prefix \"...\" [--context \"...\"]\n  glide predict --jsonl-v1\n  glide exec <program> [args...]\n\nINTERNAL PREDICTION PROTOCOL:\n  Private JSONL v1 stdio transport for adapters; not a general user text command.\n\nCHECK OUTPUT:\n  MESSAGE <original> <replacement> <start> <end>\n  APPLY <corrected text>\n  APPLY64 <base64-encoded corrected text>\n\nSUGGEST OUTPUT:\n  Correction protocol when a fix is found; otherwise COMPLETION <full word>\n\nCOMPLETE OUTPUT:\n  COMPLETION <full word>\n";

fn run_glide(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_glide"))
        .args(args)
        .output()
        .expect("Glide process starts")
}

fn run_glide_with_input(args: &[&str], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_glide"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn glide");

    child
        .stdin
        .as_mut()
        .expect("stdin was not piped")
        .write_all(input)
        .expect("failed to write glide stdin");
    drop(child.stdin.take());

    child.wait_with_output().expect("failed to wait for glide")
}

fn assert_glide_only_diagnostic(output: &Output, expected: &str) {
    assert!(output.stdout.is_empty());
    assert_eq!(output.stderr, format!("glide: {expected}\n").as_bytes());
    assert!(output
        .stderr
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .all(|line| line.starts_with(b"glide: ")));
}

#[test]
fn help_and_no_arguments_print_help_successfully() {
    for args in [&[][..], &["--help"]] {
        let output = run_glide(args);
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stdout, HELP_TEXT.as_bytes());
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn invalid_cli_arguments_exit_two_with_only_glide_diagnostics() {
    let cases: &[(&[&str], &str)] = &[
        (&["unknown-command"], "unknown command: unknown-command"),
        (
            &["complete"],
            "usage: glide complete --prefix \"...\" [--context \"...\"]",
        ),
        (&["complete", "--prefix"], "missing value for --prefix"),
        (
            &["complete", "--prefix", "one", "--prefix", "two"],
            "--prefix may only be specified once",
        ),
        (
            &["complete", "--prefix", "one", "--context"],
            "missing value for --context",
        ),
        (
            &[
                "complete",
                "--prefix",
                "one",
                "--context",
                "a",
                "--context",
                "b",
            ],
            "--context may only be specified once",
        ),
        (&["complete", "--unknown"], "unknown argument: --unknown"),
        (&["suggest"], "usage: glide suggest --text \"...\""),
        (&["suggest", "--text"], "missing value for --text"),
        (
            &["suggest", "--text", "one", "--text", "two"],
            "--text may only be specified once",
        ),
        (&["suggest", "--unknown"], "unknown argument: --unknown"),
        (&["check"], "usage: glide check --text \"...\""),
        (&["check", "--text"], "missing value for --text"),
        (
            &["check", "--text", "one", "--text", "two"],
            "--text may only be specified once",
        ),
        (&["check", "--unknown"], "unknown argument: --unknown"),
        (&["help", "extra"], "help does not accept arguments"),
        (&["exec"], "usage: glide exec <program> [args...]"),
    ];

    for (args, diagnostic) in cases {
        let output = run_glide(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_glide_only_diagnostic(&output, diagnostic);
    }
}

fn valid_predict_jsonl_request() -> Vec<u8> {
    let mut request = br#"{"protocol":"glide.suggestions","version":1,"request_id":"cli-test-001","generation":1,"kind":"next_word","snapshot":"hello ","cursor_byte":6,"anchor_bytes":[6,6],"expected":"","context":"hello ","configuration_revision":"test-v1"}"#.to_vec();
    request.push(b'\n');
    request
}

#[test]
fn predict_jsonl_returns_one_gated_response_line() {
    let output = run_glide_with_input(&["predict", "--jsonl-v1"], &valid_predict_jsonl_request());

    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let stdout = std::str::from_utf8(&output.stdout).expect("JSONL response should be UTF-8");
    assert_eq!(
        stdout.matches('\n').count(),
        1,
        "one response line expected"
    );
    assert!(stdout.ends_with('\n'));
    let response: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("response is valid JSON");
    let candidates = response
        .get("candidates")
        .and_then(serde_json::Value::as_array)
        .expect("candidates is an array");
    assert!(candidates.is_empty());

    let abstain_reason = response
        .get("abstain_reason")
        .and_then(serde_json::Value::as_str)
        .expect("gated response has an abstain reason");
    const V1_ABSTAIN_REASONS: &[&str] = &[
        "no_candidates",
        "low_margin",
        "protected_context",
        "unsupported_input",
        "budget_exceeded",
        "stale_snapshot",
        "invalid_candidate",
        "provider_unavailable",
        "feature_not_enabled",
    ];
    assert!(V1_ABSTAIN_REASONS.contains(&abstain_reason));
    assert_eq!(abstain_reason, "feature_not_enabled");
}

#[test]
fn predict_jsonl_malformed_json_has_fixed_prompt_free_error() {
    let output = run_glide_with_input(&["predict", "--jsonl-v1"], b"{not-json PROMPT_CANARY}\n");

    assert_eq!(output.status.code(), Some(1));
    assert_glide_only_diagnostic(
        &output,
        "prediction protocol failed: invalid prediction JSON object",
    );
}

#[test]
fn predict_jsonl_oversized_frame_has_fixed_error() {
    let input = vec![b'x'; 8 * 1024 + 1];
    let output = run_glide_with_input(&["predict", "--jsonl-v1"], &input);

    assert_eq!(output.status.code(), Some(1));
    assert_glide_only_diagnostic(
        &output,
        "prediction protocol failed: prediction JSONL frame exceeds its byte limit",
    );
}

#[test]
fn predict_jsonl_rejects_a_second_line() {
    let mut input = valid_predict_jsonl_request();
    input.extend_from_slice(b"{}\n");
    let output = run_glide_with_input(&["predict", "--jsonl-v1"], &input);

    assert_eq!(output.status.code(), Some(1));
    assert_glide_only_diagnostic(
        &output,
        "prediction protocol failed: invalid prediction JSONL framing",
    );
}

#[test]
fn empty_and_filtered_check_text_exit_successfully_without_output() {
    for text in ["", "path/to/file"] {
        let output = run_glide(&["check", "--text", text]);
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stdout.is_empty());
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn complete_command_emits_only_an_optional_protocol_record() {
    for args in [
        &["complete", "--prefix", ""][..],
        &["complete", "--prefix", "", "--context", "please "][..],
    ] {
        let output = run_glide(args);
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());

        let stdout = std::str::from_utf8(&output.stdout).expect("completion protocol is UTF-8");
        if !stdout.is_empty() {
            let record = stdout
                .strip_suffix('\n')
                .expect("completion record ends with one newline");
            assert!(!record.is_empty(), "completion output has no empty record");
            assert!(!record.contains('\n'), "completion output has one record");
            let word = record
                .strip_prefix("COMPLETION ")
                .expect("completion output uses the COMPLETION protocol");
            assert!(!word.is_empty(), "completion record contains a word");
            assert!(!word.chars().any(char::is_control));
        }
    }
}

#[test]
fn suggest_command_emits_only_an_optional_protocol_record() {
    let empty = run_glide(&["suggest", "--text", ""]);
    assert_eq!(empty.status.code(), Some(0));
    assert!(empty.stdout.is_empty());
    assert!(empty.stderr.is_empty());

    // Two-character input is not a correction candidate; accept either result
    // so the test does not depend on the platform dictionary's contents.
    let completion = run_glide(&["suggest", "--text", "ab"]);
    assert_eq!(completion.status.code(), Some(0));
    assert!(completion.stderr.is_empty());
    let stdout = std::str::from_utf8(&completion.stdout).expect("suggest protocol is UTF-8");
    if !stdout.is_empty() {
        let record = stdout
            .strip_suffix('\n')
            .expect("completion record ends with one newline");
        assert!(!record.contains('\n'), "suggest output has one record");
        assert!(record.starts_with("COMPLETION "));
        assert!(record.len() > "COMPLETION ".len());
    }
}

#[cfg(unix)]
#[test]
fn redirected_stdin_fails_before_interactive_setup() {
    let output = Command::new(env!("CARGO_BIN_EXE_glide"))
        .args(["exec", "/bin/sh", "-c", "exit 0"])
        .stdin(Stdio::null())
        .output()
        .expect("Glide process starts");

    assert_eq!(output.status.code(), Some(1));
    assert_glide_only_diagnostic(
        &output,
        "interactive stdin is not a terminal: attach a terminal to stdin",
    );
}

#[cfg(target_os = "macos")]
#[test]
fn zsh_protocol_tests_run_when_zsh_is_available() {
    let zsh_available = Command::new("zsh").arg("--version").output();
    match zsh_available {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Ok(_) => {}
        Err(error) => panic!("could not check zsh availability: {error}"),
    }

    let output = Command::new("zsh")
        .arg("tests/zsh_protocol.zsh")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("zsh protocol test starts");
    assert!(
        output.status.success(),
        "zsh protocol test failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn exec_forwards_space_autocorrection_to_the_child() {
    let received = run_exec_with_pty(b"teh \r");
    assert_eq!(received, "the ");
}

#[cfg(target_os = "macos")]
#[test]
fn exec_forwards_tab_completion_or_tab_to_the_child() {
    const PREFIX: &str = "expl";

    let completion = run_glide(&["complete", "--prefix", PREFIX]);
    assert_eq!(completion.status.code(), Some(0));
    assert!(completion.stderr.is_empty());
    let stdout = std::str::from_utf8(&completion.stdout).expect("completion output is UTF-8");
    let completion = if stdout.is_empty() {
        None
    } else {
        let record = stdout
            .strip_suffix('\n')
            .expect("completion record ends with one newline");
        let word = record
            .strip_prefix("COMPLETION ")
            .expect("completion output uses the COMPLETION protocol");
        assert!(word.starts_with(PREFIX), "completion extends its prefix");
        word.strip_prefix(PREFIX)
            .filter(|suffix| !suffix.is_empty() && suffix.is_ascii())
            .map(|_| word.to_owned())
    };

    let expected = completion.unwrap_or_else(|| format!("{PREFIX}\t"));
    let received = run_exec_with_pty(format!("{PREFIX}\t\r").as_bytes());
    assert_eq!(received, expected);
}

#[cfg(target_os = "macos")]
fn run_exec_with_pty(input: &[u8]) -> String {
    const READY: &str = "__GLIDE_READY__";
    const CAPTURE_START: &str = "__GLIDE_CAPTURE__";
    const CAPTURE_END: &str = "__GLIDE_END__";
    const TIMEOUT: Duration = Duration::from_secs(15);

    let mut session = ExecPty::spawn();
    let deadline = Instant::now() + TIMEOUT;
    session.read_until(READY.as_bytes(), deadline);
    session
        .master
        .write_all(input)
        .expect("send interactive input to Glide");
    session.read_until(CAPTURE_END.as_bytes(), deadline);
    let status = session.wait_until_exit(deadline);
    assert!(status.success(), "glide exec exited with {status}");

    let output = String::from_utf8_lossy(&session.output);
    let start = output
        .find(CAPTURE_START)
        .expect("child output contains capture marker")
        + CAPTURE_START.len();
    let end = output[start..]
        .find(CAPTURE_END)
        .expect("child output contains capture terminator")
        + start;
    output[start..end].to_owned()
}

#[cfg(target_os = "macos")]
struct ExecPty {
    child: std::process::Child,
    master: File,
    output: Vec<u8>,
}

#[cfg(target_os = "macos")]
impl ExecPty {
    fn spawn() -> Self {
        let (master, slave) = open_test_pty().expect("open outer PTY");
        let stdin = slave.try_clone().expect("clone PTY stdin");
        let stdout = slave.try_clone().expect("clone PTY stdout");
        let script = concat!(
            "printf '__GLIDE_READY__\\n'; ",
            "IFS= read -r line; ",
            "printf '\\n__GLIDE_CAPTURE__%s__GLIDE_END__\\n' \"$line\""
        );
        let child = Command::new(env!("CARGO_BIN_EXE_glide"))
            .args(["exec", "/bin/sh", "-c", script])
            .stdin(Stdio::from(stdin))
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(slave))
            .spawn()
            .expect("Glide process starts on PTY");

        Self {
            child,
            master,
            output: Vec::new(),
        }
    }

    fn read_until(&mut self, marker: &[u8], deadline: Instant) {
        while !contains_bytes(&self.output, marker) {
            self.read_more(deadline);
        }
    }

    fn read_more(&mut self, deadline: Instant) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for PTY output");
        let timeout_ms = remaining.as_millis().clamp(1, i32::MAX as u128) as i32;
        let mut descriptor = libc::pollfd {
            fd: self.master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: descriptor points to one initialized pollfd for the duration of poll.
        let ready = unsafe { libc::poll(&mut descriptor, 1, timeout_ms) };
        assert!(ready >= 0, "poll outer PTY: {}", io::Error::last_os_error());
        assert_ne!(ready, 0, "timed out waiting for PTY output");

        let mut buffer = [0; 4096];
        match self.master.read(&mut buffer) {
            Ok(0) => panic!("outer PTY closed before expected output"),
            Ok(count) => self.output.extend_from_slice(&buffer[..count]),
            Err(error) if error.raw_os_error() == Some(libc::EIO) => {
                panic!("outer PTY closed before expected output")
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => panic!("read outer PTY: {error}"),
        }
    }

    fn wait_until_exit(&mut self, deadline: Instant) -> std::process::ExitStatus {
        loop {
            if let Some(status) = self.child.try_wait().expect("check Glide process") {
                return status;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "timed out waiting for Glide to exit");
            let mut descriptor = libc::pollfd {
                fd: self.master.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let timeout_ms = remaining.min(Duration::from_millis(50)).as_millis().max(1) as i32;
            // SAFETY: descriptor points to one initialized pollfd for the duration of poll.
            let ready = unsafe { libc::poll(&mut descriptor, 1, timeout_ms) };
            assert!(ready >= 0, "poll outer PTY: {}", io::Error::last_os_error());
            if ready > 0 {
                let mut buffer = [0; 4096];
                match self.master.read(&mut buffer) {
                    Ok(count) => self.output.extend_from_slice(&buffer[..count]),
                    Err(error) if error.raw_os_error() == Some(libc::EIO) => {}
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => panic!("read outer PTY: {error}"),
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for ExecPty {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }

        // Let Glide run its PTY cleanup path so an interrupted test does not orphan its child.
        // SAFETY: the PID is the live child process owned by this guard.
        unsafe {
            libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(target_os = "macos")]
fn open_test_pty() -> io::Result<(File, File)> {
    let mut master = -1;
    let mut slave = -1;
    let mut size = libc::winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: openpty initializes both descriptors on success; size is valid and termios is null.
    let result = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }

    // SAFETY: openpty returned two owned descriptors that are transferred to File.
    Ok(unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) })
}

#[cfg(target_os = "macos")]
fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}
