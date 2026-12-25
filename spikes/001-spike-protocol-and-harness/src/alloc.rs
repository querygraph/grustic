//! Allocation counting pass (design D3).
//!
//! With the `count-allocations` feature, `stats_alloc` wraps the system
//! allocator in process-global atomic counters, so allocations on worker
//! threads are counted. Counting slows every allocation, so a counting build
//! never produces timings: the runner switches to counting mode instead.

use crate::record::AllocPhase;

#[cfg(feature = "count-allocations")]
#[global_allocator]
static GLOBAL: &stats_alloc::StatsAlloc<std::alloc::System> = &stats_alloc::INSTRUMENTED_SYSTEM;

/// Whether this build counts allocations.
pub const ENABLED: bool = cfg!(feature = "count-allocations");

/// Runs `f` once and returns its result with the allocation counts it caused
/// across all threads. Without the feature the counts are zero.
pub fn count<T>(name: &str, f: impl FnOnce() -> T) -> (T, AllocPhase) {
    #[cfg(feature = "count-allocations")]
    {
        let region = stats_alloc::Region::new(GLOBAL);
        let value = f();
        let c = region.change();
        let phase = AllocPhase {
            name: name.to_owned(),
            allocations: c.allocations as u64,
            deallocations: c.deallocations as u64,
            reallocations: c.reallocations as u64,
            bytes_allocated: c.bytes_allocated as u64,
            bytes_deallocated: c.bytes_deallocated as u64,
            bytes_reallocated: c.bytes_reallocated as i64,
        };
        (value, phase)
    }
    #[cfg(not(feature = "count-allocations"))]
    {
        let phase = AllocPhase {
            name: name.to_owned(),
            allocations: 0,
            deallocations: 0,
            reallocations: 0,
            bytes_allocated: 0,
            bytes_deallocated: 0,
            bytes_reallocated: 0,
        };
        (f(), phase)
    }
}
