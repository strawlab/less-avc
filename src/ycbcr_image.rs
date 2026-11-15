// Copyright 2022-2023 Andrew D. Straw.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT
// or http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Data representations for YCbCr image data

use core::fmt;

#[cfg(feature = "backtrace")]
use std::backtrace::Backtrace;

use super::{BitDepth, Error, LessEncoder, Result, next_multiple, to_usize};

/// An image in YCbCr format
///
/// This references data stored elsewhere and provides only minimal metadata to
/// describe the actual image data.
///
/// The luma stride must be evenly divisible by 16 and the luma data size must
/// have an integer multiple of 16 rows. For chroma, this number is 8.
#[derive(Debug)]
pub struct YCbCrImage<'a> {
    /// The data planes for the image
    pub planes: Planes<'a>,
    /// The width of the image, in pixels
    pub width: u32,
    /// The height of the image, in pixels
    pub height: u32,
}

impl YCbCrImage<'_> {
    pub(crate) fn luma_bit_depth(&self) -> BitDepth {
        match &self.planes {
            Planes::Mono(y) | Planes::YCbCr((y, _, _)) => y.bit_depth,
        }
    }
}

/// The data plane(s) within an [`YCbCrImage`].
#[derive(Debug)]
pub enum Planes<'a> {
    /// Luminance only (monochrome) data.
    Mono(DataPlane<'a>),
    /// Luminance and chrominance data.
    YCbCr((DataPlane<'a>, DataPlane<'a>, DataPlane<'a>)),
}

/// Data for a single plane (luminance or chrominance) of an image.
///
/// The actual data are stored elsewhere and this provides metadata.
pub struct DataPlane<'a> {
    /// The image data
    pub data: &'a [u8],
    /// The row stride of the image data
    pub stride: usize,
    /// The bit depth of the image data
    pub bit_depth: BitDepth,
}

impl fmt::Debug for DataPlane<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Do not dump the (potentially large) image data.
        f.debug_struct("DataPlane")
            .field("data.len()", &self.data.len())
            .field("stride", &self.stride)
            .field("bit_depth", &self.bit_depth)
            .finish()
    }
}

impl YCbCrImage<'_> {
    pub(crate) fn is_monochrome(&self) -> bool {
        matches!(self.planes, Planes::Mono(_))
    }

    /// Check size and format constraints that do not depend on the data.
    fn check_format(&self) -> Result<()> {
        let shape_problem = |msg| Error::DataShapeProblem {
            msg,
            #[cfg(feature = "backtrace")]
            backtrace: Backtrace::capture(),
        };
        if self.width > LessEncoder::MAX_DIMENSION || self.height > LessEncoder::MAX_DIMENSION {
            return Err(Error::UnsupportedImageSize {
                #[cfg(feature = "backtrace")]
                backtrace: Backtrace::capture(),
            });
        }
        match &self.planes {
            Planes::Mono(y) => {
                // Two 12 bit samples are packed into three bytes.
                if y.bit_depth == BitDepth::Depth12 && !self.width.is_multiple_of(2) {
                    return Err(shape_problem("width must be divisible by 2 (except mono8)"));
                }
            }
            Planes::YCbCr((y, cb, cr)) => {
                if y.bit_depth != cb.bit_depth || y.bit_depth != cr.bit_depth {
                    return Err(shape_problem("all planes must have the same bit depth"));
                }
                // 4:2:0 crops in units of 2 samples (H.264 eq. 7-19 to 7-22).
                // With 12 bits, chroma rows must also pack into whole bytes.
                if y.bit_depth == BitDepth::Depth12 && !self.width.is_multiple_of(4) {
                    return Err(shape_problem(
                        "for bit depth 12 color, width must be divisible by 4",
                    ));
                }
                if !self.width.is_multiple_of(2) {
                    return Err(shape_problem("width must be divisible by 2 (except mono8)"));
                }
                if !self.height.is_multiple_of(2) {
                    return Err(Error::UnsupportedImageSize {
                        #[cfg(feature = "backtrace")]
                        backtrace: Backtrace::capture(),
                    });
                }
            }
        }
        Ok(())
    }

    pub(crate) fn check_sizes(&self) -> Result<()> {
        self.check_format()?;

        match &self.planes {
            Planes::Mono(y_plane) | Planes::YCbCr((y_plane, _, _)) => {
                y_plane.check_sizes(self.width, self.height, 16)?;
            }
        }

        match &self.planes {
            Planes::Mono(_) => {}
            Planes::YCbCr((_, cb_plane, cr_plane)) => {
                for chroma_plane in [cb_plane, cr_plane] {
                    chroma_plane.check_sizes(self.width / 2, self.height / 2, 8)?;
                }
            }
        }
        Ok(())
    }
}

impl DataPlane<'_> {
    pub(crate) fn check_sizes(&self, width: u32, height: u32, mb_sz: u32) -> Result<()> {
        let (width_factor_num, width_factor_denom) = match self.bit_depth {
            BitDepth::Depth8 => (1, 1),
            BitDepth::Depth12 => (3, 2),
        };
        // Check width
        if self.stride
            < to_usize(next_multiple(width, mb_sz)) * width_factor_num / width_factor_denom
        {
            return Err(Error::DataShapeProblem {
                msg: "stride too small",
                #[cfg(feature = "backtrace")]
                backtrace: Backtrace::capture(),
            });
        }
        // check height
        let num_rows = self.data.len().div_ceil(self.stride);
        if num_rows < to_usize(next_multiple(height, mb_sz)) {
            return Err(Error::DataShapeProblem {
                msg: "number of rows too small",
                #[cfg(feature = "backtrace")]
                backtrace: Backtrace::capture(),
            });
        }

        Ok(())
    }
}
