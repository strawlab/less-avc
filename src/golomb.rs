// Copyright 2022-2023 Andrew D. Straw.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT
// or http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Variable Length Coding (VLC) using Exponential Golomb codes.

use bitvec::prelude::{BitVec, Msb0};

/// Exponential-Golomb coding, for unsigned numbers.
///
/// This is `ue(v)` of H.264 section 9.1. See also
/// <https://en.wikipedia.org/wiki/Exponential-Golomb_coding>.
///
/// # Panics
///
/// Panics if `x == u32::MAX`, whose codeword would need 32 leading zero bits.
#[inline]
fn bv_exp_golomb(bv: &mut BitVec<u8, Msb0>, x: u32) {
    let v = x.strict_add(1);
    let nbits = v.bit_width();

    // leading zeros
    for _ in 1..nbits {
        bv.push(false);
    }
    // `v` itself, most significant bit (always 1) first
    for shift in (0..nbits).rev() {
        bv.push(v & (1 << shift) != 0);
    }
}

#[test]
fn test_exp_goloumb() {
    fn exp_golomb(x: u32) -> std::vec::Vec<bool> {
        let mut bv = BitVec::new();
        bv_exp_golomb(&mut bv, x);
        let mut result = vec![];
        for b in bv {
            result.push(b);
        }
        result
    }

    // tests from https://en.wikipedia.org/wiki/Exponential-Golomb_coding
    assert_eq!(exp_golomb(0), vec![true]);
    assert_eq!(exp_golomb(1), vec![false, true, false]);
    assert_eq!(exp_golomb(2), vec![false, true, true]);
    assert_eq!(exp_golomb(3), vec![false, false, true, false, false]);
    assert_eq!(exp_golomb(4), vec![false, false, true, false, true]);
    assert_eq!(exp_golomb(5), vec![false, false, true, true, false]);
    assert_eq!(exp_golomb(6), vec![false, false, true, true, true]);
    assert_eq!(
        exp_golomb(7),
        vec![false, false, false, true, false, false, false]
    );
    assert_eq!(
        exp_golomb(8),
        vec![false, false, false, true, false, false, true]
    );
}

/// Exponential-Golomb coding, with extension to negative numbers
///
/// This is `se(v)` of H.264 section 9.1.1 (Table 9-3). See also
/// <https://en.wikipedia.org/wiki/Exponential-Golomb_coding>.
///
/// # Panics
///
/// Panics if `x == i32::MIN`, whose code number does not fit in `u32`.
#[inline]
fn bv_signed_exp_golomb(bv: &mut BitVec<u8, Msb0>, x: i32) {
    let doubled = x.unsigned_abs().strict_mul(2);
    // positive k maps to 2k - 1, non-positive k to -2k
    let code = if x > 0 { doubled - 1 } else { doubled };
    bv_exp_golomb(bv, code);
}

#[test]
fn test_signed_exp_goloumb() {
    fn signed_exp_golomb(x: i32) -> std::vec::Vec<bool> {
        let mut bv = BitVec::new();
        bv_signed_exp_golomb(&mut bv, x);
        let mut result = vec![];
        for b in bv {
            result.push(b);
        }
        result
    }

    // tests from https://en.wikipedia.org/wiki/Exponential-Golomb_coding
    assert_eq!(signed_exp_golomb(0), vec![true]);
    assert_eq!(signed_exp_golomb(1), vec![false, true, false]);
    assert_eq!(signed_exp_golomb(-1), vec![false, true, true]);
    assert_eq!(signed_exp_golomb(2), vec![false, false, true, false, false]);
    assert_eq!(signed_exp_golomb(-2), vec![false, false, true, false, true]);
    assert_eq!(signed_exp_golomb(3), vec![false, false, true, true, false]);
    assert_eq!(signed_exp_golomb(-3), vec![false, false, true, true, true]);
    assert_eq!(
        signed_exp_golomb(4),
        vec![false, false, false, true, false, false, false]
    );
    assert_eq!(
        signed_exp_golomb(-4),
        vec![false, false, false, true, false, false, true]
    );
}

#[cfg(test)]
fn bits_to_string(bv: &BitVec<u8, Msb0>) -> std::string::String {
    bv.iter().map(|b| if *b { '1' } else { '0' }).collect()
}

#[test]
fn test_exp_golomb_matches_reference() {
    // Reference construction: write `x + 1` in binary, prefixed by one fewer
    // zero than it has digits.
    for x in 0u32..100_000 {
        let v = std::format!("{:b}", x + 1);
        let expected = std::format!("{}{v}", "0".repeat(v.len() - 1));
        let mut bv = BitVec::new();
        bv_exp_golomb(&mut bv, x);
        assert_eq!(bits_to_string(&bv), expected, "x = {x}");
    }
}

#[test]
fn test_exp_golomb_range_limits() {
    // Largest codeword: 31 leading zeros then 32 one bits.
    let mut bv = BitVec::new();
    bv_exp_golomb(&mut bv, u32::MAX - 1);
    assert_eq!(bits_to_string(&bv), "0".repeat(31) + &"1".repeat(32));

    // i32::MIN + 1 maps to code number 2^32 - 2, the largest that fits.
    let mut bv_signed = BitVec::new();
    bv_signed_exp_golomb(&mut bv_signed, i32::MIN + 1);
    assert_eq!(bv_signed, bv);

    let mut bv = BitVec::new();
    bv_signed_exp_golomb(&mut bv, i32::MAX);
    assert_eq!(bv.len(), 63);

    assert!(std::panic::catch_unwind(|| bv_exp_golomb(&mut BitVec::new(), u32::MAX)).is_err());
    assert!(
        std::panic::catch_unwind(|| bv_signed_exp_golomb(&mut BitVec::new(), i32::MIN)).is_err()
    );
}

pub(crate) trait BitVecGolomb {
    fn extend_exp_golomb(&mut self, value: u32);
    fn extend_signed_exp_golomb(&mut self, value: i32);
}

impl BitVecGolomb for BitVec<u8, Msb0> {
    fn extend_exp_golomb(&mut self, value: u32) {
        bv_exp_golomb(self, value);
    }
    fn extend_signed_exp_golomb(&mut self, value: i32) {
        bv_signed_exp_golomb(self, value);
    }
}
