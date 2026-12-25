//! Shared harness for Grustic spikes: measurement, result records, paired
//! runs, synthetic graphs and LDBC SNB data.
//!
//! Spike code is temporary. Product crates never depend on it.

pub mod alloc;
pub mod data;
pub mod error;
pub mod generate;
pub mod header;
pub mod host;
pub mod ldbc;
pub mod pair;
pub mod record;
pub mod rss;
pub mod runner;
pub mod stats;

pub use error::{Error, Result};
