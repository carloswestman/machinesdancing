//! The clock regisseur reads the time from: one, given to whatever decides
//! by time, so a test can set it instead of sleeping. Waiting itself
//! (`tokio::time::sleep`, `interval`) stays real: it only wakes the loop, and
//! what to do then is decided on this clock.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// Where a test's clock starts: 2023-11-14T22:13:20Z.
pub const TEST_START: u64 = 1_700_000_000;

#[derive(Clone)]
pub struct Clock(Arc<Kind>);

enum Kind {
    Real {
        boot: u64,
    },
    /// Starts at `TEST_START`, at the `Instant` it was made, and only moves
    /// when told to.
    Fake {
        base: Instant,
        state: Mutex<Fake>,
    },
}

struct Fake {
    moved: Duration,
    boot: u64,
}

impl Clock {
    /// The real clock, for service.
    pub fn real() -> Clock {
        Clock(Arc::new(Kind::Real {
            boot: crate::parking::boot_time(),
        }))
    }

    /// A clock for tests, standing at `TEST_START`, with the host booted a
    /// day before.
    pub fn fake() -> Clock {
        Clock(Arc::new(Kind::Fake {
            base: Instant::now(),
            state: Mutex::new(Fake {
                moved: Duration::ZERO,
                boot: TEST_START - 86_400,
            }),
        }))
    }

    /// Moves a test clock forward. Panics on the real one.
    pub fn advance(&self, by: Duration) {
        match &*self.0 {
            Kind::Fake { state, .. } => state.lock().unwrap().moved += by,
            Kind::Real { .. } => panic!("the real clock can't be advanced"),
        }
    }

    /// Seconds since the epoch.
    pub fn epoch(&self) -> u64 {
        self.millis() / 1000
    }

    /// Milliseconds since the epoch.
    pub fn millis(&self) -> u64 {
        match &*self.0 {
            Kind::Real { .. } => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64),
            Kind::Fake { state, .. } => {
                TEST_START * 1000 + state.lock().unwrap().moved.as_millis() as u64
            }
        }
    }

    /// A monotonic instant.
    pub fn instant(&self) -> Instant {
        match &*self.0 {
            Kind::Real { .. } => Instant::now(),
            Kind::Fake { base, state } => *base + state.lock().unwrap().moved,
        }
    }

    /// How long since `t` (an instant of this clock).
    pub fn since(&self, t: Instant) -> Duration {
        self.instant().saturating_duration_since(t)
    }

    /// The time now, as regisseur writes it (RFC 3339, whole seconds).
    pub fn now(&self) -> String {
        OffsetDateTime::from_unix_timestamp(self.epoch() as i64)
            .unwrap()
            .format(&Rfc3339)
            .unwrap()
    }

    /// When the host booted, in epoch seconds.
    pub fn boot(&self) -> u64 {
        match &*self.0 {
            Kind::Real { boot } => *boot,
            Kind::Fake { state, .. } => state.lock().unwrap().boot,
        }
    }

    /// The host reboots now (a test clock).
    pub fn reboot(&self) {
        let now = self.epoch();
        match &*self.0 {
            Kind::Fake { state, .. } => state.lock().unwrap().boot = now,
            Kind::Real { .. } => panic!("the real clock can't reboot"),
        }
    }
}
