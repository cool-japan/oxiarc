//! Standard output and standard error.
//!
//! Results (listings, file content, JSON) go to standard output through
//! [`Out`]; everything that merely tells the user what is happening goes to
//! standard error, so that a pipeline only ever sees data.

use crate::error::{CliError, CliResult};
use std::fmt::Display;
use std::io::{self, BufWriter, IsTerminal, Write};

/// Buffered standard output that ends the program quietly when the reading
/// side of a pipe is closed.
pub struct Out {
    inner: Box<dyn Write>,
    /// Whether informational messages are wanted.
    quiet: bool,
}

fn stdout_error(error: &io::Error) -> CliError {
    if error.kind() == io::ErrorKind::BrokenPipe {
        CliError::stdout_closed()
    } else {
        CliError::io(format!("<stdout>: {error}"))
    }
}

impl Out {
    pub fn new(quiet: bool) -> Self {
        let stdout = io::stdout();
        let inner: Box<dyn Write> = if stdout.is_terminal() {
            Box::new(stdout)
        } else {
            Box::new(BufWriter::new(stdout))
        };
        Self { inner, quiet }
    }

    pub fn is_quiet(&self) -> bool {
        self.quiet
    }

    /// Write one line of result.
    pub fn line(&mut self, text: impl Display) -> CliResult<()> {
        writeln!(self.inner, "{text}").map_err(|e| stdout_error(&e))
    }

    /// Write raw bytes of result.
    pub fn bytes(&mut self, data: &[u8]) -> CliResult<()> {
        self.inner.write_all(data).map_err(|e| stdout_error(&e))
    }

    pub fn flush(&mut self) -> CliResult<()> {
        self.inner.flush().map_err(|e| stdout_error(&e))
    }

    /// Tell the user something, unless `--quiet` was given.
    pub fn info(&self, text: impl Display) {
        if !self.quiet {
            note(text);
        }
    }

    /// Report a problem that does not stop the command.
    pub fn warn(&self, text: impl Display) {
        note(format_args!("warning: {text}"));
    }
}

/// Write a line to standard error. A closed standard error must not take the
/// program down, which is what `eprintln!` would do.
pub fn note(text: impl Display) {
    let _ = writeln!(io::stderr(), "{text}");
}

/// `writeln!` to an [`Out`], propagating errors.
macro_rules! outln {
    ($out:expr) => { $out.line("")? };
    ($out:expr, $($arg:tt)*) => { $out.line(format_args!($($arg)*))? };
}
pub(crate) use outln;
