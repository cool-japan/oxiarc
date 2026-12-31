//! Per-entry ZIP metadata that the format-agnostic [`Entry`] cannot carry:
//! the originating host, both attribute words, raw name and comment bytes,
//! the on-disk extra field and every recorded timestamp.
//!
//! [`Entry`]: oxiarc_core::Entry

use super::types::{
    FLAG_EFS, ZIP64_EXTRA_FIELD_ID, dos_date_time_from_unix_secs, dos_date_time_to_system_time,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// `S_IFMT`: the file-type bits of a Unix mode.
pub(crate) const S_IFMT: u32 = 0o170_000;
/// `S_IFLNK`: symbolic link.
pub(crate) const S_IFLNK: u32 = 0o120_000;
/// `S_IFREG`: regular file.
pub(crate) const S_IFREG: u32 = 0o100_000;
/// `S_IFDIR`: directory.
pub(crate) const S_IFDIR: u32 = 0o040_000;

/// Info-ZIP extended timestamp ("UT") extra-field ID.
pub(crate) const EXTENDED_TIMESTAMP_ID: u16 = 0x5455;
/// NTFS timestamps extra-field ID.
pub(crate) const NTFS_EXTRA_ID: u16 = 0x000A;

/// Seconds between 1601-01-01 (the NTFS epoch) and 1970-01-01.
const NTFS_EPOCH_OFFSET_SECS: u64 = 11_644_473_600;

/// An MS-DOS date and time, as stored in every ZIP header.
///
/// ZIP does not say which time zone it is in. By convention it is the local
/// time of the machine that wrote the archive, so turning it into an instant
/// needs a time zone the caller has to supply; [`DosDateTime::fields`] gives
/// the wall-clock values to do that with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DosDateTime {
    /// The DOS date word.
    pub date: u16,
    /// The DOS time word (two-second resolution).
    pub time: u16,
}

impl DosDateTime {
    /// 1980-01-01 00:00:00, the earliest representable value.
    pub const EPOCH: Self = Self {
        date: (1 << 5) | 1,
        time: 0,
    };

    /// Build from wall-clock values. Years outside 1980..=2107 are clamped
    /// to the first or last representable moment, other fields into range.
    ///
    /// ```
    /// use oxiarc_archive::zip::DosDateTime;
    /// let t = DosDateTime::from_fields(2026, 7, 1, 12, 34, 57);
    /// assert_eq!(t.fields(), (2026, 7, 1, 12, 34, 56));
    /// assert_eq!(DosDateTime::from_fields(1970, 1, 1, 0, 0, 0), DosDateTime::EPOCH);
    /// ```
    pub fn from_fields(year: i32, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Self {
        if year < 1980 {
            return Self::EPOCH;
        }
        if year > 2107 {
            return Self {
                date: (127 << 9) | (12 << 5) | 31,
                time: (23 << 11) | (59 << 5) | 29,
            };
        }
        let year_bits = u16::try_from(year - 1980).unwrap_or(0);
        Self {
            date: (year_bits << 9)
                | (u16::from(month.clamp(1, 12)) << 5)
                | u16::from(day.clamp(1, 31)),
            time: (u16::from(hour.min(23)) << 11)
                | (u16::from(minute.min(59)) << 5)
                | u16::from(second.min(59) / 2),
        }
    }

    /// The wall-clock values `(year, month, day, hour, minute, second)`,
    /// with malformed fields clamped into range.
    pub fn fields(self) -> (i32, u8, u8, u8, u8, u8) {
        (
            i32::from((self.date >> 9) & 0x7F) + 1980,
            ((self.date >> 5) & 0x0F).clamp(1, 12) as u8,
            (self.date & 0x1F).clamp(1, 31) as u8,
            ((self.time >> 11) & 0x1F).min(23) as u8,
            ((self.time >> 5) & 0x3F).min(59) as u8,
            ((self.time & 0x1F) * 2).min(59) as u8,
        )
    }

    /// Interpret the value as UTC.
    pub fn to_system_time_utc(self) -> SystemTime {
        dos_date_time_to_system_time(self.date, self.time)
    }

    /// The UTC wall-clock time `secs` seconds after the Unix epoch.
    pub fn from_unix_secs_utc(secs: u64) -> Self {
        let (time, date) = dos_date_time_from_unix_secs(secs);
        Self { date, time }
    }
}

/// Everything the central directory records about one entry.
///
/// Obtained from [`ZipReader::record`]; index-aligned with
/// [`ZipReader::entries`].
///
/// [`ZipReader::record`]: super::ZipReader::record
/// [`ZipReader::entries`]: super::ZipReader::entries
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ZipEntryRecord {
    /// Entry name exactly as stored.
    pub name: Vec<u8>,
    /// Version made by: host system in the high byte.
    pub version_made_by: u16,
    /// Version needed to extract.
    pub version_needed: u16,
    /// General-purpose bit flags.
    pub flags: u16,
    /// Compression method number as stored (99 for WinZip AES).
    pub method: u16,
    /// DOS modification time.
    pub dos_time: DosDateTime,
    /// CRC-32 of the uncompressed data.
    pub crc32: u32,
    /// Compressed size, Zip64 resolved.
    pub compressed_size: u64,
    /// Uncompressed size, Zip64 resolved.
    pub uncompressed_size: u64,
    /// Internal attributes.
    pub internal_attributes: u16,
    /// External attributes.
    pub external_attributes: u32,
    /// Central-directory extra field exactly as stored.
    pub extra: Vec<u8>,
    /// Entry comment exactly as stored.
    pub comment: Vec<u8>,
    /// Absolute position of the entry's local header in the file.
    pub local_header_offset: u64,
}

impl ZipEntryRecord {
    /// Host system the entry was made on: 0 MS-DOS, 3 Unix, 10 NTFS,
    /// 19 macOS, and so on.
    pub fn host_system(&self) -> u8 {
        (self.version_made_by >> 8) as u8
    }

    /// Whether the host stores a Unix mode in the external attributes.
    pub fn is_unix_host(&self) -> bool {
        matches!(self.host_system(), 3 | 19)
    }

    /// The full Unix mode (type and permission bits), when the host records
    /// one. A stored value of zero means "not recorded".
    pub fn unix_mode(&self) -> Option<u32> {
        let mode = self.external_attributes >> 16;
        (self.is_unix_host() && mode != 0).then_some(mode)
    }

    /// Whether the entry is a symbolic link.
    pub fn is_symlink(&self) -> bool {
        self.unix_mode().is_some_and(|m| m & S_IFMT == S_IFLNK)
    }

    /// Whether the entry is encrypted (general-purpose bit 0).
    pub fn is_encrypted(&self) -> bool {
        self.flags & 1 != 0
    }

    /// Whether name and comment are flagged as UTF-8.
    pub fn is_utf8(&self) -> bool {
        self.flags & FLAG_EFS != 0
    }

    /// The modification instant, when the entry records one in UTC: the
    /// extended timestamp (`0x5455`) if present, else the NTFS field
    /// (`0x000A`). `None` means only [`ZipEntryRecord::dos_time`] is known,
    /// whose time zone the archive does not state.
    pub fn utc_modified(&self) -> Option<SystemTime> {
        utc_modified(&self.extra)
    }
}

/// Iterate over the well-formed `(id, payload)` records of an extra field.
pub(crate) fn extra_records(extra: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    let mut rest = extra;
    std::iter::from_fn(move || {
        let head = rest.get(..4)?;
        let id = u16::from_le_bytes([head[0], head[1]]);
        let size = usize::from(u16::from_le_bytes([head[2], head[3]]));
        let payload = rest.get(4..4 + size)?;
        rest = &rest[4 + size..];
        Some((id, payload))
    })
}

fn utc_modified(extra: &[u8]) -> Option<SystemTime> {
    let mut ntfs = None;
    for (id, data) in extra_records(extra) {
        match id {
            EXTENDED_TIMESTAMP_ID if data.len() >= 5 && data[0] & 1 != 0 => {
                let secs = i32::from_le_bytes([data[1], data[2], data[3], data[4]]);
                let magnitude = Duration::from_secs(u64::from(secs.unsigned_abs()));
                return if secs >= 0 {
                    UNIX_EPOCH.checked_add(magnitude)
                } else {
                    UNIX_EPOCH.checked_sub(magnitude)
                };
            }
            NTFS_EXTRA_ID if ntfs.is_none() => {
                // Four reserved bytes, then attribute records of the same
                // shape as extra-field records; attribute 1 holds mtime,
                // atime and ctime in 100 ns units since 1601.
                ntfs = data
                    .get(4..)
                    .and_then(|attrs| extra_records(attrs).find(|(tag, _)| *tag == 1))
                    .and_then(|(_, times)| times.get(..8))
                    .and_then(|raw| <[u8; 8]>::try_from(raw).ok())
                    .map(u64::from_le_bytes)
                    .filter(|ticks| *ticks != 0)
                    .and_then(ntfs_to_system_time);
            }
            _ => {}
        }
    }
    ntfs
}

fn ntfs_to_system_time(ticks: u64) -> Option<SystemTime> {
    let since_1601 = Duration::new(ticks / 10_000_000, (ticks % 10_000_000) as u32 * 100);
    let offset = Duration::from_secs(NTFS_EPOCH_OFFSET_SECS);
    match since_1601.checked_sub(offset) {
        Some(after) => UNIX_EPOCH.checked_add(after),
        None => UNIX_EPOCH.checked_sub(offset - since_1601),
    }
}

/// Copy an extra field without the records whose ID `drop` selects. Bytes
/// that do not form a record are kept, so nothing unknown is lost.
pub(crate) fn filter_extra(extra: &[u8], drop: impl Fn(u16) -> bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(extra.len());
    let mut pos = 0;
    for (id, payload) in extra_records(extra) {
        let end = pos + 4 + payload.len();
        if !drop(id) {
            out.extend_from_slice(&extra[pos..end]);
        }
        pos = end;
    }
    out.extend_from_slice(&extra[pos..]);
    out
}

/// Extra fields that must be rebuilt rather than copied when an entry is
/// rewritten: Zip64 sizes depend on where the entry lands.
pub(crate) fn strip_zip64(extra: &[u8]) -> Vec<u8> {
    filter_extra(extra, |id| id == ZIP64_EXTRA_FIELD_ID)
}

/// Build an extended-timestamp record holding just the modification time.
/// `None` when the instant does not fit the field's signed 32 bits.
pub(crate) fn extended_timestamp(unix_secs: i64) -> Option<[u8; 9]> {
    let secs = i32::try_from(unix_secs).ok()?.to_le_bytes();
    let id = EXTENDED_TIMESTAMP_ID.to_le_bytes();
    Some([id[0], id[1], 5, 0, 1, secs[0], secs[1], secs[2], secs[3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_timestamp_wins_over_ntfs() {
        let mut extra = Vec::new();
        extra.extend_from_slice(&NTFS_EXTRA_ID.to_le_bytes());
        extra.extend_from_slice(&32u16.to_le_bytes());
        extra.extend_from_slice(&[0; 4]);
        extra.extend_from_slice(&1u16.to_le_bytes());
        extra.extend_from_slice(&24u16.to_le_bytes());
        let ticks = (NTFS_EPOCH_OFFSET_SECS + 1_000) * 10_000_000;
        for _ in 0..3 {
            extra.extend_from_slice(&ticks.to_le_bytes());
        }
        assert_eq!(
            utc_modified(&extra),
            Some(UNIX_EPOCH + Duration::from_secs(1_000))
        );
        extra.extend_from_slice(&extended_timestamp(2_000).expect("fits"));
        assert_eq!(
            utc_modified(&extra),
            Some(UNIX_EPOCH + Duration::from_secs(2_000))
        );
    }

    #[test]
    fn negative_extended_timestamp_is_before_1970() {
        let extra = extended_timestamp(-86_400).expect("fits");
        assert_eq!(
            utc_modified(&extra),
            Some(UNIX_EPOCH - Duration::from_secs(86_400))
        );
        assert_eq!(extended_timestamp(i64::from(i32::MAX) + 1), None);
    }

    #[test]
    fn filter_extra_keeps_malformed_tail() {
        let mut extra = vec![1, 0, 2, 0, 9, 9, 7, 7, 1, 0, 5];
        extra.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 1]);
        assert_eq!(
            strip_zip64(&extra),
            vec![7, 7, 1, 0, 5, 0xFF, 0xFF, 0xFF, 0xFF, 1]
        );
    }
}
