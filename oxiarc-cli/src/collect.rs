//! Turning the files named on the command line into entries to be written.

use crate::error::{CliError, CliResult};
use crate::pack::{Kind, NewEntry};
use crate::utils::unix_mode;
use glob::Pattern;
use std::collections::HashSet;
use std::fs;
use std::io::{self, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// An entry and where on disk it comes from.
#[derive(Debug, Clone)]
pub struct Found {
    pub entry: NewEntry,
    pub path: PathBuf,
    pub size: u64,
}

impl Found {
    /// The content, for a regular file.
    pub fn read(&self) -> CliResult<Vec<u8>> {
        if self.entry.kind == Kind::File {
            fs::read(&self.path).map_err(|e| CliError::file(&self.path, &e))
        } else {
            Ok(Vec::new())
        }
    }
}

#[derive(Debug, Clone, Default, clap::Args)]
pub struct CollectArgs {
    /// Leave out files matching this pattern (glob; matched against the
    /// entry name and against the bare file name). Repeatable
    #[arg(short = 'X', long, value_name = "GLOB")]
    pub exclude: Vec<String>,

    /// Read the names of the files to add from FILE ("-" for stdin), one per
    /// line. They keep their directories, and a directory named here is
    /// added without its contents
    #[arg(long, value_name = "FILE")]
    pub files_from: Option<String>,

    /// Names in --files-from end in NUL instead of a newline (for find -print0)
    #[arg(short = '0', long, requires = "files_from")]
    pub null: bool,

    /// Look for the files in DIR; they are stored with their path relative
    /// to it
    #[arg(short = 'C', long, value_name = "DIR")]
    pub directory: Option<PathBuf>,

    /// Put everything below PATH in the archive
    #[arg(long, value_name = "PATH")]
    pub prefix: Option<String>,
}

/// How one starting point is named in the archive.
#[derive(Clone, Copy)]
enum Naming {
    /// By its last component: `a/b/c` becomes `c`.
    Last,
    /// As given: `a/b/c` stays `a/b/c`.
    Given,
    /// Not at all; only what is in it appears.
    Contents,
}

/// Build an entry name from a path: `/` separators, no root, no `.` or `..`.
fn name_of(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

struct Collector<'a> {
    exclude: Vec<Pattern>,
    exclude_literal: &'a [String],
    prefix: String,
    /// The archive being written, which must not end up inside itself.
    output: Option<PathBuf>,
    recurse: bool,
    names: HashSet<String>,
    /// Directories on the way down, against cycles made by mounts.
    entered: HashSet<PathBuf>,
    found: Vec<Found>,
}

impl Collector<'_> {
    fn is_excluded(&self, name: &str) -> bool {
        let last = name.rsplit('/').next().unwrap_or(name);
        self.exclude_literal
            .iter()
            .map(|p| p.trim_end_matches('/'))
            .any(|p| p == name || p == last)
            || self
                .exclude
                .iter()
                .any(|p| p.matches(name) || p.matches(last))
    }

    fn visit(&mut self, path: &Path, name: &str) -> CliResult<()> {
        if !name.is_empty() && self.is_excluded(name) {
            return Ok(());
        }
        let meta = fs::symlink_metadata(path).map_err(|e| CliError::file(path, &e))?;
        let file_type = meta.file_type();
        let kind = if file_type.is_symlink() {
            let target = fs::read_link(path).map_err(|e| CliError::file(path, &e))?;
            let target = target.to_string_lossy().into_owned();
            Kind::Symlink(if cfg!(windows) {
                target.replace('\\', "/")
            } else {
                target
            })
        } else if file_type.is_dir() {
            Kind::Directory
        } else if file_type.is_file() {
            if self.output.is_some() && fs::canonicalize(path).ok() == self.output {
                crate::output::note(format_args!(
                    "warning: {} is the archive itself; not added",
                    path.display()
                ));
                return Ok(());
            }
            Kind::File
        } else {
            crate::output::note(format_args!(
                "warning: {} is neither a file, a directory nor a link; not added",
                path.display()
            ));
            return Ok(());
        };
        let is_dir = kind == Kind::Directory;
        if !name.is_empty() {
            let name = format!("{}{name}", self.prefix);
            if self.names.insert(name.clone()) {
                self.found.push(Found {
                    entry: NewEntry {
                        name,
                        mode: unix_mode(&meta),
                        modified: meta.modified().unwrap_or(UNIX_EPOCH),
                        stored: false,
                        plain: false,
                        kind,
                    },
                    path: path.to_path_buf(),
                    size: if is_dir { 0 } else { meta.len() },
                });
            }
        }
        if is_dir && self.recurse {
            self.descend(path, name)?;
        }
        Ok(())
    }

    fn descend(&mut self, path: &Path, name: &str) -> CliResult<()> {
        let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if !self.entered.insert(real.clone()) {
            return Ok(());
        }
        let mut children = fs::read_dir(path)
            .and_then(|list| {
                list.map(|child| child.map(|c| c.file_name()))
                    .collect::<io::Result<Vec<_>>>()
            })
            .map_err(|e| CliError::file(path, &e))?;
        // The order of a directory is an accident of its file system.
        children.sort();
        for child in children {
            let text = child.to_string_lossy();
            let child_name = if name.is_empty() {
                text.into_owned()
            } else {
                format!("{name}/{text}")
            };
            self.visit(&path.join(&child), &child_name)?;
        }
        self.entered.remove(&real);
        Ok(())
    }
}

fn read_list(file: &str, null: bool) -> CliResult<Vec<PathBuf>> {
    let mut data = Vec::new();
    if file == "-" {
        io::stdin()
            .read_to_end(&mut data)
            .map_err(|e| CliError::io(format!("<stdin>: {e}")))?;
    } else {
        let path = Path::new(file);
        fs::File::open(path)
            .and_then(|f| BufReader::new(f).read_to_end(&mut data))
            .map_err(|e| CliError::file(path, &e))?;
    }
    let separator = if null { 0 } else { b'\n' };
    data.split(|&b| b == separator)
        .map(|name| {
            if null {
                name
            } else {
                name.strip_suffix(b"\r").unwrap_or(name)
            }
        })
        .filter(|name| !name.is_empty())
        .map(bytes_to_path)
        .collect()
}

#[cfg(unix)]
fn bytes_to_path(bytes: &[u8]) -> CliResult<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
}

#[cfg(not(unix))]
fn bytes_to_path(bytes: &[u8]) -> CliResult<PathBuf> {
    std::str::from_utf8(bytes)
        .map(PathBuf::from)
        .map_err(|e| CliError::failure(format!("--files-from: {e}")))
}

/// Collect everything named by `files` and `args`.
///
/// `contents_only` stores the contents of a directory given as the only
/// input instead of the directory. `output` is the archive to be written.
pub fn collect(
    files: &[PathBuf],
    args: &CollectArgs,
    contents_only: bool,
    output: Option<&Path>,
) -> CliResult<Vec<Found>> {
    let exclude = args
        .exclude
        .iter()
        // A name with a stray bracket is still a name.
        .filter_map(|p| Pattern::new(p.trim_end_matches('/')).ok())
        .collect();
    let prefix = args
        .prefix
        .as_deref()
        .map(|p| name_of(Path::new(p)))
        .filter(|p| !p.is_empty())
        .map(|p| format!("{p}/"))
        .unwrap_or_default();
    let mut collector = Collector {
        exclude,
        exclude_literal: &args.exclude,
        prefix,
        output: output.and_then(|path| fs::canonicalize(path).ok()),
        recurse: true,
        names: HashSet::new(),
        entered: HashSet::new(),
        found: Vec::new(),
    };
    let locate = |path: &Path| match &args.directory {
        Some(dir) => dir.join(path),
        None => path.to_path_buf(),
    };
    let listed = match &args.files_from {
        Some(file) => read_list(file, args.null)?,
        None => Vec::new(),
    };

    let mut starts: Vec<(PathBuf, String)> = Vec::new();
    for path in files {
        let location = locate(path);
        let naming = if contents_only
            && files.len() == 1
            && args.files_from.is_none()
            && location.is_dir()
        {
            Naming::Contents
        } else if args.directory.is_some() {
            Naming::Given
        } else {
            Naming::Last
        };
        let name = match naming {
            Naming::Contents => String::new(),
            Naming::Given => name_of(path),
            // `dir/.` and `..` have no last component; their contents do.
            Naming::Last => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        starts.push((location, name));
    }
    for (location, name) in starts {
        collector.visit(&location, &name)?;
    }
    collector.recurse = false;
    for path in listed {
        collector.visit(&locate(&path), &name_of(&path))?;
    }
    Ok(collector.found)
}

/// The modification time of a file, or now if there is none to be had.
pub fn time_of(path: &str) -> SystemTime {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .unwrap_or_else(|_| SystemTime::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(tag: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("oxiarc_collect_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("top/sub")).expect("mkdir");
        for name in [
            "top/b.txt",
            "top/a.txt",
            "top/sub/.DS_Store",
            "top/sub/c.log",
        ] {
            fs::write(root.join(name), name).expect("write");
        }
        root
    }

    fn names(files: &[PathBuf], args: &CollectArgs, contents: bool) -> Vec<String> {
        collect(files, args, contents, None)
            .expect("collect")
            .into_iter()
            .map(|f| f.entry.name)
            .collect()
    }

    #[test]
    fn naming_and_exclusion() {
        let root = tree("naming");
        let top = vec![root.join("top")];
        let args = CollectArgs::default();
        assert_eq!(
            names(&top, &args, false),
            [
                "top",
                "top/a.txt",
                "top/b.txt",
                "top/sub",
                "top/sub/.DS_Store",
                "top/sub/c.log"
            ]
        );
        assert_eq!(
            names(&top, &args, true)[..3],
            ["a.txt", "b.txt", "sub"].map(String::from)
        );
        let args = CollectArgs {
            exclude: vec![".DS_Store".into(), "*.log".into()],
            directory: Some(root.clone()),
            prefix: Some("/p/q/".into()),
            ..CollectArgs::default()
        };
        let given = vec![PathBuf::from("top/sub"), PathBuf::from("./top/a.txt")];
        assert_eq!(
            names(&given, &args, false),
            ["p/q/top/sub", "p/q/top/a.txt"]
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_list_keeps_paths_and_does_not_descend() {
        let root = tree("list");
        let list = root.join("list");
        fs::write(&list, "top\r\ntop/sub/c.log\n\ntop\n").expect("write");
        let args = CollectArgs {
            files_from: Some(list.to_string_lossy().into_owned()),
            directory: Some(root.clone()),
            ..CollectArgs::default()
        };
        assert_eq!(names(&[], &args, false), ["top", "top/sub/c.log"]);
        let _ = fs::remove_dir_all(&root);
    }
}
