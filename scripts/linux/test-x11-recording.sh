#!/usr/bin/env bash
# Run the real X11 capture and FFmpeg tests on private displays only.
# Requires Linux build dependencies, xvfb-run, xauth and ffmpeg with libx264.
set -euo pipefail
cd "$(dirname "$0")/../.."
unset WAYLAND_DISPLAY
export XDG_SESSION_TYPE=x11

test_recording() {
  local server_args="$1" filter="$2"
  shift 2
  # Keep the server alive between tests when the last client disconnects.
  xvfb-run -a -s "-screen 0 1024x768x24 -noreset -nolisten tcp $server_args" \
    cargo test --locked --manifest-path src-tauri/Cargo.toml --lib "$@" "$filter" \
    -- --ignored --test-threads=1 --nocapture
}

for edition in standard lite; do
  echo "Testing X11 window recording ($edition)"
  features=()
  if [[ "$edition" == lite ]]; then features=(--features lite); fi
  test_recording '+extension Composite +extension DAMAGE +extension XFIXES' x11_isolation "${features[@]}"
  echo "Testing X11 window recording without shared memory ($edition)"
  test_recording '+extension Composite +extension DAMAGE +extension XFIXES -extension MIT-SHM' x11_isolation "${features[@]}"
  test_recording '-extension Composite' x11_without_composite "${features[@]}"
done
