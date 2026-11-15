//! Benchmarks (nightly only).
#![feature(test)]
extern crate test;

#[cfg(test)]
mod bench {

    use test::Bencher;
    use testbench::*;

    fn bench_write(b: &mut Bencher, pixfmt: &PixFmt, width: u32, height: u32) {
        let input_yuv = generate_image(pixfmt, width, height).unwrap();
        let frame_view = input_yuv.view();
        let out_buf = std::io::Cursor::new(vec![]);
        let mut my_h264_writer = less_avc::H264Writer::new(out_buf).unwrap();
        b.iter(|| {
            my_h264_writer.write(&frame_view).unwrap();
        });
    }

    #[bench]
    fn encapsulate_raw(b: &mut Bencher) {
        let one_megabyte = less_avc::nal_unit::NalUnit::new(
            less_avc::nal_unit::NalRefIdc::Zero,
            less_avc::nal_unit::NalUnitType::CodedSliceOfAnIDRPicture,
            less_avc::RbspData {
                data: vec![0u8; 1024 * 1024],
            },
        );
        b.iter(|| one_megabyte.to_annex_b_data());
    }

    #[bench]
    fn mono12_1920x1080_write(b: &mut Bencher) {
        bench_write(b, &PixFmt::Mono12, 1920, 1080);
    }

    #[bench]
    fn mono8_1920x1080_write(b: &mut Bencher) {
        bench_write(b, &PixFmt::Mono8, 1920, 1080);
    }

    #[bench]
    fn mono8_1920x1080_encode_raw(b: &mut Bencher) {
        let input_yuv = generate_image(&PixFmt::Mono8, 1920, 1080).unwrap();
        let frame_view = input_yuv.view();
        let (_initial, mut encoder) = less_avc::LessEncoder::new(&frame_view).unwrap();
        b.iter(|| {
            encoder.encode(&frame_view).unwrap();
        });
    }

    #[bench]
    fn rgb8_1920x1080_encode_to_annex_b(b: &mut Bencher) {
        let input_yuv = generate_image(&PixFmt::Rgb8, 1920, 1080).unwrap();
        let frame_view = input_yuv.view();
        let (_initial, mut encoder) = less_avc::LessEncoder::new(&frame_view).unwrap();
        b.iter(|| encoder.encode(&frame_view).unwrap().to_annex_b_data());
    }

    #[bench]
    fn rgb8_1920x1080_encode_annex_b_into(b: &mut Bencher) {
        let input_yuv = generate_image(&PixFmt::Rgb8, 1920, 1080).unwrap();
        let frame_view = input_yuv.view();
        let (_initial, mut encoder) = less_avc::LessEncoder::new(&frame_view).unwrap();
        let mut out = Vec::with_capacity(encoder.max_annex_b_len());
        b.iter(|| {
            out.clear();
            encoder.encode_annex_b_into(&frame_view, &mut out).unwrap();
            out.len()
        });
    }

    #[bench]
    fn rgb888_1920x1080_encode_annex_b_into(b: &mut Bencher) {
        let pixels: Vec<u8> = (0..1920 * 1080 * 3)
            .map(|i: usize| u8::try_from(i % 251).unwrap())
            .collect();
        let image = less_avc::rgb_image::RgbImage {
            data: &pixels,
            stride: 1920 * 3,
            width: 1920,
            height: 1080,
        };
        let (_initial, mut encoder) = less_avc::LessEncoder::new_rgb(&image).unwrap();
        let mut out = Vec::with_capacity(encoder.max_annex_b_len());
        b.iter(|| {
            out.clear();
            encoder.encode_rgb_annex_b_into(&image, &mut out).unwrap();
            out.len()
        });
    }

    #[bench]
    fn rgb12_1920x1080_write(b: &mut Bencher) {
        bench_write(b, &PixFmt::Rgb12, 1920, 1080);
    }

    #[bench]
    fn rgb8_1920x1080_write(b: &mut Bencher) {
        bench_write(b, &PixFmt::Rgb8, 1920, 1080);
    }
}
