//! Which programs are open, what they are called and how much memory they use.
//!
//! This only looks. It opens other programs with the right to read basic facts and nothing else.
//! Closing them is in `bite.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::Storage::Packaging::Appx::{
    APPLICATION_USER_MODEL_ID_MAX_LENGTH, GetApplicationUserModelId,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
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
use windows::Win32::UI::Shell::{
    IShellItem, IVirtualDesktopManager, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY,
    VirtualDesktopManager,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, GUID, HSTRING, PWSTR, w};

/// How often to look again while the game is open.
const EVERY: Duration = Duration::from_secs(2);

/// Programs that run other people's programs. Their own name says nothing,
/// so the title of the window is used. A version at the end does not matter.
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
    /// `only` is for tests: the one program to show, by its path in lower case.
    pub fn start(only: Option<String>) -> Self {
        let (send, found) = mpsc::channel();
        let (stop, stopped) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let mut names = HashMap::new();
            while send.send(scan(&mut names, only.as_deref())).is_ok() {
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
    /// Full path, or only the file name if Windows keeps the path secret.
    file: String,
    /// The same in lower case, to compare.
    path: String,
    memory: u64,
}

#[derive(Clone)]
pub struct Window {
    pub handle: isize,
    process: u32,
    title: String,
    /// The window belongs to a Store app, which another process shows for it.
    pub store: bool,
}

/// One program at this moment, with everything a bite needs to know.
pub struct Target {
    /// All processes and their paths in lower case. The main one is first.
    pub members: Vec<(Id, String)>,
    pub windows: Vec<Window>,
}

/// Looks at the program with this main process again. `None` if it has no window anymore.
pub fn target(id: Id) -> Option<Target> {
    let windows = windows();
    let processes = processes();
    let group = group(&processes, &windows, std::process::id())
        .into_iter()
        .find(|group| group.root.id == id)?;
    let mut members: Vec<_> = group
        .members
        .iter()
        .map(|process| (process.id, process.path.clone()))
        .collect();
    members.sort_by_key(|(member, _)| *member != id);
    Some(Target {
        members,
        windows: group.windows.into_iter().cloned().collect(),
    })
}

/// Is this window still there for the user?
pub fn is_open(window: &Window) -> bool {
    open_window(HWND(window.handle as _)).is_some_and(|now| now.process == window.process)
}

/// The open windows of these processes.
pub fn windows_of(processes: &[u32]) -> Vec<Window> {
    let mut list = windows();
    list.retain(|window| processes.contains(&window.process));
    list
}

/// All windows with a title that these processes show, including dialogs.
pub fn shown_by(processes: &[u32]) -> Vec<isize> {
    top_windows()
        .into_iter()
        .filter(|window| processes.contains(&owner(*window)))
        // SAFETY: only reads; a window that is gone has no title.
        .filter(|window| unsafe {
            IsWindowVisible(*window).as_bool() && GetWindowTextLengthW(*window) > 0
        })
        .filter(|window| !is_cloaked(*window))
        .map(|window| window.0 as isize)
        .collect()
}

/// The path in lower case, if exactly this process still runs.
pub fn path_of(id: Id) -> Option<String> {
    let now = process(id.process, 0, "");
    (now.id == id && id.started != 0).then_some(now.path)
}

fn scan(names: &mut HashMap<Id, Option<String>>, only: Option<&str>) -> Vec<Program> {
    let _com = Com::new();
    let windows = windows();
    let processes = processes();
    group(&processes, &windows, std::process::id())
        .into_iter()
        .filter(|group| only.is_none_or(|only| only == group.root.path))
        .map(|group| {
            let root = group.root;
            let title = &group.windows[0].title;
            let name = if is_host(&root.path) {
                title.clone()
            } else {
                let known = names.entry(root.id).or_insert_with(|| {
                    // The frame of a Store app has the only other good name.
                    app_name(root.id.process)
                        .or_else(|| group.windows[0].store.then(|| title.clone()))
                        .or_else(|| described_name(&root.file))
                });
                known
                    .clone()
                    .unwrap_or_else(|| capitalized(stem(&root.file)))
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
    /// Front to back.
    windows: Vec<&'a Window>,
    members: Vec<&'a Process>,
    memory: u64,
}

/// Puts the processes of each program with a window together, in a stable order.
fn group<'a>(processes: &'a [Process], windows: &'a [Window], own: u32) -> Vec<Group<'a>> {
    let by_number: HashMap<u32, &Process> = processes.iter().map(|p| (p.id.process, p)).collect();
    // The programs that show a window themselves.
    let shown: HashSet<&str> = windows
        .iter()
        .filter_map(|window| by_number.get(&window.process))
        .map(|process| process.path.as_str())
        .collect();
    let root = |process| root(process, &by_number, &shown);

    let mut groups: Vec<Group> = Vec::new();
    for window in windows {
        let Some(process) = by_number.get(&window.process) else {
            continue;
        };
        let root = root(process);
        if window.process == own || stem(&root.path) == "explorer" {
            continue;
        }
        match groups.iter_mut().find(|group| group.root.id == root.id) {
            Some(group) => group.windows.push(window),
            None => groups.push(Group {
                root,
                windows: vec![window],
                members: Vec::new(),
                memory: 0,
            }),
        }
    }
    for process in processes {
        let root = root(process);
        if let Some(group) = groups.iter_mut().find(|group| group.root.id == root.id) {
            group.members.push(process);
            group.memory += process.memory;
        }
    }
    groups.sort_by_key(|group| (group.root.id.started, group.root.id.process));
    groups
}

/// The first process of the program that `process` is part of.
fn root<'a>(
    mut process: &'a Process,
    by_number: &HashMap<u32, &'a Process>,
    shown: &HashSet<&str>,
) -> &'a Process {
    // Processes that start in the same moment could name each other as parent.
    for _ in 0..64 {
        let Some(parent) = by_number.get(&process.parent) else {
            break;
        };
        // A parent that started later is another process that got the same number.
        if parent.id.process == process.id.process
            || parent.id.started > process.id.started
            || !is_part_of(&process.path, &parent.path, shown)
        {
            break;
        }
        process = parent;
    }
    process
}

/// Folders where launchers like Steam, Ubisoft Connect and GOG Galaxy keep games.
const GAMES: [&str; 2] = ["games", "steamapps"];

/// Is a process with path `child` part of the program at `parent`, which started it?
/// `shown` has the paths of all processes with a window.
fn is_part_of(child: &str, parent: &str, shown: &HashSet<&str>) -> bool {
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
    // Two programs with windows are two programs.
    if shown.contains(child) && shown.contains(parent) {
        return false;
    }
    // Helpers live in the folder of their program or below it.
    let Some((folder, _)) = parent.rsplit_once('\\') else {
        return false;
    };
    // Everything on a drive is below its root, so that says nothing.
    if !folder.contains('\\') {
        return false;
    }
    let Some(rest) = child
        .strip_prefix(folder)
        .and_then(|rest| rest.strip_prefix('\\'))
    else {
        return false;
    };
    // Launchers keep the games they start there too.
    if rest.split('\\').any(|part| GAMES.contains(&part)) {
        return false;
    }
    // Outlook opens Word from its own folder, also when Outlook has no window.
    rest.contains('\\') || !shown.contains(child)
}

fn is_host(path: &str) -> bool {
    let name = stem(path).trim_end_matches(|letter: char| letter.is_ascii_digit() || letter == '.');
    HOSTS.contains(&name)
}

/// `c:\apps\zed.exe` becomes `zed`.
fn stem(path: &str) -> &str {
    let file = path.rsplit('\\').next().unwrap_or(path);
    without_exe(file)
}

fn without_exe(name: &str) -> &str {
    name.len()
        .checked_sub(4)
        .and_then(|end| name.split_at_checked(end))
        .filter(|(_, end)| end.eq_ignore_ascii_case(".exe"))
        .map_or(name, |(name, _)| name)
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
    top_windows().into_iter().filter_map(open_window).collect()
}

pub fn top_windows() -> Vec<HWND> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the call to `EnumWindows`.
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        list.push(window);
        true.into()
    }
    let mut list: Vec<HWND> = Vec::new();
    // SAFETY: the callback matches the pointer passed with it.
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&raw mut list as isize));
    }
    list
}

/// What a person would call an open window: no dialog, tool or hidden helper.
pub fn open_window(window: HWND) -> Option<Window> {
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
        // Windows keeps closed Store apps around and only hides them.
        if (store || class == "Windows.UI.Core.CoreWindow")
            && is_cloaked(window)
            && !on_another_desktop(window)
        {
            return None;
        }
        let frame = owner(window);
        let process = if store { inside(window, frame)? } else { frame };
        Some(Window {
            handle: window.0 as isize,
            process,
            title,
            store,
        })
    }
}

/// Windows keeps some windows running without showing them.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: `cloaked` is as long as stated.
    unsafe {
        let _ = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
    }
    cloaked != 0
}

/// Is the window on a virtual desktop that is not in front now? Windows hides those the
/// same way as closed Store apps, but a closed one has no desktop.
fn on_another_desktop(window: HWND) -> bool {
    // SAFETY: plain COM calls with a window that may be gone; then they fail.
    unsafe {
        CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER).is_ok_and(
            |desktops: IVirtualDesktopManager| {
                desktops
                    .GetWindowDesktopId(window)
                    .is_ok_and(|desktop| desktop != GUID::zeroed())
                    && desktops
                        .IsWindowOnCurrentVirtualDesktop(window)
                        .is_ok_and(|here| !here.as_bool())
            },
        )
    }
}

/// The process a window belongs to.
pub fn owner(window: HWND) -> u32 {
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

/// COM for the time of one scan. In between, this thread sleeps and could not answer
/// the messages that Windows sends to threads with COM.
pub struct Com(bool);

impl Com {
    pub fn new() -> Self {
        // SAFETY: `drop` undoes this on the same thread if it worked.
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: matches the successful call in `new`.
            unsafe { CoUninitialize() };
        }
    }
}

/// Closes a handle when it goes out of scope.
pub struct Owned(pub HANDLE);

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
        file: file.to_owned(),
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
            process.file = String::from_utf16_lossy(&path[..length as usize]);
            process.path = process.file.to_lowercase();
        }
        process.id.started = start_time(&handle).unwrap_or(0);
        process.memory = memory(handle.0);
    }
    process
}

/// When a process started. Together with its number this names it for good.
pub fn start_time(process: &Owned) -> Option<u64> {
    let [mut started, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the handle is open and all four times are valid for the call.
    unsafe { GetProcessTimes(process.0, &mut started, &mut ended, &mut kernel, &mut user) }.ok()?;
    Some((started.dwHighDateTime as u64) << 32 | started.dwLowDateTime as u64)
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

/// The name in the start menu, for apps that come as a package, like Notepad.
fn app_name(process: u32) -> Option<String> {
    // SAFETY: the handle may only read basic facts, the buffer is as long as stated,
    // and the name is freed after it is copied.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process)
            .map(Owned)
            .ok()?;
        let mut app = [0; APPLICATION_USER_MODEL_ID_MAX_LENGTH as usize];
        let mut length = app.len() as u32;
        GetApplicationUserModelId(handle.0, &mut length, Some(PWSTR(app.as_mut_ptr())))
            .ok()
            .ok()?;
        let app = String::from_utf16_lossy(&app[..(length as usize).saturating_sub(1)]);
        let place = HSTRING::from(format!(r"shell:AppsFolder\{app}"));
        let item: IShellItem = SHCreateItemFromParsingName(&place, None).ok()?;
        let text = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let name = text.to_string();
        CoTaskMemFree(Some(text.0.cast()));
        name.ok().filter(|name| !name.is_empty())
    }
}

/// The name a program gives itself in its file, the one Task Manager shows for most.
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
        let name = String::from_utf16_lossy(&letters);
        let name = without_exe(name.trim()).to_owned();
        (!name.is_empty()).then_some(name)
    }
}

/// Helpers for the tests of `bite.rs`.
#[cfg(test)]
pub fn id_of(number: u32) -> Id {
    process(number, 0, "").id
}

#[cfg(test)]
pub fn all() -> Vec<(Id, String)> {
    let list = processes().into_iter();
    list.map(|process| (process.id, process.path)).collect()
}

#[cfg(test)]
pub fn now() -> Vec<Program> {
    scan(&mut HashMap::new(), None)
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
            file: path.into(),
            path: path.into(),
            memory,
        }
    }

    fn window(process: u32) -> Window {
        Window {
            handle: 0,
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
    fn two_programs_with_windows_in_one_folder_stay_apart() {
        let processes = [
            process(1, 0, 1, r"c:\office\outlook.exe", 10),
            process(2, 1, 2, r"c:\office\winword.exe", 20),
            process(3, 1, 3, r"c:\office\helper.exe", 1),
        ];
        let found = grouped(&processes, &[window(1), window(2)]);
        assert_eq!(found, [(1, 11), (2, 20)]);
    }

    #[test]
    fn a_program_is_not_named_after_a_launcher_without_a_window() {
        let processes = [
            process(1, 0, 1, r"c:\galaxy\client.exe", 10),
            process(2, 1, 2, r"c:\galaxy\games\doom\doom.exe", 20),
            process(3, 0, 3, r"c:\office\outlook.exe", 30),
            process(4, 3, 4, r"c:\office\winword.exe", 40),
        ];
        let found = grouped(&processes, &[window(2), window(4)]);
        assert_eq!(found, [(2, 20), (4, 40)]);
    }

    #[test]
    fn a_program_in_the_root_of_a_drive_does_not_own_the_drive() {
        let processes = [
            process(1, 0, 1, r"d:\launcher.exe", 10),
            process(2, 1, 2, r"d:\games\game.exe", 20),
        ];
        assert_eq!(grouped(&processes, &[window(1)]), [(1, 10)]);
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
        assert_eq!(capitalized(stem(r"C:\Apps\MyApp.EXE")), "MyApp");
        assert_eq!(capitalized(stem("")), "");
        assert_eq!(without_exe("日本"), "日本");
        assert!(is_host(r"c:\python\pythonw3.11.exe") && is_host("java.exe"));
        assert!(!is_host(r"c:\apps\zed.exe"));
        assert!(described_name(r"C:\Windows\System32\kernel32.dll").is_some());
        assert_eq!(described_name(r"C:\nothing\here.exe"), None);
    }

    /// Prints what the game would show: `cargo test list_programs -- --ignored --nocapture`
    #[test]
    #[ignore = "prints the open programs of this PC"]
    fn list_programs() {
        let start = std::time::Instant::now();
        let programs = scan(&mut HashMap::new(), None);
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
