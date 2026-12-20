//! Focused coverage for the shared bounded rolling-tail drain helper.

use std::io::Read;

use hl_core::rolling_tail::{ROLLING_TAIL_LIMIT_BYTES, read_bounded_tail};

/// Deterministic byte pattern used as drain input.
fn pattern(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(7))
        .collect()
}

/// Fixed data source that returns at most `chunk` bytes per read call.
#[derive(Debug)]
struct SliceReader<'a> {
    data: &'a [u8],
    chunk: usize,
}

impl<'a> SliceReader<'a> {
    fn new(data: &'a [u8], chunk: usize) -> Self {
        Self { data, chunk }
    }
}

impl Read for SliceReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let take = self.data.len().min(buf.len()).min(self.chunk);
        buf[..take].copy_from_slice(&self.data[..take]);
        self.data = &self.data[take..];
        Ok(take)
    }
}

#[test]
fn empty_input_yields_empty_tail() {
    let tail = read_bounded_tail(SliceReader::new(&[], 4096), ROLLING_TAIL_LIMIT_BYTES)
        .expect("empty drain succeeds");
    assert!(tail.is_empty());
}

#[test]
fn input_smaller_than_cap_is_retained_whole() {
    let data = pattern(1000);
    let tail = read_bounded_tail(SliceReader::new(&data, 4096), ROLLING_TAIL_LIMIT_BYTES)
        .expect("drain succeeds");
    assert_eq!(tail, data);
}

#[test]
fn input_exactly_at_cap_is_retained_whole() {
    let data = pattern(ROLLING_TAIL_LIMIT_BYTES);
    let tail = read_bounded_tail(SliceReader::new(&data, 8192), ROLLING_TAIL_LIMIT_BYTES)
        .expect("drain succeeds");
    assert_eq!(tail.len(), ROLLING_TAIL_LIMIT_BYTES);
    assert_eq!(tail, data);
}

#[test]
fn input_one_byte_past_cap_keeps_trailing_cap_bytes() {
    let data = pattern(ROLLING_TAIL_LIMIT_BYTES + 1);
    let tail = read_bounded_tail(SliceReader::new(&data, 8192), ROLLING_TAIL_LIMIT_BYTES)
        .expect("drain succeeds");
    assert_eq!(tail, data[1..]);
    assert_eq!(tail.len(), ROLLING_TAIL_LIMIT_BYTES);
}

#[test]
fn single_chunk_larger_than_cap_keeps_only_its_trailing_bytes() {
    // The drain buffer is 8 KiB, so this exercises the chunk >= cap branch
    // with a smaller cap.
    let cap = 1024;
    let data = pattern(3000);
    let tail = read_bounded_tail(SliceReader::new(&data, 2048), cap).expect("drain succeeds");
    assert_eq!(tail, data[data.len() - cap..]);
    assert_eq!(tail.len(), cap);
}

#[test]
fn multiple_small_chunks_wrap_past_the_cap() {
    let data = pattern(70_000);
    let tail = read_bounded_tail(SliceReader::new(&data, 7), ROLLING_TAIL_LIMIT_BYTES)
        .expect("drain succeeds");
    assert_eq!(tail, data[data.len() - ROLLING_TAIL_LIMIT_BYTES..]);
    assert_eq!(tail.len(), ROLLING_TAIL_LIMIT_BYTES);
}

#[test]
fn zero_cap_retains_nothing() {
    let data = pattern(5000);
    let tail = read_bounded_tail(SliceReader::new(&data, 512), 0).expect("drain succeeds");
    assert!(tail.is_empty());
}

#[test]
fn multibyte_character_split_at_the_cut_is_lossy_not_fatal() {
    // The retained tail starts on the continuation byte of a split character.
    // The helper stays at byte level, and the caller lossy decode replaces the
    // split character instead of panicking.
    let mut data = vec![b'x'; 2];
    data.extend_from_slice("é".as_bytes());
    data.extend(std::iter::repeat_n(b'x', ROLLING_TAIL_LIMIT_BYTES - 1));
    assert_eq!(data.len(), ROLLING_TAIL_LIMIT_BYTES + 3);
    let tail = read_bounded_tail(SliceReader::new(&data, 8192), ROLLING_TAIL_LIMIT_BYTES)
        .expect("drain succeeds");
    assert_eq!(tail, data[3..]);
    assert!(std::str::from_utf8(&tail).is_err());
    let text = String::from_utf8_lossy(&tail);
    assert!(text.starts_with('\u{FFFD}'));
    assert_eq!(text.chars().count(), ROLLING_TAIL_LIMIT_BYTES);
}
