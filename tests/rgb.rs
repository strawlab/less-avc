//! Lossless RGB888 input: coded as 4:4:4 with the identity matrix (G, B, R
//! planes stored unconverted), signalled as x264 does for lossless RGB.

use h264_reader::nal::sps::{ChromaFormat, SeqParameterSet};
use h264_reader::nal::{Nal, RefNal};
#[cfg(feature = "std")]
use less_avc::H264Writer;
use less_avc::rgb_image::RgbImage;
use less_avc::ycbcr_image::{DataPlane, Planes, YCbCrImage};
use less_avc::{BitDepth, Error, LessEncoder};

/// Interleaved RGB pixels with a pattern that differs per channel.
fn rgb_pixels(width: usize, height: usize, seed: usize) -> Vec<u8> {
    (0..width * height * 3)
        .map(|i| u8::try_from((i * 31 + i / 3 * 7 + seed * 101) % 256).unwrap())
        .collect()
}

/// Store pixels with `extra` bytes after each row, filled with `fill`.
fn store(pixels: &[u8], width: usize, height: usize, extra: usize, fill: u8) -> (Vec<u8>, usize) {
    let stride = width * 3 + extra;
    let mut data = vec![fill; stride * height];
    for (y, row) in pixels.chunks_exact(width * 3).enumerate() {
        data[y * stride..y * stride + width * 3].copy_from_slice(row);
    }
    (data, stride)
}

fn image(data: &[u8], stride: usize, width: usize, height: usize) -> RgbImage<'_> {
    RgbImage {
        data,
        stride,
        width: u32::try_from(width).unwrap(),
        height: u32::try_from(height).unwrap(),
    }
}

fn first_frame(width: usize, height: usize) -> Vec<u8> {
    let pixels = rgb_pixels(width, height, 0);
    let (initial, _) = LessEncoder::new_rgb(&image(&pixels, width * 3, width, height)).unwrap();
    initial.frame.to_annex_b_data()
}

#[test]
fn sps_signals_444_identity_matrix_full_range() {
    let pixels = rgb_pixels(33, 17, 0);
    let (initial, _) = LessEncoder::new_rgb(&image(&pixels, 33 * 3, 33, 17)).unwrap();
    let sps_bytes = initial.sps.to_nal_unit();
    let sps = SeqParameterSet::from_bits(RefNal::new(&sps_bytes, &[], true).rbsp_bits()).unwrap();

    assert_eq!(u8::from(sps.profile_idc), 244, "High 4:4:4 Predictive");
    assert_eq!(sps.chroma_info.chroma_format, ChromaFormat::YUV444);
    assert!(!sps.chroma_info.separate_colour_plane_flag);
    assert_eq!(sps.chroma_info.bit_depth_luma_minus8, 0);
    assert_eq!(sps.chroma_info.bit_depth_chroma_minus8, 0);

    // 4:4:4 crops in whole samples: 33x17 -> 48x32 minus 15 columns, 15 rows.
    let crop = sps.frame_cropping.expect("cropping");
    assert_eq!((crop.right_offset, crop.bottom_offset), (15, 15));

    let signal = sps.vui_parameters.unwrap().video_signal_type.unwrap();
    assert!(signal.video_full_range_flag);
    let colour = signal.colour_description.expect("colour description");
    assert_eq!(colour.colour_primaries, 2, "unspecified");
    assert_eq!(colour.transfer_characteristics, 2, "unspecified");
    assert_eq!(colour.matrix_coefficients, 0, "identity (GBR)");
}

#[test]
fn ycbcr_streams_keep_their_vui() {
    // No colour description for YCbCr input, as before.
    let y = vec![0u8; 16 * 16];
    let ycbcr = YCbCrImage {
        planes: Planes::Mono(DataPlane {
            data: &y,
            stride: 16,
            bit_depth: BitDepth::Depth8,
        }),
        width: 16,
        height: 16,
    };
    let (initial, _) = LessEncoder::new(&ycbcr).unwrap();
    let sps_bytes = initial.sps.to_nal_unit();
    let sps = SeqParameterSet::from_bits(RefNal::new(&sps_bytes, &[], true).rbsp_bits()).unwrap();
    let signal = sps.vui_parameters.unwrap().video_signal_type.unwrap();
    assert!(signal.colour_description.is_none());
}

#[test]
fn padding_and_stride_slack_do_not_matter() {
    for (w, h) in [(1, 1), (17, 19), (33, 3), (64, 48)] {
        let expected = first_frame(w, h);
        let pixels = rgb_pixels(w, h, 0);
        for (extra, fill) in [(1, 0xA5), (13, 0x5A), (48, 0)] {
            let (data, stride) = store(&pixels, w, h, extra, fill);
            let (initial, _) = LessEncoder::new_rgb(&image(&data, stride, w, h)).unwrap();
            assert!(
                initial.frame.to_annex_b_data() == expected,
                "{w}x{h} extra {extra}"
            );
            // The last row may end right after its last pixel.
            let short = &data[..stride * (h - 1) + w * 3];
            let (initial, _) = LessEncoder::new_rgb(&image(short, stride, w, h)).unwrap();
            assert!(
                initial.frame.to_annex_b_data() == expected,
                "{w}x{h} short last row"
            );
        }
    }
}

#[test]
fn encode_variants_agree() {
    let (w, h) = (34, 18);
    let frames: Vec<Vec<u8>> = (0..3).map(|seed| rgb_pixels(w, h, seed)).collect();
    let (initial, mut by_value) = LessEncoder::new_rgb(&image(&frames[0], w * 3, w, h)).unwrap();
    let (_, mut into) = LessEncoder::new_rgb(&image(&frames[0], w * 3, w, h)).unwrap();
    #[cfg(feature = "std")]
    let mut writer = H264Writer::new(Vec::new()).unwrap();
    #[cfg(feature = "std")]
    writer.write_rgb(&image(&frames[0], w * 3, w, h)).unwrap();

    let mut expected: Vec<u8> = initial
        .into_iter()
        .flat_map(|n| n.to_annex_b_data())
        .collect();
    for frame in &frames[1..] {
        let view = image(frame, w * 3, w, h);
        let nal = by_value.encode_rgb(&view).unwrap().to_annex_b_data();
        let mut out = Vec::new();
        into.encode_rgb_annex_b_into(&view, &mut out).unwrap();
        assert_eq!(out, nal);
        assert!(nal.len() <= into.max_annex_b_len());
        #[cfg(feature = "std")]
        writer.write_rgb(&view).unwrap();
        expected.extend(nal);
    }
    #[cfg(feature = "std")]
    assert_eq!(writer.into_inner(), expected);
}

fn assert_shape_error<T>(result: Result<T, Error>, context: &str) {
    match result {
        Err(Error::DataShapeProblem { .. }) => {}
        Err(other) => panic!("{context}: expected DataShapeProblem, got {other}"),
        Ok(_) => panic!("{context}: expected DataShapeProblem, got Ok"),
    }
}

#[test]
fn invalid_input_is_rejected() {
    let pixels = rgb_pixels(17, 5, 0);
    assert_shape_error(
        LessEncoder::new_rgb(&image(&pixels, 17 * 3 - 1, 17, 5)),
        "stride",
    );
    assert_shape_error(
        LessEncoder::new_rgb(&image(&pixels[1..], 17 * 3, 17, 5)),
        "data",
    );
    assert_shape_error(LessEncoder::new_rgb(&image(&pixels, 0, 0, 5)), "zero width");
    assert_shape_error(
        LessEncoder::new_rgb(&image(&pixels, 17 * 3, 17, 0)),
        "zero height",
    );
    std::assert_matches!(
        LessEncoder::new_rgb(&RgbImage {
            data: &pixels,
            stride: 17 * 3,
            width: LessEncoder::MAX_DIMENSION + 1,
            height: 5,
        }),
        Err(Error::UnsupportedImageSize { .. })
    );
}

#[test]
fn rgb_and_ycbcr_frames_do_not_mix() {
    let pixels = rgb_pixels(16, 16, 0);
    let rgb = image(&pixels, 16 * 3, 16, 16);
    let y = vec![0u8; 16 * 16];
    let c = vec![128u8; 8 * 8];
    let plane = |data, stride| DataPlane {
        data,
        stride,
        bit_depth: BitDepth::Depth8,
    };
    let ycbcr = YCbCrImage {
        planes: Planes::YCbCr((plane(&y, 16), plane(&c, 8), plane(&c, 8))),
        width: 16,
        height: 16,
    };

    let (_, mut rgb_session) = LessEncoder::new_rgb(&rgb).unwrap();
    assert_shape_error(rgb_session.encode(&ycbcr), "YCbCr into RGB session");
    let mut out = Vec::new();
    assert_shape_error(
        rgb_session.encode_annex_b_into(&ycbcr, &mut out),
        "YCbCr into RGB session",
    );
    assert_eq!(out, Vec::<u8>::new());

    let (_, mut ycbcr_session) = LessEncoder::new(&ycbcr).unwrap();
    assert_shape_error(ycbcr_session.encode_rgb(&rgb), "RGB into YCbCr session");

    #[cfg(feature = "std")]
    {
        let mut writer = H264Writer::new(Vec::new()).unwrap();
        writer.write_rgb(&rgb).unwrap();
        assert_shape_error(writer.write(&ycbcr), "YCbCr into RGB writer");
        writer.write_rgb(&rgb).unwrap();
    }
}
