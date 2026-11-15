//! Frames that do not match the encoding session or are internally
//! inconsistent must be rejected with an error, never panic or produce a
//! corrupt stream.
//!
//! Several cases follow tests in pathscale/ps-less-avc.

use less_avc::ycbcr_image::{DataPlane, Planes, YCbCrImage};
use less_avc::{BitDepth, Error, LessEncoder};

/// Bytes per row for `width` samples at `depth`.
fn row_bytes(width: u32, depth: BitDepth) -> usize {
    let width = usize::try_from(width).unwrap();
    match depth {
        BitDepth::Depth8 => width,
        BitDepth::Depth12 => width * 3 / 2,
    }
}

/// A zeroed plane padded to `block` (16 for luma, 8 for chroma).
fn plane_storage(width: u32, height: u32, block: u32, depth: BitDepth) -> (Vec<u8>, usize) {
    let stride = row_bytes(width.next_multiple_of(block), depth);
    let rows = usize::try_from(height.next_multiple_of(block)).unwrap();
    (vec![0; stride * rows], stride)
}

struct Storage {
    y: (Vec<u8>, usize),
    cb: (Vec<u8>, usize),
    cr: (Vec<u8>, usize),
    width: u32,
    height: u32,
    depths: [BitDepth; 3],
}

impl Storage {
    fn color(width: u32, height: u32, depths: [BitDepth; 3]) -> Self {
        Self {
            y: plane_storage(width, height, 16, depths[0]),
            cb: plane_storage(width / 2, height / 2, 8, depths[1]),
            cr: plane_storage(width / 2, height / 2, 8, depths[2]),
            width,
            height,
            depths,
        }
    }
    fn mono(width: u32, height: u32, depth: BitDepth) -> Self {
        Self {
            y: plane_storage(width, height, 16, depth),
            cb: (Vec::new(), 0),
            cr: (Vec::new(), 0),
            width,
            height,
            depths: [depth; 3],
        }
    }
    fn view_color(&self) -> YCbCrImage<'_> {
        fn plane((data, stride): &(Vec<u8>, usize), bit_depth: BitDepth) -> DataPlane<'_> {
            DataPlane {
                data,
                stride: *stride,
                bit_depth,
            }
        }
        YCbCrImage {
            planes: Planes::YCbCr((
                plane(&self.y, self.depths[0]),
                plane(&self.cb, self.depths[1]),
                plane(&self.cr, self.depths[2]),
            )),
            width: self.width,
            height: self.height,
        }
    }
    fn view_mono(&self) -> YCbCrImage<'_> {
        YCbCrImage {
            planes: Planes::Mono(DataPlane {
                data: &self.y.0,
                stride: self.y.1,
                bit_depth: self.depths[0],
            }),
            width: self.width,
            height: self.height,
        }
    }
}

use BitDepth::{Depth8 as D8, Depth12 as D12};

fn assert_shape_error(result: Result<impl Sized, Error>, context: &str) {
    match result {
        Err(Error::DataShapeProblem { .. }) => {}
        Err(other) => panic!("{context}: expected DataShapeProblem, got {other}"),
        Ok(_) => panic!("{context}: expected DataShapeProblem, got Ok"),
    }
}

/// Encode `frame` into a session started with `first`, catching panics.
fn encode_into_session(first: &YCbCrImage<'_>, frame: &YCbCrImage<'_>) -> Result<(), Error> {
    let (_, mut encoder) = LessEncoder::new(first).unwrap();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        encoder.encode(frame).map(|_| ())
    }))
    .unwrap_or_else(|_| panic!("encode panicked instead of returning an error"))
}

// P3 ------------------------------------------------------------------------

#[test]
fn encode_rejects_different_size() {
    let first = Storage::mono(32, 32, D8);
    for (width, height) in [(16, 16), (48, 32), (32, 48), (31, 32)] {
        let other = Storage::mono(width, height, D8);
        assert_shape_error(
            encode_into_session(&first.view_mono(), &other.view_mono()),
            &format!("{width}x{height} into 32x32"),
        );
    }
}

#[test]
fn encode_rejects_different_format() {
    let mono8 = Storage::mono(32, 32, D8);
    let mono12 = Storage::mono(32, 32, D12);
    let color8 = Storage::color(32, 32, [D8; 3]);
    let color12 = Storage::color(32, 32, [D12; 3]);
    let views = [
        ("mono8", mono8.view_mono()),
        ("mono12", mono12.view_mono()),
        ("color8", color8.view_color()),
        ("color12", color12.view_color()),
    ];
    for (first_name, first) in &views {
        for (name, frame) in &views {
            if first_name != name {
                assert_shape_error(
                    encode_into_session(first, frame),
                    &format!("{name} into {first_name} session"),
                );
            }
        }
    }
}

#[test]
fn rejected_frame_does_not_disturb_the_session() {
    let valid = Storage::color(32, 32, [D8; 3]);
    let other = Storage::color(16, 16, [D8; 3]);
    let (_, mut recovered) = LessEncoder::new(&valid.view_color()).unwrap();
    let (_, mut clean) = LessEncoder::new(&valid.view_color()).unwrap();
    assert!(recovered.encode(&other.view_color()).is_err());
    assert_eq!(
        recovered
            .encode(&valid.view_color())
            .unwrap()
            .to_annex_b_data(),
        clean.encode(&valid.view_color()).unwrap().to_annex_b_data()
    );
}

// P4 ------------------------------------------------------------------------

#[test]
fn mixed_bit_depths_are_rejected() {
    for depths in [
        [D8, D12, D12],
        [D12, D8, D8],
        [D8, D12, D8],
        [D8, D8, D12],
        [D12, D12, D8],
    ] {
        let storage = Storage::color(32, 32, depths);
        let result =
            std::panic::catch_unwind(|| LessEncoder::new(&storage.view_color()).map(|_| ()))
                .unwrap_or_else(|_| panic!("{depths:?}: panicked instead of returning an error"));
        assert_shape_error(result, &format!("{depths:?}"));
    }
}

// P6 ------------------------------------------------------------------------

#[test]
fn color_alignment_is_checked() {
    // odd width
    assert_shape_error(
        LessEncoder::new(&Storage::color(18 - 1, 16, [D8; 3]).view_color()),
        "color8 width 17",
    );
    // 12 bit color needs width divisible by 4
    assert_shape_error(
        LessEncoder::new(&Storage::color(18, 16, [D12; 3]).view_color()),
        "color12 width 18",
    );
    // mono12 needs an even width
    assert_shape_error(
        LessEncoder::new(&Storage::mono(17, 16, D12).view_mono()),
        "mono12 width 17",
    );
    // odd color height cannot be cropped (H.264 eq. 7-21)
    std::assert_matches!(
        LessEncoder::new(&Storage::color(16, 17, [D8; 3]).view_color()),
        Err(Error::UnsupportedImageSize { .. })
    );
}

#[test]
fn alignment_is_reported_before_missing_data() {
    let mut storage = Storage::color(18 - 1, 16, [D8; 3]);
    storage.cb.0.clear();
    assert_shape_error(LessEncoder::new(&storage.view_color()), "color8 width 17");
}

#[test]
fn odd_mono8_sizes_are_supported() {
    LessEncoder::new(&Storage::mono(17, 17, D8).view_mono()).unwrap();
}
