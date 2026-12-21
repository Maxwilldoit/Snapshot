<p align="center">
  <a href="docs/showcase.zh-CN.md">
    <picture>
      <source media="(max-width: 620px)" srcset="docs/screenshots/showcase/snapshot-mobile.webp" />
      <img src="docs/screenshots/showcase/snapshot.webp" width="100%" alt="播放 44 秒 Snapshot 演示，看看如何截取被挡住的窗口、贴图对照、标注和找回截图，以及单独录制窗口。" />
    </picture>
  </a>
</p>

<p align="center">
  <strong>Snapshot 是一款开源的截图与录屏工具，支持 macOS、Windows 和 Linux。</strong><br />
  选中一个窗口，截下完整画面，或把操作过程录成 MP4。截图和录像都保存在本机。
</p>

<p align="center">
  <a href="https://github.com/Maxwilldoit/Snapshot/releases/latest"><strong>下载</strong></a> &nbsp;·&nbsp;
  <a href="#标准版与-lite">版本对比</a> &nbsp;·&nbsp;
  <a href="docs/guide.zh-CN.md">使用指南</a> &nbsp;·&nbsp;
  <a href="README.md">English</a>
</p>

## 只让选中的窗口入镜

我们在 macOS 上用聊天窗口挡住了播放器。对比**窗口快照**与原图，被遮挡的区域逐像素一致。再看**窗口录屏**，动画照常播放，消息没有入镜。

<p align="center">
  <img src="docs/screenshots/showcase/overlap-zh-CN.webp" width="49%" alt="屏幕上，一条新消息挡住了播放器里的动画" />
  <img src="docs/screenshots/showcase/frame-zh-CN.webp" width="49%" alt="同一时刻的录像里，动画完整可见" /><br />
  <sub>同一时刻，左为屏幕，右为录像。<a href="docs/benchmarks.zh-CN.md#消息会出现在快照和录像里吗">原图与逐帧数据</a></sub>
</p>

录旁白时可以只开麦克风。想保留视频原声，也可以同时录制系统声音。[录制中断后能保留哪些内容？](docs/guide.zh-CN.md#4-单窗口录屏与异常恢复)

## 截图之后

截取窗口或框选区域后，截图会自动复制并存入[本机历史](docs/screenshots/zh-CN/history.png)。哪怕紧接着复制了一段文字，刚截的图也还在。

- **贴图对照**　把半透明的设计稿叠在应用上。鼠标可以穿过贴图，直接操作下方的界面。
- **标注分享**　在交付单上标出时间，用实色遮住提取码。「保存并复制」后，就能把处理好的图粘贴到群里。
- **按文字找图**　第二天只记得交付时间是 `17:30`？在标准版里搜这个时间，就能找回那张交付单。

## 标准版与 Lite

两版的截图和录屏能力相同，都支持贴图、标注和本机历史。

**标准版**在本机为图中文字建立索引，还能保留剪贴板历史，方便查找旧截图和复制过的内容。

**Lite** 的窗口更小，省去了剪贴板历史和后台索引。首次标注时才加载编辑器，提取文字时才启动识别。

以 [v0.5.0](https://github.com/Maxwilldoit/Snapshot/releases/tag/v0.5.0) 的 macOS 通用安装包为例，标准版 **24.3&nbsp;MB**，Lite **8.5&nbsp;MB**。[三端安装包大小与 Linux 后台 CPU 实测](docs/benchmarks.zh-CN.md)

---

[平台支持](docs/guide.zh-CN.md#平台支持) · [源码构建](docs/guide.zh-CN.md#从源码构建) · [参与贡献](docs/guide.zh-CN.md#参与贡献) · [反馈问题](https://github.com/Maxwilldoit/Snapshot/issues)
