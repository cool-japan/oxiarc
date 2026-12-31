//! The CLI's error type: a message plus the exit status it leads to.
//!
//! | Status | Meaning |
//! |---|---|
//! | 0 | success |
//! | 1 | the input could not be processed |
//! | 2 | wrong usage |
//! | 3 | a check was made and did not pass |
//! | 4 | input/output error |
//!
//! `exec` additionally passes on the status of the commands it ran.

use oxiarc_core::error::OxiArcError;
use std::fmt;
use std::io;
use std::path::Path;

pub const EXIT_FAILURE: i32 = 1;
pub const EXIT_USAGE: i32 = 2;
pub const EXIT_CHECK_FAILED: i32 = 3;
pub const EXIT_IO: i32 = 4;

pub type CliResult<T> = Result<T, CliError>;

/// Why a command stopped.
#[derive(Debug)]
pub struct CliError {
    code: i32,
    message: Option<String>,
    cause: Cause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cause {
    /// Anything not told apart, damaged input included.
    Other,
    /// A `--limit` was exceeded.
    Limit,
    /// The input is of a kind the command cannot work on.
    Unsupported,
}

impl CliError {
    fn with(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: Some(message.into()),
            cause: Cause::Other,
        }
    }

    /// The input cannot be processed.
    pub fn failure(message: impl Into<String>) -> Self {
        Self::with(EXIT_FAILURE, message)
    }

    /// The command was called wrongly.
    pub fn usage(message: impl Into<String>) -> Self {
        Self::with(EXIT_USAGE, message)
    }

    /// Reading or writing failed.
    pub fn io(message: impl Into<String>) -> Self {
        Self::with(EXIT_IO, message)
    }

    /// A `--limit` was exceeded.
    pub fn limit(message: impl Into<String>) -> Self {
        Self {
            cause: Cause::Limit,
            ..Self::failure(message)
        }
    }

    /// The input is fine as far as is known, but not something to work on.
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self {
            cause: Cause::Unsupported,
            ..Self::failure(message)
        }
    }

    /// Everything worth saying has been said; just exit with `code`.
    pub fn silent(code: i32) -> Self {
        Self {
            code,
            message: None,
            cause: Cause::Other,
        }
    }

    /// Our standard output was closed by its reader, as in `| head`. That
    /// is a normal way for a pipeline to end, not an error.
    pub fn stdout_closed() -> Self {
        Self::silent(0)
    }

    /// A file-system error, naming the file.
    pub fn file(path: &Path, error: &io::Error) -> Self {
        Self::with(io_code(error), format!("{}: {error}", path.display()))
    }

    pub fn code(&self) -> i32 {
        self.code
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn is_limit(&self) -> bool {
        self.cause == Cause::Limit
    }

    /// Turn "cannot be processed" into "did not pass the check".
    pub fn into_failed_check(mut self) -> Self {
        if self.code == EXIT_FAILURE && self.cause == Cause::Other {
            self.code = EXIT_CHECK_FAILED;
        }
        self
    }

    /// Prefix the message with what was being worked on.
    pub fn context(mut self, what: impl fmt::Display) -> Self {
        self.message = self.message.map(|m| format!("{what}: {m}"));
        self
    }
}

/// Decoders report damaged content through [`io::Error`] as well. Only a
/// genuine problem with a file or device is an I/O error to the user.
fn io_code(error: &io::Error) -> i32 {
    match error.kind() {
        io::ErrorKind::InvalidData
        | io::ErrorKind::UnexpectedEof
        | io::ErrorKind::InvalidInput
        | io::ErrorKind::Unsupported => EXIT_FAILURE,
        // Codecs also wrap their own errors as `Other`; real I/O errors
        // carry an OS error number.
        io::ErrorKind::Other if error.raw_os_error().is_none() => EXIT_FAILURE,
        _ => EXIT_IO,
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.message {
            Some(message) => f.write_str(message),
            None => write!(f, "exit status {}", self.code),
        }
    }
}

impl std::error::Error for CliError {}

impl From<String> for CliError {
    fn from(message: String) -> Self {
        Self::failure(message)
    }
}

impl From<&str> for CliError {
    fn from(message: &str) -> Self {
        Self::failure(message)
    }
}

impl From<io::Error> for CliError {
    fn from(error: io::Error) -> Self {
        Self::with(io_code(&error), error.to_string())
    }
}

impl From<OxiArcError> for CliError {
    fn from(error: OxiArcError) -> Self {
        match error {
            OxiArcError::Io(inner) => inner.into(),
            other => Self::failure(other.to_string()),
        }
    }
}

impl From<serde_json::Error> for CliError {
    fn from(error: serde_json::Error) -> Self {
        Self::failure(error.to_string())
    }
}

impl From<dialoguer::Error> for CliError {
    fn from(error: dialoguer::Error) -> Self {
        Self::failure(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_follow_the_kind_of_error() {
        let missing = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(CliError::from(missing).code(), EXIT_IO);
        let damaged = io::Error::new(io::ErrorKind::InvalidData, "bad block");
        assert_eq!(CliError::from(damaged).code(), EXIT_FAILURE);
        let crc = OxiArcError::crc_mismatch(1, 2);
        assert_eq!(CliError::from(crc).code(), EXIT_FAILURE);
        assert_eq!(
            CliError::failure("x").into_failed_check().code(),
            EXIT_CHECK_FAILED
        );
        assert_eq!(CliError::io("x").into_failed_check().code(), EXIT_IO);
        assert_eq!(
            CliError::limit("x").into_failed_check().code(),
            EXIT_FAILURE
        );
        assert!(CliError::stdout_closed().message().is_none());
    }
}
