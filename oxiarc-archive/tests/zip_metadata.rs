//! Metadata, prefixed archives and verbatim copies: what a tool that edits
//! ZIP files in place relies on.

use oxiarc_archive::zip::{
    DosDateTime, ZipCompressionLevel, ZipEntryOptions, ZipReader, ZipWriter,
};
use oxiarc_archive::{ArchiveFormat, TarReader, TarWriter};
use oxiarc_core::EntryType;
use oxiarc_core::error::{OxiArcError, Result};
use std::io::Cursor;
use std::time::{Duration, UNIX_EPOCH};

fn sample(names: &[(&str, &[u8])]) -> Result<Vec<u8>> {
    let mut w = ZipWriter::new(Vec::new());
    for (name, data) in names {
        w.add_file(name, data)?;
    }
    w.into_inner()
}

fn open(bytes: &[u8]) -> Result<ZipReader<Cursor<&[u8]>>> {
    ZipReader::new(Cursor::new(bytes))
}

/// A hand-built archive with one entry from an arbitrary host.
fn foreign(name: &[u8], host: u8, external: u32, flags: u16, extra: &[u8]) -> Vec<u8> {
    let data = b"data";
    let crc = oxiarc_core::Crc32::compute(data).to_le_bytes();
    let fixed = |out: &mut Vec<u8>| {
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0x21, 0x43, 0x21, 0x5A]);
        out.extend_from_slice(&crc);
        out.extend_from_slice(&[4, 0, 0, 0, 4, 0, 0, 0]);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&(extra.len() as u16).to_le_bytes());
    };
    let mut out = b"PK\x03\x04\x0a\x00".to_vec();
    fixed(&mut out);
    out.extend_from_slice(name);
    out.extend_from_slice(extra);
    out.extend_from_slice(data);
    let start = out.len() as u32;
    out.extend_from_slice(&[b'P', b'K', 1, 2, 20, host, 10, 0]);
    fixed(&mut out);
    out.extend_from_slice(&[2, 0, 0, 0, 1, 0]); // comment, disk, internal
    out.extend_from_slice(&external.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(name);
    out.extend_from_slice(extra);
    out.extend_from_slice(b"\x83\x41");
    let size = out.len() as u32 - start;
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(b"\x03\0hey");
    out
}

#[test]
fn concatenated_archives_read_as_the_last_one() -> Result<()> {
    let first = sample(&[("old.txt", b"old")])?;
    let second = sample(&[("new.txt", b"new"), ("more.txt", b"more")])?;
    let both = [first.clone(), second].concat();
    let mut r = open(&both)?;
    let names: Vec<_> = r.entries().iter().map(|e| e.name.clone()).collect();
    assert_eq!(names, ["new.txt", "more.txt"]);
    assert_eq!(r.base_offset(), first.len() as u64);
    assert_eq!(r.prefix_len(), first.len() as u64);
    let entry = r.entries()[1].clone();
    assert_eq!(r.extract(&entry)?, b"more");
    Ok(())
}

#[test]
fn self_extractor_is_detected_and_read() -> Result<()> {
    let stub = b"MZ this is not a real program ".repeat(20);
    let sfx = [stub.clone(), sample(&[("a", b"A")])?].concat();
    let (format, _) = ArchiveFormat::detect(&mut Cursor::new(&sfx))?;
    assert_eq!(format, ArchiveFormat::Zip);
    assert_eq!(open(&sfx)?.base_offset(), stub.len() as u64);

    // The other kind: offsets already count the stub.
    let mut w = ZipWriter::new(stub.clone());
    w.set_start_offset(stub.len() as u64)?;
    w.add_file("a", b"A")?;
    assert!(w.set_start_offset(0).is_err());
    let adjusted = w.into_inner()?;
    let mut r = open(&adjusted)?;
    assert_eq!(r.base_offset(), 0);
    assert_eq!(r.prefix_len(), stub.len() as u64);
    let entry = r.entries()[0].clone();
    assert_eq!(r.extract(&entry)?, b"A");
    Ok(())
}

#[test]
fn an_end_record_that_leads_nowhere_is_an_error() -> Result<()> {
    let mut bytes = sample(&[("a", b"A")])?;
    let end = bytes.len();
    // Directory size far larger than the file.
    bytes[end - 10..end - 6].copy_from_slice(&u32::MAX.wrapping_sub(9).to_le_bytes());
    assert!(matches!(
        open(&bytes).map(|_| ()),
        Err(OxiArcError::CorruptedData { .. })
    ));
    Ok(())
}

#[test]
fn signature_inside_the_comment_is_not_the_end_record() -> Result<()> {
    let mut w = ZipWriter::new(Vec::new());
    w.add_file("a", b"A")?;
    let comment = [b"PK\x05\x06".as_slice(), &[0; 30]].concat();
    w.set_comment(comment.clone())?;
    assert!(w.set_comment(vec![0; 65_536]).is_err());
    let bytes = w.into_inner()?;
    let r = open(&bytes)?;
    assert_eq!(r.comment_bytes(), comment);
    assert_eq!(r.entries().len(), 1);
    Ok(())
}

#[test]
fn links_modes_and_times_round_trip() -> Result<()> {
    let when = UNIX_EPOCH + Duration::from_secs(1_234_567_891);
    let options = ZipEntryOptions::new()
        .modified(when)
        .dos_time(DosDateTime::from_fields(2009, 2, 14, 8, 31, 30))
        .unix_mode(0o750);
    let mut w = ZipWriter::new(Vec::new());
    w.add_directory_with("d", &options)?;
    w.add_file_with("d/f", b"x", &options)?;
    w.add_symlink_with("l", "d/f", &options.clone().unix_mode(0o777))?;
    let bytes = w.into_inner()?;
    let r = open(&bytes)?;
    let kinds: Vec<_> = r.entries().iter().map(|e| e.entry_type).collect();
    assert_eq!(
        kinds,
        [EntryType::Directory, EntryType::File, EntryType::Symlink]
    );
    assert_eq!(r.entries()[2].link_target.as_deref(), Some("d/f".as_ref()));
    let modes: Vec<_> = (0..3).filter_map(|i| r.record(i)?.unix_mode()).collect();
    assert_eq!(modes, [0o040_750, 0o100_750, 0o120_777]);
    for i in 0..3 {
        let record = r.record(i).expect("record");
        assert_eq!(record.utc_modified(), Some(when));
        assert_eq!(record.dos_time.fields(), (2009, 2, 14, 8, 31, 30));
    }
    Ok(())
}

#[test]
fn copying_keeps_a_foreign_entry_exactly() -> Result<()> {
    // Shift_JIS name without the UTF-8 flag, NTFS host, hidden + archive.
    let source = foreign(b"\x83e\x83X\x83g", 10, 0x22, 0, &[0x34, 0x12, 1, 0, 7]);
    let mut from = open(&source)?;
    assert_eq!(from.record(0).expect("record").host_system(), 10);
    assert_eq!(from.entries()[0].attributes.unix_mode, None);

    let mut w = ZipWriter::new(Vec::new());
    w.set_comment(from.comment_bytes())?;
    w.copy_entry(&mut from, 0)?;
    assert_eq!(w.into_inner()?, source);

    // New content under the same identity.
    let mut w = ZipWriter::new(Vec::new());
    w.replace_entry(&mut from, 0, b"other", &ZipEntryOptions::new())?;
    let bytes = w.into_inner()?;
    let mut to = open(&bytes)?;
    let (old, new) = (from.record(0).expect("old"), to.record(0).expect("new"));
    assert_eq!(new.name, old.name);
    assert_eq!(new.comment, old.comment);
    assert_eq!(new.extra, old.extra);
    assert_eq!(new.external_attributes, old.external_attributes);
    assert_eq!(new.version_made_by, old.version_made_by);
    assert_eq!(new.dos_time, old.dos_time);
    let entry = to.entries()[0].clone();
    assert_eq!(to.extract(&entry)?, b"other");
    Ok(())
}

#[test]
fn a_foreign_host_never_yields_a_unix_mode() -> Result<()> {
    let bytes = foreign(b"f", 0, 0o120_777 << 16, 0, &[]);
    let r = open(&bytes)?;
    assert_eq!(r.entries()[0].entry_type, EntryType::File);
    assert_eq!(r.record(0).and_then(|e| e.unix_mode()), None);
    Ok(())
}

#[test]
fn encrypted_entries_survive_a_copy_and_resist_replacement() -> Result<()> {
    let mut w = ZipWriter::new(Vec::new());
    w.add_encrypted_file("legacy", b"secret one", b"pw")?;
    let bytes = w.into_inner()?;
    let mut from = open(&bytes)?;
    let mut w = ZipWriter::new(Vec::new());
    w.copy_entry(&mut from, 0)?;
    assert!(
        w.replace_entry(&mut from, 0, b"plain", &ZipEntryOptions::new())
            .is_err()
    );
    let copied = w.into_inner()?;
    let mut to = open(&copied)?;
    let entry = to.entries()[0].clone();
    assert!(to.needs_password(0));
    assert_eq!(to.extract_encrypted(&entry, b"pw")?, b"secret one");
    assert_eq!(
        to.extract_encrypted_limited(&entry, b"pw", 10)?,
        b"secret one"
    );
    assert!(matches!(
        to.extract_encrypted_limited(&entry, b"pw", 9),
        Err(OxiArcError::MemoryBudgetExceeded { .. })
    ));
    Ok(())
}

#[test]
fn the_output_bound_holds_against_lying_headers() -> Result<()> {
    let mut w = ZipWriter::new(Vec::new());
    w.set_compression(ZipCompressionLevel::Best);
    w.add_file("bomb", &vec![0u8; 1 << 20])?;
    let mut bytes = w.into_inner()?;
    // Claim one byte in both headers.
    let real = (1u32 << 20).to_le_bytes();
    let hits: Vec<usize> = (0..bytes.len() - 4)
        .filter(|&i| bytes[i..i + 4] == real)
        .collect();
    assert_eq!(hits.len(), 2);
    for at in hits {
        bytes[at..at + 4].copy_from_slice(&1u32.to_le_bytes());
    }
    let mut r = open(&bytes)?;
    let entry = r.entries()[0].clone();
    assert_eq!(entry.size, 1);
    assert!(matches!(
        r.extract_limited(&entry, 4096),
        Err(OxiArcError::MemoryBudgetExceeded { .. })
    ));
    Ok(())
}

#[test]
fn tar_raw_copies_are_exact() -> Result<()> {
    let long = "d/".repeat(80) + "name.txt";
    let mut w = TarWriter::new(Vec::new());
    w.add_file("short", b"1")?;
    w.add_file(&long, &[7; 700])?;
    w.add_symlink("link", "short")?;
    let original = w.into_inner()?;
    let mut r = TarReader::new(Cursor::new(&original))?;
    let mut w = TarWriter::new(Vec::new());
    for index in 0..r.entries().len() {
        let mut blocks = Vec::new();
        r.copy_raw_globals(index, &mut blocks)?;
        r.copy_raw(index, &mut blocks)?;
        w.add_raw_blocks(&blocks)?;
    }
    assert!(w.add_raw_blocks(&[0; 5]).is_err());
    assert_eq!(w.into_inner()?, original);
    assert_eq!(r.header(1).map(|h| h.name.clone()), Some(long));
    Ok(())
}
