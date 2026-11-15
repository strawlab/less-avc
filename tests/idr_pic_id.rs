//! Consecutive IDR pictures must differ in `idr_pic_id` (H.264 7.4.3).
//! Every picture this crate writes is an IDR picture.

use h264_reader::Context;
use h264_reader::nal::pps::PicParameterSet;
use h264_reader::nal::slice::SliceHeader;
use h264_reader::nal::sps::SeqParameterSet;
use h264_reader::nal::{Nal, RefNal};
use less_avc::LessEncoder;
use less_avc::ycbcr_image::{DataPlane, Planes, YCbCrImage};

fn image(data: &[u8]) -> YCbCrImage<'_> {
    YCbCrImage {
        planes: Planes::Mono(DataPlane {
            data,
            stride: 32,
            bit_depth: less_avc::BitDepth::Depth8,
        }),
        width: 32,
        height: 32,
    }
}

#[test]
fn consecutive_idr_pictures_differ_in_idr_pic_id() {
    let data = vec![0x40u8; 32 * 32];
    let invalid = vec![0u8; 1];

    let (initial, mut encoder) = LessEncoder::new(&image(&data)).unwrap();
    let mut slices = vec![initial.frame.to_nal_unit()];
    for i in 0..4 {
        // A rejected frame in between must not count as a picture.
        if i == 2 {
            assert!(encoder.encode(&image(&invalid)).is_err());
        }
        slices.push(encoder.encode(&image(&data)).unwrap().to_nal_unit());
    }

    let mut ctx = Context::default();
    let sps_bytes = initial.sps.to_nal_unit();
    let sps = RefNal::new(&sps_bytes, &[], true);
    ctx.put_seq_param_set(SeqParameterSet::from_bits(sps.rbsp_bits()).unwrap());
    let pps_bytes = initial.pps.to_nal_unit();
    let pps = RefNal::new(&pps_bytes, &[], true);
    ctx.put_pic_param_set(PicParameterSet::from_bits(&ctx, pps.rbsp_bits()).unwrap());

    let ids: Vec<u32> = slices
        .iter()
        .map(|slice| {
            let nal = RefNal::new(slice, &[], true);
            let (header, _, _) =
                SliceHeader::from_bits(&ctx, &mut nal.rbsp_bits(), nal.header().unwrap(), None)
                    .unwrap();
            header.idr_pic_id.expect("IDR slice")
        })
        .collect();
    for pair in ids.windows(2) {
        assert_ne!(pair[0], pair[1], "idr_pic_id sequence {ids:?}");
    }
}
