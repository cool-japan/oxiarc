//! Detect command implementation.

use crate::archive_io::{holds_tar, open_source};
use crate::codec::Codec;
use crate::error::CliResult;
use crate::image_probe::{self, ImageKind};
use crate::output::{Out, outln};
use crate::style::Styler;
use crate::utils::{input_display_name, sniff_image_kind};
use oxiarc_archive::ArchiveFormat;
use serde_json::json;
use std::io::{Read, Seek, SeekFrom};

pub fn cmd_detect(file: &str, json: bool, out: &mut Out, styler: &Styler) -> CliResult<()> {
    let mut source = open_source(file)?;
    // The extension decides for formats without a signature (raw Brotli and
    // raw Snappy); standard input has none.
    let (format, magic) = ArchiveFormat::detect_with_path(&mut source, file)?;

    // PNG/JPEG/TIFF are recognised only when nothing archive- or
    // compression-shaped was found; see `image_probe`. The file is read
    // whole only once its first bytes say that it is an image.
    if format == ArchiveFormat::Unknown {
        if let Some(kind) = sniff_image_kind(&mut source) {
            source.seek(SeekFrom::Start(0))?;
            let mut data = Vec::new();
            source.read_to_end(&mut data)?;
            return report_image(file, kind, &data, json, out, styler);
        }
    }

    let holds_tar = match Codec::from_archive_format(format) {
        Some(codec) => holds_tar(&mut source, codec, file)?,
        None => false,
    };
    let magic = &magic[..magic.len().min(16)];
    if json {
        let hex: String = magic.iter().map(|byte| format!("{byte:02x}")).collect();
        let kind = if format.is_archive() {
            "archive"
        } else if format.is_compression_only() {
            "compression"
        } else {
            "unknown"
        };
        let document = json!({
            "file": input_display_name(file),
            "format": format.to_string(),
            "extension": format.extension(),
            "mime_type": format.mime_type(),
            "magic": hex,
            "type": kind,
            "contains": holds_tar.then(|| ArchiveFormat::Tar.to_string()),
        });
        return out.line(serde_json::to_string_pretty(&document)?);
    }
    // Under --quiet only an unreadable input is worth a word.
    if out.is_quiet() {
        return Ok(());
    }

    outln!(out, "File: {}", styler.path(&input_display_name(file)));
    outln!(out, "Format: {}", styler.success(&format.to_string()));
    outln!(out, "Extension: .{}", format.extension());
    outln!(out, "MIME type: {}", format.mime_type());
    outln!(out, "Magic bytes: {magic:02X?}");
    if format.is_archive() {
        outln!(out, "Type: Archive (multiple files)");
    } else if holds_tar {
        outln!(out, "Type: Compressed TAR archive (multiple files)");
    } else if format.is_compression_only() {
        outln!(out, "Type: Compression (single file)");
    }
    Ok(())
}

fn report_image(
    file: &str,
    kind: ImageKind,
    data: &[u8],
    json: bool,
    out: &mut Out,
    styler: &Styler,
) -> CliResult<()> {
    let summary = image_probe::describe(kind, data, false);
    if json {
        let mut document = json!({
            "file": input_display_name(file),
            "format": kind.label(),
            "type": "image",
        });
        match summary {
            Ok(summary) => super::info::add_image_facts(&mut document, &summary),
            Err(e) => document["error"] = json!(e),
        }
        return out.line(serde_json::to_string_pretty(&document)?);
    }
    if out.is_quiet() {
        return Ok(());
    }
    outln!(out, "File: {}", styler.path(&input_display_name(file)));
    outln!(out, "Format: {}", styler.success(kind.label()));
    match summary {
        Ok(summary) => {
            let (width, height) = summary.dimensions;
            outln!(out, "Dimensions: {width}x{height}");
            outln!(out, "Colour type: {}", summary.colour);
            outln!(out, "Bit depth: {}", summary.bit_depth);
            outln!(out, "Compression: {}", summary.compression);
        }
        Err(e) => outln!(out, "{}: {e}", styler.error("Warning")),
    }
    outln!(out, "Type: Image (not an archive)");
    Ok(())
}
