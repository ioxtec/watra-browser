use std::time::{Duration, Instant};

/// A reversible transition shared by chrome rendered by GPUI and AppKit.
pub(crate) struct Transition {
    from: f32,
    target: f32,
    started: Instant,
    duration: Duration,
}

impl Transition {
    pub(crate) fn new(value: f32) -> Self {
        Self {
            from: value,
            target: value,
            started: Instant::now(),
            duration: Duration::ZERO,
        }
    }

    pub(crate) fn animate_to(&mut self, target: f32, duration_ms: u64) {
        self.from = self.value();
        self.target = target;
        self.started = Instant::now();
        self.duration = Duration::from_millis(duration_ms);
    }

    pub(crate) fn value(&self) -> f32 {
        if self.duration.is_zero() {
            return self.target;
        }
        let elapsed = self.started.elapsed().as_secs_f32() / self.duration.as_secs_f32();
        let progress = 1. - (1. - elapsed.min(1.)).powi(3);
        self.from + (self.target - self.from) * progress
    }
}
