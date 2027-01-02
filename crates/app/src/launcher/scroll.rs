use std::ops::Range;
use std::time::{Duration, Instant};

use crate::motion::{Motion, OUT};

use super::layout::PANEL_ROW_HEIGHT;

const GLIDE: Duration = Duration::from_millis(140);

/// Room under the last row, which fades out at the bottom of the panel.
const END: f64 = 52.;

/// How far the list is scrolled. A list of millions of rows is too high for an `f32`, which would
/// move in steps of 16 pixels near the end.
pub struct Scroll {
    to: f64,
    /// What is left of the way there.
    rest: Motion,
}

impl Default for Scroll {
    fn default() -> Scroll {
        Scroll {
            to: 0.,
            rest: Motion::still(0.),
        }
    }
}

impl Scroll {
    /// How far a list can scroll.
    pub fn most(rows: usize, room: f32) -> f64 {
        (rows as f64 * f64::from(PANEL_ROW_HEIGHT) + END - f64::from(room)).max(0.)
    }

    pub fn at(&self, now: Instant) -> f64 {
        (self.to - f64::from(self.rest.value(now))).max(0.)
    }

    pub fn is_done(&self, now: Instant) -> bool {
        self.rest.is_done(now)
    }

    pub fn go(&mut self, to: f64) {
        self.to = to;
        self.rest = Motion::still(0.);
    }

    /// Moves by a distance and glides there when the mouse wheel jumps.
    pub fn by(&mut self, distance: f32, most: f64, glides: bool, now: Instant) {
        let at = self.at(now);
        self.to = (self.to + f64::from(distance)).clamp(0., most);
        let rest = (self.to - at) as f32;
        let length = if glides { GLIDE } else { Duration::ZERO };
        self.rest.start_from(rest, length, OUT, now);
    }

    /// Stays at the same files when the ones above them come or go. At the top it stays there.
    pub fn keep(&mut self, old_row: usize, row: usize) {
        if self.to > 0. {
            let moved = row as f64 - old_row as f64;
            self.to = (self.to + moved * f64::from(PANEL_ROW_HEIGHT)).max(0.);
        }
    }

    /// Scrolls just enough to show a whole row, with one more below it.
    pub fn show(&mut self, row: usize, room: f32) {
        let height = f64::from(PANEL_ROW_HEIGHT);
        let top = row as f64 * height;
        let bottom = top + 2. * height - f64::from(room);
        if top < self.to {
            self.go(top);
        } else if bottom > self.to {
            self.go(bottom);
        }
    }

    /// The rows that are at least partly in view.
    pub fn rows(&self, rows: usize, room: f32, now: Instant) -> Range<usize> {
        let height = f64::from(PANEL_ROW_HEIGHT);
        let first = (self.at(now) / height) as usize;
        let count = (f64::from(room) / height).ceil() as usize + 1;
        first.min(rows)..(first + count).min(rows)
    }

    /// The top of a row in the list.
    pub fn top_of(&self, row: usize, now: Instant) -> f32 {
        (row as f64 * f64::from(PANEL_ROW_HEIGHT) - self.at(now)) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: f32 = 520.;

    #[test]
    fn stays_inside_the_list() {
        let now = Instant::now();
        let most = Scroll::most(100, ROOM);
        let mut scroll = Scroll::default();
        scroll.by(-50., most, false, now);
        assert_eq!(scroll.at(now), 0.);
        scroll.by(1e9, most, false, now);
        assert_eq!(scroll.at(now), 100. * 52. + 52. - 520.);
        assert_eq!(scroll.rows(100, ROOM, now).end, 100);
        assert_eq!(Scroll::most(3, ROOM), 0.);
    }

    #[test]
    fn glides_from_where_it_is() {
        let now = Instant::now();
        let mut scroll = Scroll::default();
        scroll.by(156., 9000., true, now);
        assert!(scroll.at(now) < 1.);
        assert_eq!(scroll.at(now + GLIDE), 156.);
    }

    #[test]
    fn keeps_its_place_in_millions_of_rows() {
        let now = Instant::now();
        let mut scroll = Scroll::default();
        scroll.show(3_498_361, ROOM);
        let top = scroll.top_of(3_498_361, now);
        assert_eq!(top, ROOM - 2. * 52.);
    }
}
