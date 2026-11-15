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

use super::{BitDepth, Error, LessEncoder, Result, to_usize};

/// An image in YCbCr format
///
/// This references data stored elsewhere and provides only minimal metadata to
/// describe the actual image data.
///
/// The planes need to hold only the visible image: `width` by `height` luma
/// samples and, for color, `width / 2` by `height / 2` samples of each chroma
/// plane (4:2:0). H.264 codes whole macroblocks; the encoder fills the area
/// beyond the visible image by replicating the last column and row, and never
/// reads data outside the visible image.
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
///
/// Row `y` starts at byte `y * stride`. With 8 bits, each sample is one byte.
/// With 12 bits, two samples are packed into three bytes, big endian. The data
/// must extend at least to the end of the last visible sample of the last row;
/// anything beyond that is ignored.
pub struct DataPlane<'a> {
    /// The image data
    pub data: &'a [u8],
    /// The row stride of the image data, in bytes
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
        if self.width == 0 || self.height == 0 {
            return Err(shape_problem("width and height must be non-zero"));
        }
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
                y_plane.check_sizes(self.width, self.height)?;
            }
        }

        match &self.planes {
            Planes::Mono(_) => {}
            Planes::YCbCr((_, cb_plane, cr_plane)) => {
                for chroma_plane in [cb_plane, cr_plane] {
                    chroma_plane.check_sizes(self.width / 2, self.height / 2)?;
                }
            }
        }
        Ok(())
    }
}

impl DataPlane<'_> {
    /// Check that the data cover `width` by `height` samples.
    ///
    /// `width` and `height` are non-zero and at most
    /// [`LessEncoder::MAX_DIMENSION`].
    pub(crate) fn check_sizes(&self, width: u32, height: u32) -> Result<()> {
        let shape_problem = |msg| Error::DataShapeProblem {
            msg,
            #[cfg(feature = "backtrace")]
            backtrace: Backtrace::capture(),
        };
        let row_bytes = match self.bit_depth {
            BitDepth::Depth8 => to_usize(width),
            BitDepth::Depth12 => to_usize(width) * 3 / 2,
        };
        if self.stride < row_bytes {
            return Err(shape_problem("stride too small"));
        }
        // The stride is caller-supplied, so this can overflow; if it does, no
        // buffer can be long enough.
        let required = self
            .stride
            .checked_mul(to_usize(height) - 1)
            .and_then(|n| n.checked_add(row_bytes));
        if required.is_none_or(|required| self.data.len() < required) {
            return Err(shape_problem("data too short"));
        }
        Ok(())
    }
}
