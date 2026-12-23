<p align="right">
  <a href="README.md">简体中文</a> · <b>English</b>
</p>

<p align="center">
  <img src="design/icons/sofalud-icon.png" width="104" alt="SOFALUD">
</p>

<h1 align="center">SOFALUD</h1>

<p align="center">
  <b>Your PC game library and media, made for the living room.</b><br>
  Sit on the couch and browse your games and home theater with one controller.<br>
  <sub>把 PC 游戏库和影视，搬上客厅大屏。</sub>
</p>

<p align="center">
  <b><a href="https://github.com/ump45nose/ps5ish-modular-shell/releases">Download v0.1.0 Release</a></b> ·
  <a href="docs/promo/sofalud-promo.mp4">Watch 61s Promo Video</a> ·
  Windows 10/11 x64 · WebView2 Runtime
</p>

[![SOFALUD 61s Promo Video](docs/promo/sofalud-demo.gif)](docs/promo/sofalud-promo.mp4)

> **Release**: SOFALUD is a standalone Windows living-room console shell built with Rust + Tauri v2. **v0.1.0** is now available on [GitHub Releases](https://github.com/ump45nose/ps5ish-modular-shell/releases) (NSIS installer & portable ZIP).

---

## Built for the Living-Room Screen

### The whole screen becomes your game

Move along the horizontal cover rail and the selected title takes over the entire display with full-bleed artwork and its official logo—legible from across the room. Customize startup with the built-in console boot screen or import your own local video or image.

![Home cover rail switching](docs/promo/feature-home-rail.gif)

### Trailers and soundtracks, fetched for you

Automatically enriches your library for an 85-inch 4K living-room display—fetching official artwork, trailers, and game soundtracks while filtering out low-resolution assets. Official trailers autoplay right on the home screen and seamlessly hand audio back to background music when finished; scroll down into the Game Hub for ambient theme audio, official patch notes, and DLC.

![Auto-playing trailer and game soundtrack](docs/promo/feature-trailer.jpg)

### Your whole library, wall to wall

Unifies Steam, Epic Games, Xbox, and local PC titles in a dense multi-row poster wall with filters for installed games, favorites, collections, platforms, and genres, plus configurable square or portrait grid density. Open any title's hub for playtime and personal "notes for next time" without ever leaving the couch.

![Multi-row library poster wall](docs/promo/feature-library.jpg)

### Every trophy, on display

The dedicated cross-platform **Trophy Cabinet** brings together your trophy level and completion across Steam, PlayStation (PSN), Xbox Live, and Epic Games—putting platinum completions on glowing pedestals, surfacing near-platinum games, and keeping PSN trophies cleanly separate from your PC library.

![Cross-platform Trophy Cabinet](docs/promo/feature-trophies.jpg)

<sub>Trophy and library data in the screenshots are sample data.</sub>

### Then settle in for a movie

Press `L1 / R1` on the top bar to switch from **Games** to **Media**, featuring built-in **EmbyView** (living-room fullscreen client) and **Emby Web** media plugins. Press `×` to launch EmbyView with a controller; when you finish watching and exit, SOFALUD automatically returns to the Media screen with focus back on the same card and background music resumed.

![SOFALUD Media screen with EmbyView and Emby Web plugins](docs/promo/feature-media.jpg)

---

## Also Included

![Theme presets and controller-first UI](docs/promo/feature-themes.jpg)

| Feature | Summary |
| --- | --- |
| Console Themes & Motion | Switch between **PS5 Original**, **Midnight**, and **Ember** with cover-extracted accents, focus motion, and light sweeps |
| Controller-First Navigation | Hot-plug up to 4 controllers (DualSense, Xbox, Switch Pro) with clear on-screen button prompts throughout |
| Custom Boot Screen | Built-in console intro or managed local MP4 / WebM / image copies that survive source moves |
| Multi-Platform Accounts | Embedded official sign-in for Steam, PSN, Xbox Live & Epic Games, encrypted locally via Windows DPAPI |
| In-Game Control Center | Press `Ctrl+Alt+Home` or `View+Menu` in-game to switch audio output or check personal game notes |
| Real FPS & GPU Telemetry | Zero-injection Windows ETW FPS / 1% Low capture plus official AMD / NVIDIA driver library GPU metrics |
| Captures & Wallpaper Wall | Manage screenshots, imported wallpapers, and fetched official artwork in one gallery |
| Coexistence & Safe Migration | Coexists alongside the legacy .NET standalone app and Playnite extension; read-only first-run import preserves existing data |

---

## Installation & Building from Source

Download `SOFALUD_0.1.0_x64-setup.exe` (or the portable ZIP containing `ModularShell.Console.exe`) from [GitHub Releases](https://github.com/ump45nose/ps5ish-modular-shell/releases) — requires Windows 10/11 x64 and Microsoft Edge WebView2 Runtime. You can also build locally from source:

<details>
<summary>Build SOFALUD from source (Windows 10/11 x64)</summary>

Requirements:
- Windows 10/11 64-bit, native PowerShell 5.1 or 7 (do not invoke Linux toolchains from WSL)
- Microsoft Edge WebView2 Evergreen Runtime
- Rustup MSVC x64 toolchain (`x86_64-pc-windows-msvc`, `rustfmt`, `clippy`) + Visual Studio MSVC Build Tools & Windows SDK
- Node 24 & Corepack (pinned to pnpm `10.34.9` and Tauri CLI `2.12.6`)

```powershell
# Build, run checks, and publish locally to artifacts\console
powershell.exe -NoProfile -File .\scripts\build-console.ps1
```

Launch `artifacts\console\ModularShell.Console.exe` after building (an NSIS installer is also generated under `installer\`). See [docs/console.md](docs/console.md) for architecture, controller bindings, and troubleshooting.

</details>

- Legacy .NET standalone guide: [docs/standalone.md](docs/standalone.md)
- Legacy Playnite extension (Modular Shell 0.8.0 — build, usage, verification notes & music credits): [docs/modular-shell-0.8.md](docs/modular-shell-0.8.md)

---

## Data & Privacy

- App state and game notes stay locally in `%LocalAppData%\ModularShell\console\`, separate from WebView2 cache and the install folder.
- Platform sign-in credentials are encrypted locally using Windows DPAPI under your current user account and are never sent to third-party relays.
- Game artwork, trailers, and soundtracks are fetched on demand from public official sources and cached locally—no third-party game media is redistributed with the app.

---

## Documentation & Credits

- [Console Runtime & Capabilities (ZH)](docs/console.md) · [Development Guide (ZH)](docs/DEVELOPMENT.md)
- [4K Automatic Media Pipeline (ZH)](docs/automatic-media-4k.md) · [Media Web Hub Notes (ZH)](docs/media-web-20260911.md)
- Third-party runtimes & licenses (LibVLC LGPL-2.1, FFmpeg, yt-dlp, Node.js, Playnite SDK): [third-party/NOTICE.md](third-party/NOTICE.md)
- Legacy theme default background music (*Dreams Become Real* — Kevin MacLeod, CC BY 4.0): [third-party/THEME-MUSIC.md](third-party/THEME-MUSIC.md)
- Game and film artwork appearing in promotional screenshots and video belongs to its respective publishers and rights holders.
