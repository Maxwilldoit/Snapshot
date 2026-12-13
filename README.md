<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" alt="Snapshot" width="108" />
</p>

<h1 align="center">Snapshot</h1>

<p align="center">
  Cross-platform desktop screenshot, window recording, and visual workspace for Windows, macOS, and Linux.<br />
  Every capture copies straight to your clipboard and archives locally — with ten-second secret redaction, click-through reference pins, offline in-image text search, clipboard history, and a reusable Prompt Library.
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#built-for-real-workflows">Workflows</a> ·
  <a href="#interaction-cheat-sheet">Cheat Sheet</a> ·
  <a href="#desktop-companion">Companion</a> ·
  <a href="#platform-support">Platform Support</a> ·
  <a href="#building-from-source">Build</a>
</p>

<p align="center"><a href="README.zh-CN.md">简体中文</a> · English</p>

<p align="center">
  <a href="https://github.com/Maxwilldoit/Snapshot/releases/latest"><img src="https://img.shields.io/github/v/release/Maxwilldoit/Snapshot?label=release&logo=github" alt="Latest Release" /></a>
  <a href="https://github.com/Maxwilldoit/Snapshot/releases"><img src="https://img.shields.io/github/downloads/Maxwilldoit/Snapshot/total?label=downloads" alt="Downloads" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-007aff" alt="Windows | macOS | Linux" />
  <img src="https://img.shields.io/badge/stack-Tauri%202%20%2B%20Rust-dea584?logo=rust" alt="Tauri 2 + Rust" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-2ea44f" alt="GPL-3.0-or-later" /></a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/en/history-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/en/history.png" />
    <img src="docs/screenshots/en/history.png" alt="Snapshot History timeline grouping screenshots and window recordings by day" width="920" />
  </picture>
</p>

<p align="center">
  <sub>Adapts automatically to your system language and light/dark appearance (switches live with GitHub's theme above). All screenshots, recordings, thumbnails, and OCR indices stay on local disk — zero cloud uploads.</sub>
</p>

---

## Why Snapshot

Built-in OS screenshot tools usually force an awkward tradeoff: **clipboard-only captures vanish** the moment you copy a terminal command, while **save-to-desktop captures clutter your workspace** with unnamed `Screenshot-*.png` files you can never find when writing a bug report or postmortem.

**Snapshot** connects everyday visual work into one fast local loop:

- **Copied and archived in one shot**: Every window, region, or full-screen capture **immediately copies to the clipboard and commits atomically to local History** — no "Save As" interruption.
- **Ten-second secret redaction before sharing**: Pixelate `Bearer` tokens with Mosaic, highlight failing payloads, and circle root causes; saving moves the unredacted original to Trash and clears stale OCR tokens automatically.
- **Side-by-side reference without `Cmd/Alt + Tab` thrashing**: Pin metrics, checklists, or UI specs above your IDE and press `L` for translucent click-through so pointer clicks pass straight to the editor underneath.
- **Find past shots, commands, and prompts in seconds**: Offline local OCR searches text inside your screenshots, while deduplicated Clipboard History and a dedicated Prompt Library keep daily commands and templates one shortcut away.

---

## Built for Real Workflows

### 1. Capture, Branch & Pin Without Window Switching

Drag to select any region — hold `Space` while dragging to pan, or hold `Shift` on release to enter pixel-accurate fine-tuning with corner handles and arrow-key nudging. Right from the selection overlay, press `P` to pin straight to your desktop, `M` to jump into Markup, or `T` to copy recognized text to the clipboard on supported systems (while still archiving the capture atomically in History):

<p align="center">
  <img src="docs/screenshots/en/region-capture.png" alt="Region capture fine-tuning overlay framing a production latency card with corner handles, 1140 × 646 pixel pill, and P Pin / M Mark up / T Copy text shortcut guide" width="920" />
</p>

Once pinned (or opened anytime by right-clicking the desktop companion or pressing `⌥Space` / `Alt+Space`), scroll to zoom smoothly across mixed-DPI displays, hold `Option/Alt + Scroll` to tune opacity, and press `L` to lock the pin into a **translucent click-through overlay** so pointer clicks pass straight to your IDE underneath:

<p align="center">
  <img src="docs/screenshots/en/desktop-workflow.png" alt="Desktop workflow showing the pinned latency card locked in translucent click-through mode over VS Code alongside the Quick Menu next to the desktop companion" width="920" />
</p>

- **Exact-pixel selection nudging**: In fine-tune mode, arrow keys nudge the end corner by `1 px`, `Option/Alt + Arrows` adjust the start corner, and `Shift` steps by `10 px`.
- **1:1 physical pixel reset & one-click unlock**: Double-click any pin (or press `1` / `0`) for exact physical pixels; unlock click-through pins anytime via **Unlock Pinned Images** in the Quick Menu or system tray.

---

### 2. Redact Secrets & Spotlight Root Causes Before Pasting

Before dropping an API failure trace, webhook payload, or internal dashboard shot into a GitHub Issue or team chat, open **Markup** to strip credentials and highlight what matters:

<p align="center">
  <img src="docs/screenshots/en/annotate.png" alt="Markup window pixelating a Bearer token with Mosaic, highlighting an upstream_connect_timeout line, and circling retry_policy" width="900" />
</p>

- **Five focused tools**: Select (`V` / `1`), Pen (`P` / `2`), Highlighter (`H` / `3`), Mosaic (`M` / `4`), and non-destructive Crop (`C` / `5`, operating in original image coordinates so you can undo or re-crop without losing pixels).
- **Leak-safe save lifecycle**: Press `Cmd/Ctrl + C` to copy and keep editing, `Cmd/Ctrl + S` to save, or `Cmd/Ctrl + Enter` to save and copy. Saving edits **moves the unredacted original to Trash, invalidates its old OCR index entry, and dismisses open desktop pins of the original**, while preserving favorite and pin-to-top flags on the redacted image.

---

### 3. Find Past Screenshots by In-Image Text & Record Single Windows to MP4

Need a screenshot from yesterday where you only remember `"connect_timeout"` inside the JSON error body? Enable **Search text in screenshots** (off by default) to index existing and new captures 100% locally via **Apple Vision** on macOS or **Tesseract** on Windows and Linux — then type any word inside the image to surface the exact capture and right-click to copy recognized text or pin it on the spot:

<p align="center">
  <img src="docs/screenshots/en/ocr-search.png" alt="History search matching connect_timeout inside a 502 error screenshot via offline OCR with the Copy Text from Image action menu open" width="900" />
</p>

- **On-demand OCR & lossless hover preview**: Hover any thumbnail in the timeline to inspect a lossless preview without opening an editor, or right-click any screenshot for **Copy Text from Image** even when background indexing is off; disabling **Search text in screenshots** purges the local text index immediately.
- **Scoped single-window MP4 recording**: Record a bug reproduction or terminal check from one target window — without exposing unrelated desktop notifications — with optional system audio and microphone capture. Recordings save to `Downloads/Snapshot/Recordings` by default (or `<custom screenshot folder>/Recordings`, with an explicit recording folder taking precedence).
- **Composable History filters & ten global shortcuts**: Stack filters by media type, source app, favorites, pinned items, or largest files; bind every everyday action with conflict detection and one-click tray pause:

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/capture.png" alt="Capture and Recording settings showing image formats, offline OCR search toggle, shutter sound, and audio recording switches" /><br />
      <sub><b>Capture &amp; Recording</b> — PNG / JPEG / WebP, local OCR indexing, shutter sound &amp; audio</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/shortcuts.png" alt="Global shortcuts settings showing all ten workflow bindings" /><br />
      <sub><b>Global Shortcuts</b> — capture, record, markup, pins &amp; prompts with conflict detection</sub>
    </td>
  </tr>
</table>

---

### 4. Reuse Commands & Engineering Prompts Without Clipboard Clutter

Keep recurring shell commands, copied charts, diagnostic SQL queries, and battle-tested AI prompts at your fingertips without flooding your clipboard with duplicate captures:

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/clipboard.png" alt="Clipboard history listing shell commands, a chart image, and diagnostic SQL" /><br />
      <sub><b>Clipboard History</b> — honors password-manager privacy markers and skips duplicate Snapshot captures</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/prompts.png" alt="Prompt Library storing reusable Code Review, Stack Trace Triage, and Pull Request Summary templates" /><br />
      <sub><b>Prompt Library &amp; Rewriter</b> — reusable templates (<code>⇧⌘P</code> / <code>Ctrl+Shift+P</code>) plus OpenAI-compatible draft rewriting</sub>
    </td>
  </tr>
</table>

- **Signal-only clipboard**: Tracks text and external images across Windows, macOS, and Linux X11/XWayland (`xclip`), while automatically skipping screenshots already archived by Snapshot.
- **OS-credential-store API key safety**: Connect any OpenAI-compatible endpoint (or local key-free services like Ollama) to turn rough notes into structured instructions. API keys are stored strictly in your OS credential store (macOS Keychain / Windows Credential Manager / Linux Secret Service) and require explicit re-entry or clearing whenever the base URL changes.

---

## Interaction Cheat Sheet

| Context | Keys & Gestures |
|---|---|
| **Region Capture & Fine-Tuning** | Hold `Space` while dragging to pan the selection; hold `Shift` on release to fine-tune (arrow keys move end point, `Option/Alt + Arrows` move start point, add `Shift` for 10 px steps); press `P` to pin, `M` to mark up, or `T` to copy text; `Enter` confirms, `Esc` cancels |
| **History Timeline** | Hover or focus an item: `F` toggles favorite, `Cmd/Ctrl + C` copies a screenshot, `P` pins to desktop, `Delete` / `Backspace` moves to Trash; inside filter menus, `←` / `Backspace` steps back |
| **Markup Window** | `1`–`5` or `V` / `P` / `H` / `M` / `C` switches tools; `Cmd/Ctrl + Z` undoes; `Cmd/Ctrl + C` copies and keeps editing, `Cmd/Ctrl + S` saves, `Cmd/Ctrl + Enter` saves and copies |
| **Desktop Pins** | Drag to move, scroll to zoom, `Option/Alt + Scroll` adjusts opacity, double-click or `1` / `0` resets to 1:1 physical pixels, `L` toggles click-through lock, `Esc` closes, right-click opens pin actions |

---

## Desktop Companion

Out of the box, the desktop companion quietly mirrors your **active application icon**, acting as a zero-distraction right-click anchor for the Quick Menu (and double-click App Launchpad on Windows and Linux). When you want character animations on your desktop, install packs in one click from the built-in [Pets catalog](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md) or drag any GIF, transparent VP9 WebM, or ZIP archive onto the window:

<p align="center">
  <img src="docs/screenshots/en/companion.png" alt="Companion page showing Makima preview stage, global size and per-pack base size sliders, desktop toggles, and animation list" width="900" />
</p>

- **Bring your own animations**: One GIF or WebM per action (`idle` sets the default pose; `walk`, `run`, or `move` with `left`/`right` sets directional walking and auto-mirrors single-sided sprites). Solid edge backgrounds on imported GIFs are stripped automatically while preserving interior colors; visible bounds are measured on import so transparent margins never shrink your sprite, and multi-canvas packs can share a foot anchor via `pet.json` (up to 50 MB per file / 100 MB per ZIP — see the [Pets authoring guide](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md#给素材作者按事件设计动作)).

<details>
<summary><strong>Preview Catalog Companion Packs: Makima (Pixel Event Feedback) &amp; Chubby Whale / 大肥鱼 (100+ Interactive Physics Clips)</strong></summary>
<br />

#### Makima · Pixel (Capture & Recording Feedback)

Available in one click from the [Pets catalog](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md). Click to cycle idle poses, drag across displays to trigger directional walking, and get instant visual reactions when captures or recordings succeed, fail, start, or pause:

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
    <td align="center" valign="middle"><sub>Event reactions ↓</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/makima/feedback-success.gif" width="104" alt="Success"><br><sub>Success</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-failure.gif" width="104" alt="Fail"><br><sub>Fail</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-recording.gif" width="104" alt="Recording"><br><sub>Recording</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-paused.gif" width="104" alt="Paused"><br><sub>Paused</sub></td>
  </tr>
</table>

#### Chubby Whale / 大肥鱼 (Throw Physics & Autonomous Daily Scenes)

Adapted from [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) in the built-in catalog, importing **大肥鱼 (Chubby Whale)** enables her dedicated left-button physics profile while keeping right-click exclusively for Snapshot's Quick Menu:

- **Left-button physics interactions**: Single-click for playful reactions with Q-bounce squash (or catch her mid-air); drag and flick to throw with screen-edge bounces and landing squash; double-click and pull back on the second press to launch like a slingshot; double-click in place to put her to sleep until woken by a click.
- **100+ autonomous transparent WebM clips**: Coding, violin solos, dances, snacks, and seasonal scenes chain naturally while wandering and random animations are enabled.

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

</details>

> **Character Origin & Non-Commercial Media Notice**: Interaction parameters and throw physics are adapted from [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) (code under MIT). The "大肥鱼" (Whale Maid) character is a community fan derivative (**not** an official DeepSeek mascot); original character "溟月" by Bilibili [@上善无形](https://space.bilibili.com/4456176), DeepSeek maid-whale design by Bilibili [@ZipZipPipe](https://space.bilibili.com/4168597). The character design and animation media are licensed under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) ([original statement](https://www.bilibili.com/opus/1247156596114456581)) and **may not be used commercially in any form**.

---

## Platform Support

| Capability | Windows | macOS | Linux |
|---|:-:|:-:|:-:|
| Window & full-screen capture | ✓ | ✓ | ✓ |
| Region capture | ✓ | ✓ | X11 |
| Scrolling capture | — | — | X11 |
| Offline image OCR & in-image text search | Tesseract | Apple Vision | Tesseract |
| Window recording (MP4) | ✓ | ✓ | ✓ |
| System audio & microphone recording | ✓ | Mic requires macOS 15+ | ✓ |
| History, markup, desktop pins, Prompt Library, companion | ✓ | ✓ | ✓ |
| Clipboard history | ✓ | ✓ | X11 / XWayland (`xclip`) |
| Double-click companion App Launchpad | ✓ | — | ✓ |
| Launch at login & system tray controls | ✓ | ✓ | ✓ |
| Global shortcuts | ✓ | ✓ | Desktop-session dependent |

Capabilities unsupported by your current OS or display server stay cleanly hidden instead of failing at runtime. macOS uses built-in Apple Vision out of the box; on Windows and Linux, install `tesseract` on `PATH` with at least one of `eng`, `chi_sim`, or `chi_tra` and restart Snapshot.

---

## Install

Download the package for your platform (published alongside `SHA256SUMS.txt` checksums) from [GitHub Releases](https://github.com/Maxwilldoit/Snapshot/releases):

| Platform | Package |
|---|---|
| **Windows 10 / 11** | `x64` or `ARM64` installer (automatically bootstraps WebView2 on Windows 10 if needed) |
| **macOS 14+** | Universal `.zip` (Apple Silicon & Intel) |
| **Ubuntu 22.04+ / Debian 12+** | `x86_64` or `aarch64` `.deb` package |
| **Other Linux distributions** | `x86_64` or `aarch64` `.AppImage` (`glibc 2.35+`) |

### First-run & permissions

Release builds are not commercially code-signed or notarized yet:

- **macOS**: On first launch, Control-click the app and choose **Open**. Snapshot requests **Screen Recording** to list, capture, and record windows, **Accessibility** to restore minimized windows, and **Microphone** when recording voice. If a permission is missing, the window picker provides a direct button to System Settings — enable it and click **Reload** (or quit and reopen Snapshot if macOS caches the previous state).
- **Windows**: If SmartScreen appears, click **More info → Run anyway**.

<details>
<summary><strong>macOS still prompting for Screen Recording after an update?</strong></summary>
<br />

Replacing an ad-hoc signed app bundle can invalidate macOS's saved signature match even when the toggle still looks enabled. Open **System Settings → Privacy & Security → Screen Recording**, select the existing Snapshot entry and remove it with **−**, then click **+** to re-add `/Applications/snapshot.app` and enable it. Quit and reopen Snapshot — permissions for other apps remain untouched.

</details>

<details>
<summary><strong>Optional Linux runtime tools</strong></summary>
<br />

Install only the tools required for the Linux capabilities you use:

| Tool | Purpose |
|---|---|
| `xclip` | Clipboard history & password-manager privacy marker detection on X11 / XWayland |
| `ffmpeg` | Window recording and cursor-inclusive screenshots |
| `pactl` | System audio & microphone capture via PulseAudio / PipeWire-Pulse |
| `xdotool` | Restoring minimized windows and X11 scrolling capture |
| `tesseract` | Offline image OCR (with `eng`, `chi_sim`, or `chi_tra` language packs) |
| `StatusNotifierHost` | System tray support (GNOME requires the AppIndicator extension) |

See [`scripts/linux/install-deps.sh`](scripts/linux/install-deps.sh) for Debian/Ubuntu build and runtime packages.

</details>

---

## Building from Source

Use the repository's pinned [Node.js version](.nvmrc) (Node 22+) and [Rust toolchain](rust-toolchain.toml), along with the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS (plus Swift on macOS for the native ScreenCaptureKit recorder sidecar; on Debian/Ubuntu, `sudo bash scripts/linux/install-deps.sh` installs build and runtime dependencies in one step):

```bash
nvm use
npm ci
npm run tauri dev      # run desktop app in development
npm run tauri build    # build release installers
```

<details>
<summary><strong>Verification suite, browser preview &amp; local macOS signing</strong></summary>
<br />

- **Full verification**: Run `npm run check` to execute frontend unit tests, bilingual i18n coverage checks, architecture & IPC contract audits, production bundling, Knip unused-code checks, and Rust `cargo fmt` / `clippy` / `test`. Individual scripts are listed in [`package.json`](package.json).
- **Side-effect-free UI preview**: `npm run dev` (optionally with `?demo` or `?demo&os=macos`) runs an in-memory mock backend in your browser without touching real user data.
- **Local macOS signing**: Local builds automatically sign with a single valid **Apple Development** identity in your Keychain so Screen Recording authorization persists across rebuilds. With multiple identities, pass `APPLE_SIGNING_IDENTITY="Certificate Name or SHA1" npm run tauri build` (avoid re-signing afterwards with `codesign --sign -`).
- **Releases**: Pushing a `v*` tag triggers the [release workflow](.github/workflows/release.yml) to build and verify packages for a draft GitHub Release.

</details>

---

## License

Copyright (C) 2026 Snapshot contributors.

Snapshot's program source code is licensed under the [GNU General Public License v3.0 or later](LICENSE) (`GPL-3.0-or-later`). If you distribute a modified version, you must publish its corresponding source under the GPL.

See [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) for third-party code and separate media notices: behavior configuration and throw/slingshot physics adapted from [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) are licensed under the MIT License; the "大肥鱼" preview GIFs in `docs/screenshots/dsh-pet/` and the corresponding catalog pack are separate third-party creative works under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) (non-commercial use only) and are excluded from Snapshot's GPL commercial grant.
