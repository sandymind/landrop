//! Tray icon Windows (Shell_NotifyIcon): klik kiri buka jendela, menu klik kanan, notifikasi balon.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::i18n::{t, t0};
use crate::state::st;
use crate::winutil::wide;

const WM_TRAY: u32 = WM_APP + 1;
const WM_RUN: u32 = WM_APP + 2;
const NIN_BALLOONUSERCLICK_: u32 = 0x0405;

static HWND_: AtomicIsize = AtomicIsize::new(0);
static HICON_: AtomicIsize = AtomicIsize::new(0);
static OK: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static TIP: Mutex<String> = Mutex::new(String::new());
static CALLS: Mutex<Vec<Box<dyn FnOnce() + Send>>> = Mutex::new(Vec::new());

#[derive(Clone, Copy)]
enum Action {
    Open,
    Folder,
    Autostart,
    About,
    Quit,
}

pub fn is_ok() -> bool {
    OK.load(Ordering::SeqCst)
}

fn hwnd() -> HWND {
    HWND_.load(Ordering::SeqCst) as HWND
}

fn copy_w(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

fn nid(flags: u32) -> NOTIFYICONDATAW {
    let mut n: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    n.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = hwnd();
    n.uID = 1;
    n.uFlags = flags;
    n.uCallbackMessage = WM_TRAY;
    n.hIcon = HICON_.load(Ordering::SeqCst) as HICON;
    copy_w(&mut n.szTip, &TIP.lock().unwrap());
    n
}

fn add() -> bool {
    let n = nid(NIF_MESSAGE | NIF_ICON | NIF_TIP);
    unsafe { Shell_NotifyIconW(NIM_ADD, &n) != 0 }
}

/// Jalankan fungsi di thread tray (semua panggilan Shell_NotifyIcon dari satu thread).
fn call(f: impl FnOnce() + Send + 'static) {
    if hwnd().is_null() {
        return;
    }
    CALLS.lock().unwrap().push(Box::new(f));
    unsafe { PostMessageW(hwnd(), WM_RUN, 0, 0) };
}

pub fn update_tip() {
    if hwnd().is_null() {
        return;
    }
    let s = st();
    let n = s.lock().peers.len();
    let tip = format!("LanDrop – {}\n{}", s.cfg().name,
                      if n > 0 { t("n_online", &[("n", &n.to_string())]) } else { t0("none_online") });
    *TIP.lock().unwrap() = tip;
    call(|| unsafe {
        let n = nid(NIF_TIP);
        Shell_NotifyIconW(NIM_MODIFY, &n);
    });
}

pub fn balloon(title: &str, text: &str) {
    let (title, text) = (title.to_string(), if text.is_empty() { " ".to_string() } else { text.to_string() });
    call(move || unsafe {
        let mut n = nid(NIF_INFO);
        copy_w(&mut n.szInfoTitle, &title);
        copy_w(&mut n.szInfo, &text);
        n.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
        Shell_NotifyIconW(NIM_MODIFY, &n);
    });
}

/// Hapus icon (dipanggil sebelum proses keluar).
pub fn remove() {
    if !hwnd().is_null() && is_ok() {
        let n = nid(0);
        unsafe { Shell_NotifyIconW(NIM_DELETE, &n) };
        OK.store(false, Ordering::SeqCst);
    }
}

fn menu_items() -> Vec<Option<(String, Option<Action>, bool)>> {
    let auto = crate::install::get_autostart();
    let n = st().lock().peers.len();
    vec![
        Some((t0("tray_open"), Some(Action::Open), false)),
        Some((t0("tray_folder"), Some(Action::Folder), false)),
        None,
        Some((if n > 0 { t("n_online", &[("n", &n.to_string())]) } else { t0("none_online") }, None, false)),
        Some((t0("tray_autostart"), Some(Action::Autostart), auto)),
        None,
        Some((t0("tray_about"), Some(Action::About), false)),
        Some((t0("tray_quit"), Some(Action::Quit), false)),
    ]
}

fn run_action(a: Action) {
    std::thread::spawn(move || match a {
        Action::Open => crate::window::open(""),
        Action::Folder => crate::winutil::open_save_dir(),
        Action::Autostart => {
            crate::install::set_autostart(!crate::install::get_autostart());
            st().emit("settings", st().settings_event());
        }
        Action::About => crate::window::open("#about"),
        Action::Quit => crate::quit_app(),
    });
}

unsafe fn show_menu(h: HWND) {
    let items = menu_items();
    let m = CreatePopupMenu();
    let mut actions = vec![];
    for (i, it) in items.iter().enumerate() {
        match it {
            None => {
                AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
            }
            Some((label, act, checked)) => {
                let flags = MF_STRING | if *checked { MF_CHECKED } else { 0 } | if act.is_none() { MF_GRAYED } else { 0 };
                let w = wide(label);
                AppendMenuW(m, flags, 100 + i, w.as_ptr());
            }
        }
        actions.push(it.as_ref().and_then(|x| x.1));
    }
    SetMenuDefaultItem(m, 100, 0);
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(h);
    let cmd = TrackPopupMenu(m, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY, pt.x, pt.y, 0, h, std::ptr::null());
    PostMessageW(h, WM_NULL, 0, 0);
    DestroyMenu(m);
    if cmd >= 100 {
        if let Some(Some(a)) = actions.get(cmd as usize - 100) {
            run_action(*a);
        }
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_TRAY {
        match (l as u32) & 0xFFFF {
            WM_LBUTTONUP => run_action(Action::Open),
            WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(h),
            NIN_BALLOONUSERCLICK_ => run_action(Action::Open),
            _ => {}
        }
        return 0;
    }
    if msg == WM_RUN {
        let calls: Vec<_> = std::mem::take(&mut *CALLS.lock().unwrap());
        for f in calls {
            f();
        }
        return 0;
    }
    if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::SeqCst) {
        OK.store(add(), Ordering::SeqCst); // Explorer restart: pasang ulang icon
        return 0;
    }
    DefWindowProcW(h, msg, w, l)
}

pub fn start() {
    if std::env::var("LANDROP_NOTRAY").is_ok() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("LanDropTrayWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: hinst,
            lpszClassName: cls.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let tc = wide("TaskbarCreated");
        TASKBAR_CREATED.store(RegisterWindowMessageW(tc.as_ptr()), Ordering::SeqCst);
        let title = wide("LanDrop");
        let h = CreateWindowExW(0, cls.as_ptr(), title.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), hinst, std::ptr::null());
        HWND_.store(h as isize, Ordering::SeqCst);
        let mut icon = LoadImageW(hinst, 1 as *const u16, IMAGE_ICON, GetSystemMetrics(SM_CXSMICON),
                                  GetSystemMetrics(SM_CYSMICON), 0);
        if icon.is_null() {
            icon = LoadIconW(null_mut(), IDI_APPLICATION) as _;
        }
        HICON_.store(icon as isize, Ordering::SeqCst);
        *TIP.lock().unwrap() = "LanDrop".into();
        OK.store(add(), Ordering::SeqCst);
        let _ = tx.send(());
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
    let _ = rx.recv_timeout(std::time::Duration::from_secs(5));
    update_tip();
}
