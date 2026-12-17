mod cli;
mod error;
mod interactive;
mod spell;

use cli::Command;
use error::Error;
use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(exit_code) => exit_code,
        Err(error) => report_error(&error),
    }
}

fn run() -> Result<ExitCode, Error> {
    match cli::parse(std::env::args_os().skip(1))? {
        Command::Help => {
            write_stdout(cli::HELP_TEXT)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Check { text } => {
            let report = spell::SpellEngine::new().check(&text)?;
            write_stdout(&report.to_protocol_string())?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Exec { program, args } => {
            let status = interactive::run(program, args)?;
            Ok(exit_code_for_child(status))
        }
    }
}

fn write_stdout(output: &str) -> Result<(), Error> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(output.as_bytes())?;
    stdout.flush()?;
    Ok(())
}

fn exit_code_for_error(error: &Error) -> ExitCode {
    match error {
        Error::Usage(_) => ExitCode::from(2),
        _ => ExitCode::FAILURE,
    }
}

fn exit_code_for_child(status: portable_pty::ExitStatus) -> ExitCode {
    ExitCode::from(u8::try_from(status.exit_code()).unwrap_or(1))
}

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
    use super::exit_code_for_error;
    use crate::error::{Error, UsageError};
    use std::io;
    use std::process::ExitCode;

    #[test]
    fn maps_usage_and_runtime_errors_to_distinct_exit_codes() {
        assert_eq!(
            exit_code_for_error(&Error::Usage(UsageError::MissingText)),
            ExitCode::from(2)
        );
        assert_eq!(
            exit_code_for_error(&Error::Io(io::Error::new(
                io::ErrorKind::Other,
                "broken output"
            ))),
            ExitCode::FAILURE
        );
    }
}
