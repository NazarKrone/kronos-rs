// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! The text of the in-app Guide page, as data: sections with a title, one
//! lead sentence, then paragraphs, numbered steps or small tables. Written for
//! a reader who has never traded. Every label on screen is spelled as in the
//! code. No drawing code here.

/// One section of the Guide page.
pub struct Section {
    pub title: &'static str,
    /// One sentence under the title.
    pub lead: &'static str,
    pub blocks: &'static [Block],
}

/// A piece of a section, drawn in order.
pub enum Block {
    Para(&'static str),
    /// Numbered steps, in order.
    Steps(&'static [&'static str]),
    /// A small table: a header row, then rows of the same width (2 or 3).
    Table {
        head: &'static [&'static str],
        rows: &'static [&'static [&'static str]],
    },
}

/// The Guide page, in reading order.
pub fn sections() -> &'static [Section] {
    SECTIONS
}

/// The Words list: (term, one-sentence meaning), in alphabetical order. The
/// page draws it as the table of the last section; the tests read it here.
#[cfg(test)]
pub fn words() -> &'static [&'static [&'static str]] {
    WORDS
}

/// The boxes from the node list that the worked example adds, by their name
/// in the list. Only the tests read it, to check the example against the app.
#[cfg(test)]
pub const EXAMPLE_NODES: &[&str] = &["SMA", "Above", "RSI", "Number", "Below"];

const SECTIONS: &[Section] = &[
    Section {
        title: "What this is",
        lead: "KRONOS is a desktop app where you build a trading rule, which says when to buy or sell, and test it on crypto prices.",
        blocks: &[Block::Para(
            "A backtest runs the rule over past prices as if it had traded them, and shows what that would have earned. Every trade in it is a paper trade, made with pretend money, unless you arm real orders.",
        )],
    },
    Section {
        title: "Six words first",
        lead: "These six words appear on almost every screen.",
        blocks: &[Block::Table {
            head: &["Word", "What it means", "Example"],
            rows: &[
                &[
                    "Candle",
                    "One bar on the chart that sums up one time step: the price it opened at, its high, its low and where it closed.",
                    "A 1h candle opens at $100, reaches $104 and $99, and closes at $103. It is green because it closed higher.",
                ],
                &[
                    "Long and short",
                    "A long buys first and gains if the price rises. A short sells first and gains if the price falls.",
                    "Long 1 ETH at $3,000, sell at $3,150: +$150. Short 1 ETH at $3,000, buy back at $2,900: +$100.",
                ],
                &[
                    "Perp",
                    "A perpetual futures contract: it follows the price of a coin, a crypto currency like BTC, and has no end date. This app reads its prices from Hyperliquid, an exchange: a marketplace where trades happen.",
                    "A BTC perp at $90,000 moves with BTC, and you can hold it for an hour or a year.",
                ],
                &[
                    "Stop and target",
                    "A stop is a price where a losing trade closes to cap the loss. A target is a price where a winning trade closes to take the profit.",
                    "Long at $100 with a stop at $97 and a target at $105: a stop-out loses about $3 per coin plus costs. A price jump past the stop loses more.",
                ],
                &[
                    "Fee",
                    "What the exchange charges for a trade, as a share of the trade's size.",
                    "At 0.045%, a $10,000 trade costs $4.50 to open and about $4.50 to close.",
                ],
                &[
                    "Leverage",
                    "How many times larger the position is than the money in the account.",
                    "A $30,000 position on $10,000 is 3x leverage. A 1% price move then changes the account by 3%.",
                ],
            ],
        }],
    },
    Section {
        title: "Your first five minutes",
        lead: "These steps open a built-in strategy and read its result, with no typing.",
        blocks: &[Block::Steps(&[
            "Find the narrow bar on the far left: the left rail. Each icon on it opens a screen, and hovering an icon shows its name.",
            "Click Chart, the third icon on the left rail, which looks like small candles. The chart shows the price as candles.",
            "Find the strategy picker: the box with a strategy name in the second bar from the top. Click it to open the list.",
            "Choose Simple: Pullback in an uptrend. The chart moves to ETH 4h, the market this strategy was built for.",
            "Look under the candles. A blue triangle marks a candle where the rule said yes, and a gold triangle marks where the backtest entered a trade.",
            "Click Results on the left rail. A backtest of the same rule fills the page.",
            "Read four cards first: TOTAL RETURN, MAX DRAWDOWN, PROFIT FACTOR and TRADES. The section Is the result any good explains them.",
            "Click the Stress test tab and read the sentence under each table. Green means the rule held up, gold means it held up only in part, and red means its gain vanished. Grey means too few trades to judge, or no gain in either part.",
            "Click the Monte Carlo tab and read CHANCE OF LOSS. The app built 10,000 new runs by drawing from your trades at random, and counted how many ended below the start. Lower is better: 12.0% means 12 runs in 100 lost money.",
        ])],
    },
    Section {
        title: "The five screens",
        lead: "The left rail opens five screens and this Guide, and Bot settings sits at its bottom.",
        blocks: &[
            Block::Table {
                head: &["Screen", "What it is", "Use it when"],
                rows: &[
                    &[
                        "Chart",
                        "The price as candles, with the strategy's marks on top.",
                        "You want to see where a rule fires and how the price moved.",
                    ],
                    &[
                        "Builder",
                        "A canvas where you join boxes into a rule, with results in a drawer below.",
                        "You want to make or change a strategy.",
                    ],
                    &[
                        "Presets",
                        "The builder with the list of saved strategies in place of the box list.",
                        "You want to open a strategy or start a new one.",
                    ],
                    &[
                        "Results",
                        "The backtest's numbers and charts on a full page, in eight tabs.",
                        "You want to judge a strategy.",
                    ],
                    &[
                        "Options",
                        "Data on options, contracts that pay off when the coin passes a set price, for the coin on the chart, from Bybit or Deribit.",
                        "You want to see at which prices options are open.",
                    ],
                ],
            },
            Block::Para(
                "Bot settings opens a small window with the risk and exit numbers of the active strategy, and where order flow comes from.",
            ),
        ],
    },
    Section {
        title: "Reading the chart",
        lead: "The thin strip left of the candles holds the switches: gold text is on, grey is off.",
        blocks: &[
            Block::Table {
                head: &["Switch", "What it draws", "How to read it"],
                rows: &[
                    &[
                        "BB",
                        "Bollinger bands: a 20-candle moving average of the close, with a line 2 standard deviations above and below. A standard deviation measures how far prices usually swing.",
                        "Price at the lower line is low against the last 20 candles.",
                    ],
                    &[
                        "FIB",
                        "Fibonacci levels: seven lines between the high and low of the 30 candles that end at the right edge of the chart.",
                        "The thicker line sits 61.8% of the way down from the high.",
                    ],
                    &[
                        "SIG",
                        "A blue triangle where every condition turned true.",
                        "Each one is a signal: a moment the rule wanted in.",
                    ],
                    &[
                        "TRD",
                        "Gold triangles at backtest entries and circles at exits.",
                        "A green circle closed with a profit, a red one with a loss.",
                    ],
                    &[
                        "DELTA",
                        "Bars of buying minus selling in each candle, with their running total, the CVD line, on top. Buying here counts traders who took the price on offer, as Order flow in one minute explains.",
                        "Green bars mean more buying than selling.",
                    ],
                    &[
                        "PROF",
                        "A volume profile: bars at the right edge that estimate how much traded at each price in the candles in view.",
                        "Long bars are busy prices, and the line marks the busiest one, the POC (point of control).",
                    ],
                    &[
                        "FP",
                        "A footprint: rows of sell x buy volume inside each candle recorded while the app was open.",
                        "The outlined row traded most. Zoom in until the cells appear.",
                    ],
                    &[
                        "AVWAP",
                        "The VWAP: the average price paid since 00:00 UTC, the start of the day in world time, where busy prices count more. It restarts each day.",
                        "Price above it means the average buyer of the day is in profit. On 1d and 1w candles it restarts on every candle.",
                    ],
                    &[
                        "GEX",
                        "Up to three dashed lines from options data. Green (call gamma) and red (put gamma) mark where options need the most hedging, and white is the gamma flip.",
                        "These lines are estimates, so read them as rough places where options trading is heavy. They are hidden in replay. Options, GEX and DEX in one minute explains them.",
                    ],
                ],
            },
            Block::Para(
                "Under the candles sit the volume bars and the RSI 14 line. RSI is a 0 to 100 score of recent rises against recent falls, where 50 is balanced.",
            ),
            Block::Para(
                "The + and - buttons under the switches zoom in and out. END jumps back to the newest candle.",
            ),
        ],
    },
    Section {
        title: "Building a rule",
        lead: "A rule is a set of boxes joined by wires, read from left to right.",
        blocks: &[
            Block::Para(
                "A box takes numbers in on the dots at its left and sends one answer out of the dot at its right. A wire carries that answer to the next box.",
            ),
            Block::Para(
                "The NODES list holds five groups. DATA gives raw numbers, SIGNAL calculates from them, FILTER compares two numbers and answers true or false, and LOGIC joins true or false answers. RISK lists the fixed risk boxes.",
            ),
            Block::Para(
                "Every strategy ends in three fixed boxes. All met? collects the conditions, and every true or false box wired into it must be true. Risk sizes the trade, and Entry sets the side, the stop and the target.",
            ),
            Block::Para(
                "Worked example: go long when the close is above its 200-candle average and RSI is below 40.",
            ),
            Block::Steps(&[
                "In the top bar, click 4h in the row 1m 5m 15m 1h 4h 1d 1w. Its 5,000 candles of 4 hours give over two years of history.",
                "Click the strategy picker and choose + New strategy at the bottom. The builder opens with one box, Close, which gives each candle's closing price.",
                "In the NODES list on the left, click SMA. If you cannot see a box, type its name in the search box at the top of the list. An SMA box appears in the middle of the canvas.",
                "On the SMA box, click the number next to Length, type 200 and press Enter. The box now gives the average close of the last 200 candles.",
                "Drag from the right dot of Close to the left dot of SMA. The wire feeds the closing prices into the average.",
                "Click Above in the NODES list. Drag from the right dot of Close to the A row of Above, and from the right dot of SMA to its B row. Above is true when A is above B.",
                "Click RSI in the NODES list. Drag from the right dot of Close to the left dot of RSI, and leave its Length at 14.",
                "Click Number in the NODES list. Click the number next to Value, type 40 and press Enter.",
                "Click Below in the NODES list. Drag from RSI to the A row of Below, and from Number to its B row. Below is true when RSI is under 40.",
                "Drag from the right dot of Above to a free left dot of All met?, then do the same for Below. The Needs row of All met? now reads all 2, and its foot shows how many are true now, such as 1 of 2.",
                "Look at the Entry box: Side reads Long. A click on it would switch it to Short.",
                "Click Backtest in the top bar. The results drawer opens under the canvas on the Results tab.",
                "Click Save in the top bar. The strategy is stored as a file, and it is back in Presets the next time you open the app.",
            ]),
        ],
    },
    Section {
        title: "Is the result any good",
        lead: "One backtest is one path through the past, so read it with doubt.",
        blocks: &[
            Block::Table {
                head: &["Card", "What it tells you", "A warning sign"],
                rows: &[
                    &[
                        "TOTAL RETURN",
                        "How much the $10,000 paper account grew or shrank.",
                        "A big return from a handful of trades.",
                    ],
                    &[
                        "MAX DRAWDOWN",
                        "The deepest fall from a high point to a later low. Smaller is better.",
                        "A fall deeper than you could sit through.",
                    ],
                    &[
                        "PROFIT FACTOR",
                        "Money won for every 1.00 lost.",
                        "A value near 1.00, which higher costs can wipe out.",
                    ],
                    &[
                        "TRADES",
                        "How many trades the result rests on.",
                        "A count under about 30, which luck can explain.",
                    ],
                ],
            },
            Block::Para(
                "Monte Carlo replays the same trades thousands of times in a new order or mix. It answers one question: with different luck, how bad could it have got?",
            ),
            Block::Para(
                "The Stress test answers two questions. Does the rule still earn on the newest 30% of the candles? Does it still earn when fees and slippage double or triple?",
            ),
            Block::Para(
                "Past profit is no promise. The ten built-in strategies were picked after the fact, and eight of them are shorts tested in a period that ended in a falling market.",
            ),
            Block::Para("Funding in backtests is a flat estimate, and real funding can differ."),
        ],
    },
    Section {
        title: "Order flow in one minute",
        lead: "Order flow counts how much the takers bought and how much they sold.",
        blocks: &[
            Block::Para(
                "Every trade has two sides. The taker accepts the price on offer because it is in a hurry, and the maker is the side whose waiting order was filled.",
            ),
            Block::Para(
                "Delta is taker buying minus taker selling in one candle. CVD, cumulative volume delta, is the running total of delta.",
            ),
            Block::Para(
                "A footprint splits one candle by price, and each row shows sell volume x buy volume at that price.",
            ),
            Block::Para(
                "Hyperliquid, where the candles come from, publishes no history of how much takers bought and sold in each candle. So by default the delta bars and the CVD line read it from Binance futures, with years of history.",
            ),
            Block::Para(
                "Binance is a different and bigger exchange than Hyperliquid. Read its bars as the main flow of the whole market. A candle Binance has no match for stays empty, and nothing is estimated.",
            ),
            Block::Para(
                "The footprint is still recorded only while the app is open, from Hyperliquid trades. Leave the app open on a coin and that record grows minute by minute.",
            ),
            Block::Para(
                "To use this app's own record for the delta bars too, pick Recorded here in Bot settings. The volume profile is built from the candles in view, as an estimate, so it covers older candles as well.",
            ),
        ],
    },
    Section {
        title: "Options, GEX and DEX in one minute",
        lead: "An option is the right, without the duty, to buy or sell a coin at a set price by a set date.",
        blocks: &[
            Block::Para(
                "That set price is the strike, and the date is the expiry. A call pays out at expiry when the price is above its strike, so its value tends to rise as the price rises. A put is the mirror: it pays out below its strike and tends to gain as the price falls.",
            ),
            Block::Para("The price paid for an option is its premium."),
            Block::Para(
                "Open interest is how many contracts are open right now. Hyperliquid lists no options, so the Options page reads Bybit or Deribit.",
            ),
            Block::Para(
                "An option's delta is how much its value moves when the coin's price moves by $1. Gamma is how fast that delta changes.",
            ),
            Block::Para(
                "Dealers are the firms on the other side of traders' option trades. To protect themselves they buy or sell the coin itself, which is called hedging.",
            ),
            Block::Para(
                "GEX, gamma exposure, estimates how many dollars of the coin dealers would have to trade if the price moved 1%. The gamma flip is the price where that estimate changes sign, so the dealers' trading changes direction.",
            ),
            Block::Para(
                "DEX, delta exposure, is the delta of all open options in dollars, calls counted plus and puts minus. Net drift is the day's running total of option premium: a taker buy adds and a taker sell subtracts.",
            ),
            Block::Para(
                "The GEX switch on the chart draws up to three of these as dashed lines. Green marks the strike with the most call gamma, red the strike with the most put gamma, and white the gamma flip.",
            ),
            Block::Para(
                "The lines use the source and the expiries picked on the Options page. A level the data does not have is not drawn.",
            ),
            Block::Para("Three limits to keep in mind:"),
            Block::Para(
                "GEX is a model: it assumes dealers own the calls and sold the puts, and for crypto that is a guess. DEX counts every open option as if it were held long, because who holds which side is unknown.",
            ),
            Block::Para(
                "Deribit's open interest is 8 hours old. Deribit says so in its own documentation, and Bybit is the default source.",
            ),
            Block::Para(
                "Net drift is one exchange's flow. It shows what takers paid for, and nothing about who holds what.",
            ),
        ],
    },
    Section {
        title: "Real orders on Hyperliquid",
        lead: "KRONOS can send real orders to Hyperliquid through an API wallet, a key that trades one account.",
        blocks: &[
            Block::Para(
                "An API wallet is a second key that your Hyperliquid account approves to place trades for it. Hyperliquid's docs give API wallets no withdraw action, but a leaked key can still lose money through trades.",
            ),
            Block::Para(
                "Real orders are off at every start, and nothing about them is saved. KRONOS keeps the key in memory only. This part is experimental: the signing is checked against Hyperliquid's official test cases, but this release has not sent a real order yet, so start on Testnet.",
            ),
            Block::Steps(&[
                "On Hyperliquid's testnet site, app.hyperliquid-testnet.xyz, open the API page, make an API wallet and copy its private key.",
                "Open Bot settings at the bottom of the left rail and click Real orders.",
                "Paste the key in API wallet key and click Use key.",
                "Leave Network on Testnet, set Max order, type TESTNET and click Arm real orders.",
                "Enter real trade now sends real testnet orders. Stop real orders turns them off.",
            ]),
            Block::Para(
                "Test money comes from Hyperliquid's testnet faucet, which asks for an earlier mainnet deposit from the same address. To stop an API wallet for good, make a new one with the same name on the API page, which drops the old one.",
            ),
        ],
    },
    Section {
        title: "What this app does not do",
        lead: "KRONOS stays inside these limits.",
        blocks: &[
            Block::Para(
                "It sends no real order unless you arm real orders in the Real orders window. Until then Manual and Auto (paper) trade with pretend money only.",
            ),
            Block::Para(
                "It has no footprint from before you first opened it. Older order flow comes from Binance futures, a different exchange.",
            ),
            Block::Para(
                "It makes no promise. A backtest shows the past, and funding in backtests is a flat estimate.",
            ),
            Block::Para(
                "It has no market-wide options view. It shows one exchange at a time and does not know who holds which side.",
            ),
            Block::Para(
                "It has no liquidation data. The Liquidations box exists, but the exchange publishes no market-wide stream, so it stays empty.",
            ),
            Block::Para("It gives no advice. Nothing in it says what to buy or sell."),
        ],
    },
    Section {
        title: "Words",
        lead: "Every trading word in this guide and in the help texts, from A to Z.",
        blocks: &[Block::Table {
            head: &["Word", "Meaning"],
            rows: WORDS,
        }],
    },
];

const WORDS: &[&[&str]] = &[
    &[
        "API wallet",
        "A key made on Hyperliquid that can place trades for one account. Hyperliquid's docs list no withdraw action for it.",
    ],
    &[
        "ATR",
        "Average true range: the average size of a candle's full move over recent candles, in dollars.",
    ],
    &[
        "Backtest",
        "A test that runs a rule over past candles as if it had traded them, with costs taken off.",
    ],
    &[
        "Basis point",
        "One hundredth of a percent, so 2 bps is 0.02%.",
    ],
    &[
        "Bid and ask",
        "The bid is the best price a buyer offers right now, and the ask is the best price a seller asks.",
    ],
    &[
        "Block trade",
        "A large trade agreed between two parties and then reported to the exchange.",
    ],
    &[
        "Bollinger bands",
        "Lines a set number of standard deviations above and below a moving average.",
    ],
    &[
        "Breakeven",
        "The point where a trade or a strategy neither gains nor loses.",
    ],
    &[
        "Call",
        "An option that pays out at expiry when the coin's price is above its strike, so its value tends to rise with the price.",
    ],
    &[
        "Calmar ratio",
        "The yearly return divided by the max drawdown.",
    ],
    &[
        "Candle",
        "One bar on the chart with the open, high, low and close price of one time step.",
    ],
    &[
        "Coin",
        "A crypto currency, like BTC or ETH, that the app shows prices for.",
    ],
    &[
        "Condition",
        "A true or false box wired into All met?, and every condition must be true for the rule to fire.",
    ],
    &[
        "Curve-fit",
        "Tuned so closely to past candles that it only fits their accidents and would likely fail on new ones.",
    ],
    &[
        "CVD",
        "Cumulative volume delta: the running total of delta, candle after candle.",
    ],
    &[
        "Dealer",
        "A firm on the other side of traders' option trades that buys or sells the coin to offset that risk.",
    ],
    &[
        "Delta",
        "In order flow, taker buying minus taker selling; for an option, how much its value moves when the coin's price moves by $1.",
    ],
    &[
        "DEX",
        "Delta exposure: the delta of all open options in dollars, calls counted plus and puts minus.",
    ],
    &[
        "Drawdown",
        "A fall of the account from its highest point so far to a later low, in percent.",
    ],
    &[
        "Edge",
        "A real advantage that makes a rule earn more than it loses over many trades.",
    ],
    &[
        "Equity",
        "The value of the account, including the profit or loss of any open trade.",
    ],
    &[
        "Exchange",
        "A marketplace where trades happen, like Hyperliquid, Bybit or Deribit.",
    ],
    &[
        "Expectancy",
        "The average result per trade, wins and losses together.",
    ],
    &["Expiry", "The date an option ends."],
    &[
        "Fee",
        "What the exchange charges for a trade, as a share of its size.",
    ],
    &[
        "Fibonacci levels",
        "Lines at set fractions, like 38.2% and 61.8%, of the way between a recent high and low.",
    ],
    &[
        "Fill",
        "The price and size at which an order was actually traded.",
    ],
    &[
        "Footprint",
        "Buy and sell volume at each price inside one candle.",
    ],
    &[
        "Funding",
        "A payment between longs and shorts on a perp, made every hour, that keeps the perp's price near the coin's price.",
    ],
    &[
        "Futures",
        "A contract to buy or sell a coin at a set price on a later date.",
    ],
    &[
        "Gamma",
        "How fast an option's delta changes when the coin's price moves.",
    ],
    &[
        "Gamma flip",
        "The price where net GEX changes from positive to negative, or back.",
    ],
    &[
        "GEX",
        "Gamma exposure: an estimate of how many dollars of the coin dealers would trade to stay hedged after a 1% move.",
    ],
    &[
        "Hedge",
        "A trade that offsets the risk of another position.",
    ],
    &[
        "Leverage",
        "Position size divided by the money in the account, so a $30,000 position on $10,000 is 3x.",
    ],
    &[
        "Liquidation",
        "A forced close of a position by the exchange when its losses use up the money behind it.",
    ],
    &[
        "Long",
        "A trade that buys first and gains if the price rises.",
    ],
    &["Mainnet", "Hyperliquid's real exchange, with real money."],
    &[
        "Maker",
        "The side of a trade whose waiting order was filled by someone else.",
    ],
    &[
        "Monte Carlo",
        "Replaying the same trades many times in a random order or mix to see the range of outcomes.",
    ],
    &[
        "Moving average",
        "The average of the last N candles, worked out again on every new candle.",
    ],
    &[
        "Net drift",
        "The day's running total of option premium, where taker buys add and taker sells subtract.",
    ],
    &[
        "Notional",
        "The full dollar size of a position: the number of coins times the price.",
    ],
    &[
        "Open interest",
        "How many futures or option contracts are open right now.",
    ],
    &[
        "Option",
        "A contract that gives the right, without the duty, to buy or sell a coin at a set price by a set date.",
    ],
    &[
        "Option chain",
        "The list of all options on a coin, with their strikes and expiries.",
    ],
    &[
        "Order flow",
        "How much takers bought and sold, candle by candle.",
    ],
    &[
        "Out of sample",
        "Candles a rule was not tuned on, kept apart to check it.",
    ],
    &[
        "Paper trade",
        "A pretend trade with pretend money, never sent to an exchange.",
    ],
    &[
        "Perp",
        "A perpetual futures contract: a contract that follows a coin's price and has no end date.",
    ],
    &[
        "POC",
        "Point of control: the price with the most volume in a volume profile.",
    ],
    &[
        "Position",
        "A trade that is open: coins bought or sold and not yet closed.",
    ],
    &["Premium", "The price paid for an option."],
    &[
        "Profit factor",
        "Money won divided by money lost, where above 1.00 is a profit.",
    ],
    &[
        "Put",
        "An option that pays out at expiry when the coin's price is below its strike, so its value tends to rise as the price falls.",
    ],
    &[
        "R",
        "The planned loss of a trade if its stop is hit, so +2 R is a gain twice that size.",
    ],
    &[
        "Risk of ruin",
        "The share of simulated paths that fell as far as the ruin level you set.",
    ],
    &[
        "RSI",
        "Relative strength index: a 0 to 100 score of recent rises against recent falls, where 50 is balanced.",
    ],
    &[
        "Sharpe ratio",
        "The average return divided by how much returns swing, scaled to a year.",
    ],
    &[
        "Short",
        "A trade that sells first and gains if the price falls.",
    ],
    &[
        "Signal",
        "A candle where every condition of a rule is true.",
    ],
    &[
        "Slippage",
        "The gap between the price you wanted and the price you got.",
    ],
    &[
        "SMA",
        "Simple moving average: the plain average of the last N values.",
    ],
    &[
        "Sortino ratio",
        "Like the Sharpe ratio, but only falls count as swing.",
    ],
    &[
        "Spot price",
        "The coin's price right now, for buying the coin itself.",
    ],
    &[
        "Standard deviation",
        "A measure of how far values usually sit from their average.",
    ],
    &[
        "Stop",
        "A price where a losing trade is closed to cap the loss.",
    ],
    &["Strike", "The set price written into an option."],
    &[
        "Taker",
        "The side of a trade that accepts the price on offer, in a hurry, and pays a higher fee than the waiting side.",
    ],
    &[
        "Target",
        "A price where a winning trade is closed to take the profit.",
    ],
    &[
        "Testnet",
        "Hyperliquid's practice exchange, with test money.",
    ],
    &[
        "UTC",
        "Coordinated Universal Time, the world clock the app uses for every date.",
    ],
    &[
        "Volume",
        "How much of the coin was traded in a candle or a period.",
    ],
    &[
        "Volume profile",
        "Bars that estimate how much traded at each price over a stretch of candles.",
    ],
    &[
        "VWAP",
        "Volume-weighted average price: the average price paid, where prices with more volume count more.",
    ],
    &[
        "Win rate",
        "The share of trades that made money after costs.",
    ],
];

#[cfg(test)]
#[path = "guide_text_tests.rs"]
mod tests;
