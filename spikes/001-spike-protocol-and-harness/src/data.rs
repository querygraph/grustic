//! Spike data directory and the heavy-job lock (design D1, D4).

use std::fs::{File, OpenOptions, TryLockError};
use std::path::PathBuf;

use crate::error::{Error, Result};

/// `$GRUSTIC_SPIKE_DATA`, or `spikes/.data/` next to this crate.
pub fn data_dir() -> PathBuf {
    match std::env::var_os("GRUSTIC_SPIKE_DATA") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.data")),
    }
}

/// An exclusive lock on `<data dir>/.heavy.lock`, held until dropped. Only
/// one heavy harness job (paired run or dataset fetch) runs at a time.
#[derive(Debug)]
pub struct HeavyLock {
    _file: File,
}

impl HeavyLock {
    /// Takes the lock without waiting; fails if another job holds it.
    pub fn acquire() -> Result<Self> {
        let dir = data_dir();
        std::fs::create_dir_all(&dir).map_err(Error::io(&dir))?;
        let path = dir.join(".heavy.lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(Error::io(&path))?;
        match file.try_lock() {
            Ok(()) => Ok(HeavyLock { _file: file }),
            Err(TryLockError::WouldBlock) => Err(Error::HeavyLockHeld(path)),
            Err(TryLockError::Error(e)) => Err(Error::Io { path, source: e }),
        }
    }
}
