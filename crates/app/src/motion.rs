use std::time::{Duration, Instant};

/// A cubic Bézier curve from (0, 0) to (1, 1), as in CSS.
#[derive(Clone, Copy)]
pub struct Curve(f32, f32, f32, f32);

/// Starts at once and slows down. For things that answer a key press.
pub const OUT: Curve = Curve(0.215, 0.61, 0.355, 1.);

/// Starts at once and takes long to settle. For things that change size or place.
pub const MOVE: Curve = Curve(0.32, 0.72, 0., 1.);

impl Curve {
    fn at(self, time: f32) -> f32 {
        let bezier = |a: f32, b: f32, t: f32| {
            let rest = 1. - t;
            3. * rest * rest * t * a + 3. * rest * t * t * b + t * t * t
        };
        let (mut low, mut high) = (0., 1.);
        for _ in 0..16 {
            let middle = (low + high) / 2.;
            if bezier(self.0, self.2, middle) < time {
                low = middle;
            } else {
                high = middle;
            }
        }
        bezier(self.1, self.3, (low + high) / 2.)
    }
}

/// A number that moves to its target. A new target starts from wherever the number is then.
#[derive(Clone, Copy)]
pub struct Motion {
    from: f32,
    to: f32,
    start: Instant,
    length: Duration,
    curve: Curve,
}

impl Motion {
    pub fn still(value: f32) -> Motion {
        Motion {
            from: value,
            to: value,
            start: Instant::now(),
            length: Duration::ZERO,
            curve: OUT,
        }
    }

    pub fn go(&mut self, to: f32, length: Duration, curve: Curve, now: Instant) {
        if to != self.to {
            *self = Motion {
                from: self.value(now),
                to,
                start: now,
                length,
                curve,
            };
        }
    }

    pub fn finish(&mut self) {
        self.length = Duration::ZERO;
    }

    /// Starts somewhere else and moves to the target it already has.
    pub fn start_from(&mut self, from: f32, length: Duration, curve: Curve, now: Instant) {
        *self = Motion {
            from,
            to: self.to,
            start: now,
            length,
            curve,
        };
    }

    pub fn value(&self, now: Instant) -> f32 {
        if self.is_done(now) {
            return self.to;
        }
        let time = (now - self.start).as_secs_f32() / self.length.as_secs_f32();
        self.from + (self.to - self.from) * self.curve.at(time)
    }

    pub fn is_done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_from_start_to_target() {
        let start = Instant::now();
        let mut motion = Motion::still(10.);
        motion.go(20., Duration::from_millis(100), MOVE, start);
        assert!((motion.value(start) - 10.).abs() < 0.01);
        let halfway = motion.value(start + Duration::from_millis(50));
        assert!(halfway > 15. && halfway < 20., "{halfway}");
        assert_eq!(motion.value(start + Duration::from_millis(100)), 20.);
    }

    #[test]
    fn turns_around_without_a_jump() {
        let start = Instant::now();
        let turn = start + Duration::from_millis(40);
        let mut motion = Motion::still(0.);
        motion.go(100., Duration::from_millis(100), OUT, start);
        let before = motion.value(turn);
        motion.go(0., Duration::from_millis(100), OUT, turn);
        assert!((motion.value(turn) - before).abs() < 0.01);
    }
}
