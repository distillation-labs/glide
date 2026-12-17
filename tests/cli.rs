use std::process::{Command, Output, Stdio};

const HELP_TEXT: &str = "Glide\n\nUSAGE:\n  glide help\n  glide check --text \"...\"\n  glide exec <codex|claude|gemini> [args...]\n\nCHECK OUTPUT:\n  MESSAGE <original> <replacement> <start> <end>\n  APPLY <corrected text>\n  APPLY64 <base64-encoded corrected text>\n";

fn run_glide(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_glide"))
        .args(args)
        .env_remove("GLIDE_ALLOW_ANY")
        .output()
        .expect("Glide process starts")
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
        (&["check"], "usage: glide check --text \"...\""),
        (&["check", "--text"], "missing value for --text"),
        (
            &["check", "--text", "one", "--text", "two"],
            "--text may only be specified once",
        ),
        (&["check", "--unknown"], "unknown argument: --unknown"),
        (&["help", "extra"], "help does not accept arguments"),
    ];

    for (args, diagnostic) in cases {
        let output = run_glide(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_glide_only_diagnostic(&output, diagnostic);
    }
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
fn unapproved_target_is_rejected_before_starting_a_pty() {
    let output = run_glide(&["exec", "not-a-supported-cli"]);
    assert_eq!(output.status.code(), Some(1));
    assert_glide_only_diagnostic(
        &output,
        "interactive program is not allowlisted: allowed basenames: codex, claude, gemini",
    );
}

#[cfg(unix)]
#[test]
fn redirected_stdin_fails_before_interactive_setup() {
    let output = Command::new(env!("CARGO_BIN_EXE_glide"))
        .args(["exec", "/bin/sh", "-c", "exit 0"])
        .env("GLIDE_ALLOW_ANY", "1")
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
