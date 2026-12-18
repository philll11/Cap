//! The hands and eyes of a person: keys, pointer, windows, clipboard and screen.

use std::{
    fs,
    ops::RangeInclusive,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicI32, Ordering},
        mpsc,
    },
    thread::{self, sleep},
    time::{Duration, Instant},
};

use cap::{capture, png};
use cap_core::document::Bitmap;
use windows::{
    Win32::{
        Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CDS_FULLSCREEN, CDS_TYPE, ChangeDisplaySettingsW,
            ClientToScreen, DEVMODEW, DIB_RGB_COLORS, DISP_CHANGE_SUCCESSFUL, DM_PELSHEIGHT, DM_PELSWIDTH, EndPaint,
            PAINTSTRUCT, SetDIBitsToDevice,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
                RegisterClipboardFormatW,
            },
            LibraryLoader::GetModuleHandleW,
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Threading::{GR_GDIOBJECTS, GR_USEROBJECTS, GetGuiResources, GetProcessHandleCount},
        },
        UI::{
            Accessibility::{CUIAutomation, IUIAutomation, IUIAutomationElement, TreeScope_Descendants},
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
                KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN,
                MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL,
                MOUSEINPUT, MapVirtualKeyW, RegisterHotKey, SendInput, UnregisterHotKey, VIRTUAL_KEY,
            },
            WindowsAndMessaging::{
                CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, FindWindowW,
                GetClassNameW, GetClientRect, GetForegroundWindow, GetMessageW, GetWindowTextW,
                GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsWindowVisible, MSG, PostMessageW,
                PostQuitMessage, RegisterClassW, SWP_NOMOVE, SWP_NOSIZE, SendMessageW, SetCursorPos, SetWindowPos,
                WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WM_ENDSESSION, WM_LBUTTONUP, WM_PAINT,
                WM_QUERYENDSESSION, WM_SETTEXT, WNDCLASSW, WS_OVERLAPPEDWINDOW, WS_VISIBLE, WindowFromPoint,
            },
        },
    },
    core::{BOOL, HSTRING, w},
};

pub const TAB: u16 = 0x09;
pub const ENTER: u16 = 0x0D;
pub const SHIFT: u16 = 0x10;
pub const ESC: u16 = 0x1B;
pub const RIGHT: u16 = 0x27;
pub const CTRL: u16 = 0x11;
pub const ALT: u16 = 0x12;
/// Hardly any keyboard has this key, so no other program uses it.
pub const F20: u16 = 0x83;

/// Settings that only copy, so that no editor opens.
pub const COPY_ONLY: &str = "[after-capture]\nopen-editor = false\ncopy = true\nsave = false";

/// How long a person would wait before saying that nothing happens.
const PATIENCE: Duration = Duration::from_secs(10);

/// Waits until `look` finds something.
pub fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(started.elapsed() < PATIENCE, "waited in vain: {what}");
        sleep(Duration::from_millis(10));
    }
}

/// Gives the desktop to one test at a time.
pub fn desktop() -> MutexGuard<'static, ()> {
    static DESKTOP: Mutex<()> = Mutex::new(());
    // A test that failed leaves the desktop as usable as one that passed.
    let turn = DESKTOP.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: plain calls. The first one fails from the second test on, when it is already done.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    turn
}

// Keys and pointer

fn send(inputs: &[INPUT]) {
    // SAFETY: the inputs are complete.
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    assert_eq!(sent as usize, inputs.len(), "Windows refused the input");
    sleep(Duration::from_millis(5));
}

fn key(code: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    // Print Screen, Page Up to Down, and Delete.
    let extended = matches!(code, 0x21..=0x28 | 0x2C..=0x2E);
    let flags = if extended { flags | KEYEVENTF_EXTENDEDKEY } else { flags };
    // SAFETY: a plain query.
    let scan = unsafe { MapVirtualKeyW(u32::from(code), MAPVK_VK_TO_VSC) } as u16;
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(code), wScan: scan, dwFlags: flags, ..Default::default() },
        },
    }
}

/// Presses the keys in order, and lets them go in reverse order.
pub fn press(keys: &[u16]) {
    for code in keys {
        send(&[key(*code, KEYBD_EVENT_FLAGS::default())]);
    }
    for code in keys.iter().rev() {
        send(&[key(*code, KEYEVENTF_KEYUP)]);
    }
}

pub fn type_text(text: &str) {
    for unit in text.encode_utf16() {
        for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
            let ki = KEYBDINPUT { wScan: unit, dwFlags: flags, ..Default::default() };
            send(&[INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }]);
        }
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS) {
    let mi = MOUSEINPUT { dwFlags: flags, ..Default::default() };
    send(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }]);
}

pub type Point = (i32, i32);

pub fn point_at((x, y): Point) {
    // Windows accelerates relative moves. A move by nothing turns the new place into a real event.
    // SAFETY: a plain call.
    unsafe { SetCursorPos(x, y).expect("move the pointer") };
    mouse(MOUSEEVENTF_MOVE);
}

pub fn click(at: Point) {
    point_at(at);
    mouse(MOUSEEVENTF_LEFTDOWN);
    mouse(MOUSEEVENTF_LEFTUP);
}

/// Presses the left button where the pointer is.
pub fn hold() {
    mouse(MOUSEEVENTF_LEFTDOWN);
}

pub fn let_go() {
    mouse(MOUSEEVENTF_LEFTUP);
}

pub fn right_click() {
    mouse(MOUSEEVENTF_RIGHTDOWN);
    mouse(MOUSEEVENTF_RIGHTUP);
}

/// Turns the wheel `times` times while Ctrl is held. One notch of a mouse wheel is 120.
pub fn turn_wheel_with_ctrl(amount: i32, times: usize) {
    send(&[key(CTRL, KEYBD_EVENT_FLAGS::default())]);
    for _ in 0..times {
        let mi = MOUSEINPUT { dwFlags: MOUSEEVENTF_WHEEL, mouseData: amount as u32, ..Default::default() };
        send(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }]);
    }
    send(&[key(CTRL, KEYEVENTF_KEYUP)]);
}

pub fn drag(from: Point, to: Point) {
    const STEPS: i32 = 8;
    point_at(from);
    mouse(MOUSEEVENTF_LEFTDOWN);
    for step in 1..=STEPS {
        point_at((from.0 + (to.0 - from.0) * step / STEPS, from.1 + (to.1 - from.1) * step / STEPS));
    }
    mouse(MOUSEEVENTF_LEFTUP);
}

// Windows

#[derive(Clone, Debug)]
pub struct Found {
    pub handle: HWND,
    pub title: String,
    pub class: String,
}

impl Found {
    /// The middle of the part inside the borders.
    pub fn middle(&self) -> Point {
        let mut area = RECT::default();
        // SAFETY: `area` outlives the call.
        unsafe { GetClientRect(self.handle, &mut area).expect("the window is open") };
        to_screen(self.handle, (area.right / 2, area.bottom / 2))
    }

    pub fn has_focus(&self) -> bool {
        // SAFETY: a plain query.
        unsafe { GetForegroundWindow() == self.handle }
    }

    /// Clicks on the control that a screen reader would call `name`.
    pub fn click_on(&self, name: &str) {
        // On a small screen, a message in the corner can cover the control until it goes away.
        let place = until(name, || {
            let area = self.control(name).filter(|area| area.right > area.left)?;
            let (x, y) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
            // SAFETY: a plain query.
            (unsafe { WindowFromPoint(POINT { x, y }) } == self.handle).then_some((x, y))
        });
        click(place);
    }

    /// Where the control with this name is on the screen.
    pub fn control(&self, name: &str) -> Option<RECT> {
        // SAFETY: `controls` starts COM on this thread.
        let named = |part: &IUIAutomationElement| unsafe { part.CurrentName() }.is_ok_and(|found| found == *name);
        // SAFETY: as above.
        unsafe { controls(self.handle)?.into_iter().find(named)?.CurrentBoundingRectangle().ok() }
    }
}

/// Everything in a window that a screen reader knows about.
fn controls(window: HWND) -> Option<Vec<IUIAutomationElement>> {
    // SAFETY: COM is started on this thread, and every object is used on it.
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).expect("start UI Automation");
        let window = automation.ElementFromHandle(window).ok()?;
        let all = window.FindAll(TreeScope_Descendants, &automation.CreateTrueCondition().ok()?).ok()?;
        Some((0..all.Length().ok()?).filter_map(|index| all.GetElement(index).ok()).collect())
    }
}

/// Brings a window to the front and gives it the keyboard, with a click on its title bar.
pub fn focus(window: &Found) {
    until("the window gets the keyboard", || {
        // SAFETY: plain calls. Being on top for a moment puts the window in front of the others.
        unsafe {
            for order in [HWND_TOPMOST, HWND_NOTOPMOST] {
                let _ = SetWindowPos(window.handle, Some(order), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            }
        }
        // Two clicks on the same spot would be a double click, which maximises the window.
        static CLICKS: AtomicI32 = AtomicI32::new(0);
        let x = window.middle().0 + CLICKS.fetch_add(1, Ordering::Relaxed) % 2 * 40;
        click((x, to_screen(window.handle, (0, -12)).1));
        sleep(Duration::from_millis(100));
        window.has_focus().then_some(())
    });
}

/// Waits until the control that a screen reader would call `name` has the keyboard.
pub fn wait_for_keys(name: &str) {
    until(&format!("the keyboard is in {name}"), || {
        // SAFETY: as in `control`.
        unsafe {
            let has_keys = |part: &IUIAutomationElement| part.CurrentHasKeyboardFocus().is_ok_and(BOOL::as_bool);
            let focused = controls(GetForegroundWindow())?.into_iter().find(has_keys)?;
            focused.CurrentName().is_ok_and(|found| found == *name).then_some(())
        }
    });
}

fn to_screen(window: HWND, (x, y): Point) -> Point {
    let mut point = POINT { x, y };
    // SAFETY: `point` outlives the call.
    assert!(unsafe { ClientToScreen(window, &mut point) }.as_bool(), "the window is open");
    (point.x, point.y)
}

/// The windows of a process, also the hidden ones.
fn windows_of(process: u32) -> Vec<Found> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the enumeration.
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(window) };
        true.into()
    }
    let mut handles = Vec::<HWND>::new();
    // SAFETY: the vector outlives the call.
    unsafe { EnumWindows(Some(add), LPARAM(&raw mut handles as isize)).expect("list the windows") };
    let text = |read: &dyn Fn(&mut [u16]) -> i32| {
        let mut buffer = [0; 256];
        let length = read(&mut buffer) as usize;
        String::from_utf16_lossy(&buffer[..length])
    };
    handles
        .into_iter()
        .filter(|window| {
            let mut owner = 0;
            // SAFETY: a plain query. It fails for a window that was closed in the meantime.
            unsafe { GetWindowThreadProcessId(*window, Some(&mut owner)) };
            owner == process
        })
        .map(|handle| Found {
            handle,
            // SAFETY: the buffers outlive the calls.
            title: text(&|buffer| unsafe { GetWindowTextW(handle, buffer) }),
            // SAFETY: as above.
            class: text(&|buffer| unsafe { GetClassNameW(handle, buffer) }),
        })
        .collect()
}

// The program

/// What a copy of the program holds on to.
#[derive(Clone, Copy, Debug)]
pub struct Usage {
    pub gdi: u32,
    pub user: u32,
    pub handles: u32,
}

/// The real program, with settings and logs of its own.
pub struct Cap {
    process: Child,
    folder: PathBuf,
}

impl Cap {
    /// Starts the program with `settings`, and waits until it listens to its shortcuts.
    pub fn start(name: &str, settings: &str) -> Self {
        Self::start_with(name, settings, &[])
    }

    /// Starts the program as Windows does at sign-in, and waits until it listens to its shortcuts.
    pub fn start_at_sign_in(name: &str, settings: &str) -> Self {
        Self::start_with(name, settings, &["--autostart"])
    }

    fn start_with(name: &str, settings: &str, arguments: &[&str]) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("desktop").join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("make the folder");
        let shots = folder.join("shots").to_string_lossy().replace('\\', "/");
        let shortcuts = "capture = \"F20\"\n\"capture.window\" = \"Alt+F20\"\n\"capture.screen\" = \"Ctrl+F20\"";
        let text = format!("welcomed = true\nfolder = \"{shots}\"\n{settings}\n[shortcuts]\n{shortcuts}\n");
        fs::write(folder.join("settings.toml"), text).expect("write the settings");
        let process = Self::command(&folder).args(arguments).spawn().expect("start the program");
        let cap = Self { process, folder };
        until("the program takes its shortcut", || (!is_free(F20)).then_some(()));
        cap
    }

    fn command(folder: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cap-snip"));
        command.arg("--data-dir").arg(folder);
        command
    }

    /// Starts the program a second time, as a click in the Start menu does, and returns whether it was happy.
    pub fn start_again(&self, argument: &str) -> bool {
        Self::command(&self.folder).arg(argument).status().expect("start the program again").success()
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn shots(&self) -> Vec<PathBuf> {
        let files = fs::read_dir(self.folder.join("shots")).into_iter().flatten();
        files.map(|file| file.expect("read the folder").path()).collect()
    }

    /// Waits for a complete picture in the screenshots folder.
    pub fn saved_file(&self) -> PathBuf {
        let is_complete = |file: &PathBuf| {
            file.extension().is_some_and(|e| e == "png") && fs::metadata(file).is_ok_and(|file| file.len() > 0)
        };
        until("a saved picture", || self.shots().into_iter().find(is_complete))
    }

    pub fn is_running(&mut self) -> bool {
        self.process.try_wait().expect("ask for the process").is_none()
    }

    /// The windows that a person can see.
    pub fn windows(&self) -> Vec<Found> {
        let mut windows = windows_of(self.process.id());
        // SAFETY: a plain query.
        windows.retain(|window| unsafe { IsWindowVisible(window.handle) }.as_bool());
        windows
    }

    pub fn find(&self, title: &str) -> Option<Found> {
        self.windows().into_iter().find(|window| window.title.contains(title))
    }

    /// Waits for a window, until it has the keyboard.
    pub fn window(&self, title: &str) -> Found {
        until(title, || self.find(title).filter(Found::has_focus))
    }

    pub fn editor(&self) -> Found {
        self.window("Screenshot")
    }

    pub fn editors(&self) -> Vec<Found> {
        self.windows().into_iter().filter(|window| window.title.contains("Screenshot")).collect()
    }

    /// Starts `--quit`, which waits while the program asks about marks.
    pub fn ask_to_quit(&self) -> Asking {
        Asking(Self::command(&self.folder).arg("--quit").spawn().expect("start the program again"))
    }

    /// The hidden window that receives what Windows and other copies of the program send.
    fn host(&self) -> HWND {
        let name = HSTRING::from(cap::instance::name(Some(&self.folder)));
        // SAFETY: the text outlives the call.
        unsafe { FindWindowW(&name, None).expect("find the program") }
    }

    /// Ends the session as Windows does when it does not take no for an answer.
    pub fn end_the_session(&self) {
        // SAFETY: the message has no pointers.
        unsafe { SendMessageW(self.host(), WM_ENDSESSION, Some(WPARAM(1)), None) };
    }

    /// Asks every window of the program to close, also the hidden ones.
    pub fn close_all_windows(&self) {
        for window in windows_of(self.process.id()) {
            // SAFETY: a plain message.
            let _ = unsafe { PostMessageW(Some(window.handle), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }

    /// Makes the running copy look like a version that does not exist.
    pub fn pose_as_another_version(&self) {
        let title = HSTRING::from("Cap Screenshot 0.0.1");
        // SAFETY: Windows copies the text to the other program, and the call returns after that.
        unsafe { SendMessageW(self.host(), WM_SETTEXT, None, Some(LPARAM(title.as_ptr() as isize))) };
    }

    /// Starts another copy without any task, as a double click does.
    pub fn start_by_hand(&self) -> Self {
        let process = Self::command(&self.folder).spawn().expect("start the program again");
        Self { process, folder: self.folder.clone() }
    }

    pub fn wait_until_ended(&mut self) {
        until("the program ends", || (!self.is_running()).then_some(()));
    }

    /// Waits until a window of the program shows this text.
    pub fn wait_until_it_says(&self, text: &str) {
        until(text, || self.windows().iter().find_map(|window| window.control(text)));
    }

    /// Asks what Windows asks before it shuts down.
    pub fn lets_the_session_end(&self) -> bool {
        // SAFETY: the message has no pointers.
        unsafe { SendMessageW(self.host(), WM_QUERYENDSESSION, None, None).0 != 0 }
    }

    /// The window behind the icon next to the clock, once the program has made the icon.
    pub fn icon(&self) -> Option<HWND> {
        let windows = windows_of(self.process.id());
        windows.iter().find(|window| window.class == "SlintSystemTrayWindow").map(|window| window.handle)
    }

    /// Clicks the icon, with the message that the taskbar sends to Slint. The icon itself can be in the hidden list.
    pub fn click_icon(&self) {
        const FROM_TASKBAR: u32 = WM_APP + 1;
        const ICON: WPARAM = WPARAM(1);
        let window = until("the icon next to the clock", || self.icon());
        // SAFETY: the message has no pointers.
        unsafe { PostMessageW(Some(window), FROM_TASKBAR, ICON, LPARAM(WM_LBUTTONUP as isize)) }.expect("click");
    }

    pub fn is_frozen(&self) -> bool {
        self.windows().iter().any(|window| window.class == "CapScreenshot.Overlay")
    }

    /// Presses the capture shortcut, and waits until the screen is frozen and listens to keys.
    pub fn freeze(&self) {
        press(&[F20]);
        until("the screen freezes", || {
            self.windows().iter().find(|w| w.class == "CapScreenshot.Overlay" && w.has_focus()).map(|_| ())
        });
    }

    /// Presses the capture shortcut on the frozen screen, as fast as a person can.
    pub fn press_again(&self) {
        sleep(Duration::from_millis(100));
        press(&[F20]);
    }

    pub fn wait_until_gone(&self, title: &str) {
        until("the window closes", || self.find(title).is_none().then_some(()));
    }

    pub fn usage(&self) -> Usage {
        use std::os::windows::io::AsRawHandle;
        let process = HANDLE(self.process.as_raw_handle());
        let mut handles = 0;
        // SAFETY: the handle belongs to the child, which is alive as long as `self`.
        unsafe {
            GetProcessHandleCount(process, &mut handles).expect("count the handles");
            Usage {
                gdi: GetGuiResources(process, GR_GDIOBJECTS),
                user: GetGuiResources(process, GR_USEROBJECTS),
                handles,
            }
        }
    }
}

/// A second start of the program that waits for an answer.
pub struct Asking(Child);

impl Asking {
    /// Returns whether the program went along.
    pub fn wait(mut self) -> bool {
        self.0.wait().expect("wait for the answer").success()
    }
}

impl Drop for Cap {
    fn drop(&mut self) {
        if thread::panicking() {
            // Shows what the person would have seen.
            if let Ok(screen) = capture::Frozen::take() {
                let _ = fs::write(self.folder.join("failed.png"), png::encode(&screen.everything().image, 1.0));
            }
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

pub fn is_free(code: u16) -> bool {
    // SAFETY: plain calls for this thread.
    unsafe {
        let free = RegisterHotKey(None, 1, Default::default(), u32::from(code)).is_ok();
        if free {
            let _ = UnregisterHotKey(None, 1);
        }
        free
    }
}

/// A shortcut that another program holds, until it is dropped.
pub struct Taken(i32);

impl Taken {
    pub fn new(code: u16) -> Self {
        const ID: i32 = 2;
        // SAFETY: a plain call for this thread.
        unsafe { RegisterHotKey(None, ID, Default::default(), u32::from(code)).expect("the shortcut is free") };
        Self(ID)
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        // SAFETY: the shortcut was registered on this thread.
        let _ = unsafe { UnregisterHotKey(None, self.0) };
    }
}

// Something to take a picture of

/// A window in which every pixel has its own colour, so that a picture of it shows the slightest shift.
pub struct Board {
    window: HWND,
    thread: Option<thread::JoinHandle<()>>,
}

impl Board {
    pub const WIDTH: i32 = 500;
    pub const HEIGHT: i32 = 320;

    /// Opens the window and gives it the keyboard.
    pub fn open() -> Self {
        let (tell, told) = mpsc::channel();
        let thread = thread::spawn(move || run_board(&tell));
        let window = HWND(told.recv().expect("the window opens") as *mut _);
        let board = Self { window, thread: Some(thread) };
        board.focus();
        board
    }

    /// Brings the window to the front and gives it the keyboard.
    pub fn focus(&self) {
        focus(&Found { handle: self.window, title: String::new(), class: String::new() });
    }

    pub fn has_focus(&self) -> bool {
        // SAFETY: a plain query.
        unsafe { GetForegroundWindow() == self.window }
    }

    /// Moves the window, and puts it in front of all others from then on.
    pub fn keep_on_top_at(&self, (x, y): Point) {
        // SAFETY: a plain call.
        unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE) }.expect("move the window");
    }

    /// A pixel of the pattern as a place on the screen.
    pub fn at(&self, x: i32, y: i32) -> Point {
        to_screen(self.window, (x, y))
    }

    /// Blue, green, red and alpha of a pixel of the pattern.
    pub fn color(x: i32, y: i32) -> [u8; 4] {
        let mixed = (x * 31 + y * 17) as u8;
        [x as u8, y as u8, mixed, 255]
    }

    /// Whether `picture` shows the pattern from `left`, `top` on.
    pub fn is_in(picture: &Bitmap, left: i32, top: i32) -> bool {
        let pixels = picture.pixels().as_chunks::<4>().0;
        let places = (0..picture.height() as i32).flat_map(|y| (0..picture.width() as i32).map(move |x| (x, y)));
        places.zip(pixels).all(|((x, y), pixel)| *pixel == Self::color(left + x, top + y))
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        // SAFETY: a plain message.
        let _ = unsafe { PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run_board(tell: &mpsc::Sender<isize>) {
    // SAFETY: the texts and the procedure live as long as the program, and `message` outlives the calls.
    unsafe {
        let instance = GetModuleHandleW(None).expect("the module of the test");
        let class = w!("CapTest.Board");
        RegisterClassW(&WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(board_procedure),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        });
        let window = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            w!("Test window"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            80,
            60,
            Board::WIDTH + 60,
            Board::HEIGHT + 80,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .expect("open the test window");
        tell.send(window.0 as isize).expect("the test waits for the window");
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn board_procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the arguments come from Windows, and the pixels outlive the call that reads them.
    unsafe {
        match message {
            WM_PAINT => {
                let places = (0..Board::HEIGHT).flat_map(|y| (0..Board::WIDTH).map(move |x| (x, y)));
                let pixels: Vec<u8> = places.flat_map(|(x, y)| Board::color(x, y)).collect();
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: Board::WIDTH,
                        biHeight: -Board::HEIGHT,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut paint = PAINTSTRUCT::default();
                let target = BeginPaint(window, &mut paint);
                let (width, height) = (Board::WIDTH as u32, Board::HEIGHT as u32);
                let data = pixels.as_ptr().cast();
                SetDIBitsToDevice(target, 0, 0, width, height, 0, 0, 0, height, data, &info, DIB_RGB_COLORS);
                let _ = EndPaint(window, &paint);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

/// Another resolution of the main screen, until it is dropped.
pub struct OtherScreenSize;

impl OtherScreenSize {
    pub fn set(width: u32, height: u32) -> Self {
        let mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            dmFields: DM_PELSWIDTH | DM_PELSHEIGHT,
            dmPelsWidth: width,
            dmPelsHeight: height,
            ..Default::default()
        };
        // SAFETY: `mode` outlives the call.
        let changed = unsafe { ChangeDisplaySettingsW(Some(&mode), CDS_FULLSCREEN) };
        assert_eq!(changed, DISP_CHANGE_SUCCESSFUL, "Windows has no such resolution");
        Self
    }
}

impl Drop for OtherScreenSize {
    fn drop(&mut self) {
        // SAFETY: without a mode, Windows goes back to the one in its settings.
        unsafe { ChangeDisplaySettingsW(None, CDS_TYPE::default()) };
    }
}

// The clipboard

/// Changes whenever something is copied.
pub fn copies() -> u32 {
    // SAFETY: a plain query.
    unsafe { GetClipboardSequenceNumber() }
}

/// Waits for the picture that is copied after `before`, and returns it the way another program would read it.
pub fn copied_after(before: u32) -> Bitmap {
    until("a picture on the clipboard", || (copies() != before).then(read_clipboard).flatten())
}

fn read_clipboard() -> Option<Bitmap> {
    // SAFETY: the clipboard is closed again, and the block is only read while it is locked and the clipboard is open.
    unsafe {
        OpenClipboard(None).ok()?;
        let png = GetClipboardData(RegisterClipboardFormatW(w!("PNG"))).ok().and_then(|data| {
            let block = HGLOBAL(data.0);
            let memory = GlobalLock(block).cast::<u8>();
            let bytes = (!memory.is_null()).then(|| std::slice::from_raw_parts(memory, GlobalSize(block)).to_vec());
            let _ = GlobalUnlock(block);
            bytes
        });
        let _ = CloseClipboard();
        Some(decode(&png?))
    }
}

/// Empties the clipboard, as another program does before it copies something.
pub fn empty_the_clipboard() {
    let _open = HeldClipboard::take();
    // SAFETY: the clipboard is open.
    unsafe { EmptyClipboard().expect("empty the clipboard") };
}

/// Keeps the clipboard from every other program, until it is dropped.
pub struct HeldClipboard;

impl HeldClipboard {
    pub fn take() -> Self {
        // SAFETY: a plain call. Dropping the value closes the clipboard.
        until("the clipboard", || unsafe { OpenClipboard(None) }.ok());
        Self
    }
}

impl Drop for HeldClipboard {
    fn drop(&mut self) {
        // SAFETY: this thread opened the clipboard.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Reads a PNG file into blue, green, red and alpha.
pub fn decode(bytes: &[u8]) -> Bitmap {
    let mut reader = ::png::Decoder::new(std::io::Cursor::new(bytes)).read_info().expect("read the picture");
    let mut pixels = vec![0; reader.output_buffer_size().expect("the picture fits in memory")];
    let frame = reader.next_frame(&mut pixels).expect("read the pixels");
    pixels.truncate(frame.buffer_size());
    let pixels = match frame.color_type {
        ::png::ColorType::Rgb => pixels.as_chunks::<3>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]).collect(),
        ::png::ColorType::Rgba => pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect(),
        other => panic!("Cap does not write {other:?}"),
    };
    Bitmap::new(frame.width, frame.height, pixels).expect("the size fits the pixels")
}

/// Blue, green, red and alpha of one pixel of a picture.
pub fn pixel(picture: &Bitmap, x: u32, y: u32) -> &[u8; 4] {
    &picture.pixels().as_chunks::<4>().0[(y * picture.width() + x) as usize]
}

/// The columns and the rows, from the first to the last, in which two pictures of the same size differ.
pub fn difference(a: &Bitmap, b: &Bitmap) -> (RangeInclusive<u32>, RangeInclusive<u32>) {
    let range = |length: u32, differs: &dyn Fn(u32) -> bool| {
        let first = (0..length).find(|at| differs(*at)).expect("the pictures are the same");
        first..=(first..length).rfind(|at| differs(*at)).unwrap_or(first)
    };
    let (width, height) = (a.width(), a.height());
    let columns = range(width, &|x| (0..height).any(|y| pixel(a, x, y) != pixel(b, x, y)));
    (columns, range(height, &|y| (0..width).any(|x| pixel(a, x, y) != pixel(b, x, y))))
}

/// Whether the pattern is what `look_at` saw. Its neighbours always differ, unlike those in an empty window.
pub fn is_pattern(seen: &[[u8; 4]]) -> bool {
    seen.windows(2).all(|two| two[0] != two[1])
}

/// The pixels of a small square around a place on the screen, without the pointer.
pub fn look_at((x, y): Point) -> Vec<[u8; 4]> {
    const REACH: i32 = 5;
    let screen = capture::Frozen::take().expect("take a picture of the screen").everything();
    let (left, top) = (x - screen.area.left, y - screen.area.top);
    let rows = top - REACH..=top + REACH;
    rows.flat_map(|y| (left - REACH..=left + REACH).map(move |x| (x as u32, y as u32)))
        .map(|(x, y)| *pixel(&screen.image, x, y))
        .collect()
}
