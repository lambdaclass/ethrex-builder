# ethrex-builder

**An offline Ethereum block builder for testing how much value you can fit into a valid block before a deadline.** It runs signed transactions in [Ethrex LEVM](https://github.com/lambdaclass/ethrex), tries different orderings and checks the resulting payload against the parent state. A second EVM, REVM, checks gas, logs, transaction status and the fee recipient’s balance.

You can replay a real mainnet block and compare two ways to build it on a laptop. The repository includes a four-transaction block and its **witness**, the state proofs needed to execute it. You need no Ethereum node, RPC key or private repository for the quickstart.

**Status** — Research software. It writes payloads locally. It does not sign proposer payments, submit bids to relays or build live blocks.

[Quickstart](#quickstart) · [Try a competing bundle](#try-a-competing-bundle) · [Results](#results) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md)

## Quickstart

Use stable Rust with edition 2024 support, Git and a C toolchain. We tested on Linux with Rust 1.99.1. The first build downloads public dependencies.

```sh
git clone https://github.com/lambdaclass/ethrex-builder.git
cd ethrex-builder
cargo build --release --locked --features replay --bin replay
bin="${CARGO_TARGET_DIR:-target}/release/replay"
out=$(mktemp -d)
"$bin" payload 25087668 all "$out/canonical.rlp"
```

A successful run reconstructs [mainnet block 25,087,668](https://etherscan.io/block/25087668) byte for byte. Look for **4 transactions**, **535,994 gas** and block hash `0x2ae1899e67bf87491f6187eeb04532a7f87784871c5addc2387294e31fa0421e`. A mismatch fails the command.

Now build a different block from the same parent. Keep using the same shell so `$bin` and `$out` stay defined.

```sh
"$bin" payload 25087668 0,1 "$out/alternative.json"
```

Indices start at zero. Use `all`, `empty` or an ordered list like `0,1`. A `.json` path saves an offline `engine_newPayloadV4` request. Other paths save the block in Ethereum’s RLP encoding. A new ordering can require state missing from the witness. The builder rejects a payload it cannot verify.

## Try a competing bundle

Transaction 1 can appear alone or inside a bundle with transaction 2. Choosing it alone first makes the bundle impossible. Transaction 2 offers **zero gas tip**, yet executing it after transaction 1 adds about **0.03628 ETH** to the fee recipient’s balance.

The following example uses real signed transactions and a reconstructed competition between orders. It requires Python 3.11+ with only the standard library.

```sh
"$bin" interactions 25087668 > "$out/slots.jsonl"
python3 tools/conflicts.py "$out/slots.jsonl" "$out/cases"
trace="$out/cases/25087668-1-2-public-first.json"
"$bin" orders compare "$trace"
"$bin" orders early "$trace" "$out/winner.json"
```

The first two commands generate the example in a new directory. `compare` gives each policy the same orders without a time limit on search. Check `indices` and `delta_wei` in the JSON output.

| Policy | Transactions selected | Fee recipient gain |
| --- | --- | ---: |
| Highest tip first | 0, 1 | 0.001137 ETH |
| Conflict search | 0, 1, 2 | 0.037413 ETH |

`early` runs a timed search. One worker builds an empty fallback and then a small paying candidate. The other searches for a better block. The command reports the best completed, still-eligible payload at **5, 10, 20, 50 and 100 ms**. It saves the 100 ms winner to `winner.json` if one is ready.

Each CSV row gives the block number, deadline in ms, active order count, winner’s completion time in µs, transaction count, fee recipient gain in wei, request size in bytes and failed finalizations. `miss` means no verified payload was ready. An empty fallback is valid but earns zero.

## Results

The goal is the **highest valid proposer payment ready by the deadline** at a fixed builder margin. Today we measure the fee recipient’s balance increase before withdrawals. This is gross value, before proposer payment, refunds and delivery costs. It cannot establish a live auction win.

| Question | What we measured |
| --- | --- |
| [How quickly is a paying payload ready?](results/early/README.md) | In a two-CPU pilot, the early policy had positive value by 10 ms in 54 of 56 runs with orders and by 20 ms in all 56. These are four repetitions of 14 inputs. |
| [How does it compare with rbuilder?](results/early/README.md#order-selection-against-rbuilder) | On the same inputs, the best tested Ethrex policy tied the best of three rbuilder algorithms on eight public traces and three reconstructed sets. Ethrex found more value on one reconstructed set where rbuilder reported simulation errors. Two comparisons lacked state. This measures selection quality only. |
| [Did we replay real MEV?](results/conflicts/README.md) | LEVM reproduced gas, status and logs for 15 landed transactions from five Flashbots MEV-Share sequences using RPC prestates. The separate search tests reconstruct competing orders. |
| [Does re-routing swaps inside the block pay?](results/reroute/README.md) | No. On 105 swaps between major tokens in 120 mainnet blocks, searching at the swap's position added 0.3 bps over the same search on the parent block. Other tokens move more, but almost none had a second Uniswap V2, V3 or SushiSwap pool to go to. |
| [Does reusing execution help?](results/radix/README.md) | Warm prefix and suffix benchmarks cover 2,167 signed transactions in ten mainnet blocks. |

## Run more experiments

- [Order traces and search modes](docs/orders.md) cover timestamps, bundle rules, replacements and cancellations.
- [Public order replay](results/orders/README.md) explains how to fetch historical first sightings and compare transfer selection.
- [Execution experiments](docs/experiments.md) cover the synthetic benchmark, mainnet replay and prefix reuse. Running `cargo run` alone launches the synthetic benchmark.
- [Optional ethrexdb experiments](integration/README.md) cover full-state snapshots and candidate roots. Only this separate build requires private repository access.
- [Benchmark protocol](BENCHMARKS.md) defines comparable inputs, deadlines and scoring.

Run the public test suite with `cargo test --release --locked --all-features`. Keep private order flow and generated payloads outside Git.
