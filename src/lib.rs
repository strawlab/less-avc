// Copyright 2022-2023 Andrew D. Straw.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT
// or http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! less Advanced Video Coding (H.264) encoding library
//!
//! This module contains a pure Rust implementation of an H.264 encoder. It is
//! simple ("less advanced"), and uses a small subset of the encoder features in
//! the H.264 specification. It was inspired by Ben Mesander's [World's Smallest
//! H.264
//! Encoder](https://www.cardinalpeak.com/blog/worlds-smallest-h-264-encoder).
//! In the present implementation, all data is encoded as a lossless PCM frame.
//! (Future updates could include other encoding possibilities.) Bit depths of 8
//! and 12 in monochrome and YCbCr colorspaces are supported. Tests ensure that
//! data is losslessly encoded.
#![no_std]

// Non-test code only uses `core` and `alloc` (plus `std` behind the "std"
// feature), so the no_std build is checked even when "std" is enabled. Tests
// get the full `std` macros.
#[cfg(test)]
#[macro_use]
extern crate std;
#[cfg(all(feature = "std", not(test)))]
extern crate std;

extern crate alloc;
use alloc::{vec, vec::Vec};

#[cfg(feature = "backtrace")]
use std::backtrace::Backtrace;

use bitvec::prelude::{BitVec, Msb0};

mod golomb;
use golomb::BitVecGolomb;

pub mod ycbcr_image;
use ycbcr_image::{DataPlane, Planes, YCbCrImage};

pub mod rgb_image;
use rgb_image::RgbImage;

pub mod nal_unit;
use nal_unit::{InitialNalUnits, NalRefIdc, NalUnit, NalUnitType};

pub mod sei;

#[cfg(feature = "std")]
mod writer;
#[cfg(feature = "std")]
pub use writer::H264Writer;

mod encoder;
pub use encoder::LessEncoder;

// Error type ----------------------

/// An H.264 encoding error.
#[derive(Debug)]
pub enum Error {
    /// The image data are inconsistent with the declared size or format.
    DataShapeProblem {
        /// Description of the problem.
        msg: &'static str,
        /// Where the error was created.
        #[cfg(feature = "backtrace")]
        backtrace: Backtrace,
    },
    /// The pixel format is not supported.
    UnsupportedFormat {
        /// Where the error was created.
        #[cfg(feature = "backtrace")]
        backtrace: Backtrace,
    },
    /// The image size cannot be encoded: an odd height for color images, or
    /// a width or height above [`LessEncoder::MAX_DIMENSION`].
    UnsupportedImageSize {
        /// Where the error was created.
        #[cfg(feature = "backtrace")]
        backtrace: Backtrace,
    },
    /// A previous write to the sink of an `H264Writer` failed, so the
    /// writer cannot be used further.
    InconsistentState {
        /// Where the error was created.
        #[cfg(feature = "backtrace")]
        backtrace: Backtrace,
    },
    /// Writing the encoded data failed.
    #[cfg(feature = "std")]
    IoError {
        /// The underlying I/O error.
        source: std::io::Error,
        /// Where the error was created.
        #[cfg(feature = "backtrace")]
        backtrace: Backtrace,
    },
}
type Result<T> = core::result::Result<T, Error>;

#[cfg(feature = "std")]
impl From<std::io::Error> for Error {
    fn from(source: std::io::Error) -> Self {
        Error::IoError {
            source,
            #[cfg(feature = "backtrace")]
            backtrace: Backtrace::capture(),
        }
    }
}

impl core::error::Error for Error {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            #[cfg(feature = "std")]
            Error::IoError {
                source,
                #[cfg(feature = "backtrace")]
                    backtrace: _,
            } => Some(source),
            _ => None,
        }
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::DataShapeProblem {
                msg,
                #[cfg(feature = "backtrace")]
                    backtrace: _,
            } => {
                write!(f, "Image data shape is problematic: {msg}")
            }
            Error::UnsupportedFormat {
                #[cfg(feature = "backtrace")]
                    backtrace: _,
            } => {
                write!(f, "unsupported format")
            }
            Error::UnsupportedImageSize {
                #[cfg(feature = "backtrace")]
                    backtrace: _,
            } => {
                write!(f, "unsupported image size: odd color height or too large")
            }
            Error::InconsistentState {
                #[cfg(feature = "backtrace")]
                    backtrace: _,
            } => {
                write!(
                    f,
                    "a previous write failed; the writer cannot be used further"
                )
            }
            #[cfg(feature = "std")]
            Error::IoError {
                source,
                #[cfg(feature = "backtrace")]
                    backtrace: _,
            } => {
                write!(f, "IO error: {source}")
            }
        }
    }
}

// Utility functions -------------------

/// Lossless conversion from `u32` to `usize`.
#[inline]
#[expect(
    clippy::as_conversions,
    reason = "lossless because usize has at least 32 bits, which is asserted at compile time"
)]
const fn to_usize(x: u32) -> usize {
    const {
        assert!(
            usize::BITS >= 32,
            "less-avc requires at least 32-bit pointers"
        );
    }
    x as usize
}

// H.264 definitions ------------------

#[derive(Debug, PartialEq, Eq)]
#[expect(
    dead_code,
    reason = "complete table of `video_format` values (Table E-2); only `Unspecified` is used so far"
)]
#[expect(
    clippy::upper_case_acronyms,
    reason = "names follow the H.264 specification"
)]
enum VideoFormat {
    Component,
    PAL,
    NTSC,
    SECAM,
    MAC,
    Unspecified,
    Reserved,
}

#[derive(Debug, PartialEq, Eq)]
struct Vui {
    /// Whether intensity range in encoded signal uses full luma/chroma range.
    ///
    /// If false, the signal is "studio swing".
    full_range: bool,
    video_format: VideoFormat,
    colour_description: Option<ColourDescription>,
}

/// `colour_primaries` (H.264 Table E-3). Only the values written by this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColourPrimaries {
    Unspecified,
}

/// `transfer_characteristics` (H.264 Table E-4). Only the values written by
/// this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransferCharacteristics {
    Unspecified,
}

/// `matrix_coefficients` (H.264 Table E-5). Only the values written by this
/// crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MatrixCoefficients {
    /// "GBR": the luma plane holds G, Cb holds B and Cr holds R, without
    /// conversion. Allowed only for 4:4:4 with equal luma and chroma bit
    /// depths (H.264 E.2.1).
    Identity,
}

#[derive(Debug, PartialEq, Eq)]
struct ColourDescription {
    colour_primaries: ColourPrimaries,
    transfer_characteristics: TransferCharacteristics,
    matrix_coefficients: MatrixCoefficients,
}

impl ColourDescription {
    /// Values as written by x264 for lossless RGB: RGB stored unconverted,
    /// with primaries and transfer function unknown to the encoder.
    fn identity_rgb() -> Self {
        Self {
            colour_primaries: ColourPrimaries::Unspecified,
            transfer_characteristics: TransferCharacteristics::Unspecified,
            matrix_coefficients: MatrixCoefficients::Identity,
        }
    }

    fn append_to_rbsp(&self, bv: &mut BitVec<u8, Msb0>) {
        let colour_primaries: u8 = match self.colour_primaries {
            ColourPrimaries::Unspecified => 2,
        };
        let transfer_characteristics: u8 = match self.transfer_characteristics {
            TransferCharacteristics::Unspecified => 2,
        };
        let matrix_coefficients: u8 = match self.matrix_coefficients {
            MatrixCoefficients::Identity => 0,
        };
        for value in [
            colour_primaries,
            transfer_characteristics,
            matrix_coefficients,
        ] {
            bv.extend_from_raw_slice(&[value]);
        }
    }
}

impl Vui {
    fn new(full_range: bool) -> Self {
        Self {
            full_range,
            video_format: VideoFormat::Unspecified,
            colour_description: None,
        }
    }

    /// For RGB stored as 4:4:4 with the identity matrix. Full range is
    /// essential: with limited range, decoders would rescale the values.
    fn identity_rgb() -> Self {
        Self {
            full_range: true,
            video_format: VideoFormat::Unspecified,
            colour_description: Some(ColourDescription::identity_rgb()),
        }
    }

    fn append_to_rbsp(&self, bv: &mut BitVec<u8, Msb0>) {
        // vui_parameters( )
        // Annex E

        // aspect_ratio_info_present_flag 0
        bv.push(false);

        // overscan_info_present_flag 0
        bv.push(false);

        // video_signal_type_present_flag 1
        bv.push(true);

        // video_format
        let video_format_arr = match &self.video_format {
            VideoFormat::Component => [false, false, false],
            VideoFormat::PAL => [false, false, true],
            VideoFormat::NTSC => [false, true, false],
            VideoFormat::SECAM => [false, true, true],
            VideoFormat::MAC => [true, false, false],
            VideoFormat::Unspecified => [true, false, true],
            VideoFormat::Reserved => [true, true, true],
        };
        bv.extend(video_format_arr);

        // video_full_range_flag
        bv.push(self.full_range);

        // colour_description_present_flag
        if let Some(colour_description) = &self.colour_description {
            bv.push(true);
            colour_description.append_to_rbsp(bv);
        } else {
            bv.push(false);
        }

        // chroma_loc_info_present_flag 0
        bv.push(false);

        // timing_info_present_flag 0
        bv.push(false);

        // nal_hrd_parameters_present_flag 0
        bv.push(false);

        // vcl_hrd_parameters_present_flag 0
        bv.push(false);

        // pic_struct_present_flag 0
        bv.push(false);

        // bitstream_restriction_flag 0
        bv.push(false);
    }
}

/// The dynamic range of the data, stored as number of bits.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum BitDepth {
    /// 8 bit data
    Depth8,
    /// 12 bit data
    Depth12,
}

impl BitDepth {
    /// Return the number of bits
    #[must_use]
    pub fn num_bits(&self) -> u8 {
        match self {
            Self::Depth8 => 8,
            Self::Depth12 => 12,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ProfileIdc {
    Bare(u8),
    Extra((u8, ChromaFormatIdc)),
}

impl ProfileIdc {
    fn baseline() -> Self {
        Self::Bare(66)
    }
    fn high(chroma_format: ChromaFormatIdc) -> Self {
        Self::Extra((100, chroma_format))
    }
    fn high444pp(chroma_format: ChromaFormatIdc) -> Self {
        Self::Extra((244, chroma_format))
    }
    fn profile_idc_byte(&self) -> u8 {
        match self {
            Self::Bare(value) | Self::Extra((value, _)) => *value,
        }
    }
    fn append_to_rbsp(&self, bv: &mut BitVec<u8, Msb0>) {
        match self {
            Self::Bare(_) => {}
            Self::Extra((_, chroma_format_idc)) => {
                let chroma_format_idc_value = chroma_format_idc.value();
                bv.extend_exp_golomb(chroma_format_idc_value);
                if chroma_format_idc_value == 3 {
                    // separate_colour_plane_flag 0
                    bv.push(false);
                }
                let bit_depth = match chroma_format_idc {
                    ChromaFormatIdc::Monochrome(bit_depth)
                    | ChromaFormatIdc::Chroma420(bit_depth)
                    | ChromaFormatIdc::Chroma444(bit_depth) => bit_depth,
                };

                let bit_depth_luma_minus8 = bit_depth.num_bits() - 8;
                let bit_depth_chroma_minus8 = bit_depth.num_bits() - 8;
                bv.extend_exp_golomb(bit_depth_luma_minus8.into());
                bv.extend_exp_golomb(bit_depth_chroma_minus8.into());

                // qpprime_y_zero_transform_bypass_flag 0
                bv.push(false);
                // seq_scaling_matrix_present_flag 0
                bv.push(false);
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ChromaFormatIdc {
    Monochrome(BitDepth),
    // Theoretically, luma and chroma could have different bit depths, but
    // ffmpeg does not support this and thus it is difficult to test.
    Chroma420(BitDepth),
    /// 4:4:4 without separate colour planes.
    Chroma444(BitDepth),
}

impl ChromaFormatIdc {
    fn value(&self) -> u32 {
        match self {
            Self::Monochrome(_) => 0,
            Self::Chroma420(_) => 1,
            Self::Chroma444(_) => 3,
        }
    }
}

/// Sequence parameter set
#[derive(Debug, PartialEq, Eq)]
struct Sps {
    profile_idc: ProfileIdc,
    pic_width_in_mbs_minus1: u32,
    pic_height_in_map_units_minus1: u32,
    frame_cropping: Option<[u32; 4]>,
    log2_max_frame_num_minus4: u32,
    pic_order_cnt_type: u32,
    log2_max_pic_order_cnt_lsb_minus4: u32,
    vui: Option<Vui>,
    // Future: expand with ability to set more parameters.
}

/// `level_idc` and `MaxFS` (maximum frame size in macroblocks) of each level,
/// from H.264 Table A-1, in increasing order. Level 1b is omitted.
const LEVEL_MAX_FS: [(u8, u64); 19] = [
    (10, 99),
    (11, 396),
    (12, 396),
    (13, 396),
    (20, 396),
    (21, 792),
    (22, 1_620),
    (30, 1_620),
    (31, 3_600),
    (32, 5_120),
    (40, 8_192),
    (41, 8_192),
    (42, 8_704),
    (50, 22_080),
    (51, 36_864),
    (52, 36_864),
    (60, 139_264),
    (61, 139_264),
    (62, 139_264),
];

impl Sps {
    /// The lowest level whose frame size limits fit this picture: at most
    /// `MaxFS` macroblocks, and width and height each at most `sqrt(8 * MaxFS)`
    /// macroblocks (A.3.1 items f and g). Larger pictures get the highest
    /// level, 6.2, which they exceed.
    ///
    /// Frame rate and bit rate limits are not considered: the frame rate is
    /// not known, and PCM coding exceeds every level's `MaxBR` anyway.
    fn level_idc(&self) -> u8 {
        let width = u64::from(self.pic_width_in_mbs_minus1) + 1;
        let height = u64::from(self.pic_height_in_map_units_minus1) + 1;
        LEVEL_MAX_FS
            .iter()
            .find(|&&(_, max_fs)| {
                width * height <= max_fs
                    && width * width <= 8 * max_fs
                    && height * height <= 8 * max_fs
            })
            .map_or(62, |&(level_idc, _)| level_idc)
    }

    fn new(
        profile_idc: ProfileIdc,
        pic_width_in_mbs_minus1: u32,
        pic_height_in_map_units_minus1: u32,
        frame_cropping: Option<[u32; 4]>,
        vui: Option<Vui>,
    ) -> Self {
        Self {
            profile_idc,
            pic_width_in_mbs_minus1,
            pic_height_in_map_units_minus1,
            frame_cropping,
            log2_max_frame_num_minus4: 0,
            pic_order_cnt_type: 0,
            log2_max_pic_order_cnt_lsb_minus4: 0,
            vui,
        }
    }

    fn log2_max_frame_num(&self) -> u32 {
        self.log2_max_frame_num_minus4 + 4
    }

    fn log2_max_pic_order_cnt_lsb(&self) -> u32 {
        self.log2_max_pic_order_cnt_lsb_minus4 + 4
    }
    fn to_rbsp(&self) -> RbspData {
        // Payload
        // profile_idc
        let profile_idc = self.profile_idc.profile_idc_byte();

        // constraint_set0_flag = 0
        // constraint_set1_flag = 0
        // constraint_set2_flag = 0
        // constraint_set3_flag = 0
        // constraint_set4_flag = 0
        // constraint_set5_flag = 0
        // reserved_zero_2bits = 0
        let reserved = 0x00;

        let level_idc = self.level_idc();

        let start = vec![profile_idc, reserved, level_idc];
        let mut bv: BitVec<u8, Msb0> = BitVec::from_vec(start);

        // seq_parameter_set_id = 0
        bv.extend_exp_golomb(0);

        // chroma_format_idc etc if in the correct `profile_idc`.
        self.profile_idc.append_to_rbsp(&mut bv);

        bv.extend_exp_golomb(self.log2_max_frame_num_minus4);

        // pic_order_cnt_type
        bv.extend_exp_golomb(self.pic_order_cnt_type);

        // log2_max_pic_order_cnt_lsb_minus4
        bv.extend_exp_golomb(self.log2_max_pic_order_cnt_lsb_minus4);

        // max_num_ref_frames
        bv.extend_exp_golomb(0);

        // gaps_in_frame_num_value_allowed_flag = 0
        bv.push(false);

        // pic_width_in_mbs_minus1
        bv.extend_exp_golomb(self.pic_width_in_mbs_minus1);

        // pic_height_in_map_units_minus1
        bv.extend_exp_golomb(self.pic_height_in_map_units_minus1);

        // frame_mbs_only_flag = 1
        bv.push(true);

        // direct_8x8_inference_flag = 0
        bv.push(false);

        if let Some(lrtb) = &self.frame_cropping {
            // frame_cropping_flag = 1
            bv.push(true);
            for frame_crop_offset in lrtb {
                bv.extend_exp_golomb(*frame_crop_offset);
            }
        } else {
            // frame_cropping_flag = 0
            bv.push(false);
        }

        match &self.vui {
            None => {
                // vui_prameters_present_flag = 0
                bv.push(false);
            }
            Some(vui) => {
                bv.push(true);
                vui.append_to_rbsp(&mut bv);
            }
        }

        // rbsp_stop_one_bit = 1
        bv.push(true);

        RbspData::new(bv.into_vec())
    }
}

/// Picture parameter set
#[derive(Debug, PartialEq, Eq)]
struct Pps {
    pic_parameter_set_id: u32,
    // In the future: expand with ability to set some parameters.
}

impl Pps {
    fn new(pic_parameter_set_id: u32) -> Self {
        Self {
            pic_parameter_set_id,
        }
    }

    fn to_rbsp(&self) -> RbspData {
        // Payload

        let mut bv: BitVec<u8, Msb0> = BitVec::with_capacity(20 * 8); // 20 bytes should be enough

        bv.extend_exp_golomb(self.pic_parameter_set_id);

        // seq_parameter_set_id = 0
        bv.extend_exp_golomb(0);

        // entropy_coding_mode_flag = 0
        bv.push(false);

        // bottom_field_pic_order_in_frame_present_flag = 0
        bv.push(false);

        // num_slice_groups_minus1 = 0
        bv.extend_exp_golomb(0);

        // num_ref_idx_l0_default_active_minus1 = 0
        bv.extend_exp_golomb(0);

        // num_ref_idx_l1_default_active_minus1 = 0
        bv.extend_exp_golomb(0);

        // weighted_pred_flag = 0
        bv.push(false);

        // weighted_bipred_idc = 0
        bv.push(false);
        bv.push(false);

        // pic_init_qp_minus26 = 0
        bv.extend_signed_exp_golomb(0);

        // pic_init_qs_minus26 = 0
        bv.extend_signed_exp_golomb(0);

        // chroma_qp_index_offset
        bv.extend_signed_exp_golomb(0);

        // deblocking_filter_control_present_flag = 0
        bv.push(false);

        // constrained_intra_pred_flag = 0
        bv.push(false);

        // redundant_pic_cnt_present_flag = 0
        bv.push(false);

        // rbsp_trailing_bits( )
        bv.push(true);

        RbspData::new(bv.into_vec())
    }
}

struct SliceHeader {
    /// Distinguishes consecutive IDR pictures (H.264 7.4.3).
    idr_pic_id: u32,
}

impl SliceHeader {
    fn new(idr_pic_id: u32) -> Self {
        Self { idr_pic_id }
    }

    fn to_rbsp(&self, sps: &Sps, pps: &Pps) -> RbspData {
        // We are `slice_layer_without_partitioning_rbsp` because we have
        // nal_unit_type 5 (NalUnitType::CodedSliceOfAnIDRPicture). Also
        // `IdrPicFlag` is 1 for the same reason.

        // Payload

        let mut bv: BitVec<u8, Msb0> = BitVec::with_capacity(20 * 8); // 20 bytes should be enough for slice header

        // first_mb_in_slice = 0
        bv.extend_exp_golomb(0);

        // slice_type = 7 (I)
        bv.extend_exp_golomb(7);

        bv.extend_exp_golomb(pps.pic_parameter_set_id);

        // colour_plane: None,

        // frame_num = 0
        let n_bits = sps.log2_max_frame_num();
        for _ in 0..n_bits {
            bv.push(false);
        }

        bv.extend_exp_golomb(self.idr_pic_id);

        if sps.pic_order_cnt_type == 0 {
            // pic_order_cnt_lsb = 0
            let n_bits = sps.log2_max_pic_order_cnt_lsb();
            for _ in 0..n_bits {
                bv.push(false);
            }
        } else {
            unreachable!("only pic_order_cnt_type 0 is implemented");
        }

        // dec_ref_pic_marking
        //   no_output_of_prior_pics_flag u(1)
        bv.push(true);

        //   long_term_reference_flag u(1)
        bv.push(false);

        // slice_qp_delta = 0
        bv.extend_signed_exp_golomb(0);

        // For the first macroblock, the macroblock type (mb_type) is read without
        // aligning to a byte boundary. This would explain why we must put this here
        // rather than in the first macroblock.
        bv.extend_exp_golomb(MacroblockType::I_PCM.mb_type());

        RbspData::new(bv.into_vec())
    }
}

#[expect(
    non_camel_case_types,
    reason = "names follow the H.264 specification (Table 7-11)"
)]
enum MacroblockType {
    // I_NxN,
    I_PCM,
}

impl MacroblockType {
    #[inline]
    fn mb_type(&self) -> u32 {
        match self {
            // Self::I_NxN => 0,
            Self::I_PCM => 25,
        }
    }
    /// This is an opimization to compile time.
    #[inline]
    const fn as_encoded_macroblock_header(&self) -> &'static [u8] {
        match self {
            Self::I_PCM => &[0x0D, 0x00],
        }
    }
}

#[test]
fn test_macroblock_header() {
    {
        let typ = &MacroblockType::I_PCM;
        let mut bv: BitVec<u8, Msb0> = BitVec::new();
        bv.extend_exp_golomb(typ.mb_type());
        let macroblock_header_dynamic = bv.as_raw_slice();
        dbg!(macroblock_header_dynamic);
        let macroblock_header_static = typ.as_encoded_macroblock_header();
        assert_eq!(macroblock_header_static, macroblock_header_dynamic);
    }
}

/// Append one `block` x `block` sample block of `plane` to `dest`.
///
/// `width` and `height` are the visible size of the plane in samples. Samples
/// beyond them (which the SPS crops away) are filled by replicating the last
/// visible column and row, so only the visible image is read from `plane`.
///
/// `BLOCK` and `TWELVE_BIT` are const parameters so that the copies of whole
/// rows, by far the most common case, have a constant length.
#[inline]
fn copy_block<const BLOCK: usize, const TWELVE_BIT: bool>(
    plane: &DataPlane<'_>,
    (width, height): (usize, usize),
    (mbs_row, mbs_col): (usize, usize),
    dest: &mut Vec<u8>,
) {
    debug_assert_eq!(TWELVE_BIT, plane.bit_depth == BitDepth::Depth12);
    // For 12 bits, two samples are packed into three bytes. `x0`, `BLOCK` and
    // the visible width are all even, so whole sample pairs are copied.
    let to_bytes = |samples: usize| {
        if TWELVE_BIT { samples * 3 / 2 } else { samples }
    };
    let block = BLOCK;
    let x0 = mbs_col * block;
    let y0 = mbs_row * block;
    debug_assert!(
        x0 < width && y0 < height,
        "block starts in the visible image"
    );
    let visible_cols = (width - x0).min(block);
    let visible_rows = (height - y0).min(block);
    let start_x = to_bytes(x0);
    let copy_len = to_bytes(visible_cols);
    let rows = (y0..y0 + visible_rows).map(|y| {
        let row_start = y * plane.stride + start_x;
        &plane.data[row_start..row_start + copy_len]
    });
    if visible_cols == block {
        let block_row_bytes = to_bytes(BLOCK);
        for y in y0..y0 + visible_rows {
            let row_start = y * plane.stride + start_x;
            dest.extend_from_slice(&plane.data[row_start..row_start + block_row_bytes]);
        }
    } else {
        for src in rows {
            dest.extend_from_slice(src);
            extend_with_last_sample(dest, src, plane.bit_depth, block - visible_cols);
        }
    }
    // Bottom padding: repeat the last (already right-padded) row.
    let block_row_bytes = to_bytes(block);
    for _ in visible_rows..block {
        dest.extend_from_within(dest.len() - block_row_bytes..);
    }
}

/// Append `count` copies of the last sample in `row` to `dest`.
fn extend_with_last_sample(dest: &mut Vec<u8>, row: &[u8], bit_depth: BitDepth, count: usize) {
    match bit_depth {
        BitDepth::Depth8 => {
            let last = *row.last().expect("visible row is not empty");
            dest.extend(core::iter::repeat_n(last, count));
        }
        BitDepth::Depth12 => {
            // A group [b0, b1, b2] holds the samples b0:b1_hi and b1_lo:b2.
            // Pack the second (last) sample twice.
            let [_, b1, b2] = *row
                .as_chunks::<3>()
                .0
                .last()
                .expect("visible row is not empty");
            let hi = b1 & 0x0F;
            let pair = [(hi << 4) | (b2 >> 4), (b2 << 4) | hi, b2];
            for _ in 0..count / 2 {
                dest.extend_from_slice(&pair);
            }
        }
    }
}

/// The pixel format of an encoding session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    /// Luma only (4:0:0).
    Mono(BitDepth),
    /// YCbCr 4:2:0.
    YCbCr420(BitDepth),
    /// 8 bit RGB, coded as 4:4:4 with the identity matrix.
    Rgb8,
}

impl Format {
    /// Bytes of PCM sample data in one macroblock.
    fn macroblock_bytes(self) -> usize {
        match self {
            Self::Mono(BitDepth::Depth8) => 256,
            Self::Mono(BitDepth::Depth12) | Self::YCbCr420(BitDepth::Depth8) => 384,
            Self::YCbCr420(BitDepth::Depth12) => 576,
            Self::Rgb8 => 3 * 256,
        }
    }
}

/// An input frame of any supported kind.
#[derive(Debug, Clone, Copy)]
enum Frame<'f, 'a> {
    YCbCr(&'f YCbCrImage<'a>),
    Rgb(&'f RgbImage<'a>),
}

impl Frame<'_, '_> {
    fn width(self) -> u32 {
        match self {
            Self::YCbCr(image) => image.width,
            Self::Rgb(image) => image.width,
        }
    }

    fn height(self) -> u32 {
        match self {
            Self::YCbCr(image) => image.height,
            Self::Rgb(image) => image.height,
        }
    }

    fn format(self) -> Format {
        match self {
            Self::YCbCr(image) => match image.planes {
                Planes::Mono(_) => Format::Mono(image.luma_bit_depth()),
                Planes::YCbCr(_) => Format::YCbCr420(image.luma_bit_depth()),
            },
            Self::Rgb(_) => Format::Rgb8,
        }
    }

    fn check_sizes(self) -> Result<()> {
        match self {
            Self::YCbCr(image) => image.check_sizes(),
            Self::Rgb(image) => image.check_sizes(),
        }
    }
}

/// Append macroblock (`mbs_row`, `mbs_col`) of `frame` to `dest` as `I_PCM`.
#[inline]
fn macroblock(mbs_row: usize, mbs_col: usize, dest: &mut Vec<u8>, frame: Frame<'_, '_>) {
    if !(mbs_row == 0 && mbs_col == 0) {
        dest.extend_from_slice(MacroblockType::I_PCM.as_encoded_macroblock_header());
    }

    let luma_size = (to_usize(frame.width()), to_usize(frame.height()));
    let position = (mbs_row, mbs_col);

    let y4m_frame = match frame {
        Frame::YCbCr(y4m_frame) => y4m_frame,
        Frame::Rgb(image) => {
            copy_rgb_macroblock(image, luma_size, position, dest);
            return;
        }
    };

    match &y4m_frame.planes {
        Planes::Mono(y_plane) | Planes::YCbCr((y_plane, _, _)) => match y_plane.bit_depth {
            BitDepth::Depth8 => {
                copy_block::<16, false>(y_plane, luma_size, position, dest);
            }
            BitDepth::Depth12 => {
                copy_block::<16, true>(y_plane, luma_size, position, dest);
            }
        },
    }

    if let Planes::YCbCr((_, u_plane, v_plane)) = &y4m_frame.planes {
        let chroma_size = (luma_size.0 / 2, luma_size.1 / 2);
        match u_plane.bit_depth {
            BitDepth::Depth8 => {
                copy_block::<8, false>(u_plane, chroma_size, position, dest);
                copy_block::<8, false>(v_plane, chroma_size, position, dest);
            }
            BitDepth::Depth12 => {
                copy_block::<8, true>(u_plane, chroma_size, position, dest);
                copy_block::<8, true>(v_plane, chroma_size, position, dest);
            }
        }
    }
}

/// Append one 16 x 16 macroblock of an interleaved RGB image to `dest` as
/// three blocks: G, then B, then R, since with the identity matrix (H.264
/// Table E-5) luma holds G, Cb holds B and Cr holds R. As in [`copy_block`],
/// the last visible column and row are replicated into the padding.
#[inline]
fn copy_rgb_macroblock(
    image: &RgbImage<'_>,
    (width, height): (usize, usize),
    (mbs_row, mbs_col): (usize, usize),
    dest: &mut Vec<u8>,
) {
    const BLOCK: usize = 16;
    let x0 = mbs_col * BLOCK;
    let y0 = mbs_row * BLOCK;
    debug_assert!(
        x0 < width && y0 < height,
        "block starts in the visible image"
    );
    let visible_cols = (width - x0).min(BLOCK);
    let visible_rows = (height - y0).min(BLOCK);

    // De-interleave in one pass over the input.
    let mut green = [[0u8; BLOCK]; BLOCK];
    let mut blue = [[0u8; BLOCK]; BLOCK];
    let mut red = [[0u8; BLOCK]; BLOCK];
    for row in 0..visible_rows {
        let row_start = (y0 + row) * image.stride + 3 * x0;
        let (pixels, _) = image.data[row_start..row_start + 3 * visible_cols].as_chunks::<3>();
        if let Ok(pixels) = <&[[u8; 3]; BLOCK]>::try_from(pixels) {
            // Interior block: fixed size, so this vectorizes.
            for (col, &[r, g, b]) in pixels.iter().enumerate() {
                (red[row][col], green[row][col], blue[row][col]) = (r, g, b);
            }
        } else {
            for col in 0..BLOCK {
                let [r, g, b] = pixels[col.min(visible_cols - 1)];
                (red[row][col], green[row][col], blue[row][col]) = (r, g, b);
            }
        }
    }
    for plane in [&mut green, &mut blue, &mut red] {
        for row in visible_rows..BLOCK {
            plane[row] = plane[visible_rows - 1];
        }
        dest.extend_from_slice(plane.as_flattened());
    }
}

/// A reusable byte buffer whose `Debug` output shows only its size.
#[derive(Default)]
pub(crate) struct Scratch(pub(crate) Vec<u8>);

impl core::fmt::Debug for Scratch {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Scratch")
            .field("len", &self.0.len())
            .field("capacity", &self.0.capacity())
            .finish()
    }
}

/// Raw byte sequence payload (RBSP) data.
///
/// This is merely a newtype to indicate the type of data help within the
/// `Vec<u8>`.
#[derive(Clone, Debug)]
pub struct RbspData {
    /// Raw byte sequence payload (RBSP) data.
    pub data: Vec<u8>,
}

impl RbspData {
    fn new(data: Vec<u8>) -> Self {
        Self { data }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nal_unit::append_ebsp;

    // Data from https://www.cardinalpeak.com/blog/worlds-smallest-h-264-encoder
    const HELLO_SPS: &[u8] = &[
        0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x0a, 0xf8, 0x41, 0xa2,
    ];
    const HELLO_PPS: &[u8] = &[0x00, 0x00, 0x00, 0x01, 0x68, 0xce, 0x38, 0x80];
    // Original slice header data had a bug in that it is not spec compliant.
    // Here I have fixed it.
    const FIXED_HELLO_SLICE_HEADER: &[u8] = &[0, 0, 0, 1, 37, 136, 132, 40, 104];
    // And here is the original slice header.
    const _HELLO_SLICE_HEADER: &[u8] = &[0x00, 0x00, 0x00, 0x01, 0x05, 0x88, 0x84, 0x21, 0xa0];
    const HELLO_MACROBLOCK_HEADER: &[u8] = &[0x0d, 0x00];

    use h264_reader::{
        Context,
        nal::{Nal, RefNal, pps::PicParameterSet, sps::SeqParameterSet},
        rbsp::BitReader,
    };

    #[test]
    fn test_encode() {
        use core::ops::Deref;
        use h264_reader::rbsp::decode_nal;

        let nal_with_escape = &b"\x67\x64\x00\x0A\xAC\x72\x84\x44\x26\x84\x00\x00\x03\x00\x04\x00\x00\x03\x00\xCA\x3C\x48\x96\x11\x80"[..];
        let rbsp = &b"\x64\x00\x0a\xac\x72\x84\x44\x26\x84\x00\x00\x00\x04\x00\x00\x00\xca\x3c\x48\x96\x11\x80"[..];

        // `decode_nal` consumes the first byte as the NAL header
        assert_eq!(decode_nal(nal_with_escape).unwrap().deref(), rbsp);

        let mut nal2 = Vec::new();
        append_ebsp(rbsp, &mut nal2);
        nal2.insert(0, 0); // `decode_nal` needs first byte

        assert_eq!(decode_nal(&nal2).unwrap().deref(), rbsp);
    }

    #[test]
    fn test_sps() {
        let width = 128u32;
        let height = 96u32;

        let pic_width_in_mbs_minus1 = width.div_ceil(16) - 1;
        let pic_height_in_map_units_minus1 = height.div_ceil(16) - 1;

        let payload = Sps::new(
            ProfileIdc::baseline(),
            pic_width_in_mbs_minus1,
            pic_height_in_map_units_minus1,
            None,
            None,
        )
        .to_rbsp();
        let encoded = NalUnit::new(
            NalRefIdc::Three,
            NalUnitType::SequenceParameterSet,
            payload.clone(),
        )
        .to_annex_b_data();
        assert_eq!(&encoded, HELLO_SPS);

        let sps = SeqParameterSet::from_bits(BitReader::new(&payload.data[..])).unwrap();
        let sps2 = RefNal::new(&encoded[4..], &[], true);
        let sps2 = SeqParameterSet::from_bits(sps2.rbsp_bits()).unwrap();
        assert_eq!(format!("{sps:?}"), format!("{sps2:?}")); // compare debug representations

        assert_eq!(sps.pic_width_in_mbs_minus1, pic_width_in_mbs_minus1);
        assert_eq!(
            sps.pic_height_in_map_units_minus1,
            pic_height_in_map_units_minus1
        );
    }

    #[test]
    fn test_pps() {
        let payload = Pps::new(0).to_rbsp();
        let encoded = NalUnit::new(
            NalRefIdc::Three,
            NalUnitType::PictureParameterSet,
            payload.clone(),
        )
        .to_annex_b_data();

        assert_eq!(&encoded, HELLO_PPS);

        let sps = SeqParameterSet::from_bits(BitReader::new(&HELLO_SPS[5..])).unwrap();

        let mut ctx = Context::default();
        ctx.put_seq_param_set(sps);
        let _pps = PicParameterSet::from_bits(&ctx, BitReader::new(&payload.data[..])).unwrap();
    }

    fn dbg_hex(vals: &[u8]) -> &[u8] {
        println!();
        for v in vals {
            println!("{v:03} 0b{v:08b} 0x{v:02x}");
        }
        println!();
        vals
    }

    #[test]
    fn test_slice_header() {
        let sps = Sps::new(ProfileIdc::baseline(), 5, 5, None, None);
        let pps = Pps::new(0);
        let payload = SliceHeader::new(0).to_rbsp(&sps, &pps);

        let sps = SeqParameterSet::from_bits(BitReader::new(&HELLO_SPS[5..])).unwrap();
        let mut ctx = Context::default();
        ctx.put_seq_param_set(sps);
        let pps = PicParameterSet::from_bits(&ctx, BitReader::new(&HELLO_PPS[5..])).unwrap();
        ctx.put_pic_param_set(pps);

        let encoded = NalUnit::new(
            NalRefIdc::One,
            NalUnitType::CodedSliceOfAnIDRPicture,
            payload,
        )
        .to_annex_b_data();

        let hello_slice_header = {
            let nal = RefNal::new(&FIXED_HELLO_SLICE_HEADER[4..], &[], true);
            h264_reader::nal::slice::SliceHeader::from_bits(
                &ctx,
                &mut nal.rbsp_bits(),
                nal.header().unwrap(),
                None,
            )
            .unwrap()
            .0
        };

        let nal = RefNal::new(&encoded[4..], &[], true);
        let slice_header = h264_reader::nal::slice::SliceHeader::from_bits(
            &ctx,
            &mut nal.rbsp_bits(),
            nal.header().unwrap(),
            None,
        )
        .unwrap()
        .0;

        assert_eq!(
            format!("{hello_slice_header:?}"),
            format!("{slice_header:?}")
        );
        assert_eq!(dbg_hex(&encoded), dbg_hex(FIXED_HELLO_SLICE_HEADER));
    }

    #[test]
    fn test_macroblock() {
        let mut bv: BitVec<u8, Msb0> = BitVec::new();
        bv.extend_exp_golomb(MacroblockType::I_PCM.mb_type());
        let macroblock_header = bv.as_raw_slice();

        assert_eq!(macroblock_header, HELLO_MACROBLOCK_HEADER);
    }
}
