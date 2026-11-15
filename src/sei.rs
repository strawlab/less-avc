// Copyright 2022-2023 Andrew D. Straw.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// http://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT
// or http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Supplemental Enhancement Information (SEI) encoding

use alloc::{vec, vec::Vec};

use super::RbspData;

/// User data unregistered [`SupplementalEnhancementInformation`] message
#[derive(Debug, PartialEq, Eq)]
pub struct UserDataUnregistered {
    /// UUID identifying the kind of user data (`uuid_iso_iec_11578`).
    pub uuid: [u8; 16],
    /// The user data (`user_data_payload_byte`s).
    pub payload: Vec<u8>,
}

impl UserDataUnregistered {
    /// Create a new user data unregistered message.
    #[must_use]
    pub fn new(uuid: [u8; 16], payload: Vec<u8>) -> Self {
        Self { uuid, payload }
    }
    fn to_sei_payload(&self) -> Vec<u8> {
        let mut result = self.uuid.to_vec();
        result.extend(self.payload.clone());
        result
    }
}

/// Supplemental Enhancement Information
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SupplementalEnhancementInformation {
    /// User data unregistered message
    UserDataUnregistered(UserDataUnregistered),
}

impl SupplementalEnhancementInformation {
    /// Encode into raw byte sequence payload
    #[must_use]
    #[expect(
        clippy::missing_panics_doc,
        reason = "a remainder modulo 255 always fits in u8"
    )]
    pub fn to_rbsp(&self) -> RbspData {
        let (payload_type, payload) = match &self {
            Self::UserDataUnregistered(udr) => (5u8, udr.to_sei_payload()),
        };
        // H.264 7.3.2.3.1: one 0xFF byte per full 255, then the remainder as
        // `last_payload_size_byte`, which therefore is never 0xFF.
        let num_ff_bytes = payload.len() / 255;
        let last_payload_size_byte =
            u8::try_from(payload.len() % 255).expect("remainder is below 255");
        let mut result = vec![payload_type];
        result.extend(core::iter::repeat_n(0xff, num_ff_bytes));
        result.push(last_payload_size_byte);

        result.extend(payload);
        result.push(0x80); // rbsp_trailing_bits
        RbspData { data: result }
    }
}
