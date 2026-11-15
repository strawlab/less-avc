// Copyright 2022-2023 Andrew D. Straw.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT
// or http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Associates an encoder with a writer to allow writing encoded frames.

use std::io::Write;
use std::{vec, vec::Vec};

use super::{Error, LessEncoder, Result, YCbCrImage};

/// Write images to an [`std::io::Write`] implementation in `.h264` file format.
///
/// The encoding session starts with the first frame written, which determines
/// the sequence and picture parameter sets.
///
/// If a frame cannot be encoded, nothing is written and the writer stays
/// usable. If writing to the sink fails (or panics), the sink may hold a
/// partial NAL unit, so all further writes fail with
/// [`Error::InconsistentState`]. [`Self::into_inner`] always returns the sink.
#[derive(Debug)]
pub struct H264Writer<W> {
    wtr: W,
    /// `None` until the first frame was written successfully.
    encoder: Option<LessEncoder>,
    /// Set while writing to the sink, and left set if that does not complete.
    failed: bool,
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
        if self.failed {
            return Err(Error::InconsistentState {
                #[cfg(feature = "backtrace")]
                backtrace: std::backtrace::Backtrace::capture(),
            });
        }

        // Encode completely before touching the sink.
        let (nal_units, new_encoder): (Vec<Vec<u8>>, _) = if let Some(encoder) = &mut self.encoder {
            (vec![encoder.encode(frame)?.to_annex_b_data()], None)
        } else {
            let (initial, encoder) = LessEncoder::new(frame)?;
            let nal_units = initial.into_iter().map(|n| n.to_annex_b_data());
            (nal_units.collect(), Some(encoder))
        };

        self.failed = true;
        for nal_unit in &nal_units {
            self.wtr.write_all(nal_unit)?;
        }
        self.failed = false;

        if new_encoder.is_some() {
            self.encoder = new_encoder;
        }
        Ok(())
    }
}
