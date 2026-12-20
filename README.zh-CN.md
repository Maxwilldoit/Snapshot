<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" alt="应用快照 Snapshot" width="108" />
</p>

<h1 align="center">应用快照 · Snapshot</h1>

<p align="center">
  开源跨平台截图与窗口录屏工具，支持 Windows、macOS 和 Linux。<br />
  截图自动复制并归档至本地历史，内置打码标注、穿透贴图、离线文字搜索、剪贴板历史与 Prompt 库。
</p>

<p align="center">
  <a href="#下载安装">下载安装</a> ·
  <a href="#功能与场景">功能与场景</a> ·
  <a href="#4-单窗口录屏与异常恢复">单窗口录屏</a> ·
  <a href="#操作速查">操作速查</a> ·
  <a href="#桌面伴侣">桌面伴侣</a> ·
  <a href="#平台支持">平台支持</a> ·
  <a href="#从源码构建">源码构建</a> ·
  <a href="#参与贡献">参与贡献</a>
</p>

<p align="center">简体中文 · <a href="README.md">English</a></p>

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
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/zh-CN/history-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/zh-CN/history.png" />
    <img src="docs/screenshots/zh-CN/history.png" alt="应用快照历史记录页" width="920" />
  </picture>
</p>

<p align="center">
  <sub>界面语言与浅色 / 深色主题跟随系统；截图、录像与文字索引均保存在本地。</sub>
</p>

---

## 功能与场景

每次窗口截图或区域截图都会 **同时写入剪贴板并存入本地「历史」**——既不怕复制下一条命令覆盖刚截的图，也不会在桌面堆满散乱文件。

### 1. 区域框选与穿透贴图

框选时可直接按 `P` 贴到桌面、按 `M` 标注、按 `T` 提取文字（原图仍归档至历史）：

<p align="center">
  <img src="docs/screenshots/zh-CN/region-capture.png" alt="区域截图微调与一步操作" width="920" />
</p>

贴图置顶悬浮，按 `L` 开启 **半透明鼠标穿透**，边对照图表或文档边操作下层窗口；右键桌面伴侣或按快捷键随时呼出快捷菜单：

<p align="center">
  <img src="docs/screenshots/zh-CN/desktop-workflow.png" alt="桌面半透明穿透贴图与快捷菜单" width="920" />
</p>

- **像素级微调**：拖动时按住 `Space` 平移；按住 `Shift` 松手后可用四角手柄或方向键逐像素调整。
- **贴图缩放与解锁**：滚轮平滑缩放，`Option/Alt + 滚轮` 调透明度，双击还原 1:1 像素；移到穿透贴图右上角可单张解锁，也可从快捷菜单或托盘解锁全部。

---

### 2. 快速打码与重点标注

分享截图前，按 `M` 打开打码工具。姓名、密钥等敏感信息可用「实色遮盖」涂黑，普通区域可用马赛克。再用荧光笔或画笔标出问题位置。

<p align="center">
  <img src="docs/screenshots/zh-CN/annotate.png" alt="标注窗口：马赛克打码、荧光笔高亮与画笔圈注" width="900" />
</p>

- **常用工具**：选择、画笔、荧光笔、马赛克、实色遮盖、裁剪（基于原图坐标，裁后仍可撤销或重裁）。
- **打码后分享**　点「保存并复制」即可粘贴打码后的图片。`Cmd/Ctrl + S` 会询问是否一起复制。选「仅保存」会保留剪贴板里的内容，其中可能仍有原图。
- **原图去向**　保存修改后，原图移入回收站，旧文字索引和原图贴图会被清理。

---

### 3. 图中文字搜索与筛选

自动通过 macOS Vision 或本机 Tesseract 离线建立文字索引，输入图片里的词句即可搜出旧图：

<p align="center">
  <img src="docs/screenshots/zh-CN/ocr-search.png" alt="按图中文字离线搜索截图并提取文字" width="900" />
</p>

- **组合筛选**　按类型、来源应用、收藏、置顶状态和文件大小缩小搜索范围。
- **预览与提字**　悬停缩略图即可预览无损原图，右键点击截图或贴图可「提取并复制文字」。
- **截图历史恢复**　索引损坏或丢失时，Snapshot 会核对备份和保存目录中的截图。只有图片、缺少记录的项目会标为「已恢复的截图」，原来的来源、收藏和置顶信息可能无法找回。

---

### 4. 单窗口录屏与异常恢复

标准版和 Lite 都只录制所选窗口的画面，录像以 MP4 格式保存在本机。系统声音和麦克风可以单独开启，也可以同时录制。开启系统声音后，其他应用的声音也可能被录入。

- **优先使用硬件编码**　Snapshot 会根据录制尺寸尝试使用 H.264 硬件编码，设备或驱动不支持时自动使用软件编码。
- **编码中断后尝试续录**　如果仍能采集画面，Snapshot 会尝试用软件编码续录到新的 MP4。切换时可能有短暂间隔，请到「历史」查看前后两段。
- **窗口关闭或写入失败**　Snapshot 会停止录制并尽量保留已写入的内容。
- **意外退出后恢复**　重新打开 Snapshot 时，应用会自动检查中断的录像，并将可恢复的片段加入「历史」。尚未写入的内容可能丢失。
- **查看异常详情**　录制出错时，较长的报错会折叠为简短提示。点「打开录制目录」检查文件，或点「复制详情」获取诊断信息。对外发送前请检查其中的本机路径。

窗口截图和录屏快捷键都会打开窗口选择器。录制中再按一次录屏快捷键即可停止。设置快捷键时会提示冲突，也可以从托盘暂停全局快捷键。

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/capture.png" alt="截图与录制设置" /><br />
      <sub><b>截图与录制</b> — 图像格式、保存位置、快门声与录音</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/shortcuts.png" alt="全局快捷键设置" /><br />
      <sub><b>全局快捷键</b> — 自定义动作绑定与冲突检测</sub>
    </td>
  </tr>
</table>

---

### 5. 剪贴板历史与 Prompt 库

保存常用命令、外部图片与高频 Prompt 模板，随搜随用：

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/clipboard.png" alt="剪贴板历史" /><br />
      <sub><b>剪贴板历史</b> — 忽略密码管理器敏感标记，自身截图不重复记录</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/prompts.png" alt="Prompt 库" /><br />
      <sub><b>Prompt 库与润色</b> — 管理常用模板、自定义打开快捷键和改写草稿</sub>
    </td>
  </tr>
</table>

- **Linux 剪贴板**　标准版优先使用 X11 的 XFixes 通知，剪贴板不变时无需反复读取图片。通知不可用时会自动恢复轮询。Lite 不采集剪贴板历史。
- **凭据安全**：可接入 OpenAI 兼容接口或本地 Ollama 润色草稿；API Key 存入系统凭据库（钥匙串 / 凭据管理器 / Secret Service），修改接口地址时强制重新确认密钥。

---

## 操作速查

| 场景 | 按键与手势 |
|---|---|
| **区域框选** | `Space` 平移 · 按住 `Shift` 松手微调（方向键调终点，`Option/Alt` 调起点，`Shift` 10px 步进）· `P` 贴图 · `M` 标注 · `T` 提字 · `Enter` 完成 · `Esc` 取消 |
| **历史列表** | 悬停预览原图 · `F` 收藏 · `Cmd/Ctrl + C` 复制 · `P` 贴图 · `Delete` / `Backspace` 删除 |
| **标注窗口** | `1`–`5`（`V / P / H / M / C`）切换工具 · `Cmd/Ctrl + Z` 撤销（`Shift` 重做）· `Cmd/Ctrl + C` 复制 · `Cmd/Ctrl + S` 保存（打码后选择是否复制）· `Cmd/Ctrl + Enter` 保存并复制 |
| **桌面贴图** | 滚轮缩放 · `Option/Alt + 滚轮` 透明度 · 双击或 `1 / 0` 还原 1:1 · `L` 鼠标穿透（移至右上角解锁）· 右键菜单 · `Esc` 关闭 |
| **剪贴板 / 回收站** | 单击复制剪贴板条目 · 左滑或按 `←` 呼出单条删除 / 还原（`→` 或 `Esc` 收起） |

---

## 桌面伴侣

默认显示 **当前活跃应用图标**，作为右键快捷菜单入口（Windows / Linux 双击可打开应用启动台）。也可从内置 [Pets 素材库](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md) 一键安装角色包，或拖入 GIF、透明 WebM、ZIP 素材包：

<p align="center">
  <img src="docs/screenshots/zh-CN/companion.png" alt="桌面伴侣设置" width="900" />
</p>

- **自制素材**：一个动画文件对应一个动作（文件名含 `idle` 设为默认，含 `walk` / `run` 自动识别行走并镜像单侧方向），GIF 自动抠除纯色边缘背景；详见 [Pets 素材作者指南](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md#给素材作者按事件设计动作)。

### 玛奇玛 · 像素

点击轮换日常动作，拖拽自动切换行走方向，并对截图成功、失败、录制中与暂停提供表情反馈：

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
    <td align="center" valign="middle"><sub>状态反馈 ↓</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/makima/feedback-success.gif" width="104" alt="成功"><br><sub>成功</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-failure.gif" width="104" alt="失败"><br><sub>失败</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-recording.gif" width="104" alt="录制中"><br><sub>录制中</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-paused.gif" width="104" alt="已暂停"><br><sub>已暂停</sub></td>
  </tr>
</table>

> **非官方非商用二创免责声明**：上述角色预览（如玛奇玛）及外部素材库中的同人/AI 二创角色包均为非官方、非商用的开源技术演示，与原权利人无任何关联；相关角色名称与形象权益归原著作权人所有，不纳入 MIT 商业授权范围，**如权利人认为不妥请联系即刻删除**。

### 大肥鱼

适配自 [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet)，支持左键单击挤压、拖拽抛掷反弹、双击回拉弹弓、原地双击哄睡及百余段日常透明动画（右键仍为快捷菜单）：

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

> **大肥鱼形象出处与授权**：动作与物理参数源自 [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet)（MIT）。「大肥鱼」为社区二创形象（**非** DeepSeek 官方形象），原型「溟月」由 Bilibili [@上善无形](https://space.bilibili.com/4456176) 创作，女仆鲸鱼娘设计出自 Bilibili [@ZipZipPipe](https://space.bilibili.com/4168597)，遵循 [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/deed.zh-hans)（[原作者声明](https://www.bilibili.com/opus/1247156596114456581)），**严禁商用**。

---

## 平台支持

| 功能 | Windows | macOS | Linux |
|---|:-:|:-:|:-:|
| 窗口截图 | ✓ | ✓ | ✓ |
| 区域框选截图 | ✓ | ✓ | X11 |
| 滚动长截图 | — | — | X11 |
| 离线文字识别与图中文字搜索 | Tesseract | Apple Vision | Tesseract |
| 窗口录屏（MP4） | ✓ | ✓ | ✓ |
| 系统声音与麦克风录制 | ✓ | 麦克风需 macOS 15+ | ✓ |
| 历史、标注、桌面贴图、Prompt 库、桌面伴侣 | ✓ | ✓ | ✓ |
| 剪贴板历史 | ✓ | ✓ | X11 / XWayland（需 `xclip`） |
| 双击伴侣打开应用启动台 | ✓ | — | ✓ |
| 开机自启与系统托盘 | ✓ | ✓ | ✓ |
| 全局快捷键 | ✓ | ✓ | 视桌面会话而定 |

当前会话不支持的项会自动隐藏。macOS 直接使用系统内置 Vision；Windows 与 Linux 在 `PATH` 中安装 `tesseract`（含 `chi_sim`、`chi_tra` 或 `eng` 语言包）后重启即可启用离线识字。

---

## 下载安装

标准版和 **Snapshot Lite** 共用版本号，分别下载和更新。选择以 `snapshot-lite-` 开头的安装包即可使用紧凑主窗口，从「快速操作」进入截图和录屏。

Lite 保留标注、贴图、历史、回收站、快捷键和按需文字识别，省去桌面伴侣、素材库、启动台、Prompt 工具、剪贴板历史和后台文字索引。各平台的截图与录制能力沿用标准版。两个版本的设置和默认保存目录独立，Lite 的默认目录名为 `Snapshot Lite`。同时运行时，默认全局快捷键可能冲突。

前往 [GitHub Releases](https://github.com/Maxwilldoit/Snapshot/releases) 下载安装包（附 `SHA256SUMS.txt` 校验文件）：

| 系统 | 安装包 |
|---|---|
| **Windows 10 / 11** | `x64` / `ARM64` 安装程序（缺少 WebView2 时自动引导安装） |
| **macOS 14+** | Universal `.dmg`（Apple Silicon 与 Intel） |
| **Ubuntu 22.04+ / Debian 12+** | `x86_64` / `aarch64` `.deb` |
| **其它 Linux** | `x86_64` / `aarch64` `.AppImage`（`glibc 2.35+`） |

### 首次运行与权限

构建包暂未附商业代码签名：

- **macOS**：首次启动按住 `Control` 点击应用选 **「打开」**。截图与录屏需 **「屏幕录制」** 权限，还原最小化窗口需 **「辅助功能」**，录人声需 **「麦克风」**；在窗口选择器跳转系统设置授权后，点击 **「重新读取」**（或重开应用）即可。
- **Windows**：如遇 SmartScreen，点击 **「更多信息 → 仍要运行」**。

<details>
<summary><strong>macOS 更新后仍重复提示需要「屏幕录制」权限？</strong></summary>
<br />

打开 **系统设置 → 隐私与安全性 → 屏幕录制**，选中旧的「应用快照 / Snapshot」点击 **−** 移除，再点击 **+** 重新添加 `/Applications/snapshot.app` 并开启，退出重开应用即可。

</details>

<details>
<summary><strong>Linux 按需可选工具</strong></summary>
<br />

| 工具 | 用途 |
|---|---|
| `xclip` | X11 / XWayland 剪贴板读取与隐私标记检测 |
| `ffmpeg` | 窗口录屏与含鼠标指针的截图 |
| `pactl` | PulseAudio / PipeWire-Pulse 系统声音与麦克风采集 |
| `xdotool` | 还原最小化窗口与 X11 滚动长截图 |
| `tesseract` | 离线图片 OCR（建议安装 `chi_sim`、`chi_tra`、`eng`） |
| `StatusNotifierHost` | 系统托盘图标（GNOME 需启用 AppIndicator 扩展） |

Linux 上请安装支持 `libx264` 的 FFmpeg 以便回退到软件编码。应用会根据显卡驱动和 FFmpeg 的编译选项，在录制前检测 NVENC、Intel Quick Sync 和 VA-API。

X11 窗口录屏需要 Composite、DAMAGE 和 XFixes 扩展。窗口最小化时，视频停留在最后一帧，已开启的音频继续录制。还原后，收到完整窗口画面才会恢复更新。若无法继续单独采集目标窗口，应用会停止录制并尝试保存已有录像。

Debian / Ubuntu 一键依赖脚本：[`scripts/linux/install-deps.sh`](scripts/linux/install-deps.sh)。

</details>

---

## 从源码构建

需 [Node.js 22+](.nvmrc)、[Rust 工具链](rust-toolchain.toml) 与 [Tauri 2 前置依赖](https://v2.tauri.app/start/prerequisites/)（macOS 另需 Swift 工具链；Debian / Ubuntu 可运行 `sudo bash scripts/linux/install-deps.sh`）：

```bash
nvm use
npm ci
npm run tauri dev      # 开发调试
npm run tauri build    # 标准版
npm run tauri build -- --config src-tauri/tauri.lite.conf.json    # Lite
```

<details>
<summary><strong>检查脚本、浏览器预览与本地签名</strong></summary>
<br />

- **全量检查**：`npm run check`（前端单测、中英文翻译覆盖、架构与 IPC 审计、构建、Knip、Rust `fmt` / `clippy` / `test`），细分脚本见 [`package.json`](package.json)。
- **浏览器预览**：`npm run dev`（可加 `?demo` 或 `?demo&os=macos`）使用内存假后端调试界面，不读写本机数据。
- **macOS 本地签名**：存在唯一 **Apple Development** 证书时自动签名以保留录屏授权；多证书可用 `APPLE_SIGNING_IDENTITY="证书名或指纹" npm run tauri build`。
- **发布**：推送 `v*` 标签触发 [Release 工作流](.github/workflows/release.yml) 生成各平台草稿安装包。

</details>

---

## 参与贡献

欢迎用手边的设备帮忙测试录屏，尤其是 Windows 和 Linux 上的硬件编码与回退、4K 窗口录制的流畅度，以及同时录制系统声音和麦克风时的音画同步。Linux 用户可以从[录屏恢复验证指南](docs/linux-recording-validation.md)里的一个场景开始。

[反馈录屏问题](https://github.com/Maxwilldoit/Snapshot/issues/new)时，请注明操作系统、显卡型号、驱动版本和 Snapshot 版本号（含标准版或 Lite），并描述复现步骤和实际结果。无需上传私人录像。也欢迎提交 Pull Request，改进代码、测试或文档。

---

## 社区致谢

感谢 [LINUX DO](https://linux.do/) 社区提供的技术交流与开源分享平台。

---

## 开源协议

Copyright (C) 2026 Snapshot contributors.

程序源码基于 [MIT License](LICENSE)（`MIT`）开源。第三方与独立美术资源说明详见 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)：适配自 [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) 的状态机与物理逻辑遵循 MIT；`docs/screenshots/dsh-pet/` 预览图、`src-tauri/assets/pet-hit/dsh-*.webm` 内置受击动画及对应素材包遵循 [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/deed.zh-hans)（严禁商用，商业分发前须移除上述美术文件）；非官方二创角色演示仅限个人非商用学习交流，权利人联系即删。
