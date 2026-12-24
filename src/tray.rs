//! The icon next to the clock, so that a hidden Chum can be found and ended.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HICON, IDI_APPLICATION, IMAGE_ICON,
    LR_SHARED, LoadIconW, LoadImageW, MF_SEPARATOR, MF_STRING, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, WM_APP,
};
use windows::core::{PCWSTR, w};

/// What the icon sends to the window. The mouse message is in the second value.
pub const TRAY: u32 = WM_APP + 2;

const TOGGLE: usize = 1;
const QUIT: usize = 2;

/// What the player chose in the menu.
pub enum Choice {
    Toggle,
    Quit,
}

/// It goes away when this is dropped.
pub struct Icon(NOTIFYICONDATAW);

impl Icon {
    pub fn new(window: HWND) -> Self {
        let mut tip = [0; 128];
        for (to, from) in tip.iter_mut().zip("Chum".encode_utf16()) {
            *to = from;
        }
        let icon = Self(NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: picture(),
            szTip: tip,
            ..Default::default()
        });
        icon.show();
        icon
    }

    /// Also needed when the taskbar started again.
    pub fn show(&self) {
        // SAFETY: the structure carries its size. Without a taskbar this only fails.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &self.0);
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.0);
        }
    }
}

/// The small icon of the program, which `build.rs` puts in as number 1.
fn picture() -> HICON {
    // SAFETY: a shared icon stays valid until the program ends.
    unsafe {
        let own = GetModuleHandleW(None).and_then(|module| {
            LoadImageW(
                Some(module.into()),
                PCWSTR(1 as _),
                IMAGE_ICON,
                16,
                16,
                LR_SHARED,
            )
        });
        own.map(|handle| HICON(handle.0))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default()
    }
}

/// Shows the menu at the mouse and waits until the player chose something or left it.
/// The window must be in front, or the menu stays when the player clicks somewhere else.
pub fn menu(window: HWND, is_open: bool, has_hotkey: bool) -> Option<Choice> {
    let mut mouse = POINT::default();
    // SAFETY: the menu is destroyed here, and the window belongs to this thread.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let toggle = match (is_open, has_hotkey) {
            (true, true) => w!("Hide\tCtrl+Shift+F9"),
            (true, false) => w!("Hide"),
            (false, true) => w!("Show\tCtrl+Shift+F9"),
            (false, false) => w!("Show"),
        };
        let _ = AppendMenuW(menu, MF_STRING, TOGGLE, toggle);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, QUIT, w!("Quit Chum"));
        let _ = GetCursorPos(&mut mouse);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            mouse.x,
            mouse.y,
            None,
            window,
            None,
        );
        let _ = DestroyMenu(menu);
        match chosen.0 as usize {
            TOGGLE => Some(Choice::Toggle),
            QUIT => Some(Choice::Quit),
            _ => None,
        }
    }
}
