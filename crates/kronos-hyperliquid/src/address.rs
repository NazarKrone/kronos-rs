// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! A Hyperliquid account address: 20 bytes, written as "0x" and 40 hex
//! digits. An address is public, like an account number. KRONOS reads one
//! from Hyperliquid's answers and derives one from an API wallet key; no
//! error ever echoes the text it was given.

use std::fmt;

use crate::error::HlError;

/// Hex digits of an address after "0x".
const ADDRESS_DIGITS: usize = 40;

/// A checked account address.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Address([u8; 20]);

impl Address {
    /// Trims spaces; needs "0x" or "0X" then exactly 40 hex digits.
    pub fn parse(text: &str) -> Result<Address, HlError> {
        let text = text.trim();
        let prefixed = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"));
        let digits = prefixed.unwrap_or(text);
        let all_hex = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit());
        if prefixed.is_none() || !all_hex || digits.len() != ADDRESS_DIGITS {
            return Err(HlError::BadAddress);
        }
        let mut out = [0u8; 20];
        let (pairs, _) = digits.as_bytes().as_chunks::<2>();
        for (byte, [hi, lo]) in out.iter_mut().zip(pairs) {
            *byte = (nibble(*hi) << 4) | nibble(*lo);
        }
        Ok(Address(out))
    }

    /// An address from its 20 bytes, as derived from a key.
    pub fn from_bytes(bytes: [u8; 20]) -> Address {
        Address(bytes)
    }

    pub fn bytes(&self) -> &[u8; 20] {
        &self.0
    }

    /// "0x" + 40 lowercase hex: the form sent to Hyperliquid.
    pub fn to_hex(&self) -> String {
        let mut s = String::with_capacity(2 + ADDRESS_DIGITS);
        s.push_str("0x");
        for b in self.0 {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }

    /// "0x1479...9325" for the log and labels.
    pub fn short(&self) -> String {
        let hex = self.to_hex();
        format!("{}...{}", &hex[..6], &hex[hex.len() - 4..])
    }
}

/// The value of one hex digit already checked with `is_ascii_hexdigit`.
fn nibble(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => c - b'A' + 10,
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

#[cfg(test)]
#[path = "address_tests.rs"]
mod tests;
