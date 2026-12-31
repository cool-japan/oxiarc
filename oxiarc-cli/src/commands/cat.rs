//! Cat command: the content of entries on standard output, nothing else.

use crate::archive_io::{Archive, Item, OpenOptions};
use crate::error::{CliError, CliResult};
use crate::output::Out;
use crate::select::Selection;
use oxiarc_core::EntryType;

pub fn cmd_cat(
    path: &str,
    entries: &[String],
    options: OpenOptions,
    out: &mut Out,
) -> CliResult<()> {
    let mut archive = Archive::open(path, options, out)?;
    let selection = Selection {
        names: entries,
        ..Selection::default()
    };
    let selected = selection.apply(archive.items.iter().map(Item::name))?;
    for name in &selected.unmatched {
        out.warn(format_args!(
            "{}: no entry matches '{name}'",
            archive.display
        ));
    }
    let mut found = false;
    for index in selected.indices {
        let source = match archive.items[index].entry.entry_type {
            EntryType::File => index,
            EntryType::Hardlink => match archive.link_source(index) {
                Some(source) => source,
                None => continue,
            },
            _ => continue,
        };
        found = true;
        archive.read_to(source, |chunk| out.bytes(chunk))?;
    }
    if !found {
        return Err(CliError::failure(format!(
            "{}: no file to show",
            archive.display
        )));
    }
    if !selected.unmatched.is_empty() {
        return Err(CliError::silent(1));
    }
    Ok(())
}
