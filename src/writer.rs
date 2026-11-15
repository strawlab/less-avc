// Copyright 2022-2023 Andrew D. Straw.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT
// or http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Associates an encoder with a writer to allow writing encoded frames.

use super::{Error, Frame, LessEncoder, Result, RgbImage, Scratch, YCbCrImage};
use std::io::Write;

/// Write images to an [`std::io::Write`] implementation in `.h264` file format.
///
/// The encoding session starts with the first frame written, which determines
/// the sequence and picture parameter sets.
///
/// If a frame cannot be encoded, nothing is written and the writer stays
/// usable. If writing to the sink fails (or panics), the sink may hold a
/// partial NAL unit, so all further writes fail with
/// [`Error::InconsistentState`]. [`Self::into_inner`] always returns the sink.
///
/// Encoding reuses one buffer, so after the first frame, writing a frame
/// does not allocate (apart from what the sink does).
#[derive(Debug)]
pub struct H264Writer<W> {
    wtr: W,
    /// `None` until the first frame was written successfully.
    encoder: Option<LessEncoder>,
    /// Set while writing to the sink, and left set if that does not complete.
    failed: bool,
    /// The encoded bytes of the current frame.
    buf: Scratch,
}

impl<W: Write> H264Writer<W> {
    /// Create a new [`H264Writer`] from an [`std::io::Write`] implementation.
    ///
    /// # Errors
    ///
    /// This currently never fails.
    pub fn new(wtr: W) -> Result<Self> {
        Ok(Self {
            wtr,
            encoder: None,
            failed: false,
            buf: Scratch::default(),
        })
    }

    /// Retrieve the underlying [`std::io::Write`] implementation.
    pub fn into_inner(self) -> W {
        self.wtr
    }

    /// Encode and write a frame
    ///
    /// # Errors
    ///
    /// Returns an error if the frame cannot be encoded (the writer stays
    /// usable) or writing fails (the writer becomes unusable).
    pub fn write(&mut self, frame: &YCbCrImage<'_>) -> Result<()> {
        self.write_frame(Frame::YCbCr(frame))
    }

    /// Encode and write an RGB frame; see [`LessEncoder::new_rgb`].
    ///
    /// A writer takes either only RGB frames or only [`YCbCrImage`]s, as
    /// determined by the first frame.
    ///
    /// # Errors
    ///
    /// As for [`Self::write`].
    pub fn write_rgb(&mut self, frame: &RgbImage<'_>) -> Result<()> {
        self.write_frame(Frame::Rgb(frame))
    }

    fn write_frame(&mut self, frame: Frame<'_, '_>) -> Result<()> {
        if self.failed {
            return Err(Error::InconsistentState {
                #[cfg(feature = "backtrace")]
                backtrace: std::backtrace::Backtrace::capture(),
            });
        }

        // Encode completely before touching the sink.
        let buf = &mut self.buf.0;
        buf.clear();
        let new_encoder = if let Some(encoder) = &mut self.encoder {
            encoder.encode_frame_annex_b_into(frame, buf)?;
            None
        } else {
            let (initial, encoder) = LessEncoder::new_frame(frame)?;
            for nal_unit in initial {
                nal_unit.write_annex_b(buf);
            }
            Some(encoder)
        };

        self.failed = true;
        self.wtr.write_all(buf)?;
        self.failed = false;

        if new_encoder.is_some() {
            self.encoder = new_encoder;
        }
        Ok(())
    }
}
