use super::*;
use alloy_primitives::U256;
use ethrex_levm::{
    tracing::LevmCallTracer,
    vm::{VM, VMType, VmScratch},
};
use ethrex_vm::{Evm, VmDatabase};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) struct Plan {
    pub indices: Vec<usize>,
    revisions: Vec<usize>,
}

pub(super) fn opening(r: &Replay) -> Result<U256> {
    Ok(r.db
        .get_account_state(r.block.header.coinbase)?
        .map(|a| U256::from_be_bytes(a.balance.to_big_endian()))
        .unwrap_or_default())
}

// Bundle attempts have a private journal. A sender nonce collision or a
// disallowed revert discards every write, even if the first transaction succeeded.
pub(super) fn plan(r: &Replay, t: &Tape, active: &[usize], limit: u64, rank: bool) -> Result<Plan> {
    let mut db = Evm::new_for_l1(r.db.clone(), Arc::new(NativeCrypto)).db;
    let header = &r.block.header;
    let txs = &r.block.body.transactions;
    let mut pending = active.to_vec();
    if rank {
        pending.sort_by_cached_key(|&i| {
            std::cmp::Reverse(
                t.orders[i]
                    .indices
                    .iter()
                    .filter_map(|&j| txs[j].effective_gas_tip(header.base_fee_per_gas))
                    .max()
                    .unwrap_or_default(),
            )
        });
    }
    let mut plan = Plan {
        indices: vec![],
        revisions: vec![],
    };
    let mut chosen = HashSet::new();
    let mut gas = 0;
    let mut blobs = 0;
    let max_blobs = r
        .config
        .get_fork_blob_schedule(header.timestamp)
        .context("missing blob schedule")?
        .max as usize;
    let mut scratch = VmScratch::new();
    while !pending.is_empty() && limit - gas >= 21000 {
        let prev = plan.indices.len();
        let mut retry = vec![];
        'attempt: for revision in pending {
            let order = &t.orders[revision];
            if order.indices.iter().any(|i| chosen.contains(i)) {
                continue;
            }
            let first = order.indices[0];
            let nonce = db.get_account(r.senders[first])?.info.nonce;
            if txs[first].nonce() > nonce {
                retry.push(revision);
                continue;
            }
            if txs[first].nonce() < nonce {
                continue;
            }
            let mut trial = db.clone();
            let (mut next_gas, mut next_blobs) = (gas, blobs);
            for &i in &order.indices {
                let tx = &txs[i];
                next_blobs += tx.blob_versioned_hashes().len();
                if tx.gas_limit() > limit - next_gas || next_blobs > max_blobs {
                    continue 'attempt;
                }
                let Ok(mut vm) = VM::new_with_scratch(
                    r.environments[i].clone(),
                    &mut trial,
                    tx,
                    LevmCallTracer::disabled(),
                    VMType::L1,
                    &NativeCrypto,
                    None,
                    &mut scratch,
                ) else {
                    continue 'attempt;
                };
                let result = vm.execute();
                vm.reclaim_into_scratch(&mut scratch);
                let Ok(report) = result else {
                    continue 'attempt;
                };
                if !report.is_success() && !order.allow_reverts {
                    continue 'attempt;
                }
                next_gas += report.gas_spent;
            }
            db = trial;
            gas = next_gas;
            blobs = next_blobs;
            chosen.extend(order.indices.iter().copied());
            plan.indices.extend(&order.indices);
            plan.revisions.push(revision);
        }
        if plan.indices.len() == prev {
            break;
        }
        pending = retry;
    }
    Ok(plan)
}

struct Ready {
    us: u64,
    plan: Plan,
    score: U256,
    bytes: Vec<u8>,
}

fn best<'a>(ready: &'a [Ready], active: &[usize], us: u64) -> Option<&'a Ready> {
    ready
        .iter()
        .filter(|r| {
            r.us <= us
                && r.plan
                    .revisions
                    .iter()
                    .all(|i| active.binary_search(i).is_ok())
        })
        .max_by_key(|r| (r.score, std::cmp::Reverse(r.us)))
}

const LIMIT: u64 = 100_000;
pub(super) fn run(r: &Replay, t: &Tape, output: Option<String>, parallel: bool) -> Result<()> {
    let verifier = Baseline::prepared(r)?;
    let initial = opening(r)?;
    let start = Instant::now();
    let now = || start.elapsed().as_micros() as u64;
    let fallback = || -> Result<Ready> {
        let payload = payload::build(r, &verifier, &[])?;
        let bytes = payload.engine_request()?;
        Ok(Ready {
            us: now(),
            plan: Plan {
                indices: vec![],
                revisions: vec![],
            },
            score: payload.balance,
            bytes,
        })
    };
    let mut ready: Vec<Ready> = Vec::new();
    let mut failures = vec![];
    // Capture completion before joining. A later challenger cannot backdate
    // its result and a slow challenger cannot erase a completed fallback.
    std::thread::scope(|scope| -> Result<()> {
        let worker = if parallel {
            Some(scope.spawn(fallback))
        } else {
            ready.push(fallback()?);
            None
        };
        explore(r, t, &verifier, now, &mut ready, &mut failures)?;
        if let Some(worker) = worker {
            ready.push(
                worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("fallback worker failed"))??,
            );
        }
        Ok(())
    })?;
    for ms in [5, 10, 20, 50, 100] {
        let active = t.active(ms * 1000);
        let failed = failures.partition_point(|us| *us <= ms * 1000);
        print!("{},{ms},{},", r.block.header.number, active.len());
        if let Some(row) = best(&ready, &active, ms * 1000) {
            if ms == 100
                && let Some(path) = &output
            {
                std::fs::write(path, &row.bytes)?;
            }
            println!(
                "{},{},{},{},{}",
                row.us,
                row.plan.indices.len(),
                row.score.saturating_sub(initial),
                row.bytes.len(),
                failed
            );
        } else {
            println!("miss,0,0,0,{failed}");
            ensure!(
                ms != 100 || output.is_none(),
                "no eligible payload by 100 ms"
            );
        }
    }
    Ok(())
}

fn explore(
    r: &Replay,
    t: &Tape,
    verifier: &Baseline,
    now: impl Fn() -> u64,
    ready: &mut Vec<Ready>,
    failures: &mut Vec<u64>,
) -> Result<()> {
    let mut last = None;
    while now() < LIMIT {
        let elapsed = now();
        let active = t.active(elapsed);
        if last.as_ref() == Some(&active) {
            let next = t
                .orders
                .iter()
                .find(|o| o.time > t.start.saturating_add(elapsed / 1000))
                .map(|o| (o.time - t.start).saturating_mul(1000));
            let Some(next) = next.filter(|&x| x <= LIMIT) else {
                break;
            };
            std::thread::sleep(Duration::from_micros(next.saturating_sub(now())));
            continue;
        }
        for rank in [true, false] {
            if now() >= LIMIT {
                break;
            }
            let plan = plan(r, t, &active, r.block.header.gas_limit, rank)?;
            if plan.indices.is_empty()
                || ready.iter().any(|x| x.plan.revisions == plan.revisions)
                || now() >= LIMIT
            {
                continue;
            }
            match payload::build(r, verifier, &plan.indices) {
                Ok(payload) => {
                    let mut cursor = 0;
                    for &id in &plan.revisions {
                        let o = &t.orders[id];
                        let end = cursor + o.indices.len();
                        ensure!(
                            o.allow_reverts
                                || payload.receipts[cursor..end].iter().all(|r| r.succeeded),
                            "disallowed bundle revert"
                        );
                        cursor = end;
                    }
                    let bytes = payload.engine_request()?;
                    ready.push(Ready {
                        us: now(),
                        score: payload.balance,
                        plan,
                        bytes,
                    });
                }
                Err(e) => {
                    failures.push(now());
                    eprintln!("discarded unverified candidate: {e}");
                }
            }
        }
        last = Some(active);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tape() -> Tape {
        let order = |id: &str, time, indices| Order {
            id: id.into(),
            time,
            indices,
            allow_reverts: true,
        };
        Tape {
            start: 100,
            orders: vec![
                order("a", 98, vec![0]),
                order("a", 108, vec![1]),
                order("a", 110, vec![]),
                order("a", 112, vec![0]),
            ],
        }
    }

    #[test]
    fn deadlines_and_revocations_cannot_resurrect_a_candidate() {
        let t = tape();
        let candidate = |us, score, revisions| Ready {
            us,
            plan: Plan {
                indices: vec![],
                revisions,
            },
            score: U256::from(score as u64),
            bytes: vec![],
        };
        let rows = [
            candidate(1000, 0, vec![]),
            candidate(2000, 9, vec![0]),
            candidate(9000, 10, vec![1]),
        ];
        for (us, at) in [
            (999, None),
            (1000, Some(1000)),
            (7999, Some(2000)),
            (8000, Some(1000)),
            (9000, Some(9000)),
            (10000, Some(1000)),
            (13000, Some(1000)),
        ] {
            assert_eq!(best(&rows, &t.active(us), us).map(|r| r.us), at);
        }
    }

    #[test]
    fn atomic_failure_releases_sender_for_another_order() -> Result<()> {
        let r = load(25087668, true)?;
        let mut t = tape();
        // Repeating a signed transaction consumes the wrong nonce on the second
        // attempt. The parser would reject this duplicate before execution.
        t.orders[0].indices = vec![0, 0];
        let p = plan(&r, &t, &[0, 3], r.block.header.gas_limit, false)?;
        assert_eq!(p.revisions, vec![3]);
        assert_eq!(p.indices, vec![0]);
        assert!(plan(&r, &t, &[3], 20000, true)?.indices.is_empty());
        Ok(())
    }

    #[test]
    fn invalid_traces_fail_closed() -> Result<()> {
        let r = load(25087668, true)?;
        let tx = r.block.body.transactions[0].hash(&NativeCrypto);
        let event = |at_ms, txs| Event {
            id: "a".into(),
            at_ms,
            txs,
            allow_reverts: false,
        };
        let trace = |events| Trace {
            block: 25087668,
            parent: r.block.header.parent_hash,
            start_ms: 100,
            events,
        };
        assert!(Tape::parse(&r, trace(vec![event(10, vec![H256::zero()])])).is_err());
        assert!(Tape::parse(&r, trace(vec![event(10, vec![tx, tx])])).is_err());
        assert!(Tape::parse(&r, trace(vec![event(10, vec![tx]), event(9, vec![])])).is_err());
        let mut wrong = trace(vec![]);
        wrong.parent = H256::zero();
        assert!(Tape::parse(&r, wrong).is_err());
        Ok(())
    }
}
