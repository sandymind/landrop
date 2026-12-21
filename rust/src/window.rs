//! Jendela aplikasi (WebView2 lewat wry/tao). Hemat memori: jendela & WebView baru dibuat saat
//! dibuka dan dibuang saat ditutup, jadi LanDrop di tray hanya memakai beberapa MB.

use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::IconExtWindows;
use tao::window::{Icon, Window, WindowBuilder};
use wry::{DragDropEvent, NewWindowResponse, WebContext, WebView, WebViewBuilder};

use crate::state::st;
use crate::{env, transfer, tray, winutil};

pub enum UserEvent {
    Show(String),
    DragEnter,
    DragLeave,
    Drop(Vec<PathBuf>, i32, i32),
}

static PROXY: OnceLock<Mutex<EventLoopProxy<UserEvent>>> = OnceLock::new();
static NATIVE: AtomicBool = AtomicBool::new(false);
static VISIBLE: AtomicBool = AtomicBool::new(false);
static LAST_AUTO: Mutex<Option<Instant>> = Mutex::new(None);

fn url(fragment: &str) -> String {
    format!("http://localhost:{}/{fragment}", env().http_port)
}

pub fn is_native() -> bool {
    NATIVE.load(Ordering::SeqCst)
}

pub fn visible() -> bool {
    if is_native() { VISIBLE.load(Ordering::SeqCst) } else { st().has_subscribers() }
}

fn send(e: UserEvent) -> bool {
    PROXY.get().map(|p| p.lock().unwrap().send_event(e).is_ok()).unwrap_or(false)
}

pub fn open(fragment: &str) {
    if !(is_native() && send(UserEvent::Show(fragment.to_string()))) {
        winutil::open_edge(&url(fragment));
    }
}

/// Buka jendela saat ada kiriman masuk (jika diizinkan di Settings), paling sering tiap 15 detik.
pub fn maybe_open() {
    if !st().cfg().open_on_receive || visible() {
        return;
    }
    let mut last = LAST_AUTO.lock().unwrap();
    if last.map(|t| t.elapsed() < Duration::from_secs(15)).unwrap_or(false) {
        return;
    }
    *last = Some(Instant::now());
    drop(last);
    std::thread::spawn(|| open(""));
}

/// Perangkat baru minta izin: tampilkan jendela (dialog Izinkan/Tolak ada di sana) + balon.
pub fn ask_attention(name: &str) {
    if tray::is_ok() && !visible() {
        tray::balloon(name, &crate::i18n::t("ask_balloon", &[("name", name)]));
    }
    if !visible() {
        std::thread::spawn(|| open(""));
    }
}

/// Notifikasi balon jika jendela LanDrop sedang tidak terlihat.
pub fn notify_incoming(pid: &str, text: &str) {
    let n = crate::guard::burst(pid);
    if tray::is_ok() && !visible() {
        let name = st().label(pid);
        match n {
            // kiriman beruntun: satu balon ringkas, lalu diam sampai jeda
            1 | 2 => tray::balloon(&name, text),
            3 => tray::balloon(&name, &crate::i18n::t("burst", &[("n", "3+"), ("name", &name)])),
            _ => {}
        }
    }
}

fn is_app_url(u: &str) -> bool {
    u.starts_with(&url("")) || u.starts_with(&format!("http://127.0.0.1:{}/", env().http_port)) || u == "about:blank"
}

fn create(target: &tao::event_loop::EventLoopWindowTarget<UserEvent>, ctx: &mut WebContext, fragment: &str) -> Option<(Window, WebView)> {
    let window = WindowBuilder::new()
        .with_title("LanDrop")
        .with_inner_size(LogicalSize::new(1040.0, 740.0))
        .with_min_inner_size(LogicalSize::new(720.0, 520.0))
        .with_window_icon(Icon::from_resource(1, None).ok())
        .build(target)
        .ok()?;
    let webview = WebViewBuilder::new_with_web_context(ctx)
        .with_url(url(fragment))
        .with_background_color((21, 24, 29, 255))
        .with_drag_drop_handler(|e| {
            match e {
                DragDropEvent::Enter { .. } => send(UserEvent::DragEnter),
                DragDropEvent::Leave => send(UserEvent::DragLeave),
                DragDropEvent::Drop { paths, position } => send(UserEvent::Drop(paths, position.0, position.1)),
                _ => false,
            };
            true
        })
        .with_navigation_handler(|u| {
            if is_app_url(&u) {
                return true;
            }
            winutil::open_url(&u); // link luar dibuka di browser default
            false
        })
        .with_new_window_req_handler(|u, _| {
            winutil::open_url(&u);
            NewWindowResponse::Deny
        })
        .build(&window)
        .ok()?;
    Some((window, webview))
}

/// Jalankan loop jendela di main thread (tidak kembali). false jika WebView2 tidak tersedia.
pub fn run(start_hidden: bool) -> bool {
    if std::env::var("LANDROP_NOWEBVIEW").is_ok() || wry::webview_version().is_err() {
        return false;
    }
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let _ = PROXY.set(Mutex::new(event_loop.create_proxy()));
    NATIVE.store(true, Ordering::SeqCst);
    if !start_hidden {
        send(UserEvent::Show(String::new()));
    }
    let mut win: Option<(Window, WebView)> = None;
    // data WebView2 (cache, dll) di %APPDATA%\LanDrop, bukan di samping EXE
    let mut ctx = WebContext::new(Some(env().data_dir.join("WebView2")));
    event_loop.run(move |event, target, cf| {
        *cf = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::Show(frag)) => {
                if win.is_none() {
                    win = create(target, &mut ctx, &frag);
                    if win.is_none() {
                        NATIVE.store(false, Ordering::SeqCst);
                        winutil::open_edge(&url(&frag));
                        return;
                    }
                } else if frag == "#about" {
                    let _ = win.as_ref().unwrap().1.evaluate_script("showAbout()");
                }
                let w = &win.as_ref().unwrap().0;
                w.set_visible(true);
                w.set_minimized(false);
                w.set_focus();
                VISIBLE.store(true, Ordering::SeqCst);
            }
            Event::UserEvent(UserEvent::DragEnter) => {
                if let Some((_, wv)) = &win {
                    let _ = wv.evaluate_script("nativeDrag(true)");
                }
            }
            Event::UserEvent(UserEvent::DragLeave) => {
                if let Some((_, wv)) = &win {
                    let _ = wv.evaluate_script("nativeDrag(false)");
                }
            }
            Event::UserEvent(UserEvent::Drop(paths, x, y)) => {
                let Some((_, wv)) = &win else { return };
                if paths.iter().any(|p| p.is_dir()) {
                    let _ = wv.evaluate_script("toast(t('noFolders'))");
                }
                let files: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
                // halaman yang memutuskan: dijatuhkan di area chat & ada perangkat terpilih yang online?
                let _ = wv.evaluate_script_with_callback(&format!("nativeDropAt({x},{y})"), move |res| {
                    if let Ok(Value::String(peer)) = serde_json::from_str::<Value>(&res) {
                        if !files.is_empty() {
                            transfer::send_paths(peer, files.clone());
                        }
                    }
                });
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                // tutup = buang jendela & WebView (memori dilepas); LanDrop tetap jalan di tray
                win = None;
                VISIBLE.store(false, Ordering::SeqCst);
            }
            Event::WindowEvent { event: WindowEvent::Resized(size), .. } => {
                if win.is_some() {
                    VISIBLE.store(size.width > 0 && size.height > 0, Ordering::SeqCst); // 0x0 = minimize
                }
            }
            _ => {}
        }
    });
}
