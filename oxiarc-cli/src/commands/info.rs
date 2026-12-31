//! Info command implementation.

use crate::archive_io::{Archive, Item, OpenOptions, Reader, detect, open_source, unrecognized};
use crate::codec::Codec;
use crate::error::{CliError, CliResult};
use crate::image_probe::{self, ImageKind, ImageSummary};
use crate::limits::Limits;
use crate::output::{Out, outln};
use crate::pack::OutputFormat;
use crate::style::Styler;
use crate::utils::{input_display_name, sniff_image_kind};
use oxiarc_archive::{ArchiveFormat, GzipReader};
use oxiarc_core::EntryType;
use serde_json::json;
use std::io::{Read, Seek, SeekFrom};

pub fn cmd_info(
    path: &str,
    format: Option<OutputFormat>,
    json: bool,
    out: &mut Out,
    styler: &Styler,
) -> CliResult<()> {
    let mut source = open_source(path)?;
    let size = source.seek(SeekFrom::End(0))?;
    // Images are real, recognisable input that `ArchiveFormat` rightly
    // calls unknown; see `image_probe`. Anything else unknown is an error
    // here, as for `list` and `test`; saying "unknown" is `detect`'s job.
    if format.is_none() && detect(&mut source, path)? == ArchiveFormat::Unknown {
        let Some(kind) = sniff_image_kind(&mut source) else {
            return Err(unrecognized(path, ArchiveFormat::Unknown, ""));
        };
        if out.is_quiet() && !json {
            return Ok(());
        }
        source.seek(SeekFrom::Start(0))?;
        let mut data = Vec::new();
        source.read_to_end(&mut data)?;
        return image_info(kind, &data, path, size, json, out, styler);
    }

    let options = OpenOptions {
        format,
        limits: Limits::default(),
        ..OpenOptions::default()
    };
    let mut archive = Archive::from_source(source, path, options, out)
        .map_err(|e| e.context(input_display_name(path)))?;
    let facts = Facts::gather(&mut archive)?;
    if json {
        return out.line(serde_json::to_string_pretty(&facts.to_json(&archive))?);
    }
    if out.is_quiet() {
        return Ok(());
    }
    facts.print(&archive, out, styler)
}

/// A heading with `(label, value)` lines under it.
type Section = (&'static str, Vec<(&'static str, String)>);

struct Facts {
    files: usize,
    directories: usize,
    links: usize,
    total_size: u64,
    compressed_size: Option<u64>,
    /// Format-specific facts, for people and for programs.
    section: Option<Section>,
    details: serde_json::Value,
}

impl Facts {
    fn gather(archive: &mut Archive) -> CliResult<Self> {
        let items = &archive.items;
        let count = |wanted: &dyn Fn(&Item) -> bool| items.iter().filter(|i| wanted(i)).count();
        let sum =
            |field: &dyn Fn(&Item) -> u64| items.iter().map(field).fold(0, u64::saturating_add);
        let mut facts = Self {
            files: count(&Item::is_file),
            directories: count(&Item::is_dir),
            links: count(&|i| {
                matches!(i.entry.entry_type, EntryType::Symlink | EntryType::Hardlink)
            }),
            total_size: sum(&|i| i.entry.size),
            compressed_size: match archive.reader {
                Reader::Zip(_) | Reader::Lzh(_) => Some(sum(&|i| i.entry.compressed_size)),
                _ if archive.outer.is_some() => Some(archive.size),
                _ => None,
            },
            section: None,
            details: json!({}),
        };
        match &mut archive.reader {
            Reader::Stream(stream) if stream.codec == Codec::Gzip => {
                stream.source.seek(SeekFrom::Start(0))?;
                let gzip = GzipReader::new(&mut stream.source)?;
                let header = gzip.header();
                let mut lines = Vec::new();
                if let Some(name) = &header.filename {
                    lines.push(("Original filename", name.clone()));
                    facts.details["original_filename"] = json!(name);
                }
                if header.mtime > 0 {
                    let text = format!("{} (Unix timestamp)", header.mtime);
                    lines.push(("Modification time", text));
                    facts.details["mtime"] = json!(header.mtime);
                }
                facts.section = Some(("GZIP Header:", lines));
            }
            Reader::Zip(zip) => {
                let comment = String::from_utf8_lossy(zip.comment_bytes()).into_owned();
                if !comment.is_empty() {
                    facts.details["comment"] = json!(comment);
                    facts.section = Some(("ZIP Archive:", vec![("Comment", comment)]));
                }
                if zip.prefix_len() > 0 {
                    facts.details["prefix_bytes"] = json!(zip.prefix_len());
                }
            }
            Reader::Cab(cab) => {
                let (major, minor) = cab.version();
                let version = format!("{major}.{minor}");
                facts.details = json!({
                    "version": version,
                    "folders": cab.num_folders(),
                    "cabinet_size": cab.cabinet_size(),
                });
                facts.section = Some((
                    "Cabinet Info:",
                    vec![
                        ("Version", version),
                        ("Folders", cab.num_folders().to_string()),
                        ("Cabinet size", format!("{} bytes", cab.cabinet_size())),
                    ],
                ));
            }
            Reader::Iso(iso) => {
                let volume = iso.volume_id.trim().to_string();
                facts.details = json!({
                    "volume_id": volume,
                    "total_lbas": iso.total_lbas,
                    "logical_block_size": iso.logical_block_size,
                    "joliet": iso.is_joliet(),
                });
                let joliet = if iso.is_joliet() { "yes" } else { "no" };
                facts.section = Some((
                    "ISO 9660 Image Info:",
                    vec![
                        ("Volume ID", volume),
                        ("Total LBAs", iso.total_lbas.to_string()),
                        (
                            "Logical block size",
                            format!("{} bytes", iso.logical_block_size),
                        ),
                        ("Joliet extensions", joliet.to_string()),
                    ],
                ));
            }
            _ => {}
        }
        Ok(facts)
    }

    fn to_json(&self, archive: &Archive) -> serde_json::Value {
        let mut document = json!({
            "file": archive.display,
            "format": archive.format.to_string(),
            "size": archive.size,
            "mime_type": mime_type(archive),
            "type": if archive.is_stream() { "compression" } else { "archive" },
        });
        if let Some(codec) = archive.outer {
            document["compression"] = json!(codec.archive_format().to_string());
        }
        if !archive.is_stream() {
            document["files"] = json!(self.files);
            document["directories"] = json!(self.directories);
            document["links"] = json!(self.links);
            document["total_size"] = json!(self.total_size);
            if let Some(size) = self.compressed_size {
                document["compressed_size"] = json!(size);
            }
        }
        if let (Some(document), Some(details)) =
            (document.as_object_mut(), self.details.as_object())
        {
            document.extend(details.clone());
        }
        document
    }

    fn print(&self, archive: &Archive, out: &mut Out, styler: &Styler) -> CliResult<()> {
        out.line(styler.header("Archive Information"))?;
        out.line(styler.header("==================="))?;
        outln!(out, "File: {}", styler.path(&archive.display));
        outln!(out, "Format: {}", archive.format_name());
        let size = format!("{} bytes", archive.size);
        outln!(out, "Size: {}", styler.size(&size));
        outln!(out, "MIME type: {}", mime_type(archive));
        if let Some((heading, lines)) = &self.section {
            outln!(out);
            out.line(styler.header(heading))?;
            for (label, value) in lines {
                outln!(out, "  {label}: {value}");
            }
        }
        if archive.is_stream() {
            return Ok(());
        }
        outln!(out);
        out.line(styler.header("Contents:"))?;
        outln!(out, "  Files: {}", self.files);
        outln!(out, "  Directories: {}", self.directories);
        if self.links > 0 {
            outln!(out, "  Links: {}", self.links);
        }
        let total = format!("{} bytes", self.total_size);
        outln!(out, "  Total size: {}", styler.size(&total));
        if let Some(compressed) = self.compressed_size {
            let text = format!("{compressed} bytes");
            outln!(out, "  Compressed size: {}", styler.size(&text));
            if self.total_size > 0 {
                outln!(
                    out,
                    "  Compression ratio: {:.1}%",
                    (1.0 - compressed as f64 / self.total_size as f64) * 100.0
                );
            }
        }
        Ok(())
    }
}

/// The type of the file as it is, which for a compressed TAR is that of the
/// compression.
fn mime_type(archive: &Archive) -> &'static str {
    archive
        .outer
        .map_or(archive.format, Codec::archive_format)
        .mime_type()
}

/// Add what is known about an image to a JSON object.
pub fn add_image_facts(document: &mut serde_json::Value, summary: &ImageSummary) {
    document["width"] = json!(summary.dimensions.0);
    document["height"] = json!(summary.dimensions.1);
    document["bit_depth"] = json!(summary.bits);
    document["colour"] = json!(summary.colour);
    document["compression"] = json!(summary.compression);
    document["dpi"] = match summary.dpi {
        Some((x, y)) => json!({"x": x, "y": y}),
        None => serde_json::Value::Null,
    };
}

/// Report on a PNG/JPEG/TIFF file: dimensions, colour type, resolution,
/// compression, and the chunk/segment/tag summary `detect` does not show.
fn image_info(
    kind: ImageKind,
    data: &[u8],
    path: &str,
    size: u64,
    json: bool,
    out: &mut Out,
    styler: &Styler,
) -> CliResult<()> {
    let display = input_display_name(path);
    let described = image_probe::describe(kind, data, true)
        .map_err(|e| CliError::failure(format!("{display}: {e}")));
    if json {
        let summary = described?;
        let mut document = json!({
            "file": display,
            "format": kind.label(),
            "size": size,
            "type": "image",
        });
        add_image_facts(&mut document, &summary);
        let parts: Vec<_> = summary
            .chunks
            .iter()
            .map(|part| json!({"name": part.label, "detail": part.detail}))
            .collect();
        document["parts"] = json!(parts);
        return out.line(serde_json::to_string_pretty(&document)?);
    }

    out.line(styler.header("Image Information"))?;
    out.line(styler.header("=================="))?;
    outln!(out, "File: {}", styler.path(&display));
    outln!(out, "Format: {}", kind.label());
    outln!(out, "Size: {}", styler.size(&format!("{size} bytes")));
    let summary = described?;
    outln!(out);
    let (width, height) = summary.dimensions;
    outln!(out, "Dimensions: {width}x{height}");
    if let Some((x, y)) = summary.dpi {
        outln!(out, "Resolution: {x} x {y} dpi");
    }
    outln!(out, "Colour type: {}", summary.colour);
    outln!(out, "Bit depth: {}", summary.bit_depth);
    outln!(out, "Compression: {}", summary.compression);

    if !summary.chunks.is_empty() {
        outln!(out);
        out.line(styler.header(match kind {
            ImageKind::Png => "Chunks:",
            ImageKind::Jpeg => "Segments:",
            ImageKind::Tiff => "IFD tags:",
        }))?;
        for part in &summary.chunks {
            if part.detail.is_empty() {
                outln!(out, "  {}", part.label);
            } else {
                outln!(out, "  {}: {}", part.label, part.detail);
            }
        }
    }
    Ok(())
}
