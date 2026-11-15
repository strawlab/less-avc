//! `LessEncoder::encode_annex_b_into` gives the same bytes as `encode`,
//! appends to the caller's buffer, and reuses it.

use less_avc::ycbcr_image::{DataPlane, Planes, YCbCrImage};
use less_avc::{BitDepth, LessEncoder};

struct Frames {
    width: u32,
    height: u32,
    depth: BitDepth,
    color: bool,
    /// Plane data of each frame.
    data: Vec<[Vec<u8>; 3]>,
}

impl Frames {
    fn new(width: u32, height: u32, depth: BitDepth, color: bool) -> Self {
        let row = |w: u32| match depth {
            BitDepth::Depth8 => usize::try_from(w).unwrap(),
            BitDepth::Depth12 => usize::try_from(w).unwrap() * 3 / 2,
        };
        let h = usize::try_from(height).unwrap();
        let data = (0..4u8)
            .map(|seed| {
                let plane = |len: usize, k: u8| -> Vec<u8> {
                    (0..len)
                        .map(|i| u8::try_from(i % 251).unwrap() ^ seed.wrapping_mul(k))
                        .collect()
                };
                [
                    plane(row(width) * h, 17),
                    plane(row(width / 2) * (h / 2), 29),
                    plane(row(width / 2) * (h / 2), 31),
                ]
            })
            .collect();
        Self {
            width,
            height,
            depth,
            color,
            data,
        }
    }

    fn view(&self, i: usize) -> YCbCrImage<'_> {
        let stride = |w: u32| match self.depth {
            BitDepth::Depth8 => usize::try_from(w).unwrap(),
            BitDepth::Depth12 => usize::try_from(w).unwrap() * 3 / 2,
        };
        let plane = |p: usize, w: u32| DataPlane {
            data: &self.data[i][p],
            stride: stride(w),
            bit_depth: self.depth,
        };
        let planes = if self.color {
            Planes::YCbCr((
                plane(0, self.width),
                plane(1, self.width / 2),
                plane(2, self.width / 2),
            ))
        } else {
            Planes::Mono(plane(0, self.width))
        };
        YCbCrImage {
            planes,
            width: self.width,
            height: self.height,
        }
    }
}

fn all_formats() -> [Frames; 4] {
    [
        Frames::new(33, 17, BitDepth::Depth8, false),
        Frames::new(34, 18, BitDepth::Depth12, false),
        Frames::new(34, 18, BitDepth::Depth8, true),
        Frames::new(36, 18, BitDepth::Depth12, true),
    ]
}

#[test]
fn same_bytes_as_encode() {
    for frames in all_formats() {
        let (_, mut by_value) = LessEncoder::new(&frames.view(0)).unwrap();
        let (_, mut into) = LessEncoder::new(&frames.view(0)).unwrap();
        // Several frames, so both idr_pic_id values occur.
        for i in 0..frames.data.len() {
            let expected = by_value.encode(&frames.view(i)).unwrap().to_annex_b_data();
            let mut out = vec![0xEE];
            into.encode_annex_b_into(&frames.view(i), &mut out).unwrap();
            assert_eq!(out[0], 0xEE, "existing content kept");
            assert_eq!(&out[1..], &expected[..], "frame {i}");
            assert!(expected.len() <= into.max_annex_b_len());
        }
    }
}

#[test]
fn error_leaves_buffer_and_session_unchanged() {
    let frames = Frames::new(34, 18, BitDepth::Depth8, true);
    let other = Frames::new(36, 18, BitDepth::Depth8, true);
    let (_, mut recovered) = LessEncoder::new(&frames.view(0)).unwrap();
    let (_, mut clean) = LessEncoder::new(&frames.view(0)).unwrap();

    let mut out = vec![1, 2, 3];
    assert!(
        recovered
            .encode_annex_b_into(&other.view(1), &mut out)
            .is_err()
    );
    assert_eq!(out, [1, 2, 3]);

    out.clear();
    recovered
        .encode_annex_b_into(&frames.view(1), &mut out)
        .unwrap();
    assert_eq!(
        out,
        clean.encode(&frames.view(1)).unwrap().to_annex_b_data()
    );
}

#[test]
fn reserved_output_buffer_is_reused() {
    for frames in all_formats() {
        let (_, mut encoder) = LessEncoder::new(&frames.view(0)).unwrap();
        let mut out = Vec::new();
        out.try_reserve_exact(encoder.max_annex_b_len()).unwrap();
        let (ptr, capacity) = (out.as_ptr(), out.capacity());
        for i in 0..frames.data.len() {
            out.clear();
            encoder
                .encode_annex_b_into(&frames.view(i), &mut out)
                .unwrap();
            assert_eq!((out.as_ptr(), out.capacity()), (ptr, capacity));
        }
    }
}
