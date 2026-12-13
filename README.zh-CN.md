<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" alt="应用快照 Snapshot" width="108" />
</p>

<h1 align="center">应用快照 · Snapshot</h1>

<p align="center">
  跨平台桌面截图、窗口录屏与图文工作台，支持 Windows、macOS 与 Linux。<br />
  每次截图即刻写入剪贴板并原子归档至本地历史，串联十秒隐私打码、桌面穿透贴图、离线图中文字搜索、防刷屏剪贴板与常用 Prompt 库。
</p>

<p align="center">
  <a href="#下载安装">下载安装</a> ·
  <a href="#真实工作流">真实工作流</a> ·
  <a href="#操作速查">操作速查</a> ·
  <a href="#桌面伴侣">桌面伴侣</a> ·
  <a href="#平台能力对照">平台支持</a> ·
  <a href="#从源码构建">源码构建</a>
</p>

<p align="center">简体中文 · <a href="README.md">English</a></p>

<p align="center">
  <a href="https://github.com/Maxwilldoit/Snapshot/releases/latest"><img src="https://img.shields.io/github/v/release/Maxwilldoit/Snapshot?label=release&logo=github" alt="Latest Release" /></a>
  <a href="https://github.com/Maxwilldoit/Snapshot/releases"><img src="https://img.shields.io/github/downloads/Maxwilldoit/Snapshot/total?label=downloads" alt="Downloads" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-007aff" alt="Windows | macOS | Linux" />
  <img src="https://img.shields.io/badge/stack-Tauri%202%20%2B%20Rust-dea584?logo=rust" alt="Tauri 2 + Rust" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-2ea44f" alt="GPL-3.0-or-later" /></a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/zh-CN/history-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/zh-CN/history.png" />
    <img src="docs/screenshots/zh-CN/history.png" alt="应用快照历史记录页：按天混排的截图与单窗口录屏时间线" width="920" />
  </picture>
</p>

<p align="center">
  <sub>界面语言与浅色 / 深色外观自动跟随系统设置（上方主图亦随 GitHub 页面明暗主题自动切换）。所有截图、录像、缩略图与文字索引均保存在本机磁盘，零云端上传。</sub>
</p>

---

## 为什么做应用快照

日常开发、排障、写复盘或做设计走查时，系统自带截图往往卡在两个极端：**只进剪贴板不落盘**（再复制一条命令就把刚截的报错现场覆盖丢了），或者 **满桌面堆满未命名的 `Screenshot-*.png` 文件**（事后写 Issue 想找某张图无从翻起）。

**应用快照（Snapshot）** 把高频桌面图文操作收拢成一条零打断的本机闭环：

- **截完即用，永不丢现场**：无论是窗口截图、区域框选还是全屏截图，松手瞬间 **同时写入系统剪贴板并原子归档至本地「历史」**，无需弹窗点“另存为”。
- **发图前十秒完成脱敏**：内置轻量标注器，马赛克涂掉 `Bearer` 密钥、荧光笔标出超时报错、画笔圈出根因；保存后未打码原图自动移入回收站并清除旧文字索引。
- **对照资料不必来回切窗**：把监控指标、验收清单或设计规范贴在桌面最上层，按 `L` 一键开启半透明鼠标穿透，视线对照的同时鼠标直接点击底层代码编辑器。
- **跨会话找图、找命令、找提示词**：本机离线 OCR 支持直接按图片里的文字搜出旧图；防重复剪贴板与独立 Prompt 库让高频终端命令和审查模板随取随用。

---

## 真实工作流

### 1. 框选即分流、对照不切窗：区域微调、快捷菜单与桌面穿透贴图

框选任意区域时，拖动中按住 `Space` 可平移选框，按住 `Shift` 松手即进入四角手柄与方向键像素级微调。无需先存图再翻历史，在选区画面上直接按 `P` 即可贴到桌面、按 `M` 进入标注，或在支持离线识别的设备上按 `T` 提取图中文字到剪贴板（原图依然同时归档至本地历史）：

<p align="center">
  <img src="docs/screenshots/zh-CN/region-capture.png" alt="区域截图微调界面：框选生产集群延迟监控卡片，显示四角微调手柄、1140 × 646 像素尺寸胶囊与底部 P 贴图 / M 标注 / T 提取文字快捷指引" width="920" />
</p>

贴到桌面后（或随时右键桌面伴侣、按 `⌥Space` / `Alt+Space` 呼出手边快捷菜单），滚轮跨混合 DPI 显示器平滑缩放、`Option/Alt + 滚轮` 调不透明度、按 `L` 一键锁定为 **半透明鼠标穿透图层**——参考曲线悬浮在代码上方，鼠标点击直接落入底层编辑器：

<p align="center">
  <img src="docs/screenshots/zh-CN/desktop-workflow.png" alt="桌面工作流：编辑器上方悬浮半透明穿透监控贴图，右下角桌面伴侣旁紧邻呼出的快捷菜单" width="920" />
</p>

- **像素级选区微调**：微调态下方向键按 `1 px` 移动右下终点，`Option/Alt + 方向键` 调整左上起点，叠加 `Shift` 按 `10 px` 快调。
- **1:1 物理像素复位与随时解锁**：在贴图上双击或按 `1` / `0` 立即还原原始物理像素尺寸；穿透锁定的贴图可在快捷菜单或系统托盘一键「解锁全部贴图」。

---

### 2. 发图前先脱敏：密钥打码、重点高亮与防泄漏归档

向 GitHub Issue、工单或群聊粘贴接口报错、日志堆栈和后台截图前，打开「标注」十秒内完成敏感信息脱敏与重点勾画：

<p align="center">
  <img src="docs/screenshots/zh-CN/annotate.png" alt="标注窗口：马赛克打码 Bearer 密钥、荧光笔高亮超时报错行、红笔圈注 retry_policy 配置项" width="900" />
</p>

- **五项高频工具直达**：选择（`V` / `1`）、画笔（`P` / `2`）、荧光笔（`H` / `3`）、马赛克（`M` / `4`）与非破坏式裁剪（`C` / `5`，始终基于原图坐标收紧取景框，裁完仍可撤销或二次重裁）。
- **防泄漏归档闭环**：`Cmd/Ctrl + C` 复制当前画面并继续编辑，`Cmd/Ctrl + S` 保存，`Cmd/Ctrl + Enter` 保存并复制。保存修改后，**未打码原图自动移入回收站、旧 OCR 文字索引同步失效、桌面上的旧原图贴图自动关闭**，收藏与置顶标记无缝继承到脱敏后的新图。

---

### 3. 离线按图中文字找旧图，单窗口纯净录制 MP4

只记得昨天某张报错图里出现过「网关连接超时」，文件名和窗口标题早忘了？开启「搜索截图中的文字」（默认关闭）后，应用通过 macOS 原生 **Apple Vision** 或 Windows / Linux 本机 **Tesseract** 100% 离线建立本地索引——在历史搜索框输入图中关键词即可秒级定位，右键即可一键提取图中文字或直接贴到桌面：

<p align="center">
  <img src="docs/screenshots/zh-CN/ocr-search.png" alt="历史搜索输入网关连接超时，通过本机离线 OCR 命中响应载荷内部报错文字并展开提取并复制文字右键菜单" width="900" />
</p>

- **按需单张提取与无损悬停预览**：浏览时间线时悬停缩略图即可浮出无损大图预览；不开启全局索引时，也可右键任意截图选「提取并复制文字」即时识别，关闭索引开关即刻清空本地文字索引。
- **单窗口纯净 MP4 录屏**：复现交互 Bug 或记录终端验收时，只录选定的单个目标窗口，不把无关桌面通知录进画面；可选同时采集系统声音与麦克风，默认保存至 `Downloads/Snapshot/Recordings`（自定义截图目录时归入其下 `Recordings` 子目录，显式指定的录像目录优先）。
- **多维组合筛选与十项全局快捷键**：支持按媒体类型、来源应用、收藏、置顶与大文件优先叠加筛选；十项高频动作统一绑定快捷键，支持占用冲突提示与托盘一键暂停：

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/capture.png" alt="截图与录制设置：图像格式、离线文字搜索开关、快门声与音频录制选项" /><br />
      <sub><b>截图与录制</b> — PNG / JPEG / WebP、本机 OCR 索引开关、快门声与音频采集</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/shortcuts.png" alt="全局快捷键设置：十项常用动作绑定与冲突检测" /><br />
      <sub><b>全局快捷键</b> — 覆盖截图、录屏、标注、贴图与 Prompt，支持冲突检测</sub>
    </td>
  </tr>
</table>

---

### 4. 命令片段与提示词复用：防干扰剪贴板与 Prompt 库

把每天反复复制的构建命令、监控配图、诊断 SQL 以及打磨好的 AI 提示词留在顺手的位置，同时避开截图刷屏与密码泄漏风险：

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/clipboard.png" alt="剪贴板历史：终端命令、监控图表与查询语句按天归档" /><br />
      <sub><b>剪贴板历史</b> — 自动忽略密码管理器隐私标记，应用自身截图不重复刷屏</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/zh-CN/prompts.png" alt="Prompt 库：代码审查、报错堆栈定位与 PR 变更说明模板" /><br />
      <sub><b>Prompt 库与润色</b> — 独立保存常用模板（<code>⇧⌘P</code> / <code>Ctrl+Shift+P</code>），支持接入 OpenAI 兼容接口润色草稿</sub>
    </td>
  </tr>
</table>

- **干净的剪贴板流**：跨 Windows、macOS 与 Linux X11/XWayland（`xclip`）记录日常文本与外部图片，自动跳过应用快照自己刚截下的图片，避免历史页与剪贴板双份冗余。
- **系统级凭据库保护密钥**：接入任意 OpenAI 兼容接口（或本机 Ollama 等免密服务）将口语草稿改写为结构化指令；API Key 严格存储在系统凭据库（macOS 钥匙串 / Windows 凭据管理器 / Linux Secret Service），更换接口地址时强制重新输入或清除旧密钥，杜绝密钥误发往新域名。

---

## 操作速查

| 环节 | 高效按键与手势 |
|---|---|
| **区域框选与微调** | 拖动时按住 `Space` 平移选框；按住 `Shift` 松手进入微调：方向键调右下终点，`Option/Alt + 方向键` 调左上起点，叠加 `Shift` 按 10px 步进；框选或微调中按 `P` 直接贴图、`M` 标注、`T` 提取文字，`Enter` 完成，`Esc` 取消 |
| **历史时间线浏览** | 悬停或键盘聚焦条目后：按 `F` 切换收藏，截图按 `Cmd/Ctrl + C` 复制、按 `P` 贴到桌面，按 `Delete` / `Backspace` 移入回收站；筛选菜单内按 `←` / `Backspace` 返回上级 |
| **标注窗口** | `1`–`5` 或 `V` / `P` / `H` / `M` / `C` 切换工具；`Cmd/Ctrl + Z` 撤销；`Cmd/Ctrl + C` 复制并继续编辑，`Cmd/Ctrl + S` 保存，`Cmd/Ctrl + Enter` 保存并复制 |
| **桌面悬浮贴图** | 拖拽移动，滚轮缩放，`Option/Alt + 滚轮` 调不透明度，双击或按 `1` / `0` 还原 1:1 物理像素，按 `L` 切换半透明鼠标穿透，`Esc` 关闭，右键调出贴图操作菜单 |

---

## 桌面伴侣

桌面伴侣默认采用极简的 **当前活跃应用图标** 模式，安静停靠在桌边充当右键快捷菜单锚点（Windows 与 Linux 下双击还可呼出应用启动台）。需要角色动画与录制状态反馈时，可从内置 [Pets 素材库](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md) 一键安装角色包，或直接将 GIF、透明 VP9 WebM、ZIP 素材包拖进窗口：

<p align="center">
  <img src="docs/screenshots/zh-CN/companion.png" alt="桌面伴侣设置页：玛奇玛舞台预览、全局大小与单素材基准缩放、自由走动与重力开关及完整动作列表" width="900" />
</p>

- **零门槛自制素材**：单个动画即一个动作；文件名含 `idle`/`待机` 自动设为默认姿态，含 `walk`/`run`/`move`/`走`/`跑` 自动识别为行走动作（单侧方向自动镜像另一侧）。GIF 导入时自动抠除连通画布边缘的纯色背景并保留人物内部色彩；导入时按可见像素自动归一化基准尺寸，多画布动作可通过 `pet.json` 统一脚底锚点（单文件上限 50 MB，ZIP 上限 100 MB，详见 [Pets 素材作者指南](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md#给素材作者按事件设计动作)）。

<details>
<summary><strong>展开预览内置素材库角色：玛奇玛（像素状态反馈）与大肥鱼（百余段互动物理动画）</strong></summary>
<br />

#### 玛奇玛 · 像素（状态反馈伴侣）

来自配套 [Pets 素材库](https://github.com/Maxwilldoit/Pets/blob/main/catalog/README.md)，应用内一键安装。点击轮换日常动作，拖拽自动切换行走方向，并针对截图成功、失败、录制中与已暂停提供即时表情反馈：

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
    <td align="center" valign="middle"><sub>状态反馈动作 ↓</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/screenshots/makima/feedback-success.gif" width="104" alt="成功"><br><sub>成功</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-failure.gif" width="104" alt="失败"><br><sub>失败</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-recording.gif" width="104" alt="录制中"><br><sub>录制中</sub></td>
    <td align="center"><img src="docs/screenshots/makima/feedback-paused.gif" width="104" alt="已暂停"><br><sub>已暂停</sub></td>
  </tr>
</table>

#### 大肥鱼（物理抛掷与日常小剧场伴侣）

适配自社区开源项目 [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet)，从素材库导入后自动启用专属左键物理互动（右键仍保留应用快照快捷菜单）：

- **左键鼠标物理互动**：单击触发 Q 弹挤压反馈（半空单击可接住）；拖拽快速甩出触发惯性抛掷、屏幕边缘反弹与落地挤压；快速双击且第二下按住回拉触发弹弓发射；原地双击哄睡（休眠期间保持安静，单击唤醒）。
- **百余段日常透明动画**：开启自由走动与随机动作后，写代码、小提琴演奏、宅舞、美食与节气场景在空闲时自然衔接。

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

</details>

> **大肥鱼形象出处与授权声明**：动作编排与物理交互参数源自 [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet)（代码部分遵循 MIT 协议）。「大肥鱼」（鲸鱼娘）为社区二创形象（**非** DeepSeek 官方形象）：原型「溟月」由 Bilibili [@上善无形](https://space.bilibili.com/4456176) 创作，DeepSeek 女仆鲸鱼娘设计出自 Bilibili [@ZipZipPipe](https://space.bilibili.com/4168597)。该角色形象及展示动画遵循 [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/deed.zh-hans)（署名-非商业性使用-相同方式共享，[原作者声明](https://www.bilibili.com/opus/1247156596114456581)），**严禁用于任何商业用途**。

---

## 平台能力对照

| 功能模块 | Windows | macOS | Linux |
|---|:-:|:-:|:-:|
| 窗口截图 / 全屏截图 | ✓ | ✓ | ✓ |
| 区域框选截图 | ✓ | ✓ | X11 |
| 滚动长截图 | — | — | X11 |
| 本机离线文字识别与图中文字搜索 | Tesseract | Apple Vision | Tesseract |
| 窗口录屏（MP4） | ✓ | ✓ | ✓ |
| 系统声音与麦克风录制 | ✓ | 麦克风需 macOS 15+ | ✓ |
| 历史时间线、标注脱敏、桌面贴图、Prompt 库、桌面伴侣 | ✓ | ✓ | ✓ |
| 剪贴板历史 | ✓ | ✓ | X11 / XWayland（需 `xclip`） |
| 双击伴侣打开应用启动台 | ✓ | — | ✓ |
| 开机自启与系统托盘控制 | ✓ | ✓ | ✓ |
| 全局快捷键 | ✓ | ✓ | 取决于桌面会话环境 |

当前系统会话不支持的选项会在界面中自动收起，不会弹出无效入口或报错阻断主流程。macOS 直接调用系统内置 Vision 完成离线识别；Windows 与 Linux 在 `PATH` 中安装 `tesseract`（含 `chi_sim`、`chi_tra` 或 `eng` 语言包）后重启应用即可启用本机文字识别。

---

## 下载安装

前往 [GitHub Releases](https://github.com/Maxwilldoit/Snapshot/releases) 下载对应平台安装包（每次发布均附带 `SHA256SUMS.txt` 校验文件）：

| 操作系统 | 安装包格式 |
|---|---|
| **Windows 10 / 11** | `x64` / `ARM64` 安装程序（Windows 10 若缺少 WebView2 会自动引导安装） |
| **macOS 14+** | Universal `.zip`（原生兼容 Apple Silicon 与 Intel） |
| **Ubuntu 22.04+ / Debian 12+** | `x86_64` / `aarch64` `.deb` 软件包 |
| **其它 Linux 发行版** | `x86_64` / `aarch64` `.AppImage`（需 `glibc 2.35+`） |

### 首次运行与权限说明

当前开源构建包暂未附带商业代码签名与公证：

- **macOS**：首次启动请按住 `Control` 点击应用图标并选择 **「打开」**。列举窗口、截图与录屏需授予 **「屏幕录制」** 权限，还原最小化窗口需 **「辅助功能」** 权限，录制人声需 **「麦克风」** 权限。缺少权限时窗口选择器内会提供直达系统设置的跳转按钮，授权后点击 **「重新读取」**（或退出重开应用）即可生效。
- **Windows**：若弹出 SmartScreen 提示，点击 **「更多信息 → 仍要运行」** 即可完成安装。

<details>
<summary><strong>macOS 覆盖更新后仍反复提示需要「屏幕录制」权限？</strong></summary>
<br />

覆盖替换应用包后，系统保存的旧版临时签名记录可能与新版不匹配。打开 **系统设置 → 隐私与安全性 → 屏幕录制**，选中旧的「应用快照 / Snapshot」条目点击 **−** 移除，再点击 **+** 重新添加 `/Applications/snapshot.app` 并开启开关，彻底退出并重开应用即可恢复（无需重置其它软件的权限）。

</details>

<details>
<summary><strong>Linux 按需可选运行时工具</strong></summary>
<br />

按实际使用的功能按需安装对应系统工具：

| 工具 | 对应能力 |
|---|---|
| `xclip` | 读取 X11 / XWayland 剪贴板及密码管理器隐私标记 |
| `ffmpeg` | 窗口录屏及包含鼠标指针的静态截图 |
| `pactl` | 通过 PulseAudio / PipeWire-Pulse 采集系统声音与麦克风 |
| `xdotool` | 还原最小化窗口与 X11 滚动长截图 |
| `tesseract` | 本机离线图片 OCR（建议安装 `chi_sim`、`chi_tra`、`eng` 语言包） |
| `StatusNotifierHost` | 系统托盘图标支持（GNOME 桌面需启用 AppIndicator 扩展） |

Debian / Ubuntu 完整构建与运行依赖脚本见 [`scripts/linux/install-deps.sh`](scripts/linux/install-deps.sh)。

</details>

---

## 从源码构建

请使用仓库锁定的 [Node.js 版本](.nvmrc)（Node 22+）与 [Rust 工具链](rust-toolchain.toml)，并安装对应平台的 [Tauri 2 前置依赖](https://v2.tauri.app/start/prerequisites/)（macOS 另需 Swift 工具链以编译原生 ScreenCaptureKit 录屏组件；Debian / Ubuntu 可直接执行 `sudo bash scripts/linux/install-deps.sh`）：

```bash
nvm use
npm ci
npm run tauri dev      # 启动桌面端开发环境
npm run tauri build    # 构建平台发布安装包
```

<details>
<summary><strong>质量门禁检查、浏览器预览与 macOS 本地开发签名</strong></summary>
<br />

- **全量检查**：运行 `npm run check` 依次执行前端单元测试、中英文翻译全覆盖校验、架构与 IPC 契约审计、生产构建、Knip 死代码扫描以及 Rust `cargo fmt` / `clippy` / `test`。细分命令见 [`package.json`](package.json)。
- **无副作用界面预览**：运行 `npm run dev`（可在地址后附加 `?demo` 或 `?demo&os=macos`）即可在浏览器中通过内存假后端快速调试 UI，不读写本机真实应用数据。
- **macOS 本地持久化授权签名**：本地执行构建时会自动检索钥匙串中唯一有效的 **Apple Development** 证书完成签名，避免每次重新编译后重复授予屏幕录制权限；多证书环境下可通过 `APPLE_SIGNING_IDENTITY="证书名或指纹" npm run tauri build` 显式指定（请勿在构建后再用 `codesign --sign -` 覆盖）。
- **版本发布**：推送 `v*` 标签触发 [Release 工作流](.github/workflows/release.yml) 构建四平台产物并生成草稿 Release。

</details>

---

## 开源协议

Copyright (C) 2026 Snapshot contributors.

本项目程序源代码基于 [GNU General Public License v3.0 or later](LICENSE)（`GPL-3.0-or-later`）开源发布；分发修改版本时须按 GPL 协议同步公开对应源码。

第三方代码与独立媒体素材授权详见 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)：其中适配自 [PC2005-cloud/dsh-pet](https://github.com/PC2005-cloud/dsh-pet) 的动作状态机与抛掷物理逻辑遵循 MIT 协议；`docs/screenshots/dsh-pet/` 下的「大肥鱼」预览动图及对应素材库资源属于独立第三方创作作品，遵循 [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/deed.zh-hans)（仅限非商业用途），不纳入程序源码的 GPL 商业使用授权范围。
