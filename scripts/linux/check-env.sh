#!/usr/bin/env bash
# Report whether this Linux box can build/run the Tauri mainline.
# Safe to run without installing anything.
set -euo pipefail

ok() { printf '  [OK]  %s\n' "$*"; }
miss() { printf '  [!!]  %s\n' "$*"; }
info() { printf '  [--]  %s\n' "$*"; }

echo "Application Snapshot — Linux environment check"
echo "=============================================="

echo "Display"
info "DISPLAY=${DISPLAY:-<unset>}"
info "WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-<unset>}"
info "XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-<unset>}"
# Same rule as the app (src-tauri/src/os/linux/session.rs): WAYLAND_DISPLAY or XDG_SESSION_TYPE=wayland means
# Wayland, whatever $DISPLAY says; a variable set to an empty string counts as unset
session_type="${XDG_SESSION_TYPE:-}"
if [[ -n "${WAYLAND_DISPLAY:-}" || "${session_type,,}" == wayland ]]; then
  info "Wayland session — recording uses portal ScreenCast (needs xdg-desktop-portal + PipeWire); no scrolling capture"
  if [[ -n "${DISPLAY:-}" ]]; then
    info "XWayland present — without the portal, only X11 windows can be recorded via XComposite"
  fi
elif [[ -n "${DISPLAY:-}" ]]; then ok "X11 session (XComposite window recording, scrolling capture)"
else miss "No DISPLAY / WAYLAND_DISPLAY"
fi

if [[ -n "${DISPLAY:-}" ]]; then
  if extensions="$(xdpyinfo -queryExtensions 2>/dev/null)"; then
    for extension in Composite DAMAGE XFIXES; do
      if grep -Eq "^[[:space:]]+$extension[[:space:]]" <<<"$extensions"; then
        ok "$extension"
      else
        miss "$extension unavailable (needed for X11 window recording)"
      fi
    done
  else
    info "Could not query X11 extensions with xdpyinfo (window recording needs Composite, DAMAGE and XFIXES)"
  fi
fi

echo "Build tools"
command -v rustc >/dev/null && ok "rustc $(rustc --version | awk '{print $2}')" || miss "rustc missing (rustup.rs)"
command -v cargo >/dev/null && ok "cargo" || miss "cargo missing"
if command -v node >/dev/null; then
  node_version="$(node -v)"
  node_major="${node_version#v}"
  node_major="${node_major%%.*}"
  if (( node_major >= 22 )); then
    ok "node $node_version"
  else
    miss "node $node_version — need Node.js 22+ (npm test fails on 20: jsdom's undici needs 22; the build alone works on 20.19+)"
  fi
else
  miss "node missing (Node.js 22+)"
fi
command -v npm >/dev/null && ok "npm $(npm -v)" || miss "npm missing"
command -v pkg-config >/dev/null && ok "pkg-config" || miss "pkg-config missing"
if command -v pkg-config >/dev/null && pkg-config --exists webkit2gtk-4.1; then
  ok "webkit2gtk-4.1"
else
  miss "webkit2gtk-4.1 (scripts/linux/install-deps.sh)"
fi

echo "Optional runtime"
command -v ffmpeg >/dev/null && ok "ffmpeg (recording)" || miss "ffmpeg (recording disabled until installed)"
command -v pactl >/dev/null && ok "pactl (system audio / microphone recording)" || miss "pactl (optional: recording audio; package pulseaudio-utils)"
command -v xdotool >/dev/null && ok "xdotool (restore minimized windows, scrolling capture)" || miss "xdotool (optional)"
command -v xclip >/dev/null && ok "xclip (X11 clipboard history privacy markers)" || miss "xclip (clipboard history disabled on X11 until installed)"
if command -v tesseract >/dev/null; then
  ocr_langs="$(OMP_THREAD_LIMIT=1 tesseract --list-langs 2>/dev/null | grep -E '^(chi_sim|chi_tra|eng)$' | paste -sd+ - || true)"
  if [[ -n "$ocr_langs" ]]; then
    ok "tesseract ($ocr_langs — local image OCR)"
  else
    miss "tesseract found, but missing eng / chi_sim / chi_tra language packs (OCR disabled until installed)"
  fi
else
  info "tesseract optional (local image OCR; install tesseract-ocr + eng/chi_sim/chi_tra language packs)"
fi
command -v rsvg-convert >/dev/null && ok "rsvg-convert (SVG app icons)" || info "rsvg-convert optional"

echo "Session services"
if dbus-send --session --dest=org.freedesktop.DBus --type=method_call --print-reply /org/freedesktop/DBus org.freedesktop.DBus.ListNames >/dev/null 2>&1; then
  ok "session D-Bus reachable"
else
  miss "session D-Bus weak/unavailable — tray / notifications / portal may fail; app should still start"
fi
if gdbus introspect --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop 2>/dev/null | grep -q ScreenCast; then
  ok "xdg-desktop-portal ScreenCast interface present"
else
  info "ScreenCast portal not visible here (install xdg-desktop-portal + desktop backend for pure Wayland recording)"
fi
if pgrep -x pipewire >/dev/null 2>&1 || pgrep -x pipewire-pulse >/dev/null 2>&1; then
  ok "PipeWire process seen"
else
  info "PipeWire not running in this environment (needed for portal recording)"
fi

echo ""
echo "Run from the repo root: npm install && npm run tauri dev"
