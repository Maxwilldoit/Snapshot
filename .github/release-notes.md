# snapshot {{VERSION}}

## 本次更新

- **快捷菜单、全局热键与贴图交互升级**：紧凑纯白快捷菜单按高频工作流重排，移除独立全屏截图入口；macOS 默认热键改用 `⌃ Control`（Windows / Linux 为 `Alt+Shift`），窗口截图与窗口录屏热键直接弹出目标窗口选择框（录制中再按即停止）；桌面贴图控件外置，穿透贴图移至右上角即可单张解锁，支持双击或 `1 / 0` 还原 1:1 物理像素。
- **自动离线文字索引与纯净图片预览**：截图自动在后台通过 Apple Vision / 本机 Tesseract 建立离线文字索引并合并单次检索；悬停预览与查看器去除底部元信息遮挡，修复关闭查看器返回历史页时的闪烁及 macOS Dock 点击恢复窗口问题。
- **剪贴板、回收站与 Prompt 库体验优化**：剪贴板与回收站支持后台空闲预热及左滑 / `←` 呼出单条删除或还原，回收站支持悬停与聚焦预览原图，自身新截图不再重复记入剪贴板历史；修复新建 Prompt 返回后搜索框自动展开的问题。
- **跨屏混合 DPI 定位与安全依赖升级**：统一三端多显示器混合 DPI 窗口定位与桌面伴侣显示器相对坐标恢复；升级 `serde_json 1.0.157`、`rustix 1.1.6` 等依赖修复全部 RustSec 安全通告。

按机器选下面其中一个附件。

## 下载哪一份

| 你的机器 | 附件 |
|---|---|
| macOS（Apple Silicon 或 Intel） | `snapshot-{{VERSION}}-macos-universal.zip` |
| Windows x64（Intel / AMD） | `snapshot-{{VERSION}}-windows-x64.exe` |
| Windows ARM64（骁龙本等） | `snapshot-{{VERSION}}-windows-arm64.exe` |
| Linux x86_64，Ubuntu 22.04+ / Debian 12+ | `snapshot-{{VERSION}}-linux-x86_64.deb` |
| Linux x86_64，其它发行版 | `snapshot-{{VERSION}}-linux-x86_64.AppImage` |
| Linux aarch64，Ubuntu 22.04+ / Debian 12+ | `snapshot-{{VERSION}}-linux-aarch64.deb` |
| Linux aarch64，其它发行版 | `snapshot-{{VERSION}}-linux-aarch64.AppImage` |

没有 32 位 Windows 包。Mac 两种芯片是**同一份** zip，不要找第二个 Mac 包。Linux 同一架构的 deb 与 AppImage 是同一个程序的两种装法，装一个就够。

校验：`SHA256SUMS.txt`。

## 安装

- **macOS**：解压后把 `snapshot.app` 拖到「应用程序」。当前构建是 ad-hoc 签名、未公证；若系统提示无法验证开发者，按住 Control 点击 → 打开。截图和录制需要「屏幕录制」权限，截最小化的窗口需要「辅助功能」权限，录麦克风需要麦克风权限。
- **Windows**：运行对应架构的安装程序。需要 Microsoft Edge WebView2 运行时，Windows 11 自带，Windows 10 上安装程序会按需下载。未用 Trusted Root 代码签名证书签过名时，Smart App Control / SmartScreen 可能拦截。
- **Linux（deb）**：`sudo apt install ./snapshot-{{VERSION}}-linux-<架构>.deb`，依赖由 apt 一并装上。
- **Linux（AppImage）**：`chmod +x` 之后直接运行。部分发行版需要先装 `libfuse2`。

## 可选依赖

macOS 不用另装东西；Windows 在 `PATH` 中安装 `tesseract` 后可启用离线图片文字搜索。Linux 上按需安装：

| 功能 | 需要 |
|---|---|
| X11 / XWayland 剪贴板历史 | `xclip`（`.deb` 已自动声明依赖） |
| X11 窗口录制、带鼠标指针的截图 | `ffmpeg`（Wayland 下通过系统桌面门户与 PipeWire 完成） |
| 录系统声音和麦克风 | `pactl`（PulseAudio 或 PipeWire-Pulse），且 ffmpeg 带 PulseAudio 支持 |
| X11 截图前还原最小化窗口、滚动长截图 | `xdotool` |
| 离线图片文字识别与搜索 | `tesseract`（建议含 `chi_sim`、`chi_tra`、`eng`） |
| 系统托盘 | StatusNotifierHost（KDE 自带；GNOME 需装 AppIndicator 扩展） |

伴侣形象可在主窗口「桌面伴侣」页从内置在线素材库一键安装，也支持导入本地 GIF / WebM / ZIP 素材包。

## 系统要求

- macOS 14+（录麦克风需要 macOS 15+）
- Windows 10 或 Windows 11
- Linux：X11 或 Wayland 桌面会话；deb 需要 Ubuntu 22.04 / Debian 12 及以上，AppImage 需要 glibc 2.35 及以上（Ubuntu 22.04 同代或更新的发行版）。Ubuntu 20.04 及更早的系统不支持
