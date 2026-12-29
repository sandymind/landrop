# LanDrop guide

Everything LanDrop can do, setting by setting. New here? Start with the [README](../README.md).

- [Requirements](#requirements)
- [Install on each laptop](#install-on-each-laptop)
- [Usage](#usage)
- [Phones (Android & iPhone)](#phones-android--iphone)
- [Android (TV and phone)](#android-tv-and-phone)
- [Tray icon](#tray-icon)
- [Language](#language)
- [Important settings (⚙)](#important-settings-)
- [If devices don't show up](#if-devices-dont-show-up)
- [Where things are stored](#where-things-are-stored)
- [Command-line options](#command-line-options)
- [Uninstall](#uninstall)
- [Security](#security)
- [What's new in 2.0](#whats-new-in-20)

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
- **Folders**: drag & drop a folder into the chat window, use the **folder** button next to **+**, or copy it in File Explorer and press **Ctrl+V**. A folder is one item in the chat with one progress bar and one **✕ Cancel**, and it arrives as a normal folder with its subfolders, empty folders and file dates. An interrupted folder resumes too. Phones using the browser, Android apps before 1.9.0 and laptops with an older LanDrop receive it as `Name.zip`; if that ZIP contains very long paths (over 260 characters), File Explorer shows it as empty, so open it with another tool such as 7-Zip. The receiving laptop briefly needs about twice the folder's size in free space. If a folder can't be unpacked there, it is kept as a ZIP. Shortcuts to other folders (symbolic links, junctions) are skipped. (Windows 2.8.0)
- **Many files at once**: every file you drop shows up in the chat right away. Different devices receive at the same time; for one device, one large file and one small file (under 20 MB) go together and the rest show *Waiting…*, so a photo never waits for a long video.
- **Cancel**: click **✕ Cancel** on any file that is waiting, being sent or being received, or **✕ Cancel all** at the bottom of the chat. It stops on both sides and the partial file is deleted. In the Android app: tap ✕ on the file; on the TV, select the file and press **OK**. Phones using the browser have the same button for their uploads. A device with an older LanDrop also stops, but shows *Failed* instead of *Cancelled*. (Windows 2.6.0, Android 1.8.0)
- **Interrupted transfers resume**: if the connection drops (Wi-Fi blip, the other laptop restarts LanDrop), LanDrop reconnects for up to 2 minutes and continues from where it stopped. Every file is checked with SHA-256 before it's saved, so a damaged file is never kept.
- **Send to all devices**: pick **All devices** at the top of the list. Text, images, and files go to every online laptop at once. If some fail, the message shows ⚠ "Sent to 1/2 devices" (hover to see why).
- **Block a device**: click ⦸ at the top of a chat. Everything it sends (from the app or a phone browser) is refused before anything is saved, and it disappears from your list; the sender sees *Blocked by the receiver*. Unblock in ⚙ Settings → **Blocked devices**. On Android TV/phone: select something it sent → **Block sender**.
- **Ask first for new devices** (optional, off by default): in Settings, turn on *Ask before accepting from new devices*. A device that has never sent anything to you must be allowed first: you get *"Infinix wants to send — Allow / Decline"* (on the TV, a card in the corner). The sender waits a few seconds for your answer; if you answer later, send it again. Since Windows 2.8.1 and Android 1.9.0 the sender is told it is waiting for your answer; older versions only kept retrying on large files. Allowed devices are never asked again.
- **Flood protection**: one device can send at most 30 files/messages per minute; more are refused for a minute. When you send more than 30 files, LanDrop waits and continues by itself. When a device sends many items in a row, you get one combined notification instead of one per file (on the TV, a card with a **Block** button).
- Received files are saved to `Downloads\LanDrop` (changeable in ⚙ Settings).
- **About LanDrop**: the ⓘ button next to ⚙, or right-click the tray icon → About LanDrop.
- **Updates**: LanDrop checks [GitHub Releases](https://github.com/sandymind/landrop/releases) for a newer version when its window opens and every 12 hours. When there is one, a bar appears above the chat (and a notification if the window is closed). Click **Update now**: LanDrop downloads the new version, checks its SHA-256 against the one GitHub publishes, waits for running transfers to finish, then restarts by itself. Chats, settings, shortcuts and the *Start with Windows* choice stay as they are. **Later** hides the bar for a day. If anything goes wrong, the current version stays. (Windows 2.7.0; older versions, and LanDrop run without installing, offer **Download update** instead: run the downloaded `LanDrop.exe` and choose **Yes**.)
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

- **Folders** sent from a Windows laptop (2.8.0 or newer) or another Android device (1.10.0 or newer) arrive as real folders: tap one (**OK** on the TV) to browse it and open its files. On a TV that saves to a flash drive, the folder is unpacked straight onto the drive. The device briefly needs about twice the folder's size in free space; a folder that can't be unpacked is kept as a ZIP. (Android 1.9.0)

### Phone

- **Updates itself**: when a new version is on GitHub, LanDrop offers it (on the phone when you open it, on the TV as a card in the corner — OK = Update). It downloads the APK and opens Android's installer; the first time, Android asks you to allow LanDrop to install apps. Check any time in About → **Check for updates**.
- Chat-style, like LanDrop on Windows: the main screen lists your devices (online first, with the last message), tap one to open the conversation. Send text with the message box, and files or a whole folder with 📎; received photos show as thumbnails, tap a file to open it, long-press a message to copy, delete or block. Long-press a device in the list to delete the whole chat; received files stay in their folder.
- **Send a folder**: tap 📎 → **A whole folder**, choose where it is (such as DCIM or Documents), open the folder and tap **Use this folder**. No storage permission is needed. Android doesn't let apps pick a few places, such as the top of the storage or the Download folder itself; pick a folder inside them. File names that Windows doesn't allow are adjusted. It arrives as a normal folder on Windows 2.8.0+ and Android 1.9.0+, and as a ZIP on older versions. (Android 1.10.0)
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
- **Send from the TV**: press **Send files** at the top right, pick files with the remote (**OK** opens a folder or ticks a file, **right** jumps to *Send*, **BACK** goes up one folder), then choose the laptop, phone or TV. *Share → LanDrop* from other TV apps works too. To send a whole folder, open it, press **right** and choose **Send this folder** (Android 1.10.0).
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
