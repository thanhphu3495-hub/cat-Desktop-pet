//! Optional CPU report for troubleshooting: when a file named `perf` exists in the data folder, the CPU
//! use of every thread and WebView2 process is written to `perf.log` every ten seconds, for five minutes.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, UNICODE_STRING};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, Thread32First, Thread32Next,
    PROCESSENTRY32W, TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessTimes, GetThreadTimes, OpenProcess, OpenThread,
    PROCESS_QUERY_LIMITED_INFORMATION, THREAD_QUERY_LIMITED_INFORMATION,
};

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(process: HANDLE, class: i32, info: *mut u8, len: u32, ret: *mut u32) -> i32;
}

type TimesFn = unsafe extern "system" fn(HANDLE, *mut FILETIME, *mut FILETIME, *mut FILETIME, *mut FILETIME) -> i32;

/// Kernel + user time in milliseconds
unsafe fn cpu_ms(handle: HANDLE, times: TimesFn) -> f64 {
    let mut t: [FILETIME; 4] = std::mem::zeroed();
    let [a, b, kernel, user] = &mut t;
    if times(handle, a, b, kernel, user) == 0 {
        return 0.0;
    }
    let ms = |f: &FILETIME| (((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64) as f64 / 10_000.0;
    ms(&t[2]) + ms(&t[3])
}

/// The `--type=` switch of a WebView2 process
unsafe fn process_type(handle: HANDLE) -> String {
    const COMMAND_LINE: i32 = 60;
    let mut buf = vec![0u64; 8192];
    let mut len = 0u32;
    if NtQueryInformationProcess(handle, COMMAND_LINE, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut len) < 0 {
        return "?".into();
    }
    let text = &*(buf.as_ptr() as *const UNICODE_STRING);
    let line = String::from_utf16_lossy(std::slice::from_raw_parts(text.Buffer, text.Length as usize / 2));
    let switch = |name: &str| line.split(name).nth(1).map(|s| s.split([' ', '"']).next().unwrap_or("").to_string());
    match (switch("--type="), switch("--utility-sub-type=")) {
        (Some(t), Some(sub)) => format!("{t}:{sub}"),
        (Some(t), None) => t,
        _ => "browser".into(),
    }
}

unsafe fn sample() -> HashMap<(String, u32), f64> {
    let mut out = HashMap::new();
    let me = GetCurrentProcessId();

    let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
    if snap != INVALID_HANDLE_VALUE {
        let mut e: THREADENTRY32 = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snap, &mut e) != 0;
        while more {
            if e.th32OwnerProcessID == me {
                let h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, e.th32ThreadID);
                if !h.is_null() {
                    out.insert(("app thread".to_string(), e.th32ThreadID), cpu_ms(h, GetThreadTimes));
                    CloseHandle(h);
                }
            }
            more = Thread32Next(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }

    let mut procs: Vec<(u32, u32)> = Vec::new();
    let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if snap != INVALID_HANDLE_VALUE {
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            procs.push((e.th32ProcessID, e.th32ParentProcessID));
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    let mut family = vec![me];
    let mut i = 0;
    while i < family.len() {
        let parent = family[i];
        for &(pid, ppid) in &procs {
            if ppid == parent && !family.contains(&pid) {
                family.push(pid);
            }
        }
        i += 1;
    }
    for &pid in &family[1..] {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !h.is_null() {
            out.insert((process_type(h), pid), cpu_ms(h, GetProcessTimes));
            CloseHandle(h);
        }
    }
    out
}

/// What the cat page says about its own work, added to the next line of the report
pub static PAGE_WORK: Mutex<String> = Mutex::new(String::new());

pub fn enabled(data_dir: &Path) -> bool {
    data_dir.join("perf").exists()
}

pub fn start(data_dir: &Path, main_thread: u32) {
    if !enabled(data_dir) {
        return;
    }
    let path = data_dir.join("perf.log");
    std::thread::spawn(move || {
        let Ok(mut file) = std::fs::File::create(path) else { return };
        let _ = writeln!(file, "percent of one CPU core; main thread = {main_thread}");
        let mut before = unsafe { sample() };
        let mut at = Instant::now();
        for _ in 0..30 {
            std::thread::sleep(Duration::from_secs(10));
            let now = unsafe { sample() };
            let ms = at.elapsed().as_secs_f64() * 1000.0;
            at = Instant::now();
            let mut rows: Vec<_> = now
                .iter()
                .map(|(k, v)| ((v - before.get(k).unwrap_or(v)) / ms * 100.0, k))
                .collect();
            rows.sort_by(|a, b| b.0.total_cmp(&a.0));
            let total: f64 = rows.iter().map(|r| r.0).sum();
            let list: Vec<String> = rows
                .iter()
                .filter(|r| r.0 >= 0.1)
                .map(|(pct, (name, id))| format!("{name}[{id}] {pct:.1}"))
                .collect();
            let page = PAGE_WORK.lock().map(|s| s.clone()).unwrap_or_default();
            let _ = writeln!(file, "total {total:.1} | {} | page: {page}", list.join(" | "));
            before = now;
        }
    });
}
