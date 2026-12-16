# snapshot {{VERSION}}

## 本次更新

- **Snapshot Lite 同步发行**：独立提供专注核心截图与录屏的紧凑版安装包（`snapshot-lite-*`），保留窗口与区域截图、单窗录屏、标注、穿透贴图、历史、回收站、全局快捷键与按需文字识别，省去桌面伴侣、素材库、启动台、Prompt 工具、剪贴板历史与后台文字索引。标准版与 Lite 各自拥有独立设置、存储目录与自动更新源（建议同时只运行其中一个版本，避免默认全局快捷键冲突）。
- **标注实色遮盖与原生录屏守护**：两个版本的标注窗口均支持按 `M` 在马赛克与纯黑不透明「实色遮盖」间切换；录制异常监测下沉至原生端，不再依赖桌面伴侣窗口轮询。
- **标准版内存与动画缓存优化**：保留区域选框与标注窗口瞬开预加载，将低频素材库窗口改为进入伴侣设置页时按需预热；收起桌面伴侣或切换形象时彻底卸载视频解码器与画布缓存；为透明 WebM 与遮罩缓存增加字节上限及待机手势首帧分段预热，大幅降低后台常驻内存。
- **托盘内建更新与无遮挡视频回看**：系统托盘菜单支持检查更新、下载进度展示与一键重启安装；历史库视频查看器换用无遮挡环形圆扣（悬停展开进度抽屉）；项目源码开源协议切换为 `MIT`。

按机器选下面其中一个附件。

## 下载哪一份

| 你的机器 | 标准版 | Lite |
|---|---|---|
| macOS（Apple Silicon 或 Intel） | `snapshot-{{VERSION}}-macos-universal.dmg` | `snapshot-lite-{{VERSION}}-macos-universal.dmg` |
| Windows x64（Intel / AMD） | `snapshot-{{VERSION}}-windows-x64.exe` | `snapshot-lite-{{VERSION}}-windows-x64.exe` |
| Windows ARM64（骁龙本等） | `snapshot-{{VERSION}}-windows-arm64.exe` | `snapshot-lite-{{VERSION}}-windows-arm64.exe` |
| Linux x86_64，Ubuntu 22.04+ / Debian 12+ | `snapshot-{{VERSION}}-linux-x86_64.deb` | `snapshot-lite-{{VERSION}}-linux-x86_64.deb` |
| Linux x86_64，其它发行版 | `snapshot-{{VERSION}}-linux-x86_64.AppImage` | `snapshot-lite-{{VERSION}}-linux-x86_64.AppImage` |
| Linux aarch64，Ubuntu 22.04+ / Debian 12+ | `snapshot-{{VERSION}}-linux-aarch64.deb` | `snapshot-lite-{{VERSION}}-linux-aarch64.deb` |
| Linux aarch64，其它发行版 | `snapshot-{{VERSION}}-linux-aarch64.AppImage` | `snapshot-lite-{{VERSION}}-linux-aarch64.AppImage` |

没有 32 位 Windows 包。每个版本的 Mac 包都同时支持两种芯片。Linux 同一架构的 deb 与 AppImage 是同一个程序的两种装法，装一个就够。

校验：`SHA256SUMS.txt`。

## 安装

- **macOS**：打开 `.dmg` 后把 `snapshot.app` 或 `snapshot-lite.app` 拖到「应用程序」。当前构建是 ad-hoc 签名、未公证；若系统提示无法验证开发者，按住 Control 点击 → 打开。截图和录制需要「屏幕录制」权限，截最小化的窗口需要「辅助功能」权限，录麦克风需要麦克风权限。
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

标准版的伴侣形象可在主窗口「桌面伴侣」页从内置在线素材库一键安装，也支持导入本地 GIF / WebM / ZIP 素材包。

## 系统要求

- macOS 14+（录麦克风需要 macOS 15+）
- Windows 10 或 Windows 11
- Linux：X11 或 Wayland 桌面会话；deb 需要 Ubuntu 22.04 / Debian 12 及以上，AppImage 需要 glibc 2.35 及以上（Ubuntu 22.04 同代或更新的发行版）。Ubuntu 20.04 及更早的系统不支持
