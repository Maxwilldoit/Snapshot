//! Probe the actual device at the capture size, not just FFmpeg's build
//! options. A virtual GPU or a busy encoder may still advertise H.264.
use super::{wait_for_child, MP4_FLAGS, VIDEO_FPS};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Codec {
    X264,
    Nvenc,
    Qsv(String),
    Vaapi(String),
}

impl Codec {
    pub(super) fn preferred(width: u32, height: u32, pixel_format: &str) -> Self {
        let mut choices = Vec::new();
        if Path::new("/dev/nvidiactl").exists() || Path::new("/dev/dxg").exists() {
            choices.push(Self::Nvenc);
        }
        let mut nodes = Vec::new();
        if let Ok(entries) = std::fs::read_dir("/dev/dri") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name
                    .to_str()
                    .and_then(|s| s.strip_prefix("renderD"))
                    .is_some_and(|s| s.parse::<u32>().is_ok())
                {
                    nodes.push(entry.path());
                }
            }
        }
        nodes.sort();
        for path in nodes {
            let device = path.to_string_lossy().into_owned();
            let vendor = Path::new("/sys/class/drm")
                .join(path.file_name().unwrap())
                .join("device/vendor");
            if std::fs::read_to_string(vendor).is_ok_and(|s| s.trim() == "0x8086") {
                choices.push(Self::Qsv(device.clone()));
            }
            choices.push(Self::Vaapi(device));
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        choices
            .into_iter()
            .find(|codec| {
                let mut command = codec.probe_command(width, height, pixel_format);
                Instant::now() < deadline && probe(&mut command, deadline)
            })
            .unwrap_or(Self::X264)
    }

    fn probe_command(&self, width: u32, height: u32, pixel_format: &str) -> Command {
        // Never read a window or an audio device for a probe. Use the same
        // conversion, quality, H.264 profile and encoder as the live process.
        let mut args = vec!["-nostdin".into(), "-abort_on".into(), "empty_output".into()];
        self.device_args(&mut args);
        args.extend([
            "-f".into(),
            "rawvideo".into(),
            "-pix_fmt".into(),
            pixel_format.into(),
            "-video_size".into(),
            format!("{width}x{height}"),
            "-framerate".into(),
            VIDEO_FPS.to_string(),
            "-i".into(),
            "/dev/zero".into(),
        ]);
        // Minimal FFmpeg builds may include MP4 but omit the null muxer.
        // Exercise the actual fragmented container and discard stdout.
        self.encode_args(&mut args, &format!("fps={VIDEO_FPS}:start_time=0"), true);
        let mut command = Command::new("ffmpeg");
        command.args(args).args([
            "-frames:v",
            "2",
            "-movflags",
            MP4_FLAGS,
            "-f",
            "mp4",
            "pipe:1",
        ]);
        command
    }

    pub(super) fn device_args(&self, args: &mut Vec<String>) {
        match self {
            Self::X264 => return,
            Self::Nvenc => {}
            Self::Qsv(device) => args.extend(["-qsv_device".into(), device.clone()]),
            Self::Vaapi(device) => args.extend(["-vaapi_device".into(), device.clone()]),
        }
        args.push("-xerror".into());
    }

    pub(super) fn encode_args(&self, args: &mut Vec<String>, clock: &str, low_latency: bool) {
        let (format, name) = match self {
            Self::X264 => ("yuv420p", "libx264"),
            Self::Nvenc => ("nv12", "h264_nvenc"),
            Self::Qsv(_) => ("nv12", "h264_qsv"),
            Self::Vaapi(_) => ("nv12", "h264_vaapi"),
        };
        let upload = if matches!(self, Self::Vaapi(_)) {
            ",hwupload"
        } else {
            ""
        };
        args.extend([
            "-filter_threads".into(),
            "2".into(),
            "-vf".into(),
            format!("format={format},{clock}{upload}"),
            "-c:v".into(),
            name.into(),
        ]);
        let mut add = |flags: &[&str]| args.extend(flags.iter().map(|s| s.to_string()));
        if *self == Self::X264 {
            add(&[
                "-threads:v",
                "4",
                "-preset",
                "veryfast",
                "-pix_fmt",
                "yuv420p",
                "-crf",
                "23",
            ]);
            if low_latency {
                add(&["-tune", "zerolatency", "-x264-params", "ref=2"]);
            }
            return;
        }
        // Quality-based modes, not FFmpeg's low default target bitrate. No
        // B-frames or long lookahead across independently playable fragments.
        add(&["-bf", "0", "-profile:v", "high"]);
        match self {
            Self::Nvenc => add(&[
                "-preset",
                "p5",
                "-rc",
                "vbr",
                "-cq",
                "16",
                "-b:v",
                "0",
                "-rc-lookahead",
                "0",
                "-zerolatency",
                "1",
                "-delay",
                "0",
                "-forced-idr",
                "1",
            ]),
            Self::Qsv(_) => add(&[
                "-global_quality",
                "16",
                "-async_depth",
                "1",
                "-forced_idr",
                "1",
            ]),
            Self::Vaapi(_) => add(&["-rc_mode", "CQP", "-qp", "16"]),
            Self::X264 => unreachable!(),
        }
    }
}

fn probe(command: &mut Command, deadline: Instant) -> bool {
    let Ok(mut child) = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    wait_for_child(&mut child, || Instant::now() >= deadline, true)
        .is_ok_and(|status| status.success())
}

// When the GPU fails on the first frame the downstream NUT demuxer receives
// EOF without a header. Do not retry an independent Pulse or storage failure.
pub(super) fn missing_video_header(detail: &str) -> bool {
    !storage_or_input_error(detail)
        && (detail.contains("No main startcode found")
            || detail.contains("Invalid data found when processing input")
                && detail.contains("pipe:0"))
}

pub(super) fn storage_or_input_error(detail: &str) -> bool {
    let lower = detail.to_ascii_lowercase();
    [
        "no space left",
        "disk quota",
        "read-only file system",
        "error opening output",
        "error writing trailer",
        "error closing file",
        "error writing header",
        "permission denied",
        "pulse @",
        "could not open audio",
        "磁盘空间",
        "存储空间",
    ]
    .iter()
    .any(|s| lower.contains(s))
        // FFmpeg 7+ also prints "Error opening input file pipe:0" when
        // the video producer exits before the NUT header. Other inputs
        // are the user's audio devices and must never be silently dropped.
        || (lower.contains("error opening input") && !lower.contains("pipe:0"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_probes_test_the_real_frame_size_profile_and_device() {
        for (codec, encoder) in [
            (Codec::Nvenc, "h264_nvenc"),
            (Codec::Qsv("/dev/dri/renderD129".into()), "h264_qsv"),
            (Codec::Vaapi("/dev/dri/renderD129".into()), "h264_vaapi"),
        ] {
            let command = codec.probe_command(3840, 2160, "rgba");
            let args: Vec<_> = command.get_args().map(|v| v.to_str().unwrap()).collect();
            for pair in [
                ["-video_size", "3840x2160"],
                ["-pix_fmt", "rgba"],
                ["-framerate", "30"],
                ["-c:v", encoder],
                ["-bf", "0"],
                ["-i", "/dev/zero"],
                ["-abort_on", "empty_output"],
                ["-frames:v", "2"],
                ["-movflags", MP4_FLAGS],
                ["-f", "mp4"],
            ] {
                assert!(args.windows(2).any(|a| a == pair), "{args:?}");
            }
            assert_eq!(args.contains(&"/dev/dri/renderD129"), codec != Codec::Nvenc);
            assert_eq!(
                args.iter().any(|a| a.contains("hwupload")),
                matches!(codec, Codec::Vaapi(_))
            );
            assert!(!args.contains(&"libx264") && !args.contains(&"pulse"));
        }
    }

    #[test]
    fn a_broken_or_unresponsive_driver_cannot_claim_support() {
        let timeout = || Instant::now() + Duration::from_millis(200);
        assert!(probe(&mut Command::new("true"), timeout()));
        assert!(!probe(&mut Command::new("false"), timeout()));
        assert!(!probe(Command::new("sleep").arg("30"), timeout()));
    }

    #[test]
    fn missing_video_before_nut_header_is_distinct_from_storage_and_audio_errors() {
        assert!(missing_video_header("[nut @ ff] No main startcode found."));
        assert!(missing_video_header(
            "pipe:0: Invalid data found when processing input"
        ));
        assert!(missing_video_header(
            "[nut @ 0x00] No main startcode found.\n\
             Error opening input: Invalid data found when processing input\n\
             Error opening input file pipe:0.\n\
             Error opening input files: Invalid data found when processing input"
        ));
        for detail in [
            "Error opening input file alsa_input.mic",
            "No space left on device",
            "Disk quota exceeded",
            "Read-only file system",
            "[pulse @ ff] Cannot open audio device:",
            "Error writing trailer: Input/output error",
        ] {
            assert!(storage_or_input_error(detail));
            assert!(!missing_video_header(&format!(
                "{detail}\nNo main startcode found."
            )));
        }
        assert!(!storage_or_input_error("NVENC: device unavailable"));
    }
}
