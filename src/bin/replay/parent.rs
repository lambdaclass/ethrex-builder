//! Read-through cache for the immutable post-system-call witness. Cache lifetime
//! is one replay. Account and storage deltas always live in the child VM.
use ethrex_common::{
    Address, H256, U256,
    types::{
        AccountState, ChainConfig, Code, CodeMetadata,
        block_execution_witness::{GuestProgramState, GuestProgramStateError},
    },
};
use ethrex_vm::{EvmError, GuestProgramStateWrapper, VmDatabase};
use parking_lot::RwLock;
use std::{collections::HashMap, hash::Hash, sync::Arc};

const ACCOUNT_LIMIT: usize = 16_384;
const SLOT_LIMIT: usize = 65_536;

#[derive(Default)]
struct Reads {
    accounts: RwLock<HashMap<Address, Option<AccountState>>>,
    slots: RwLock<HashMap<(Address, H256), Option<U256>>>,
}

fn read<K: Eq + Hash, V: Copy>(
    cache: &RwLock<HashMap<K, V>>,
    key: K,
    limit: usize,
    fetch: impl FnOnce() -> Result<V, EvmError>,
) -> Result<V, EvmError> {
    if let Some(&value) = cache.read().get(&key) {
        return Ok(value);
    }
    // Don't hold the lock through a witness read. A race can duplicate a read,
    // but the witness is fixed and only successful answers are admitted.
    let value = fetch()?;
    let mut cache = cache.write();
    if cache.len() < limit {
        cache.insert(key, value);
    }
    Ok(value)
}

#[derive(Clone)]
pub struct Parent {
    source: GuestProgramStateWrapper,
    reads: Option<Arc<Reads>>,
}

impl Parent {
    pub fn new(source: GuestProgramStateWrapper, enabled: bool) -> Self {
        Self {
            source,
            reads: enabled.then(Arc::default),
        }
    }

    #[cfg(feature = "branches")]
    pub(super) fn captured_reads(&self) -> anyhow::Result<super::candidates::Projection> {
        let reads = self
            .reads
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("expected a cached witness"))?;
        let accounts = reads.accounts.read();
        let slots = reads.slots.read();
        anyhow::ensure!(
            accounts.len() < ACCOUNT_LIMIT && slots.len() < SLOT_LIMIT,
            "read cache may have saturated, cannot project the witness"
        );
        Ok(super::candidates::Projection {
            accounts: accounts.clone(),
            slots: slots.clone(),
        })
    }

    pub fn read_lock(
        &self,
    ) -> Result<std::sync::RwLockReadGuard<'_, GuestProgramState>, GuestProgramStateError> {
        self.source.read_lock()
    }
}

impl VmDatabase for Parent {
    fn get_account_state(&self, address: Address) -> Result<Option<AccountState>, EvmError> {
        let fetch = || self.source.get_account_state(address);
        match &self.reads {
            Some(c) => read(&c.accounts, address, ACCOUNT_LIMIT, fetch),
            None => fetch(),
        }
    }

    fn get_storage_slot(&self, address: Address, key: H256) -> Result<Option<U256>, EvmError> {
        let fetch = || self.source.get_storage_slot(address, key);
        match &self.reads {
            Some(c) => read(&c.slots, (address, key), SLOT_LIMIT, fetch),
            None => fetch(),
        }
    }

    fn get_account_code(&self, hash: H256) -> Result<Code, EvmError> {
        self.source.get_account_code(hash)
    }
    fn get_code_metadata(&self, hash: H256) -> Result<CodeMetadata, EvmError> {
        self.source.get_code_metadata(hash)
    }
    fn get_chain_config(&self) -> Result<ChainConfig, EvmError> {
        self.source.get_chain_config()
    }
    fn get_block_hash(&self, n: u64) -> Result<H256, EvmError> {
        self.source.get_block_hash(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absence_is_cached_but_errors_and_overflow_are_not() {
        let cache = RwLock::new(HashMap::new());
        assert!(read(&cache, 1, 1, || Err(EvmError::DB("unavailable".into()))).is_err());
        assert_eq!(read(&cache, 1, 1, || Ok(None)).unwrap(), None);
        assert_eq!(
            read(&cache, 1, 1, || panic!("unexpected fetch")).unwrap(),
            None
        );
        for n in 1..=2 {
            assert_eq!(read(&cache, 2, 1, || Ok(Some(n))).unwrap(), Some(n));
        }
        assert_eq!(cache.read().len(), 1);
    }
}
