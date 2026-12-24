//! Chum: a shark over your desktop, and your open programs as fish.
//!
//! `chum` opens the game. `chum --demo 10` swims a fixed path for 10 seconds
//! without taking the mouse or keyboard, then prints how smooth it was. With `ocean` at
//! the end it does the same in front of the ocean.
//! `chum --only <path>` is for tests: only that program is shown and can be bitten.

#![windows_subsystem = "windows"]

mod bite;
mod debris;
mod demo;
mod front;
mod hunt;
mod ocean;
mod pace;
mod pose;
mod programs;
mod score;
mod settings;
mod sound;
mod sprite;
mod stage;
mod swim;
mod tank;
mod tray;
mod water;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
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
    GetAsyncKeyState, INPUT, INPUT_MOUSE, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    SendInput, UnregisterHotKey, VIRTUAL_KEY, VK_ESCAPE, VK_F9, VK_M, VK_O, VK_P, VK_Q,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowW, GetCursorPos, GetWindowThreadProcessId, HWND_TOPMOST, IsWindowVisible,
    MA_ACTIVATEANDEAT, MB_ICONERROR, MSG, MessageBoxW, PM_REMOVE, PeekMessageW, PostMessageW,
    RegisterClassW, RegisterWindowMessageW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetCursor,
    SetForegroundWindow, SetWindowPos, ShowWindow, WM_APP, WM_CLOSE, WM_DISPLAYCHANGE, WM_HOTKEY,
    WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_QUIT,
    WM_RBUTTONUP, WM_SETCURSOR, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    WaitMessage,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use bite::{News, Prey};
use debris::Debris;
use demo::{Demo, Mode};
use front::{Beside, Place};
use hunt::{Cue, Hunt};
use ocean::Ocean;
use pace::Pace;
use pose::Pose;
use programs::Id;
use score::Score;
use settings::Settings;
use sound::{Sound, Speaker};
use stage::{Card, Scene, Stage};
use swim::Swim;
use tank::{Catch, Tank};
use tray::{Choice, Icon, TRAY};
use water::Water;

const CLASS: PCWSTR = w!("ChumGame");
/// Sent by a second start of Chum: open the game that already runs.
const OPEN: u32 = WM_APP + 1;
const HOTKEY_TOGGLE: i32 = 1;
const HOTKEY_HIDE: i32 = 2;
const HOTKEY_QUIT: i32 = 3;
const HOTKEY_PRACTICE: i32 = 4;
const HOTKEY_MUTE: i32 = 5;
const HOTKEY_OCEAN: i32 = 6;
/// Keys that work while the game is open.
const KEYS: [(i32, VIRTUAL_KEY); 5] = [
    (HOTKEY_HIDE, VK_ESCAPE),
    (HOTKEY_QUIT, VK_Q),
    (HOTKEY_PRACTICE, VK_P),
    (HOTKEY_MUTE, VK_M),
    (HOTKEY_OCEAN, VK_O),
];

/// Shown while the player is in another program.
const WAITING: &str = "Waiting for you. Click here to go on";
const HINT_TIME: f32 = 5.0;
const HINT_FADE: f32 = 0.5;
const NOTICE_TIME: f32 = 2.5;
const VOLUME: f32 = 0.55;
/// Clicks do not bite for this long after the player comes, in seconds. The click that
/// opened Chum or came back to it can be a double click.
const SETTLE: f32 = 0.5;

/// What the window was told. The window procedure only writes these down and the main
/// loop acts on them, because Windows can call the procedure in the middle of other work.
#[derive(Clone, Copy, PartialEq)]
enum Wish {
    Open,
    Toggle,
    Hide,
    /// Practice on or off.
    Practice,
    /// Sound on or off.
    Mute,
    /// The ocean on or off.
    Ocean,
    /// The screens changed.
    Rebuild,
    /// Show the menu of the icon next to the clock.
    Menu,
    /// The taskbar started again and lost the icon.
    Icon,
    Quit,
}

thread_local! {
    static WISH: Cell<Option<Wish>> = const { Cell::new(None) };
    /// The player clicked here.
    static CLICK: Cell<Option<[f32; 2]>> = const { Cell::new(None) };
    /// The game is open, but the player is in another program.
    static AWAY: Cell<bool> = const { Cell::new(false) };
    /// The next release of the button on the icon ends a double click.
    static SECOND: Cell<bool> = const { Cell::new(false) };
    /// The message that Windows sends when the taskbar started again.
    static NEW_TASKBAR: Cell<u32> = const { Cell::new(0) };
}

fn wish(wish: Wish) {
    // Quit wins over everything that arrives in the same moment.
    WISH.with(|cell| {
        if cell.get() != Some(Wish::Quit) {
            cell.set(Some(wish));
        }
    });
}

/// What stays when the game hides, until Chum quits.
#[derive(Default)]
struct Session {
    /// For tests: the one program to show and to bite.
    only: Option<String>,
    settings: Settings,
    real_score: Score,
    practice_score: Score,
}

impl Session {
    fn score(&mut self) -> &mut Score {
        if self.settings.practice {
            &mut self.practice_score
        } else {
            &mut self.real_score
        }
    }

    /// Tests leave the settings of the player alone.
    fn save(&self) {
        if self.only.is_none() {
            self.settings.save();
        }
    }
}

struct Game {
    session: Rc<RefCell<Session>>,
    stage: Stage,
    swim: Swim,
    tank: Tank,
    water: Water,
    speaker: Option<Speaker>,
    seed: u64,
    /// A short text at the top, and the time it is there.
    notice: Option<(&'static str, f32)>,
    hunt: Hunt,
    /// The fish that the player clicked.
    goal: Option<Id>,
    /// What came of the bite in the fish that is in the mouth.
    verdict: Option<News>,
    debris: Debris,
    /// The water in front of the desktop. It is gone when it ran off.
    ocean: Option<Ocean>,
    /// A window with a question for the user.
    question: Option<(HWND, Id)>,
    /// Fish that have to come up again when the mouth is free, and if they hide.
    sick: Vec<(Id, Prey, bool)>,
    /// How full the belly looks. It runs after the real one.
    belly: f32,
    /// How hard the picture shakes, in pixels, and the time for it.
    shake: f32,
    /// Top left corner of the screen it plays on.
    origin: [i32; 2],
    /// Length of one screen refresh.
    refresh: f32,
    opened: Instant,
    pace: Pace,
    /// The window in front when the game opened: Chum, or another one if Windows refused.
    front: HWND,
    /// The player is in another program and the game waits.
    away: bool,
    /// The program on another screen the player is in.
    beside: Option<Beside>,
    /// When the player came, or came back.
    settled: Instant,
}

impl Game {
    /// Opens over the screen with the mouse on it.
    fn open(window: HWND, demo: bool, session: Rc<RefCell<Session>>) -> Result<Self> {
        let opened = Instant::now();
        // A click from before does not count.
        CLICK.set(None);
        AWAY.set(false);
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
            shark: Pose::shark(&swim, 0, 0.0, 0.0),
            shake: [0.0; 2],
            specks: &[],
            hint: None,
            warning: None,
            card: None,
            pop: None,
        })?;
        let seed = std::time::UNIX_EPOCH
            .elapsed()
            .map_or(1, |time| time.as_nanos() as u64);
        let tank = Tank::new(sprite::species(), stage.size, stage.scale, seed);
        let debris = Debris::new(stage.scale, seed);
        let ocean = session
            .borrow()
            .settings
            .ocean
            .then(|| Ocean::new(stage.size, stage.scale));
        let water = if demo {
            Water::demo()
        } else if session.borrow().settings.practice {
            Water::practice()
        } else {
            Water::real(session.borrow().only.clone())
        };
        // SAFETY: the window belongs to this thread.
        unsafe {
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            if !demo {
                come_to_front(window);
                take_keys(window);
            }
        }
        Ok(Self {
            stage,
            swim,
            tank,
            water,
            speaker: if demo { None } else { Speaker::new(seed) },
            seed,
            notice: None,
            session,
            hunt: Hunt::new(),
            goal: None,
            verdict: None,
            debris,
            ocean,
            question: None,
            sick: Vec::new(),
            belly: 0.0,
            shake: 0.0,
            origin: [left, top],
            refresh,
            opened,
            pace: Pace::new(refresh),
            front: front::window().unwrap_or_default(),
            away: false,
            beside: None,
            settled: Instant::now(),
        })
    }

    /// Notices when the player goes to another program or comes back. Says if the game has
    /// to hide, because it covers the window the player went to.
    fn has_to_hide(&mut self, window: HWND) -> bool {
        let Some(front) = front::window() else {
            return false;
        };
        if front == window {
            self.front = front;
            self.beside = None;
            if self.away {
                self.away = false;
                AWAY.set(false);
                self.settled = Instant::now();
                take_keys(window);
            }
            return false;
        }
        if self.front.is_invalid() {
            self.front = front;
        }
        // Windows did not let Chum come to the front, and the player went nowhere.
        if front == self.front && !self.away {
            return false;
        }
        match front::place(window, front) {
            // The player only closed or minimized the other program.
            Place::Below
                if self
                    .beside
                    .as_ref()
                    .is_some_and(|beside| beside.gave_way_to(front)) =>
            {
                self.beside = None;
                come_to_front(window);
                return false;
            }
            Place::Below => return true,
            Place::Beside if self.beside.as_ref().is_some_and(|it| it.is(front)) => {}
            Place::Beside => self.beside = Beside::new(front),
            Place::Windows => self.beside = None,
        }
        if !self.away {
            self.away = true;
            AWAY.set(true);
            // What the player types now is for the other program.
            give_keys_back(window);
        }
        false
    }

    fn close(self, window: HWND) {
        give_keys_back(window);
        // SAFETY: the window belongs to this thread.
        unsafe {
            let _ = ShowWindow(window, SW_HIDE);
        }
    }

    /// Switches between the real programs and made-up ones. Nothing is taken along:
    /// a bite can't start in one and end in the other.
    fn toggle_practice(&mut self) {
        let practice = {
            let mut session = self.session.borrow_mut();
            session.settings.practice = !session.settings.practice;
            session.save();
            session.settings.practice
        };
        self.water = if practice {
            Water::practice()
        } else {
            Water::real(self.session.borrow().only.clone())
        };
        self.tank = Tank::new(
            sprite::species(),
            self.stage.size,
            self.stage.scale,
            self.seed,
        );
        self.hunt = Hunt::new();
        self.verdict = None;
        self.sick.clear();
        self.say(if practice {
            "Practice: these programs are made up, nothing closes"
        } else {
            "For real: bites close your programs"
        });
    }

    fn toggle_sound(&mut self) {
        let muted = {
            let mut session = self.session.borrow_mut();
            session.settings.muted = !session.settings.muted;
            session.save();
            session.settings.muted
        };
        self.say(if muted { "Sound off" } else { "Sound on" });
    }

    /// The water rises, or runs off.
    fn toggle_ocean(&mut self) {
        let on = {
            let mut session = self.session.borrow_mut();
            session.settings.ocean = !session.settings.ocean;
            session.save();
            session.settings.ocean
        };
        if on && self.ocean.is_none() {
            self.ocean = Some(Ocean::new(self.stage.size, self.stage.scale));
        }
        if let Some(ocean) = &mut self.ocean {
            ocean.rises = on;
        }
        self.play(Sound::Whoosh, 0.7, 1.0);
    }

    fn say(&mut self, text: &'static str) {
        self.notice = Some((text, NOTICE_TIME));
    }

    /// `heft` is how big the fish is: big ones sound deeper.
    fn play(&mut self, sound: Sound, volume: f32, heft: f32) {
        if let Some(speaker) = &mut self.speaker
            && !self.session.borrow().settings.muted
        {
            speaker.play(sound, volume * VOLUME, 1.25 - 0.6 * heft);
        }
    }

    /// Bites where the player clicked, and reacts to what came of it.
    fn hunt(&mut self, seconds: f32) {
        let counts = self.settled.elapsed().as_secs_f32() > SETTLE && !self.water.is_demo();
        if let Some(place) = CLICK.take()
            && counts
            && self.hunt.lunge()
        {
            self.goal = self.tank.pick(place);
            self.play(Sound::Whoosh, 0.5, 0.4);
        }
        self.hear();
        let mouth = self.swim.mouth;
        let angle = self.swim.angle;
        let ahead = [angle.cos(), angle.sin()];
        let heft = self.tank.held().map_or(0.0, |fish| fish.kind.heft());
        match self.hunt.step(seconds) {
            None if self.hunt.is_resting() => self.digest(mouth, angle),
            None => {}
            Some(Cue::Miss) => self.play(Sound::Snap, 0.6, 0.4),
            Some(Cue::Chew) => self.play(Sound::Chew, 0.35, heft),
            Some(Cue::Reach) => {
                let caught = self.goal.and_then(|id| self.tank.catch(id, mouth, angle));
                if let Some((catch, bites)) = caught {
                    self.verdict = None;
                    let heft = self.tank.held().map_or(0.0, |fish| fish.kind.heft());
                    self.hunt.bite(bites, heft);
                    self.crumble(mouth, ahead);
                    match catch {
                        Catch::Ask(id) => self.water.ask(id),
                        Catch::Force(id, prey) => self.water.force(id, prey),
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
                    self.play(Sound::Gulp, 0.9, heft);
                    self.tank.swallow(verdict == News::Closed);
                    self.debris.bubbles(mouth, 5);
                    return;
                }
                self.hunt.spit();
                self.tank.spit(mouth, angle);
                self.debris.bubbles(mouth, 8);
                self.play(Sound::Spit, 0.9, heft);
                match verdict {
                    News::Refused(reason) => {
                        self.play(Sound::Clank, 0.7, 0.4);
                        self.tank.refuse(id, reason);
                    }
                    News::Stayed(prey) => self.tank.warn(id, prey, false),
                    News::Hid(prey) => self.tank.warn(id, prey, true),
                    News::Asking(_) | News::Closed | News::Shut => {}
                }
            }
            Some(Cue::GiveUp) => {
                self.play(Sound::Spit, 0.9, heft);
                self.hunt.spit();
                self.tank.spit(mouth, angle);
            }
        }
    }

    /// Takes in what came of the bites.
    fn hear(&mut self) {
        while let Some((id, news)) = self.water.news() {
            let held = self.tank.held().is_some_and(|fish| fish.id() == id);
            match news {
                // The player has to answer, whatever the shark is doing.
                News::Asking(window) => {
                    self.question = Some((HWND(window as _), id));
                    // It is not stubborn, it waits: the next bite must be polite.
                    if !held {
                        self.tank.release(id);
                    }
                }
                // It waits until everything is chewed.
                news if held => self.verdict = Some(news),
                News::Closed => self.tank.close(id),
                News::Hid(prey) if self.tank.is_eaten(id) => self.sick.push((id, prey, true)),
                News::Hid(prey) => self.tank.warn(id, prey, true),
                News::Stayed(prey) if self.tank.is_eaten(id) => {
                    self.sick.push((id, prey, false));
                }
                News::Shut | News::Stayed(_) | News::Refused(_) => {}
            }
        }
    }

    /// What the belly gives back: the bone of a program that ended, or a whole fish whose
    /// program still runs. Never both.
    fn digest(&mut self, mouth: [f32; 2], angle: f32) {
        if let Some((id, prey, hidden)) = self.sick.pop() {
            if self.tank.cough(id) {
                self.hunt.spit();
                self.play(Sound::Spit, 0.9, 0.5);
                self.debris.bubbles(mouth, 12);
                self.tank.spit(mouth, angle);
                self.tank.warn(id, prey, hidden);
            }
            return;
        }
        let Some(meal) = self.tank.digest() else {
            return;
        };
        let heft = meal.kind.heft();
        let big = heft > 0.6;
        self.play(Sound::Bone, 1.0, heft);
        if big {
            self.play(Sound::Burp, 1.0, heft - 0.3);
            self.hunt.spit();
            self.shake = self.stage.scale * heft;
        }
        self.debris
            .bone(mouth, [angle.cos(), angle.sin()], meal.kind);
        self.debris.bubbles(mouth, 8 + (heft * 30.0) as usize);
        self.session
            .borrow_mut()
            .score()
            .eat(&meal.name, meal.memory, mouth, big);
    }

    /// This fish gets out of the mouth, because its program waits for an answer.
    fn let_go(&mut self, id: Id) {
        if let Some(fish) = self.tank.held().filter(|fish| fish.id() == id) {
            let heft = fish.kind.heft();
            self.verdict = None;
            self.hunt.spit();
            self.tank.spit(self.swim.mouth, self.swim.angle);
            self.play(Sound::Spit, 0.9, heft);
        }
    }

    /// The teeth go through the fish.
    fn crumble(&mut self, mouth: [f32; 2], ahead: [f32; 2]) {
        let Some(fish) = self.tank.held() else {
            return;
        };
        let (heft, colors) = (fish.kind.heft(), fish.crumbs());
        self.debris.crumbs(mouth, ahead, &colors, heft);
        self.debris.bubbles(mouth, 2 + (heft * 6.0) as usize);
        self.play(Sound::Crunch, 0.75 + 0.35 * heft, heft);
        // Only the big ones are felt.
        self.shake = self.stage.scale * (heft - 0.35).max(0.0) * 2.6;
    }

    fn frame(&mut self, target: [f32; 2], seconds: f32, hint: Option<&str>) -> Result<()> {
        // The shark throws itself at the fish that was clicked.
        let aim = if self.hunt.is_lunging() {
            self.goal.and_then(|id| self.tank.aim(id))
        } else {
            None
        };
        let own_seconds = seconds * self.hunt.tempo();
        self.swim.step(aim.unwrap_or(target), own_seconds);
        self.water.step(seconds);
        if let Some(programs) = self.water.programs() {
            self.tank.update(&programs);
        }
        self.hunt(seconds);
        self.tank
            .step(own_seconds.min(seconds), self.swim.mouth, self.swim.angle);
        self.debris.step(seconds);
        if let Some(ocean) = &mut self.ocean {
            if let Some(picture) = ocean.step(seconds) {
                self.stage.show_ocean(Some(picture))?;
            }
            if ocean.is_dry() {
                self.ocean = None;
                self.stage.show_ocean(None)?;
            }
        }
        self.belly += (self.tank.belly() - self.belly) * swim::ease(9.0, seconds);
        self.shake *= (-9.0 * seconds).exp();
        let time = self.opened.elapsed().as_secs_f32();
        let shake = [
            self.shake * (time * 95.0).sin(),
            self.shake * (time * 71.0).cos(),
        ];
        let mut session = self.session.borrow_mut();
        let practice = session.settings.practice;
        let score = session.score();
        score.step(seconds);
        let score = &*score;
        self.notice = self
            .notice
            .map(|(text, left)| (text, left - seconds))
            .filter(|(_, left)| *left > 0.0);

        let left = HINT_TIME - self.opened.elapsed().as_secs_f32();
        let hint = hint
            .filter(|_| left > 0.0)
            .map(|hint| (hint, (left / HINT_FADE).min(1.0)));
        let notice = self
            .notice
            .map(|(text, left)| (text, (left / HINT_FADE).min(1.0)));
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
            shark: Pose::shark(&self.swim, self.hunt.jaw(), self.hunt.stretch(), self.belly),
            shake,
            hint: if self.away {
                Some((WAITING, 1.0))
            } else {
                notice.or(hint)
            },
            warning: self.tank.warning(),
            card: (!self.water.is_demo() && (practice || !score.is_empty())).then(|| Card {
                title: if practice {
                    "PRACTICE, NOTHING CLOSES (P: for real)"
                } else {
                    "RAM EATEN, ROUGHLY"
                },
                number: score.eaten(),
                details: score.details(),
                flash: score.flash(),
                practice,
            }),
            pop: score.pop(self.stage.scale),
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
    let session = Rc::new(RefCell::new(Session {
        settings: if only.is_some() {
            Settings {
                practice: false,
                muted: false,
                ocean: false,
            }
        } else if let Some(demo) = &demo {
            Settings {
                ocean: demo.ocean,
                ..Default::default()
            }
        } else {
            Settings::load()
        },
        only,
        ..Default::default()
    }));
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

    if demo.is_none() {
        std::thread::spawn(sound::prepare);
    }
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
        "Click bite  |  P practice or real  |  O ocean  |  M mute  |  Esc hide  |  Ctrl+Shift+F9 show  |  Q quit"
    } else {
        "Click bite  |  P practice or real  |  O ocean  |  M mute  |  Esc hide  |  icon by the clock to show  |  Q quit"
    };

    // SAFETY: the text is valid for the call.
    NEW_TASKBAR.set(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    let icon = demo.is_none().then(|| Icon::new(window));
    let mut game = Some(Game::open(window, demo.is_some(), session.clone())?);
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
            Some(Wish::Open) if game.is_none() => game = reopen(window, &session),
            Some(Wish::Open) => come_to_front(window),
            Some(Wish::Menu) => {
                let before = front::window();
                come_to_front(window);
                match tray::menu(window, game.is_some(), has_hotkey) {
                    Some(Choice::Toggle) => wish(Wish::Toggle),
                    Some(Choice::Quit) => wish(Wish::Quit),
                    None => {}
                }
                // A hidden window must not keep the keyboard. If the player clicked into
                // another program, that one already has it.
                if game.is_none()
                    && front::window() == Some(window)
                    && let Some(before) = before
                {
                    come_to_front(before);
                }
                continue;
            }
            Some(Wish::Icon) => {
                if let Some(icon) = &icon {
                    icon.show();
                }
            }
            Some(Wish::Toggle) => {
                game = match game.take() {
                    Some(open) => {
                        open.close(window);
                        None
                    }
                    None => reopen(window, &session),
                };
                WISH.set(None);
            }
            Some(Wish::Hide) if demo.is_none() => {
                if let Some(open) = game.take() {
                    open.close(window);
                }
            }
            Some(Wish::Practice) if demo.is_none() => {
                if let Some(open) = &mut game {
                    open.toggle_practice();
                }
            }
            Some(Wish::Mute) if demo.is_none() => {
                if let Some(open) = &mut game {
                    open.toggle_sound();
                }
            }
            Some(Wish::Ocean) if demo.is_none() => {
                if let Some(open) = &mut game {
                    open.toggle_ocean();
                }
            }
            Some(Wish::Rebuild) if demo.is_none() => {
                if let Some(open) = game.take() {
                    let away = open.away;
                    open.close(window);
                    // Do not pull the player out of a game that just changed the screen.
                    if !away {
                        game = reopen(window, &session);
                    }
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
        if demo.is_none() && on_release.is_none() && open.has_to_hide(window) {
            wish(Wish::Hide);
            continue;
        }
        if !open.stage.wait() && !open.stage.is_lost() {
            continue;
        }
        let seconds = open.pace.next();
        if open.pace.was_paused() {
            open.tank.forget_warnings();
        }
        let target = match &mut demo {
            Some(demo) => match demo.next(seconds) {
                Some(target) => target,
                None => break,
            },
            None => {
                let [x, y] = mouse();
                // The shark waits at the edge while the mouse is on another screen.
                let at = |axis: usize, mouse: i32| {
                    ((mouse - open.origin[axis]) as f32).clamp(0.0, open.stage.size[axis])
                };
                [at(0, x), at(1, y)]
            }
        };
        let hint = demo.is_none().then_some(hint);
        let drawn = open.frame(target, seconds, hint);
        if let Some((question, id)) = open.question.take() {
            // Step aside, so the player can answer it.
            come_to_front(question);
            if front::window() == Some(question) && front::place(window, question) == Place::Beside
            {
                open.let_go(id);
                continue;
            }
            if let Some(open) = game.take() {
                open.close(window);
            }
            continue;
        }
        if drawn.is_err() {
            // The graphics card was reset. Start again with a new stage.
            let away = open.away;
            if let Some(open) = game.take() {
                open.close(window);
            }
            if demo.is_some() {
                break;
            }
            if away {
                continue;
            }
            std::thread::sleep(Duration::from_millis(500));
            game = reopen(window, &session);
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

/// Makes the keys of the game work, even if Windows does not give it the keyboard.
fn take_keys(window: HWND) {
    for (id, key) in KEYS {
        // SAFETY: the window belongs to this thread.
        unsafe {
            let _ = RegisterHotKey(Some(window), id, MOD_NOREPEAT, key.0 as u32);
        }
    }
}

fn give_keys_back(window: HWND) {
    for (id, _) in KEYS {
        // SAFETY: the window belongs to this thread.
        unsafe {
            let _ = UnregisterHotKey(Some(window), id);
        }
    }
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
fn reopen(window: HWND, session: &Rc<RefCell<Session>>) -> Option<Game> {
    let game = Game::open(window, false, session.clone()).ok();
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
        WM_HOTKEY if w.0 as i32 == HOTKEY_PRACTICE => wish(Wish::Practice),
        WM_HOTKEY if w.0 as i32 == HOTKEY_MUTE => wish(Wish::Mute),
        WM_HOTKEY if w.0 as i32 == HOTKEY_OCEAN => wish(Wish::Ocean),
        // Typed after the menu of the icon closed, and not meant for a hidden game.
        // SAFETY: only reads.
        WM_KEYDOWN if !unsafe { IsWindowVisible(window) }.as_bool() => {}
        WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => wish(Wish::Hide),
        WM_KEYDOWN if w.0 == VK_Q.0 as usize => wish(Wish::Quit),
        // Bit 30: the key was down before, so this only repeats it.
        WM_KEYDOWN if l.0 >> 30 & 1 == 1 => {}
        WM_KEYDOWN if w.0 == VK_P.0 as usize => wish(Wish::Practice),
        WM_KEYDOWN if w.0 == VK_M.0 as usize => wish(Wish::Mute),
        WM_KEYDOWN if w.0 == VK_O.0 as usize => wish(Wish::Ocean),
        // A click that only comes back to the game does not bite.
        WM_MOUSEACTIVATE if AWAY.get() => return LRESULT(MA_ACTIVATEANDEAT as isize),
        // The second half of a double click would undo the first.
        TRAY if l.0 as u32 == WM_LBUTTONDBLCLK => SECOND.set(true),
        TRAY if l.0 as u32 == WM_LBUTTONUP => {
            if !SECOND.take() {
                wish(Wish::Toggle);
            }
        }
        TRAY if l.0 as u32 == WM_RBUTTONUP => wish(Wish::Menu),
        TRAY => {}
        _ if message == NEW_TASKBAR.get() => wish(Wish::Icon),
        WM_DISPLAYCHANGE => wish(Wish::Rebuild),
        WM_CLOSE => wish(Wish::Quit),
        // A fast second click comes as a double click only in windows that ask for it.
        WM_LBUTTONDOWN => {
            // Two signed 16-bit numbers: across and down.
            let [x, y] = [l.0 as i16, (l.0 >> 16) as i16];
            CLICK.set(Some([x as f32, y as f32]));
        }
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

/// Left, top, width and height of the free part of a screen, and the length of one refresh in seconds.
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
    // Without the taskbar, so that it can still be used.
    let area = info.monitorInfo.rcWork;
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
