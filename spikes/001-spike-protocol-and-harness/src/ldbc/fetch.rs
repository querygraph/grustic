//! Pinned download, verification and safe extraction of LDBC SNB archives
//! (design D6).

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::header::hex;

/// A dataset archive pinned by URL, byte count and SHA-256. Moving a pin
/// creates a new experiment identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pin {
    /// Scale factor as written on the command line: `0.1` or `1`.
    pub scale: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// BI composite-merged-fk SF0.1, pinned from our own download.
pub const SF0_1: Pin = Pin {
    scale: "0.1",
    url: "https://datasets.ldbcouncil.org/bi-pre-audit/bi-sf0.1-composite-merged-fk.tar.zst",
    bytes: 38_105_600,
    sha256: "7f3fe8b8ea225f2d671d253429f5d975333dc7df15a405a0e0ce24889ccd9a84",
};

/// BI composite-merged-fk SF1. The digest comes from Grust's dataset notes;
/// the first fetch verifies it, and a mismatch goes to the operator.
pub const SF1: Pin = Pin {
    scale: "1",
    url: "https://datasets.ldbcouncil.org/bi-pre-audit/bi-sf1-composite-merged-fk.tar.zst",
    bytes: 216_780_094,
    sha256: "a72938e244e6aa9d99632fcd5065e50c669ecf4d00f60bd162b266df4a7aba13",
};

/// The pin for a scale factor.
pub fn pin(scale: &str) -> Result<Pin> {
    match scale {
        "0.1" => Ok(SF0_1),
        "1" => Ok(SF1),
        other => Err(Error::Usage(format!(
            "no pinned LDBC archive for scale {other:?}; use 0.1 or 1"
        ))),
    }
}

/// Where a scale factor's archive and extracted files live under `data_dir`.
pub fn dataset_dir(data_dir: &Path, pin: &Pin) -> PathBuf {
    data_dir
        .join("ldbc")
        .join(format!("bi-sf{}-composite-merged-fk", pin.scale))
}

/// The `initial_snapshot` directory inside an extracted dataset. The archive
/// has one top-level directory named like the dataset.
pub fn snapshot_dir(dataset_dir: &Path) -> PathBuf {
    dataset_dir
        .join(dataset_dir.file_name().unwrap_or_default())
        .join("graphs/csv/bi/composite-merged-fk/initial_snapshot")
}

/// Downloads (unless a verified archive is present), verifies and extracts
/// the pinned archive. Returns the extracted dataset directory. The caller
/// holds the heavy-job lock.
pub fn fetch(data_dir: &Path, pin: &Pin) -> Result<PathBuf> {
    let dir = dataset_dir(data_dir, pin);
    let parent = dir.parent().unwrap_or(data_dir);
    // Names are built explicitly: `with_extension` would cut at the dot in "sf0.1".
    let sibling = |suffix: &str| {
        parent.join(format!(
            "{}{suffix}",
            dir.file_name().unwrap_or_default().to_string_lossy()
        ))
    };
    let archive = sibling(".tar.zst");
    fs::create_dir_all(parent).map_err(Error::io(parent))?;

    if archive.exists() && verify_archive(&archive, pin).is_ok() {
        eprintln!("spike-data: {} already verified", archive.display());
    } else {
        let partial = sibling(".tar.zst.part");
        download(pin.url, &partial)?;
        verify_archive(&partial, pin)?;
        fs::rename(&partial, &archive).map_err(Error::io(&archive))?;
    }

    if !dir.exists() {
        // Extract next to the destination and rename, so a failed or refused
        // extraction never leaves a half-populated dataset behind.
        let staging = sibling(".extracting");
        if staging.exists() {
            fs::remove_dir_all(&staging).map_err(Error::io(&staging))?;
        }
        if let Err(e) = extract(&archive, &staging) {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }
        fs::rename(&staging, &dir).map_err(Error::io(&dir))?;
    }
    Ok(dir)
}

fn download(url: &str, to: &Path) -> Result<()> {
    eprintln!("spike-data: downloading {url}");
    let response = ureq::get(url)
        .call()
        .map_err(|e| Error::Http(format!("{url}: {e}")))?;
    let mut body = response.into_body().into_reader();
    let mut out = BufWriter::new(File::create(to).map_err(Error::io(to))?);
    io::copy(&mut body, &mut out).map_err(Error::io(to))?;
    out.flush().map_err(Error::io(to))
}

/// Checks an archive's byte count, then its SHA-256.
pub fn verify_archive(path: &Path, pin: &Pin) -> Result<()> {
    let bytes = fs::metadata(path).map_err(Error::io(path))?.len();
    if bytes != pin.bytes {
        return Err(Error::PinMismatch {
            what: "archive byte count",
            expected: pin.bytes.to_string(),
            actual: bytes.to_string(),
        });
    }
    let digest = sha256_file(path)?;
    if digest != pin.sha256 {
        return Err(Error::PinMismatch {
            what: "archive SHA-256",
            expected: pin.sha256.to_owned(),
            actual: digest,
        });
    }
    Ok(())
}

/// SHA-256 of a file as lowercase hex.
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut reader = BufReader::new(File::open(path).map_err(Error::io(path))?);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = reader.read(&mut buf).map_err(Error::io(path))?;
        if n == 0 {
            return Ok(hex(&hasher.finalize()));
        }
        hasher.update(&buf[..n]);
    }
}

/// Extracts a `.tar.zst` archive into `dest`, refusing absolute paths, `..`
/// components and any entry that is not a regular file or directory
/// (symlinks, hard links, devices). Nothing is written outside `dest`.
/// `part-*.csv.gz` files are written unpacked as `part-*.csv`.
pub fn extract(archive: &Path, dest: &Path) -> Result<()> {
    let file = File::open(archive).map_err(Error::io(archive))?;
    let decoder = zstd::stream::read::Decoder::new(file).map_err(Error::io(archive))?;
    let mut tar = tar::Archive::new(decoder);
    fs::create_dir_all(dest).map_err(Error::io(dest))?;
    for entry in tar.entries().map_err(Error::io(archive))? {
        let mut entry = entry.map_err(Error::io(archive))?;
        let name = entry.path().map_err(Error::io(archive))?.into_owned();
        let shown = name.display().to_string();
        let relative = safe_relative(&name).map_err(|reason| Error::UnsafeArchiveEntry {
            entry: shown.clone(),
            reason,
        })?;
        let target = dest.join(&relative);
        match entry.header().entry_type() {
            tar::EntryType::Directory => fs::create_dir_all(&target).map_err(Error::io(&target))?,
            tar::EntryType::Regular | tar::EntryType::Continuous => {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(Error::io(parent))?;
                }
                // Larger scale factors ship gzip-compressed part files.
                // Unpacking them here gives every scale the same on-disk
                // layout, and the `load` phase then measures CSV parsing only.
                if let Some(plain) = gzip_part_target(&target) {
                    let mut out = File::create(&plain).map_err(Error::io(&plain))?;
                    io::copy(&mut flate2::read::MultiGzDecoder::new(&mut entry), &mut out)
                        .map_err(Error::io(&plain))?;
                } else {
                    let mut out = File::create(&target).map_err(Error::io(&target))?;
                    io::copy(&mut entry, &mut out).map_err(Error::io(&target))?;
                }
            }
            _ => {
                return Err(Error::UnsafeArchiveEntry {
                    entry: shown,
                    reason: "not a regular file or directory",
                });
            }
        }
    }
    Ok(())
}

/// For a `part-*.csv.gz` file, the path of its unpacked `part-*.csv`.
fn gzip_part_target(target: &Path) -> Option<PathBuf> {
    let name = target.file_name()?.to_str()?;
    let plain = name
        .strip_suffix(".gz")
        .filter(|n| n.starts_with("part-") && n.ends_with(".csv"))?;
    Some(target.with_file_name(plain))
}

/// The entry path with `.` components dropped, or the reason it is refused.
fn safe_relative(name: &Path) -> std::result::Result<PathBuf, &'static str> {
    let mut out = PathBuf::new();
    for component in name.components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir => return Err("`..` component"),
            Component::RootDir | Component::Prefix(_) => return Err("absolute path"),
        }
    }
    if out.as_os_str().is_empty() {
        Err("empty path")
    } else {
        Ok(out)
    }
}

/// SHA-256 over every part file under an `initial_snapshot` directory in
/// path order: each file's relative path, a NUL, its length as
/// little-endian `u64`, and its content. Loads recompute it rather than
/// trusting a marker file.
pub fn manifest_hash(snapshot: &Path) -> Result<String> {
    let root = snapshot.to_path_buf();
    let mut files = Vec::new();
    collect_part_files(&root, &mut files)?;
    let mut relative: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|p| {
            (
                p.strip_prefix(&root)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/"),
                p,
            )
        })
        .collect();
    relative.sort();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    for (name, path) in relative {
        let len = fs::metadata(&path).map_err(Error::io(&path))?.len();
        hasher.update(name.as_bytes());
        hasher.update(b"\0");
        hasher.update(len.to_le_bytes());
        let mut reader = File::open(&path).map_err(Error::io(&path))?;
        loop {
            let n = reader.read(&mut buf).map_err(Error::io(&path))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
    }
    Ok(hex(&hasher.finalize()))
}

/// Recursively collects `part-*.csv` files under `dir`.
pub fn collect_part_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(Error::io(dir))? {
        let path = entry.map_err(Error::io(dir))?.path();
        if path.is_dir() {
            collect_part_files(&path, out)?;
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("part-") && n.ends_with(".csv"))
        {
            out.push(path);
        }
    }
    Ok(())
}
