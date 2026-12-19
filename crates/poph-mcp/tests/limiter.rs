use std::time::{Duration, Instant};

use poph_mcp::limiter::{RateLimitExceeded, RateLimiter, RateLimits};

fn make_limiter(per_minute: u32, write_per_minute: u32) -> RateLimiter {
    RateLimiter::new(RateLimits {
        per_minute,
        write_per_minute,
    })
}

#[test]
fn allows_up_to_capacity_then_denies_with_retry_after() {
    let limiter = make_limiter(2, 30);
    let now = Instant::now();
    assert!(limiter.check_at("actor", "org", false, now).is_ok());
    assert!(limiter.check_at("actor", "org", false, now).is_ok());
    let error = limiter
        .check_at("actor", "org", false, now)
        .expect_err("denied");
    assert_eq!(
        error,
        RateLimitExceeded {
            retry_after_seconds: 30
        }
    );
}

#[test]
fn refill_after_interval_allows_again() {
    let limiter = make_limiter(2, 30);
    let start = Instant::now();
    assert!(limiter.check_at("actor", "org", false, start).is_ok());
    assert!(limiter.check_at("actor", "org", false, start).is_ok());
    let later = start + Duration::from_secs(30);
    assert!(limiter.check_at("actor", "org", false, later).is_ok());
    assert!(limiter.check_at("actor", "org", false, later).is_err());
    let much_later = start + Duration::from_secs(120);
    assert!(limiter.check_at("actor", "org", false, much_later).is_ok());
    assert!(limiter.check_at("actor", "org", false, much_later).is_ok());
    assert!(limiter.check_at("actor", "org", false, much_later).is_err());
}

#[test]
fn buckets_are_isolated_per_actor_and_organization() {
    let limiter = make_limiter(1, 1);
    let now = Instant::now();
    assert!(limiter.check_at("a", "org-1", false, now).is_ok());
    assert!(limiter.check_at("a", "org-1", false, now).is_err());
    assert!(limiter.check_at("b", "org-1", false, now).is_ok());
    assert!(limiter.check_at("a", "org-2", false, now).is_ok());
}

#[test]
fn write_limit_is_separate_and_writes_consume_both_buckets() {
    let limiter = make_limiter(5, 1);
    let now = Instant::now();
    assert!(limiter.check_at("actor", "org", true, now).is_ok());
    let write_error = limiter
        .check_at("actor", "org", true, now)
        .expect_err("write bucket empty");
    assert_eq!(write_error.retry_after_seconds, 60);
    assert!(limiter.check_at("actor", "org", false, now).is_ok());
    assert!(limiter.check_at("actor", "org", false, now).is_ok());
    assert!(limiter.check_at("actor", "org", false, now).is_ok());
    assert!(limiter.check_at("actor", "org", false, now).is_ok());
    assert!(limiter.check_at("actor", "org", false, now).is_err());
    let after = now + Duration::from_secs(60);
    assert!(limiter.check_at("actor", "org", true, after).is_ok());
}

#[test]
fn zero_limits_deny_and_check_uses_current_time() {
    let limiter = make_limiter(0, 0);
    let error = limiter.check("actor", "org", false).expect_err("denied");
    assert_eq!(error.retry_after_seconds, 60);
    let limiter = make_limiter(10, 10);
    assert_eq!(
        limiter.limits(),
        RateLimits {
            per_minute: 10,
            write_per_minute: 10
        }
    );
    assert!(limiter.check("actor", "org", false).is_ok());
}
