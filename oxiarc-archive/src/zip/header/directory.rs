//! Locating the central directory.
//!
//! The end-of-central-directory (EOCD) record sits at the *end* of a ZIP
//! file and its offsets are relative to wherever the archive proper begins.
//! When something is prepended (a self-extractor stub, or another archive:
//! `cat a.zip b.zip`), every stored offset is short by the length of the
//! prefix. The true start is recovered from the record's own position.

use super::types::{
    CENTRAL_DIR_HEADER_SIG, END_OF_CENTRAL_DIR_SIG, ZIP64_END_OF_CENTRAL_DIR_LOCATOR_SIG,
    ZIP64_END_OF_CENTRAL_DIR_SIG,
};
use oxiarc_core::error::{OxiArcError, Result};
use std::io::{Read, Seek, SeekFrom};

/// Fixed part of the EOCD record.
const EOCD_LEN: usize = 22;
/// The Zip64 EOCD locator.
const LOCATOR_LEN: u64 = 20;
/// Fixed part of the Zip64 EOCD record.
const ZIP64_EOCD_LEN: usize = 56;
/// Longest possible EOCD record including its comment.
const EOCD_SEARCH: u64 = 65_535 + EOCD_LEN as u64;

/// Where the central directory is and what the EOCD record says about it.
#[derive(Debug)]
pub(crate) struct Location {
    /// Absolute position of the first central-directory record.
    pub(crate) directory_start: u64,
    /// Declared number of entries.
    pub(crate) total_entries: u64,
    /// Amount to add to every stored offset.
    pub(crate) base: u64,
    /// Archive comment, as stored.
    pub(crate) comment: Vec<u8>,
    /// Whether the file ends exactly where the archive does.
    pub(crate) ends_file: bool,
}

fn u16_at(buf: &[u8], at: usize) -> u16 {
    match buf.get(at..at + 2) {
        Some(b) => u16::from_le_bytes([b[0], b[1]]),
        None => 0,
    }
}

fn u32_at(buf: &[u8], at: usize) -> u32 {
    match buf.get(at..at + 4) {
        Some(b) => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        None => 0,
    }
}

fn u64_at(buf: &[u8], at: usize) -> u64 {
    u64::from(u32_at(buf, at)) | (u64::from(u32_at(buf, at + 4)) << 32)
}

/// Find the EOCD record in the last bytes of a file.
///
/// A record whose comment ends exactly at the end of the file is preferred,
/// so a signature that merely occurs inside an archive comment is not
/// mistaken for the record. Failing that, the last signature with a complete
/// record is used, which tolerates bytes appended after the archive.
fn find_eocd(tail: &[u8]) -> Option<usize> {
    let sig = END_OF_CENTRAL_DIR_SIG.to_le_bytes();
    let mut fallback = None;
    let last = tail.len().checked_sub(EOCD_LEN)?;
    for pos in (0..=last).rev() {
        if tail[pos..pos + 4] != sig {
            continue;
        }
        let end = pos + EOCD_LEN + usize::from(u16_at(tail, pos + 20));
        if end == tail.len() {
            return Some(pos);
        }
        if fallback.is_none() {
            fallback = Some(pos);
        }
    }
    fallback
}

fn read_tail<R: Read + Seek>(reader: &mut R) -> Result<(u64, Vec<u8>)> {
    let file_size = reader.seek(SeekFrom::End(0))?;
    let start = file_size.saturating_sub(EOCD_SEARCH);
    reader.seek(SeekFrom::Start(start))?;
    let mut tail = Vec::new();
    reader.take(EOCD_SEARCH).read_to_end(&mut tail)?;
    Ok((start, tail))
}

/// Whether the file ends in a ZIP end-of-central-directory record that leads
/// to a central directory. Trailing bytes are not tolerated here, unlike in
/// [`locate`]: a compressed stream that happens to embed a stored ZIP must
/// not be mistaken for one.
pub(crate) fn has_trailing_directory<R: Read + Seek>(reader: &mut R) -> bool {
    match locate(reader) {
        Ok(Some(found)) => {
            found.ends_file
                && found.total_entries > 0
                && signature_at(reader, found.directory_start, CENTRAL_DIR_HEADER_SIG)
        }
        _ => false,
    }
}

fn signature_at<R: Read + Seek>(reader: &mut R, pos: u64, signature: u32) -> bool {
    let mut buf = [0u8; 4];
    reader.seek(SeekFrom::Start(pos)).is_ok()
        && reader.read_exact(&mut buf).is_ok()
        && buf == signature.to_le_bytes()
}

fn spanned() -> OxiArcError {
    OxiArcError::unsupported_method("multi-volume/spanned ZIP archives")
}

/// Locate the central directory. `Ok(None)` means the file has no EOCD
/// record at all; an EOCD record that contradicts the file is an error.
pub(crate) fn locate<R: Read + Seek>(reader: &mut R) -> Result<Option<Location>> {
    let (tail_start, tail) = read_tail(reader)?;
    let Some(at) = find_eocd(&tail) else {
        return Ok(None);
    };
    let eocd = &tail[at..];
    let eocd_pos = tail_start + at as u64;

    let zip64 = read_zip64(reader, eocd_pos)?;
    let (directory_end, cd_size, cd_offset, total_entries) = match zip64 {
        Some(found) => found,
        None => {
            // Both disk numbers are zero in a single-file archive.
            if u16_at(eocd, 4) != 0 || u16_at(eocd, 6) != 0 {
                return Err(spanned());
            }
            (
                eocd_pos,
                u64::from(u32_at(eocd, 12)),
                u64::from(u32_at(eocd, 16)),
                u64::from(u16_at(eocd, 10)),
            )
        }
    };

    let mut base = directory_end
        .checked_sub(cd_size)
        .and_then(|start| start.checked_sub(cd_offset))
        .ok_or_else(|| {
            OxiArcError::corrupted(
                eocd_pos,
                format!(
                    "the central directory ({cd_size} bytes at offset {cd_offset}) does not fit \
                     in front of the end-of-central-directory record"
                ),
            )
        })?;
    // Some writers leave a gap (a digital signature, padding) between the
    // directory and the EOCD record. Then the stored offset is right as is.
    if base != 0
        && total_entries > 0
        && !signature_at(reader, base + cd_offset, CENTRAL_DIR_HEADER_SIG)
        && signature_at(reader, cd_offset, CENTRAL_DIR_HEADER_SIG)
    {
        base = 0;
    }

    let comment_len = usize::from(u16_at(eocd, 20));
    let comment = eocd
        .get(EOCD_LEN..EOCD_LEN + comment_len)
        .unwrap_or_default()
        .to_vec();
    Ok(Some(Location {
        directory_start: base + cd_offset,
        total_entries,
        base,
        ends_file: eocd.len() == EOCD_LEN + comment_len,
        comment,
    }))
}

/// Read the Zip64 EOCD record in front of `eocd_pos`, if there is one.
/// Returns `(record position, directory size, directory offset, entries)`.
#[allow(clippy::type_complexity)]
fn read_zip64<R: Read + Seek>(
    reader: &mut R,
    eocd_pos: u64,
) -> Result<Option<(u64, u64, u64, u64)>> {
    let Some(locator_pos) = eocd_pos.checked_sub(LOCATOR_LEN) else {
        return Ok(None);
    };
    if !signature_at(reader, locator_pos, ZIP64_END_OF_CENTRAL_DIR_LOCATOR_SIG) {
        return Ok(None);
    }
    let mut locator = [0u8; LOCATOR_LEN as usize - 4];
    reader.read_exact(&mut locator)?;
    let stated = u64_at(&locator, 4);
    if u32_at(&locator, 12) > 1 {
        return Err(spanned());
    }

    // The record normally ends right at the locator. If it carries an
    // extensible data sector it starts earlier, where the locator says
    // (unless a prefix shifted everything, in which case scan back).
    let sig = ZIP64_END_OF_CENTRAL_DIR_SIG;
    let adjacent = locator_pos.checked_sub(ZIP64_EOCD_LEN as u64);
    let pos = match adjacent {
        Some(pos) if signature_at(reader, pos, sig) => pos,
        _ if stated < locator_pos && signature_at(reader, stated, sig) => stated,
        _ => scan_back_for_zip64(reader, locator_pos)?.ok_or_else(|| {
            OxiArcError::corrupted(
                locator_pos,
                "the Zip64 end-of-central-directory record is missing",
            )
        })?,
    };
    reader.seek(SeekFrom::Start(pos))?;
    let mut record = [0u8; ZIP64_EOCD_LEN];
    reader.read_exact(&mut record)?;
    if u32_at(&record, 16) != 0 || u32_at(&record, 20) != 0 {
        return Err(spanned());
    }
    Ok(Some((
        pos,
        u64_at(&record, 40),
        u64_at(&record, 48),
        u64_at(&record, 32),
    )))
}

fn scan_back_for_zip64<R: Read + Seek>(reader: &mut R, locator_pos: u64) -> Result<Option<u64>> {
    let start = locator_pos.saturating_sub(EOCD_SEARCH);
    reader.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    reader.take(locator_pos - start).read_to_end(&mut buf)?;
    let sig = ZIP64_END_OF_CENTRAL_DIR_SIG.to_le_bytes();
    let len = buf.len() as u64;
    Ok((0..buf.len().saturating_sub(ZIP64_EOCD_LEN - 1))
        .rev()
        .find(|&at| {
            buf[at..at + 4] == sig
                // The size field excludes itself and the signature.
                && u64_at(&buf, at + 4).checked_add(12 + at as u64) == Some(len)
        })
        .map(|at| start + at as u64))
}
