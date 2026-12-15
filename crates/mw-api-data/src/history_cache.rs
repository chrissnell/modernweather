//! History's 60-second prefix cache, `/span`'s approach: the materialised buckets of an exact
//! range are kept, the unfinished tail never is.
//!
//! The key is the exact level-aligned prefix range, so a hit is the same buckets the store
//! would return; the TTL bounds how far behind a refresh of the aggregate the cache can be.
//! Buckets are kept unconverted, so every unit choice shares one entry.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use mw_component::{BucketLevel, RangeBucket, SpanColumn};
use mw_types::StationKey;

pub const TTL: Duration = Duration::from_secs(60);
const ENTRIES: usize = 128;

/// Which prefix an entry holds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub station: StationKey,
    pub level: BucketLevel,
    pub from: DateTime<Utc>,
    /// Where the materialised part stops: the range's end or the still-filling bucket.
    pub prefix_end: DateTime<Utc>,
    pub columns: Vec<SpanColumn>,
}

/// When it was kept, and the level buckets.
type Entry = (Instant, Arc<Vec<RangeBucket>>);

/// A map with insertion, so a `Mutex` rather than a copy-on-write swap; no lock is held
/// across a query.
#[derive(Debug, Default)]
pub struct HistoryCache {
    entries: Mutex<HashMap<Key, Entry>>,
}

impl HistoryCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, key: &Key) -> Option<Arc<Vec<RangeBucket>>> {
        let entries = self.entries.lock().ok()?;
        let (at, prefix) = entries.get(key)?;
        (at.elapsed() < TTL).then(|| Arc::clone(prefix))
    }

    /// Keep a prefix, dropping expired entries, then the oldest, when the map is full.
    pub fn put(&self, key: Key, prefix: Arc<Vec<RangeBucket>>) {
        let Ok(mut entries) = self.entries.lock() else {
            return;
        };
        if entries.len() >= ENTRIES {
            entries.retain(|_, (at, _)| at.elapsed() < TTL);
            if entries.len() >= ENTRIES {
                if let Some(oldest) = entries
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
                {
                    entries.remove(&oldest);
                }
            }
        }
        entries.insert(key, (Instant::now(), prefix));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mw_types::{Agg, MetricKey};

    fn key(minute: i64) -> Key {
        let t: DateTime<Utc> = "2026-12-14T00:00:00Z".parse().expect("an instant");
        Key {
            station: StationKey::new("backyard"),
            level: BucketLevel::Minute,
            from: t,
            prefix_end: t + chrono::Duration::minutes(minute),
            columns: vec![(MetricKey::OutTemp, Agg::Mean)],
        }
    }

    #[test]
    fn an_entry_is_found_only_under_its_exact_range() {
        let cache = HistoryCache::new();
        cache.put(key(60), Arc::new(Vec::new()));
        assert!(cache.get(&key(60)).is_some());
        assert!(cache.get(&key(61)).is_none());
    }

    #[test]
    fn a_full_cache_stays_at_its_bound_and_keeps_the_newest() {
        let cache = HistoryCache::new();
        let n = ENTRIES as i64 + 1;
        for m in 0..n {
            cache.put(key(m), Arc::new(Vec::new()));
        }
        let kept = (0..n).filter(|m| cache.get(&key(*m)).is_some()).count();
        assert_eq!(kept, ENTRIES);
        assert!(cache.get(&key(n - 1)).is_some());
    }
}
