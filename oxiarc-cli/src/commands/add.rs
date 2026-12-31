//! Add command: put files from disk into an existing archive.
//!
//! In ZIP and LZH, a file whose name is already there takes the place of the
//! old entry. TAR is by nature a log, in which the last entry of a name
//! counts, so there files are always appended.

use crate::archive_io::{Archive, OpenOptions};
use crate::atomic::Destination;
use crate::collect::{CollectArgs, Found, collect};
use crate::error::{CliError, CliResult};
use crate::output::{Out, outln};
use crate::pack::{CompressionLevel, Kind, PackOptions};
use crate::rewrite::{Change, Plan, check_rewritable, rewrite};
use oxiarc_archive::ArchiveFormat;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

pub struct AddArgs<'a> {
    pub archive: &'a str,
    pub files: &'a [PathBuf],
    pub level: CompressionLevel,
    pub verbose: bool,
    pub dry_run: bool,
}

pub fn cmd_add(args: &AddArgs<'_>, out: &mut Out) -> CliResult<()> {
    let path = Path::new(args.archive);
    if let Err(e) = std::fs::metadata(path) {
        return Err(if e.kind() == io::ErrorKind::NotFound {
            CliError::io(format!("archive not found: {}", path.display()))
        } else {
            CliError::file(path, &e)
        });
    }
    let mut archive = Archive::open(args.archive, OpenOptions::default(), out)?;
    check_rewritable(&archive, "add")?;
    let found = collect(args.files, &CollectArgs::default(), false, Some(path))?;

    // Where each name already is. Directories count as their name without
    // the final slash.
    let mut existing: HashMap<&str, Vec<usize>> = HashMap::new();
    if archive.format != ArchiveFormat::Tar {
        for (index, item) in archive.items.iter().enumerate() {
            let name = item.name().trim_end_matches('/');
            existing.entry(name).or_default().push(index);
        }
    }
    let replaces = |found: &Found| existing.get(found.entry.name.as_str());

    if args.dry_run {
        outln!(
            out,
            "[DRY RUN] Would update {} archive: {}",
            archive.format,
            path.display()
        );
        outln!(out, "[DRY RUN] Existing entries: {}", archive.items.len());
        for file in &found {
            let sign = if replaces(file).is_some() { '~' } else { '+' };
            if file.entry.kind == Kind::Directory {
                outln!(out, "[DRY RUN]   {sign} (dir) {}", file.entry.name);
            } else {
                outln!(
                    out,
                    "[DRY RUN]   {sign} {} ({} bytes)",
                    file.entry.name,
                    file.size
                );
            }
        }
        outln!(out, "[DRY RUN] No archive was modified.");
        return Ok(());
    }

    let mut plan = Plan::default();
    let mut report = Vec::new();
    for file in &found {
        let data = file.read()?;
        let mut verb = "Added";
        let old = replaces(file).map_or(&[][..], Vec::as_slice);
        match old.split_first() {
            Some((&first, others)) => {
                verb = "Replaced";
                let mut entry = file.entry.clone();
                if archive.format == ArchiveFormat::Zip && first == 0 && entry.is_mimetype() {
                    entry.make_mimetype();
                }
                report.push(describe(verb, file, data.len()));
                plan.changes.insert(first, Change::Entry(entry, data));
                for &other in others {
                    plan.changes.insert(other, Change::Remove);
                }
            }
            None => {
                report.push(describe(verb, file, data.len()));
                plan.last.push((file.entry.clone(), data));
            }
        }
    }
    let options = PackOptions {
        level: args.level,
        ..PackOptions::default()
    };
    let outer = archive.outer;
    Destination::File(path).write(out, |writer| {
        rewrite(&mut archive, plan, options, outer, writer)
    })?;
    if args.verbose {
        for line in report {
            out.info(line);
        }
        out.info(format_args!("Updated {}", path.display()));
    }
    Ok(())
}

fn describe(verb: &str, file: &Found, size: usize) -> String {
    let name = &file.entry.name;
    match &file.entry.kind {
        Kind::File => format!("  {verb}: {name} ({size} bytes)"),
        Kind::Directory => format!("  {verb}: {name}/"),
        Kind::Symlink(target) => format!("  {verb} (symlink): {name} -> {target}"),
    }
}
