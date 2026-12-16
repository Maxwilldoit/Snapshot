# snapshot {{VERSION}}

这一版先发 Windows，macOS 和 Linux 版稍后发布。

## 本次更新

- **Snapshot Lite 同步发行**：独立提供专注核心截图与录屏的紧凑版安装包（`snapshot-lite-*`），保留窗口与区域截图、单窗录屏、标注、穿透贴图、历史、回收站、全局快捷键与按需文字识别，省去桌面伴侣、素材库、启动台、Prompt 工具、剪贴板历史与后台文字索引。标准版与 Lite 各自拥有独立设置、存储目录与自动更新源（建议同时只运行其中一个版本，避免默认全局快捷键冲突）。
- **标注实色遮盖与原生录屏守护**：两个版本的标注窗口均支持按 `M` 在马赛克与纯黑不透明「实色遮盖」间切换；录制异常监测下沉至原生端，不再依赖桌面伴侣窗口轮询。
- **标准版内存与动画缓存优化**：保留区域选框与标注窗口瞬开预加载，将低频素材库窗口改为进入伴侣设置页时按需预热；收起桌面伴侣或切换形象时彻底卸载视频解码器与画布缓存；为透明动画缓存增加字节上限，大幅降低后台常驻内存。
- **托盘内建更新与无遮挡视频回看**：系统托盘菜单支持检查更新、下载进度展示与一键重启安装；历史库视频查看器换用无遮挡环形圆扣（悬停展开进度抽屉）；项目源码开源协议切换为 `MIT`。

## 下载哪一份

| 你的机器 | 标准版 | Lite |
|---|---|---|
| Windows x64（Intel / AMD） | `snapshot-{{VERSION}}-windows-x64.exe` | `snapshot-lite-{{VERSION}}-windows-x64.exe` |
| Windows ARM64（骁龙本等） | `snapshot-{{VERSION}}-windows-arm64.exe` | `snapshot-lite-{{VERSION}}-windows-arm64.exe` |

没有 32 位 Windows 包。

校验：`SHA256SUMS.txt`。

## 安装

运行对应架构的安装程序，装在当前用户下，不需要管理员权限。需要 Microsoft Edge WebView2 运行时，Windows 11 自带，Windows 10 上安装程序会按需下载。

安装包没有用受信任的代码签名证书签过名，Smart App Control / SmartScreen 可能会拦截；SmartScreen 提示时点「更多信息」→「仍要运行」。

装好后不需要另装别的东西。标准版的伴侣形象可在主窗口「桌面伴侣」页从内置在线素材库一键安装，也支持导入本地 GIF / WebM / ZIP 素材包。

## 系统要求

- Windows 10 或 Windows 11，x64 或 ARM64
