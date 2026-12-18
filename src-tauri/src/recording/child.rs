//! Shared handling for the macOS and Linux recorder processes.
use std::{
    fs::File,
    io::{self, Read},
    os::{
        fd::{AsRawFd, RawFd},
        unix::process::CommandExt,
    },
    path::Path,
    process::Command,
    sync::mpsc,
    time::Duration,
};

/// Keep the staging directory locked across exec. After a parent crash the
/// helper can still be flushing its MP4 when the next instance starts.
/// Some external filesystems have no advisory locks; keep recording on them.
pub(crate) fn protect_output(command: &mut Command, output: &Path) {
    let Some(dir) = output.parent().and_then(|d| File::open(d).ok()) else {
        return;
    };
    if dir.try_lock_shared().is_err() {
        return;
    }
    inherit_file(command, dir);
}

pub(crate) fn inherit_file(command: &mut Command, file: File) -> RawFd {
    let fd = file.as_raw_fd();
    // SAFETY: only the child inherits the descriptor. fcntl is async-signal-safe,
    // and the captured file remains open until the child execs.
    unsafe {
        command.pre_exec(move || {
            if libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    fd
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn opening_path(output: &Path) -> std::path::PathBuf {
    output.with_extension("opening.mp4")
}

const DIAGNOSTIC_BYTES: usize = 8_000;

pub(crate) fn read_diagnostic_tail(mut source: impl Read) -> String {
    let mut tail = [0; DIAGNOSTIC_BYTES];
    let mut next = 0;
    let mut len = 0;
    loop {
        match source.read(&mut tail[next..]) {
            Ok(0) => break,
            Ok(n) => {
                next = (next + n) % tail.len();
                len = (len + n).min(tail.len());
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    if len == tail.len() {
        tail.rotate_left(next);
    }
    let bytes = &tail[..len];
    // A wrapped buffer can start in the middle of a UTF-8 character.
    let start = bytes.iter().position(|b| b & 0xc0 != 0x80).unwrap_or(len);
    String::from_utf8_lossy(&bytes[start..]).trim().to_owned()
}

pub(crate) fn exit_diagnostic(receiver: &mpsc::Receiver<String>) -> String {
    receiver
        .recv_timeout(Duration::from_millis(100))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surviving_helper_keeps_the_directory_locked_until_exit() {
        use std::process::Stdio;
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "read line || exit 0"])
            .stdin(Stdio::piped());
        let stage =
            std::env::temp_dir().join(format!("snapshot-encoder-lock-{}", std::process::id()));
        std::fs::create_dir(&stage).unwrap();
        protect_output(&mut command, &stage.join("recording.mp4"));
        let mut child = command.spawn().unwrap();
        drop(command);
        let dir = File::open(&stage).unwrap();
        let busy = matches!(dir.try_lock(), Err(std::fs::TryLockError::WouldBlock));
        child.wait().unwrap();
        assert!(busy);
        // Another test can fork while our shared lock is open. Its copy
        // closes on exec. Allow that short window just as recovery does.
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        loop {
            match dir.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(err) => panic!("directory still locked after helper exited: {err}"),
            }
        }
        std::fs::remove_dir(&stage).unwrap();
    }

    #[test]
    fn stderr_retains_the_tail_across_wraps_and_utf8_boundaries() {
        let suffix = "界".repeat(2666) + "!";
        let diagnostic = io::repeat(b'x')
            .take(2_000_000)
            .chain("前".as_bytes())
            .chain(suffix.as_bytes());
        assert_eq!(read_diagnostic_tail(diagnostic), suffix);
        assert_eq!(read_diagnostic_tail("  磁盘已满\n".as_bytes()), "磁盘已满");
        assert_eq!(read_diagnostic_tail(&b"device: \xff"[..]), "device: �");
    }
}
