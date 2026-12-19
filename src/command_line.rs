//! Parsing and validation for Glide's command-line interface.

use std::ffi::OsString;

use crate::diagnostics::{Error, UsageError};

/// Human-readable command-line and output-protocol reference.
pub(crate) const HELP_TEXT: &str = "Glide\n\nUSAGE:\n  glide help\n  glide check --text \"...\"\n  glide suggest --text \"...\"\n  glide complete --prefix \"...\" [--context \"...\"]\n  glide predict --jsonl-v1\n  glide exec <program> [args...]\n\nINTERNAL PREDICTION PROTOCOL:\n  Private JSONL v1 stdio transport for adapters; not a general user text command.\n\nCHECK OUTPUT:\n  MESSAGE <original> <replacement> <start> <end>\n  APPLY <corrected text>\n  APPLY64 <base64-encoded corrected text>\n\nSUGGEST OUTPUT:\n  Correction protocol when a fix is found; otherwise COMPLETION <full word>\n\nCOMPLETE OUTPUT:\n  COMPLETION <full word>\n";

/// A validated top-level Glide command.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Command {
    Help,
    Predict,
    Complete {
        prefix: String,
        context: Option<String>,
    },
    Check {
        text: String,
    },
    Suggest {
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
        "complete" => parse_complete(args),
        "predict" => parse_predict(args),
        "suggest" => parse_suggest(args),
        "exec" => parse_exec(args),
        _ => Err(Error::Usage(UsageError::UnknownCommand(command))),
    }
}

fn parse_predict(args: impl IntoIterator<Item = OsString>) -> Result<Command, Error> {
    let mut protocol_flag_seen = false;

    for arg in args {
        let arg = arg
            .into_string()
            .map_err(|_| Error::Usage(UsageError::InvalidUtf8("option flag")))?;
        match arg.as_str() {
            "--jsonl-v1" if protocol_flag_seen => {
                return Err(Error::Usage(UsageError::UnknownArgument(String::from(
                    "--jsonl-v1 (duplicate)",
                ))));
            }
            "--jsonl-v1" => protocol_flag_seen = true,
            _ => return Err(Error::Usage(UsageError::UnknownArgument(arg))),
        }
    }

    if protocol_flag_seen {
        Ok(Command::Predict)
    } else {
        Err(Error::Usage(UsageError::UnknownArgument(String::from(
            "--jsonl-v1 is required",
        ))))
    }
}

fn parse_complete(args: impl IntoIterator<Item = OsString>) -> Result<Command, Error> {
    let mut args = args.into_iter();
    let mut prefix = None;
    let mut context = None;

    while let Some(arg) = args.next() {
        let arg = arg
            .into_string()
            .map_err(|_| Error::Usage(UsageError::InvalidUtf8("option flag")))?;
        match arg.as_str() {
            "--prefix" => {
                if prefix.is_some() {
                    return Err(Error::Usage(UsageError::DuplicatePrefix));
                }
                let value = args
                    .next()
                    .ok_or_else(|| Error::Usage(UsageError::MissingPrefixValue))?;
                let value = value
                    .into_string()
                    .map_err(|_| Error::Usage(UsageError::InvalidUtf8("prefix")))?;
                prefix = Some(value);
            }
            "--context" => {
                if context.is_some() {
                    return Err(Error::Usage(UsageError::DuplicateContext));
                }
                let value = args
                    .next()
                    .ok_or_else(|| Error::Usage(UsageError::MissingContextValue))?;
                let value = value
                    .into_string()
                    .map_err(|_| Error::Usage(UsageError::InvalidUtf8("context")))?;
                context = Some(value);
            }
            _ => return Err(Error::Usage(UsageError::UnknownArgument(arg))),
        }
    }

    prefix
        .map(|prefix| Command::Complete { prefix, context })
        .ok_or_else(|| Error::Usage(UsageError::MissingPrefix))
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

fn parse_suggest(args: impl IntoIterator<Item = OsString>) -> Result<Command, Error> {
    let mut args = args.into_iter();
    let mut text = None;

    while let Some(arg) = args.next() {
        let arg = arg
            .into_string()
            .map_err(|_| Error::Usage(UsageError::InvalidUtf8("option flag")))?;
        match arg.as_str() {
            "--text" => {
                if text.is_some() {
                    return Err(Error::Usage(UsageError::DuplicateSuggestText));
                }
                let value = args
                    .next()
                    .ok_or_else(|| Error::Usage(UsageError::MissingSuggestTextValue))?;
                let value = value
                    .into_string()
                    .map_err(|_| Error::Usage(UsageError::InvalidUtf8("text value")))?;
                text = Some(value);
            }
            _ => return Err(Error::Usage(UsageError::UnknownArgument(arg))),
        }
    }

    text.map(|text| Command::Suggest { text })
        .ok_or_else(|| Error::Usage(UsageError::MissingSuggestText))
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
    fn parses_suggest_text_and_reports_invalid_arguments() {
        assert_eq!(
            parse(args(&["suggest", "--text", "earlier line\nreceiv"])).unwrap(),
            Command::Suggest {
                text: String::from("earlier line\nreceiv"),
            }
        );
        assert_usage_error(parse(args(&["suggest"])), UsageError::MissingSuggestText);
        assert_usage_error(
            parse(args(&["suggest", "--text"])),
            UsageError::MissingSuggestTextValue,
        );
        assert_usage_error(
            parse(args(&["suggest", "--text", "one", "--text", "two"])),
            UsageError::DuplicateSuggestText,
        );
        assert_usage_error(
            parse(args(&["suggest", "--unknown"])),
            UsageError::UnknownArgument(String::from("--unknown")),
        );
    }

    #[test]
    fn parses_predict_jsonl_v1_protocol_command() {
        assert_eq!(
            parse(args(&["predict", "--jsonl-v1"])).unwrap(),
            Command::Predict
        );
    }

    #[test]
    fn predict_requires_exactly_one_jsonl_v1_flag() {
        assert_usage_error(
            parse(args(&["predict"])),
            UsageError::UnknownArgument(String::from("--jsonl-v1 is required")),
        );
        assert_usage_error(
            parse(args(&["predict", "--jsonl-v1", "--jsonl-v1"])),
            UsageError::UnknownArgument(String::from("--jsonl-v1 (duplicate)")),
        );
    }

    #[test]
    fn predict_rejects_unknown_and_trailing_arguments() {
        assert_usage_error(
            parse(args(&["predict", "--unknown"])),
            UsageError::UnknownArgument(String::from("--unknown")),
        );
        assert_usage_error(
            parse(args(&["predict", "--jsonl-v1", "extra"])),
            UsageError::UnknownArgument(String::from("extra")),
        );
    }

    #[test]
    fn parses_complete_prefix_and_optional_context() {
        assert_eq!(
            parse(args(&["complete", "--prefix", "Hel"])).unwrap(),
            Command::Complete {
                prefix: String::from("Hel"),
                context: None,
            }
        );
        assert_eq!(
            parse(args(&[
                "complete",
                "--context",
                "please ",
                "--prefix",
                "Hel"
            ]))
            .unwrap(),
            Command::Complete {
                prefix: String::from("Hel"),
                context: Some(String::from("please ")),
            }
        );
        assert_eq!(
            parse(args(&["complete", "--prefix", "Hel", "--context", ""])).unwrap(),
            Command::Complete {
                prefix: String::from("Hel"),
                context: Some(String::new()),
            }
        );
        assert_usage_error(parse(args(&["complete"])), UsageError::MissingPrefix);
        assert_usage_error(
            parse(args(&["complete", "--prefix"])),
            UsageError::MissingPrefixValue,
        );
        assert_usage_error(
            parse(args(&["complete", "--prefix", "one", "--prefix", "two"])),
            UsageError::DuplicatePrefix,
        );
        assert_usage_error(
            parse(args(&["complete", "--prefix", "Hel", "--context"])),
            UsageError::MissingContextValue,
        );
        assert_usage_error(
            parse(args(&[
                "complete",
                "--prefix",
                "Hel",
                "--context",
                "one",
                "--context",
                "two",
            ])),
            UsageError::DuplicateContext,
        );
        assert_usage_error(
            parse(args(&["complete", "--unknown"])),
            UsageError::UnknownArgument(String::from("--unknown")),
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
    fn rejects_non_utf8_command_names_flags_text_and_context() {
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
        assert_usage_error(
            parse(vec![
                OsString::from("suggest"),
                OsString::from("--text"),
                OsString::from_vec(vec![0xff]),
            ]),
            UsageError::InvalidUtf8("text value"),
        );
        assert_usage_error(
            parse(vec![
                OsString::from("complete"),
                OsString::from("--prefix"),
                OsString::from_vec(vec![0xff]),
            ]),
            UsageError::InvalidUtf8("prefix"),
        );
        assert_usage_error(
            parse(vec![
                OsString::from("complete"),
                OsString::from("--prefix"),
                OsString::from("word"),
                OsString::from("--context"),
                OsString::from_vec(vec![0xff]),
            ]),
            UsageError::InvalidUtf8("context"),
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
