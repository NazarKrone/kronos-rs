// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The API wallet key and Hyperliquid's L1 action signing, written after the
//! official python SDK (`sign_l1_action`) and proven by its test vectors.
//!
//! An action is msgpack-encoded, hashed with its nonce into a connection id,
//! wrapped in an EIP-712 `Agent` message and signed with secp256k1. The key
//! lives only in memory and is wiped when the last copy is dropped.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use k256::ecdsa::{SigningKey, VerifyingKey};
use serde::Serialize;
use sha3::{Digest, Keccak256};
use zeroize::Zeroizing;

use crate::address::Address;
use crate::error::HlError;
use crate::network::Network;

/// Hex digits of a key after the optional "0x".
const KEY_DIGITS: usize = 64;
/// EIP-712 domain of every L1 action.
const DOMAIN_NAME: &str = "Exchange";
const DOMAIN_VERSION: &str = "1";
const CHAIN_ID: u64 = 1337;
const DOMAIN_TYPE: &str =
    "EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)";
const AGENT_TYPE: &str = "Agent(string source,bytes32 connectionId)";

/// An API wallet key, held in memory only.
///
/// k256 0.13.4 normalises every signature to low-s and flips the recovery id
/// when it does (src/ecdsa.rs lines 191 to 195); ecdsa 0.16.9 `SigningKey`
/// wipes its secret on drop (src/signing.rs lines 380 and 485). No Clone, no
/// Serialize, no Display: share it as `Arc<AgentKey>`, and the last drop
/// wipes it.
pub struct AgentKey {
    key: SigningKey,
    address: Address,
}

impl AgentKey {
    /// Reads a key: optional spaces, an optional 0x or 0X, then exactly 64 hex
    /// digits of either case, a scalar in range and not zero. The text is
    /// never copied; the decoded bytes are wiped. Any failure is `BadKey`.
    pub fn from_hex(text: &str) -> Result<AgentKey, HlError> {
        let text = text.trim();
        let digits = text
            .strip_prefix("0x")
            .or_else(|| text.strip_prefix("0X"))
            .unwrap_or(text);
        if digits.len() != KEY_DIGITS || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(HlError::BadKey);
        }
        let mut bytes = Zeroizing::new([0u8; 32]);
        hex::decode_to_slice(digits, &mut bytes[..]).map_err(|_| HlError::BadKey)?;
        let key = SigningKey::from_slice(&bytes[..]).map_err(|_| HlError::BadKey)?;
        let address = address_of(key.verifying_key());
        Ok(AgentKey { key, address })
    }

    /// The API wallet's own address.
    pub fn address(&self) -> Address {
        self.address
    }
}

impl fmt::Debug for AgentKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AgentKey({})", self.address.short())
    }
}

/// keccak256 of the uncompressed public key without its first byte, last 20 bytes.
pub(crate) fn address_of(vk: &VerifyingKey) -> Address {
    let point = vk.to_encoded_point(false);
    let hash = keccak(&point.as_bytes()[1..]);
    let mut out = [0u8; 20];
    out.copy_from_slice(&hash[12..]);
    Address::from_bytes(out)
}

fn keccak(data: &[u8]) -> [u8; 32] {
    Keccak256::digest(data).into()
}

/// A recoverable secp256k1 signature, v = 27 or 28.
pub struct Signature {
    pub r: [u8; 32],
    pub s: [u8; 32],
    pub v: u8,
}

/// JSON form, in this field order: {"r":"0x..","s":"0x..","v":27}.
#[derive(Serialize)]
pub(crate) struct SigWire {
    pub(crate) r: String,
    pub(crate) s: String,
    pub(crate) v: u8,
}

impl Signature {
    pub(crate) fn wire(&self) -> SigWire {
        SigWire {
            r: minimal_hex(&self.r),
            s: minimal_hex(&self.s),
            v: self.v,
        }
    }
}

/// "0x" and lowercase hex without leading zeros, like python's `to_hex(int)`.
fn minimal_hex(bytes: &[u8; 32]) -> String {
    let full = hex::encode(bytes);
    let digits = full.trim_start_matches('0');
    format!("0x{}", if digits.is_empty() { "0" } else { digits })
}

/// keccak256( msgpack(action) || nonce u64 BE || 0x00, or 0x01 and the 20
/// vault bytes || when set, 0x00 and expires_after u64 BE ).
pub(crate) fn action_hash<T: Serialize>(
    action: &T,
    vault: Option<&Address>,
    nonce: u64,
    expires_after: Option<u64>,
) -> Result<[u8; 32], HlError> {
    let mut data = rmp_serde::to_vec_named(action)
        .map_err(|_| HlError::Shape("an action KRONOS could not encode".into()))?;
    data.extend_from_slice(&nonce.to_be_bytes());
    match vault {
        None => data.push(0),
        Some(v) => {
            data.push(1);
            data.extend_from_slice(v.bytes());
        }
    }
    if let Some(t) = expires_after {
        data.push(0);
        data.extend_from_slice(&t.to_be_bytes());
    }
    Ok(keccak(&data))
}

fn domain_separator() -> [u8; 32] {
    let mut chain = [0u8; 32];
    chain[24..].copy_from_slice(&CHAIN_ID.to_be_bytes());
    let mut data = Vec::with_capacity(5 * 32);
    data.extend_from_slice(&keccak(DOMAIN_TYPE.as_bytes()));
    data.extend_from_slice(&keccak(DOMAIN_NAME.as_bytes()));
    data.extend_from_slice(&keccak(DOMAIN_VERSION.as_bytes()));
    data.extend_from_slice(&chain);
    // verifyingContract is the zero address, padded to 32 bytes.
    data.extend_from_slice(&[0u8; 32]);
    keccak(&data)
}

/// The EIP-712 digest of Agent{source, connectionId}.
pub(crate) fn agent_digest(connection_id: &[u8; 32], network: Network) -> [u8; 32] {
    let mut agent = Vec::with_capacity(3 * 32);
    agent.extend_from_slice(&keccak(AGENT_TYPE.as_bytes()));
    agent.extend_from_slice(&keccak(network.source().as_bytes()));
    agent.extend_from_slice(connection_id);
    let mut data = Vec::with_capacity(2 + 2 * 32);
    data.extend_from_slice(&[0x19, 0x01]);
    data.extend_from_slice(&domain_separator());
    data.extend_from_slice(&keccak(&agent));
    keccak(&data)
}

/// Signs a 32 byte digest; low-s by k256, v = 27 + y parity.
pub(crate) fn sign_digest(key: &AgentKey, digest: &[u8; 32]) -> Result<Signature, HlError> {
    let (sig, rid) = key
        .key
        .sign_prehash_recoverable(digest)
        .map_err(|_| HlError::Shape("a signature KRONOS could not make".into()))?;
    if rid.is_x_reduced() {
        return Err(HlError::Shape(
            "signature with a reduced x, try again".into(),
        ));
    }
    let (r, s) = sig.split_bytes();
    Ok(Signature {
        r: r.into(),
        s: s.into(),
        v: 27 + rid.is_y_odd() as u8,
    })
}

/// Signs an L1 action for this network: no vault, no expiry.
pub fn sign_l1_action<T: Serialize>(
    key: &AgentKey,
    action: &T,
    nonce: u64,
    network: Network,
) -> Result<Signature, HlError> {
    sign_l1_action_full(key, action, None, nonce, None, network)
}

/// The same with a vault and an expiry, used by the vector tests only.
pub(crate) fn sign_l1_action_full<T: Serialize>(
    key: &AgentKey,
    action: &T,
    vault: Option<&Address>,
    nonce: u64,
    expires_after: Option<u64>,
    network: Network,
) -> Result<Signature, HlError> {
    let hash = action_hash(action, vault, nonce, expires_after)?;
    sign_digest(key, &agent_digest(&hash, network))
}

/// Nonces in ms that always rise. One per app run, shared by every executor.
pub struct NonceClock(AtomicU64);

impl NonceClock {
    pub fn new() -> Self {
        NonceClock(AtomicU64::new(0))
    }

    /// max(now_ms, last + 1), stored.
    pub fn next(&self, now_ms: u64) -> u64 {
        let mut last = self.0.load(Ordering::SeqCst);
        loop {
            let next = now_ms.max(last.saturating_add(1));
            match self
                .0
                .compare_exchange(last, next, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => return next,
                Err(seen) => last = seen,
            }
        }
    }
}

impl Default for NonceClock {
    fn default() -> Self {
        NonceClock::new()
    }
}

#[cfg(test)]
#[path = "sign_tests.rs"]
pub(crate) mod tests;
