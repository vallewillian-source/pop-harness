use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateLimits {
    pub per_minute: u32,
    pub write_per_minute: u32,
}

impl Default for RateLimits {
    fn default() -> Self {
        Self {
            per_minute: 120,
            write_per_minute: 30,
        }
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("rate limit exceeded; retry after {retry_after_seconds} seconds")]
pub struct RateLimitExceeded {
    pub retry_after_seconds: u64,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Key {
    actor: String,
    org: String,
}

#[derive(Clone, Debug)]
struct Bucket {
    tokens: f64,
    last: Instant,
}

impl Bucket {
    fn full(now: Instant, capacity: u32) -> Self {
        Self {
            tokens: f64::from(capacity),
            last: now,
        }
    }

    fn refill(&mut self, now: Instant, capacity: u32) {
        if capacity == 0 {
            self.tokens = 0.0;
            self.last = now;
            return;
        }
        let capacity = f64::from(capacity);
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.tokens = (self.tokens + elapsed * capacity / 60.0).min(capacity);
        self.last = now;
    }

    fn availability(&mut self, now: Instant, capacity: u32) -> Result<(), RateLimitExceeded> {
        if capacity == 0 {
            return Err(RateLimitExceeded {
                retry_after_seconds: 60,
            });
        }
        self.refill(now, capacity);
        if self.tokens >= 1.0 {
            Ok(())
        } else {
            let rate = f64::from(capacity) / 60.0;
            let needed = 1.0 - self.tokens;
            let retry_after_seconds = (needed / rate).ceil().max(1.0) as u64;
            Err(RateLimitExceeded {
                retry_after_seconds,
            })
        }
    }

    fn consume(&mut self) {
        self.tokens = (self.tokens - 1.0).max(0.0);
    }
}

#[derive(Debug)]
struct Buckets {
    all: Bucket,
    write: Bucket,
}

#[derive(Debug)]
pub struct RateLimiter {
    limits: RateLimits,
    buckets: Mutex<HashMap<Key, Buckets>>,
}

impl RateLimiter {
    pub fn new(limits: RateLimits) -> Self {
        Self {
            limits,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn limits(&self) -> RateLimits {
        self.limits
    }

    pub fn check(&self, actor: &str, org: &str, write: bool) -> Result<(), RateLimitExceeded> {
        self.check_at(actor, org, write, Instant::now())
    }

    pub fn check_at(
        &self,
        actor: &str,
        org: &str,
        write: bool,
        now: Instant,
    ) -> Result<(), RateLimitExceeded> {
        let key = Key {
            actor: actor.to_string(),
            org: org.to_string(),
        };
        let mut guard = self
            .buckets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = guard.entry(key).or_insert_with(|| Buckets {
            all: Bucket::full(now, self.limits.per_minute),
            write: Bucket::full(now, self.limits.write_per_minute),
        });
        entry.all.availability(now, self.limits.per_minute)?;
        if write {
            entry
                .write
                .availability(now, self.limits.write_per_minute)?;
        }
        entry.all.consume();
        if write {
            entry.write.consume();
        }
        Ok(())
    }
}
