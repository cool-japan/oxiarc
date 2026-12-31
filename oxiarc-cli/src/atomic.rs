//! Writing whole files so that a failure leaves nothing half-done.

use crate::error::{CliError, CliResult};
use crate::output::Out;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

/// Where a command's result goes.
#[derive(Debug, Clone, Copy)]
pub enum Destination<'a> {
    Stdout,
    File(&'a Path),
}

impl<'a> Destination<'a> {
    pub fn new(path: &'a str) -> Self {
        if path == "-" {
            Self::Stdout
        } else {
            Self::File(Path::new(path))
        }
    }

    /// Run `write` and make its output appear at the destination, for a
    /// file only once it is complete.
    pub fn write(
        self,
        out: &mut Out,
        write: impl FnOnce(&mut dyn Write) -> CliResult<()>,
    ) -> CliResult<()> {
        match self {
            Self::File(path) => replace_file(path, write),
            Self::Stdout => {
                let mut sink = ToStdout { out, error: None };
                let result = write(&mut sink);
                // The original error knows about closed pipes; what comes
                // back through the archive writers does not.
                match sink.error.take() {
                    Some(error) => Err(error),
                    None => result,
                }
            }
        }
    }
}

struct ToStdout<'a> {
    out: &'a mut Out,
    error: Option<CliError>,
}

impl ToStdout<'_> {
    fn note(&mut self, result: CliResult<()>) -> io::Result<()> {
        result.map_err(|e| {
            self.error.get_or_insert(e);
            io::Error::other("standard output failed")
        })
    }
}

impl Write for ToStdout<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let result = self.out.bytes(data);
        self.note(result).map(|()| data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let result = self.out.flush();
        self.note(result)
    }
}

/// A temporary file that disappears unless it is put in place.
struct Temporary(Option<PathBuf>);

impl Drop for Temporary {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

fn create_temporary(target: &Path) -> CliResult<(Temporary, File)> {
    let name = target.file_name().unwrap_or_default();
    for attempt in 0..100u32 {
        let mut name = name.to_os_string();
        name.push(format!(".{}-{attempt}.tmp", std::process::id()));
        let path = target.with_file_name(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((Temporary(Some(path)), file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(CliError::file(target, &e)),
        }
    }
    Err(CliError::io(format!(
        "{}: cannot find a name for a temporary file next to it",
        target.display()
    )))
}

/// Create or replace the file at `path` with what `write` produces.
///
/// The output goes to a temporary file in the same directory, which takes
/// the place of `path` only when everything has succeeded. An existing file
/// keeps its permissions; a symbolic link keeps pointing where it does. A
/// device or pipe is written to directly.
fn replace_file(path: &Path, write: impl FnOnce(&mut dyn Write) -> CliResult<()>) -> CliResult<()> {
    let existing = match fs::metadata(path) {
        Ok(meta) => Some(meta),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(CliError::file(path, &e)),
    };
    let target = match &existing {
        Some(meta) if meta.is_dir() => {
            return Err(CliError::io(format!("{}: is a directory", path.display())));
        }
        Some(meta) if !meta.is_file() => {
            let file = OpenOptions::new()
                .write(true)
                .open(path)
                .map_err(|e| CliError::file(path, &e))?;
            return fill(path, &file, write);
        }
        Some(_) => fs::canonicalize(path).map_err(|e| CliError::file(path, &e))?,
        None => path.to_path_buf(),
    };

    let (mut temporary, file) = create_temporary(&target)?;
    // First of all, so that a private archive is never readable by others.
    if let Some(meta) = &existing {
        file.set_permissions(meta.permissions())
            .map_err(|e| CliError::file(path, &e))?;
    }
    fill(path, &file, write)?;
    if existing.is_some() {
        // The old content must not go before the new one is really there.
        file.sync_all().map_err(|e| CliError::file(path, &e))?;
    }
    drop(file);
    if let Some(from) = &temporary.0 {
        fs::rename(from, &target).map_err(|e| CliError::file(path, &e))?;
    }
    temporary.0 = None;
    Ok(())
}

fn fill(
    path: &Path,
    file: &File,
    write: impl FnOnce(&mut dyn Write) -> CliResult<()>,
) -> CliResult<()> {
    let mut writer = BufWriter::new(file);
    write(&mut writer)?;
    writer.flush().map_err(|e| CliError::file(path, &e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oxiarc_atomic_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch");
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .expect("list")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_failure_changes_nothing_and_leaves_nothing() {
        let dir = scratch("fail");
        let path = dir.join("a");
        fs::write(&path, "before").expect("write");
        let result = replace_file(&path, |w| {
            w.write_all(b"half")?;
            Err(CliError::failure("no"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&path).expect("read"), b"before");
        assert_eq!(names(&dir), ["a"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn permissions_and_links_survive() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("keep");
        let path = dir.join("real");
        fs::write(&path, "before").expect("write");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).expect("chmod");
        std::os::unix::fs::symlink("real", dir.join("link")).expect("link");
        replace_file(&dir.join("link"), |w| Ok(w.write_all(b"after")?)).expect("replace");
        assert_eq!(fs::read(&path).expect("read"), b"after");
        let mode = fs::metadata(&path).expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        let link = fs::symlink_metadata(dir.join("link")).expect("stat link");
        assert!(link.file_type().is_symlink());
        assert_eq!(names(&dir).len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
