# KRONOS manual

A short guide to the build of 5 December 2026. The README has the full detail.

## TL;DR

- **What it is.** A desktop app for crypto perps on Hyperliquid. (A perp is a futures contract that follows a coin's price and never expires.) You build a trading rule from small boxes, watch it on a live chart and test it on past candles.
- **What it needs.** Rust and an internet connection. An API wallet key only if you want real orders.
- **What it does not do by itself.** It never sends a real order unless you arm real orders. All trading is on paper until then.
- **How to start.** Run `cargo run --release -p kronos-terminal` in the folder.
- **Lost?** The app explains itself. Click the **Guide** icon on the left rail (the circled i), read the sentence at the top of each screen, or hover any button or number.

![The chart view](docs/img/01-chart.png)

The first thing you see. The strategy bar on top, a yellow banner when the strategy's rule is met on the newest candle, candles with Bollinger bands and Fibonacci levels, blue triangles where the rule fired and gold ones where the backtest traded, three dashed lines from the option market (GEX), buying minus selling under the price with the yellow CVD line, then volume and RSI. The sentence at the top explains the screen. The switches are explained in a table further down.

## The app explains itself

![The Guide page](docs/img/40-guide.png)

The Guide page inside the app. It starts from zero: what a candle is, what long and short mean, then your first five minutes click by click.

- **The Guide.** The circled i on the left rail. Its buttons jump straight to the chart, the builder, a new strategy, the results and the options.
- **The tip bar.** One or two plain sentences at the top of every screen.
- **Hover.** Rest the mouse on any switch, card or button and it says what it is and how to read it.

## Start it in three steps

1. **Install Rust.** Go to rustup.rs and run the one command it shows. KRONOS needs Rust 1.95 or newer.
2. **Get the folder.** On https://github.com/NazarKrone/kronos-rs click the green **Code** button, then **Download ZIP**, and unzip it. Open a terminal inside the folder.
3. **Run it** with `cargo run --release -p kronos-terminal`. The first start compiles the app, which takes a few minutes. After that it opens in seconds.

## The screen has five parts

| Part | Where | What it holds |
|---|---|---|
| **Left rail** | far left | Builder, Presets (the strategy list), Chart, Results, Options, Guide. Bot settings sit at the bottom. |
| **Tip bar** | under the two bars | One or two plain sentences about the screen you are on. **Hide tips** removes it; the Guide brings it back. |
| **Market bar** | top | Coin, price, funding, open interest, feed status, Replay, candle size (1m to 1w). Replay steps through past candles with the arrow keys and shows only what was known at each one. |
| **Strategy bar** | under it | Strategy picker, Manual or Auto (paper), Alerts, how many conditions are met now, and Enter trade for a paper entry. Enter trade turns into Enter real trade while real orders are armed and the chart is current. |
| **Chart strip** | left of the candles | Switches for what is drawn on the chart. See the table below. |

| Switch | What it draws |
|---|---|
| **BB** | Bollinger bands: a moving average with a band two standard deviations wide. |
| **FIB** | Fibonacci levels of the last swing. |
| **SIG** | Where the strategy's conditions were all true. |
| **TRD** | The backtest's trades: entry, stop, target, exit. |
| **DELTA** | Buy volume minus sell volume under each candle, with the CVD line. It has history from the start. |
| **PROF** | Volume profile: how much traded at each price. |
| **FP** | Footprint: buy and sell volume at each price inside a candle. |
| **AVWAP** | The average price paid since the start of the day, weighted by volume. |
| **GEX** | Up to three dashed lines from the option market: the gamma flip and the strikes with the most call and put gamma. On by default. Estimates. |

## Try a built-in strategy in one minute

1. Open the **strategy picker** in the strategy bar and choose one. The chart moves to the market it was built for.
2. Click **Results** in the left rail.
3. Read four cards first (their labels are in capitals in the app): **Total return**, **Max drawdown** (the deepest dip from a peak), **Profit factor** (money won divided by money lost) and **Trades**.

![The flagship strategy on SOL 4h](docs/img/02-flagship.png)

The flagship strategy, VWAP stretch with trend vote, on SOL four-hour candles. Blue triangles are its signals; gold triangles and circles are the trades its backtest took.

Ten strategies ship with the app: three simple, three medium, three complex and one large example. All ten made money after fees, slippage and funding in the backtest on four-hour candles from August 2024 to November 2026.

**Past profit is not a promise.** Three things to know before you trust them:

- **They were picked after the fact.** Forty candidates reached the final test, 13 passed, and these ten are those 13 less three near-duplicates. Survivors always look good.
- **Eight of the ten are shorts**, and the test period ended in a falling market. In a rising market the shorts may lose.
- **The only clean test left is the future.** Open the Monte Carlo and Stress test tabs before you risk money on any of them.

## Build your own rule with boxes

![The builder](docs/img/03-builder.png)

The builder with the flagship strategy open. Boxes on the left, the rule in the middle, its results below.

- **Start fresh.** Choose **+ New strategy** at the bottom of the strategy picker, or at the top of the Presets list. You get an empty rule with one price box, on the market on your screen.
- **Add a box.** Click it in the list on the left, or drag it onto the canvas.
- **Wire two boxes.** Drag from the dot on the right side of one box to the dot on the left side of the next.
- **Finish the rule.** Every rule ends in the same three boxes: **All met?**, **Risk**, **Entry**. Anything true or false that you plug into All met? becomes a condition.
- **Change a number.** Drag it, or click it and type.
- **Tidy up.** **Organize** in the top bar lines the boxes up from left to right.
- **Undo.** Cmd+Z, up to 100 steps. (Ctrl on Windows and Linux.)

### The four kinds of boxes

| Group | Examples | What they do |
|---|---|---|
| **Data** | price, volume, taker delta | Raw numbers from the market. |
| **Signal** | RSI, EMA, VWAP, ATR, anchored VWAP | Numbers calculated from the data. |
| **Filter** | above, below, crosses above, between | Compare two numbers and answer true or false. |
| **Logic** | AND, OR, XOR, at least K of N | Combine several true or false answers into one. |

## Check a result before you trust it

One backtest is one path through history. These tabs show how much of the result was skill and how much was luck.

| Tab | The question it answers |
|---|---|
| **Results** | How much did it make, how deep was the worst dip, how many trades? |
| **Equity** and **Drawdown** | What did the account look like along the way? |
| **Monte Carlo** | If the same trades came in a different order, how bad could it get? |
| **Stress test** | Does it still work on the newest 30% of candles, and with double or triple costs? |
| **Trades** | Every trade in a list, with an Export CSV button. |

![Equity](docs/img/05-equity.png)

The Equity tab for the flagship strategy: the account after every candle, from a $10,000 start. Flat stretches are times with no open trade.

![Monte Carlo](docs/img/06-monte-carlo.png)

Monte Carlo replays the trades thousands of times. The grey fan is the range of outcomes; the yellow line is the real backtest.

- **Range row.** Above every tab. Pick All, 1Y, 6M, 3M or 1M, or click **From** and **To** to choose dates in a calendar.
- **Three Monte Carlo methods.** Bootstrap draws trades at random. Blocks keeps losing streaks together. Shuffle keeps every trade and only changes the order.

## Order flow shows who was pushing

Every trade has a **taker**: the side that was in a hurry and took the price on offer. Order flow counts how much the takers bought and how much they sold.

**Where the numbers come from.** The delta bars and the CVD line come from Binance futures, a bigger exchange that publishes the buy and sell volume of every past candle. So they are there for the whole history, and strategies can be tested on them. The footprint is different: it needs every single trade, which nobody publishes for the past, so KRONOS records it only while it is open. Bot settings has a switch, **Order flow from**, if you want the bars from the app's own recording instead.

![Footprint](docs/img/11-footprint.png)

A footprint on one-minute BTC candles, recorded live. Each row is one price step inside the candle, written as sell x buy. The outlined row traded most. The yellow line under the candles is CVD, the running total of buys minus sells.

| Switch | What you see | How to read it |
|---|---|---|
| **DELTA** | A bar under each candle: taker buys minus taker sells. | Green means buyers were the hurried side in that candle. |
| **CVD** line | The running total of delta, drawn over the delta bars. | Price up while CVD falls means the rise had little buying behind it. |
| **FP** | The footprint: sell x buy at each price inside a candle. Recorded only while the app is open. | The outlined row is the price that traded most. Use 1m candles and zoom in until the cells appear. |
| **PROF** | Volume profile: bars at the right edge. | Long bars are prices where a lot traded. The line marks the fullest one. |
| **AVWAP** | The average price paid since 00:00 UTC, weighted by volume. | Price above it means the average buyer of the day is in profit. If the line is off screen, a note at the chart edge gives its value. |

## The Options page: GEX, DEX and net drift

Hyperliquid has no options. This page reads the public option markets of **Bybit** or **Deribit** for the coin on your chart. Open it from the left rail and pick the source at the top. Its three main levels are also drawn on the price chart by the **GEX** switch, so you see them without leaving the chart.

![The Options page](docs/img/20-options.png)

The Options page with Deribit as the source. Bars per strike on top, the day's option flow below. The cliff at the right edge is real: one block trade of about 6,000 BTC of options on 30 November 2026.

| Number | In plain words |
|---|---|
| **GEX** (gamma exposure) | An estimate of how many dollars option dealers must trade to stay hedged if price moves 1%. |
| **Gamma flip** | The price where that estimate changes sign. |
| **DEX** (delta exposure) | The combined direction of all open options, in dollars. Calls count plus, puts minus. |
| **Net drift** | The day's running total of option premium. A taker buy adds, a taker sell subtracts. Calls and puts are counted apart. |

Three warnings, and the page repeats them:

- **GEX and DEX are models.** They assume dealers are long calls and short puts. For crypto that is an assumption, so treat the bars as a map of where open interest sits.
- **Deribit's open interest is 8 hours old.** Deribit says so in its own documentation. Bybit is the default source.
- **Net drift is one exchange's flow.** It shows what takers paid for, not who holds what.

## Real orders (optional)

Real orders are off at every start, and nothing about them is saved. Start on testnet, Hyperliquid's practice exchange with test money.

- **What an API wallet is.** A second key that your Hyperliquid account approves to place trades for it. Hyperliquid's docs give it no withdraw action: it can trade, it cannot withdraw. A leaked key can still lose money through bad trades. Never paste your main wallet key; KRONOS refuses it.
- **Where to make one.** The API page of the Hyperliquid web app, https://app.hyperliquid.xyz/API, or the same page on the testnet site, app.hyperliquid-testnet.xyz. Test money comes from Hyperliquid's testnet faucet, which asks for an earlier mainnet deposit from the same address.
- **How to revoke one.** Approve a new API wallet with the same name (or a new unnamed one, if the old one had no name) and Hyperliquid drops the old one. It also stops at its expiry date. **Forget key** wipes it from KRONOS.

Real orders are experimental. The signing is tested against Hyperliquid's official test vectors and a mock server, but no real order has been sent with this release yet. Start on testnet.

![Real orders, off](docs/img/50-real-orders-off.png)

The Real orders window as it opens: off, and every order is a paper trade.

1. Make an API wallet on the testnet API page, approve it with your main wallet and copy its private key.
2. Open **Bot settings** at the bottom of the left rail and click **Real orders**.
3. Paste the key in **API wallet key** and click **Use key**. The box empties; the key stays in memory only.
4. Leave **Network** on **Testnet** (Mainnet needs a click and the word MAINNET).
5. Set **Max order $**. Every real order is cut to this size.
6. Type **TESTNET** and click **Arm real orders**. KRONOS checks the key with Hyperliquid and names the account it trades for.
7. **Enter real trade** sends one capped order per click. **Stop real orders** turns real orders off at once.

![Real orders, key loaded on testnet](docs/img/50-real-orders-key-testnet.png)

After step 3: the key is loaded and only its short address shows. Arming still needs the word TESTNET.

![Real orders, armed on testnet](docs/img/50-real-orders-armed-testnet.png)

After step 6: armed on testnet. The red **REAL TESTNET** chip and **Stop real orders** sit in the strategy bar. The picture uses a fake exchange connection with Hyperliquid's public HLP vault as the account and the official test-vector key, so nothing was sent.

Real orders also turn off by themselves after 20 orders in a run, 3 refusals in a row, a refusal that concerns the account, or an order whose outcome is unknown.

Auto sends real orders only when **Auto may send real orders** is ticked too. In replay, on cached candles or with the feed down, entries stay on paper and the strategy bar says paused.

## What KRONOS does not do

- **No real orders unless armed.** Manual and Auto trade on paper until you arm real orders in the Real orders window.
- **No footprint history.** The buy and sell bars have history. The footprint starts the day you first run the app.
- **No promise.** A backtest shows the past. Funding in backtests is a flat estimate, and real funding can differ.
- **No market-wide options view.** One exchange at a time.

## Words used

| Word | Meaning |
|---|---|
| **Perp** | A futures contract with no expiry that follows a coin's price. |
| **Taker** | The trader who accepts the price on offer and pays the fee for speed. |
| **Delta** (order flow) | Taker buy volume minus taker sell volume. |
| **CVD** | Cumulative volume delta: the running total of delta. |
| **Footprint** | Buy and sell volume at each price inside one candle. |
| **VWAP** | Volume-weighted average price: the average price actually paid. |
| **Drawdown** | A fall from the highest point of the account to a later low. |
| **Profit factor** | Money won divided by money lost. Above 1 means a profit. |
| **Monte Carlo** | Replaying the same trades many times in random order to see the range of outcomes. |
| **Open interest** | How many option or futures contracts exist right now. |
| **Gamma** and **delta** (options) | Delta is how much an option's value moves with the coin. Gamma is how fast that delta changes. |
| **Premium** | The price paid for an option. |

## If something looks wrong

| What you see | Likely cause | What to do |
|---|---|---|
| No candles | No internet, or a coin name the exchange does not know | Check the connection and the coin name in the market bar. |
| "Loading order flow from Binance." | The past buy and sell volume is still arriving | Wait a few seconds. |
| "Binance has no futures market for ..." | The coin is not traded on Binance futures | Choose **Recorded here** in Bot settings. It fills in while the app is open. |
| "No recorded footprint in view..." | The footprint only exists for candles recorded while the app was open | Use 1m candles, keep the app open a few minutes, zoom in. |
| "Zoom in to see the footprint" | Candles are too narrow for the cells | Scroll to zoom in, or press + in the chart strip. |
| "No options are listed for ..." | That exchange has no options for the coin | Switch the source, or pick BTC, ETH or SOL. |
| A strategy shows "not wired" | A box has an empty input | Wire every input, or delete the box. |
| "That is not an API wallet key..." | The box held something other than 64 hex characters | Copy the private key again from Hyperliquid's API page. |
| "That key belongs to a main wallet..." | The key can withdraw, so KRONOS wiped it | Keep it safe and make an API wallet instead. |
| "Hyperliquid has no record of this API wallet on testnet..." | The API wallet was made on the other network | Make it on the same network, or pick the other one. |
| "This key is not an API wallet." | The key belongs to a vault or a sub-account | Make an API wallet on Hyperliquid's API page. |
| "Could not check the key with Hyperliquid..." | No connection, or an unexpected answer | Check the connection and try again. |
| "real order refused before sending: ..." | Too small for one lot, under $10, no price, or not listed | Raise Max order or the strategy's Risk, or pick a listed coin. Nothing was sent. |
| "real order not filled: ..." | Hyperliquid said no (margin, no match within 0.5%, $10 minimum) | Read the reason. Three in a row turn real orders off. |
| "real order outcome unknown: ... may have filled" | The answer was lost or unclear | Check your fills on Hyperliquid before you arm again. Real orders turned off. |
| "20 real orders this run, the most allowed." | The per-run limit | Restart KRONOS to trade more. |
