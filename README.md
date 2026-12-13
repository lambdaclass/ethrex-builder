# ethrex-builder

An offline block-building experiment using [Ethrex LEVM](https://github.com/lambdaclass/ethrex/tree/aff30915be23fee314a3f3f86116e75c96095f68/crates/vm/levm). The first prototype compares replaying every candidate from scratch with executing a common prefix once. The default prototype uses in-memory storage. The optional candidate benchmark adds private ethrexdb branches.

[Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md) · [Benchmark protocol](BENCHMARKS.md) · [Candidate results](results/branches/README.md)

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

## Payload reconstruction and timed orders

[Public order replay and transfer comparison](results/orders/README.md) covers 1,057 public first sightings, 84 Flashbots solver runs and a restricted optimality check. The timed search and transfer comparison are separate experiments.

```sh
cargo build --release --locked --features branches --bin replay
bin="${CARGO_TARGET_DIR:-target}/release/replay"
out=$(mktemp -d)
"$bin" payload 25087668 all "$out/canonical.rlp"
"$bin" payload 25087668 0,1 "$out/alternative.json"
```

Pass zero-based transaction indices from the signed fixture, `empty` or `all`. An output path ending in `.json` writes an offline [engine_newPayloadV4](https://github.com/ethereum/execution-apis/blob/main/src/engine/prague.md#engine_newpayloadv4) request. Other paths receive block RLP. These candidates compute the full Ethereum trie root using authenticated witness paths. The separate projection experiment below has different semantics.

After [extracting traces](results/orders/README.md#reproduce), run `replay orders search TRACE.json` for a serial fallback or `replay orders parallel TRACE.json` for concurrent fallback construction. An optional final file path receives the eligible winner at 100 ms as an offline Engine request. Both commands print one CSV row per deadline. No request is sent.

Traces use `block`, `parent`, `start_ms` and a sorted `events` array. Each event carries `at_ms` in Unix milliseconds, a string `id`, and ordered `txs` containing hashes of signed transactions from the fixture. Each list is atomic. Set `allow_reverts` to true to accept reverted transactions. Reuse an ID to replace an order or send an empty list to cancel it. An earlier revision stays invalid after replacement. Public traces contain individual orders and lack private cancellations. Store private data outside Git.

## MEV replay and conflict search

[Reproduction instructions and measurements](results/conflicts/README.md) cover five landed public MEV-Share sequences and 77 controlled order sets. The landed replay checks recorded outcomes using RPC prestates. The optimizer experiments use the signed witness fixtures with reconstructed orders.

Run a controlled conflict using the bundled fixture and the replay binary above.

```sh
"$bin" interactions 25087668 > "$out/slots.jsonl"
python3 tools/conflicts.py "$out/slots.jsonl" "$out/cases"
trace="$out/cases/25087668-1-2-public-first.json"
"$bin" orders compare "$trace"
"$bin" orders conflict "$trace" "$out/conflict.json"
```

## Full-state replay

```sh
"$bin" full /path/to/isolated-snapshot ancestors.json block1.rlp block2.rlp
```

Use an isolated Format v6 copy containing `ethrexdb.dat` and `ethrexdb.code`. The database opens files exclusively and can maintain its sidecar index. Avoid live or shared working files. Supply up to 256 contiguous Ethrex JSON headers oldest first ending at the exact database head, then one canonical RLP file per child. The Osaka/BPO command accepts 1–32 blocks subject to the private branch memory limit. It checks the parent hash and root, executes with LEVM, verifies commitments, keeps newly deployed code private and checks the canonical head remains unchanged. Missing ancestors, code, invalid headers or mismatched roots fail the replay.

## Candidate roots

The `branches` feature pins [ethrexdb draft PR #1](https://github.com/lambdaclass/ethrexdb/pull/1). Cargo may require Git access to the private dependency during resolution even with the feature disabled. No running node is needed.

```sh
cargo test --release --locked --all-features
sh fixtures/fetch.sh
cargo run --release --locked --features branches --bin replay -- candidates 24 25087668 25087407
```

[Four policies](results/branches/README.md) compare sharing Merkle work with finalizing each candidate separately or only the winner. The alternative roots use a partial witness-derived state and cannot appear in a mainnet header.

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

See the [roadmap](ROADMAP.md) for completed work, next experiments and acceptance criteria.
