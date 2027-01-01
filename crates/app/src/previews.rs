use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{AppContext, Context, RenderImage, SharedString, Task};
use image::{Frame, ImageBuffer};
use marker_engine::Kind;

use crate::system::{Pixels, thumbnail};

/// Set on a file that is only in the cloud. Reading it would download it.
const ONLY_IN_CLOUD: u32 = 0x0040_0000;

const TEXT_BYTES: u64 = 4096;
const TEXT_LINES: usize = 8;

/// The place a preview is for. A picture is cut to its shape.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Thumb,
    Row,
}

impl Place {
    pub fn size(self) -> (f32, f32) {
        match self {
            Place::Thumb => (48., 42.),
            Place::Row => (446., 184.),
        }
    }
}

#[derive(Clone)]
pub enum Preview {
    Picture(Arc<RenderImage>),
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

#[derive(Default)]
pub struct Previews(HashMap<(PathBuf, Place), State>);

impl Previews {
    /// Returns nothing while the preview loads. The view is drawn again when it is ready.
    pub fn get<V: 'static>(
        &mut self,
        path: PathBuf,
        kind: Kind,
        place: Place,
        scale: f32,
        previews_of: fn(&mut V) -> &mut Previews,
        cx: &mut Context<V>,
    ) -> Option<Preview> {
        let key = (path, place);
        if let Some(state) = self.0.get(&key) {
            return match state {
                State::Loading { .. } => None,
                State::Ready(preview) => Some(preview.clone()),
            };
        }
        let task = cx.spawn({
            let key = key.clone();
            async move |view, cx| {
                let path = key.0.clone();
                let preview = cx
                    .background_spawn(async move { load(&path, kind, place, scale) })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    previews_of(view).0.insert(key, State::Ready(preview));
                    cx.notify();
                });
            }
        });
        self.0.insert(key, State::Loading { _task: task });
        None
    }

    /// Stops loading the files that are no longer on screen.
    pub fn stop_all_but(&mut self, shown: &[PathBuf]) {
        self.0.retain(|(path, _), state| match state {
            State::Loading { .. } => shown.contains(path),
            State::Ready(_) => true,
        });
    }

    /// Empties the cache and returns the pictures, which the window has to let go of.
    pub fn take_pictures(&mut self) -> Vec<Arc<RenderImage>> {
        self.0
            .drain()
            .filter_map(|(_, state)| match state {
                State::Ready(Preview::Picture(picture)) => Some(picture),
                _ => None,
            })
            .collect()
    }
}

fn load(path: &Path, kind: Kind, place: Place, scale: f32) -> Preview {
    let is_here =
        fs::metadata(path).is_ok_and(|facts| facts.file_attributes() & ONLY_IN_CLOUD == 0);
    if !is_here {
        return Preview::Nothing;
    }
    let (width, height) = place.size();
    let side = (width.max(height) * scale).ceil() as i32;
    if let Some(picture) = thumbnail(path, side).and_then(|pixels| cut(pixels, width / height)) {
        return Preview::Picture(Arc::new(picture));
    }
    let may_be_text = place != Place::Thumb && !matches!(kind, Kind::Picture | Kind::Video);
    match may_be_text.then(|| first_lines(path)).flatten() {
        Some(text) => Preview::Text(text.into()),
        None => Preview::Nothing,
    }
}

/// Cuts the middle out of a picture, so that it fills its place without being stretched.
fn cut(pixels: Pixels, ratio: f32) -> Option<RenderImage> {
    let (wide, high) = (pixels.width as f32, pixels.height as f32);
    let width = wide.min(high * ratio).round().max(1.) as u32;
    let height = high.min(wide / ratio).round().max(1.) as u32;
    let left = (pixels.width - width) / 2;
    let top = (pixels.height - height) / 2;
    let whole = ImageBuffer::from_raw(pixels.width, pixels.height, pixels.bytes)?;
    let part = image::imageops::crop_imm(&whole, left, top, width, height).to_image();
    Some(RenderImage::new(vec![Frame::new(part)]))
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
    fn cuts_the_middle_out_of_a_picture() {
        let pixels = |width: u32, height: u32| Pixels {
            width,
            height,
            bytes: vec![0; (width * height * 4) as usize],
        };
        for (width, height, size) in [(400, 100, (200, 100)), (100, 400, (100, 50))] {
            let picture = cut(pixels(width, height), 2.).unwrap();
            let cut = picture.size(0);
            assert_eq!((cut.width.0, cut.height.0), size);
        }
    }
}
