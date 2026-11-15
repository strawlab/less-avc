// Copyright 2022-2023 Andrew D. Straw.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT
// or http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Interleaved 8 bit RGB image data, encoded losslessly.
//!
//! H.264 stores such images as 4:4:4 with the identity colour matrix: the
//! luma plane holds G, Cb holds B and Cr holds R, without any conversion
//! (H.264 Table E-5, `matrix_coefficients` 0). This requires the High 4:4:4
//! Predictive profile, which ffmpeg (and so most software players) decodes,
//! but openh264, web browsers and most hardware decoders do not. The stream
//! declares full range and leaves colour primaries and transfer function
//! unspecified, as x264 does for lossless RGB.

use core::fmt;

use super::{Result, to_usize};
use crate::ycbcr_image::{check_buffer, check_dimensions};

/// An image of interleaved 8 bit RGB pixels (R, G, B, R, G, B, ...).
///
/// This references data stored elsewhere. Row `y` starts at byte
/// `y * stride`. The data must extend at least to the end of the last pixel of
/// the last row; anything beyond the visible `width` x `height` pixels is
/// ignored. Any width and height are supported.
pub struct RgbImage<'a> {
    /// The pixel data
    pub data: &'a [u8],
    /// The row stride of the pixel data, in bytes (at least `3 * width`)
    pub stride: usize,
    /// The width of the image, in pixels
    pub width: u32,
    /// The height of the image, in pixels
    pub height: u32,
}

impl fmt::Debug for RgbImage<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Do not dump the (potentially large) image data.
        f.debug_struct("RgbImage")
            .field("data.len()", &self.data.len())
            .field("stride", &self.stride)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

impl RgbImage<'_> {
    pub(crate) fn check_sizes(&self) -> Result<()> {
        check_dimensions(self.width, self.height)?;
        check_buffer(
            self.data,
            self.stride,
            3 * to_usize(self.width),
            self.height,
        )
    }
}
