<div align="center">

<img src="app/assets/icon.png" width="88" alt="">

# LanDrop

**Send files and messages between Windows laptops, Android phones and Android TV over your own Wi-Fi.**<br>
No cable, no account, no internet. No file size limit.

<a href="https://github.com/sandymind/landrop/releases/latest/download/LanDrop.exe"><img src="https://img.shields.io/badge/Download-Windows-3B82F6?style=for-the-badge" alt="Download for Windows" height="40"></a>
&nbsp;
<a href="https://github.com/sandymind/landrop/releases/download/android-v1.10.0/LanDrop-Android-1.10.0.apk"><img src="https://img.shields.io/badge/Download-Android_%26_TV-22A06B?style=for-the-badge" alt="Download for Android and Android TV" height="40"></a>

Windows 10/11 (64-bit), about 2 MB · Android 7.0+ phones and TVs, one APK · iPhone: works in the browser

<img src="docs/img/windows.png" width="820" alt="LanDrop on Windows: device list on the left, a chat with messages, a photo and a 3 GB video on the right">

</div>

## What it does

- **Finds your devices by itself.** Open LanDrop on the same Wi-Fi and they appear in the list.
- **Whole folders.** Send a folder from a Windows laptop, an Android phone or a TV, and it arrives as a folder on the other device. Phone browsers and older versions get it as a ZIP.
- **Any size.** Files are read straight from disk. If the Wi-Fi drops, the transfer continues where it stopped, and every file is checked with SHA-256.
- **Encrypted between LanDrop apps** (X25519 + AES-256-GCM). Set a pairing key and only devices with the same key can connect.
- **You decide who can send.** Block a device, or ask before accepting from new ones.
- **Light.** About 5 MB of RAM in the Windows tray.
- **English and Bahasa Indonesia.**

## Send a video from your phone and watch it on the TV

<img src="docs/img/tv.png" width="820" alt="LanDrop on Android TV: QR code to send from a phone, and a list of received videos">

Share it from the Gallery to LanDrop, or scan the QR code on the TV with any phone, no app needed. The TV shows a card when it arrives: press **OK** to play. Files can be saved to a USB flash drive, and you can send from the TV too.

## On the phone

<img src="docs/img/phone.png" width="560" alt="LanDrop on an Android phone: device list and a chat with a video and a photo">

Every device is a chat. In the Gallery or any other app, choose **Share → LanDrop**.

## Install

| | Steps |
|---|---|
| **Windows** | Open [LanDrop.exe](https://github.com/sandymind/landrop/releases/latest/download/LanDrop.exe) and choose **Yes** to install. If *"Windows protected your PC"* appears, click **More info → Run anyway** (the EXE is not digitally signed yet). If Windows Firewall asks, allow **Private networks**. |
| **Android phone** | Open [the APK](https://github.com/sandymind/landrop/releases/download/android-v1.10.0/LanDrop-Android-1.10.0.apk) and allow installing from that source. |
| **Android TV** | The same APK: open it with the *Downloader* app, or copy it with a flash drive. |
| **iPhone, or no app** | Click the phone button in LanDrop on the laptop and scan the QR code. |

LanDrop tells you when a new version is out. All versions: [Windows](https://github.com/sandymind/landrop/releases/latest) · [Android](https://github.com/sandymind/landrop/releases?q=android-v&expanded=true)

## Devices don't show up?

- Put both on the same Wi-Fi. Guest and public Wi-Fi often block devices from seeing each other; a phone hotspot works.
- On Windows, set the network to **Private** and allow LanDrop in the firewall (TCP 47801, UDP 47800).
- If you use a pairing key, it must be the same on all devices.

More in the [guide](docs/guide.md#if-devices-dont-show-up).

## Privacy and security

Files go directly from one device to the other, never through a server. LanDrop itself only goes online to check GitHub for a new version. Sending **through a phone's browser is not encrypted**, so use that only on Wi-Fi you trust, and don't share the QR code. Details: [Security](docs/guide.md#security).

## More

- [Guide](docs/guide.md): all features and settings, TV permissions, command-line options, uninstalling
- [Building from source](docs/building.md): Rust (Windows), Flutter + Kotlin (Android)

Made by **Sandy Mind** · [sandymind.my.id](http://sandymind.my.id/) · Support development on [Saweria](https://saweria.co/sandymind) ☕
