//! Glide's command-line entry point and top-level dispatch.

mod command_line;
mod diagnostics;
mod live_mode;
mod spell;

use command_line::Command;
use diagnostics::Error;
use live_mode::ChildOutcome;
use std::io::{self, Write};
use std::process::ExitCode;

/// Runs Glide and converts errors into user-facing exit statuses.
fn main() -> ExitCode {
    match run() {
        Ok(exit_code) => exit_code,
        Err(error) => report_error(&error),
    }
}

/// Parses the command line and dispatches to the selected subsystem.
fn run() -> Result<ExitCode, Error> {
    match command_line::parse(std::env::args_os().skip(1))? {
        Command::Help => {
            write_stdout(command_line::HELP_TEXT)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Check { text } => {
            let report = spell::SpellEngine::new().check(&text)?;
            write_stdout(&report.to_protocol_string())?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Suggest { text } => {
            let output = spell::SpellEngine::new().suggest_prompt(&text)?;
            write_stdout(&output)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Complete { prefix, context } => {
            let engine = spell::SpellEngine::new();
            let completion = match context {
                Some(context) => engine.complete_prompt_word_in_context(&prefix, &context)?,
                None => engine.complete_prompt_word(&prefix)?,
            };
            write_stdout(&completion_protocol(completion))?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Predict => {
            let engine = spell::SpellEngine::new();
            engine.run_prediction_jsonl(io::stdin().lock(), io::stdout().lock())?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Exec { program, args } => {
            let status = live_mode::run(program, args)?;
            Ok(exit_code_for_child(status))
        }
    }
}

/// Writes and flushes a complete value to standard output.
fn write_stdout(output: &str) -> Result<(), Error> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(output.as_bytes())?;
    stdout.flush()?;
    Ok(())
}

/// Encodes an optional dictionary completion using the CLI output protocol.
fn completion_protocol(completion: Option<String>) -> String {
    completion.map_or_else(String::new, |word| format!("COMPLETION {word}\n"))
}

/// Maps application errors to their process exit status.
fn exit_code_for_error(error: &Error) -> ExitCode {
    match error {
        Error::Usage(_) => ExitCode::from(2),
        _ => ExitCode::FAILURE,
    }
}

/// Converts a child outcome to a conventional shell exit status.
fn exit_code_for_child(outcome: ChildOutcome) -> ExitCode {
    let code = match outcome {
        ChildOutcome::Exited(code) => code,
        ChildOutcome::Signaled(signal) => {
            signal.saturating_add(128).clamp(0, i32::from(u8::MAX)) as u8
        }
    };
    ExitCode::from(code)
}

/// Prints a sanitized diagnostic and returns its process exit status.
fn report_error(error: &Error) -> ExitCode {
    let exit_code = exit_code_for_error(error);
    let message = error
        .to_string()
        .chars()
        .map(|character| {
            if character.is_control() || matches!(character, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                character
            }
        })
        .collect::<String>();
    match writeln!(io::stderr().lock(), "glide: {message}") {
        Ok(()) => exit_code,
        Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::{completion_protocol, exit_code_for_child, exit_code_for_error};
    use crate::diagnostics::{Error, UsageError};
    use crate::live_mode::ChildOutcome;
    use std::io;
    use std::process::ExitCode;

    #[test]
    fn encodes_completion_and_no_completion_protocols() {
        assert_eq!(
            completion_protocol(Some(String::from("completion"))),
            "COMPLETION completion\n"
        );
        assert_eq!(completion_protocol(None), "");
    }

    #[test]
    fn maps_usage_and_runtime_errors_to_distinct_exit_codes() {
        assert_eq!(
            exit_code_for_error(&Error::Usage(UsageError::MissingText)),
            ExitCode::from(2)
        );
        assert_eq!(
            exit_code_for_error(&Error::Io(io::Error::other("broken output"))),
            ExitCode::FAILURE
        );
    }

    #[test]
    fn preserves_normal_child_exit_codes() {
        assert_eq!(
            exit_code_for_child(ChildOutcome::Exited(37)),
            ExitCode::from(37)
        );
        assert_eq!(
            exit_code_for_child(ChildOutcome::Exited(u8::MAX)),
            ExitCode::from(u8::MAX)
        );
    }

    #[test]
    fn maps_child_signal_termination_to_shell_status() {
        assert_eq!(
            exit_code_for_child(ChildOutcome::Signaled(9)),
            ExitCode::from(137)
        );
        assert_eq!(
            exit_code_for_child(ChildOutcome::Signaled(i32::MAX)),
            ExitCode::from(u8::MAX)
        );
    }
}
