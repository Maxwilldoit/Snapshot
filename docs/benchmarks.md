[← Snapshot](../README.md) · [Guide](guide.md) · [中文](benchmarks.zh-CN.md)

# Snapshot and Lite

**Lite** lets you capture, pin and annotate screenshots and record windows. The editor loads on first use. Text recognition runs only when you request it.

**Snapshot** adds clipboard history and background text indexing, so you can find a screenshot by searching for a word in it.

## Installer sizes

Installer sizes for [v0.5.0](https://github.com/Maxwilldoit/Snapshot/releases/tag/v0.5.0), using 1 MB = 1,000,000 bytes.

| Installer | Snapshot | Lite |
| --- | ---: | ---: |
| Windows x64 · EXE | 10.3 MB | **2.8 MB** |
| macOS Universal · DMG | 24.3 MB | **8.5 MB** |
| Linux x86_64 · DEB | 12.9 MB | **5.0 MB** |

## Clipboard CPU use on Linux X11

With a 4K image sitting on the clipboard, background CPU use fell from **7.95% to 2.06%**. The newer build uses XFixes notifications on X11 to avoid decoding the same image repeatedly. If notifications are unavailable, it falls back to polling.

We compared two standard builds made after v0.5.0. We ran the full app with the companion hidden on a four-vCPU Ubuntu 26.04 VM using Xvfb, Openbox and software-rendered WebKitGTK. We left a 3840 × 2160 PNG on the clipboard, waited for activity to settle and sampled CPU use across Snapshot and its child processes every 200 ms for 16 seconds. The figures are the median of two independent run averages, with 100% equal to one logical core. These results apply only to the clipboard test. Recording has a different workload.

[Compare builds](https://github.com/Maxwilldoit/Snapshot/compare/0b1c9ef...f8d97d4) · [Raw data (CSV)](benchmarks/clipboard-f8d97d4.csv) · See the `treeCpu` column in the `standard` rows marked `pixels`.

## Did the message appear in the snapshot or recording?

In [the macOS demo](showcase.md), a message window covers part of the video player. We took a snapshot of the player, then recorded it in a separate run.

**Window snapshot.** The full wordmark is visible. All 276,000 pixels in the covered rectangle matched the original artwork.

[On screen](screenshots/showcase/before-en.webp) · [Saved snapshot](screenshots/showcase/window-snapshot.webp)

**Window recording.** The animation kept playing and the message stayed out of the recording. None of the 150 frames in the English clip contained the green marker from the message icon.

[On screen during recording](screenshots/showcase/overlap-en.webp) · [Decoded video frame](screenshots/showcase/frame-en.webp) · [Frame data](benchmarks/window-en.csv)

<details>
<summary>How we made the demo and what we tested</summary>

- Snapshot’s native capture tool took the snapshot and recorded the player in separate runs. The comparison combines the player and a sample message on the left and plays the actual recording on the right.
- The window picker, pin controls, editor and history come from the app’s front end. The messages, delivery note and dates are fictional. Vision on macOS read `17:30` from the saved image. We used that result to demonstrate text search in Standard. We added the camera moves, layer separation, selection animation, titles and pointer in editing.
- The original video runs about 5.14 seconds at 1560 × 920 on macOS 15.7.7 (Apple silicon), without audio. The demo aligns the views by time and scales them to fit.
- The snapshot comparison covers a 1000 × 276 rectangle starting at (438, 282). We excluded the 88-pixel title bar from the color check to avoid counting the window’s own green button. The reference view had 23,238 pixels matching `R < 78`, `G > 168` and `B < 134`. Every recorded frame had zero.
- This test covers a message in a separate window. Overlays inside the selected window can appear in the recording. System audio can include alerts.
- In an earlier test, launching a second native capture process to take a screenshot of the same window interrupted recording in three out of three runs. We could decode all three partial recordings. That command-line test still needs confirmation in the full app. [Recording and recovery](guide.md#4-single-window-recording-and-recovery)

</details>
