//! Serialized NAL units should not hold far more memory than they use.

use less_avc::RbspData;
use less_avc::nal_unit::{NalRefIdc, NalUnit, NalUnitType};

fn nal(rbsp: Vec<u8>) -> NalUnit {
    NalUnit::new(
        NalRefIdc::One,
        NalUnitType::CodedSliceOfAnIDRPicture,
        RbspData { data: rbsp },
    )
}

#[test]
fn capacity_is_bounded() {
    // Emulation prevention adds at most one byte per two RBSP bytes
    // (H.264 7.4.1), so 1.5 times the RBSP plus the header always suffices.
    for rbsp in [
        vec![0x55; 100_000], // nothing to escape
        [0u8, 0, 1]
            .repeat(30_000)
            .into_iter()
            .chain([0x80])
            .collect(), // escape every 3 bytes
    ] {
        let rbsp_len = rbsp.len();
        let annex_b = nal(rbsp.clone()).to_annex_b_data();
        assert!(
            annex_b.capacity() <= 5 + rbsp_len + rbsp_len / 2,
            "capacity {} for an RBSP of {rbsp_len} bytes",
            annex_b.capacity()
        );
        let bare = nal(rbsp).to_nal_unit();
        assert!(bare.capacity() <= 1 + rbsp_len + rbsp_len / 2);
    }
}

/// RBSPs of various sizes, including worst cases for emulation prevention.
fn sample_rbsps() -> Vec<Vec<u8>> {
    let mut rbsps = vec![vec![0x80], vec![0x55; 1000]];
    for len in [1, 2, 3, 4, 100, 1001] {
        rbsps.push(vec![0; len]);
        rbsps.push([0u8, 0, 1].repeat(len)[..len].to_vec());
    }
    rbsps
}

#[test]
fn write_methods_append_the_same_bytes() {
    for rbsp in sample_rbsps() {
        let nal = nal(rbsp);
        let prefix = vec![0xAB, 0xCD];

        let mut out = prefix.clone();
        nal.write_annex_b(&mut out);
        assert_eq!(&out[..2], &prefix[..]);
        assert_eq!(&out[2..], &nal.to_annex_b_data()[..]);
        assert!(out.len() - 2 <= nal.max_annex_b_len());

        let mut out = prefix.clone();
        nal.write_nal_unit(&mut out);
        assert_eq!(&out[..2], &prefix[..]);
        assert_eq!(&out[2..], &nal.to_nal_unit()[..]);
        assert!(out.len() - 2 <= nal.max_nal_unit_len());
    }
}

#[test]
fn reserved_buffer_is_reused_without_reallocation() {
    let nals: Vec<NalUnit> = sample_rbsps().into_iter().map(nal).collect();
    let max = nals.iter().map(NalUnit::max_annex_b_len).max().unwrap();
    let mut out = Vec::new();
    out.try_reserve_exact(max).unwrap();
    let (ptr, capacity) = (out.as_ptr(), out.capacity());
    for nal in &nals {
        out.clear();
        nal.write_annex_b(&mut out);
        assert_eq!((out.as_ptr(), out.capacity()), (ptr, capacity));
    }
}
