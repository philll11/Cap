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
/// Just the painted handle, so that a drawing tool can start the next mark close to the last one.
const HANDLE_DISTANCE_WHILE_DRAWING: f32 = 6.0;
/// The part of the image along its edge where a press does not start a crop frame, but takes hold of the edge.
const BORDER: f32 = 3.0;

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

/// Steps that join into one when they follow each other: nudges quickly, and typed numbers until they are finished.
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
        start: Point,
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
#[derive(Clone, Copy, Debug, PartialEq)]
struct Typing {
    id: MarkId,
    /// The box around the text when typing started. It grows from here.
    start: Rect,
}

/// Digits that are being typed as the number of a badge.
#[derive(Clone, Copy, Debug)]
struct Digits {
    id: MarkId,
    value: u32,
    last: Duration,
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
    /// As it was last copied or saved.
    saved: Document,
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
    digits: Option<Digits>,
    styles: Styles,
    last_id: MarkId,
}

impl Editor {
    pub fn new(document: Document, styles: Styles) -> Self {
        let tool = if styles.tool.draws() { styles.tool } else { Tool::Number };
        Self {
            crop_frame: document.crop,
            saved: document.clone(),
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
        self.history.can_undo() || self.draft.is_some() || self.has_open_crop()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo() && self.draft.is_none() && !self.has_open_crop()
    }

    /// Whether the image looks the same as when it was last copied or saved. `finish` would apply an open crop frame.
    pub fn is_saved(&self) -> bool {
        self.view().looks_like(&self.saved) && !self.has_open_crop()
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.document().clone();
        // The next step must not join the saved state, or undo could not go back to it.
        self.history.end_burst();
    }

    // Tools

    pub fn set_tool(&mut self, tool: Tool, measure: &dyn TextMeasure, now: Duration) {
        self.settle(measure, now);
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
    ///
    /// That includes a crop frame, because it usually hides something that should not be in the copy.
    pub fn finish(&mut self, measure: &dyn TextMeasure, now: Duration) {
        self.settle(measure, now);
        if self.has_open_crop() {
            self.apply_crop(measure, now);
        }
    }

    /// Whether a crop frame is drawn that has not been applied.
    fn has_open_crop(&self) -> bool {
        self.crop_frame != self.document().crop
    }

    /// Ends and keeps a gesture and a text. A release can start a text, so the gesture goes first.
    fn settle(&mut self, measure: &dyn TextMeasure, now: Duration) {
        if let Some(pointer) = self.hover.filter(|_| self.gesture != Gesture::None) {
            self.released(pointer, measure, now);
        }
        self.gesture = Gesture::None;
        self.finish_text(now);
    }

    /// Ends and keeps a drag whose release will not arrive, for example because another window took the pointer.
    pub fn finish_gesture(&mut self, measure: &dyn TextMeasure, now: Duration) {
        if self.gesture != Gesture::None {
            self.settle(measure, now);
        }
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

    /// Ends and forgets a drag that was not meant as one.
    pub fn abandon_gesture(&mut self) {
        if self.gesture != Gesture::None {
            self.abandon();
        }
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

    pub fn set_size(&mut self, size: Size, measure: &dyn TextMeasure, now: Duration) {
        self.styles.set_size(self.selected_tool().unwrap_or(self.tool), size);
        self.restyle(None, Some((size, measure)), now);
    }

    /// Changes the selected mark, or the series the next badge joins. A text in another size can need another place.
    fn restyle(&mut self, color: Option<Color>, size: Option<(Size, &dyn TextMeasure)>, now: Duration) {
        let is_typing = self.typing.is_some();
        let mut changed = if is_typing { self.view().clone() } else { self.document().clone() };
        match self.selection {
            Some(id) => {
                changed.numbers.restyle(id, color, size.map(|(size, _)| size));
                let (image, scale) = (Rect::from(changed.crop), changed.scale);
                if let Some(mark) = changed.mark_mut(id) {
                    mark.color = color.unwrap_or(mark.color);
                    if let Some((size, measure)) = size {
                        let start = self.typing.map(|t| t.start).or_else(|| mark.text_box(scale, measure));
                        mark.size = size;
                        if let Some(start) = start {
                            mark.place_text(&start, &image, scale, measure);
                        }
                    }
                }
            }
            None if self.tool == Tool::Number => changed.numbers.restyle_current(color, size.map(|(size, _)| size)),
            None => return,
        }
        if is_typing {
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

    /// Changes the number of the selected badge, or the number of the next one, while it is being typed.
    pub fn type_number(&mut self, number: u32, now: Duration) {
        self.finish_text(now);
        let badge = self.selected_badge();
        let look = (self.styles.color, self.styles.size(Tool::Number));
        self.history.retype(badge.map_or(Step::NextNumber, Step::Number), |before| {
            let mut doc = before.clone();
            if let Some(id) = badge {
                doc.numbers.set_number(id, number);
            } else {
                let (color, size) = doc.numbers.next_look().unwrap_or(look);
                doc.numbers.restart_at(number, color, size);
            }
            doc
        });
    }

    /// The number is complete, so the next one is undone on its own.
    pub fn finish_number(&mut self) {
        self.history.end_burst();
    }

    /// A digit pressed on the canvas. Returns whether a badge was selected to receive it.
    pub fn type_digit(&mut self, digit: u32, now: Duration) -> bool {
        let Some(id) = self.selected_badge() else { return false };
        let so_far = self.digits.filter(|d| d.id == id && now.saturating_sub(d.last) <= TYPING_PAUSE);
        if so_far.is_none() {
            self.finish_number();
        }
        let value = match so_far {
            Some(d) if d.value * 10 + digit <= MAX_START => d.value * 10 + digit,
            // The number would be too large.
            Some(d) => d.value,
            None => digit,
        };
        self.digits = Some(Digits { id, value, last: now });
        self.type_number(value, now);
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

    /// `None` when the pointer left the canvas.
    pub fn hovered(&mut self, pointer: Option<Pointer>) {
        // During a gesture, `moved` keeps track of the pointer, also outside the canvas.
        if self.gesture == Gesture::None {
            self.hover = pointer;
        }
    }

    pub fn pressed(&mut self, pointer: Pointer, measure: &dyn TextMeasure, now: Duration) {
        self.finish_gesture(measure, now);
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
                self.gesture = Gesture::Reshape { id, handle, start: at };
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
            // These go over lines of text that lie close together, where taking hold of the last mark would
            // uncover what it hides.
            Tool::Pen | Tool::Highlight | Tool::Obfuscate | Tool::Crop | Tool::Resize => None,
            own => hit_test::mark_at(doc, at, reach, Some(own), measure),
        }
    }

    fn selected_handle(&self, pointer: Pointer) -> Option<Handle> {
        let mark = self.selection.and_then(|id| self.document().mark(id))?;
        let reach = if self.tool == Tool::Select { HANDLE_DISTANCE } else { HANDLE_DISTANCE_WHILE_DRAWING };
        hit_test::handle_at(mark, pointer.at, reach * pointer.unit)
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
                self.draft = shape.map(|shape| self.with_mark(*id, shape, measure));
            }
            Gesture::Move { id, start, moved } => {
                *moved |= start.distance(at) >= CLICK_DISTANCE * unit;
                if *moved {
                    // The place where the mark is held stays on the image, so that nothing gets lost outside it.
                    self.draft = Some(self.with_moved(*id, inside.x - start.x, inside.y - start.y));
                }
            }
            Gesture::Reshape { id, handle, start } => {
                let mut draft = self.document().clone();
                // A press next to the handle keeps that distance, so nothing jumps.
                if let Some(mark) = draft.mark_mut(*id)
                    && let Some((_, from)) = hit_test::handles(mark).into_iter().find(|(h, _)| h == handle)
                    && at != *start
                {
                    let to = clamped(from.offset(at.x - start.x, at.y - start.y), &crop);
                    hit_test::drag_handle(mark, *handle, to, shift);
                }
                if !draft.mark(*id).is_some_and(|mark| is_invisible(&mark.shape)) {
                    self.draft = Some(draft);
                }
            }
            Gesture::Crop { start, before, part } => {
                self.crop_frame = dragged_frame(*part, before, &crop, *start, pointer);
            }
        }
        self.gesture = gesture;
    }

    /// The document with one mark moved. Badges stay on the image, where a hidden one would still take a number.
    fn with_moved(&self, id: MarkId, dx: f32, dy: f32) -> Document {
        let mut doc = self.document().clone();
        doc.move_by(id, dx, dy);
        if let Some(badge) = doc.numbers.get(id) {
            doc.numbers.move_to(id, clamped(badge.center, &doc.crop));
        }
        doc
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
        let shape = match self.tool {
            Tool::Arrow => Shape::Arrow { from: start, to: straight },
            Tool::Line => Shape::Line { from: start, to: straight },
            Tool::Rectangle => Shape::Rectangle(area),
            Tool::Ellipse => Shape::Ellipse(area),
            Tool::Pen => Shape::Pen(points.to_vec()),
            Tool::Highlight => Shape::Highlight(area),
            Tool::Obfuscate => Shape::Obfuscate { area, seed: id.wrapping_mul(0x9E37_79B9) },
            Tool::Bubble => Shape::Bubble { tip: start, origin: self.centred_box(to, measure), text: String::new() },
            Tool::Select | Tool::Number | Tool::Text | Tool::Crop | Tool::Resize => return None,
        };
        (!is_invisible(&shape)).then_some(shape)
    }

    /// The document with a new mark. A text starts with its whole box on the image.
    fn with_mark(&self, id: MarkId, shape: Shape, measure: &dyn TextMeasure) -> Document {
        let tool = hit_test::tool_for(&shape);
        let mut doc = self.document().clone();
        let mut mark = Mark { id, shape, color: self.styles.color(tool), size: self.styles.size(tool) };
        mark.move_text_into(&doc.crop.into(), doc.scale, measure);
        doc.marks.push(mark);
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
                    self.edit_text(id, measure);
                }
            }
            Gesture::Reshape { .. } => {
                self.commit_draft(None, now);
            }
        }
    }

    fn finish_drawing(&mut self, start: Point, id: MarkId, pointer: Pointer, measure: &dyn TextMeasure, now: Duration) {
        match self.tool {
            Tool::Text => {
                let font = self.styles.size(Tool::Text).font() * self.document().scale;
                // The first letter appears where the person clicked.
                let origin = start.offset(-font * TEXT_PADDING_RATIO, -font * (0.5 + TEXT_PADDING_RATIO));
                self.draft = Some(self.with_mark(id, Shape::Text { origin, text: String::new() }, measure));
                self.start_typing(id, measure);
            }
            Tool::Bubble => {
                if self.draft.is_none() {
                    let beside = self.beside(start, measure);
                    let shape = self.shape(start, beside, pointer.shift, id, &[], measure);
                    self.draft = shape.map(|shape| self.with_mark(id, shape, measure));
                }
                self.start_typing(id, measure);
            }
            _ if self.draft.is_some() => {
                self.commit_draft(None, now);
                let is_done = matches!(self.tool, Tool::Pen | Tool::Highlight | Tool::Obfuscate);
                self.selection = (!is_done).then_some(id);
            }
            _ => {}
        }
    }

    /// Where a speech bubble goes that points at `tip`: above and to the right, or where there is room.
    fn beside(&self, tip: Point, measure: &dyn TextMeasure) -> Point {
        let doc = self.document();
        let away = 60.0 * doc.scale;
        let along = |tip: f32, away: f32, half: f32, low: f32, high: f32| {
            if (low + half..=high - half).contains(&(tip + away)) { tip + away } else { tip - away }
        };
        let corner = self.centred_box(Point::default(), measure);
        let area = Rect::from(doc.crop);
        Point::new(
            along(tip.x, away, -corner.x, area.left, area.right),
            along(tip.y, -away, -corner.y, area.top, area.bottom),
        )
    }

    /// Returns whether anything changed.
    fn commit_draft(&mut self, step: Option<Step>, now: Duration) -> bool {
        self.draft.take().is_some_and(|draft| self.history.commit(draft, step, now))
    }

    /// Opens a text or speech bubble under the pointer, whatever the tool.
    pub fn double_clicked(&mut self, pointer: Pointer, measure: &dyn TextMeasure) {
        if self.tool == Tool::Select
            && self.typing.is_none()
            && let Some(id) = self.target(pointer.at, pointer.unit, measure)
        {
            self.edit_text(id, measure);
        }
    }

    // Text

    /// The text mark that is being typed.
    pub fn typing(&self) -> Option<&Mark> {
        self.typing.and_then(|t| self.view().mark(t.id))
    }

    fn start_typing(&mut self, id: MarkId, measure: &dyn TextMeasure) {
        let doc = self.view();
        let Some(start) = doc.mark(id).and_then(|m| m.text_box(doc.scale, measure)) else { return };
        self.gesture = Gesture::None;
        self.typing = Some(Typing { id, start });
        self.selection = Some(id);
    }

    fn edit_text(&mut self, id: MarkId, measure: &dyn TextMeasure) {
        let is_text =
            self.document().mark(id).is_some_and(|m| matches!(m.shape, Shape::Text { .. } | Shape::Bubble { .. }));
        if is_text {
            self.draft = Some(self.document().clone());
            self.start_typing(id, measure);
        }
    }

    pub fn set_text(&mut self, new: &str, measure: &dyn TextMeasure) {
        let (Some(Typing { id, start }), Some(draft)) = (self.typing, &mut self.draft) else { return };
        let (image, scale) = (Rect::from(draft.crop), draft.scale);
        let Some(mark) = draft.mark_mut(id) else { return };
        if let Shape::Text { text, .. } | Shape::Bubble { text, .. } = &mut mark.shape {
            new.clone_into(text);
        }
        mark.place_text(&start, &image, scale, measure);
    }

    /// Keeps the typed text. A mark without any text disappears. Returns whether anything changed.
    pub fn finish_text(&mut self, now: Duration) -> bool {
        let Some(Typing { id, .. }) = self.typing.take() else { return false };
        if let Some(draft) = &mut self.draft
            && draft.mark(id).is_some_and(Mark::is_empty_text)
        {
            draft.remove(id);
            self.selection = None;
        }
        self.commit_draft(None, now)
    }

    // Crop and resize

    /// The part that is kept while the Crop tool is active.
    pub fn crop_frame(&self) -> Option<PxRect> {
        (self.tool == Tool::Crop).then_some(self.crop_frame)
    }

    fn press_crop(&mut self, pointer: Pointer) {
        let part = self.crop_part(pointer);
        self.gesture = Gesture::Crop { start: pointer.at, before: self.crop_frame, part };
    }

    /// What a press takes hold of while cropping.
    fn crop_part(&self, pointer: Pointer) -> CropPart {
        let frame = Rect::from(self.crop_frame);
        if !self.has_open_crop() && frame.inflate(-BORDER * pointer.unit).contains(pointer.at) {
            return CropPart::New;
        }
        let reach = HANDLE_DISTANCE * pointer.unit;
        let corner = Edge::ALL
            .into_iter()
            .map(|e| (e, e.position(&frame).distance(pointer.at)))
            .filter(|(_, distance)| *distance <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(e, _)| e);
        match corner.or_else(|| side_at(&frame, pointer.at, reach)) {
            Some(edge) => CropPart::Edge(edge),
            None if frame.contains(pointer.at) && self.has_open_crop() => CropPart::Inside,
            None => CropPart::New,
        }
    }

    pub fn apply_crop(&mut self, measure: &dyn TextMeasure, now: Duration) {
        if self.tool == Tool::Crop {
            self.settle(measure, now);
            let mut doc = self.document().clone();
            doc.crop_to(self.crop_frame, measure);
            self.history.commit(doc, None, now);
            self.leave_tool();
        }
    }

    /// The width that shows the capture as large as it was on its monitor, when that differs from its pixels.
    pub fn width_on_screen(&self) -> Option<u32> {
        let doc = self.document();
        (doc.scale > 1.0).then(|| ((doc.crop.width() as f32 / doc.scale).round() as u32).max(1))
    }

    pub fn resize_to_width(&mut self, width: u32, now: Duration) {
        self.finish_text(now);
        let mut doc = self.document().clone();
        doc.resize_to_width(width);
        self.history.commit(doc, None, now);
    }

    /// Changes the size while the width is being typed. `finish_number` ends that.
    pub fn type_width(&mut self, width: u32, now: Duration) {
        self.type_length(now, |doc| doc.resize_to_width(width));
    }

    /// Changes the size while the height is being typed. `finish_number` ends that.
    pub fn type_height(&mut self, height: u32, now: Duration) {
        self.type_length(now, |doc| doc.resize_to_height(height));
    }

    fn type_length(&mut self, now: Duration, resize: impl FnOnce(&mut Document)) {
        self.finish_text(now);
        self.history.retype(Step::Resize, |before| {
            let mut doc = before.clone();
            resize(&mut doc);
            doc
        });
    }

    // Commands

    pub fn undo(&mut self) {
        if self.gesture != Gesture::None {
            self.abandon();
            return;
        }
        // Typed text becomes a step first, so that Redo can bring it back.
        if self.typing.is_some() && !self.finish_text(Duration::ZERO) {
            return;
        }
        // The frame is not a step yet, so taking it back must not take a mark along.
        if self.has_open_crop() {
            self.crop_frame = self.document().crop;
            return;
        }
        self.history.undo();
        self.after_time_travel();
    }

    pub fn redo(&mut self) {
        if self.draft.is_none() && self.gesture == Gesture::None && !self.has_open_crop() {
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

    pub fn duplicate(&mut self, measure: &dyn TextMeasure, now: Duration) {
        let Some(id) = self.selection.filter(|_| self.draft.is_none()) else { return };
        let mut doc = self.document().clone();
        let image = Rect::from(doc.crop);
        // Less on a small image, where it could lead past the edge either way.
        let shift = (12.0 * doc.scale).min(image.width().min(image.height()) / 4.0);
        // To the right and down, or back when hardly anything of the copy would be left on the image.
        let along = |low: f32, high: f32| if low + 2.0 * shift > high { -shift } else { shift };
        self.last_id += 1;
        let copy = self.last_id;
        if let Some(Label { center, color, size, .. }) = doc.numbers.get(id) {
            let beside = center.offset(along(center.x, image.right), along(center.y, image.bottom));
            doc.numbers.add(Badge { id: copy, center: clamped(beside, &doc.crop) }, color, size);
        } else if let Some(mark) = doc.mark(id).cloned() {
            let bounds = mark.painted_bounds(doc.scale, measure);
            let mut mark = Mark { id: copy, ..mark };
            mark.offset(along(bounds.left, image.right), along(bounds.top, image.bottom));
            doc.marks.push(mark);
        }
        if self.history.commit(doc, None, now) {
            self.selection = Some(copy);
        }
    }

    /// Moves the selected mark by whole image pixels.
    pub fn nudge(&mut self, dx: f32, dy: f32, now: Duration) -> bool {
        let Some(id) = self.selection.filter(|_| self.draft.is_none()) else { return false };
        self.history.commit(self.with_moved(id, dx, dy), Some(Step::Nudge(id)), now)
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
                return match self.crop_part(pointer) {
                    CropPart::Edge(edge) => Cursor::Resize(edge),
                    CropPart::Inside => Cursor::Move,
                    CropPart::New => Cursor::Cross,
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

/// Whether nobody can see the shape, for example after a level swipe along a line of text.
fn is_invisible(shape: &Shape) -> bool {
    let (Shape::Highlight(area) | Shape::Obfuscate { area, .. }) = shape else { return false };
    area.width() < 1.0 || area.height() < 1.0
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

fn dragged_frame(part: CropPart, before: &PxRect, all: &PxRect, start: Point, to: Pointer) -> PxRect {
    let Pointer { at, shift: square, unit } = to;
    let whole = |r: Rect| {
        let (left, top) = (r.left.round() as i32, r.top.round() as i32);
        let area =
            PxRect::new(left, top, (r.right.round() as i32).max(left + 1), (r.bottom.round() as i32).max(top + 1));
        area.intersect(all).unwrap_or(*before)
    };
    let at_inside = clamped(at, all);
    match part {
        CropPart::Edge(_) if at == start => *before,
        CropPart::Edge(edge) => {
            let frame = Rect::from(*before);
            let to = edge.position(&frame).offset(at.x - start.x, at.y - start.y);
            whole(edge.drag(&frame, clamped(to, all), square))
        }
        CropPart::New => {
            let start = clamped(start, all);
            if start.distance(at_inside) < (CLICK_DISTANCE * unit).max(1.0) {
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
mod properties;
#[cfg(test)]
mod tests;
