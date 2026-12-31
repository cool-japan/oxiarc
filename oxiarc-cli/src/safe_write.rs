//! Writing extracted entries to disk without ever leaving the output
//! directory.
//!
//! Everything `extract` creates goes through [`Extractor`]. The rules:
//!
//! * Names are cleaned of `..`, roots and drive letters first, and a path is
//!   only ever extended by a plain name.
//! * Below the output directory, no symbolic link is ever followed: an entry
//!   whose path leads through one is refused. (The output directory itself
//!   may be a link; the user named it.)
//! * Something in the way of a file is removed, and the file is then created
//!   anew. It is never opened and truncated, which would write through a
//!   link, or into another file sharing the inode.
//! * Links whose target may lie outside the output directory are not created
//!   unless asked for.

use crate::error::{CliError, CliResult};
#[cfg(not(unix))]
use crate::output::note;
use crate::windows::{long_path_prefix, sanitize_relative_path};
use dialoguer::Confirm;
use filetime::FileTime;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// What to do when an extracted file already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverwriteMode {
    Always,
    Never,
    Prompt,
}

#[derive(Debug, Clone, Copy)]
pub struct ExtractOptions {
    pub overwrite: OverwriteMode,
    /// Refuse names Windows reserves instead of changing them.
    pub strict_names: bool,
    pub allow_external_links: bool,
    pub preserve_times: bool,
    pub preserve_modes: bool,
}

/// Permissions and time of an entry.
#[derive(Debug, Clone, Copy, Default)]
pub struct Metadata {
    pub mode: Option<u32>,
    pub modified: Option<SystemTime>,
}

/// What became of an entry.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Written,
    /// Left alone because it exists already.
    Skipped,
}

/// Creates entries below one output directory.
pub struct Extractor {
    root: PathBuf,
    options: ExtractOptions,
    /// Regular files created so far, by cleaned entry name: the only things
    /// a hard link may refer to.
    written: HashMap<String, PathBuf>,
    /// Applied last, since filling a directory changes its time and may
    /// need permissions that its entry takes away.
    directories: Vec<(PathBuf, Metadata)>,
}

/// Whether pushing `part` to a path goes one step down from there and nowhere
/// else. Cleaned names have no other parts; this does not rely on it, because
/// on Windows, pushing something like `C:x` replaces the whole path.
fn is_plain_name(part: &str) -> bool {
    let mut components = Path::new(part).components();
    let first = components.next();
    components.next().is_none() && matches!(first, Some(Component::Normal(name)) if name == part)
}

fn check_plain_name(part: &str) -> CliResult<()> {
    if is_plain_name(part) {
        return Ok(());
    }
    Err(CliError::failure(format!(
        "'{part}' cannot be used as a file name on this system"
    )))
}

fn metadata_of(path: &Path) -> CliResult<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(CliError::file(path, &e)),
    }
}

/// Whether `target`, as written in a link lying `depth` directories below
/// the output directory, stays inside for certain.
///
/// `..` is accepted at the start only: after a name it could undo a step
/// through another link rather than the step it seems to undo.
fn is_internal_target(target: &str, depth: usize) -> bool {
    let is_separator = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    if target.is_empty()
        || target.starts_with(is_separator)
        || (cfg!(windows) && target.contains(':'))
    {
        return false;
    }
    let mut climbed = 0;
    let mut descended = false;
    for part in target.split(is_separator) {
        match part {
            "" | "." => {}
            ".." if descended => return false,
            ".." => climbed += 1,
            _ => descended = true,
        }
    }
    climbed <= depth
}

impl Extractor {
    /// Prepare to extract into `root`, creating it if necessary.
    pub fn new(root: &Path, options: ExtractOptions) -> CliResult<Self> {
        fs::create_dir_all(root).map_err(|e| CliError::file(root, &e))?;
        let root = fs::canonicalize(root).map_err(|e| CliError::file(root, &e))?;
        Ok(Self {
            root,
            options,
            written: HashMap::new(),
            directories: Vec::new(),
        })
    }

    /// Clean an entry name, without a trailing `/`.
    fn clean(&self, name: &str) -> CliResult<String> {
        let name = name.replace('\0', "_");
        let clean = sanitize_relative_path(&name, self.options.strict_names)?;
        Ok(clean.trim_end_matches('/').to_string())
    }

    /// Make sure that every directory in `parts` exists below the root and
    /// is a real one.
    fn enter<'a>(&self, parts: impl Iterator<Item = &'a str>) -> CliResult<PathBuf> {
        let mut path = self.root.clone();
        for part in parts {
            check_plain_name(part)?;
            path.push(part);
            let real = long_path_prefix(&path);
            match metadata_of(&real)? {
                Some(meta) if meta.file_type().is_symlink() => {
                    return Err(CliError::failure(format!(
                        "refusing to write through the symbolic link {}",
                        path.display()
                    )));
                }
                Some(meta) if meta.is_dir() => {}
                Some(_) => {
                    return Err(CliError::failure(format!(
                        "{} is in the way: not a directory",
                        path.display()
                    )));
                }
                None => fs::create_dir(&real).map_err(|e| CliError::file(&path, &e))?,
            }
        }
        Ok(path)
    }

    /// The path for a cleaned name, with its parents made sure of.
    fn place(&self, clean: &str) -> CliResult<PathBuf> {
        let mut parts: Vec<&str> = clean.split('/').collect();
        let last = parts.pop().unwrap_or_default();
        if last.is_empty() {
            return Err(CliError::failure("the entry has no usable name"));
        }
        check_plain_name(last)?;
        let parent = self.enter(parts.into_iter())?;
        Ok(long_path_prefix(&parent.join(last)))
    }

    /// Clear the way for something new at `path`. `false` means that what is
    /// there shall stay.
    fn clear(&mut self, clean: &str, path: &Path) -> CliResult<bool> {
        let Some(meta) = metadata_of(path)? else {
            return Ok(true);
        };
        if meta.is_dir() {
            return Err(CliError::failure(format!(
                "Target path exists and is a directory: {}",
                path.display()
            )));
        }
        let replace = match self.options.overwrite {
            OverwriteMode::Always => true,
            OverwriteMode::Never => false,
            OverwriteMode::Prompt => Confirm::new()
                .with_prompt(format!("Overwrite {}?", path.display()))
                .default(false)
                .interact()?,
        };
        if replace {
            remove(path)?;
            self.written.remove(clean);
        }
        Ok(replace)
    }

    /// Whether a file of this name would be written, so that unpacking it
    /// can be avoided. Asks the user if that is the mode.
    pub fn wants(&mut self, name: &str) -> CliResult<bool> {
        let clean = self.clean(name)?;
        let path = self.place(&clean)?;
        match metadata_of(&path)? {
            None => Ok(true),
            Some(meta) if meta.is_dir() => Err(CliError::failure(format!(
                "Target path exists and is a directory: {}",
                path.display()
            ))),
            Some(_) => match self.options.overwrite {
                OverwriteMode::Always => Ok(true),
                OverwriteMode::Never => Ok(false),
                OverwriteMode::Prompt => Ok(Confirm::new()
                    .with_prompt(format!("Overwrite {}?", path.display()))
                    .default(false)
                    .interact()?),
            },
        }
    }

    /// Create a regular file, replacing what is there. Ask [`Self::wants`]
    /// first.
    pub fn file(&mut self, name: &str, data: &[u8], meta: Metadata) -> CliResult<()> {
        let clean = self.clean(name)?;
        let path = self.place(&clean)?;
        if metadata_of(&path)?.is_some() {
            remove(&path)?;
        }
        create_new(&path)?
            .write_all(data)
            .map_err(|e| CliError::file(&path, &e))?;
        self.apply(&path, meta)?;
        self.written.insert(clean, path);
        Ok(())
    }

    /// Create a directory, or adopt an existing one.
    pub fn directory(&mut self, name: &str, meta: Metadata) -> CliResult<()> {
        let clean = self.clean(name)?;
        if clean.is_empty() {
            // `./`: the output directory itself, which is the user's.
            return Ok(());
        }
        let path = self.enter(clean.split('/'))?;
        self.directories.push((long_path_prefix(&path), meta));
        Ok(())
    }

    /// Create a symbolic link.
    pub fn symlink(&mut self, name: &str, target: &str, meta: Metadata) -> CliResult<Outcome> {
        let clean = self.clean(name)?;
        let depth = clean.matches('/').count();
        if !self.options.allow_external_links && !is_internal_target(target, depth) {
            return Err(CliError::failure(format!(
                "not creating the symbolic link to '{target}': it may lead outside the output \
                 directory (use --allow-external-links to create it)"
            )));
        }
        let path = self.place(&clean)?;
        if !self.clear(&clean, &path)? {
            return Ok(Outcome::Skipped);
        }
        make_symlink(target, &path)?;
        if self.options.preserve_times {
            if let Some(time) = meta.modified {
                let time = FileTime::from_system_time(time);
                // Not every system can set this on a link.
                let _ = filetime::set_symlink_file_times(&path, time, time);
            }
        }
        Ok(Outcome::Written)
    }

    /// Whether a file of this entry name was created by this run and is
    /// still there, so that a hard link can refer to it.
    pub fn has_file(&self, name: &str) -> bool {
        self.clean(name)
            .ok()
            .and_then(|clean| self.written.get(&clean))
            .is_some_and(|path| {
                fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
            })
    }

    /// Create a hard link to the entry `target`, for which
    /// [`Self::has_file`] holds, or a copy where links are not possible.
    pub fn hard_link(&mut self, name: &str, target: &str, meta: Metadata) -> CliResult<Outcome> {
        let target = self.clean(target)?;
        let clean = self.clean(name)?;
        if clean == target {
            return Ok(Outcome::Written);
        }
        let Some(existing) = self.written.get(&target).cloned() else {
            return Err(CliError::failure(format!(
                "the file it links to, '{target}', was not extracted"
            )));
        };
        let path = self.place(&clean)?;
        if !self.clear(&clean, &path)? {
            return Ok(Outcome::Skipped);
        }
        if fs::hard_link(&existing, &path).is_err() {
            let mut data = Vec::new();
            File::open(&existing)
                .and_then(|mut file| file.read_to_end(&mut data))
                .map_err(|e| CliError::file(&existing, &e))?;
            create_new(&path)?
                .write_all(&data)
                .map_err(|e| CliError::file(&path, &e))?;
            self.apply(&path, meta)?;
        }
        self.written.insert(clean, path);
        Ok(Outcome::Written)
    }

    fn apply(&self, path: &Path, meta: Metadata) -> CliResult<()> {
        if self.options.preserve_times {
            if let Some(time) = meta.modified {
                filetime::set_file_mtime(path, FileTime::from_system_time(time))
                    .map_err(|e| CliError::file(path, &e))?;
            }
        }
        if self.options.preserve_modes {
            if let Some(mode) = meta.mode {
                set_mode(path, mode).map_err(|e| CliError::file(path, &e))?;
            }
        }
        Ok(())
    }

    /// Give directories their recorded permissions and times. Also to be
    /// called when extraction ends early.
    pub fn finish(&mut self) -> CliResult<()> {
        // Children before parents: a parent may become inaccessible.
        let mut directories = std::mem::take(&mut self.directories);
        directories.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));
        for (path, meta) in directories {
            self.apply(&path, meta)?;
        }
        Ok(())
    }
}

fn create_new(path: &Path) -> CliResult<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| CliError::file(path, &e))
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o7777))
}

/// There is nothing like Unix permissions to set.
#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> io::Result<()> {
    Ok(())
}

fn remove(path: &Path) -> CliResult<()> {
    let removed = fs::remove_file(path);
    // Windows removes links to directories by another call.
    #[cfg(windows)]
    let removed = removed.or_else(|e| {
        if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
            fs::remove_dir(path)
        } else {
            Err(e)
        }
    });
    removed.map_err(|e| CliError::file(path, &e))
}

#[cfg(unix)]
fn make_symlink(target: &str, path: &Path) -> CliResult<()> {
    std::os::unix::fs::symlink(target, path).map_err(|e| CliError::file(path, &e))
}

#[cfg(windows)]
fn make_symlink(target: &str, path: &Path) -> CliResult<()> {
    /// ERROR_PRIVILEGE_NOT_HELD: links need Developer Mode or a privilege.
    const PRIVILEGE_NOT_HELD: i32 = 1314;
    let target = target.replace('/', "\\");
    let is_dir = path
        .parent()
        .is_some_and(|parent| parent.join(&target).is_dir());
    let result = if is_dir {
        std::os::windows::fs::symlink_dir(&target, path)
    } else {
        std::os::windows::fs::symlink_file(&target, path)
    };
    match result {
        Err(e) if e.raw_os_error() == Some(PRIVILEGE_NOT_HELD) => {
            note(format_args!(
                "warning: skipped symlink {} (insufficient privilege; enable Developer Mode)",
                path.display()
            ));
            Ok(())
        }
        other => other.map_err(|e| CliError::file(path, &e)),
    }
}

#[cfg(not(any(unix, windows)))]
fn make_symlink(_target: &str, path: &Path) -> CliResult<()> {
    note(format_args!(
        "warning: skipped symlink {} (symlinks unsupported on this platform)",
        path.display()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTIONS: ExtractOptions = ExtractOptions {
        overwrite: OverwriteMode::Always,
        strict_names: false,
        allow_external_links: false,
        preserve_times: false,
        preserve_modes: false,
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("oxiarc_safe_{tag}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("out")).expect("create scratch");
            Self(path)
        }

        fn out(&self) -> PathBuf {
            self.0.join("out")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn targets_are_judged_without_trusting_other_links() {
        for (target, depth, internal) in [
            ("a", 0, true),
            ("a/b", 0, true),
            ("./a", 0, true),
            (".", 0, true),
            ("..", 0, false),
            ("..", 1, true),
            ("../x", 1, true),
            ("../../x", 1, false),
            ("../../x", 2, true),
            ("a/../b", 0, false),
            ("a/..", 5, false),
            ("/etc/passwd", 3, false),
            ("", 0, false),
        ] {
            assert_eq!(is_internal_target(target, depth), internal, "{target:?}");
        }
    }

    #[test]
    fn traversal_names_stay_inside() {
        let scratch = Scratch::new("names");
        let mut extractor = Extractor::new(&scratch.out(), OPTIONS).expect("new");
        for name in [
            "../../../evil1",
            r"..\..\evil2",
            "/evil3",
            r"C:\evil4",
            "a/../../b/evil5",
            "C:C:evil6",
            "/C:/evil7",
            "a/C:evil8",
        ] {
            extractor
                .file(name, b"x", Metadata::default())
                .expect("written inside");
        }
        let outside: Vec<_> = fs::read_dir(&scratch.0)
            .expect("list")
            .filter_map(Result::ok)
            .map(|e| e.file_name())
            .collect();
        assert_eq!(outside, ["out"]);
        for name in ["a/b/evil5", "evil6", "evil7"] {
            assert!(scratch.out().join(name).is_file(), "{name}");
        }
        let eighth = if cfg!(windows) { "C_evil8" } else { "C:evil8" };
        assert!(scratch.out().join("a").join(eighth).is_file());
    }

    #[test]
    fn paths_are_extended_by_plain_names_only() {
        for part in ["a", "a b", "...", "ü", "-"] {
            assert!(is_plain_name(part), "{part:?}");
        }
        for part in ["", ".", "..", "/", "/a", "a/", "a/b", "a/.", "../a"] {
            assert!(!is_plain_name(part), "{part:?}");
        }
        for part in ["C:", "C:a", r"C:\a", r"a\b", r"\a"] {
            assert_eq!(is_plain_name(part), !cfg!(windows), "{part:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn nothing_is_written_through_links() {
        let scratch = Scratch::new("links");
        let outside = scratch.0.join("outside");
        fs::create_dir(&outside).expect("mkdir");
        fs::write(outside.join("victim"), "original").expect("write");
        let out = scratch.out();
        std::os::unix::fs::symlink(&outside, out.join("dir")).expect("link");
        std::os::unix::fs::symlink(outside.join("victim"), out.join("file")).expect("link");

        let mut extractor = Extractor::new(&out, OPTIONS).expect("new");
        let error = extractor
            .file("dir/victim", b"changed", Metadata::default())
            .expect_err("refused");
        assert!(error.to_string().contains("symbolic link"), "{error}");
        assert!(extractor.directory("dir", Metadata::default()).is_err());
        assert!(extractor.directory("dir/sub", Metadata::default()).is_err());

        extractor
            .file("file", b"new", Metadata::default())
            .expect("the link is replaced");
        assert!(fs::symlink_metadata(out.join("file")).is_ok_and(|m| m.is_file()));
        let victim = fs::read_to_string(outside.join("victim")).expect("read");
        assert_eq!(victim, "original");
    }

    #[cfg(unix)]
    #[test]
    fn hard_links_share_the_file_and_replacing_one_spares_the_other() {
        use std::os::unix::fs::MetadataExt;
        let scratch = Scratch::new("hard");
        let mut extractor = Extractor::new(&scratch.out(), OPTIONS).expect("new");
        let meta = Metadata::default();
        extractor.file("a", b"content", meta).expect("file");
        assert!(extractor.has_file("a") && !extractor.has_file("b"));
        extractor.hard_link("d/b", "a", meta).expect("link");
        let inode = |name: &str| fs::metadata(scratch.out().join(name)).map(|m| m.ino()).ok();
        assert_eq!(inode("a"), inode("d/b"));
        extractor.file("a", b"changed", meta).expect("file again");
        let other = fs::read(scratch.out().join("d/b")).expect("read");
        assert_eq!(other, b"content");
        assert!(extractor.hard_link("c", "missing", meta).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn directory_permissions_come_last() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("modes");
        let options = ExtractOptions {
            preserve_modes: true,
            ..OPTIONS
        };
        let mut extractor = Extractor::new(&scratch.out(), options).expect("new");
        let meta = |mode| Metadata {
            mode: Some(mode),
            modified: None,
        };
        extractor.directory("ro", meta(0o555)).expect("dir");
        extractor.file("ro/f", b"x", meta(0o400)).expect("file");
        extractor.finish().expect("finish");
        let mode = |name: &str| {
            fs::metadata(scratch.out().join(name)).map(|m| m.permissions().mode() & 0o777)
        };
        assert_eq!(mode("ro").ok(), Some(0o555));
        assert_eq!(mode("ro/f").ok(), Some(0o400));
        fs::set_permissions(scratch.out().join("ro"), fs::Permissions::from_mode(0o755))
            .expect("restore for cleanup");
    }
}
