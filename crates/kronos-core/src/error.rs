// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
pub enum CoreError {
    #[error("bar {index}: {reason}")]
    BadBar { index: usize, reason: String },
    #[error("node `{0}` is defined twice")]
    DuplicateNode(String),
    #[error("node `{node}` reads `{missing}`, which does not exist")]
    MissingInput { node: String, missing: String },
    #[error("node `{node}` needs {expected} input(s), got {got}")]
    Arity {
        node: String,
        expected: String,
        got: usize,
    },
    #[error("node `{node}`: {reason}")]
    BadParam { node: String, reason: String },
    #[error("cycle between nodes: {0}")]
    Cycle(String),
    #[error("preset: {0}")]
    BadPreset(String),
}
