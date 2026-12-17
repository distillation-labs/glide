mod cli;
mod error;
mod interactive;
mod spell;

use cli::Command;
use error::Error;
use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

const HELP_TEXT: &str = "Glide\n\nUSAGE:\n  glide check --text \"Explian how neurel networks works\"\n  glide exec codex\n  glide exec claude\n  glide exec gemini\n\nOUTPUT:\n  MESSAGE <original> <replacement> <start> <end>\n  APPLY <corrected text>\n";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let exit_code = exit_code_for(&error);
            let _ = writeln!(io::stderr().lock(), "glide: {error}");
            exit_code
        }
    }
}

fn run() -> Result<(), Error> {
    match cli::parse(std::env::args_os().skip(1))? {
        Command::Help => write_stdout(HELP_TEXT),
        Command::Check { text } => {
            let report = spell::SpellEngine::new()
                .check_text(&text)
                .map_err(|message| Error::operation_message("spell check failed", message))?;
            write_stdout(&report)
        }
        Command::Exec { program, args } => run_interactive(program, args),
    }
}

fn run_interactive(program: OsString, args: Vec<OsString>) -> Result<(), Error> {
    let program = into_interactive_string(program, "program name")?;
    let args = args
        .into_iter()
        .map(|arg| into_interactive_string(arg, "child argument"))
        .collect::<Result<Vec<_>, _>>()?;
    interactive::run(program, args)
        .map_err(|message| Error::operation_message("interactive mode failed", message))
}

fn into_interactive_string(value: OsString, kind: &'static str) -> Result<String, Error> {
    value.into_string().map_err(|_| Error::child_argument(kind))
}

fn write_stdout(output: &str) -> Result<(), Error> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(output.as_bytes())?;
    stdout.flush()?;
    Ok(())
}

fn exit_code_for(error: &Error) -> ExitCode {
    match error {
        Error::Usage(_) => ExitCode::from(2),
        _ => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::exit_code_for;
    use crate::error::{Error, UsageError};
    use std::io;
    use std::process::ExitCode;

    #[test]
    fn maps_usage_and_runtime_errors_to_distinct_exit_codes() {
        assert_eq!(
            exit_code_for(&Error::Usage(UsageError::MissingText)),
            ExitCode::from(2)
        );
        assert_eq!(
            exit_code_for(&Error::Io(io::Error::new(
                io::ErrorKind::Other,
                "broken output"
            ))),
            ExitCode::FAILURE
        );
    }
}
