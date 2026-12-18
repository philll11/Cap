//! Connects the editing rules to a window: pointer, keyboard, canvas and toolbar.

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use cap_core::{
    action::{Action, Tool},
    document::{Bitmap, Document, Mark, Shape},
    editor::{Cursor, Editor, Escape, NumberField, Pointer},
    geometry::{Point, Rect},
    numbering::MAX_START,
    settings::{Shortcuts, Styles},
    shortcut::{Shortcut, vk},
    style::{Color, Rgb, Size, TEXT_PADDING_RATIO},
    view::View,
};
use slint::{
    CloseRequestResponse, ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel,
    language::PointerEventButton,
    winit_030::{
        EventResult, WinitWindowAccessor,
        winit::event::{ElementState, KeyEvent, TouchPhase, WindowEvent},
    },
};

use super::{
    canvas::{Canvas, Caret, Extras, TILE},
    place::opening_area,
};
use crate::{
    CloseAnswer, EditorButton, EditorCursor, EditorWindow as Ui, PointerStep, Swatch,
    app::{App, Capture, Outcome, app, later},
    clipboard, dialogs, folders, keys, png,
    render::MarkText,
    saving::{SavedFile, reason},
    windowing,
};

const BLINK: Duration = Duration::from_millis(530);
/// Distance that arrow keys move a mark, in image pixels.
const NUDGE: f32 = 1.0;
const FAST_NUDGE: f32 = 10.0;
/// What Slint reports for one notch of a mouse wheel.
const NOTCH: f32 = 60.0;
/// No image is larger than this after resizing.
const MOST_PIXELS: u32 = 30_000;

/// Something to tell in the bottom bar.
pub struct Message {
    pub text: String,
    pub is_error: bool,
    /// The screenshot's file, for "Show in folder".
    pub file: Option<PathBuf>,
}

impl Message {
    pub fn plain(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_error: false, file: None }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_error: true, file: None }
    }
}

pub struct EditorWindow {
    pub id: u64,
    ui: Ui,
    /// Leads back to this window from callbacks, which must not keep it alive.
    me: Weak<Self>,
    capture: Capture,
    editor: RefCell<Editor>,
    canvas: RefCell<Canvas>,
    view: Cell<View>,
    caret: Cell<Caret>,
    blink: Timer,
    started: Instant,
    /// Where the pointer is over the canvas, in logical pixels.
    hovering: Cell<Option<(f32, f32)>>,
    /// Where the pointer was when it last moved the image, while it does.
    panning: Cell<Option<Point>>,
    space_is_down: Cell<bool>,
    /// How far the wheel has turned since the last zoom step.
    turned: Cell<f32>,
    fingers: RefCell<Fingers>,
    /// The styles that this window last passed on to the settings.
    remembered: RefCell<Styles>,
    /// How many copies and saves have started, and how many of them have not ended.
    started_jobs: Cell<u32>,
    running_jobs: Cell<u32>,
    /// The number of jobs that had started when one failed. Until a later one succeeds, the marks are only here.
    failed: Cell<Option<u32>>,
    /// The window is hidden, and closes once every copy and save has ended well.
    is_leaving: Cell<bool>,
    saved_to: RefCell<Option<PathBuf>>,
}

impl EditorWindow {
    pub fn open(id: u64, capture: Capture, others: usize) -> Result<Rc<Self>, Box<dyn std::error::Error>> {
        let app = app().ok_or("the program is stopping")?;
        let settings = app.settings();
        let picture = &capture.picture;
        let doc = Document::new(picture.image.clone(), picture.scale);
        let ui = Ui::new()?;
        ui.set_text_size(windowing::text_size());
        let least = (ui.get_least_width(), ui.get_least_height());
        let area = opening_area(&picture.area, least, others);
        windowing::place(ui.window(), &area);

        let size = (area.width(), area.height());
        let view = View::new(doc.crop, (size.0 as f32, size.1 as f32), 1.0);
        let canvas = app.draw(|r| Canvas::new(r, &doc, size, 1.0))?;
        let window = Rc::new_cyclic(|me: &Weak<Self>| Self {
            id,
            ui,
            me: me.clone(),
            editor: RefCell::new(Editor::new(doc, settings.styles.clone())),
            canvas: RefCell::new(canvas),
            view: Cell::new(view),
            capture,
            caret: Cell::default(),
            blink: Timer::default(),
            started: Instant::now(),
            hovering: Cell::new(None),
            panning: Cell::new(None),
            space_is_down: Cell::new(false),
            turned: Cell::new(0.0),
            fingers: RefCell::default(),
            remembered: RefCell::new(settings.styles.clone()),
            started_jobs: Cell::new(0),
            running_jobs: Cell::new(0),
            failed: Cell::new(None),
            is_leaving: Cell::new(false),
            saved_to: RefCell::new(None),
        });
        window.describe();
        window.show_shortcuts(&settings.shortcuts);
        window.connect();
        window.ui.show()?;
        window.canvas_changed();
        window.ui.invoke_focus_canvas();
        windowing::bring_to_front(window.ui.window());
        Ok(window)
    }

    /// Fills in what never changes.
    fn describe(&self) {
        let ui = &self.ui;
        let at = folders::now();
        ui.set_window_title(format!("Screenshot {:02}:{:02}:{:02} - Cap", at.hour, at.minute, at.second).into());
        ui.set_tool_names(texts(Tool::ALL.iter().map(|t| t.name().to_owned())));
        let swatch = |c: &Color| {
            let Rgb(r, g, b) = c.fill();
            Swatch { name: c.name().into(), fill: slint::Color::from_rgb_u8(r, g, b) }
        };
        ui.set_swatches(ModelRc::new(VecModel::from(Color::ALL.iter().map(swatch).collect::<Vec<_>>())));
    }

    /// Shows the keys in the tooltips. Call it again after they change.
    pub fn show_shortcuts(&self, shortcuts: &Shortcuts) {
        let label = |action| shortcuts.get(action).map(|s| keys::label(&s)).unwrap_or_default();
        self.ui.set_tool_keys(texts(Tool::ALL.iter().map(|t| label(Action::Tool(*t)))));
        self.ui.set_undo_keys(label(Action::Undo).into());
        self.ui.set_redo_keys(label(Action::Redo).into());
        self.ui.set_save_keys(label(Action::Save).into());
        self.ui.set_copy_keys(label(Action::CopyAndClose).into());
        self.ui.set_delete_keys(label(Action::Delete).into());
    }

    fn connect(&self) {
        // Every callback looks the window up again, because closing it can happen in between.
        macro_rules! on {
            ($register:ident, |$window:ident $(, $argument:ident)*| $body:expr) => {{
                let me = self.me.clone();
                self.ui.$register(move |$($argument),*| {
                    if let Some($window) = me.upgrade() {
                        $body;
                    }
                });
            }};
        }
        on!(on_choose_tool, |w, index| w.choose_tool(Tool::ALL[index as usize]));
        on!(on_choose_color, |w, index| w.change(|e, now| e.set_color(Color::ALL[index as usize], now)));
        on!(on_choose_size, |w, index| w.change(|e, now| e.set_size(Size::ALL[index as usize], &MarkText, now)));
        on!(on_number_typed, |w, text| w.number_typed(&text));
        on!(on_width_typed, |w, text| w.length_typed(&text, Editor::type_width));
        on!(on_height_typed, |w, text| w.length_typed(&text, Editor::type_height));
        on!(on_number_finished, |w| w.editor.borrow_mut().finish_number());
        on!(on_choose_percentage, |w, percentage| w.resize_to_percentage(percentage as u32));
        on!(on_choose_screen_size, |w| w.resize_to_screen_size());
        on!(on_pressed, |w, button| w.button(button));
        on!(on_pointer, |w, step, button, finger, x, y, shift| {
            if w.fingers.borrow_mut().are_several(finger) {
                w.ignore_touch();
            } else {
                w.pointer(step, button, x, y, shift);
            }
        });
        on!(on_pointer_left, |w| w.pointer_left());
        on!(on_double_clicked, |w, x, y| {
            if !w.fingers.borrow().several {
                w.double_clicked(x, y);
            }
        });
        on!(on_scrolled, |w, x, y, dx, dy, control, shift| w.scrolled(x, y, (dx, dy), control, shift));
        on!(on_canvas_changed, |w| w.canvas_changed());
        on!(on_text_changed, |w| w.text_changed());
        on!(on_text_finished, |w| w.change(|e, now| _ = e.finish_text(now)));
        on!(on_answered, |w, answer| w.answered(answer));

        let me = self.me.clone();
        self.ui.window().on_close_requested(move || {
            if let Some(window) = me.upgrade() {
                window.request_close();
            }
            CloseRequestResponse::KeepWindowShown
        });
        let me = self.me.clone();
        self.ui.window().on_winit_window_event(move |_, event| match (me.upgrade(), event) {
            (Some(window), WindowEvent::KeyboardInput { event, is_synthetic: false, .. }) => window.key(event),
            (Some(window), WindowEvent::Touch(touch)) => {
                window.fingers.borrow_mut().touched(touch.phase);
                EventResult::Propagate
            }
            (Some(window), WindowEvent::Focused(false)) => {
                window.space_is_down.set(false);
                window.let_go();
                window.refresh();
                EventResult::Propagate
            }
            (Some(window), WindowEvent::ScaleFactorChanged { .. }) => {
                // The size in logical pixels stays the same, so Slint reports no change. It takes over the new
                // scale after this event.
                let me = window.me.clone();
                later(move || me.upgrade().into_iter().for_each(|window| window.canvas_changed()));
                EventResult::Propagate
            }
            _ => EventResult::Propagate,
        });
        let me = self.me.clone();
        self.blink.start(TimerMode::Repeated, BLINK, move || {
            if let Some(window) = me.upgrade() {
                window.blink();
            }
        });
        self.blink.stop();
    }

    fn now(&self) -> Duration {
        self.started.elapsed()
    }

    /// Screen pixels per logical pixel.
    fn scale(&self) -> f32 {
        self.ui.window().scale_factor()
    }

    // Keeping the window up to date

    /// Runs a change and shows the result.
    fn change(&self, change: impl FnOnce(&mut Editor, Duration)) {
        change(&mut self.editor.borrow_mut(), self.now());
        self.refresh();
        self.follow_typing();
    }

    fn canvas_changed(&self) {
        let Some(app) = app() else { return };
        let scale = self.scale();
        let pixels = |length: f32| (length * scale).round() as i32;
        let size = (pixels(self.ui.get_canvas_width()).max(1), pixels(self.ui.get_canvas_height()).max(1));
        let resized = app.draw(|r| self.canvas.borrow_mut().resize(r, size, scale));
        if let Err(error) = resized {
            tracing::error!(%error, "cannot resize the canvas");
            return;
        }
        let mut view = self.view.get();
        view.resize((size.0 as f32, size.1 as f32), scale);
        self.view.set(view);
        let canvas = self.canvas.borrow();
        self.ui.set_tile_columns(canvas.columns());
        self.ui.set_tile_side(TILE as f32 / scale);
        self.ui.set_tiles(canvas.tiles().into());
        drop(canvas);
        self.refresh();
    }

    /// Paints the canvas and fills in the controls.
    fn refresh(&self) {
        let Some(app) = app() else { return };
        let mut view = self.view.get();
        view.set_area(self.editor.borrow().view().crop);
        self.view.set(view);
        self.follow_pointer();
        let editor = self.editor.borrow();
        let doc = editor.view();
        let extras = Extras::of(&editor, self.caret.get(), self.ui.get_is_dark());
        if let Err(error) = app.draw(|r| self.canvas.borrow_mut().paint(r, doc, &view, extras.clone())) {
            tracing::error!(%error, "cannot paint the canvas");
        }
        self.show_controls(&editor, &view);
        self.place_text_box(&editor, &view);
        let styles = editor.styles().clone();
        drop(editor);
        self.remember_styles(styles);
    }

    fn show_controls(&self, editor: &Editor, view: &View) {
        let ui = &self.ui;
        let doc = editor.view();
        let options = editor.options();
        ui.set_tool(index_of(&Tool::ALL, &editor.tool()));
        ui.set_can_undo(editor.can_undo());
        ui.set_can_redo(editor.can_redo());
        ui.set_has_color(options.color.is_some());
        if let Some(color) = options.color {
            ui.set_color_index(index_of(&Color::ALL, &color));
        }
        ui.set_has_size(options.size.is_some());
        if let Some(size) = options.size {
            ui.set_size_index(index_of(&Size::ALL, &size));
        }
        ui.set_has_number(options.number.is_some());
        if let Some(number) = options.number {
            let (name, number) = match number {
                NumberField::Next(number) => ("Next number", number),
                NumberField::Selected(number) => ("Number", number),
            };
            ui.set_number_name(name.into());
            ui.set_number(number.to_string().into());
        }
        ui.set_is_cropping(options.crop);
        ui.set_is_resizing(options.resize);
        let (width, height) = doc.output_size();
        ui.set_output_width(width.to_string().into());
        ui.set_output_height(height.to_string().into());
        ui.set_has_screen_size(editor.width_on_screen().is_some());
        let selected = editor.describe_selection();
        ui.set_can_delete(selected.is_some() && editor.typing().is_none());
        ui.set_hint(hint(editor).into());

        let (width, height) = editor.crop_frame().map_or((width, height), |f| (f.width() as u32, f.height() as u32));
        ui.set_image_size(format!("{width} × {height}").into());
        ui.set_canvas_description(format!("Screenshot, {width} by {height} pixels").into());
        ui.set_zoom(format!("{}%", (view.zoom() * 100.0).round()).into());
        ui.set_announcement(selected.unwrap_or_default().as_ref().into());
    }

    /// Colours and sizes carry over to the next screenshot, from the window where they were chosen last.
    fn remember_styles(&self, styles: Styles) {
        if let Some(app) = app()
            && *self.remembered.borrow() != styles
        {
            let before = self.remembered.replace(styles.clone());
            app.change_settings(|s| s.styles.take_changes(&before, &styles));
        }
    }

    // Pointer

    fn at(&self, x: f32, y: f32) -> Point {
        let scale = self.scale();
        Point::new(x * scale, y * scale)
    }

    fn pointer_at(&self, x: f32, y: f32, shift: bool) -> Pointer {
        let view = self.view.get();
        Pointer { at: view.to_image(self.at(x, y)), shift, unit: self.scale() / view.zoom() }
    }

    fn pointer(&self, step: PointerStep, button: PointerEventButton, x: f32, y: f32, shift: bool) {
        self.hovering.set(Some((x, y)));
        let pointer = self.pointer_at(x, y, shift);
        let at = self.at(x, y);
        let now = self.now();
        match step {
            PointerStep::Down => {
                // Slint only follows one button at a time, so the release of the other one can get lost.
                self.let_go();
                if button == PointerEventButton::Middle || self.space_is_down.get() {
                    self.panning.set(Some(at));
                } else if button == PointerEventButton::Left {
                    self.editor.borrow_mut().pressed(pointer, &MarkText, now);
                }
            }
            PointerStep::Move => {
                if let Some(from) = self.panning.get() {
                    self.pan(at.x - from.x, at.y - from.y);
                    self.panning.set(Some(at));
                } else {
                    self.editor.borrow_mut().moved(pointer, &MarkText);
                }
            }
            PointerStep::Cancel => self.let_go(),
            PointerStep::Up => {
                if self.panning.take().is_none() && button == PointerEventButton::Left {
                    self.editor.borrow_mut().released(pointer, &MarkText, now);
                }
            }
        }
        self.refresh();
        self.follow_typing();
        // A press on the canvas takes the keyboard, also one that only moves the image.
        if matches!(step, PointerStep::Down) && self.ui.get_is_typing() {
            self.ui.invoke_focus_text();
        }
    }

    /// Ends a drag whose release may not arrive. What it drew so far stays.
    fn let_go(&self) {
        self.panning.set(None);
        self.editor.borrow_mut().finish_gesture(&MarkText, self.now());
    }

    /// The first finger turned out to belong to a gesture with more fingers, such as a pinch.
    fn ignore_touch(&self) {
        self.hovering.set(None);
        self.panning.set(None);
        self.editor.borrow_mut().abandon_gesture();
        self.refresh();
    }

    fn pointer_left(&self) {
        self.hovering.set(None);
        self.refresh();
    }

    fn double_clicked(&self, x: f32, y: f32) {
        let pointer = self.pointer_at(x, y, false);
        self.editor.borrow_mut().double_clicked(pointer, &MarkText);
        self.refresh();
        self.follow_typing();
    }

    /// Tells the editor what is under the pointer. The image can move or change under a pointer that stands still.
    fn follow_pointer(&self) {
        let pointer = self.hovering.get().map(|(x, y)| self.pointer_at(x, y, false));
        self.editor.borrow_mut().hovered(pointer);
        if let Some(pointer) = pointer {
            self.show_cursor(pointer);
        }
    }

    fn show_cursor(&self, pointer: Pointer) {
        let cursor = if self.panning.get().is_some() || self.space_is_down.get() {
            Cursor::Grab
        } else {
            self.editor.borrow().cursor(pointer, &MarkText)
        };
        self.ui.set_cursor(match cursor {
            Cursor::Default => EditorCursor::Default,
            Cursor::Cross => EditorCursor::Cross,
            Cursor::Move => EditorCursor::Move,
            Cursor::Text => EditorCursor::Text,
            Cursor::Grab => EditorCursor::Grab,
            Cursor::Resize(edge) => match (edge.x, edge.y) {
                (_, 0) => EditorCursor::ResizeAcross,
                (0, _) => EditorCursor::ResizeDown,
                (x, y) if x == y => EditorCursor::ResizeFalling,
                _ => EditorCursor::ResizeRising,
            },
        });
    }

    fn scrolled(&self, x: f32, y: f32, (dx, dy): (f32, f32), control: bool, shift: bool) {
        if control {
            let (steps, turned) = zoom_steps(self.turned.get(), dy);
            self.turned.set(turned);
            let mut view = self.view.get();
            for _ in 0..steps.abs() {
                view.zoom_step(steps > 0, Some(self.at(x, y)));
            }
            self.view.set(view);
        } else {
            self.turned.set(0.0);
            let scale = self.scale();
            let (dx, dy) = if shift && dx == 0.0 { (dy, 0.0) } else { (dx, dy) };
            self.pan(dx * scale, dy * scale);
        }
        self.hovering.set(Some((x, y)));
        self.refresh();
    }

    fn pan(&self, dx: f32, dy: f32) {
        let mut view = self.view.get();
        view.pan(dx, dy);
        self.view.set(view);
    }

    fn zoom(&self, change: impl FnOnce(&mut View)) {
        let mut view = self.view.get();
        change(&mut view);
        self.view.set(view);
        self.refresh();
    }

    // Keyboard

    fn key(&self, event: &KeyEvent) -> EventResult {
        let is_down = event.state == ElementState::Pressed;
        let Some(shortcut) = keys::pressed(event) else { return EventResult::Propagate };
        if !is_down {
            if shortcut.key == vk::SPACE && self.space_is_down.take() {
                self.follow_pointer();
                return EventResult::PreventDefault;
            }
            return EventResult::Propagate;
        }
        let is_escape = shortcut == Shortcut::plain(vk::ESCAPE);
        if is_escape && event.repeat {
            // Every press steps back one level, so holding the key must not run on and close the window.
            return EventResult::PreventDefault;
        }
        if self.ui.get_asks_to_close() {
            if is_escape {
                self.answered(CloseAnswer::Cancel);
                return EventResult::PreventDefault;
            }
            return EventResult::Propagate;
        }
        let is_typing_text = self.editor.borrow().typing().is_some();
        let is_typing = is_typing_text || self.ui.get_field_has_keys();
        if !is_typing && shortcut == Shortcut::plain(vk::SPACE) && self.ui.get_canvas_has_keys() {
            self.space_is_down.set(true);
            self.follow_pointer();
            return EventResult::PreventDefault;
        }
        let action = app().and_then(|app| app.settings().shortcuts.editor_action(shortcut));
        let selects = self.ui.get_has_selected_text();
        if let Some(action) = action.filter(|a| !is_typing || works_while_typing(*a, shortcut, selects)) {
            // Holding a key down repeats only what people expect to repeat.
            let repeats = matches!(action, Action::Undo | Action::Redo | Action::ZoomIn | Action::ZoomOut);
            if !event.repeat || repeats {
                self.act(action);
            }
            return EventResult::PreventDefault;
        }
        if is_typing || !self.ui.get_canvas_has_keys() {
            // Esc leaves a button that has the keyboard, so that it always leads back to the work.
            if is_escape && !self.ui.get_field_has_keys() && !self.ui.get_text_has_keys() {
                self.focus_work();
                return EventResult::PreventDefault;
            }
            return EventResult::Propagate;
        }
        if self.canvas_key(shortcut, keys::digit(event)) { EventResult::PreventDefault } else { EventResult::Propagate }
    }

    /// Keys with a fixed meaning on the canvas. Returns whether the key has one.
    fn canvas_key(&self, shortcut: Shortcut, digit: Option<u32>) -> bool {
        if shortcut.ctrl || shortcut.alt {
            return false;
        }
        let distance = if shortcut.shift { FAST_NUDGE } else { NUDGE };
        let nudge = |dx: f32, dy: f32| {
            self.change(|e, now| {
                e.nudge(dx * distance, dy * distance, now);
            });
        };
        match shortcut.key {
            vk::LEFT => nudge(-1.0, 0.0),
            vk::RIGHT => nudge(1.0, 0.0),
            vk::UP => nudge(0.0, -1.0),
            vk::DOWN => nudge(0.0, 1.0),
            vk::ESCAPE => self.escape(),
            vk::ENTER => {
                let tool = self.editor.borrow().tool();
                match tool {
                    Tool::Crop => self.change(|e, now| e.apply_crop(&MarkText, now)),
                    Tool::Resize => self.escape(),
                    _ => return false,
                }
            }
            _ => {
                let Some(digit) = digit else { return false };
                self.change(|e, now| {
                    e.type_digit(digit, now);
                });
            }
        }
        true
    }

    fn act(&self, action: Action) {
        match action {
            Action::Tool(tool) => self.choose_tool(tool),
            Action::Undo => self.change(|e, _| e.undo()),
            Action::Redo => self.change(|e, _| e.redo()),
            Action::Copy => self.copy(false),
            Action::CopyAndClose => self.copy(true),
            Action::Save => self.save(),
            Action::SaveAs => self.save_as(),
            Action::Duplicate => self.change(|e, now| e.duplicate(&MarkText, now)),
            Action::Delete => self.change(Editor::delete),
            Action::ZoomIn => self.zoom(|v| v.zoom_step(true, None)),
            Action::ZoomOut => self.zoom(|v| v.zoom_step(false, None)),
            Action::ZoomActual => self.zoom(|v| v.zoom_to(1.0, None)),
            Action::ZoomFit => self.zoom(View::fit),
            Action::Close => self.request_close(),
            Action::Capture | Action::CaptureWindow | Action::CaptureScreen | Action::CaptureAllScreens => {}
        }
    }

    fn button(&self, button: EditorButton) {
        match button {
            EditorButton::Undo => self.act(Action::Undo),
            EditorButton::Redo => self.act(Action::Redo),
            EditorButton::Save => self.act(Action::Save),
            EditorButton::CopyAndClose => self.act(Action::CopyAndClose),
            EditorButton::ZoomIn => self.act(Action::ZoomIn),
            EditorButton::ZoomOut => self.act(Action::ZoomOut),
            EditorButton::ActualSize => self.act(Action::ZoomActual),
            EditorButton::Fit => self.act(Action::ZoomFit),
            EditorButton::ApplyCrop => self.change(|e, now| e.apply_crop(&MarkText, now)),
            EditorButton::LeaveTool => self.escape(),
            EditorButton::Delete => self.act(Action::Delete),
            EditorButton::ShowFile => {
                let shown = self.saved_to.borrow().as_deref().map(folders::reveal);
                if matches!(shown, Some(Err(_))) {
                    self.tell(Message::error("The folder could not be opened."));
                }
            }
        }
        // The button may be gone now, and the keyboard would be gone with it.
        self.focus_work();
    }

    /// Gives the keyboard to the text that is being typed, or else to the canvas.
    fn focus_work(&self) {
        if self.ui.get_is_typing() {
            self.ui.invoke_focus_text();
        } else {
            self.ui.invoke_focus_canvas();
        }
    }

    fn choose_tool(&self, tool: Tool) {
        self.change(|e, now| e.set_tool(tool, &MarkText, now));
        // Arrow keys move through the toolbar, so it keeps the keyboard.
        if self.ui.get_field_has_keys() {
            self.ui.invoke_focus_canvas();
        }
    }

    /// Steps back one level, and closes the window when there is nothing left to step back from.
    fn escape(&self) {
        let escape = self.editor.borrow_mut().escape(self.now());
        self.refresh();
        self.follow_typing();
        self.ui.invoke_focus_canvas();
        if escape == Escape::Close {
            self.request_close();
        }
    }

    // Options

    fn number_typed(&self, text: &str) {
        if let Some(number) = text.trim().parse::<u32>().ok().filter(|n| *n <= MAX_START) {
            self.change(|e, now| e.type_number(number, now));
        }
    }

    fn length_typed(&self, text: &str, resize: impl FnOnce(&mut Editor, u32, Duration)) {
        if let Some(length) = text.trim().parse::<u32>().ok().filter(|n| (1..=MOST_PIXELS).contains(n)) {
            self.change(|e, now| resize(e, length, now));
        }
    }

    fn resize_to_percentage(&self, percentage: u32) {
        self.change(|e, now| {
            let width = e.document().crop.width() as u32;
            e.resize_to_width((width * percentage).div_ceil(100).max(1), now);
        });
    }

    fn resize_to_screen_size(&self) {
        self.change(|e, now| {
            if let Some(width) = e.width_on_screen() {
                e.resize_to_width(width, now);
            }
        });
    }

    // Text

    /// Gives the keyboard to the text when typing starts, and takes it back when it ends.
    fn follow_typing(&self) {
        let text = self.editor.borrow().typing().and_then(text_of).map(str::to_owned);
        match (text, self.ui.get_is_typing()) {
            (Some(text), false) => {
                self.ui.set_is_typing(true);
                let end = text.len();
                self.ui.invoke_start_typing(text.into(), end as i32);
                self.blink.restart();
                self.text_changed();
            }
            (None, true) => {
                self.ui.set_is_typing(false);
                self.blink.stop();
                self.ui.invoke_focus_canvas();
            }
            _ => {}
        }
    }

    /// Takes over what is in the text box, including characters that an input method has not finished yet.
    fn text_changed(&self) {
        if self.editor.borrow().typing().is_none() {
            return;
        }
        let ui = &self.ui;
        let typed = ui.get_typed_text();
        // Text from other programs can end its lines with two characters.
        let mut text = typed.replace('\r', "");
        let offset = |at: i32| at as usize - typed.bytes().take(at as usize).filter(|b| *b == b'\r').count();
        let (mut at, mut anchor) = (offset(ui.get_typed_cursor()), offset(ui.get_typed_anchor()));
        let unfinished = ui.get_typed_preedit();
        if !unfinished.is_empty() && text.is_char_boundary(at) {
            text.insert_str(at, &unfinished);
            at += unfinished.len();
            anchor = at;
        }
        self.caret.set(Caret { at, anchor, visible: true });
        self.blink.restart();
        self.editor.borrow_mut().set_text(&text, &MarkText);
        self.refresh();
    }

    fn blink(&self) {
        let caret = self.caret.get();
        self.caret.set(Caret { visible: !caret.visible, ..caret });
        self.refresh();
    }

    /// Puts the invisible text box over the text, so that clicks and input methods find it.
    fn place_text_box(&self, editor: &Editor, view: &View) {
        let Some(mark) = editor.typing() else { return };
        let doc = editor.view();
        let Some(area) = mark.text_box(doc.scale, &MarkText) else { return };
        let font = mark.size.font() * doc.scale;
        let padding = font * TEXT_PADDING_RATIO;
        let inner = Rect {
            left: area.left + padding,
            top: area.top + padding,
            right: area.right - padding,
            bottom: area.bottom - padding,
        };
        let (on_canvas, scale) = (view.rect_to_canvas(&inner), self.scale());
        self.ui.set_text_x(on_canvas.left / scale);
        self.ui.set_text_y(on_canvas.top / scale);
        self.ui.set_text_width(on_canvas.width() / scale);
        self.ui.set_text_height(on_canvas.height() / scale);
        self.ui.set_text_font(font * view.zoom() / scale);
    }

    // Results

    /// The finished image with its scale, as Copy and Save use it.
    fn finished_image(&self) -> Option<(Bitmap, f32)> {
        let app = app()?;
        self.editor.borrow_mut().finish(&MarkText, self.now());
        self.refresh();
        self.follow_typing();
        let editor = self.editor.borrow();
        let doc = editor.document();
        let drawn = app.draw(|r| r.export(doc));
        // A smaller image covers less of a screen, unless it counts as less dense too.
        let scale = doc.scale * doc.output_size().0 as f32 / doc.crop.width().max(1) as f32;
        match drawn {
            Ok(image) => Some((image, scale)),
            Err(error) => {
                tracing::error!(%error, "cannot draw the finished image");
                drop(editor);
                self.tell(Message::error("The image could not be drawn."));
                app.keep_running();
                None
            }
        }
    }

    fn copy(&self, then_close: bool) {
        let (Some(app), Some((image, scale))) = (app(), self.finished_image()) else { return };
        let (job, owner, capture) = (self.begin_job(), app.clipboard_owner(), self.capture.picture.clone());
        if then_close {
            self.leave();
        }
        app.copy_in_background(
            move || clipboard::copy(owner, &capture, &image, &png::encode(&image, scale), scale),
            move |app, copied| job.end(app, &Outcome { copied: Some(copied), saved: None }),
        );
    }

    pub fn save(&self) {
        let Some(app) = app() else { return };
        let folder = app.screenshots_folder();
        self.write(move |file, png| file.save(&folder, png));
    }

    fn save_as(&self) {
        let Some(app) = app() else { return };
        let id = self.id;
        let suggested = self.capture.file.path().unwrap_or_else(|| app.new_file());
        dialogs::save_as(windowing::handle(self.ui.window()), suggested, move |app, chosen| {
            let Some(window) = app.editor(id) else { return };
            match chosen {
                Ok(Some(path)) => window.write(move |file, png| file.save_as(path, png)),
                Ok(None) => {}
                Err(_) => window.tell(Message::error(dialogs::FAILED)),
            }
        });
    }

    /// Writes the file, and then puts the same picture on the clipboard if an older version of it is still there.
    /// Otherwise a paste would show what the marks hide.
    fn write(&self, write: impl FnOnce(&SavedFile, &[u8]) -> std::io::Result<PathBuf> + Send + 'static) {
        let (Some(app), Some((image, scale))) = (app(), self.finished_image()) else { return };
        let (job, owner, capture) = (self.begin_job(), app.clipboard_owner(), self.capture.clone());
        app.save_in_background(
            move || {
                let png = png::encode(&image, scale);
                let saved = write(&capture.file, &png).map_err(|e| reason(&e));
                (saved, move || clipboard::update(owner, &capture.picture, &image, &png, scale))
            },
            move |app, (saved, update)| {
                // A copy or save that started later takes care of the clipboard itself.
                if saved.is_ok() && job.is_last(app) && app.settings().after_capture.copy {
                    app.copy_in_background(update, move |app, copied| {
                        job.end(app, &Outcome { copied, saved: Some(saved) });
                    });
                } else {
                    job.end(app, &Outcome { copied: None, saved: Some(saved) });
                }
            },
        );
    }

    /// Tells how copying and saving the new capture went. That came before every job of this window.
    pub fn delivered(&self, outcome: &Outcome) {
        // A job that started in the meantime decides by itself whether the picture is safe.
        if outcome.went_nowhere() && self.started_jobs.get() == 0 {
            self.failed.set(Some(0));
        }
        self.tell(outcome.message());
    }

    /// Counts the marks as saved from now on. `failed_to` takes that back.
    fn begin_job(&self) -> Job {
        self.editor.borrow_mut().mark_saved();
        self.running_jobs.set(self.running_jobs.get() + 1);
        self.started_jobs.set(self.started_jobs.get() + 1);
        Job { editor: self.id, number: self.started_jobs.get() }
    }

    fn job_ended(&self, number: u32, outcome: &Outcome) {
        self.running_jobs.set(self.running_jobs.get() - 1);
        let message = outcome.message();
        if outcome.went_nowhere() {
            self.failed_to(message);
        } else if self.failed.get().is_none_or(|last| number > last) {
            self.failed.set(None);
            // Nobody sees the bottom bar of a hidden window, and the clipboard may still show what the marks hide.
            if message.is_error
                && self.is_leaving.get()
                && let Some(app) = app()
            {
                app.complain(&message.text);
            }
            self.tell(message);
        }
        // Otherwise another one failed in the meantime, and its message matters more.
        if self.is_leaving.get() && self.running_jobs.get() == 0 {
            self.close();
        }
    }

    fn failed_to(&self, message: Message) {
        self.failed.set(Some(self.started_jobs.get()));
        self.tell(message);
        if self.is_leaving.take() {
            let _ = self.ui.show();
            self.bring_to_front();
            self.focus_work();
            if let Some(app) = app() {
                app.keep_running();
            }
        }
    }

    /// Shows a message in the bottom bar for a few seconds.
    pub fn tell(&self, message: Message) {
        self.ui.invoke_tell(message.text.into(), message.is_error, message.file.is_some());
        if message.file.is_some() {
            self.saved_to.replace(message.file);
        }
    }

    // Closing

    /// Closes the window, or asks first when the picture would be lost.
    pub fn request_close(&self) {
        if self.is_leaving.get() {
            return;
        }
        if self.is_safe() {
            self.leave();
        } else {
            self.bring_to_front();
            self.ui.invoke_ask_to_close();
        }
    }

    /// Whether the picture is copied or saved with its marks, or is about to be.
    pub fn is_safe(&self) -> bool {
        self.editor.borrow().is_saved() && self.failed.get().is_none()
    }

    /// Hides the window at once, and closes it when nothing is being copied or saved. It comes back if that fails.
    fn leave(&self) {
        if self.running_jobs.get() == 0 {
            return self.close();
        }
        self.is_leaving.set(true);
        let _ = self.ui.hide();
    }

    pub fn is_leaving(&self) -> bool {
        self.is_leaving.get()
    }

    /// Whether the window can close right now without losing the picture.
    pub fn can_close(&self) -> bool {
        self.is_safe() && self.running_jobs.get() == 0
    }

    fn answered(&self, answer: CloseAnswer) {
        self.ui.set_asks_to_close(false);
        match answer {
            CloseAnswer::CopyAndClose => self.copy(true),
            CloseAnswer::Discard => self.close(),
            CloseAnswer::Cancel => {
                self.focus_work();
                if let Some(app) = app() {
                    app.keep_running();
                }
            }
        }
    }

    fn close(&self) {
        let _ = self.ui.hide();
        self.blink.stop();
        let id = self.id;
        // Slint is still using the window while it handles the click or key that closes it.
        later(move || {
            if let Some(app) = app() {
                app.forget_editor(id);
            }
        });
    }

    pub fn bring_to_front(&self) {
        windowing::bring_to_front(self.ui.window());
    }
}

/// A copy or save that runs on another thread.
struct Job {
    editor: u64,
    number: u32,
}

impl Job {
    /// Whether no other one of the same window has started since.
    fn is_last(&self, app: &App) -> bool {
        app.editor(self.editor).is_some_and(|window| window.started_jobs.get() == self.number)
    }

    fn end(self, app: &App, outcome: &Outcome) {
        match app.editor(self.editor) {
            Some(window) => window.job_ended(self.number, outcome),
            None if outcome.went_nowhere() => app.complain(&outcome.message().text),
            None => {}
        }
    }
}

/// Tells a touch with one finger, which works like a mouse, from one with more.
///
/// Slint turns the second finger into a release, and the last one into another press. Either can go to another part of
/// the window than the canvas, so the fingers are counted where they arrive.
#[derive(Debug, Default)]
struct Fingers {
    down: u32,
    /// Whether another finger joined the first one. It stays until the next touch, or until the mouse takes over.
    several: bool,
}

impl Fingers {
    /// Takes in what a finger does, before Slint turns it into events of the pointer.
    fn touched(&mut self, phase: TouchPhase) {
        match phase {
            TouchPhase::Started => {
                self.down += 1;
                self.several = self.down > 1;
            }
            TouchPhase::Moved => {}
            TouchPhase::Ended | TouchPhase::Cancelled => self.down = self.down.saturating_sub(1),
        }
    }

    /// Whether an event of the pointer belongs to a touch with several fingers.
    fn are_several(&mut self, finger: i32) -> bool {
        // The mouse has the number 0. It starts afresh, because the end of a touch that Windows takes away is not
        // reported.
        if finger == 0 {
            *self = Self::default();
        }
        self.several
    }
}

/// The zoom steps for a turn of the wheel by `dy` after `turned`, and what is left of it.
///
/// Touchpads and fine wheels report many small turns, which only make a step together.
fn zoom_steps(turned: f32, dy: f32) -> (i32, f32) {
    let turned = if turned * dy < 0.0 { dy } else { turned + dy };
    ((turned / NOTCH) as i32, turned % NOTCH)
}

/// Which commands keep working while a text or a field has the keyboard. `selects` is true while some is selected.
fn works_while_typing(action: Action, shortcut: Shortcut, selects: bool) -> bool {
    let is_command = matches!(
        action,
        Action::Copy
            | Action::CopyAndClose
            | Action::Save
            | Action::SaveAs
            | Action::ZoomIn
            | Action::ZoomOut
            | Action::ZoomActual
            | Action::ZoomFit
            | Action::Close
    );
    // Both together are AltGr, which types characters. With Ctrl, these letters belong to the text itself, but without
    // a selection there is no text to copy.
    let types = shortcut.ctrl == shortcut.alt;
    let edits = shortcut.ctrl
        && match shortcut.key {
            0x43 => selects,
            key => matches!(key, 0x41 | 0x56 | 0x58 | 0x59 | 0x5A),
        };
    is_command && !types && !edits
}

fn text_of(mark: &Mark) -> Option<&str> {
    match &mark.shape {
        Shape::Text { text, .. } | Shape::Bubble { text, .. } => Some(text),
        _ => None,
    }
}

/// A line in the options strip about what cannot be seen otherwise.
fn hint(editor: &Editor) -> &'static str {
    if editor.typing().is_some() {
        return "Enter finishes, Shift + Enter starts a new line";
    }
    match editor.tool() {
        Tool::Select if editor.options().color.is_none() && editor.describe_selection().is_none() => {
            "Click a mark to move or change it"
        }
        Tool::Obfuscate => "Drag over what nobody should read",
        _ => "",
    }
}

fn index_of<T: PartialEq>(all: &[T], one: &T) -> i32 {
    all.iter().position(|other| other == one).unwrap_or_default() as i32
}

fn texts(list: impl Iterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(list.map(SharedString::from).collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn ctrl(key: char) -> Shortcut {
        Shortcut::ctrl(key as u16)
    }

    #[test]
    fn a_touch_with_several_fingers_does_not_draw() {
        use TouchPhase::{Ended, Moved, Started};
        // What a finger does, the fingers of the events that the canvas gets for it, and whether these may draw.
        let steps: [(TouchPhase, &[i32], bool); 18] = [
            (Started, &[1], true),
            (Ended, &[1, 1], true),
            // A second finger is released. The one that stays presses again, also between two pinches.
            (Started, &[1], true),
            (Started, &[2, 2], false),
            (Ended, &[2], false),
            (Started, &[1, 1], false),
            (Ended, &[2], false),
            (Ended, &[2, 2], false),
            (Started, &[1], true),
            (Ended, &[1, 1], true),
            // The second finger is on the toolbar, which gets the events that follow.
            (Started, &[1], true),
            (Started, &[2, 2], false),
            (Ended, &[], true),
            (Ended, &[], true),
            // Windows takes this touch away, and the mouse works anyway.
            (Started, &[1], true),
            (Started, &[2, 2], false),
            (Moved, &[0, 0], true),
            (Started, &[1], true),
        ];
        let mut fingers = Fingers::default();
        for (step, (phase, events, draws)) in steps.into_iter().enumerate() {
            fingers.touched(phase);
            for finger in events {
                assert_eq!(!fingers.are_several(*finger), draws, "step {step}");
            }
        }
    }

    #[test]
    fn small_turns_of_the_wheel_add_up_to_one_zoom_step() {
        assert_eq!(zoom_steps(0.0, NOTCH), (1, 0.0));
        assert_eq!(zoom_steps(0.0, -2.5 * NOTCH), (-2, -0.5 * NOTCH));
        let mut turned = 0.0;
        let mut turn = |dy: f32| {
            let steps;
            (steps, turned) = zoom_steps(turned, dy);
            steps
        };
        let steps: Vec<i32> = (0..40).map(|_| turn(1.5)).collect();
        assert_eq!((steps[..39].iter().sum::<i32>(), steps[39]), (0, 1));
        // What is left of a turn does not hold up the next one the other way.
        assert_eq!((turn(59.0), turn(-60.0)), (0, -1));
    }

    #[test]
    fn the_hint_tells_how_to_end_a_text() {
        let image = Bitmap::new(200, 100, vec![255; 200 * 100 * 4]).unwrap();
        let mut editor = Editor::new(Document::new(Arc::new(image), 1.0), Styles::default());
        let pointer = Pointer { at: Point::new(50.0, 50.0), shift: false, unit: 1.0 };
        editor.set_tool(Tool::Text, &MarkText, Duration::ZERO);
        assert_eq!(hint(&editor), "");
        editor.pressed(pointer, &MarkText, Duration::ZERO);
        editor.released(pointer, &MarkText, Duration::ZERO);
        editor.set_text("Text", &MarkText);
        assert!(hint(&editor).starts_with("Enter finishes"));
        // A double click with the Select tool opens the text again.
        editor.set_tool(Tool::Select, &MarkText, Duration::ZERO);
        assert!(!hint(&editor).starts_with("Enter finishes"));
        editor.double_clicked(pointer, &MarkText);
        assert!(hint(&editor).starts_with("Enter finishes"));
    }

    #[test]
    fn saving_works_while_typing_but_letters_stay_letters() {
        for selects in [false, true] {
            assert!(works_while_typing(Action::Save, ctrl('S'), selects));
            assert!(works_while_typing(Action::CopyAndClose, Shortcut::ctrl(vk::ENTER), selects));
            assert!(!works_while_typing(Action::Undo, ctrl('Z'), selects));
            assert!(!works_while_typing(Action::Tool(Tool::Arrow), Shortcut::plain(u16::from(b'A')), selects));
            assert!(!works_while_typing(Action::Copy, Shortcut::plain(u16::from(b'K')), selects));
            let alt_gr = Shortcut { alt: true, ..ctrl('E') };
            assert!(!works_while_typing(Action::ZoomFit, alt_gr, selects));
        }
    }

    #[test]
    fn the_copy_key_copies_the_picture_unless_text_is_selected() {
        assert!(works_while_typing(Action::Copy, ctrl('C'), false));
        assert!(!works_while_typing(Action::Copy, ctrl('C'), true));
    }
}
