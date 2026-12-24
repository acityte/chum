//! Which window the player is in, and whether Chum can stay open next to it.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, IsIconic, IsWindowVisible,
};

use crate::programs;

/// Parts of Windows that come in front only for a moment, or that lie below everything:
/// the desktop, the taskbar, Start and search, the quick settings, the task switcher and
/// the screenshot tool.
const WINDOWS_ITSELF: [&str; 14] = [
    "ControlCenterWindow",
    "ForegroundStaging",
    "MultitaskingViewFrame",
    "NotifyIconOverflowWindow",
    "Progman",
    "Shell_SecondaryTrayWnd",
    "Shell_TrayWnd",
    "TaskListThumbnailWnd",
    "TaskSwitcherWnd",
    "TopLevelWindowForOverflowXamlIsland",
    "Windows.UI.Core.CoreWindow",
    "WorkerW",
    "XamlExplorerHostIslandWindow",
    "XamlWindow",
];

/// The window with the keyboard. There is none for a moment while Windows switches.
pub fn window() -> Option<HWND> {
    // SAFETY: has no arguments.
    let front = unsafe { GetForegroundWindow() };
    (!front.is_invalid()).then_some(front)
}

/// Where the player went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// A part of Windows. The game can stay open.
    Windows,
    /// A program on another screen. The game can stay open.
    Beside,
    /// A program on the screen of the game, which would cover it.
    Below,
}

pub fn place(game: HWND, other: HWND) -> Place {
    // SAFETY: these only read, also from a window that is gone.
    unsafe {
        let mut class = [0; 128];
        let length = GetClassNameW(other, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..length]);
        let screen = |window| MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        judge(&class, screen(other) == screen(game), is_gone(other))
    }
}

fn judge(class: &str, same_screen: bool, is_gone: bool) -> Place {
    if WINDOWS_ITSELF.contains(&class) {
        Place::Windows
    } else if same_screen && !is_gone {
        Place::Below
    } else {
        Place::Beside
    }
}

/// Is this window closed, hidden or minimized?
pub fn is_gone(window: HWND) -> bool {
    // SAFETY: as above.
    unsafe { !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() }
}

/// A program on another screen that the player is in.
pub struct Beside {
    window: HWND,
    process: u32,
    /// All windows there were when the player went there.
    known: Vec<HWND>,
}

impl Beside {
    /// `None` for windows that come and go, like dialogs and the box of a launcher.
    pub fn new(window: HWND) -> Option<Self> {
        programs::open_window(window)?;
        Some(Self {
            window,
            process: programs::owner(window),
            known: programs::top_windows(),
        })
    }

    pub fn is(&self, window: HWND) -> bool {
        self.window == window
    }

    /// Did Windows choose `next` by itself, because the player closed or minimized the
    /// other program? A new window, or one of the same program, came for a reason.
    pub fn gave_way_to(&self, next: HWND) -> bool {
        is_gone(self.window) && self.known.contains(&next) && programs::owner(next) != self.process
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_program_on_the_same_screen_is_covered() {
        assert_eq!(judge("Chrome_WidgetWin_1", true, false), Place::Below);
        // A folder belongs to the same program as the desktop.
        assert_eq!(judge("CabinetWClass", true, false), Place::Below);
        assert_eq!(judge("Chrome_WidgetWin_1", false, false), Place::Beside);
        assert_eq!(judge("Chrome_WidgetWin_1", true, true), Place::Beside);
        // The desktop is one window over all screens.
        assert_eq!(judge("Progman", true, false), Place::Windows);
        assert_eq!(judge("Shell_TrayWnd", true, false), Place::Windows);
    }
}
