//! Test command implementation.

use crate::archive_io::{Archive, Item, OpenOptions};
use crate::error::{CliError, CliResult, EXIT_CHECK_FAILED, EXIT_IO, EXIT_USAGE};
use crate::limits::Limits;
use crate::output::{Out, outln};
use crate::pack::OutputFormat;
use crate::style::Styler;
use crate::utils::input_display_name;
use serde::Serialize;

/// Everything `test` was asked to do.
pub struct TestArgs<'a> {
    pub archive: &'a str,
    pub verbose: bool,
    pub json: bool,
    pub format: Option<OutputFormat>,
    pub password: Option<String>,
    pub limits: Limits,
}

#[derive(Serialize)]
struct EntryResult {
    name: String,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct Report {
    archive: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compression: Option<String>,
    ok: bool,
    total: usize,
    passed: usize,
    failed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    entries: Vec<EntryResult>,
}

pub fn cmd_test(args: TestArgs<'_>, out: &mut Out, styler: &Styler) -> CliResult<()> {
    let options = OpenOptions {
        format: args.format,
        password: args.password.clone(),
        limits: args.limits,
        ..OpenOptions::default()
    };
    let mut archive = match Archive::open(args.archive, options, out) {
        Ok(archive) => archive,
        // Too damaged to open: that is a finding, not a failure to check.
        Err(e) => {
            let e = e.into_failed_check();
            if args.json && e.code() == EXIT_CHECK_FAILED {
                let report = Report {
                    archive: input_display_name(args.archive),
                    format: None,
                    compression: None,
                    ok: false,
                    total: 0,
                    passed: 0,
                    failed: 0,
                    error: Some(e.to_string()),
                    entries: Vec::new(),
                };
                out.line(serde_json::to_string_pretty(&report)?)?;
            }
            return Err(e);
        }
    };
    let format = archive.format_name();
    let text = !args.json;
    if text && !out.is_quiet() {
        outln!(out, "Testing {} ({format})", archive.display);
    }

    let mut entries = Vec::new();
    for index in 0..archive.items.len() {
        let item = &archive.items[index];
        // Links count as tested: reading the archive has verified all there
        // is to them.
        if item.is_dir() {
            continue;
        }
        let name = shown_name(&archive, item);
        let result = archive.read_to(index, |_| Ok(()));
        match &result {
            // A limit, a missing password or a failing disk says nothing
            // about the archive being intact.
            Err(e) if e.is_limit() || matches!(e.code(), EXIT_IO | EXIT_USAGE) => {
                return result.map(|_| ());
            }
            Ok(_) if text && args.verbose => outln!(out, "  OK: {name}"),
            Err(e) if text && args.verbose => outln!(out, "  FAILED: {name} - {e}"),
            _ => {}
        }
        entries.push(EntryResult {
            name,
            ok: result.is_ok(),
            size: result.as_ref().ok().copied(),
            error: result.err().map(|e| e.to_string()),
        });
    }

    let total = entries.len();
    let passed = entries.iter().filter(|e| e.ok).count();
    let failed = total - passed;
    if args.json {
        let report = Report {
            archive: archive.display.clone(),
            format: Some(archive.format.to_string()),
            compression: archive.outer.map(|c| c.archive_format().to_string()),
            ok: failed == 0,
            total,
            passed,
            failed,
            error: None,
            entries,
        };
        out.line(serde_json::to_string_pretty(&report)?)?;
    } else {
        if !out.is_quiet() {
            outln!(out);
            outln!(out, "Test results:");
            outln!(out, "  Total files: {total}");
            outln!(out, "  OK: {passed}");
            outln!(out, "  Failed: {failed}");
        }
        // Verbose mode has shown the failures where they happened.
        if failed > 0 && !args.verbose {
            outln!(out);
            outln!(out, "{}", styler.error("Errors:"));
            for entry in &entries {
                if let Some(error) = &entry.error {
                    outln!(
                        out,
                        "  {}: {}",
                        styler.path(&entry.name),
                        styler.error(error)
                    );
                }
            }
        }
    }
    if failed > 0 {
        return Err(CliError::silent(EXIT_CHECK_FAILED));
    }
    if text && !out.is_quiet() {
        outln!(out);
        outln!(out, "{}", styler.success("All files OK"));
    }
    Ok(())
}

fn shown_name(archive: &Archive, item: &Item) -> String {
    if archive.is_stream() && archive.display == "<stdin>" {
        archive.display.clone()
    } else {
        item.name().to_string()
    }
}
