
using namespace System.Management.Automation
using namespace System.Management.Automation.Language

Register-ArgumentCompleter -Native -CommandName 'oxiarc' -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)

    $commandElements = $commandAst.CommandElements
    $command = @(
        'oxiarc'
        for ($i = 1; $i -lt $commandElements.Count; $i++) {
            $element = $commandElements[$i]
            if ($element -isnot [StringConstantExpressionAst] -or
                $element.StringConstantType -ne [StringConstantType]::BareWord -or
                $element.Value.StartsWith('-') -or
                $element.Value -eq $wordToComplete) {
                break
        }
        $element.Value
    }) -join ';'

    $completions = @(switch ($command) {
        'oxiarc' {
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('-V', '-V ', [CompletionResultType]::ParameterName, 'Print version')
            [CompletionResult]::new('--version', '--version', [CompletionResultType]::ParameterName, 'Print version')
            [CompletionResult]::new('list', 'list', [CompletionResultType]::ParameterValue, 'List contents of an archive')
            [CompletionResult]::new('extract', 'extract', [CompletionResultType]::ParameterValue, 'Extract files from an archive')
            [CompletionResult]::new('cat', 'cat', [CompletionResultType]::ParameterValue, 'Write the content of entries to stdout')
            [CompletionResult]::new('put', 'put', [CompletionResultType]::ParameterValue, 'Store stdin or a file in an archive under a given name')
            [CompletionResult]::new('exec', 'exec', [CompletionResultType]::ParameterValue, 'Run a command on the content of each file in an archive')
            [CompletionResult]::new('test', 'test', [CompletionResultType]::ParameterValue, 'Test archive integrity')
            [CompletionResult]::new('create', 'create', [CompletionResultType]::ParameterValue, 'Create a new archive')
            [CompletionResult]::new('add', 'add', [CompletionResultType]::ParameterValue, 'Add files to an existing archive (ZIP, TAR, LZH, compressed TAR)')
            [CompletionResult]::new('info', 'info', [CompletionResultType]::ParameterValue, 'Show information about an archive, or a PNG/JPEG/TIFF image')
            [CompletionResult]::new('detect', 'detect', [CompletionResultType]::ParameterValue, 'Detect archive format, or a PNG/JPEG/TIFF image')
            [CompletionResult]::new('convert', 'convert', [CompletionResultType]::ParameterValue, 'Convert archive to another format')
            [CompletionResult]::new('completion', 'completion', [CompletionResultType]::ParameterValue, 'Generate shell completion scripts')
            [CompletionResult]::new('man', 'man', [CompletionResultType]::ParameterValue, 'Generate man pages for all subcommands')
            [CompletionResult]::new('help', 'help', [CompletionResultType]::ParameterValue, 'Print this message or the help of the given subcommand(s)')
            break
        }
        'oxiarc;list' {
            [CompletionResult]::new('-s', '-s', [CompletionResultType]::ParameterName, 'Sort entries by: name, size, date, or ratio; or none, to keep the order of the archive')
            [CompletionResult]::new('--sort', '--sort', [CompletionResultType]::ParameterName, 'Sort entries by: name, size, date, or ratio; or none, to keep the order of the archive')
            [CompletionResult]::new('-I', '-I ', [CompletionResultType]::ParameterName, 'Include only entries matching this name or glob (*.txt, src/*). Repeatable')
            [CompletionResult]::new('--include', '--include', [CompletionResultType]::ParameterName, 'Include only entries matching this name or glob (*.txt, src/*). Repeatable')
            [CompletionResult]::new('-X', '-X ', [CompletionResultType]::ParameterName, 'Exclude entries matching this name or glob. Repeatable')
            [CompletionResult]::new('--exclude', '--exclude', [CompletionResultType]::ParameterName, 'Exclude entries matching this name or glob. Repeatable')
            [CompletionResult]::new('-f', '-f', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('--format', '--format', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('--limit', '--limit', [CompletionResultType]::ParameterName, 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix')
            [CompletionResult]::new('--memory-limit', '--memory-limit', [CompletionResultType]::ParameterName, 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE')
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Show verbose output')
            [CompletionResult]::new('--verbose', '--verbose', [CompletionResultType]::ParameterName, 'Show verbose output')
            [CompletionResult]::new('-j', '-j', [CompletionResultType]::ParameterName, 'Output as JSON (machine-readable)')
            [CompletionResult]::new('--json', '--json', [CompletionResultType]::ParameterName, 'Output as JSON (machine-readable)')
            [CompletionResult]::new('-T', '-T ', [CompletionResultType]::ParameterName, 'Display as directory tree')
            [CompletionResult]::new('--tree', '--tree', [CompletionResultType]::ParameterName, 'Display as directory tree')
            [CompletionResult]::new('-r', '-r', [CompletionResultType]::ParameterName, 'Reverse sort order')
            [CompletionResult]::new('--reverse', '--reverse', [CompletionResultType]::ParameterName, 'Reverse sort order')
            [CompletionResult]::new('--lenient', '--lenient', [CompletionResultType]::ParameterName, 'Continue on corruption when reading the archive (emit warnings to stderr)')
            [CompletionResult]::new('--strict-limits', '--strict-limits', [CompletionResultType]::ParameterName, 'Use a set of limits meant for files from an unknown source')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'oxiarc;extract' {
            [CompletionResult]::new('-o', '-o', [CompletionResultType]::ParameterName, 'Output directory [default: the current one]. Use "-" for stdout with single-file formats, which is also the default when such a stream comes from stdin')
            [CompletionResult]::new('--output', '--output', [CompletionResultType]::ParameterName, 'Output directory [default: the current one]. Use "-" for stdout with single-file formats, which is also the default when such a stream comes from stdin')
            [CompletionResult]::new('-I', '-I ', [CompletionResultType]::ParameterName, 'Include only entries matching this name or glob (*.txt, src/*). Repeatable')
            [CompletionResult]::new('--include', '--include', [CompletionResultType]::ParameterName, 'Include only entries matching this name or glob (*.txt, src/*). Repeatable')
            [CompletionResult]::new('-X', '-X ', [CompletionResultType]::ParameterName, 'Exclude entries matching this name or glob. Repeatable')
            [CompletionResult]::new('--exclude', '--exclude', [CompletionResultType]::ParameterName, 'Exclude entries matching this name or glob. Repeatable')
            [CompletionResult]::new('-f', '-f', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('--format', '--format', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('--password', '--password', [CompletionResultType]::ParameterName, 'Password for encrypted entries (prompts interactively if omitted)')
            [CompletionResult]::new('--limit', '--limit', [CompletionResultType]::ParameterName, 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix')
            [CompletionResult]::new('--memory-limit', '--memory-limit', [CompletionResultType]::ParameterName, 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE')
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Show verbose output')
            [CompletionResult]::new('--verbose', '--verbose', [CompletionResultType]::ParameterName, 'Show verbose output')
            [CompletionResult]::new('-P', '-P ', [CompletionResultType]::ParameterName, 'Show progress bar (opt-in; off by default)')
            [CompletionResult]::new('--progress', '--progress', [CompletionResultType]::ParameterName, 'Show progress bar (opt-in; off by default)')
            [CompletionResult]::new('--overwrite', '--overwrite', [CompletionResultType]::ParameterName, 'Always overwrite existing files (default behavior)')
            [CompletionResult]::new('--skip-existing', '--skip-existing', [CompletionResultType]::ParameterName, 'Skip extraction if file already exists')
            [CompletionResult]::new('--prompt', '--prompt', [CompletionResultType]::ParameterName, 'Prompt user before overwriting each file')
            [CompletionResult]::new('-t', '-t', [CompletionResultType]::ParameterName, 'Preserve file timestamps (modification time)')
            [CompletionResult]::new('--preserve-timestamps', '--preserve-timestamps', [CompletionResultType]::ParameterName, 'Preserve file timestamps (modification time)')
            [CompletionResult]::new('--preserve-permissions', '--preserve-permissions', [CompletionResultType]::ParameterName, 'Preserve file permissions (Unix mode)')
            [CompletionResult]::new('-p', '-p', [CompletionResultType]::ParameterName, 'Preserve all metadata (timestamps and permissions)')
            [CompletionResult]::new('--preserve', '--preserve', [CompletionResultType]::ParameterName, 'Preserve all metadata (timestamps and permissions)')
            [CompletionResult]::new('-n', '-n', [CompletionResultType]::ParameterName, 'Dry run: show what would be extracted without writing files')
            [CompletionResult]::new('--dry-run', '--dry-run', [CompletionResultType]::ParameterName, 'Dry run: show what would be extracted without writing files')
            [CompletionResult]::new('--strict-names', '--strict-names', [CompletionResultType]::ParameterName, 'Refuse to extract entries whose basename is a Windows reserved name (CON, NUL, COM1.., LPT1..). Default: append ''_'' to the stem')
            [CompletionResult]::new('--allow-external-links', '--allow-external-links', [CompletionResultType]::ParameterName, 'Also create links that lead outside the output directory (absolute, or up with ".."). Only for archives you trust')
            [CompletionResult]::new('--outer-only', '--outer-only', [CompletionResultType]::ParameterName, 'Turn a compressed TAR into a TAR instead of extracting its contents')
            [CompletionResult]::new('--lenient', '--lenient', [CompletionResultType]::ParameterName, 'Continue on corruption (CRC mismatch, bad TAR checksum, etc.) with warnings instead of errors')
            [CompletionResult]::new('--strict-limits', '--strict-limits', [CompletionResultType]::ParameterName, 'Use a set of limits meant for files from an unknown source')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'oxiarc;cat' {
            [CompletionResult]::new('-f', '-f', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('--format', '--format', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('--password', '--password', [CompletionResultType]::ParameterName, 'Password for encrypted entries (prompts interactively if omitted)')
            [CompletionResult]::new('--limit', '--limit', [CompletionResultType]::ParameterName, 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix')
            [CompletionResult]::new('--memory-limit', '--memory-limit', [CompletionResultType]::ParameterName, 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE')
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('--strict-limits', '--strict-limits', [CompletionResultType]::ParameterName, 'Use a set of limits meant for files from an unknown source')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'oxiarc;put' {
            [CompletionResult]::new('-l', '-l', [CompletionResultType]::ParameterName, 'Compression level')
            [CompletionResult]::new('--compression', '--compression', [CompletionResultType]::ParameterName, 'Compression level')
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'oxiarc;exec' {
            [CompletionResult]::new('-I', '-I ', [CompletionResultType]::ParameterName, 'Include only entries matching this name or glob (*.txt, src/*). Repeatable')
            [CompletionResult]::new('--include', '--include', [CompletionResultType]::ParameterName, 'Include only entries matching this name or glob (*.txt, src/*). Repeatable')
            [CompletionResult]::new('-X', '-X ', [CompletionResultType]::ParameterName, 'Exclude entries matching this name or glob. Repeatable')
            [CompletionResult]::new('--exclude', '--exclude', [CompletionResultType]::ParameterName, 'Exclude entries matching this name or glob. Repeatable')
            [CompletionResult]::new('-f', '-f', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('--format', '--format', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('-o', '-o', [CompletionResultType]::ParameterName, 'Like --in-place, but write the changed archive to OUT (use "-" for stdout)')
            [CompletionResult]::new('--output', '--output', [CompletionResultType]::ParameterName, 'Like --in-place, but write the changed archive to OUT (use "-" for stdout)')
            [CompletionResult]::new('-j', '-j', [CompletionResultType]::ParameterName, 'Number of commands to run at the same time (0: one per processor). Output stays in archive order')
            [CompletionResult]::new('--jobs', '--jobs', [CompletionResultType]::ParameterName, 'Number of commands to run at the same time (0: one per processor). Output stays in archive order')
            [CompletionResult]::new('--password', '--password', [CompletionResultType]::ParameterName, 'Password for encrypted entries (prompts interactively if omitted)')
            [CompletionResult]::new('--limit', '--limit', [CompletionResultType]::ParameterName, 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix')
            [CompletionResult]::new('--memory-limit', '--memory-limit', [CompletionResultType]::ParameterName, 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE')
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-i', '-i', [CompletionResultType]::ParameterName, 'Replace each content by the output of the command')
            [CompletionResult]::new('--in-place', '--in-place', [CompletionResultType]::ParameterName, 'Replace each content by the output of the command')
            [CompletionResult]::new('--fail-fast', '--fail-fast', [CompletionResultType]::ParameterName, 'Start no further commands once one has failed')
            [CompletionResult]::new('--prefix', '--prefix', [CompletionResultType]::ParameterName, 'Put the entry name in front of every line of output')
            [CompletionResult]::new('--json', '--json', [CompletionResultType]::ParameterName, 'Report exit code and output of each command as JSON')
            [CompletionResult]::new('--strict-limits', '--strict-limits', [CompletionResultType]::ParameterName, 'Use a set of limits meant for files from an unknown source')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'oxiarc;test' {
            [CompletionResult]::new('-f', '-f', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('--format', '--format', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('--password', '--password', [CompletionResultType]::ParameterName, 'Password for encrypted entries (prompts interactively if omitted)')
            [CompletionResult]::new('--limit', '--limit', [CompletionResultType]::ParameterName, 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix')
            [CompletionResult]::new('--memory-limit', '--memory-limit', [CompletionResultType]::ParameterName, 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE')
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Show verbose output')
            [CompletionResult]::new('--verbose', '--verbose', [CompletionResultType]::ParameterName, 'Show verbose output')
            [CompletionResult]::new('-j', '-j', [CompletionResultType]::ParameterName, 'Output as JSON (machine-readable)')
            [CompletionResult]::new('--json', '--json', [CompletionResultType]::ParameterName, 'Output as JSON (machine-readable)')
            [CompletionResult]::new('--strict-limits', '--strict-limits', [CompletionResultType]::ParameterName, 'Use a set of limits meant for files from an unknown source')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'oxiarc;create' {
            [CompletionResult]::new('-f', '-f', [CompletionResultType]::ParameterName, 'Archive format (required for stdout; otherwise taken from the name)')
            [CompletionResult]::new('--format', '--format', [CompletionResultType]::ParameterName, 'Archive format (required for stdout; otherwise taken from the name)')
            [CompletionResult]::new('-l', '-l', [CompletionResultType]::ParameterName, 'Compression level')
            [CompletionResult]::new('--compression', '--compression', [CompletionResultType]::ParameterName, 'Compression level')
            [CompletionResult]::new('--compress-threshold', '--compress-threshold', [CompletionResultType]::ParameterName, 'Files smaller than this (bytes) are stored, not compressed (ZIP only; 0 disables)')
            [CompletionResult]::new('-X', '-X ', [CompletionResultType]::ParameterName, 'Leave out files matching this pattern (glob; matched against the entry name and against the bare file name). Repeatable')
            [CompletionResult]::new('--exclude', '--exclude', [CompletionResultType]::ParameterName, 'Leave out files matching this pattern (glob; matched against the entry name and against the bare file name). Repeatable')
            [CompletionResult]::new('--files-from', '--files-from', [CompletionResultType]::ParameterName, 'Read the names of the files to add from FILE ("-" for stdin), one per line. They keep their directories, and a directory named here is added without its contents')
            [CompletionResult]::new('-C', '-C ', [CompletionResultType]::ParameterName, 'Look for the files in DIR; they are stored with their path relative to it')
            [CompletionResult]::new('--directory', '--directory', [CompletionResultType]::ParameterName, 'Look for the files in DIR; they are stored with their path relative to it')
            [CompletionResult]::new('--prefix', '--prefix', [CompletionResultType]::ParameterName, 'Put everything below PATH in the archive')
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-0', '-0', [CompletionResultType]::ParameterName, 'Names in --files-from end in NUL instead of a newline (for find -print0)')
            [CompletionResult]::new('--null', '--null', [CompletionResultType]::ParameterName, 'Names in --files-from end in NUL instead of a newline (for find -print0)')
            [CompletionResult]::new('--reproducible', '--reproducible', [CompletionResultType]::ParameterName, 'Make the result depend on names and contents only: entries in name order, times from SOURCE_DATE_EPOCH or 1980-01-01, permissions 0644/0755')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Verbose output')
            [CompletionResult]::new('--verbose', '--verbose', [CompletionResultType]::ParameterName, 'Verbose output')
            [CompletionResult]::new('-n', '-n', [CompletionResultType]::ParameterName, 'Dry run: show what would be done without creating the archive')
            [CompletionResult]::new('--dry-run', '--dry-run', [CompletionResultType]::ParameterName, 'Dry run: show what would be done without creating the archive')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'oxiarc;add' {
            [CompletionResult]::new('-l', '-l', [CompletionResultType]::ParameterName, 'Compression level (used when the archive format supports it)')
            [CompletionResult]::new('--compression', '--compression', [CompletionResultType]::ParameterName, 'Compression level (used when the archive format supports it)')
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Verbose output')
            [CompletionResult]::new('--verbose', '--verbose', [CompletionResultType]::ParameterName, 'Verbose output')
            [CompletionResult]::new('-n', '-n', [CompletionResultType]::ParameterName, 'Dry run: show planned changes without modifying the archive')
            [CompletionResult]::new('--dry-run', '--dry-run', [CompletionResultType]::ParameterName, 'Dry run: show planned changes without modifying the archive')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'oxiarc;info' {
            [CompletionResult]::new('-f', '-f', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('--format', '--format', [CompletionResultType]::ParameterName, 'Format of the input, if it cannot be recognised (br, snappy)')
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-j', '-j', [CompletionResultType]::ParameterName, 'Output as JSON (machine-readable)')
            [CompletionResult]::new('--json', '--json', [CompletionResultType]::ParameterName, 'Output as JSON (machine-readable)')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'oxiarc;detect' {
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-j', '-j', [CompletionResultType]::ParameterName, 'Output as JSON (machine-readable)')
            [CompletionResult]::new('--json', '--json', [CompletionResultType]::ParameterName, 'Output as JSON (machine-readable)')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help')
            break
        }
        'oxiarc;convert' {
            [CompletionResult]::new('-f', '-f', [CompletionResultType]::ParameterName, 'Output format - auto-detected from extension if not specified')
            [CompletionResult]::new('--format', '--format', [CompletionResultType]::ParameterName, 'Output format - auto-detected from extension if not specified')
            [CompletionResult]::new('-l', '-l', [CompletionResultType]::ParameterName, 'Compression level for output')
            [CompletionResult]::new('--compression', '--compression', [CompletionResultType]::ParameterName, 'Compression level for output')
            [CompletionResult]::new('--password', '--password', [CompletionResultType]::ParameterName, 'Password for encrypted entries (prompts interactively if omitted). The output is not encrypted')
            [CompletionResult]::new('--limit', '--limit', [CompletionResultType]::ParameterName, 'Set a limit: entries, entry-bytes, total-bytes, ratio or depth (nested archives). Repeatable; "none" removes a limit set by --strict-limits. Byte limits accept a k, M or G suffix')
            [CompletionResult]::new('--memory-limit', '--memory-limit', [CompletionResultType]::ParameterName, 'Refuse entries larger than this when unpacked (e.g. 100M, 512K, 1G); same as --limit entry-bytes=SIZE')
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('--reproducible', '--reproducible', [CompletionResultType]::ParameterName, 'Make the result depend on names and contents only, as for create')
            [CompletionResult]::new('--strict-limits', '--strict-limits', [CompletionResultType]::ParameterName, 'Use a set of limits meant for files from an unknown source')
            [CompletionResult]::new('-v', '-v', [CompletionResultType]::ParameterName, 'Verbose output')
            [CompletionResult]::new('--verbose', '--verbose', [CompletionResultType]::ParameterName, 'Verbose output')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help (see more with ''--help'')')
            break
        }
        'oxiarc;completion' {
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help')
            break
        }
        'oxiarc;man' {
            [CompletionResult]::new('--color', '--color', [CompletionResultType]::ParameterName, 'Control color output')
            [CompletionResult]::new('-q', '-q', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('--quiet', '--quiet', [CompletionResultType]::ParameterName, 'Suppress non-error output')
            [CompletionResult]::new('-h', '-h', [CompletionResultType]::ParameterName, 'Print help')
            [CompletionResult]::new('--help', '--help', [CompletionResultType]::ParameterName, 'Print help')
            break
        }
        'oxiarc;help' {
            [CompletionResult]::new('list', 'list', [CompletionResultType]::ParameterValue, 'List contents of an archive')
            [CompletionResult]::new('extract', 'extract', [CompletionResultType]::ParameterValue, 'Extract files from an archive')
            [CompletionResult]::new('cat', 'cat', [CompletionResultType]::ParameterValue, 'Write the content of entries to stdout')
            [CompletionResult]::new('put', 'put', [CompletionResultType]::ParameterValue, 'Store stdin or a file in an archive under a given name')
            [CompletionResult]::new('exec', 'exec', [CompletionResultType]::ParameterValue, 'Run a command on the content of each file in an archive')
            [CompletionResult]::new('test', 'test', [CompletionResultType]::ParameterValue, 'Test archive integrity')
            [CompletionResult]::new('create', 'create', [CompletionResultType]::ParameterValue, 'Create a new archive')
            [CompletionResult]::new('add', 'add', [CompletionResultType]::ParameterValue, 'Add files to an existing archive (ZIP, TAR, LZH, compressed TAR)')
            [CompletionResult]::new('info', 'info', [CompletionResultType]::ParameterValue, 'Show information about an archive, or a PNG/JPEG/TIFF image')
            [CompletionResult]::new('detect', 'detect', [CompletionResultType]::ParameterValue, 'Detect archive format, or a PNG/JPEG/TIFF image')
            [CompletionResult]::new('convert', 'convert', [CompletionResultType]::ParameterValue, 'Convert archive to another format')
            [CompletionResult]::new('completion', 'completion', [CompletionResultType]::ParameterValue, 'Generate shell completion scripts')
            [CompletionResult]::new('man', 'man', [CompletionResultType]::ParameterValue, 'Generate man pages for all subcommands')
            [CompletionResult]::new('help', 'help', [CompletionResultType]::ParameterValue, 'Print this message or the help of the given subcommand(s)')
            break
        }
        'oxiarc;help;list' {
            break
        }
        'oxiarc;help;extract' {
            break
        }
        'oxiarc;help;cat' {
            break
        }
        'oxiarc;help;put' {
            break
        }
        'oxiarc;help;exec' {
            break
        }
        'oxiarc;help;test' {
            break
        }
        'oxiarc;help;create' {
            break
        }
        'oxiarc;help;add' {
            break
        }
        'oxiarc;help;info' {
            break
        }
        'oxiarc;help;detect' {
            break
        }
        'oxiarc;help;convert' {
            break
        }
        'oxiarc;help;completion' {
            break
        }
        'oxiarc;help;man' {
            break
        }
        'oxiarc;help;help' {
            break
        }
    })

    $completions.Where{ $_.CompletionText -like "$wordToComplete*" } |
        Sort-Object -Property ListItemText
}
