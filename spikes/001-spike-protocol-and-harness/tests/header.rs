//! Task 2.6: run header helpers.

#![allow(
    clippy::unwrap_used,
    reason = "test helpers; `allow-unwrap-in-tests` covers only `#[test]` functions"
)]

use spike_harness::header::{cpu_list_len, fingerprint_of, format_utc, hardware, source};

#[test]
fn cpu_lists_are_counted() {
    assert_eq!(cpu_list_len("0"), Some(1));
    assert_eq!(cpu_list_len("0-3"), Some(4));
    assert_eq!(cpu_list_len("0-3,8,10-11"), Some(7));
    assert_eq!(cpu_list_len("3-1"), None);
    assert_eq!(cpu_list_len("x"), None);
}

#[test]
fn utc_timestamps_match_known_dates() {
    assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
    // 2000-02-29 is a leap day in a century leap year.
    assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(format_utc(1_798_190_852), "2026-12-25T09:27:32Z");
}

#[test]
fn fingerprint_changes_with_tracked_edits_and_untracked_files() {
    let file =
        |path: &str, content: &str| (path.as_bytes().to_vec(), Some(content.as_bytes().to_vec()));
    let base = fingerprint_of(vec![file("spikes/a.rs", "fn a() {}")]);
    let edited = fingerprint_of(vec![file("spikes/a.rs", "fn a() { 1 }")]);
    let with_new = fingerprint_of(vec![
        file("spikes/a.rs", "fn a() {}"),
        file("spikes/new.rs", "fn n() {}"),
    ]);
    let deleted = fingerprint_of(vec![(b"spikes/a.rs".to_vec(), None)]);
    assert_ne!(base, edited);
    assert_ne!(base, with_new);
    assert_ne!(base, deleted);
    // Listing order (and so staging state) does not matter.
    let a = file("spikes/a", "1");
    let b = file("spikes/b", "2");
    assert_eq!(
        fingerprint_of(vec![a.clone(), b.clone()]),
        fingerprint_of(vec![b, a])
    );
}

#[test]
fn source_is_unknown_outside_a_git_checkout() {
    let s = source(std::path::Path::new("/"));
    assert_eq!((s.commit, s.dirty, s.fingerprint), (None, None, None));
}

#[cfg(target_os = "linux")]
#[test]
fn hardware_fields_are_read_on_linux() {
    let hw = hardware();
    assert!(hw.cpu_model.is_some());
    assert!(hw.online_cpus.unwrap() >= 1);
    assert!(hw.mem_total_kib.unwrap() > 0);
    assert!(hw.kernel.is_some());
}
