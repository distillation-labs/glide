//! Parsing and validation for Glide's command-line interface.

use std::ffi::OsString;

use crate::diagnostics::{Error, UsageError};

/// Human-readable command-line and output-protocol reference.
pub(crate) const HELP_TEXT: &str = "Glide\n\nUSAGE:\n  glide help\n  glide check --text \"...\"\n  glide exec <program> [args...]\n\nCHECK OUTPUT:\n  MESSAGE <original> <replacement> <start> <end>\n  APPLY <corrected text>\n  APPLY64 <base64-encoded corrected text>\n";

/// A validated top-level Glide command.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Command {
    Help,
    Check {
        text: String,
    },
    Exec {
        program: OsString,
        args: Vec<OsString>,
    },
}

/// Parses operating-system arguments into a validated command.
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, Error> {
    let mut args = args.into_iter();
    let Some(command) = args.next() else {
        return Ok(Command::Help);
    };
    let command = command
        .into_string()
        .map_err(|_| Error::Usage(UsageError::InvalidUtf8("command name")))?;

    match command.as_str() {
        "help" | "--help" | "-h" => {
            if args.next().is_some() {
                Err(Error::Usage(UsageError::HelpArgumentsNotAllowed))
            } else {
                Ok(Command::Help)
            }
        }
        "check" => parse_check(args),
        "exec" => parse_exec(args),
        _ => Err(Error::Usage(UsageError::UnknownCommand(command))),
    }
}

fn parse_check(args: impl IntoIterator<Item = OsString>) -> Result<Command, Error> {
    let mut args = args.into_iter();
    let mut text = None;

    while let Some(arg) = args.next() {
        let arg = arg
            .into_string()
            .map_err(|_| Error::Usage(UsageError::InvalidUtf8("option flag")))?;
        match arg.as_str() {
            "--text" => {
                if text.is_some() {
                    return Err(Error::Usage(UsageError::DuplicateText));
                }
                let value = args
                    .next()
                    .ok_or_else(|| Error::Usage(UsageError::MissingTextValue))?;
                let value = value
                    .into_string()
                    .map_err(|_| Error::Usage(UsageError::InvalidUtf8("text value")))?;
                text = Some(value);
            }
            _ => return Err(Error::Usage(UsageError::UnknownArgument(arg))),
        }
    }

    text.map(|text| Command::Check { text })
        .ok_or_else(|| Error::Usage(UsageError::MissingText))
}

fn parse_exec(args: impl IntoIterator<Item = OsString>) -> Result<Command, Error> {
    let mut args = args.into_iter();
    let program = args
        .next()
        .ok_or_else(|| Error::Usage(UsageError::MissingProgram))?;
    Ok(Command::Exec {
        program,
        args: args.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::{parse, Command};
    use crate::diagnostics::{Error, UsageError};
    use std::ffi::OsString;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    fn assert_usage_error(result: Result<Command, Error>, expected: UsageError) {
        assert!(matches!(result, Err(Error::Usage(actual)) if actual == expected));
    }

    #[test]
    fn parses_check_and_exec_commands() {
        assert_eq!(
            parse(args(&["check", "--text", "Hello world"])).unwrap(),
            Command::Check {
                text: String::from("Hello world")
            }
        );
        assert_eq!(
            parse(args(&["exec", "codex", "--model", "fast"])).unwrap(),
            Command::Exec {
                program: OsString::from("codex"),
                args: args(&["--model", "fast"])
            }
        );
    }

    #[test]
    fn parses_terminal_coding_harness_programs() {
        for program in ["opencode", "claude", "gemini", "codex", "grok", "pi"] {
            assert_eq!(
                parse(args(&["exec", program])).unwrap(),
                Command::Exec {
                    program: OsString::from(program),
                    args: Vec::new(),
                }
            );
        }
    }

    #[test]
    fn preserves_non_utf8_child_program_and_arguments() {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;

            let program = OsString::from_vec(vec![b'p', 0x80]);
            let argument = OsString::from_vec(vec![b'a', 0xff]);
            assert_eq!(
                parse(vec![
                    OsString::from("exec"),
                    program.clone(),
                    argument.clone()
                ])
                .unwrap(),
                Command::Exec {
                    program,
                    args: vec![argument],
                }
            );
        }
    }

    #[test]
    fn rejects_missing_duplicate_and_unknown_check_arguments() {
        assert_usage_error(parse(args(&["check"])), UsageError::MissingText);
        assert_usage_error(
            parse(args(&["check", "--text"])),
            UsageError::MissingTextValue,
        );
        assert_usage_error(
            parse(args(&["check", "--text", "one", "--text", "two"])),
            UsageError::DuplicateText,
        );
        assert_usage_error(
            parse(args(&["check", "--other"])),
            UsageError::UnknownArgument(String::from("--other")),
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_non_utf8_command_names_flags_and_text() {
        use std::os::unix::ffi::OsStringExt;

        assert_usage_error(
            parse(vec![OsString::from_vec(vec![0xff])]),
            UsageError::InvalidUtf8("command name"),
        );
        assert_usage_error(
            parse(vec![
                OsString::from("check"),
                OsString::from_vec(vec![0xff]),
            ]),
            UsageError::InvalidUtf8("option flag"),
        );
        assert_usage_error(
            parse(vec![
                OsString::from("check"),
                OsString::from("--text"),
                OsString::from_vec(vec![0xff]),
            ]),
            UsageError::InvalidUtf8("text value"),
        );
    }

    #[test]
    fn accepts_each_help_form() {
        for values in [&[][..], &["help"], &["--help"], &["-h"]] {
            assert_eq!(parse(args(values)).unwrap(), Command::Help);
        }
    }

    #[test]
    fn rejects_help_commands_with_trailing_arguments() {
        for values in [
            &["help", "extra"][..],
            &["--help", "--unknown"],
            &["-h", "extra"],
        ] {
            assert_usage_error(parse(args(values)), UsageError::HelpArgumentsNotAllowed);
        }
    }
}
