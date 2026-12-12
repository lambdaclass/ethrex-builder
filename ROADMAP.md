# Ethrex Builder roadmap

Our target is the highest independently valid proposer payment ready by a fixed deadline at a fixed builder margin. Use the [paired replay protocol](BENCHMARKS.md). Count a miss even when a better candidate finishes just after the cutoff.

## What we have

- [Synthetic LEVM checkpoints](results/README.md) isolate alternative executions.
- [Signed replay](results/radix/README.md) compares prefix lookup and suffix execution with a pinned rbuilder simulation cache.
- [Candidate root experiment](results/branches/README.md) uses [ethrexdb draft PR #1](https://github.com/lambdaclass/ethrexdb/pull/1). Sharing Merkle work helped when several alternatives needed roots. Finalizing only the highest scoring candidate usually took less time. The experiment covers a partial state and leaves payload validation and bid quality open.

## 1. Build a trustworthy comparison

- [ ] Implement a sequential reference on a complete pinned parent. Include system operations, withdrawals, requests, blob limits, receipts, applicable access lists, payments, refunds and serialization. Validate the finished block independently, including proposer balance and actual builder margin.
- [ ] Capture authorized timestamped orders, cancellations and replacements with bundle atomicity and revert rules. Keep private order data out of Git. Use synthetic arrival schedules for deterministic tests and report those separately.
- [ ] Feed identical inputs to sequential Ethrex, branching Ethrex and pinned rbuilder. Match CPUs, memory, fork rules and deadlines. First force identical candidate sequences to expose correctness or accounting differences. Then let each builder search independently.

Exit when a replay can explain every scored payment and reject invalid, late, stale or cancelled results. The first output should be a curve of affordable proposer payment over time per slot.

## 2. Keep a fallback while exploring better blocks

- [ ] Compare finalizing every candidate, finalizing the winner at the end and keeping one completed fallback while a challenger runs. Start with a quick feasible block. Reserve the measured finalization and delivery budget before starting another attempt.
- [ ] Inject a valuable late order, a cancellation of the current leader and a parent change at controlled offsets. A cancelled fallback loses eligibility immediately. A changed parent invalidates the whole search.
- [ ] Repeat on a full ethrexdb snapshot with several workers and checkpoint activity. Measure time to first valid payload, improvement latency, branch bytes, peak live memory, snapshot lifetime, read I/O and checkpoint lag. Bound the entire branch tree as well as individual paths. Discard speculative state without publishing it.

Choose a policy on calibration slots, then freeze it. Require higher payment by the deadline on held-out slots with no invalid results and acceptable misses and memory use.

## 3. Test research ideas in order

### Measure missed opportunities on small conflicts

[Exploiting Multi-Core Parallelism in Blockchain Validation and Construction](https://arxiv.org/abs/2602.03444) models reward under time and conflict constraints. Adapt its exact-versus-heuristic comparison to bundles whose values change with ordering.

- [ ] Freeze the surrounding block and enumerate legal subsets and permutations of up to six competing orders offline. Execute each with LEVM, including the downstream suffix and payment. Record the best valid value within this restricted set. Use only orders visible by the chosen cutoff.
- [ ] Compare greedy ordering, conflict-group search and a search that spends the next millisecond on the group with the highest estimated additional payment per millisecond. Report missed wei against the restricted optimum, CPU time and deadline misses. Include nonce chains, overlapping pools, independent orders and cancellations. Expand to larger groups only if the opportunity is material.

### Reuse execution after the first differing order

[Forerunner](https://www.microsoft.com/en-us/research/wp-content/uploads/2021/09/Forerunner_final_full.pdf) explores speculative reuse under execution constraints. Start with stricter exact input matching in shadow mode.

- [ ] Replace one early order and replay the entire suffix. Record account existence, balances, nonce, code, storage, reads in reverted calls, block context, fee recipient effects and gas constraints. Treat incomplete traces or unsupported semantics as misses.
- [ ] Predict which transactions could reuse a result. Always re-execute and compare state changes, gas, success, logs, return values and receipt accounting. Block adoption on any false acceptance. Compare saved execution time against tracking, validation and patch costs across low and high conflict traces.

### Parallelize only where it pays

- [ ] Compare [Flashbots-style conflict groups](https://writings.flashbots.net/parallel-builder) with independent search workers. Inside an already ordered candidate, test [Block-STM](https://arxiv.org/abs/2203.06871) style speculative execution with ordered validation and retry. Track conflicts, wasted work and the longest dependency chain separately from search quality.
- [ ] Consider JIT compilation only if profiling still attributes substantial deadline losses to repeatedly executed bytecode. Charge compile time, cold starts and code cache memory. Keep LEVM as the differential reference.

## 4. Shadow operation and other uses

- [ ] Run without submitting bids. Validate payloads against a second client and measure delivery overhead, stale-parent handling, cancellations and fallback availability. Decide on live operation separately after reviewing risk limits and the held-out results.
- [ ] Reuse the isolated executor for private bundle simulation, order-placement comparisons and reproducible debugging. Benchmark isolation, resource limits and cleanup before exposing it to multiple tenants.
