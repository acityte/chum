//! Which programs are open, what they are called and how much memory they use.
//!
//! This only looks. It opens other programs with the right to read basic facts and nothing else.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow,
    GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, PWSTR, w};

/// How often to look again while the game is open.
const EVERY: Duration = Duration::from_secs(2);

/// Programs that run other people's programs. Their own name says nothing,
/// so the title of the window is used.
const HOSTS: [&str; 5] = ["java", "javaw", "python", "pythonw", "electron"];

/// A program with at least one window, with all of its processes together.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub id: Id,
    pub name: String,
    /// Bytes that belong to this program alone, as Task Manager counts them.
    pub memory: u64,
}

/// A process number and its start time. Windows uses numbers again; the pair is unique.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id {
    pub process: u32,
    pub started: u64,
}

/// Looks at the open programs on its own thread, until it is dropped.
pub struct Scanner {
    found: Receiver<Vec<Program>>,
    _stop: Sender<()>,
}

impl Scanner {
    pub fn start() -> Self {
        let (send, found) = mpsc::channel();
        let (stop, stopped) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let mut names = HashMap::new();
            while send.send(scan(&mut names)).is_ok() {
                if stopped.recv_timeout(EVERY) != Err(RecvTimeoutError::Timeout) {
                    break;
                }
            }
        });
        Self { found, _stop: stop }
    }

    /// The newest list, if there is one that was not taken yet.
    pub fn take(&self) -> Option<Vec<Program>> {
        self.found.try_iter().last()
    }
}

struct Process {
    id: Id,
    parent: u32,
    /// Full path in lower case, or only the file name if Windows keeps the path secret.
    path: String,
    memory: u64,
}

struct Window {
    process: u32,
    title: String,
    /// The window belongs to a Store app, which another process shows for it.
    store: bool,
}

fn scan(names: &mut HashMap<String, Option<String>>) -> Vec<Program> {
    let windows = windows();
    let processes = processes();
    group(&processes, &windows, std::process::id())
        .into_iter()
        .map(|group| {
            let path = &group.root.path;
            let name = if group.window.store || HOSTS.contains(&stem(path)) {
                group.window.title.clone()
            } else {
                names
                    .entry(path.clone())
                    .or_insert_with(|| described_name(path))
                    .clone()
                    .unwrap_or_else(|| capitalized(stem(path)))
            };
            Program {
                id: group.root.id,
                name,
                memory: group.memory,
            }
        })
        .collect()
}

struct Group<'a> {
    root: &'a Process,
    window: &'a Window,
    memory: u64,
}

/// Puts the processes of each program with a window together, in a stable order.
fn group<'a>(processes: &'a [Process], windows: &'a [Window], own: u32) -> Vec<Group<'a>> {
    let by_number: HashMap<u32, &Process> = processes.iter().map(|p| (p.id.process, p)).collect();

    let mut groups: Vec<Group> = Vec::new();
    for window in windows {
        let Some(process) = by_number.get(&window.process) else {
            continue;
        };
        let root = root(process, &by_number);
        if window.process == own
            || stem(&root.path) == "explorer"
            || groups.iter().any(|group| group.root.id == root.id)
        {
            continue;
        }
        groups.push(Group {
            root,
            window,
            memory: 0,
        });
    }
    for process in processes {
        let root = root(process, &by_number);
        if let Some(group) = groups.iter_mut().find(|group| group.root.id == root.id) {
            group.memory += process.memory;
        }
    }
    groups.sort_by_key(|group| (group.root.id.started, group.root.id.process));
    groups
}

/// The first process of the program that `process` is part of.
fn root<'a>(mut process: &'a Process, by_number: &HashMap<u32, &'a Process>) -> &'a Process {
    // Processes that start in the same moment could name each other as parent.
    for _ in 0..64 {
        let Some(parent) = by_number.get(&process.parent) else {
            break;
        };
        // A parent that started later is another process that got the same number.
        if parent.id.process == process.id.process
            || parent.id.started > process.id.started
            || !is_part_of(&process.path, &parent.path)
        {
            break;
        }
        process = parent;
    }
    process
}

/// Is a process with path `child` part of the program at `parent`, which started it?
fn is_part_of(child: &str, parent: &str) -> bool {
    if child == parent {
        return true;
    }
    // Windows' own programs start everyone else's.
    if parent.contains(r"\windows\") {
        return false;
    }
    // Microsoft's shared browser, which shows the window of many apps.
    if stem(child) == "msedgewebview2" {
        return true;
    }
    // Helpers live in the folder of their program or below it. Steam keeps games there too.
    match parent.rsplit_once('\\') {
        Some((folder, _)) => child
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('\\') && !rest.contains(r"\steamapps\")),
        None => false,
    }
}

/// `c:\apps\zed.exe` becomes `zed`.
fn stem(path: &str) -> &str {
    let file = path.rsplit('\\').next().unwrap_or(path);
    file.strip_suffix(".exe").unwrap_or(file)
}

fn capitalized(name: &str) -> String {
    let mut letters = name.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

/// Every window a person would call open, front to back.
fn windows() -> Vec<Window> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the call to `EnumWindows`.
        let list = unsafe { &mut *(list.0 as *mut Vec<Window>) };
        list.extend(open_window(window));
        true.into()
    }
    let mut list: Vec<Window> = Vec::new();
    // SAFETY: the callback matches the pointer passed with it.
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&raw mut list as isize));
    }
    list
}

fn open_window(window: HWND) -> Option<Window> {
    // SAFETY: these calls only read, and fail for a window that closed in between.
    unsafe {
        if !IsWindowVisible(window).as_bool()
            || GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid())
            || GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
        {
            return None;
        }
        let mut text = [0; 256];
        let length = GetWindowTextW(window, &mut text) as usize;
        let title = String::from_utf16_lossy(&text[..length]).trim().to_owned();
        if title.is_empty() {
            return None;
        }

        let length = GetClassNameW(window, &mut text) as usize;
        let class = String::from_utf16_lossy(&text[..length]);
        let store = class == "ApplicationFrameWindow";
        if store || class == "Windows.UI.Core.CoreWindow" {
            // Windows keeps closed Store apps around and only hides them.
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(
                window,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            );
            if cloaked != 0 {
                return None;
            }
        }
        let frame = owner(window);
        let process = if store { inside(window, frame)? } else { frame };
        Some(Window {
            process,
            title,
            store,
        })
    }
}

/// The process a window belongs to.
fn owner(window: HWND) -> u32 {
    let mut process = 0;
    // SAFETY: `process` is valid for the call.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    process
}

/// The process of the Store app inside a window that `frame` shows for it.
fn inside(window: HWND, frame: u32) -> Option<u32> {
    struct Search {
        frame: u32,
        found: Option<u32>,
    }
    unsafe extern "system" fn check(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` is the value below, which outlives the call to `EnumChildWindows`.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let process = owner(window);
        if process != 0 && process != search.frame {
            search.found = Some(process);
        }
        search.found.is_none().into()
    }
    let mut search = Search { frame, found: None };
    // SAFETY: the callback matches the pointer passed with it.
    unsafe {
        let _ = EnumChildWindows(Some(window), Some(check), LPARAM(&raw mut search as isize));
    }
    search.found
}

/// Closes a handle when it goes out of scope.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle is open and closed only here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn processes() -> Vec<Process> {
    let mut list = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` carries its size and lives through the calls.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map(Owned) else {
            return list;
        };
        let mut more = Process32FirstW(snapshot.0, &mut entry);
        while more.is_ok() {
            let end = entry.szExeFile.iter().position(|&letter| letter == 0);
            let file = &entry.szExeFile[..end.unwrap_or(entry.szExeFile.len())];
            list.push(process(
                entry.th32ProcessID,
                entry.th32ParentProcessID,
                &String::from_utf16_lossy(file),
            ));
            more = Process32NextW(snapshot.0, &mut entry);
        }
    }
    list
}

fn process(number: u32, parent: u32, file: &str) -> Process {
    let mut process = Process {
        id: Id {
            process: number,
            started: 0,
        },
        parent,
        path: file.to_lowercase(),
        memory: 0,
    };
    // SAFETY: the handle may only read basic facts; every buffer is as long as stated.
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, number).map(Owned)
        else {
            return process;
        };
        let mut path = [0; 1024];
        let mut length = path.len() as u32;
        if QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )
        .is_ok()
        {
            process.path = String::from_utf16_lossy(&path[..length as usize]).to_lowercase();
        }
        let [mut started, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        if GetProcessTimes(handle.0, &mut started, &mut ended, &mut kernel, &mut user).is_ok() {
            process.id.started =
                (started.dwHighDateTime as u64) << 32 | started.dwLowDateTime as u64;
        }
        process.memory = memory(handle.0);
    }
    process
}

/// The memory in use that no other process shares.
unsafe fn memory(process: HANDLE) -> u64 {
    let mut new = PROCESS_MEMORY_COUNTERS_EX2::default();
    let mut old = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: both structures are as long as stated.
    unsafe {
        let size = size_of_val(&new) as u32;
        if GetProcessMemoryInfo(process, (&raw mut new).cast(), size).is_ok() {
            return new.PrivateWorkingSetSize as u64;
        }
        // Windows 10 before 22H2 does not know the number Task Manager shows. This is close.
        let size = size_of_val(&old) as u32;
        let _ = GetProcessMemoryInfo(process, (&raw mut old).cast(), size);
        old.PrivateUsage.min(old.WorkingSetSize) as u64
    }
}

/// The name a program gives itself, the same one Task Manager shows.
fn described_name(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: `VerQueryValueW` returns pointers into `data`, which lives until the end,
    // and `length` says how much is there.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
        let block = data.as_ptr().cast();

        let mut value = std::ptr::null_mut();
        let mut length = 0;
        // The language comes first: two 16-bit numbers.
        let table = w!(r"\VarFileInfo\Translation");
        if !VerQueryValueW(block, table, &mut value, &mut length).as_bool() || length < 4 {
            return None;
        }
        let [language, page] = value.cast::<[u16; 2]>().read_unaligned();
        let key = HSTRING::from(format!(
            r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"
        ));
        if !VerQueryValueW(block, &key, &mut value, &mut length).as_bool() {
            return None;
        }
        let letters: Vec<u16> = (0..length as usize)
            .map(|index| value.cast::<u16>().add(index).read_unaligned())
            .take_while(|&letter| letter != 0)
            .collect();
        let name = String::from_utf16_lossy(&letters).trim().to_owned();
        (!name.is_empty()).then_some(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(number: u32, parent: u32, started: u64, path: &str, memory: u64) -> Process {
        Process {
            id: Id {
                process: number,
                started,
            },
            parent,
            path: path.into(),
            memory,
        }
    }

    fn window(process: u32) -> Window {
        Window {
            process,
            title: "Title".into(),
            store: false,
        }
    }

    /// Process number of the root and memory of each group.
    fn grouped(processes: &[Process], windows: &[Window]) -> Vec<(u32, u64)> {
        group(processes, windows, 999)
            .iter()
            .map(|group| (group.root.id.process, group.memory))
            .collect()
    }

    const EXPLORER: &str = r"c:\windows\explorer.exe";
    const BROWSER: &str = r"c:\program files\browser\browser.exe";

    #[test]
    fn a_browser_with_many_processes_and_windows_is_one_program() {
        let processes = [
            process(1, 0, 1, EXPLORER, 50),
            process(2, 1, 5, BROWSER, 100),
            process(3, 2, 6, BROWSER, 200),
            process(4, 2, 7, BROWSER, 300),
            process(5, 1, 8, r"c:\apps\other.exe", 1000),
        ];
        let found = grouped(&processes, &[window(2), window(2), window(3)]);
        assert_eq!(found, [(2, 600)]);
    }

    #[test]
    fn the_same_program_started_elsewhere_stays_apart() {
        // A script in a terminal must not count as part of a window that also runs Python.
        let python = r"c:\python\python.exe";
        let processes = [
            process(1, 0, 1, python, 10),
            process(2, 77, 2, python, 5000),
        ];
        assert_eq!(grouped(&processes, &[window(1)]), [(1, 10)]);
    }

    #[test]
    fn helpers_count_but_steam_games_do_not() {
        let processes = [
            process(1, 0, 1, r"c:\steam\steam.exe", 10),
            process(2, 1, 2, r"c:\steam\bin\cef\steamwebhelper.exe", 20),
            process(3, 1, 3, r"c:\steam\steamapps\common\game\game.exe", 4000),
        ];
        let found = grouped(&processes, &[window(3), window(2)]);
        assert_eq!(found, [(1, 30), (3, 4000)]);
    }

    #[test]
    fn a_terminal_does_not_own_what_runs_in_it() {
        let processes = [
            process(1, 0, 1, r"c:\apps\terminal\terminal.exe", 10),
            process(2, 1, 2, r"c:\tools\build.exe", 9000),
            process(3, 1, 3, r"c:\edge\msedgewebview2.exe", 7),
        ];
        assert_eq!(grouped(&processes, &[window(1)]), [(1, 17)]);
    }

    #[test]
    fn a_reused_parent_number_is_not_a_parent() {
        let processes = [
            process(1, 2, 5, BROWSER, 10),
            process(2, 1, 9, BROWSER, 20),
            process(3, 3, 1, BROWSER, 40),
        ];
        assert_eq!(grouped(&processes, &[window(1)]), [(1, 30)]);
        assert_eq!(grouped(&processes, &[window(3)]), [(3, 40)]);
    }

    #[test]
    fn processes_that_name_each_other_do_not_hang() {
        let processes = [process(1, 2, 5, BROWSER, 10), process(2, 1, 5, BROWSER, 20)];
        assert!(!grouped(&processes, &[window(1)]).is_empty());
    }

    #[test]
    fn windows_itself_and_chum_are_left_out() {
        let processes = [
            process(1, 0, 1, EXPLORER, 50),
            process(999, 1, 2, r"c:\apps\chum.exe", 50),
        ];
        assert!(grouped(&processes, &[window(1), window(999), window(5)]).is_empty());
    }

    #[test]
    fn names() {
        assert_eq!(capitalized(stem(r"c:\apps\zed.exe")), "Zed");
        assert_eq!(capitalized(stem("")), "");
        assert!(described_name(r"C:\Windows\System32\kernel32.dll").is_some());
        assert_eq!(described_name(r"C:\nothing\here.exe"), None);
    }

    /// Prints what the game would show: `cargo test list_programs -- --ignored --nocapture`
    #[test]
    #[ignore = "prints the open programs of this PC"]
    fn list_programs() {
        let start = std::time::Instant::now();
        let programs = scan(&mut HashMap::new());
        let time = start.elapsed();
        for program in programs {
            println!(
                "{}\t{}\t{:.1}",
                program.id.process,
                program.name,
                program.memory as f64 / 1048576.0
            );
        }
        println!("scan took {time:?}");
    }
}
