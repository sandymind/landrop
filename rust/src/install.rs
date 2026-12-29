//! Installer bawaan EXE (per-user, tanpa admin), autostart, uninstall, dan satu-instance.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

use crate::i18n::{t, t0};
use crate::winutil::{msgbox, ps_quote, run_ps, IDYES, MB_ERROR, MB_OK_INFO, MB_YESNO_Q, NO_WINDOW};
use crate::{env, net, APP, VERSION};

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\LanDrop";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn current_exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

pub fn is_installed_copy() -> bool {
    let a = current_exe().to_string_lossy().to_lowercase();
    let b = env().installed_exe.to_string_lossy().to_lowercase();
    a == b
}

pub fn get_autostart() -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(APP)).is_ok()
}

pub fn set_autostart(on: bool) {
    if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE) {
        if on {
            let _ = k.set_value(APP, &format!("\"{}\" --background", current_exe().display()));
        } else {
            let _ = k.delete_value(APP);
        }
    }
}

fn local(method: &str, path: &str, timeout: u64) -> Option<net::Resp> {
    use std::io::Write;
    let mut s = net::connect("127.0.0.1", env().http_port, Duration::from_millis(timeout), false).ok()?;
    let body = if method == "POST" { "{}" } else { "" };
    let mut head = net::request_head(method, "localhost", path, &[("Content-Type".into(), "application/json".into())], body.len() as u64);
    head.push_str(body);
    s.write_all(head.as_bytes()).ok()?;
    net::read_response(&mut s).ok()
}

pub fn instance_running() -> bool {
    local("GET", "/api/ping", 1500).map(|r| r.status == 200).unwrap_or(false)
}

pub fn quit_running_instance() {
    if local("POST", "/api/quit", 2000).is_none() {
        return;
    }
    for _ in 0..20 {
        if !instance_running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    std::thread::sleep(Duration::from_millis(800)); // beri waktu exe melepas file lock
}

/// Minta LanDrop yang sudah berjalan menampilkan jendelanya.
pub fn request_show_window() {
    if local("POST", "/api/show-window", 3000).map(|r| r.status == 200).unwrap_or(false) {
        return;
    }
    crate::winutil::open_edge(&format!("http://localhost:{}/", env().http_port));
}

pub fn install() -> bool {
    quit_running_instance();
    let e = env();
    let _ = std::fs::create_dir_all(&e.install_dir);
    let mut ok = false;
    for _ in 0..10 {
        if std::fs::copy(current_exe(), &e.installed_exe).is_ok() {
            ok = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if !ok {
        msgbox(&t0("install_fail"), MB_ERROR);
        return false;
    }
    let exe = ps_quote(&e.installed_exe.to_string_lossy());
    let wd = ps_quote(&e.install_dir.to_string_lossy());
    let desc = ps_quote(&t0("shortcut_desc"));
    run_ps(&format!(
        "$w=New-Object -ComObject WScript.Shell;\
         foreach($d in @([Environment]::GetFolderPath('Programs'),[Environment]::GetFolderPath('Desktop'))){{\
         $s=$w.CreateShortcut((Join-Path $d 'LanDrop.lnk'));$s.TargetPath={exe};\
         $s.WorkingDirectory={wd};$s.IconLocation={exe}+',0';$s.Description={desc};$s.Save()}}"));
    let hk = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok((k, _)) = hk.create_subkey(UNINSTALL_KEY) {
        let exe_s = e.installed_exe.to_string_lossy().into_owned();
        for (n, v) in [("DisplayName", APP.to_string()), ("DisplayVersion", VERSION.to_string()),
                       ("Publisher", "Sandy Mind".to_string()), ("DisplayIcon", exe_s.clone()),
                       ("InstallLocation", e.install_dir.to_string_lossy().into_owned()),
                       ("UninstallString", format!("\"{exe_s}\" --uninstall"))] {
            let _ = k.set_value(n, &v);
        }
        let _ = k.set_value("NoModify", &1u32);
        let _ = k.set_value("NoRepair", &1u32);
        let size = std::fs::metadata(&e.installed_exe).map(|m| m.len() / 1024).unwrap_or(0) as u32;
        let _ = k.set_value("EstimatedSize", &size);
    }
    // autostart default aktif agar selalu siap menerima file
    if let Ok(k) = hk.open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE) {
        let _ = k.set_value(APP, &format!("\"{}\" --background", e.installed_exe.display()));
    }
    let _ = Command::new(&e.installed_exe).arg("--first-run").creation_flags(NO_WINDOW).spawn();
    true
}

/// Setelah update: hanya versi & ukurannya. Shortcut dan autostart pilihan pengguna tidak disentuh.
pub fn refresh_version() {
    let e = env();
    let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(UNINSTALL_KEY, KEY_READ | KEY_SET_VALUE) else { return };
    let here = k.get_value::<String, _>("InstallLocation").unwrap_or_default();
    if here.to_lowercase() != e.install_dir.to_string_lossy().to_lowercase() {
        return;
    }
    let _ = k.set_value("DisplayVersion", &VERSION);
    let size = std::fs::metadata(&e.installed_exe).map(|m| m.len() / 1024).unwrap_or(0) as u32;
    let _ = k.set_value("EstimatedSize", &size);
}

pub fn uninstall() {
    if msgbox(&t0("uninstall_q"), MB_YESNO_Q) != IDYES {
        return;
    }
    quit_running_instance();
    let hk = RegKey::predef(HKEY_CURRENT_USER);
    let _ = hk.delete_subkey_all(UNINSTALL_KEY);
    if let Ok(k) = hk.open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE) {
        let _ = k.delete_value(APP);
    }
    run_ps("foreach($d in @([Environment]::GetFolderPath('Programs'),[Environment]::GetFolderPath('Desktop'))){\
            Remove-Item -LiteralPath (Join-Path $d 'LanDrop.lnk') -ErrorAction SilentlyContinue}");
    let dir = env().install_dir.display().to_string();
    let _ = Command::new("cmd").raw_arg(format!("/c ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{dir}\""))
        .current_dir(std::env::temp_dir()).creation_flags(NO_WINDOW).spawn();
    msgbox(&t0("uninstalled"), MB_OK_INFO);
}

pub fn install_prompt_text() -> String {
    t("install_q", &[("v", VERSION)])
}
