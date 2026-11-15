// Copyright 2022-2023 Andrew D. Straw.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT
// or http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! High-level encoder to take frames into and emit NAL units.

#[cfg(feature = "backtrace")]
use std::backtrace::Backtrace;

use alloc::vec::Vec;

use super::{
    BitDepth, ChromaFormatIdc, Error, Format, Frame, InitialNalUnits, MacroblockType, NalRefIdc,
    NalUnit, NalUnitType, Pps, ProfileIdc, RbspData, Result, RgbImage, Scratch, SliceHeader, Sps,
    Vui, YCbCrImage, macroblock, nal_unit, to_usize,
};

/// Convert input images ([`YCbCrImage`] or [`RgbImage`]) into H.264 NAL units
/// [`NalUnit`].
///
/// This high-level type brings together the steps of initiating an h.264
/// encoding session with a sequence parameter set and a picture parameter set
/// and then repeatedly appending pictures. All pictures of a session have the
/// size and format of the first one.
#[derive(Debug)]
pub struct LessEncoder {
    // The size and format of the first frame, which all later frames share.
    width: u32,
    height: u32,
    format: Format,
    /// `idr_pic_id` of the next picture. Every picture is an IDR picture, and
    /// consecutive ones must differ in it (H.264 7.4.3), so it alternates
    /// between 0 and 1.
    idr_pic_id: u32,
    /// The slice header RBSP for `idr_pic_id` 0 and 1. It ends with the
    /// `mb_type` of the first macroblock and the byte alignment before its
    /// PCM samples.
    slice_headers: [Vec<u8>; 2],
    /// RBSP buffer reused by [`Self::encode_annex_b_into`].
    scratch: Scratch,
    mbs_width: usize,
    mbs_height: usize,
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
        Self::new_frame(Frame::YCbCr(y4m_frame))
    }

    /// Initialize an encoder for lossless RGB and encode the first frame.
    ///
    /// See [`crate::rgb_image`] for how RGB is coded and which decoders
    /// support it. Encode further frames with [`Self::encode_rgb`] or
    /// [`Self::encode_rgb_annex_b_into`].
    ///
    /// # Errors
    ///
    /// Returns an error if the image size cannot be encoded or if the image
    /// data do not match the declared size.
    pub fn new_rgb(image: &RgbImage<'_>) -> Result<(InitialNalUnits, Self)> {
        Self::new_frame(Frame::Rgb(image))
    }

    pub(crate) fn new_frame(frame: Frame<'_, '_>) -> Result<(InitialNalUnits, Self)> {
        frame.check_sizes()?;

        let width = frame.width();
        let height = frame.height();
        let format = frame.format();

        #[expect(non_snake_case, reason = "names follow the H.264 specification")]
        let (profile_idc, SubWidthC, SubHeightC) = match format {
            Format::YCbCr420(BitDepth::Depth8) => (ProfileIdc::baseline(), 2, 2),
            Format::Mono(bit_depth @ BitDepth::Depth8) => (
                ProfileIdc::high(ChromaFormatIdc::Monochrome(bit_depth)),
                1,
                1,
            ),
            Format::Mono(bit_depth @ BitDepth::Depth12) => (
                ProfileIdc::high444pp(ChromaFormatIdc::Monochrome(bit_depth)),
                1,
                1,
            ),
            Format::YCbCr420(bit_depth @ BitDepth::Depth12) => (
                ProfileIdc::high444pp(ChromaFormatIdc::Chroma420(bit_depth)),
                2,
                2,
            ),
            Format::Rgb8 => (
                ProfileIdc::high444pp(ChromaFormatIdc::Chroma444(BitDepth::Depth8)),
                1,
                1,
            ),
        };
        let vui = match format {
            Format::Rgb8 => Vui::identity_rgb(),
            Format::Mono(_) | Format::YCbCr420(_) => Vui::new(true),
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
            Some(vui),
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
            format,
            idr_pic_id: 0,
            slice_headers: [0, 1].map(|id| SliceHeader::new(id).to_rbsp(&sps, &pps).data),
            scratch: Scratch::default(),
            mbs_width,
            mbs_height,
        };

        let frame_nal_unit = self_.encode_frame(frame)?;
        let nal_units = InitialNalUnits {
            sps: sps_nal_unit,
            pps: pps_nal_unit,
            frame: frame_nal_unit,
        };
        Ok((nal_units, self_))
    }

    /// Encode a frame, converting an input image [`YCbCrImage`] into [`NalUnit`].
    ///
    /// See [`Self::encode_annex_b_into`] for a variant that reuses buffers.
    ///
    /// # Errors
    ///
    /// Returns an error if the image size or format differs from the first
    /// frame or if the image data do not match the declared size.
    pub fn encode(&mut self, y4m_frame: &YCbCrImage<'_>) -> Result<NalUnit> {
        self.encode_frame(Frame::YCbCr(y4m_frame))
    }

    /// Encode an RGB frame into a [`NalUnit`]; see [`Self::new_rgb`].
    ///
    /// See [`Self::encode_rgb_annex_b_into`] for a variant that reuses
    /// buffers.
    ///
    /// # Errors
    ///
    /// Returns an error if the session was not started with an RGB frame,
    /// if the image size differs from the first frame or if the image data do
    /// not match the declared size.
    pub fn encode_rgb(&mut self, image: &RgbImage<'_>) -> Result<NalUnit> {
        self.encode_frame(Frame::Rgb(image))
    }

    /// Encode a frame and append it to `out`, as with
    /// [`NalUnit::write_annex_b`].
    ///
    /// This gives the same bytes as `encode(frame)?.to_annex_b_data()`, but
    /// reuses buffers: the intermediate data are kept in the encoder, and
    /// `out` only grows if it has less than [`Self::max_annex_b_len`] bytes of
    /// spare capacity. After the first frame, encoding into a buffer with
    /// enough capacity (e.g. one that is cleared and reused for every frame)
    /// does not allocate. A caller that must not abort on allocation failure
    /// can obtain the capacity of `out` with [`Vec::try_reserve`].
    ///
    /// # Errors
    ///
    /// Returns an error if the image size or format differs from the first
    /// frame or if the image data do not match the declared size. Then `out`
    /// is left unchanged.
    pub fn encode_annex_b_into(
        &mut self,
        y4m_frame: &YCbCrImage<'_>,
        out: &mut Vec<u8>,
    ) -> Result<()> {
        self.encode_frame_annex_b_into(Frame::YCbCr(y4m_frame), out)
    }

    /// Encode an RGB frame and append it to `out`, as
    /// [`Self::encode_annex_b_into`] does for [`YCbCrImage`]s.
    ///
    /// # Errors
    ///
    /// As for [`Self::encode_rgb`]. Then `out` is left unchanged.
    pub fn encode_rgb_annex_b_into(
        &mut self,
        image: &RgbImage<'_>,
        out: &mut Vec<u8>,
    ) -> Result<()> {
        self.encode_frame_annex_b_into(Frame::Rgb(image), out)
    }

    /// Upper bound of the bytes [`Self::encode_annex_b_into`] appends for one
    /// frame (and of the length of `encode(frame)?.to_annex_b_data()`).
    #[must_use]
    pub fn max_annex_b_len(&self) -> usize {
        let header_len = self.slice_headers.iter().map(Vec::len).max().unwrap_or(0);
        nal_unit::max_nal_len(header_len.strict_add(self.picture_data_len()), true)
    }

    pub(crate) fn encode_frame(&mut self, frame: Frame<'_, '_>) -> Result<NalUnit> {
        let mut rbsp = Vec::new();
        self.encode_rbsp(frame, &mut rbsp)?;
        Ok(NalUnit::new(
            NalRefIdc::One,
            NalUnitType::CodedSliceOfAnIDRPicture,
            RbspData::new(rbsp),
        ))
    }

    pub(crate) fn encode_frame_annex_b_into(
        &mut self,
        frame: Frame<'_, '_>,
        out: &mut Vec<u8>,
    ) -> Result<()> {
        let mut rbsp = core::mem::take(&mut self.scratch.0);
        let result = self.encode_rbsp(frame, &mut rbsp);
        if result.is_ok() {
            nal_unit::write_nal(Self::slice_header_byte(), &rbsp, true, out);
        }
        self.scratch.0 = rbsp;
        result
    }

    fn slice_header_byte() -> u8 {
        nal_unit::nal_header_byte(&NalRefIdc::One, &NalUnitType::CodedSliceOfAnIDRPicture)
    }

    /// Length of the slice data RBSP after the slice header: all macroblocks
    /// plus the final stop bit.
    fn picture_data_len(&self) -> usize {
        // `check_sizes` bounded the dimensions (and verified that the input
        // data, which are about as large, exist). None of this arithmetic can
        // overflow; `strict_*` makes sure of it.
        let num_macroblocks = self.mbs_height.strict_mul(self.mbs_width);
        let samples = num_macroblocks.strict_mul(self.format.macroblock_bytes());
        // `mb_type` of every macroblock but the first (which is part of the
        // slice header), and the final slice stop bit.
        let headers = (num_macroblocks - 1)
            .strict_mul(MacroblockType::I_PCM.as_encoded_macroblock_header().len())
            .strict_add(1);
        samples.strict_add(headers)
    }

    /// Check `frame` and encode it as slice RBSP into `rbsp`, replacing its
    /// contents. On error, `rbsp` is unchanged.
    fn encode_rbsp(&mut self, frame: Frame<'_, '_>, rbsp: &mut Vec<u8>) -> Result<()> {
        // The sequence parameter set fixes size, chroma format and bit depth
        // (H.264 7.4.2.1.1) for all pictures.
        if (frame.width(), frame.height(), frame.format()) != (self.width, self.height, self.format)
        {
            return Err(Error::DataShapeProblem {
                msg: "frame size or format differs from the first frame",
                #[cfg(feature = "backtrace")]
                backtrace: Backtrace::capture(),
            });
        }
        frame.check_sizes()?;

        rbsp.clear();
        let slice_header = &self.slice_headers[usize::from(self.idr_pic_id == 1)];
        let picture_data_len = self.picture_data_len();
        rbsp.reserve(slice_header.len().strict_add(picture_data_len));
        rbsp.extend_from_slice(slice_header);

        for mbs_row in 0..self.mbs_height {
            for mbs_col in 0..self.mbs_width {
                // todo: look at mb_skip_flag and mb_skip_run for luma only images.
                macroblock(mbs_row, mbs_col, rbsp, frame);
            }
        }
        rbsp.push(0x80); // slice stop bit

        debug_assert_eq!(rbsp.len(), slice_header.len() + picture_data_len);

        self.idr_pic_id ^= 1;
        Ok(())
    }
}
