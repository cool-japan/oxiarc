//! `Archive::unpack` must stay inside its directory, whatever links the
//! archive contains or the directory already has.
#![cfg(unix)]

use oxiarc_archive::{TarHeader, TarWriter};
use oxiarc_tar_compat::Archive;
use std::fs;
use std::path::{Path, PathBuf};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("oxiarc_tarcompat_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("out")).expect("mkdir");
        fs::create_dir_all(root.join("outside")).expect("mkdir");
        fs::write(root.join("outside/victim"), "old").expect("write");
        Self(root)
    }

    fn out(&self) -> PathBuf {
        self.0.join("out")
    }

    fn assert_untouched(&self) {
        let outside = self.0.join("outside");
        assert_eq!(fs::read(outside.join("victim")).expect("read"), b"old");
        assert_eq!(fs::read_dir(outside).expect("list").count(), 1);
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn unpack(out: &Path, fill: impl Fn(&mut TarWriter<Vec<u8>>)) -> std::io::Result<()> {
    let mut writer = TarWriter::new(Vec::new());
    fill(&mut writer);
    let data = writer.into_inner().expect("finish");
    Archive::new(&data[..]).unpack(out)
}

fn hard_link(name: &str, target: &str) -> TarHeader {
    let mut header = TarHeader::new_symlink(name, target);
    header.typeflag = b'1';
    header
}

#[test]
fn nothing_is_written_through_a_link_that_leads_out() {
    for absolute in [false, true] {
        let scratch = Scratch::new(if absolute { "abs" } else { "rel" });
        let target = if absolute {
            scratch.0.join("outside").to_string_lossy().into_owned()
        } else {
            "../outside".to_string()
        };
        let result = unpack(&scratch.out(), |tar| {
            tar.add_symlink("ln", &target).expect("add");
            tar.add_file("ln/x", b"new").expect("add");
        });
        assert!(result.is_err());
        scratch.assert_untouched();
    }
}

#[test]
fn a_link_left_from_before_is_not_followed() {
    let scratch = Scratch::new("left");
    std::os::unix::fs::symlink("../outside", scratch.out().join("ln")).expect("link");
    assert!(
        unpack(&scratch.out(), |t| t
            .add_file("ln/victim", b"new")
            .expect("add"))
        .is_err()
    );
    assert!(
        unpack(&scratch.out(), |t| t
            .add_file("ln/a/b", b"new")
            .expect("add"))
        .is_err()
    );
    scratch.assert_untouched();
}

#[test]
fn a_file_replaces_a_link_of_the_same_name() {
    let scratch = Scratch::new("same");
    unpack(&scratch.out(), |tar| {
        tar.add_symlink("doc", "../outside/victim").expect("add");
        tar.add_file("doc", b"new").expect("add");
    })
    .expect("unpack");
    assert_eq!(fs::read(scratch.out().join("doc")).expect("read"), b"new");
    scratch.assert_untouched();
}

#[test]
fn hard_links_are_looked_up_in_the_destination() {
    let scratch = Scratch::new("hard");
    unpack(&scratch.out(), |tar| {
        tar.add_file("d/a", b"data").expect("add");
        tar.add_entry_from_header(&hard_link("d/b", "d/a"), &[])
            .expect("add");
    })
    .expect("unpack");
    assert_eq!(fs::read(scratch.out().join("d/b")).expect("read"), b"data");
    for target in ["../outside/victim", "ln/victim"] {
        let result = unpack(&scratch.out(), |tar| {
            tar.add_symlink("ln", "../outside").expect("add");
            tar.add_entry_from_header(&hard_link("stolen", target), &[])
                .expect("add");
        });
        assert!(result.is_err(), "{target}");
        assert!(!scratch.out().join("stolen").exists());
    }
    scratch.assert_untouched();
}

#[test]
fn links_that_stay_inside_still_work() {
    let scratch = Scratch::new("inside");
    unpack(&scratch.out(), |tar| {
        tar.add_file("real/a", b"a").expect("add");
        tar.add_symlink("ln", "real").expect("add");
        tar.add_file("ln/b", b"b").expect("add");
    })
    .expect("unpack");
    assert_eq!(fs::read(scratch.out().join("real/b")).expect("read"), b"b");
}
