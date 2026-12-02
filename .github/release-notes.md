# snapshot {{VERSION}}

## 本次更新

- **全新主窗口与「照片」式历史墙**：采用毛玻璃侧栏与统一顶栏布局；截图与录屏按日历日期分组以同行等高拼图展示，支持零延迟悬停无损原图预览、右侧时间轴快速定位，以及基于物理弹簧手感的查看器（双指捏合缩放、惯性平移、左右翻页）。
- **剪贴板历史、回收站与可复用 Prompt 库**：macOS 与 Linux 新增外部文字/图片剪贴板历史（自动跳过密码管理器敏感标记与已入库快照）；新增独立「回收站」，删除或被标注替换的原图可随时恢复或彻底清理；新增常用 Prompt 库并支持快捷键调出检索复制。
- **截图标注窗口重制**：收拢为单行统一工具栏，支持连续累积取景裁剪并逐步撤销；马赛克并入色板，画笔与荧光笔提供悬浮颜色与线性粗细调节，高分屏大图自动适配工作区。
- **桌面伴侣物理互动与透明 WebM 升级**：支持透明通道 WebM 动画与白边智能清理、360° 自由漫游、惯性抛掷/弹弓发射与屏幕边缘碰撞反馈；内置大肥鱼、玛奇玛等多角色专属碰撞回应与中文动作标签，支持从内置素材库一键安装或直接拖入 GIF / WebM / ZIP。
- **三端原生体验加固**：macOS 支持不激活后台窗口与最小化窗口静默截图；Windows 修复光标合成与 WGC 窗口缩放采集；Linux 新增原生 Wayland 门户截图/录屏、X11 XTEST 滚动长截图、PipeWire `BGRx` 兼容及 WebKitGTK / GStreamer 稳定性修复；中英文与浅色/深色外观自动跟随系统。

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

Windows 和 macOS 不用另装东西。Linux 上按需安装：

| 功能 | 需要 |
|---|---|
| X11 窗口录制、带鼠标指针的截图 | `ffmpeg`（Wayland 下通过系统桌面门户与 PipeWire 完成） |
| 录系统声音和麦克风 | `pactl`（PulseAudio 或 PipeWire-Pulse），且 ffmpeg 带 PulseAudio 支持 |
| X11 截图前还原最小化窗口、滚动长截图 | `xdotool` |
| 系统托盘 | StatusNotifierHost（KDE 自带；GNOME 需装 AppIndicator 扩展） |

伴侣形象可在主窗口「桌面伴侣」页从内置在线素材库一键安装，也支持导入本地 GIF / WebM / ZIP 素材包。

## 系统要求

- macOS 14+（录麦克风需要 macOS 15+）
- Windows 10 或 Windows 11
- Linux：X11 或 Wayland 桌面会话；deb 需要 Ubuntu 22.04 / Debian 12 及以上，AppImage 需要 glibc 2.35 及以上（Ubuntu 22.04 同代或更新的发行版）。Ubuntu 20.04 及更早的系统不支持
