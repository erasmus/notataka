#!/usr/bin/env python3
"""File edits for setup.sh: the Omarchy menu rows and the key binds.

Each command reads one file the user may have edited by hand, changes only
Notataka's own part of it, and writes the result through a temp file. The file
as it was before the first change is kept next to it as `<name>.notataka-bak`.
"""

import json
import os
import re
import sys
import tempfile

BEGIN = "-- notataka-begin"
END = "-- notataka-end"

# "\ue000" in the "Notataka Mark" font is the Notataka logo, in the menu text colour.
MENU_ROWS = [
    ("notataka", '"notataka": {"icon":"\\ue000","iconFont":"Notataka Mark","label":"Notataka"}'),
    (
        "notataka.capture",
        '"notataka.capture": {"icon":"\\ue000","iconFont":"Notataka Mark","label":"Capture",'
        '"action":"notataka capture","aliases":["notataka"]}',
    ),
    (
        "notataka.record",
        '"notataka.record": {"icon":"󰍬","label":"Ramble","action":"notataka ramble",'
        '"when":"command -v voxtype >/dev/null && command -v pw-record >/dev/null"}',
    ),
    ("notataka.library", '"notataka.library": {"icon":"󰂺","label":"Library","action":"notataka"}'),
]

# Rows exactly as earlier installers wrote them are upgraded in place; a row
# the user has edited is left alone.
PREVIOUS_ROWS = {
    "notataka": ['"notataka": {"icon":"󰎞","label":"Notataka"}'],
    "notataka.capture": [
        '"notataka.capture": {"icon":"󰎞","label":"Capture","action":"notataka capture","aliases":["notataka"]}'
    ],
    "notataka.record": [
        '"notataka.record": {"icon":"󰍬","label":"Record","action":"notataka ramble",'
        '"when":"command -v voxtype >/dev/null && command -v pw-record >/dev/null"}',
        '"notataka.record": {"icon":"󰍬","label":"Record","action":"notataka capture --record",'
        '"when":"command -v voxtype >/dev/null && command -v pw-record >/dev/null"}'
    ],
}


class Entry:
    """One `"key": value` of the top-level object, by position in the text."""

    def __init__(self, key, start):
        self.key = key
        self.start = start  # index of the key's opening quote
        self.end = start  # one past the value's last character
        self.comma = None  # index of the comma after it, if any


def scan_jsonc(text):
    """Walks a JSONC object, skipping comments and strings.

    Returns (entries, last, close): the top-level entries, the index of the
    last character that is neither white space nor comment before the closing
    brace, and the index of that brace.
    """
    entries = []
    current = None
    depth = 0
    last = None
    want_key = False
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            i = n if j < 0 else j
            continue
        if text.startswith("/*", i):
            j = text.find("*/", i + 2)
            i = n if j < 0 else j + 2
            continue
        if c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            if j >= n:
                raise ValueError("a string is not closed")
            if depth == 1 and want_key:
                current = Entry(json.loads(text[i : j + 1]), i)
                entries.append(current)
                want_key = False
            last = j
            if current:
                current.end = j + 1
            i = j + 1
            continue
        if c in "{[":
            depth += 1
            if depth == 1:
                want_key = True
            last = i
        elif c in "}]":
            depth -= 1
            if depth == 0:
                return entries, last, i
            last = i
        elif c == "," and depth == 1:
            if current:
                current.comma = i
            current = None
            want_key = True
            last = i
        elif not c.isspace():
            last = i
        if current and last == i and c != ",":
            current.end = i + 1
        i += 1
    raise ValueError("no closing brace")


def menu_install(text):
    if not text.strip():
        text = "{\n}\n"
    entries, _, _ = scan_jsonc(text)
    wanted = dict(MENU_ROWS)
    for entry in reversed(entries):
        if text[entry.start : entry.end] in PREVIOUS_ROWS.get(entry.key, []):
            text = text[: entry.start] + wanted[entry.key] + text[entry.end :]
    entries, last, close = scan_jsonc(text)
    have = {entry.key for entry in entries}
    missing = [row for key, row in MENU_ROWS if key not in have]
    if not missing:
        return text
    head = text[:close].rstrip()
    if text[last] not in "{,":
        # Right after the last value, so it cannot land inside a comment.
        head = head[: last + 1] + "," + head[last + 1 :]
    return head + "\n  " + ",\n  ".join(missing) + "\n" + text[close:]


def menu_remove(text):
    entries, _, _ = scan_jsonc(text)
    for entry in reversed(entries):
        if entry.key != "notataka" and not entry.key.startswith("notataka."):
            continue
        start = entry.start
        end = entry.end if entry.comma is None else entry.comma + 1
        line_start = text.rfind("\n", 0, start) + 1
        line_end = text.find("\n", end)
        line_end = len(text) if line_end < 0 else line_end
        if not text[line_start:start].strip() and not text[end:line_end].strip():
            start, end = line_start, min(line_end + 1, len(text))
        text = text[:start] + text[end:]
    # The last row may have been removed: the one before it must not end in a comma.
    _, last, _ = scan_jsonc(text)
    if text[last] == ",":
        text = text[:last] + text[last + 1 :]
    return text


def chord_set(chord):
    """`SUPER + SHIFT + N` and `SUPER SHIFT + N` are the same chord."""
    return frozenset(part.upper() for part in re.split(r"[+\s]+", chord) if part)


def parse_snippet(snippet):
    """The binds of packaging/hypr/bindings.lua: (chord, description, lua)."""
    binds = []
    for chunk in re.split(r"(?m)^(?=o\.bind\()", snippet):
        match = re.match(r'o\.bind\("([^"]+)",\s*"([^"]+)"', chunk)
        if match:
            binds.append((match.group(1), match.group(2), chunk.rstrip("\n") + "\n"))
    return binds


def parse_taken(listing):
    """`omarchy menu keybindings --print` lines, without Notataka's own binds."""
    taken = {}
    for line in listing.splitlines():
        chord, arrow, what = line.partition("→")
        what = what.strip()
        if not arrow or what.startswith("Notataka "):
            continue
        taken[chord_set(chord)] = what
    return taken


STRAY_BIND = re.compile(r'(?m)^o\.bind\("[^"]+", "Notataka [^"]*", \{ launch = "notataka[^}\n]*\}\)[ \t]*\n?')


def strip_binds(text):
    """Removes Notataka's block and the single binds older installers appended.

    Returns (text, position): where the block was, or None.
    """
    position = None
    begin = text.find(BEGIN)
    end = text.find(END, begin + 1) if begin >= 0 else -1
    if begin >= 0 and end >= 0:
        stop = end + len(END)
        if text[stop : stop + 1] == "\n":
            stop += 1
        text = text[:begin] + text[stop:]
        position = begin
    kept = []
    offset = 0
    for match in STRAY_BIND.finditer(text):
        kept.append(text[offset : match.start()])
        if position is not None and match.start() < position:
            position -= match.end() - match.start()
        offset = match.end()
    kept.append(text[offset:])
    return "".join(kept), position


def binds_install(text, snippet, listing):
    """Returns (text, report): the report has one line for each bind."""
    taken = parse_taken(listing)
    chosen, report = [], []
    for chord, what, lua in parse_snippet(snippet):
        owner = taken.get(chord_set(chord))
        if owner is None:
            chosen.append(lua)
            report.append(f"  {chord}: {what}")
        else:
            report.append(f'  {chord}: not added, it is already bound to "{owner}"')
    text, position = strip_binds(text)
    if not chosen:
        return text, report
    block = BEGIN + "\n" + "".join(chosen) + END + "\n"
    if position is None:
        text = text.rstrip("\n") + "\n\n" + block if text.strip() else block
    else:
        text = text[:position] + block + text[position:]
    return text, report


def binds_remove(text):
    text, position = strip_binds(text)
    if position is not None:
        # The blank line the installer put before the block.
        head = text[:position]
        if head.endswith("\n\n"):
            text = head[:-1] + text[position:]
    return text


def require_remove(text):
    return re.sub(r'(?m)^\n?require\("hypr\.notataka"\)[ \t]*\n?', "", text)


def write_changed(path, old, new, dry_run):
    """Temp file and rename, with the old text kept once as `.notataka-bak`."""
    if new == old:
        return False
    if dry_run:
        print(f"dry-run: would rewrite {path}")
        return True
    real = os.path.realpath(path)  # a symlinked dotfile stays a symlink
    backup = real + ".notataka-bak"
    if os.path.exists(real) and not os.path.exists(backup):
        with open(backup, "w") as out:
            out.write(old)
    directory = os.path.dirname(real) or "."
    handle, tmp = tempfile.mkstemp(dir=directory, prefix=".notataka-install-")
    try:
        with os.fdopen(handle, "w") as out:
            out.write(new)
        if os.path.exists(real):
            os.chmod(tmp, os.stat(real).st_mode & 0o7777)
        else:
            os.chmod(tmp, 0o644)
        os.replace(tmp, real)
    except BaseException:
        if os.path.exists(tmp):
            os.unlink(tmp)
        raise
    return True


def read(path):
    try:
        with open(path) as source:
            return source.read()
    except FileNotFoundError:
        return ""


def config_value(path, section, key):
    """One string from config.toml, whichever quotes it is written in."""
    import tomllib

    try:
        with open(path, "rb") as source:
            data = tomllib.load(source)
    except (OSError, tomllib.TOMLDecodeError):
        return ""
    table = data.get(section, {}) if section else data
    value = table.get(key, "") if isinstance(table, dict) else ""
    return value if isinstance(value, str) else ""


def main(argv):
    args = [arg for arg in argv if arg != "--dry-run"]
    dry_run = len(args) != len(argv)
    if not args:
        sys.exit("usage: notataka_install.py <command> <file> ...")
    command, rest = args[0], args[1:]
    try:
        if command == "menu-install":
            old = read(rest[0])
            write_changed(rest[0], old, menu_install(old), dry_run)
        elif command == "menu-remove":
            old = read(rest[0])
            if old:
                write_changed(rest[0], old, menu_remove(old), dry_run)
        elif command == "binds-install":
            old = read(rest[0])
            new, report = binds_install(old, read(rest[1]), sys.stdin.read())
            write_changed(rest[0], old, new, dry_run)
            print("\n".join(report))
        elif command == "binds-remove":
            old = read(rest[0])
            write_changed(rest[0], old, binds_remove(old), dry_run)
        elif command == "require-remove":
            old = read(rest[0])
            write_changed(rest[0], old, require_remove(old), dry_run)
        elif command == "config":
            print(config_value(rest[0], rest[1], rest[2]))
        else:
            sys.exit(f"notataka_install.py: unknown command {command}")
    except ValueError as err:
        sys.exit(f"notataka: {rest[0]} was left as it is: {err}")


if __name__ == "__main__":
    main(sys.argv[1:])
