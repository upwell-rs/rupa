//! The LRU shards of the render cache, keyed by the hash of a shape.

use std::sync::{Arc, Mutex, PoisonError};

use hashlink::LruCache;

use super::render::Entry;

pub(super) const SHARDS: usize = 16;

pub(super) type Shard = Mutex<LruCache<u64, Arc<Entry>, PassThrough>>;

pub(super) fn shard_capacity(capacity: usize) -> usize {
    capacity.div_ceil(SHARDS)
}

pub(super) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // The cache holds no invariants a panic could break mid-update.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// FxHash-style mixing; tokens are compared exactly anyway.
pub(super) fn hash(tokens: &[u64]) -> u64 {
    tokens.iter().fold(0u64, |h, &t| {
        (h.rotate_left(5) ^ t).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95)
    })
}

/// Keys of the LRU are already hashes: pass them through.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct PassThrough;

impl std::hash::BuildHasher for PassThrough {
    type Hasher = PassThroughHasher;
    fn build_hasher(&self) -> PassThroughHasher {
        PassThroughHasher(0)
    }
}

pub(super) struct PassThroughHasher(u64);

impl std::hash::Hasher for PassThroughHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(8) ^ u64::from(b)).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}
