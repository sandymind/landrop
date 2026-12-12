//! Cek versi terbaru lewat GitHub Releases (cache 10 menit) & link yang boleh dibuka dari About.

use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::VERSION;

const RELEASE_PREFIX: &str = "https://github.com/sandymind/landrop/";
static CACHE: Mutex<Option<(Instant, Value)>> = Mutex::new(None);

fn api_url() -> String {
    std::env::var("LANDROP_RELEASES_API")
        .unwrap_or_else(|_| "https://api.github.com/repos/sandymind/landrop/releases/latest".into())
}

fn parse_ver(s: &str) -> Vec<u64> {
    let v: Vec<u64> = s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty())
        .take(3).filter_map(|x| x.parse().ok()).collect();
    if v.is_empty() { vec![0] } else { v }
}

pub fn check(force: bool) -> Result<Value, String> {
    if !force {
        if let Some((t, v)) = CACHE.lock().unwrap().as_ref() {
            if t.elapsed() < Duration::from_secs(600) {
                return Ok(v.clone());
            }
        }
    }
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    let agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(8))).tls_config(tls)
        .build().new_agent();
    let d: Value = agent.get(&api_url())
        .header("User-Agent", &format!("LanDrop/{VERSION}"))
        .header("Accept", "application/vnd.github+json")
        .call().map_err(|e| e.to_string())?
        .body_mut().read_json().map_err(|e| e.to_string())?;
    let tag = d["tag_name"].as_str().unwrap_or("");
    let mut page = d["html_url"].as_str().unwrap_or("").to_string();
    if !page.starts_with(RELEASE_PREFIX) {
        page = format!("{RELEASE_PREFIX}releases/latest");
    }
    let exe = d["assets"].as_array().into_iter().flatten()
        .find(|a| a["name"].as_str().unwrap_or("").to_lowercase().ends_with(".exe"))
        .and_then(|a| a["browser_download_url"].as_str())
        .filter(|u| u.starts_with(RELEASE_PREFIX))
        .map(String::from)
        .unwrap_or_else(|| page.clone());
    let latest = tag.trim_start_matches(['v', 'V']);
    let data = json!({"current": VERSION, "latest": if latest.is_empty() { "?" } else { latest },
                      "newer": parse_ver(tag) > parse_ver(VERSION), "page": page, "download": exe});
    *CACHE.lock().unwrap() = Some((Instant::now(), data.clone()));
    Ok(data)
}

pub fn link_url(link: &str) -> Option<String> {
    let fixed = match link {
        "website" => Some("http://sandymind.my.id/"),
        "donate" => Some("https://saweria.co/sandymind"),
        "github" => Some("https://github.com/sandymind/landrop"),
        _ => None,
    };
    if let Some(u) = fixed {
        return Some(u.into());
    }
    let c = CACHE.lock().unwrap();
    let d = &c.as_ref()?.1;
    match link {
        "update" => d["download"].as_str().map(String::from),
        "release" => d["page"].as_str().map(String::from),
        _ => None,
    }
}
