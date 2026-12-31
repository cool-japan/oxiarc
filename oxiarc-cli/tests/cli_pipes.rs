//! Standard input and output, compressed TARs, exit codes, limits, JSON.

mod common;

use common::{Scratch, code, noise, stderr};
use std::io::Read;
use std::process::Stdio;

const FORMATS: [&str; 7] = ["gz", "xz", "bz2", "zst", "lz4", "br", "sz"];

#[test]
fn a_reader_that_stops_early_is_no_error() {
    let scratch = Scratch::new("sigpipe");
    let mut zip = oxiarc_archive::ZipWriter::new(Vec::new());
    for index in 0..20_000 {
        zip.add_file(&format!("directory/file-number-{index}.txt"), b"")
            .expect("add");
    }
    scratch.write("big.zip", zip.into_inner().expect("finish"));
    for args in [
        &["list", "big.zip"][..],
        &["list", "--json", "big.zip"],
        &["list", "--tree", "big.zip"],
        &["test", "-v", "big.zip"],
        &["create", "-", "-f", "tar", "big.zip"],
        &["exec", "big.zip", "-I", "*-7.txt", "--", "env"],
    ] {
        if cfg!(not(unix)) && args[0] == "exec" {
            continue;
        }
        let mut child = scratch
            .command(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start");
        let mut first = [0u8; 10];
        let mut stdout = child.stdout.take().expect("stdout");
        stdout.read_exact(&mut first).expect("some output");
        drop(stdout);
        let output = child.wait_with_output().expect("wait");
        assert_eq!(code(&output), 0, "{args:?}: {output:?}");
        assert_eq!(stderr(&output), "", "{args:?}");
    }
}

#[test]
fn single_streams_go_from_stdin_to_stdout() {
    let scratch = Scratch::new("streams");
    let data = noise(200_000);
    scratch.write("data", &data);
    for format in FORMATS {
        let name = format!("data.{format}");
        scratch.ok(&["create", &name, "data"]);
        let packed = scratch.read(&name);
        // Brotli has no signature; everything else is recognised.
        let hint: &[&str] = if format == "br" { &["-f", "br"] } else { &[] };
        for args in [
            &["extract", "-"][..],
            &["extract", "-", "-o", "-"],
            &["cat", "-"],
        ] {
            let output = scratch.piped(&[args, hint].concat(), &packed);
            assert_eq!(code(&output), 0, "{format} {args:?}: {}", stderr(&output));
            assert!(output.stdout == data, "{format} {args:?}: wrong data");
        }
        assert!(scratch.ok(&["cat", &name]) == data, "{format}");
    }
    assert!(!scratch.names().contains(&"output".to_string()));
}

#[test]
fn compressed_tars_are_archives() {
    let scratch = Scratch::new("tars");
    scratch.write("dir/a.txt", "alpha");
    scratch.write("dir/sub/b.txt", "beta");
    for format in FORMATS {
        let name = format!("x.tar.{format}");
        scratch.ok(&["create", &name, "dir"]);
        let list = scratch.ok_text(&["list", "-q", &name]);
        assert_eq!(
            list, "dir/\ndir/a.txt\ndir/sub/\ndir/sub/b.txt\n",
            "{format}"
        );
        assert_eq!(scratch.ok(&["cat", &name, "*/b.txt"]), b"beta", "{format}");
        scratch.ok(&["test", &name]);
        scratch.write("dir/c.txt", format);
        scratch.ok(&["add", &name, "dir/c.txt"]);
        assert_eq!(scratch.ok(&["cat", &name, "c.txt"]), format.as_bytes());
        std::fs::remove_file(scratch.path("dir/c.txt")).expect("remove");
        let out = format!("out-{format}");
        scratch.ok(&["extract", &name, "-o", &out]);
        assert_eq!(scratch.read(&format!("{out}/dir/sub/b.txt")), b"beta");

        // The outside alone, as a file and as a stream.
        scratch.ok(&["extract", "--outer-only", &name, "-o", "outer"]);
        let tar = scratch.read("outer/x.tar");
        assert_eq!(scratch.ok(&["extract", &name, "-o", "-"]), tar);
        std::fs::remove_file(scratch.path("outer/x.tar")).expect("remove");
    }
    // Between them nothing is lost or added.
    scratch.ok(&["convert", "x.tar.gz", "y.tar.zst"]);
    let tar = |name: &str| scratch.ok(&["extract", name, "-o", "-"]);
    assert_eq!(tar("x.tar.gz"), tar("y.tar.zst"));
    let info = scratch.json(&["info", "--json", "x.tar.gz"]);
    assert_eq!(info["format"], "TAR");
    assert_eq!(info["compression"], "GZIP");
    assert_eq!(info["files"], 3);
}

#[test]
fn every_format_compresses_and_heeds_the_level() {
    let scratch = Scratch::new("levels");
    // Words in no regular order: something to find, but not one long match.
    let mut state = 1u32;
    let mut text = String::new();
    while text.len() < 300_000 {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let word =
            ["alpha", "beta", "gamma", "delta", "epsilon", "zeta"][(state >> 16) as usize % 6];
        text.push_str(word);
        text.push(if state >> 28 == 0 { '\n' } else { ' ' });
    }
    scratch.write("text", &text);
    for format in FORMATS {
        for name in [format!("x.{format}"), format!("x.tar.{format}")] {
            let size = |level: &str| {
                let _ = std::fs::remove_file(scratch.path(&name));
                scratch.ok(&["create", "-l", level, &name, "text"]);
                assert_eq!(
                    scratch.ok(&["cat", &name]),
                    text.as_bytes(),
                    "{name} -l {level}"
                );
                scratch.read(&name).len()
            };
            let (normal, best) = (size("normal"), size("best"));
            // Snappy, the weakest of them, gets to 57 %.
            assert!(
                normal < text.len() * 2 / 3,
                "{name}: {normal} of {} bytes",
                text.len()
            );
            assert!(
                best <= normal + normal / 100,
                "{name}: best {best}, normal {normal}"
            );
            if format == "zst" {
                assert!(size("store") > text.len(), "{name}: `store` stores");
                assert!(size("fast") < text.len() * 2 / 3, "{name}");
            }
        }
    }
}

#[test]
fn a_ready_made_tar_is_only_compressed() {
    let scratch = Scratch::new("premade");
    scratch.write("a.txt", "a");
    scratch.ok(&["create", "x.tar", "a.txt"]);
    let tar = scratch.read("x.tar");
    scratch.ok(&["create", "x.tar.gz", "x.tar"]);
    assert_eq!(scratch.ok(&["extract", "x.tar.gz", "-o", "-"]), tar);
    let output = scratch.piped(&["create", "y.tar.gz"], &tar);
    assert_eq!(code(&output), 0);
    assert_eq!(scratch.ok(&["extract", "y.tar.gz", "-o", "-"]), tar);
}

#[test]
fn archives_go_through_pipes_too() {
    let scratch = Scratch::new("archives");
    scratch.write("a.txt", "a");
    for format in ["zip", "tar", "lzh", "tar.gz"] {
        let packed = scratch.ok(&["create", "-", "-f", format, "a.txt"]);
        let out = format!("out-{format}");
        let output = scratch.piped(&["extract", "-", "-o", &out], &packed);
        assert_eq!(code(&output), 0, "{format}: {}", stderr(&output));
        assert_eq!(scratch.read(&format!("{out}/a.txt")), b"a");
        assert_eq!(output.stdout, b"", "{format}: only data on stdout");
    }
    let output = scratch.run(&["create", "-", "a.txt"]);
    assert_eq!(code(&output), 2, "no format to go by");
}

#[test]
fn messages_stay_out_of_stdout_and_quiet_silences_them() {
    let scratch = Scratch::new("quiet");
    scratch.write("a.txt", "a");
    scratch.ok(&["create", "a.zip", "a.txt"]);
    let output = scratch.run(&["extract", "a.zip", "-o", "out"]);
    assert_eq!(output.stdout, b"");
    assert!(stderr(&output).contains("Extracting"));
    for args in [
        &["-q", "extract", "a.zip", "-o", "out"][..],
        &["-q", "create", "-v", "b.zip", "a.txt"],
        &["-q", "convert", "a.zip", "a.tar"],
        &["-q", "test", "a.zip"],
        &["-q", "put", "a.zip", "b.txt", "a.txt"],
    ] {
        let output = scratch.run(args);
        assert_eq!(code(&output), 0, "{args:?}: {output:?}");
        assert!(
            output.stdout.is_empty() && output.stderr.is_empty(),
            "{output:?}"
        );
    }
}

#[test]
fn exit_codes() {
    let scratch = Scratch::new("codes");
    scratch.write("a.txt", noise(5000));
    scratch.write("junk", "this is not an archive at all");
    scratch.ok(&["create", "good.zip", "a.txt"]);
    let mut zip = scratch.read("good.zip");
    zip[1000] ^= 0xFF;
    scratch.write("bad.zip", &zip);
    scratch.ok(&["create", "good.tar.gz", "a.txt"]);
    let gz = scratch.read("good.tar.gz");
    scratch.write("short.tar.gz", &gz[..gz.len() / 2]);
    // The TAR inside is damaged while the gzip around it is fine.
    let mut tar = scratch.ok(&["extract", "good.tar.gz", "-o", "-"]);
    tar.truncate(3000);
    let output = scratch.piped(&["create", "inner.tar.gz"], &tar);
    assert_eq!(code(&output), 0);

    for (expected, args) in [
        (0, &["test", "good.zip"][..]),
        (0, &["test", "good.tar.gz"]),
        (1, &["list", "junk"]),
        (1, &["test", "junk"]),
        (1, &["extract", "bad.zip", "-o", "out"]),
        (1, &["cat", "good.zip", "missing"]),
        (2, &["list"]),
        (2, &["extract", "good.zip", "-o", "-"]),
        (2, &["add", "a.txt.gz-is-not-there", "--bogus"]),
        (3, &["test", "bad.zip"]),
        (3, &["test", "--json", "bad.zip"]),
        (3, &["test", "short.tar.gz"]),
        (3, &["test", "inner.tar.gz"]),
        (4, &["list", "missing.zip"]),
        (4, &["test", "missing.zip"]),
        (4, &["add", "missing.zip", "a.txt"]),
        (4, &["create", "new.zip", "missing.txt"]),
        (4, &["convert", "missing.zip", "x.tar"]),
    ] {
        let output = scratch.run(args);
        assert_eq!(code(&output), expected, "{args:?}: {output:?}");
    }
    assert!(!scratch.path("new.zip").exists(), "nothing half-made stays");
}

#[test]
fn limits_apply_everywhere() {
    let scratch = Scratch::new("limits");
    scratch.write("zeros", vec![0u8; 3_000_000]);
    scratch.write("b", "b");
    for archive in ["a.zip", "a.tar", "a.tar.gz", "a.lzh"] {
        scratch.ok(&["create", archive, "zeros", "b"]);
        for limit in ["entry-bytes=1M", "total-bytes=2M", "entries=1"] {
            for command in [
                &["extract", archive, "-o", "out"][..],
                &["test", archive],
                &["cat", archive],
                &["convert", archive, "converted.zip"],
                &["exec", archive, "--", "true"],
            ] {
                let at = command.iter().position(|a| *a == "--");
                let (head, tail) = command.split_at(at.unwrap_or(command.len()));
                let args = [head, &["--limit", limit], tail].concat();
                let output = scratch.run(&args);
                assert_eq!(code(&output), 1, "{args:?}: {}", stderr(&output));
                assert!(stderr(&output).contains("exceeds"), "{}", stderr(&output));
            }
            assert!(!scratch.path("out/zeros").exists());
            assert!(!scratch.path("converted.zip").exists());
        }
        scratch.ok(&["test", archive, "--limit", "entries=2"]);
    }
    let ratio = |limit: &str| scratch.run(&["test", "a.zip", "--limit", limit]);
    assert_eq!(code(&ratio("ratio=10")), 1);
    assert_eq!(code(&ratio("ratio=100000")), 0);
    // The strict set refuses the ratio; a single limit lifts it.
    let strict = ["test", "a.zip", "--strict-limits"];
    assert_eq!(code(&scratch.run(&strict)), 1);
    scratch.ok(&[&strict[..], &["--limit", "ratio=none"]].concat());
    let alias = scratch.run(&["extract", "a.zip", "-o", "out", "--memory-limit", "1M"]);
    assert_eq!(code(&alias), 1);
    assert_eq!(
        code(&scratch.run(&["list", "a.zip", "--limit", "bogus=1"])),
        2
    );
}

#[test]
fn json_for_every_reading_command() {
    let scratch = Scratch::new("json");
    scratch.write("mimetype", "x/y");
    scratch.write("a.txt", "hello");
    scratch.ok(&["create", "z.zip", "mimetype", "a.txt"]);
    let names = |args: &[&str]| -> Vec<String> {
        scratch.json(args)["entries"]
            .as_array()
            .expect("entries")
            .iter()
            .map(|e| e["name"].as_str().expect("name").to_string())
            .collect()
    };
    assert_eq!(names(&["list", "--json", "z.zip"]), ["a.txt", "mimetype"]);
    let kept = ["list", "--json", "--sort", "none", "z.zip"];
    assert_eq!(names(&kept), ["mimetype", "a.txt"]);
    let entry = &scratch.json(&kept)["entries"][1];
    assert_eq!(entry["index"], 1);
    assert_eq!(entry["type"], "file");
    assert_eq!(entry["encrypted"], false);
    assert_eq!(entry["crc32"], "3610a686");
    assert_eq!(entry["crc"], 0x3610_a686);
    assert_eq!(entry["mode"].as_str().map(str::len), Some(4));

    let test = scratch.json(&["test", "--json", "z.zip"]);
    assert_eq!((&test["ok"], &test["passed"]), (&true.into(), &2.into()));
    let info = scratch.json(&["info", "--json", "z.zip"]);
    assert_eq!(
        (&info["files"], &info["total_size"]),
        (&2.into(), &8.into())
    );
    let detect = scratch.json(&["detect", "--json", "z.zip"]);
    assert_eq!(
        (&detect["type"], &detect["format"]),
        (&"archive".into(), &"ZIP".into())
    );
}

#[test]
fn image_resolution_is_reported() {
    use oxiarc_png::{BitDepth, ColorType, Encoder};
    let scratch = Scratch::new("dpi");
    let mut png = Vec::new();
    let mut encoder = Encoder::new(&mut png, 2, 2);
    encoder.set_color(ColorType::Grayscale);
    encoder.set_depth(BitDepth::Eight);
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&[0; 4]).expect("data");
    writer.finish().expect("finish");
    scratch.write("plain.png", &png);
    let info = scratch.json(&["info", "--json", "plain.png"]);
    assert_eq!(info["dpi"], serde_json::Value::Null);

    // Insert a pHYs chunk behind IHDR (8 + 25 bytes); 300 dpi.
    let mut chunk = b"pHYs\0\0\x2e\x23\0\0\x2e\x23\x01".to_vec();
    let crc = oxiarc_core::Crc32::compute(&chunk);
    chunk.extend_from_slice(&crc.to_be_bytes());
    let mut with = png[..33].to_vec();
    with.extend_from_slice(&9u32.to_be_bytes());
    with.extend_from_slice(&chunk);
    with.extend_from_slice(&png[33..]);
    scratch.write("dpi.png", with);
    let info = scratch.json(&["info", "--json", "dpi.png"]);
    assert_eq!(info["dpi"], serde_json::json!({"x": 300.0, "y": 300.0}));
    assert_eq!((&info["width"], &info["bit_depth"]), (&2.into(), &8.into()));
    assert!(
        scratch
            .ok_text(&["info", "dpi.png"])
            .contains("300 x 300 dpi")
    );
}

#[test]
fn literal_names_beat_globs() {
    let scratch = Scratch::new("literal");
    scratch.write("[Content_Types].xml", "types");
    scratch.write("C.xml", "other");
    scratch.ok(&["create", "a.docx", "[Content_Types].xml", "C.xml"]);
    let listed = scratch.ok_text(&["list", "-q", "a.docx", "-I", "[Content_Types].xml"]);
    assert_eq!(listed, "[Content_Types].xml\n");
    assert_eq!(
        scratch.ok(&["cat", "a.docx", "[Content_Types].xml"]),
        b"types"
    );
}
