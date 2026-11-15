//! Absurd image sizes must be rejected with an error, not overflow.

use less_avc::ycbcr_image::{DataPlane, Planes, YCbCrImage};
use less_avc::{BitDepth, Error, LessEncoder};

fn try_new(width: u32, height: u32, data: &[u8], stride: usize) -> Result<(), Error> {
    let image = YCbCrImage {
        planes: Planes::Mono(DataPlane {
            data,
            stride,
            bit_depth: BitDepth::Depth8,
        }),
        width,
        height,
    };
    std::panic::catch_unwind(|| LessEncoder::new(&image).map(|_| ()))
        .unwrap_or_else(|_| panic!("{width}x{height}: panicked instead of returning an error"))
}

#[test]
fn oversized_dimensions_are_rejected() {
    let max = LessEncoder::MAX_DIMENSION;
    let data = [0u8; 256];
    for (width, height) in [
        (u32::MAX, 16),
        (16, u32::MAX),
        (u32::MAX - 1, u32::MAX - 1),
        (max + 2, 16),
        (16, max + 2),
    ] {
        std::assert_matches!(
            try_new(width, height, &data, 16),
            Err(Error::UnsupportedImageSize { .. }),
            "{width}x{height}"
        );
    }
}

#[test]
fn huge_stride_is_rejected() {
    // The required data size, stride times rows, overflows usize.
    std::assert_matches!(
        try_new(16, 16, &[0u8; 256], usize::MAX / 2),
        Err(Error::DataShapeProblem { .. } | Error::UnsupportedImageSize { .. })
    );
}

#[test]
fn max_dimension_is_accepted_up_to_the_data_check() {
    // At the limit, the only complaint is the missing data.
    let max = LessEncoder::MAX_DIMENSION;
    std::assert_matches!(
        try_new(max, 16, &[0u8; 256], 16),
        Err(Error::DataShapeProblem { .. })
    );
}
