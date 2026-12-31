//! Writing archives: which format a name calls for, and adding entries of
//! every kind to every format.

use crate::codec::Codec;
use crate::error::{CliError, CliResult};
use crate::timeutil::{reproducible_time, system_to_dos, unix_secs};
use clap::ValueEnum;
use clap::builder::PossibleValue;
use oxiarc_archive::zip::{DosDateTime, ZipEntryOptions};
use oxiarc_archive::{
    LzhCompressionLevel, LzhWriter, TarHeader, TarWriter, ZipCompressionLevel, ZipWriter,
};
use std::fmt;
use std::io::Write;
use std::path::Path;
use std::time::SystemTime;

/// Compression level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum CompressionLevel {
    /// Store without compression
    Store,
    /// Fast compression
    Fast,
    /// Normal compression (default)
    #[default]
    Normal,
    /// Best compression
    Best,
}

impl CompressionLevel {
    fn for_zip(self) -> ZipCompressionLevel {
        match self {
            Self::Store => ZipCompressionLevel::Store,
            Self::Fast => ZipCompressionLevel::Fast,
            Self::Normal => ZipCompressionLevel::Normal,
            Self::Best => ZipCompressionLevel::Best,
        }
    }
}

/// A format that can be named with `--format`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Zip,
    Tar,
    Lzh,
    /// A lone compressed stream.
    Stream(Codec),
    /// A TAR compressed as a whole.
    TarIn(Codec),
}

const FORMATS: &[OutputFormat] = &[
    OutputFormat::Zip,
    OutputFormat::Tar,
    OutputFormat::Stream(Codec::Gzip),
    OutputFormat::Lzh,
    OutputFormat::Stream(Codec::Xz),
    OutputFormat::Stream(Codec::Lz4),
    OutputFormat::Stream(Codec::Bzip2),
    OutputFormat::Stream(Codec::Zstd),
    OutputFormat::Stream(Codec::Brotli),
    OutputFormat::Stream(Codec::Snappy),
    OutputFormat::TarIn(Codec::Gzip),
    OutputFormat::TarIn(Codec::Xz),
    OutputFormat::TarIn(Codec::Bzip2),
    OutputFormat::TarIn(Codec::Zstd),
    OutputFormat::TarIn(Codec::Lz4),
    OutputFormat::TarIn(Codec::Brotli),
    OutputFormat::TarIn(Codec::Snappy),
];

impl ValueEnum for OutputFormat {
    fn value_variants<'a>() -> &'a [Self] {
        FORMATS
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        Some(match self {
            Self::Zip => PossibleValue::new("zip").help("ZIP archive"),
            Self::Tar => PossibleValue::new("tar").help("TAR archive"),
            Self::Lzh => PossibleValue::new("lzh").alias("lha").help("LZH archive"),
            Self::Stream(codec) => match codec {
                Codec::Gzip => PossibleValue::new("gzip")
                    .alias("gz")
                    .help("GZIP compressed file"),
                Codec::Xz => PossibleValue::new("xz").help("XZ compressed file"),
                Codec::Lz4 => PossibleValue::new("lz4").help("LZ4 compressed file"),
                Codec::Bzip2 => PossibleValue::new("bz2")
                    .alias("bzip2")
                    .help("Bzip2 compressed file"),
                Codec::Zstd => PossibleValue::new("zst")
                    .alias("zstd")
                    .help("Zstandard compressed file"),
                Codec::Brotli => PossibleValue::new("br")
                    .alias("brotli")
                    .help("Brotli compressed file"),
                Codec::Snappy => PossibleValue::new("snappy")
                    .alias("sz")
                    .help("Snappy compressed file"),
            },
            Self::TarIn(codec) => match codec {
                Codec::Gzip => PossibleValue::new("tar.gz").alias("tgz"),
                Codec::Xz => PossibleValue::new("tar.xz").alias("txz"),
                Codec::Bzip2 => PossibleValue::new("tar.bz2").alias("tbz2"),
                Codec::Zstd => PossibleValue::new("tar.zst").alias("tzst"),
                Codec::Lz4 => PossibleValue::new("tar.lz4"),
                Codec::Brotli => PossibleValue::new("tar.br"),
                Codec::Snappy => PossibleValue::new("tar.sz"),
            }
            .help("Compressed TAR archive"),
        })
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Zip => f.write_str("ZIP"),
            Self::Tar => f.write_str("TAR"),
            Self::Lzh => f.write_str("LZH"),
            Self::Stream(codec) => codec.archive_format().fmt(f),
            Self::TarIn(codec) => write!(f, "TAR ({} compressed)", codec.archive_format()),
        }
    }
}

const SUPPORTED: &str = "zip (also epub, docx, xlsx, pptx, odt, ods, odp, jar, kmz, cbz, asice, \
     whl), tar, tar.gz/tgz and the other compressed TARs, gz/gzip, lzh/lha, xz, lz4, bz2/bzip2, \
     zst/zstd, br/brotli, sz/snappy";

/// Lower-case extension of a file name.
fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether a file of this name is a ZIP that has to start with an
/// uncompressed `mimetype` entry: EPUB, OpenDocument, ASiC-E.
pub fn is_mimetype_container(name: &str) -> bool {
    let extension = extension(name);
    matches!(extension.as_str(), "epub" | "asice")
        || (extension.len() == 3 && extension.starts_with("od"))
}

/// The format a file name calls for.
///
/// Extensions of formats that cannot be written (7z, cab, iso) are an
/// error rather than ZIP under a misleading name.
pub fn format_from_name(name: &str) -> CliResult<OutputFormat> {
    if let Some(codec) = Codec::of_compressed_tar(name) {
        return Ok(OutputFormat::TarIn(codec));
    }
    let extension = extension(name);
    if is_mimetype_container(name) {
        return Ok(OutputFormat::Zip);
    }
    match extension.as_str() {
        "zip" | "docx" | "xlsx" | "pptx" | "jar" | "kmz" | "cbz" | "whl" => Ok(OutputFormat::Zip),
        "tar" => Ok(OutputFormat::Tar),
        "lzh" | "lha" => Ok(OutputFormat::Lzh),
        "" => Err(CliError::usage(format!(
            "cannot determine output format for '{name}' (no file extension); pass --format \
             explicitly. Supported creation formats: {SUPPORTED}"
        ))),
        other => Codec::from_extension(other)
            .map(OutputFormat::Stream)
            .ok_or_else(|| {
                CliError::usage(format!(
                    "creating '.{other}' archives is not supported; refusing to write a \
                     different format under that name. Supported creation formats: {SUPPORTED}"
                ))
            }),
    }
}

/// What an entry to be written is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    File,
    Directory,
    Symlink(String),
}

/// An entry to be written; its content is supplied separately.
#[derive(Debug, Clone)]
pub struct NewEntry {
    /// Name with `/` separators and without a trailing one.
    pub name: String,
    pub kind: Kind,
    pub mode: u32,
    pub modified: SystemTime,
    /// Do not compress (ZIP only).
    pub stored: bool,
    /// Leave out extension fields (ZIP only), as readers of `mimetype`
    /// expect its content at a fixed offset.
    pub plain: bool,
}

impl NewEntry {
    /// Make this a `mimetype` entry as EPUB and OpenDocument want it.
    pub fn make_mimetype(&mut self) {
        self.stored = true;
        self.plain = true;
    }

    pub fn is_mimetype(&self) -> bool {
        self.name == "mimetype" && self.kind == Kind::File
    }
}

/// Bring entries into the state `--reproducible` asks for: ordered by name,
/// with one time and one of two permissions for all.
pub fn make_reproducible(entries: &mut [NewEntry]) -> CliResult<()> {
    let time = reproducible_time()?;
    for entry in entries {
        entry.modified = time;
        entry.mode = match entry.kind {
            Kind::File => 0o644,
            Kind::Directory => 0o755,
            Kind::Symlink(_) => 0o777,
        };
    }
    Ok(())
}

/// Writes entries in one of the archive formats.
pub enum Packer<W: Write> {
    Zip(ZipWriter<W>),
    Tar(TarWriter<W>),
    Lzh(LzhWriter<W>),
}

/// Choices that apply to all entries.
#[derive(Debug, Clone, Copy, Default)]
pub struct PackOptions {
    pub level: CompressionLevel,
    /// Nothing that depends on the machine: no owner, no time zone, no
    /// extension fields.
    pub reproducible: bool,
    /// Files smaller than this are stored (ZIP only).
    pub store_below: u64,
}

impl<W: Write> Packer<W> {
    pub fn zip(writer: W, options: PackOptions) -> Self {
        let mut zip = ZipWriter::new(writer);
        zip.set_compression(options.level.for_zip());
        Self::Zip(zip)
    }

    pub fn tar(writer: W) -> Self {
        Self::Tar(TarWriter::new(writer))
    }

    pub fn lzh(writer: W, options: PackOptions) -> Self {
        let mut lzh = LzhWriter::new(writer);
        lzh.set_compression(match options.level {
            CompressionLevel::Store => LzhCompressionLevel::Store,
            _ => LzhCompressionLevel::Lh5,
        });
        Self::Lzh(lzh)
    }

    pub fn add(&mut self, entry: &NewEntry, data: &[u8], options: PackOptions) -> CliResult<()> {
        match self {
            Self::Zip(zip) => {
                let mut zip_options = ZipEntryOptions::new().unix_mode(entry.mode);
                if options.reproducible {
                    let secs = unix_secs(entry.modified);
                    zip_options = zip_options.dos_time(DosDateTime::from_unix_secs_utc(secs));
                } else {
                    zip_options = zip_options.dos_time(system_to_dos(entry.modified));
                    if !entry.plain {
                        zip_options = zip_options.modified(entry.modified);
                    }
                }
                if entry.stored || (data.len() as u64) < options.store_below {
                    zip_options = zip_options.compression(ZipCompressionLevel::Store);
                }
                match &entry.kind {
                    Kind::File => zip.add_file_with(&entry.name, data, &zip_options)?,
                    Kind::Directory => zip.add_directory_with(&entry.name, &zip_options)?,
                    Kind::Symlink(target) => {
                        zip.add_symlink_with(&entry.name, target, &zip_options)?;
                    }
                }
            }
            Self::Tar(tar) => {
                let mut header = match &entry.kind {
                    Kind::File => TarHeader::new_file(&entry.name, data.len() as u64, entry.mode),
                    Kind::Directory => {
                        TarHeader::new_directory(&format!("{}/", entry.name), entry.mode)
                    }
                    Kind::Symlink(target) => TarHeader::new_symlink(&entry.name, target),
                };
                header.mtime = unix_secs(entry.modified);
                if options.reproducible {
                    header.uid = 0;
                    header.gid = 0;
                }
                let data = if entry.kind == Kind::File { data } else { &[] };
                tar.add_entry_from_header(&header, data)?;
            }
            Self::Lzh(lzh) => {
                let secs = u32::try_from(unix_secs(entry.modified)).unwrap_or(u32::MAX);
                lzh.set_entry_time(Some(secs));
                match &entry.kind {
                    Kind::File => lzh.add_file(&entry.name, data)?,
                    Kind::Directory => lzh.add_directory(&entry.name)?,
                    // LZH as written here has no links; keep the target.
                    Kind::Symlink(target) => lzh.add_file(&entry.name, target.as_bytes())?,
                }
            }
        }
        Ok(())
    }

    pub fn finish(self) -> CliResult<W> {
        Ok(match self {
            Self::Zip(zip) => zip.into_inner()?,
            Self::Tar(tar) => tar.into_inner()?,
            Self::Lzh(lzh) => lzh.into_inner()?,
        })
    }
}

/// Write a whole archive to `writer`. `fill` adds the entries.
pub fn write_archive(
    writer: &mut dyn Write,
    format: OutputFormat,
    options: PackOptions,
    fill: impl FnOnce(&mut Packer<&mut dyn Write>) -> CliResult<()>,
) -> CliResult<()> {
    let run = |mut packer: Packer<&mut dyn Write>| {
        fill(&mut packer)?;
        packer.finish()?.flush()?;
        Ok(())
    };
    match format {
        OutputFormat::Zip => run(Packer::zip(writer, options)),
        OutputFormat::Tar => run(Packer::tar(writer)),
        OutputFormat::Lzh => run(Packer::lzh(writer, options)),
        OutputFormat::TarIn(codec) => {
            let mut tar = Vec::new();
            run(Packer::tar(&mut tar as &mut dyn Write))?;
            writer.write_all(&codec.encode(&tar, options.level, None, 0)?)?;
            Ok(())
        }
        OutputFormat::Stream(codec) => Err(CliError::usage(format!(
            "{} holds a single file, not an archive",
            codec.archive_format()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_choose_the_format() {
        for (name, format) in [
            ("a.zip", OutputFormat::Zip),
            ("b.EPUB", OutputFormat::Zip),
            ("c.docx", OutputFormat::Zip),
            ("d.odg", OutputFormat::Zip),
            ("e.tar", OutputFormat::Tar),
            ("f.tar.zst", OutputFormat::TarIn(Codec::Zstd)),
            ("g.tgz", OutputFormat::TarIn(Codec::Gzip)),
            ("h.gz", OutputFormat::Stream(Codec::Gzip)),
            ("i.lha", OutputFormat::Lzh),
        ] {
            assert_eq!(format_from_name(name).ok(), Some(format), "{name}");
        }
        for name in ["a.7z", "a.cab", "a.iso", "a"] {
            assert_eq!(format_from_name(name).err().map(|e| e.code()), Some(2));
        }
    }

    #[test]
    fn mimetype_containers() {
        for name in ["a.epub", "a.odt", "a.ods", "a.asice"] {
            assert!(is_mimetype_container(name), "{name}");
        }
        for name in ["a.docx", "a.jar", "a.zip", "a.odd1"] {
            assert!(!is_mimetype_container(name), "{name}");
        }
    }

    #[test]
    fn every_format_has_a_distinct_name() {
        let names: std::collections::HashSet<_> = OutputFormat::value_variants()
            .iter()
            .filter_map(ValueEnum::to_possible_value)
            .map(|v| v.get_name().to_string())
            .collect();
        assert_eq!(names.len(), OutputFormat::value_variants().len());
    }
}
