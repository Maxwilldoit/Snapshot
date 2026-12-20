<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" alt="Snapshot" width="108" />
</p>

<h1 align="center">Snapshot</h1>

<p align="center">
  Open-source screenshot and window recording tool for Windows, macOS, and Linux.<br />
  Captures copy to the clipboard and save to local History automatically — with quick redaction, click-through pins, offline OCR search, clipboard history, and a Prompt Library.
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#workflows">Workflows</a> ·
  <a href="#4-single-window-recording-and-recovery">Recording</a> ·
  <a href="#cheat-sheet">Cheat Sheet</a> ·
  <a href="#desktop-companion">Companion</a> ·
  <a href="#platform-support">Platform Support</a> ·
  <a href="#building-from-source">Build</a> ·
  <a href="#contributing">Contribute</a>
</p>

<p align="center"><a href="README.zh-CN.md">简体中文</a> · English</p>

<p align="center">
  <a href="https://github.com/Maxwilldoit/Snapshot/releases/latest"><img src="https://img.shields.io/github/v/release/Maxwilldoit/Snapshot?label=release&logo=github" alt="Latest Release" /></a>
  <a href="https://github.com/Maxwilldoit/Snapshot/releases"><img src="https://img.shields.io/github/downloads/Maxwilldoit/Snapshot/total?label=downloads" alt="Downloads" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-007aff" alt="Windows | macOS | Linux" />
  <img src="https://img.shields.io/badge/stack-Tauri%202%20%2B%20Rust-dea584?logo=rust" alt="Tauri 2 + Rust" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-2ea44f" alt="MIT" /></a>
  <a href="https://linux.do/"><img src="https://img.shields.io/badge/community-LINUX%20DO-f59e0b" alt="LINUX DO" /></a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/en/history-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/en/history.png" />
    <img src="docs/screenshots/en/history.png" alt="Snapshot History timeline" width="920" />
  </picture>
</p>

<p align="center">
  <sub>Follows system language and light/dark appearance. All captures, recordings, and OCR indices stay local.</sub>
</p>

---

## Workflows

Every window or region capture **copies to your clipboard and saves to local History at the same time** — never lost on your next copy, and never scattered across your desktop.

### 1. Region Capture & Click-Through Pins

While selecting a region, press `P` to pin to the desktop, `M` to open Markup, or `T` to copy recognized text (the capture is still saved in History):

<p align="center">
  <img src="docs/screenshots/en/region-capture.png" alt="Region capture fine-tuning overlay" width="920" />
</p>

Pins float above your workspace. Press `L` for **translucent click-through** so clicks pass straight to the editor underneath, and right-click the companion (or use the Quick Menu shortcut) anytime:

<p align="center">
  <img src="docs/screenshots/en/desktop-workflow.png" alt="Translucent click-through pin over an IDE with Quick Menu" width="920" />
</p>

- **Pixel fine-tuning**: Hold `Space` while dragging to pan; hold `Shift` on release to adjust via corner handles or arrow keys.
- **Pin zoom & unlock**: Scroll to zoom, `Option/Alt + Scroll` for opacity, double-click for 1:1 physical pixels; hover a click-through pin's upper-right corner to unlock it, or unlock all from the Quick Menu or tray.

---

### 2. Redaction & Markup

Press `M` to choose Pixelate or Solid redaction. Use Solid redaction to cover sensitive text with opaque black pixels before sharing, then highlight the lines you want others to see.

<p align="center">
  <img src="docs/screenshots/en/annotate.png" alt="Markup window with Mosaic redaction, Highlighter, and Pen" width="900" />
</p>

- **Focused tools**: Select, Pen, Highlighter, Pixelate, Solid redaction, and non-destructive Crop (undo or re-crop anytime in original image coordinates).
- **Sharing a redacted image.** Choose **Save and Copy** to paste the edited image. After redaction, `Cmd/Ctrl + S` asks whether to copy as well. **Save Only** leaves the clipboard unchanged, so it may still contain the original.
- **The original image.** Saving an edit moves the original to Trash, clears its search index, and closes its desktop pins.

---

### 3. In-Image Text Search & Filters

Captures are indexed locally in the background via Apple Vision on macOS or Tesseract on Windows and Linux — search History by any word inside an image:

<p align="center">
  <img src="docs/screenshots/en/ocr-search.png" alt="Offline OCR search matching text inside a screenshot" width="900" />
</p>

- **Combine filters** to narrow results by type, source app, favorites, pinned status, and file size.
- **Preview and copy text.** Hover over a thumbnail for a lossless preview, or right-click a capture or pin and choose **Copy Text from Image**.
- **Screenshot recovery.** If the index is missing or damaged, Snapshot checks the backup and the screenshots in the save folder. Files with no surviving record appear as **Recovered screenshot**. Their app names, favorites, and pins may be lost.

---

### 4. Single-Window Recording and Recovery

Both the standard edition and Lite record just the window you select and save the video locally as an MP4. You can record system audio, your microphone, or both. System audio may include sounds from other apps.

- **Hardware encoding first.** Snapshot tries hardware H.264 encoding at the recording resolution and automatically uses software encoding if the device or driver doesn't support it.
- **Encoder failure.** If window capture still works, Snapshot tries to continue recording to a new MP4 using software encoding. Check both clips in History for a possible gap at the switch.
- **Closed window or write error.** Snapshot stops recording and tries to preserve the footage already written.
- **Recovery after an unexpected exit.** The next time you open Snapshot, it checks for interrupted recordings and adds recoverable clips to History. Unwritten footage may be lost.
- **Recording diagnostics.** For long errors, Snapshot shows a short summary. Choose **Open recordings folder** to check the files or **Copy details** to get the diagnostics. Check for local paths before sharing them.

The window capture and recording shortcuts both open the window picker. Press the recording shortcut again to stop. Snapshot flags conflicting shortcuts in Settings, and you can pause global shortcuts from the tray.

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/capture.png" alt="Capture and Recording settings" /><br />
      <sub><b>Capture &amp; Recording</b> — formats, save folders, shutter sound &amp; audio</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/shortcuts.png" alt="Global shortcuts settings" /><br />
      <sub><b>Global Shortcuts</b> — custom bindings with conflict detection</sub>
    </td>
  </tr>
</table>

---

### 5. Clipboard History & Prompt Library

Keep recurring commands, copied images, and reusable AI prompts one shortcut away:

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/clipboard.png" alt="Clipboard history" /><br />
      <sub><b>Clipboard History</b> — honors password-manager privacy markers and skips Snapshot's own captures</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/prompts.png" alt="Prompt Library" /><br />
      <sub><b>Prompt Library &amp; Rewriter</b> — saved templates, a customizable library shortcut, and draft rewriting</sub>
    </td>
  </tr>
</table>

- **Linux clipboard.** The standard edition uses XFixes notifications on X11 to avoid rereading unchanged images. It falls back to polling when notifications are unavailable. Lite does not collect clipboard history.
- **Credential safety**: Connect any OpenAI-compatible endpoint or local Ollama to rewrite rough drafts. API keys live in your OS credential store (Keychain / Credential Manager / Secret Service) and require re-confirmation if the base URL changes.

---

## Cheat Sheet

| Context | Keys & Gestures |
|---|---|
| **Region Capture** | `Space` pan · hold `Shift` on release to fine-tune (arrows adjust end, `Option/Alt` adjusts start, `Shift` 10 px step) · `P` pin · `M` mark up · `T` copy text · `Enter` confirm · `Esc` cancel |
| **History** | Hover for lossless preview · `F` favorite · `Cmd/Ctrl + C` copy · `P` pin · `Delete` / `Backspace` trash |
| **Markup Window** | `1`–`5` (`V / P / H / M / C`) tools · `Cmd/Ctrl + Z` undo (`Shift` redo) · `Cmd/Ctrl + C` copy · `Cmd/Ctrl + S` save (choose whether to copy after redaction) · `Cmd/Ctrl + Enter` save & copy |
| **Desktop Pins** | Scroll zoom · `Option/Alt + Scroll` opacity · double-click or `1 / 0` for 1:1 pixels · `L` click-through (hover upper-right corner to unlock) · right-click menu · `Esc` close |
| **Clipboard & Trash** | Click a clipboard row to copy · swipe left or press `←` for row delete / restore (`→` or `Esc` to close) |

---

## Desktop Companion

By default, the companion shows your **active app icon** as a right-click anchor for the Quick Menu (and double-click App Launchpad on Windows and Linux). Install animated packs in one click from the [Pets catalog](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md), or drag in GIF, transparent WebM, or ZIP files:

<p align="center">
  <img src="docs/screenshots/en/companion.png" alt="Desktop Companion settings" width="900" />
</p>

- **Custom packs**: One file per action (`idle` sets default; `walk` / `run` sets movement and auto-mirrors single-sided sprites), with automatic solid-background stripping for GIFs — see the [Pets authoring guide](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md#给素材作者按事件设计动作).

### Makima · Pixel

Click to cycle poses, drag for directional walking, with visual reactions for capture success, failure, recording, and pause:

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/makima/idle.gif" width="104" alt="Idle"><br><sub>Idle</sub></td>
    <td align="center"><img src="docs/screenshots/makima/wave.gif" width="104" alt="Wave"><br><sub>Wave</sub></td>
    <td align="center"><img src="docs/screenshots/makima/think.gif" width="104" alt="Think"><br><sub>Think</sub></td>
    <td align="center"><img src="docs/screenshots/makima/peek.gif" width="104" alt="Peek"><br><sub>Peek</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/makima/jump.gif" width="104" alt="Jump"><br><sub>Jump</sub></td>
    <td align="center"><img src="docs/screenshots/makima/walk-left.gif" width="104" alt="Walk Left"><br><sub>Walk Left</sub></td>
    <td align="center"><img src="docs/screenshots/makima/walk-right.gif" width="104" alt="Walk Right"><br><sub>Walk Right</sub></td>
    <td align="center" valign="middle"><sub>Reactions ↓</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/makima/feedback-success.gif" width="104" alt="Success"><br><sub>Success</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-failure.gif" width="104" alt="Fail"><br><sub>Fail</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-recording.gif" width="104" alt="Recording"><br><sub>Recording</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-paused.gif" width="104" alt="Paused"><br><sub>Paused</sub></td>
  </tr>
</table>

> **Unofficial Fan-Derivative Disclaimer**: Third-party character previews (such as Makima) and optional external catalog packs are unofficial, non-commercial fan/AI-generated demonstrations unaffiliated with the original rightsholders. All character IP belongs to its respective owners and is excluded from the MIT commercial grant — **removed immediately upon rightsholder request**.

### Chubby Whale / 大肥鱼

Adapted from [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) — supports left-click bounce, drag-and-throw physics, double-click slingshot, double-click sleep, and 100+ transparent daily clips (right-click stays Snapshot's Quick Menu):

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/dsh-pet/run-turn-left.gif" width="168" alt="Turn &amp; Run"><br><sub>Turn &amp; Run</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/sway-dance.gif" width="168" alt="Sway Dance"><br><sub>Sway Dance</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/look-around.gif" width="168" alt="Look Around"><br><sub>Look Around</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/coding.gif" width="168" alt="Coding"><br><sub>Coding</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/dsh-pet/catnap.gif" width="168" alt="Catnap"><br><sub>Catnap</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/otaku-dance.gif" width="168" alt="Otaku Dance"><br><sub>Otaku Dance</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/violin.gif" width="168" alt="Violin Solo"><br><sub>Violin Solo</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/humming.gif" width="168" alt="Humming"><br><sub>Humming</sub></td>
  </tr>
</table>

> **Character Origin & Non-Commercial Notice**: Physics and behavior parameters are adapted from [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) (MIT). "大肥鱼" is a community fan derivative (**not** an official DeepSeek mascot); original character "溟月" by Bilibili [@上善无形](https://space.bilibili.com/4456176), maid-whale design by Bilibili [@ZipZipPipe](https://space.bilibili.com/4168597), licensed under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) ([statement](https://www.bilibili.com/opus/1247156596114456581)) — **non-commercial use only**.

---

## Platform Support

| Capability | Windows | macOS | Linux |
|---|:-:|:-:|:-:|
| Window capture | ✓ | ✓ | ✓ |
| Region capture | ✓ | ✓ | X11 |
| Scrolling capture | — | — | X11 |
| Offline OCR & in-image text search | Tesseract | Apple Vision | Tesseract |
| Window recording (MP4) | ✓ | ✓ | ✓ |
| System audio & microphone | ✓ | Mic requires macOS 15+ | ✓ |
| History, markup, pins, Prompt Library, companion | ✓ | ✓ | ✓ |
| Clipboard history | ✓ | ✓ | X11 / XWayland (`xclip`) |
| Double-click companion App Launchpad | ✓ | — | ✓ |
| Launch at login & system tray | ✓ | ✓ | ✓ |
| Global shortcuts | ✓ | ✓ | Session-dependent |

Unsupported items for the current session stay hidden automatically. macOS uses built-in Apple Vision; on Windows and Linux, install `tesseract` on `PATH` (with `eng`, `chi_sim`, or `chi_tra`) and restart Snapshot.

---

## Install

Snapshot and **Snapshot Lite** share a version number and have separate downloads and updates. Choose a package starting with `snapshot-lite-` for a compact window with a Quick Menu for capture and recording.

Lite keeps markup, pins, History, Trash, shortcuts and on-demand OCR. It omits the desktop companion, asset catalog, launchpad, prompt tools, clipboard history and background OCR indexing. Capture and recording support follow the same platform requirements as Snapshot. Each edition has its own settings and default storage folders. Lite uses `Snapshot Lite` for its folders. Running both at once can cause global shortcut conflicts.

Download packages (with `SHA256SUMS.txt` checksums) from [GitHub Releases](https://github.com/Maxwilldoit/Snapshot/releases):

| Platform | Package |
|---|---|
| **Windows 10 / 11** | `x64` / `ARM64` installer (bootstraps WebView2 automatically if missing) |
| **macOS 14+** | Universal `.dmg` (Apple Silicon & Intel) |
| **Ubuntu 22.04+ / Debian 12+** | `x86_64` / `aarch64` `.deb` |
| **Other Linux** | `x86_64` / `aarch64` `.AppImage` (`glibc 2.35+`) |

### First run & permissions

Builds are not commercially code-signed yet:

- **macOS**: Control-click the app and choose **Open** on first launch. Grant **Screen Recording** for capture/recording, **Accessibility** for restoring minimized windows, and **Microphone** for voice; after enabling a permission via the picker button, click **Reload** (or reopen Snapshot).
- **Windows**: If SmartScreen appears, click **More info → Run anyway**.

<details>
<summary><strong>macOS still asking for Screen Recording after an update?</strong></summary>
<br />

Open **System Settings → Privacy & Security → Screen Recording**, select Snapshot and click **−** to remove the old entry, then click **+** to re-add `/Applications/snapshot.app`, enable it, and reopen Snapshot.

</details>

<details>
<summary><strong>Optional Linux runtime tools</strong></summary>
<br />

| Tool | Purpose |
|---|---|
| `xclip` | X11 / XWayland clipboard history & privacy marker detection |
| `ffmpeg` | Window recording and cursor-inclusive screenshots |
| `pactl` | System audio & microphone via PulseAudio / PipeWire-Pulse |
| `xdotool` | Restoring minimized windows and X11 scrolling capture |
| `tesseract` | Offline image OCR (`eng`, `chi_sim`, or `chi_tra`) |
| `StatusNotifierHost` | System tray icon (GNOME needs the AppIndicator extension) |

On Linux, install FFmpeg with `libx264` for software fallback. Depending on your drivers and FFmpeg build, Snapshot probes NVENC, Intel Quick Sync and VA-API before recording.

X11 window recording requires Composite, DAMAGE and XFixes. While the window is minimized, the video holds its last frame and enabled audio continues. Snapshot waits for a complete window image on restore. If it cannot isolate the window, it stops and attempts to save the clip.

Debian / Ubuntu dependency script: [`scripts/linux/install-deps.sh`](scripts/linux/install-deps.sh).

</details>

---

## Building from Source

Requires [Node.js 22+](.nvmrc), the pinned [Rust toolchain](rust-toolchain.toml), and [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) (plus Swift on macOS; on Debian/Ubuntu, run `sudo bash scripts/linux/install-deps.sh`):

```bash
nvm use
npm ci
npm run tauri dev      # development app
npm run tauri build    # standard edition
npm run tauri build -- --config src-tauri/tauri.lite.conf.json    # Lite
```

<details>
<summary><strong>Checks, browser preview &amp; local macOS signing</strong></summary>
<br />

- **Verification**: `npm run check` runs frontend tests, bilingual i18n checks, architecture/IPC audits, production build, Knip, and Rust `fmt` / `clippy` / `test` (see [`package.json`](package.json)).
- **Browser preview**: `npm run dev` (with optional `?demo` or `?demo&os=macos`) runs an in-memory mock backend without touching local data.
- **Local macOS signing**: Automatically uses a single valid **Apple Development** identity in Keychain so Screen Recording permissions persist; pass `APPLE_SIGNING_IDENTITY="Name or SHA1"` when multiple identities exist.
- **Releases**: Pushing a `v*` tag triggers the [release workflow](.github/workflows/release.yml) to build draft release artifacts.

</details>

---

## Contributing

Try recording on your own hardware. We'd especially welcome reports on hardware encoding and fallback on Windows and Linux, frame pacing in 4K recordings, and audio sync when recording both system audio and a microphone. On Linux, you can start with a single scenario from the [recording recovery guide](docs/linux-recording-validation.md) (in Chinese).

When [reporting a recording issue](https://github.com/Maxwilldoit/Snapshot/issues/new), include your OS, GPU and driver version, Snapshot version and edition, steps to reproduce, and what happened. There's no need to share private recordings. Pull requests for code, tests, and documentation are welcome.

---

## Community

Thanks to the [LINUX DO](https://linux.do/) community for open-source discussion and feedback.

---

## License

Copyright (C) 2026 Snapshot contributors.

Source code is licensed under the [MIT License](LICENSE) (`MIT`). See [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) for separate media terms: behavior and physics logic adapted from [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) are MIT-licensed; the "大肥鱼" preview GIFs (`docs/screenshots/dsh-pet/`), bundled collision clips (`src-tauri/assets/pet-hit/dsh-*.webm`), and catalog pack are licensed under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) (non-commercial only; strip before any commercial redistribution); unofficial fan/AI-generated character previews are non-commercial only and removed promptly upon rightsholder request.
