//! List command implementation.

use super::SortBy;
use crate::archive_io::{Archive, Item, OpenOptions, Reader};
use crate::codec::Codec;
use crate::error::CliResult;
use crate::limits::Limits;
use crate::listing::{Row, print_rows, print_tree, sort_rows};
use crate::output::{Out, outln};
use crate::pack::OutputFormat;
use crate::select::Selection;
use crate::style::Styler;
use crate::timeutil::signed_unix_secs;
use oxiarc_archive::{Bzip2Reader, GzipReader, IsoReader, Lz4Reader, ZstdReader};
use serde::Serialize;
use serde_json::json;
use std::io::{Seek, SeekFrom};

#[derive(Serialize)]
struct EntryJson {
    /// Position in the archive, from 0.
    index: usize,
    name: String,
    #[serde(rename = "type")]
    kind: &'static str,
    size: u64,
    compressed_size: u64,
    ratio: f64,
    method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    crc: Option<u32>,
    /// The same checksum the way every other tool prints it.
    #[serde(skip_serializing_if = "Option::is_none")]
    crc32: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mtime: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    link_target: Option<String>,
    encrypted: bool,
    is_dir: bool,
}

impl EntryJson {
    fn new((index, item): &Row<'_>) -> Self {
        let entry = &item.entry;
        Self {
            index: *index,
            name: entry.name.clone(),
            kind: item.type_name(),
            size: entry.size,
            compressed_size: entry.compressed_size,
            ratio: entry.compression_ratio(),
            method: entry.method.name().to_string(),
            crc: entry.crc32,
            crc32: entry.crc32.map(|crc| format!("{crc:08x}")),
            mtime: entry.modified.map(signed_unix_secs),
            mode: item.mode.map(|mode| format!("{mode:04o}")),
            link_target: item.link_target(),
            encrypted: item.encrypted,
            is_dir: item.is_dir(),
        }
    }
}

#[derive(Serialize)]
struct ArchiveListJson {
    archive: String,
    format: String,
    /// The compression around a TAR.
    #[serde(skip_serializing_if = "Option::is_none")]
    compression: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entries: Option<Vec<EntryJson>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata: Option<serde_json::Value>,
}

/// Everything `list` was asked to do.
pub struct ListArgs<'a> {
    pub archive: &'a str,
    pub format: Option<OutputFormat>,
    pub verbose: bool,
    pub json: bool,
    pub tree: bool,
    pub sort_by: SortBy,
    pub reverse: bool,
    pub selection: Selection<'a>,
    pub lenient: bool,
    pub limits: Limits,
}

pub fn cmd_list(args: &ListArgs<'_>, out: &mut Out, styler: &Styler) -> CliResult<()> {
    let options = OpenOptions {
        format: args.format,
        lenient: args.lenient,
        limits: args.limits,
        ..OpenOptions::default()
    };
    let mut archive = Archive::open(args.archive, options, out)?;

    let (facts, metadata) = describe(&mut archive)?;
    let selected = args.selection.apply(archive.items.iter().map(Item::name))?;
    let mut rows: Vec<Row<'_>> = selected
        .indices
        .iter()
        .map(|&index| (index, &archive.items[index]))
        .collect();
    sort_rows(&mut rows, args.sort_by, args.reverse);

    if args.json {
        let document = ArchiveListJson {
            archive: archive.display.clone(),
            format: archive.format.to_string(),
            compression: archive.outer.map(|c| c.archive_format().to_string()),
            entries: (!archive.is_stream()).then(|| rows.iter().map(EntryJson::new).collect()),
            metadata,
        };
        out.line(serde_json::to_string_pretty(&document)?)?;
    } else {
        if !out.is_quiet() {
            let path = styler.path(&archive.display);
            outln!(out, "Archive: {path} ({})\n", archive.format_name());
        }
        for line in facts {
            outln!(out, "{line}");
        }
        if archive.is_stream() {
            // The facts are all there is.
        } else if args.tree {
            print_tree(&rows, args.verbose, out, styler)?;
        } else {
            print_rows(&rows, args.verbose, out, styler)?;
        }
    }
    archive.print_warnings(styler);
    Ok(())
}

/// What there is to say besides the entries, as text and as JSON.
fn describe(archive: &mut Archive) -> CliResult<(Vec<String>, Option<serde_json::Value>)> {
    match &mut archive.reader {
        Reader::Iso(iso) => Ok(describe_iso(iso)),
        Reader::Stream(stream) => {
            stream.source.seek(SeekFrom::Start(0))?;
            let source = &mut stream.source;
            const SINGLE: &str = "  Single compressed stream - use 'extract' to decompress";
            const USE_EXTRACT: &str = "  Use 'extract' to decompress";
            let (lines, value) = match stream.codec {
                Codec::Gzip => {
                    let gzip = GzipReader::new(source)?;
                    let name = gzip.header().filename.clone();
                    let mut lines = vec!["GZIP file".to_string()];
                    lines.extend(name.iter().map(|name| format!("  Original name: {name}")));
                    let name = name.unwrap_or_default();
                    (lines, json!({"type": "compressed_file", "filename": name}))
                }
                Codec::Xz => (
                    vec!["XZ file (LZMA2 compressed)".to_string(), SINGLE.to_string()],
                    json!({"type": "compressed_stream", "method": "LZMA2"}),
                ),
                Codec::Lz4 => {
                    let size = Lz4Reader::new(source)?.original_size();
                    let shown = size.map_or("unknown".to_string(), |size| format!("{size} bytes"));
                    (
                        vec![
                            "LZ4 file (fast compression)".to_string(),
                            format!("  Original size: {shown}"),
                            USE_EXTRACT.to_string(),
                        ],
                        json!({
                            "type": "compressed_file",
                            "method": "LZ4",
                            "original_size": size
                        }),
                    )
                }
                Codec::Zstd => {
                    let size = ZstdReader::new(source)?.content_size();
                    let mut lines = vec!["Zstandard file (modern fast compression)".to_string()];
                    lines.extend(size.map(|size| format!("  Original size: {size} bytes")));
                    lines.push(USE_EXTRACT.to_string());
                    (
                        lines,
                        json!({
                            "type": "compressed_file",
                            "method": "Zstandard",
                            "content_size": size
                        }),
                    )
                }
                Codec::Bzip2 => {
                    let bzip2 = Bzip2Reader::new(source)?;
                    (
                        vec![
                            "Bzip2 file (block-sorting compression)".to_string(),
                            format!(
                                "  Block size level: {} ({}KB blocks)",
                                bzip2.block_size_level(),
                                bzip2.block_size() / 1000
                            ),
                            USE_EXTRACT.to_string(),
                        ],
                        json!({
                            "type": "compressed_file",
                            "method": "Bzip2",
                            "block_size": bzip2.block_size(),
                            "block_size_level": bzip2.block_size_level()
                        }),
                    )
                }
                // These two carry no header that would say more.
                Codec::Brotli => (
                    vec![
                        "Brotli file (RFC 7932 compressed stream)".to_string(),
                        SINGLE.to_string(),
                    ],
                    json!({"type": "compressed_stream", "method": "Brotli"}),
                ),
                Codec::Snappy => (
                    vec![
                        "Snappy file (framed compression)".to_string(),
                        SINGLE.to_string(),
                    ],
                    json!({"type": "compressed_stream", "method": "Snappy"}),
                ),
            };
            Ok((lines, Some(value)))
        }
        _ => Ok((Vec::new(), None)),
    }
}

fn describe_iso(
    iso: &IsoReader<crate::archive_io::Source>,
) -> (Vec<String>, Option<serde_json::Value>) {
    let volume = iso.volume_id.trim();
    let kind = if iso.is_joliet() { "Joliet" } else { "Level 1" };
    (
        vec![
            format!("ISO 9660 image ({kind})"),
            format!("  Volume: {volume}"),
            format!("  Total LBAs: {}", iso.total_lbas),
            String::new(),
        ],
        Some(json!({
            "type": "iso9660",
            "volume_id": volume,
            "total_lbas": iso.total_lbas,
            "logical_block_size": iso.logical_block_size,
            "joliet": iso.is_joliet(),
            "files": iso.entries().iter().filter(|e| !e.is_dir).count()
        })),
    )
}
