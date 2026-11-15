//! Encode ten frames of a synthetic image to `simple.h264`.

use testbench::{PixFmt, generate_image};

fn main() -> anyhow::Result<()> {
    let input_yuv = generate_image(&PixFmt::Rgb8, 1920, 1080)?;
    let frame_view = input_yuv.view();
    let fd = std::fs::File::create("simple.h264")?;
    let mut my_h264_writer = less_avc::H264Writer::new(fd)?;
    for _ in 0..10 {
        my_h264_writer.write(&frame_view)?;
    }
    Ok(())
}
