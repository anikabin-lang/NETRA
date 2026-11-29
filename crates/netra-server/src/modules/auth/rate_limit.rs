//! In-memory fixed-window rate limiter for authentication endpoints.
//!
//! Prototype scope: state is per process and is lost on restart. Multiple
//! backend instances would need a shared store (e.g. PostgreSQL or Redis).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub struct RateLimiter {
    max: u32,
    window: Duration,
    entries: Mutex<HashMap<String, (Instant, u32)>>,
}

impl RateLimiter {
    pub fn new(max: u32, window: Duration) -> Self {
        Self {
            max,
            window,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// Fails with the seconds until the window resets if `key` is over the limit.
    pub fn check(&self, key: &str) -> Result<(), u64> {
        let now = Instant::now();
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        match entries.get(key) {
            Some((start, count))
                if now.duration_since(*start) < self.window && *count >= self.max =>
            {
                Err(self
                    .window
                    .saturating_sub(now.duration_since(*start))
                    .as_secs()
                    .max(1))
            }
            _ => Ok(()),
        }
    }

    /// Count one event for `key`.
    pub fn record(&self, key: &str) {
        let now = Instant::now();
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if entries.len() > 10_000 {
            let window = self.window;
            entries.retain(|_, (start, _)| now.duration_since(*start) < window);
        }
        let entry = entries.entry(key.to_owned()).or_insert((now, 0));
        if now.duration_since(entry.0) >= self.window {
            *entry = (now, 0);
        }
        entry.1 = entry.1.saturating_add(1);
    }

    /// Check, then count. For limits on every attempt (not only failures).
    pub fn hit(&self, key: &str) -> Result<(), u64> {
        self.check(key)?;
        self.record(key);
        Ok(())
    }

    /// Forget `key` (e.g. after a successful login).
    pub fn reset(&self, key: &str) {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }
}

/// Limits applied to authentication endpoints.
#[derive(Debug)]
pub struct AuthRateLimits {
    /// All login attempts per client address.
    pub login_per_client: RateLimiter,
    /// Failed login attempts per normalised email (slows targeted guessing).
    pub login_failures_per_email: RateLimiter,
    /// Registrations per client address.
    pub register_per_client: RateLimiter,
}

impl AuthRateLimits {
    pub fn standard() -> Self {
        Self {
            login_per_client: RateLimiter::new(30, Duration::from_secs(60)),
            login_failures_per_email: RateLimiter::new(5, Duration::from_secs(15 * 60)),
            register_per_client: RateLimiter::new(20, Duration::from_secs(3600)),
        }
    }

    /// Generous limits for tests that are not about rate limiting.
    pub fn relaxed() -> Self {
        Self {
            login_per_client: RateLimiter::new(100_000, Duration::from_secs(60)),
            login_failures_per_email: RateLimiter::new(100_000, Duration::from_secs(60)),
            register_per_client: RateLimiter::new(100_000, Duration::from_secs(60)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_after_max_within_window_and_resets() {
        let limiter = RateLimiter::new(2, Duration::from_secs(60));
        assert!(limiter.hit("k").is_ok());
        assert!(limiter.hit("k").is_ok());
        let retry = limiter.hit("k").unwrap_err();
        assert!((1..=60).contains(&retry));
        assert!(limiter.check("other").is_ok());
        limiter.reset("k");
        assert!(limiter.check("k").is_ok());
    }

    #[test]
    fn window_expiry_allows_again() {
        let limiter = RateLimiter::new(1, Duration::from_millis(20));
        limiter.record("k");
        assert!(limiter.check("k").is_err());
        std::thread::sleep(Duration::from_millis(30));
        assert!(limiter.check("k").is_ok());
    }
}
