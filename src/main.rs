//! Chum: a shark over your desktop, and your open programs as fish.
//!
//! `chum` opens the game. `chum --demo 10` swims a fixed path for 10 seconds
//! without taking the mouse or keyboard, then prints how smooth it was.
//! `chum --only <path>` is for tests: only that program is shown and can be bitten.

#![windows_subsystem = "windows"]

mod bite;
mod debris;
mod demo;
mod hunt;
mod pace;
mod pose;
mod programs;
mod sprite;
mod stage;
mod swim;
mod tank;

use std::cell::Cell;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, HMONITOR,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MONITORINFOEXW, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, HOT_KEY_MODIFIERS, INPUT, INPUT_MOUSE, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    RegisterHotKey, SendInput, UnregisterHotKey, VK_ESCAPE, VK_F9, VK_Q,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowW, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, HWND_TOPMOST,
    MB_ICONERROR, MSG, MessageBoxW, PM_REMOVE, PeekMessageW, PostMessageW, RegisterClassW, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetCursor, SetForegroundWindow, SetWindowPos, ShowWindow,
    WM_APP, WM_CLOSE, WM_DISPLAYCHANGE, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_QUIT,
    WM_SETCURSOR, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WaitMessage,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use bite::{Jaws, News};
use debris::Debris;
use demo::{Demo, Mode};
use hunt::{Cue, Hunt};
use pace::Pace;
use pose::Pose;
use programs::Scanner;
use stage::{Scene, Stage};
use swim::Swim;
use tank::{Catch, Tank};

const CLASS: PCWSTR = w!("ChumGame");
/// Sent by a second start of Chum: open the game that already runs.
const OPEN: u32 = WM_APP + 1;
const HOTKEY_TOGGLE: i32 = 1;
const HOTKEY_HIDE: i32 = 2;
const HOTKEY_QUIT: i32 = 3;

const HINT_TIME: f32 = 5.0;
const HINT_FADE: f32 = 0.5;

/// What the window was told. The window procedure only writes these down and the main
/// loop acts on them, because Windows can call the procedure in the middle of other work.
#[derive(Clone, Copy, PartialEq)]
enum Wish {
    Open,
    Toggle,
    Hide,
    /// The screens changed.
    Rebuild,
    Quit,
}

thread_local! {
    static WISH: Cell<Option<Wish>> = const { Cell::new(None) };
    /// The player clicked.
    static CLICK: Cell<bool> = const { Cell::new(false) };
}

fn wish(wish: Wish) {
    // Quit wins over everything that arrives in the same moment.
    WISH.with(|cell| {
        if cell.get() != Some(Wish::Quit) {
            cell.set(Some(wish));
        }
    });
}

struct Game {
    stage: Stage,
    swim: Swim,
    tank: Tank,
    /// Looks for open programs. The demo has a fixed set instead.
    scanner: Option<Scanner>,
    jaws: Jaws,
    hunt: Hunt,
    /// What came of the bite in the fish that is in the mouth.
    verdict: Option<News>,
    debris: Debris,
    /// A window with a question for the user.
    question: Option<HWND>,
    /// Top left corner of the screen it plays on.
    origin: [i32; 2],
    /// Length of one screen refresh.
    refresh: f32,
    opened: Instant,
    pace: Pace,
    /// The window in front when the game opened: Chum, or another one if Windows refused.
    front: HWND,
}

impl Game {
    /// Opens over the screen with the mouse on it.
    fn open(window: HWND, demo: bool, only: Option<String>) -> Result<Self> {
        let opened = Instant::now();
        // A click from before does not count.
        CLICK.set(false);
        let mouse = mouse();
        // SAFETY: plain Win32 calls with valid arguments.
        let (monitor, screen, refresh) = unsafe {
            let monitor = MonitorFromPoint(
                POINT {
                    x: mouse[0],
                    y: mouse[1],
                },
                MONITOR_DEFAULTTOPRIMARY,
            );
            let (screen, refresh) = screen(monitor)?;
            (monitor, screen, refresh)
        };
        let [left, top, width, height] = screen;
        // SAFETY: the window belongs to this thread.
        unsafe {
            SetWindowPos(
                window,
                Some(HWND_TOPMOST),
                left,
                top,
                width,
                height,
                SWP_NOACTIVATE,
            )?;
        }
        let stage = Stage::new(window, monitor, width as u32, height as u32)?;
        // It swims in from the left edge, at the height of the mouse.
        let swim = Swim::new([-20.0, (mouse[1] - top) as f32]);
        // The first frame is ready before the window shows, so nothing flashes.
        // Every frame needs a wait before it, or one more than planned sits in the queue
        // and the shark lags behind the mouse.
        stage.wait();
        stage.draw(&Scene {
            fish: Vec::new(),
            labels: Vec::new(),
            shark: Pose::shark(&swim, 0, 0.0),
            specks: &[],
            hint: None,
            warning: None,
        })?;
        let seed = std::time::UNIX_EPOCH
            .elapsed()
            .map_or(1, |time| time.as_nanos() as u64);
        let mut tank = Tank::new(sprite::species(), stage.size, stage.scale, seed);
        let debris = Debris::new(stage.scale, seed);
        let scanner = if demo {
            tank.update(&Demo::programs());
            None
        } else {
            Some(Scanner::start(only.clone()))
        };
        // SAFETY: the window belongs to this thread.
        unsafe {
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            if !demo {
                come_to_front(window);
                // Windows can refuse to give us the keyboard. These keys work anyway.
                for (id, key) in [(HOTKEY_HIDE, VK_ESCAPE), (HOTKEY_QUIT, VK_Q)] {
                    let _ = RegisterHotKey(Some(window), id, HOT_KEY_MODIFIERS(0), key.0 as u32);
                }
            }
        }
        Ok(Self {
            stage,
            swim,
            tank,
            scanner,
            jaws: Jaws::new(only),
            hunt: Hunt::new(),
            verdict: None,
            debris,
            question: None,
            origin: [left, top],
            refresh,
            opened,
            pace: Pace::new(refresh),
            // SAFETY: has no arguments.
            front: unsafe { GetForegroundWindow() },
        })
    }

    /// True when the player went to another window.
    fn is_left(&mut self, window: HWND) -> bool {
        // SAFETY: has no arguments.
        let front = unsafe { GetForegroundWindow() };
        if front == window || self.front.is_invalid() {
            self.front = front;
        }
        // No window is in front for a moment while Windows switches.
        !front.is_invalid() && front != self.front
    }

    fn close(self, window: HWND) {
        // SAFETY: the window belongs to this thread.
        unsafe {
            for id in [HOTKEY_HIDE, HOTKEY_QUIT] {
                let _ = UnregisterHotKey(Some(window), id);
            }
            let _ = ShowWindow(window, SW_HIDE);
        }
    }

    /// Bites where the player clicked, and reacts to what came of it.
    fn hunt(&mut self, seconds: f32) {
        // The demo has only made-up programs.
        if CLICK.take() && self.scanner.is_some() {
            self.hunt.lunge();
        }
        self.hear();
        let mouth = self.swim.mouth;
        let angle = self.swim.angle;
        let ahead = [angle.cos(), angle.sin()];
        match self.hunt.step(seconds) {
            None => {}
            Some(Cue::Reach) => {
                if let Some((catch, bites)) = self.tank.catch(mouth, angle) {
                    self.verdict = None;
                    self.hunt.bite(bites);
                    self.crumble(mouth, ahead);
                    match catch {
                        Catch::Ask(id) => self.jaws.ask(id),
                        Catch::Force(id, prey) => self.jaws.force(id, prey),
                    }
                }
            }
            Some(Cue::Bite) => {
                self.tank.chomp();
                self.crumble(mouth, ahead);
            }
            Some(Cue::Decide) => {
                let id = self.tank.held().map(|fish| fish.id());
                let (Some(verdict), Some(id)) = (self.verdict.take(), id) else {
                    return;
                };
                if matches!(verdict, News::Closed | News::Shut) {
                    self.hunt.gulp();
                    self.tank.swallow();
                    self.debris.bone(mouth, ahead);
                    self.debris.bubbles(mouth, 14);
                    return;
                }
                self.hunt.spit();
                self.tank.spit(mouth, angle);
                self.debris.bubbles(mouth, 8);
                match verdict {
                    News::Refused(reason) => self.tank.refuse(id, reason),
                    News::Stayed(prey) => self.tank.warn(id, prey, false),
                    News::Hid(prey) => self.tank.warn(id, prey, true),
                    News::Asking(_) | News::Closed | News::Shut => {}
                }
            }
            Some(Cue::GiveUp) => {
                self.hunt.spit();
                self.tank.spit(mouth, angle);
            }
        }
    }

    /// Takes in what came of the bites.
    fn hear(&mut self) {
        while let Some((id, news)) = self.jaws.news() {
            let held = self.tank.held().is_some_and(|fish| fish.id() == id);
            match news {
                // The player has to answer, whatever the shark is doing.
                News::Asking(window) => self.question = Some(HWND(window as _)),
                // It waits until everything is chewed.
                news if held => self.verdict = Some(news),
                News::Closed | News::Shut => self.tank.leave(id),
                News::Hid(prey) => self.tank.warn(id, prey, true),
                News::Stayed(_) | News::Refused(_) => {}
            }
        }
    }

    fn crumble(&mut self, mouth: [f32; 2], ahead: [f32; 2]) {
        if let Some(fish) = self.tank.held() {
            self.debris.crumbs(mouth, ahead, &fish.crumbs(), 22);
            self.debris.bubbles(mouth, 4);
        }
    }

    fn frame(&mut self, target: [f32; 2], seconds: f32, hint: Option<&str>) -> Result<()> {
        // The shark throws itself at the fish under the mouse.
        let aim = if self.hunt.is_lunging() {
            self.tank.aim(target)
        } else {
            None
        };
        let own_seconds = seconds * self.hunt.tempo();
        self.swim.step(aim.unwrap_or(target), own_seconds);
        if let Some(programs) = self.scanner.as_ref().and_then(Scanner::take) {
            self.tank.update(&programs);
        }
        self.hunt(seconds);
        self.tank
            .step(own_seconds.min(seconds), self.swim.mouth, self.swim.angle);
        self.debris.step(seconds);

        let left = HINT_TIME - self.opened.elapsed().as_secs_f32();
        let hint = hint
            .filter(|_| left > 0.0)
            .map(|hint| (hint, (left / HINT_FADE).min(1.0)));
        let fish = &self.tank.fish;
        self.stage.draw(&Scene {
            fish: fish
                .iter()
                .filter(|fish| fish.is_visible())
                .map(Pose::fish)
                .chain(self.debris.bones.iter().map(Pose::bone))
                .collect(),
            specks: &self.debris.specks,
            labels: fish
                .iter()
                .filter(|fish| fish.is_free())
                .map(|fish| (fish.text(), self.tank.label_place(fish), fish.is_warning()))
                .collect(),
            shark: Pose::shark(&self.swim, self.hunt.jaw(), self.hunt.stretch()),
            hint,
            warning: self.tank.warning(),
        })
    }
}

fn main() {
    let (demo, only) = match Mode::from_args(std::env::args().skip(1)) {
        Ok(Mode::Game(only)) => (None, only),
        Ok(Mode::Demo(demo)) => (Some(demo), None),
        Err(message) => return complain(&message),
    };
    if let Err(error) = run(demo, only) {
        complain(&format!("Chum can't start.\n\n{}", error.message()));
    }
}

fn complain(message: &str) {
    // SAFETY: both strings live until the call returns.
    unsafe {
        MessageBoxW(None, &HSTRING::from(message), w!("Chum"), MB_ICONERROR);
    }
}

fn run(mut demo: Option<Demo>, only: Option<String>) -> Result<()> {
    // SAFETY: called once, before any window exists.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    // The name stays taken until this program ends.
    // SAFETY: plain Win32 calls; `GetLastError` follows directly.
    let _only_one = if demo.is_none() {
        let mutex = unsafe { CreateMutexW(None, false, w!("ChumGameIsRunning"))? };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            open_running_game();
            return Ok(());
        }
        Some(mutex)
    } else {
        None
    };

    let window = create_window(demo.is_some())?;
    // SAFETY: the window belongs to this thread.
    let has_hotkey = demo.is_none()
        && unsafe {
            RegisterHotKey(
                Some(window),
                HOTKEY_TOGGLE,
                MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
                VK_F9.0 as u32,
            )
            .is_ok()
        };
    let hint = if has_hotkey {
        "Click bite  |  Esc hide  |  Ctrl+Shift+F9 show  |  Q quit"
    } else {
        "Click bite  |  Esc hide  |  start Chum again to show  |  Q quit"
    };

    let mut game = Some(Game::open(window, demo.is_some(), only.clone())?);
    WISH.set(None);
    // Hide or quit, asked for with a key that is still down.
    let mut on_release = None;
    loop {
        if !pump_messages() {
            wish(Wish::Quit);
        }
        let mut next = WISH.take().or(on_release.take());
        // Windows sends a held key to whatever is in front. Stay until it is released,
        // or the program below gets the rest of it.
        if matches!(next, Some(Wish::Hide | Wish::Quit)) && game.is_some() && closing_key_is_down()
        {
            on_release = next.take();
        }
        match next {
            Some(Wish::Quit) => break,
            Some(Wish::Open) if game.is_none() => game = reopen(window, &only),
            Some(Wish::Toggle) => {
                game = match game.take() {
                    Some(open) => {
                        open.close(window);
                        None
                    }
                    None => reopen(window, &only),
                };
                WISH.set(None);
            }
            Some(Wish::Hide) if demo.is_none() => {
                if let Some(open) = game.take() {
                    open.close(window);
                }
            }
            Some(Wish::Rebuild) if demo.is_none() => {
                if let Some(open) = game.take() {
                    open.close(window);
                    game = reopen(window, &only);
                    WISH.set(None);
                }
            }
            _ => {}
        }

        let Some(open) = &mut game else {
            // SAFETY: sleeps until the next message; uses no CPU.
            unsafe { WaitMessage()? };
            continue;
        };
        if demo.is_none() && on_release.is_none() && open.is_left(window) {
            wish(Wish::Hide);
            continue;
        }
        if !open.stage.wait() && !open.stage.is_lost() {
            continue;
        }
        let seconds = open.pace.next();
        let target = match &mut demo {
            Some(demo) => match demo.next(seconds) {
                Some(target) => target,
                None => break,
            },
            None => {
                let [x, y] = mouse();
                [(x - open.origin[0]) as f32, (y - open.origin[1]) as f32]
            }
        };
        let hint = demo.is_none().then_some(hint);
        let drawn = open.frame(target, seconds, hint);
        if let Some(question) = open.question.take() {
            // Step aside, so the player can answer it.
            come_to_front(question);
            if let Some(open) = game.take() {
                open.close(window);
            }
            continue;
        }
        if drawn.is_err() {
            // The graphics card was reset. Start again with a new stage.
            if let Some(open) = game.take() {
                open.close(window);
            }
            if demo.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
            game = reopen(window, &only);
            WISH.set(None);
        }
    }

    if let Some(open) = game.take() {
        if let Some(demo) = &demo {
            println!("{}", demo.report(open.refresh));
        }
        open.close(window);
    }
    // SAFETY: the window belongs to this thread.
    unsafe { DestroyWindow(window) }
}

/// Puts a window in front and gives it the keyboard.
fn come_to_front(window: HWND) {
    // Windows only lets the program with the latest input do this. An empty mouse event,
    // which moves and clicks nothing, makes that us. PowerToys does the same.
    let nothing = INPUT {
        r#type: INPUT_MOUSE,
        ..Default::default()
    };
    // SAFETY: the size matches the structure; a window that is gone only makes this fail.
    unsafe {
        SendInput(&[nothing], size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(window);
    }
}

/// Opens the game again. If that fails it stays hidden; the hotkey tries again.
fn reopen(window: HWND, only: &Option<String>) -> Option<Game> {
    let game = Game::open(window, false, only.clone()).ok();
    if game.is_none() {
        // SAFETY: the window belongs to this thread.
        unsafe {
            let _ = ShowWindow(window, SW_HIDE);
        }
    }
    game
}

/// Tells the Chum that already runs to show itself.
fn open_running_game() {
    // SAFETY: plain Win32 calls; a window that closes in between only makes them fail.
    unsafe {
        if let Ok(window) = FindWindowW(CLASS, None) {
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            // Pass on the right to come to the front.
            let _ = AllowSetForegroundWindow(process);
            let _ = PostMessageW(Some(window), OPEN, WPARAM(0), LPARAM(0));
        }
    }
}

fn create_window(demo: bool) -> Result<HWND> {
    let mut style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP;
    let class = if demo {
        // The demo only shows itself: clicks and keys go to the programs below.
        style |= WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        w!("ChumDemo")
    } else {
        CLASS
    };
    // SAFETY: the class and its procedure live as long as the program.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        });
        CreateWindowExW(
            style,
            class,
            w!("Chum"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

/// Handles all waiting messages. Returns false when the program must end.
fn pump_messages() -> bool {
    let mut message = MSG::default();
    // SAFETY: `message` is valid for the calls.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                return false;
            }
            DispatchMessageW(&message);
        }
    }
    true
}

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        OPEN => wish(Wish::Open),
        WM_HOTKEY if w.0 as i32 == HOTKEY_TOGGLE => wish(Wish::Toggle),
        WM_HOTKEY if w.0 as i32 == HOTKEY_HIDE => wish(Wish::Hide),
        WM_HOTKEY if w.0 as i32 == HOTKEY_QUIT => wish(Wish::Quit),
        WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => wish(Wish::Hide),
        WM_KEYDOWN if w.0 == VK_Q.0 as usize => wish(Wish::Quit),
        WM_DISPLAYCHANGE => wish(Wish::Rebuild),
        WM_CLOSE => wish(Wish::Quit),
        // A fast second click comes as a double click only in windows that ask for it.
        WM_LBUTTONDOWN => CLICK.set(true),
        // The shark is the mouse pointer.
        WM_SETCURSOR => unsafe {
            SetCursor(None);
            return LRESULT(1);
        },
        // SAFETY: passes on exactly what Windows sent.
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

fn closing_key_is_down() -> bool {
    [VK_ESCAPE, VK_Q]
        .into_iter()
        // SAFETY: only reads the state of a key. The top bit means "down now".
        .any(|key| unsafe { GetAsyncKeyState(key.0 as i32) } < 0)
}

fn mouse() -> [i32; 2] {
    let mut point = POINT::default();
    // SAFETY: `point` is valid for the call. On failure it stays at 0, 0.
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    [point.x, point.y]
}

/// Left, top, width and height of a screen, and the length of one refresh in seconds.
unsafe fn screen(monitor: HMONITOR) -> Result<([i32; 4], f32)> {
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: both structures carry their size and live until the calls return.
    unsafe {
        GetMonitorInfoW(monitor, (&raw mut info).cast()).ok()?;
        let _ = EnumDisplaySettingsW(
            PCWSTR(info.szDevice.as_ptr()),
            ENUM_CURRENT_SETTINGS,
            &mut mode,
        );
    }
    let area = info.monitorInfo.rcMonitor;
    // Windows reports 0 or 1 for "the default rate".
    let rate = if mode.dmDisplayFrequency > 1 {
        mode.dmDisplayFrequency
    } else {
        60
    };
    Ok((
        [
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
        ],
        1.0 / rate as f32,
    ))
}
