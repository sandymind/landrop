# Building LanDrop

## Windows app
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
| `rust/src/folder.rs` | Folders: streamed as an uncompressed ZIP, unpacked on arrival |
| `rust/src/window.rs` | WebView2 window and native drag & drop |
| `rust/src/tray.rs` | Tray icon, menu, notifications |
| `rust/src/install.rs` | Installer, uninstaller, autostart |
| `rust/src/update.rs` | GitHub release check, download, verify and self-update |
| `rust/src/log.rs` | Log file (`landrop.log`, max ~1 MB) |
| `rust/src/secure.rs` | Encrypted channel between laptops (X25519 + AES-256-GCM) |
| `rust/src/phone.rs`, `m.html` | Phones via browser: QR link, phone page, upload/download |
| `landrop.py`, `tray.py`, `build.bat` | The original Python version (1.x), kept for reference |

### Protocol
Laptops find each other with a UDP broadcast on port 47800 and talk HTTP on TCP 47801. Connections between 2.3+ laptops start with an `LDS1` handshake and are encrypted underneath HTTP; requests carry a hash of the pairing key. The Python (1.5/1.6) and Rust (2.x) versions use the same protocol.

For testing several instances on one PC, set `LANDROP_PORT`, `LANDROP_UDP` and `LANDROP_DATA` to different values and run with `--portable`.

## Android app
One APK for phones and TVs, in `app/`: a Flutter UI and a Kotlin core that speaks the same protocol. With the [Flutter SDK](https://docs.flutter.dev/get-started/install) installed:

```
cd app
flutter build apk --release
```

## README screenshots
The phone and TV pictures in `docs/img` are drawn from the real UI with sample data: in `app`, run `flutter test tool/screenshots.dart --dart-define=PHOTO=C:/path/photo.jpg`.
