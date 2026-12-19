//! Cache layer tests with in-memory fake — issue #1910.
//!
//! Tests expiry, invalidation, pattern invalidation, and metrics for both
//! the local `Cache` and the `DistributedCache` (which serves as the
//! in-process fake when no Redis URL is provided).

use scavenger_backend::cache::{Cache, CacheMetrics, DistributedCache};
use std::time::Duration;

// ── Expiry ────────────────────────────────────────────────────────────────────

#[test]
fn local_cache_zero_ttl_entry_is_immediately_expired() {
    let cache = Cache::new(60);
    cache.set_with_ttl("k".into(), b"v".to_vec(), Duration::ZERO);
    assert_eq!(cache.get("k"), None, "zero-TTL entry must not be readable");
}

#[test]
fn distributed_cache_zero_ttl_entry_is_immediately_expired() {
    let cache = DistributedCache::new(60, None);
    cache.set_with_ttl("k".into(), b"v".to_vec(), Duration::ZERO);
    assert_eq!(cache.get("k"), None);
}

#[test]
fn local_cache_positive_ttl_entry_is_readable() {
    let cache = Cache::new(60);
    cache.set_with_ttl("alive".into(), b"yes".to_vec(), Duration::from_secs(60));
    assert_eq!(cache.get("alive"), Some(b"yes".to_vec()));
}

#[test]
fn distributed_cache_positive_ttl_entry_is_readable() {
    let cache = DistributedCache::new(60, None);
    cache.set_with_ttl("alive".into(), b"yes".to_vec(), Duration::from_secs(60));
    assert_eq!(cache.get("alive"), Some(b"yes".to_vec()));
}

#[test]
fn local_cache_default_ttl_applied_via_set() {
    let cache = Cache::new(60);
    cache.set("key".into(), b"data".to_vec());
    assert_eq!(cache.get("key"), Some(b"data".to_vec()));
}

#[test]
fn distributed_cache_default_ttl_applied_via_set() {
    let cache = DistributedCache::new(60, None);
    cache.set("key".into(), b"data".to_vec());
    assert_eq!(cache.get("key"), Some(b"data".to_vec()));
}

#[test]
fn local_cache_zero_default_ttl_means_all_entries_expire_immediately() {
    let cache = Cache::new(0);
    cache.set("k".into(), b"v".to_vec());
    assert_eq!(cache.get("k"), None);
}

#[test]
fn distributed_cache_zero_default_ttl_means_all_entries_expire_immediately() {
    let cache = DistributedCache::new(0, None);
    cache.set("k".into(), b"v".to_vec());
    assert_eq!(cache.get("k"), None);
}

/// Re-setting an expired key with a fresh TTL makes it readable again.
#[test]
fn local_cache_reset_expired_key_makes_it_readable() {
    let cache = Cache::new(0);
    cache.set("k".into(), b"old".to_vec());
    assert_eq!(cache.get("k"), None, "must be expired with TTL=0");
    cache.set_with_ttl("k".into(), b"new".to_vec(), Duration::from_secs(60));
    assert_eq!(cache.get("k"), Some(b"new".to_vec()));
}

#[test]
fn distributed_cache_reset_expired_key_makes_it_readable() {
    let cache = DistributedCache::new(0, None);
    cache.set("k".into(), b"old".to_vec());
    assert_eq!(cache.get("k"), None);
    cache.set_with_ttl("k".into(), b"new".to_vec(), Duration::from_secs(60));
    assert_eq!(cache.get("k"), Some(b"new".to_vec()));
}

// ── Invalidation ──────────────────────────────────────────────────────────────

#[test]
fn local_cache_invalidate_removes_the_key() {
    let cache = Cache::new(60);
    cache.set("x".into(), b"1".to_vec());
    cache.invalidate("x");
    assert_eq!(cache.get("x"), None);
}

#[test]
fn distributed_cache_invalidate_removes_the_key() {
    let cache = DistributedCache::new(60, None);
    cache.set("x".into(), b"1".to_vec());
    cache.invalidate("x");
    assert_eq!(cache.get("x"), None);
}

#[test]
fn local_cache_invalidate_missing_key_does_not_panic() {
    let cache = Cache::new(60);
    cache.invalidate("missing"); // must not panic
}

#[test]
fn distributed_cache_invalidate_missing_key_does_not_panic() {
    let cache = DistributedCache::new(60, None);
    cache.invalidate("missing");
}

#[test]
fn local_cache_clear_removes_all_entries() {
    let cache = Cache::new(60);
    cache.set("a".into(), b"1".to_vec());
    cache.set("b".into(), b"2".to_vec());
    cache.clear();
    assert_eq!(cache.get("a"), None);
    assert_eq!(cache.get("b"), None);
    assert!(cache.is_empty());
}

#[test]
fn distributed_cache_clear_removes_all_entries() {
    let cache = DistributedCache::new(60, None);
    cache.set("a".into(), b"1".to_vec());
    cache.set("b".into(), b"2".to_vec());
    cache.clear();
    assert_eq!(cache.get("a"), None);
    assert_eq!(cache.get("b"), None);
}

#[test]
fn local_cache_pattern_invalidation_removes_matching_keys_only() {
    let cache = Cache::new(60);
    cache.set("waste:1".into(), b"a".to_vec());
    cache.set("waste:2".into(), b"b".to_vec());
    cache.set("other:1".into(), b"c".to_vec());
    cache.invalidate_pattern("waste"); // Cache uses invalidate_pattern
    assert_eq!(cache.get("waste:1"), None);
    assert_eq!(cache.get("waste:2"), None);
    assert_eq!(cache.get("other:1"), Some(b"c".to_vec()), "non-matching key must survive");
}

#[test]
fn distributed_cache_pattern_invalidation_removes_matching_keys_only() {
    let cache = DistributedCache::new(60, None);
    cache.set("user:a".into(), b"1".to_vec());
    cache.set("user:b".into(), b"2".to_vec());
    cache.set("config".into(), b"3".to_vec());
    cache.invalidate_with_pattern("user");
    assert_eq!(cache.get("user:a"), None);
    assert_eq!(cache.get("user:b"), None);
    assert_eq!(cache.get("config"), Some(b"3".to_vec()));
}

#[test]
fn distributed_cache_pattern_invalidation_no_match_is_noop() {
    let cache = DistributedCache::new(60, None);
    cache.set("key".into(), b"v".to_vec());
    cache.invalidate_with_pattern("nomatch");
    assert_eq!(cache.get("key"), Some(b"v".to_vec()));
}

// ── Metrics ───────────────────────────────────────────────────────────────────

#[test]
fn local_cache_metrics_track_hits_and_misses() {
    let cache = Cache::new(60);
    cache.set("k".into(), b"v".to_vec());
    cache.get("k"); // hit
    cache.get("k"); // hit
    cache.get("missing"); // miss

    let m = cache.get_metrics();
    assert_eq!(m.hits, 2);
    assert_eq!(m.misses, 1);
    assert_eq!(m.total_requests, 3);
}

#[test]
fn local_cache_metrics_hit_rate_is_correct() {
    let cache = Cache::new(60);
    cache.set("k".into(), b"v".to_vec());
    cache.get("k"); // hit
    cache.get("nope"); // miss

    let m = cache.get_metrics();
    assert!((m.hit_rate() - 0.5).abs() < 1e-9);
}

#[test]
fn local_cache_metrics_zero_requests_gives_zero_hit_rate() {
    let cache = Cache::new(60);
    assert_eq!(cache.get_metrics().hit_rate(), 0.0);
}

#[test]
fn distributed_cache_metrics_track_hits_and_misses() {
    let cache = DistributedCache::new(60, None);
    cache.set("k".into(), b"v".to_vec());
    cache.get("k"); // hit
    cache.get("gone"); // miss

    let m = cache.get_metrics();
    assert_eq!(m.hits, 1);
    assert_eq!(m.misses, 1);
}

// ── Version tracking (DistributedCache) ──────────────────────────────────────

#[test]
fn distributed_cache_version_starts_at_one_on_first_set() {
    let cache = DistributedCache::new(60, None);
    cache.set("k".into(), b"v".to_vec());
    assert_eq!(cache.get_version("k"), Some(1));
}

#[test]
fn distributed_cache_version_increments_on_overwrite() {
    let cache = DistributedCache::new(60, None);
    cache.set("k".into(), b"v1".to_vec());
    cache.set("k".into(), b"v2".to_vec());
    assert_eq!(cache.get_version("k"), Some(2));
}

#[test]
fn distributed_cache_version_missing_key_returns_none() {
    let cache = DistributedCache::new(60, None);
    assert_eq!(cache.get_version("absent"), None);
}

// ── Clone isolation ───────────────────────────────────────────────────────────

#[test]
fn local_cache_clone_shares_underlying_store() {
    let c1 = Cache::new(60);
    let c2 = c1.clone();
    c1.set("shared".into(), b"yes".to_vec());
    assert_eq!(c2.get("shared"), Some(b"yes".to_vec()), "clones must share the same store");
}

#[test]
fn distributed_cache_clone_shares_underlying_store() {
    let c1 = DistributedCache::new(60, None);
    let c2 = c1.clone();
    c1.set("shared".into(), b"yes".to_vec());
    assert_eq!(c2.get("shared"), Some(b"yes".to_vec()));
}

// ── CacheMetrics unit tests ───────────────────────────────────────────────────

#[test]
fn cache_metrics_hit_rate_with_all_hits() {
    let mut m = CacheMetrics::default();
    m.record_hit();
    m.record_hit();
    assert!((m.hit_rate() - 1.0).abs() < 1e-9);
}

#[test]
fn cache_metrics_hit_rate_with_no_hits() {
    let mut m = CacheMetrics::default();
    m.record_miss();
    m.record_miss();
    assert_eq!(m.hit_rate(), 0.0);
}

#[test]
fn cache_metrics_eviction_counter_increments() {
    let mut m = CacheMetrics::default();
    m.record_eviction();
    m.record_eviction();
    assert_eq!(m.evictions, 2);
}
