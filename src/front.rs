//! Which window the player is in, and whether Chum can stay open next to it.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, IsIconic, IsWindowVisible,
};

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

/// Can the game stay open while the player is in `other`? Not if `other` is a program on
/// the screen of the game: the game would cover it.
pub fn can_stay(game: HWND, other: HWND) -> bool {
    // SAFETY: these only read, also from a window that is gone.
    unsafe {
        let mut class = [0; 128];
        let length = GetClassNameW(other, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..length]);
        let screen = |window| MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let is_seen = IsWindowVisible(other).as_bool() && !IsIconic(other).as_bool();
        !covers(&class, screen(other) == screen(game), is_seen)
    }
}

fn covers(class: &str, same_screen: bool, is_seen: bool) -> bool {
    same_screen && is_seen && !WINDOWS_ITSELF.contains(&class)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_program_on_the_same_screen_is_covered() {
        assert!(covers("Chrome_WidgetWin_1", true, true));
        // A folder belongs to the same program as the desktop.
        assert!(covers("CabinetWClass", true, true));
        assert!(!covers("Chrome_WidgetWin_1", false, true));
        assert!(!covers("Chrome_WidgetWin_1", true, false));
        // The desktop is one window over all screens.
        assert!(!covers("Progman", true, true));
        assert!(!covers("Shell_TrayWnd", true, true));
    }
}
