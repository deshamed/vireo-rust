# Vireo 1.0-b9 — Keel (Open Sea)

**Vireo 1.0-b9** makes extensions easier to reach and keeps pinned extensions on the toolbar. It fixes the Extensions toolbar button, saves each pinned extension with its icon, and shares that state between normal windows.

> **Channel:** **Open Sea** (`Pre-release`) · **Codename:** **Keel** · **Technical SemVer:** `1.0.0-beta.9`. Feedback and bug reports are very welcome in [Issues](https://github.com/deshamed/vireo-rust/issues).

---

## Highlights

### Extensions
- **The Extensions toolbar button opens the right section:** a click now goes to `Settings → Extensions` instead of a blank page.
- **Pin extensions to the toolbar:** use the pin button in Settings to add an extension's icon to the toolbar, next to the Extensions button.
- **Unpin from the toolbar:** right-click a pinned extension button and select *Unpin from toolbar* to remove it. The extension stays installed.
- **Saved between windows:** pin choices and small manifest icons are stored in `extensions.json` and appear in every normal window.

---

## Downloads

### Windows (x64)
> **Requirement:** Windows 10 or 11 with the Microsoft Edge WebView2 Runtime (preinstalled on Windows 11).

| File | Description |
|------|-------------|
| `vireo-v1.0.0-beta.9-windows-x64-setup.exe` | **Installer (recommended)** — per-user by default (no admin required), optional Default Browser registration. |
| `vireo-v1.0.0-beta.9-windows-x64-portable.zip` | Portable archive — extract anywhere and run `vireo.exe`. |
| `vireo-v1.0.0-beta.9-windows-x64.exe` | Standalone release executable. |

### Linux (x86_64)
> **Requirement:** WebKitGTK 4.1 and OpenSSL 3. The `.deb` installs them; for the other files, install the packages of your system that provide WebKitGTK 4.1 and OpenSSL 3.

| File | Description |
|------|-------------|
| `vireo_1.0.0-beta.9_amd64.deb` | Debian / Ubuntu package (`sudo apt install ./vireo_1.0.0-beta.9_amd64.deb`). |
| `Vireo-v1.0.0-beta.9-linux-x86_64.AppImage` | Portable AppImage (`chmod +x` and run). |
| `vireo-v1.0.0-beta.9-linux-x86_64.tar.gz` | Tarball with binary, `.desktop` entry, icons, and docs. |
| `vireo-v1.0.0-beta.9-linux-x86_64` | Standalone release binary. |

### Linux (ARM64)
> **Requirement:** the same as above, on Ubuntu 24.04, Debian 13 or a system as new as those.

| File | Description |
|------|-------------|
| `vireo_1.0.0-beta.9_arm64.deb` | Debian / Ubuntu package. |
| `Vireo-v1.0.0-beta.9-linux-aarch64.AppImage` | Portable AppImage (`chmod +x` and run). |
| `vireo-v1.0.0-beta.9-linux-aarch64.tar.gz` | Tarball with binary, `.desktop` entry, icons, and docs. |
| `vireo-v1.0.0-beta.9-linux-aarch64` | Standalone release binary. |

### macOS
> **Requirement:** macOS 12 or newer.

| File | Architecture | Description |
|------|--------------|-------------|
| `Vireo-v1.0.0-beta.9-macos-arm64.dmg` | Apple Silicon | Disk image installer. |
| `Vireo-v1.0.0-beta.9-macos-arm64.zip` | Apple Silicon | Zipped `.app` bundle. |
| `Vireo-v1.0.0-beta.9-macos-x86_64.dmg` | Intel | Disk image installer. |
| `Vireo-v1.0.0-beta.9-macos-x86_64.zip` | Intel | Zipped `.app` bundle. |

---

## Verify Your Download

Vireo has **no commercial signature yet** (a Microsoft Store release is planned). Two checks tell you that a file is ours and arrived whole.

**Where it was built** ([GitHub CLI](https://cli.github.com), signed in):

```sh
gh attestation verify vireo-v1.0.0-beta.9-windows-x64-setup.exe --repo deshamed/vireo-rust
```

**That it arrived whole**, with `SHA256SUMS.txt` in the same folder:

```sh
# Linux
sha256sum -c SHA256SUMS.txt --ignore-missing
# macOS
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

```powershell
# Windows (PowerShell): compare with the line of the file in SHA256SUMS.txt
Get-FileHash -Algorithm SHA256 .\vireo-v1.0.0-beta.9-windows-x64-setup.exe
```

### Install Warnings on First Run
- **Windows SmartScreen:** *Windows protected your PC* → **More info → Run anyway** (*Mais informações → Executar assim mesmo*).
- **macOS Gatekeeper:** move the app to Applications and run `xattr -cr /Applications/Vireo.app` once.

---

## Known Beta Limitations
- Installers and binaries have no commercial signature, so Windows SmartScreen, macOS Gatekeeper or an antivirus may show a warning.
- macOS builds pass compilation, lint and automated tests, but have not yet been tested by hand on physical macOS hardware. That includes updates there.
- On macOS, WebKit has no way to send the Global Privacy Control and Do Not Track headers, and the vault key is kept in a protected file.
- On Linux, films with copy protection (Netflix, Disney+, Prime Video) don't play: the web engine of the distributions has no Widevine.
- Google can refuse the sign-in of an account in browsers built on WebView2, whatever they do.
- On Linux, downloads use one connection and cannot be paused unless you retry them or use *Ask where to save*.
- On Windows keyboards with `AltGr`, such as US-International, `Ctrl+Alt+S` types a letter. Use `Alt+Shift+S` for Split View there.

---

**License:** MIT · **Repository:** https://github.com/deshamed/vireo-rust

<!-- pt-BR
**Vireo 1.0-b9** facilita o acesso às extensões e mantém as extensões fixadas na barra de ferramentas. Corrige o botão de extensões, guarda cada extensão fixada com o respetivo ícone e partilha esse estado entre janelas normais.

- **Botão de extensões:** o botão da barra de ferramentas abre a secção Extensões das Configurações.
- **Fixar extensões:** use o botão de fixar nas Configurações para mostrar o ícone da extensão na barra de ferramentas.
- **Desafixar:** clique com o botão direito no ícone de uma extensão fixada e escolha a opção para a retirar da barra.
- **Estado guardado:** as escolhas de fixação e os ícones ficam em `extensions.json` e aparecem em todas as janelas normais.
-->

<!-- fr
**Vireo 1.0-b9** rend les extensions plus faciles à atteindre et garde les extensions épinglées sur la barre d’outils. Elle corrige le bouton Extensions, enregistre chaque extension épinglée avec son icône et partage cet état entre les fenêtres normales.

- **Bouton Extensions :** le bouton de la barre d’outils ouvre la section Extensions des paramètres.
- **Épingler une extension :** utilisez le bouton d’épingle dans les paramètres pour afficher l’icône de l’extension sur la barre d’outils.
- **Détacher :** cliquez avec le bouton droit sur l’icône d’une extension épinglée et choisissez de la retirer de la barre.
- **État enregistré :** les choix d’épinglage et les icônes sont enregistrés dans `extensions.json` et apparaissent dans toutes les fenêtres normales.
-->

<!-- ru
**Vireo 1.0-b9** делает расширения удобнее и оставляет закреплённые расширения на панели инструментов. Она исправляет кнопку расширений, сохраняет каждое закреплённое расширение с его значком и передаёт это состояние всем обычным окнам.

- **Кнопка расширений:** кнопка на панели инструментов открывает раздел расширений в настройках.
- **Закрепление:** нажмите кнопку закрепления в настройках, чтобы добавить значок расширения на панель инструментов.
- **Открепление:** нажмите правой кнопкой мыши на значок закреплённого расширения и выберите удаление с панели.
- **Сохранение:** выбранное закрепление и значки хранятся в `extensions.json` и отображаются во всех обычных окнах.
-->
