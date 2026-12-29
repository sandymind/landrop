//! LanDrop – chat & kirim file antar laptop Windows di jaringan yang sama (versi Rust).
#![windows_subsystem = "windows"]
#![allow(unsafe_op_in_unsafe_fn)]

mod cancel;
mod api;
mod discovery;
mod folder;
mod guard;
mod hash;
mod i18n;
mod install;
mod log;
mod net;
mod phone;
mod secure;
mod state;
mod transfer;
mod tray;
mod update;
mod window;
mod winutil;

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::OnceLock;

pub const APP: &str = "LanDrop";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct Env {
    pub http_port: u16,
    pub udp_port: u16,
    pub data_dir: PathBuf,
    pub install_dir: PathBuf,
    pub installed_exe: PathBuf,
}

static ENV: OnceLock<Env> = OnceLock::new();

pub fn env() -> &'static Env {
    ENV.get_or_init(|| {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let home = var("USERPROFILE").unwrap_or_else(|| ".".into());
        let data_dir = var("LANDROP_DATA").map(PathBuf::from).unwrap_or_else(|| {
            PathBuf::from(var("APPDATA").unwrap_or_else(|| home.clone())).join(APP)
        });
        let install_dir = PathBuf::from(var("LOCALAPPDATA").unwrap_or(home)).join("Programs").join(APP);
        Env {
            http_port: var("LANDROP_PORT").and_then(|p| p.parse().ok()).unwrap_or(47801),
            udp_port: var("LANDROP_UDP").and_then(|p| p.parse().ok()).unwrap_or(47800),
            installed_exe: install_dir.join(format!("{APP}.exe")),
            install_dir,
            data_dir,
        }
    })
}

pub fn quit_app() -> ! {
    crate::log!("quit");
    tray::remove();
    state::st().save_history();
    std::process::exit(0);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    if has("--check-start") {
        std::process::exit(update::START_OK);
    }
    if has("--uninstall") {
        return install::uninstall();
    }
    if has("--install") {
        install::install();
        return;
    }
    if !install::is_installed_copy() && !has("--portable") {
        match winutil::msgbox(&install::install_prompt_text(), winutil::MB_YESNOCANCEL_Q) {
            winutil::IDYES => {
                if install::install() {
                    return;
                }
            }
            winutil::IDCANCEL => return,
            _ => {}
        }
    }
    let updated = has("--updated");
    if updated {
        update::wait_for_old();
    }
    let background = has("--background") || (updated && !has("--show"));
    if install::instance_running() {
        if !background {
            install::request_show_window();
        }
        return;
    }
    state::State::init();
    log::install_panic_hook();
    crate::log!("start v{} port {} udp {} background={}", VERSION, env().http_port, env().udp_port, background);
    let listener = match TcpListener::bind(("0.0.0.0", env().http_port)) {
        Ok(l) => l,
        Err(e) => {
            crate::log!("cannot listen on port {}: {e}", env().http_port);
            let port = env().http_port.to_string();
            winutil::msgbox(&i18n::t("port_busy", &[("port", &port), ("err", &e.to_string())]), winutil::MB_ERROR);
            return;
        }
    };
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            std::thread::spawn(move || net::serve_conn(s, api::handle));
        }
    });
    std::thread::spawn(discovery::discovery_loop);
    std::thread::spawn(discovery::manual_loop);
    tray::start();
    update::after_start(updated);
    update::watch();
    // jendela aplikasi sendiri (WebView2) di main thread; jika tidak tersedia, pakai Edge
    if !window::run(background) && !background {
        window::open("");
    }
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}
