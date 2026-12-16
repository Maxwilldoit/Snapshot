# Linux 录屏恢复验证

在隔离的测试副本中分别验证标准版和 Lite。报告中写明 `git rev-parse HEAD`、发行版、会话类型、FFmpeg 版本，以及哪些项目实际运行过。

## 无桌面环境也能执行的测试

在仓库根目录执行以下命令。先用 `scripts/linux/check-env.sh` 检查构建依赖。没有显示器、麦克风或 portal 时，仍可运行合成音视频测试。

```bash
bash scripts/linux/check-env.sh
npm ci
npm run check
cargo test --manifest-path src-tauri/Cargo.toml --lib recover_real_fragmented_mp4 -- --ignored --nocapture
cargo test --manifest-path src-tauri/Cargo.toml --lib --features lite recover_real_fragmented_mp4 -- --ignored --nocapture
```

Node 版本见 `.nvmrc`，Rust 版本见 `rust-toolchain.toml`。Debian 和 Ubuntu 系统依赖见 `scripts/linux/install-deps.sh`。如果脚本为旧版 PipeWire 准备了额外头文件，请按它输出的说明设置 `PKG_CONFIG_PATH`。

后两条命令各应执行 1 项测试。该测试需要带 libx264 和 AAC 编码器的 FFmpeg，会生成合成音视频、截断文件、调用恢复逻辑、检查原件未变，并完整解码恢复副本的音轨和视频轨。记录各条命令的退出状态。若某项失败，继续其余能独立运行的检查。

## 桌面实测

有图形会话时依次运行 `npm run tauri dev` 和 `npm run tauri dev -- --config src-tauri/tauri.lite.conf.json`。为测试进程设置独立的临时 XDG 数据、配置和缓存目录。重启测试时复用同一份临时配置和录制目录。使用专用的秒表或彩条窗口，避免录到个人桌面。仅在获得授权后使用真实麦克风。

具备 Xvfb 的无头环境可以额外验证虚拟 X11。报告中区分 Xvfb、真实 X11 和真实 Wayland。若缺少 Wayland、PipeWire、portal 或可用音源，将相应场景列为未测。

| 场景 | 操作 | 观察项 |
| --- | --- | --- |
| 正常保存 | 录制 60 秒，中途静止 15 秒，再恢复运动并改为奇数宽高 | 实际时长、音画同步、窗口缩放、光标、能否再次录制 |
| 音源 | 依次测试无声、系统声、麦克风、双音源 | 各路测试音能否听见、时间是否对齐 |
| 采集中断 | 关闭目标窗口，另起一轮在 Wayland 撤销共享 | 计时是否停止、错误提示、已录内容是否可用 |
| 编码进程中断 | 录制至少 30 秒后，仅强制结束本次 FFmpeg 子进程 | 录像末尾可读时间、原件位置、恢复记录、下一次录制 |
| 主程序崩溃 | 另录至少 30 秒，仅强制结束测试应用主进程，立即重启同一版本，再重启一次 | 子进程是否退出、恢复副本能否播放、历史是否重复 |
| 主动退出 | 录制中正常退出应用 | 最后一段能否保存、重启后是否错误报告中断 |
| 长时间录制 | 条件允许时连续实录两小时，每 5 分钟记录进程树 RSS、CPU 和文件大小 | 末尾画面、声音漂移、占用趋势、实际运行时长 |

结束进程前用可执行路径、父子关系和本次临时输出路径核对 PID。仅操作本轮启动的进程，不按名称批量结束。保留失败样本。若测试写入失败，使用专用限额测试卷或隔离进程的文件大小上限，避免占满系统盘。

## 核验结果

将 `file` 设为待检查的成品或恢复副本路径，逐个执行以下命令。另用播放器跳转到开头、中间和末尾，核对最后一个可见的秒表读数。对可能损坏的非空原件，记录其保留路径。

```bash
ffprobe -v error -show_entries format=duration,size:stream=index,codec_name,codec_type,duration,width,height -of json "$file"
ffmpeg -nostdin -v error -xerror -i "$file" -map 0:v:0 -map '0:a?' -f null -
```

按版本、后端、场景分别标记通过、失败或未测。附上实录时长、恢复时长、最后可读画面、解码结果、历史条目数量和脱敏报错。失败项写明最短复现步骤，未测项注明缺少的条件。
