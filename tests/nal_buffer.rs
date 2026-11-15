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
