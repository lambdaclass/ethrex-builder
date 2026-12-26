# Re-routing swaps at their position in the block

Do not build live re-routing. On 120 mainnet blocks, a route searched at each swap's exact position gave $1.55 more than our own route searched on the parent block, over 105 swaps between major tokens worth $54,576. That is 0.3 bps, or about one cent per block. Swaps in other tokens lose far more inside the block, up to $977, but almost none had another Uniswap V2, V3 or SushiSwap pool to go to: $1.11 at most.

## What gained

The swaps sold one of WETH, USDC, USDT, DAI, WBTC and crvUSD for another, and used only pools the replay follows.

| Blocks | Swaps | Volume | Over the route used | Of that, from searching inside the block |
| --- | ---: | ---: | ---: | ---: |
| 26708915–26708954 | 39 | $18,851 | $2.35 (1.24 bps) | $0.42 |
| 26708969–26709008 | 30 | $5,336 | $1.34 (2.51 bps) | $0.31 |
| 26709027–26709066 | 36 | $30,389 | $4.39 (1.45 bps) | $0.82 |
| Total | 105 | $54,576 | $8.08 (1.48 bps) | $1.55 (0.28 bps) |

Better routing earns most of the gain, and a quote before sending gets it without a builder. Handing the router a new route costs gas too. At 60,000 gas for that, 33 of the 105 swaps still gain, $7.07 in all.

Another 54 swaps, worth $1.70 million, used market makers, other pools or front ends that take a fee. Against their outcome our gain mixes routing with those fees, so it says nothing about routing. Against our own earlier route, searching inside the block added $1.01.

Five more swaps got a route that also takes an arbitrage with borrowed tokens. They are left out above. The largest, a $20 swap that would gain $26.52, sat between the two halves of a sandwich: the route took the attacker's profit. That bundle would not exist without its victim.

A search took about 0.15 ms.

## Other tokens

About 90% of the swaps we could read involve a token outside the six. For these we computed a ceiling instead of a route: how far each pool a swap used had moved against it since the start of the block, times the size of the swap. A better position cannot win back more than that from those pools.

| | Major tokens | Other tokens |
| --- | ---: | ---: |
| Swaps read | 164 | 1,438 |
| Moved against within the block | 24 | 185 |
| Ceiling | $9.21 | $977.54 |
| Ceiling where another V2 or V3 pool held the trade's size | not checked | $1.11, 15 swaps |

Most of these tokens trade in one pool, so a new route has nowhere to go. Moves of 10% to 28% on trades of a few hundred dollars suggest that order in the block, not routing, decides what these traders get.

The ceiling misses swaps where some other pool became better, 173 swaps with no dollar side, 137 without a pool event we know and 160 whose pool we saw for the first time. The search for other pools covers Uniswap V2 and V3 and SushiSwap V2 pools with WETH, USDC or USDT, as they were some hours later. Uniswap V4 pools cannot be listed by token there; 75 of the 185 swaps used one, with $373 of the ceiling.

```sh
python3 tools/reroute_bound.py blocks adverse.json
python3 tools/reroute_pools.py adverse.json
```

## Method

`reroute` starts from [recorded pools](../../fixtures/reroute) and follows them through 40 blocks by their events. For each successful transaction it adds up the tokens and ETH that its sender paid and received. If one token went out and another came in, it searches a route for the same amount on the pools as they stood just before that transaction. The maths is [ethrex-quote](https://github.com/lambdaclass/ethrex/pull/8102), pinned by revision. The search counts gas at the block's base fee.

The earlier route is searched on the state at the start of the block, then priced at the swap's position. The [per-swap tables](.) and the text files beside them hold all results, including routes one and two blocks older.

```sh
python3 tools/record_traces.py 26709027 40 blocks
cargo run --release --features reroute --bin reroute -- \
  fixtures/reroute/market-26709026.json.gz blocks 40
```

## Limits

- `reroute` reads 1,442 of 28,178 transactions as a swap by their sender, 164 of them between the six tokens. It does not see swaps between two other tokens; the ceiling above does. Swaps that a solver settles, that pay another address or that a contract makes for itself are not read.
- Routes are priced, not executed in LEVM. As a check on the maths and on the state, it reproduced 1,076 of 1,207 swaps in the followed pools within a millionth. Most of the rest are in Slipstream pools, whose fee changes without an event. The replay learns it from the last swap.
- The gas of each swap is an estimate per kind of pool.
- Later transactions in the block are not run again, so the effect on them is unknown.
- The three samples lie within about 30 minutes of one another. Other hours and a volatile market can differ.
- The transaction that delivers a route does not exist yet. Its gas is a range, not a measurement.
