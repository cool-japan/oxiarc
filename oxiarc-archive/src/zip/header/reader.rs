//! ZIP archive reader implementation.

use super::super::crypto::{ENCRYPTION_HEADER_SIZE, ZipCrypto};
use super::super::encryption::{
    AesExtraField, PASSWORD_VERIFICATION_LEN, WINZIP_AUTH_CODE_LEN, ZipAesDecryptor,
};
use super::super::name_codec;
use super::directory;
use super::metadata::{DosDateTime, ZipEntryRecord};
use super::types::{
    CENTRAL_DIR_HEADER_SIG, CompressionMethod, DataDescriptor, END_OF_CENTRAL_DIR_SIG,
    FLAG_DATA_DESCRIPTOR, FLAG_EFS, LOCAL_FILE_HEADER_SIG, LocalFileHeader, METHOD_AES_ENCRYPTED,
    ZIP64_EXTRA_FIELD_ID, ZIP64_MARKER_32, append_entry_meta, dos_date_time_to_system_time,
    entry_dos_mtime, entry_gp_flags, get_entry_aes_encryption_info, is_entry_encrypted,
    is_entry_traditional_encrypted,
};
use crate::lenient::{LenientWarning, LenientWarningKind};
use oxiarc_core::entry::CompressionMethod as CoreMethod;
use oxiarc_core::error::{OxiArcError, Result};
use oxiarc_core::progress::ProgressHandle;
use oxiarc_core::{Crc32, Entry, EntryType, FileAttributes};
use oxiarc_deflate::{InflateStream, inflate};
use oxiarc_lzma::{LzmaProperties, decompress_raw as lzma_decompress_raw};
use std::io::{Cursor, Read, Seek, SeekFrom};

/// Longest symbolic-link target read when an archive is opened (`PATH_MAX`
/// on Linux). A longer one is reported as a link without a target.
const MAX_LINK_TARGET: u64 = 4096;

/// What opening an archive yields.
#[derive(Default)]
struct Directory {
    entries: Vec<Entry>,
    raw_names: Vec<Vec<u8>>,
    records: Vec<ZipEntryRecord>,
    base_offset: u64,
    prefix_len: u64,
    comment: Vec<u8>,
}

/// ZIP archive reader.
pub struct ZipReader<R: Read + Seek> {
    reader: R,
    entries: Vec<Entry>,
    /// Raw (undecoded) name bytes of each entry, index-aligned with
    /// [`ZipReader::entries`]. Exposed via [`ZipReader::entry_name_bytes`].
    raw_names: Vec<Vec<u8>>,
    /// Central-directory metadata, index-aligned with
    /// [`ZipReader::entries`]. Exposed via [`ZipReader::record`].
    records: Vec<ZipEntryRecord>,
    /// Amount every stored offset had to be shifted by.
    base_offset: u64,
    /// Number of bytes in front of the archive's first local header.
    prefix_len: u64,
    /// Archive comment as stored.
    comment: Vec<u8>,
    progress: Option<ProgressHandle>,
    /// Monotonic counter for entries extracted (used with progress callbacks).
    extract_index: u64,
    /// When `true`, CRC-32 mismatches during extraction are recorded in
    /// [`ZipReader::warnings`] instead of returning an error. Disabled
    /// by default; toggle via [`ZipReader::lenient`].
    lenient: bool,
    /// Accumulated non-fatal warnings emitted while operating in
    /// lenient mode.
    warnings: Vec<LenientWarning>,
}

impl<R: Read + Seek> ZipReader<R> {
    /// Create a new ZIP reader.
    pub fn new(mut reader: R) -> Result<Self> {
        let Directory {
            mut entries,
            raw_names,
            records,
            base_offset,
            prefix_len,
            comment,
        } = Self::read_entries(&mut reader)?;
        for (entry, record) in entries.iter_mut().zip(&records) {
            if record.is_symlink() {
                entry.entry_type = EntryType::Symlink;
                entry.link_target = Self::read_link_target(&mut reader, entry, record);
            }
        }
        Ok(Self {
            reader,
            entries,
            raw_names,
            records,
            base_offset,
            prefix_len,
            comment,
            progress: None,
            extract_index: 0,
            lenient: false,
            warnings: Vec::new(),
        })
    }

    /// Borrow the underlying reader.
    pub fn get_ref(&self) -> &R {
        &self.reader
    }

    /// Mutably borrow the underlying reader, e.g. to stream an entry's data
    /// directly: seek to [`Entry::offset`] and read
    /// [`Entry::compressed_size`] bytes. Its position is unspecified
    /// afterwards; every `extract*` call seeks before reading.
    pub fn get_mut(&mut self) -> &mut R {
        &mut self.reader
    }

    /// Consume the archive, returning the underlying reader.
    pub fn into_inner(self) -> R {
        self.reader
    }

    /// Attach a progress handle to this reader.
    #[must_use]
    pub fn with_progress(mut self, handle: ProgressHandle) -> Self {
        self.progress = Some(handle);
        self
    }

    /// Enable or disable lenient-mode extraction.
    ///
    /// When enabled, CRC-32 mismatches during extraction are recorded
    /// in [`ZipReader::warnings`] and the (possibly corrupted) payload
    /// is returned to the caller anyway. When disabled (default), a
    /// CRC-32 mismatch aborts the extraction with
    /// [`OxiArcError::CrcMismatch`].
    #[must_use]
    pub fn lenient(mut self, enabled: bool) -> Self {
        self.lenient = enabled;
        self
    }

    /// Return the accumulated non-fatal warnings from lenient-mode
    /// operations.
    pub fn warnings(&self) -> &[LenientWarning] {
        &self.warnings
    }

    /// Read exactly `len` bytes from `reader` at its current position, after
    /// validating `len` against the number of bytes physically remaining in
    /// the stream.
    ///
    /// ZIP header fields such as `compressed_size` are attacker-controlled.
    /// Allocating `vec![0u8; header_field]` eagerly lets a tiny malicious
    /// archive request a multi-GiB buffer. This helper rejects any request
    /// larger than the bytes actually left in the stream (so the buffer can
    /// never exceed the real file size) and uses `try_reserve_exact` so an
    /// allocation failure surfaces as a recoverable error rather than an
    /// abort.
    fn read_bounded(reader: &mut R, len: usize) -> Result<Vec<u8>> {
        let cur = reader.stream_position()?;
        let end = reader.seek(SeekFrom::End(0))?;
        reader.seek(SeekFrom::Start(cur))?;
        let remaining = end.saturating_sub(cur);

        if len as u64 > remaining {
            return Err(OxiArcError::corrupted(
                cur,
                format!("declared size {len} exceeds {remaining} bytes remaining in archive"),
            ));
        }

        let mut buf: Vec<u8> = Vec::new();
        buf.try_reserve_exact(len)
            .map_err(|_| OxiArcError::corrupted(cur, format!("failed to allocate {len} bytes")))?;
        buf.resize(len, 0);
        reader.read_exact(&mut buf)?;
        Ok(buf)
    }

    /// Constant-time equality for two byte slices.
    ///
    /// Used for password-verification comparisons so that a timing side
    /// channel cannot reveal how many leading bytes of an attacker-supplied
    /// verifier matched the expected value. Runs in time proportional to the
    /// input length regardless of where (or whether) the slices differ.
    fn ct_eq(a: &[u8], b: &[u8]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut diff = 0u8;
        for (x, y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        // Prevent the optimizer from short-circuiting the accumulation.
        core::hint::black_box(diff) == 0
    }

    /// The central-directory metadata of the entry at `index`.
    ///
    /// Carries what [`Entry`] has no room for: the host system, both
    /// attribute words, raw name and comment bytes, the extra field and the
    /// timestamps. `None` when `index` is out of bounds.
    ///
    /// ```
    /// use oxiarc_archive::zip::{ZipReader, ZipWriter};
    /// use std::io::Cursor;
    ///
    /// let mut w = ZipWriter::new(Vec::new());
    /// w.add_file("a.txt", b"hello")?;
    /// let r = ZipReader::new(Cursor::new(w.into_inner()?))?;
    /// let record = r.record(0).expect("one entry");
    /// assert_eq!(record.host_system(), 3);
    /// assert_eq!(record.unix_mode(), Some(0o100644));
    /// # Ok::<(), oxiarc_core::error::OxiArcError>(())
    /// ```
    pub fn record(&self, index: usize) -> Option<&ZipEntryRecord> {
        self.records.get(index)
    }

    /// How far the offsets stored in the archive are off, because something
    /// was prepended to it after it was written. Zero for an ordinary file.
    pub fn base_offset(&self) -> u64 {
        self.base_offset
    }

    /// Number of bytes in front of the first local header: a
    /// self-extractor stub, or a whole other archive. This can be non-zero
    /// while [`ZipReader::base_offset`] is zero, when the offsets were
    /// adjusted for the prefix.
    pub fn prefix_len(&self) -> u64 {
        self.prefix_len
    }

    /// The archive comment, exactly as stored.
    pub fn comment_bytes(&self) -> &[u8] {
        &self.comment
    }

    /// Read the raw extra field of the *local* header of the entry at
    /// `index`. It can differ from the central one: Info-ZIP, for example,
    /// stores the access time only here.
    pub fn local_extra(&mut self, index: usize) -> Result<Vec<u8>> {
        let start = self
            .records
            .get(index)
            .ok_or_else(|| OxiArcError::entry_not_found(format!("#{index}")))?
            .local_header_offset;
        self.reader.seek(SeekFrom::Start(start))?;
        let mut fixed = [0u8; 30];
        self.reader.read_exact(&mut fixed)?;
        if fixed[..4] != LOCAL_FILE_HEADER_SIG.to_le_bytes() {
            return Err(OxiArcError::invalid_magic(
                LOCAL_FILE_HEADER_SIG.to_le_bytes().to_vec(),
                fixed[..4].to_vec(),
            ));
        }
        let name_len = i64::from(u16::from_le_bytes([fixed[26], fixed[27]]));
        let extra_len = usize::from(u16::from_le_bytes([fixed[28], fixed[29]]));
        self.reader.seek(SeekFrom::Current(name_len))?;
        Self::read_bounded(&mut self.reader, extra_len)
    }

    /// Read the target of a symbolic link. Links are stored as small files
    /// whose content is the target, so an encrypted, oversized or damaged
    /// one simply has no known target.
    fn read_link_target(
        reader: &mut R,
        entry: &Entry,
        record: &ZipEntryRecord,
    ) -> Option<std::path::PathBuf> {
        if record.is_encrypted()
            || entry.size > MAX_LINK_TARGET
            || entry.compressed_size > 2 * MAX_LINK_TARGET
        {
            return None;
        }
        reader.seek(SeekFrom::Start(entry.offset)).ok()?;
        let compressed = Self::read_bounded(reader, entry.compressed_size as usize).ok()?;
        let content =
            Self::decode(&entry.method, compressed, entry.size, Some(MAX_LINK_TARGET)).ok()?;
        if content.is_empty()
            || entry
                .crc32
                .is_some_and(|crc| Crc32::compute(&content) != crc)
        {
            return None;
        }
        Some(name_codec::decode_zip_text(&content, record.is_utf8()).into())
    }

    /// Read all entries from the archive.
    ///
    /// The central directory is authoritative (it handles data
    /// descriptors). Scanning the local headers is only a fallback for a
    /// file that has no end-of-central-directory record at all, such as a
    /// truncated download; an archive that has one which does not lead to a
    /// readable directory is reported as damaged.
    fn read_entries(reader: &mut R) -> Result<Directory> {
        match directory::locate(reader)? {
            Some(location) => Self::read_from_central_directory(reader, location),
            None => Self::read_from_local_headers(reader),
        }
    }

    /// Read entries from the central directory (preferred method).
    fn read_from_central_directory(
        reader: &mut R,
        location: directory::Location,
    ) -> Result<Directory> {
        let file_size = reader.seek(SeekFrom::End(0))?;
        let directory::Location {
            directory_start,
            total_entries,
            base,
            comment,
            ..
        } = location;

        // Bound the declared entry count against the physical archive size
        // before allocating. Each central-directory record is at least 46
        // bytes, so a `file_size`-byte archive can hold at most
        // `file_size / 46` entries. A malicious or corrupt (Zip64) EOCD can
        // otherwise claim up to `u64::MAX` entries and drive a multi-GiB
        // capacity allocation at open time.
        let max_plausible_entries = file_size / 46 + 1;
        if total_entries > max_plausible_entries {
            return Err(OxiArcError::corrupted(
                directory_start,
                format!(
                    "central directory declares {total_entries} entries but a \
                     {file_size}-byte archive can hold at most {max_plausible_entries}"
                ),
            ));
        }

        // Read central directory entries
        reader.seek(SeekFrom::Start(directory_start))?;
        let capacity = total_entries as usize;
        let mut result = Directory {
            base_offset: base,
            prefix_len: directory_start,
            comment,
            ..Directory::default()
        };
        let reserve_error = |_| {
            OxiArcError::corrupted(
                directory_start,
                format!("failed to reserve capacity for {capacity} central-directory entries"),
            )
        };
        result
            .entries
            .try_reserve(capacity)
            .map_err(reserve_error)?;
        result
            .raw_names
            .try_reserve(capacity)
            .map_err(reserve_error)?;
        result
            .records
            .try_reserve(capacity)
            .map_err(reserve_error)?;

        for _ in 0..total_entries {
            let (entry, record) = Self::read_central_dir_entry(reader, base)?;
            result.prefix_len = result.prefix_len.min(record.local_header_offset);
            result.entries.push(entry);
            result.raw_names.push(record.name.clone());
            result.records.push(record);
        }

        Ok(result)
    }

    /// Read a single central directory entry. `base` is added to the
    /// stored local-header offset.
    fn read_central_dir_entry(reader: &mut R, base: u64) -> Result<(Entry, ZipEntryRecord)> {
        let mut buf = [0u8; 46];
        reader.read_exact(&mut buf)?;

        let signature = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        if signature != CENTRAL_DIR_HEADER_SIG {
            return Err(OxiArcError::invalid_magic(
                CENTRAL_DIR_HEADER_SIG.to_le_bytes().to_vec(),
                signature.to_le_bytes().to_vec(),
            ));
        }

        let flags = u16::from_le_bytes([buf[8], buf[9]]);
        let method = CompressionMethod::from_u16(u16::from_le_bytes([buf[10], buf[11]]));
        let mtime = u16::from_le_bytes([buf[12], buf[13]]);
        let mdate = u16::from_le_bytes([buf[14], buf[15]]);
        let crc32 = u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]);
        let compressed_size = u32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]);
        let uncompressed_size = u32::from_le_bytes([buf[24], buf[25], buf[26], buf[27]]);
        let filename_len = u16::from_le_bytes([buf[28], buf[29]]) as usize;
        let extra_len = u16::from_le_bytes([buf[30], buf[31]]) as usize;
        let comment_len = u16::from_le_bytes([buf[32], buf[33]]) as usize;
        let local_header_offset = u32::from_le_bytes([buf[42], buf[43], buf[44], buf[45]]);
        // "Version made by" high byte = host system; external attributes
        // carry Unix mode bits in their high half when that host is Unix (3)
        // or macOS/Darwin (19), and the DOS attribute byte in the low byte.
        let host_system = buf[5];
        let external_attr = u32::from_le_bytes([buf[38], buf[39], buf[40], buf[41]]);
        let attributes = FileAttributes {
            unix_mode: if matches!(host_system, 3 | 19) && external_attr >> 16 != 0 {
                Some(external_attr >> 16)
            } else {
                None
            },
            dos_attributes: Some((external_attr & 0xff) as u8),
            ..FileAttributes::default()
        };

        // Read variable-length fields. Names (and comments) are decoded
        // with the EFS-aware chain (strict UTF-8 -> Shift_JIS -> injective
        // CP437) so that distinct raw names never collapse into the same
        // decoded name (see `crate::zip::name_codec`).
        let utf8_flag = flags & FLAG_EFS != 0;
        let mut filename_bytes = vec![0u8; filename_len];
        reader.read_exact(&mut filename_bytes)?;
        let filename = name_codec::decode_zip_text(&filename_bytes, utf8_flag);

        let mut extra = vec![0u8; extra_len];
        reader.read_exact(&mut extra)?;

        let mut comment_bytes = vec![0u8; comment_len];
        reader.read_exact(&mut comment_bytes)?;
        let comment = name_codec::decode_zip_text(&comment_bytes, utf8_flag);

        // Parse Zip64 extra field if needed
        let mut uncompressed_size_64 = None;
        let mut compressed_size_64 = None;
        let mut local_header_offset_64 = None;

        if uncompressed_size == ZIP64_MARKER_32
            || compressed_size == ZIP64_MARKER_32
            || local_header_offset == ZIP64_MARKER_32
        {
            let mut offset = 0;
            while offset + 4 <= extra.len() {
                let header_id = u16::from_le_bytes([extra[offset], extra[offset + 1]]);
                let data_size = u16::from_le_bytes([extra[offset + 2], extra[offset + 3]]) as usize;
                offset += 4;

                if header_id == ZIP64_EXTRA_FIELD_ID && offset + data_size <= extra.len() {
                    let mut field_offset = offset;

                    if uncompressed_size == ZIP64_MARKER_32
                        && field_offset + 8 <= offset + data_size
                    {
                        uncompressed_size_64 = Some(u64::from_le_bytes([
                            extra[field_offset],
                            extra[field_offset + 1],
                            extra[field_offset + 2],
                            extra[field_offset + 3],
                            extra[field_offset + 4],
                            extra[field_offset + 5],
                            extra[field_offset + 6],
                            extra[field_offset + 7],
                        ]));
                        field_offset += 8;
                    }

                    if compressed_size == ZIP64_MARKER_32 && field_offset + 8 <= offset + data_size
                    {
                        compressed_size_64 = Some(u64::from_le_bytes([
                            extra[field_offset],
                            extra[field_offset + 1],
                            extra[field_offset + 2],
                            extra[field_offset + 3],
                            extra[field_offset + 4],
                            extra[field_offset + 5],
                            extra[field_offset + 6],
                            extra[field_offset + 7],
                        ]));
                        field_offset += 8;
                    }

                    if local_header_offset == ZIP64_MARKER_32
                        && field_offset + 8 <= offset + data_size
                    {
                        local_header_offset_64 = Some(u64::from_le_bytes([
                            extra[field_offset],
                            extra[field_offset + 1],
                            extra[field_offset + 2],
                            extra[field_offset + 3],
                            extra[field_offset + 4],
                            extra[field_offset + 5],
                            extra[field_offset + 6],
                            extra[field_offset + 7],
                        ]));
                    }

                    break;
                }

                offset += data_size;
            }
        }

        // Calculate actual sizes and offset
        let actual_uncompressed = uncompressed_size_64.unwrap_or(uncompressed_size as u64);
        let actual_compressed = compressed_size_64.unwrap_or(compressed_size as u64);
        let actual_header_offset = local_header_offset_64
            .unwrap_or(local_header_offset as u64)
            .checked_add(base)
            .filter(|offset| *offset <= u64::MAX / 2)
            .ok_or_else(|| {
                OxiArcError::invalid_header("the local header offset is out of range")
            })?;

        // Calculate data offset by reading local header length
        // Local header: 30 bytes fixed + filename_len + extra_len
        // We need to peek at the local header's extra field length (may differ from central)
        let current_pos = reader.stream_position()?;
        reader.seek(SeekFrom::Start(actual_header_offset + 26))?;
        let mut local_lens = [0u8; 4];
        reader.read_exact(&mut local_lens)?;
        let local_filename_len = u16::from_le_bytes([local_lens[0], local_lens[1]]) as u64;
        let local_extra_len = u16::from_le_bytes([local_lens[2], local_lens[3]]) as u64;
        let data_offset = actual_header_offset + 30 + local_filename_len + local_extra_len;
        reader.seek(SeekFrom::Start(current_pos))?;

        let entry_type = if filename.ends_with('/') {
            EntryType::Directory
        } else {
            EntryType::File
        };

        // Convert DOS time to SystemTime via the shared, clamped helper
        // (a crafted month-0 date previously underflowed and panicked here).
        let modified = dos_date_time_to_system_time(mdate, mtime);

        // Persist the general-purpose bit flags and raw DOS mtime on the
        // entry (as a well-formed private extra record) so encryption
        // detection and the ZipCrypto check-byte rule can consult them.
        let mut entry_extra = extra.clone();
        append_entry_meta(&mut entry_extra, flags, mtime);

        let record = ZipEntryRecord {
            name: filename_bytes,
            version_made_by: u16::from_le_bytes([buf[4], buf[5]]),
            version_needed: u16::from_le_bytes([buf[6], buf[7]]),
            flags,
            method: u16::from_le_bytes([buf[10], buf[11]]),
            dos_time: DosDateTime {
                date: mdate,
                time: mtime,
            },
            crc32,
            compressed_size: actual_compressed,
            uncompressed_size: actual_uncompressed,
            internal_attributes: u16::from_le_bytes([buf[36], buf[37]]),
            external_attributes: external_attr,
            extra,
            comment: comment_bytes,
            local_header_offset: actual_header_offset,
        };

        let entry = Entry {
            name: filename,
            entry_type,
            size: actual_uncompressed,
            compressed_size: actual_compressed,
            method: method.to_core(),
            modified: Some(modified),
            created: None,
            accessed: None,
            attributes,
            crc32: Some(crc32),
            comment: if comment.is_empty() {
                None
            } else {
                Some(comment)
            },
            link_target: None,
            offset: data_offset,
            extra: entry_extra,
        };

        Ok((entry, record))
    }

    /// Read entries from local headers (fallback, doesn't handle data descriptors well).
    fn read_from_local_headers(reader: &mut R) -> Result<Directory> {
        let mut result = Directory::default();

        // Start from beginning
        reader.seek(SeekFrom::Start(0))?;

        loop {
            let pos = reader.stream_position()?;

            // Try to read signature
            let mut sig_buf = [0u8; 4];
            if reader.read_exact(&mut sig_buf).is_err() {
                break;
            }

            let signature = u32::from_le_bytes(sig_buf);

            if signature == LOCAL_FILE_HEADER_SIG {
                // Seek back and read full header
                reader.seek(SeekFrom::Start(pos))?;
                let mut header = LocalFileHeader::read(reader)?;

                // Record data offset
                header.data_offset = reader.stream_position()?;

                // Handle data descriptor case
                if header.has_data_descriptor() && header.compressed_size == 0 {
                    // Can't skip properly without scanning for next header or reading central dir
                    // This is why we prefer central directory parsing
                    break;
                }

                // Skip compressed data (use actual size for Zip64 support)
                let compressed_size = header.actual_compressed_size();
                reader.seek(SeekFrom::Current(compressed_size as i64))?;

                // Skip data descriptor if present
                if header.has_data_descriptor() {
                    let is_zip64 = header.compressed_size == ZIP64_MARKER_32
                        || header.uncompressed_size == ZIP64_MARKER_32;
                    let (descriptor, _) = DataDescriptor::read(reader, is_zip64)?;
                    // Update header with data descriptor values if header had zeros
                    if header.crc32 == 0 {
                        // Note: Can't mutate header here, but we've already created entry
                        // This is fine since central directory path is preferred
                        let _ = descriptor;
                    }
                }

                // A local header knows neither the host nor the
                // attributes, so the record claims the MS-DOS host.
                result.entries.push(header.to_entry());
                result.raw_names.push(header.filename_raw.clone());
                result.records.push(ZipEntryRecord {
                    version_made_by: header.version_needed & 0xFF,
                    version_needed: header.version_needed,
                    flags: header.flags,
                    method: header.method.to_u16(),
                    dos_time: DosDateTime {
                        date: header.mdate,
                        time: header.mtime,
                    },
                    crc32: header.crc32,
                    compressed_size,
                    uncompressed_size: header.actual_uncompressed_size(),
                    internal_attributes: 0,
                    external_attributes: 0,
                    extra: header.extra.clone(),
                    comment: Vec::new(),
                    local_header_offset: pos,
                    name: header.filename_raw,
                });
            } else if signature == CENTRAL_DIR_HEADER_SIG || signature == END_OF_CENTRAL_DIR_SIG {
                // Reached central directory, stop
                break;
            } else {
                // Unknown signature, stop
                break;
            }
        }

        Ok(result)
    }

    /// Get the list of entries.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Get the raw (undecoded) name bytes of the entry at `index`, exactly
    /// as stored in the archive headers.
    ///
    /// Entry names in [`ZipReader::entries`] are decoded to UTF-8 `String`s
    /// (strict UTF-8, then Shift_JIS when the EFS flag is absent, then an
    /// injective CP437 fallback). Callers that need the original on-disk
    /// byte string — for example to re-encode it or to interoperate with
    /// legacy tools — can retrieve it here. The index matches the position
    /// of the entry in [`ZipReader::entries`].
    ///
    /// Returns `None` when `index` is out of bounds.
    pub fn entry_name_bytes(&self, index: usize) -> Option<&[u8]> {
        self.raw_names.get(index).map(|raw| raw.as_slice())
    }

    /// Extract an entry.
    ///
    /// If a progress handle is attached, `on_entry` is called with the current
    /// extraction index and `on_progress` is called after decompression completes.
    pub fn extract(&mut self, entry: &Entry) -> Result<Vec<u8>> {
        let entry_index = self.extract_index;
        self.extract_index += 1;
        self.extract_impl(entry, entry_index, None)
    }

    /// Extract an entry, refusing to produce more than `max_output` bytes.
    ///
    /// The bound applies to the bytes actually decoded, not to the size the
    /// headers declare, so an archive that lies about its sizes is stopped
    /// at the bound as well.
    ///
    /// # Errors
    ///
    /// [`OxiArcError::MemoryBudgetExceeded`] when the entry is larger, and
    /// everything [`ZipReader::extract`] can return.
    ///
    /// ```
    /// use oxiarc_archive::zip::{ZipReader, ZipWriter};
    /// use std::io::Cursor;
    ///
    /// let mut w = ZipWriter::new(Vec::new());
    /// w.add_file("zeros", &[0; 10_000])?;
    /// let mut r = ZipReader::new(Cursor::new(w.into_inner()?))?;
    /// let entry = r.entries()[0].clone();
    /// assert!(r.extract_limited(&entry, 9_999).is_err());
    /// assert_eq!(r.extract_limited(&entry, 10_000)?.len(), 10_000);
    /// # Ok::<(), oxiarc_core::error::OxiArcError>(())
    /// ```
    pub fn extract_limited(&mut self, entry: &Entry, max_output: u64) -> Result<Vec<u8>> {
        let entry_index = self.extract_index;
        self.extract_index += 1;
        self.extract_impl(entry, entry_index, Some(max_output))
    }

    /// Decompress one payload, optionally bounding its output.
    fn decode(
        method: &CoreMethod,
        compressed: Vec<u8>,
        size: u64,
        limit: Option<u64>,
    ) -> Result<Vec<u8>> {
        let over = |requested: u64| {
            OxiArcError::memory_budget_exceeded(
                limit.map_or(usize::MAX, |l| usize::try_from(l).unwrap_or(usize::MAX)),
                usize::try_from(requested).unwrap_or(usize::MAX),
            )
        };
        let within = |len: u64| limit.is_none_or(|l| len <= l);
        match method {
            CoreMethod::Stored => {
                let len = compressed.len() as u64;
                if within(len) {
                    Ok(compressed)
                } else {
                    Err(over(len))
                }
            }
            CoreMethod::Deflate => match limit {
                Some(limit) => InflateStream::new()
                    .with_max_output(limit)
                    .inflate_to_vec(&compressed),
                None => inflate(&compressed),
            },
            CoreMethod::Lzma => {
                if !within(size) {
                    return Err(over(size));
                }
                if limit.is_some() && size == 0 {
                    // The decoder treats a zero size as "until the end
                    // marker", which is unbounded. The CRC check that
                    // follows exposes a header that lied.
                    return Ok(Vec::new());
                }
                Self::decompress_lzma(&compressed, size)
            }
            other => Err(OxiArcError::unsupported_method(format!("{other}"))),
        }
    }

    /// Internal extract implementation that carries the entry index for progress reporting.
    fn extract_impl(
        &mut self,
        entry: &Entry,
        entry_index: u64,
        limit: Option<u64>,
    ) -> Result<Vec<u8>> {
        // Progress: notify about entry start
        if let Some(ref handle) = self.progress {
            handle.on_entry(&entry.name, entry_index);
        }

        // Seek to data
        self.reader.seek(SeekFrom::Start(entry.offset))?;

        // Read compressed data (bounded against the real stream length so a
        // spoofed `compressed_size` cannot force a huge allocation).
        let compressed = Self::read_bounded(&mut self.reader, entry.compressed_size as usize)?;

        // Decompress based on method
        let decompressed = Self::decode(&entry.method, compressed, entry.size, limit)?;

        // Verify CRC
        if let Some(expected_crc) = entry.crc32 {
            let actual_crc = Crc32::compute(&decompressed);
            if actual_crc != expected_crc {
                if self.lenient {
                    self.warnings.push(LenientWarning {
                        format: "ZIP",
                        entry_name: Some(entry.name.clone()),
                        kind: LenientWarningKind::CrcMismatch {
                            expected: expected_crc,
                            computed: actual_crc,
                        },
                        message: format!(
                            "CRC-32 mismatch for entry {:?}: expected {:#010x}, computed {:#010x}",
                            entry.name, expected_crc, actual_crc
                        ),
                    });
                } else {
                    return Err(OxiArcError::crc_mismatch(expected_crc, actual_crc));
                }
            }
        }

        // Progress: notify about completion
        if let Some(ref handle) = self.progress {
            handle.on_progress(decompressed.len() as u64, Some(entry.size));
        }

        Ok(decompressed)
    }

    /// Decompress LZMA (method 14) data.
    ///
    /// Method-14 format per APPNOTE §5.8.8:
    /// `[major_ver: u8][minor_ver: u8][props_size: u16_le][lzma_props: props_size bytes][lzma_stream: ...]`
    ///
    /// The 5-byte props are: `[lc_lp_pb_byte: u8][dict_size: u32_le]`.
    fn decompress_lzma(compressed_data: &[u8], uncompressed_size: u64) -> Result<Vec<u8>> {
        // Need at least 4 bytes for the method-14 header
        if compressed_data.len() < 4 {
            return Err(OxiArcError::invalid_header(
                "LZMA method-14 header too short",
            ));
        }

        let _major_ver = compressed_data[0];
        let _minor_ver = compressed_data[1];
        let props_size = u16::from_le_bytes([compressed_data[2], compressed_data[3]]) as usize;

        if compressed_data.len() < 4 + props_size {
            return Err(OxiArcError::invalid_header("LZMA props truncated"));
        }

        // props_size must be at least 5 bytes (1 byte props + 4 bytes dict_size)
        if props_size < 5 {
            return Err(OxiArcError::invalid_header(
                "LZMA method-14 props_size too small (expected >= 5)",
            ));
        }

        let props_bytes = &compressed_data[4..4 + props_size];
        let stream = &compressed_data[4 + props_size..];

        // Parse LzmaProperties from the single props byte
        let props = LzmaProperties::from_byte(props_bytes[0])
            .ok_or_else(|| OxiArcError::invalid_header("Invalid LZMA properties byte"))?;

        // dict_size is the next 4 bytes in LE
        let dict_size = u32::from_le_bytes([
            props_bytes[1],
            props_bytes[2],
            props_bytes[3],
            props_bytes[4],
        ]);

        // Decode using the known uncompressed size so we terminate cleanly
        // whether or not an EOS marker is present in the stream
        let size_hint = if uncompressed_size > 0 {
            Some(uncompressed_size)
        } else {
            None
        };

        let cursor = Cursor::new(stream);
        lzma_decompress_raw(cursor, props, dict_size, size_hint)
    }

    /// Extract raw compressed bytes for an entry without decompressing.
    ///
    /// This is useful for async decompression workflows where the decompression
    /// step is performed separately (e.g., via `async_zip`).
    ///
    /// # Arguments
    ///
    /// * `entry` - The entry whose compressed bytes to read
    ///
    /// # Returns
    ///
    /// The raw compressed bytes (exactly `entry.compressed_size` bytes).
    pub fn extract_raw(&mut self, entry: &Entry) -> Result<Vec<u8>> {
        self.reader.seek(SeekFrom::Start(entry.offset))?;
        let compressed = Self::read_bounded(&mut self.reader, entry.compressed_size as usize)?;
        Ok(compressed)
    }

    /// Get entry by name.
    pub fn entry_by_name(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// Check if an entry is encrypted (any encryption type).
    ///
    /// This checks for the encryption flag in the general purpose bit flags
    /// or for the AES encryption method.
    ///
    /// Note: This is an alias for the standalone `is_entry_encrypted` function.
    pub fn is_encrypted(entry: &Entry) -> bool {
        is_entry_encrypted(entry)
    }

    /// Check if an entry is encrypted with AES (WinZip AE-2).
    ///
    /// Returns `Some(AesExtraField)` if AES-encrypted, `None` otherwise.
    ///
    /// Note: This is an alias for the standalone `get_entry_aes_encryption_info` function.
    pub fn get_aes_encryption_info(entry: &Entry) -> Option<AesExtraField> {
        get_entry_aes_encryption_info(entry)
    }

    /// Check if an entry uses traditional PKWARE encryption.
    ///
    /// Note: This is an alias for the standalone `is_entry_traditional_encrypted` function.
    pub fn is_traditional_encrypted(entry: &Entry) -> bool {
        is_entry_traditional_encrypted(entry)
    }

    /// Extract an encrypted entry using a password (Traditional ZIP encryption).
    ///
    /// This method handles the traditional ZIP encryption (PKWARE/ZipCrypto).
    ///
    /// # Arguments
    ///
    /// * `entry` - The entry to extract.
    /// * `password` - The password for decryption.
    ///
    /// # Returns
    ///
    /// The decrypted and decompressed data.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - The password is incorrect
    /// - CRC verification fails
    /// - Decompression fails
    pub fn extract_with_password(&mut self, entry: &Entry, password: &[u8]) -> Result<Vec<u8>> {
        self.extract_zip_crypto(entry, password, None)
    }

    fn extract_zip_crypto(
        &mut self,
        entry: &Entry,
        password: &[u8],
        limit: Option<u64>,
    ) -> Result<Vec<u8>> {
        // Check if the entry is encrypted
        if !Self::is_encrypted(entry) {
            // Entry is not encrypted, use normal extraction
            return match limit {
                Some(limit) => self.extract_limited(entry, limit),
                None => self.extract(entry),
            };
        }

        // For encrypted entries, the data offset points to the start of the encrypted data
        // which includes the 12-byte encryption header
        self.reader.seek(SeekFrom::Start(entry.offset))?;

        // The actual encrypted data size includes the encryption header
        // compressed_size in the central directory is the encrypted size (including header)
        let encrypted_size = entry.compressed_size as usize;
        if encrypted_size < ENCRYPTION_HEADER_SIZE {
            return Err(OxiArcError::invalid_header(
                "Encrypted entry too small for encryption header",
            ));
        }

        // Read all encrypted data (including header), bounded against the
        // real stream length so a spoofed `compressed_size` cannot force a
        // huge allocation.
        let encrypted = Self::read_bounded(&mut self.reader, encrypted_size)?;

        // Initialize the cipher with the password
        let mut cipher = ZipCrypto::new(password);

        // Decrypt the encryption header (first 12 bytes)
        let mut header = [0u8; ENCRYPTION_HEADER_SIZE];
        header.copy_from_slice(&encrypted[..ENCRYPTION_HEADER_SIZE]);
        for byte in header.iter_mut() {
            *byte = cipher.decrypt_byte(*byte);
        }

        // Verify the password using the check byte (last byte of header).
        // Per APPNOTE §6.1.6 the check byte is the high byte of the CRC-32;
        // however, when general-purpose bit 3 (data descriptor / streamed)
        // is set the CRC was unknown at encryption time, so Info-ZIP
        // (`zip -e` writes flags 0x0009) uses the high byte of the DOS
        // modification time instead. Accept either where applicable.
        let crc_check = entry.crc32.map(|crc| (crc >> 24) as u8).unwrap_or(0);
        let actual_check = header[11];
        let streamed = entry_gp_flags(entry).is_some_and(|f| f & FLAG_DATA_DESCRIPTOR != 0);
        let mtime_check = entry_dos_mtime(entry).map(|mtime| (mtime >> 8) as u8);
        let check_ok = actual_check == crc_check
            || (streamed && mtime_check.is_some_and(|expected| expected == actual_check));

        if !check_ok {
            return Err(OxiArcError::invalid_header(
                "Password verification failed - incorrect password or corrupted data",
            ));
        }

        // Decrypt the remaining data
        let mut decrypted_compressed = encrypted[ENCRYPTION_HEADER_SIZE..].to_vec();
        for byte in decrypted_compressed.iter_mut() {
            *byte = cipher.decrypt_byte(*byte);
        }

        // Decompress based on method
        let decompressed = match entry.method {
            CoreMethod::Stored | CoreMethod::Deflate => {
                Self::decode(&entry.method, decrypted_compressed, entry.size, limit)?
            }
            _ => return Err(OxiArcError::unsupported_method(format!("{}", entry.method))),
        };

        // Verify CRC
        if let Some(expected_crc) = entry.crc32 {
            let actual_crc = Crc32::compute(&decompressed);
            if actual_crc != expected_crc {
                return Err(OxiArcError::crc_mismatch(expected_crc, actual_crc));
            }
        }

        Ok(decompressed)
    }

    /// Extract an AES-encrypted entry using a password.
    ///
    /// This method handles the WinZip AE-2 AES encryption.
    ///
    /// # Arguments
    ///
    /// * `entry` - The entry to extract.
    /// * `password` - The password for decryption.
    ///
    /// # Returns
    ///
    /// The decrypted and decompressed data.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - The password is incorrect
    /// - HMAC authentication fails
    /// - Decompression fails
    pub fn extract_with_password_aes(&mut self, entry: &Entry, password: &[u8]) -> Result<Vec<u8>> {
        self.extract_aes(entry, password, None)
    }

    fn extract_aes(
        &mut self,
        entry: &Entry,
        password: &[u8],
        limit: Option<u64>,
    ) -> Result<Vec<u8>> {
        // Get AES encryption info from extra field
        let aes_info = Self::get_aes_encryption_info(entry).ok_or_else(|| {
            OxiArcError::invalid_header("Entry does not contain AES encryption information")
        })?;

        // Seek to data
        self.reader.seek(SeekFrom::Start(entry.offset))?;

        // Read salt
        let salt_len = aes_info.strength.salt_len();
        let mut salt = vec![0u8; salt_len];
        self.reader.read_exact(&mut salt)?;

        // Read password verification bytes
        let mut pw_verification = [0u8; PASSWORD_VERIFICATION_LEN];
        self.reader.read_exact(&mut pw_verification)?;

        // Create decryptor and verify password
        let (mut decryptor, expected_pw_verification): (ZipAesDecryptor, [u8; 2]) =
            ZipAesDecryptor::new(password, &salt, aes_info.strength)?;

        // Constant-time comparison: never leak, via early-exit timing, how
        // many leading bytes of the verifier matched.
        if !Self::ct_eq(&pw_verification, &expected_pw_verification) {
            return Err(OxiArcError::invalid_header(
                "Password verification failed - incorrect password",
            ));
        }

        // Calculate encrypted data size.
        // Total = salt + pw_verification + encrypted_data + auth_code.
        // `compressed_size` is attacker-controlled; a value smaller than the
        // fixed AES overhead would underflow (panic in debug, ~usize::MAX
        // allocation in release), so reject it with `checked_sub`.
        let overhead = salt_len + PASSWORD_VERIFICATION_LEN + WINZIP_AUTH_CODE_LEN;
        let encrypted_data_len = (entry.compressed_size as usize)
            .checked_sub(overhead)
            .ok_or_else(|| {
                OxiArcError::corrupted(
                    entry.offset,
                    format!(
                        "AES entry compressed_size {} is smaller than the {overhead}-byte \
                         encryption overhead",
                        entry.compressed_size
                    ),
                )
            })?;

        // Read encrypted data (bounded against the real stream length).
        let encrypted_data = Self::read_bounded(&mut self.reader, encrypted_data_len)?;

        // Read authentication code
        let mut auth_code = [0u8; WINZIP_AUTH_CODE_LEN];
        self.reader.read_exact(&mut auth_code)?;

        // Update HMAC with encrypted data and verify
        decryptor.update_hmac(&encrypted_data);
        if !decryptor.verify(&auth_code) {
            return Err(OxiArcError::invalid_header(
                "HMAC authentication failed - data may be corrupted",
            ));
        }

        // Decrypt
        let mut decrypted = encrypted_data;
        decryptor.decrypt(&mut decrypted);

        // Decompress based on actual compression method (stored in AES extra field)
        let decompressed = match aes_info.compression_method {
            0 => Self::decode(&CoreMethod::Stored, decrypted, entry.size, limit)?,
            8 => Self::decode(&CoreMethod::Deflate, decrypted, entry.size, limit)?,
            _ => {
                return Err(OxiArcError::unsupported_method(format!(
                    "Compression method {} in AES-encrypted entry",
                    aes_info.compression_method
                )));
            }
        };

        // Verify CRC. Per the WinZip AES spec, AE-2 (vendor version 2)
        // stores 0 in the CRC-32 field — integrity comes from the HMAC
        // verified above — so the CRC check only applies to AE-1 entries
        // (which store the real plaintext CRC). Legacy oxiarc archives
        // tagged AE-2 with a real CRC are still accepted: the HMAC has
        // already authenticated the payload.
        if aes_info.version != 2 {
            if let Some(expected_crc) = entry.crc32 {
                if expected_crc != 0 {
                    let actual_crc = Crc32::compute(&decompressed);
                    if actual_crc != expected_crc {
                        return Err(OxiArcError::crc_mismatch(expected_crc, actual_crc));
                    }
                }
            }
        }

        Ok(decompressed)
    }

    /// Extract an encrypted entry, auto-detecting the encryption type.
    ///
    /// This method automatically detects whether the entry uses traditional
    /// PKWARE encryption or AES encryption and uses the appropriate method.
    ///
    /// # Arguments
    ///
    /// * `entry` - The entry to extract.
    /// * `password` - The password for decryption.
    ///
    /// # Returns
    ///
    /// The decrypted and decompressed data.
    pub fn extract_encrypted(&mut self, entry: &Entry, password: &[u8]) -> Result<Vec<u8>> {
        if Self::get_aes_encryption_info(entry).is_some() {
            self.extract_with_password_aes(entry, password)
        } else if Self::is_encrypted(entry) {
            self.extract_with_password(entry, password)
        } else {
            // Not encrypted, use normal extraction
            self.extract(entry)
        }
    }

    /// [`ZipReader::extract_encrypted`] with the output bound of
    /// [`ZipReader::extract_limited`].
    pub fn extract_encrypted_limited(
        &mut self,
        entry: &Entry,
        password: &[u8],
        max_output: u64,
    ) -> Result<Vec<u8>> {
        if Self::get_aes_encryption_info(entry).is_some() {
            self.extract_aes(entry, password, Some(max_output))
        } else {
            self.extract_zip_crypto(entry, password, Some(max_output))
        }
    }

    /// Whether the entry at `index` needs a password, going by its flags or
    /// its AES method number.
    pub fn needs_password(&self, index: usize) -> bool {
        self.records
            .get(index)
            .is_some_and(|r| r.is_encrypted() || r.method == METHOD_AES_ENCRYPTED)
    }
}
