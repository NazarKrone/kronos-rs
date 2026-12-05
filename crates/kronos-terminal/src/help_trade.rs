// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Hover texts of the Real orders window and of the labels that change while
//! real orders are armed. A child module of `help`.

use super::Table;

pub(crate) const CONTROLS: Table = &[
    (
        "Bot settings > Real orders",
        "Opens the Real orders window, where you can let KRONOS send real orders to Hyperliquid with an API wallet key.",
    ),
    (
        "API wallet key",
        "The private key of an API wallet made on Hyperliquid's API page. Hyperliquid's docs give API wallets no withdraw action, and KRONOS keeps the key in memory only.",
    ),
    (
        "Use key",
        "Checks the format of the key and keeps it in memory until you click Forget key or close the app, then empties the box. The key is never saved, logged or shown.",
    ),
    (
        "Forget key",
        "Wipes the key from memory and turns real orders off.",
    ),
    (
        "Network > Testnet",
        "Real orders go to testnet, Hyperliquid's practice exchange with test money. Testnet is chosen first at every start.",
    ),
    (
        "Network > Mainnet",
        "Real orders go to mainnet, Hyperliquid's real exchange, with real money. Arming then needs the word MAINNET.",
    ),
    (
        "Max order $",
        "The most one real order may be worth, in dollars. KRONOS cuts every real order to this size, and it starts at $25 every time the app opens.",
    ),
    (
        "Type to arm",
        "Type the network name in capitals, TESTNET or MAINNET, so real orders can never start by one stray click.",
    ),
    (
        "Arm real orders",
        "Asks Hyperliquid whether the key is an API wallet and of which account, then turns real orders on. They stay on until you click Stop real orders, change the network, load a new key, forget the key or close the app. KRONOS also turns them off by itself after an unclear answer, an account refusal, 3 refusals in a row or 20 orders.",
    ),
    (
        "Stop real orders",
        "Turns real orders off at once. An order already on its way can still fill.",
    ),
    (
        "Auto may send real orders",
        "When ticked and real orders are armed, Auto mode sends real orders by itself. Unticked, Auto stays on paper, and it unticks itself whenever real orders turn off.",
    ),
    (
        "REAL",
        "Real orders are armed: Enter real trade sends signed orders to the network named here. Paused means the chart is in replay or not current, so entries stay on paper.",
    ),
    (
        "Auto (real)",
        "In Auto (real) mode the app sends a real order by itself when all conditions are met on a candle that closed under a minute ago. Each order is at most Max order dollars, and never in replay.",
    ),
    (
        "Enter real trade",
        "Sends a real order to Hyperliquid at about the current price, sized by the strategy's Risk box and cut to Max order. KRONOS sends only the entry, with no stop and no target.",
    ),
];
