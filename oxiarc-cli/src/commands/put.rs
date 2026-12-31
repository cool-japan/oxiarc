//! Put command: store one file or standard input under a given name.

use crate::archive_io::{Archive, OpenOptions};
use crate::atomic::Destination;
use crate::error::{CliError, CliResult};
use crate::output::Out;
use crate::pack::{
    CompressionLevel, Kind, NewEntry, OutputFormat, PackOptions, format_from_name,
    is_mimetype_container, write_archive,
};
use crate::rewrite::{Change, Plan, check_rewritable, rewrite};
use crate::utils::unix_mode;
use oxiarc_archive::ArchiveFormat;
use std::io::Read;
use std::path::Path;
use std::time::SystemTime;

/// Entry names that `extract` would have to change are refused here, where
/// the name can still be corrected.
fn check_name(name: &str) -> CliResult<()> {
    let acceptable = !name.is_empty()
        && !name.contains(['\0', '\\'])
        && name.split('/').all(|part| !matches!(part, "" | "." | ".."));
    if acceptable {
        Ok(())
    } else {
        Err(CliError::usage(format!(
            "'{name}' cannot be an entry name: use a relative path with '/' and without '..'"
        )))
    }
}

pub fn cmd_put(
    path: &str,
    name: &str,
    file: &str,
    level: CompressionLevel,
    out: &mut Out,
) -> CliResult<()> {
    check_name(name)?;
    if path == "-" {
        return Err(CliError::usage("the archive has to be a file"));
    }
    // Everything is read before the archive is looked at: the other end of
    // the pipe may well be reading from the same archive.
    let mut data = Vec::new();
    let (mode, modified) = if file == "-" {
        std::io::stdin()
            .read_to_end(&mut data)
            .map_err(|e| CliError::io(format!("<stdin>: {e}")))?;
        (None, SystemTime::now())
    } else {
        let source = Path::new(file);
        let error = |e: std::io::Error| CliError::file(source, &e);
        let mut opened = std::fs::File::open(source).map_err(error)?;
        let meta = opened.metadata().map_err(error)?;
        opened.read_to_end(&mut data).map_err(error)?;
        let time = meta.modified().unwrap_or_else(|_| SystemTime::now());
        (Some(unix_mode(&meta)), time)
    };
    let mut entry = NewEntry {
        name: name.to_string(),
        kind: Kind::File,
        mode: mode.unwrap_or(0o644),
        modified,
        stored: false,
        plain: false,
    };
    let options = PackOptions {
        level,
        ..PackOptions::default()
    };
    let size = data.len();
    let destination = Destination::new(path);

    if !Path::new(path).exists() {
        let format = format_from_name(path)?;
        if let OutputFormat::Stream(codec) = format {
            return Err(CliError::usage(format!(
                "a {} file has no entries; use 'oxiarc create'",
                codec.archive_format()
            )));
        }
        if format == OutputFormat::Zip && entry.is_mimetype() {
            entry.make_mimetype();
        }
        destination.write(out, |writer| {
            write_archive(writer, format, options, |packer| {
                packer.add(&entry, &data, options)
            })
        })?;
        out.info(format_args!("Created {path} with {name} ({size} bytes)"));
        return Ok(());
    }

    let mut archive = Archive::open(path, OpenOptions::default(), out)?;
    check_rewritable(&archive, "put")?;
    let mut plan = Plan::default();
    let mut replaced = false;
    for (index, item) in archive.items.iter().enumerate() {
        if item.name().trim_end_matches('/') != name {
            continue;
        }
        if item.is_dir() {
            return Err(CliError::failure(format!(
                "{path}: '{name}' is a directory in the archive"
            )));
        }
        let change = if replaced {
            // Of several entries with this name one is enough.
            Change::Remove
        } else if item.is_file() {
            Change::Content(std::mem::take(&mut data), Some(modified))
        } else {
            Change::Entry(entry.clone(), std::mem::take(&mut data))
        };
        replaced = true;
        plan.changes.insert(index, change);
    }
    if !replaced {
        let leads = archive.format == ArchiveFormat::Zip
            && entry.is_mimetype()
            && (archive.items.is_empty() || is_mimetype_container(path));
        if leads {
            entry.make_mimetype();
            plan.first.push((entry, data));
        } else {
            plan.last.push((entry, data));
        }
    }
    let outer = archive.outer;
    destination.write(out, |writer| {
        rewrite(&mut archive, plan, options, outer, writer)
    })?;
    let verb = if replaced { "Replaced" } else { "Added" };
    out.info(format_args!("{verb} {name} ({size} bytes) in {path}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check_name;

    #[test]
    fn only_clean_relative_names_are_accepted() {
        for good in ["a", "a/b.txt", "[Content_Types].xml", "日本語/名前", "..a"] {
            assert!(check_name(good).is_ok(), "{good}");
        }
        for bad in ["", "/a", "a/", "a//b", "../a", "a/../b", "./a", r"a\b"] {
            assert_eq!(check_name(bad).err().map(|e| e.code()), Some(2), "{bad}");
        }
    }
}
