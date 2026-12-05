# KRONOS

A perps strategy terminal in Rust. You build entry rules as a small node graph, watch them fire on live Hyperliquid candles, replay the past candle by candle, and see an honest backtest of the same rules.

## What it looks like

![The main trading page: live SOL 4h candles with a strategy's signals and trades, and order flow under the candles](docs/img/01-chart.png)

The main trading page: live candles, the strategy bar on top, a signal that fired on the last candle, and buying minus selling (order flow) under the price.

![The flagship strategy on SOL 4h, with its signals and backtest trades on the chart](docs/img/02-flagship.png)

The flagship strategy, VWAP stretch with trend vote, on SOL 4h: blue triangles are its signals, gold triangles and circles are the trades its backtest took.

![The flagship strategy's graph in the builder, with its backtest result below](docs/img/03-builder.png)

The same strategy as a graph of 28 boxes in the builder, with its backtest result below.

The pictures were taken on 5 December 2026 on live public data, so the numbers in them differ a little from the table under "Built-in strategies", which ends on 30 November 2026.

New here? Open the app and click the **Guide** icon on the left rail (the circled i): it explains every screen from zero, for someone who has never traded. `MANUAL.md` is the same idea on paper, with pictures. This file is the full reference.

## What you get

- **Node graph engine.** A strategy is a graph of small nodes (RSI, Bollinger, VWAP, swing fib, comparisons, and/or) saved as plain JSON. You can diff a preset like code.
- **A backtester that does not flatter you.** Fills happen at the next bar's open. If the stop and target sit inside the same candle, the stop counts first. Taker fees, slippage and a flat hourly funding charge come off every trade.
- **No keys needed to start.** Everything comes from public endpoints: candles, funding, open interest and the live feed from Hyperliquid, the buy / sell split of past candles from Binance futures, option data from Bybit and Deribit. The table under "What the app connects to" lists each one. The last candle load is cached in `.cache/kronos-terminal` under your home folder, so the terminal still opens offline.
- **GPU terminal.** It runs on egui and wgpu with no web view, so it opens instantly and idles near zero CPU.
- **Replay mode.** Step forward one candle at a time with the arrow keys. Signals, fib levels and trades only show what was knowable at that candle.
- **Paper first, real orders optional.** Manual and Auto (paper) fill simulated orders through `PaperExecutor`. Real orders (experimental) exist only after you load an API wallet key and arm them in the Real orders window; testnet is the default. See "Connect your Hyperliquid API wallet" below.
- **Order flow with history.** Buy minus sell (delta) under every candle and a CVD line, for the whole loaded history, from Binance futures. On top of that the app records Hyperliquid's own flow while it is open, which feeds the footprint (buy and sell volume at each price inside a candle). A volume profile comes from the candles. Nothing is ever filled in by guessing.
- **Option levels, on the chart and on their own page.** The gamma flip and the strikes with the most call and put gamma are drawn on the price chart (the GEX switch). The Options page adds gamma exposure, delta exposure and net drift per strike, from the public option markets of Bybit and Deribit. Labelled as a model where it is one.
- **It explains itself.** A Guide page, one or two plain sentences at the top of every screen, and a hover explanation on the chart switches, the cards and the main controls, written for a reader who has never traded and checked against the code.

## What the app connects to

No account and no key are needed. These are the only servers the app contacts. Until you connect an API wallet, all of them are public market-data endpoints, and the app sends nothing about you beyond what any web request carries. While it checks a key or while real orders are armed, it also sends the API wallet's public address and your signed orders to Hyperliquid.

| Server | What for | When |
|---|---|---|
| `api.hyperliquid.xyz` | Candles, funding, open interest, the live trade and quote feed and, while arming or armed on mainnet, the key check, asset list, prices and signed orders (`/exchange`) | Always |
| `api.hyperliquid-testnet.xyz` | Key check, asset list, prices and signed orders on testnet | Only while arming or armed on testnet |
| `fapi.binance.com` | The buy / sell split of past candles | While **Order flow from** is set to Binance futures (the default, in Bot settings) |
| `api.bybit.com` or `www.deribit.com` | Option data for the GEX lines and the Options page | While the GEX chart switch is on (the default) with the chart showing and replay off, or while the Options page is open |

Switch GEX off, stay off the Options page and set the order flow to **Recorded here**, and the app talks to Hyperliquid only.

## Run it

Needs Rust 1.95 or newer (`rustup update stable`).

```bash
git clone https://github.com/NazarKrone/kronos-rs
cd kronos-rs
cargo run --release -p kronos-terminal
cargo test --workspace
```

The first start compiles the app, which takes a few minutes. After that it opens in seconds.

## Live feed and latency

The terminal opens a WebSocket to `wss://api.hyperliquid.xyz/ws` and subscribes to the candle, trades and bbo streams for the coin and interval on screen. The forming candle updates on every message. The moment the next candle opens, the previous one is closed and the strategy re-runs, so a signal lands within network time of the close. REST then only re-syncs history, funding and open interest every 2 minutes (every 30 s while the socket is down). Reconnects back off from 1 s to 30 s, and a ping goes out every 30 s because the server drops sockets idle for 60 s.

Measured on 26 Nov 2026 from a home connection, BTC 1m, 75 s window:

| What | Result |
|---|---|
| Trade time on the exchange to arrival (median / 90th percentile) | 103 ms / 219 ms |
| Graph + backtest + stats on 500 synthetic candles with a small three-condition preset, release build | 155 us |

The lag includes any clock offset between your machine and the exchange. Hover the feed status in the top bar for live numbers. Run the network check yourself with `cargo test -p kronos-terminal live_smoke -- --ignored --nocapture`.

## The builder

Click the top icon on the left rail.

- **New strategy.** **+ New strategy** at the bottom of the strategy picker (in the bar under the market bar) and at the top of the Presets list starts an empty strategy on the market on screen: one price card, no condition. Until a condition is wired the app says so in yellow and nothing runs. A new name that is taken gets a number.
- **Nodes list.** Five groups (Signal, Data, Filter, Logic, Risk). Click a node to drop it in the middle of the view, or drag it onto the canvas. LIVE marks nodes fed by Hyperliquid; NO FEED marks the liquidations node, which has no public data source.
- **Wiring.** Drag from a card's right port to another card's left port. Drag a wire off a left port to unplug it. Wires that would make a loop are refused.
- **Every strategy ends in All met?, Risk, Entry.** Plug a true / false card into All met? to make it a condition. Risk and Entry hold position sizing, stop, target and side, and you edit them on the cards.
- **Editing.** Drag a value on a card, or click it to type. Select a card and press Delete or Backspace to remove it.
- **Half-wired is fine.** Cards that are not fully wired go grey ("not wired") and the rest keep their live values. Nothing fires until every condition is wired.
- **Drawer.** Results, Equity, Drawdown, PnL Dist, Monthly, Trades, Monte Carlo and Stress test for the same rules. Sharpe, Sortino and Calmar appear once the candles cover 7 days (use 1h or 4h).
- **Bottom left of the canvas:** zoom in, zoom out, fit, tidy, remove unused, undo, redo. **Bottom right:** a minimap; click it to jump.
- **Organize** in the top bar (and the tidy icon on the canvas) lays the strategy out left to right by flow, centres the columns, wraps long ones and parks cards that feed nothing in a grid below. **Remove unused** deletes those parked cards (the tooltip says how many).
- **Shortcuts:** Cmd+Z undo, Cmd+Shift+Z or Cmd+Y redo, Cmd+D duplicate the selected card, Delete or Backspace removes it (Ctrl on Windows and Linux). Undo keeps 100 steps per preset.

## Built-in strategies

Ten strategies ship inside the app: three simple, three medium, three complex and one flagship, the biggest graph (28 nodes, 16 of the 42 node types). Pick one in the strategy list and the chart moves to the market it was built for.

| Strategy | Market | Side | Nodes | Trades | Net P&L | Profit factor | Max drawdown | Newest 20% |
|---|---|---|---|---|---|---|---|---|
| Simple: Pullback in an uptrend | ETH 4h | long | 5 | 75 | +$2,720 | 1.68 | 5.3% | +$481 |
| Simple: VWAP discount short | SOL 4h | short | 7 | 88 | +$2,270 | 1.44 | 6.4% | +$574 |
| Simple: EMA cross short | BTC 4h | short | 4 | 61 | +$1,780 | 1.49 | 7.3% | +$121 |
| Medium: Band fade in a downtrend | SOL 4h | short | 8 | 59 | +$3,637 | 1.98 | 9.2% | +$1,845 |
| Medium: EMA trend in calm volatility | ETH 4h | long | 8 | 97 | +$887 | 1.15 | 10.2% | +$644 |
| Medium: VWAP discount with downward thrust | SOL 4h | short | 10 | 85 | +$2,277 | 1.46 | 8.4% | +$575 |
| Complex: Bearish momentum streak | ETH 4h | short | 18 | 105 | +$2,804 | 1.37 | 9.5% | +$222 |
| Complex: Momentum vote in a downtrend | SOL 4h | short | 18 | 65 | +$2,376 | 1.65 | 5.5% | +$263 |
| Complex: VWAP discount on fresh weakness | SOL 4h | short | 24 | 79 | +$3,480 | 1.79 | 7.9% | +$877 |
| Flagship: VWAP stretch with trend vote | SOL 4h | short | 28 | 64 | +$2,011 | 1.58 | 5.8% | +$203 |

These are backtests on past candles, picked after the fact. They are not a forecast and not advice.

**What the numbers are.** A $10,000 start, 1% of equity risked per trade (at most 3x leverage and a $20,000 position), on the 4,999 closed four-hour candles from 19 Aug 2024 to 30 Nov 2026, with taker fees of 0.045% a side, 2 bps of slippage a side and funding taken off. Funding is a flat 0.01% per 8 hours paid by longs to shorts. The backtester does not use each coin's real funding history, and real funding can turn negative, which makes shorts pay. "Newest 20%" is the net P&L of the trades entered from 16 Jun 2026 on. The app loads the latest 5,000 candles each time it opens, so your numbers will drift from these as new candles arrive.

**Funding check.** The flat rate adds about $170 to $340 to each short in the table. With funding set to zero all ten stay profitable over the full window. They also do with funding reversed, shorts paying 0.01% per 8 hours, but then one number turns negative: EMA cross short on the newest 20%, at -$31.

**How they were chosen.**

- Each idea was tuned on the first 60% of the candles and checked on the next 20%, on BTC, ETH, SOL and HYPE with one set of parameters.
- The setting that ships is the middle of the range that worked, never the single best value, and most of the nearby settings had to be profitable too.
- The newest 20% of the candles was kept away from the search and used as a final exam for every candidate. A strategy ships only if it made money there on its own coin and on the four coins added together, and if the full run stays profitable with fees and slippage doubled. The Newest 20% column is the result of that filter, so read it as a pass mark and not as a clean out-of-sample estimate.
- 40 candidates reached that exam and 13 passed. When the search took the best-scoring setting, 3 of 17 passed. When it took the middle of the range, 10 of 23 did. The ten here are the 13, less three near-duplicates. The search code and the candle files are not part of this repository, so these counts cannot be rechecked from it.

**What this does not tell you.**

- A backtest is not a promise. Eight of the ten are shorts, and the last part of the test window was a falling market. In a rising market the shorts may well lose.
- Choosing the survivors of a final exam is still a selection. The only clean test left is candles that do not exist yet.
- All ten run on 4h candles. Nothing on 15m or 1h survived fees in this search.
- Several strategies share one core on purpose. Open the simple VWAP discount short, then the medium one with downward thrust, then the complex one and the flagship, and you can watch one idea grow block by block.

Open the Stress test and Monte Carlo tabs on any of them before you risk money.

## Nodes

| Group | Nodes |
|---|---|
| Data | price feed, volume feed, number, taker delta and buy ratio (from Binance futures by default, or from the app's own recording), liquidations (no feed) |
| Signal | RSI, EMA, SMA, Bollinger upper and lower, VWAP, anchored VWAP (day, week or month), ATR, volatility ratio, swing fib, volume POC, value area high and low, highest, lowest, change %, A + B, A - B, A x B, A / B |
| Filter | above, below, near, crosses above, crosses below, between, delay |
| Logic | AND, OR, NOT, XOR (exactly one), NAND, NOR, at least K of N, N in a row, within last N, turns true |

The node list has a fifth group, Risk. It holds the fixed cards every strategy already has (position size, daily loss stop, cooldown), which cannot be added twice.

True / false is 1 / 0, and an input counts as true above 0.5, so any gate takes any true / false card. AND, OR, XOR, NAND, NOR and at least K take as many inputs as you wire.

**Anchored VWAP** is the volume-weighted average price since the start of the UTC day, week (Monday) or month. It restarts at each new period. The loaded candles usually begin in the middle of a period, and a VWAP of half a day would look like the real one while being wrong, so the node stays empty until the first full period inside the loaded candles begins. The **AVWAP** switch on the chart draws the day version. When the line is outside the visible price range, a note at the top or bottom of the chart gives its value, so the switch never looks dead.

## Order flow

Hyperliquid's candles carry no buy / sell split, and it offers no history of trades. So the split comes from one of two sources, chosen under **Order flow from** in Bot settings. A series never mixes the two.

- **Binance futures (the default).** Binance's public futures candles state how much of each candle's volume was taker buying. The app loads that for the coin and candle size on screen, for the whole loaded history, and matches it to its own candles by open time (1m to 1d line up exactly; a weekly candle is built from seven daily ones, because the two exchanges start their weeks on different days). That is what makes the delta strip show at once and lets a strategy with *Taker delta* or *Buy ratio* be backtested on all 5,000 candles.
- **What Binance flow is, and is not.** It is the flow of a different and bigger exchange: in responses captured on 30 Nov 2026 a Binance BTC 4h candle carried a median of 4.6 times the volume of the same Hyperliquid candle. Read it as the market's main flow, and do not compare its size with Hyperliquid's volume. A coin Binance has no futures for gets no split, and the strip says so. A candle that has just closed gets its split about five seconds later, a margin against clock differences, so a strategy that reads order flow acts those seconds later than one that does not. If the split arrives more than 30 seconds after the close, the paper auto trade for that candle is skipped and the log says so. The candle still forming has none.
- **Recorded here.** The app's own recording of Hyperliquid's trades, described below. It has no history before the first time you ran the app, and it is the only source of the footprint.

- **What is recorded.** While the app is open, whichever source is chosen, it adds up taker buy and taker sell volume of the coin on screen, minute by minute, from Hyperliquid's live trade stream, and saves it under `.cache/kronos-terminal` in your home folder. The record grows every time you run it, for the coins you watch.
- **Only what was seen.** A minute counts only if the trades stream was subscribed, connected and proven alive for all of it. Recording starts after the exchange confirms the trades subscription, on the first full minute after that. A dropped connection, a sleeping computer, 40 seconds without any message or 4 minutes without any trade or quote end the recording, and every minute still in progress is thrown away. A candle gets a split only when every one of its minutes counts and buy plus sell is within 2% of the candle's own volume. Everything else stays empty. Nothing is estimated.
- **Exchange time, not your clock.** Trades are sorted into minutes by the exchange's own timestamps, and a minute closes when exchange time has moved 2 seconds past its end. Your computer's clock is only used to measure gaps between messages, so a wrong clock cannot put trades in the wrong minute.
- **What can still go wrong.** Two cases are known. Trades that reach the app more than 2 seconds later than quotes from the same moment are added to their minute afterwards, and if the connection dies before they arrive the minute stays short. And if the exchange silently stopped sending trades while quotes kept flowing, the minutes would be saved as quiet. For both, the 2% check against the candle's volume is the guard. It catches the problem on short candles and can miss a small loss inside a long one.
- **How it was tested.** A simulator plays random sessions with disconnects, silent connection deaths, stalls and wrong clocks, and knows the true trades of every minute and of every price level. In 500,000 simulated sessions, plus 200,000 more in which trades arrive late on purpose, the recorder never saved a minute or a footprint row that differed from the truth. Run it with `cargo test --release -p kronos-terminal model_soak -- --ignored --nocapture`.
- **Footprint.** The same recording is also kept per price level, in `footprint-<coin>.csv` next to the minute file, for the newest 14 days. A candle gets a footprint only if it would get a buy / sell split and every one of its minutes has its price rows; the cells then add up to the split. The two files are checked against each other each time the app opens, and a minute that does not match is left out. Each coin has one price step, the largest 1, 2 or 5 times a power of ten that is at most 0.02% of the first recorded price (10 for a coin near 59,000). If the price later moves more than tenfold away from that, the footprint for the coin starts over with a new step and the old rows are dropped.
- **Nodes.** *Taker delta* (buy minus sell over N candles) and *Buy ratio* (share of taker volume that was buying, 0.5 is balanced) read the chosen source. With Binance futures they have a value on every candle Binance has; with Recorded here only on candles that were recorded in full. *Taker delta* is in coins of that source, so a threshold tuned on one source means nothing on the other; *Buy ratio* has no such scale. Check the trade count before you read anything into a backtest.
- **Volume profile.** *Volume POC*, *Value area high* and *Value area low* work on all candles, because they are built from candles: each candle's volume is spread evenly over its low to high range across 48 price bins. The POC is the middle of the fullest bin, and the value area is the zone around it that holds 70% of the volume. This is an approximation of a true profile built from trades.
- **On the chart.** Three switches in the chart's side strip. **DELTA** shows buy minus sell under every candle that has a split from the chosen source (the strip's label names it), with the **CVD** line on top: the running total of delta. The line breaks wherever a candle has no split and starts again from zero after the gap, so it never bridges a hole. **PROF** draws the volume profile of the candles in view at the right edge, with a line at the point of control. **FP** turns recorded candles into footprints: one row per price step, written as sell x buy, tinted green or red by which side was heavier, with an outline on the row that traded most. A footprint needs room, about 46 pixels per candle, so zoom in; with FP on the chart zooms in as far as 8 candles. The cells sit on a solid base and the level lines run under them, so no line crosses a number.
- **Liquidations.** The node exists but has no feed. The exchange publishes liquidations per account only, with no market-wide stream.

## Options: GEX, DEX and net drift

Hyperliquid lists no options, so the app reads the public option markets of **Bybit** (the default) and **Deribit** for the coin on the chart. No key and no account. Two places show them. The **GEX** switch on the chart (on by default) draws up to three dashed lines on the price: the gamma flip, and the strikes with the most call gamma and the most put gamma. A level outside the visible prices becomes a note at the chart edge, and a line at the bottom left of the price area names the source and says the levels are estimates. In replay the levels are hidden, because they are live data. The **Options** page (left rail) has the full picture. Requests go out only while the GEX switch is on with the chart showing and replay off (the option chain only) or while the Options page is open, on a background thread: the option chain every 60 seconds and the option trades every 30. The first load of a day on Deribit pages through the day's trades, up to 40 requests a quarter of a second apart. After an error the app waits 1, 2, 4 and then 10 minutes, and after a rate-limit answer from Bybit (HTTP 403) it sends Bybit nothing for 10 minutes.

| Number | What it is | Built from |
|---|---|---|
| **GEX**, gamma exposure | An estimate of how many dollars of the coin option dealers would have to trade to stay hedged if the price moved 1% | Open interest and gamma per strike |
| **Gamma flip** | The price where that estimate changes sign | The same sum recomputed for prices from 30% below to 30% above spot |
| **DEX**, delta exposure | The delta of all open options in dollars, calls plus and puts minus | Open interest and delta per strike |
| **Net drift** | The running total of option premium for the UTC day: a taker buy adds its premium, a taker sell subtracts it, calls and puts apart | Every option trade with its taker side |

Read this before you lean on any of it.

- **GEX and DEX are models, not measurements.** Open interest says how many contracts exist, not who holds them. The sign of GEX assumes dealers are long calls and short puts, the usual convention from equity index options. For crypto that is an assumption. Use the page as a map of where open interest sits.
- **Deribit's open interest is 8 hours old.** Its API documentation says open interest "is always reported with an 8-hour delay". The page says so whenever Deribit is the source. Bybit's documentation states no delay.
- **The two exchanges differ in size.** In responses captured on 30 Nov 2026, open BTC options added up to about 348,000 BTC on Deribit and about 27,000 BTC on Bybit.
- **Greeks are calculated here, the same way for every option.** Black-76 on each expiry's own forward price, from the exchange's mark implied volatility, zero rates, a 365-day year. Checked against the exchanges on captured responses: for 380 Bybit BTC options with a day or more left, open interest above zero and a Bybit delta between 0.05 and 0.95 in size, the median difference to Bybit's own delta is 0.00004 and to its gamma 0.02%; a Deribit sample gives delta 0.90172 against Deribit's 0.90173.
- **One known difference.** On an option's last day Bybit quotes a gamma smaller than the textbook value, by the fraction of the day that is left. KRONOS keeps the textbook value. On the captured BTC chain that moves net GEX by 11.5%.
- **Net drift is flow on one exchange.** It shows what takers paid for, not who holds what. Deribit serves the day's trades, so its line starts at 00:00 UTC. Bybit serves only its latest 1,000 option trades, so its line starts at the oldest of those.
- **Nothing is repaired.** An option or a trade the app cannot read is skipped and counted, and the page shows the count.
- **The data is the exchanges'.** Their terms apply to it. Read them before you pass any of it on.

The maths lives in the `kronos-options` crate and can be checked without the app: `cargo run --release -p kronos-options --example opt_dump -- bybit BTC chain.json` prints the totals for a saved response, and `cargo test -p kronos-options --test live_tests -- --ignored --nocapture` fetches both exchanges once and prints them.

## Monte Carlo

One backtest is one path through the market. The **Monte Carlo** tab replays the same trades thousands of times to show the range around it.

- **Bootstrap** draws trades at random with repeats, so final returns vary.
- **Blocks** draws runs of consecutive trades with repeats. The run length is about the square root of the trade count, between 2 and 20, or a length you set. Bootstrap and Shuffle treat trades as independent, but real losses often come in clusters. Blocks keeps clusters up to the run length together, so it shows deeper drawdowns when losses cluster. A run that reaches the end of the trade list wraps to its start.
- **Shuffle** keeps the exact trades in a random order. With every trade used and none missed, each path ends at the same return, so in that case the tab shows the spread of drawdowns (mild, median, bad, worst) and a drawdown histogram in place of a return histogram that would be one bar.
- **Settings:** paths (1K, 5K, 10K or 50K), trades per path (up to 5,000), the drawdown that counts as ruin (5% to 100%), a share of trades you would miss in real life (0% to 90%), the block length for Blocks, and Re-roll for a new random seed.
- **Output:** median, 5% and 95% final return, chance of ending at a loss, risk of ruin, median and 95% max drawdown, 95% losing streak, a percentile fan of equity per trade with the real order on top, and a histogram of final returns.
- **Backtest DD vs sims** shows how many simulated paths had a smaller drawdown than the real run. A low number means the real trade order was kind to you.

Runs are seeded, so the same settings give the same numbers on any machine until you press Re-roll. On the author's laptop 10,000 Bootstrap paths of 500 synthetic trades take about 10 to 20 ms in a release build. Measure it yourself with `cargo test --release -p kronos-backtest mc_speed -- --ignored --nocapture`.

## Date range

A **Range** row sits above the results in every tab.

- **All, 1Y, 6M, 3M, 1M** pick the newest 365, 182, 91 or 30 days of the loaded candles, counted back from the last candle.
- **From** and **To** open a small calendar: pick the year, the month, then the day. Months and days without loaded candles are dimmed and cannot be picked. Dates are UTC and both days are included. A From after the To, or a To before the From, moves the other date to the same day.
- The backtest, the equity curve, the trade list, Monte Carlo, the stress test, the CSV export and the AI prompt all use that period. Two thin lines on the chart mark its first and last candle.
- Indicators still read the candles before the range, so an EMA 200 is already warmed up on the first day. One side effect: a signal on the last candle before the range does not enter on the range's first candle, so a ranged run can show a trade or two fewer than the same period inside an All run.

## Stress test

- **Out of sample:** the first 70% of candles vs the last 30%, side by side. An edge that lives only in the first part is usually curve-fit.
- **Cost stress:** the same rules with fees and slippage at 1x, 2x and 3x.

## Share and AI prompt

Both sit in the builder's top bar.

- **Share** opens a small panel. **Copy strategy** puts the whole strategy on the clipboard as JSON text, so it can go into a chat or an email. The other person pastes it into the same panel and presses **Import**. Import also reads JSON that is wrapped in other text or a code block, and it never overwrites a strategy you already have: a name that is taken gets a number.
- **AI prompt** copies a prompt about the strategy on screen: its rules in plain words, the stop, target and risk settings, the backtest numbers with their units, the out-of-sample split, the cost stress and the Monte Carlo summary, the full node list, and the strategy JSON. It asks the agent for a review and, if it changes anything, for the complete JSON back. Paste that reply into Import and the new version loads.

## Export

**Trades tab, Export CSV** writes two files into `./exports`: every trade (times in UTC, prices, size, fees, funding, P&L, R, exit reason) and the equity curve with drawdown per candle. The list on screen shows the newest 300 trades; the CSV has all of them.

## Layout

| Crate | What it does |
|---|---|
| `kronos-core` | Bars, indicators, the node graph, presets, risk sizing, Hyperliquid price and size rounding, paper executor. No network, no clock. |
| `kronos-backtest` | Bar replay with next-open fills, stop-first ordering, gap fills, fees, slippage, funding, daily loss stop, cooldown. Stats, Monte Carlo, out-of-sample split and cost stress. |
| `kronos-flowhist` | Taker buy and sell volume of past candles from Binance's public futures candles, matched to the app's candles, with a background link that keeps it current. No UI. |
| `kronos-hyperliquid` | API wallet signing, the live executor and the few info reads it needs. No UI. |
| `kronos-options` | Option chains and option trades from Bybit and Deribit turned into gamma exposure, delta exposure, the flip level and net drift. No UI. |
| `kronos-terminal` | The desktop app: chart, node builder, results drawer, options page, settings. |

## Presets

Drop any `*.json` preset into a `presets/` folder next to where you run the app and it shows up in the strategy list. **Bot settings** (bottom of the left rail), then **Save preset to presets/**, writes the current one there.

```json
{
  "format_tag": 14739506,
  "name": "My preset",
  "coin": "ETH",
  "interval": "5m",
  "side": "long",
  "conditions": ["rsi_low", "near_band"],
  "graph": { "nodes": [
    { "id": "close", "op": "field", "field": "close" },
    { "id": "rsi", "op": "rsi", "len": 14, "inputs": ["close"] },
    { "id": "lvl", "op": "const", "value": 40 },
    { "id": "rsi_low", "op": "lt", "inputs": ["rsi", "lvl"] },
    { "id": "bb_lo", "op": "boll_lower", "len": 20, "k": 2.0, "inputs": ["close"] },
    { "id": "near_band", "op": "within", "pct": 0.002, "inputs": ["close", "bb_lo"] }
  ]}
}
```

`exit` and `risk` are optional and fall back to defaults (1.5 ATR stop, 2.5 ATR target, 0.5% risk per trade, 3x max leverage).

## Rules the engine enforces

- Signals only read **closed** candles. The forming candle is drawn but never evaluated.
- A preset that fails validation (unknown node, cycle, wrong input count, bad parameter) never runs.
- Timestamps that look like seconds instead of milliseconds are rejected.
- The included `PaperExecutor`, the live executor in `kronos-hyperliquid` and the backtester round prices and sizes to Hyperliquid's tick and lot rules.

## Connect your Hyperliquid API wallet (optional)

KRONOS can send real orders to Hyperliquid. It is off by default, and testnet comes first.

**Experimental.** The order signing is proven against Hyperliquid's official test vectors and against a mock server in the tests. No real order has been sent with this release yet. If you are among the first to use it, start on Testnet and check every order on Hyperliquid's own site.

![The Real orders window when it is off: every order is a paper trade](docs/img/50-real-orders-off.png)

Off, the state at every start. Every order is a paper trade.

![The Real orders window with an API wallet key loaded and Testnet chosen](docs/img/50-real-orders-key-testnet.png)

A key loaded on Testnet. The key itself is never shown, only the short address of its API wallet. Arming still needs the word `TESTNET`.

![The Real orders window armed on Testnet, with the red chip and the Stop button in the strategy bar](docs/img/50-real-orders-armed-testnet.png)

Armed on Testnet. The red **REAL TESTNET** chip and **Stop real orders** sit in the strategy bar, and **Enter trade** becomes **Enter real trade**. The account shown is Hyperliquid's public HLP vault and the key is the official test-vector key: the picture uses a fake exchange connection, and nothing was sent.

**What an API wallet is.** A second key that your Hyperliquid account approves to place trades for it (the docs also call it an agent wallet). It signs orders for your account. Hyperliquid's docs give it no withdraw action: it can trade, it cannot withdraw. A leaked key can still lose money through bad trades. KRONOS never asks for your main wallet key, and refuses one if you paste it.

**Make one.** Open the API page of the Hyperliquid web app: `https://app.hyperliquid.xyz/API` on mainnet, or the same page on the testnet site `app.hyperliquid-testnet.xyz`. Make an API wallet, approve it with your main wallet and copy its private key. Testnet money comes from Hyperliquid's testnet faucet, which asks for an earlier mainnet deposit from the same address.

**Revoke one.** Hyperliquid drops an API wallet when you approve a new one with the same name (or a new unnamed one, if the old one had no name), when it reaches its expiry date, or when the account has no funds left. Do that at once if you think the key leaked. In KRONOS, **Forget key** wipes it from memory.

**Connect, step by step.**

1. Open **Bot settings** at the bottom of the left rail and click **Real orders**.
2. Paste the key in **API wallet key** and click **Use key**. The box empties; the key stays in memory only.
3. Leave **Network** on **Testnet**. Mainnet needs a click and the word `MAINNET` later.
4. Set **Max order $**. Every real order is cut to this size.
5. Type `TESTNET` and click **Arm real orders**. KRONOS asks Hyperliquid whether the key is an API wallet and shows the account it trades for.
6. **Enter real trade** sends one capped order per click. **Stop real orders** turns real orders off at once.

The rails, in detail:

- **Off at every start.** Nothing about real orders is saved: no key, no armed state, no network choice. The key stays in memory only, is wiped when dropped, and never goes into a preset, a share, an export, the log or an error.
- **Testnet is the default.** Mainnet needs a click on the Mainnet chip and the word `MAINNET`.
- **The key check.** Arming asks Hyperliquid (`userRole`) whether the key is an API wallet and of which account, and shows that account. A main wallet key is refused and wiped. Arming needs the typed word, never one click.
- **Max order $** (25 at every start, 12 to 10,000) caps every real order and is locked while armed.
- **Kill switch.** **Stop real orders** (in the window and in the strategy bar) turns real orders off at once. So do **Forget key**, loading a new key and changing the network. An order already on its way can still fill.
- **Auto** sends real orders only when **Auto may send real orders** is ticked as well, and only on a candle that closed under 60 s ago.
- **Paused** in replay, on cached candles or with the feed down: entries stay on paper.
- **Auto-stops.** Real orders turn off after 20 orders in a run (until restart), after 3 refusals in a row, after any answer that means stop (unknown API wallet, no deposit, a resting order) and after any order whose outcome is unknown. An unknown outcome says the order may have filled: check your fills on Hyperliquid before you arm again.
- **Orders** are IOC limits (fill at once or cancel) at the fresh mid plus or minus 0.5%, cut to Max order $, at least Hyperliquid's $10 minimum. The signing follows Hyperliquid's python SDK and is tested against its official vectors.
- **The log** names the API wallet and the account by short address only, plus each order going out, its fill or the plain reason it did not fill.

## What is not in here

- **Stops and targets on the exchange.** Real orders send the entry only.
- **Footprint history.** The delta bars, the CVD line and the two order-flow nodes have history from Binance futures. The footprint (volume per price inside a candle) exists only for candles recorded while the app was open, and `liq_imbalance` has no feed at all.
- **A market-wide options view.** The options page shows one exchange at a time. It does not add exchanges together, and it does not know who holds which side.
- **A promise.** The built-in strategies made money in the backtest described above, and that is all a backtest shows. Run the Stress test and Monte Carlo tabs before trusting any strategy with money.

## License

Copyright (C) 2026 Nazar

KRONOS is free software under the **GNU Affero General Public License, version 3 only** (`AGPL-3.0-only`). Later versions do not apply. The full text is in `LICENSE`.

In plain words:

- **Free to use.** You may run it, study it, change it and share it.
- **Share alike.** If you pass it on, or let other people use a changed version over a network, you must give them the complete source code under this same licence.
- **Private changes stay yours.** A changed copy that only you use may stay private. The duty to share starts when other people receive it or use it.
- **You may charge money.** For a copy or for support. Every buyer still gets the complete source under this same licence, so nobody can sell a closed version.

**Want it in a closed product, or want to sell a version without giving buyers its source? Ask first.** That needs a separate licence from the author. Open an issue at https://github.com/NazarKrone/kronos-rs/issues, or ask Nazar directly.

**Sending a change?** By contributing you agree that the author may also offer your change under other licence terms, such as the separate licence above.

The list above is a summary. The `LICENSE` file is the text that counts.

This program is distributed in the hope that it will be useful, but without any warranty; without even the implied warranty of merchantability or fitness for a particular purpose. See `LICENSE` for the details and `DISCLAIMER.md` for what that means for trading.

The bundled IBM Plex fonts in `crates/kronos-terminal/assets` are under the SIL Open Font License 1.1, see `crates/kronos-terminal/assets/OFL-IBM-Plex.txt`.
