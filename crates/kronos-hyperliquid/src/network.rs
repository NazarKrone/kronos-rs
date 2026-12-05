// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Which Hyperliquid network to talk to, and the one POST helper. Testnet is
//! the default. Only two hosts exist in a normal build; a test build can also
//! reach a local mock on 127.0.0.1, and nothing else.

use std::io::ErrorKind;
use std::time::Duration;

use crate::error::HlError;

const TESTNET_BASE: &str = "https://api.hyperliquid-testnet.xyz";
const MAINNET_BASE: &str = "https://api.hyperliquid.xyz";
/// Sent as the User-Agent header on every request.
const USER_AGENT: &str = "kronos-terminal";
/// Characters of an error answer kept in an `Http` error.
const SNIPPET_CHARS: usize = 200;

/// Budget for one whole request, answer included.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Largest answer accepted, in bytes.
pub const MAX_RESPONSE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Network {
    /// Hyperliquid's practice exchange, with test money.
    #[default]
    Testnet,
    /// Hyperliquid's real exchange, with real money.
    Mainnet,
}

impl Network {
    /// "testnet" or "mainnet", for sentences.
    pub fn name(self) -> &'static str {
        match self {
            Network::Testnet => "testnet",
            Network::Mainnet => "mainnet",
        }
    }

    /// "Testnet" or "Mainnet", for chips.
    pub fn label(self) -> &'static str {
        match self {
            Network::Testnet => "Testnet",
            Network::Mainnet => "Mainnet",
        }
    }

    /// The word a person types to arm real orders on this network.
    pub fn arm_word(self) -> &'static str {
        match self {
            Network::Testnet => "TESTNET",
            Network::Mainnet => "MAINNET",
        }
    }

    /// The `source` field of the signed Agent message.
    pub(crate) fn source(self) -> &'static str {
        match self {
            Network::Testnet => "b",
            Network::Mainnet => "a",
        }
    }
}

/// Where requests go. A normal build can only make the two real ones.
#[derive(Clone, Debug)]
pub struct Endpoint {
    base: String,
    network: Network,
    https_only: bool,
}

impl Endpoint {
    pub fn new(network: Network) -> Self {
        let base = match network {
            Network::Testnet => TESTNET_BASE,
            Network::Mainnet => MAINNET_BASE,
        };
        Endpoint {
            base: base.to_string(),
            network,
            https_only: true,
        }
    }

    /// A local mock for tests: plain http, any base (refused by `post_json`
    /// unless it is 127.0.0.1).
    #[cfg(test)]
    pub(crate) fn mock(base: String, network: Network) -> Self {
        Endpoint {
            base,
            network,
            https_only: false,
        }
    }

    pub fn network(&self) -> Network {
        self.network
    }
}

/// POSTs `body` to base + `path` ("/info" or "/exchange"). 200 gives the
/// answer; 429 `RateLimited`; any other status `Http` with the start of the
/// answer. A transport error is `NotReached` when no connection was made,
/// else `Network`. No error ever holds the request body.
pub(crate) fn post_json(ep: &Endpoint, path: &str, body: &str) -> Result<String, HlError> {
    #[cfg(test)]
    assert!(
        ep.base.starts_with("http://127.0.0.1:"),
        "tests may only reach the local mock"
    );
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .http_status_as_error(false)
        .https_only(ep.https_only)
        .max_redirects(0)
        .user_agent(USER_AGENT)
        .build();
    let agent: ureq::Agent = config.into();
    let url = format!("{}{path}", ep.base);
    let mut resp = agent
        .post(&url)
        .header("Content-Type", "application/json")
        .send(body)
        .map_err(transport)?;
    let status = resp.status().as_u16();
    let text = resp
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .read_to_string()
        .map_err(|e| HlError::Network(e.to_string()));
    match status {
        200 => text,
        429 => Err(HlError::RateLimited),
        _ => Err(HlError::Http {
            status,
            snippet: text
                .unwrap_or_default()
                .chars()
                .take(SNIPPET_CHARS)
                .collect(),
        }),
    }
}

fn transport(e: ureq::Error) -> HlError {
    if before_send(&e) {
        HlError::NotReached(e.to_string())
    } else {
        HlError::Network(e.to_string())
    }
}

/// True only for errors that happen before a connection exists. Everything
/// else, a global timeout and a broken connection included, counts as "the
/// request may have arrived".
fn before_send(e: &ureq::Error) -> bool {
    use ureq::Error as E;
    use ureq::Timeout as T;
    match e {
        E::HostNotFound
        | E::ConnectionFailed
        | E::BadUri(_)
        | E::RequireHttpsOnly(_)
        | E::InvalidProxyUrl
        | E::ConnectProxyFailed(_)
        | E::Timeout(T::Resolve | T::Connect) => true,
        // ureq reports a refused or unroutable connect as plain I/O; these
        // kinds cannot happen once a connection exists.
        E::Io(io) => matches!(
            io.kind(),
            ErrorKind::ConnectionRefused
                | ErrorKind::HostUnreachable
                | ErrorKind::NetworkUnreachable
                | ErrorKind::NetworkDown
                | ErrorKind::AddrNotAvailable
        ),
        _ => false,
    }
}

#[cfg(test)]
#[path = "network_tests.rs"]
mod tests;
