// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! Plain explanations for everything a person can point at: the chart
//! switches, the result tabs, every card, the labelled controls and a tip per
//! screen. Written for a reader who has never traded. Data only, no drawing.
//!
//! Keys are the text on screen, spelled exactly. A control inside a labelled
//! group, card or window is keyed "Group > Label" (for example "Risk > Max
//! leverage"), so a label that appears in two places has two keys. Controls
//! with no text of their own (the price, the status dot, the icon buttons)
//! get a short descriptive key: "Price", "Feed status", "Status dot",
//! "Download", "Upload", "Strategy name", "Snapshot status".

/// The five screens of the left rail that have a tip. The Guide has none.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Chart,
    Builder,
    Presets,
    Results,
    Options,
}

/// One or two sentences: what the screen is and the first thing to do on it.
pub fn tip(s: Screen) -> &'static str {
    match s {
        Screen::Chart => {
            "The chart shows the coin's price as candles, one bar per time step, and marks where your strategy, a set of trading rules, would trade. Pick the strategy in the second bar from the top, and use the switches left of the candles to show lines, such as GEX for option levels."
        }
        Screen::Builder => {
            "The builder is a canvas where you make a strategy from boxes joined by lines, called wires. Open a built-in strategy from the box in the second bar to see one, or pick + New strategy in that box to start your own."
        }
        Screen::Presets => {
            "Presets is the list of saved strategies: the ten built-in ones and your own. Click one to open it, or click + New strategy to start an empty one."
        }
        Screen::Results => {
            "Results shows how the strategy would have done on past candles, with trading costs already taken off. Start with four of the cards: TOTAL RETURN, MAX DRAWDOWN, PROFIT FACTOR and TRADES."
        }
        Screen::Options => {
            "The Options page shows data on options, contracts that pay off when the coin passes a set price, from Bybit or Deribit. The figures are estimates, so read the grey note under the title first."
        }
    }
}

/// Explanation of a chart switch in the side strip, by its name on screen.
pub fn switch(name: &str) -> Option<&'static str> {
    find(SWITCHES, name)
}

/// Explanation of a metric card, by its label on screen (capitals included).
pub fn card(label: &str) -> Option<&'static str> {
    find(CARDS, label)
}

/// Explanation of a results tab, by its name on screen.
pub fn tab(name: &str) -> Option<&'static str> {
    find(TABS, name)
}

/// Explanation of a labelled control or read-out. See the module note for keys.
pub fn control(name: &str) -> Option<&'static str> {
    find(CONTROLS, name).or_else(|| find(trade::CONTROLS, name))
}

fn find(table: &[(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

type Table = &'static [(&'static str, &'static str)];

#[path = "help_trade.rs"]
mod trade;

const SWITCHES: Table = &[
    (
        "BB",
        "Bollinger bands: the average close of the last 20 candles, with a line 2 standard deviations above and below it. Price near the lower line is low against those 20 candles. A wide gap between the lines means prices have swung hard.",
    ),
    (
        "FIB",
        "Fibonacci levels: seven lines between the high and the low of the 30 candles that end at the right edge of the chart. They sit 0%, 23.6%, 38.2%, 50%, 61.8%, 78.6% and 100% of the way down from the high, and the 61.8% line is thicker. Zoomed in close, some of those 30 candles are off screen.",
    ),
    (
        "SIG",
        "Signals: a blue triangle under each candle where every condition of the strategy turned true. One triangle marks the start of a run of true candles.",
    ),
    (
        "TRD",
        "Trades: a gold triangle under each candle where the backtest entered, and a circle where it exited. A green circle closed with a profit, a red one with a loss. White triangles mark your own entries, paper or real.",
    ),
    (
        "DELTA",
        "Delta bars under the candles: buying minus selling in each candle, counting the traders who took the price on offer (takers). The CVD line on top is their running total, and green bars mean more buying than selling. By default they come from Binance futures with full history, and Bot settings can switch to this app's own recording.",
    ),
    (
        "PROF",
        "Volume profile: bars at the right edge that estimate how much traded at each price in the candles in view. Each candle's volume is spread evenly from its low to its high. Long bars are busy prices, and the line marks the busiest one, the POC.",
    ),
    (
        "FP",
        "Footprint: each candle recorded while the app was open, split into price rows of sell x buy volume. The row that traded most has an outline. Zoom in with + until the cells appear.",
    ),
    (
        "AVWAP",
        "Anchored VWAP: the average price paid since 00:00 UTC, weighted by volume, restarting each day and empty until the first new day begins. Price above the line means the average buyer of the day is in profit; on 1d and 1w candles it shows each candle's own average price. If the line is off screen, a note at the chart edge gives its value.",
    ),
    (
        "GEX",
        "Dashed lines from options data: green marks the call strike and red the put strike where dealers would trade the most coin to offset risk. White marks the gamma flip, where that trading changes direction; dealers are the firms on the other side of option trades. The lines follow the source and expiries picked on the Options page and hide in replay; they are estimates, and a missing level is not drawn.",
    ),
];

const TABS: Table = &[
    (
        "Results",
        "The main numbers of the backtest as cards: return, drawdown, win rate, costs and more. Start here.",
    ),
    (
        "Equity",
        "The value of the paper account at each candle close, open trades included. It starts at $10,000. A line that climbs in steps with shallow dips is steadier than one big jump.",
    ),
    (
        "Drawdown",
        "How far the account sat below its best level so far, in percent, at each candle. 0% means a new high. The lowest point of this line is MAX DRAWDOWN.",
    ),
    (
        "PnL Dist",
        "A bar chart of trade results, as a percent of the account before each trade. Bars right of zero are green and bars left of zero red; a bar next to zero can hold both. The number on a bar counts the trades in it.",
    ),
    (
        "Monthly",
        "The return of each UTC calendar month in a grid, green for up and red for down. Only months inside the chosen range are shown.",
    ),
    (
        "Trades",
        "The newest 300 trades in a list, newest first: entry time in UTC, side, prices, exit reason, fees, net result and R. Export CSV writes every trade and the equity curve as two files in ./exports.",
    ),
    (
        "Monte Carlo",
        "Replays the backtest's trades thousands of times in a random order or mix. It shows how good or bad the same trades could have looked with different luck.",
    ),
    (
        "Stress test",
        "Two checks of the same rules. Out of sample compares the first 70% of candles with the last 30%. Cost stress runs it again with fees and slippage doubled and tripled.",
    ),
];

const CARDS: Table = &[
    (
        "TOTAL RETURN",
        "The change in the paper account over the test, as a percent of the $10,000 start. +12.00% means it ended at $11,200. Fees, slippage and funding are already taken off.",
    ),
    (
        "SHARPE",
        "The Sharpe ratio: the average gain per candle divided by how much those gains swing, scaled to a year. A higher number means steadier gains. It reads under 7 days until the candles cover a week.",
    ),
    (
        "SORTINO",
        "The Sortino ratio: like SHARPE, but only the falls count as swing. A higher number means smaller falls for the same gain. It needs 7 days of candles.",
    ),
    (
        "MAX DRAWDOWN",
        "The deepest fall of the account from a high to a later low, marked at each candle close. 8.00% means the account once sat 8% below its best level so far. Smaller is better.",
    ),
    (
        "CALMAR",
        "The Calmar ratio: the yearly return divided by MAX DRAWDOWN, with the test's return scaled to a year in a straight line. 2.00 means a yearly gain twice the deepest fall, and higher is better. Like SHARPE, it reads under 7 days until the candles cover a week.",
    ),
    (
        "WIN RATE",
        "The share of trades that closed with a profit after costs. 45.00% means 45 of every 100 trades made money. A trade that ends at exactly zero counts as a loss.",
    ),
    (
        "PROFIT FACTOR",
        "Money won divided by money lost, over all trades. A profit factor of 1.50 means 1.50 won for every 1.00 lost. Below 1.00 the strategy lost money, and no losses means no trade lost.",
    ),
    (
        "TRADES",
        "How many trades the backtest closed in the chosen range. Under about 30 is a small sample, because a few lucky trades can make the whole result.",
    ),
    (
        "EXPECTANCY",
        "Expectancy: the average trade result, as a percent of the account right before that trade. +0.20% means each trade added 0.2% on average, wins and losses together.",
    ),
    (
        "AVG WIN",
        "The average result of the winning trades, as a percent of the account before each one. +1.50% means a typical win added 1.5%.",
    ),
    (
        "AVG LOSS",
        "The average result of the other trades, as a percent of the account before each one. -0.80% means a typical loss took 0.8%. Trades that ended at zero count here.",
    ),
    (
        "AVG DURATION",
        "How long a trade stayed open on average, from the open of the entry candle to the end of the exit candle. 6.0h is six hours and 3d is three days.",
    ),
    (
        "MAX WIN STREAK",
        "The most winning trades in a row. 5 means five wins once came back to back.",
    ),
    (
        "MAX LOSS STREAK",
        "The most losing trades in a row. A long losing run is hard to sit through, and the future can bring a longer one.",
    ),
    (
        "NET P&L",
        "Profit and loss of all closed trades in dollars, after fees, slippage and funding. +$1,200 means the closed trades added $1,200 to the account.",
    ),
    (
        "FEES PAID",
        "All trading fees in dollars, on entry and exit of every trade. The backtest charges the taker fee, 0.045% of the trade's size, on each side. Lower is better, since high fees eat a small gain.",
    ),
    (
        "FUNDING",
        "Funding paid in dollars over all trades. A positive number was paid and shows red; a negative number was received. The backtest uses a flat 0.01% per 8 hours, paid by longs to shorts.",
    ),
    (
        "BREAKEVEN WR",
        "The breakeven win rate: the win rate this strategy needs to break even, given its average win and loss in dollars. An average win of $200 and loss of $100 needs 33.33%. A WIN RATE above it made money.",
    ),
    (
        "AVG R",
        "The average trade result in R, after costs. R is the loss the stop was set to take. +0.30 R means each trade made 0.3 times that planned loss on average.",
    ),
    (
        "CANDLES",
        "How many candles the backtest ran on inside the chosen range. A candle is one bar of the chart for one time step.",
    ),
    (
        "SPAN",
        "The time from the first to the last candle of the test. 90d means 90 days.",
    ),
    (
        "FINAL RETURN, EVERY PATH",
        "With Shuffle and every trade kept, all paths end at this same return. Only the order of the trades changes, so read the drawdown cards beside it.",
    ),
    (
        "MILD MAX DD (5%)",
        "A mild case for the deepest fall. Only 5% of the simulated paths had a smaller max drawdown than this.",
    ),
    (
        "MEDIAN MAX DD",
        "The middle max drawdown of all simulated paths. Half the paths fell less than this and half fell more.",
    ),
    (
        "BAD MAX DD (95%)",
        "A bad case for the deepest fall. 95% of simulated paths fell less than this, so 1 path in 20 fell further.",
    ),
    (
        "WORST MAX DD",
        "The deepest fall in any simulated path. It is the worst of thousands of paths, so it is rare.",
    ),
    (
        "RISK OF RUIN",
        "Risk of ruin: the share of simulated paths that fell as far as the Ruin at setting. 2.0% at 50% DD means 2 paths in 100 fell 50% from a peak.",
    ),
    (
        "MEDIAN LOSS STREAK",
        "The middle value of the longest losing run in each simulated path. Half the paths had a shorter longest run, and shorter runs are easier to sit through.",
    ),
    (
        "LOSS STREAK (95%)",
        "95% of simulated paths had a longest losing run at or below this many trades. 1 path in 20 had a longer one.",
    ),
    (
        "BACKTEST MAX DD, BY TRADE",
        "The real backtest's deepest fall, counted trade by trade the way the simulations count it. It can differ from MAX DRAWDOWN, which is marked at every candle close.",
    ),
    (
        "BACKTEST DD vs SIMS",
        "Where the real drawdown ranks among the simulated ones. Deeper than 10% of paths means 90% of paths fell further, so the real trade order was kind. It reads n/a when the paths skip trades or use a different count.",
    ),
    (
        "MEDIAN RETURN",
        "The middle final return of all simulated paths. Half the paths ended higher and half lower.",
    ),
    (
        "BAD CASE (5%)",
        "Only 5% of simulated paths ended below this return. 1 path in 20 did worse.",
    ),
    (
        "GOOD CASE (95%)",
        "95% of simulated paths ended below this return. 1 path in 20 did better.",
    ),
    (
        "CHANCE OF LOSS",
        "The share of simulated paths that ended below the starting balance. 12.0% means 12 paths in 100 lost money.",
    ),
    (
        "BACKTEST RETURN",
        "The real backtest's final return, from its trades in their real order. Compare it with MEDIAN RETURN to see how lucky the real order was.",
    ),
    (
        "NET GEX PER 1% MOVE",
        "Net gamma exposure: an estimate, in dollars, of how much of the coin option dealers would trade to stay hedged if the price moved 1%. Positive means they would sell into a rise and buy into a fall. It is a model that assumes dealers are long calls and short puts.",
    ),
    (
        "GAMMA FLIP",
        "The price where net GEX changes sign, searched from 30% below to 30% above the spot price. It reads none in range when the sign never changes there. It comes from the same model.",
    ),
    (
        "NET DEX",
        "Net delta exposure: how many dollars of the coin all open options act like, calls counted plus and puts minus. +$50M means they behave like $50M of the coin held long. Who holds which side is unknown.",
    ),
    (
        "CALL OPEN INTEREST",
        "How many call options are open in the expiries picked, counted in coins. A call pays out at expiry when the price is above its strike, so its value tends to rise as the price rises.",
    ),
    (
        "PUT OPEN INTEREST",
        "How many put options are open in the expiries picked, counted in coins. A put pays out at expiry when the price is below its strike, so its value tends to rise as the price falls.",
    ),
    (
        "TOP GAMMA STRIKES",
        "The strike with the most call gamma exposure, then the strike with the most put gamma exposure. A strike is the set price written into an option. These are the two prices where the model puts the most hedging.",
    ),
];

const RISK_PCT: &str = "The share of the account one stop-out may lose, fees included. 0.50 means 0.5%, which is $50 on a $10,000 account.";
const MAX_LEV: &str = "Leverage is position size divided by the money in the account. This caps it: 3.0 allows at most a $30,000 position on $10,000.";
const MAX_NOTIONAL: &str = "The largest position allowed in dollars, whatever the leverage allows. Notional is the full dollar size of a position.";
const DAILY_STOP: &str = "No new entries for the rest of the UTC day once the account has lost this much since the day began. 3.0 means a 3% loss.";
const STOP_ATR: &str = "How far the stop sits from the entry, in ATRs. ATR is the average size of a candle's move over the last 14 candles. 1.50 with an ATR of $40 puts the stop $60 away.";
const TARGET_ATR: &str = "How far the profit target sits from the entry, in ATRs. 2.50 with an ATR of $40 puts the target $100 away.";
const MAX_BARS: &str = "The longest a trade may stay open, in candles. When the time runs out, the trade closes at that candle's close.";

const CONTROLS: Table = &[
    // Market bar.
    (
        "Coin",
        "The coin picker chooses the market on the chart. BTC, ETH, SOL, HYPE, XRP and DOGE are listed; type another name in the box below them and press Enter.",
    ),
    (
        "Price",
        "The last price in US dollars, in gold. With the live feed on it is the latest trade; in replay or offline it is the last closed candle's close.",
    ),
    (
        "24h",
        "The price change over the last 24 hours, in percent. +2.10% 24h means the price is 2.1% higher than a day ago. Green is up and red is down.",
    ),
    (
        "Funding",
        "Funding is a payment between longs and shorts on a perp, shown here per hour. A positive rate means longs pay shorts. At 0.0013%/h a $10,000 long pays $0.13 an hour.",
    ),
    (
        "OI",
        "Open interest: the dollar value of all perp positions open on this coin right now.",
    ),
    (
        "24h vol",
        "Volume: the dollar value of everything traded in this perp over the last 24 hours.",
    ),
    (
        "Feed status",
        "The dot and text say where prices come from: Live (green) is the live stream with bid and ask, and Polling (gold) means it is still connecting. Cached (grey) is the last saved load, Loading (grey) is the first load, and Offline (red) means loading failed. Replay (gold) means you are stepping through past candles.",
    ),
    (
        "Replay",
        "Replay steps through past candles one at a time, starting 60% of the way into the loaded history. The chart then shows only what was known at that candle. Use the arrow keys or the replay bar.",
    ),
    (
        "1m",
        "Candle size of 1 minute: each candle covers one minute. The app loads the newest 5,000 candles, about 3.5 days.",
    ),
    (
        "5m",
        "Candle size of 5 minutes. The newest 5,000 candles cover about 17 days.",
    ),
    (
        "15m",
        "Candle size of 15 minutes. The newest 5,000 candles cover about 52 days.",
    ),
    (
        "1h",
        "Candle size of 1 hour. The newest 5,000 candles cover about 208 days.",
    ),
    (
        "4h",
        "Candle size of 4 hours. The newest 5,000 candles cover about 2.3 years, and all ten built-in strategies use it.",
    ),
    (
        "1d",
        "Candle size of 1 day. The app asks for the newest 5,000 candles and gets as many as the exchange has.",
    ),
    (
        "1w",
        "Candle size of 1 week. The app asks for the newest 5,000 candles and gets as many as the exchange has.",
    ),
    // Strategy bar, replay bar, banner, chart strip and footer.
    (
        "Strategy",
        "The strategy picker lists every strategy: the ten built-in ones and any you saved. Picking one moves the chart to the market it was built for.",
    ),
    (
        "+ New strategy",
        "Starts an empty strategy on the market on screen and opens it in the builder. It holds one price box and no condition, so nothing runs until you wire one.",
    ),
    (
        "Manual",
        "In Manual mode the app makes a trade only when you click Enter trade. It is a paper trade, with pretend money, unless real orders are armed.",
    ),
    (
        "Auto (paper)",
        "In Auto (paper) mode the app makes a paper entry by itself when all conditions are met on a new closed candle. It acts on the live feed only, never in replay.",
    ),
    (
        "Alerts",
        "When Alerts is ticked, a gold banner appears once all conditions are met on the last closed candle. The banner offers Enter trade and Skip.",
    ),
    (
        "Signal now",
        "The signal chip counts the strategy's conditions that are true on the last closed candle. Signal now, 2 of 3 met means one is still false. It turns gold when all are met.",
    ),
    (
        "Enter trade",
        "Makes a paper entry at the last closed candle's close, sized by the strategy's Risk box. A white triangle marks it on the chart. Nothing goes to an exchange.",
    ),
    (
        "Skip",
        "Hides the signal banner for this candle without a trade.",
    ),
    ("Back", "Steps the replay back one candle."),
    ("Forward", "Steps the replay forward one candle."),
    ("Forward 10", "Steps the replay forward ten candles."),
    (
        "Exit replay",
        "Leaves replay and returns to the live chart.",
    ),
    ("+", "Zooms the chart in, so fewer candles fill the view."),
    ("-", "Zooms the chart out, so more candles fill the view."),
    ("END", "Jumps back to the newest candle."),
    (
        "Signals",
        "The bottom bar lists the strategy's conditions by number and the app's last message. The key on the right names the triangle colours.",
    ),
    // Left rail and the Bot settings window.
    (
        "Builder",
        "Opens the builder with the list of boxes on the left.",
    ),
    (
        "Presets",
        "Opens the builder with the list of saved strategies on the left.",
    ),
    ("Chart", "Opens the price chart."),
    ("Results", "Opens the backtest results on a full page."),
    (
        "Options",
        "Opens the Options page for the coin on the chart.",
    ),
    (
        "Bot settings",
        "A small window with the risk and exit numbers of the active strategy, the slippage used in tests, and where order flow comes from. A change runs the backtest again at once.",
    ),
    (
        "Bot settings > Risk per trade",
        "The share of the account one stop-out may lose, written as a fraction. 0.0050 means 0.5%, which is $50 on $10,000.",
    ),
    ("Bot settings > Max leverage", MAX_LEV),
    ("Bot settings > Max notional $", MAX_NOTIONAL),
    (
        "Bot settings > Daily loss stop",
        "No new entries for the rest of the UTC day after this loss, written as a fraction. 0.030 means 3%.",
    ),
    ("Bot settings > Stop (ATR)", STOP_ATR),
    ("Bot settings > Target (ATR)", TARGET_ATR),
    ("Bot settings > Max bars held", MAX_BARS),
    (
        "Bot settings > Slippage bps",
        "Slippage is the gap between the price you wanted and the price you got. It is set in basis points: 2 bps is 0.02% on each side.",
    ),
    (
        "Bot settings > Order flow from",
        "Order flow is how much the takers, traders who took the price on offer, bought and sold in each candle. Pick where the app gets it.",
    ),
    (
        "Bot settings > Binance futures",
        "Takes the buy and sell volume of every past candle from Binance futures, for the same coin. This is the default, with years of history.",
    ),
    (
        "Bot settings > Recorded here",
        "Uses only what this app recorded from Hyperliquid trades while it was open. Older candles then have no buy and sell split.",
    ),
    (
        "Save preset to presets/",
        "Writes the active strategy as a JSON file into the presets/ folder next to where the app runs.",
    ),
    // Range row.
    (
        "Range",
        "The Range row picks the period the backtest covers, and every tab uses it. The text at its end counts the candles in the period.",
    ),
    ("Range > All", "Uses every loaded candle."),
    (
        "Range > 1Y",
        "Uses the newest 365 days of the loaded candles, counted back from the last candle.",
    ),
    (
        "Range > 6M",
        "Uses the newest 182 days of the loaded candles, counted back from the last candle.",
    ),
    (
        "Range > 3M",
        "Uses the newest 91 days of the loaded candles, counted back from the last candle.",
    ),
    (
        "Range > 1M",
        "Uses the newest 30 days of the loaded candles, counted back from the last candle.",
    ),
    (
        "From",
        "Opens a calendar for the first day of the range: pick the year, the month, then the day. Days without loaded candles are dimmed. Dates are UTC.",
    ),
    (
        "To",
        "Opens a calendar for the last day of the range. That day is included. Dates are UTC.",
    ),
    // Monte Carlo controls.
    (
        "Method",
        "How the simulation remixes the backtest's trades. Bootstrap asks how the result varies with other luck, and Blocks keeps losing runs together. Shuffle keeps every trade and asks only how deep the falls and losing runs could have been.",
    ),
    (
        "Method > Bootstrap",
        "Draws trades at random, with repeats, to build each path. Some paths get more winners and some more losers, so final returns vary.",
    ),
    (
        "Method > Blocks",
        "Draws runs of trades that happened in a row, with repeats. Losing streaks stay together, which matters when losses come in clusters.",
    ),
    (
        "Method > Shuffle",
        "Keeps the exact same trades in a random order. With every trade kept, all paths end at the same return, so only drawdowns and streaks change.",
    ),
    (
        "Block",
        "Trades in a row per block, for Blocks only. Auto picks about the square root of the trade count, between 2 and 20.",
    ),
    (
        "Paths",
        "How many simulated paths to run: 1K is 1,000 and 50K is 50,000. More paths give steadier numbers and take longer.",
    ),
    (
        "Trades per path",
        "How many trades each path holds. Same means as many as the backtest had, and Shuffle cannot go above that.",
    ),
    (
        "Ruin at",
        "The fall from a peak that counts as ruin. 50% DD means a path is ruined once it drops to half its best value.",
    ),
    (
        "Missed trades",
        "The share of trades you would miss in real life, from 0% to 90%. A missed trade counts as no trade.",
    ),
    (
        "Re-roll",
        "Runs the simulation again with a new random seed. The same seed always gives the same numbers.",
    ),
    // Stress test tables.
    (
        "Stress test > Out of sample",
        "The candles split in two: the first 70% and the last 30%. A rule that earns only in the first part was probably curve-fit to old candles.",
    ),
    (
        "Stress test > In sample",
        "The first 70% of the candles: the part where a rule is usually tuned.",
    ),
    (
        "Stress test > Cost stress",
        "The same rules run with fees and slippage at 1x, 2x and 3x. Real fills are often worse than the model, and a thin edge vanishes at 2x.",
    ),
    (
        "Stress test > Costs",
        "The cost level of the row. 2x means fees and slippage are doubled.",
    ),
    (
        "Stress test > Trades",
        "How many trades closed in that part or at that cost level.",
    ),
    (
        "Stress test > Win rate",
        "The share of those trades that made money after costs.",
    ),
    (
        "Stress test > Avg R",
        "The average result of those trades in R, the loss each stop was set to take. Above 0 R the trades made money on average.",
    ),
    (
        "Stress test > Net P&L",
        "Profit and loss of those trades in dollars, after costs.",
    ),
    (
        "Stress test > Profit factor",
        "Money won divided by money lost in that part. 1.50 means 1.50 won for every 1.00 lost.",
    ),
    (
        "Stress test > Max DD (closed trades)",
        "The deepest fall of the account in that part, counted only as trades close.",
    ),
    // Options page.
    (
        "Source",
        "The exchange the option data comes from. Bybit is the default; Deribit is larger, but its open interest is 8 hours old.",
    ),
    (
        "Source > Bybit",
        "Bybit options. Open interest with no stated delay, and only its latest 1,000 option trades.",
    ),
    (
        "Source > Deribit",
        "Deribit options. Open interest is published 8 hours late, and the trades cover the whole UTC day.",
    ),
    (
        "Expiries",
        "Which options count, by expiry: the date an option ends.",
    ),
    ("Expiries > All", "Counts options of every expiry."),
    (
        "Expiries > 30 d",
        "Counts options that expire within 30 days.",
    ),
    (
        "Expiries > 7 d",
        "Counts options that expire within 7 days.",
    ),
    (
        "Trades > Blocks",
        "When on, block trades count in the net drift line. A block trade is a large trade agreed between two parties and then reported to the exchange.",
    ),
    (
        "Refresh",
        "Fetches the option chain and trades now. A click does nothing while a fetch runs or within 5 seconds of the last one. It also does nothing while the app waits after an error, or during a pause the exchange asked for.",
    ),
    (
        "Snapshot status",
        "How many options the last snapshot held and the exchange time it was taken, in UTC.",
    ),
    // Builder: top bar, side list and the share panel.
    (
        "Strategy name",
        "The strategy's name. Click it to type a new one; a name already in use is refused.",
    ),
    (
        "Status dot",
        "The dot beside Backtest. Green is saved and valid, gold is unsaved or has no condition yet, and red has an error. Hover it to read which.",
    ),
    (
        "Backtest",
        "Runs the strategy on the loaded candles and opens the results drawer on the Results tab.",
    ),
    (
        "Organize",
        "Lines the boxes up from left to right, in the order the answers flow. Cmd+Z, or Ctrl+Z, undoes it.",
    ),
    (
        "AI prompt",
        "Copies a text about this strategy for an AI chat: its rules, results and JSON. Paste the reply into Import to load a changed version.",
    ),
    (
        "Share",
        "Opens a small panel to send or receive a strategy as text.",
    ),
    (
        "Copy strategy",
        "Puts the whole strategy on the clipboard as text, ready for a chat or an email.",
    ),
    (
        "Import",
        "Loads a strategy pasted into the Share panel. A name already in use gets a number, so nothing is overwritten.",
    ),
    (
        "Download",
        "Writes this strategy as a JSON file into the presets/ folder.",
    ),
    (
        "Upload",
        "Loads every JSON file in the presets/ folder into the strategy list.",
    ),
    (
        "Save",
        "Saves the strategy as a JSON file in the presets/ folder next to where the app runs.",
    ),
    (
        "NODES",
        "The list of boxes you can add, in five groups. Click one to drop it in the middle of the canvas, or drag it there.",
    ),
    (
        "Search nodes...",
        "Type part of a box name to narrow the list.",
    ),
    ("LIVE", "This box is fed by Hyperliquid's live data."),
    ("NO FEED", "This box has no data source, so it stays empty."),
    (
        "ON CANVAS",
        "This fixed box is already on the canvas and cannot be added twice.",
    ),
    ("PRESETS", "The saved strategies. Click one to open it."),
    // The three fixed cards and their rows.
    (
        "All met?",
        "The box every condition plugs into. It fires when every true or false box wired into it is true on a closed candle. Its foot shows how many are true now.",
    ),
    (
        "All met? > Needs",
        "How many conditions must be true: all of them. all 3 means three wired conditions.",
    ),
    (
        "Risk",
        "The box that sizes each trade. It picks a size so that a stop-out at the stop loses the set share of the account, fees included. Max leverage and Max notional $ can cap that size lower.",
    ),
    ("Risk > Risk / trade %", RISK_PCT),
    ("Risk > Max leverage", MAX_LEV),
    ("Risk > Max notional $", MAX_NOTIONAL),
    ("Risk > Daily stop %", DAILY_STOP),
    (
        "Risk > Cooldown bars",
        "Candles to wait after a trade closes before a new entry. 3 means three candles.",
    ),
    (
        "Entry",
        "The box that opens the trade, on paper, at the next candle's open. It sets the side, the stop and the target. Its foot reads fires now or waiting.",
    ),
    (
        "Entry > Side",
        "Long buys and gains if the price rises. Short sells and gains if the price falls. Click it to switch.",
    ),
    (
        "Entry > Market",
        "The coin and candle size the strategy runs on, like ETH 4h.",
    ),
    ("Entry > Stop ATR", STOP_ATR),
    ("Entry > Target ATR", TARGET_ATR),
    ("Entry > Max bars", MAX_BARS),
];

#[cfg(test)]
#[path = "help_tests.rs"]
pub(crate) mod tests;
