# ethrex-builder

An offline block-building experiment using [Ethrex LEVM](https://github.com/lambdaclass/ethrex/tree/aff30915be23fee314a3f3f86116e75c96095f68/crates/vm/levm). The first prototype compares replaying every candidate from scratch with executing a common prefix once. The storage adapter is in memory and has no ethrexdb dependency.

## Run

Use stable Rust with edition 2024 support. The pinned dependency was tested with Rust 1.99.1 and LEVM's default nightly dispatch disabled.

```sh
cargo test --release --locked
cargo run --release --locked
# Shared transactions, alternative suffixes, transactions per suffix, paired rounds
cargo run --release --locked -- 64 16 4 40
```

The executable prints CSV. Read the [initial measurements and limitations](results/README.md) before interpreting speedups. The experiment uses synthetic EIP-1559 calls with trusted senders at Shanghai rules. It produces no relay submissions. The optional mainnet replay below compares the Flashbots rbuilder simulation cache with a compressed prefix tree.

## Mainnet replay

The [optimized replay results](results/radix/README.md) cover 2,167 signed transactions across ten blocks. Five blocks repeat the [original comparison](results/mainnet/README.md) and five check generalization. The replay feature adds a separate witness-backed LEVM path, the pinned rbuilder simulation cache and REVM. No node or ethrexdb instance is required.

```sh
# Bundled four-transaction fixture
cargo test --release --locked --features replay
cargo run --release --locked --features replay --bin replay -- 24 25087668
# Fetch the remaining nine witnesses and run the original set, additional set and lookup sweep
sh fixtures/fetch.sh
cargo run --release --locked --features replay --bin replay -- 24
cargo run --release --locked --features replay --bin replay -- 24 25087416 25087563 25087666 25087667 25100902
cargo run --release --locked --features replay --bin replay -- cache-scale
```

For replay, pass an optional `--uncached-parent` to disable shared witness reads in both engines, then a round count and optional block numbers. The replay checks canonical receipts and compares warm suffix execution. Full builder search and bid quality remain open.

## How the synthetic prototype works

```rust
use ethrex_builder::workload::{increment, parent};

let base = parent(30_000_000);
let prefix = base.fork().run(&[increment(0, 0, 1, 1)])?.freeze()?;
let a = prefix.fork().run(&[increment(1, 0, 5, 2)])?.freeze()?;
let b = prefix.fork().run(&[increment(1, 0, 9, 3)])?.freeze()?;
assert_ne!(a.state_root(), b.state_root());
Ok::<(), ethrex_builder::Error>(())
```

A checkpoint holds the immutable block environment, accumulated gas, execution reports and changed accounts. Forking shares the prefix through an `Arc` and creates private LEVM state. A failed bundle consumes that branch. Freezing saves a new layer and recomputes exact storage roots for changed accounts. Depth is capped at eight nonempty layers. Freezing still copies the storage of each changed account, which may dominate for large contracts. The full-state rebuild is a small-fixture verification tool.

## What counts as a win?

Given the same parent, timestamped orders, hardware and deadline, which builder has the more valuable valid payload ready to deliver? Compare the **maximum affordable proposer payment at a fixed builder margin**. Track how often the builder can improve an existing candidate before the deadline.

A builder that finishes in 4 ms with 0.08 ETH available to pay the proposer loses to one that finishes in 7 ms with 0.09 ETH at a 10 ms deadline. At 5 ms the first builder wins if the second has no valid fallback. These numbers are illustrative.

See the [benchmark protocol](BENCHMARKS.md) for scoring, failure handling and the distinction between replay results and live auction wins.

## Target builder design

Late orders can change the end of an otherwise competitive block. Test whether reusing a transaction prefix across execution, scoring and payload assembly leaves enough time to evaluate more alternatives.

1. Pin the parent state and fix the block environment. Apply block-start system operations once.
2. Execute a common prefix in LEVM. Save an immutable checkpoint at a transaction boundary, including the executor state and block accounting.
3. Explore several suffixes using small, isolated in-memory overlays. Share immutable reads and discard losing branches. Bound retained memory, branch depth and snapshot lifetime.
4. Keep a valid fallback ready while evaluating replacements. Finalize competitive candidates, including proposer payment, receipts, withdrawals, requests, applicable access lists and state root. Validate independently.
5. Discard stale candidates on parent or environment changes. Never publish speculative writes to canonical state. Canonical publication remains subject to normal validation and fork choice.

Reuse requires an exact match on the parent, execution environment, ordered prefix and applicable order rules. Handle cancellations, replacements, reverts and gas or blob limits before accepting a candidate. A branch must see its own writes, deletions and storage wipes without affecting its siblings.

## Implementation sequence

- [x] Run synthetic Shanghai calls sequentially and from immutable prefix checkpoints. Compare reports, gas, winner and rebuilt state root.
- [x] Replay signed mainnet blocks and compare checkpoint lookup and suffix execution with the pinned rbuilder cache.
- [ ] Replay timestamped orders against a pinned rbuilder baseline. Preserve the input trace and configuration for paired comparisons.
- [ ] Build a sequential Ethrex reference implementation and compare execution outputs against independent validation.
- [ ] Measure fork latency, first-write cost, bytes copied and time to a completed payload.
- [ ] Experiment with reusing verified Merkle work on the best candidates. Keep root computation separate from publishing a block.
- [ ] Compare search strategies under fixed time and memory budgets. Run shadow builds before considering live bidding.
