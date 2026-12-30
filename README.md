<p align="center">
  <img src="assets/icons/vireo-128.png" width="84" height="84" alt="Vireo logo" />
</p>
<h1 align="center">Vireo</h1>
<p align="center">
  A lightweight desktop browser written in Rust.<br />
  It uses the web engine already on your computer.
</p>
<p align="center">
  <a href="#film">Film</a> &middot; <a href="#preview">Preview</a> &middot; <a href="#platforms">Platforms</a> &middot; <a href="#updates">Updates</a> &middot; <a href="#extensions-on-windows">Extensions</a> &middot; <a href="#community-fixes">Community fixes</a> &middot; <a href="#build-on-windows">Build</a> &middot; <a href="#credits-and-license">Credits</a> &middot; <a href="LICENSE">MIT License</a>
</p>

## Film

[![Watch the Vireo film](docs/preview/film-poster.jpg)](docs/preview/vireo-film.mp4)

[Watch the 40-second film (MP4, 25 MB)](docs/preview/vireo-film.mp4). It shows the New Tab page, unpacked extensions, private windows, and workspaces. The music, whooshes, and mouse clicks were made for this film.

## Preview

![Vireo New Tab page](docs/preview/newtab.png)

Vireo does not bundle Chromium. It uses the web engine already installed on your system, and the interface is embedded HTML, CSS, and JavaScript. Your profile, history, settings, and local vault stay on your computer.

| Extensions in Settings (sample) | Private window |
|:---:|:---:|
| ![Extensions in Settings](docs/preview/extensions.png) | ![Private window](docs/preview/private.png) |

The Extensions preview shows a sample unpacked extension named Reading Mode.

## Platforms

- Windows: WebView2 is the primary target and the only platform with browser extensions. Extensions need WebView2 runtime `120.0.2210.55` or newer. The release page has an NSIS setup `.exe`, a portable ZIP, and a standalone `.exe`.
- Linux: WebKitGTK 4.1, with x86_64 and ARM64 downloads on the release page: `.deb`, AppImage, tarball, and standalone binary.
- macOS: WKWebView, with Apple Silicon and Intel downloads on the release page: `.dmg` and zipped `.app`.

## Updates

Open Settings, then About, and select **Check for updates**. Vireo checks the [releases of this repository](https://github.com/deshamed/vireo-rust/releases) and shows the update card when a newer version exists. Select **Update and restart** to install it.

**Check for updates automatically** and **Automatically update Vireo on launch** are both on by default. Vireo checks at startup and once a day, downloads the file for how it was installed, checks it against `SHA256SUMS.txt`, and stages it for the next restart. A Linux `.deb` asks for your system password before `apt` installs it. If Vireo cannot install the file itself, the update card shows **View on GitHub** instead of **Update and restart**. On macOS, an application in a place it cannot change opens the new `.dmg` for you.

## Extensions on Windows

Settings has an Extensions section. Add unpacked Manifest V2 and V3 extensions from a folder, turn them on or off, reload them after editing their files, and open their popup and options pages in Vireo tabs. Private windows do not load extensions. The Extensions toolbar button opens this section.

Vireo also installs extensions downloaded from the Chrome Web Store with Add to Chrome. The `.crx` file is unpacked into the Vireo profile and loaded in normal windows. Some extensions need browser APIs that WebView2 does not provide, so they may not work.

## What else is inside

- Ad and tracker blocker with per-site controls.
- Tab groups, split view, workspaces, and sites as apps.
- Time Machine with locally saved pages and comparisons.
- Local password, payment, contact, and document vault.
- Dark, light, and custom themes, plus English, Portuguese, French, and Russian.

## Community fixes

All 52 issues in the [Gunwale issue tracker](https://github.com/Hansolox80/gunwale/issues) were reviewed. These fixes from that list are included here. The reporters and authors are credited in [CREDITS.md](CREDITS.md).

- **View page source (#54):** View page source now opens the source of the page on Windows, not an error page. Based on PR #55 by ItzKubass.
- **Private New Tab space (#57):** Private New Tab pages no longer keep an empty bookmarks bar row. Based on PR #63 by ItzKubass.
- **Background media tabs (#65):** A tab whose sound briefly stops stays awake for 30 seconds, so a playlist starts its next track. Based on PR #66 by ItzKubass.
- **Smooth mode motion (#75):** Tabs, toolbars, the sidebar, and window controls animate in Smooth mode. Based on PR #77 by HARAJIT05.
- **Sidebar tab settings (#58):** Tab width and "When many tabs are open" dim when the vertical sidebar is on. Tab style keeps Underline available for the sidebar.
- **Middle-click on sidebar tabs (#59):** Middle-click closes a tab in a scrolling sidebar instead of starting auto-scroll.
- **Multiple desktops on Windows (#20):** Launching Vireo on another virtual desktop opens a new window there instead of switching back. Based on PR #21 by Abhiruk.
- **Local network HTTP on macOS (#45):** The macOS app packaging now allows plain HTTP on the local network. This change has not been tested on macOS.

Large features such as multiple profiles, bookmark folders, and proxy settings are not included. Smaller open reports are also not included, such as remembering window size and maximized state (#85), Ctrl+Tab through recent tabs (#86), and sidebar label clipping while expanding (#78).

## Build on Windows

You need Rust stable, the WebView2 runtime, and the Visual Studio C++ build tools.

```sh
cargo build --release
./target/release/vireo.exe
```

To run Vireo without touching your real profile, set `MB_PROFILE_DIR` to a temporary folder. `src/config.rs` names the variable.

## Credits and license

Vireo is an independent fork of [Gunwale](https://github.com/Hansolox80/gunwale), created by Hansolox80 and contributors. Gunwale is licensed under the [MIT License](LICENSE), and this repository keeps that license and copyright notice.

Thank you to everyone who reported issues and sent fixes to Gunwale. [CREDITS.md](CREDITS.md) lists the people whose work is included here. Third-party components and their licenses are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Vireo is not affiliated with or endorsed by Gunwale or its maintainers.
