//! Windows NSIS and Linux use the same optional local OCR executable.
use std::{path::Path, process::Command, sync::OnceLock};

fn engine() -> Command {
    let mut cmd = Command::new("tesseract");
    cmd.env("OMP_THREAD_LIMIT", "1");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

fn languages() -> Option<&'static str> {
    static LANGUAGES: OnceLock<Option<String>> = OnceLock::new();
    LANGUAGES
        .get_or_init(|| {
            let result = engine().arg("--list-langs").output().ok()?;
            if !result.status.success() {
                return None;
            }
            let names = String::from_utf8_lossy(&result.stdout);
            let supported = ["chi_sim", "chi_tra", "eng"]
                .into_iter()
                .filter(|code| names.lines().any(|line| line.trim() == *code))
                .collect::<Vec<_>>();
            (!supported.is_empty()).then(|| supported.join("+"))
        })
        .as_deref()
}

pub(crate) fn text_recognition_available() -> bool {
    languages().is_some()
}

pub(crate) fn recognize_text(path: &Path) -> Result<String, String> {
    let langs = languages().ok_or("本机文字识别不可用")?;
    let output = engine()
        .arg(path)
        .args(["stdout", "-l", langs])
        .output()
        .map_err(|_| "本机文字识别不可用")?;
    if !output.status.success() {
        return Err("无法识别图片中的文字".into());
    }
    String::from_utf8(output.stdout).map_err(|_| "无法识别图片中的文字".into())
}
