# ethrex-builder

An experimental Ethereum block builder using [Ethrex](https://github.com/lambdaclass/ethrex) and [ethrexdb](https://github.com/lambdaclass/ethrexdb). The first milestone is an offline comparison with [Flashbots rbuilder](https://github.com/flashbots/rbuilder). This repository currently contains the design and benchmark protocol. No builder or benchmark results are available yet.

## What counts as a win?

Given the same parent, timestamped orders, hardware and deadline, which builder has the more valuable valid payload ready to deliver? Compare the **maximum affordable proposer payment at a fixed builder margin**. Track how often the builder can improve an existing candidate before the deadline.

A builder that finishes in 4 ms with 0.08 ETH available to pay the proposer loses to one that finishes in 7 ms with 0.09 ETH at a 10 ms deadline. At 5 ms the first builder wins if the second has no valid fallback. These numbers are illustrative.

See the [benchmark protocol](BENCHMARKS.md) for scoring, failure handling and the distinction between replay results and live auction wins.

## First experiment

Late orders can change the end of an otherwise competitive block. Test whether reusing a transaction prefix across execution, scoring and payload assembly leaves enough time to evaluate more alternatives.

1. Pin the parent state and fix the block environment. Apply block-start system operations once.
2. Execute a common prefix in LEVM. Save an immutable checkpoint at a transaction boundary, including the executor state and block accounting.
3. Explore several suffixes using small, isolated in-memory overlays. Share immutable reads and discard losing branches. Bound retained memory, branch depth and snapshot lifetime.
4. Keep a valid fallback ready while evaluating replacements. Finalize competitive candidates, including proposer payment, receipts, withdrawals, requests, applicable access lists and state root. Validate independently.
5. Discard stale candidates on parent or environment changes. Never publish speculative writes to canonical state. Canonical publication remains subject to normal validation and fork choice.

Reuse requires an exact match on the parent, execution environment, ordered prefix and applicable order rules. Handle cancellations, replacements, reverts and gas or blob limits before accepting a candidate. A branch must see its own writes, deletions and storage wipes without affecting its siblings.

## Implementation sequence

- [ ] Replay timestamped orders against a pinned rbuilder baseline. Preserve the input trace and configuration for paired comparisons.
- [ ] Build a sequential Ethrex reference implementation and compare execution outputs against independent validation.
- [ ] Add shared prefix checkpoints and measure fork latency, first-write cost, bytes copied and time to a completed payload.
- [ ] Experiment with reusing verified Merkle work on the best candidates. Keep root computation separate from publishing a block.
- [ ] Compare search strategies under fixed time and memory budgets. Run shadow builds before considering live bidding.
