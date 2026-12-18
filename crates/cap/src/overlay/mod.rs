//! The frozen screen on which the person picks what to capture: one window per monitor.
//!
//! These are plain Windows windows, because they have to cover monitors with different scales exactly.

mod paint;
mod scene;

use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use cap_core::{
    geometry::{Monitor, PxPoint, PxRect},
    picker::{Choice, Key, Picker, Reply},
    shortcut::{Shortcut, vk},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::{
            Direct2D::ID2D1Bitmap1,
            Gdi::{InvalidateRect, ValidateRect},
        },
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::{
            Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, SetFocus, UnregisterHotKey, VK_SHIFT},
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, GetForegroundWindow, GetMessagePos,
                GetWindowThreadProcessId, IDC_CROSS, IsWindow, LoadCursorW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE,
                SetCursorPos, SetForegroundWindow, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_CLOSE, WM_DISPLAYCHANGE,
                WM_DPICHANGED, WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
                WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
    core::{Result, w},
};
use windows_canvas::{SwapChain, device_lost_error};

use crate::{
    capture::Frozen,
    hotkeys,
    render::{Renderer, upload_opaque},
    windowing,
};
use paint::Tag;
use scene::{Scene, hint_area, scene};

/// Windows may shuffle the focus for a moment when the overlay appears.
const SETTLING: Duration = Duration::from_millis(400);
/// Ids of the shortcuts that stand in for the keyboard while another window has the focus.
const ESCAPE_ID: i32 = 0x100;
const ENTER_ID: i32 = 0x101;

/// Receives what was chosen, or `None` when the person cancelled.
type Done = Box<dyn FnOnce(Option<(Frozen, Choice)>)>;

struct Pane {
    monitor: Monitor,
    /// How much larger the person wants text.
    text: f32,
    chain: SwapChain,
    image: ID2D1Bitmap1,
    hint: (Tag, PxRect),
    painted: Option<Scene>,
    /// Comes last, because the swap chain has to go before its window.
    window: Window,
}

/// A window that closes when it is dropped. Dropping it calls `procedure`, so nothing may be borrowed then.
struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

struct Session {
    picker: Picker,
    frozen: Frozen,
    panes: Vec<Pane>,
    opened: Instant,
    /// Gets the focus back, unless an editor takes it.
    before: HWND,
    opens_editor: bool,
    done: Done,
}

thread_local!(static OPEN: RefCell<Option<Session>> = const { RefCell::new(None) });

pub fn is_open() -> bool {
    OPEN.with(|open| open.try_borrow().map_or(true, |s| s.is_some()))
}

/// Shows the overlay. `hint` explains it in one line, and `opens_editor` tells what follows a capture.
pub fn open(
    renderer: &Renderer,
    frozen: Frozen,
    hint: &str,
    opens_editor: bool,
    done: impl FnOnce(Option<(Frozen, Choice)>) + 'static,
) -> windows_canvas::Result<()> {
    // SAFETY: a plain query.
    let before = unsafe { GetForegroundWindow() };
    let picker = Picker::new(frozen.desktop.clone(), frozen.windows.clone(), frozen.focused, frozen.pointer);
    let text = windowing::text_size() / windowing::TEXT;
    let mut panes = Vec::new();
    for (index, monitor) in frozen.desktop.monitors().iter().enumerate() {
        let mut pane = Pane::new(renderer, *monitor, frozen.shots[index].pixels(), hint, text)?;
        let first = scene(&picker, index, &pane.hint.1);
        pane.paint(first)?;
        panes.push(pane);
    }
    let windows: Vec<HWND> = panes.iter().map(|p| p.window.0).collect();
    let main = windows[picker.desktop().monitor_at(picker.pointer())];
    let session = Session { picker, frozen, panes, opened: Instant::now(), before, opens_editor, done: Box::new(done) };
    OPEN.set(Some(session));
    // SAFETY: the windows belong to this thread. Showing them runs `procedure`, so nothing may be borrowed here.
    unsafe {
        for window in &windows {
            let _ = ShowWindow(*window, SW_SHOWNOACTIVATE);
        }
        let _ = SetForegroundWindow(main);
        let _ = SetFocus(Some(main));
        // Windows can refuse the focus, and another window can take it. The keys reach the overlay all the same.
        for (id, key) in [(ESCAPE_ID, vk::ESCAPE), (ENTER_ID, vk::ENTER)] {
            let _ = hotkeys::register(main, id, &Shortcut::plain(key));
        }
    }
    Ok(())
}

/// The capture shortcut was pressed while the overlay is open.
pub fn shortcut_again() {
    let reply = with_session(|s| s.picker.shortcut_again());
    act(reply.unwrap_or(Reply::Nothing));
}

/// Closes the overlay without a capture.
pub fn cancel() {
    finish(None);
}

fn with_session<T>(f: impl FnOnce(&mut Session) -> T) -> Option<T> {
    // Busy while Windows sends a message from inside a call that the session makes.
    OPEN.with(|open| open.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

fn act(reply: Reply) {
    match reply {
        Reply::Nothing => {}
        Reply::Redraw => {
            let stale = with_session(|s| {
                let picker = &s.picker;
                let changed = |(i, p): &(usize, &Pane)| p.painted.as_ref() != Some(&scene(picker, *i, &p.hint.1));
                s.panes.iter().enumerate().filter(changed).map(|(_, p)| p.window.0).collect::<Vec<_>>()
            });
            for window in stale.into_iter().flatten() {
                // SAFETY: the window belongs to this thread. Windows sends the paint message once the queue is empty.
                let _ = unsafe { InvalidateRect(Some(window), None, false) };
            }
        }
        Reply::MovePointer(to) => {
            // SAFETY: a plain call.
            let _ = unsafe { SetCursorPos(to.x, to.y) };
            act(Reply::Redraw);
        }
        Reply::Capture(choice) => finish(Some(choice)),
        Reply::Cancel => finish(None),
    }
}

fn finish(choice: Option<Choice>) {
    let Some(session) = OPEN.with(|open| open.try_borrow_mut().ok().and_then(|mut s| s.take())) else { return };
    let Session { panes, before, opens_editor, frozen, done, .. } = session;
    let windows: Vec<HWND> = panes.iter().map(|p| p.window.0).collect();
    // SAFETY: the windows belong to this thread, and nothing is borrowed while Windows calls `procedure`.
    unsafe {
        for (window, id) in windows.iter().flat_map(|w| [(*w, ESCAPE_ID), (*w, ENTER_ID)]) {
            let _ = UnregisterHotKey(Some(window), id);
        }
        let _ = ReleaseCapture();
        // A window that took the focus in the meantime keeps it.
        let has_focus = windows.contains(&GetForegroundWindow());
        if has_focus && !(opens_editor && choice.is_some()) && IsWindow(Some(before)).as_bool() {
            let _ = SetForegroundWindow(before);
        }
        for window in &windows {
            let _ = ShowWindow(*window, SW_HIDE);
        }
    }
    drop(panes);
    done(choice.map(|choice| (frozen, choice)));
}

impl Pane {
    fn new(
        renderer: &Renderer,
        monitor: Monitor,
        pixels: &[u8],
        hint: &str,
        text: f32,
    ) -> windows_canvas::Result<Self> {
        let bounds = monitor.bounds;
        let (width, height) = (bounds.width() as u32, bounds.height() as u32);
        let window = Window(create_window(&bounds)?);
        // SAFETY: the window outlives the swap chain, as the order of the fields says.
        let mut chain = unsafe { renderer.device().create_swap_chain_for_hwnd(window.0.0, width, height)? };
        let image = upload_opaque(&chain.begin_draw()?, pixels, width, height)?;
        let tag = Tag::hint(hint, monitor.scale * text, bounds.width() * 9 / 10);
        let place = hint_area(tag.size, &bounds, monitor.scale);
        Ok(Self { monitor, text, chain, image, hint: (tag, place), painted: None, window })
    }

    fn paint(&mut self, scene: Scene) -> windows_canvas::Result<()> {
        if self.painted.as_ref() == Some(&scene) {
            return Ok(());
        }
        let session = self.chain.begin_draw()?;
        let Monitor { bounds, scale } = self.monitor;
        paint::paint(&session, &scene, &self.image, &bounds, scale, self.text, &self.hint)?;
        drop(session);
        if !self.chain.present()? {
            return Err(device_lost_error());
        }
        self.painted = Some(scene);
        Ok(())
    }
}

fn create_window(bounds: &PxRect) -> Result<HWND> {
    let class = w!("CapScreenshot.Overlay");
    // SAFETY: the class name and the procedure live as long as the program. Registering twice fails harmlessly.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_CROSS)?,
            lpszClassName: class,
            ..Default::default()
        });
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            w!("Cap - choose what to capture"),
            WS_POPUP,
            bounds.left,
            bounds.top,
            bounds.width(),
            bounds.height(),
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
}

/// The position in a mouse message, on the desktop. It can lie outside the window while a button is held.
fn position(window: HWND, lparam: LPARAM) -> PxPoint {
    let (x, y) = ((lparam.0 & 0xFFFF) as i16, ((lparam.0 >> 16) & 0xFFFF) as i16);
    let origin = with_session(|s| s.panes.iter().find(|p| p.window.0 == window).map(|p| p.monitor.bounds)).flatten();
    let origin = origin.unwrap_or_default();
    PxPoint::new(origin.left + i32::from(x), origin.top + i32::from(y))
}

fn key(virtual_key: u16, down: bool) -> Option<Key> {
    // SAFETY: a plain query.
    let step = if unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0 { 10 } else { 1 };
    Some(match (virtual_key, down) {
        (vk::SPACE, _) => Key::Space { down },
        (vk::ESCAPE, true) => Key::Escape,
        (vk::ENTER, true) => Key::Enter,
        (vk::LEFT, true) => Key::Arrow { dx: -step, dy: 0 },
        (vk::RIGHT, true) => Key::Arrow { dx: step, dy: 0 },
        (vk::UP, true) => Key::Arrow { dx: 0, dy: -step },
        (vk::DOWN, true) => Key::Arrow { dx: 0, dy: step },
        _ => return None,
    })
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let press = |virtual_key: u16, down: bool| {
        if virtual_key == vk::SPACE {
            // From here on the pointer moves the area instead of its corner, or the other way round, so the
            // movement up to this key press has to count first.
            // SAFETY: a plain query.
            let at = unsafe { GetMessagePos() };
            let at = PxPoint::new(i32::from(at as i16), i32::from((at >> 16) as i16));
            act(with_session(|s| s.picker.pointer_moved(at)).unwrap_or(Reply::Nothing));
        }
        let reply = key(virtual_key, down).and_then(|k| with_session(|s| s.picker.key(k)));
        act(reply.unwrap_or(Reply::Nothing));
    };
    match message {
        WM_MOUSEMOVE => {
            let at = position(window, lparam);
            act(with_session(|s| s.picker.pointer_moved(at)).unwrap_or(Reply::Nothing));
        }
        WM_LBUTTONDOWN => {
            // SAFETY: the window belongs to this thread. It keeps receiving the pointer on other monitors.
            unsafe { SetCapture(window) };
            let at = position(window, lparam);
            act(with_session(|s| s.picker.pressed(at)).unwrap_or(Reply::Nothing));
        }
        WM_LBUTTONUP => {
            let at = position(window, lparam);
            act(with_session(|s| s.picker.released(at)).unwrap_or(Reply::Nothing));
        }
        // On release, because the window underneath would otherwise get the release and open its menu.
        WM_RBUTTONUP | WM_CLOSE | WM_DISPLAYCHANGE | WM_DPICHANGED => cancel(),
        WM_KEYDOWN => press(wparam.0 as u16, true),
        WM_KEYUP => press(wparam.0 as u16, false),
        WM_HOTKEY => press(if wparam.0 as i32 == ESCAPE_ID { vk::ESCAPE } else { vk::ENTER }, true),
        WM_ACTIVATE if wparam.0 as u32 & 0xFFFF == WA_INACTIVE => {
            let next = HWND(lparam.0 as *mut _);
            // Another pane, or the editor of the capture before, which can still be opening. Neither means that the
            // person went to another program.
            // SAFETY: plain queries. Without a window, the first one returns 0.
            let is_own = unsafe { GetWindowThreadProcessId(next, None) == GetCurrentThreadId() };
            let left = |s: &mut Session| {
                let left = s.opened.elapsed() > SETTLING && !is_own;
                if left {
                    // The next window keeps the focus. Windows may only give it after this message.
                    s.before = HWND::default();
                }
                left
            };
            if with_session(left).unwrap_or(false) {
                cancel();
            }
        }
        WM_PAINT => {
            // SAFETY: the window belongs to this thread.
            let _ = unsafe { ValidateRect(Some(window), None) };
            let painted = with_session(|s| {
                let Some(index) = s.panes.iter().position(|p| p.window.0 == window) else { return Ok(()) };
                let next = scene(&s.picker, index, &s.panes[index].hint.1);
                s.panes[index].paint(next)
            });
            if let Some(Err(error)) = painted {
                tracing::error!(%error, "cannot paint the overlay");
                cancel();
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        // SAFETY: the arguments are passed on unchanged.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}
