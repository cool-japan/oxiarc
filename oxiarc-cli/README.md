
# oxiarc-cli [Stable]

Command-line interface for OxiArc - The Oxidized Archiver.

[![Crates.io](https://img.shields.io/crates/v/oxiarc-cli.svg)](https://crates.io/crates/oxiarc-cli)
![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)
![Status](https://img.shields.io/badge/status-Stable-brightgreen)

**Version: 0.5.0 (Unreleased) | 196 tests passing**


## Features

- List, extract, create, append to, convert, and test archives in ZIP, GZIP, TAR, LZH, XZ, 7z, CAB, LZ4, Zstandard, Bzip2, Brotli, Snappy, and ISO 9660 formats
- `cat`, `put` and `exec`: read, store and transform single entries through pipes, without temporary files; everything not touched is copied as it is stored
- A compressed TAR (`.tar.gz`, `.tgz`, `.tar.zst`, …) is one archive for every command
- Extraction never writes outside the output directory, not even through symbolic links
- Permissions, modification times and links survive `create`, `add`, `convert` and `extract -p`, in every time zone
- `create --reproducible` and `convert --reproducible`: same input, same bytes (`SOURCE_DATE_EPOCH` is honoured)
- EPUB, OpenDocument and ASiC-E are written with `mimetype` first and stored; DOCX, XLSX, PPTX, JAR, KMZ, CBZ and wheels are accepted as ZIP
- `--limit KEY=VALUE` and `--strict-limits` against decompression bombs, checked against the bytes actually unpacked
- JSON output of `list`, `info`, `detect`, `test` and `exec`; documented [exit codes](#exit-codes)
- Results go to stdout, messages to stderr; `-` stands for stdin or stdout; a reader that closes the pipe early is not an error
- Dry-run mode for previewing operations; opt-in progress bar on `extract` (`--progress`/`-P`)
- Global `--quiet`/`-q` and `--color {auto,always,never}` flags
- Shell completions for bash, zsh, fish, PowerShell; `man/` troff man pages for every subcommand
- `convert` refuses to silently overwrite an existing output file
- `detect`/`info` also recognise PNG, JPEG and TIFF images by magic (a CLI-layer fallback over `oxiarc-png`/`oxiarc-jpeg`/`oxiarc-tiff`, never a new archive format) and print their dimensions/colour type/bit depth/resolution/compression, plus a chunk/segment/IFD summary for `info`; every other subcommand refuses an image with a clear "not an archive" error

All features are implemented and tested. API is stable.

A Pure Rust CLI tool for working with archive files. Supports listing, extracting, creating, appending to, converting, and testing ZIP, GZIP, TAR, LZH, XZ, 7z, CAB, LZ4, Zstandard, Bzip2, Brotli, Snappy, and ISO 9660 archives. Includes dry-run mode for previewing operations without writing files.

## Installation

```bash
# From crates.io, compiled on your computer
cargo install oxiarc-cli

# With Homebrew (macOS and Linux): the finished program
brew install cool-japan/tap/oxiarc

# Build from source
cargo build --release -p oxiarc-cli

# Install what you built
cargo install --path oxiarc-cli

# Or run directly
cargo run -p oxiarc-cli -- list archive.zip
```

The [release page](https://github.com/cool-japan/oxiarc/releases) has the finished program for macOS (Apple silicon and
Intel) and for Linux (x86_64 and aarch64), with man pages and shell completions. The one for Linux is static: it runs on
every distribution, whatever its C library is.

## Shell Completions

oxiarc provides shell completion scripts for bash, zsh, fish, and PowerShell.

### Installing Completions

**Bash:**
```bash
# Generate completion script
oxiarc completion bash > oxiarc.bash

# Install (choose one location):
sudo cp oxiarc.bash /etc/bash_completion.d/
# or
cp oxiarc.bash ~/.local/share/bash-completion/completions/

# Or add to your .bashrc:
echo 'source /path/to/oxiarc.bash' >> ~/.bashrc
```

**Zsh:**
```bash
# Generate completion script
oxiarc completion zsh > _oxiarc

# Install to a directory in your $fpath
# For example, if /usr/local/share/zsh/site-functions is in your fpath:
sudo cp _oxiarc /usr/local/share/zsh/site-functions/
# or for user-only installation:
mkdir -p ~/.zsh/completions
cp _oxiarc ~/.zsh/completions/
echo 'fpath=(~/.zsh/completions $fpath)' >> ~/.zshrc
echo 'autoload -Uz compinit && compinit' >> ~/.zshrc
```

**Fish:**
```bash
# Generate completion script
oxiarc completion fish > oxiarc.fish

# Install
mkdir -p ~/.config/fish/completions
cp oxiarc.fish ~/.config/fish/completions/
```

**PowerShell:**
```powershell
# Generate completion script
oxiarc completion powershell > _oxiarc.ps1

# Add to your PowerShell profile
# Find your profile location with: $PROFILE
# Then add this line to your profile:
# . /path/to/_oxiarc.ps1
```

## Commands

### list (l)

List contents of an archive:

```bash
# Simple listing
oxiarc list archive.zip

# Verbose with sizes and compression ratios
oxiarc list -v archive.zip

# JSON, in the order of the archive instead of by name
oxiarc list --json --sort none book.epub
```

Each JSON entry has `name`, `index` (position in the archive), `type`
(`file`, `directory`, `symlink`, `hardlink`, `other`), `size`,
`compressed_size`, `method`, `modified`, `crc32`, `mode`, `link_target` and
`encrypted`, among others.

**Output (verbose):**
```
Archive: archive.zip (ZIP)

      Size Compressed  Ratio   Method  Name
------------------------------------------------------------
      1234        567  54.1%  Deflate  readme.txt
      5678       1234  78.3%  Deflate  src/main.rs
         0          0      -   Stored  d images/
------------------------------------------------------------
      6912       1801  73.9%          2 files
```

### extract (x)

Extract files from an archive:

```bash
# Extract all to current directory
oxiarc extract archive.zip

# Extract to specific directory
oxiarc extract archive.zip -o output_dir/

# Dry-run mode (preview without writing)
oxiarc extract archive.zip --dry-run

# Extract specific files, directories or patterns
oxiarc extract archive.zip file1.txt docs '*.xml'

# Restore permissions and modification times
oxiarc extract -p archive.zip

# A compressed TAR is unpacked completely; --outer-only stops at the .tar
oxiarc extract backup.tar.gz
oxiarc extract --outer-only backup.tar.gz

# Something from a stranger
oxiarc extract --strict-limits upload.zip -o output_dir/

# Show a progress bar while extracting (opt-in, off by default)
oxiarc extract archive.zip --progress
```

Links that lead outside the output directory are not created unless
`--allow-external-links` is given, and nothing is ever written *through* a
symbolic link, including one that was there before. An entry that is refused
is reported, the rest is extracted, and the exit code is 1.

Names are made safe first: `..`, a leading `/` and drive letters in front are
dropped. Names that Windows reserves, such as `NUL.txt`, and names ending in a
dot or a space get a `_`, on Windows also in the place of a colon. With
`--strict-names`, such entries are refused instead.

### cat

Write the content of entries to stdout, and nothing else:

```bash
oxiarc cat book.epub META-INF/container.xml
oxiarc cat invoices.zip 'inv-*.xml'
curl -s https://example.com/data.json.zst | oxiarc cat - | jq .
```

### put

Store stdin or a file under a given name. An entry of that name is replaced
where it is; otherwise the new one goes to the end. The archive is created if
it does not exist:

```bash
generate-report | oxiarc put archive.zip reports/today.txt
oxiarc put archive.zip reports/logo.png ./logo.png
```

All other entries are copied without recompressing them. The new archive
takes the place of the old one only when it is complete, so an interruption
cannot damage it.

### exec

Run a command on the content of each file. It gets the content on stdin;
`{}` in its arguments stands for the entry name, and `OXIARC_ARCHIVE` and
`OXIARC_ENTRY` are set in its environment. No shell is involved.

```bash
# Check every XML file; the exit code is the highest of all
oxiarc exec invoices.zip -I '*.xml' -- xmllint --noout -

# Four at a time; output stays in archive order, with the name on every line
oxiarc exec logs.tar.gz -j 4 --prefix -- grep -c ERROR

# Replace contents by what the command prints
oxiarc exec -i book.epub -I '*.opf' -- sed 's/draft/final/'
oxiarc exec -o new.epub book.epub -I '*.opf' -- sed 's/draft/final/'
```

With `-i` and `-o`, nothing is written if any command fails. Directories and
links are never passed to the command. If no file matches, that is an error
(exit code 1), so that a misspelt pattern does not look like success. `--json`
reports exit code and output for each entry.

### create (c)

```bash
oxiarc create archive.zip file1.txt dir/
oxiarc create backup.tar.zst dir/ --exclude .DS_Store --exclude '*.log'
oxiarc create book.epub book/                # contents of book/, mimetype first
git ls-files -z | oxiarc create source.zip --files-from - -0 --prefix source-1.0
oxiarc create release.zip -C build/out bin share
oxiarc create - -f tar.gz dir/ | ssh host 'cat > dir.tar.gz'
```

`--reproducible` makes the result depend on names and contents only: entries
are sorted, all times are `SOURCE_DATE_EPOCH` or 1980-01-01, permissions are
0644 or 0755, and no owner is recorded.

### add

Add files to an existing ZIP, TAR, LZH or compressed TAR:

```bash
oxiarc add archive.zip newfile.txt
```

In ZIP and LZH, a file replaces the entry of the same name. In TAR it is
appended, and the last entry of a name counts. Archives with encrypted entries
are refused by `add`, `put` and `exec -i`/`-o`.

### test (t)

```bash
oxiarc test archive.zip
oxiarc test --json archive.zip
```

A damaged archive gives exit code 3.

### info (i)

Show detailed information about an archive:

```bash
oxiarc info archive.zip
```

**Output:**
```
Archive Information
===================
File: archive.zip
Format: ZIP
Size: 12345 bytes
MIME type: application/zip

Contents:
  Files: 5
  Directories: 2
  Total size: 45678 bytes
  Compressed size: 12000 bytes
  Compression ratio: 73.7%
```

`info` also recognises PNG, JPEG and TIFF files (they are not archives, but
`oxiarc-archive` correctly reports them as `Unknown`, so this CLI checks for
them as a fallback — see [Format Support](#format-support)):

```bash
oxiarc info photo.jpg
```

```
Image Information
==================
File: photo.jpg
Format: JPEG image
Size: 45678 bytes

Dimensions: 1920x1080
Colour type: Rgb (3 components)
Bit depth: 8-bit
Compression: Baseline/Huffman

Segments:
  SOI
  APPn: 16 bytes
  DQT: 67 bytes
  DQT: 67 bytes
  SOF0 (baseline): 17 bytes
  DHT: 31 bytes
  DHT: 181 bytes
  SOS: 12 bytes header, then entropy-coded data
```

`Colour type` is the *output* colour space the decoder will hand back
(`Rgb` for a normal 3-component JPEG), not the `YCbCr` the samples are
stored in; the segment list stops at `SOS`, since everything past it is
entropy-coded scan data that only the real decoder can walk.

### detect

Detect the format of a file:

```bash
oxiarc detect unknown_file.bin
```

**Output:**
```
File: unknown_file.bin
Format: GZIP
Extension: .gz
MIME type: application/gzip
Magic bytes: [1F, 8B, 08, 00, ...]
Type: Compression (single file)
```

Against a PNG/JPEG/TIFF file, `detect` prints its dimensions, colour type/bit
depth and compression instead of the extension/MIME/magic-bytes block above:

```
File: image.png
Format: PNG image
Dimensions: 800x600
Colour type: Rgba
Bit depth: 8-bit
Compression: Deflate (zlib)
Type: Image (not an archive)
```

### convert

Convert an archive from one format to another:

```bash
oxiarc convert archive.lzh output.zip
oxiarc convert archive.7z output.zip -l best
```

Permissions, modification times and links are kept as far as the output format
has them. `convert --reproducible` brings an archive made by another tool into
the form that `create --reproducible` writes.

`convert` refuses to overwrite an existing output file — remove it first if
you want to re-run a conversion.

## Man Pages

Generate mandoc-format man pages for every subcommand:

```bash
oxiarc man ./man
```

Pre-generated pages ship under [`man/`](man/) in this crate.

## Format Support

| Format | list | extract | info | detect | create |
|--------|------|---------|------|--------|--------|
| ZIP | Yes | Yes | Yes | Yes | Yes |
| GZIP | Yes | Yes | Yes | Yes | Yes |
| TAR | Yes | Yes | Yes | Yes | Yes |
| LZH | Yes | Yes | Yes | Yes | Yes |
| XZ | Yes | Yes | Yes | Yes | Yes |
| 7z | Yes | Yes | Yes | Yes | No |
| CAB | Yes | Yes | Yes | Yes | No |
| LZ4 | Yes | Yes | Yes | Yes | Yes |
| Zstandard | Yes | Yes | Yes | Yes | Yes |
| Bzip2 | Yes | Yes | Yes | Yes | Yes |
| Brotli | Yes | Yes | Yes | Yes | Yes |
| Snappy | Yes | Yes | Yes | Yes | Yes |
| ISO 9660 | Yes | Yes | Yes | Yes | No |
| PNG / JPEG / TIFF | No | No | Yes | Yes | No |

Compressed TARs (`.tar.gz`/`.tgz`, `.tar.xz`, `.tar.bz2`, `.tar.zst`,
`.tar.lz4`, `.tar.br`, `.tar.sz`) are supported by every command.

`add`, `put` and `exec -i`/`-o` change ZIP, TAR, compressed TAR and LZH.

These extensions are written as ZIP: `.zip`, `.epub`, `.docx`, `.xlsx`,
`.pptx`, `.odt`, `.ods`, `.odp`, `.jar`, `.kmz`, `.cbz`, `.asice`, `.whl`.
Brotli has no signature; without a `.br` extension it needs `--format br`.

## Patterns

Entry names, `-I`/`--include` and `-X`/`--exclude` work the same way in every
command. An argument is first compared with the names as they are, so
`[Content_Types].xml` means just that. Only if there is no such entry is it
read as a glob, in which `*` and `?` also match `/`: `*.txt` finds
`a/b/c.txt`. In a list of entries to extract or show, a directory stands for
everything in it.

## Limits

| `--limit` | What it limits | `--strict-limits` |
|-----------|----------------|-------------------|
| `entries=N` | Number of entries | 10000 |
| `entry-bytes=SIZE` | Unpacked size of one entry | 256 MiB |
| `total-bytes=SIZE` | Unpacked size of everything | 1 GiB |
| `ratio=N` | Unpacked size divided by packed size (from 1 MiB on) | 200 |
| `depth=N` | Archives within archives, counted through `exec` | 3 |

`--limit` can be repeated, takes sizes like `100M`, and takes `none` to lift
one limit of the strict set. Sizes are counted while unpacking, whatever the
archive claims. `--memory-limit SIZE` is the older name of `entry-bytes`.

PNG/JPEG/TIFF are recognised by `detect`/`info` only — an image is neither
an archive nor a bare compression stream, so `list`/`extract`/`test`/
`convert`/`add` refuse one with a clear "this looks like a PNG/JPEG/TIFF
image, not an archive" error rather than a bare "unrecognized format"
message. This recognition is a CLI-layer fallback (via `oxiarc-png`/
`oxiarc-jpeg`/`oxiarc-tiff` directly) and never extends
`oxiarc_archive::ArchiveFormat` itself.

## Examples

```bash
# List a ZIP archive
oxiarc l archive.zip

# Extract GZIP file
oxiarc x data.gz -o ./

# Show info about LZH archive
oxiarc i legacy.lzh

# Detect format
oxiarc detect mystery.bin

# Verbose listing of TAR
oxiarc list -v backup.tar

# List contents of an ISO 9660 image
oxiarc list disc.iso

# Show info about an ISO image
oxiarc info disc.iso

# Detect ISO 9660 image
oxiarc detect disc.iso

# Extract with a limit
oxiarc extract --limit total-bytes=1G large_archive.zip -o ./output/
```

## Exit Codes

| Code | Meaning |
|------|---------|
| 0 | Success |
| 1 | The input could not be processed (unknown format, damaged data, a limit exceeded), some entries were refused, or nothing matched |
| 2 | Wrong usage, an archive format the command does not support, or a wrong or missing password |
| 3 | `test`: the archive did not pass |
| 4 | Input/output error: a missing file, no permission, a full disk |

`exec` passes on the highest exit code of the commands it ran: 128+N for one
killed by signal N, 127 for one that was not found, 126 for one that could not
be started.

When the reader of a pipe closes it early (`oxiarc list a.zip | head -1`),
`oxiarc` ends quietly with code 0.

`detect` exits 0 even for unknown data and prints `Format: Unknown`; reporting
that is its job. All other commands exit 1 for an unrecognised format, with
the message on stderr and nothing on stdout.

Archives are written to a temporary file next to the target, which is renamed
when it is complete. Interrupting `oxiarc` with Ctrl-C therefore never leaves
a half-written archive, though it can leave a file ending in `.tmp`.

## Error Messages

```
Error: Invalid magic number: expected [50, 4B], found [00, 00]
Error: Unsupported compression method: LZMA
Error: checksum mismatch: expected 0xabcd1234, computed 0x12345678
Error: Corrupted data at offset 1234
Error: unsupported or unrecognized archive format for mystery.bin: Unknown
```

## Usage with Pipes

```bash
# A single-file format from stdin goes to stdout
cat data.xz | oxiarc extract - > data.txt
oxiarc extract file.gz -o - | less

# Every reading command accepts "-"
cat archive.zip | oxiarc list -
cat archive.zip | oxiarc test -
cat archive.zip | oxiarc info -
cat archive.zip | oxiarc detect -

# Take an entry out, transform it, put the result back
oxiarc cat docs.zip page.html | tidy -q | oxiarc put docs.zip page.html
```

## Build Options

```bash
# Release build with optimizations
cargo build --release -p oxiarc-cli

# Debug build
cargo build -p oxiarc-cli

# With all features
cargo build --release -p oxiarc-cli --all-features
```

## Dependencies

- `clap` - Command-line argument parsing
- `oxiarc-archive` - Archive format handling
- `oxiarc-core` - Core types and traits
- `jiff` - Time zones (ZIP and LZH store local time)

## License

Apache-2.0
