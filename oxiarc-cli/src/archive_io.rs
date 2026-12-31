//! Opening and reading archives of every format through one interface.
//!
//! All commands that read archives go through [`Archive`], so format
//! detection, compressed TARs, passwords and limits behave the same
//! everywhere.

use crate::codec::{Codec, TAR_BLOCK, is_tar_block};
use crate::error::{CliError, CliResult};
use crate::limits::{Allowance, Budget, Limits};
use crate::output::Out;
use crate::pack::OutputFormat;
use crate::style::Styler;
use crate::timeutil;
use crate::utils::{ReadSeek, image_format_hint, input_display_name};
use crate::windows::sanitize_relative_path;
use oxiarc_archive::zip::ZipEntryRecord;
use oxiarc_archive::{
    ArchiveFormat, CabReader, IsoReader, LenientWarning, LzhReader, SevenZReader, TarHeader,
    TarReader, ZipReader,
};
use oxiarc_core::{Entry, EntryType};
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;

/// Where the bytes of an archive come from.
pub type Source = Box<dyn ReadSeek>;

/// xz is unpacked in one go before its contents can be examined, so with a
/// per-entry limit alone an overall bound is needed. This one leaves room
/// for ordinary archives of many small files.
const XZ_CONTAINER_BOUND: u64 = 256 * 1024 * 1024;

/// How to open an archive.
#[derive(Default)]
pub struct OpenOptions {
    /// `--format`: overrides detection.
    pub format: Option<OutputFormat>,
    /// Continue past damage where the reader can, collecting warnings.
    pub lenient: bool,
    /// `--password`.
    pub password: Option<String>,
    /// The limits to keep to.
    pub limits: Limits,
    /// Treat a compressed TAR as the single stream it is outside.
    pub outer_only: bool,
}

/// One entry with everything the commands need to know about it.
#[derive(Debug, Clone)]
pub struct Item {
    /// Name, sizes, type and so on. `modified` and `link_target` are final:
    /// time zones and link conventions of the format are resolved.
    pub entry: Entry,
    /// Unix permission bits, if recorded.
    pub mode: Option<u32>,
    /// Whether a password is needed to read it.
    pub encrypted: bool,
}

impl Item {
    fn new(entry: Entry) -> Self {
        Self {
            entry,
            mode: None,
            encrypted: false,
        }
    }

    pub fn name(&self) -> &str {
        &self.entry.name
    }

    pub fn is_dir(&self) -> bool {
        self.entry.is_dir()
    }

    pub fn is_file(&self) -> bool {
        self.entry.is_file()
    }

    /// Target of a symbolic or hard link.
    pub fn link_target(&self) -> Option<String> {
        self.entry
            .link_target
            .as_ref()
            .map(|t| t.to_string_lossy().into_owned())
    }

    /// `file`, `dir`, `symlink`, `hardlink` or `other`.
    pub fn type_name(&self) -> &'static str {
        match self.entry.entry_type {
            EntryType::File => "file",
            EntryType::Directory => "dir",
            EntryType::Symlink => "symlink",
            EntryType::Hardlink => "hardlink",
            _ => "other",
        }
    }
}

/// A lone compressed stream.
pub struct Stream {
    pub codec: Codec,
    pub source: Source,
}

/// The format-specific reader behind an [`Archive`].
pub enum Reader {
    Zip(ZipReader<Source>),
    Tar(TarReader<Source>),
    Lzh(LzhReader<Source>),
    SevenZip(SevenZReader<Source>),
    Cab(CabReader<Source>),
    Iso(IsoReader<Source>),
    Stream(Stream),
}

/// An opened archive.
pub struct Archive {
    /// Name for messages.
    pub display: String,
    /// The format of the entries: TAR for a compressed TAR.
    pub format: ArchiveFormat,
    /// The compression around a TAR.
    pub outer: Option<Codec>,
    pub items: Vec<Item>,
    pub reader: Reader,
    /// Size of the archive as given.
    pub size: u64,
    budget: Budget,
    password: Option<Vec<u8>>,
}

/// Open the file or standard input as a seekable source.
pub fn open_source(path: &str) -> CliResult<Source> {
    if path == "-" {
        let mut data = Vec::new();
        io::stdin()
            .read_to_end(&mut data)
            .map_err(|e| CliError::io(format!("<stdin>: {e}")))?;
        return Ok(Box::new(Cursor::new(data)));
    }
    let path = Path::new(path);
    let file = std::fs::File::open(path).map_err(|e| CliError::file(path, &e))?;
    let meta = file.metadata().map_err(|e| CliError::file(path, &e))?;
    if meta.is_dir() {
        return Err(CliError::io(format!("{}: is a directory", path.display())));
    }
    if meta.is_file() {
        return Ok(Box::new(BufReader::new(file)));
    }
    // A named pipe or `<(command)`: not seekable.
    let mut data = Vec::new();
    BufReader::new(file)
        .read_to_end(&mut data)
        .map_err(|e| CliError::file(path, &e))?;
    Ok(Box::new(Cursor::new(data)))
}

fn format_of(output: OutputFormat) -> ArchiveFormat {
    match output {
        OutputFormat::Zip => ArchiveFormat::Zip,
        OutputFormat::Tar => ArchiveFormat::Tar,
        OutputFormat::Lzh => ArchiveFormat::Lzh,
        OutputFormat::Stream(codec) | OutputFormat::TarIn(codec) => codec.archive_format(),
    }
}

/// Rewind `source` and tell its format.
pub fn detect(source: &mut Source, path: &str) -> CliResult<ArchiveFormat> {
    source.seek(SeekFrom::Start(0))?;
    // The extension decides for formats without a signature (raw Brotli and
    // raw Snappy); standard input has none.
    let (format, _) = ArchiveFormat::detect_with_path(source, path)?;
    source.seek(SeekFrom::Start(0))?;
    Ok(format)
}

/// Whether the stream in `source` holds a TAR. Leaves `source` rewound.
pub fn holds_tar(source: &mut Source, codec: Codec, path: &str) -> CliResult<bool> {
    source.seek(SeekFrom::Start(0))?;
    // Damage is reported when the stream is actually unpacked.
    let block = codec.peek(&mut *source).unwrap_or_default();
    source.seek(SeekFrom::Start(0))?;
    // An empty TAR is all zeros; only the name can tell that it is one.
    Ok(is_tar_block(&block)
        || (block.len() == TAR_BLOCK
            && block.iter().all(|&b| b == 0)
            && Codec::of_compressed_tar(path).is_some()))
}

/// Applies limits to a TAR while it is being unpacked, from the headers as
/// they go by, so that an oversized entry stops the unpacking at its header.
struct TarWatch {
    limits: Limits,
    /// Offset of the next header.
    next: u64,
    /// Bytes seen.
    seen: u64,
    header: Vec<u8>,
    entries: usize,
    /// The end-of-archive mark went by.
    ended: bool,
    /// Something that is no header went by; the TAR reader will say so.
    lost: bool,
}

impl TarWatch {
    fn new(limits: Limits) -> Self {
        Self {
            limits,
            next: 0,
            seen: 0,
            header: Vec::with_capacity(TAR_BLOCK),
            entries: 0,
            ended: false,
            lost: false,
        }
    }

    fn see(&mut self, mut chunk: &[u8]) -> CliResult<()> {
        while !chunk.is_empty() && !self.ended {
            if self.lost {
                self.seen += chunk.len() as u64;
                let size = self.seen - self.next;
                return match self.limits.entry_bytes() {
                    Some(limit) if size > limit => {
                        Err(Limits::entry_too_large("damaged TAR", limit))
                    }
                    _ => Ok(()),
                };
            }
            let skip = usize::try_from(self.next.saturating_sub(self.seen))
                .unwrap_or(usize::MAX)
                .min(chunk.len());
            self.seen += skip as u64;
            chunk = &chunk[skip..];
            let take = (TAR_BLOCK - self.header.len()).min(chunk.len());
            self.header.extend_from_slice(&chunk[..take]);
            self.seen += take as u64;
            chunk = &chunk[take..];
            if self.header.len() == TAR_BLOCK {
                self.header_seen()?;
                self.header.clear();
            }
        }
        Ok(())
    }

    fn header_seen(&mut self) -> CliResult<()> {
        let Ok(block) = <&[u8; TAR_BLOCK]>::try_from(self.header.as_slice()) else {
            return Ok(());
        };
        if block.iter().all(|&b| b == 0) {
            self.ended = true;
            return Ok(());
        }
        let header = match TarHeader::from_block(block) {
            Ok(Some(header)) => header,
            _ => {
                self.lost = true;
                return Ok(());
            }
        };
        if let Some(limit) = self.limits.entry_bytes() {
            if header.size > limit {
                return Err(Limits::entry_too_large(&header.name, limit));
            }
        }
        if !matches!(header.typeflag, b'x' | b'g' | b'L' | b'K') {
            self.entries += 1;
            self.limits.check_entries(self.entries)?;
        }
        // Links and directories have no data whatever their size says, but
        // assuming that they do merely makes the watch lose its place.
        let data = if matches!(header.typeflag, b'1'..=b'6') {
            0
        } else {
            header.size
        };
        let padded = data.saturating_add(TAR_BLOCK as u64 - 1) / TAR_BLOCK as u64;
        self.next = self
            .seen
            .saturating_add(padded.saturating_mul(TAR_BLOCK as u64));
        Ok(())
    }
}

/// Unpack the TAR inside a compressed TAR.
fn unpack_tar(
    codec: Codec,
    source: Source,
    size: u64,
    name: &str,
    budget: &Budget,
    limits: Limits,
) -> CliResult<Vec<u8>> {
    let mut allowance = budget.container(size);
    if codec == Codec::Xz {
        if let Some(limit) = limits.entry_bytes() {
            allowance = allowance.capped(limit.max(XZ_CONTAINER_BOUND), limit);
        }
    }
    let mut watch = TarWatch::new(limits);
    let mut data = Vec::new();
    codec.decode_to(source, name, allowance, |chunk| {
        // What follows the end mark is still decoded, for its checksums,
        // but not kept.
        if !watch.ended {
            watch.see(chunk)?;
            data.extend_from_slice(chunk);
        }
        Ok(())
    })?;
    Ok(data)
}

impl Archive {
    pub fn open(path: &str, options: OpenOptions, out: &Out) -> CliResult<Self> {
        options.limits.check_depth()?;
        let source = open_source(path)?;
        let display = input_display_name(path);
        Self::from_source(source, path, options, out).map_err(|e| {
            if e.message().is_some_and(|m| m.contains(&display)) {
                e
            } else {
                e.context(&display)
            }
        })
    }

    pub fn from_source(
        mut source: Source,
        path: &str,
        options: OpenOptions,
        out: &Out,
    ) -> CliResult<Self> {
        let display = input_display_name(path);
        let size = source.seek(SeekFrom::End(0))?;
        let mut format = match options.format {
            Some(hint) => format_of(hint),
            None => detect(&mut source, path)?,
        };
        source.seek(SeekFrom::Start(0))?;

        let budget = Budget::new(options.limits);
        let mut outer = None;
        if let Some(codec) = Codec::from_archive_format(format) {
            if !options.outer_only && holds_tar(&mut source, codec, path)? {
                let tar = unpack_tar(codec, source, size, &display, &budget, options.limits)?;
                source = Box::new(Cursor::new(tar));
                format = ArchiveFormat::Tar;
                outer = Some(codec);
            }
        }

        let lenient = options.lenient;
        let (reader, items) = match format {
            ArchiveFormat::Zip => {
                let zip = ZipReader::new(source)?.lenient(lenient);
                let extra = zip.base_offset();
                if extra != 0 {
                    out.warn(format_args!(
                        "{display}: {extra} extra bytes in front of the ZIP archive"
                    ));
                }
                let items = zip_items(&zip);
                (Reader::Zip(zip), items)
            }
            ArchiveFormat::Tar => {
                let tar = if lenient {
                    TarReader::new_lenient(source)?
                } else {
                    TarReader::new(source)?
                };
                let items = tar.entries().iter().cloned().map(tar_item).collect();
                (Reader::Tar(tar), items)
            }
            ArchiveFormat::Lzh => {
                let lzh = LzhReader::new(source)?.lenient(lenient);
                let items = lzh.entries().into_iter().map(Item::new).collect();
                (Reader::Lzh(lzh), items)
            }
            ArchiveFormat::SevenZip => {
                let sevenz = SevenZReader::new(source)?;
                let items = sevenz.sevenz_entries().iter().map(sevenz_item).collect();
                (Reader::SevenZip(sevenz), items)
            }
            ArchiveFormat::Cab => {
                let cab = CabReader::new(source)?;
                let items = cab.entries().iter().cloned().map(Item::new).collect();
                (Reader::Cab(cab), items)
            }
            ArchiveFormat::Iso9660 => {
                let iso = IsoReader::new(source)?;
                let items = iso
                    .entries()
                    .iter()
                    .map(|e| {
                        let mut entry = Entry::file(e.name.clone(), e.size);
                        if e.is_dir {
                            entry.entry_type = EntryType::Directory;
                        }
                        entry.compressed_size = e.size;
                        Item::new(entry)
                    })
                    .collect();
                (Reader::Iso(iso), items)
            }
            other => {
                let Some(codec) = Codec::from_archive_format(other) else {
                    let hint = image_format_hint(&mut source);
                    return Err(unrecognized(path, other, &hint));
                };
                let name = stream_name(&mut source, codec, path);
                let mut entry = Entry::file(name, 0);
                entry.compressed_size = size;
                let stream = Stream { codec, source };
                (Reader::Stream(stream), vec![Item::new(entry)])
            }
        };
        options
            .limits
            .check_entries(items.len())
            .map_err(|e| e.context(&display))?;
        Ok(Self {
            display,
            format,
            outer,
            items,
            reader,
            size,
            budget,
            password: options.password.map(String::into_bytes),
        })
    }

    /// Whether this is a lone compressed stream rather than an archive.
    pub fn is_stream(&self) -> bool {
        matches!(self.reader, Reader::Stream(_))
    }

    /// The format in words, such as `TAR, GZIP compressed`.
    pub fn format_name(&self) -> String {
        match self.outer {
            Some(codec) => format!("{}, {} compressed", self.format, codec.archive_format()),
            None => self.format.to_string(),
        }
    }

    pub fn warnings(&self) -> &[LenientWarning] {
        match &self.reader {
            Reader::Zip(zip) => zip.warnings(),
            Reader::Tar(tar) => tar.warnings(),
            Reader::Lzh(lzh) => lzh.warnings(),
            Reader::Cab(cab) => cab.warnings(),
            Reader::SevenZip(_) | Reader::Iso(_) | Reader::Stream(_) => &[],
        }
    }

    /// Report what `--lenient` let pass.
    pub fn print_warnings(&self, styler: &Styler) {
        for warning in self.warnings() {
            let text = format!("warning: {} [{}]", warning.message, warning.format);
            crate::output::note(styler.warning(&text));
        }
    }

    /// The password, asking for it on the terminal when it was not given.
    fn password(&mut self) -> CliResult<Vec<u8>> {
        if let Some(password) = &self.password {
            return Ok(password.clone());
        }
        let password = rpassword::prompt_password("Password: ")
            .map_err(|e| {
                CliError::usage(format!(
                    "could not read password from terminal: {e} (use --password=... for non-interactive use)"
                ))
            })?
            .into_bytes();
        self.password = Some(password.clone());
        Ok(password)
    }

    /// The content of the entry at `index`, within the limits. Entries
    /// other than files have none.
    pub fn read(&mut self, index: usize) -> CliResult<Vec<u8>> {
        let mut data = Vec::new();
        self.read_to(index, |chunk| {
            if data.is_empty() {
                data = chunk.to_vec();
            } else {
                data.extend_from_slice(chunk);
            }
            Ok(())
        })?;
        Ok(data)
    }

    /// Pass the content of the entry at `index` to `sink`, piece by piece
    /// where the format allows. Returns its size.
    pub fn read_to(
        &mut self,
        index: usize,
        mut sink: impl FnMut(&[u8]) -> CliResult<()>,
    ) -> CliResult<u64> {
        let Some(item) = self.items.get(index).cloned() else {
            return Err(CliError::failure(format!("no entry #{index}")));
        };
        if !item.is_file() {
            return Ok(0);
        }
        let password = if item.encrypted {
            Some(self.password()?)
        } else {
            None
        };
        let entry = &item.entry;
        let allowance = self.budget.entry(self.stored_size(&item));

        if let Reader::Stream(stream) = &mut self.reader {
            stream.source.seek(SeekFrom::Start(0))?;
            let size = stream
                .codec
                .decode_to(&mut stream.source, &entry.name, allowance, sink)?;
            self.budget.charge(size);
            return Ok(size);
        }

        // Refuse by the declared size first; it costs nothing.
        allowance.check(&entry.name, entry.size)?;
        let data = match &mut self.reader {
            Reader::Zip(zip) => read_zip(zip, entry, password.as_deref(), allowance)?,
            Reader::Tar(tar) => tar.extract_to_vec(entry)?,
            Reader::Lzh(lzh) => lzh.extract_to_vec(entry)?,
            Reader::SevenZip(sevenz) => sevenz.extract(index)?,
            Reader::Cab(cab) => cab.extract_by_index(index)?,
            Reader::Iso(iso) => {
                let Some(entry) = iso.entries().get(index).cloned() else {
                    return Err(CliError::failure(format!("no entry #{index}")));
                };
                let mut data = Vec::new();
                iso.extract(&entry, &mut data)?;
                data
            }
            Reader::Stream(_) => Vec::new(),
        };
        let size = data.len() as u64;
        allowance.check(&entry.name, size)?;
        self.budget.charge(size);
        sink(&data)?;
        Ok(size)
    }

    /// For a hard link, the earlier entry that has what it links to, itself
    /// no hard link.
    pub fn link_source(&self, index: usize) -> Option<usize> {
        let mut link = index;
        loop {
            let target = clean_name(&self.items.get(link)?.link_target()?);
            // `link` strictly decreases.
            let found = self.items[..link]
                .iter()
                .rposition(|item| !item.is_dir() && clean_name(item.name()) == target)?;
            if self.items[found].entry.entry_type != EntryType::Hardlink {
                return Some(found);
            }
            link = found;
        }
    }

    /// The bytes an entry occupies, for the `ratio` limit. Where the format
    /// does not tell per entry, the whole archive stands in for it.
    fn stored_size(&self, item: &Item) -> u64 {
        match self.reader {
            Reader::Zip(_) | Reader::Lzh(_) => item.entry.compressed_size,
            // The ratio of a compressed TAR was checked while unpacking it.
            Reader::Tar(_) | Reader::Iso(_) => item.entry.size,
            Reader::SevenZip(_) | Reader::Cab(_) | Reader::Stream(_) => self.size,
        }
    }
}

/// An entry name in comparable form.
pub fn clean_name(name: &str) -> String {
    sanitize_relative_path(name, false)
        .unwrap_or_default()
        .trim_end_matches('/')
        .to_string()
}

fn read_zip(
    zip: &mut ZipReader<Source>,
    entry: &Entry,
    password: Option<&[u8]>,
    allowance: Allowance,
) -> CliResult<Vec<u8>> {
    let result = match (password, allowance.bytes()) {
        (Some(password), Some(limit)) => zip.extract_encrypted_limited(entry, password, limit),
        (Some(password), None) => zip.extract_encrypted(entry, password),
        (None, Some(limit)) => zip.extract_limited(entry, limit),
        (None, None) => zip.extract(entry),
    };
    result.map_err(|e| {
        let error = CliError::from(e);
        if password.is_some() {
            CliError::usage(format!(
                "failed to decrypt {}: {error} (likely wrong password)",
                entry.name
            ))
        } else {
            error
        }
    })
}

/// The error for input that is no archive.
pub fn unrecognized(path: &str, format: ArchiveFormat, hint: &str) -> CliError {
    CliError::unsupported(format!(
        "unsupported or unrecognized archive format for {}: {format}; supported formats: zip, \
         gzip, tar, lzh, xz, lz4, zstd, bzip2, brotli, snappy, 7z, cab, iso9660{hint}{}",
        input_display_name(path),
        if path == "-" && hint.is_empty() {
            "; raw Brotli and raw Snappy have no signature, name them with --format"
        } else {
            ""
        }
    ))
}

/// The name a single stream unpacks to: the one gzip recorded, or else the
/// file name without its last extension.
fn stream_name(source: &mut Source, codec: Codec, path: &str) -> String {
    if path == "-" {
        return "output".to_string();
    }
    if codec == Codec::Gzip {
        let recorded = oxiarc_archive::GzipReader::new(&mut *source)
            .ok()
            .and_then(|gzip| gzip.header().filename.clone())
            .filter(|name| !name.is_empty());
        let _ = source.seek(SeekFrom::Start(0));
        if let Some(name) = recorded {
            return name;
        }
    }
    let path = Path::new(path);
    let stem = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if Codec::from_extension(&extension).is_none()
        && Codec::of_compressed_tar(&format!("x.{extension}")).is_some()
    {
        return format!("{stem}.tar");
    }
    stem
}

fn zip_items(zip: &ZipReader<Source>) -> Vec<Item> {
    zip.entries()
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let mut item = Item::new(entry.clone());
            item.encrypted = zip.needs_password(index);
            if let Some(record) = zip.record(index) {
                item.mode = record.unix_mode().map(|mode| mode & 0o7777);
                item.entry.modified = zip_modified(record);
            }
            item
        })
        .collect()
}

/// When a ZIP entry was modified: the recorded UTC instant if there is one,
/// else the DOS time, which is local time by convention.
fn zip_modified(record: &ZipEntryRecord) -> Option<std::time::SystemTime> {
    record.utc_modified().or_else(|| {
        if record.dos_time.date == 0 {
            None
        } else {
            timeutil::dos_to_system(record.dos_time)
        }
    })
}

fn tar_item(mut entry: Entry) -> Item {
    let old_style_dir = entry.is_file() && entry.name.ends_with('/');
    if old_style_dir {
        entry.entry_type = EntryType::Directory;
    }
    if !matches!(entry.entry_type, EntryType::File) {
        entry.size = 0;
    }
    entry.compressed_size = entry.size;
    let mode = entry.attributes.unix_mode.map(|mode| mode & 0o7777);
    Item {
        mode,
        ..Item::new(entry)
    }
}

fn sevenz_item(entry: &oxiarc_archive::SevenZEntry) -> Item {
    // p7zip keeps the Unix mode in the high half, flagged by this bit.
    const UNIX_EXTENSION: u32 = 0x8000;
    let mut item = Item::new(entry.to_entry());
    if entry.attributes & UNIX_EXTENSION != 0 {
        item.mode = Some((entry.attributes >> 16) & 0o7777);
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::LimitArgs;
    use crate::pack::CompressionLevel;
    use oxiarc_archive::TarWriter;

    fn open(data: Vec<u8>, path: &str, limits: &[&str]) -> CliResult<Archive> {
        let args = LimitArgs {
            limit: limits.iter().map(|l| l.parse().expect("limit")).collect(),
            ..LimitArgs::default()
        };
        let options = OpenOptions {
            limits: args.resolve(),
            ..OpenOptions::default()
        };
        Archive::from_source(Box::new(Cursor::new(data)), path, options, &Out::new(true))
    }

    fn tar(files: &[(&str, usize)]) -> Vec<u8> {
        let mut writer = TarWriter::new(Vec::new());
        for (name, size) in files {
            writer
                .add_file(name, &vec![0u8; *size])
                .expect("add to tar");
        }
        writer.into_inner().expect("finish tar")
    }

    #[test]
    fn an_oversized_entry_stops_the_unpacking_of_a_tar() {
        let packed = |codec: Codec| {
            codec
                .encode(
                    &tar(&[("small", 10), ("big", 5_000_000)]),
                    CompressionLevel::Normal,
                    None,
                    0,
                )
                .expect("encode")
        };
        for codec in [Codec::Gzip, Codec::Zstd, Codec::Xz] {
            let error = open(packed(codec), "x", &["entry-bytes=100000"])
                .err()
                .expect("refused");
            assert!(
                error.is_limit() && error.to_string().contains("'big'"),
                "{error}"
            );
            assert!(open(packed(codec), "x", &["entries=1"]).is_err());
            let archive = open(packed(codec), "x", &["entries=2"]).expect("within limits");
            assert_eq!(archive.format, ArchiveFormat::Tar);
            assert_eq!(archive.outer, Some(codec));
        }
    }

    #[test]
    fn total_bytes_counts_what_was_read() {
        let mut archive = open(
            tar(&[("a", 600), ("b", 600)]),
            "x.tar",
            &["total-bytes=1000"],
        )
        .expect("open");
        assert_eq!(archive.read(0).expect("first").len(), 600);
        assert!(archive.read(1).err().is_some_and(|e| e.is_limit()));
    }

    #[test]
    fn an_empty_compressed_tar_is_recognised_by_name() {
        let packed = Codec::Gzip
            .encode(&tar(&[]), CompressionLevel::Normal, None, 0)
            .expect("encode");
        let archive = open(packed.clone(), "x.tar.gz", &[]).expect("open");
        assert_eq!(archive.format, ArchiveFormat::Tar);
        assert!(archive.items.is_empty());
        assert!(open(packed, "x.gz", &[]).expect("open").is_stream());
    }

    #[test]
    fn stream_names() {
        let named = |path: &str| {
            let packed = Codec::Xz
                .encode(b"x", CompressionLevel::Normal, None, 0)
                .expect("encode");
            open(packed, path, &[]).expect("open").items[0]
                .name()
                .to_string()
        };
        assert_eq!(named("dir/data.csv.xz"), "data.csv");
        assert_eq!(named("backup.txz"), "backup.tar");
        assert_eq!(named("-"), "output");
    }
}
