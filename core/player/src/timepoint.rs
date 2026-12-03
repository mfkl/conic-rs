/// A playback time anchored to a system date, so a seek bar can animate
/// locally between updates instead of receiving per-frame state.
///
/// Mirrors libvlc's `libvlc_media_player_time_point_t`. All values are in
/// microseconds; dates use the player clock ([`crate::Clock`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timepoint {
    /// Media time at `system_date_us`.
    pub time_us: i64,
    /// Media length, 0 when unknown.
    pub length_us: i64,
    /// Playback rate, 1.0 for normal speed.
    pub rate: f64,
    /// When `time_us` was true, or `None` while the clock is paused: the time
    /// then stays at `time_us`.
    pub system_date_us: Option<i64>,
}

impl Timepoint {
    pub fn paused(time_us: i64, length_us: i64) -> Self {
        Timepoint {
            time_us,
            length_us,
            rate: 1.0,
            system_date_us: None,
        }
    }

    /// Media time at `now_us`, clamped to `[0, length]`.
    pub fn time_at(&self, now_us: i64) -> i64 {
        let time = match self.system_date_us {
            None => self.time_us,
            Some(date) => self.time_us + ((now_us - date) as f64 * self.rate) as i64,
        };
        let max = if self.length_us > 0 {
            self.length_us
        } else {
            i64::MAX
        };
        time.clamp(0, max)
    }

    /// Position in `[0, 1]` at `now_us`, or `None` when the length is unknown.
    pub fn position_at(&self, now_us: i64) -> Option<f64> {
        (self.length_us > 0).then(|| self.time_at(now_us) as f64 / self.length_us as f64)
    }

    /// The same point with the clock stopped at `date_us`.
    pub fn frozen_at(&self, date_us: i64) -> Self {
        Timepoint {
            time_us: self.time_at(date_us),
            system_date_us: None,
            ..*self
        }
    }

    pub fn is_paused(&self) -> bool {
        self.system_date_us.is_none()
    }
}
