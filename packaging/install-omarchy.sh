#!/bin/bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"

usage() {
  cat <<'USAGE'
usage: install-omarchy.sh [--dry-run] [--uninstall]

  (no option)   build Notataka and set it up for Omarchy; safe to run again
  --dry-run     print every step and change nothing
  --uninstall   remove what the installer added (your notes and config stay)
  -h, --help    show this text
USAGE
}

DRY_RUN=0
MODE=install
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    --uninstall) MODE=uninstall ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      # Anything else used to run a real install.
      echo "install-omarchy.sh: unknown option: $arg" >&2
      usage >&2
      exit 2
      ;;
  esac
done

run() {
  if [[ "$DRY_RUN" == 1 ]]; then
    printf 'dry-run:'; printf ' %q' "$@"; printf '\n'
  else
    "$@"
  fi
}

if [[ "$ROOT" == /usr/share/omarchy* ]]; then
  echo "refusing to install from /usr/share/omarchy" >&2
  exit 1
fi

DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
# Where cargo install puts the binary: its own root if one is set.
CARGO_BIN="${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}/bin"
LOCAL_BIN="$HOME/.local/bin"
DESKTOP_DIR="$DATA_HOME/applications"
ICONS="$DATA_HOME/icons/hicolor"
FONTS="$DATA_HOME/fonts"

# Key binds, window rules, menu, theme hook and Inbox watcher: the same script
# `notataka setup` runs for people who installed the package.
setup() {
  if [[ "$DRY_RUN" == 1 ]]; then
    set -- "$@" --dry-run
  fi
  NOTATAKA_FROM_CLONE=1 NOTATAKA_BIN="$LOCAL_BIN/notataka" "$ROOT/packaging/setup.sh" "$@"
}

uninstall() {
  setup --remove

  echo "Removing the desktop file, icons and font"
  run rm -f "$DESKTOP_DIR/io.github.erasmus.notataka.desktop"
  for src in "$ROOT"/packaging/icons/hicolor/*/apps/*; do
    run rm -f "$ICONS/${src#"$ROOT/packaging/icons/hicolor/"}"
  done
  if [[ -f "$ICONS/icon-theme.cache" ]] && command -v gtk-update-icon-cache >/dev/null; then
    run gtk-update-icon-cache -f -t "$ICONS"
  fi
  run rm -f "$FONTS/NotatakaMark.ttf"
  if command -v fc-cache >/dev/null && [[ -d "$FONTS" ]]; then
    run fc-cache "$FONTS"
  fi

  echo "Removing the notataka binary"
  if [[ -L "$LOCAL_BIN/notataka" && "$(readlink "$LOCAL_BIN/notataka")" == "$CARGO_BIN/notataka" ]]; then
    run rm -f "$LOCAL_BIN/notataka"
  fi
  if [[ -e "$CARGO_BIN/notataka" ]]; then
    run cargo uninstall notataka || echo "notataka: cargo uninstall failed; remove $CARGO_BIN/notataka by hand" >&2
  fi

  echo "Notataka is uninstalled."
}

if [[ "$MODE" == uninstall ]]; then
  uninstall
  exit 0
fi

echo "Installing notataka binary"
if [[ "$DRY_RUN" == 1 ]]; then
  echo "dry-run: cargo install --locked --path $ROOT/crates/notataka --target-dir $ROOT/target"
else
  # A persistent target dir keeps the release cache, so a reinstall only rebuilds what changed.
  cargo install --locked --path "$ROOT/crates/notataka" --target-dir "$ROOT/target"
  if [[ ! -x "$CARGO_BIN/notataka" ]]; then
    echo "notataka: cargo did not install to $CARGO_BIN; set CARGO_INSTALL_ROOT to where it installs and run again" >&2
    exit 1
  fi
  # The key binds, the menu and the Inbox unit start ~/.local/bin/notataka.
  mkdir -p "$LOCAL_BIN"
  if [[ "$CARGO_BIN/notataka" != "$LOCAL_BIN/notataka" ]]; then
    ln -sfn "$CARGO_BIN/notataka" "$LOCAL_BIN/notataka"
  fi
fi

run mkdir -p "$DESKTOP_DIR"
run install -m 644 "$ROOT/packaging/io.github.erasmus.notataka.desktop" "$DESKTOP_DIR/io.github.erasmus.notataka.desktop"

echo "Installing the Notataka icon"
for src in "$ROOT"/packaging/icons/hicolor/*/apps/*; do
  rel="${src#"$ROOT/packaging/icons/hicolor/"}"
  run install -D -m 644 "$src" "$ICONS/$rel"
done
# Refresh an existing cache so it does not hide the new icon. Without one,
# GTK scans the directory directly; creating a cache here could later go
# stale for other apps, so none is made.
if [[ -f "$ICONS/icon-theme.cache" ]] && command -v gtk-update-icon-cache >/dev/null; then
  run gtk-update-icon-cache -f -t "$ICONS"
fi

# The Omarchy menu draws row icons as text, so the logo ships as a one-glyph
# font (U+E000, family "Notataka Mark"), drawn in the menu's own text colour. Built by packaging/fonts/build-notataka-mark.py.
echo "Installing the Notataka Mark font (the logo in the Omarchy menu)"
run install -D -m 644 "$ROOT/packaging/fonts/NotatakaMark.ttf" "$FONTS/NotatakaMark.ttf"
if command -v fc-cache >/dev/null; then
  run fc-cache "$FONTS"
fi

setup
echo "To remove everything again: $0 --uninstall"
