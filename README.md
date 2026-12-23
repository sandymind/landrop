# LanDrop

Chat and send files between Windows laptops on the same network (Wi-Fi/LAN) — like AirDrop or Quick Share, for Windows.

Made by **Sandy Mind** · [sandymind.my.id](http://sandymind.my.id/) · Support development on [Saweria](https://saweria.co/sandymind) ☕

## What's new in 2.0
LanDrop 2.0 is rebuilt from scratch in **Rust**:

| | 1.x (Python) | 2.0 (Rust) |
|---|---|---|
| EXE size | 13 MB | **~2 MB** |
| RAM in the tray | ~65 MB | **~5 MB** |
| RAM while sending a 3 GB file | ~65 MB | **~10 MB** |
| Window closed | stays in memory | **released** |

- Large files are streamed from disk, never loaded into memory — the window stays responsive with multi-GB files.
- Interrupted transfers resume, and every file is verified with SHA-256.
- Fully compatible with LanDrop 1.5 / 1.6: mixed laptops can send to each other, and upgrading keeps your chat history and settings.

## Requirements
- Windows 10 or 11 (64-bit).
- Microsoft Edge WebView2 Runtime — already built into Windows 11 and up-to-date Windows 10. Without it, LanDrop opens in an Edge app window instead.
- All laptops on the same Wi-Fi/LAN.

## Install on each laptop
1. Download `LanDrop.exe` from the [latest release](https://github.com/sandymind/landrop/releases/latest) (or build it yourself, see below).
2. Double-click `LanDrop.exe` → choose **Yes** to install.
   - If **"Windows protected your PC"** (SmartScreen) appears: click **More info → Run anyway** (the EXE is not digitally signed yet).
   - If **Windows Firewall** asks: tick **Private networks**, then **Allow access**. Without this, other laptops can't send to this one.
3. Done. Shortcuts are added to the Desktop and Start Menu, and LanDrop runs in the background when Windows starts.

Once a laptop has LanDrop, you can send newer versions of `LanDrop.exe` to it through LanDrop itself. Installing over an older version keeps chat history and settings.

## Usage
- Other laptops running LanDrop appear automatically on the left (green dot = online).
- **Device names**: each laptop shows up by its model, read from the BIOS (e.g. *Asus ROG GL503VM*), with the Windows computer name (e.g. *DESKTOP-IR84H5U*) next to it in the chat header. Change the name in ⚙ Settings; leave it empty to go back to the model name.
- **Rename a device for yourself**: click ✎ at the top of a chat to give that device your own name (e.g. *Office laptop*). The alias is only shown on your laptop.
- **Text**: type and press Enter. Click **Copy** on a message to copy it to the clipboard.
- **Images/screenshots**: press **Ctrl+V** in the chat window (e.g. after Win+Shift+S).
- **Files**: drag & drop into the chat window, use the **+** button, or copy files in File Explorer and press **Ctrl+V**. No size limit — LanDrop reads the file straight from disk, so even multi-GB files don't slow the window down.
- **Interrupted transfers resume**: if the connection drops (Wi-Fi blip, the other laptop restarts LanDrop), LanDrop reconnects for up to 2 minutes and continues from where it stopped. Every file is checked with SHA-256 before it's saved, so a damaged file is never kept.
- **Send to all devices**: pick **All devices** at the top of the list. Text, images, and files go to every online laptop at once. If some fail, the message shows ⚠ "Sent to 1/2 devices" (hover to see why).
- **Block a device**: click ⦸ at the top of a chat. Everything it sends (from the app or a phone browser) is refused before anything is saved, and it disappears from your list; the sender sees *Blocked by the receiver*. Unblock in ⚙ Settings → **Blocked devices**. On Android TV/phone: select something it sent → **Block sender**.
- **Ask first for new devices** (optional, off by default): in Settings, turn on *Ask before accepting from new devices*. A device that has never sent anything to you must be allowed first: you get *"Infinix wants to send — Allow / Decline"* (on the TV, a card in the corner). The sender waits a few seconds for your answer; if you answer later, it just sends again. Allowed devices are never asked again.
- **Flood protection**: one device can send at most 30 files/messages per minute; more are refused for a minute. When a device sends many items in a row, you get one combined notification instead of one per file (on the TV, a card with a **Block** button).
- Received files are saved to `Downloads\LanDrop` (changeable in ⚙ Settings).
- **About LanDrop**: the ⓘ button next to ⚙, or right-click the tray icon → About LanDrop.
- **Updates**: LanDrop checks [GitHub Releases](https://github.com/sandymind/landrop/releases) for a newer version. When one is available, a red dot appears on ⓘ and the About dialog offers **Download update** — run the downloaded `LanDrop.exe` and choose **Yes**.
- LanDrop opens in its own window (Microsoft Edge WebView2, built into Windows 10/11) — no browser tab. If WebView2 is missing, it falls back to an Edge app window.
- Lightweight: about 5 MB of RAM in the tray; the window and its memory are released when you close it, and created again when you open it.
- Closing the window doesn't stop LanDrop — it hides to the tray, keeps receiving files, and the ⇄ icon stays in the taskbar tray.

## Phones (Android & iPhone)
No app needed — phones use their browser:
1. On the laptop, click the **phone button** (next to ⓘ). A QR code appears.
2. Connect the phone to the **same Wi-Fi** and scan the QR code with its camera.
3. Open the link. The phone appears in the laptop's device list, and you can chat and send photos/files both ways.

- Files from the laptop show a **Download** button on the phone; the laptop shows *Ready on phone* / *Downloaded on phone*.
- Messages and files sent to a phone wait until LanDrop is opened in the phone's browser again.
- Scanning the same QR code again later (or reopening the page) continues the same chat.
- **New QR code (disconnect phones)** in that dialog makes the old QR code stop working and disconnects all phones. Anyone with the current QR code can send to this laptop, so don't share a photo of it.
- Keep the phone screen on while it's sending a large file; phones may stop the browser in the background.

## Android (TV and phone)

One APK runs on both Android TV and Android phones (download `LanDrop-Android-x.y.z.apk` from the [Android releases](https://github.com/sandymind/landrop/releases?q=android-v&expanded=true); older TV-only builds are under `tv-v`). It detects which one it is on.

### Phone

- **Updates itself**: when a new version is on GitHub, LanDrop offers it (on the phone when you open it, on the TV as a card in the corner — OK = Update). It downloads the APK and opens Android's installer; the first time, Android asks you to allow LanDrop to install apps. Check any time in About → **Check for updates**.
- Chat-style, like LanDrop on Windows: the main screen lists your devices (online first, with the last message), tap one to open the conversation. Send text with the message box and files with 📎; received photos show as thumbnails, tap a file to open it, long-press a message to copy, delete or block.
- Send from the Gallery or any app: **Share → LanDrop**, pick a laptop or TV, and the conversation opens with the transfer in progress (shared text/links land in the message box, ready to send).
- Devices on the same Wi-Fi appear automatically. Transfers are encrypted, resume after a dropped connection and are checksum-verified; they keep going with the screen off.
- Files received from others go to **Download/LanDrop**. The QR button lets a phone without the app send to this one through its browser (keep LanDrop open).
- Install: open the APK on the phone and allow installing from that source (Android 7.0+).

### TV

The TV shows up on the laptops like any other device, and phones send to it by scanning the QR code on the TV screen, with no app needed on the phone.

- Install: copy the APK to the TV (flash drive, the *Downloader* app or *Send Files to TV*) and allow "Install unknown apps".
- Files can be saved straight to a USB flash drive: **Settings → Choose folder**. The drive must be **exFAT or FAT32** (Android TV mounts NTFS read-only), and LanDrop needs "All files access". Some TVs (e.g. TCL) have no screen for that permission; grant it once from a laptop with `adb shell appops set id.sandymind.landrop MANAGE_EXTERNAL_STORAGE allow`.
- Flash drives on many TVs write very slowly, so files first land in the TV's own storage (playable right away) and are then moved to the flash drive in the background.
- If the flash drive is unplugged, or plugged in but not readable (another app such as MX Player can take it over), the TV says so and what to do. New files wait in the TV's storage and are moved when the drive is back.
- **Send from the TV**: press **Send files** at the top right, pick files with the remote (**OK** opens a folder or ticks a file, **right** jumps to *Send*, **BACK** goes up one folder), then choose the laptop, phone or TV. *Share → LanDrop* from other TV apps works too.
- A new video pops up with **Play now**; everything received is listed and plays with the TV's video player.
- While the TV shows another app (YouTube, a video player…), a small card appears in the corner: **OK** plays the new file, **BACK** closes it and the video keeps playing. This needs "Display over other apps" (**Settings → Allow pop-up**); on TVs without that screen run `adb shell appops set id.sandymind.landrop SYSTEM_ALERT_WINDOW allow`. Without it, a normal notification is shown.
- Same encryption and resumable, checksum-verified transfers as between laptops. Source: `app/` (Flutter UI + Kotlin core).

## Tray icon
- **Left-click** the ⇄ tray icon: open the LanDrop window.
- **Right-click**: open the received files folder, see how many devices are online, toggle start with Windows, or **Quit**.
- While the window is closed, incoming messages/files show up as Windows notifications. Click one to open the chat.
- On Windows 10/11 new icons are often hidden behind the **^** button. Drag the ⇄ icon onto the taskbar to keep it visible.

## Language
English by default. Switch to **Bahasa Indonesia** in ⚙ Settings → Language; it applies instantly, including the tray menu and notifications. The page is marked *notranslate*, so it is never offered for translation.

## Important settings (⚙)
- **Pairing key**: enter the same key on all your laptops. Other laptops on the network (e.g. office Wi-Fi) that don't know the key can't see you or send to you.
- **Add a device manually**: if a laptop doesn't show up automatically (some routers/office Wi-Fi block broadcasts), enter its IP address — it's shown in that laptop's Settings.

## If devices don't show up
- Make sure both are on the same network and the Windows network profile is **Private** (Settings → Network → Properties).
- Make sure LanDrop is allowed through the firewall (Windows Security → Firewall → Allow an app). Ports used: TCP 47801 and UDP 47800.
- Guest/public Wi-Fi often blocks device-to-device traffic ("client isolation"); use your phone's hotspot or another network.
- Something went wrong (transfer interrupted, device disappeared)? ⚙ Settings → **Log** opens `%APPDATA%\LanDrop\landrop.log`, which records starts/quits, devices going online/offline, interrupted and resumed transfers, and errors — never message text or file contents.

## Where things are stored
- Program: `%LOCALAPPDATA%\Programs\LanDrop\LanDrop.exe`
- Settings, chat history, sent-file copies, log, WebView2 cache: `%APPDATA%\LanDrop`
- Received files: `Downloads\LanDrop` (changeable in ⚙ Settings). Unfinished transfers are kept as `.part` files so they can resume. A `.part` left by a failed transfer that isn't resumed is deleted automatically after 3 days.

## Command-line options
| Option | What it does |
|---|---|
| `--install` | Install without asking |
| `--uninstall` | Remove LanDrop (received files are kept) |
| `--portable` | Run without installing (no shortcuts, no autostart) |
| `--background` | Start in the tray without opening the window (used at Windows startup) |

## Uninstall
Settings → Apps → **LanDrop** → Uninstall. Received files are not deleted.

## Security
- **Laptop ↔ laptop is encrypted** (LanDrop 2.3+): every connection uses a fresh X25519 key exchange and AES-256-GCM. The chat header shows 🔒 *Encrypted*, or ⚠ *Not encrypted* for laptops still on an older version (update them).
- **Set a pairing key.** The key is mixed into the encryption keys, so someone on the same network who doesn't know it can neither read your transfers nor pose as one of your laptops. Without a key, transfers are still hidden from eavesdroppers, but anyone on the network running LanDrop can send to you.
- **Phones via browser are not encrypted yet** (plain HTTP on the local network). Use the phone feature on networks you trust, and don't share the QR code.
- Laptops on LanDrop 1.x / 2.0–2.2 can still send to and receive from 2.3, without encryption.

## Build from source
Requires the [Rust toolchain](https://rustup.rs/) with the MSVC target (Visual Studio Build Tools, "Desktop development with C++").

```
cd rust
cargo build --release
```

Output: `rust\target\release\landrop.exe` — rename it to `LanDrop.exe` to share. The UI (`ui.html`, `m.html` for phones), icon and logo in the repo root are embedded into the EXE at build time, so the single EXE is all you need.

### Project layout
| Path | Purpose |
|---|---|
| `ui.html` | The whole interface (HTML/CSS/JS), shared by all versions |
| `rust/src/main.rs` | Startup, single instance, command-line options |
| `rust/src/api.rs` | HTTP routes for the local UI (`/api/*`) and other laptops (`/peer/*`) |
| `rust/src/transfer.rs` | Sending/receiving text and files, resume, SHA-256 check |
| `rust/src/net.rs` | Minimal streaming HTTP/1.1 server and client |
| `rust/src/discovery.rs` | Finding other laptops (UDP broadcast) |
| `rust/src/state.rs` | Settings, peers, chat history, live events |
| `rust/src/window.rs` | WebView2 window and native drag & drop |
| `rust/src/tray.rs` | Tray icon, menu, notifications |
| `rust/src/install.rs` | Installer, uninstaller, autostart |
| `rust/src/update.rs` | GitHub release check |
| `rust/src/log.rs` | Log file (`landrop.log`, max ~1 MB) |
| `rust/src/secure.rs` | Encrypted channel between laptops (X25519 + AES-256-GCM) |
| `rust/src/phone.rs`, `m.html` | Phones via browser: QR link, phone page, upload/download |
| `landrop.py`, `tray.py`, `build.bat` | The original Python version (1.x), kept for reference |

### Protocol
Laptops find each other with a UDP broadcast on port 47800 and talk HTTP on TCP 47801. Connections between 2.3+ laptops start with an `LDS1` handshake and are encrypted underneath HTTP; requests carry a hash of the pairing key. The Python (1.5/1.6) and Rust (2.x) versions use the same protocol.

For testing several instances on one PC, set `LANDROP_PORT`, `LANDROP_UDP` and `LANDROP_DATA` to different values and run with `--portable`.
