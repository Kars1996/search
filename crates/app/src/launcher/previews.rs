use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    AppContext, Context, DevicePixels, RenderImage, SharedString, SvgRenderer, SvgSize, Task, size,
};
use image::{Frame, ImageBuffer};
use marker_engine::Kind;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;

use crate::system::{Pixels, pixel_size, thumbnail};

use super::Launcher;

const MOST_SVG_BYTES: u64 = 2 * 1024 * 1024;
const TEXT_BYTES: u64 = 4096;
pub const TEXT_LINES: usize = 14;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    /// The small square in front of a name.
    Thumb,
    Large,
}

impl Slot {
    /// How wide and high a picture may be.
    fn side(self) -> f32 {
        match self {
            Slot::Thumb => 72.,
            Slot::Large => 600.,
        }
    }

    /// How many previews to keep that are not on screen.
    fn spare(self) -> usize {
        match self {
            Slot::Thumb => 400,
            Slot::Large => 12,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Photo,
    /// Has a see-through background, like a logo or an icon.
    LightCutout,
    DarkCutout,
}

#[derive(Clone)]
pub enum Preview {
    Picture {
        picture: Arc<RenderImage>,
        /// How wide and high the file itself is, when Windows knows.
        pixels: Option<(u32, u32)>,
        look: Look,
    },
    Text(SharedString),
    Nothing,
}

enum State {
    Loading {
        /// Dropping it stops the work.
        _task: Task<()>,
    },
    Ready(Preview),
}

type Key = (PathBuf, Slot);

#[derive(Default)]
pub struct Previews {
    states: HashMap<Key, State>,
    /// What the view asked for since it last tidied up.
    on_screen: HashSet<Key>,
}

impl Previews {
    /// Returns nothing while the preview loads, and draws the view again when it is ready.
    pub fn get(
        &mut self,
        path: PathBuf,
        kind: Kind,
        slot: Slot,
        scale: f32,
        cx: &mut Context<Launcher>,
    ) -> Option<Preview> {
        let key = (path, slot);
        self.on_screen.insert(key.clone());
        if let Some(state) = self.states.get(&key) {
            return match state {
                State::Loading { .. } => None,
                State::Ready(preview) => Some(preview.clone()),
            };
        }
        let svg_renderer = cx.svg_renderer();
        let task = cx.spawn({
            let key = key.clone();
            async move |launcher, cx| {
                let path = key.0.clone();
                let preview = cx
                    .background_spawn(async move { load(&path, kind, slot, scale, &svg_renderer) })
                    .await;
                let _ = launcher.update(cx, |launcher, cx| {
                    launcher.previews.states.insert(key, State::Ready(preview));
                    cx.notify();
                });
            }
        });
        self.states.insert(key, State::Loading { _task: task });
        None
    }

    /// Call it after everything on screen has asked for its preview. It stops loading the rest and
    /// returns the pictures it forgot, which the window has to let go of.
    pub fn tidy(&mut self) -> Vec<Arc<RenderImage>> {
        let on_screen = std::mem::take(&mut self.on_screen);
        self.states
            .retain(|key, state| matches!(state, State::Ready(_)) || on_screen.contains(key));
        let mut forgotten = Vec::new();
        for slot in [Slot::Thumb, Slot::Large] {
            let is_spare = |key: &Key| key.1 == slot && !on_screen.contains(key);
            if self.states.keys().filter(|key| is_spare(key)).count() > slot.spare() {
                let spare = self.states.extract_if(|key, _| is_spare(key));
                forgotten.extend(spare.filter_map(|(_, state)| state.picture()));
            }
        }
        forgotten
    }

    /// Returns the pictures it forgot, like `tidy`.
    pub fn clear(&mut self) -> Vec<Arc<RenderImage>> {
        self.states
            .drain()
            .filter_map(|(_, state)| state.picture())
            .collect()
    }
}

impl State {
    fn picture(self) -> Option<Arc<RenderImage>> {
        match self {
            State::Ready(Preview::Picture { picture, .. }) => Some(picture),
            _ => None,
        }
    }
}

fn load(path: &Path, kind: Kind, slot: Slot, scale: f32, svg_renderer: &SvgRenderer) -> Preview {
    // Reading a file that is only in the cloud would download it.
    let is_here = fs::metadata(path)
        .is_ok_and(|facts| facts.file_attributes() & FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 == 0);
    if !is_here {
        return Preview::Nothing;
    }
    let is_large = slot == Slot::Large;
    if kind == Kind::Code {
        // The text says more about code than the picture that Windows draws.
        return if is_large {
            text_preview(path)
        } else {
            Preview::Nothing
        };
    }
    let side = (slot.side() * scale).ceil();
    if is_svg(path) {
        // Windows can take seconds for one and keeps every other picture waiting.
        return match draw_svg(path, side, svg_renderer) {
            Some(picture) => Preview::Picture {
                look: look_of(&picture),
                picture,
                pixels: None,
            },
            None => Preview::Nothing,
        };
    }
    let has_picture = matches!(kind, Kind::Picture | Kind::Video | Kind::Document);
    let found = has_picture.then(|| thumbnail(path, side as i32)).flatten();
    if let Some(picture) = found.and_then(render_image) {
        return Preview::Picture {
            look: look_of(&picture),
            picture,
            pixels: is_large.then(|| pixel_size(path)).flatten(),
        };
    }
    if is_large && !matches!(kind, Kind::Picture | Kind::Video) {
        text_preview(path)
    } else {
        Preview::Nothing
    }
}

fn text_preview(path: &Path) -> Preview {
    first_lines(path).map_or(Preview::Nothing, |text| Preview::Text(text.into()))
}

fn render_image(pixels: Pixels) -> Option<Arc<RenderImage>> {
    let whole = ImageBuffer::from_raw(pixels.width, pixels.height, pixels.bytes)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(whole)])))
}

fn is_svg(path: &Path) -> bool {
    path.extension()
        .is_some_and(|end| end.eq_ignore_ascii_case("svg"))
}

fn draw_svg(path: &Path, side: f32, renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
    if fs::metadata(path).ok()?.len() > MOST_SVG_BYTES {
        return None;
    }
    let svg = renderer.parse_svg(&fs::read(path).ok()?).ok()?;
    let with_width = |width: i32| {
        let size = SvgSize::Size(size(DevicePixels(width), DevicePixels(width)));
        renderer.render_parsed(&svg, size).ok()
    };
    // GPUI only tells the shape of an SVG once it is drawn. Its own size can be thousands of dots.
    let small = with_width(64)?.size(0);
    let (wide, high) = (small.width.0 as f32, small.height.0 as f32);
    with_width((side * wide / wide.max(high)).ceil() as i32)
}

fn look_of(picture: &RenderImage) -> Look {
    let (dots, _) = picture.as_bytes(0).unwrap_or_default().as_chunks::<4>();
    let visible = dots.iter().filter(|dot| dot[3] > 127);
    let (count, light) = visible.fold((0, 0), |(count, light), dot| {
        let brightest = dot[0].max(dot[1]).max(dot[2]);
        (count + 1, light + usize::from(brightest))
    });
    if count * 10 >= dots.len() * 9 {
        Look::Photo
    } else if light < count * 80 {
        Look::DarkCutout
    } else {
        Look::LightCutout
    }
}

fn first_lines(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    let file = File::open(path).ok()?;
    file.take(TEXT_BYTES).read_to_end(&mut bytes).ok()?;
    text_of(&bytes)
}

fn text_of(bytes: &[u8]) -> Option<String> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        // The last letter may be cut in half.
        Err(error) if error.error_len().is_none() => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    if text.trim().is_empty() || text.contains('\0') {
        return None;
    }
    let lines: Vec<String> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .take(TEXT_LINES)
        .map(|line| line.replace('\t', "    "))
        .collect();
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_shows_files_with_text() {
        assert_eq!(text_of(b"one\r\n\ttwo").as_deref(), Some("one\n    two"));
        assert_eq!(text_of("é".as_bytes()).as_deref(), Some("é"));
        assert_eq!(text_of(b"cut \xc3").as_deref(), Some("cut "));
        assert_eq!(text_of(b"\xff\xfe binary"), None);
        assert_eq!(text_of(b"PK\x03\x04\0"), None);
        assert_eq!(text_of(b"  \n"), None);
    }

    #[test]
    fn tells_photos_from_cutouts() {
        let clear = [0, 0, 0, 0];
        for (dot, rest, expected) in [
            ([10, 10, 10, 255], clear, Look::DarkCutout),
            ([240, 240, 240, 255], clear, Look::LightCutout),
            ([10, 10, 10, 255], [10, 10, 10, 255], Look::Photo),
        ] {
            let pixels = Pixels {
                width: 2,
                height: 1,
                bytes: [dot, rest].concat(),
            };
            assert_eq!(look_of(&render_image(pixels).unwrap()), expected);
        }
    }

    #[test]
    fn forgets_what_left_the_screen() {
        let mut previews = Previews::default();
        let key = |number: usize| (PathBuf::from(number.to_string()), Slot::Large);
        for number in 0..20 {
            previews
                .states
                .insert(key(number), State::Ready(Preview::Nothing));
        }
        previews.on_screen.insert(key(3));
        previews.tidy();
        assert!(previews.states.keys().eq([&key(3)]));
    }
}
