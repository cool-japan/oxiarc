//! Convert command implementation.

use crate::archive_io::{Archive, OpenOptions};
use crate::atomic::Destination;
use crate::collect::time_of;
use crate::error::{CliError, CliResult};
use crate::limits::Limits;
use crate::output::{Out, note};
use crate::pack::{
    CompressionLevel, Kind, NewEntry, OutputFormat, PackOptions, format_from_name,
    is_mimetype_container, make_reproducible, write_archive,
};
use crate::rewrite::{Plan, rewrite};
use crate::style::Styler;
use crate::timeutil::{reproducible_time, unix_secs};
use oxiarc_archive::ArchiveFormat;
use oxiarc_core::EntryType;
use std::collections::HashSet;
use std::path::Path;

pub struct ConvertArgs<'a> {
    pub input: &'a str,
    pub output: &'a str,
    pub format: Option<OutputFormat>,
    pub level: CompressionLevel,
    pub reproducible: bool,
    pub password: Option<String>,
    pub limits: Limits,
    pub verbose: bool,
}

pub fn cmd_convert(args: ConvertArgs<'_>, out: &mut Out, styler: &Styler) -> CliResult<()> {
    let to_stdout = args.output == "-";
    // An existing output may be an unrelated file whose name was mistyped.
    if !to_stdout && Path::new(args.output).symlink_metadata().is_ok() {
        return Err(CliError::failure(format!(
            "output already exists: {} (remove it first to convert)",
            args.output
        )));
    }
    let format = match args.format {
        Some(format) => format,
        None if to_stdout => {
            return Err(CliError::usage(
                "--format is required when writing to stdout",
            ));
        }
        None => format_from_name(args.output)?,
    };
    let options = OpenOptions {
        password: args.password.clone(),
        limits: args.limits,
        // From one single-stream format to another, a compressed TAR is
        // just data.
        outer_only: matches!(format, OutputFormat::Stream(_)),
        ..OpenOptions::default()
    };
    let mut archive = Archive::open(args.input, options, out)?;
    out.info(format_args!(
        "Converting {} ({}) to {} ({format})",
        archive.display,
        archive.format_name(),
        args.output
    ));

    let pack = PackOptions {
        level: args.level,
        reproducible: args.reproducible,
        store_below: 0,
    };
    let verbose = args.verbose && !out.is_quiet();
    if verbose {
        note(format_args!("  Found {} entries", archive.items.len()));
    }
    let outer = match format {
        OutputFormat::TarIn(codec) => Some(codec),
        _ => None,
    };
    let is_tar = matches!(format, OutputFormat::Tar | OutputFormat::TarIn(_));
    let destination = Destination::new(args.output);

    if let OutputFormat::Stream(codec) = format {
        convert_to_stream(&args, &mut archive, codec, destination, out)?;
    } else if is_tar && archive.format == ArchiveFormat::Tar && !args.reproducible {
        // From TAR to TAR nothing needs to be interpreted, so nothing can
        // get lost.
        destination.write(out, |writer| {
            rewrite(&mut archive, Plan::default(), pack, outer, writer)
        })?;
    } else {
        let mut entries = plan_entries(&archive, args.input, out);
        if args.reproducible {
            entries.sort_by(|a, b| a.0.name.cmp(&b.0.name));
            for (entry, _) in &mut entries {
                make_reproducible(std::slice::from_mut(entry))?;
            }
        }
        if format == OutputFormat::Zip {
            let at = entries.iter().position(|(entry, _)| entry.is_mimetype());
            let wanted = args.reproducible || is_mimetype_container(args.output);
            if let Some(at) = at.filter(|&at| at == 0 || wanted) {
                entries[..=at].rotate_right(1);
                entries[0].0.make_mimetype();
            }
        }
        destination.write(out, |writer| {
            write_archive(writer, format, pack, |packer| {
                for (entry, source) in &entries {
                    let data = match entry.kind {
                        Kind::File => archive.read(*source)?,
                        _ => Vec::new(),
                    };
                    packer.add(entry, &data, pack)?;
                    if verbose {
                        let name = &entry.name;
                        note(match &entry.kind {
                            Kind::File => format!("  Added: {name} ({} bytes)", data.len()),
                            Kind::Directory => format!("  Added: {name}/"),
                            Kind::Symlink(to) => format!("  Added (symlink): {name} -> {to}"),
                        });
                    }
                }
                Ok(())
            })
        })?;
    }
    out.info(styler.success("Conversion complete"));
    Ok(())
}

/// The entries of `archive` in neutral form, each with the index of the
/// entry that has its content.
fn plan_entries(archive: &Archive, input: &str, out: &Out) -> Vec<(NewEntry, usize)> {
    let fallback_time = time_of(input);
    let mut entries = Vec::with_capacity(archive.items.len());
    for (index, item) in archive.items.iter().enumerate() {
        let mut source = index;
        let mut item = item;
        // Hard links exist in TAR only; elsewhere they become copies.
        if item.entry.entry_type == EntryType::Hardlink {
            if let Some(found) = archive.link_source(index) {
                source = found;
                item = &archive.items[found];
            }
        }
        let name = archive.items[index]
            .name()
            .trim_end_matches('/')
            .to_string();
        if name.is_empty() || name == "." {
            continue;
        }
        let kind = match item.entry.entry_type {
            EntryType::File => Kind::File,
            EntryType::Directory => Kind::Directory,
            EntryType::Symlink => Kind::Symlink(item.link_target().unwrap_or_default()),
            _ => {
                out.warn(format_args!(
                    "{name}: a {} cannot be converted; left out",
                    if item.entry.entry_type == EntryType::Hardlink {
                        "hard link without its file"
                    } else {
                        "device or named pipe"
                    }
                ));
                continue;
            }
        };
        let default_mode = match kind {
            Kind::File => 0o644,
            Kind::Directory => 0o755,
            Kind::Symlink(_) => 0o777,
        };
        let entry = NewEntry {
            name,
            kind,
            mode: item.mode.unwrap_or(default_mode),
            modified: item.entry.modified.unwrap_or(fallback_time),
            stored: false,
            plain: false,
        };
        entries.push((entry, source));
    }
    // Of several entries with one name (`add` to a TAR makes them) the last
    // counts, and other formats have no use for the rest.
    let mut names = HashSet::new();
    let mut kept: Vec<_> = entries
        .into_iter()
        .rev()
        .filter(|(entry, _)| names.insert(entry.name.clone()))
        .collect();
    kept.reverse();
    kept
}

fn convert_to_stream(
    args: &ConvertArgs<'_>,
    archive: &mut Archive,
    codec: crate::codec::Codec,
    destination: Destination<'_>,
    out: &mut Out,
) -> CliResult<()> {
    let files: Vec<usize> = archive
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| !item.is_dir())
        .map(|(index, _)| index)
        .collect();
    let &[index] = &files[..] else {
        return Err(CliError::failure(format!(
            "{} can only compress a single file, but archive contains {} files",
            codec.archive_format(),
            files.len()
        )));
    };
    let item = &archive.items[index];
    let name = item
        .name()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string();
    let modified = if args.reproducible {
        reproducible_time()?
    } else {
        item.entry.modified.unwrap_or_else(|| time_of(args.input))
    };
    let mtime = u32::try_from(unix_secs(modified)).unwrap_or(0);
    let data = archive.read(index)?;
    let packed = codec.encode(&data, args.level, Some(&name), mtime)?;
    destination.write(out, |writer| Ok(writer.write_all(&packed)?))?;
    if args.verbose {
        out.info(format_args!("  Added: {name} ({} bytes)", data.len()));
    }
    Ok(())
}
