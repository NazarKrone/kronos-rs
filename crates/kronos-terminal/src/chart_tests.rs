// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

use super::nice_step;

#[test]
fn nice_steps() {
    assert_eq!(nice_step(0.7), 0.5);
    assert_eq!(nice_step(23.0), 20.0);
    assert_eq!(nice_step(80.0), 100.0);
}
