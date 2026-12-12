# Changelog

## Unreleased

- Added the optional `branches` replay mode with pinned [ethrexdb snapshot branches](https://github.com/lambdaclass/ethrexdb/pull/1). Candidate state remains private to the experiment.
- Added signed continuations, simple reordered pairs, independent projected trie rebuilds, missing-read checks and stable winner selection.
- Published [four finalization strategies on ten witnesses](results/branches/README.md), three runs and a summary script. Candidate roots represent the witness working set only.
- Added the [roadmap](ROADMAP.md) for deadline-based comparisons, research experiments and shadow operation.

## Initial prototypes

- [7bbab72](https://github.com/lambdaclass/ethrex-builder/commit/7bbab72) added compressed prefix lookup, shared parent reads and LEVM scratch reuse.
- [c847d1f](https://github.com/lambdaclass/ethrex-builder/commit/c847d1f) added signed witness replay and comparison with the rbuilder simulation cache.
- [a373565](https://github.com/lambdaclass/ethrex-builder/commit/a373565) introduced immutable LEVM checkpoints and synthetic candidate replay.
- [1a23a70](https://github.com/lambdaclass/ethrex-builder/commit/1a23a70) documented the builder design and comparison protocol.
