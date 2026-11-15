//! SEI `payloadSize` coding (H.264 7.3.2.3.1) at the 255-byte boundaries.
//!
//! The boundary cases follow the tests in pathscale/ps-less-avc.

use h264_reader::nal::sei::{HeaderType, SeiReader};
use less_avc::sei::{SupplementalEnhancementInformation, UserDataUnregistered};

const UUID: [u8; 16] = [
    0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xab, 0xac, 0xad, 0xae, 0xaf,
];

fn sei_rbsp(user_data_len: usize) -> (Vec<u8>, Vec<u8>) {
    let user_data: Vec<u8> = (0..user_data_len)
        .map(|i| u8::try_from(i % 256).unwrap())
        .collect();
    let sei = SupplementalEnhancementInformation::UserDataUnregistered(UserDataUnregistered::new(
        UUID,
        user_data.clone(),
    ));
    (sei.to_rbsp().data, user_data)
}

/// The payload size bytes: `0xFF` for every full 255, then the remainder.
#[test]
fn payload_size_bytes() {
    // Payload sizes include the 16-byte UUID.
    for (user_data_len, expected_header) in [
        (0, &[0x05, 0x10][..]),
        (238, &[0x05, 0xfe]),             // 254
        (239, &[0x05, 0xff, 0x00]),       // 255
        (240, &[0x05, 0xff, 0x01]),       // 256
        (493, &[0x05, 0xff, 0xfe]),       // 509
        (494, &[0x05, 0xff, 0xff, 0x00]), // 510
    ] {
        let (rbsp, user_data) = sei_rbsp(user_data_len);
        let mut expected = expected_header.to_vec();
        expected.extend_from_slice(&UUID);
        expected.extend_from_slice(&user_data);
        expected.push(0x80);
        assert_eq!(rbsp, expected, "user data length {user_data_len}");
    }
}

/// An independent parser reads back the same message.
#[test]
fn roundtrip_through_h264_reader() {
    for user_data_len in 0..600 {
        let (rbsp, user_data) = sei_rbsp(user_data_len);
        let mut scratch = Vec::new();
        let mut reader = SeiReader::from_rbsp_bytes(&rbsp[..], &mut scratch);
        let msg = reader.next().unwrap().expect("one SEI message");
        assert_eq!(msg.payload_type, HeaderType::UserDataUnregistered);
        assert_eq!(msg.payload.len(), UUID.len() + user_data_len);
        assert_eq!(&msg.payload[..16], &UUID);
        assert_eq!(&msg.payload[16..], &user_data[..]);
        assert!(
            reader.next().unwrap().is_none(),
            "trailing data after message"
        );
    }
}
