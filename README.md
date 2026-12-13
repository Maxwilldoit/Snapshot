# Snapshot

[![Check](https://github.com/Maxwilldoit/Snapshot/actions/workflows/check.yml/badge.svg)](https://github.com/Maxwilldoit/Snapshot/actions/workflows/check.yml)

[简体中文](README.zh-CN.md) | English

A lightweight desktop screenshot and window-recording tool with a little companion that hangs out on your screen.

Take a shot and it's already in your clipboard and your History — ready to paste, annotate, or dig up later. It also records individual windows to MP4, rewrites and saves prompts, and keeps everything tucked behind a small desktop companion. Built with Tauri 2, React, and native adapters for Windows, macOS, and Linux, following your system language and light/dark appearance automatically.

## Inside the App

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/history.png" alt="History gallery view"><br>
      <sub>History — screenshots and recordings grouped by day</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/companion.png" alt="Companion page with Makima pixel pet"><br>
      <sub>Companion — preview animations, tune size, wandering, and gravity</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/capture.png" alt="Capture and Recording settings"><br>
      <sub>Capture &amp; Recording — formats, shutter sound, folders, and audio</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/en/shortcuts.png" alt="Global shortcuts settings"><br>
      <sub>Shortcuts — bind your everyday actions in one place</sub>
    </td>
  </tr>
</table>

## Meet Makima (Companion Animations)

The pixel Makima pack comes from the [Pets catalog](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md) and installs in one click from inside the app. Click her to cycle through idle poses, drag her across the screen to watch her walk, and she'll react whenever a capture or recording finishes, fails, starts, or pauses.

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
    <td align="center" valign="middle"><sub>Event reactions below ↓</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/makima/feedback-success.gif" width="104" alt="Success"><br><sub>Success</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-failure.gif" width="104" alt="Fail"><br><sub>Fail</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-recording.gif" width="104" alt="Recording"><br><sub>Recording</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-paused.gif" width="104" alt="Paused"><br><sub>Paused</sub></td>
  </tr>
</table>

## Meet Chubby Whale / 大肥鱼 (Interactive Companion)

Adapted from [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) and available in the built-in [Pets catalog](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md), installing **大肥鱼 (Chubby Whale)** imports both her 100+ transparent WebM animations and her dedicated mouse-driven interaction profile (while keeping right-click exclusively for Snapshot's quick menu):

- **Left-button mouse interactions (exclusive to 大肥鱼)**: Single-click for playful reactions with Q-bounce squash (or catch her mid-air); drag and flick to throw her with screen-edge bounces and landing squash; double-click and pull back on the second press to launch her like a slingshot; double-click in place to put her to sleep (pausing idle wandering and reactions until a single click wakes her up).
- **100+ autonomous everyday animations**: When wandering and random actions are enabled, non-interactive clips — coding, violin solos, dances, snacks, and seasonal scenes — chain naturally while you work.

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/dsh-pet/run-turn-left.gif" width="168" alt="Turn &amp; Run"><br><sub>Turn &amp; Run (原地左转奔跑)</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/sway-dance.gif" width="168" alt="Sway Dance"><br><sub>Sway Dance (轻快摇摆舞)</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/look-around.gif" width="168" alt="Look Around"><br><sub>Look Around (东张西望)</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/coding.gif" width="168" alt="Coding"><br><sub>Coding (写代码)</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/dsh-pet/catnap.gif" width="168" alt="Catnap"><br><sub>Catnap (原地小憩沉眠)</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/otaku-dance.gif" width="168" alt="Otaku Dance"><br><sub>Otaku Dance (可爱宅舞)</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/violin.gif" width="168" alt="Violin Solo"><br><sub>Violin Solo (小提琴演奏)</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/humming.gif" width="168" alt="Humming"><br><sub>Humming (悠闲哼歌)</sub></td>
  </tr>
</table>

> **Character Origin & License Notice**: Animations and interaction parameters come from [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) (code under MIT). The "大肥鱼" (Whale Maid) character is a community fan derivative (**not** an official DeepSeek mascot); original character "溟月" by Bilibili [@上善无形](https://space.bilibili.com/4456176), DeepSeek maid-whale design by Bilibili [@ZipZipPipe](https://space.bilibili.com/4168597). The character design and animation media are licensed under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) (Attribution-NonCommercial-ShareAlike; [original statement](https://www.bilibili.com/opus/1247156596114456581)) and **may not be used commercially in any form**.

## What It Does

- Right-click the pet to capture a window, region or full screen. Snapshot copies each capture to the clipboard and saves it in History. Linux X11 also supports scrolling capture.
- Record a window to MP4 with optional system audio and microphone input. Recordings go to `Downloads/Snapshot/Recordings` by default, or to `Recordings` inside a custom screenshot folder. An explicit recording folder always takes precedence. Name conflicts get a suffix. Older clips with uncertain ownership can be played or located in their folder.
- Hover to preview a screenshot or recording in History. Click a screenshot to edit it. Right-click to save a favorite, pin an item to the top or pin an image to the desktop. Search by app, file name or date. The filter menu also offers type, source, favorites, pinned items, size sorting, storage usage and thumbnail cleanup.
- Clipboard history works on Windows, macOS and Linux X11 or XWayland with xclip. Captures saved to History skip duplicate clipboard entries.
- Configure an OpenAI-compatible endpoint in Prompts. Keys live in the system credential store. Re-enter the key for a new endpoint or remove the old key before switching to a service that needs none. You can delete individual prompt history entries or clear the history. Saved prompts live separately in the Prompt Library, accessible with `Ctrl/Cmd+Shift+P`.
- **A low-key desktop companion**: Mirrors the active app icon out of the box, or drop in your own GIF/WebM/ZIP (or grab one from the built-in catalog). Let it wander, play random idle motions, and fall back to the bottom of your screen with gravity. Right-click opens a quick menu; double-click on Windows and Linux opens an app launchpad.
- **Shortcuts & tray controls**: Set global shortcuts for the actions you use most, pause them temporarily from the system tray without losing your bindings, and toggle launch-at-login from the same menu.

### Capturing and using an image

1. Choose **Capture Region** in the pet menu. Drag on the display under the pointer and release to capture. Hold Space while dragging to move the selection. Hold `Shift` on release to adjust it. Drag a corner to resize or drag inside to move. The arrow keys adjust the end point. Hold `Option/Alt` to adjust the start point and add `Shift` for 10-pixel steps. Press `Enter` to capture or `Esc` to cancel.
   While dragging or adjusting, press `P` to pin, `M` to mark up, or `T` to copy text on supported devices. Snapshot copies and saves the image first. Successful text recognition replaces the clipboard contents with text and keeps the image in History.
2. Choose **Mark Up Last Capture** in the same menu. Use `Cmd/Ctrl+C` to copy and keep editing, `Cmd/Ctrl+S` to save, or `Cmd/Ctrl+Enter` to save and copy. Saving edits moves the original to Trash, preserves favorites and pin order, removes old indexed text and closes desktop pins of the original.
3. Right-click a screenshot in History and choose **Pin to Desktop**. Drag to move, scroll to zoom, or hold `Option/Alt` while scrolling to change opacity. Double-click or press `1` or `0` for actual pixels. Right-click to copy, extract text, mark up or close. `Esc` also closes the pin.
   Press `L` for a translucent overlay that lets clicks reach the window underneath. Choose **Unlock Pinned Images** in the pet or tray menu to restore interaction. Showing hidden pins unlocks them. Pinning the same image again unlocks that pin. Quitting closes all pins.
4. Choose **Copy Text from Image** to recognize a single screenshot locally. Turn on **Search text in screenshots** under **Capture & Recording** to index existing and new images one at a time. This setting defaults to off. Turning it off clears the local text index.

In History, combine filters without reopening the menu. Press `←` or `Backspace` to go back, or click × beside the active filters to clear them. Hover or focus a single item and press `F` to toggle its favorite status or `Delete` or `Backspace` to review a deletion. For screenshots, use `Cmd/Ctrl+C` to copy or `P` to pin.

Additional global shortcuts start unassigned. Set them under Shortcuts to capture a region, edit or pin the latest screenshot, or toggle desktop pins. Files in Trash still use disk space until permanently deleted.

## Platform Support

| Feature | Windows | macOS | Linux |
|---|:-:|:-:|:-:|
| Window & fullscreen capture | ✓ | ✓ | ✓ |
| Region capture | ✓ | ✓ | X11 only |
| Local image text recognition and search | Tesseract | Vision | Tesseract |
| Window recording (MP4) | ✓ | ✓ | ✓ |
| System audio & microphone | ✓ | Mic needs macOS 15+ | ✓ |
| Scrolling capture | — | — | X11 only |
| History, annotation, prompts, companion | ✓ | ✓ | ✓ |
| Clipboard history | ✓ | ✓ | X11 / XWayland with xclip |
| Launchpad | ✓ | — | ✓ |
| Launch at login | ✓ | ✓ | ✓ |
| Global shortcuts | ✓ | ✓ | Depends on desktop session |

Features your OS doesn't support stay neatly out of the way.

macOS uses built-in Vision. On Windows and Linux, install `tesseract` on PATH with at least one of the `eng`, `chi_sim` or `chi_tra` language packs, then restart Snapshot. Recognition runs locally.

## Install

Grab the installer for your OS from [Releases](https://github.com/Maxwilldoit/Snapshot/releases):

| Platform | Download |
|---|---|
| Windows 10 / 11 | x64 or ARM64 installer |
| macOS 14+ | Universal ZIP (Apple Silicon & Intel) |
| Ubuntu 22.04+ / Debian 12+ | x86_64 or aarch64 `.deb` |
| Other Linux distros | x86_64 or aarch64 AppImage (glibc 2.35+) |

### First-run notes

Release builds aren't code-signed or notarized yet:
- **macOS**: The first time you open it, Control-click the app and choose **Open**. Snapshot asks for **Screen Recording** to list, capture, and record windows, **Accessibility** to restore minimized windows, and **Microphone** if you record voice. If permission is missing, the picker gives you a direct button to System Settings — enable it and hit **Reload windows** (or quit and reopen if macOS doesn't pick it up immediately).
- **Windows**: If SmartScreen pops up, click **More info → Run anyway**. On Windows 10, the installer downloads WebView2 automatically if it isn't already there.

<details>
<summary>macOS still asking for Screen Recording permission after an update?</summary>

An older ad-hoc signature can stop matching the saved authorization after you replace the app. Open **System Settings → Privacy & Security → Screen Recording**, select the old Snapshot entry and remove it with **−**, then click **+** to add `/Applications/snapshot.app` back and enable it. Quit and reopen Snapshot — no need to touch permissions for any other app.

</details>

<details>
<summary>Optional Linux runtime tools</summary>

Install the tools for the Linux features you use.

| Tool | Needed for |
|---|---|
| `xclip` | Checking clipboard privacy markers on X11 |
| `ffmpeg` | Window recording and cursor-inclusive screenshots |
| `pactl` | System audio & microphone capture via PulseAudio / PipeWire-Pulse |
| `xdotool` | Restoring minimized windows and scrolling capture |
| `tesseract` | Local image OCR (with `eng`, `chi_sim`, or `chi_tra` language packs) |
| StatusNotifierHost | System tray (GNOME needs the AppIndicator extension) |

See [scripts/linux/install-deps.sh](scripts/linux/install-deps.sh) for Debian/Ubuntu build packages.

</details>

## Making Your Own Companion

Have a favorite GIF or transparent WebM? Drag it straight onto the window (or pack several actions into a ZIP):

- One GIF or WebM per action. Any file with `idle` (or `待机`) in its name becomes the default pose.
- Files with `walk`, `run`, `move`, `走`, or `跑` become walking actions. Add `left` / `right` for directional animations — if you only include one side, the other is mirrored automatically.
- Imported GIFs automatically strip solid edge backgrounds while keeping interior colors (like a white shirt). For WebM, export VP9 with an alpha channel.
- Size limits: 50 MB per animation file, 100 MB per ZIP archive.
- Snapshot measures visible content on import so large transparent margins don't make your companion look tiny; you can fine-tune its baseline size anytime on its page.
- If actions use different canvas sizes, add a `pet.json` to share a base canvas and foot anchor — see the [Pets authoring guide](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md#给素材作者按事件设计动作).

## Building from Source

Use the project’s [Node version](.nvmrc) and [Rust toolchain](rust-toolchain.toml). Install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform and Swift on macOS for the ScreenCaptureKit recorder. On Debian or Ubuntu, `sudo bash scripts/linux/install-deps.sh` installs the build and runtime packages in one go.

```bash
nvm use
npm ci
npm run tauri dev      # run locally
npm run tauri build    # build release packages
```

<details>
<summary>Checks, macOS local signing &amp; releases</summary>

### Validation commands

Run the full suite with `npm run check`. Individual checks are listed in [package.json](package.json).

For quick UI iteration, `npm run dev` (optionally with `?demo`) runs a browser preview backed by mock data so you won't touch real app files. Capture, recording, and permission changes still need native smoke checks.

### Local macOS signing

Local `build` / `bundle` runs automatically pick up the single valid **Apple Development** certificate in your Keychain so macOS keeps your Screen Recording authorization across rebuilds. If you have multiple identities, pass `APPLE_SIGNING_IDENTITY="certificate name or fingerprint" npm run tauri build` (don't re-sign afterwards with `codesign --sign -`). CI and explicit `APPLE_SIGNING_IDENTITY=-` produce ad-hoc bundles.

### Releases

Push a `v*` tag to prepare a draft release. The [release workflow](.github/workflows/release.yml) defines the packages and verification steps.

</details>

## License

Copyright (C) 2026 Snapshot contributors.

Snapshot's program source code is released under the [GNU General Public License, version 3 or later](LICENSE) (GPL-3.0-or-later). If you distribute a modified version, you must also release its source under the GPL.

See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for third-party code and separate media notices: behavior and throw/slingshot physics adapted from [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) are under the MIT License; the "大肥鱼" preview GIFs in `docs/screenshots/dsh-pet/` and corresponding catalog pack are separate third-party creative works under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) (non-commercial use only) and are excluded from Snapshot's GPL commercial grant.
