//! Counter-based SplitMix64 (design D7).
//!
//! Ported by contract from the public-domain reference `splitmix64.c` by
//! Sebastiano Vigna (<https://prng.di.unimi.it/splitmix64.c>). Implemented
//! here so generator output never changes with a `rand` release.

/// The SplitMix64 state increment (the golden ratio in 64-bit fixed point).
const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

/// The SplitMix64 output function. It is a bijection on `u64`.
pub fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The `index`-th output (0-based) of a SplitMix64 generator started from
/// state `seed`. Random access lets generators derive values from an edge or
/// vertex index instead of a sequence position.
pub fn at(seed: u64, index: u64) -> u64 {
    mix64(seed.wrapping_add(index.wrapping_add(1).wrapping_mul(GAMMA)))
}

/// Derives an independent seed for one purpose (`stream`) from a user seed.
pub fn stream(seed: u64, stream: u64) -> u64 {
    mix64(seed ^ mix64(stream.wrapping_add(GAMMA)))
}

/// Maps a 64-bit value to `[0, 1)` using its top 53 bits.
pub fn unit(x: u64) -> f64 {
    (x >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
}

/// A uniform integer in `0..n` for `n > 0`, by multiply-shift (Lemire). The
/// bias is below `n / 2^64`, negligible for graph sizes.
pub fn below(x: u64, n: u64) -> u64 {
    ((u128::from(x) * u128::from(n)) >> 64) as u64
}
