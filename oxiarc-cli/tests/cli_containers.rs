//! Changing archives without damaging them: `put`, `add`, `exec`, `create`
//! and `convert`.

mod common;

use common::{Scratch, code, stderr};
use oxiarc_archive::ZipReader;
use std::io::Cursor;

type Zip = ZipReader<Cursor<Vec<u8>>>;

fn zip(scratch: &Scratch, name: &str) -> Zip {
    ZipReader::new(Cursor::new(scratch.read(name))).expect("a valid ZIP")
}

fn names(zip: &Zip) -> Vec<&str> {
    zip.entries().iter().map(|e| e.name.as_str()).collect()
}

/// A small EPUB made from a directory.
fn book(scratch: &Scratch) {
    scratch.write("book/META-INF/container.xml", "<container/>");
    scratch.write("book/OEBPS/a.xhtml", "<html>draft</html>".repeat(50));
    scratch.write("book/OEBPS/content.opf", "<package>draft</package>");
    scratch.write("book/mimetype", "application/epub+zip");
    scratch.ok(&["create", "book.epub", "book"]);
}

fn assert_epub_head(data: &[u8]) {
    assert_eq!(&data[30..58], b"mimetypeapplication/epub+zip");
    assert_eq!(&data[8..10], [0, 0], "stored");
    assert_eq!(&data[28..30], [0, 0], "no extra field");
}

#[test]
fn an_epub_starts_with_its_mimetype_and_stays_that_way() {
    let scratch = Scratch::new("epub");
    book(&scratch);
    assert_epub_head(&scratch.read("book.epub"));
    assert_eq!(
        names(&zip(&scratch, "book.epub"))[..3],
        ["mimetype", "META-INF/", "META-INF/container.xml"]
    );
    scratch.write("mimetype", "application/epub+zip");
    for args in [
        &["put", "book.epub", "mimetype", "mimetype"][..],
        &["add", "book.epub", "mimetype"],
        &["put", "book.epub", "OEBPS/new.txt", "mimetype"],
    ] {
        scratch.ok(args);
        assert_epub_head(&scratch.read("book.epub"));
    }
    for args in [
        &["convert", "book.epub", "copy.zip"][..],
        &["convert", "--reproducible", "book.epub", "same.epub"],
    ] {
        scratch.ok(args);
        assert_epub_head(&scratch.read(args[args.len() - 1]));
    }
}

#[test]
fn put_replaces_in_place_and_appends_otherwise() {
    let scratch = Scratch::new("put");
    for name in ["one", "two", "three"] {
        scratch.write(name, name.repeat(100));
    }
    for archive in ["a.zip", "a.tar", "a.lzh", "a.tar.xz"] {
        scratch.ok(&["create", archive, "one", "two", "three"]);
        let output = scratch.piped(&["put", archive, "two"], b"changed");
        assert_eq!(code(&output), 0, "{archive}: {}", stderr(&output));
        assert_eq!(output.stdout, b"");
        let output = scratch.piped(&["put", archive, "sub/four", "-"], b"4");
        assert_eq!(code(&output), 0);
        let order = scratch.ok_text(&["list", "-q", "--sort", "none", archive]);
        assert_eq!(order, "one\ntwo\nthree\nsub/four\n", "{archive}");
        assert_eq!(
            scratch.ok(&["cat", archive, "two", "sub/four"]),
            b"changed4"
        );
        assert_eq!(scratch.ok(&["cat", archive, "one"]), scratch.read("one"));
        scratch.ok(&["test", archive]);
    }
    // One that is not there yet, and names that are no names.
    assert_eq!(code(&scratch.piped(&["put", "new.zip", "x"], b"x")), 0);
    assert_eq!(scratch.ok(&["cat", "new.zip", "x"]), b"x");
    for name in ["../x", "/x", "x/", ""] {
        assert_eq!(code(&scratch.piped(&["put", "new.zip", name], b"")), 2);
    }
    let output = scratch.piped(&["put", "new.7z", "x"], b"x");
    assert_eq!(code(&output), 2);
    assert!(!scratch.names().iter().any(|n| n.ends_with(".tmp")));
}

#[test]
fn unchanged_entries_are_copied_byte_for_byte() {
    let scratch = Scratch::new("raw");
    book(&scratch);
    let mut before = zip(&scratch, "book.epub");
    let output = scratch.piped(&["put", "book.epub", "OEBPS/content.opf"], b"<new/>");
    assert_eq!(code(&output), 0);
    let mut after = zip(&scratch, "book.epub");
    assert_eq!(names(&before), names(&after));
    for index in 0..before.entries().len() {
        let (old, new) = (before.record(index).cloned(), after.record(index).cloned());
        let (old, new) = (old.expect("record"), new.expect("record"));
        assert_eq!(old.external_attributes, new.external_attributes);
        if before.entries()[index].name != "OEBPS/content.opf" {
            assert_eq!((old.crc32, &old.extra), (new.crc32, &new.extra));
            let raw = |zip: &mut Zip| {
                let entry = zip.entries()[index].clone();
                zip.extract_raw(&entry).expect("raw data")
            };
            assert_eq!(raw(&mut before), raw(&mut after));
        }
    }
}

#[test]
fn add_replaces_in_zip_and_lzh_but_appends_to_tar() {
    let scratch = Scratch::new("add");
    scratch.write("note.txt", "old");
    scratch.write("other.txt", "other");
    for archive in ["a.zip", "a.lzh", "a.tar"] {
        scratch.write("note.txt", "old");
        scratch.ok(&["create", archive, "note.txt", "other.txt"]);
        scratch.write("note.txt", "new");
        scratch.ok(&["add", archive, "note.txt"]);
        let order = scratch.ok_text(&["list", "-q", "--sort", "none", archive]);
        let expected = if archive == "a.tar" {
            "note.txt\nother.txt\nnote.txt\n"
        } else {
            "note.txt\nother.txt\n"
        };
        assert_eq!(order, expected, "{archive}");
        scratch.ok(&["extract", archive, "-o", "out"]);
        assert_eq!(scratch.read("out/note.txt"), b"new", "{archive}");
    }
}

#[test]
fn convert_keeps_the_last_of_entries_with_one_name() {
    let scratch = Scratch::new("dup");
    scratch.write("f", "old");
    scratch.ok(&["create", "a.tar", "f"]);
    scratch.write("f", "new");
    scratch.ok(&["add", "a.tar", "f"]);
    for archive in ["b.zip", "b.lzh"] {
        scratch.ok(&["convert", "a.tar", archive]);
        assert_eq!(scratch.ok(&["cat", archive]), b"new", "{archive}");
    }
}

#[test]
fn long_and_foreign_names_survive_in_tar() {
    let scratch = Scratch::new("long");
    let long = format!("{}/{}.txt", "d".repeat(90), "f".repeat(120));
    let japanese = format!("{}.txt", "日本語".repeat(20));
    for name in [&long, &japanese] {
        scratch.write(&format!("t/{name}"), "a");
    }
    scratch.ok(&["create", "a.tar", "t"]);
    let listed = scratch.ok_text(&["list", "-q", "a.tar"]);
    scratch.write("new", "b");
    for name in [&long, &japanese] {
        let entry = format!("t/{name}");
        scratch.ok(&["put", "a.tar", &entry, "new"]);
        assert_eq!(scratch.ok(&["cat", "a.tar", &entry]), b"b");
    }
    assert_eq!(scratch.ok_text(&["list", "-q", "a.tar"]), listed);
}

#[test]
fn what_precedes_a_zip_survives_a_change() {
    let scratch = Scratch::new("pyz");
    scratch.write("a.txt", "a");
    scratch.ok(&["create", "plain.zip", "a.txt"]);
    let mut pyz = b"#!/usr/bin/env python3\n".to_vec();
    pyz.extend(scratch.read("plain.zip"));
    scratch.write("app.pyz", pyz);
    let output = scratch.piped(&["put", "app.pyz", "b.txt"], b"b");
    assert_eq!(code(&output), 0, "{output:?}");
    assert!(stderr(&output).contains("warning"), "{output:?}");
    assert!(
        scratch
            .read("app.pyz")
            .starts_with(b"#!/usr/bin/env python3\nPK")
    );
    assert_eq!(scratch.ok(&["cat", "app.pyz"]), b"ab");
}

#[test]
fn concatenated_zips_show_the_last_one() {
    let scratch = Scratch::new("concat");
    scratch.write("a.txt", "a");
    scratch.write("b.txt", "b");
    scratch.ok(&["create", "a.zip", "a.txt"]);
    scratch.ok(&["create", "b.zip", "b.txt"]);
    let both = [scratch.read("a.zip"), scratch.read("b.zip")].concat();
    scratch.write("c.zip", both);
    assert_eq!(scratch.ok_text(&["list", "-q", "c.zip"]), "b.txt\n");
    assert_eq!(scratch.ok(&["cat", "c.zip"]), b"b");
}

#[test]
fn encrypted_archives_are_read_but_not_rewritten() {
    let scratch = Scratch::new("crypt");
    let mut writer = oxiarc_archive::ZipWriter::new(Vec::new());
    writer
        .add_encrypted_file("secret", b"content", b"pw")
        .expect("add");
    let data = writer.into_inner().expect("finish");
    scratch.write("a.zip", &data);
    let password = ["--password", "pw"];
    let cat = [&["cat", "a.zip"][..], &password].concat();
    assert_eq!(scratch.ok(&cat), b"content");
    scratch.ok(&[&["test", "a.zip"][..], &password].concat());
    let wrong = scratch.run(&["cat", "a.zip", "--password", "no"]);
    assert_eq!(code(&wrong), 2);
    scratch.write("f", "f");
    for args in [
        &["put", "a.zip", "x", "f"][..],
        &["add", "a.zip", "f"],
        &["exec", "-i", "a.zip", "--password", "pw", "--", "cat"],
    ] {
        let output = scratch.run(args);
        assert_eq!(code(&output), 1, "{args:?}: {output:?}");
        assert!(stderr(&output).contains("encrypted"));
    }
    assert_eq!(scratch.read("a.zip"), data);
}

#[test]
fn create_chooses_and_names_files() {
    let scratch = Scratch::new("choose");
    for name in [
        "p/src/a.rs",
        "p/src/.DS_Store",
        "p/target/x.o",
        "p/src/b c.rs",
    ] {
        scratch.write(name, name);
    }
    let listed = |args: &[&str]| {
        scratch.ok(&[&["create", "x.zip"], args].concat());
        scratch.ok_text(&["list", "-q", "x.zip"])
    };
    assert_eq!(
        listed(&["p", "--exclude", ".DS_Store", "-X", "p/target"]),
        "p/\np/src/\np/src/a.rs\np/src/b c.rs\n"
    );
    assert_eq!(listed(&["-C", "p", "src/a.rs"]), "src/a.rs\n");
    assert_eq!(
        listed(&["p/src/a.rs", "--prefix", "in/side"]),
        "in/side/a.rs\n"
    );
    assert_eq!(listed(&["-C", "p/target", "."]), "x.o\n");
    let output = scratch.piped(
        &["create", "y.zip", "--files-from", "-", "-0"],
        b"p/src/b c.rs\0p/src/a.rs\0",
    );
    assert_eq!(code(&output), 0, "{output:?}");
    assert_eq!(
        scratch.ok_text(&["list", "-q", "y.zip"]),
        "p/src/a.rs\np/src/b c.rs\n"
    );
    // The archive never contains itself.
    scratch.ok(&["create", "p/self.zip", "p"]);
    scratch.ok(&["create", "p/self.zip", "p"]);
    assert!(
        !scratch
            .ok_text(&["list", "p/self.zip"])
            .contains("self.zip\n")
    );
}

#[test]
fn reproducible_means_identical() {
    let scratch = Scratch::new("repro");
    book(&scratch);
    let build = |archive: &str, zone: &str, epoch: Option<&str>| {
        let _ = std::fs::remove_file(scratch.path(archive));
        let mut command = scratch.command(&["create", "--reproducible", archive, "book"]);
        command.env("TZ", zone);
        if let Some(epoch) = epoch {
            command.env("SOURCE_DATE_EPOCH", epoch);
        }
        let output = command.output().expect("run");
        assert_eq!(code(&output), 0, "{output:?}");
        scratch.read(archive)
    };
    for archive in ["r.zip", "r.epub", "r.tar", "r.tar.gz", "r.lzh"] {
        let first = build(archive, "UTC", None);
        let late = std::time::SystemTime::now() + std::time::Duration::from_secs(7200);
        filetime::set_file_mtime(scratch.path("book/mimetype"), late.into()).expect("touch");
        assert!(first == build(archive, "Asia/Vientiane", None), "{archive}");
        let dated = build(archive, "UTC", Some("1700000000"));
        assert!(first != dated, "{archive}: the date is used");
        assert!(dated == build(archive, "America/New_York", Some("1700000000")));
    }
    // Two different ways to pack the same files end up the same.
    scratch.ok(&["create", "one.zip", "-C", "book", "OEBPS", "mimetype"]);
    scratch.ok(&[
        "create", "-l", "best", "two.zip", "-C", "book", "mimetype", "OEBPS",
    ]);
    for name in ["one", "two"] {
        let (from, to) = (format!("{name}.zip"), format!("{name}-r.zip"));
        scratch.ok(&["convert", "--reproducible", &from, &to]);
    }
    assert!(scratch.read("one-r.zip") == scratch.read("two-r.zip"));
    let bad = scratch
        .command(&["create", "--reproducible", "x.zip", "book"])
        .env("SOURCE_DATE_EPOCH", "yesterday")
        .output()
        .expect("run");
    assert_eq!(code(&bad), 2);
}

#[cfg(unix)]
mod unix {
    use super::common::noise;
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::time::{Duration, UNIX_EPOCH};

    /// Modes, times and links that have to survive.
    fn tree(scratch: &Scratch) {
        scratch.write("dir/run.sh", "#!/bin/sh\n");
        scratch.write("dir/private", "p");
        symlink("run.sh", scratch.path("dir/link")).expect("link");
        for (name, mode, secs) in [
            ("dir/run.sh", 0o755, 1_700_000_001),
            ("dir/private", 0o600, 1_720_000_002),
            ("dir", 0o750, 1_710_000_003),
        ] {
            let path = scratch.path(name);
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
            let time = UNIX_EPOCH + Duration::from_secs(secs);
            filetime::set_file_mtime(&path, time.into()).expect("utime");
        }
    }

    fn assert_tree(scratch: &Scratch, at: &str, what: &str) {
        for (name, mode, secs) in [
            ("run.sh", 0o755, 1_700_000_001),
            ("private", 0o600, 1_720_000_002),
            ("", 0o750, 1_710_000_003),
        ] {
            let meta =
                std::fs::symlink_metadata(scratch.path(&format!("{at}/dir/{name}"))).expect("stat");
            assert_eq!(meta.mode() & 0o7777, mode, "{what}: mode of {name:?}");
            assert_eq!(meta.mtime(), secs, "{what}: time of {name:?}");
        }
        let link = std::fs::read_link(scratch.path(&format!("{at}/dir/link"))).expect("a link");
        assert_eq!(link.to_string_lossy(), "run.sh", "{what}");
    }

    #[test]
    fn attributes_survive_every_route_in_every_time_zone() {
        let scratch = Scratch::new("attributes");
        tree(&scratch);
        for zone in ["UTC", "Asia/Vientiane", "America/New_York"] {
            let run = |args: &[&str]| {
                let output = scratch.command(args).env("TZ", zone).output().expect("run");
                assert_eq!(code(&output), 0, "{zone} {args:?}: {output:?}");
            };
            run(&["create", "a.tar.gz", "dir"]);
            run(&["convert", "a.tar.gz", "b.zip"]);
            run(&["convert", "b.zip", "c.tar"]);
            scratch.write("extra", "x");
            run(&["add", "b.zip", "extra"]);
            for archive in ["a.tar.gz", "b.zip", "c.tar"] {
                run(&["extract", "-p", archive, "-o", "out"]);
                assert_tree(&scratch, "out", &format!("{zone} {archive}"));
                std::fs::remove_dir_all(scratch.path("out")).expect("clean");
                std::fs::remove_file(scratch.path(archive)).expect("clean");
            }
        }
    }

    #[test]
    fn exec_reads_every_file_and_combines_exit_codes() {
        let scratch = Scratch::new("exec");
        for (name, text) in [("1.xml", "one\n"), ("2.xml", "two\n"), ("3.txt", "three\n")] {
            scratch.write(&format!("d/{name}"), text);
        }
        symlink("1.xml", scratch.path("d/ln")).expect("link");
        scratch.ok(&["create", "a.zip", "d"]);
        let run = |args: &[&str]| scratch.run(&[&["exec", "a.zip"], args].concat());
        for jobs in ["1", "4"] {
            let j = ["-j", jobs];
            let output = run(&[&j[..], &["--", "cat"]].concat());
            assert_eq!(output.stdout, b"one\ntwo\nthree\n", "archive order");
            let output = run(&[&j[..], &["--prefix", "-I", "*.xml", "--", "cat"]].concat());
            assert_eq!(output.stdout, b"d/1.xml: one\nd/2.xml: two\n");
            // The highest code counts, not the last.
            let script = r#"case "$1" in *1*) exit 3;; *2*) exit 7;; esac"#;
            let output = run(&[&j[..], &["--", "sh", "-c", script, "sh", "{}"]].concat());
            assert_eq!(code(&output), 7);
            let output = run(&[&j[..], &["--", "sh", "-c", "kill -9 $$"]].concat());
            assert_eq!(code(&output), 128 + 9);
        }
        let output = run(&["--", "sh", "-c", "echo $OXIARC_ARCHIVE $OXIARC_ENTRY"]);
        assert!(output.stdout.starts_with(b"a.zip d/1.xml\n"), "{output:?}");
        assert_eq!(code(&run(&["--", "oxiarc-no-such-program"])), 127);
        assert_eq!(code(&run(&["--", "/dev/null"])), 126);
        let nothing = run(&["-I", "*.nothing", "--", "true"]);
        assert_eq!(code(&nothing), 1);
        assert!(!stderr(&nothing).is_empty());
        let script = "echo $OXIARC_ENTRY; exit 1";
        let fast = run(&["--fail-fast", "--", "sh", "-c", script]);
        assert_eq!(fast.stdout, b"d/1.xml\n");
        // With several at once, what is only queued does not start either.
        let mut many = oxiarc_archive::ZipWriter::new(Vec::new());
        for index in 0..40 {
            many.add_file(&format!("{index:02}"), b"").expect("add");
        }
        scratch.write("many.zip", many.into_inner().expect("finish"));
        let script = r#"touch "ran-$OXIARC_ENTRY"; [ "$OXIARC_ENTRY" != 00 ] && sleep 1; exit 1"#;
        let args = [
            "exec",
            "many.zip",
            "-j",
            "2",
            "--fail-fast",
            "--",
            "sh",
            "-c",
            script,
        ];
        assert_eq!(code(&scratch.run(&args)), 1);
        let ran = scratch
            .names()
            .iter()
            .filter(|n| n.starts_with("ran-"))
            .count();
        assert!(ran <= 3, "{ran} commands were started");

        let output = run(&["--json", "-I", "*.xml", "--", "sh", "-c", "cat; exit 5"]);
        assert_eq!(code(&output), 5);
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
        assert_eq!(report["exit_code"], 5);
        assert_eq!(report["entries"][1]["name"], "d/2.xml");
        assert_eq!(report["entries"][1]["stdout"], "two\n");
    }

    /// Names are data, never commands.
    #[test]
    fn exec_involves_no_shell() {
        let scratch = Scratch::new("shell");
        let name = "$(touch pwned); echo `id`";
        let mut writer = oxiarc_archive::ZipWriter::new(Vec::new());
        writer.add_file(name, b"x").expect("add");
        scratch.write("a.zip", writer.into_inner().expect("finish"));
        let shown = scratch.ok_text(&["exec", "a.zip", "--", "echo", "<{}>"]);
        assert_eq!(shown, format!("<{name}>\n"));
        assert_eq!(scratch.names(), ["a.zip"]);
    }

    #[test]
    fn exec_survives_big_contents_and_readers_that_stop() {
        let scratch = Scratch::new("big");
        let data = noise(8 << 20);
        scratch.write("big", &data);
        scratch.write("big2", &data);
        scratch.ok(&["create", "-l", "store", "a.zip", "big", "big2"]);
        for jobs in ["1", "2"] {
            let output = scratch.ok(&["exec", "a.zip", "-j", jobs, "--", "cat"]);
            assert!(output == [&data[..], &data[..]].concat());
            let first = scratch.ok(&["exec", "a.zip", "-j", jobs, "--", "head", "-c", "1"]);
            assert_eq!(first, [data[0], data[0]]);
        }
        scratch.ok(&["exec", "-o", "b.zip", "a.zip", "--", "cat"]);
        assert!(scratch.ok(&["cat", "b.zip", "big"]) == data);
    }

    #[test]
    fn exec_in_place_changes_all_or_nothing() {
        let scratch = Scratch::new("inplace");
        book(&scratch);
        let before = scratch.read("book.epub");
        let filter = ["exec", "-i", "book.epub", "-I", "*.xhtml"];
        for command in [
            &["--", "false"][..],
            &["--", "sh", "-c", "echo partial; exit 1"],
        ] {
            assert_eq!(code(&scratch.run(&[&filter[..], command].concat())), 1);
            assert_eq!(scratch.read("book.epub"), before);
        }
        // One failure spoils the lot.
        let script = r#"test "$OXIARC_ENTRY" != OEBPS/content.opf"#;
        let output = scratch.run(&[
            "exec",
            "-i",
            "book.epub",
            "-j",
            "3",
            "--",
            "sh",
            "-c",
            script,
        ]);
        assert_eq!(code(&output), 1);
        assert_eq!(scratch.read("book.epub"), before);
        assert_eq!(scratch.names(), ["book", "book.epub"], "no leftovers");

        let edit = ["--", "sed", "s/draft/final/g"];
        scratch.ok(&[&["exec", "-i", "book.epub", "-I", "*.opf"][..], &edit].concat());
        let opf = scratch.ok(&["cat", "book.epub", "OEBPS/content.opf"]);
        assert_eq!(opf, b"<package>final</package>");
        let page = scratch.ok(&["cat", "book.epub", "OEBPS/a.xhtml"]);
        assert_eq!(page, scratch.read("book/OEBPS/a.xhtml"));
        assert_epub_head(&scratch.read("book.epub"));
    }

    #[test]
    fn exec_copies_unchanged_archives_exactly() {
        let scratch = Scratch::new("copy");
        tree(&scratch);
        for name in ["a.zip", "a.tar", "a.tar.gz"] {
            scratch.ok(&["create", name, "dir"]);
            let out = format!("copy-{name}");
            scratch.ok(&["exec", "-o", &out, name, "--", "cat"]);
            assert!(scratch.read(name) == scratch.read(&out), "{name}");
        }
        let stdout = scratch.ok(&["exec", "-o", "-", "a.zip", "--", "cat"]);
        assert!(stdout == scratch.read("a.zip"));
    }

    #[test]
    fn nested_archives_respect_the_depth_limit() {
        let scratch = Scratch::new("depth");
        scratch.write("0", "core");
        scratch.ok(&["create", "1.zip", "0"]);
        scratch.ok(&["create", "2.zip", "1.zip"]);
        let program = env!("CARGO_BIN_EXE_oxiarc");
        let run = |limit: &str| {
            let limit = format!("depth={limit}");
            scratch.run(&[
                "exec", "2.zip", "--limit", &limit, "--", program, "cat", "-",
            ])
        };
        assert_eq!(run("2").stdout, b"core");
        let refused = run("1");
        assert_eq!(code(&refused), 1);
        assert!(stderr(&refused).contains("depth=1"), "{refused:?}");
    }

    #[test]
    fn devices_as_output_are_written_not_replaced() {
        let scratch = Scratch::new("devnull");
        scratch.write("f", "f");
        scratch.ok(&["create", "-f", "zip", "/dev/null", "f"]);
        assert!(!std::fs::metadata("/dev/null").expect("stat").is_file());
    }
}
