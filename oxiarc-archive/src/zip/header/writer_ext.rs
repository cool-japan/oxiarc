//! [`ZipWriter`] methods that carry an entry's full metadata: timestamps
//! with a known time zone, Unix modes and links, verbatim copies from
//! another archive, and archives that start after a prefix.

use super::super::encryption::WINZIP_AES_EXTRA_ID;
use super::metadata::{
    DosDateTime, EXTENDED_TIMESTAMP_ID, NTFS_EXTRA_ID, S_IFDIR, S_IFLNK, S_IFREG, ZipEntryRecord,
    extended_timestamp, filter_extra, strip_zip64,
};
use super::reader::ZipReader;
use super::types::{
    CentralDirEntry, DATA_DESCRIPTOR_SIG, FLAG_DATA_DESCRIPTOR, FLAG_EFS, LOCAL_FILE_HEADER_SIG,
    ZIP64_EXTRA_FIELD_ID, ZIP64_MARKER_32, ZipCompressionLevel,
};
use super::writer::ZipWriter;
use oxiarc_core::Crc32;
use oxiarc_core::error::{OxiArcError, Result};
use oxiarc_deflate::deflate;
use std::io::{Read, Seek, SeekFrom, Write};
use std::time::{SystemTime, UNIX_EPOCH};

/// Version made by: Unix, specification 3.0.
const MADE_BY_UNIX: u16 = 0x031E;

/// Metadata for an entry written by the `*_with` methods of [`ZipWriter`].
///
/// Everything is optional. Without a time the current one is recorded (in
/// UTC); without a mode, `0o644` for files and `0o755` for directories.
///
/// ```
/// use oxiarc_archive::zip::{DosDateTime, ZipEntryOptions, ZipReader, ZipWriter};
/// use std::io::Cursor;
/// use std::time::{Duration, UNIX_EPOCH};
///
/// let when = UNIX_EPOCH + Duration::from_secs(1_700_000_001);
/// let options = ZipEntryOptions::new()
///     .unix_mode(0o755)
///     .modified(when)
///     .dos_time(DosDateTime::from_unix_secs_utc(1_700_000_001));
/// let mut w = ZipWriter::new(Vec::new());
/// w.add_file_with("bin/tool", b"#!/bin/sh\n", &options)?;
/// w.add_symlink_with("tool", "bin/tool", &options)?;
///
/// let r = ZipReader::new(Cursor::new(w.into_inner()?))?;
/// assert_eq!(r.record(0).and_then(|e| e.utc_modified()), Some(when));
/// assert_eq!(r.record(0).and_then(|e| e.unix_mode()), Some(0o100755));
/// assert_eq!(r.entries()[1].link_target.as_deref(), Some("bin/tool".as_ref()));
/// # Ok::<(), oxiarc_core::error::OxiArcError>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct ZipEntryOptions {
    compression: Option<ZipCompressionLevel>,
    dos_time: Option<DosDateTime>,
    modified: Option<SystemTime>,
    unix_mode: Option<u32>,
}

impl ZipEntryOptions {
    /// Options with nothing set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Compression level; the writer's own level when not set.
    #[must_use]
    pub fn compression(mut self, level: ZipCompressionLevel) -> Self {
        self.compression = Some(level);
        self
    }

    /// The DOS time for the headers. By convention this is local time.
    #[must_use]
    pub fn dos_time(mut self, time: DosDateTime) -> Self {
        self.dos_time = Some(time);
        self
    }

    /// Also record the modification instant unambiguously, as an extended
    /// timestamp (`0x5455`). Instants the field cannot hold are left out.
    #[must_use]
    pub fn modified(mut self, time: SystemTime) -> Self {
        self.modified = Some(time);
        self
    }

    /// Unix permission bits. File-type bits are ignored; they follow from
    /// the kind of entry.
    #[must_use]
    pub fn unix_mode(mut self, mode: u32) -> Self {
        self.unix_mode = Some(mode);
        self
    }

    fn timestamp_extra(&self) -> Option<[u8; 9]> {
        let time = self.modified?;
        let secs = match time.duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_secs()).ok()?,
            Err(before) => {
                let before = before.duration();
                let whole = i64::try_from(before.as_secs()).ok()?;
                -whole - i64::from(before.subsec_nanos() > 0)
            }
        };
        extended_timestamp(secs)
    }
}

/// One entry about to be written, in on-disk terms.
struct Parts {
    name: Vec<u8>,
    version_made_by: u16,
    version_needed: u16,
    flags: u16,
    method: u16,
    dos_time: DosDateTime,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    internal_attributes: u16,
    external_attributes: u32,
    local_extra: Vec<u8>,
    central_extra: Vec<u8>,
    comment: Vec<u8>,
}

fn field_len(what: &str, len: usize) -> Result<u16> {
    u16::try_from(len).map_err(|_| {
        OxiArcError::invalid_header(format!("ZIP {what} of {len} bytes exceeds 65535 bytes"))
    })
}

fn name_flags(name: &str) -> u16 {
    if name.is_ascii() { 0 } else { FLAG_EFS }
}

/// Compress `data`, keeping it stored when that is not smaller.
fn pack(data: &[u8], level: ZipCompressionLevel) -> Result<(u16, Option<Vec<u8>>)> {
    let level = match level {
        ZipCompressionLevel::Store => return Ok((0, None)),
        ZipCompressionLevel::Fast => 1,
        ZipCompressionLevel::Normal => 6,
        ZipCompressionLevel::Best => 9,
    };
    let packed = deflate(data, level)?;
    Ok(if packed.len() < data.len() {
        (8, Some(packed))
    } else {
        (0, None)
    })
}

impl<W: Write> ZipWriter<W> {
    /// Set the archive comment, as raw bytes.
    ///
    /// # Errors
    ///
    /// [`OxiArcError::InvalidHeader`] when it is longer than 65535 bytes.
    pub fn set_comment(&mut self, comment: impl Into<Vec<u8>>) -> Result<()> {
        let comment = comment.into();
        field_len("archive comment", comment.len())?;
        self.comment = comment;
        Ok(())
    }

    /// State that the underlying writer already holds `offset` bytes the
    /// stored offsets shall count, as in a self-extractor whose offsets are
    /// relative to the start of the whole file.
    ///
    /// # Errors
    ///
    /// [`OxiArcError::InvalidHeader`] once an entry has been written.
    pub fn set_start_offset(&mut self, offset: u64) -> Result<()> {
        if !self.entries.is_empty() {
            return Err(OxiArcError::invalid_header(
                "the start offset must be set before the first entry",
            ));
        }
        self.offset = offset;
        Ok(())
    }

    /// Add a regular file with explicit metadata.
    pub fn add_file_with(
        &mut self,
        name: &str,
        data: &[u8],
        options: &ZipEntryOptions,
    ) -> Result<()> {
        let mode = S_IFREG | (options.unix_mode.unwrap_or(0o644) & 0o7777);
        self.add_new(name, data, mode, options)
    }

    /// Add a directory with explicit metadata. A trailing `/` is added to
    /// the name when missing.
    pub fn add_directory_with(&mut self, name: &str, options: &ZipEntryOptions) -> Result<()> {
        let mode = S_IFDIR | (options.unix_mode.unwrap_or(0o755) & 0o7777);
        let options = options.clone().compression(ZipCompressionLevel::Store);
        if name.ends_with('/') {
            self.add_new(name, &[], mode, &options)
        } else {
            self.add_new(&format!("{name}/"), &[], mode, &options)
        }
    }

    /// Add a symbolic link, the way Info-ZIP stores one: a stored entry of
    /// link type whose content is the target.
    pub fn add_symlink_with(
        &mut self,
        name: &str,
        target: &str,
        options: &ZipEntryOptions,
    ) -> Result<()> {
        let mode = S_IFLNK | (options.unix_mode.unwrap_or(0o777) & 0o7777);
        let options = options.clone().compression(ZipCompressionLevel::Store);
        self.add_new(name, target.as_bytes(), mode, &options)
    }

    fn add_new(
        &mut self,
        name: &str,
        data: &[u8],
        mode: u32,
        options: &ZipEntryOptions,
    ) -> Result<()> {
        let (method, packed) = pack(data, options.compression.unwrap_or(self.compression))?;
        let extra = options
            .timestamp_extra()
            .map(|e| e.to_vec())
            .unwrap_or_default();
        let is_directory = mode & super::metadata::S_IFMT == S_IFDIR;
        // The low byte is for readers that only know DOS attributes.
        let dos_attributes = if is_directory { 0x10 } else { 0 };
        let parts = Parts {
            name: name.as_bytes().to_vec(),
            version_made_by: MADE_BY_UNIX,
            version_needed: if method == 8 || is_directory { 20 } else { 10 },
            flags: name_flags(name),
            method,
            dos_time: self.effective_dos_time(options),
            crc32: Crc32::compute(data),
            compressed_size: packed.as_ref().map_or(data.len(), Vec::len) as u64,
            uncompressed_size: data.len() as u64,
            internal_attributes: 0,
            external_attributes: (mode << 16) | dos_attributes,
            local_extra: extra.clone(),
            central_extra: extra,
            comment: Vec::new(),
        };
        self.write_parts(parts, &mut packed.as_deref().unwrap_or(data))
    }

    fn effective_dos_time(&self, options: &ZipEntryOptions) -> DosDateTime {
        options.dos_time.unwrap_or_else(|| {
            let (time, date) = Self::current_dos_time();
            DosDateTime { date, time }
        })
    }

    /// Copy the entry at `index` of another archive without recompressing
    /// it, keeping its raw name, host system, attributes, timestamps, extra
    /// fields and comment. Encrypted entries stay encrypted.
    ///
    /// ```
    /// use oxiarc_archive::zip::{ZipReader, ZipWriter};
    /// use std::io::Cursor;
    ///
    /// let mut w = ZipWriter::new(Vec::new());
    /// w.add_file("a.txt", b"hello")?;
    /// let mut source = ZipReader::new(Cursor::new(w.into_inner()?))?;
    ///
    /// let mut copy = ZipWriter::new(Vec::new());
    /// copy.copy_entry(&mut source, 0)?;
    /// let copy = ZipReader::new(Cursor::new(copy.into_inner()?))?;
    /// assert_eq!(copy.record(0), source.record(0));
    /// # Ok::<(), oxiarc_core::error::OxiArcError>(())
    /// ```
    pub fn copy_entry<R: Read + Seek>(
        &mut self,
        source: &mut ZipReader<R>,
        index: usize,
    ) -> Result<()> {
        let (record, data_offset) = Self::source_record(source, index)?;
        let local_extra = strip_zip64(&source.local_extra(index)?);
        // The sizes are known here, so the trailing data descriptor is not
        // needed. An encrypted entry keeps it: with the flag set, the
        // password check byte is derived from the time instead of the CRC.
        let flags = if record.is_encrypted() {
            record.flags
        } else {
            record.flags & !FLAG_DATA_DESCRIPTOR
        };
        let compressed_size = record.compressed_size;
        let parts = Parts {
            version_made_by: record.version_made_by,
            version_needed: record.version_needed,
            flags,
            method: record.method,
            dos_time: record.dos_time,
            crc32: record.crc32,
            compressed_size,
            uncompressed_size: record.uncompressed_size,
            internal_attributes: record.internal_attributes,
            external_attributes: record.external_attributes,
            local_extra,
            central_extra: strip_zip64(&record.extra),
            comment: record.comment,
            name: record.name,
        };
        let reader = source.get_mut();
        reader.seek(SeekFrom::Start(data_offset))?;
        self.write_parts(parts, reader)
    }

    /// Write `data` as the new content of the entry at `index` of another
    /// archive, keeping that entry's identity: raw name, host system,
    /// attributes, comment, unrelated extra fields, and whether it is stored
    /// or compressed.
    ///
    /// The timestamps are kept too, unless `options` sets
    /// [`dos_time`](ZipEntryOptions::dos_time) or
    /// [`modified`](ZipEntryOptions::modified), in which case the old ones
    /// are all dropped. The mode in `options` is ignored.
    ///
    /// # Errors
    ///
    /// [`OxiArcError::UnsupportedMethod`] when the entry is encrypted: its
    /// replacement would silently not be.
    pub fn replace_entry<R: Read + Seek>(
        &mut self,
        source: &mut ZipReader<R>,
        index: usize,
        data: &[u8],
        options: &ZipEntryOptions,
    ) -> Result<()> {
        let (record, _) = Self::source_record(source, index)?;
        if source.needs_password(index) {
            return Err(OxiArcError::unsupported_method(
                "replacing the content of an encrypted entry",
            ));
        }
        let retime = options.dos_time.is_some() || options.modified.is_some();
        let stale = |id: u16| {
            id == ZIP64_EXTRA_FIELD_ID
                || id == WINZIP_AES_EXTRA_ID
                || (retime && matches!(id, EXTENDED_TIMESTAMP_ID | NTFS_EXTRA_ID))
        };
        let mut local_extra = filter_extra(&source.local_extra(index)?, stale);
        let mut central_extra = filter_extra(&record.extra, stale);
        if let Some(stamp) = options.timestamp_extra() {
            local_extra.splice(0..0, stamp);
            central_extra.splice(0..0, stamp);
        }

        let level = if record.method == 0 {
            ZipCompressionLevel::Store
        } else {
            options.compression.unwrap_or(self.compression)
        };
        let (method, packed) = pack(data, level)?;
        let parts = Parts {
            version_made_by: record.version_made_by,
            version_needed: if method == 8 { 20 } else { 10 },
            flags: record.flags & FLAG_EFS,
            method,
            dos_time: if retime {
                self.effective_dos_time(options)
            } else {
                record.dos_time
            },
            crc32: Crc32::compute(data),
            compressed_size: packed.as_ref().map_or(data.len(), Vec::len) as u64,
            uncompressed_size: data.len() as u64,
            internal_attributes: record.internal_attributes,
            external_attributes: record.external_attributes,
            local_extra,
            central_extra,
            comment: record.comment,
            name: record.name,
        };
        self.write_parts(parts, &mut packed.as_deref().unwrap_or(data))
    }

    fn source_record<R: Read + Seek>(
        source: &ZipReader<R>,
        index: usize,
    ) -> Result<(ZipEntryRecord, u64)> {
        match (source.record(index), source.entries().get(index)) {
            (Some(record), Some(entry)) => Ok((record.clone(), entry.offset)),
            _ => Err(OxiArcError::entry_not_found(format!("#{index}"))),
        }
    }

    /// Write the local header and `parts.compressed_size` bytes of `body`,
    /// and queue the central-directory record.
    fn write_parts(&mut self, parts: Parts, body: &mut impl Read) -> Result<()> {
        if let Some(ref handle) = self.progress {
            handle.on_entry(
                &String::from_utf8_lossy(&parts.name),
                self.entries.len() as u64,
            );
        }
        let limit = u64::from(ZIP64_MARKER_32);
        let zip64 = parts.compressed_size >= limit || parts.uncompressed_size >= limit;
        let mut local_extra = Vec::new();
        if zip64 {
            local_extra.extend_from_slice(&ZIP64_EXTRA_FIELD_ID.to_le_bytes());
            local_extra.extend_from_slice(&16u16.to_le_bytes());
            local_extra.extend_from_slice(&parts.uncompressed_size.to_le_bytes());
            local_extra.extend_from_slice(&parts.compressed_size.to_le_bytes());
        }
        local_extra.extend_from_slice(&parts.local_extra);
        let shown = |size: u64| if zip64 { ZIP64_MARKER_32 } else { size as u32 };

        let mut header = Vec::with_capacity(30 + parts.name.len() + local_extra.len());
        header.extend_from_slice(&LOCAL_FILE_HEADER_SIG.to_le_bytes());
        let version_needed = if zip64 {
            parts.version_needed.max(45)
        } else {
            parts.version_needed
        };
        for word in [
            version_needed,
            parts.flags,
            parts.method,
            parts.dos_time.time,
            parts.dos_time.date,
        ] {
            header.extend_from_slice(&word.to_le_bytes());
        }
        header.extend_from_slice(&parts.crc32.to_le_bytes());
        header.extend_from_slice(&shown(parts.compressed_size).to_le_bytes());
        header.extend_from_slice(&shown(parts.uncompressed_size).to_le_bytes());
        header.extend_from_slice(&field_len("entry name", parts.name.len())?.to_le_bytes());
        header.extend_from_slice(&field_len("extra field", local_extra.len())?.to_le_bytes());
        header.extend_from_slice(&parts.name);
        header.extend_from_slice(&local_extra);
        // 28 bytes: the largest Zip64 record the directory may need to add.
        field_len("extra field", parts.central_extra.len() + 28)?;
        field_len("entry comment", parts.comment.len())?;

        let writer = self.writer_mut()?;
        writer.write_all(&header)?;
        let copied = std::io::copy(&mut body.take(parts.compressed_size), writer)?;
        if copied != parts.compressed_size {
            return Err(OxiArcError::unexpected_eof(
                usize::try_from(parts.compressed_size - copied).unwrap_or(usize::MAX),
            ));
        }
        let mut written = header.len() as u64 + copied;
        if parts.flags & FLAG_DATA_DESCRIPTOR != 0 {
            let mut descriptor = Vec::with_capacity(24);
            descriptor.extend_from_slice(&DATA_DESCRIPTOR_SIG.to_le_bytes());
            descriptor.extend_from_slice(&parts.crc32.to_le_bytes());
            for size in [parts.compressed_size, parts.uncompressed_size] {
                if zip64 {
                    descriptor.extend_from_slice(&size.to_le_bytes());
                } else {
                    descriptor.extend_from_slice(&(size as u32).to_le_bytes());
                }
            }
            writer.write_all(&descriptor)?;
            written += descriptor.len() as u64;
        }

        self.entries.push(CentralDirEntry {
            version_made_by: parts.version_made_by,
            version_needed,
            flags: parts.flags,
            method: parts.method,
            mtime: parts.dos_time.time,
            mdate: parts.dos_time.date,
            crc32: parts.crc32,
            compressed_size: parts.compressed_size,
            uncompressed_size: parts.uncompressed_size,
            filename: parts.name,
            extra: parts.central_extra,
            comment: parts.comment,
            disk_start: 0,
            internal_attr: parts.internal_attributes,
            external_attr: parts.external_attributes,
            local_header_offset: self.offset,
        });
        self.offset += written;
        if let Some(ref handle) = self.progress {
            handle.on_progress(parts.uncompressed_size, None);
        }
        Ok(())
    }
}
