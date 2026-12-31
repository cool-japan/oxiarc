# Print an optspec for argparse to handle cmd's options that are independent of any subcommand.
function __fish_oxiarc_global_optspecs
    string join \n color= q/quiet h/help V/version
end

function __fish_oxiarc_needs_command
    # Figure out if the current invocation already has a command.
    set -l cmd (commandline -opc)
    set -e cmd[1]
    argparse -s (__fish_oxiarc_global_optspecs) -- $cmd 2>/dev/null
    or return
    if set -q argv[1]
        # Also print the command, so this can be used to figure out what it is.
        echo $argv[1]
        return 1
    end
    return 0
end

function __fish_oxiarc_using_subcommand
    set -l cmd (__fish_oxiarc_needs_command)
    test -z "$cmd"
    and return 1
    contains -- $cmd[1] $argv
end

complete -c oxiarc -n "__fish_oxiarc_needs_command" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_needs_command" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -s V -l version -d 'Print version'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "list" -d 'List contents of an archive'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "extract" -d 'Extract files from an archive'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "cat" -d 'Write the content of entries to stdout'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "put" -d 'Store stdin or a file in an archive under a given name'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "exec" -d 'Run a command on the content of each file in an archive'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "test" -d 'Test archive integrity'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "create" -d 'Create a new archive'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "add" -d 'Add files to an existing archive (ZIP, TAR, LZH, compressed TAR)'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "info" -d 'Show information about an archive, or a PNG/JPEG/TIFF image'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "detect" -d 'Detect archive format, or a PNG/JPEG/TIFF image'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "convert" -d 'Convert archive to another format'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "completion" -d 'Generate shell completion scripts'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "man" -d 'Generate man pages for all subcommands'
complete -c oxiarc -n "__fish_oxiarc_needs_command" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -s s -l sort -d 'Sort entries by: name, size, date, or ratio; or none, to keep the order of the archive' -r -f -a "name\t'Sort by name (alphabetical)'
size\t'Sort by file size'
date\t'Sort by modification date'
ratio\t'Sort by compression ratio (compressed_size / original_size)'
none\t'Keep the order of the archive'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -s I -l include -d 'Include only entries matching this name or glob (*.txt, src/*). Repeatable' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -s X -l exclude -d 'Exclude entries matching this name or glob. Repeatable' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -s f -l format -d 'Format of the input, if it cannot be recognised (br, snappy)' -r -f -a "zip\t'ZIP archive'
tar\t'TAR archive'
gzip\t'GZIP compressed file'
lzh\t'LZH archive'
xz\t'XZ compressed file'
lz4\t'LZ4 compressed file'
bz2\t'Bzip2 compressed file'
zst\t'Zstandard compressed file'
br\t'Brotli compressed file'
snappy\t'Snappy compressed file'
tar.gz\t'Compressed TAR archive'
tar.xz\t'Compressed TAR archive'
tar.bz2\t'Compressed TAR archive'
tar.zst\t'Compressed TAR archive'
tar.lz4\t'Compressed TAR archive'
tar.br\t'Compressed TAR archive'
tar.sz\t'Compressed TAR archive'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -l limit -d 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -l memory-limit -d 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -s v -l verbose -d 'Show verbose output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -s j -l json -d 'Output as JSON (machine-readable)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -s T -l tree -d 'Display as directory tree'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -s r -l reverse -d 'Reverse sort order'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -l lenient -d 'Continue on corruption when reading the archive (emit warnings to stderr)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -l strict-limits -d 'Use a set of limits meant for files from an unknown source'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand list" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -s o -l output -d 'Output directory [default: the current one]. Use "-" for stdout with single-file formats, which is also the default when such a stream comes from stdin' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -s I -l include -d 'Include only entries matching this name or glob (*.txt, src/*). Repeatable' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -s X -l exclude -d 'Exclude entries matching this name or glob. Repeatable' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -s f -l format -d 'Format of the input, if it cannot be recognised (br, snappy)' -r -f -a "zip\t'ZIP archive'
tar\t'TAR archive'
gzip\t'GZIP compressed file'
lzh\t'LZH archive'
xz\t'XZ compressed file'
lz4\t'LZ4 compressed file'
bz2\t'Bzip2 compressed file'
zst\t'Zstandard compressed file'
br\t'Brotli compressed file'
snappy\t'Snappy compressed file'
tar.gz\t'Compressed TAR archive'
tar.xz\t'Compressed TAR archive'
tar.bz2\t'Compressed TAR archive'
tar.zst\t'Compressed TAR archive'
tar.lz4\t'Compressed TAR archive'
tar.br\t'Compressed TAR archive'
tar.sz\t'Compressed TAR archive'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l password -d 'Password for encrypted entries (prompts interactively if omitted)' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l limit -d 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l memory-limit -d 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -s v -l verbose -d 'Show verbose output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -s P -l progress -d 'Show progress bar (opt-in; off by default)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l overwrite -d 'Always overwrite existing files (default behavior)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l skip-existing -d 'Skip extraction if file already exists'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l prompt -d 'Prompt user before overwriting each file'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -s t -l preserve-timestamps -d 'Preserve file timestamps (modification time)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l preserve-permissions -d 'Preserve file permissions (Unix mode)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -s p -l preserve -d 'Preserve all metadata (timestamps and permissions)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -s n -l dry-run -d 'Dry run: show what would be extracted without writing files'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l strict-names -d 'Refuse to extract entries whose basename is a Windows reserved name (CON, NUL, COM1.., LPT1..). Default: append \'_\' to the stem'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l allow-external-links -d 'Also create links that lead outside the output directory (absolute, or up with ".."). Only for archives you trust'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l outer-only -d 'Turn a compressed TAR into a TAR instead of extracting its contents'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l lenient -d 'Continue on corruption (CRC mismatch, bad TAR checksum, etc.) with warnings instead of errors'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -l strict-limits -d 'Use a set of limits meant for files from an unknown source'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand extract" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand cat" -s f -l format -d 'Format of the input, if it cannot be recognised (br, snappy)' -r -f -a "zip\t'ZIP archive'
tar\t'TAR archive'
gzip\t'GZIP compressed file'
lzh\t'LZH archive'
xz\t'XZ compressed file'
lz4\t'LZ4 compressed file'
bz2\t'Bzip2 compressed file'
zst\t'Zstandard compressed file'
br\t'Brotli compressed file'
snappy\t'Snappy compressed file'
tar.gz\t'Compressed TAR archive'
tar.xz\t'Compressed TAR archive'
tar.bz2\t'Compressed TAR archive'
tar.zst\t'Compressed TAR archive'
tar.lz4\t'Compressed TAR archive'
tar.br\t'Compressed TAR archive'
tar.sz\t'Compressed TAR archive'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand cat" -l password -d 'Password for encrypted entries (prompts interactively if omitted)' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand cat" -l limit -d 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand cat" -l memory-limit -d 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand cat" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand cat" -l strict-limits -d 'Use a set of limits meant for files from an unknown source'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand cat" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand cat" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand put" -s l -l compression -d 'Compression level' -r -f -a "store\t'Store without compression'
fast\t'Fast compression'
normal\t'Normal compression (default)'
best\t'Best compression'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand put" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand put" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand put" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -s I -l include -d 'Include only entries matching this name or glob (*.txt, src/*). Repeatable' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -s X -l exclude -d 'Exclude entries matching this name or glob. Repeatable' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -s f -l format -d 'Format of the input, if it cannot be recognised (br, snappy)' -r -f -a "zip\t'ZIP archive'
tar\t'TAR archive'
gzip\t'GZIP compressed file'
lzh\t'LZH archive'
xz\t'XZ compressed file'
lz4\t'LZ4 compressed file'
bz2\t'Bzip2 compressed file'
zst\t'Zstandard compressed file'
br\t'Brotli compressed file'
snappy\t'Snappy compressed file'
tar.gz\t'Compressed TAR archive'
tar.xz\t'Compressed TAR archive'
tar.bz2\t'Compressed TAR archive'
tar.zst\t'Compressed TAR archive'
tar.lz4\t'Compressed TAR archive'
tar.br\t'Compressed TAR archive'
tar.sz\t'Compressed TAR archive'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -s o -l output -d 'Like --in-place, but write the changed archive to OUT (use "-" for stdout)' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -s j -l jobs -d 'Number of commands to run at the same time (0: one per processor). Output stays in archive order' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -l password -d 'Password for encrypted entries (prompts interactively if omitted)' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -l limit -d 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -l memory-limit -d 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -s i -l in-place -d 'Replace each content by the output of the command'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -l fail-fast -d 'Start no further commands once one has failed'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -l prefix -d 'Put the entry name in front of every line of output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -l json -d 'Report exit code and output of each command as JSON'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -l strict-limits -d 'Use a set of limits meant for files from an unknown source'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand exec" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand test" -s f -l format -d 'Format of the input, if it cannot be recognised (br, snappy)' -r -f -a "zip\t'ZIP archive'
tar\t'TAR archive'
gzip\t'GZIP compressed file'
lzh\t'LZH archive'
xz\t'XZ compressed file'
lz4\t'LZ4 compressed file'
bz2\t'Bzip2 compressed file'
zst\t'Zstandard compressed file'
br\t'Brotli compressed file'
snappy\t'Snappy compressed file'
tar.gz\t'Compressed TAR archive'
tar.xz\t'Compressed TAR archive'
tar.bz2\t'Compressed TAR archive'
tar.zst\t'Compressed TAR archive'
tar.lz4\t'Compressed TAR archive'
tar.br\t'Compressed TAR archive'
tar.sz\t'Compressed TAR archive'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand test" -l password -d 'Password for encrypted entries (prompts interactively if omitted)' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand test" -l limit -d 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand test" -l memory-limit -d 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand test" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand test" -s v -l verbose -d 'Show verbose output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand test" -s j -l json -d 'Output as JSON (machine-readable)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand test" -l strict-limits -d 'Use a set of limits meant for files from an unknown source'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand test" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand test" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -s f -l format -d 'Archive format (required for stdout; otherwise taken from the name)' -r -f -a "zip\t'ZIP archive'
tar\t'TAR archive'
gzip\t'GZIP compressed file'
lzh\t'LZH archive'
xz\t'XZ compressed file'
lz4\t'LZ4 compressed file'
bz2\t'Bzip2 compressed file'
zst\t'Zstandard compressed file'
br\t'Brotli compressed file'
snappy\t'Snappy compressed file'
tar.gz\t'Compressed TAR archive'
tar.xz\t'Compressed TAR archive'
tar.bz2\t'Compressed TAR archive'
tar.zst\t'Compressed TAR archive'
tar.lz4\t'Compressed TAR archive'
tar.br\t'Compressed TAR archive'
tar.sz\t'Compressed TAR archive'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -s l -l compression -d 'Compression level' -r -f -a "store\t'Store without compression'
fast\t'Fast compression'
normal\t'Normal compression (default)'
best\t'Best compression'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -l compress-threshold -d 'Files smaller than this (bytes) are stored, not compressed (ZIP only; 0 disables)' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -s X -l exclude -d 'Leave out files matching this pattern (glob; matched against the entry name and against the bare file name). Repeatable' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -l files-from -d 'Read the names of the files to add from FILE ("-" for stdin), one per line. They keep their directories, and a directory named here is added without its contents' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -s C -l directory -d 'Look for the files in DIR; they are stored with their path relative to it' -r -F
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -l prefix -d 'Put everything below PATH in the archive' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -s 0 -l null -d 'Names in --files-from end in NUL instead of a newline (for find -print0)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -l reproducible -d 'Make the result depend on names and contents only: entries in name order, times from SOURCE_DATE_EPOCH or 1980-01-01, permissions 0644/0755'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -s v -l verbose -d 'Verbose output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -s n -l dry-run -d 'Dry run: show what would be done without creating the archive'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand create" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand add" -s l -l compression -d 'Compression level (used when the archive format supports it)' -r -f -a "store\t'Store without compression'
fast\t'Fast compression'
normal\t'Normal compression (default)'
best\t'Best compression'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand add" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand add" -s v -l verbose -d 'Verbose output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand add" -s n -l dry-run -d 'Dry run: show planned changes without modifying the archive'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand add" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand add" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand info" -s f -l format -d 'Format of the input, if it cannot be recognised (br, snappy)' -r -f -a "zip\t'ZIP archive'
tar\t'TAR archive'
gzip\t'GZIP compressed file'
lzh\t'LZH archive'
xz\t'XZ compressed file'
lz4\t'LZ4 compressed file'
bz2\t'Bzip2 compressed file'
zst\t'Zstandard compressed file'
br\t'Brotli compressed file'
snappy\t'Snappy compressed file'
tar.gz\t'Compressed TAR archive'
tar.xz\t'Compressed TAR archive'
tar.bz2\t'Compressed TAR archive'
tar.zst\t'Compressed TAR archive'
tar.lz4\t'Compressed TAR archive'
tar.br\t'Compressed TAR archive'
tar.sz\t'Compressed TAR archive'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand info" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand info" -s j -l json -d 'Output as JSON (machine-readable)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand info" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand info" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand detect" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand detect" -s j -l json -d 'Output as JSON (machine-readable)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand detect" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand detect" -s h -l help -d 'Print help'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand convert" -s f -l format -d 'Output format - auto-detected from extension if not specified' -r -f -a "zip\t'ZIP archive'
tar\t'TAR archive'
gzip\t'GZIP compressed file'
lzh\t'LZH archive'
xz\t'XZ compressed file'
lz4\t'LZ4 compressed file'
bz2\t'Bzip2 compressed file'
zst\t'Zstandard compressed file'
br\t'Brotli compressed file'
snappy\t'Snappy compressed file'
tar.gz\t'Compressed TAR archive'
tar.xz\t'Compressed TAR archive'
tar.bz2\t'Compressed TAR archive'
tar.zst\t'Compressed TAR archive'
tar.lz4\t'Compressed TAR archive'
tar.br\t'Compressed TAR archive'
tar.sz\t'Compressed TAR archive'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand convert" -s l -l compression -d 'Compression level for output' -r -f -a "store\t'Store without compression'
fast\t'Fast compression'
normal\t'Normal compression (default)'
best\t'Best compression'"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand convert" -l password -d 'Password for encrypted entries (prompts interactively if omitted). The output is not encrypted' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand convert" -l limit -d 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand convert" -l memory-limit -d 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE' -r
complete -c oxiarc -n "__fish_oxiarc_using_subcommand convert" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand convert" -l reproducible -d 'Make the result depend on names and contents only, as for create'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand convert" -l strict-limits -d 'Use a set of limits meant for files from an unknown source'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand convert" -s v -l verbose -d 'Verbose output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand convert" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand convert" -s h -l help -d 'Print help (see more with \'--help\')'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand completion" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand completion" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand completion" -s h -l help -d 'Print help'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand man" -l color -d 'Control color output' -r -f -a "auto\t''
always\t''
never\t''"
complete -c oxiarc -n "__fish_oxiarc_using_subcommand man" -s q -l quiet -d 'Suppress non-error output'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand man" -s h -l help -d 'Print help'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "list" -d 'List contents of an archive'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "extract" -d 'Extract files from an archive'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "cat" -d 'Write the content of entries to stdout'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "put" -d 'Store stdin or a file in an archive under a given name'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "exec" -d 'Run a command on the content of each file in an archive'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "test" -d 'Test archive integrity'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "create" -d 'Create a new archive'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "add" -d 'Add files to an existing archive (ZIP, TAR, LZH, compressed TAR)'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "info" -d 'Show information about an archive, or a PNG/JPEG/TIFF image'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "detect" -d 'Detect archive format, or a PNG/JPEG/TIFF image'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "convert" -d 'Convert archive to another format'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "completion" -d 'Generate shell completion scripts'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "man" -d 'Generate man pages for all subcommands'
complete -c oxiarc -n "__fish_oxiarc_using_subcommand help; and not __fish_seen_subcommand_from list extract cat put exec test create add info detect convert completion man help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
