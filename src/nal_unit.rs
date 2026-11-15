// Copyright 2022-2023 Andrew D. Straw.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT
// or http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Network Abstraction Layer (NAL) encoding

use alloc::{vec, vec::Vec};

use super::RbspData;

/// Data to save a NAL unit
///
/// The data is in the raw byte sequence payload (RBSP) representation and gets
/// converted to a NAL unit by the [`Self::to_annex_b_data`] method.
#[derive(Debug)]
pub struct NalUnit {
    ref_idc: NalRefIdc,
    unit_type: NalUnitType,
    rbsp_data: RbspData,
}

impl NalUnit {
    /// Create new [`NalUnit`].
    #[must_use]
    pub fn new(ref_idc: NalRefIdc, unit_type: NalUnitType, rbsp_data: RbspData) -> Self {
        Self {
            ref_idc,
            unit_type,
            rbsp_data,
        }
    }

    /// Upper bound of the length of [`Self::to_nal_unit`], which is also
    /// what [`Self::write_nal_unit`] appends at most.
    #[must_use]
    pub fn max_nal_unit_len(&self) -> usize {
        max_nal_len(self.rbsp_data.data.len(), false)
    }

    /// Upper bound of the length of [`Self::to_annex_b_data`], which is also
    /// what [`Self::write_annex_b`] appends at most.
    #[must_use]
    pub fn max_annex_b_len(&self) -> usize {
        max_nal_len(self.rbsp_data.data.len(), true)
    }

    /// Append the bytes of [`Self::to_nal_unit`] to `out`.
    ///
    /// This reserves [`Self::max_nal_unit_len`] bytes in `out` first. If `out`
    /// already has that much spare capacity, nothing is allocated, so a buffer
    /// can be reused across NAL units, and a caller that must not abort on
    /// allocation failure can obtain the capacity with [`Vec::try_reserve`].
    pub fn write_nal_unit(&self, out: &mut Vec<u8>) {
        write_nal(self.header_byte(), &self.rbsp_data.data, false, out);
    }

    /// Append the bytes of [`Self::to_annex_b_data`] to `out`.
    ///
    /// This reserves [`Self::max_annex_b_len`] bytes in `out` first; see
    /// [`Self::write_nal_unit`] for how to avoid allocation.
    pub fn write_annex_b(&self, out: &mut Vec<u8>) {
        write_nal(self.header_byte(), &self.rbsp_data.data, true, out);
    }

    /// Return a single "naked" NAL unit: the one-byte NAL unit header followed
    /// by the encapsulated byte sequence payload (EBSP), without an Annex B
    /// start code.
    #[must_use]
    pub fn to_nal_unit(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write_nal_unit(&mut out);
        out
    }

    /// Return a single NAL unit encoded for direct saving to `.h264` file.
    #[must_use]
    pub fn to_annex_b_data(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write_annex_b(&mut out);
        out
    }

    fn header_byte(&self) -> u8 {
        nal_header_byte(&self.ref_idc, &self.unit_type)
    }
}

/// The one-byte NAL unit header.
pub(crate) fn nal_header_byte(ref_idc: &NalRefIdc, unit_type: &NalUnitType) -> u8 {
    #[expect(clippy::identity_op, reason = "spells out the forbidden_zero_bit")]
    // forbidden_zero_bit = 0
    let byte = 0x00 | (ref_idc.nal_ref_idc() << 5) | unit_type.nal_unit_type();
    byte
}

/// Annex B start code (with the optional leading `zero_byte`).
const START_CODE: [u8; 4] = [0x00, 0x00, 0x00, 0x01];

/// Upper bound of a serialized NAL unit with an RBSP of `rbsp_len` bytes.
pub(crate) fn max_nal_len(rbsp_len: usize, with_start_code: bool) -> usize {
    let header = if with_start_code {
        START_CODE.len() + 1
    } else {
        1
    };
    header.strict_add(calc_max_nal_buf_size(rbsp_len))
}

/// Append a NAL unit (optionally with start code) to `out`, reserving its
/// maximum size first.
pub(crate) fn write_nal(header_byte: u8, rbsp: &[u8], with_start_code: bool, out: &mut Vec<u8>) {
    out.reserve(max_nal_len(rbsp.len(), with_start_code));
    if with_start_code {
        out.extend_from_slice(&START_CODE);
    }
    out.push(header_byte);
    append_ebsp(rbsp, out);
}

/// Calculate the maximum possible NAL buffer size for a given RBSP size.
///
/// [`append_ebsp`] inserts an `emulation_prevention_three_byte` only after
/// two zero bytes that are followed by a third byte (H.264 7.4.1), so at most
/// one byte per two input bytes, whatever the input. (It never appends the
/// final `0x03` that 7.4.1 requires after an RBSP ending in `0x00`; that case
/// cannot arise from this crate, whose RBSPs end in `rbsp_trailing_bits`.)
#[inline]
fn calc_max_nal_buf_size(rbsp_size: usize) -> usize {
    rbsp_size.strict_add(rbsp_size / 2)
}

#[test]
fn test_worst_case_fits_max_nal_buf_size() {
    // All zeros escape as often as possible: 00 00 03 00 00 03 ...
    for len in 0..64 {
        for rbsp in [
            vec![0u8; len],
            [0u8, 0, 1].repeat(len / 3 + 1)[..len].to_vec(),
        ] {
            let mut encoded = Vec::new();
            append_ebsp(&rbsp, &mut encoded);
            assert!(encoded.len() <= calc_max_nal_buf_size(len));
            // `decode_nal` skips the first byte, which would be the NAL header.
            encoded.insert(0, 0);
            let decoded = h264_reader::rbsp::decode_nal(&encoded).unwrap();
            assert_eq!(decoded.as_ref(), rbsp.as_slice(), "length {len}");
        }
    }
}

/// Convert Raw byte sequence payload (RBSP) data to Encapsulated Byte Sequence
/// Payload (EBSP) bytes, appending them to `out`.
///
/// At most [`calc_max_nal_buf_size`] bytes are appended.
pub(crate) fn append_ebsp(rbsp: &[u8], out: &mut Vec<u8>) {
    let mut input_buf = rbsp;

    while let Some(first_idx) = memchr::memchr(0x00, input_buf) {
        if input_buf.get(first_idx + 1) != Some(&0x00) {
            // A lone zero (or the last byte): copy up to and including it.
            let (src, rest) = input_buf.split_at(first_idx + 1);
            out.extend_from_slice(src);
            input_buf = rest;
            continue;
        }
        // Two zeros in a row.
        let Some(&pos3) = input_buf.get(first_idx + 2) else {
            // They end the input.
            break;
        };
        let (src, rest) = input_buf.split_at(first_idx + 2);
        out.extend_from_slice(src);
        if needs_protecting_in_pos3(pos3) {
            out.push(0x03); // emulation_prevention_three_byte
        }
        input_buf = rest;
    }

    out.extend_from_slice(input_buf);
}

#[inline]
/// Returns true if byte is 0x00, 0x01, 0x02 or 0x03.
fn needs_protecting_in_pos3(byte: u8) -> bool {
    matches!(byte, 0x00..=0x03)
}

#[test]
fn test_bad_byte() {
    assert!(needs_protecting_in_pos3(0x00));
    assert!(needs_protecting_in_pos3(0x01));
    assert!(needs_protecting_in_pos3(0x02));
    assert!(needs_protecting_in_pos3(0x03));
    assert!(!needs_protecting_in_pos3(0x04));
    for byte in 4..=255 {
        assert!(!needs_protecting_in_pos3(byte));
    }
}

#[test]
fn test_nal_encoding_roundtrip() {
    // `h264_reader::rbsp::decode_nal` trims the first byte.
    let test_vecs = [
        vec![0x68, 0x00],
        vec![0x68, 0x01],
        vec![0x68, 0x02],
        vec![0x68, 0x03],
        vec![0x68, 0x04],
        vec![0x68, 0x00, 0x00],
        vec![0x68, 0x00, 0x01],
        vec![0x68, 0x00, 0x02],
        vec![0x68, 0x00, 0x03],
        vec![0x68, 0x00, 0x04],
        vec![0x68, 0x00, 0x00, 0x00],
        vec![0x68, 0x00, 0x00, 0x01],
        vec![0x68, 0x00, 0x00, 0x02],
        vec![0x68, 0x00, 0x00, 0x03],
        vec![0x68, 0x00, 0x00, 0x04],
        vec![0x68, 0x00, 0x00, 0x00, 0x00],
        vec![0x68, 0x00, 0x00, 0x00, 0x01],
        vec![0x68, 0x00, 0x00, 0x00, 0x02],
        vec![0x68, 0x00, 0x00, 0x00, 0x03],
        vec![0x68, 0x00, 0x00, 0x00, 0x04],
        vec![0x68, 0x00, 0x00, 0x00, 0x05],
        vec![0x68, 0x03, 0x03, 0x03, 0x03],
        vec![0x68, 0x00, 0x00, 0x00, 0x00, 0x00],
        vec![0x68, 0x00, 0x00, 0x00, 0x01, 0x00],
        vec![0x68, 0x00, 0x00, 0x00, 0x02, 0x00],
        vec![0x68, 0x00, 0x00, 0x00, 0x03, 0x00],
        vec![0x68, 0x00, 0x00, 0x00, 0x04, 0x00],
        vec![0x68, 0x00, 0x00, 0x00, 0x05, 0x00],
        vec![0x68, 0x03, 0x03, 0x03, 0x03, 0x03],
        vec![0x68, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00],
        vec![0x68, 0x00, 0x00, 0x03, 0x00, 0x00, 0x01],
        vec![0x68, 0x00, 0x00, 0x03, 0x00, 0x00, 0x02],
        vec![0x68, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03],
        vec![0x68, 0x00, 0x00, 0x03, 0x00, 0x00, 0x04],
        vec![0x68, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        vec![0x68, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01],
        vec![0x68, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        vec![0x68, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01],
        vec![0x68, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02],
        vec![0x68, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03],
        vec![0x68, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04],
    ];
    for orig in &test_vecs {
        let mut encoded = Vec::new();
        append_ebsp(orig, &mut encoded);

        let decoded = h264_reader::rbsp::decode_nal(&encoded).unwrap();
        assert_eq!(&orig.as_slice()[1..], decoded.as_ref());
    }
}

/// Possible values for the `nal_ref_idc` field in the `nal_unit`.
///
/// Encodes to 2 bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NalRefIdc {
    /// `nal_ref_idc` 0: not used for reference.
    Zero,
    /// `nal_ref_idc` 1
    One,
    /// `nal_ref_idc` 2
    Two,
    /// `nal_ref_idc` 3
    Three,
}

impl NalRefIdc {
    pub(crate) fn nal_ref_idc(&self) -> u8 {
        match self {
            Self::Zero => 0,
            Self::One => 1,
            Self::Two => 2,
            Self::Three => 3,
        }
    }
}

/// Possible values for the `nal_unit_type` field in `nal_unit`.
///
/// Encodes to 5 bits.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NalUnitType {
    /// Unspecified
    Unspecified,
    /// Coded slice of a non-IDR picture
    CodedSliceOfANonIDRPicture,
    /// Coded slice data partition A
    CodedSliceDataPartitionA,
    /// Coded slice data partition B
    CodedSliceDataPartitionB,
    /// Coded slice data partition C
    CodedSliceDataPartitionC,
    /// Coded slice of an IDR picture
    CodedSliceOfAnIDRPicture,
    /// Supplemental enhancement information (SEI)
    SupplementalEnhancementInformation,
    /// Sequence parameter set
    SequenceParameterSet,
    /// Picture parameter set
    PictureParameterSet,
    // There are more, which is why this is marked `non_exhaustive`.
}

impl NalUnitType {
    pub(crate) fn nal_unit_type(&self) -> u8 {
        match self {
            Self::Unspecified => 0,
            Self::CodedSliceOfANonIDRPicture => 1,
            Self::CodedSliceDataPartitionA => 2,
            Self::CodedSliceDataPartitionB => 3,
            Self::CodedSliceDataPartitionC => 4,
            Self::CodedSliceOfAnIDRPicture => 5,
            Self::SupplementalEnhancementInformation => 6,
            Self::SequenceParameterSet => 7,
            Self::PictureParameterSet => 8,
        }
    }
}

/// The initial [`NalUnit`]s returned when starting a [`LessEncoder`](crate::LessEncoder).
#[derive(Debug)]
pub struct InitialNalUnits {
    /// sequence parameter set NAL unit
    pub sps: NalUnit,
    /// picture parameter set NAL unit
    pub pps: NalUnit,
    /// frame NAL unit
    pub frame: NalUnit,
}

impl IntoIterator for InitialNalUnits {
    type Item = NalUnit;
    type IntoIter = vec::IntoIter<Self::Item>;
    fn into_iter(self) -> Self::IntoIter {
        vec![self.sps, self.pps, self.frame].into_iter()
    }
}
