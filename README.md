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
  Take a screenshot of a window or record it as an MP4. Both stay on your computer.
</p>

<p align="center">
  <a href="https://github.com/Maxwilldoit/Snapshot/releases/latest"><strong>Download</strong></a> &nbsp;·&nbsp;
  <a href="#standard-and-lite">Editions</a> &nbsp;·&nbsp;
  <a href="docs/guide.md">Guide</a> &nbsp;·&nbsp;
  <a href="README.zh-CN.md">中文</a>
</p>

## Capture a single window

We covered part of a video player with a chat window on macOS. The **window snapshot** matched the original pixel for pixel in the covered area. In the **recording**, the animation kept playing and the message stayed out of frame.

<p align="center">
  <img src="docs/screenshots/showcase/overlap-en.webp" width="49%" alt="A chat message covers the animation in the video player on screen" />
  <img src="docs/screenshots/showcase/frame-en.webp" width="49%" alt="The same frame in the recording shows the full animation" /><br />
  <sub>Screen (left) and recording (right) at the same instant. <a href="docs/benchmarks.md#did-the-message-appear-in-the-snapshot-or-recording">Originals and frame data</a></sub>
</p>

Record your microphone, system audio, or both. [What happens if a recording is interrupted?](docs/guide.md#4-single-window-recording-and-recovery)

## After the screenshot

Capture a window or select a region. Snapshot copies the image to your clipboard and saves it in [local history](docs/screenshots/en/history.png), so you can find it even after copying something else.

- **Compare a design.** Pin a translucent mockup over your app and click through it to use the controls underneath.
- **Redact before sharing.** Highlight the time on a delivery note and cover the access code with a solid block. **Save and Copy** puts the edited image on your clipboard.
- **Search by text.** Only remember the delivery time? Search for `17:30` in Standard to find that screenshot.

## Standard and Lite

Both editions let you capture, pin, and annotate screenshots, record windows, and keep a local history.

**Standard** keeps a clipboard history and indexes the text in your screenshots locally so you can search them later.

**Lite** has a compact window and skips clipboard history and background indexing. The editor loads on first use, and text recognition runs only when you request it.

The [v0.5.0](https://github.com/Maxwilldoit/Snapshot/releases/tag/v0.5.0) universal macOS installer is **24.3&nbsp;MB** for Standard and **8.5&nbsp;MB** for Lite. [Compare installer sizes and see the Linux CPU test](docs/benchmarks.md)

---

[Platform support](docs/guide.md#platform-support) · [Build from source](docs/guide.md#building-from-source) · [Contribute](docs/guide.md#contributing) · [Report an issue](https://github.com/Maxwilldoit/Snapshot/issues)
