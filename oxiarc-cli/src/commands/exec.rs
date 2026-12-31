//! Exec command: run a program on the content of each entry.
//!
//! The archive is only ever read by the main thread. With `-j`, it hands
//! contents to worker threads and takes the results back in archive order,
//! keeping no more than a few of them in memory at a time.

use crate::archive_io::{Archive, Item, OpenOptions};
use crate::atomic::Destination;
use crate::codec::Codec;
use crate::error::{CliError, CliResult};
use crate::limits::{DEPTH_ENV, DEPTH_LIMIT_ENV, current_depth};
use crate::output::Out;
use crate::pack::PackOptions;
use crate::rewrite::{Change, Plan, check_rewritable, rewrite};
use crate::select::Selection;
use serde::Serialize;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;

const NOT_FOUND: i32 = 127;
const NOT_EXECUTABLE: i32 = 126;

pub struct ExecArgs<'a> {
    pub archive: &'a str,
    pub selection: Selection<'a>,
    pub options: OpenOptions,
    /// Where the archive with the changed contents goes, if anywhere.
    pub output: Option<&'a str>,
    pub jobs: usize,
    pub fail_fast: bool,
    pub prefix: bool,
    pub json: bool,
    /// Program and arguments.
    pub command: &'a [OsString],
}

/// How to start the program for an entry.
#[derive(Clone)]
struct Recipe {
    program: OsString,
    arguments: Vec<OsString>,
    archive: String,
    depth_limit: Option<u64>,
}

/// What a finished program left behind.
#[derive(Default)]
struct Finished {
    code: i32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    /// The program could not even be started, and nor could it for others.
    hopeless: bool,
}

#[derive(Serialize)]
struct EntryReport {
    name: String,
    exit_code: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    stdout: Option<String>,
    stderr: String,
    /// Whether the content changes, when writing an archive.
    #[serde(skip_serializing_if = "Option::is_none")]
    changed: Option<bool>,
}

#[derive(Serialize)]
struct Report {
    archive: String,
    exit_code: i32,
    /// Whether an archive was written.
    #[serde(skip_serializing_if = "Option::is_none")]
    written: Option<bool>,
    entries: Vec<EntryReport>,
}

pub fn cmd_exec(args: ExecArgs<'_>, out: &mut Out) -> CliResult<()> {
    let Some((program, arguments)) = args.command.split_first() else {
        return Err(CliError::usage("no command given after '--'"));
    };
    if args.output == Some("-") && args.json {
        return Err(CliError::usage(
            "--json and '-o -' both want standard output",
        ));
    }
    let recipe = Recipe {
        program: program.clone(),
        arguments: arguments.to_vec(),
        archive: args.archive.to_string(),
        depth_limit: args.options.limits.depth(),
    };
    let mut archive = Archive::open(args.archive, args.options, out)?;
    if args.output.is_some() {
        check_rewritable(&archive, "exec -i/-o")?;
    }
    let selected = args.selection.apply(archive.items.iter().map(Item::name))?;
    let chosen: Vec<usize> = selected
        .indices
        .into_iter()
        .filter(|&index| archive.items[index].is_file())
        .collect();
    // A misspelt pattern must not look like "everything passed".
    if chosen.is_empty() {
        return Err(CliError::failure(format!(
            "{}: no file matches; nothing was run",
            archive.display
        )));
    }

    let mut session = Session {
        out,
        recipe,
        prefix: args.prefix,
        json: args.json,
        fail_fast: args.fail_fast,
        rewriting: args.output.is_some(),
        plan: Plan::default(),
        reports: Vec::new(),
        worst: 0,
        failed: 0,
    };
    let jobs = match args.jobs {
        0 => thread::available_parallelism().map_or(1, usize::from),
        jobs => jobs,
    }
    .min(chosen.len());
    if jobs == 1 {
        session.run_serially(&mut archive, &chosen)?;
    } else {
        session.run_in_parallel(&mut archive, &chosen, jobs)?;
    }

    let Session {
        plan,
        reports,
        worst,
        failed,
        ..
    } = session;
    let written = args.output.map(|_| failed == 0);
    if let (Some(output), 0) = (args.output, failed) {
        let changed = plan.changes.len();
        let outer = outer_for(output, args.archive, archive.outer);
        // Changing nothing in place is already done.
        if changed > 0 || output != args.archive || outer != archive.outer {
            Destination::new(output).write(out, |writer| {
                rewrite(&mut archive, plan, PackOptions::default(), outer, writer)
            })?;
        }
        out.info(format_args!(
            "{changed} of {} files changed: {output}",
            chosen.len()
        ));
    } else if args.output.is_some() {
        out.warn(format_args!(
            "{failed} of {} commands failed; no archive was written",
            chosen.len()
        ));
    }
    if args.json {
        let report = Report {
            archive: archive.display.clone(),
            exit_code: worst,
            written,
            entries: reports,
        };
        out.line(serde_json::to_string_pretty(&report)?)?;
    }
    if worst != 0 {
        return Err(CliError::silent(worst));
    }
    Ok(())
}

/// The compression for a TAR written to `output`: what the name says, else
/// what it was.
fn outer_for(output: &str, input: &str, current: Option<Codec>) -> Option<Codec> {
    if output == input {
        return current;
    }
    if output.to_ascii_lowercase().ends_with(".tar") {
        return None;
    }
    Codec::of_compressed_tar(output).or(current)
}

struct Session<'a> {
    out: &'a mut Out,
    recipe: Recipe,
    prefix: bool,
    json: bool,
    fail_fast: bool,
    /// The output is new content, not something to show.
    rewriting: bool,
    plan: Plan,
    reports: Vec<EntryReport>,
    worst: i32,
    failed: usize,
}

impl Session<'_> {
    fn run_serially(&mut self, archive: &mut Archive, chosen: &[usize]) -> CliResult<()> {
        // Without any need to rearrange the output, pass it on as it comes.
        let direct = !self.prefix && !self.json;
        for &index in chosen {
            let data = archive.read(index)?;
            let name = archive.items[index].name().to_string();
            let mut finished = if direct && !self.rewriting {
                // What the program writes to stderr itself must not
                // overtake what is still in our buffer.
                self.out.flush()?;
                let out = &mut *self.out;
                run(&self.recipe, &name, &data, Stdio::inherit(), |chunk| {
                    out.bytes(chunk)?;
                    out.flush()
                })?
            } else {
                let mut stdout = Vec::new();
                let stderr = if direct {
                    Stdio::inherit()
                } else {
                    Stdio::piped()
                };
                let mut finished = run(&self.recipe, &name, &data, stderr, |chunk| {
                    stdout.extend_from_slice(chunk);
                    Ok(())
                })?;
                finished.stdout = stdout;
                finished
            };
            let stop = finished.hopeless || (self.fail_fast && finished.code != 0);
            self.settle(index, name, &data, &mut finished)?;
            if stop {
                break;
            }
        }
        Ok(())
    }

    fn run_in_parallel(
        &mut self,
        archive: &mut Archive,
        chosen: &[usize],
        jobs: usize,
    ) -> CliResult<()> {
        struct Job {
            position: usize,
            name: String,
            data: Arc<Vec<u8>>,
        }
        /// Makes the workers skip what is still queued, however the
        /// submitting side comes to its end.
        struct CancelOnDrop<'a>(&'a AtomicBool);
        impl Drop for CancelOnDrop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let cancelled = AtomicBool::new(false);
        let fail_fast = self.fail_fast;
        let recipe = self.recipe.clone();
        let (job_sender, job_receiver) = mpsc::channel::<Job>();
        let job_receiver = Mutex::new(job_receiver);
        let (result_sender, result_receiver) = mpsc::channel();
        thread::scope(|scope| {
            for _ in 0..jobs {
                let result_sender = result_sender.clone();
                let (recipe, job_receiver) = (&recipe, &job_receiver);
                let cancelled = &cancelled;
                scope.spawn(move || {
                    loop {
                        let job = match job_receiver.lock() {
                            Ok(receiver) => receiver.recv(),
                            Err(_) => return,
                        };
                        let Ok(job) = job else { return };
                        if cancelled.load(Ordering::SeqCst) {
                            if result_sender.send((job.position, Ok(None))).is_err() {
                                return;
                            }
                            continue;
                        }
                        let mut stdout = Vec::new();
                        let result = run(recipe, &job.name, &job.data, Stdio::piped(), |chunk| {
                            stdout.extend_from_slice(chunk);
                            Ok(())
                        })
                        .map(|finished| Finished { stdout, ..finished });
                        if let Ok(finished) = &result {
                            if finished.hopeless || (fail_fast && finished.code != 0) {
                                cancelled.store(true, Ordering::SeqCst);
                            }
                        }
                        let result = result.map(Some);
                        if result_sender.send((job.position, result)).is_err() {
                            return;
                        }
                    }
                });
            }
            drop(result_sender);

            // Dropped at the end of this block, on errors as well, which
            // ends the workers.
            let job_sender = job_sender;
            let _cancel = CancelOnDrop(&cancelled);
            let window = jobs * 2;
            let mut submitted = 0;
            let mut settled = 0;
            let mut stop = false;
            let mut inputs = BTreeMap::new();
            let mut waiting = BTreeMap::new();
            while settled < submitted || (!stop && submitted < chosen.len()) {
                if !stop && submitted < chosen.len() && submitted - settled < window {
                    let index = chosen[submitted];
                    let data = Arc::new(archive.read(index)?);
                    let name = archive.items[index].name().to_string();
                    inputs.insert(submitted, Arc::clone(&data));
                    let job = Job {
                        position: submitted,
                        name,
                        data,
                    };
                    if job_sender.send(job).is_err() {
                        break;
                    }
                    submitted += 1;
                    continue;
                }
                let Ok((position, result)) = result_receiver.recv() else {
                    break;
                };
                let finished: Option<Finished> = result?;
                stop |= cancelled.load(Ordering::SeqCst);
                waiting.insert(position, finished);
                while let Some(finished) = waiting.remove(&settled) {
                    let data = inputs.remove(&settled).unwrap_or_default();
                    let index = chosen[settled];
                    let name = archive.items[index].name().to_string();
                    // `None` was never run and says nothing about the entry.
                    if let Some(mut finished) = finished {
                        self.settle(index, name, &data, &mut finished)?;
                    }
                    settled += 1;
                }
            }
            Ok(())
        })
    }

    /// Account for a finished program and show what it said.
    fn settle(
        &mut self,
        index: usize,
        name: String,
        data: &[u8],
        finished: &mut Finished,
    ) -> CliResult<()> {
        self.worst = self.worst.max(finished.code);
        if finished.code != 0 {
            self.failed += 1;
        }
        let stdout = std::mem::take(&mut finished.stdout);
        let stderr = &finished.stderr;
        let changed = self.rewriting && finished.code == 0 && stdout != data;
        if self.json {
            self.reports.push(EntryReport {
                name,
                exit_code: finished.code,
                stdout: (!self.rewriting).then(|| String::from_utf8_lossy(&stdout).into_owned()),
                stderr: String::from_utf8_lossy(stderr).into_owned(),
                changed: self.rewriting.then_some(changed),
            });
        } else {
            let label = self.prefix.then_some(name.as_str());
            if !stderr.is_empty() {
                self.out.flush()?;
                let _ = io::stderr().write_all(&labelled(stderr, label));
            }
            if !self.rewriting && !stdout.is_empty() {
                self.out.bytes(&labelled(&stdout, label))?;
            }
        }
        if changed {
            self.plan
                .changes
                .insert(index, Change::Content(stdout, None));
        }
        Ok(())
    }
}

/// Put `label` at the head of every line.
fn labelled(text: &[u8], label: Option<&str>) -> Vec<u8> {
    let Some(label) = label else {
        return text.to_vec();
    };
    let mut result = Vec::with_capacity(text.len() * 2);
    for line in text.split_inclusive(|&b| b == b'\n') {
        result.extend_from_slice(label.as_bytes());
        result.extend_from_slice(b": ");
        result.extend_from_slice(line);
    }
    // The next entry's label has to start a new line.
    if result.last() != Some(&b'\n') {
        result.push(b'\n');
    }
    result
}

fn with_name(argument: &OsString, name: &str) -> OsString {
    match argument.to_str() {
        Some(text) => text.replace("{}", name).into(),
        None => argument.clone(),
    }
}

fn exit_code(status: ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        // A crash on Windows is a negative number, which must not lose
        // against 0.
        return if code < 0 { 255 } else { code };
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    1
}

/// Ends the program when we stop caring about it.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

/// Run the program with `data` as standard input, passing its output to
/// `sink` as it comes. Trouble with the program itself is reported through
/// the exit code; an error means that `sink` failed.
fn run(
    recipe: &Recipe,
    name: &str,
    data: &[u8],
    stderr: Stdio,
    mut sink: impl FnMut(&[u8]) -> CliResult<()>,
) -> CliResult<Finished> {
    let mut command = Command::new(&recipe.program);
    command
        .args(recipe.arguments.iter().map(|a| with_name(a, name)))
        .env("OXIARC_ARCHIVE", &recipe.archive)
        .env("OXIARC_ENTRY", name)
        .env(DEPTH_ENV, current_depth().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(stderr);
    match recipe.depth_limit {
        Some(limit) => command.env(DEPTH_LIMIT_ENV, limit.to_string()),
        None => command.env_remove(DEPTH_LIMIT_ENV),
    };
    let mut child = match command.spawn() {
        Ok(child) => Running(child),
        Err(e) => {
            let (code, hopeless) = match e.kind() {
                io::ErrorKind::NotFound => (NOT_FOUND, true),
                io::ErrorKind::PermissionDenied => (NOT_EXECUTABLE, true),
                _ => (NOT_EXECUTABLE, false),
            };
            let program = recipe.program.to_string_lossy();
            crate::output::note(format_args!("Error: cannot run '{program}': {e}"));
            return Ok(Finished {
                code,
                hopeless,
                ..Finished::default()
            });
        }
    };

    let stdin = child.0.stdin.take();
    let stdout = child.0.stdout.take();
    let stderr = child.0.stderr.take();
    // All three streams at the same time: with a pipe full on either side,
    // one after the other would wait forever.
    thread::scope(|scope| {
        scope.spawn(move || {
            if let Some(mut stdin) = stdin {
                // The program is free to stop reading; its exit code says
                // whether that was a problem.
                let _ = stdin.write_all(data);
            }
        });
        let errors = stderr.map(|mut stderr| {
            scope.spawn(move || {
                let mut text = Vec::new();
                let _ = stderr.read_to_end(&mut text);
                text
            })
        });
        let mut result = Ok(());
        if let Some(mut stdout) = stdout {
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                match stdout.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(got) => result = sink(&buffer[..got]),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => result = Err(e.into()),
                }
                if result.is_err() {
                    // Also unblocks the threads above.
                    let _ = child.0.kill();
                    break;
                }
            }
        }
        let status = child.0.wait();
        let stderr = errors
            .and_then(|thread| thread.join().ok())
            .unwrap_or_default();
        result?;
        Ok(Finished {
            code: exit_code(status?),
            stderr,
            ..Finished::default()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_start_every_line_and_end_the_last() {
        assert_eq!(labelled(b"a\nb", Some("x")), b"x: a\nx: b\n");
        assert_eq!(labelled(b"a\n\n", Some("x")), b"x: a\nx: \n");
        assert_eq!(labelled(b"a", None), b"a");
    }

    #[test]
    fn output_compression_follows_the_name() {
        let gz = Some(Codec::Gzip);
        assert_eq!(outer_for("a.tgz", "a.tgz", gz), gz);
        assert_eq!(outer_for("b.tar", "a.tgz", gz), None);
        assert_eq!(outer_for("b.tar.zst", "a.tgz", gz), Some(Codec::Zstd));
        assert_eq!(outer_for("-", "a.tgz", gz), gz);
    }
}
