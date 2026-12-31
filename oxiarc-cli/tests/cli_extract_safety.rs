//! `extract` must never write outside the output directory, whatever the
//! archive says and whatever is already there.
#![cfg(unix)]

mod common;

use common::{Scratch, code, exists, stderr};
use oxiarc_archive::zip::{ZipEntryOptions, ZipWriter};
use oxiarc_archive::{TarHeader, TarWriter};
use std::os::unix::fs::{MetadataExt, symlink};

enum Entry<'a> {
    File(&'a str, &'a [u8]),
    Symlink(&'a str, &'a str),
}
use Entry::{File, Symlink};

fn tar(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut writer = TarWriter::new(Vec::new());
    for entry in entries {
        match entry {
            File(name, data) => writer.add_file(name, data),
            Symlink(name, target) => writer.add_symlink(name, target),
        }
        .expect("add to TAR");
    }
    writer.into_inner().expect("finish TAR")
}

fn zip(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Vec::new());
    let options = ZipEntryOptions::new();
    for entry in entries {
        match entry {
            File(name, data) => writer.add_file_with(name, data, &options),
            Symlink(name, target) => writer.add_symlink_with(name, target, &options),
        }
        .expect("add to ZIP");
    }
    writer.into_inner().expect("finish ZIP")
}

/// Write the entries as TAR, tar.gz and ZIP, and run `check` on each.
fn in_every_format(tag: &str, entries: &[Entry<'_>], check: impl Fn(&Scratch, &str)) {
    let gz = oxiarc_archive::gzip::compress(&tar(entries), 6).expect("gzip");
    for (name, data) in [
        ("a.tar", tar(entries)),
        ("a.tar.gz", gz),
        ("a.zip", zip(entries)),
    ] {
        let scratch = Scratch::new(&format!("{tag}_{}", name.replace('.', "_")));
        scratch.write(name, data);
        scratch.write("outside/victim", "original");
        check(&scratch, name);
        assert_eq!(
            scratch.read("outside/victim"),
            b"original",
            "{name} changed a file outside"
        );
        let outside: Vec<_> = std::fs::read_dir(scratch.path("outside"))
            .expect("list")
            .collect();
        assert_eq!(outside.len(), 1, "{name} created a file outside");
    }
}

#[test]
fn a_relative_link_is_no_way_out() {
    let entries = [Symlink("ln", "../outside"), File("ln/x.txt", b"x")];
    in_every_format("rel", &entries, |scratch, archive| {
        let output = scratch.run(&["extract", archive, "-o", "out"]);
        assert_eq!(code(&output), 1, "{output:?}");
        assert!(stderr(&output).contains("--allow-external-links"));
        // The link was not made, so the file lands in a real directory.
        assert_eq!(scratch.read("out/ln/x.txt"), b"x");
    });
}

#[test]
fn an_absolute_link_is_no_way_out() {
    let target = std::env::temp_dir();
    let target = target.to_string_lossy();
    let entries = [Symlink("ln", &target), File("ln/oxiarc_escaped", b"x")];
    in_every_format("abs", &entries, |scratch, archive| {
        let output = scratch.run(&["extract", archive, "-o", "out"]);
        assert_eq!(code(&output), 1, "{output:?}");
        assert!(!exists(&std::env::temp_dir().join("oxiarc_escaped")));
    });
}

#[test]
fn a_file_replaces_a_link_of_the_same_name() {
    let entries = [
        Symlink("doc", "../outside/victim"),
        File("doc", b"new content"),
    ];
    in_every_format("same", &entries, |scratch, archive| {
        for extra in [&[][..], &["--allow-external-links"]] {
            let mut args = vec!["extract", archive, "-o", "out"];
            args.extend(extra);
            scratch.run(&args);
            let meta = std::fs::symlink_metadata(scratch.path("out/doc")).expect("stat");
            assert!(meta.is_file(), "{archive}: still a link");
            assert_eq!(scratch.read("out/doc"), b"new content");
        }
    });
}

#[test]
fn a_link_left_by_an_earlier_run_is_not_followed() {
    let entries = [File("ln/victim", b"changed"), File("ok.txt", b"ok")];
    in_every_format("left", &entries, |scratch, archive| {
        std::fs::create_dir(scratch.path("out")).expect("mkdir");
        symlink("../outside", scratch.path("out/ln")).expect("link");
        let output = scratch.run(&["extract", archive, "-o", "out"]);
        assert_eq!(code(&output), 1, "{output:?}");
        assert!(stderr(&output).contains("symbolic link"));
        assert_eq!(scratch.read("out/ok.txt"), b"ok", "the rest is extracted");
    });
}

/// Drive letters are dropped where a path can start with one; any other colon
/// belongs to the name, as in the manual pages of Perl's `B::` modules.
#[test]
fn drives_are_dropped_and_other_colons_kept() {
    let entries = [
        File("/C:/../outside/victim", b"1"),
        File("C:D:two", b"2"),
        File("man3/B::Deparse.3pm", b"3"),
    ];
    in_every_format("colon", &entries, |scratch, archive| {
        let output = scratch.run(&["extract", archive, "-o", "out"]);
        assert_eq!(code(&output), 0, "{output:?}");
        assert_eq!(scratch.read("out/outside/victim"), b"1");
        assert_eq!(scratch.read("out/two"), b"2");
        assert_eq!(scratch.read("out/man3/B::Deparse.3pm"), b"3");
    });
}

/// `x -> .` makes `x/..` look like it stays inside while it leads out.
#[test]
fn stacked_links_are_no_way_out() {
    let entries = [
        Symlink("x", "."),
        Symlink("y", "x/../outside"),
        File("y/z", b"z"),
    ];
    in_every_format("stack", &entries, |scratch, archive| {
        let output = scratch.run(&["extract", archive, "-o", "out"]);
        assert_eq!(code(&output), 1, "{output:?}");
    });
}

#[test]
fn even_allowed_external_links_are_not_written_through() {
    let entries = [Symlink("ln", "../outside"), File("ln/x.txt", b"x")];
    in_every_format("allow", &entries, |scratch, archive| {
        let output = scratch.run(&["extract", archive, "-o", "out", "--allow-external-links"]);
        assert_eq!(code(&output), 1, "{output:?}");
        let target = std::fs::read_link(scratch.path("out/ln")).expect("the link itself");
        assert_eq!(target.to_string_lossy(), "../outside");
    });
}

#[test]
fn harmless_links_and_a_linked_output_directory_work() {
    let entries = [
        File("d/real.txt", b"real"),
        Symlink("d/near", "real.txt"),
        Symlink("d/up", "../d/real.txt"),
    ];
    in_every_format("good", &entries, |scratch, archive| {
        std::fs::create_dir(scratch.path("store")).expect("mkdir");
        symlink("store", scratch.path("out")).expect("link");
        scratch.ok(&["extract", archive, "-o", "out"]);
        assert_eq!(scratch.read("store/d/near"), b"real");
        assert_eq!(scratch.read("store/d/up"), b"real");
        // Again, over what is there now.
        scratch.ok(&["extract", archive, "-o", "out"]);
    });
}

fn hard_link(name: &str, target: &str) -> TarHeader {
    let mut header = TarHeader::new_symlink(name, target);
    header.typeflag = b'1';
    header
}

#[test]
fn tar_hard_links_keep_their_content() {
    let scratch = Scratch::new("hardlink");
    let mut writer = TarWriter::new(Vec::new());
    writer.add_file("h/b.txt", b"data").expect("add");
    writer
        .add_entry_from_header(&hard_link("h/a.txt", "h/b.txt"), &[])
        .expect("add link");
    writer
        .add_entry_from_header(&hard_link("h/bad", "../../etc/passwd"), &[])
        .expect("add link");
    scratch.write("a.tar", writer.into_inner().expect("finish"));

    let output = scratch.run(&["extract", "a.tar", "-o", "all"]);
    assert_eq!(code(&output), 1, "the link to nothing is reported");
    assert!(!exists(&scratch.path("all/h/bad")));
    let stat = |name: &str| std::fs::symlink_metadata(scratch.path(name)).expect("stat");
    assert!(stat("all/h/a.txt").is_file());
    assert_eq!(scratch.read("all/h/a.txt"), b"data");
    assert_eq!(stat("all/h/a.txt").ino(), stat("all/h/b.txt").ino());

    // Without the file it links to, the link still has its content.
    scratch.ok(&["extract", "a.tar", "-o", "one", "h/a.txt"]);
    assert_eq!(scratch.read("one/h/a.txt"), b"data");
    assert!(!exists(&scratch.path("one/h/b.txt")));

    assert_eq!(scratch.ok(&["cat", "a.tar", "h/a.txt"]), b"data");
    scratch.ok(&["convert", "a.tar", "a.zip"]);
    assert_eq!(scratch.ok(&["cat", "a.zip", "h/a.txt"]), b"data");
}

/// Extracting must not write into a file that merely shares its inode with
/// what is being replaced.
#[test]
fn replaced_files_do_not_drag_their_hard_links_along() {
    let scratch = Scratch::new("inode");
    scratch.write("a.zip", zip(&[File("f", b"new")]));
    scratch.write("keep", "old");
    std::fs::create_dir(scratch.path("out")).expect("mkdir");
    std::fs::hard_link(scratch.path("keep"), scratch.path("out/f")).expect("link");
    scratch.ok(&["extract", "a.zip", "-o", "out"]);
    assert_eq!(scratch.read("out/f"), b"new");
    assert_eq!(scratch.read("keep"), b"old");
}
