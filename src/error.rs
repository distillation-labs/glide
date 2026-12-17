use std::error::Error as StdError;
use std::fmt;
use std::io;

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum UsageError {
    UnknownCommand(String),
    UnknownArgument(String),
    MissingText,
    MissingTextValue,
    DuplicateText,
    MissingProgram,
    HelpArgumentsNotAllowed,
    InvalidUtf8(&'static str),
}

impl fmt::Display for UsageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCommand(command) => write!(formatter, "unknown command: {command}"),
            Self::UnknownArgument(argument) => write!(formatter, "unknown argument: {argument}"),
            Self::MissingText => write!(formatter, "usage: glide check --text \"...\""),
            Self::MissingTextValue => write!(formatter, "missing value for --text"),
            Self::DuplicateText => write!(formatter, "--text may only be specified once"),
            Self::MissingProgram => {
                write!(
                    formatter,
                    "usage: glide exec <codex|claude|gemini> [args...]"
                )
            }
            Self::HelpArgumentsNotAllowed => write!(formatter, "help does not accept arguments"),
            Self::InvalidUtf8(value) => write!(formatter, "{value} must be valid UTF-8"),
        }
    }
}

impl StdError for UsageError {}

pub(crate) enum Error {
    Usage(UsageError),
    Io(io::Error),
    WorkerPanic {
        worker: &'static str,
    },
    Operation {
        context: &'static str,
        source: Box<dyn StdError + Send + Sync>,
    },
    Pty {
        context: &'static str,
        source: Box<dyn StdError + Send + Sync>,
    },
    #[cfg(not(unix))]
    UnsupportedPlatform {
        operation: &'static str,
    },
}

impl Error {
    pub(crate) fn operation<E>(context: &'static str, source: E) -> Self
    where
        E: StdError + Send + Sync + 'static,
    {
        Self::Operation {
            context,
            source: Box::new(source),
        }
    }

    pub(crate) fn operation_message(context: &'static str, message: impl Into<String>) -> Self {
        Self::Operation {
            context,
            source: Box::new(MessageError(message.into())),
        }
    }

    pub(crate) fn pty(context: &'static str, source: Box<dyn StdError + Send + Sync>) -> Self {
        Self::Pty { context, source }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(error) => error.fmt(formatter),
            Self::Io(error) => write!(formatter, "I/O error: {error}"),
            Self::Operation { context, source } | Self::Pty { context, source } => {
                write!(formatter, "{context}: {source}")
            }
            Self::WorkerPanic { worker } => write!(formatter, "{worker} worker panicked"),
            #[cfg(not(unix))]
            Self::UnsupportedPlatform { operation } => {
                write!(formatter, "{operation} is not supported on this platform")
            }
        }
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(error) => formatter.debug_tuple("Usage").field(error).finish(),
            Self::Io(error) => formatter.debug_tuple("Io").field(error).finish(),
            Self::WorkerPanic { worker } => formatter
                .debug_struct("WorkerPanic")
                .field("worker", worker)
                .finish(),
            Self::Operation { context, source } => formatter
                .debug_struct("Operation")
                .field("context", context)
                .field("source", source)
                .finish(),
            Self::Pty { context, source } => formatter
                .debug_struct("Pty")
                .field("context", context)
                .field("source", source)
                .finish(),
            #[cfg(not(unix))]
            Self::UnsupportedPlatform { operation } => formatter
                .debug_struct("UnsupportedPlatform")
                .field("operation", operation)
                .finish(),
        }
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Usage(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::Operation { source, .. } | Self::Pty { source, .. } => Some(source.as_ref()),
            Self::WorkerPanic { .. } => None,
            #[cfg(not(unix))]
            Self::UnsupportedPlatform { .. } => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Debug)]
struct MessageError(String);

impl fmt::Display for MessageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl StdError for MessageError {}

#[cfg(test)]
mod tests {
    use super::Error;
    use std::error::Error as StdError;
    use std::io;

    #[test]
    fn operation_errors_keep_their_source() {
        let error = Error::operation(
            "spell check failed",
            io::Error::new(io::ErrorKind::Other, "native spell service failed"),
        );

        assert_eq!(
            error.to_string(),
            "spell check failed: native spell service failed"
        );
        assert_eq!(
            error.source().unwrap().to_string(),
            "native spell service failed"
        );
    }
}
