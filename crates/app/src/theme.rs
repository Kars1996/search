//! Colours as `0xRRGGBB` for `gpui::rgb`, or `0xRRGGBBAA` for `gpui::rgba`.

pub const INK: u32 = 0xf0f2f5;
pub const ON_INK: u32 = 0x0b0b0b;
pub const ON_INK_DIM: u32 = 0x0b0b0b99;
pub const SOFT: u32 = 0xc6c6c6;
pub const DIM: u32 = 0x97979e;
pub const PLACEHOLDER: u32 = 0x9b9ba2;
pub const MARK: u32 = 0xffe14d;
pub const SELECTION: u32 = 0xffe14d40;

pub const PILL: u32 = 0x121214;
pub const PANEL: u32 = 0x0b0b0b;
pub const SURFACE: u32 = 0x141416;
pub const SHEET: u32 = 0x161618;
pub const MENU: u32 = 0x212125;
pub const EDGE: u32 = 0xffffff14;
pub const SHADOW: u32 = 0x000000cc;
pub const ROW: u32 = 0x232327;
pub const ROW_HOVER: u32 = 0xffffff0a;
pub const RAISED: u32 = 0x1b1b1e;
pub const CONTROL: u32 = 0x303036;
pub const CONTROL_HOVER: u32 = 0x3b3b42;
pub const SOLID_HOVER: u32 = 0xffffff;
pub const CHIP: u32 = 0x2a2a2e;
pub const CAP_EDGE: u32 = 0xa2a8b4;
pub const KNOB: u32 = 0x3a3a41;

/// The colour that lies `part` of the way from one `0xRRGGBB` to another.
pub fn mix(from: u32, to: u32, part: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |color, shift| {
        let channel = |color: u32| (color >> shift & 0xff) as f32;
        let value = channel(from) + (channel(to) - channel(from)) * part;
        color | (value.round() as u32) << shift
    })
}

pub const TEXT: &str = "Instrument Sans";
pub const DISPLAY: &str = "Bricolage Grotesque";
pub const CODE: &str = "Cascadia Mono";
