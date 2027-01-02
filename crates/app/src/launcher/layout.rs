//! Where everything is while the pill turns into the panel.

use gpui::{Bounds, Div, Pixels, Point, Size, Styled, point, px, size};

use super::menu::Menu;

pub const FIELD_HEIGHT: f32 = 72.;
pub const ROW_HEIGHT: f32 = 60.;
pub const PICKED_HEIGHT: f32 = 254.;
pub const PANEL_ROW_HEIGHT: f32 = 52.;
pub const PADDING: f32 = 10.;
pub const KNOB_HEIGHT: f32 = 56.;

const PILL_WIDTH: f32 = 720.;
const PILL_RADIUS: f32 = 36.;
const PANEL_SIZE: (f32, f32) = (1220., 740.);
const PANEL_RADIUS: f32 = 32.;
/// The least room between the panel and the edge of the screen.
const MARGIN: f32 = 16.;

const LIST_TOP: f32 = 134.;
const SIDE_TOP: f32 = 84.;
const SIDE_WIDTH: f32 = 400.;
/// The room between the preview and the edge of the panel.
const SIDE_MARGIN: f32 = 24.;

const DROPDOWN_WIDTH: f32 = 150.;
const GAP: f32 = 8.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(left: f32, top: f32, width: f32, height: f32) -> Rect {
        Rect {
            left,
            top,
            width,
            height,
        }
    }

    fn mix(self, other: Rect, part: f32) -> Rect {
        Rect {
            left: mix(self.left, other.left, part),
            top: mix(self.top, other.top, part),
            width: mix(self.width, other.width, part),
            height: mix(self.height, other.height, part),
        }
    }

    pub fn place(self, element: Div) -> Div {
        element
            .absolute()
            .left(px(self.left))
            .top(px(self.top))
            .w(px(self.width))
            .h(px(self.height))
    }

    /// The same place in physical pixels.
    pub fn in_dots(self, scale: f32) -> Bounds<i32> {
        let dots = |length: f32| (length * scale).round() as i32;
        Bounds::new(
            point(dots(self.left), dots(self.top)),
            size(dots(self.width), dots(self.height)),
        )
    }
}

fn mix(from: f32, to: f32, part: f32) -> f32 {
    from + (to - from) * part
}

#[derive(Clone, Copy)]
pub struct Layout {
    /// 0 for the pill and 1 for the panel.
    turn: f32,
    /// 1 when the panel fills the screen.
    full: f32,
    /// The whole pill or panel, on the screen.
    pub frame: Rect,
}

impl Layout {
    pub fn new(
        screen: Size<Pixels>,
        pill_height: f32,
        offset: Point<f32>,
        turn: f32,
        full: f32,
    ) -> Layout {
        let (wide, high) = (f32::from(screen.width), f32::from(screen.height));
        let pill = Rect::new(
            (wide - PILL_WIDTH) / 2.,
            high * 0.125,
            PILL_WIDTH,
            pill_height,
        );
        let width = PANEL_SIZE.0.min(wide - 2. * MARGIN);
        let height = PANEL_SIZE.1.min(high - 2. * MARGIN);
        let offset = Layout::inside(screen, offset);
        let panel = Rect::new(
            (wide - width) / 2. + offset.x,
            (high - height) / 2. + offset.y,
            width,
            height,
        );
        let screen = Rect::new(0., 0., wide, high);
        Layout {
            turn,
            full,
            frame: pill.mix(panel.mix(screen, full), turn),
        }
    }

    /// The nearest offset from the middle that keeps the panel on the screen.
    pub fn inside(screen: Size<Pixels>, offset: Point<f32>) -> Point<f32> {
        let most = |screen: Pixels, panel: f32| {
            let screen = f32::from(screen);
            (screen - panel.min(screen - 2. * MARGIN)) / 2.
        };
        let (wide, high) = (
            most(screen.width, PANEL_SIZE.0),
            most(screen.height, PANEL_SIZE.1),
        );
        point(offset.x.clamp(-wide, wide), offset.y.clamp(-high, high))
    }

    /// How it is laid out once it stands still, in the frame of this moment.
    pub fn as_pill(self) -> Layout {
        Layout { turn: 0., ..self }
    }

    pub fn as_panel(self) -> Layout {
        Layout { turn: 1., ..self }
    }

    pub fn is_pill(self) -> bool {
        self.turn == 0.
    }

    pub fn turn(self) -> f32 {
        self.turn
    }

    pub fn mix(self, pill: f32, panel: f32) -> f32 {
        mix(pill, panel, self.turn)
    }

    /// Like `turn`, for the rows. They keep their shape until what only the pill has is gone.
    fn rows_turn(self) -> f32 {
        ((self.turn - 0.25) / 0.75).max(0.)
    }

    pub fn mix_row(self, pill: f32, panel: f32) -> f32 {
        mix(pill, panel, self.rows_turn())
    }

    /// How visible the rows are that the pill has no room for.
    pub fn more_rows(self) -> f32 {
        (self.rows_turn() * 3.).min(1.)
    }

    /// The value of whichever one is closer, for text that is hidden while it changes place.
    pub fn nearest(self, pill: f32, panel: f32) -> f32 {
        if self.turn < 0.5 { pill } else { panel }
    }

    /// How visible things are that only the panel has. They come last and leave first.
    pub fn panel_only(self) -> f32 {
        ((self.turn - 0.94) / 0.06).clamp(0., 1.)
    }

    pub fn pill_only(self) -> f32 {
        (1. - self.turn * 4.).clamp(0., 1.)
    }

    /// Waits until the list has made room.
    pub fn side_only(self) -> f32 {
        ((self.turn - 0.7) / 0.3).clamp(0., 1.)
    }

    /// How visible text is that crosses other text on its way.
    pub fn dip(self) -> f32 {
        ((self.turn - 0.5).abs() * 4. - 1.).clamp(0., 1.)
    }

    pub fn radius(self) -> f32 {
        self.mix(PILL_RADIUS, PANEL_RADIUS * (1. - self.full))
    }

    pub fn field(self) -> Rect {
        Rect::new(0., 0., self.frame.width, FIELD_HEIGHT).mix(self.panel_field(), self.turn)
    }

    fn panel_field(self) -> Rect {
        let rest = 3. * (DROPDOWN_WIDTH + GAP) + 220.;
        Rect::new(24., 20., (self.frame.width - rest).min(560.), 52.)
    }

    pub fn dropdown(self, menu: Menu) -> Rect {
        let place = match menu {
            Menu::Time => 0.,
            Menu::Size => 1.,
            Menu::Sort | Menu::File(_) => 2.,
        };
        let field = self.panel_field();
        Rect::new(
            field.left + field.width + GAP + place * (DROPDOWN_WIDTH + GAP),
            field.top,
            DROPDOWN_WIDTH,
            field.height,
        )
    }

    pub fn list(self) -> Rect {
        let frame = self.frame;
        let pill = Rect::new(
            PADDING,
            FIELD_HEIGHT,
            frame.width - 2. * PADDING,
            frame.height - FIELD_HEIGHT,
        );
        let panel = Rect::new(
            16.,
            LIST_TOP,
            self.side().left - 28.,
            frame.height - LIST_TOP,
        );
        Rect {
            width: mix(pill.width, panel.width, (self.rows_turn() / 0.6).min(1.)),
            ..pill.mix(panel, self.turn)
        }
    }

    /// The bar next to the list, which the knob slides in.
    pub fn rail(self) -> Rect {
        let list = self.list();
        Rect::new(
            list.left + list.width - 8.,
            list.top,
            22.,
            list.height - 12.,
        )
    }

    /// The preview in the panel.
    pub fn side(self) -> Rect {
        Rect::new(
            self.frame.width - SIDE_WIDTH - SIDE_MARGIN,
            SIDE_TOP,
            SIDE_WIDTH,
            self.frame.height - SIDE_TOP - SIDE_MARGIN,
        )
    }
}

/// From 0 at the top of the rail to 1 at the bottom.
pub fn knob_part(rail: Rect, mouse: f32) -> f32 {
    ((mouse - rail.top - KNOB_HEIGHT / 2.) / (rail.height - KNOB_HEIGHT)).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(width: f32, height: f32) -> Size<Pixels> {
        size(px(width), px(height))
    }

    #[test]
    fn the_panel_stays_on_the_screen() {
        for (wide, high) in [(1920., 1040.), (1280., 680.), (1024., 600.)] {
            for far in [-9000., 0., 9000.] {
                let offset = point(far, far);
                let frame = Layout::new(screen(wide, high), 72., offset, 1., 0.).frame;
                assert!(frame.left >= 0. && frame.left + frame.width <= wide);
                assert!(frame.top >= 0. && frame.top + frame.height <= high);
            }
        }
    }

    #[test]
    fn a_full_panel_covers_the_screen() {
        let layout = Layout::new(screen(1920., 1040.), 72., point(50., 50.), 1., 1.);
        assert_eq!(layout.frame, Rect::new(0., 0., 1920., 1040.));
        assert_eq!(layout.radius(), 0.);
    }

    #[test]
    fn the_knob_stops_at_both_ends() {
        let rail = Rect::new(0., 100., 22., 556.);
        for (mouse, part) in [(0., 0.), (128., 0.), (378., 0.5), (628., 1.), (900., 1.)] {
            assert_eq!(knob_part(rail, mouse), part);
        }
    }
}
