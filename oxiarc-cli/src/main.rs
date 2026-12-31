//! OxiArc CLI - The Oxidized Archiver
//!
//! A Pure Rust archive utility supporting ZIP, GZIP, TAR, LZH, XZ, 7z, CAB, LZ4, Zstd, Bzip2, Brotli, and Snappy formats.

mod archive_io;
mod atomic;
mod codec;
mod collect;
mod commands;
mod error;
mod image_probe;
mod limits;
mod listing;
mod output;
mod pack;
mod rewrite;
mod safe_write;
mod select;
mod style;
mod timeutil;
mod utils;
mod windows;

use archive_io::OpenOptions;
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::{Shell, generate};
use collect::CollectArgs;
use commands::SortBy;
use error::{CliError, CliResult};
use limits::LimitArgs;
use output::Out;
use pack::{CompressionLevel, OutputFormat};
use safe_write::OverwriteMode;
use select::Selection;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use style::{ColorChoice, Styler};

#[derive(Parser)]
#[command(name = "oxiarc")]
#[command(
    author,
    version,
    about = "The Oxidized Archiver - Pure Rust archive utility"
)]
#[command(long_about = "
OxiArc is a Pure Rust implementation of common archive formats.
Supported formats: ZIP, GZIP, TAR, LZH, XZ, 7z, LZ4, Zstd, Bzip2, Brotli, Snappy
A compressed TAR (.tar.gz, .tgz, .tar.zst, ...) is treated as one archive.
The detect and info subcommands additionally recognise PNG, JPEG and TIFF images by magic.

Examples:
  oxiarc list archive.zip
  oxiarc list --json --sort none book.epub
  oxiarc extract archive.zip -o dir
  oxiarc extract backup.tar.gz
  oxiarc extract --outer-only backup.tar.gz
  oxiarc extract --password secret --lenient archive.zip
  oxiarc extract --strict-limits upload.zip -o dir
  cat data.xz | oxiarc extract - > data.txt
  oxiarc create archive.zip file1.txt file2.txt
  oxiarc create backup.tar.zst dir/ --exclude .DS_Store
  oxiarc create --reproducible book.epub book/
  oxiarc add archive.zip newfile.txt
  oxiarc convert archive.7z output.zip
  oxiarc cat invoices.zip 'inv-*.xml'
  generate-report | oxiarc put archive.zip reports/today.txt
  oxiarc exec invoices.zip -I '*.xml' -- xmllint --noout -
  oxiarc exec -i book.epub -I '*.opf' -- sed 's/draft/final/'
  oxiarc test archive.lzh
  oxiarc info --json image.png
  oxiarc detect photo.jpg
  oxiarc man ./man

Patterns: a name is first compared as it is, and only if no entry has that
name is it read as a glob. In a glob, * and ? also match /.
")]
#[command(after_help = "\
Exit codes:
  0  success (also when the reader of a pipe closes it early)
  1  the input could not be processed, or nothing matched
  2  wrong usage, or a wrong or missing password
  3  the archive did not pass (test)
  4  input/output error, such as a missing file
exec passes on the highest exit code of the commands it ran.")]
/// Top-level parsed command line for the `oxiarc` binary.
pub struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Control color output
    #[arg(long, value_enum, default_value_t = ColorChoice::Auto, global = true)]
    color: ColorChoice,

    /// Suppress non-error output
    #[arg(short = 'q', long, global = true)]
    quiet: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// List contents of an archive
    #[command(alias = "l")]
    List {
        /// Archive file to list (use "-" for stdin)
        archive: String,

        /// Show verbose output
        #[arg(short, long)]
        verbose: bool,

        /// Output as JSON (machine-readable)
        #[arg(short, long)]
        json: bool,

        /// Display as directory tree
        #[arg(short = 'T', long)]
        tree: bool,

        /// Sort entries by: name, size, date, or ratio; or none, to keep the
        /// order of the archive
        #[arg(short, long, value_enum, default_value = "name")]
        sort: SortBy,

        /// Reverse sort order
        #[arg(short = 'r', long)]
        reverse: bool,

        #[command(flatten)]
        filter: FilterArgs,

        /// Format of the input, if it cannot be recognised (br, snappy)
        #[arg(short, long, value_enum)]
        format: Option<OutputFormat>,

        /// Continue on corruption when reading the archive (emit warnings to stderr)
        #[arg(long)]
        lenient: bool,

        #[command(flatten)]
        limits: LimitArgs,
    },

    /// Extract files from an archive
    #[command(alias = "x")]
    #[command(group = clap::ArgGroup::new("overwrite_mode").multiple(false))]
    Extract {
        /// Archive file to extract (use "-" for stdin)
        archive: String,

        /// Output directory [default: the current one]. Use "-" for stdout with
        /// single-file formats, which is also the default when such a stream
        /// comes from stdin
        #[arg(short, long)]
        output: Option<String>,

        /// Files to extract (all if empty): names, directories or globs
        files: Vec<String>,

        #[command(flatten)]
        filter: FilterArgs,

        /// Show verbose output
        #[arg(short, long)]
        verbose: bool,

        /// Show progress bar (opt-in; off by default)
        #[arg(short = 'P', long)]
        progress: bool,

        /// Format of the input, if it cannot be recognised (br, snappy)
        #[arg(short, long, value_enum)]
        format: Option<OutputFormat>,

        /// Always overwrite existing files (default behavior)
        #[arg(long, group = "overwrite_mode")]
        overwrite: bool,

        /// Skip extraction if file already exists
        #[arg(long, group = "overwrite_mode")]
        skip_existing: bool,

        /// Prompt user before overwriting each file
        #[arg(long, group = "overwrite_mode")]
        prompt: bool,

        /// Preserve file timestamps (modification time)
        #[arg(short = 't', long)]
        preserve_timestamps: bool,

        /// Preserve file permissions (Unix mode)
        #[arg(long)]
        preserve_permissions: bool,

        /// Preserve all metadata (timestamps and permissions)
        #[arg(short = 'p', long)]
        preserve: bool,

        /// Dry run: show what would be extracted without writing files
        #[arg(short = 'n', long)]
        dry_run: bool,

        /// Password for encrypted entries (prompts interactively if omitted)
        #[arg(long)]
        password: Option<String>,

        /// Refuse to extract entries whose basename is a Windows reserved name
        /// (CON, NUL, COM1.., LPT1..). Default: append '_' to the stem.
        #[arg(long)]
        strict_names: bool,

        /// Also create links that lead outside the output directory (absolute, or
        /// up with ".."). Only for archives you trust
        #[arg(long)]
        allow_external_links: bool,

        /// Turn a compressed TAR into a TAR instead of extracting its contents
        #[arg(long)]
        outer_only: bool,

        /// Continue on corruption (CRC mismatch, bad TAR checksum, etc.) with warnings instead of errors
        #[arg(long)]
        lenient: bool,

        #[command(flatten)]
        limits: LimitArgs,
    },

    /// Write the content of entries to stdout
    Cat {
        /// Archive file to read (use "-" for stdin)
        archive: String,

        /// Entries to write, in archive order: names, directories or globs.
        /// Without any, all files; for a single-file format, its content
        entries: Vec<String>,

        /// Format of the input, if it cannot be recognised (br, snappy)
        #[arg(short, long, value_enum)]
        format: Option<OutputFormat>,

        /// Password for encrypted entries (prompts interactively if omitted)
        #[arg(long)]
        password: Option<String>,

        #[command(flatten)]
        limits: LimitArgs,
    },

    /// Store stdin or a file in an archive under a given name
    Put {
        /// Archive to change (ZIP, TAR, LZH or compressed TAR); created if missing
        archive: String,

        /// Name of the entry. An entry of this name is replaced where it is;
        /// otherwise a new one is added at the end
        entry: String,

        /// File with the content (use "-" for stdin)
        #[arg(default_value = "-")]
        file: String,

        /// Compression level
        #[arg(short = 'l', long, value_enum, default_value = "normal")]
        compression: CompressionLevel,
    },

    /// Run a command on the content of each file in an archive
    #[command(after_help = "\
The command gets the content on stdin. {} in its arguments stands for the entry
name; OXIARC_ARCHIVE and OXIARC_ENTRY are set in its environment. No shell is
involved. Directories and links are skipped. With -i or -o, the output of the
command becomes the new content, and nothing is written if any command fails.

The exit code is the highest one of all commands: 128+N if killed by signal N,
127 if the command was not found, 126 if it could not be started.

Examples:
  oxiarc exec invoices.zip -I '*.xml' -- xmllint --noout -
  oxiarc exec -i book.epub -I '*.opf' -- sed 's/draft/final/'
  oxiarc exec logs.tar.gz -j 4 --prefix -- grep -c ERROR")]
    Exec {
        /// Archive file to read (use "-" for stdin)
        archive: String,

        #[command(flatten)]
        filter: FilterArgs,

        /// Replace each content by the output of the command
        #[arg(short, long, conflicts_with = "output")]
        in_place: bool,

        /// Format of the input, if it cannot be recognised (br, snappy)
        #[arg(short, long, value_enum)]
        format: Option<OutputFormat>,

        /// Like --in-place, but write the changed archive to OUT (use "-" for stdout)
        #[arg(short, long, value_name = "OUT")]
        output: Option<String>,

        /// Number of commands to run at the same time (0: one per processor).
        /// Output stays in archive order
        #[arg(short, long, value_name = "N", default_value_t = 1)]
        jobs: usize,

        /// Start no further commands once one has failed
        #[arg(long)]
        fail_fast: bool,

        /// Put the entry name in front of every line of output
        #[arg(long, conflicts_with = "json")]
        prefix: bool,

        /// Report exit code and output of each command as JSON
        #[arg(long)]
        json: bool,

        /// Password for encrypted entries (prompts interactively if omitted)
        #[arg(long)]
        password: Option<String>,

        #[command(flatten)]
        limits: LimitArgs,

        /// Command and its arguments, after "--"
        #[arg(last = true, required = true, value_name = "CMD")]
        command: Vec<OsString>,
    },

    /// Test archive integrity
    #[command(alias = "t")]
    Test {
        /// Archive file to test (use "-" for stdin)
        archive: String,

        /// Show verbose output
        #[arg(short, long)]
        verbose: bool,

        /// Output as JSON (machine-readable)
        #[arg(short, long)]
        json: bool,

        /// Format of the input, if it cannot be recognised (br, snappy)
        #[arg(short, long, value_enum)]
        format: Option<OutputFormat>,

        /// Password for encrypted entries (prompts interactively if omitted)
        #[arg(long)]
        password: Option<String>,

        #[command(flatten)]
        limits: LimitArgs,
    },

    /// Create a new archive
    #[command(alias = "c")]
    Create {
        /// Output archive file (use "-" for stdout)
        archive: String,

        /// Files to add to the archive. For .epub, .od? and .asice, the contents
        /// of a single directory go to the top level
        files: Vec<PathBuf>,

        /// Archive format (required for stdout; otherwise taken from the name)
        #[arg(short, long, value_enum)]
        format: Option<OutputFormat>,

        /// Compression level
        #[arg(short = 'l', long, value_enum, default_value = "normal")]
        compression: CompressionLevel,

        /// Files smaller than this (bytes) are stored, not compressed (ZIP only; 0 disables)
        #[arg(long, default_value_t = 0)]
        compress_threshold: u64,

        #[command(flatten)]
        collect: CollectArgs,

        /// Make the result depend on names and contents only: entries in name
        /// order, times from SOURCE_DATE_EPOCH or 1980-01-01, permissions 0644/0755
        #[arg(long)]
        reproducible: bool,

        /// Verbose output
        #[arg(short, long)]
        verbose: bool,

        /// Dry run: show what would be done without creating the archive
        #[arg(short = 'n', long)]
        dry_run: bool,
    },

    /// Add files to an existing archive (ZIP, TAR, LZH, compressed TAR)
    ///
    /// In ZIP and LZH, a file replaces the entry of the same name. In TAR it is
    /// appended, and the last entry of a name counts.
    Add {
        /// Existing archive file to add to
        archive: String,

        /// Files to add to the archive
        files: Vec<PathBuf>,

        /// Compression level (used when the archive format supports it)
        #[arg(short = 'l', long, value_enum, default_value = "normal")]
        compression: CompressionLevel,

        /// Verbose output
        #[arg(short, long)]
        verbose: bool,

        /// Dry run: show planned changes without modifying the archive
        #[arg(short = 'n', long)]
        dry_run: bool,
    },

    /// Show information about an archive, or a PNG/JPEG/TIFF image
    #[command(alias = "i")]
    Info {
        /// Archive or image file to inspect (use "-" for stdin)
        archive: String,

        /// Output as JSON (machine-readable)
        #[arg(short, long)]
        json: bool,

        /// Format of the input, if it cannot be recognised (br, snappy)
        #[arg(short, long, value_enum)]
        format: Option<OutputFormat>,
    },

    /// Detect archive format, or a PNG/JPEG/TIFF image
    Detect {
        /// File to detect (use "-" for stdin)
        file: String,

        /// Output as JSON (machine-readable)
        #[arg(short, long)]
        json: bool,
    },

    /// Convert archive to another format
    Convert {
        /// Input archive file (use "-" for stdin)
        input: String,

        /// Output archive file (use "-" for stdout)
        output: String,

        /// Output format - auto-detected from extension if not specified
        #[arg(short, long, value_enum)]
        format: Option<OutputFormat>,

        /// Compression level for output
        #[arg(short = 'l', long, value_enum, default_value = "normal")]
        compression: CompressionLevel,

        /// Make the result depend on names and contents only, as for create
        #[arg(long)]
        reproducible: bool,

        /// Password for encrypted entries (prompts interactively if omitted).
        /// The output is not encrypted
        #[arg(long)]
        password: Option<String>,

        #[command(flatten)]
        limits: LimitArgs,

        /// Verbose output
        #[arg(short, long)]
        verbose: bool,
    },

    /// Generate shell completion scripts
    #[command(hide = true)]
    Completion {
        /// Shell to generate completions for
        #[arg(value_enum)]
        shell: Shell,
    },

    /// Generate man pages for all subcommands
    Man {
        /// Directory to write man pages into (default: ./man)
        out_dir: Option<PathBuf>,
    },
}

#[derive(clap::Args)]
struct FilterArgs {
    /// Include only entries matching this name or glob (*.txt, src/*). Repeatable
    #[arg(short = 'I', long, value_name = "GLOB")]
    include: Vec<String>,

    /// Exclude entries matching this name or glob. Repeatable
    #[arg(short = 'X', long, value_name = "GLOB")]
    exclude: Vec<String>,
}

impl FilterArgs {
    fn selection<'a>(&'a self, names: &'a [String]) -> Selection<'a> {
        Selection {
            names,
            include: &self.include,
            exclude: &self.exclude,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let styler = Styler::new(cli.color);
    let mut out = Out::new(cli.quiet);

    // Some results are followed by an error (`test`), so they have to come
    // out before the error is reported.
    let result = run(cli.command, &mut out, &styler);
    let flushed = out.flush();
    let Err(error) = result.and(flushed) else {
        return ExitCode::SUCCESS;
    };
    if let Some(message) = error.message() {
        output::note(format_args!("{}: {message}", styler.error("Error")));
    }
    ExitCode::from(u8::try_from(error.code()).unwrap_or(u8::MAX))
}

fn run(command: Commands, out: &mut Out, styler: &Styler) -> CliResult<()> {
    match command {
        Commands::List {
            archive,
            verbose,
            json,
            tree,
            sort,
            reverse,
            filter,
            format,
            lenient,
            limits,
        } => {
            let args = commands::list::ListArgs {
                archive: &archive,
                format,
                verbose,
                json,
                tree,
                sort_by: sort,
                reverse,
                selection: filter.selection(&[]),
                lenient,
                limits: limits.resolve(),
            };
            commands::list::cmd_list(&args, out, styler)
        }
        Commands::Extract {
            archive,
            output,
            files,
            filter,
            verbose,
            progress,
            format,
            overwrite: _,
            skip_existing,
            prompt,
            preserve_timestamps,
            preserve_permissions,
            preserve,
            dry_run,
            password,
            strict_names,
            allow_external_links,
            outer_only,
            lenient,
            limits,
        } => {
            let args = commands::extract::ExtractArgs {
                archive: &archive,
                output: output.as_deref(),
                selection: filter.selection(&files),
                verbose,
                progress,
                format,
                overwrite: if prompt {
                    OverwriteMode::Prompt
                } else if skip_existing {
                    OverwriteMode::Never
                } else {
                    OverwriteMode::Always
                },
                preserve_times: preserve_timestamps || preserve,
                preserve_modes: preserve_permissions || preserve,
                dry_run,
                password,
                strict_names,
                allow_external_links,
                outer_only,
                lenient,
                limits: limits.resolve(),
            };
            commands::extract::cmd_extract(args, out, styler)
        }
        Commands::Cat {
            archive,
            entries,
            format,
            password,
            limits,
        } => {
            let options = OpenOptions {
                format,
                password,
                limits: limits.resolve(),
                ..OpenOptions::default()
            };
            commands::cat::cmd_cat(&archive, &entries, options, out)
        }
        Commands::Put {
            archive,
            entry,
            file,
            compression,
        } => commands::put::cmd_put(&archive, &entry, &file, compression, out),
        Commands::Exec {
            archive,
            filter,
            in_place,
            format,
            output,
            jobs,
            fail_fast,
            prefix,
            json,
            password,
            limits,
            command,
        } => {
            if in_place && archive == "-" {
                return Err(CliError::usage(
                    "standard input cannot be changed in place; use -o",
                ));
            }
            let output = if in_place {
                Some(archive.clone())
            } else {
                output
            };
            let args = commands::exec::ExecArgs {
                archive: &archive,
                selection: filter.selection(&[]),
                options: OpenOptions {
                    format,
                    password,
                    limits: limits.resolve(),
                    ..OpenOptions::default()
                },
                output: output.as_deref(),
                jobs,
                fail_fast,
                prefix,
                json,
                command: &command,
            };
            commands::exec::cmd_exec(args, out)
        }
        Commands::Test {
            archive,
            verbose,
            json,
            format,
            password,
            limits,
        } => {
            let args = commands::test::TestArgs {
                archive: &archive,
                verbose,
                json,
                format,
                password,
                limits: limits.resolve(),
            };
            commands::test::cmd_test(args, out, styler)
        }
        Commands::Create {
            archive,
            files,
            format,
            compression,
            compress_threshold,
            collect,
            reproducible,
            verbose,
            dry_run,
        } => {
            let args = commands::create::CreateArgs {
                archive: &archive,
                files: &files,
                collect: &collect,
                format,
                level: compression,
                store_below: compress_threshold,
                reproducible,
                verbose,
                dry_run,
            };
            commands::create::cmd_create(&args, out, styler)
        }
        Commands::Add {
            archive,
            files,
            compression,
            verbose,
            dry_run,
        } => {
            let args = commands::add::AddArgs {
                archive: &archive,
                files: &files,
                level: compression,
                verbose,
                dry_run,
            };
            commands::add::cmd_add(&args, out)
        }
        Commands::Info {
            archive,
            json,
            format,
        } => commands::info::cmd_info(&archive, format, json, out, styler),
        Commands::Detect { file, json } => commands::detect::cmd_detect(&file, json, out, styler),
        Commands::Convert {
            input,
            output,
            format,
            compression,
            reproducible,
            password,
            limits,
            verbose,
        } => {
            let args = commands::convert::ConvertArgs {
                input: &input,
                output: &output,
                format,
                level: compression,
                reproducible,
                password,
                limits: limits.resolve(),
                verbose,
            };
            commands::convert::cmd_convert(args, out, styler)
        }
        Commands::Completion { shell } => {
            let mut script = Vec::new();
            generate(shell, &mut Cli::command(), "oxiarc", &mut script);
            out.bytes(&script)
        }
        Commands::Man { out_dir } => {
            let written = commands::man::cmd_man(Cli::command(), out_dir)?;
            out.info(format_args!("Man pages written to: {}", written.display()));
            Ok(())
        }
    }
}
