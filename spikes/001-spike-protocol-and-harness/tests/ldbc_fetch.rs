//! Task 5.1: archive verification and safe extraction on locally built
//! archives.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]

use std::path::{Path, PathBuf};

use spike_harness::Error;
use spike_harness::ldbc::fetch::{Pin, extract, manifest_hash, sha256_file, verify_archive};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("spike-fetch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A tar entry with a raw name, bypassing the `tar` crate's own path checks
/// so hostile names can be built.
fn raw_entry(
    builder: &mut tar::Builder<Vec<u8>>,
    name: &str,
    kind: tar::EntryType,
    data: &[u8],
    link: Option<&str>,
) {
    let mut header = tar::Header::new_gnu();
    let gnu = header.as_gnu_mut().unwrap();
    gnu.name[..name.len()].copy_from_slice(name.as_bytes());
    if let Some(link) = link {
        gnu.linkname[..link.len()].copy_from_slice(link.as_bytes());
    }
    header.set_entry_type(kind);
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder.append(&header, data).unwrap();
}

fn archive(dir: &Path, name: &str, entries: impl FnOnce(&mut tar::Builder<Vec<u8>>)) -> PathBuf {
    let mut builder = tar::Builder::new(Vec::new());
    entries(&mut builder);
    let tar = builder.into_inner().unwrap();
    let path = dir.join(name);
    std::fs::write(&path, zstd::stream::encode_all(&tar[..], 3).unwrap()).unwrap();
    path
}

fn good_entries(builder: &mut tar::Builder<Vec<u8>>) {
    raw_entry(builder, "data/", tar::EntryType::Directory, b"", None);
    raw_entry(
        builder,
        "data/part-00000.csv",
        tar::EntryType::Regular,
        b"id\n1\n",
        None,
    );
}

fn pin_for(path: &Path) -> Pin {
    Pin {
        scale: "test",
        url: "file://local",
        bytes: std::fs::metadata(path).unwrap().len(),
        sha256: Box::leak(sha256_file(path).unwrap().into_boxed_str()),
    }
}

#[test]
fn a_correct_archive_verifies_and_extracts() {
    let dir = temp_dir("good");
    let path = archive(&dir, "good.tar.zst", good_entries);
    verify_archive(&path, &pin_for(&path)).unwrap();
    extract(&path, &dir.join("out")).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("out/data/part-00000.csv")).unwrap(),
        "id\n1\n"
    );
    // The manifest covers part files and changes with their content.
    let before = manifest_hash(&dir.join("out")).unwrap();
    std::fs::write(dir.join("out/data/part-00000.csv"), "id\n2\n").unwrap();
    assert_ne!(manifest_hash(&dir.join("out")).unwrap(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn gzip_part_files_are_unpacked_to_csv() {
    use std::io::Write;
    let dir = temp_dir("gzip");
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(b"id|name\n1|a\n").unwrap();
    let gz = gz.finish().unwrap();
    let path = archive(&dir, "gz.tar.zst", |b| {
        raw_entry(
            b,
            "data/part-00000.csv.gz",
            tar::EntryType::Regular,
            &gz,
            None,
        );
        raw_entry(
            b,
            "data/other.gz",
            tar::EntryType::Regular,
            b"kept as is",
            None,
        );
    });
    extract(&path, &dir.join("out")).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("out/data/part-00000.csv")).unwrap(),
        "id|name\n1|a\n"
    );
    assert!(!dir.join("out/data/part-00000.csv.gz").exists());
    assert_eq!(
        std::fs::read(dir.join("out/data/other.gz")).unwrap(),
        b"kept as is"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_wrong_digest_is_refused() {
    let dir = temp_dir("digest");
    let path = archive(&dir, "a.tar.zst", good_entries);
    let pin = Pin {
        sha256: "0000000000000000000000000000000000000000000000000000000000000000",
        ..pin_for(&path)
    };
    assert!(matches!(
        verify_archive(&path, &pin),
        Err(Error::PinMismatch {
            what: "archive SHA-256",
            ..
        })
    ));
    let pin = Pin {
        bytes: 1,
        ..pin_for(&path)
    };
    assert!(matches!(
        verify_archive(&path, &pin),
        Err(Error::PinMismatch {
            what: "archive byte count",
            ..
        })
    ));
    std::fs::remove_dir_all(&dir).unwrap();
}

fn assert_refused(name: &str, reason: &str, entries: impl FnOnce(&mut tar::Builder<Vec<u8>>)) {
    let dir = temp_dir(name);
    let path = archive(&dir, "bad.tar.zst", entries);
    match extract(&path, &dir.join("out")) {
        Err(Error::UnsafeArchiveEntry { reason: r, .. }) => assert_eq!(r, reason),
        other => panic!("expected refusal ({reason}), got {other:?}"),
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_absolute_path_is_refused() {
    assert_refused("absolute", "absolute path", |b| {
        raw_entry(
            b,
            "/tmp/spike-escape.csv",
            tar::EntryType::Regular,
            b"x",
            None,
        );
    });
}

#[test]
fn a_parent_dir_component_is_refused() {
    assert_refused("dotdot", "`..` component", |b| {
        raw_entry(
            b,
            "data/../../escape.csv",
            tar::EntryType::Regular,
            b"x",
            None,
        );
    });
}

#[test]
fn a_symlink_is_refused() {
    assert_refused("symlink", "not a regular file or directory", |b| {
        raw_entry(
            b,
            "data/link",
            tar::EntryType::Symlink,
            b"",
            Some("/etc/passwd"),
        );
    });
}
