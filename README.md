<p align="center">
  <a href="docs/showcase.md">
    <picture>
      <source media="(max-width: 620px)" srcset="docs/screenshots/showcase/snapshot-mobile.webp" />
      <img src="docs/screenshots/showcase/snapshot.webp" width="100%" alt="Play the 44-second Snapshot demo. Capture a covered window, pin the image, mark up a screenshot, find it by its text and record just the window." />
    </picture>
  </a>
</p>

<p align="center">
  <strong>Snapshot is an open-source screen capture tool for macOS, Windows, and Linux.</strong><br />
  Capture one window, pin a reference over your work, and keep screenshots and recordings on your computer.
</p>

<p align="center">
  <a href="https://github.com/Maxwilldoit/Snapshot/releases/latest"><strong>Download</strong></a> &nbsp;·&nbsp;
  <a href="#standard-and-lite">Editions</a> &nbsp;·&nbsp;
  <a href="docs/guide.md">Guide</a> &nbsp;·&nbsp;
  <a href="README.zh-CN.md">中文</a>
</p>

## Capture a single window

What if a message pops up halfway through your demo? We covered a video player with a chat window on macOS. The **window snapshot** matched the original pixel for pixel in the covered area. In the **recording**, the animation kept playing and the message stayed out of frame.

<p align="center">
  <img src="docs/screenshots/showcase/overlap-en.webp" width="49%" alt="A chat message covers the animation in the video player on screen" />
  <img src="docs/screenshots/showcase/frame-en.webp" width="49%" alt="The same frame in the recording shows the full animation" /><br />
  <sub>Screen (left) and recording (right) at the same instant. <a href="docs/benchmarks.md#did-the-message-appear-in-the-snapshot-or-recording">Originals and frame data</a></sub>
</p>

Record just your microphone for a voiceover, capture system audio for a music demo, or include both in the same MP4.

> **New on the main branch** · Snapshot prefers hardware H.264 encoding and falls back to software. If the hardware encoder fails mid-recording and window capture still works, Snapshot tries to continue in a new MP4. After an unexpected exit, it adds recoverable clips to History on startup. [Recording recovery](docs/guide.md#4-single-window-recording-and-recovery)

## Pin, copy, and mark up

Window and region captures go straight to the clipboard and local History. Missed a line? Move the selection or adjust its edges a pixel at a time. Linux X11 also supports scrolling screenshots.

- **Click through a pin.** Pin a translucent design over your app and click the controls underneath. Hide all pins at once to check the result.
- **Copy text offline.** Select a few lines from a screenshot of an error and paste them as text. [On-device text recognition](docs/guide.md#platform-support) also works on pins and saved screenshots.
- **Redact before sharing.** Highlight a delivery time and cover the access code with a solid block. **Save and Copy** puts the edited image on your clipboard and moves the original to local Trash.

## Search by what you remember

Search for `yesterday Chrome` to see yesterday’s screenshots and recordings from Chrome. Standard also indexes the text in screenshots on your computer. Remember the delivery time on the note? Add `17:30` to narrow the search.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/en/history-dark.png" />
    <img src="docs/screenshots/en/history.png" width="780" alt="Snapshot History groups code screenshots, a terminal recording, and charts by day" />
  </picture><br />
  <sub>Hover to preview an image, pin or favorite important items, and restore accidentally deleted files from Trash.</sub>
</p>

### Clipboard history and prompts

If a screenshot replaces a command you just copied, find it in Standard’s **clipboard history** and click to copy it again. Automatic recording is off by default and can be enabled on the Clipboard page. Snapshot skips entries with recognized password-manager privacy markers.

Save recurring instructions for code reviews, translations, or writing in the **Prompt Library**. Search by name or content. Optional rewriting sends your draft to the local Ollama server or OpenAI-compatible endpoint you configure.

<details>
<summary>Preview the clipboard and prompts</summary>

<p align="center">
  <img src="docs/screenshots/en/clipboard.png" width="49%" alt="Clipboard history with commands, an image, and a link" />
  <img src="docs/screenshots/en/prompts.png" width="49%" alt="Prompt templates for code review, debugging, and change summaries" />
</p>

</details>

## Quick Menu and pets

Use a global shortcut to record a window or pin the latest screenshot without opening the main window. You can customize shortcuts, check for conflicts, and pause them from the tray.

Standard’s **desktop companion** shows the active app’s icon. Right-click it for the [Quick Menu](docs/screenshots/en/desktop-workflow.png). On Windows and Linux, double-click the icon to open the app launcher.

Hide the companion, import a GIF or transparent WebM, or choose a pet from the [gallery](docs/guide.md#desktop-companion). Some pets celebrate a successful capture and change their animation while you record.

<details>
<summary>Meet Chubby Whale (大肥鱼)</summary>

<p align="center">
  <img src="docs/screenshots/dsh-pet/coding.gif" width="23%" alt="Chubby Whale coding on a laptop" />
  <img src="docs/screenshots/dsh-pet/look-around.gif" width="23%" alt="Chubby Whale looking around" />
  <img src="docs/screenshots/dsh-pet/run-turn-left.gif" width="23%" alt="Chubby Whale turning to run left" />
  <img src="docs/screenshots/dsh-pet/otaku-dance.gif" width="23%" alt="Chubby Whale dancing with her arms raised" /><br />
  <img src="docs/screenshots/dsh-pet/violin.gif" width="23%" alt="Chubby Whale playing the violin" />
  <img src="docs/screenshots/dsh-pet/humming.gif" width="23%" alt="Chubby Whale humming a tune" />
  <img src="docs/screenshots/dsh-pet/sway-dance.gif" width="23%" alt="Chubby Whale swaying to the beat" />
  <img src="docs/screenshots/dsh-pet/catnap.gif" width="23%" alt="Chubby Whale taking a nap" /><br />
  Double-click the desktop pet to put her to sleep. Click once to wake her.<br />
  <sub><a href="docs/guide.md#chubby-whale--大肥鱼">Art and animation credits</a> · CC BY-NC-SA 4.0</sub>
</p>

</details>

## Standard and Lite

**Standard** includes screenshot text search, clipboard history, the Prompt Library, and the desktop companion.

**Lite** keeps the same capture, recording, markup, pinning, and local history tools in a compact window. It skips clipboard history and background indexing. The editor loads on first use, and text recognition runs on demand.

The [v0.5.0](https://github.com/Maxwilldoit/Snapshot/releases/tag/v0.5.0) universal macOS installer is **24.3&nbsp;MB** for Standard and **8.5&nbsp;MB** for Lite. [Compare installer sizes](docs/benchmarks.md#installer-sizes)

<details>
<summary>CPU use with a 4K image on the clipboard</summary>

On Linux X11, Standard can wait for the clipboard to change before reading it again. That avoids decoding the same image repeatedly. In a comparison of two Standard builds after v0.5.0, CPU use across the app and its child processes fell from **7.95% to 2.06%**.

We measured an unchanged clipboard on an Ubuntu VM with four virtual CPUs. One fully occupied logical core counts as 100%. [Test conditions and raw data](docs/benchmarks.md#clipboard-cpu-use-on-linux-x11)

</details>

---

[Build](docs/guide.md#building-from-source) · [Contribute](docs/guide.md#contributing) · [Issues](https://github.com/Maxwilldoit/Snapshot/issues) · [License](docs/guide.md#license)
