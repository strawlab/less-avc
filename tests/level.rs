//! The SPS signals the smallest H.264 level whose frame size limits fit
//! (Table A-1 `MaxFS`, and A.3.1 f/g: width and height in macroblocks at most
//! `sqrt(8 * MaxFS)`).

use h264_reader::nal::sps::SeqParameterSet;
use h264_reader::nal::{Nal, RefNal};
use less_avc::LessEncoder;
use less_avc::ycbcr_image::{DataPlane, Planes, YCbCrImage};

fn level_idc(width: u32, height: u32) -> u8 {
    let data = vec![0u8; usize::try_from(width * height).unwrap()];
    let image = YCbCrImage {
        planes: Planes::Mono(DataPlane {
            data: &data,
            stride: usize::try_from(width).unwrap(),
            bit_depth: less_avc::BitDepth::Depth8,
        }),
        width,
        height,
    };
    let (initial, _) = LessEncoder::new(&image).unwrap();
    let sps_bytes = initial.sps.to_nal_unit();
    let sps = RefNal::new(&sps_bytes, &[], true);
    SeqParameterSet::from_bits(sps.rbsp_bits())
        .unwrap()
        .level_idc
}

#[test]
fn level_follows_frame_size() {
    for (width, height, expected) in [
        (176, 144, 10),   // 99 MBs: level 1
        (352, 288, 11),   // 396 MBs: level 1.1
        (640, 480, 22),   // 1200 MBs: level 2.2
        (1280, 720, 31),  // 3600 MBs: level 3.1
        (1920, 1080, 40), // 8160 MBs: level 4
        (2048, 1088, 42), // 8704 MBs: level 4.2
        (3840, 2160, 51), // 32400 MBs: level 5.1
        (7680, 4320, 60), // 129600 MBs: level 6
        (4096, 16, 40),   // 256 MBs, but 256 MBs wide needs MaxFS >= 8192
        (17000, 16, 62),  // wider than any level allows: closest, level 6.2
    ] {
        assert_eq!(level_idc(width, height), expected, "{width}x{height}");
    }
}
