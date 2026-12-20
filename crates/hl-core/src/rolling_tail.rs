//! Bounded rolling-tail draining for subprocess output pipes.

use std::io::{self, Read};

/// Maximum trailing bytes retained when draining bounded command output.
pub const ROLLING_TAIL_LIMIT_BYTES: usize = 64 * 1024;
/// Fixed stack buffer size used while draining bounded command output.
const READ_CHUNK_BYTES: usize = 8 * 1024;

/// Drains a reader to end of stream and retains only the trailing `cap` bytes.
///
/// The tail buffer is allocated once and later chunks drain overflow in place,
/// so the drain performs no repeated reallocations and no integer underflow.
/// A `cap` of zero retains nothing. The result stays at byte level: callers
/// that need text apply a lossy decode, which replaces any character split by
/// the truncation boundary instead of panicking.
pub fn read_bounded_tail<R: Read>(mut reader: R, cap: usize) -> io::Result<Vec<u8>> {
    let mut tail = Vec::with_capacity(cap);
    let mut chunk = [0_u8; READ_CHUNK_BYTES];
    loop {
        let read = reader.read(&mut chunk)?;
        if read == 0 {
            return Ok(tail);
        }
        append_tail(&mut tail, cap, &chunk[..read]);
    }
}

/// Retains only the trailing `cap` bytes of the accumulated tail plus chunk.
fn append_tail(tail: &mut Vec<u8>, cap: usize, chunk: &[u8]) {
    if chunk.len() >= cap {
        tail.clear();
        tail.extend_from_slice(&chunk[chunk.len() - cap..]);
        return;
    }
    let overflow = (tail.len() + chunk.len()).saturating_sub(cap);
    if overflow > 0 {
        tail.drain(..overflow);
    }
    tail.extend_from_slice(chunk);
}
