//! The one-line text field. GPUI passes typed text on and leaves the field itself to the app.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId,
    InspectorElementId, IntoElement, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ShapedLine, SharedString, Style, TextAlign,
    TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, prelude::*, px,
    relative, rgb, rgba, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme;

const CONTEXT: &str = "Field";

actions!(
    field,
    [
        Backspace,
        DeleteWord,
        Delete,
        Left,
        Right,
        WordLeft,
        WordRight,
        SelectLeft,
        SelectRight,
        SelectWordLeft,
        SelectWordRight,
        SelectHome,
        SelectEnd,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy
    ]
);

pub fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("ctrl-backspace", DeleteWord, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("ctrl-left", WordLeft, context),
        KeyBinding::new("ctrl-right", WordRight, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, context),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, context),
        KeyBinding::new("shift-home", SelectHome, context),
        KeyBinding::new("shift-end", SelectEnd, context),
        KeyBinding::new("ctrl-a", SelectAll, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new("ctrl-v", Paste, context),
        KeyBinding::new("ctrl-x", Cut, context),
        KeyBinding::new("ctrl-c", Copy, context),
    ]);
}

pub struct Changed;

pub struct Field {
    focus: FocusHandle,
    text: SharedString,
    placeholder: SharedString,
    selected: Range<usize>,
    is_reversed: bool,
    /// Text that an input method is still composing.
    composing: Option<Range<usize>>,
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    is_dragging: bool,
}

impl EventEmitter<Changed> for Field {}

impl Field {
    pub fn new(placeholder: &'static str, cx: &mut Context<Self>) -> Field {
        Field {
            focus: cx.focus_handle(),
            text: "".into(),
            placeholder: placeholder.into(),
            selected: 0..0,
            is_reversed: false,
            composing: None,
            line: None,
            bounds: None,
            is_dragging: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn has_selection(&self) -> bool {
        !self.selected.is_empty()
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = 0..self.text.len();
        self.is_reversed = false;
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.composing = None;
        self.replace(0..self.text.len(), "", cx);
    }

    fn cursor(&self) -> usize {
        if self.is_reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.is_reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let anchor = if self.is_reversed {
            self.selected.end
        } else {
            self.selected.start
        };
        self.is_reversed = offset < anchor;
        self.selected = anchor.min(offset)..anchor.max(offset);
        cx.notify();
    }

    fn replace(&mut self, range: Range<usize>, new: &str, cx: &mut Context<Self>) {
        let text = [&self.text[..range.start], new, &self.text[range.end..]].concat();
        let changed = text != *self.text;
        self.text = text.into();
        self.move_to(range.start + new.len(), cx);
        if changed {
            cx.emit(Changed);
        }
    }

    fn previous_letter(&self) -> usize {
        self.text[..self.cursor()]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(at, _)| at)
    }

    fn next_letter(&self) -> usize {
        let cursor = self.cursor();
        let letter = self.text[cursor..].graphemes(true).next();
        cursor + letter.map_or(0, str::len)
    }

    fn previous_word(&self) -> usize {
        self.text[..self.cursor()]
            .unicode_word_indices()
            .next_back()
            .map_or(0, |(at, _)| at)
    }

    fn next_word(&self) -> usize {
        let cursor = self.cursor();
        self.text[cursor..]
            .unicode_word_indices()
            .next()
            .map_or(self.text.len(), |(at, word)| cursor + at + word.len())
    }

    fn delete_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            self.select_to(offset, cx);
        }
        self.replace(self.selected.clone(), "", cx);
    }

    fn copy_selection(&self, cx: &mut Context<Self>) {
        if self.has_selection() {
            let text = self.text[self.selected.clone()].to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let line = text.replace(['\r', '\n'], " ");
            self.replace(self.selected.clone(), line.trim(), cx);
        }
    }

    fn offset_at(&self, position: Point<Pixels>) -> usize {
        match (&self.bounds, &self.line) {
            (Some(bounds), Some(line)) if !self.text.is_empty() => {
                line.closest_index_for_x(position.x - bounds.left())
            }
            _ => 0,
        }
    }

    fn byte_range(&self, range: &Range<usize>) -> Range<usize> {
        let offset = |target: usize| {
            let mut units = 0;
            self.text
                .char_indices()
                .find(|(_, letter)| {
                    let is_here = units >= target;
                    units += letter.len_utf16();
                    is_here
                })
                .map_or(self.text.len(), |(at, _)| at)
        };
        offset(range.start)..offset(range.end)
    }

    fn utf16_range(&self, range: &Range<usize>) -> Range<usize> {
        let units = |offset: usize| self.text[..offset].encode_utf16().count();
        units(range.start)..units(range.end)
    }

    /// The text that new text takes the place of.
    fn target(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.byte_range(&range))
            .or_else(|| self.composing.clone())
            .unwrap_or_else(|| self.selected.clone())
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.byte_range(&range);
        actual.replace(self.utf16_range(&range));
        Some(self.text[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.utf16_range(&self.selected),
            reversed: self.is_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = self.byte_range(&range);
        self.is_reversed = false;
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composing.as_ref().map(|range| self.utf16_range(range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.target(range);
        self.composing = None;
        self.replace(target, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.target(range);
        let start = target.start;
        self.replace(target, text, cx);
        self.composing = (!text.is_empty()).then(|| start..start + text.len());
        if let Some(selected) = selected {
            let before = self.utf16_range(&(0..start)).end;
            self.selected = self.byte_range(&(before + selected.start..before + selected.end));
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.line.as_ref().filter(|line| line.text == self.text)?;
        let range = self.byte_range(&range);
        Some(part_of(line, bounds, range))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.offset_at(position);
        Some(self.utf16_range(&(0..offset)).end)
    }
}

/// The box around some letters of the line.
fn part_of(line: &ShapedLine, bounds: Bounds<Pixels>, range: Range<usize>) -> Bounds<Pixels> {
    Bounds::from_corners(
        point(bounds.left() + line.x_for_index(range.start), bounds.top()),
        point(bounds.left() + line.x_for_index(range.end), bounds.bottom()),
    )
}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w_full()
            .overflow_hidden()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|field, _: &Backspace, _, cx| {
                if field.text.is_empty() {
                    cx.propagate();
                }
                field.delete_to(field.previous_letter(), cx);
            }))
            .on_action(cx.listener(|field, _: &DeleteWord, _, cx| {
                field.delete_to(field.previous_word(), cx);
            }))
            .on_action(cx.listener(|field, _: &Delete, _, cx| {
                field.delete_to(field.next_letter(), cx);
            }))
            .on_action(cx.listener(|field, _: &Left, _, cx| {
                let offset = if field.has_selection() {
                    field.selected.start
                } else {
                    field.previous_letter()
                };
                field.move_to(offset, cx);
            }))
            .on_action(cx.listener(|field, _: &Right, _, cx| {
                let offset = if field.has_selection() {
                    field.selected.end
                } else {
                    field.next_letter()
                };
                field.move_to(offset, cx);
            }))
            .on_action(cx.listener(|field, _: &WordLeft, _, cx| {
                field.move_to(field.previous_word(), cx);
            }))
            .on_action(cx.listener(|field, _: &WordRight, _, cx| {
                field.move_to(field.next_word(), cx);
            }))
            .on_action(cx.listener(|field, _: &SelectLeft, _, cx| {
                field.select_to(field.previous_letter(), cx);
            }))
            .on_action(cx.listener(|field, _: &SelectRight, _, cx| {
                field.select_to(field.next_letter(), cx);
            }))
            .on_action(cx.listener(|field, _: &SelectWordLeft, _, cx| {
                field.select_to(field.previous_word(), cx);
            }))
            .on_action(cx.listener(|field, _: &SelectWordRight, _, cx| {
                field.select_to(field.next_word(), cx);
            }))
            .on_action(cx.listener(|field, _: &SelectHome, _, cx| field.select_to(0, cx)))
            .on_action(cx.listener(|field, _: &SelectEnd, _, cx| {
                field.select_to(field.text.len(), cx);
            }))
            .on_action(cx.listener(|field, _: &SelectAll, _, cx| field.select_all(cx)))
            .on_action(cx.listener(|field, _: &Home, _, cx| field.move_to(0, cx)))
            .on_action(cx.listener(|field, _: &End, _, cx| {
                field.move_to(field.text.len(), cx);
            }))
            .on_action(cx.listener(|field, _: &Paste, _, cx| field.paste(cx)))
            .on_action(cx.listener(|field, _: &Copy, _, cx| {
                // With nothing selected the key belongs to the picked file.
                if field.has_selection() {
                    field.copy_selection(cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|field, _: &Cut, _, cx| {
                field.copy_selection(cx);
                field.replace(field.selected.clone(), "", cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|field, event: &MouseDownEvent, _, cx| {
                    field.is_dragging = true;
                    let offset = field.offset_at(event.position);
                    match (event.click_count, event.modifiers.shift) {
                        (2.., _) => field.select_all(cx),
                        (_, true) => field.select_to(offset, cx),
                        _ => field.move_to(offset, cx),
                    }
                }),
            )
            .on_mouse_move(cx.listener(|field, event: &MouseMoveEvent, _, cx| {
                if field.is_dragging {
                    field.select_to(field.offset_at(event.position), cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Field::stop_dragging))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Field::stop_dragging))
            .child(Line(cx.entity()))
    }
}

impl Field {
    fn stop_dragging(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_dragging = false;
    }
}

struct Line(Entity<Field>);

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = ShapedLine;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> ShapedLine {
        let field = self.0.read(cx);
        let style = window.text_style();
        let (text, color) = if field.text.is_empty() {
            (field.placeholder.clone(), rgb(theme::PLACEHOLDER).into())
        } else {
            (field.text.clone(), style.color)
        };
        let run = |range: Range<usize>, is_composing: bool| TextRun {
            len: range.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: is_composing.then(|| UnderlineStyle {
                color: Some(color),
                thickness: px(1.),
                wavy: false,
            }),
            strikethrough: None,
        };
        let composing = field.composing.clone().unwrap_or(0..0);
        let runs: Vec<TextRun> = [
            run(0..composing.start, false),
            run(composing.clone(), true),
            run(composing.end..text.len(), false),
        ]
        .into_iter()
        .filter(|run| run.len > 0)
        .collect();
        let font_size = style.font_size.to_pixels(window.rem_size());
        window
            .text_system()
            .shape_line(text, font_size, &runs, None)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        line: &mut ShapedLine,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus, selected) = {
            let field = self.0.read(cx);
            (field.focus.clone(), field.selected.clone())
        };
        let handler = ElementInputHandler::new(bounds, self.0.clone());
        window.handle_input(&focus, handler, cx);
        let is_focused = focus.is_focused(window);
        if is_focused && !selected.is_empty() {
            let selection = part_of(line, bounds, selected.clone());
            window.paint_quad(fill(selection, rgba(theme::SELECTION)));
        }
        // A glyph that can't be drawn leaves a gap, and the rest of the line still works.
        let _ = line.paint(
            bounds.origin,
            window.line_height(),
            TextAlign::Left,
            None,
            window,
            cx,
        );
        if is_focused && selected.is_empty() {
            let at = point(
                bounds.left() + line.x_for_index(selected.end),
                bounds.top() + px(2.),
            );
            let cursor = Bounds::new(at, size(px(2.), bounds.size.height - px(4.)));
            window.paint_quad(fill(cursor, rgb(theme::INK)));
        }
        self.0.update(cx, |field, _| {
            field.line = Some(line.clone());
            field.bounds = Some(bounds);
        });
    }
}
