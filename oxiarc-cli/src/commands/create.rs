//! Create command implementation.

use crate::atomic::Destination;
use crate::codec::{Codec, TAR_BLOCK, is_tar_block, read_up_to};
use crate::collect::{CollectArgs, Found, collect, time_of};
use crate::error::{CliError, CliResult};
use crate::output::{Out, outln};
use crate::pack::{
    CompressionLevel, Kind, OutputFormat, PackOptions, format_from_name, is_mimetype_container,
    make_reproducible, write_archive,
};
use crate::style::Styler;
use crate::timeutil::{reproducible_time, unix_secs};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub struct CreateArgs<'a> {
    pub archive: &'a str,
    pub files: &'a [PathBuf],
    pub collect: &'a CollectArgs,
    pub format: Option<OutputFormat>,
    pub level: CompressionLevel,
    pub store_below: u64,
    pub reproducible: bool,
    pub verbose: bool,
    pub dry_run: bool,
}

pub fn cmd_create(args: &CreateArgs<'_>, out: &mut Out, styler: &Styler) -> CliResult<()> {
    let to_stdout = args.archive == "-";
    // Settled first, so that an impossible target fails before any input is
    // read.
    let format = match args.format {
        Some(format) => format,
        None if to_stdout => {
            return Err(CliError::usage(
                "--format is required when writing to stdout",
            ));
        }
        None => format_from_name(args.archive)?,
    };
    let from_stdin = args.collect.files_from.is_none()
        && (args.files.is_empty() || (args.files.len() == 1 && args.files[0] == Path::new("-")));

    match format {
        OutputFormat::Stream(codec) => compress_one(args, codec, from_stdin, out)?,
        // A TAR that exists already, from a pipe or as the only file, is
        // compressed as it is rather than packed into another TAR.
        OutputFormat::TarIn(codec) if from_stdin || is_single_tar(args) => {
            compress_one(args, codec, from_stdin, out)?;
        }
        _ if from_stdin => {
            return Err(CliError::usage(
                "no files to add; 'oxiarc put' stores standard input under a name",
            ));
        }
        _ => create_archive(args, format, out)?,
    }
    if args.verbose && !to_stdout && !args.dry_run {
        out.info(styler.success("Archive created successfully"));
    }
    Ok(())
}

fn is_single_tar(args: &CreateArgs<'_>) -> bool {
    let [file] = args.files else {
        return false;
    };
    if args.collect.files_from.is_some() || args.collect.prefix.is_some() {
        return false;
    }
    let path = locate(args.collect, file);
    let is_named_tar = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("tar"));
    if !is_named_tar || !path.is_file() {
        return false;
    }
    let mut block = [0u8; TAR_BLOCK];
    std::fs::File::open(&path)
        .and_then(|mut file| read_up_to(&mut file, &mut block))
        .is_ok_and(|got| is_tar_block(&block[..got]))
}

fn locate(args: &CollectArgs, file: &Path) -> PathBuf {
    match &args.directory {
        Some(dir) => dir.join(file),
        None => file.to_path_buf(),
    }
}

/// Compress a single file or standard input.
fn compress_one(
    args: &CreateArgs<'_>,
    codec: Codec,
    from_stdin: bool,
    out: &mut Out,
) -> CliResult<()> {
    let label = codec.archive_format();
    let source = if from_stdin {
        None
    } else {
        let found = collect(
            args.files,
            args.collect,
            false,
            Some(Path::new(args.archive)),
        )?;
        match &found[..] {
            [single] if single.entry.kind == Kind::File => Some(single.clone()),
            // A link given by name stands for the file it leads to.
            [single] if matches!(single.entry.kind, Kind::Symlink(_)) && single.path.is_file() => {
                let mut single = single.clone();
                single.entry.kind = Kind::File;
                Some(single)
            }
            [] => return Err(CliError::usage("no file to compress")),
            _ => {
                return Err(CliError::usage(format!(
                    "{label} compresses a single file, not directories or several files; \
                     create a compressed TAR (.tar.{}) instead",
                    label.extension()
                )));
            }
        }
    };
    if args.dry_run {
        header_lines(args, OutputFormat::Stream(codec), out)?;
        if let Some(found) = &source {
            outln!(
                out,
                "[DRY RUN]   {} ({} bytes)",
                found.path.display(),
                found.size
            );
        }
        outln!(out, "[DRY RUN] No archive was created.");
        return Ok(());
    }

    let (data, name, modified) = match &source {
        Some(found) => {
            let name = found
                .path
                .file_name()
                .map_or("data".into(), |n| n.to_string_lossy().into_owned());
            let modified = time_of(&found.path.to_string_lossy());
            (found.read()?, Some(name), modified)
        }
        None => {
            let mut data = Vec::new();
            std::io::stdin()
                .read_to_end(&mut data)
                .map_err(|e| CliError::io(format!("<stdin>: {e}")))?;
            (data, None, SystemTime::now())
        }
    };
    let modified = if args.reproducible {
        reproducible_time()?
    } else {
        modified
    };
    let mtime = u32::try_from(unix_secs(modified)).unwrap_or(0);
    let packed = codec.encode(&data, args.level, name.as_deref(), mtime)?;
    Destination::new(args.archive).write(out, |writer| Ok(writer.write_all(&packed)?))?;
    if args.verbose {
        let name = name.unwrap_or_else(|| "stdin".to_string());
        out.info(format_args!("  Added: {name} ({} bytes)", data.len()));
    }
    Ok(())
}

fn header_lines(args: &CreateArgs<'_>, format: OutputFormat, out: &mut Out) -> CliResult<()> {
    outln!(
        out,
        "[DRY RUN] Would create {format} archive: {}",
        args.archive
    );
    outln!(out, "[DRY RUN] Compression level: {:?}", args.level);
    Ok(())
}

fn create_archive(args: &CreateArgs<'_>, format: OutputFormat, out: &mut Out) -> CliResult<()> {
    let document = format == OutputFormat::Zip && is_mimetype_container(args.archive);
    let output = Path::new(args.archive);
    let mut found = collect(args.files, args.collect, document, Some(output))?;
    if args.reproducible {
        found.sort_by(|a, b| a.entry.name.cmp(&b.entry.name));
        for file in &mut found {
            make_reproducible(std::slice::from_mut(&mut file.entry))?;
        }
    }
    if format == OutputFormat::Zip && (document || args.reproducible) {
        if let Some(at) = found.iter().position(|f| f.entry.is_mimetype()) {
            found[..=at].rotate_right(1);
            found[0].entry.make_mimetype();
        }
    }
    if args.dry_run {
        header_lines(args, format, out)?;
        return dry_run(&found, out);
    }
    if args.verbose {
        out.info(format_args!("Creating {format} archive: {}", args.archive));
    }

    let options = PackOptions {
        level: args.level,
        reproducible: args.reproducible,
        store_below: args.store_below,
    };
    let verbose = args.verbose && !out.is_quiet();
    Destination::new(args.archive).write(out, |writer| {
        write_archive(writer, format, options, |packer| {
            for file in &found {
                let data = file.read()?;
                packer.add(&file.entry, &data, options)?;
                if verbose {
                    crate::output::note(describe(file, data.len(), options, format));
                }
            }
            Ok(())
        })
    })
}

fn describe(file: &Found, size: usize, options: PackOptions, format: OutputFormat) -> String {
    let name = &file.entry.name;
    match &file.entry.kind {
        Kind::Directory => format!("  Added: {name}/"),
        Kind::Symlink(target) => format!("  Added (symlink): {name} -> {target}"),
        Kind::File => {
            let stored = format == OutputFormat::Zip
                && (file.entry.stored || (size as u64) < options.store_below);
            let note = if stored { ", stored" } else { "" };
            format!("  Added: {name} ({size} bytes{note})")
        }
    }
}

fn dry_run(found: &[Found], out: &mut Out) -> CliResult<()> {
    let mut directories = 0;
    let mut total = 0u64;
    for file in found {
        let name = &file.entry.name;
        match &file.entry.kind {
            Kind::Directory => {
                directories += 1;
                outln!(out, "[DRY RUN]   {name}/");
            }
            Kind::Symlink(_) => outln!(out, "[DRY RUN]   {name} (symlink)"),
            Kind::File => {
                total = total.saturating_add(file.size);
                outln!(out, "[DRY RUN]   {name} ({} bytes)", file.size);
            }
        }
    }
    let files = found.len() - directories;
    outln!(
        out,
        "[DRY RUN] {files} file(s), {directories} directory(ies)"
    );
    outln!(out, "[DRY RUN] Total uncompressed size: {total} bytes");
    outln!(out, "[DRY RUN] No archive was created.");
    Ok(())
}
