/// Parse a human-readable byte size string into a raw `u64` byte count.
///
/// Accepted formats: `"100"`, `"100k"` / `"100K"` (×1 000), `"100m"` / `"100M"` (×1 000 000),
/// `"100g"` / `"100G"` (×1 000 000 000).  The suffixes use decimal (SI) multipliers, not
/// binary (KiB/MiB/GiB).
///
/// # Errors
/// Returns `Err(String)` with a human-readable message when the input cannot be parsed.
pub fn parse_byte_size(s: &str) -> Result<u64, String> {
    let s = s.trim();
    let (num_str, mult) = if let Some(rest) = s.strip_suffix(['k', 'K']) {
        (rest, 1_000u64)
    } else if let Some(rest) = s.strip_suffix(['m', 'M']) {
        (rest, 1_000_000u64)
    } else if let Some(rest) = s.strip_suffix(['g', 'G']) {
        (rest, 1_000_000_000u64)
    } else {
        (s, 1u64)
    };
    let value = num_str
        .parse::<u64>()
        .map_err(|_| format!("invalid byte size: '{s}'"))?;
    // `n * mult` overflows for anything past ~18 exabytes: in a debug build
    // that is a panic, in a release build a silently wrapped (and therefore
    // far too small) limit. Both are wrong; say so instead.
    value
        .checked_mul(mult)
        .ok_or_else(|| format!("byte size out of range: '{s}'"))
}
use crate::image_probe::ImageKind;
use indicatif::{ProgressBar, ProgressStyle};
use std::io::Read;

/// How many leading bytes [`crate::image_probe::sniff`] can possibly need.
///
/// The longest magic it inspects is PNG's 8-byte signature (JPEG needs 3,
/// TIFF 4), so a fixed, tiny prefix answers "is this an image?" exactly as
/// well as the whole file would — and, unlike a `read_to_end`, it cannot be
/// turned into an unbounded allocation by pointing the CLI at a huge file.
const IMAGE_MAGIC_PREFIX: usize = 16;

/// Read up to [`IMAGE_MAGIC_PREFIX`] bytes from the start of `reader` and
/// ask [`crate::image_probe::sniff`] what they look like.
///
/// Rewinds `reader` to offset 0 first and leaves it positioned just past
/// whatever was read; every caller either rewinds again or drops the reader
/// immediately. Any I/O error degrades to `None` rather than let a
/// diagnostics helper become the reported error.
///
/// See `image_probe`'s module docs for why images are recognised here at
/// all, rather than through `oxiarc_archive::ArchiveFormat`.
pub fn sniff_image_kind<R: Read + std::io::Seek>(reader: &mut R) -> Option<ImageKind> {
    if reader.seek(std::io::SeekFrom::Start(0)).is_err() {
        return None;
    }
    let mut prefix = [0u8; IMAGE_MAGIC_PREFIX];
    let mut filled = 0usize;
    while filled < prefix.len() {
        match reader.read(&mut prefix[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    crate::image_probe::sniff(&prefix[..filled])
}

/// A short, clarifying suffix for an "unsupported/unrecognized archive
/// format" error: empty for anything that is not a recognised image, or a
/// note telling the user what the input actually is when it is one.
///
/// Every subcommand except `detect`/`info` still cannot act on a PNG/JPEG/
/// TIFF file — none of them are archives — but "unrecognized format" alone
/// reads as "this tool doesn't know what this file is" when the real
/// situation is "this tool knows exactly what this is, and it isn't an
/// archive". Rewinds `reader` to the start and reads at most
/// [`IMAGE_MAGIC_PREFIX`] bytes (never the whole input); on any I/O error
/// this degrades to an empty string rather than let a diagnostics helper
/// itself become the reported error.
///
/// See `image_probe`'s module docs for why images are recognised here at
/// all, rather than through `oxiarc_archive::ArchiveFormat`.
pub fn image_format_hint<R: Read + std::io::Seek>(reader: &mut R) -> String {
    match sniff_image_kind(reader) {
        Some(kind) => format!(
            " (this looks like a {}, not an archive — try `oxiarc info` or `oxiarc detect` instead)",
            kind.label()
        ),
        None => String::new(),
    }
}

/// A seekable byte source: either a file on disk or an in-memory buffer read
/// from standard input. Used by the read-only commands (`list`, `test`,
/// `info`, `detect`) so they can accept `-` as a stand-in for stdin, mirroring
/// what `extract`/`create` already do for their streams.
pub trait ReadSeek: Read + std::io::Seek {}
impl<T: Read + std::io::Seek> ReadSeek for T {}

/// Human-facing display name for an archive source (`<stdin>` for `-`).
pub fn input_display_name(path: &str) -> String {
    if path == "-" {
        "<stdin>".to_string()
    } else {
        path.to_string()
    }
}

/// Extract the Unix permission bits (masked to `0o7777`) from `metadata`.
///
/// On non-Unix platforms there is no meaningful mode, so a sane default is
/// returned for files (`0o644`) and directories (`0o755`).
#[cfg(unix)]
pub fn unix_mode(metadata: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt;
    metadata.mode() & 0o7777
}

#[cfg(not(unix))]
pub fn unix_mode(metadata: &std::fs::Metadata) -> u32 {
    if metadata.is_dir() { 0o755 } else { 0o644 }
}

pub fn create_progress_bar(len: u64, enable: bool) -> ProgressBar {
    if !enable {
        return ProgressBar::hidden();
    }

    let pb = ProgressBar::new(len);
    // Degrade gracefully to the plain default bar if a future template edit
    // introduces a parse error, rather than panicking (no-panic policy).
    let style = ProgressStyle::default_bar()
        .template("[{elapsed_precise}] [{bar:40.cyan/blue}] {pos}/{len} {msg}")
        .map(|s| s.progress_chars("█▓▒░ "))
        .unwrap_or_else(|_| ProgressStyle::default_bar());
    pb.set_style(style);
    pb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_byte_size_plain() {
        assert_eq!(parse_byte_size("100").unwrap(), 100);
        assert_eq!(parse_byte_size("0").unwrap(), 0);
        assert_eq!(parse_byte_size("1048576").unwrap(), 1_048_576);
    }

    #[test]
    fn test_parse_byte_size_kilo() {
        assert_eq!(parse_byte_size("100K").unwrap(), 100_000);
        assert_eq!(parse_byte_size("100k").unwrap(), 100_000);
        assert_eq!(parse_byte_size("1K").unwrap(), 1_000);
    }

    #[test]
    fn test_parse_byte_size_mega() {
        assert_eq!(parse_byte_size("100M").unwrap(), 100_000_000);
        assert_eq!(parse_byte_size("100m").unwrap(), 100_000_000);
        assert_eq!(parse_byte_size("1M").unwrap(), 1_000_000);
    }

    #[test]
    fn test_parse_byte_size_giga() {
        assert_eq!(parse_byte_size("1G").unwrap(), 1_000_000_000);
        assert_eq!(parse_byte_size("1g").unwrap(), 1_000_000_000);
    }

    #[test]
    fn test_parse_byte_size_error() {
        assert!(parse_byte_size("garbage").is_err());
        assert!(parse_byte_size("").is_err());
        assert!(parse_byte_size("-1").is_err());
        assert!(parse_byte_size("1.5M").is_err());
    }

    #[test]
    fn test_parse_byte_size_whitespace() {
        assert_eq!(parse_byte_size("  100M  ").unwrap(), 100_000_000);
    }

    #[test]
    fn test_parse_byte_size_rejects_overflow() {
        // `18446744073709551g` parses as a `u64` and only overflows on the
        // multiply: a debug build used to panic here and a release build
        // used to wrap to a nonsensically small limit.
        assert!(parse_byte_size("18446744073709551g").is_err());
        assert!(parse_byte_size("18446744073709551615k").is_err());
        assert_eq!(parse_byte_size("18446744073709551615").unwrap(), u64::MAX);
    }

    /// `image_format_hint` exists purely to phrase an error better; it must
    /// never buffer the whole input to do it. A 4 MiB blob whose first bytes
    /// are a PNG signature must be answered after a single short read.
    #[test]
    fn image_format_hint_reads_only_a_short_prefix() {
        let mut blob = b"\x89PNG\r\n\x1a\n".to_vec();
        blob.resize(4 << 20, 0x5A);
        let mut cursor = std::io::Cursor::new(blob);

        let hint = image_format_hint(&mut cursor);
        assert!(hint.contains("PNG image"), "hint: {hint}");
        assert!(
            cursor.position() <= IMAGE_MAGIC_PREFIX as u64,
            "image_format_hint consumed {} bytes; it must stop after {IMAGE_MAGIC_PREFIX}",
            cursor.position()
        );

        // And a non-image blob of the same size costs the same short read
        // and produces no hint at all.
        let mut other = std::io::Cursor::new(vec![0x00u8; 4 << 20]);
        assert_eq!(image_format_hint(&mut other), "");
        assert!(other.position() <= IMAGE_MAGIC_PREFIX as u64);
    }

    /// A source shorter than the prefix, and an empty one, must both be
    /// answered without error.
    #[test]
    fn sniff_image_kind_handles_short_sources() {
        let mut empty = std::io::Cursor::new(Vec::new());
        assert_eq!(sniff_image_kind(&mut empty), None);

        let mut three = std::io::Cursor::new(vec![0xFF, 0xD8, 0xFF]);
        assert_eq!(sniff_image_kind(&mut three), Some(ImageKind::Jpeg));

        let mut two = std::io::Cursor::new(vec![0xFF, 0xD8]);
        assert_eq!(sniff_image_kind(&mut two), None);
    }

    /// A `Read` that only ever hands back one byte at a time (and throws an
    /// `Interrupted` in between) must still fill the prefix: a magic split
    /// across short reads is exactly what a pipe does.
    #[test]
    fn sniff_image_kind_survives_one_byte_reads() {
        struct Dribble {
            data: Vec<u8>,
            pos: usize,
            interrupt_next: bool,
        }
        impl Read for Dribble {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.interrupt_next {
                    self.interrupt_next = false;
                    return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
                }
                self.interrupt_next = true;
                if self.pos >= self.data.len() || buf.is_empty() {
                    return Ok(0);
                }
                buf[0] = self.data[self.pos];
                self.pos += 1;
                Ok(1)
            }
        }
        impl std::io::Seek for Dribble {
            fn seek(&mut self, _: std::io::SeekFrom) -> std::io::Result<u64> {
                self.pos = 0;
                self.interrupt_next = false;
                Ok(0)
            }
        }

        let mut dribble = Dribble {
            data: b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec(),
            pos: 0,
            interrupt_next: false,
        };
        assert_eq!(sniff_image_kind(&mut dribble), Some(ImageKind::Png));
    }
}
