//! Single-stream compression formats: decoding with limits, encoding, and
//! the file-name conventions around them.

use crate::error::{CliError, CliResult};
use crate::limits::Allowance;
use crate::pack::CompressionLevel;
use oxiarc_archive::gzip::{GzipHeader, GzipWriter};
use oxiarc_archive::{
    ArchiveFormat, BrotliWriter, Bzip2Writer, Lz4Writer, SnappyWriter, TarHeader, XzReader,
    XzWriter,
};
use oxiarc_core::error::OxiArcError;
use oxiarc_deflate::{InflateReader, TrailingPolicy};
use std::io::{self, Read};

/// Size of a TAR block, and how much of a stream decides what it holds.
pub const TAR_BLOCK: usize = 512;

const CHUNK: usize = 64 * 1024;

/// A compression format that holds exactly one stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Gzip,
    Xz,
    Bzip2,
    Zstd,
    Lz4,
    Brotli,
    Snappy,
}

/// Every codec with its file extensions, preferred one first, and the
/// one-word extensions for a TAR compressed with it.
const EXTENSIONS: &[(Codec, &[&str], &[&str])] = &[
    (Codec::Gzip, &["gz", "gzip"], &["tgz"]),
    (Codec::Xz, &["xz"], &["txz"]),
    (Codec::Bzip2, &["bz2", "bzip2"], &["tbz2", "tbz"]),
    (Codec::Zstd, &["zst", "zstd"], &["tzst"]),
    (Codec::Lz4, &["lz4"], &["tlz4"]),
    (Codec::Brotli, &["br", "brotli"], &["tbr"]),
    (Codec::Snappy, &["sz", "snappy"], &["tsz"]),
];

impl Codec {
    pub fn from_archive_format(format: ArchiveFormat) -> Option<Self> {
        Some(match format {
            ArchiveFormat::Gzip => Self::Gzip,
            ArchiveFormat::Xz => Self::Xz,
            ArchiveFormat::Bzip2 => Self::Bzip2,
            ArchiveFormat::Zstd => Self::Zstd,
            ArchiveFormat::Lz4 => Self::Lz4,
            ArchiveFormat::Brotli => Self::Brotli,
            ArchiveFormat::Snappy => Self::Snappy,
            _ => return None,
        })
    }

    pub fn archive_format(self) -> ArchiveFormat {
        match self {
            Self::Gzip => ArchiveFormat::Gzip,
            Self::Xz => ArchiveFormat::Xz,
            Self::Bzip2 => ArchiveFormat::Bzip2,
            Self::Zstd => ArchiveFormat::Zstd,
            Self::Lz4 => ArchiveFormat::Lz4,
            Self::Brotli => ArchiveFormat::Brotli,
            Self::Snappy => ArchiveFormat::Snappy,
        }
    }

    /// The codec a plain extension such as `gz` stands for.
    pub fn from_extension(extension: &str) -> Option<Self> {
        EXTENSIONS
            .iter()
            .find(|(_, plain, _)| plain.contains(&extension))
            .map(|(codec, _, _)| *codec)
    }

    /// The codec of a file name that says "compressed TAR": `x.tar.gz`,
    /// `x.tgz` and so on.
    pub fn of_compressed_tar(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        let (stem, extension) = name.rsplit_once('.')?;
        EXTENSIONS
            .iter()
            .find(|(_, plain, short)| {
                short.contains(&extension) || (plain.contains(&extension) && stem.ends_with(".tar"))
            })
            .map(|(codec, _, _)| *codec)
    }

    /// Start decoding. For xz, whose decoder is not incremental, `limit`
    /// bounds what is decoded up front.
    fn decoder<'a>(
        self,
        mut input: impl Read + 'a,
        limit: Option<u64>,
    ) -> CliResult<Box<dyn Read + 'a>> {
        Ok(match self {
            Self::Gzip => Box::new(
                InflateReader::gzip(input)
                    .multi_member(true)
                    .trailing_policy(TrailingPolicy::AllowZeros),
            ),
            Self::Bzip2 => Box::new(Blocks {
                decoder: oxiarc_bzip2::BzDecoder::new(input)?,
                block: Vec::new(),
                at: 0,
            }),
            Self::Zstd => Box::new(oxiarc_zstd::ZstdStreamDecoder::new(input)),
            Self::Lz4 => Box::new(oxiarc_lz4::Lz4FrameReader::new(input)),
            Self::Brotli => Box::new(oxiarc_brotli::BrotliDecompressor::new(input)),
            Self::Xz => {
                let mut reader = XzReader::new(input)?;
                if let Some(limit) = limit {
                    reader = reader.with_max_output(limit);
                }
                Box::new(io::Cursor::new(reader.decompress()?))
            }
            Self::Snappy => {
                // The framed format has a signature; the raw block format
                // does not, and is one block by definition.
                let mut head = [0u8; SNAPPY_SIGNATURE.len()];
                let got = read_up_to(&mut input, &mut head)?;
                if head[..got] == SNAPPY_SIGNATURE[..] {
                    Box::new(oxiarc_snappy::FrameDecoder::new(
                        io::Cursor::new(head).chain(input),
                    ))
                } else {
                    let mut data = head[..got].to_vec();
                    input.read_to_end(&mut data)?;
                    let limit = limit
                        .and_then(|l| usize::try_from(l).ok())
                        .unwrap_or(usize::MAX);
                    let raw = oxiarc_snappy::decompress_with_limit(&data, limit)
                        .map_err(OxiArcError::from)?;
                    Box::new(io::Cursor::new(raw))
                }
            }
        })
    }

    /// Decode a stream chunk by chunk, stopping as soon as `allowance` is
    /// exceeded. Returns the decoded size.
    pub fn decode_to(
        self,
        input: impl Read,
        name: &str,
        allowance: Allowance,
        mut sink: impl FnMut(&[u8]) -> CliResult<()>,
    ) -> CliResult<u64> {
        let over_budget = |error: CliError| {
            // xz and raw snappy enforce the limit themselves.
            if error
                .message()
                .is_some_and(|m| m.starts_with("memory budget exceeded"))
            {
                allowance.error(name)
            } else {
                error
            }
        };
        let mut decoder = self
            .decoder(input, allowance.bytes())
            .map_err(over_budget)?;
        let mut buffer = vec![0u8; CHUNK];
        let mut total = 0u64;
        loop {
            let got = match decoder.read(&mut buffer) {
                Ok(0) => return Ok(total),
                Ok(got) => got,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            };
            total += got as u64;
            allowance.check(name, total)?;
            sink(&buffer[..got])?;
        }
    }

    /// The first [`TAR_BLOCK`] decoded bytes, or fewer if the stream is
    /// shorter. Costs one buffer's worth of decoding, not the whole stream.
    pub fn peek(self, input: impl Read) -> CliResult<Vec<u8>> {
        if self == Self::Xz {
            return Ok(XzReader::new(input)?.decompress_prefix(TAR_BLOCK)?);
        }
        let mut decoder = self.decoder(input, None)?;
        let mut block = vec![0u8; TAR_BLOCK];
        let got = read_up_to(&mut decoder, &mut block)?;
        block.truncate(got);
        Ok(block)
    }

    /// Compress `data`. gzip also records `name` and `mtime`.
    pub fn encode(
        self,
        data: &[u8],
        level: CompressionLevel,
        name: Option<&str>,
        mtime: u32,
    ) -> CliResult<Vec<u8>> {
        let numeric = |store, best| match level {
            CompressionLevel::Store => store,
            CompressionLevel::Fast => 1,
            CompressionLevel::Normal => 6,
            CompressionLevel::Best => best,
        };
        // Without a level, the Zstandard encoder only stores. 3 is the usual
        // default; from 10 on, this encoder takes longer for no gain.
        let zstd_level = match level {
            CompressionLevel::Store => 0,
            CompressionLevel::Fast => 1,
            CompressionLevel::Normal => 3,
            CompressionLevel::Best => 9,
        };
        Ok(match self {
            Self::Gzip => {
                let mut header = GzipHeader::new();
                header.mtime = mtime;
                if let Some(name) = name {
                    header.filename = Some(name.to_string());
                }
                GzipWriter::with_header(header)
                    .level(numeric(0, 9))
                    .compress_to_vec(data)?
            }
            // The levels above 6 are many times slower and give larger files.
            Self::Xz => XzWriter::new(oxiarc_lzma::LzmaLevel::new(numeric(0, 6))).compress(data)?,
            Self::Bzip2 => Bzip2Writer::with_level(numeric(1, 9)).compress(data)?,
            Self::Zstd => oxiarc_zstd::compress_with_level(data, zstd_level)?,
            Self::Lz4 => {
                let mut output = Vec::new();
                Lz4Writer::new(&mut output).write_compressed(data)?;
                output
            }
            Self::Brotli => BrotliWriter::with_quality(u32::from(numeric(0, 11))).compress(data)?,
            Self::Snappy => SnappyWriter::new().compress(data)?,
        })
    }
}

/// Stream identifier chunk of the snappy framing format.
const SNAPPY_SIGNATURE: &[u8; 10] = b"\xff\x06\x00\x00sNaPpY";

/// Whether the first decoded block of a stream is a TAR header.
pub fn is_tar_block(block: &[u8]) -> bool {
    match <&[u8; TAR_BLOCK]>::try_from(block) {
        Ok(block) => block.iter().any(|&b| b != 0) && TarHeader::verify_checksum(block),
        Err(_) => false,
    }
}

pub fn read_up_to(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(got) => filled += got,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Adapts the block-wise bzip2 decoder to [`Read`].
struct Blocks<R: Read> {
    decoder: oxiarc_bzip2::BzDecoder<R>,
    block: Vec<u8>,
    at: usize,
}

impl<R: Read> Read for Blocks<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.at == self.block.len() {
            match self.decoder.read_block() {
                Ok(Some(block)) => {
                    self.block = block;
                    self.at = 0;
                }
                Ok(None) => return Ok(0),
                Err(OxiArcError::Io(e)) => return Err(e),
                Err(e) => return Err(io::Error::new(io::ErrorKind::InvalidData, e.to_string())),
            }
        }
        let count = buf.len().min(self.block.len() - self.at);
        buf[..count].copy_from_slice(&self.block[self.at..self.at + count]);
        self.at += count;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::{Budget, LimitArgs};

    const ALL: [Codec; 7] = [
        Codec::Gzip,
        Codec::Xz,
        Codec::Bzip2,
        Codec::Zstd,
        Codec::Lz4,
        Codec::Brotli,
        Codec::Snappy,
    ];

    fn decode(codec: Codec, packed: &[u8], name: &str, allowance: Allowance) -> CliResult<Vec<u8>> {
        let mut data = Vec::new();
        codec.decode_to(packed, name, allowance, |chunk| {
            data.extend_from_slice(chunk);
            Ok(())
        })?;
        Ok(data)
    }

    fn allowance(limit: Option<u64>) -> Allowance {
        let args = LimitArgs {
            memory_limit: limit,
            ..LimitArgs::default()
        };
        Budget::new(args.resolve()).entry(0)
    }

    #[test]
    fn every_codec_round_trips_and_peeks() {
        let data: Vec<u8> = (0..300_000u32).map(|i| (i / 7) as u8).collect();
        for codec in ALL {
            for level in [CompressionLevel::Store, CompressionLevel::Best] {
                let packed = codec.encode(&data, level, None, 0).expect("encode");
                let back = decode(codec, &packed, "x", allowance(None)).expect("decode");
                assert_eq!(back, data, "{codec:?}");
                assert_eq!(
                    codec.peek(&packed[..]).expect("peek"),
                    data[..TAR_BLOCK],
                    "{codec:?}"
                );
            }
        }
    }

    #[test]
    fn every_codec_stops_at_the_limit() {
        let bomb = vec![0u8; 3 << 20];
        for codec in ALL {
            let packed = codec
                .encode(&bomb, CompressionLevel::Normal, None, 0)
                .expect("encode");
            let error = decode(codec, &packed, "bomb", allowance(Some(65_536)))
                .expect_err("over the limit");
            assert!(error.is_limit(), "{codec:?}: {error}");
            assert!(error.to_string().contains("memory-limit"), "{error}");
        }
    }

    #[test]
    fn truncated_streams_are_errors() {
        let data: Vec<u8> = (0..100_000u32)
            .map(|i| (i.wrapping_mul(i) / 3) as u8)
            .collect();
        for codec in ALL {
            let packed = codec
                .encode(&data, CompressionLevel::Normal, None, 0)
                .expect("encode");
            let cut = &packed[..packed.len() / 2];
            assert!(
                decode(codec, cut, "x", allowance(None)).is_err(),
                "{codec:?}"
            );
        }
    }

    #[test]
    fn compressed_tar_names() {
        for (name, codec) in [
            ("a.tar.gz", Some(Codec::Gzip)),
            ("A.TGZ", Some(Codec::Gzip)),
            ("dir/b.tar.zst", Some(Codec::Zstd)),
            ("b.tzst", Some(Codec::Zstd)),
            ("c.txz", Some(Codec::Xz)),
            ("d.tbz2", Some(Codec::Bzip2)),
            ("e.tar.br", Some(Codec::Brotli)),
            ("f.tar.sz", Some(Codec::Snappy)),
            ("g.gz", None),
            ("tar.gz", None),
            ("h.tar", None),
        ] {
            assert_eq!(Codec::of_compressed_tar(name), codec, "{name}");
        }
    }

    #[test]
    fn raw_snappy_is_decoded_too() {
        let raw = oxiarc_snappy::compress(b"no frame around this");
        let back = decode(Codec::Snappy, &raw, "x", allowance(None)).expect("decode");
        assert_eq!(back, b"no frame around this");
    }
}
