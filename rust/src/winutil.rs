//! Bantuan Windows: kotak pesan, clipboard file Explorer, buka file/folder/URL, PowerShell.

use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null_mut;

use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows_sys::Win32::UI::Shell::{DragQueryFileW, ShellExecuteW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, SW_SHOWNORMAL};

pub const NO_WINDOW: u32 = 0x0800_0000;
pub const MB_OK_INFO: u32 = 0x40;
pub const MB_ERROR: u32 = 0x10;
pub const MB_YESNO_Q: u32 = 0x04 | 0x20;
pub const MB_YESNOCANCEL_Q: u32 = 0x03 | 0x20;
pub const IDYES: i32 = 6;
pub const IDCANCEL: i32 = 2;

pub fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn msgbox(text: &str, flags: u32) -> i32 {
    let (t, c) = (wide(text), wide(crate::APP));
    unsafe { MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), flags | 0x10000) }
}

/// Path file yang disalin (Ctrl+C) di File Explorer.
pub fn clipboard_files() -> Vec<PathBuf> {
    let mut out = vec![];
    unsafe {
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(null_mut()) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if !opened {
            return out;
        }
        let h = GetClipboardData(15 /* CF_HDROP */) as HDROP;
        if !h.is_null() {
            let n = DragQueryFileW(h, 0xFFFF_FFFF, null_mut(), 0);
            for i in 0..n {
                let len = DragQueryFileW(h, i, null_mut(), 0);
                let mut buf = vec![0u16; len as usize + 1];
                DragQueryFileW(h, i, buf.as_mut_ptr(), len + 1);
                out.push(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])));
            }
        }
        CloseClipboard();
    }
    out
}

fn shell_open(target: &str) {
    let (op, f) = (wide("open"), wide(target));
    unsafe {
        ShellExecuteW(null_mut(), op.as_ptr(), f.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
    }
}

pub fn open_url(url: &str) {
    if url.starts_with("http://") || url.starts_with("https://") {
        shell_open(url);
    }
}

pub fn open_path(p: &Path) {
    shell_open(&p.to_string_lossy());
}

pub fn reveal(p: &Path) {
    if p.is_dir() {
        return open_path(p);
    }
    let _ = Command::new("explorer").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
}

pub fn open_save_dir() {
    let d = PathBuf::from(crate::state::st().cfg().save_dir);
    let _ = std::fs::create_dir_all(&d);
    reveal(&d);
}

pub fn run_ps(script: &str) {
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
        .creation_flags(NO_WINDOW)
        .output();
}

pub fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn find_edge() -> Option<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"].iter()
        .filter_map(|k| std::env::var(k).ok())
        .map(|b| Path::new(&b).join("Microsoft").join("Edge").join("Application").join("msedge.exe"))
        .find(|p| p.exists())
}

/// Cadangan jika WebView2 tidak tersedia: jendela Edge mode aplikasi, atau browser default.
pub fn open_edge(url: &str) {
    if let Some(edge) = find_edge() {
        if Command::new(edge).args([&format!("--app={url}"), "--window-size=1040,740"])
            .creation_flags(NO_WINDOW).spawn().is_ok() {
            return;
        }
    }
    shell_open(url);
}
