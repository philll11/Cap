//! A hidden window that receives what Windows and other programs send to this one.

use std::cell::Cell;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::{
            LibraryLoader::GetModuleHandleW,
            RemoteDesktop::{
                NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
            },
            Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy},
        },
        UI::Shell::{DefSubclassProc, SetWindowSubclass},
        UI::WindowsAndMessaging::{
            ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow, GetMessageTime, MSGFLT_ALLOW,
            RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetWindowTextW, WM_CLOSE, WM_ENDSESSION,
            WM_HOTKEY, WM_QUERYENDSESSION, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            WS_POPUP, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
        },
    },
    core::{HSTRING, Result, w},
};

use crate::{instance, launch::Command, windowing};

#[derive(Clone, Copy, Debug)]
pub enum Event {
    /// The shortcut with this id was pressed, at this time in milliseconds.
    ///
    /// The time is that of the press itself. The message can wait while the screen is being copied.
    Hotkey(i32, u32),
    /// Another copy of the program passed this on.
    Command(Command),
    /// Explorer started again.
    TaskbarCreated,
    Locked,
    Unlocked,
    /// The person signs out, or an installer replaces the program. Windows can stop the program as soon as this
    /// event is handled.
    SessionEnds,
    /// Another program, such as taskkill, closes the hidden windows of this one. Without them it cannot go on, or ask
    /// anything.
    Closed,
}

/// Numbers that Windows gives to the two messages that have no fixed number.
#[derive(Clone, Copy, Default)]
struct Messages {
    command: u32,
    taskbar_created: u32,
}

thread_local! {
    static HANDLER: Cell<Option<fn(Event)>> = const { Cell::new(None) };
    static MAY_END: Cell<Option<fn() -> bool>> = const { Cell::new(None) };
    static MESSAGES: Cell<Messages> = const { Cell::new(Messages { command: 0, taskbar_created: 0 }) };
}

pub struct Host {
    window: HWND,
}

impl Host {
    /// `name` becomes the class of the window, under which other copies of the program find it.
    ///
    /// It is an ordinary window that is never shown, because Windows does not tell message-only windows that
    /// Explorer started again.
    ///
    /// `may_end` tells whether the program can stop without losing work.
    pub fn new(name: &str, handler: fn(Event), may_end: fn() -> bool) -> Result<Self> {
        let name = HSTRING::from(name);
        // SAFETY: the texts outlive the calls, and the procedure lives as long as the program.
        unsafe {
            let messages = Messages {
                command: RegisterWindowMessageW(&name),
                taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            };
            HANDLER.set(Some(handler));
            MAY_END.set(Some(may_end));
            MESSAGES.set(messages);
            let module = GetModuleHandleW(None)?;
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: module.into(),
                lpszClassName: windows::core::PCWSTR(name.as_ptr()),
                ..Default::default()
            });
            let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let title = HSTRING::from(instance::title());
            let window =
                CreateWindowExW(style, &name, &title, WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None)?;
            // Only matters when this copy runs as administrator and the sender does not.
            for message in [messages.command, messages.taskbar_created] {
                let _ = ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, None);
            }
            let _ = WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION);
            // taskkill finds only this window while no other one is open, and without it nothing reaches the event loop.
            if let Some(winit) = windowing::find_own(w!("Winit Thread Event Target")) {
                let _ = SetWindowSubclass(winit, Some(guard), 0, 0);
            }
            Ok(Self { window })
        }
    }

    pub fn window(&self) -> HWND {
        self.window
    }

    /// Tells other copies that messages arrive in vain from now on. The window stays, because it owns the clipboard
    /// until the last copy is done.
    pub fn stop_listening(&self) {
        // SAFETY: the text outlives the call, for a window of this thread.
        let _ = unsafe { SetWindowTextW(self.window, &HSTRING::from(instance::STOPPING)) };
    }

    /// Takes the keyboard from the window in front, so that a window that opens next can have it.
    pub fn take_focus(&self) {
        // SAFETY: a plain call for a window of this thread. Windows refuses when the person is busy elsewhere.
        let _ = unsafe { SetForegroundWindow(self.window) };
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this thread.
        unsafe {
            let _ = WTSUnRegisterSessionNotification(self.window);
            let _ = DestroyWindow(self.window);
        }
    }
}

/// Answers whether the session can end. If not, Windows shows the reason and lets the person choose.
fn may_end(window: HWND) -> bool {
    let may_end = MAY_END.get().is_none_or(|may_end| may_end());
    // SAFETY: plain calls for a window of this thread.
    let _ = unsafe {
        if may_end {
            ShutdownBlockReasonDestroy(window)
        } else {
            ShutdownBlockReasonCreate(window, w!("A screenshot has marks that are not copied or saved."))
        }
    };
    may_end
}

/// Stands before the procedure of a window that must not close by itself.
unsafe extern "system" fn guard(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if let (WM_CLOSE, Some(handler)) = (message, HANDLER.get()) {
        handler(Event::Closed);
        return LRESULT(0);
    }
    // SAFETY: the arguments are passed on unchanged.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_QUERYENDSESSION {
        return LRESULT(isize::from(may_end(window)));
    }
    if message == WM_ENDSESSION && wparam.0 == 0 {
        // The shutdown was cancelled. Windows keeps the reason until it is taken back, and could show it next time.
        // SAFETY: a plain call for a window of this thread.
        let _ = unsafe { ShutdownBlockReasonDestroy(window) };
        return LRESULT(0);
    }
    let messages = MESSAGES.get();
    let event = match message {
        // SAFETY: a plain query about the message that is being handled.
        WM_HOTKEY => Some(Event::Hotkey(wparam.0 as i32, unsafe { GetMessageTime() } as u32)),
        WM_WTSSESSION_CHANGE => match wparam.0 as u32 {
            WTS_SESSION_LOCK => Some(Event::Locked),
            WTS_SESSION_UNLOCK => Some(Event::Unlocked),
            _ => None,
        },
        WM_ENDSESSION => Some(Event::SessionEnds),
        WM_CLOSE => Some(Event::Closed),
        m if m == messages.command && m != 0 => Command::from_number(wparam.0).map(Event::Command),
        m if m == messages.taskbar_created && m != 0 => Some(Event::TaskbarCreated),
        _ => None,
    };
    if let (Some(event), Some(handler)) = (event, HANDLER.get()) {
        handler(event);
        return LRESULT(0);
    }
    // SAFETY: the arguments are passed on unchanged.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}
