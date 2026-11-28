use std::sync::Mutex;

/// A hand on the clock a log world stamps with.
#[derive(Clone)]
pub struct ClockHandle(pub(super) std::sync::Arc<Mutex<crate::clock::Clock>>);

impl ClockHandle {
    /// **A hand on a clock no store holds yet**, standing on `day`. The writes of the log take
    /// it with [`Writes::on_a_clock_that_moves`](crate::log::claims::Writes::on_a_clock_that_moves).
    pub fn on(day: jiff::civil::Date) -> ClockHandle {
        ClockHandle(std::sync::Arc::new(Mutex::new(
            crate::clock::Clock::stating(day),
        )))
    }

    /// The clock this hand moves, shared.
    pub fn shared(&self) -> std::sync::Arc<Mutex<crate::clock::Clock>> {
        self.0.clone()
    }

    /// From now on the store stamps on this day.
    pub fn stating(&self, day: jiff::civil::Date) {
        *self.0.lock().expect("clock mutex poisoned") = crate::clock::Clock::stating(day);
    }
}
