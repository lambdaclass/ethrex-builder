//! An immutable index scoped to one build environment. Probe only lengths at
//! which checkpoints exist, comparing the entire ordered slice on a hash hit.
//! Many distinct lengths can still be expensive. The matched replay has one.
use super::flashbots::OrderId;
use std::{collections::BTreeMap, sync::Arc};

pub struct Index<T>(BTreeMap<usize, ahash::HashMap<Vec<OrderId>, Arc<T>>>);

impl<T> Index<T> {
    pub fn new() -> Self {
        Self(BTreeMap::new())
    }

    pub fn insert(&mut self, ids: &[OrderId], state: Arc<T>) {
        assert!(!ids.is_empty());
        self.0
            .entry(ids.len())
            .or_default()
            .insert(ids.to_vec(), state);
    }

    pub fn get(&self, orders: &[OrderId]) -> Option<(usize, Arc<T>)> {
        self.0
            .range(..=orders.len())
            .rev()
            .find_map(|(&n, states)| states.get(&orders[..n]).map(|state| (n, Arc::clone(state))))
    }
}
