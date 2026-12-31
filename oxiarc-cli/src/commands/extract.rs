//! Extract command implementation.

use crate::archive_io::{Archive, Item, OpenOptions};
use crate::error::{CliError, CliResult, EXIT_FAILURE};
use crate::limits::Limits;
use crate::output::{Out, note, outln};
use crate::pack::OutputFormat;
use crate::safe_write::{ExtractOptions, Extractor, Metadata, Outcome, OverwriteMode};
use crate::select::Selection;
use crate::style::Styler;
use crate::utils::create_progress_bar;
use indicatif::ProgressBar;
use oxiarc_core::EntryType;
use std::path::Path;

/// Everything `extract` was asked to do.
pub struct ExtractArgs<'a> {
    /// Archive file (`-` for stdin).
    pub archive: &'a str,
    /// Output directory, or `-` for stdout. `None` means the current
    /// directory, except for a single stream from stdin, which goes to stdout.
    pub output: Option<&'a str>,
    pub selection: Selection<'a>,
    pub verbose: bool,
    pub progress: bool,
    pub format: Option<OutputFormat>,
    pub overwrite: OverwriteMode,
    pub preserve_times: bool,
    pub preserve_modes: bool,
    pub dry_run: bool,
    pub password: Option<String>,
    pub strict_names: bool,
    pub allow_external_links: bool,
    /// Decompress a compressed TAR to the TAR instead of unpacking it.
    pub outer_only: bool,
    pub lenient: bool,
    pub limits: Limits,
}

pub fn cmd_extract(args: ExtractArgs<'_>, out: &mut Out, styler: &Styler) -> CliResult<()> {
    let to_stdout = args.output == Some("-");
    let options = OpenOptions {
        format: args.format,
        lenient: args.lenient,
        password: args.password.clone(),
        limits: args.limits,
        // Several files cannot share stdout, so there a compressed TAR can
        // only mean its TAR.
        outer_only: args.outer_only || to_stdout,
    };
    let mut archive = Archive::open(args.archive, options, out)?;

    if args.dry_run {
        return dry_run(&archive, &args, out);
    }
    let implied_stdout = args.output.is_none() && args.archive == "-" && archive.is_stream();
    if to_stdout || implied_stdout {
        if !archive.is_stream() {
            return Err(CliError::usage(format!(
                "a {} archive cannot be extracted to stdout as a whole; \
                 use 'oxiarc cat' for the content of its entries",
                archive.format
            )));
        }
        archive.read_to(0, |chunk| out.bytes(chunk))?;
        return Ok(());
    }

    let output = Path::new(args.output.unwrap_or("."));
    out.info(format_args!(
        "Extracting {} to {}",
        archive.display,
        output.display()
    ));
    let selected = args.selection.apply(archive.items.iter().map(Item::name))?;
    for name in &selected.unmatched {
        out.warn(format_args!("no entry matches '{name}'"));
    }

    let extractor = Extractor::new(
        output,
        ExtractOptions {
            overwrite: args.overwrite,
            strict_names: args.strict_names,
            allow_external_links: args.allow_external_links,
            preserve_times: args.preserve_times,
            preserve_modes: args.preserve_modes,
        },
    )?;
    let progress = args.progress && !out.is_quiet() && args.archive != "-";
    let bar = create_progress_bar(selected.indices.len() as u64, progress);
    bar.set_message("files");
    let mut run = Run {
        archive: &mut archive,
        extractor,
        verbose: args.verbose && !out.is_quiet(),
        progress: progress.then_some(&bar),
        refused: 0,
    };
    let mut result = Ok(());
    for &index in &selected.indices {
        result = run.entry(index);
        if result.is_err() {
            break;
        }
        bar.inc(1);
    }
    let refused = run.refused;
    let result = result.and(run.extractor.finish());
    bar.finish_with_message("Done");
    archive.print_warnings(styler);
    result?;
    if refused > 0 {
        return Err(CliError::failure(format!(
            "{refused} of {} entries not extracted",
            selected.indices.len()
        )));
    }
    Ok(())
}

/// State of one extraction.
struct Run<'a> {
    archive: &'a mut Archive,
    extractor: Extractor,
    verbose: bool,
    progress: Option<&'a ProgressBar>,
    /// Entries that were reported and left out.
    refused: usize,
}

impl Run<'_> {
    fn say(&self, text: String) {
        match self.progress {
            Some(bar) => bar.println(text),
            None => note(text),
        }
    }

    /// Extract one entry. Entries that must not or cannot be created are
    /// reported and counted; only trouble with the disk or with the
    /// archive's data ends the extraction.
    fn entry(&mut self, index: usize) -> CliResult<()> {
        let Some(item) = self.archive.items.get(index).cloned() else {
            return Ok(());
        };
        let meta = Metadata {
            mode: item.mode,
            modified: item.entry.modified,
        };
        let name = item.name().to_string();
        let created = match item.entry.entry_type {
            EntryType::File => return self.file(index, &name, meta),
            EntryType::Directory => self
                .extractor
                .directory(&name, meta)
                .map(|()| Some(format!("  Created: {name}"))),
            EntryType::Symlink => {
                let target = item.link_target().unwrap_or_default();
                self.symlink(&name, &target, meta)
            }
            EntryType::Hardlink => {
                let target = item.link_target().unwrap_or_default();
                if self.extractor.has_file(&target) {
                    self.extractor
                        .hard_link(&name, &target, meta)
                        .map(|outcome| described(outcome, format!("  Link: {name} = {target}")))
                } else {
                    return self.missing_link_target(index, &name, &target, meta);
                }
            }
            _ => Err(CliError::failure(
                "neither a file, a directory nor a link (a device or named pipe?)",
            )),
        };
        self.report(&name, created)
    }

    fn symlink(&mut self, name: &str, target: &str, meta: Metadata) -> CliResult<Option<String>> {
        self.extractor
            .symlink(name, target, meta)
            .map(|outcome| described(outcome, format!("  Symlink: {name} -> {target}")))
    }

    fn report(&mut self, name: &str, created: CliResult<Option<String>>) -> CliResult<()> {
        match created {
            Ok(Some(text)) => {
                if self.verbose {
                    self.say(text);
                }
            }
            Ok(None) => {
                if self.verbose {
                    self.say(format!("  Skipped: {name} (already exists)"));
                }
            }
            Err(e) if e.code() == EXIT_FAILURE => {
                self.say(format!("warning: {name}: {e}"));
                self.refused += 1;
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }

    /// Write the content of entry `index` as the file `name`.
    fn file(&mut self, index: usize, name: &str, meta: Metadata) -> CliResult<()> {
        match self.extractor.wants(name) {
            Ok(true) => {}
            Ok(false) => return self.report(name, Ok(None)),
            Err(e) => return self.report(name, Err(e)),
        }
        // Unpack completely before touching the disk: an entry that turns
        // out to be damaged or too large must not leave a partial file.
        let data = self.archive.read(index).map_err(|e| {
            if e.message().is_some_and(|m| m.contains(name)) {
                e
            } else {
                e.context(name)
            }
        })?;
        let created = self
            .extractor
            .file(name, &data, meta)
            .map(|()| Some(format!("  Extracted: {name} ({} bytes)", data.len())));
        self.report(name, created)
    }

    /// A hard link to an entry that was not extracted, because it was
    /// filtered out or already existed: use that entry's content.
    fn missing_link_target(
        &mut self,
        index: usize,
        name: &str,
        target: &str,
        meta: Metadata,
    ) -> CliResult<()> {
        if let Some(found) = self.archive.link_source(index) {
            let item = &self.archive.items[found];
            if item.is_file() {
                return self.file(found, name, meta);
            }
            if item.entry.entry_type == EntryType::Symlink {
                let next = item.link_target().unwrap_or_default();
                let created = self.symlink(name, &next, meta);
                return self.report(name, created);
            }
        }
        let error = CliError::failure(format!(
            "the file it links to, '{target}', is not in the archive before it"
        ));
        self.report(name, Err(error))
    }
}

fn described(outcome: Outcome, text: String) -> Option<String> {
    (outcome == Outcome::Written).then_some(text)
}

/// Show what would be extracted without writing anything.
fn dry_run(archive: &Archive, args: &ExtractArgs<'_>, out: &mut Out) -> CliResult<()> {
    outln!(
        out,
        "[DRY RUN] Would extract {} to {}",
        archive.display,
        args.output.unwrap_or(".")
    );
    if archive.is_stream() {
        for item in &archive.items {
            outln!(out, "[DRY RUN] Would decompress to: {}", item.name());
        }
    } else {
        let selected = args.selection.apply(archive.items.iter().map(Item::name))?;
        outln!(
            out,
            "[DRY RUN] {} entries would be extracted:",
            selected.indices.len()
        );
        let mut total = 0u64;
        for item in selected.indices.iter().map(|&i| &archive.items[i]) {
            let kind = match item.entry.entry_type {
                EntryType::Directory => "dir ",
                EntryType::Symlink | EntryType::Hardlink => "link",
                _ => "file",
            };
            let size = item.entry.size;
            outln!(out, "[DRY RUN]   {kind} {} ({size} bytes)", item.name());
            total = total.saturating_add(size);
        }
        outln!(out, "[DRY RUN] Total uncompressed size: {total} bytes");
    }
    outln!(out, "[DRY RUN] No files were extracted.");
    Ok(())
}
