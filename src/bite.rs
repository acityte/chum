//! Closing programs. This is the only file that touches another program.
//!
//! The first bite asks: it sends the message that the X of a window sends. Only a second
//! bite, after a warning, ends the processes. Every bite looks again at what it is about to
//! close, because the list of fish can be two seconds old.

use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WAIT_TIMEOUT, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Threading::{
    GetProcessInformation, OpenProcess, OpenProcessToken, PROCESS_ACCESS_RIGHTS,
    PROCESS_PROTECTION_LEVEL_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE, PROTECTION_LEVEL_NONE, ProcessProtectionLevelInfo, TerminateProcess,
    WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{GW_ENABLEDPOPUP, GetWindow, PostMessageW, WM_CLOSE};

use crate::programs::{self, Com, Id, Owned, Target};

/// How long a program has to close before its fish slips away.
const GRIP: Duration = Duration::from_millis(2500);
/// How long to keep watching after that. A slow program can still close or ask.
const WATCH: Duration = Duration::from_secs(12);
/// Windows that blink are not gone. After the second time it is in the tray.
const GONE: Duration = Duration::from_millis(250);
const TRAY: Duration = Duration::from_secs(6);
const LOOK: Duration = Duration::from_millis(50);

/// Words in the path of software that protects the PC or a game. Never bitten.
const GUARDS: [&str; 40] = [
    "avast",
    "avg",
    "avira",
    "battleye",
    "beservice",
    "bitdefender",
    "carbonblack",
    "clamav",
    "clamwin",
    "comodo",
    "crowdstrike",
    "cylance",
    "defender",
    "drweb",
    "easyanticheat",
    "emsisoft",
    "eset",
    "faceit",
    "faceitclient",
    "fsecure",
    "gdata",
    "glasswire",
    "kaspersky",
    "malwarebytes",
    "mbam",
    "mcafee",
    "msmpeng",
    "norton",
    "panda",
    "securityhealthsystray",
    "sentinelone",
    "simplewall",
    "sophos",
    "symantec",
    "trendmicro",
    "vanguard",
    "vgc",
    "vgtray",
    "webroot",
    "zonealarm",
];

/// The processes of one program, as they were at the first bite. A second bite ends these
/// and no others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prey(Vec<Id>);

/// What came of a bite.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// Not edible, and why. Reads as "<name> <reason>".
    Refused(&'static str),
    Closed,
    /// Its windows are gone. It may need a moment to end, or it stays in the tray.
    Shut,
    /// It has a question for the user, in this window.
    Asking(isize),
    /// Its window is still open.
    Stayed(Prey),
    /// Its windows are gone for a while but it still runs.
    Hid(Prey),
}

/// Bites on threads of their own, so the picture never waits.
pub struct Jaws {
    /// For tests: the one program that may be bitten.
    only: Option<String>,
    send: Sender<(Id, News)>,
    news: Receiver<(Id, News)>,
}

impl Jaws {
    pub fn new(only: Option<String>) -> Self {
        let (send, news) = mpsc::channel();
        Self { only, send, news }
    }

    /// Asks a program to close.
    pub fn ask(&self, id: Id) {
        let (only, send) = (self.only.clone(), self.send.clone());
        std::thread::spawn(move || {
            ask(id, only.as_deref(), |news| {
                let _ = send.send((id, news));
            });
        });
    }

    /// Ends a program. Work that is not saved is lost.
    pub fn force(&self, id: Id, prey: Prey) {
        let (only, send) = (self.only.clone(), self.send.clone());
        std::thread::spawn(move || {
            let _ = send.send((id, force(&prey, only.as_deref())));
        });
    }

    pub fn news(&self) -> Option<(Id, News)> {
        self.news.try_recv().ok()
    }
}

/// Asks and then reports, more than once if the program is slow.
fn ask(id: Id, only: Option<&str>, tell: impl Fn(News)) {
    let _com = Com::new();
    let Some(target) = programs::target(id) else {
        tell(match Hold::new(id, PROCESS_SYNCHRONIZE) {
            Some(hold) if hold.is_alive() => News::Refused("has no window right now"),
            _ => News::Closed,
        });
        return;
    };
    if let Some(reason) = why_not(&target, only) {
        tell(News::Refused(reason));
        return;
    }
    let Some(root) = Hold::new(id, PROCESS_SYNCHRONIZE) else {
        tell(News::Refused("is protected by Windows"));
        return;
    };
    let prey = Prey(target.members.iter().map(|(id, _)| *id).collect());
    let numbers: Vec<u32> = prey.0.iter().map(|id| id.process).collect();
    let before = programs::shown_by(&numbers);

    // A window that waits for an answer to a question can't close.
    if let Some(window) = target
        .windows
        .iter()
        .find(|window| !is_enabled(window.handle))
    {
        tell(News::Asking(question(window.handle)));
        return;
    }
    for window in &target.windows {
        // SAFETY: puts a message in the queue of the window and does not wait.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(window.handle as _)),
                WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    let start = Instant::now();
    let [mut stayed, mut shut] = [false, false];
    let mut hidden_since: Option<Instant> = None;
    let mut asked_before = false;
    while start.elapsed() < WATCH || hidden_since.is_some() {
        std::thread::sleep(LOOK);
        let open: Vec<_> = target
            .windows
            .iter()
            .filter(|window| programs::is_open(window))
            .collect();

        // A question is a new window of the program, or one that locks an old window.
        let new = programs::shown_by(&numbers)
            .into_iter()
            .find(|window| !before.contains(window));
        let locked = open
            .iter()
            .find(|window| !is_enabled(window.handle))
            .map(|window| question(window.handle));
        let asked = new.or(locked);
        if let Some(window) = asked
            && asked_before
        {
            tell(News::Asking(window));
            return;
        }
        // Twice in a row, because windows also blink while they close.
        asked_before = asked.is_some();

        if !open.is_empty() {
            hidden_since = None;
            if shut {
                // It was only hidden for a moment.
                tell(News::Stayed(prey));
                return;
            }
            if start.elapsed() > GRIP && !stayed {
                stayed = true;
                tell(News::Stayed(prey.clone()));
            }
            continue;
        }
        // Windows keeps the process of a closed Store app for a while.
        if !root.is_alive() || target.windows.iter().all(|window| window.store) {
            tell(News::Closed);
            return;
        }
        let gone = hidden_since.get_or_insert_with(Instant::now).elapsed();
        if gone > GONE && !shut {
            shut = true;
            tell(News::Shut);
        }
        if gone > TRAY {
            tell(News::Hid(prey));
            return;
        }
    }
}

fn is_enabled(window: isize) -> bool {
    // SAFETY: only reads; a window that is gone counts as not enabled.
    unsafe { IsWindowEnabled(HWND(window as _)) }.as_bool()
}

/// The window with the question that locks `window`.
fn question(window: isize) -> isize {
    // SAFETY: only reads.
    unsafe { GetWindow(HWND(window as _), GW_ENABLEDPOPUP) }
        .map_or(window, |popup| popup.0 as isize)
}

fn force(prey: &Prey, only: Option<&str>) -> News {
    // A question that came late, long after the first bite. Its answer may save work.
    let _com = Com::new();
    let numbers: Vec<u32> = prey.0.iter().map(|id| id.process).collect();
    let asks = |window: &programs::Window| !is_enabled(window.handle);
    if let Some(window) = programs::windows_of(&numbers).into_iter().find(asks) {
        return News::Asking(question(window.handle));
    }
    let rights = PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    // Look at all of them before the first one is ended.
    let mut holds = Vec::new();
    for id in &prey.0 {
        // It closed by itself, or its number belongs to another program now.
        if !Hold::new(*id, PROCESS_SYNCHRONIZE).is_some_and(|hold| hold.is_alive()) {
            continue;
        }
        let Some(path) = programs::path_of(*id) else {
            continue;
        };
        if let Some(reason) = guard(*id, &path) {
            return News::Refused(reason);
        }
        if id == &prey.0[0] && only.is_some_and(|only| only != path) {
            return News::Refused(NOT_IN_TEST);
        }
        match Hold::new(*id, rights) {
            Some(hold) => holds.push(hold),
            None => return News::Refused("is protected by Windows"),
        }
    }
    for hold in &holds {
        // SAFETY: the handle is open with the right to do this, and `Hold` made sure
        // that it is still the same process.
        unsafe {
            let _ = TerminateProcess(hold.0.0, 1);
        }
    }
    let start = Instant::now();
    while holds.iter().any(Hold::is_alive) {
        if start.elapsed() > GRIP {
            return News::Refused("will not close");
        }
        std::thread::sleep(LOOK);
    }
    News::Closed
}

const NOT_IN_TEST: &str = "is not part of this test";

/// Why a program must not be closed, if there is a reason. One bad process is enough.
fn why_not(target: &Target, only: Option<&str>) -> Option<&'static str> {
    let root = &target.members[0].1;
    if only.is_some_and(|only| only != root) {
        return Some(NOT_IN_TEST);
    }
    target
        .members
        .iter()
        .find_map(|(id, path)| guard(*id, path))
}

/// Why a process must not be closed. `path` is in lower case.
fn guard(id: Id, path: &str) -> Option<&'static str> {
    if id.process == std::process::id() {
        return Some("is Chum itself");
    }
    if !path.contains('\\') {
        // Windows did not even tell its path.
        return Some("is protected by Windows");
    }
    if Path::new(path).starts_with(windows_folder()) {
        return Some("is part of Windows");
    }
    if is_guard(path) {
        return Some("protects this PC");
    }
    // It may have closed a moment ago. Then there is nothing to protect.
    let hold = Hold::new(id, PROCESS_QUERY_LIMITED_INFORMATION)?;
    if is_protected(hold.0.0) {
        return Some("is protected by Windows");
    }
    if is_elevated(hold.0.0) {
        return Some("runs as administrator");
    }
    None
}

/// Is one of the words of the path the name of security or anti-cheat software?
fn is_guard(path: &str) -> bool {
    let parts = path.split('\\').any(|part| {
        // "Trend Micro", "F-Secure" and "Carbon Black" are one name in two words.
        let joined: String = part.chars().filter(|c| c.is_alphanumeric()).collect();
        GUARDS.contains(&joined.trim_end_matches("exe"))
    });
    parts
        || path
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| GUARDS.contains(&word))
}

fn windows_folder() -> String {
    let mut folder = [0; 260];
    // SAFETY: the buffer is as long as the call is told.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut folder)) } as usize;
    match folder.get(..length) {
        Some(name) if length > 0 => String::from_utf16_lossy(name).to_lowercase(),
        _ => r"c:\windows".into(),
    }
}

/// Protected processes: antivirus, copy protection and the core of Windows.
fn is_protected(process: HANDLE) -> bool {
    let mut level = PROCESS_PROTECTION_LEVEL_INFORMATION::default();
    // SAFETY: the structure is as long as stated.
    let read = unsafe {
        GetProcessInformation(
            process,
            ProcessProtectionLevelInfo,
            (&raw mut level).cast(),
            size_of_val(&level) as u32,
        )
    };
    read.is_err() || level.ProtectionLevel != PROTECTION_LEVEL_NONE
}

/// Runs as administrator, or does not let us know.
fn is_elevated(process: HANDLE) -> bool {
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0;
    // SAFETY: the structure is as long as stated and the token is closed by `Owned`.
    unsafe {
        if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_err() {
            return true;
        }
        let token = Owned(token);
        let read = GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of_val(&elevation) as u32,
            &mut length,
        );
        read.is_err() || elevation.TokenIsElevated != 0
    }
}

/// An open handle to exactly this process. While it is open, Windows does not give the
/// number to another one.
struct Hold(Owned);

impl Hold {
    fn new(id: Id, rights: PROCESS_ACCESS_RIGHTS) -> Option<Self> {
        let rights = rights | PROCESS_QUERY_LIMITED_INFORMATION;
        // SAFETY: the handle is closed by `Owned`.
        let hold = unsafe { OpenProcess(rights, false, id.process) }
            .ok()
            .map(Owned)?;
        (programs::start_time(&hold) == Some(id.started)).then_some(Self(hold))
    }

    fn is_alive(&self) -> bool {
        // SAFETY: the handle is open with the right to wait.
        unsafe { WaitForSingleObject(self.0.0, 0) == WAIT_TIMEOUT }
    }
}

#[cfg(test)]
mod tests {
    //! These start copies of the test program itself, as harmless dummies, and bite those.
    //! `only` makes sure that no other program can be closed.

    use std::cell::Cell;
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};

    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    use super::*;

    /// A dummy program that ends with the test.
    struct Dummy {
        child: Child,
        file: PathBuf,
        id: Id,
    }

    impl Dummy {
        /// `mood` is what it does when it is asked to close.
        fn start(mood: &str) -> Self {
            let folder = std::env::temp_dir().join("chum-tests");
            std::fs::create_dir_all(&folder).unwrap();
            let file = folder.join(format!("dummy-{mood}-{}.exe", std::process::id()));
            std::fs::copy(std::env::current_exe().unwrap(), &file).unwrap();
            let child = Command::new(&file)
                .args(["bite::tests::dummy", "--exact", "--ignored"])
                .env("CHUM_DUMMY", mood)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x0800_0000) // no console window
                .spawn()
                .unwrap();
            let _com = Com::new();
            let start = Instant::now();
            let id = loop {
                assert!(start.elapsed().as_secs() < 20, "the dummy did not open");
                std::thread::sleep(LOOK);
                let id = programs::id_of(child.id());
                if programs::target(id).is_some() {
                    break id;
                }
            };
            Self { child, file, id }
        }

        fn path(&self) -> String {
            programs::path_of(self.id).unwrap()
        }

        fn is_alive(&mut self) -> bool {
            self.child.try_wait().unwrap().is_none()
        }

        /// All news of a polite bite. Takes until the program closed or the watch ends.
        fn ask(&self) -> Vec<News> {
            let all = std::cell::RefCell::new(Vec::new());
            ask(self.id, Some(&self.path()), |news| {
                all.borrow_mut().push(news);
            });
            all.into_inner()
        }
    }

    impl Drop for Dummy {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_file(&self.file);
        }
    }

    thread_local! {
        static MOOD: Cell<char> = const { Cell::new(' ') };
    }

    extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe {
            match (message, MOOD.get()) {
                (WM_CLOSE, 'c') => PostQuitMessage(0), // closes
                (WM_CLOSE, 's') => {}                  // stays
                (WM_CLOSE, 't') => {
                    let _ = ShowWindow(window, SW_HIDE); // goes to the tray
                }
                (WM_CLOSE, 'l') => {
                    SetTimer(Some(window), 1, 4000, None); // closes late
                }
                (WM_TIMER, 'l') => PostQuitMessage(0),
                (WM_CLOSE, 'q') => {
                    open(w!("Save?"), Some(window)); // asks a question
                    let _ = EnableWindow(window, false);
                }
                _ => return DefWindowProcW(window, message, w, l),
            }
        }
        LRESULT(0)
    }

    /// A small window outside of all screens that does not take the keyboard.
    unsafe fn open(title: windows::core::PCWSTR, owner: Option<HWND>) -> HWND {
        unsafe {
            let window = CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("ChumDummy"),
                title,
                WS_OVERLAPPEDWINDOW,
                -20000,
                -20000,
                200,
                100,
                owner,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            window
        }
    }

    #[test]
    #[ignore = "is started by the other tests as their dummy program"]
    fn dummy() {
        let Ok(mood) = std::env::var("CHUM_DUMMY") else {
            return;
        };
        MOOD.set(mood.chars().next().unwrap());
        unsafe {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                lpszClassName: w!("ChumDummy"),
                ..Default::default()
            });
            open(w!("Dummy"), None);
            // Never outlives a broken test run.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(60));
                std::process::exit(0);
            });
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
        }
        std::process::exit(0);
    }

    #[test]
    fn a_polite_program_closes() {
        let mut dummy = Dummy::start("close");
        let news = dummy.ask();
        assert_eq!(news.last(), Some(&News::Closed), "{news:?}");
        assert!(!dummy.is_alive());
    }

    #[test]
    fn a_question_is_noticed_and_nothing_is_lost() {
        let mut dummy = Dummy::start("question");
        let news = dummy.ask();
        assert!(
            matches!(news[..], [News::Asking(window)] if window != 0),
            "{news:?}"
        );
        assert!(dummy.is_alive());
        // The question is still open: a second polite bite leads to it again.
        assert_eq!(dummy.ask(), news);
        // Even a forced bite must not end it now: the question may have come late.
        let prey = Prey(vec![dummy.id]);
        assert_eq!(force(&prey, Some(&dummy.path())), news[0]);
        assert!(dummy.is_alive());
    }

    #[test]
    fn a_stubborn_program_stays_until_it_is_forced() {
        let mut dummy = Dummy::start("stay");
        let news = dummy.ask();
        let [News::Stayed(prey)] = &news[..] else {
            panic!("{news:?}");
        };
        assert!(dummy.is_alive(), "the first bite never forces");
        assert_eq!(
            force(prey, Some(r"c:\other.exe")),
            News::Refused(NOT_IN_TEST)
        );
        assert!(dummy.is_alive());
        assert_eq!(force(prey, Some(&dummy.path())), News::Closed);
        assert!(!dummy.is_alive());
        assert_eq!(force(prey, Some("")), News::Closed, "already gone");
    }

    #[test]
    fn a_program_in_the_tray_is_noticed() {
        let mut dummy = Dummy::start("tray");
        let news = dummy.ask();
        let [News::Shut, News::Hid(prey)] = &news[..] else {
            panic!("{news:?}");
        };
        assert!(dummy.is_alive());
        assert_eq!(force(prey, Some(&dummy.path())), News::Closed);
        assert!(!dummy.is_alive());
    }

    #[test]
    fn a_slow_program_gets_its_time() {
        let mut dummy = Dummy::start("late");
        let news = dummy.ask();
        assert!(
            matches!(news[..], [News::Stayed(_), News::Closed]),
            "{news:?}"
        );
        assert!(!dummy.is_alive());
    }

    #[test]
    fn a_process_with_the_same_number_is_another_process() {
        let mut dummy = Dummy::start("stay2");
        let mut other = dummy.id;
        other.started += 1;
        assert_eq!(force(&Prey(vec![other]), Some("")), News::Closed);
        assert!(dummy.is_alive());
    }

    #[test]
    fn only_the_chosen_program_can_be_bitten_in_a_test() {
        let mut dummy = Dummy::start("close2");
        let told = std::cell::RefCell::new(Vec::new());
        ask(dummy.id, Some(r"c:\other.exe"), |news| {
            told.borrow_mut().push(news);
        });
        assert_eq!(told.into_inner(), [News::Refused(NOT_IN_TEST)]);
        assert!(dummy.is_alive());
    }

    #[test]
    fn chum_and_windows_are_never_edible() {
        let own = programs::id_of(std::process::id());
        assert_eq!(guard(own, r"c:\apps\chum.exe"), Some("is Chum itself"));
        let other = Id {
            process: 4,
            started: 1,
        };
        let windows = windows_folder();
        for (path, expected) in [
            (format!(r"{windows}\system32\cmd.exe"), "is part of Windows"),
            (format!(r"{windows}\explorer.exe"), "is part of Windows"),
            ("registry".into(), "is protected by Windows"),
            (
                r"c:\riot\riot vanguard\vgtray.exe".into(),
                "protects this PC",
            ),
        ] {
            assert_eq!(guard(other, &path), Some(expected), "{path}");
        }
        assert_eq!(guard(other, r"c:\windowsapps\zed.exe"), None);
    }

    #[test]
    fn security_software_is_known_by_its_path() {
        for path in [
            r"c:\program files\malwarebytes\anti-malware\mbam.exe",
            r"c:\program files\trend micro\ui.exe",
            r"c:\program files\avast software\avast\avastui.exe",
            r"c:\program files (x86)\kaspersky lab\avp.exe",
            r"c:\games\easyanticheat\service.exe",
            r"c:\program files (x86)\f-secure\fs.exe",
            r"c:\x\vgtray.exe",
        ] {
            assert!(is_guard(path), "{path}");
        }
        for path in [
            r"c:\program files\mozilla firefox\firefox.exe",
            r"c:\tools\reset tool\preset.exe",
            r"c:\users\me\average\avgas.exe",
        ] {
            assert!(!is_guard(path), "{path}");
        }
    }

    #[test]
    fn programs_with_more_rights_are_refused() {
        // The parts of Windows that run for the system. This only reads.
        let system = programs::all()
            .into_iter()
            .filter(|(_, path)| path.ends_with(r"\services.exe") || path == "services.exe")
            .collect::<Vec<_>>();
        assert!(!system.is_empty());
        for (id, _) in system {
            // As if it were an ordinary program, by its path.
            let hold = Hold::new(id, PROCESS_QUERY_LIMITED_INFORMATION);
            assert!(hold.is_none_or(|hold| is_protected(hold.0.0) || is_elevated(hold.0.0)));
        }
    }

    /// Prints which open programs are edible: `cargo test list_edible -- --ignored --nocapture`
    #[test]
    #[ignore = "prints the open programs of this PC"]
    fn list_edible() {
        let _com = Com::new();
        for program in programs::now() {
            let target = programs::target(program.id).unwrap();
            println!(
                "{}: {} processes, {} windows, {}",
                program.name,
                target.members.len(),
                target.windows.len(),
                why_not(&target, None).unwrap_or("edible")
            );
        }
    }
}
