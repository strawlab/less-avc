//! `H264Writer` behaviour after errors.
//!
//! Encoding errors must leave the writer usable; I/O errors (and panics in
//! the sink) make it terminal, but `into_inner` must still return the sink.
//! Adapted from tests in pathscale/ps-less-avc.
#![cfg(feature = "std")]

use std::cell::Cell;
use std::io::{self, Write};
use std::rc::Rc;

use less_avc::ycbcr_image::{DataPlane, Planes, YCbCrImage};
use less_avc::{BitDepth, Error, H264Writer, LessEncoder};

fn mono8(data: &[u8]) -> YCbCrImage<'_> {
    YCbCrImage {
        planes: Planes::Mono(DataPlane {
            data,
            stride: 16,
            bit_depth: BitDepth::Depth8,
        }),
        width: 16,
        height: 16,
    }
}

const FIRST: [u8; 256] = [0x31; 256];
const SECOND: [u8; 256] = [0x72; 256];
/// Too short for a 16x16 frame.
const INVALID: [u8; 1] = [0x00];

/// What a writer that never saw an error produces for `frames`.
fn clean_output(frames: &[&[u8]]) -> Vec<u8> {
    let mut writer = H264Writer::new(Vec::new()).unwrap();
    for frame in frames {
        writer.write(&mono8(frame)).unwrap();
    }
    writer.into_inner()
}

#[test]
fn encode_error_on_first_frame_is_recoverable() {
    let mut writer = H264Writer::new(Vec::new()).unwrap();
    std::assert_matches!(
        writer.write(&mono8(&INVALID)),
        Err(Error::DataShapeProblem { .. })
    );
    writer.write(&mono8(&FIRST)).unwrap();
    writer.write(&mono8(&SECOND)).unwrap();
    assert_eq!(writer.into_inner(), clean_output(&[&FIRST, &SECOND]));
}

#[test]
fn encode_error_leaves_nothing_in_the_sink() {
    let mut writer = H264Writer::new(Vec::new()).unwrap();
    assert!(writer.write(&mono8(&INVALID)).is_err());
    assert_eq!(writer.into_inner(), Vec::<u8>::new());
}

#[test]
fn encode_error_mid_session_is_recoverable() {
    let mut writer = H264Writer::new(Vec::new()).unwrap();
    writer.write(&mono8(&FIRST)).unwrap();
    std::assert_matches!(
        writer.write(&mono8(&INVALID)),
        Err(Error::DataShapeProblem { .. })
    );
    writer.write(&mono8(&SECOND)).unwrap();
    assert_eq!(writer.into_inner(), clean_output(&[&FIRST, &SECOND]));
}

/// A sink that accepts `limit` bytes, then fails every write.
struct FailAfter {
    bytes: Vec<u8>,
    limit: usize,
    calls: Rc<Cell<usize>>,
}

impl Write for FailAfter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.calls.set(self.calls.get() + 1);
        let remaining = self.limit.saturating_sub(self.bytes.len());
        if remaining == 0 {
            return Err(io::Error::other("injected sink failure"));
        }
        let accepted = remaining.min(buf.len());
        self.bytes.extend_from_slice(&buf[..accepted]);
        Ok(accepted)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn io_error_is_terminal_and_keeps_the_written_prefix() {
    let full = clean_output(&[&FIRST, &SECOND]);
    let first_len = clean_output(&[&FIRST]).len();
    // Fail in the SPS, inside the first picture, and inside the second picture.
    for limit in [1, first_len - 1, first_len + 1] {
        let calls = Rc::new(Cell::new(0));
        let sink = FailAfter {
            bytes: Vec::new(),
            limit,
            calls: Rc::clone(&calls),
        };
        let mut writer = H264Writer::new(sink).unwrap();
        let result = writer
            .write(&mono8(&FIRST))
            .and_then(|()| writer.write(&mono8(&SECOND)));
        std::assert_matches!(result, Err(Error::IoError { .. }), "limit {limit}");

        let calls_after_failure = calls.get();
        std::assert_matches!(
            writer.write(&mono8(&FIRST)),
            Err(Error::InconsistentState { .. }),
            "limit {limit}"
        );
        assert_eq!(calls.get(), calls_after_failure, "sink touched again");

        assert_eq!(writer.into_inner().bytes, full[..limit], "limit {limit}");
    }
}

/// A sink that panics on its first write.
struct PanicOnWrite;

impl Write for PanicOnWrite {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        panic!("injected sink panic");
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn sink_panic_is_terminal() {
    let mut writer = H264Writer::new(PanicOnWrite).unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = writer.write(&mono8(&FIRST));
    }));
    assert!(result.is_err());
    std::assert_matches!(
        writer.write(&mono8(&FIRST)),
        Err(Error::InconsistentState { .. })
    );
    let _sink: PanicOnWrite = writer.into_inner();
}

/// The encoder alone gives the same bytes as the writer.
#[test]
fn writer_matches_encoder() {
    let (initial, mut encoder) = LessEncoder::new(&mono8(&FIRST)).unwrap();
    let mut expected = Vec::new();
    for nal in initial {
        expected.extend(nal.to_annex_b_data());
    }
    expected.extend(encoder.encode(&mono8(&SECOND)).unwrap().to_annex_b_data());
    assert_eq!(clean_output(&[&FIRST, &SECOND]), expected);
}
