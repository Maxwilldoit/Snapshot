[← Snapshot](../README.zh-CN.md) · [指南](guide.zh-CN.md) · [English](benchmarks.md)

# 标准版与 Lite

**Lite** 保留截图、贴图、标注和窗口录屏。首次标注时加载编辑器，提取文字时才启动识别。

**标准版** 还提供剪贴板历史和后台文字索引，记得图里的一句话就能找回截图。

## 安装包大小

[正式版 v0.5.0](https://github.com/Maxwilldoit/Snapshot/releases/tag/v0.5.0) 的下载大小，按 1 MB = 1,000,000 字节计算。

| 安装包 | 标准版 | Lite |
| --- | ---: | ---: |
| Windows x64 · EXE | 10.3 MB | **2.8 MB** |
| macOS 通用 · DMG | 24.3 MB | **8.5 MB** |
| Linux x86_64 · DEB | 12.9 MB | **5.0 MB** |

## Linux X11 剪贴板的后台 CPU 占用

剪贴板里放着同一张 4K 图片时，标准版的后台 CPU 占用从 **7.95% 降至 2.06%**。新版优先通过 XFixes 接收剪贴板变化通知，避免反复解码同一张大图。无法订阅时会回退到轮询。

对照使用 v0.5.0 发布后的两个标准版构建。在 4 vCPU 的 Ubuntu 26.04 云主机上运行完整应用，使用 Xvfb、Openbox 和 WebKitGTK 软件渲染，隐藏桌宠。剪贴板放入 3840 × 2160 PNG，稳定后每 200 毫秒采集一次应用及其子进程的 CPU 占用，持续 16 秒。每组独立启动两次，取两轮平均值的中位数，单个逻辑核满载计 100%。结果仅适用于图片静置场景，不能推算录屏负载。

[代码对比](https://github.com/Maxwilldoit/Snapshot/compare/0b1c9ef...f8d97d4) · [原始记录（CSV）](benchmarks/clipboard-f8d97d4.csv) · 选择 `standard` 的 `pixels` 行，查看 `treeCpu` 列。

## 消息会出现在快照和录像里吗？

[这段 macOS 演示](showcase.zh-CN.md)里，消息窗口挡住了播放器。我们给播放器拍了一张快照，又单独录了一段视频。

**窗口快照**里能看到被挡住的完整字样。遮挡区域的 276,000 个像素都与原图一致。

[屏幕上的遮挡](screenshots/showcase/before-zh-CN.webp) · [保存的快照](screenshots/showcase/window-snapshot.webp)

**窗口录屏**里，动画继续播放，消息没有入镜。逐帧检查中文原片的 149 帧，均未检出消息图标的绿色标记。

[录制时的屏幕](screenshots/showcase/overlap-zh-CN.webp) · [录像原帧](screenshots/showcase/frame-zh-CN.webp) · [逐帧数据](benchmarks/window-zh-CN.csv)

<details>
<summary>演示素材、检测方法与适用范围</summary>

- Snapshot 的原生采集程序分别截取和录制了播放器。录屏对照中，左侧由播放器和示例消息两个窗口合成，右侧播放实际录像。
- 窗口选择、贴图、标注和历史界面取自应用前端。对话、交付单和历史日期均为示例。标注保存后，macOS 的 Vision 从图中识别出 `17:30`。我们用这份识别结果演示标准版的历史搜索。镜头运动、窗口分层、框选、标题和指针在后期制作。
- 测试环境为 macOS 15.7.7（Apple 芯片）。原片 1560 × 920，时长 5.125 秒，未采集声音。短片中的两侧画面已按时间对齐并缩放。
- 快照对比区域为左上角坐标 (438, 282) 起的 1000 × 276 像素。录像检测排除顶部 88 像素的标题栏，避开窗口自身的绿色按钮。对照图内容区有 23,238 个像素满足 `R < 78`、`G > 168`、`B < 134`，录像每一帧均为 0。
- 本次只测试独立窗口遮挡。目标窗口内部的弹层仍可能入镜，开启系统声音时也可能录到提示音。
- 此前单独测试过录屏期间另起一个原生采集进程截取同一窗口。三次录制均提前结束，已有片段可解码。该并发场景只测了命令行程序，完整应用尚待复核。[录屏与恢复](guide.zh-CN.md#4-单窗口录屏与异常恢复)

</details>
