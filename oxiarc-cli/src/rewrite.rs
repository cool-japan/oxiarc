//! Changing an existing archive: everything that does not change is copied
//! as it is stored, without recompressing it or losing its attributes.

use crate::archive_io::{Archive, Item, Reader, Source};
use crate::codec::Codec;
use crate::error::{CliError, CliResult};
use crate::pack::{Kind, NewEntry, PackOptions, Packer};
use crate::timeutil::{system_to_dos, unix_secs};
use oxiarc_archive::zip::ZipEntryOptions;
use oxiarc_archive::{LzhReader, TarReader, ZipReader};
use oxiarc_core::EntryType;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::time::SystemTime;

/// What to do with one existing entry.
pub enum Change {
    /// Leave it out.
    Remove,
    /// Give it new content and keep everything else, except the time when
    /// one is given.
    Content(Vec<u8>, Option<SystemTime>),
    /// Put another entry in its place.
    Entry(NewEntry, Vec<u8>),
}

/// The changes to make to an archive.
#[derive(Default)]
pub struct Plan {
    /// Changes by entry index; entries not mentioned are copied.
    pub changes: HashMap<usize, Change>,
    /// Entries to put in front.
    pub first: Vec<(NewEntry, Vec<u8>)>,
    /// Entries to add at the end.
    pub last: Vec<(NewEntry, Vec<u8>)>,
}

/// Fail unless `archive` is of a kind that can be rewritten.
pub fn check_rewritable(archive: &Archive, command: &str) -> CliResult<()> {
    match archive.reader {
        Reader::Zip(_) | Reader::Tar(_) | Reader::Lzh(_) => {}
        _ => {
            return Err(CliError::usage(format!(
                "`oxiarc {command}` does not support the {} format (only ZIP, TAR, compressed \
                 TAR and LZH can be changed)",
                archive.format
            )));
        }
    }
    match archive.items.iter().find(|item| item.encrypted) {
        Some(item) => Err(CliError::failure(format!(
            "cannot change the archive: entry '{}' is encrypted; raw-preserve requires an \
             unencrypted archive",
            item.name()
        ))),
        None => Ok(()),
    }
}

/// Write the changed archive to `writer`, a TAR within `outer`.
pub fn rewrite(
    archive: &mut Archive,
    mut plan: Plan,
    options: PackOptions,
    outer: Option<Codec>,
    writer: &mut dyn Write,
) -> CliResult<()> {
    match &mut archive.reader {
        Reader::Zip(zip) => rewrite_zip(zip, &archive.items, &mut plan, options, writer),
        Reader::Tar(tar) => match outer {
            None => rewrite_tar(tar, &archive.items, &mut plan, options, writer),
            Some(codec) => {
                let mut data = Vec::new();
                rewrite_tar(tar, &archive.items, &mut plan, options, &mut data)?;
                writer.write_all(&codec.encode(&data, options.level, None, 0)?)?;
                Ok(())
            }
        },
        Reader::Lzh(lzh) => rewrite_lzh(lzh, &archive.items, &mut plan, options, writer),
        _ => Err(CliError::usage(format!(
            "{} archives cannot be changed",
            archive.format
        ))),
    }
}

fn add_all(
    packer: &mut Packer<&mut dyn Write>,
    entries: &[(NewEntry, Vec<u8>)],
    options: PackOptions,
) -> CliResult<()> {
    for (entry, data) in entries {
        packer.add(entry, data, options)?;
    }
    Ok(())
}

fn rewrite_zip(
    zip: &mut ZipReader<Source>,
    items: &[Item],
    plan: &mut Plan,
    options: PackOptions,
    writer: &mut dyn Write,
) -> CliResult<()> {
    // What precedes the archive proper (the `#!` line of a .pyz, a
    // self-extractor) stays, and so does the convention its offsets follow.
    let prefix = zip.prefix_len();
    if prefix > 0 {
        let source = zip.get_mut();
        source.seek(SeekFrom::Start(0))?;
        let copied = std::io::copy(&mut source.take(prefix), writer)?;
        if copied != prefix {
            return Err(CliError::failure("the archive became shorter"));
        }
    }
    let mut packer = Packer::zip(writer, options);
    if let Packer::Zip(new) = &mut packer {
        new.set_start_offset(prefix.saturating_sub(zip.base_offset()))?;
        new.set_comment(zip.comment_bytes())?;
    }
    add_all(&mut packer, &plan.first, options)?;
    for index in 0..items.len() {
        match plan.changes.remove(&index) {
            Some(Change::Remove) => {}
            Some(Change::Entry(entry, data)) => packer.add(&entry, &data, options)?,
            Some(Change::Content(data, time)) => {
                if let Packer::Zip(new) = &mut packer {
                    let mut entry_options = ZipEntryOptions::new();
                    if let Some(time) = time {
                        entry_options = entry_options.dos_time(system_to_dos(time));
                        // Only where there was one: `mimetype` must stay
                        // free of extension fields.
                        if zip.record(index).is_some_and(|r| !r.extra.is_empty()) {
                            entry_options = entry_options.modified(time);
                        }
                    }
                    new.replace_entry(zip, index, &data, &entry_options)?;
                }
            }
            None => {
                if let Packer::Zip(new) = &mut packer {
                    new.copy_entry(zip, index)?;
                }
            }
        }
    }
    add_all(&mut packer, &plan.last, options)?;
    packer.finish()?.flush()?;
    Ok(())
}

fn rewrite_tar(
    tar: &mut TarReader<Source>,
    items: &[Item],
    plan: &mut Plan,
    options: PackOptions,
    writer: &mut dyn Write,
) -> CliResult<()> {
    let mut packer = Packer::tar(writer);
    let mut blocks = Vec::new();
    add_all(&mut packer, &plan.first, options)?;
    for index in 0..=items.len() {
        blocks.clear();
        tar.copy_raw_globals(index, &mut blocks)?;
        let change = plan.changes.remove(&index);
        if index < items.len() && change.is_none() {
            tar.copy_raw(index, &mut blocks)?;
        }
        if let Packer::Tar(new) = &mut packer {
            new.add_raw_blocks(&blocks)?;
        }
        match change {
            None | Some(Change::Remove) => {}
            Some(Change::Entry(entry, data)) => packer.add(&entry, &data, options)?,
            Some(Change::Content(data, time)) => {
                let Some(mut header) = tar.header(index).cloned() else {
                    return Err(CliError::failure(format!("no TAR entry #{index}")));
                };
                // Whatever it was stored as (sparse, for one), it is a plain
                // file now.
                header.typeflag = b'0';
                header.linkname.clear();
                header.size = data.len() as u64;
                if let Some(time) = time {
                    header.mtime = unix_secs(time);
                }
                if let Packer::Tar(new) = &mut packer {
                    new.add_entry_from_header(&header, &data)?;
                }
            }
        }
    }
    add_all(&mut packer, &plan.last, options)?;
    packer.finish()?.flush()?;
    Ok(())
}

fn rewrite_lzh(
    lzh: &mut LzhReader<Source>,
    items: &[Item],
    plan: &mut Plan,
    options: PackOptions,
    writer: &mut dyn Write,
) -> CliResult<()> {
    let mut packer = Packer::lzh(writer, options);
    add_all(&mut packer, &plan.first, options)?;
    for (index, item) in items.iter().enumerate() {
        let modified = item.entry.modified.unwrap_or(SystemTime::UNIX_EPOCH);
        let secs = u32::try_from(unix_secs(modified)).unwrap_or(u32::MAX);
        match plan.changes.remove(&index) {
            Some(Change::Remove) => {}
            Some(Change::Entry(entry, data)) => packer.add(&entry, &data, options)?,
            Some(Change::Content(data, time)) => {
                let entry = NewEntry {
                    name: item.name().to_string(),
                    kind: Kind::File,
                    mode: 0o644,
                    modified: time.unwrap_or(modified),
                    stored: false,
                    plain: false,
                };
                packer.add(&entry, &data, options)?;
            }
            None => {
                let Packer::Lzh(new) = &mut packer else {
                    continue;
                };
                if item.entry.entry_type == EntryType::Directory {
                    new.set_entry_time(Some(secs));
                    new.add_directory(item.name())?;
                } else {
                    let (method, data, crc16) = lzh.read_raw_method_data(&item.entry)?;
                    new.add_file_raw(
                        item.name(),
                        method,
                        crc16,
                        item.entry.size,
                        &data,
                        secs,
                        None,
                    )?;
                }
            }
        }
    }
    add_all(&mut packer, &plan.last, options)?;
    packer.finish()?.flush()?;
    Ok(())
}
