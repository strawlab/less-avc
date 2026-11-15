// Copyright 2022-2023 Andrew D. Straw.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT
// or http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! High-level encoder to take frames into and emit NAL units.

#[cfg(feature = "backtrace")]
use std::backtrace::Backtrace;

use super::{
    BitDepth, ChromaFormatIdc, Error, InitialNalUnits, MacroblockType, NalRefIdc, NalUnit,
    NalUnitType, Planes, Pps, ProfileIdc, Result, SliceHeader, Sps, Vui, YCbCrImage, macroblock,
    to_usize,
};

/// Convert input images [`YCbCrImage`] into H.264 NAL units [`NalUnit`].
///
/// This high-level type brings together the steps of initiating an h.264
/// encoding session with a sequence parameter set and a picture parameter set
/// and then repeatedly appending pictures.
#[derive(Debug)]
pub struct LessEncoder {
    // The format of the first frame, which all later frames must share.
    width: u32,
    height: u32,
    bit_depth: BitDepth,
    monochrome: bool,
    /// `idr_pic_id` of the next picture. Every picture is an IDR picture, and
    /// consecutive ones must differ in it (H.264 7.4.3), so it alternates
    /// between 0 and 1.
    idr_pic_id: u32,
    mbs_width: usize,
    mbs_height: usize,
    sps: Sps,
    pps: Pps,
}

impl LessEncoder {
    /// The largest supported width or height, in pixels (2^20).
    ///
    /// This bound keeps all size arithmetic far from overflow. It is much
    /// larger than any H.264 level allows (Level 6.2 allows about 16880 pixels
    /// along a side); larger frames are encoded, but are not conformant to any
    /// level.
    pub const MAX_DIMENSION: u32 = 1 << 20;

    /// Initialize an encoder and encode first frame.
    ///
    /// The sequence parameter set and picture parameter set are inferred from
    /// the input [`YCbCrImage`].
    ///
    /// # Errors
    ///
    /// Returns an error if the image size or format cannot be encoded or if the
    /// image data do not match the declared size.
    pub fn new(y4m_frame: &YCbCrImage<'_>) -> Result<(InitialNalUnits, Self)> {
        y4m_frame.check_sizes()?;

        let width = y4m_frame.width;
        let height = y4m_frame.height;
        let bit_depth = y4m_frame.luma_bit_depth();

        #[expect(non_snake_case, reason = "names follow the H.264 specification")]
        let (profile_idc, SubWidthC, SubHeightC) = match (&y4m_frame.planes, bit_depth) {
            (Planes::YCbCr(_), BitDepth::Depth8) => (ProfileIdc::baseline(), 2, 2),
            (Planes::Mono(_), BitDepth::Depth8) => (
                ProfileIdc::high(ChromaFormatIdc::Monochrome(bit_depth)),
                1,
                1,
            ),
            (Planes::Mono(_), BitDepth::Depth12) => (
                ProfileIdc::high444pp(ChromaFormatIdc::Monochrome(bit_depth)),
                1,
                1,
            ),
            (Planes::YCbCr(_), BitDepth::Depth12) => (
                ProfileIdc::high444pp(ChromaFormatIdc::Chroma420(bit_depth)),
                2,
                2,
            ),
        };

        let pic_width_in_mbs_minus1 = width.div_ceil(16) - 1;
        let pic_height_in_map_units_minus1 = height.div_ceil(16) - 1;

        let frame_cropping = if ((pic_width_in_mbs_minus1 + 1) * 16 != width)
            || ((pic_height_in_map_units_minus1 + 1) * 16 != height)
        {
            // full size of allocated space
            let padded_width = (pic_width_in_mbs_minus1 + 1) * 16;
            let padded_height = (pic_height_in_map_units_minus1 + 1) * 16;

            let lr_pad = padded_width - width;
            let tb_pad = padded_height - height;

            let lpad = 0;
            let tpad = 0;
            let rpad = lr_pad / SubWidthC;
            let bpad = tb_pad / SubHeightC;

            if (lpad * SubWidthC + width + rpad * SubWidthC != padded_width)
                || (tpad * SubHeightC + bpad * SubHeightC + height != padded_height)
            {
                return Err(Error::UnsupportedImageSize {
                    #[cfg(feature = "backtrace")]
                    backtrace: Backtrace::capture(),
                });
            }

            Some([lpad, rpad, tpad, bpad])
        } else {
            None
        };

        // SPS
        let sps = Sps::new(
            profile_idc,
            pic_width_in_mbs_minus1,
            pic_height_in_map_units_minus1,
            frame_cropping,
            Some(Vui::new(true)),
        );
        let sps_nal_unit = NalUnit::new(
            NalRefIdc::Three,
            NalUnitType::SequenceParameterSet,
            sps.to_rbsp(),
        );

        // PPS
        let pps = Pps::new(0);
        let pps_nal_unit = NalUnit::new(
            NalRefIdc::Three,
            NalUnitType::PictureParameterSet,
            pps.to_rbsp(),
        );

        let mbs_width = to_usize(pic_width_in_mbs_minus1 + 1);
        let mbs_height = to_usize(pic_height_in_map_units_minus1 + 1);

        let mut self_ = Self {
            width,
            height,
            bit_depth,
            monochrome: y4m_frame.is_monochrome(),
            idr_pic_id: 0,
            mbs_width,
            mbs_height,
            sps,
            pps,
        };

        let frame_nal_unit = self_.encode(y4m_frame)?;
        let nal_units = InitialNalUnits {
            sps: sps_nal_unit,
            pps: pps_nal_unit,
            frame: frame_nal_unit,
        };
        Ok((nal_units, self_))
    }

    /// Encode a frame, converting an input image [`YCbCrImage`] into [`NalUnit`].
    ///
    /// # Errors
    ///
    /// Returns an error if the image size or format differs from the first
    /// frame or if the image data do not match the declared size.
    pub fn encode(&mut self, y4m_frame: &YCbCrImage<'_>) -> Result<NalUnit> {
        // The sequence parameter set fixes size, chroma format and bit depth
        // (H.264 7.4.2.1.1) for all pictures.
        if (y4m_frame.width, y4m_frame.height) != (self.width, self.height)
            || y4m_frame.luma_bit_depth() != self.bit_depth
            || y4m_frame.is_monochrome() != self.monochrome
        {
            return Err(Error::DataShapeProblem {
                msg: "frame size or format differs from the first frame",
                #[cfg(feature = "backtrace")]
                backtrace: Backtrace::capture(),
            });
        }
        y4m_frame.check_sizes()?;

        let mut slice_data = SliceHeader::new(self.idr_pic_id).to_rbsp(&self.sps, &self.pps);

        let luma_only = self.sps.profile_idc.is_monochrome();

        // `check_sizes` bounded the dimensions and verified that the input
        // data, which is about as large as the output, exist. None of this
        // arithmetic can overflow; `strict_*` makes sure of it.
        let num_macroblocks = self.mbs_height.strict_mul(self.mbs_width);

        // reserve space for frame without requiring reallocation
        let row_sz = match y4m_frame.luma_bit_depth() {
            BitDepth::Depth8 => 16,
            BitDepth::Depth12 => 24,
        };
        let orig_len = slice_data.data.len();

        // space for macroblock data
        let mut reserve_size = if luma_only {
            // luma only in output
            num_macroblocks.strict_mul(row_sz).strict_mul(16)
        } else {
            // 4:2:0
            num_macroblocks.strict_mul(row_sz).strict_mul(16 * 3) / 2
        };

        // space for header and final slice stop bit
        reserve_size = reserve_size.strict_add(
            (num_macroblocks - 1)
                .strict_mul(MacroblockType::I_PCM.as_encoded_macroblock_header().len())
                .strict_add(1),
        );

        slice_data.data.reserve(reserve_size);

        for mbs_row in 0..self.mbs_height {
            for mbs_col in 0..self.mbs_width {
                // todo: look at mb_skip_flag and mb_skip_run for luma only images.
                macroblock(mbs_row, mbs_col, &mut slice_data, y4m_frame, luma_only);
            }
        }

        slice_data.data.push(0x80); // slice stop bit

        let final_len = slice_data.data.len();
        let should_have_reserved = final_len - orig_len;

        debug_assert_eq!(should_have_reserved, reserve_size);

        self.idr_pic_id ^= 1;

        Ok(NalUnit::new(
            NalRefIdc::One,
            NalUnitType::CodedSliceOfAnIDRPicture,
            slice_data,
        ))
    }
}
