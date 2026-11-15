//! Input buffers need to cover only the visible image, and whatever lies
//! beyond it (in the stride or in extra rows) must not affect the output.
//! The encoder pads by replicating edge samples.
//!
//! The padding-invariance test follows one in pathscale/ps-less-avc.

use less_avc::ycbcr_image::{DataPlane, Planes, YCbCrImage};
use less_avc::{BitDepth, Error, LessEncoder};

use BitDepth::{Depth8 as D8, Depth12 as D12};

/// One plane as samples (8 or 12 bit values).
#[derive(Clone)]
struct Samples {
    width: usize,
    height: usize,
    values: Vec<u16>,
}

impl Samples {
    /// A pattern without long runs of equal values.
    fn pattern(width: usize, height: usize, depth: BitDepth, seed: usize) -> Self {
        let max = match depth {
            D8 => 0xFF,
            D12 => 0x0FFF,
        };
        let values = (0..width * height)
            .map(|i| u16::try_from((i * 37 + seed * 101 + i / width * 13) % (max + 1)).unwrap())
            .collect();
        Self {
            width,
            height,
            values,
        }
    }

    fn get(&self, x: usize, y: usize) -> u16 {
        self.values[y * self.width + x]
    }

    /// Pad to `width` x `height` by replicating the last column and row.
    fn replicate_to(&self, width: usize, height: usize) -> Self {
        let mut values = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                values.push(self.get(x.min(self.width - 1), y.min(self.height - 1)));
            }
        }
        Self {
            width,
            height,
            values,
        }
    }

    fn row_bytes(&self, depth: BitDepth) -> usize {
        match depth {
            D8 => self.width,
            D12 => self.width * 3 / 2,
        }
    }

    /// Store with `stride` bytes per row and `extra_rows` additional rows,
    /// filling everything outside the visible image with `fill`.
    fn store(&self, depth: BitDepth, stride: usize, extra_rows: usize, fill: u8) -> Vec<u8> {
        let mut data = vec![fill; stride * (self.height + extra_rows)];
        for y in 0..self.height {
            let row = &self.values[y * self.width..(y + 1) * self.width];
            let dest = &mut data[y * stride..];
            match depth {
                D8 => {
                    for (d, v) in dest.iter_mut().zip(row) {
                        *d = u8::try_from(*v).unwrap();
                    }
                }
                D12 => {
                    for (d, pair) in dest
                        .as_chunks_mut::<3>()
                        .0
                        .iter_mut()
                        .zip(row.as_chunks::<2>().0)
                    {
                        let [v0_hi, v0_lo] = pair[0].to_be_bytes();
                        let [v1_hi, v1_lo] = pair[1].to_be_bytes();
                        *d = [(v0_hi << 4) | (v0_lo >> 4), (v0_lo << 4) | v1_hi, v1_lo];
                    }
                }
            }
        }
        data
    }
}

/// An image as samples plus its pixel format.
#[derive(Clone)]
struct Image {
    depth: BitDepth,
    /// One plane for monochrome, three for 4:2:0 color.
    planes: Vec<Samples>,
}

impl Image {
    fn new(width: usize, height: usize, depth: BitDepth, color: bool) -> Self {
        let mut planes = vec![Samples::pattern(width, height, depth, 0)];
        if color {
            planes.push(Samples::pattern(width / 2, height / 2, depth, 1));
            planes.push(Samples::pattern(width / 2, height / 2, depth, 2));
        }
        Self { depth, planes }
    }

    fn width(&self) -> usize {
        self.planes[0].width
    }

    fn height(&self) -> usize {
        self.planes[0].height
    }

    /// Edge-replicated to whole macroblocks.
    fn replicate_to_macroblocks(&self) -> Self {
        let width = self.width().next_multiple_of(16);
        let height = self.height().next_multiple_of(16);
        let mut planes = vec![self.planes[0].replicate_to(width, height)];
        for chroma in &self.planes[1..] {
            planes.push(chroma.replicate_to(width / 2, height / 2));
        }
        Self {
            depth: self.depth,
            planes,
        }
    }

    /// Store each plane with `extra_bytes` beyond each row, `extra_rows`
    /// beyond the last row, all filled with `fill`.
    fn store(&self, extra_bytes: usize, extra_rows: usize, fill: u8) -> Stored {
        let planes = self
            .planes
            .iter()
            .map(|p| {
                let stride = p.row_bytes(self.depth) + extra_bytes;
                (p.store(self.depth, stride, extra_rows, fill), stride)
            })
            .collect();
        Stored {
            planes,
            width: u32::try_from(self.width()).unwrap(),
            height: u32::try_from(self.height()).unwrap(),
            depth: self.depth,
        }
    }
}

struct Stored {
    planes: Vec<(Vec<u8>, usize)>,
    width: u32,
    height: u32,
    depth: BitDepth,
}

impl Stored {
    fn view(&self) -> YCbCrImage<'_> {
        let plane = |i: usize| DataPlane {
            data: &self.planes[i].0,
            stride: self.planes[i].1,
            bit_depth: self.depth,
        };
        let planes = if self.planes.len() == 1 {
            Planes::Mono(plane(0))
        } else {
            Planes::YCbCr((plane(0), plane(1), plane(2)))
        };
        YCbCrImage {
            planes,
            width: self.width,
            height: self.height,
        }
    }

    /// The coded picture NAL unit, catching panics.
    fn encode(&self) -> Result<Vec<u8>, Error> {
        std::panic::catch_unwind(|| {
            LessEncoder::new(&self.view()).map(|(nals, _)| nals.frame.to_annex_b_data())
        })
        .unwrap_or_else(|_| panic!("encoder panicked"))
    }
}

/// Sizes that need padding on the right and bottom, one per format.
const CASES: [(usize, usize, BitDepth, bool); 6] = [
    (17, 17, D8, false),
    (33, 3, D8, false),
    (18, 18, D12, false),
    (18, 18, D8, true),
    (20, 18, D12, true),
    (36, 34, D12, true),
];

fn name(case: &(usize, usize, BitDepth, bool)) -> String {
    let (w, h, depth, color) = case;
    format!(
        "{w}x{h} {depth:?} {}",
        if *color { "color" } else { "mono" }
    )
}

#[test]
fn tight_buffers_are_accepted() {
    for case in &CASES {
        let (w, h, depth, color) = *case;
        let image = Image::new(w, h, depth, color);
        image
            .store(0, 0, 0)
            .encode()
            .unwrap_or_else(|e| panic!("{}: {e}", name(case)));
    }
}

#[test]
fn padding_content_does_not_matter() {
    for case in &CASES {
        let (w, h, depth, color) = *case;
        let image = Image::new(w, h, depth, color);
        let tight = image.store(0, 0, 0).encode().unwrap();
        // Padded to whole macroblocks (and beyond) with junk.
        for (extra_bytes, extra_rows, fill) in [(15, 15, 0xA5), (15, 15, 0x5A), (48, 32, 0x00)] {
            let padded = image.store(extra_bytes, extra_rows, fill).encode().unwrap();
            assert!(
                padded == tight,
                "{}: fill {fill:#x} changed the output",
                name(case)
            );
        }
    }
}

#[test]
fn padding_replicates_edges() {
    // Encoding an image equals encoding its edge-replicated macroblock-sized
    // version: the picture data are the same, only the SPS cropping differs.
    for case in &CASES {
        let (w, h, depth, color) = *case;
        let image = Image::new(w, h, depth, color);
        let cropped = image.store(0, 0, 0).encode().unwrap();
        let replicated = image
            .replicate_to_macroblocks()
            .store(0, 0, 0)
            .encode()
            .unwrap();
        assert!(
            cropped == replicated,
            "{}: padding is not edge replication",
            name(case)
        );
    }
}

#[test]
fn short_last_row_is_accepted() {
    // A stride with slack, but the buffer ends right after the last visible
    // sample, as with many image libraries.
    for case in &CASES {
        let (w, h, depth, color) = *case;
        let image = Image::new(w, h, depth, color);
        let mut stored = image.store(16, 0, 0);
        for (plane, samples) in stored.planes.iter_mut().zip(&image.planes) {
            let row_bytes = samples.row_bytes(depth);
            plane.0.truncate(plane.1 * (samples.height - 1) + row_bytes);
        }
        let expected = image.store(0, 0, 0).encode().unwrap();
        assert!(stored.encode().unwrap() == expected, "{}", name(case));
    }
}

fn assert_shape_error(result: Result<Vec<u8>, Error>, context: &str) {
    match result {
        Err(Error::DataShapeProblem { .. }) => {}
        Err(other) => panic!("{context}: expected DataShapeProblem, got {other}"),
        Ok(_) => panic!("{context}: expected DataShapeProblem, got Ok"),
    }
}

#[test]
fn too_little_data_is_rejected() {
    for case in &CASES {
        let (w, h, depth, color) = *case;
        let image = Image::new(w, h, depth, color);
        for plane_idx in 0..image.planes.len() {
            let mut stored = image.store(0, 0, 0);
            stored.planes[plane_idx].0.pop();
            assert_shape_error(
                stored.encode(),
                &format!("{} plane {plane_idx}", name(case)),
            );
        }
    }
}

#[test]
fn too_small_stride_is_rejected() {
    let image = Image::new(18, 18, D8, true);
    for plane_idx in 0..3 {
        for stride in [0, image.planes[plane_idx].width - 1] {
            let mut stored = image.store(0, 0, 0);
            stored.planes[plane_idx].1 = stride;
            assert_shape_error(
                stored.encode(),
                &format!("plane {plane_idx} stride {stride}"),
            );
        }
    }
}

#[test]
fn zero_dimensions_are_rejected() {
    for (width, height) in [(0, 16), (16, 0), (0, 0)] {
        let stored = Stored {
            planes: vec![(vec![0; 256], 16)],
            width,
            height,
            depth: D8,
        };
        assert_shape_error(stored.encode(), &format!("{width}x{height}"));
    }
}
