//! `ZipArchive::extract` must stay inside its directory even if links are
//! already there.
#![cfg(unix)]

use oxiarc_zip_compat::ZipArchive;
use std::io::Cursor;

fn archive(name: &str) -> ZipArchive<Cursor<Vec<u8>>> {
    let mut writer = oxiarc_archive::ZipWriter::new(Vec::new());
    writer.add_file(name, b"new").expect("add");
    ZipArchive::new(Cursor::new(writer.into_inner().expect("finish"))).expect("open")
}

#[test]
fn extract_does_not_write_through_links() {
    let root = std::env::temp_dir().join(format!("oxiarc_zipcompat_links_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (out, outside) = (root.join("out"), root.join("outside"));
    std::fs::create_dir_all(&out).expect("mkdir");
    std::fs::create_dir_all(&outside).expect("mkdir");
    std::fs::write(outside.join("victim"), "old").expect("write");

    std::os::unix::fs::symlink("../outside", out.join("dir")).expect("link");
    assert!(archive("dir/victim").extract(&out).is_err());

    std::os::unix::fs::symlink("../outside/victim", out.join("file")).expect("link");
    archive("file").extract(&out).expect("the link is replaced");
    assert_eq!(std::fs::read(out.join("file")).expect("read"), b"new");

    assert_eq!(std::fs::read(outside.join("victim")).expect("read"), b"old");
    archive("a/b/c").extract(&out).expect("ordinary paths work");
    assert_eq!(std::fs::read(out.join("a/b/c")).expect("read"), b"new");
    let _ = std::fs::remove_dir_all(&root);
}
