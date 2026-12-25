//! FNV-1a 64-bit hashing shared by `hl-log` and `hl-web`.
//!
//! `hl-log` hashes stack names to pick terminal colors and `hl-web`
//! hashes asset bodies to build ETags. Both consumers must agree on
//! one implementation, so the hash and its constants live here.

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Hashes `bytes` with the FNV-1a 64-bit algorithm.
///
/// The empty input hashes to the offset basis. Each byte is folded in
/// with an XOR followed by a modular multiply by the FNV prime, so the
/// result is stable across runs and platforms. This is a `const fn` so
/// callers can hash at compile time.
#[must_use]
pub const fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
        i += 1;
    }
    hash
}
