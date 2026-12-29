//! Teks untuk tray, notifikasi, dialog & pesan error (UI punya kamusnya sendiri di ui.html).

pub const LANGS: [&str; 2] = ["en", "id"];

fn en(key: &str) -> &'static str {
    match key {
        "n_online" => "{n} device(s) online",
        "none_online" => "No devices online",
        "tray_open" => "Open LanDrop",
        "tray_folder" => "Open received files folder",
        "tray_autostart" => "Start with Windows",
        "tray_about" => "About LanDrop",
        "tray_quit" => "Quit",
        "file_received" => "📎 {name} ({mb} MB) received",
        "offline" => "Device is offline",
        "no_online" => "No devices online",
        "upload_cut" => "upload interrupted",
        "conn_cut" => "connection interrupted",
        "file_changed" => "the file changed or was moved while sending",
        "checksum_bad" => "file arrived damaged (checksum mismatch)",
        "resume_bad" => "cannot resume this transfer",
        "rejected" => "rejected by receiver: {msg}",
        "cancelled" => "Cancelled",
        "cancelled_peer" => "Cancelled by the other device",
        "blocked" => "Blocked by the receiver",
        "ask_pending" => "Waiting for the receiver to allow this device. Send again after they accept.",
        "ask_text" => "a message",
        "ask_balloon" => "{name} wants to send. Open LanDrop to allow or decline.",
        "flood" => "Too many files at once, wait a minute",
        "burst" => "{n} new items from {name}. Too many? Block it in LanDrop.",
        "bad_key" => "pairing key does not match",
        "file_missing" => "file not found",
        "bad_link" => "unknown link",
        "install_q" => "Install LanDrop {v} on this computer?\n\n• Shortcuts on Desktop & Start Menu\n• Starts automatically with Windows (can be turned off)\n\nChoose 'No' to run without installing.",
        "install_fail" => "Could not copy LanDrop. Close the running LanDrop and try again.",
        "uninstall_q" => "Remove LanDrop from this computer?\n\nReceived files will not be deleted.",
        "uninstalled" => "LanDrop has been removed.",
        "port_busy" => "Port {port} is being used by another application.\n\n{err}",
        "shortcut_desc" => "Chat and send files between laptops",
        "update_fail" => "Couldn't check for updates. Check your internet connection.",
        "upd_title" => "LanDrop {v} is available",
        "upd_open" => "Open LanDrop to update.",
        "upd_done" => "LanDrop is now version {v}.",
        "upd_manual" => "This copy can't update itself. Download the update in your browser.",
        "upd_download" => "The update could not be downloaded. Check your internet connection.",
        "upd_damaged" => "The downloaded update is damaged, so it was not installed.",
        "upd_start" => "The new version could not start on this computer, so the current one was kept.",
        "upd_install" => "The update could not be installed. The current version was kept.",
        _ => "",
    }
}

fn id(key: &str) -> &'static str {
    match key {
        "n_online" => "{n} perangkat online",
        "none_online" => "Belum ada perangkat online",
        "tray_open" => "Buka LanDrop",
        "tray_folder" => "Buka folder file diterima",
        "tray_autostart" => "Jalankan saat Windows menyala",
        "tray_about" => "Tentang LanDrop",
        "tray_quit" => "Keluar",
        "file_received" => "📎 {name} ({mb} MB) diterima",
        "offline" => "Perangkat sedang offline",
        "no_online" => "Tidak ada perangkat online",
        "upload_cut" => "upload terputus",
        "conn_cut" => "koneksi terputus",
        "file_changed" => "file berubah atau dipindah saat dikirim",
        "checksum_bad" => "file rusak saat sampai (checksum tidak cocok)",
        "resume_bad" => "transfer ini tidak bisa dilanjutkan",
        "rejected" => "ditolak penerima: {msg}",
        "cancelled" => "Dibatalkan",
        "cancelled_peer" => "Dibatalkan oleh perangkat lain",
        "blocked" => "Ditolak oleh penerima",
        "ask_pending" => "Menunggu izin penerima. Kirim ulang setelah diizinkan.",
        "ask_text" => "sebuah pesan",
        "ask_balloon" => "{name} ingin mengirim. Buka LanDrop untuk mengizinkan atau menolak.",
        "flood" => "Terlalu banyak kiriman, tunggu 1 menit",
        "burst" => "{n} kiriman baru dari {name}. Terlalu banyak? Blokir di LanDrop.",
        "bad_key" => "kunci pasangan tidak cocok",
        "file_missing" => "file tidak ditemukan",
        "bad_link" => "link tidak dikenal",
        "install_q" => "Install LanDrop {v} di komputer ini?\n\n• Shortcut di Desktop & Start Menu\n• Otomatis jalan saat Windows menyala (bisa dimatikan)\n\nPilih 'No' untuk menjalankan tanpa install.",
        "install_fail" => "Gagal menyalin LanDrop. Tutup LanDrop yang sedang berjalan lalu coba lagi.",
        "uninstall_q" => "Hapus LanDrop dari komputer ini?\n\nFile yang sudah diterima tidak akan dihapus.",
        "uninstalled" => "LanDrop sudah dihapus.",
        "port_busy" => "Port {port} sedang dipakai aplikasi lain.\n\n{err}",
        "shortcut_desc" => "Chat dan kirim file antar laptop",
        "update_fail" => "Tidak bisa mengecek update. Periksa koneksi internet.",
        "upd_title" => "LanDrop {v} tersedia",
        "upd_open" => "Buka LanDrop untuk update.",
        "upd_done" => "LanDrop sekarang versi {v}.",
        "upd_manual" => "LanDrop ini tidak bisa update sendiri. Unduh update lewat browser.",
        "upd_download" => "Update gagal diunduh. Periksa koneksi internet.",
        "upd_damaged" => "Update yang terunduh rusak, jadi tidak dipasang.",
        "upd_start" => "Versi baru tidak bisa berjalan di komputer ini, jadi versi sekarang tetap dipakai.",
        "upd_install" => "Update gagal dipasang. Versi sekarang tetap dipakai.",
        _ => "",
    }
}

/// Teks dalam bahasa aktif, dengan `{nama}` diganti nilai dari `args`.
pub fn t(key: &str, args: &[(&str, &str)]) -> String {
    let lang = crate::state::current_lang();
    let mut s = if lang == "id" { id(key) } else { en(key) };
    if s.is_empty() {
        s = en(key);
    }
    let mut out = s.to_string();
    for (k, v) in args {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

pub fn t0(key: &str) -> String {
    t(key, &[])
}
