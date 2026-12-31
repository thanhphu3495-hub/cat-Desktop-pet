<div align="center">

# 🐾 Cat Cursor Pet

**English** | [Tiếng Việt](README.vi.md)

[![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?style=flat-square&logo=windows&logoColor=white)](https://github.com/thanhphu3495-hub/cat-Desktop-pet/releases/latest)
[![macOS](https://img.shields.io/badge/macOS-Apple%20Silicon%20M1--M4-000000?style=flat-square&logo=apple&logoColor=white)](https://github.com/thanhphu3495-hub/cat-Desktop-pet/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-Native%20~1.4MB-DEA584?style=flat-square&logo=rust&logoColor=black)](#build-from-source)

[![License](https://img.shields.io/github/license/thanhphu3495-hub/cat-Desktop-pet?style=flat-square&color=22c55e)](LICENSE)
[![Release](https://img.shields.io/github/v/release/thanhphu3495-hub/cat-Desktop-pet?style=flat-square&color=3b82f6)](https://github.com/thanhphu3495-hub/cat-Desktop-pet/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/thanhphu3495-hub/cat-Desktop-pet/total?style=flat-square&color=16a34a)](https://github.com/thanhphu3495-hub/cat-Desktop-pet/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/thanhphu3495-hub/cat-Desktop-pet/build-release.yml?style=flat-square&label=build)](https://github.com/thanhphu3495-hub/cat-Desktop-pet/actions)

</div>

<p align="center">
  <img src="docs/demo.gif" alt="Cat Cursor Pet — Live 3D Review Demo" width="760" />
  <br />
  <sub><em>100% code-rendered from the real 3D engine — <a href="docs/CatCursorPet_Review.mp4">Watch 1280×720 HD MP4 with real cat SFX</a></em></sub>
</p>

| 12 Procedural 3D Cats | Quick Control Panel |
| :---: | :---: |
| <img src="docs/preview.png" alt="12 Procedural 3D Cats" width="560" /> | <img src="docs/panel.png" alt="Quick Control Panel" width="230" /> |

**Cat Cursor Pet** is an ultra-lightweight **Rust Native** (~1.4 MB) procedural 3D desktop companion for **Windows 10/11** and **macOS Apple Silicon (M1–M4)**. A lively 3D cat follows your cursor seamlessly across multiple monitors, stretches out to carry files & folders with you on top of OS drag previews, plays with a 3D physics yarn ball without clicking through to windows underneath, and stays completely out of your way while you work.

---

## ⬇️ Download

Download the latest pre-built binaries directly from **[Releases](https://github.com/thanhphu3495-hub/cat-Desktop-pet/releases/latest)**:

| Platform | Package | Size | Quick Start |
| :--- | :--- | :---: | :--- |
| **Windows 10 / 11 (x64)** | [`CatCursorPet-Windows-x64.zip`](https://github.com/thanhphu3495-hub/cat-Desktop-pet/releases/latest) | **~800 KB** | Extract → double-click **`CatCursorPet.exe`** (zero runtime install needed) |
| **macOS Apple Silicon (M1–M4)** | [`CatCursorPet-macOS-M4.dmg`](https://github.com/thanhphu3495-hub/cat-Desktop-pet/releases/latest) | **~2 MB** | Open `.dmg` → drag **`CatCursorPet.app`** into **Applications** |
| **Ubuntu 24.04+ / Debian-based (x64)** | [`cat-cursor-pet_*_amd64.deb`](https://github.com/GOG1071/cat-Desktop-pet/releases/latest) | **~2 MB** | `sudo apt install ./cat-cursor-pet_*_amd64.deb` → open **Cat Cursor Pet** from the app launcher |
| **Arch / Omarchy (x64)** | [`cat-cursor-pet-*.pkg.tar.zst`](https://github.com/GOG1071/cat-Desktop-pet/releases/latest) | **~2 MB** | `sudo pacman -U cat-cursor-pet-*.pkg.tar.zst` → open **Cat Cursor Pet** from the app launcher |

> 🐧 **Linux:** the packages also install a rule that lets the desktop user read mice; log out and back in once so the cat reacts to clicks and scrolling. Cursor following works on Hyprland, KDE Plasma (Wayland) and X11; on other Wayland desktops such as GNOME the cat roams on its own.

> 💡 **First run on macOS (M1–M4):**
> 1. Right-click `CatCursorPet.app` → **Open** (or *System Settings → Privacy & Security → Open Anyway*).
> 2. Grant **Accessibility** permission once (*System Settings → Privacy & Security → Accessibility → CatCursorPet*) to enable global clicks, trackpad rolling, Finder drag stretch, yarn click-blocking, and `Ctrl + 1..9` hotkeys.

---

## ✨ Features

- **Ultra-Light Rust Native Host (~1.4 MB, ~20 MB RAM)**: Embeds the full 3D engine, MP3 sound effects, 12 tray icons, and native Win32 / CoreGraphics input hooks into a single lightweight binary — **zero cursor stutter** even on 1000Hz gaming mice.
- **12 Procedural 3D Cats** with depth-tested 3D neck-wrapped collars & gravity-anchored bells that stay locked across every turn and curled sleep pose:
  - **6 Custom 3D-Morphed Breeds**: *Twin-Tail Kitsune* (tall fox ears + independent twin fluffy tails), *Scottish Fold Mochi* (drooping folded ears + back sakura blossom), *Bobtail Calico* (Japanese pom-pom bobtail), *Fluffy Ragdoll* (3D chest ruff + sapphire eyes), *Chubby Shorthair* (round plush cheeks & thick tail), and *Starlight Galaxy* (long spirit ears + crescent moon & nebula).
  - **6 Classic Coats**: *Black, Orange Tabby, Snow White, Smoke Grey, Cream, and Tuxedo*.
- **Interactive File / Folder Dragging**: Hold left-click to drag any file, folder, or window — the cat stretches its front paws right onto it while automatically elevating above OS drag previews (`SysDragImage` on Windows / `CGScreenSaverWindowLevel` on macOS).
- **Non-Pass-Through 3D Yarn Ball**: Left-click & drag the yarn ball directly without accidentally clicking apps underneath (clicks on the yarn hitbox are swallowed natively at the OS hook level); right-click the yarn to kick it playfully.
- **Seamless Multi-Monitor & Anti-Flicker**: Walks freely across multi-monitor setups (and macOS Spaces / fullscreen apps), passes all scrolls & scrollbar drags cleanly, and locks `sRGB` to prevent Windows 11 HDR/MPO brightness flicker.
- **Quick Control Panel**: Click the cat icon in your Windows System Tray or macOS Menu Bar to switch breeds, resize (`65%–200%`), toggle sounds, spawn `+1 Extra Cat`, or enable Launch at Startup.

---

## ⌨️ Global Hotkeys (`Ctrl + 1..9`)

| Hotkey | Action | Hotkey | Action |
| :---: | :--- | :---: | :--- |
| **`Ctrl + 1`** | **Meow!** (with comic bubble) | **`Ctrl + 6`** | Cycle through all 12 cats |
| **`Ctrl + 2`** | Purr & spin with floating hearts | **`Ctrl + 7`** | Switch mode (*Follow / Free Roam / Sleep*) |
| **`Ctrl + 3`** | Dizzy spin-fall | **`Ctrl + 8`** | Toggle forehead **Loading** spinner |
| **`Ctrl + 4`** | Long stretch | **`Ctrl + 9`** | Hide / Show cat |
| **`Ctrl + 5`** | Toss a fresh yarn ball | *(Optional)* | Switchable to `Ctrl + Alt + 1..9` in QuickPanel |

---

## 🛠️ Build from Source

```bash
# Windows 10 / 11 (x64)
cd rust
cargo build --release

# macOS Apple Silicon (M1–M4) — builds signed CatCursorPet.app & CatCursorPet-macOS-M4.dmg
sh BUILD_MACBOOK_M4.command
```

### 🐧 Linux (Wayland + X11)

```bash
# Arch / Omarchy
sudo pacman -S --needed webkit2gtk-4.1 gtk3 gtk-layer-shell webkitgtk-6.0 gtk4 gtk4-layer-shell libayatana-appindicator gst-plugins-good libpulse
# ...or build and install it as a package from this clone: cd packaging/linux && makepkg -si
# Debian / Ubuntu 24.04
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libgtk-layer-shell-dev libwebkitgtk-6.0-dev libgtk-4-dev libgtk4-layer-shell-dev libayatana-appindicator3-dev libx11-dev gstreamer1.0-plugins-good pulseaudio-utils
# Ubuntu 24.04 has no libgtk4-layer-shell-dev: drop it there and run packaging/linux/build-deb.sh, which builds it and makes a .deb

cd rust && cargo build --release      # builds CatCursorPet and CatCursorPetOverlay
./target/release/CatCursorPet          # --show-panel opens the control panel on start
```

- **Overlay process (Wayland)**: the cat is drawn by `CatCursorPetOverlay`, a GTK4 + WebKit 6 process the app starts from its own folder (keep both binaries together). GTK3's web view copies every full-screen frame from the GPU back to the CPU; GTK4 hands frames to the compositor directly, which measured about half the CPU at 60 fps. Without the helper (or on X11) the app falls back to its GTK3 overlay. **Frame rate** and **Renderer** (GTK default / OpenGL / Vulkan, applied on restart) are in the control panel; on NVIDIA, OpenGL measured far cheaper than Vulkan.

- **Wayland**: the cat and the control panel are `wlr-layer-shell` overlay surfaces (namespaces `cat-cursor-pet` and `cat-cursor-pet-panel`). Wayland gives apps no global cursor, so cursor following uses the **Hyprland** IPC socket, or on **KDE Plasma** a small KWin script the app loads (it reports the cursor over D-Bus and is removed on quit); on other Wayland compositors (GNOME, …) the cat roams on its own. In "All monitors" mode the cat hops to whichever monitor the cursor is on.
- **X11**: one always-on-top window spans every monitor; cursor and mouse buttons come from `XQueryPointer`, so drag-stretch works too.
- **Yarn ball**: the overlay only takes clicks on the yarn, so you can grab it (left) or kick it (right) directly. Clicks everywhere else go to the apps underneath.
- **Hotkeys**: Wayland has no global key grabs, so bind `CatCursorPet --action N` in your compositor (`1`–`9` = the `Ctrl + 1..9` actions, `0` = quit):

  ```ini
  # hyprland.conf
  bind = SUPER ALT, 1, exec, CatCursorPet --action 1
  bind = SUPER ALT, 5, exec, CatCursorPet --action 5
  ```
- The tray icon (StatusNotifierItem) opens a menu with **Open panel**; settings and `vrm/` live in `~/.local/share/CatCursorPet/`, and *Launch at startup* writes `~/.config/autostart/cat-cursor-pet.desktop`.
- **Clicks & scroll on Wayland**: no compositor exposes global mouse buttons, so the app reads mice from `/dev/input` (mice only, never keyboards). Give the logged-in user access to mouse devices once:

  ```bash
  echo 'SUBSYSTEM=="input", KERNEL=="event*", ENV{ID_INPUT_MOUSE}=="1", TAG+="uaccess"' | sudo tee /etc/udev/rules.d/70-cat-cursor-pet-mouse.rules
  sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=input
  ```
  Without it the cat still follows the cursor, but only reacts to clicks on the yarn ball.
- **Roam mode** stays on the monitor it is on; only *Follow* hops between monitors with the cursor.

---

## ⭐ Star History

[![Star History Chart](https://api.star-history.com/svg?repos=thanhphu3495-hub/cat-Desktop-pet&type=Date)](https://star-history.com/#thanhphu3495-hub/cat-Desktop-pet&Date)

## 📄 License

Cat Cursor Pet is open source under the [MIT License](LICENSE).

## VRM crawler pet (experimental)

Drop any `.vrm` model into `data/vrm/` (next to the exe), open the quick panel and pick **Pet type -> VRM (4-leg crawl)** plus the model. The character crawls on all fours after your cursor with a procedural trot gait - no animation files needed. Models are never bundled; you supply your own.

