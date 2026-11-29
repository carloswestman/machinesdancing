//! The CSRF tokens (docs/design/web-app.md, "What a browser can do"): random,
//! made by `GET /api/session`, kept in the process's memory only, so that a
//! restart ends them all, and expiring. A page that isn't the app's can't
//! read the response that carries one (no CORS header is ever sent), so it
//! can't have one. No cookies: nothing the browser sends on its own counts.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rustix::rand::{GetRandomFlags, getrandom};

/// How long a token lives.
pub const TTL: Duration = Duration::from_secs(12 * 3600);
/// The most tokens held at once; past it the oldest go.
const MAX: usize = 1000;

pub struct Sessions {
    ttl: Duration,
    tokens: Mutex<HashMap<String, Instant>>,
}

impl Sessions {
    pub fn new(ttl: Duration) -> Sessions {
        Sessions {
            ttl,
            tokens: Mutex::new(HashMap::new()),
        }
    }

    pub fn ttl(&self) -> Duration {
        self.ttl
    }

    /// A new token: 256 random bits, in hex.
    pub fn issue(&self) -> String {
        let mut raw = [0u8; 32];
        let mut filled = 0;
        while filled < raw.len() {
            filled += getrandom(&mut raw[filled..], GetRandomFlags::empty())
                .expect("the system has no randomness");
        }
        let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        let now = Instant::now();
        let mut tokens = self.tokens.lock().unwrap();
        tokens.retain(|_, born| now.duration_since(*born) < self.ttl);
        while tokens.len() >= MAX {
            let Some(oldest) = tokens
                .iter()
                .min_by_key(|(_, b)| **b)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            tokens.remove(&oldest);
        }
        tokens.insert(token.clone(), now);
        token
    }

    pub fn valid(&self, token: &str) -> bool {
        let tokens = self.tokens.lock().unwrap();
        tokens
            .get(token)
            .is_some_and(|born| born.elapsed() < self.ttl)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_valid_until_it_expires() {
        let s = Sessions::new(Duration::from_millis(60));
        let a = s.issue();
        let b = s.issue();
        assert_ne!(a, b);
        assert_eq!(a.len(), 64);
        assert!(s.valid(&a));
        assert!(!s.valid("nope"));
        assert!(!s.valid(""));
        std::thread::sleep(Duration::from_millis(80));
        assert!(!s.valid(&a));
    }

    #[test]
    fn another_process_s_token_is_not_valid() {
        assert!(!Sessions::new(TTL).valid(&Sessions::new(TTL).issue()));
    }

    #[test]
    fn the_table_is_bounded() {
        let s = Sessions::new(TTL);
        let first = s.issue();
        for _ in 0..MAX {
            s.issue();
        }
        assert!(!s.valid(&first));
        assert!(s.tokens.lock().unwrap().len() <= MAX);
    }
}
