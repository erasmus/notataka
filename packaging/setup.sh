#!/bin/bash
# Sets Notataka up in the user's Omarchy: key binds, window rules, menu rows,
# the theme hook and the Inbox watcher. `notataka setup` runs the installed
# copy of this file; install-omarchy.sh runs it from a clone.
set -euo pipefail

HERE="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
PLUGIN_URL="https://github.com/erasmus/notataka-omarchy.git"

usage() {
  cat <<'USAGE'
usage: notataka setup [--dry-run] [--remove]

  (no option)   add Notataka to your Omarchy desktop; safe to run again
  --dry-run     print every step and change nothing
  --remove      take out what setup added (your notes and config stay)
  -h, --help    show this text
USAGE
}

DRY_RUN=0
MODE=install
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=1 ;;
    --remove) MODE=remove ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      echo "notataka setup: unknown option: $arg" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ "$EUID" == 0 ]]; then
  echo "notataka setup changes your own settings; run it as yourself, not as root." >&2
  exit 1
fi

run() {
  if [[ "$DRY_RUN" == 1 ]]; then
    printf 'dry-run:'; printf ' %q' "$@"; printf '\n'
  else
    "$@"
  fi
}

# Edits of files the user may have changed by hand: notataka_install.py.
helper() {
  if [[ "$DRY_RUN" == 1 ]]; then
    python3 -B "$HERE/notataka_install.py" --dry-run "$@"
  else
    python3 -B "$HERE/notataka_install.py" "$@"
  fi
}

CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
# The binary the Inbox watcher starts. `notataka setup` passes its own path.
BIN="${NOTATAKA_BIN:-$(command -v notataka || echo /usr/bin/notataka)}"
HYPR="$HOME/.config/hypr"
HYPRLAND="$HYPR/hyprland.lua"
BINDINGS="$HYPR/bindings.lua"
PLUGIN_DIR="$CONFIG_HOME/omarchy/plugins/notataka.notes"
HOOK="$HERE/hooks/theme-set-notataka"
# Where `omarchy hook install` puts it.
THEME_HOOK="$HOME/.config/omarchy/hooks/theme-set.d/theme-set-notataka"
MENU_JSONC="$CONFIG_HOME/omarchy/extensions/omarchy-menu.jsonc"
UNIT_DIR="$CONFIG_HOME/systemd/user"
CONFIG="$CONFIG_HOME/notataka/config.toml"

# Not fatal: from a TTY or over SSH there is no Hyprland to talk to, and the
# files are in place for the next session either way.
reload_hyprland() {
  if [[ "$DRY_RUN" == 1 ]] || ! command -v hyprctl >/dev/null 2>&1; then
    return 0
  fi
  if ! hyprctl reload >/dev/null 2>&1; then
    echo "Hyprland is not running here; the changes apply the next time it starts or reloads."
    return 0
  fi
  local errors
  errors="$(hyprctl configerrors 2>/dev/null || true)"
  if echo "$errors" | grep -qE 'notataka\.lua|Notataka'; then
    echo "Hyprland reported Notataka config errors:" >&2
    echo "$errors" >&2
    return 1
  fi
}

remove() {
  echo "Removing the Inbox watcher"
  if systemctl --user show-environment >/dev/null 2>&1; then
    run systemctl --user disable --now notataka-inbox.path 2>/dev/null || true
  fi
  run rm -f "$UNIT_DIR/notataka-inbox.path" "$UNIT_DIR/notataka-inbox.service"
  if systemctl --user show-environment >/dev/null 2>&1; then
    run systemctl --user daemon-reload || true
  fi

  echo "Removing the Notataka rows from the Omarchy menu"
  if [[ -f "$MENU_JSONC" ]]; then
    helper menu-remove "$MENU_JSONC"
  fi

  echo "Removing the theme hook"
  run rm -f "$THEME_HOOK"

  echo "Removing the key binds and window rules"
  if [[ -f "$BINDINGS" ]]; then
    helper binds-remove "$BINDINGS"
  fi
  if [[ -f "$HYPRLAND" ]]; then
    # Before notataka.lua goes: a require of a missing file is a config error.
    helper require-remove "$HYPRLAND"
  fi
  run rm -f "$HYPR/notataka.lua"
  reload_hyprland || true

  echo "Notataka is out of your Omarchy settings. Kept: your notes, $CONFIG_HOME/notataka and the .notataka-bak copies next to the files that were edited."
  if [[ -e "$PLUGIN_DIR" ]]; then
    echo "The bar plugin is separate. To remove it: omarchy plugin remove notataka.notes"
  fi
}

if [[ "$MODE" == remove ]]; then
  remove
  exit 0
fi

SUMMARY=()

run mkdir -p "$HYPR"
run install -m 644 "$HERE/hypr/windows.lua" "$HYPR/notataka.lua"

if [[ -f "$HYPRLAND" ]] && ! grep -q 'require("hypr.notataka")' "$HYPRLAND"; then
  if [[ "$DRY_RUN" == 1 ]]; then
    echo 'dry-run: append require("hypr.notataka") to hyprland.lua'
  else
    printf '\nrequire("hypr.notataka")\n' >> "$HYPRLAND"
  fi
fi

# The block between -- notataka-begin and -- notataka-end is written again on every
# run, so a changed bind reaches an existing install. Each chord is added only
# if nothing else has it; Notataka's own binds do not count as taken.
if command -v omarchy >/dev/null 2>&1 && [[ -f "$BINDINGS" ]]; then
  echo "Key binds:"
  BIND_REPORT="$(omarchy menu keybindings --print 2>/dev/null \
    | helper binds-install "$BINDINGS" "$HERE/hypr/bindings.lua")"
  echo "$BIND_REPORT"
  SUMMARY+=("Key binds:" "$(grep -v '^dry-run:' <<<"$BIND_REPORT" || true)")
else
  SUMMARY+=("Key binds: none added ($BINDINGS or the omarchy command is missing).")
fi

if command -v omarchy >/dev/null 2>&1; then
  run omarchy hook install theme-set "$HOOK"
fi

# Parsed, not spliced: comments and hand-made rows in the file are kept, the
# write goes through a temp file, and the first change leaves a .notataka-bak.
run mkdir -p "$(dirname "$MENU_JSONC")"
if helper menu-install "$MENU_JSONC"; then
  SUMMARY+=("Omarchy menu: a Notataka submenu (Capture, Ramble, Library).")
else
  SUMMARY+=("Omarchy menu: not changed, see the message above.")
fi

ENDPOINT="http://127.0.0.1:11434/v1"
MODEL=""
PROVIDER=""
CLI=""
KEY=""
if [[ -f "$CONFIG" ]]; then
  # Through a TOML parser: single-quoted values and comments are read right.
  MODEL="$(helper config "$CONFIG" ai model)"
  EP="$(helper config "$CONFIG" ai endpoint)"
  PROVIDER="$(helper config "$CONFIG" ai provider)"
  CLI="$(helper config "$CONFIG" ai cli)"
  KEY="$(helper config "$CONFIG" ai api_key)"
  [[ -n "$EP" ]] && ENDPOINT="$EP"
fi
if [[ "$PROVIDER" == "cli" ]]; then
  if command -v "$CLI" >/dev/null 2>&1; then
    echo "Cleanup provider: $CLI ($CLI on PATH)"
  else
    echo "Cleanup provider: $CLI is not installed; run it once to log in or set [ai] provider in $CONFIG" >&2
  fi
elif [[ -n "$PROVIDER" && "$PROVIDER" != "ollama" && "$PROVIDER" != "custom" ]]; then
  if [[ -n "$KEY" ]]; then
    echo "Cleanup provider: $PROVIDER (API key set)"
  else
    echo "Cleanup provider: $PROVIDER (no api_key in $CONFIG)" >&2
  fi
elif [[ -n "$MODEL" ]]; then
  echo "Cleanup model: $MODEL (from $CONFIG)"
elif command -v curl >/dev/null 2>&1; then
  PICK="$(curl -s -m 3 "$ENDPOINT/models" | python3 -c 'import json,sys
try:
    ids=[m["id"] for m in json.load(sys.stdin)["data"]]
except Exception:
    ids=[]
ok=[i for i in ids if "coder" not in i.lower() and "embed" not in i.lower()]
print(ok[0] if ok else "")' 2>/dev/null || true)"
  if [[ -n "$PICK" ]]; then
    echo "Cleanup model: $PICK (first usable model at $ENDPOINT; set [ai] model in $CONFIG to override)"
  else
    echo "No cleanup model found at $ENDPOINT. Run: ollama pull qwen3:8b  (or set [ai] model in $CONFIG)" >&2
  fi
fi

# The binary says where the vault and the Inbox are, with the same rules the
# app uses. A dry run asks nothing of it: an older one would open a window for
# a word it does not know.
INBOX=""
if [[ "$DRY_RUN" == 0 ]] && PATHS="$("$BIN" paths 2>/dev/null)"; then
  INBOX="$(awk -F'\t' '$1 == "inbox" { print $2 }' <<<"$PATHS")"
fi
if [[ -z "$INBOX" ]]; then
  VAULT="$HOME/Notes"
  INBOX_NAME="Inbox"
  if [[ -f "$CONFIG" ]]; then
    V="$(helper config "$CONFIG" "" vault)"
    [[ -n "$V" ]] && VAULT="${V/#\~/$HOME}"
    D="$(helper config "$CONFIG" inbox dir)"
    [[ -n "$D" ]] && INBOX_NAME="$D"
  fi
  INBOX="$VAULT/$INBOX_NAME"
fi
if systemctl --user show-environment >/dev/null 2>&1; then
  if [[ "$DRY_RUN" == 1 ]]; then
    echo "dry-run: install notataka-inbox.path watching $INBOX and enable it"
  else
    mkdir -p "$UNIT_DIR" "$INBOX"
    UNIT_INBOX="${INBOX//%/%%}"   # systemd unit files read % as a specifier
    UNIT="$(<"$HERE/systemd/notataka-inbox.path")"
    printf '%s\n' "${UNIT//@INBOX@/"$UNIT_INBOX"}" > "$UNIT_DIR/notataka-inbox.path"
    UNIT="$(<"$HERE/systemd/notataka-inbox.service")"
    printf '%s\n' "${UNIT//@BIN@/"${BIN//%/%%}"}" > "$UNIT_DIR/notataka-inbox.service"
    systemctl --user daemon-reload
    systemctl --user enable notataka-inbox.path
    systemctl --user restart notataka-inbox.path   # picks up a changed vault on a rerun
    echo "Inbox watcher: notataka-inbox.path watches $INBOX (systemctl --user disable --now notataka-inbox.path to stop)"
  fi
else
  echo "Inbox watcher: systemctl --user is not available; files in $INBOX import when the library gains focus or on notataka inbox"
fi

# The bar plugin has its own repository, so Omarchy can update it.
if [[ -e "$PLUGIN_DIR" ]]; then
  SUMMARY+=("Bar: the Notataka plugin is installed.")
else
  SUMMARY+=("Bar: to add the Notataka icon, run: omarchy plugin add $PLUGIN_URL --enable")
fi

# Last, so nothing after it is skipped when Hyprland is not running here.
reload_hyprland

echo
echo "Notataka is set up."
printf '%s\n' "${SUMMARY[@]}"
# install-omarchy.sh has its own way out, and says so.
if [[ -z "${NOTATAKA_FROM_CLONE:-}" ]]; then
  echo "To take it out again: notataka setup --remove"
fi
