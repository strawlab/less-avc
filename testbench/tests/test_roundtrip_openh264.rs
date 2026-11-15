// Copyright 2022-2023 Andrew D. Straw.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT
// or http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Round trip through the openh264 decoder.

use std::io::Write as _;

use testbench::{MyPlanes, PixFmt, generate_image};

#[test]
fn test_roundtrip_openh264() -> anyhow::Result<()> {
    // openh264 does not seem to support chroma_format_idc=0 (monochrome)
    let pixfmt = PixFmt::Rgb8;
    for width in [16u32, 640, 30, 32] {
        for height in [16u32, 480, 30, 32] {
            check_roundtrip_openh264(&pixfmt, width, height)?;
        }
    }
    Ok(())
}

fn check_roundtrip_openh264(pixfmt: &PixFmt, width: u32, height: u32) -> anyhow::Result<()> {
    let output_name = format!("test-movie-{}-{width}x{height}.h264", pixfmt.as_str());
    println!("testing {output_name}");

    let mut my_h264_writer = less_avc::H264Writer::new(vec![])?;

    let input_yuv = generate_image(pixfmt, width, height)?;
    let frame_view = input_yuv.view();
    my_h264_writer.write(&frame_view)?;

    // Get Vec<u8> buffer with h264 NAL units.
    let h264_raw_buf = my_h264_writer.into_inner();

    // Potentially save to disk for inspection.
    let do_save = std::env::var_os("LESSAVC_SAVE_TEST_H264").is_some_and(|v| v != "0");
    if do_save {
        let mut fd = std::fs::File::create(&output_name)?;
        fd.write_all(&h264_raw_buf)?;
    }

    // decode a single frame
    let mut decoder = openh264::decoder::Decoder::new()?;
    let decoded_yuv = decoder
        .decode(&h264_raw_buf)?
        .ok_or_else(|| anyhow::anyhow!("no frame decoded"))?;

    let (oys, ous, ovs) = decoded_yuv.strides_yuv();
    let width = usize::try_from(width)?;
    let height = usize::try_from(height)?;

    // luma test
    let luma = input_yuv.view_luma();
    let input_valid_size = luma.stride * height;
    for (input_y_row, decoded_y_row) in luma.data[..input_valid_size]
        .chunks_exact(luma.stride)
        .zip(decoded_yuv.y_with_stride().chunks_exact(oys))
    {
        assert_eq!(decoded_y_row[..width], input_y_row[..width]);
    }

    // compare chroma data
    let MyPlanes::YCbCr((_, cb_plane, cr_plane)) = &input_yuv.planes else {
        anyhow::bail!("expected color image");
    };

    let chroma_width = width / 2;

    for (plane, decoded, decoded_stride) in [
        (cb_plane, decoded_yuv.u_with_stride(), ous),
        (cr_plane, decoded_yuv.v_with_stride(), ovs),
    ] {
        let input_valid_size = plane.stride * (height / 2);
        for (input_row, decoded_row) in plane.data[..input_valid_size]
            .chunks_exact(plane.stride)
            .zip(decoded.chunks_exact(decoded_stride))
        {
            assert_eq!(decoded_row[..chroma_width], input_row[..chroma_width]);
        }
    }

    Ok(())
}
