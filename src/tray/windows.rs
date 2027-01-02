//! The icon in the notification area. It belongs to a hidden window with a
//! thread of its own, which also learns of the end of the Windows session.
#![allow(unsafe_code)]

use std::{
    cell::RefCell,
    io,
    mem::size_of,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc as sync_mpsc},
    thread,
    time::Duration,
};

use tokio::sync::mpsc;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
                GetSystemMetricsForDpi, SetThreadDpiAwarenessContext,
            },
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFY_ICON_MESSAGE, NOTIFYICON_VERSION_4,
                NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW,
                DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW,
                GetMessageW, HICON, HMENU, KillTimer, LR_DEFAULTCOLOR, MF_CHECKED, MF_GRAYED,
                MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
                RegisterWindowMessageW, SM_CXSMICON, SMTO_NORMAL, SendMessageTimeoutW,
                SetForegroundWindow, SetTimer, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
                TrackPopupMenuEx, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY,
                WM_DPICHANGED, WM_ENDSESSION, WM_NULL, WM_TIMER, WNDCLASSW, WS_OVERLAPPED,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use super::{
    TrayHost, TrayView, icon,
    menu::{MenuEntry, MenuModel},
};
use crate::{app::events::AppCommand, monitor::status::StatusLevel};

/// There is a new view to show.
const SHOW: u32 = WM_APP;
/// The user did something with the icon.
const ICON: u32 = WM_APP + 1;
/// Tells the icons of one window apart. There is only one.
const ICON_ID: u32 = 1;
const RETRY_TIMER: usize = 1;
/// Between two attempts to add the icon while the taskbar is not ready, as
/// right after signing in. Polling because a taskbar that is only busy does not
/// tell when it no longer is; one that starts again does.
const RETRY_MILLIS: u32 = 2000;
/// For the icon to be taken away at exit.
const CLOSE_MILLIS: u32 = 300;
/// Longer than exiting takes. Windows ends the process once the end of the
/// session has been handled.
const SESSION_END: Duration = Duration::from_secs(5);

/// The icon of this process.
pub struct NotificationArea {
    view: Arc<Mutex<Option<TrayView>>>,
    /// The hidden window. A number, as the handle itself is kept to one thread
    /// although messages may be sent to it from any.
    window: isize,
}

impl NotificationArea {
    /// Shows nothing until there is a view. What the user chooses goes to
    /// `commands`.
    pub fn start(commands: mpsc::Sender<AppCommand>) -> io::Result<Self> {
        let view = Arc::new(Mutex::new(None));
        let (ready, started) = sync_mpsc::sync_channel(1);
        let shown = view.clone();
        thread::Builder::new()
            .name("tray".into())
            .spawn(move || match create_window() {
                Ok(window) => {
                    STATE.set(Some(State::new(window, shown, commands)));
                    let _ = ready.send(Ok(window.0 as isize));
                    run_messages();
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            })?;
        let window = started.recv().map_err(io::Error::other)??;

        Ok(Self { view, window })
    }

    fn window(&self) -> HWND {
        HWND(self.window as _)
    }
}

impl TrayHost for NotificationArea {
    fn show(&self, view: TrayView) {
        *lock(&self.view) = Some(view);
        // SAFETY: posting to a window that is gone fails, and nothing else.
        let _ = unsafe { PostMessageW(Some(self.window()), SHOW, WPARAM(0), LPARAM(0)) };
    }

    fn close(&self) {
        // SAFETY: as in `show`.
        unsafe {
            SendMessageTimeoutW(
                self.window(),
                WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
                SMTO_NORMAL,
                CLOSE_MILLIS,
                None,
            )
        };
    }
}

fn lock(view: &Mutex<Option<TrayView>>) -> MutexGuard<'_, Option<TrayView>> {
    view.lock().unwrap_or_else(PoisonError::into_inner)
}

thread_local! {
    /// Of the window of this thread. Never borrowed while a menu is open, as
    /// messages are handled meanwhile.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct State {
    window: HWND,
    view: Arc<Mutex<Option<TrayView>>>,
    commands: mpsc::Sender<AppCommand>,
    icon: Option<Icon>,
    /// The taskbar has the icon.
    added: bool,
    /// Sent to every window when the taskbar starts, also after a crash.
    taskbar_created: u32,
}

impl State {
    fn new(
        window: HWND,
        view: Arc<Mutex<Option<TrayView>>>,
        commands: mpsc::Sender<AppCommand>,
    ) -> Self {
        Self {
            window,
            view,
            commands,
            icon: None,
            added: false,
            // SAFETY: the name is a constant, terminated string.
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        }
    }

    /// Brings the icon up to date with the view.
    fn refresh(&mut self) {
        let Some(view) = lock(&self.view).clone() else {
            return;
        };
        let size = icon_size();
        let current = self.icon.as_ref();
        if current.is_none_or(|icon| (icon.level, icon.size) != (view.level, size)) {
            // The old one stays if there is no memory for another.
            if let Ok(icon) = Icon::new(view.level, size) {
                self.icon = Some(icon);
            }
        }

        let mut data = self.data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = ICON;
        data.hIcon = self
            .icon
            .as_ref()
            .map(|icon| icon.handle)
            .unwrap_or_default();
        data.szTip = tip(&view.tooltip);
        if self.added && notify(NIM_MODIFY, &data) {
            return;
        }

        self.added = notify(NIM_ADD, &data);
        if self.added {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            notify(NIM_SETVERSION, &data);
        } else {
            // SAFETY: the timer belongs to the window, which is this thread's.
            unsafe { SetTimer(Some(self.window), RETRY_TIMER, RETRY_MILLIS, None) };
        }
    }

    fn remove(&mut self) {
        if self.added {
            notify(NIM_DELETE, &self.data());
            self.added = false;
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: ICON_ID,
            ..Default::default()
        }
    }
}

fn notify(message: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> bool {
    // SAFETY: the structure says its own size and outlives the call.
    unsafe { Shell_NotifyIconW(message, data) }.as_bool()
}

fn with_state<T>(act: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with_borrow_mut(|state| state.as_mut().map(act))
}

/// The text cut to what fits, without splitting a character.
fn tip(text: &str) -> [u16; 128] {
    let mut tip = [0; 128];
    let mut used = 0;
    for character in text.chars() {
        let mut units = [0; 2];
        let units = character.encode_utf16(&mut units);
        let end = used + units.len();
        // The last one stays zero, as the end of the text.
        if end >= tip.len() {
            break;
        }
        tip[used..end].copy_from_slice(units);
        used = end;
    }

    tip
}

fn icon_size() -> u32 {
    // SAFETY: neither call has a requirement.
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };

    u32::try_from(size).unwrap_or(0).clamp(16, 256)
}

struct Icon {
    level: StatusLevel,
    size: u32,
    handle: HICON,
}

impl Icon {
    fn new(level: StatusLevel, size: u32) -> io::Result<Self> {
        let image = icon_image(&icon::render(level, size), size);
        let side = size as i32;
        /// The only version of the format that there is.
        const VERSION: u32 = 0x0003_0000;
        // SAFETY: the image is a complete icon of the given size.
        let handle = unsafe {
            CreateIconFromResourceEx(&image, true, VERSION, side, side, LR_DEFAULTCOLOR)
        }?;

        Ok(Self {
            level,
            size,
            handle,
        })
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: made by `Icon::new` and destroyed once. The taskbar has a
        // copy of its own.
        let _ = unsafe { DestroyIcon(self.handle) };
    }
}

/// One image of an icon file: a header, the colors from the bottom up, and a
/// mask, which the transparency makes meaningless.
fn icon_image(rgba: &[u8], size: u32) -> Vec<u8> {
    const HEADER: u32 = 40;
    const BITS: u16 = 32;
    // A bit per pixel, in rows of whole 32-bit words.
    let mask = size.div_ceil(32) * 4 * size;

    let mut image = Vec::with_capacity((HEADER + size * size * 4 + mask) as usize);
    image.extend(HEADER.to_le_bytes());
    image.extend(size.to_le_bytes());
    // Of the colors and the mask together.
    image.extend((size * 2).to_le_bytes());
    image.extend(1_u16.to_le_bytes());
    image.extend(BITS.to_le_bytes());
    // No compression, and the rest may be zero.
    image.extend([0; 24]);
    for row in rgba.chunks_exact(size as usize * 4).rev() {
        for [red, green, blue, alpha] in row.as_chunks().0 {
            image.extend([*blue, *green, *red, *alpha]);
        }
    }
    image.resize(image.len() + mask as usize, 0);

    image
}

/// Not visible, but not a message-only window either: those are not told of a
/// new taskbar or the end of the session.
fn create_window() -> io::Result<HWND> {
    let class = w!("CrontrayTray");
    // SAFETY: the names are constant, terminated strings, and the procedure is
    // valid for as long as the process.
    unsafe {
        // Sharp icons and menus on every screen, whatever the process says.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let module = GetModuleHandleW(None)?;
        // Fails when it is registered already, which is as good.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        });
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Crontray"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )?;

        Ok(window)
    }
}

fn run_messages() {
    let mut message = MSG::default();
    // SAFETY: `message` receives each message. The result is 0 at the end and
    // -1 for an error.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

/// # Safety
/// Only Windows calls this, with a message for a window of this thread.
unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        SHOW | WM_DPICHANGED => {
            with_state(State::refresh);
        }
        WM_TIMER => {
            // SAFETY: the timer belongs to this window.
            let _ = unsafe { KillTimer(Some(window), wparam.0) };
            with_state(State::refresh);
        }
        ICON => {
            let event = low_word(lparam.0 as usize);
            if [WM_CONTEXTMENU, NIN_SELECT, NIN_SELECT | NINF_KEY].contains(&event) {
                // Signed, as a screen can be to the left of the main one.
                let x = low_word(wparam.0) as u16 as i16;
                let y = low_word(wparam.0 >> 16) as u16 as i16;
                open_menu(window, x.into(), y.into());
            }
        }
        WM_ENDSESSION if wparam.0 != 0 => {
            with_state(|state| state.commands.try_send(AppCommand::Exit));
            // The process ends meanwhile.
            thread::sleep(SESSION_END);
        }
        WM_CLOSE => {
            with_state(State::remove);
            // SAFETY: the window is this thread's.
            let _ = unsafe { DestroyWindow(window) };
        }
        WM_DESTROY => {
            // SAFETY: ends the loop of this thread.
            unsafe { PostQuitMessage(0) };
        }
        _ => {
            let is_new_taskbar = with_state(|state| {
                let is_new = message == state.taskbar_created;
                if is_new {
                    state.added = false;
                    state.refresh();
                }
                is_new
            });
            if is_new_taskbar != Some(true) {
                // SAFETY: passes on what Windows gave.
                return unsafe { DefWindowProcW(window, message, wparam, lparam) };
            }
        }
    }

    LRESULT(0)
}

fn low_word(value: usize) -> u32 {
    (value & 0xFFFF) as u32
}

struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: made by `popup` and destroyed once.
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

/// Opens the menu at a point of the screen, and does what the user chooses.
fn open_menu(window: HWND, x: i32, y: i32) {
    let opened = with_state(|state| {
        let menu = lock(&state.view).as_ref().map(|view| view.menu.clone())?;
        Some((menu, state.commands.clone()))
    });
    let Some((model, commands)) = opened.flatten() else {
        return;
    };
    let Ok(menu) = popup(&model) else {
        return;
    };

    let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
    // SAFETY: the menu and the window are this thread's. The first and the last
    // call are what makes the menu close when the user clicks elsewhere.
    let chosen = unsafe {
        let _ = SetForegroundWindow(window);
        let chosen = TrackPopupMenuEx(menu.0, flags.0, x, y, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        chosen.0
    };
    if let Some(command) = command_of(&model, chosen) {
        // The user can choose again if the queue is full.
        let _ = commands.try_send(command);
    }
}

/// The menu with the place of each entry, counted from 1, as its number: 0
/// means that nothing was chosen.
fn popup(model: &MenuModel) -> io::Result<Menu> {
    // SAFETY: the texts are terminated and copied by the menu.
    unsafe {
        let menu = Menu(CreatePopupMenu()?);
        for (index, entry) in model.0.iter().enumerate() {
            match entry {
                MenuEntry::Text(text) => {
                    let text = HSTRING::from(literal(text));
                    AppendMenuW(menu.0, MF_STRING | MF_GRAYED, 0, &text)?;
                }
                MenuEntry::Action { label, .. } => {
                    let label = HSTRING::from(literal(label));
                    AppendMenuW(menu.0, MF_STRING, index + 1, &label)?;
                }
                MenuEntry::Check { label, checked, .. } => {
                    let label = HSTRING::from(literal(label));
                    let mark = if *checked { MF_CHECKED } else { MF_STRING };
                    AppendMenuW(menu.0, MF_STRING | mark, index + 1, &label)?;
                }
                MenuEntry::Separator => {
                    AppendMenuW(menu.0, MF_SEPARATOR, 0, PCWSTR::null())?;
                }
            }
        }

        Ok(menu)
    }
}

/// The text without the characters that mean something in a menu.
fn literal(text: &str) -> String {
    text.replace('&', "&&").replace('\t', " ")
}

fn command_of(model: &MenuModel, chosen: i32) -> Option<AppCommand> {
    let index = usize::try_from(chosen).ok()?.checked_sub(1)?;
    match model.0.get(index)? {
        MenuEntry::Action { command, .. } | MenuEntry::Check { command, .. } => {
            Some(command.clone())
        }
        MenuEntry::Text(_) | MenuEntry::Separator => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{events::Page, state::AppState},
        tray::menu,
    };

    #[test]
    fn a_long_tooltip_is_cut_between_characters() {
        let text = format!("{}😀", "a".repeat(126));

        let tip = tip(&text);

        // The character needs two places, and there is one.
        assert_eq!(tip[125], u16::from(b'a'));
        assert_eq!(tip[126..], [0, 0]);
    }

    #[test]
    fn the_chosen_entry_gives_its_command() {
        let model = menu::build(&AppState::default(), &[Page::About]);
        let exit = model.0.len() as i32;

        assert_eq!(command_of(&model, exit), Some(AppCommand::Exit));
        // Nothing chosen, a text, and a place that does not exist.
        for none in [0, 1, exit + 1, -1] {
            assert_eq!(command_of(&model, none), None);
        }
    }

    #[test]
    fn names_are_shown_as_they_are() {
        assert_eq!(literal("R&D\tnightly"), "R&&D nightly");
    }

    #[test]
    fn an_icon_is_made_for_every_status_and_size() {
        for level in [
            StatusLevel::Gray,
            StatusLevel::Green,
            StatusLevel::Yellow,
            StatusLevel::Red,
        ] {
            for size in [16, 20, 24, 32, 48] {
                Icon::new(level, size).unwrap();
            }
        }
    }

    #[test]
    fn an_icon_image_is_stored_from_the_bottom_up() {
        // Two rows of two pixels: red ones above blue ones.
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 128];
        let rgba = [red, red, blue, blue].concat();

        let image = icon_image(&rgba, 2);

        assert_eq!(image[40..44], [255, 0, 0, 128]);
        assert_eq!(image[48..52], [0, 0, 255, 255]);
        assert_eq!(image.len(), 40 + 16 + 8);
    }
}
