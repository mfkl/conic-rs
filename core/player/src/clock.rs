use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

/// The clock timepoints are dated with. In the app it is libvlc's clock
/// ([`crate::vlc::VlcClock`]); shells read "now" from the same clock when
/// they animate a timepoint.
pub trait Clock {
    fn now_us(&self) -> i64;
}

/// A clock tests move by hand.
#[derive(Clone, Default)]
pub struct FakeClock(Arc<AtomicI64>);

impl FakeClock {
    pub fn at(now_us: i64) -> Self {
        FakeClock(Arc::new(AtomicI64::new(now_us)))
    }

    pub fn set(&self, now_us: i64) {
        self.0.store(now_us, Ordering::SeqCst);
    }

    pub fn advance(&self, delta_us: i64) {
        self.0.fetch_add(delta_us, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now_us(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}
