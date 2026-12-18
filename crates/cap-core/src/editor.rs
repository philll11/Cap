//! The rules of the editor: what each tool does with the pointer and the keyboard.
//!
//! The window around it only forwards input and paints `view()`.

use std::{borrow::Cow, time::Duration};

use crate::{
    action::Tool,
    document::{Document, Mark, MarkId, Shape, TextMeasure, badge_rect},
    geometry::{Point, PxRect, Rect},
    history::History,
    hit_test::{self, Edge, Handle},
    numbering::{Badge, Label, MAX_START},
    settings::Styles,
    style::{Color, Size, TEXT_PADDING_RATIO},
};

/// Distances in screen pixels at 100% scale.
const CLICK_DISTANCE: f32 = 4.0;
const GRAB_DISTANCE: f32 = 4.0;
const HANDLE_DISTANCE: f32 = 10.0;

/// Digits typed within this time of each other form one number.
const TYPING_PAUSE: Duration = Duration::from_millis(1200);

/// The pointer, translated to the image.
#[derive(Clone, Copy, Debug)]
pub struct Pointer {
    pub at: Point,
    pub shift: bool,
    /// Image pixels per logical screen pixel, so that grabbing works the same at every zoom.
    pub unit: f32,
}

/// Steps that join into one when they follow each other quickly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Nudge(MarkId),
    Number(MarkId),
    NextNumber,
    Resize,
}

#[derive(Clone, Debug, PartialEq)]
enum Gesture {
    None,
    /// A badge follows the pointer until it is released.
    Place(Point),
    Draw {
        start: Point,
        id: MarkId,
        points: Vec<Point>,
    },
    Move {
        id: MarkId,
        start: Point,
        moved: bool,
    },
    Reshape {
        id: MarkId,
        handle: Handle,
    },
    Crop {
        start: Point,
        before: PxRect,
        part: CropPart,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum CropPart {
    Edge(Edge),
    Inside,
    New,
}

/// Text that is being typed. The mark itself is part of `view()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Typing {
    id: MarkId,
}

/// What the options strip shows. Only what the tool or the selected mark can use.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Options {
    pub color: Option<Color>,
    pub size: Option<Size>,
    pub number: Option<NumberField>,
    pub crop: bool,
    pub resize: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberField {
    /// The number of the next badge.
    Next(u32),
    /// The number of the selected badge.
    Selected(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Default,
    Cross,
    Move,
    Text,
    Resize(Edge),
    Grab,
}

/// What Esc did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Escape {
    SteppedBack,
    /// There was nothing left to leave, so the window should close.
    Close,
}

pub struct Editor {
    history: History<Document, Step>,
    /// The document with the unfinished gesture or text in it.
    draft: Option<Document>,
    gesture: Gesture,
    typing: Option<Typing>,
    tool: Tool,
    /// The tool to return to after cropping or resizing.
    tool_before: Tool,
    selection: Option<MarkId>,
    crop_frame: PxRect,
    hover: Option<Pointer>,
    digits: Option<(MarkId, u32, Duration)>,
    styles: Styles,
    last_id: MarkId,
}

impl Editor {
    pub fn new(document: Document, styles: Styles) -> Self {
        let tool = if styles.tool.draws() { styles.tool } else { Tool::Number };
        Self {
            crop_frame: document.crop,
            history: History::new(document),
            draft: None,
            gesture: Gesture::None,
            typing: None,
            tool,
            tool_before: tool,
            selection: None,
            hover: None,
            digits: None,
            styles,
            last_id: 0,
        }
    }

    /// What the canvas shows, including a gesture in progress.
    pub fn view(&self) -> &Document {
        self.draft.as_ref().unwrap_or_else(|| self.history.current())
    }

    /// What Copy and Save write. Call `finish` first.
    pub fn document(&self) -> &Document {
        self.history.current()
    }

    pub fn tool(&self) -> Tool {
        self.tool
    }

    pub fn styles(&self) -> &Styles {
        &self.styles
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo() || self.draft.is_some()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo() && self.draft.is_none()
    }

    pub fn is_saved(&self) -> bool {
        self.history.is_saved() && self.draft.is_none()
    }

    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
    }

    // Tools

    pub fn set_tool(&mut self, tool: Tool, measure: &dyn TextMeasure, now: Duration) {
        self.finish(measure, now);
        if tool == self.tool {
            return;
        }
        if self.tool != Tool::Crop && self.tool != Tool::Resize {
            self.tool_before = self.tool;
        }
        if tool != Tool::Select {
            self.selection = None;
        }
        self.tool = tool;
        self.crop_frame = self.document().crop;
        if tool.draws() {
            self.styles.tool = tool;
        }
    }

    /// Ends whatever is in progress and keeps it.
    pub fn finish(&mut self, measure: &dyn TextMeasure, now: Duration) {
        if self.typing.is_some() {
            self.finish_text(now);
        }
        if let Some(pointer) = self.hover.filter(|_| self.gesture != Gesture::None) {
            self.released(pointer, measure, now);
        }
        self.gesture = Gesture::None;
        self.draft = None;
    }

    /// Ends whatever is in progress and forgets it.
    fn abandon(&mut self) {
        if let Gesture::Crop { before, .. } = self.gesture {
            self.crop_frame = before;
        }
        self.gesture = Gesture::None;
        self.typing = None;
        self.draft = None;
        self.selection = self.selection.filter(|id| exists(self.document(), *id));
    }

    pub fn escape(&mut self, now: Duration) -> Escape {
        if self.gesture != Gesture::None {
            self.abandon();
        } else if self.typing.is_some() {
            self.finish_text(now);
        } else if matches!(self.tool, Tool::Crop | Tool::Resize) {
            self.leave_tool();
        } else if self.selection.is_some() {
            self.selection = None;
        } else {
            return Escape::Close;
        }
        Escape::SteppedBack
    }

    fn leave_tool(&mut self) {
        self.tool = self.tool_before;
        self.crop_frame = self.document().crop;
    }

    // Options

    pub fn options(&self) -> Options {
        let selected = self.selected_tool();
        let tool = selected.unwrap_or(self.tool);
        let badge = self.selection.and_then(|id| self.view().numbers.get(id));
        let mark = self.selection.and_then(|id| self.view().mark(id));
        let next = self.view().numbers.next_look().filter(|_| tool == Tool::Number);
        let (color, size) = match (badge, mark, next) {
            (Some(b), ..) => (b.color, b.size),
            (_, Some(m), _) => (m.color, m.size),
            (.., Some(look)) => look,
            _ => (self.styles.color(tool), self.styles.size(tool)),
        };
        Options {
            color: tool.has_color().then_some(color),
            size: tool.has_size().then_some(size),
            number: (tool == Tool::Number).then(|| {
                badge.map_or(NumberField::Next(self.view().numbers.next()), |b| NumberField::Selected(b.number))
            }),
            crop: tool == Tool::Crop,
            resize: tool == Tool::Resize,
        }
    }

    pub fn set_color(&mut self, color: Color, now: Duration) {
        self.styles.set_color(self.selected_tool().unwrap_or(self.tool), color);
        self.restyle(Some(color), None, now);
    }

    pub fn set_size(&mut self, size: Size, now: Duration) {
        self.styles.set_size(self.selected_tool().unwrap_or(self.tool), size);
        self.restyle(None, Some(size), now);
    }

    /// Changes the selected mark, or the series the next badge joins.
    fn restyle(&mut self, color: Option<Color>, size: Option<Size>, now: Duration) {
        let mut changed = self.view().clone();
        match self.selection {
            Some(id) => {
                changed.numbers.restyle(id, color, size);
                if let Some(mark) = changed.mark_mut(id) {
                    mark.color = color.unwrap_or(mark.color);
                    mark.size = size.unwrap_or(mark.size);
                }
            }
            None if self.tool == Tool::Number => changed.numbers.restyle_current(color, size),
            None => return,
        }
        if self.draft.is_some() {
            self.draft = Some(changed);
        } else {
            self.history.commit(changed, None, now);
        }
    }

    fn selected_tool(&self) -> Option<Tool> {
        let id = self.selection?;
        let doc = self.view();
        doc.mark(id).map(|m| hit_test::tool_for(&m.shape)).or_else(|| doc.numbers.get(id).map(|_| Tool::Number))
    }

    // Numbers

    /// Changes the number of the selected badge, or the number of the next one.
    pub fn set_number(&mut self, number: u32, now: Duration) {
        let mut changed = self.document().clone();
        let step = match self.selected_badge() {
            Some(id) => {
                changed.numbers.set_number(id, number);
                Step::Number(id)
            }
            None => {
                let (color, size) =
                    changed.numbers.next_look().unwrap_or((self.styles.color, self.styles.size(Tool::Number)));
                changed.numbers.restart_at(number, color, size);
                Step::NextNumber
            }
        };
        self.history.commit(changed, Some(step), now);
    }

    /// A digit pressed on the canvas. Returns whether a badge was selected to receive it.
    pub fn type_digit(&mut self, digit: u32, now: Duration) -> bool {
        let Some(id) = self.selected_badge() else { return false };
        let so_far = self
            .digits
            .filter(|(of, _, at)| *of == id && now.saturating_sub(*at) <= TYPING_PAUSE)
            .map(|(_, value, _)| value * 10 + digit)
            .filter(|value| *value <= MAX_START);
        let value = so_far.unwrap_or(digit);
        self.digits = Some((id, value, now));
        self.set_number(value, now);
        true
    }

    fn selected_badge(&self) -> Option<MarkId> {
        self.selection.filter(|id| self.document().numbers.get(*id).is_some())
    }

    /// The badge that a click would place, with its position.
    pub fn ghost(&self) -> Option<Label> {
        if self.tool != Tool::Number || self.typing.is_some() {
            return None;
        }
        let doc = self.view();
        let center = match self.gesture {
            Gesture::Place(center) => center,
            Gesture::None => {
                let hover = self.hover?;
                let over_badge = hit_test::badge_at(doc, hover.at, 0.0).is_some();
                if over_badge || !Rect::from(doc.crop).contains(hover.at) {
                    return None;
                }
                hover.at
            }
            _ => return None,
        };
        let (color, size) = doc.numbers.next_look().unwrap_or((self.styles.color, self.styles.size(Tool::Number)));
        Some(Label { id: 0, center, number: doc.numbers.next(), color, size })
    }

    /// Whether the ghost is about to become a badge, rather than only showing where one would go.
    pub fn is_placing(&self) -> bool {
        matches!(self.gesture, Gesture::Place(_))
    }

    // Pointer

    pub fn hovered(&mut self, pointer: Option<Pointer>) {
        self.hover = pointer;
    }

    pub fn pressed(&mut self, pointer: Pointer, measure: &dyn TextMeasure, now: Duration) {
        self.hover = Some(pointer);
        self.history.end_burst();
        self.digits = None;
        if self.typing.is_some() {
            // The click only ends the text. Starting another one here would litter the image with empty boxes.
            self.finish_text(now);
            return;
        }
        match self.tool {
            Tool::Resize => {}
            Tool::Crop => self.press_crop(pointer),
            _ => self.press_mark(pointer, measure),
        }
    }

    fn press_mark(&mut self, pointer: Pointer, measure: &dyn TextMeasure) {
        let Pointer { at, unit, .. } = pointer;
        if let Some(handle) = self.selected_handle(pointer) {
            if let Some(id) = self.selection {
                self.gesture = Gesture::Reshape { id, handle };
            }
            return;
        }
        if let Some(id) = self.target(at, unit, measure) {
            self.selection = Some(id);
            self.gesture = Gesture::Move { id, start: at, moved: false };
            return;
        }
        self.selection = None;
        let doc = self.document();
        let inside = clamped(at, &doc.crop);
        self.gesture = match self.tool {
            Tool::Select => Gesture::None,
            Tool::Number if inside != at => Gesture::None,
            Tool::Number => Gesture::Place(at),
            _ => {
                self.last_id += 1;
                Gesture::Draw { start: inside, id: self.last_id, points: vec![inside] }
            }
        };
    }

    /// What a press at `at` takes hold of. Drawing tools only find their own kind, so they can draw over the rest.
    fn target(&self, at: Point, unit: f32, measure: &dyn TextMeasure) -> Option<MarkId> {
        let doc = self.document();
        let reach = GRAB_DISTANCE * unit;
        match self.tool {
            Tool::Select => hit_test::badge_at(doc, at, 0.0)
                .or_else(|| hit_test::mark_at(doc, at, reach, None, measure))
                .or_else(|| hit_test::outline_around(doc, at)),
            Tool::Number => hit_test::badge_at(doc, at, 0.0),
            Tool::Pen | Tool::Crop | Tool::Resize => None,
            own => hit_test::mark_at(doc, at, reach, Some(own), measure),
        }
    }

    fn selected_handle(&self, pointer: Pointer) -> Option<Handle> {
        let mark = self.selection.and_then(|id| self.document().mark(id))?;
        hit_test::handle_at(mark, pointer.at, HANDLE_DISTANCE * pointer.unit)
    }

    pub fn moved(&mut self, pointer: Pointer, measure: &dyn TextMeasure) {
        self.hover = Some(pointer);
        let Pointer { at, shift, unit } = pointer;
        let crop = self.document().crop;
        let inside = clamped(at, &crop);
        let mut gesture = std::mem::replace(&mut self.gesture, Gesture::None);
        match &mut gesture {
            Gesture::None => {}
            Gesture::Place(center) => *center = inside,
            Gesture::Draw { start, id, points } => {
                if self.tool == Tool::Pen && points.last().is_some_and(|p| p.distance(inside) >= unit.min(1.0)) {
                    points.push(inside);
                }
                let shape = if start.distance(inside) < CLICK_DISTANCE * unit && points.len() < 4 {
                    None
                } else {
                    self.shape(*start, inside, shift, *id, points, measure)
                };
                self.draft = shape.map(|shape| self.with_mark(*id, shape));
            }
            Gesture::Move { id, start, moved } => {
                *moved |= start.distance(at) >= CLICK_DISTANCE * unit;
                if *moved {
                    let mut draft = self.document().clone();
                    draft.move_by(*id, at.x - start.x, at.y - start.y);
                    self.draft = Some(draft);
                }
            }
            Gesture::Reshape { id, handle } => {
                let mut draft = self.document().clone();
                if let Some(mark) = draft.mark_mut(*id) {
                    hit_test::drag_handle(mark, *handle, inside, shift);
                }
                self.draft = Some(draft);
            }
            Gesture::Crop { start, before, part } => {
                self.crop_frame = dragged_frame(*part, before, &crop, *start, at, shift);
            }
        }
        self.gesture = gesture;
    }

    /// The shape between two points, for the tools that draw by dragging.
    fn shape(
        &self,
        start: Point,
        to: Point,
        shift: bool,
        id: MarkId,
        points: &[Point],
        measure: &dyn TextMeasure,
    ) -> Option<Shape> {
        let straight = if shift { to.snapped_to_45(start) } else { to };
        let area = Rect::from_corners(start, if shift { to.squared_with(start) } else { to });
        Some(match self.tool {
            Tool::Arrow => Shape::Arrow { from: start, to: straight },
            Tool::Line => Shape::Line { from: start, to: straight },
            Tool::Rectangle => Shape::Rectangle(area),
            Tool::Ellipse => Shape::Ellipse(area),
            Tool::Pen => Shape::Pen(points.to_vec()),
            Tool::Highlight => Shape::Highlight(area),
            Tool::Obfuscate => Shape::Obfuscate { area, seed: id.wrapping_mul(0x9E37_79B9) },
            Tool::Bubble => Shape::Bubble { tip: start, origin: self.centred_box(to, measure), text: String::new() },
            Tool::Select | Tool::Number | Tool::Text | Tool::Crop | Tool::Resize => return None,
        })
    }

    fn with_mark(&self, id: MarkId, shape: Shape) -> Document {
        let tool = hit_test::tool_for(&shape);
        let mut doc = self.document().clone();
        doc.marks.push(Mark { id, shape, color: self.styles.color(tool), size: self.styles.size(tool) });
        doc
    }

    /// The corner of an empty text box whose middle is at `p`.
    fn centred_box(&self, p: Point, measure: &dyn TextMeasure) -> Point {
        let shape = Shape::Text { origin: p, text: String::new() };
        let mark = Mark { id: 0, shape, color: Color::Red, size: self.styles.size(Tool::Bubble) };
        let size = mark.text_box(self.document().scale, measure).unwrap_or_default();
        p.offset(-size.width() / 2.0, -size.height() / 2.0)
    }

    pub fn released(&mut self, pointer: Pointer, measure: &dyn TextMeasure, now: Duration) {
        self.moved(pointer, measure);
        match std::mem::replace(&mut self.gesture, Gesture::None) {
            Gesture::None | Gesture::Crop { .. } => {}
            Gesture::Place(center) => {
                self.last_id += 1;
                let mut doc = self.document().clone();
                let badge = Badge { id: self.last_id, center };
                doc.numbers.add(badge, self.styles.color, self.styles.size(Tool::Number));
                self.history.commit(doc, None, now);
            }
            Gesture::Draw { start, id, .. } => self.finish_drawing(start, id, pointer, measure, now),
            Gesture::Move { id, moved, .. } => {
                if moved {
                    self.commit_draft(None, now);
                } else if matches!(self.tool, Tool::Text | Tool::Bubble) {
                    self.edit_text(id);
                }
            }
            Gesture::Reshape { .. } => self.commit_draft(None, now),
        }
    }

    fn finish_drawing(&mut self, start: Point, id: MarkId, pointer: Pointer, measure: &dyn TextMeasure, now: Duration) {
        match self.tool {
            Tool::Text => {
                let font = self.styles.size(Tool::Text).font() * self.document().scale;
                // The first letter appears where the person clicked.
                let origin = start.offset(-font * TEXT_PADDING_RATIO, -font * (0.5 + TEXT_PADDING_RATIO));
                self.draft = Some(self.with_mark(id, Shape::Text { origin, text: String::new() }));
                self.start_typing(id);
            }
            Tool::Bubble => {
                if self.draft.is_none() {
                    let scale = self.document().scale;
                    let beside = clamped(start.offset(60.0 * scale, -60.0 * scale), &self.document().crop);
                    let shape = self.shape(start, beside, pointer.shift, id, &[], measure);
                    self.draft = shape.map(|shape| self.with_mark(id, shape));
                }
                self.start_typing(id);
            }
            _ if self.draft.is_some() => {
                self.commit_draft(None, now);
                self.selection = (self.tool != Tool::Pen).then_some(id);
            }
            _ => {}
        }
    }

    fn commit_draft(&mut self, step: Option<Step>, now: Duration) {
        if let Some(draft) = self.draft.take() {
            self.history.commit(draft, step, now);
        }
    }

    /// Opens a text or speech bubble under the pointer, whatever the tool.
    pub fn double_clicked(&mut self, pointer: Pointer, measure: &dyn TextMeasure) {
        if self.tool != Tool::Select || self.typing.is_some() {
            return;
        }
        let reach = GRAB_DISTANCE * pointer.unit;
        if let Some(id) = hit_test::mark_at(self.document(), pointer.at, reach, None, measure) {
            self.edit_text(id);
        }
    }

    // Text

    /// The text mark that is being typed.
    pub fn typing(&self) -> Option<&Mark> {
        self.typing.and_then(|t| self.view().mark(t.id))
    }

    fn start_typing(&mut self, id: MarkId) {
        self.gesture = Gesture::None;
        self.typing = Some(Typing { id });
        self.selection = Some(id);
    }

    fn edit_text(&mut self, id: MarkId) {
        let is_text =
            self.document().mark(id).is_some_and(|m| matches!(m.shape, Shape::Text { .. } | Shape::Bubble { .. }));
        if is_text {
            self.draft = Some(self.document().clone());
            self.start_typing(id);
        }
    }

    pub fn set_text(&mut self, new: &str) {
        let Some(Typing { id }) = self.typing else { return };
        if let Some(Shape::Text { text, .. } | Shape::Bubble { text, .. }) =
            self.draft.as_mut().and_then(|d| d.mark_mut(id)).map(|m| &mut m.shape)
        {
            new.clone_into(text);
        }
    }

    /// Keeps the typed text. A mark without any text disappears.
    pub fn finish_text(&mut self, now: Duration) {
        let Some(Typing { id }) = self.typing.take() else { return };
        let empty = |m: &Mark| matches!(&m.shape, Shape::Text { text, .. } | Shape::Bubble { text, .. } if text.trim().is_empty());
        if let Some(draft) = &mut self.draft
            && draft.mark(id).is_some_and(empty)
        {
            draft.remove(id);
            self.selection = None;
        }
        self.commit_draft(None, now);
    }

    // Crop and resize

    /// The part that is kept while the Crop tool is active.
    pub fn crop_frame(&self) -> Option<PxRect> {
        (self.tool == Tool::Crop).then_some(self.crop_frame)
    }

    fn press_crop(&mut self, pointer: Pointer) {
        let frame = Rect::from(self.crop_frame);
        let reach = HANDLE_DISTANCE * pointer.unit;
        let corner = Edge::ALL
            .into_iter()
            .map(|e| (e, e.position(&frame).distance(pointer.at)))
            .filter(|(_, distance)| *distance <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(e, _)| e);
        let part = match corner.or_else(|| side_at(&frame, pointer.at, reach)) {
            Some(edge) => CropPart::Edge(edge),
            None if frame.contains(pointer.at) && self.crop_frame != self.document().crop => CropPart::Inside,
            None => CropPart::New,
        };
        self.gesture = Gesture::Crop { start: pointer.at, before: self.crop_frame, part };
    }

    pub fn apply_crop(&mut self, measure: &dyn TextMeasure, now: Duration) {
        if self.tool != Tool::Crop {
            return;
        }
        self.gesture = Gesture::None;
        let mut doc = self.document().clone();
        doc.crop_to(self.crop_frame, measure);
        self.history.commit(doc, None, now);
        self.leave_tool();
    }

    /// The width that shows the capture as large as it was on its monitor, when that differs from its pixels.
    pub fn width_on_screen(&self) -> Option<u32> {
        let doc = self.document();
        (doc.scale > 1.0).then(|| ((doc.crop.width() as f32 / doc.scale).round() as u32).max(1))
    }

    pub fn resize_to_width(&mut self, width: u32, now: Duration) {
        let mut doc = self.document().clone();
        doc.resize_to_width(width);
        self.history.commit(doc, Some(Step::Resize), now);
    }

    pub fn resize_to_height(&mut self, height: u32, now: Duration) {
        let mut doc = self.document().clone();
        doc.resize_to_height(height);
        self.history.commit(doc, Some(Step::Resize), now);
    }

    // Commands

    pub fn undo(&mut self) {
        if self.draft.is_some() || self.gesture != Gesture::None {
            self.abandon();
        } else {
            self.history.undo();
            self.after_time_travel();
        }
    }

    pub fn redo(&mut self) {
        if self.draft.is_none() && self.gesture == Gesture::None {
            self.history.redo();
            self.after_time_travel();
        }
    }

    fn after_time_travel(&mut self) {
        self.selection = self.selection.filter(|id| exists(self.history.current(), *id));
        self.crop_frame = self.document().crop;
        self.digits = None;
    }

    pub fn delete(&mut self, now: Duration) {
        let Some(id) = self.selection.filter(|_| self.draft.is_none()) else { return };
        let mut doc = self.document().clone();
        doc.remove(id);
        self.history.commit(doc, None, now);
        self.selection = None;
    }

    pub fn duplicate(&mut self, now: Duration) {
        let Some(id) = self.selection.filter(|_| self.draft.is_none()) else { return };
        let mut doc = self.document().clone();
        let shift = 12.0 * doc.scale;
        self.last_id += 1;
        let copy = self.last_id;
        if let Some(badge) = doc.numbers.get(id) {
            let center = clamped(badge.center.offset(shift, shift), &doc.crop);
            doc.numbers.add(Badge { id: copy, center }, badge.color, badge.size);
        } else if let Some(mark) = doc.mark(id).cloned() {
            let mut mark = Mark { id: copy, ..mark };
            mark.offset(shift, shift);
            doc.marks.push(mark);
        }
        if self.history.commit(doc, None, now) {
            self.selection = Some(copy);
        }
    }

    /// Moves the selected mark by whole image pixels.
    pub fn nudge(&mut self, dx: f32, dy: f32, now: Duration) -> bool {
        let Some(id) = self.selection.filter(|_| self.draft.is_none()) else { return false };
        let mut doc = self.document().clone();
        doc.move_by(id, dx, dy);
        self.history.commit(doc, Some(Step::Nudge(id)), now)
    }

    // What the canvas draws around the selection

    pub fn selection_handles(&self) -> Vec<Point> {
        if self.typing.is_some() {
            return Vec::new();
        }
        let mark = self.selection.and_then(|id| self.view().mark(id));
        mark.map(|m| hit_test::handles(m).into_iter().map(|(_, at)| at).collect()).unwrap_or_default()
    }

    /// An outline for marks that have no handles on their edges.
    pub fn selection_outline(&self, measure: &dyn TextMeasure) -> Option<Rect> {
        let id = self.selection?;
        let doc = self.view();
        if let Some(badge) = doc.numbers.get(id) {
            return Some(badge_rect(&badge, doc.scale));
        }
        let mark = doc.mark(id)?;
        match &mark.shape {
            Shape::Text { .. } | Shape::Bubble { .. } => mark.text_box(doc.scale, measure),
            Shape::Pen(_) => Some(mark.painted_bounds(doc.scale, measure)),
            _ => None,
        }
    }

    pub fn cursor(&self, pointer: Pointer, measure: &dyn TextMeasure) -> Cursor {
        match &self.gesture {
            Gesture::Move { .. } | Gesture::Crop { part: CropPart::Inside, .. } => return Cursor::Grab,
            Gesture::Reshape { handle: Handle::Edge(edge), .. } | Gesture::Crop { part: CropPart::Edge(edge), .. } => {
                return Cursor::Resize(*edge);
            }
            Gesture::None => {}
            _ => return Cursor::Cross,
        }
        match self.tool {
            Tool::Resize => return Cursor::Default,
            Tool::Crop => {
                let frame = Rect::from(self.crop_frame);
                return match side_at(&frame, pointer.at, HANDLE_DISTANCE * pointer.unit) {
                    Some(edge) => Cursor::Resize(edge),
                    None if frame.contains(pointer.at) && self.crop_frame != self.document().crop => Cursor::Move,
                    None => Cursor::Cross,
                };
            }
            _ => {}
        }
        match self.selected_handle(pointer) {
            Some(Handle::Edge(edge)) => return Cursor::Resize(edge),
            Some(_) => return Cursor::Move,
            None => {}
        }
        if self.target(pointer.at, pointer.unit, measure).is_some() {
            return Cursor::Move;
        }
        match self.tool {
            Tool::Select => Cursor::Default,
            Tool::Text => Cursor::Text,
            _ => Cursor::Cross,
        }
    }

    /// Text for screen readers about the selected mark.
    pub fn describe_selection(&self) -> Option<Cow<'static, str>> {
        let id = self.selection?;
        if let Some(badge) = self.view().numbers.get(id) {
            return Some(format!("Number {} selected", badge.number).into());
        }
        self.selected_tool().map(|tool| format!("{} selected", tool.name()).into())
    }
}

fn exists(doc: &Document, id: MarkId) -> bool {
    doc.mark(id).is_some() || doc.numbers.get(id).is_some()
}

fn clamped(p: Point, area: &PxRect) -> Point {
    let r = Rect::from(*area);
    Point::new(p.x.clamp(r.left, r.right), p.y.clamp(r.top, r.bottom))
}

/// The side or corner of `frame` within `reach` of `p`.
fn side_at(frame: &Rect, p: Point, reach: f32) -> Option<Edge> {
    if !frame.inflate(reach).contains(p) {
        return None;
    }
    // On a small frame both sides can be in reach, and then the nearer one counts.
    let side = |at: f32, low: f32, high: f32| match ((at - low).abs(), (at - high).abs()) {
        (a, b) if a <= reach && a < b => -1,
        (_, b) if b <= reach => 1,
        _ => 0,
    };
    let edge = Edge { x: side(p.x, frame.left, frame.right), y: side(p.y, frame.top, frame.bottom) };
    (edge != Edge { x: 0, y: 0 }).then_some(edge)
}

fn dragged_frame(part: CropPart, before: &PxRect, all: &PxRect, start: Point, at: Point, square: bool) -> PxRect {
    let whole = |r: Rect| {
        let (left, top) = (r.left.round() as i32, r.top.round() as i32);
        let area =
            PxRect::new(left, top, (r.right.round() as i32).max(left + 1), (r.bottom.round() as i32).max(top + 1));
        area.intersect(all).unwrap_or(*before)
    };
    let at_inside = clamped(at, all);
    match part {
        CropPart::Edge(edge) => whole(edge.drag(&Rect::from(*before), at_inside, square)),
        CropPart::New => {
            let start = clamped(start, all);
            if start.distance(at_inside) < 1.0 {
                return *before;
            }
            let to = if square { clamped(at_inside.squared_with(start), all) } else { at_inside };
            whole(Rect::from_corners(start, to))
        }
        CropPart::Inside => {
            let (dx, dy) = ((at.x - start.x).round() as i32, (at.y - start.y).round() as i32);
            let dx = dx.clamp(all.left - before.left, all.right - before.right);
            let dy = dy.clamp(all.top - before.top, all.bottom - before.bottom);
            before.offset(dx, dy)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::tests::{FixedWidth, blank};

    const T0: Duration = Duration::ZERO;
    const M: &FixedWidth = &FixedWidth;

    fn editor(tool: Tool) -> Editor {
        let mut e = Editor::new(blank(1000, 800, 1.0), Styles::default());
        e.set_tool(tool, M, T0);
        e
    }

    fn pointer(x: f32, y: f32) -> Pointer {
        Pointer { at: Point::new(x, y), shift: false, unit: 1.0 }
    }

    fn click(e: &mut Editor, x: f32, y: f32) {
        e.pressed(pointer(x, y), M, T0);
        e.released(pointer(x, y), M, T0);
    }

    fn drag(e: &mut Editor, from: (f32, f32), to: (f32, f32)) {
        e.pressed(pointer(from.0, from.1), M, T0);
        e.moved(pointer((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0), M);
        e.released(pointer(to.0, to.1), M, T0);
    }

    fn numbers(e: &Editor) -> Vec<(f32, u32)> {
        e.view().numbers.labels().map(|l| (l.center.x, l.number)).collect()
    }

    #[test]
    fn clicking_drops_the_next_number() {
        let mut e = editor(Tool::Number);
        for x in [100.0, 200.0, 300.0, 400.0] {
            click(&mut e, x, 100.0);
        }
        assert_eq!(numbers(&e), [(100.0, 1), (200.0, 2), (300.0, 3), (400.0, 4)]);
        assert_eq!(e.options().number, Some(NumberField::Next(5)));
    }

    #[test]
    fn deleting_a_number_closes_the_gap_and_undo_brings_it_back() {
        let mut e = editor(Tool::Number);
        for x in [100.0, 200.0, 300.0, 400.0] {
            click(&mut e, x, 100.0);
        }
        click(&mut e, 200.0, 100.0);
        e.delete(T0);
        assert_eq!(numbers(&e), [(100.0, 1), (300.0, 2), (400.0, 3)]);
        e.undo();
        assert_eq!(numbers(&e), [(100.0, 1), (200.0, 2), (300.0, 3), (400.0, 4)]);
        for _ in 0..4 {
            e.undo();
        }
        assert!(numbers(&e).is_empty());
        for _ in 0..4 {
            e.redo();
        }
        assert_eq!(numbers(&e).len(), 4);
    }

    #[test]
    fn a_pressed_number_follows_the_pointer_and_lands_on_release() {
        let mut e = editor(Tool::Number);
        e.pressed(pointer(100.0, 100.0), M, T0);
        e.moved(pointer(150.0, 120.0), M);
        assert!(e.is_placing());
        assert_eq!(e.ghost().map(|g| (g.center.x, g.number)), Some((150.0, 1)));
        e.released(pointer(160.0, 120.0), M, T0);
        assert_eq!(numbers(&e), [(160.0, 1)]);
    }

    #[test]
    fn pressing_a_number_moves_it_instead_of_stacking_another() {
        let mut e = editor(Tool::Number);
        click(&mut e, 100.0, 100.0);
        drag(&mut e, (105.0, 100.0), (305.0, 200.0));
        assert_eq!(numbers(&e), [(300.0, 1)]);
    }

    #[test]
    fn the_ghost_hides_over_a_badge_and_outside_the_image() {
        let mut e = editor(Tool::Number);
        click(&mut e, 100.0, 100.0);
        e.hovered(Some(pointer(300.0, 300.0)));
        assert_eq!(e.ghost().map(|g| g.number), Some(2));
        e.hovered(Some(pointer(100.0, 100.0)));
        assert_eq!(e.ghost(), None);
        e.hovered(Some(pointer(-5.0, 100.0)));
        assert_eq!(e.ghost(), None);
        e.hovered(None);
        assert_eq!(e.ghost(), None);
    }

    #[test]
    fn digits_set_the_number_of_the_selected_badge() {
        let mut e = editor(Tool::Number);
        assert!(!e.type_digit(4, T0));
        click(&mut e, 100.0, 100.0);
        click(&mut e, 200.0, 100.0);
        assert!(!e.type_digit(4, T0), "a new badge is not selected, so digits must not change it");
        click(&mut e, 100.0, 100.0);
        assert!(e.type_digit(1, T0));
        assert!(e.type_digit(2, Duration::from_millis(400)));
        assert_eq!(numbers(&e), [(100.0, 12), (200.0, 13)]);
        assert!(e.type_digit(7, Duration::from_secs(9)));
        assert_eq!(numbers(&e), [(100.0, 7), (200.0, 8)]);
    }

    #[test]
    fn the_next_number_field_restarts() {
        let mut e = editor(Tool::Number);
        click(&mut e, 100.0, 100.0);
        click(&mut e, 200.0, 100.0);
        e.set_number(1, T0);
        click(&mut e, 300.0, 100.0);
        assert_eq!(numbers(&e), [(100.0, 1), (200.0, 2), (300.0, 1)]);
    }

    #[test]
    fn a_colour_changes_the_current_series_while_numbering() {
        let mut e = editor(Tool::Number);
        click(&mut e, 100.0, 100.0);
        e.set_color(Color::Blue, T0);
        click(&mut e, 200.0, 100.0);
        assert!(e.view().numbers.labels().all(|l| l.color == Color::Blue));
        assert_eq!(e.styles().color, Color::Blue);
    }

    #[test]
    fn a_drawn_arrow_stays_selected_and_can_be_adjusted() {
        let mut e = editor(Tool::Arrow);
        drag(&mut e, (100.0, 100.0), (300.0, 200.0));
        assert_eq!(e.selection_handles().len(), 2);
        drag(&mut e, (300.0, 200.0), (400.0, 250.0));
        assert_eq!(e.document().marks.len(), 1);
        let Shape::Arrow { from, to } = e.document().marks[0].shape else { panic!() };
        assert_eq!((from, to), (Point::new(100.0, 100.0), Point::new(400.0, 250.0)));
    }

    #[test]
    fn a_click_with_a_drawing_tool_leaves_nothing_behind() {
        for tool in
            [Tool::Arrow, Tool::Line, Tool::Rectangle, Tool::Ellipse, Tool::Pen, Tool::Highlight, Tool::Obfuscate]
        {
            let mut e = editor(tool);
            click(&mut e, 100.0, 100.0);
            assert!(!e.document().has_marks(), "{}", tool.name());
            assert!(!e.can_undo(), "{}", tool.name());
        }
    }

    #[test]
    fn every_drawing_tool_leaves_one_mark_and_one_undo_step() {
        for tool in
            [Tool::Arrow, Tool::Line, Tool::Rectangle, Tool::Ellipse, Tool::Pen, Tool::Highlight, Tool::Obfuscate]
        {
            let mut e = editor(tool);
            drag(&mut e, (100.0, 100.0), (300.0, 200.0));
            assert_eq!(e.document().marks.len(), 1, "{}", tool.name());
            assert_eq!(hit_test::tool_for(&e.document().marks[0].shape), tool);
            e.undo();
            assert!(!e.document().has_marks());
        }
    }

    #[test]
    fn a_drawing_tool_draws_over_marks_of_another_kind() {
        let mut e = editor(Tool::Rectangle);
        drag(&mut e, (100.0, 100.0), (300.0, 300.0));
        e.set_tool(Tool::Arrow, M, T0);
        drag(&mut e, (100.0, 200.0), (250.0, 250.0));
        assert_eq!(e.document().marks.len(), 2);
    }

    #[test]
    fn select_takes_hold_of_anything_numbers_first() {
        let mut e = editor(Tool::Rectangle);
        drag(&mut e, (100.0, 100.0), (300.0, 300.0));
        e.set_tool(Tool::Number, M, T0);
        click(&mut e, 100.0, 200.0);
        e.set_tool(Tool::Select, M, T0);
        click(&mut e, 100.0, 200.0);
        assert!(matches!(e.options().number, Some(NumberField::Selected(1))));
        click(&mut e, 200.0, 200.0);
        assert_eq!(e.options().number, None);
        assert_eq!(e.selection_handles().len(), 8);
        click(&mut e, 600.0, 600.0);
        assert!(e.selection_handles().is_empty());
        assert_eq!(e.options(), Options::default());
    }

    #[test]
    fn text_is_typed_kept_and_edited_again() {
        let mut e = editor(Tool::Text);
        click(&mut e, 100.0, 100.0);
        assert!(e.typing().is_some());
        e.set_text("Hello");
        assert!(!e.is_saved());
        click(&mut e, 500.0, 500.0);
        assert!(e.typing().is_none(), "a click outside only ends the text");
        assert_eq!(e.document().marks.len(), 1);
        click(&mut e, 110.0, 100.0);
        assert!(e.typing().is_some(), "a click with the Text tool opens the text again");
        e.set_text("Bye");
        e.finish_text(T0);
        e.undo();
        assert!(matches!(&e.document().marks[0].shape, Shape::Text { text, .. } if text == "Hello"));
    }

    #[test]
    fn empty_text_disappears_without_an_undo_step() {
        let mut e = editor(Tool::Text);
        click(&mut e, 100.0, 100.0);
        e.set_text("  \n ");
        e.finish_text(T0);
        assert!(!e.document().has_marks());
        assert!(!e.can_undo());
    }

    #[test]
    fn a_bubble_points_at_the_press_and_types_at_the_release() {
        let mut e = editor(Tool::Bubble);
        drag(&mut e, (100.0, 400.0), (300.0, 200.0));
        e.set_text("Look");
        e.finish_text(T0);
        let mark = &e.document().marks[0];
        let Shape::Bubble { tip, .. } = mark.shape else { panic!() };
        assert_eq!(tip, Point::new(100.0, 400.0));
        assert!(mark.text_box(1.0, M).unwrap().contains(Point::new(300.0, 200.0)));
    }

    #[test]
    fn a_bubble_also_works_with_a_click() {
        let mut e = editor(Tool::Bubble);
        click(&mut e, 100.0, 400.0);
        e.set_text("Look");
        e.finish_text(T0);
        assert_eq!(e.document().marks.len(), 1);
    }

    #[test]
    fn cropping_is_one_step_and_returns_to_the_last_tool() {
        let mut e = editor(Tool::Number);
        click(&mut e, 100.0, 100.0);
        click(&mut e, 700.0, 500.0);
        e.set_tool(Tool::Crop, M, T0);
        assert_eq!(e.crop_frame(), Some(PxRect::new(0, 0, 1000, 800)));
        drag(&mut e, (500.0, 300.0), (900.0, 700.0));
        assert_eq!(e.crop_frame(), Some(PxRect::new(500, 300, 900, 700)));
        e.apply_crop(M, T0);
        assert_eq!(e.tool(), Tool::Number);
        assert_eq!(numbers(&e), [(700.0, 1)]);
        assert_eq!(e.document().output_size(), (400, 400));
        e.undo();
        assert_eq!(numbers(&e), [(100.0, 1), (700.0, 2)]);
        assert_eq!(e.document().output_size(), (1000, 800));
    }

    #[test]
    fn the_crop_frame_can_be_moved_and_never_leaves_the_image() {
        let mut e = editor(Tool::Crop);
        drag(&mut e, (500.0, 300.0), (900.0, 700.0));
        drag(&mut e, (700.0, 500.0), (2000.0, 400.0));
        assert_eq!(e.crop_frame(), Some(PxRect::new(600, 200, 1000, 600)));
        drag(&mut e, (600.0, 300.0), (-500.0, 300.0));
        assert_eq!(e.crop_frame(), Some(PxRect::new(0, 200, 1000, 600)));
    }

    #[test]
    fn escape_steps_back_one_level_at_a_time() {
        let mut e = editor(Tool::Arrow);
        drag(&mut e, (100.0, 100.0), (300.0, 200.0));
        e.pressed(pointer(500.0, 500.0), M, T0);
        e.moved(pointer(600.0, 600.0), M);
        assert_eq!(e.escape(T0), Escape::SteppedBack);
        assert_eq!(e.view().marks.len(), 1);
        e.set_tool(Tool::Crop, M, T0);
        assert_eq!(e.escape(T0), Escape::SteppedBack);
        assert_eq!(e.tool(), Tool::Arrow);
        assert_eq!(e.escape(T0), Escape::Close);
    }

    #[test]
    fn escape_keeps_typed_text() {
        let mut e = editor(Tool::Text);
        click(&mut e, 100.0, 100.0);
        e.set_text("Kept");
        assert_eq!(e.escape(T0), Escape::SteppedBack);
        assert_eq!(e.document().marks.len(), 1);
    }

    #[test]
    fn changing_the_tool_keeps_an_unfinished_text() {
        let mut e = editor(Tool::Text);
        click(&mut e, 100.0, 100.0);
        e.set_text("Kept");
        e.set_tool(Tool::Number, M, T0);
        assert_eq!(e.document().marks.len(), 1);
        assert!(e.typing().is_none());
    }

    #[test]
    fn quick_nudges_are_one_step() {
        let mut e = editor(Tool::Rectangle);
        drag(&mut e, (100.0, 100.0), (300.0, 300.0));
        for i in 0..5 {
            assert!(e.nudge(1.0, 0.0, Duration::from_millis(i * 50)));
        }
        e.undo();
        assert!(matches!(e.document().marks[0].shape, Shape::Rectangle(r) if r.left == 100.0));
        assert!(e.document().has_marks());
    }

    #[test]
    fn a_duplicate_of_a_number_gets_the_next_number() {
        let mut e = editor(Tool::Number);
        click(&mut e, 100.0, 100.0);
        click(&mut e, 200.0, 100.0);
        click(&mut e, 100.0, 100.0);
        e.duplicate(T0);
        assert_eq!(numbers(&e), [(100.0, 1), (200.0, 2), (112.0, 3)]);
    }

    #[test]
    fn a_fresh_capture_counts_as_saved() {
        let mut e = editor(Tool::Number);
        assert!(e.is_saved());
        click(&mut e, 100.0, 100.0);
        assert!(!e.is_saved());
        e.mark_saved();
        assert!(e.is_saved());
    }

    #[test]
    fn marks_from_a_scaled_monitor_offer_their_size_on_screen() {
        let mut e = Editor::new(blank(1000, 500, 2.5), Styles::default());
        assert_eq!(e.width_on_screen(), Some(400));
        e.resize_to_width(400, T0);
        assert_eq!(e.document().output_size(), (400, 200));
        assert_eq!(editor(Tool::Number).width_on_screen(), None);
    }
}
