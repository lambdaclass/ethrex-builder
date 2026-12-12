//! Use LEVM's immutable per-account cache for witness-backed branches. Each
//! child gets its own transaction journal, transient state and gas accounting.
use super::Replay;
use alloy_primitives::U256;
use anyhow::Result;
use ethrex_common::{H256, seeded_hash::SeededHashMap, types::Code};
use ethrex_crypto::NativeCrypto;
use ethrex_levm::{
    db::{
        Database,
        gen_db::{CacheDB, GeneralizedDatabase},
    },
    vm::VMType,
};
use ethrex_vm::{Evm, backends::levm::LEVM};
use std::sync::Arc;

pub struct Prefix {
    store: Arc<dyn Database>,
    accounts: Arc<CacheDB>,
    deployed: SeededHashMap<H256, Code>,
    pub len: usize,
}

impl Prefix {
    pub fn new(r: &Replay, len: usize) -> Result<Self> {
        let mut db = Evm::new_for_l1(r.db.clone(), Arc::new(NativeCrypto)).db;
        execute(r, &mut db, 0..len, true)?;
        // Parent bytecode remains accessible through the witness. Newly
        // created code is needed even when only its account was checkpointed.
        let source = r.db.read_lock()?;
        let mut deployed = db.codes;
        deployed.retain(|hash, _| !source.codes_hashed.contains_key(hash));
        Ok(Self {
            store: db.store,
            accounts: Arc::new(db.current_accounts_state),
            deployed,
            len,
        })
    }

    pub fn suffix(&self, r: &Replay, end: usize, check: bool) -> Result<(u64, U256)> {
        let mut db =
            GeneralizedDatabase::new_with_shared_base(self.store.clone(), self.accounts.clone());
        db.codes.clone_from(&self.deployed);
        execute(r, &mut db, self.len..end, check)
    }
}

fn execute(
    r: &Replay,
    db: &mut GeneralizedDatabase,
    indices: std::ops::Range<usize>,
    check: bool,
) -> Result<(u64, U256)> {
    let mut gas = 0;
    for i in indices {
        let report = LEVM::execute_tx(
            &r.block.body.transactions[i],
            r.senders[i],
            &r.block.header,
            db,
            VMType::L1,
            &NativeCrypto,
            None,
        )?;
        gas += report.gas_spent;
        if check {
            r.check(i, report.gas_spent, report.is_success(), &report.logs)?;
        }
    }
    let balance = db.get_account(r.block.header.coinbase)?.info.balance;
    Ok((gas, U256::from_be_bytes(balance.to_big_endian())))
}
