//! Synchronous CPU work with resident threads and ordered batch results.
//!
//! Live pipelines with the same worker budget share a lazily started pool.
//! No jobs or scene buffers are retained between calls; dropping the last
//! handle releases the pool. Single-item work stays on the calling thread.

use rayon::prelude::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};

static POOLS: Mutex<BTreeMap<usize, Weak<Pool>>> = Mutex::new(BTreeMap::new());

struct Pool {
    threads: usize,
    inner: OnceLock<rayon::ThreadPool>,
}

impl Pool {
    fn get(&self) -> &rayon::ThreadPool {
        self.inner.get_or_init(|| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(self.threads)
                .thread_name(|index| format!("blockscope-cpu-{index}"))
                .build()
                .expect("failed to create CPU workers")
        })
    }
}

/// A fixed CPU budget, shared without making callbacks or their results static.
#[derive(Clone)]
pub struct Workers {
    pool: Option<Arc<Pool>>,
}

impl Workers {
    /// Acquire a pool for this budget, without starting threads until needed.
    /// Budgets of zero or one execute serially.
    pub fn new(threads: usize) -> Self {
        if threads <= 1 {
            return Self { pool: None };
        }
        let mut pools = POOLS.lock().expect("CPU worker registry poisoned");
        pools.retain(|_, pool| pool.strong_count() != 0);
        let pool = pools
            .get(&threads)
            .and_then(Weak::upgrade)
            .unwrap_or_else(|| {
                let pool = Arc::new(Pool {
                    threads,
                    inner: OnceLock::new(),
                });
                pools.insert(threads, Arc::downgrade(&pool));
                pool
            });
        Self { pool: Some(pool) }
    }

    /// Join two independent operations on this budget, including nested maps.
    pub fn join<A: Send, B: Send>(
        &self,
        left: impl FnOnce() -> A + Send,
        right: impl FnOnce() -> B + Send,
    ) -> (A, B) {
        match &self.pool {
            Some(pool) => pool.get().install(|| rayon::join(left, right)),
            None => (left(), right()),
        }
    }

    /// Consume a batch, joining all work and returning results in input order.
    /// Worker panics propagate only after borrowed work has finished.
    pub fn map<T: Send, R: Send>(
        &self,
        items: Vec<T>,
        work: impl Fn(usize, T) -> R + Send + Sync,
    ) -> Vec<R> {
        if items.len() > 1
            && let Some(pool) = &self.pool
        {
            return pool.get().install(|| {
                items
                    .into_par_iter()
                    .enumerate()
                    .map(|(i, v)| work(i, v))
                    .collect()
            });
        }
        items
            .into_iter()
            .enumerate()
            .map(|(i, v)| work(i, v))
            .collect()
    }

    /// Visit independent indices without materializing a job list.
    pub fn for_each_index(&self, len: usize, work: impl Fn(usize) + Send + Sync) {
        if len > 1
            && let Some(pool) = &self.pool
        {
            pool.get()
                .install(|| (0..len).into_par_iter().for_each(work));
        } else {
            (0..len).for_each(work);
        }
    }

    /// Complete all borrowed work before returning or propagating a panic.
    pub fn for_each<T: Sync>(&self, items: &[T], work: impl Fn(&T) + Send + Sync) {
        if items.len() > 1
            && let Some(pool) = &self.pool
        {
            pool.get().install(|| items.par_iter().for_each(work));
        } else {
            items.iter().for_each(work);
        }
    }

    /// Mutate disjoint worker state without retaining borrows between batches.
    pub fn for_each_mut<T: Send>(&self, items: &mut [T], work: impl Fn(&mut T) + Send + Sync) {
        if items.len() > 1
            && let Some(pool) = &self.pool
        {
            pool.get().install(|| items.par_iter_mut().for_each(work));
        } else {
            items.iter_mut().for_each(work);
        }
    }
}

#[cfg(test)]
mod tests;
