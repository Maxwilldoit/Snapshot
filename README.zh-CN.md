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
  只录选中的窗口，把截图贴在桌面上对照。图片和录像都保存在本机，随时可以查找。
</p>

<p align="center">
  <a href="https://github.com/Maxwilldoit/Snapshot/releases/latest"><strong>下载</strong></a> &nbsp;·&nbsp;
  <a href="#标准版与-lite">版本对比</a> &nbsp;·&nbsp;
  <a href="docs/guide.zh-CN.md">使用指南</a> &nbsp;·&nbsp;
  <a href="README.md">English</a>
</p>

## 只让选中的窗口入镜

录演示时，聊天窗口突然挡住了播放器，观众会看到什么？我们在 macOS 上做了对照。**窗口快照**里，被遮挡的部分与原图逐像素一致。**窗口录屏**里，动画照常播放，消息没有入镜。

<p align="center">
  <img src="docs/screenshots/showcase/overlap-zh-CN.webp" width="49%" alt="屏幕上，一条新消息挡住了播放器里的动画" />
  <img src="docs/screenshots/showcase/frame-zh-CN.webp" width="49%" alt="同一时刻的录像里，动画完整可见" /><br />
  <sub>同一时刻，左为屏幕，右为录像。<a href="docs/benchmarks.zh-CN.md#消息会出现在快照和录像里吗">原图与逐帧数据</a></sub>
</p>

录旁白可以只开麦克风，演示音乐软件可以只录系统声音。两路声音也能一起录进同一个 MP4。

> **主分支新增**　Snapshot 优先使用 H.264 硬件编码，不支持时自动改用软件编码。如果硬件编码中途失效，但仍能采集窗口画面，应用会尝试用软件编码续录到新文件。意外退出后，下次启动会把可恢复的片段放回历史。[续录与恢复说明](docs/guide.zh-CN.md#4-单窗口录屏与异常恢复)

## 截图之后，继续手头的事

窗口快照和区域截图都会自动复制并存入历史。框选时少截了一行，可以平移选区或逐像素调整边缘，省去重新框选的麻烦。Linux X11 还支持滚动长截图。

- **穿透贴图**　把半透明的设计稿叠在应用上，隔着贴图也能点下面的按钮。一键隐藏全部贴图，就能看清调整后的界面。
- **离线提字**　同事发来一张报错截图，框住几行就能复制成文字。[本机文字识别](docs/guide.zh-CN.md#平台支持)也能用在贴图和历史截图上。
- **标注分享**　在交付单上标亮时间，用实色遮住提取码。「保存并复制」会把处理好的图放进剪贴板，原图移入本机回收站。

## 记得一个细节，就能找回那张图

搜 `昨天 Chrome`，就能看到昨天在 Chrome 里截的图和录的视频。标准版还能在本机检索图中文字。记得交付单上写着 `17:30`，就可以把这个时间也加进搜索框。

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/zh-CN/history-dark.png" />
    <img src="docs/screenshots/zh-CN/history.png" width="780" alt="Snapshot 的本机历史按日期排列，代码截图、终端录像和图表保存在一起" />
  </picture><br />
  <sub>截图和录像按天排列。悬停可预览原图，常用的可以收藏或置顶，误删的可以从回收站恢复。</sub>
</p>

### 剪贴板历史与 Prompt 库

刚复制完命令就截了张图？在标准版的**剪贴板历史**里搜几个字，点一下就能把命令复制回来。自动记录默认关闭，可在剪贴板页面开启；Snapshot 会跳过带有已知敏感标记的剪贴板内容。

反复用到的代码审查要求、翻译习惯或写作规范，可以存进 **Prompt 库**，按名称或正文搜索。需要润色时，草稿会发给你配置的本机 Ollama 或兼容 OpenAI 的接口。

<details>
<summary>查看剪贴板历史和 Prompt 库界面</summary>

<p align="center">
  <img src="docs/screenshots/zh-CN/clipboard.png" width="49%" alt="剪贴板历史里的命令、图片和链接" />
  <img src="docs/screenshots/zh-CN/prompts.png" width="49%" alt="Prompt 库中的代码审查、排错和变更说明模板" />
</p>

</details>

## 快捷菜单与桌面伴侣

主窗口收起来后，用全局快捷键就能选窗口录屏，或把最近的截图贴到桌面。快捷键支持自定义、冲突提示和临时暂停。

标准版的**桌面伴侣**默认显示当前应用的图标。右键打开[快捷菜单](docs/screenshots/zh-CN/desktop-workflow.png)，在 Windows 和 Linux 上双击图标还能打开应用启动台。

你可以隐藏桌面伴侣，换上自己的 GIF 或透明 WebM，也可以从[素材库](docs/guide.zh-CN.md#桌面伴侣)挑一只桌宠。有些桌宠会在截图成功时庆祝，录屏期间则用专门的动作提示你还在录制。

<details>
<summary>看看「大肥鱼」的日常</summary>

<p align="center">
  <img src="docs/screenshots/dsh-pet/coding.gif" width="23%" alt="大肥鱼在笔记本电脑上写代码" />
  <img src="docs/screenshots/dsh-pet/look-around.gif" width="23%" alt="大肥鱼东张西望" />
  <img src="docs/screenshots/dsh-pet/run-turn-left.gif" width="23%" alt="大肥鱼转身向左跑" />
  <img src="docs/screenshots/dsh-pet/otaku-dance.gif" width="23%" alt="大肥鱼跳宅舞" /><br />
  <img src="docs/screenshots/dsh-pet/violin.gif" width="23%" alt="大肥鱼拉小提琴" />
  <img src="docs/screenshots/dsh-pet/humming.gif" width="23%" alt="大肥鱼哼歌" />
  <img src="docs/screenshots/dsh-pet/sway-dance.gif" width="23%" alt="大肥鱼摇摆起舞" />
  <img src="docs/screenshots/dsh-pet/catnap.gif" width="23%" alt="大肥鱼闭着眼睛打盹" /><br />
  双击桌宠哄她入睡，单击就能叫醒。<br />
  <sub><a href="docs/guide.zh-CN.md#大肥鱼">形象与动作来源</a> · CC BY-NC-SA 4.0（非商用）</sub>
</p>

</details>

## 标准版与 Lite

**标准版**提供图中文字搜索、剪贴板历史、Prompt 库和桌面伴侣，适合经常翻找、复用资料的人。

**Lite** 保留同样的截图、录屏、标注、贴图和本机历史，主窗口更紧凑。它不记录剪贴板历史，也不在后台建文字索引。首次标注时才加载编辑器，提取文字时才启动识别。

以 [v0.5.0](https://github.com/Maxwilldoit/Snapshot/releases/tag/v0.5.0) 的 macOS 通用安装包为例，标准版 **24.3&nbsp;MB**，Lite **8.5&nbsp;MB**。[对比三端安装包](docs/benchmarks.zh-CN.md#安装包大小)

<details>
<summary>剪贴板静置一张 4K 图片时的后台 CPU 占用</summary>

在 Linux X11 上，标准版可以等剪贴板内容变化后再读取图片，避免反复解码同一张图。对比 v0.5.0 发布后的两个标准版构建，图片静置时，应用和子进程的 CPU 占用从 **7.95% 降至 2.06%**。

这项测试在配有 4 个虚拟 CPU 的 Ubuntu 云主机上进行，单个逻辑核满载计为 100%。结果仅适用于剪贴板静置场景。[测试条件和原始数据](docs/benchmarks.zh-CN.md#linux-x11-剪贴板的后台-cpu-占用)

</details>

---

[源码构建](docs/guide.zh-CN.md#从源码构建) · [参与贡献](docs/guide.zh-CN.md#参与贡献) · [反馈问题](https://github.com/Maxwilldoit/Snapshot/issues) · [开源许可](docs/guide.zh-CN.md#开源协议)
