# 应用快照

[![Check](https://github.com/Maxwilldoit/Snapshot/actions/workflows/check.yml/badge.svg)](https://github.com/Maxwilldoit/Snapshot/actions/workflows/check.yml)

简体中文 | [English](README.md)

一个轻量、顺手的桌面截图和录屏小工具，附带一只在桌面上陪你干活的小伴侣。

截完图自动进剪贴板、自动留一份在历史里，想标注、翻旧图或者录一段窗口操作都能一步到位；顺手还塞进了 Prompt 润色和常用 Prompt 库。用 Tauri 2 + React 和三端原生能力写的，支持 Windows、macOS 和 Linux，中英文和浅色/深色主题自动跟系统走。

## 应用界面

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/history.png" alt="历史记录照片墙"><br>
      <sub>历史记录：截图和录屏按天排在一起</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/companion.png" alt="桌面伴侣设置页与玛奇玛像素"><br>
      <sub>桌面伴侣：调大小、试动作、开自由走动和重力</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/capture.png" alt="截图与录制设置页"><br>
      <sub>截图与录制：图片格式、快门声、保存目录和录音开关</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/shortcuts.png" alt="全局快捷键设置页"><br>
      <sub>快捷键：常用操作随手改</sub>
    </td>
  </tr>
</table>

## 桌宠动作预览（玛奇玛 · 像素）

这套像素版玛奇玛来自配套的 [Pets 素材库](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md)，在应用里点一下就能装上。平时放在桌面上，点她会轮流做动作，拖着走会自动切到走路动画，截图成功、失败或者正在录屏时也会给出对应的反馈表情。

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/makima/idle.gif" width="104" alt="待机"><br><sub>待机</sub></td>
    <td align="center"><img src="docs/screenshots/makima/wave.gif" width="104" alt="招手"><br><sub>招手</sub></td>
    <td align="center"><img src="docs/screenshots/makima/think.gif" width="104" alt="思考"><br><sub>思考</sub></td>
    <td align="center"><img src="docs/screenshots/makima/peek.gif" width="104" alt="探头"><br><sub>探头</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/makima/jump.gif" width="104" alt="跳跃"><br><sub>跳跃</sub></td>
    <td align="center"><img src="docs/screenshots/makima/walk-left.gif" width="104" alt="向左走"><br><sub>向左走</sub></td>
    <td align="center"><img src="docs/screenshots/makima/walk-right.gif" width="104" alt="向右走"><br><sub>向右走</sub></td>
    <td align="center" valign="middle"><sub>下面四个是截图/录屏时的状态反馈 ↓</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/makima/feedback-success.gif" width="104" alt="成功"><br><sub>成功</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-failure.gif" width="104" alt="失败"><br><sub>失败</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-recording.gif" width="104" alt="录制中"><br><sub>录制中</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-paused.gif" width="104" alt="已暂停"><br><sub>已暂停</sub></td>
  </tr>
</table>

## 桌宠动作预览（大肥鱼）

来自社区开源项目 [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) 的「大肥鱼」同样收录在内置 [Pets 素材库](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md) 中，从素材库导入时会一并载入它的专属鼠标物理与动作逻辑（右键仍保持应用快照自身的快捷菜单）：

- **纯左键鼠标互动（仅对大肥鱼生效）**：单击触发日常逗弄（带 Q 弹挤压反馈，飞行途中单击可空中接住）；按住快速甩出触发惯性抛掷、屏幕边缘反弹与落地挤压；快速双击且第二下按住回拉触发弹弓反向发射；快速双击原地松手哄睡（睡着时保持安静，单击即可叫醒）。
- **百余段非互动日常动画**：开启自由走动与随机动作后，写代码、奏乐、跳舞、吃美食与节气小剧场等非互动透明 WebM 动画会在空闲时自然衔接播放。

<table>
  <tr>
    <td align="center"><img src="docs/screenshots/dsh-pet/run-turn-left.gif" width="168" alt="原地左转奔跑"><br><sub>原地左转奔跑</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/sway-dance.gif" width="168" alt="轻快摇摆舞"><br><sub>轻快摇摆舞</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/look-around.gif" width="168" alt="东张西望"><br><sub>东张西望</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/coding.gif" width="168" alt="写代码"><br><sub>写代码</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/dsh-pet/catnap.gif" width="168" alt="原地小憩沉眠"><br><sub>原地小憩沉眠</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/otaku-dance.gif" width="168" alt="可爱宅舞"><br><sub>可爱宅舞</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/violin.gif" width="168" alt="小提琴演奏"><br><sub>小提琴演奏</sub></td>
    <td align="center"><img src="docs/screenshots/dsh-pet/humming.gif" width="168" alt="悠闲哼歌"><br><sub>悠闲哼歌</sub></td>
  </tr>
</table>

> **形象出处与授权声明**：动画与交互参数源自 [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet)（代码 MIT）。「大肥鱼」（鲸鱼娘）为社区二创形象，**非 DeepSeek 官方形象**；原型「溟月」出自 B 站 [@上善无形](https://space.bilibili.com/4456176)，DeepSeek 版（女仆鲸鱼娘）设计出自 B 站 [@ZipZipPipe](https://space.bilibili.com/4168597)。该角色形象及展示动画遵循 [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/deed.zh-hans)（署名 · 非商业性使用 · 相同方式共享，[声明原文](https://www.bilibili.com/opus/1247156596114456581)），**不可用于任何商业用途**。

## 平时能拿它干嘛

- 右键桌宠可以截窗口、框选区域或截全屏。截图会自动复制并存入历史。Linux X11 还支持滚动长截图。
- 选一个窗口录制 MP4，可选系统声音和麦克风。默认保存到 `下载/Snapshot/Recordings`。自定义截图目录后，录像放在该目录的 `Recordings` 子目录。单独指定的录像目录始终优先。重名文件自动加序号，无法确认归属的旧录像只允许播放和定位。
- 截图和录屏在「历史」里按天排列。悬停预览，左键标注截图，右键收藏、置顶或贴到桌面。搜索框支持应用、文件名和日期，旁边的筛选菜单可以按类型、来源、收藏和置顶状态组合筛选，也能查看空间占用、按大小排序或清理缩略图。
- Windows、macOS 和配有 xclip 的 Linux X11 / XWayland 支持剪贴板历史。已保存的截图不会重复进入剪贴板历史。
- 在「Prompt」中配置 OpenAI 兼容接口。更换接口地址需重新输入 Key，使用免密服务前可以删除旧 Key。Key 保存在系统凭据库。润色历史支持单条删除和清空，Prompt 库单独保存。按 `Ctrl/Cmd+Shift+P` 可打开 Prompt 库。
- **一只不吵人的桌面伴侣**：默认显示你当前在用的应用图标，也可以把 GIF、WebM 或素材 ZIP 直接拖进窗口，或者从内置素材库挑现成的。能自己在屏幕边溜达、发呆时随机做动作、拖起来松手会带着重力落回任务栏上沿。右键呼出快捷菜单；Windows 和 Linux 双击还能打开应用启动台。
- **快捷键和托盘**：全局快捷键随时改，临时不想误触可以在系统托盘里一键暂停（配置不会丢）；开机启动也在托盘里开关。

### 截图之后

1. 在桌宠右键菜单选「区域截图」。在鼠标所在屏幕上拖动，松手完成。拖动时按住空格可平移整个选框。按住 `Shift` 松手进入微调，可拖动角点或框内。方向键调终点，`Option/Alt + 方向键` 调起点，加 `Shift` 每次移动 10 个原图像素。`Enter` 完成，`Esc` 取消。
   拖动或微调时也可直接按 `P` 贴到桌面、`M` 打开标注，或在支持文字识别的设备上按 `T` 提取文字。每次截图都会复制并保存到历史。`T` 识别成功后把剪贴板内容换成文字，历史里的原图不变。
2. 从桌宠菜单选「标注最近截图」。`Cmd/Ctrl+C` 复制并继续编辑，`Cmd/Ctrl+S` 保存，`Cmd/Ctrl+Enter` 保存并复制。保存修改后原图进入回收站，编辑版继承收藏和置顶，旧文字索引失效，原图贴图关闭。
3. 右键历史截图选「贴到桌面」。拖动调整位置，滚轮缩放，`Option/Alt + 滚轮` 调整透明度。双击、按 `1` 或 `0` 恢复原始像素大小。右键可复制、提取文字、标注或关闭，`Esc` 也可关闭。
   按 `L` 进入半透明穿透状态，点击会落在下方窗口。在桌宠右键菜单或系统托盘选「解锁全部贴图」恢复操作。隐藏全部贴图后再次显示也会解锁，重新贴出同一张截图会单独解锁它。退出应用时所有贴图关闭。
4. 右键选「提取并复制文字」可在本机识别单张图片。需要搜索图中文字时，在「截图与录制」中打开「搜索截图中的文字」。该选项默认关闭，开启后逐张识别已有和新增截图，将识别文字缓存在本机。关闭时清除索引。

在历史页可连续勾选筛选条件，按 `←` 或 `Backspace` 返回上级，点条件旁的 × 清除筛选。悬停或聚焦单个条目后，`F` 切换收藏，`Delete` 或 `Backspace` 打开删除确认。截图还支持 `Cmd/Ctrl+C` 复制和 `P` 贴到桌面。

新增快捷键默认未绑定。在「快捷键」中可以分别指定区域截图、标注最近截图、贴出最近截图和切换贴图显示。移入回收站的文件仍占用磁盘空间，确认不需要后再清空。

## 各平台支持情况

| 功能 | Windows | macOS | Linux |
|---|:-:|:-:|:-:|
| 窗口截图 / 全屏截图 | ✓ | ✓ | ✓ |
| 区域截图 | ✓ | ✓ | 仅 X11 |
| 图中文字识别及搜索 | Tesseract | Vision | Tesseract |
| 窗口录屏（MP4） | ✓ | ✓ | ✓ |
| 录系统声音与麦克风 | ✓ | 麦克风需 macOS 15+ | ✓ |
| 滚动长截图 | — | — | 仅 X11 |
| 历史、标注、Prompt 润色与 Prompt 库、桌面伴侣 | ✓ | ✓ | ✓ |
| 剪贴板历史 | ✓ | ✓ | X11 / XWayland 与 xclip |
| 应用启动台 | ✓ | — | ✓ |
| 开机启动 | ✓ | ✓ | ✓ |
| 全局快捷键 | ✓ | ✓ | 取决于桌面环境 |

不支持的系统能力会自动隐藏，不会报错卡壳。

macOS 使用内置 Vision。Windows 和 Linux 需要在 PATH 中提供 `tesseract`，并安装 `chi_sim`、`chi_tra` 或 `eng` 语言包，重启应用后生效。文字识别在本机完成。

## 下载安装

直接去 [Releases](https://github.com/Maxwilldoit/Snapshot/releases) 下对应安装包就行：

| 系统 | 下载哪个 |
|---|---|
| Windows 10 / 11 | x64 或 ARM64 安装程序 |
| macOS 14+ | Universal ZIP（Apple Silicon 和 Intel 通用） |
| Ubuntu 22.04+ / Debian 12+ | x86_64 或 aarch64 `.deb` |
| 其它 Linux 发行版 | x86_64 或 aarch64 AppImage（需 glibc 2.35+） |

### 首次打开的小提示

目前安装包还没买正式签名和公证：
- **macOS**：第一次打开如果系统拦住了，按住 `Control` 点应用图标选「打开」就行。截图和录屏需要开启「屏幕录制」权限，还原最小化窗口需要「辅助功能」，录人声需要「麦克风」。缺权限时窗口选择器会直接给你跳转按钮，勾完回来点「重新读取」（要是已经勾过还是读不到，彻底退出重开一次即可）。
- **Windows**：SmartScreen 弹蓝框时点「更多信息 → 仍要运行」。Win10 机器如果缺 WebView2，安装器会自动下。

<details>
<summary>macOS 更新版本后权限失效怎么办？</summary>

如果更新覆盖了旧版本、重启后系统还一直要屏幕录制权限，多半是旧版临时签名和系统里存的授权记录对不上了。打开 **系统设置 → 隐私与安全性 → 屏幕录制**，选中旧的「应用快照」点 **−** 删掉，再点 **+** 把 `/Applications/snapshot.app` 重新加进去勾上，然后彻底退出重开应用即可（不用动其它软件的权限）。

</details>

<details>
<summary>Linux 运行依赖（按需安装）</summary>

Linux 的部分功能需要安装下列工具。

| 工具 | 干嘛用的 |
|---|---|
| `xclip` | 读取 X11 剪贴板的隐私标记 |
| `ffmpeg` | 窗口录屏，以及带鼠标指针的静态截图 |
| `pactl` | 通过 PulseAudio / PipeWire-Pulse 录系统声音和麦克风 |
| `xdotool` | 还原最小化窗口、滚动长截图 |
| `tesseract` | 本机图片文字识别（需安装 `eng`、`chi_sim` 或 `chi_tra` 语言包） |
| StatusNotifierHost | 系统托盘图标（GNOME 需要装 AppIndicator 扩展） |

构建依赖清单见 [scripts/linux/install-deps.sh](scripts/linux/install-deps.sh)。

</details>

## 自己做桌面伴侣素材

手头有喜欢的 GIF 或透明 WebM，直接拖进窗口就能用，规则很简单：

- 一个动画文件就是一个动作；文件名带 `idle` 或 `待机` 的会被当成默认站姿。
- 文件名带 `walk`、`run`、`move`、`走`、`跑` 的会被当成走路动作；加上 `left`/`左` 或 `right`/`右` 区分方向（只给一个方向的话，另一边会自动镜像）。
- GIF 导入时会自动抠掉连着画布边缘的背景色，人物身上的白色（比如白衬衫）会好好留着；WebM 请自带透明通道（推荐 VP9 + alpha）。
- 单个动画不超过 50 MB，ZIP 压缩包不超过 100 MB。
- 导入后会自动按实际画面大小帮你适配好默认尺寸，不会被大图里的透明留白撑歪；如果要调大小，可以在伴侣页里单独微调基准尺寸。
- 不同动作画布尺寸不一致时，可以放一个 `pet.json` 统一脚底锚点和基准画布，格式见 [Pets 素材作者指南](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md#给素材作者按事件设计动作)。

## 从源码构建

使用项目指定的 [Node 版本](.nvmrc) 和 [Rust 工具链](rust-toolchain.toml)，安装对应平台的 [Tauri 构建依赖](https://v2.tauri.app/start/prerequisites/)。macOS 还需要 Swift 编译 ScreenCaptureKit 录屏组件。Debian / Ubuntu 可以直接跑 `sudo bash scripts/linux/install-deps.sh` 一键装齐依赖。

```bash
nvm use
npm ci
npm run tauri dev      # 本地跑起来调试
npm run tauri build    # 打正式安装包
```

<details>
<summary>常用检查、macOS 本地签名与发布流程</summary>

### 常用检查

本地完整检查使用 `npm run check`。各项检查的入口见 [package.json](package.json)。

只调 UI 可以跑 `npm run dev`（地址后面加 `?demo` 会装一套演示数据），不用动真实数据；真机截图、录屏和权限相关改动还是要跑桌面端实测。

### macOS 本地签名

本机跑 `build` / `bundle` 时，脚本会自动找钥匙串里唯一有效的 **Apple Development** 证书来签名，这样每次重新编译覆盖安装不用反复重给屏幕录制权限。如果有多个证书，可以用 `APPLE_SIGNING_IDENTITY="证书名或指纹" npm run tauri build` 指定（不要事后再 `codesign --sign -` 覆盖掉）；CI 或显式传 `APPLE_SIGNING_IDENTITY=-` 会打 ad-hoc 包。

### 发布流程

推送 `v*` 标签即可准备草稿 Release。打包平台和验证步骤见[发布工作流](.github/workflows/release.yml)。

</details>

## 开源协议

Copyright (C) 2026 Snapshot contributors.

本项目程序源码采用 [GNU 通用公共许可证第 3 版或更新版本](LICENSE)（GPL-3.0-or-later）开源。如果你修改并分发了本软件，请按 GPL 协议一并公开修改后的源码。

第三方代码与独立展示素材声明见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)：其中适配自 [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) 的动作配置与抛掷物理逻辑遵循 MIT 协议；`docs/screenshots/dsh-pet/` 下的「大肥鱼」预览动画及对应素材库资源属于独立第三方二创作品，遵循 [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/deed.zh-hans)（仅限非商业用途），不纳入 GPL 商业使用授权范围。
