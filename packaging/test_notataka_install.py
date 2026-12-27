"""Run with: python3 -m unittest discover -s packaging -p 'test_*.py'"""

import json
import os
import pathlib
import tempfile
import unittest

import notataka_install as ni

HERE = os.path.dirname(os.path.abspath(__file__))
SNIPPET = pathlib.Path(HERE, "hypr", "bindings.lua").read_text()


def parse_jsonc(text):
    """What the menu reads: comments stripped, then strict JSON."""
    out, i = [], 0
    while i < len(text):
        if text[i] == '"':
            j = i + 1
            while text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            out.append(text[i : j + 1])
            i = j + 1
        elif text.startswith("//", i):
            j = text.find("\n", i)
            i = len(text) if j < 0 else j
        elif text.startswith("/*", i):
            i = text.find("*/", i + 2) + 2
        else:
            out.append(text[i])
            i += 1
    return json.loads("".join(out))


NOTATAKA_KEYS = ["notataka", "notataka.capture", "notataka.record", "notataka.library"]


class Menu(unittest.TestCase):
    def test_empty_and_missing_files_get_the_four_rows(self):
        for start in ["", "{\n}\n", "{}"]:
            data = parse_jsonc(ni.menu_install(start))
            self.assertEqual(list(data), NOTATAKA_KEYS)

    def test_a_comment_after_the_last_row_does_not_swallow_the_comma(self):
        # This used to produce `{"label":"X"} // my row,`.
        text = '{\n  "x": {"label":"X"} // my row\n}\n'
        merged = ni.menu_install(text)
        data = parse_jsonc(merged)
        self.assertEqual(list(data), ["x"] + NOTATAKA_KEYS)
        self.assertIn("// my row", merged)

    def test_a_commented_out_row_does_not_count_as_present(self):
        # `// "notataka": …` used to stop the parent row being added.
        text = '{\n  // "notataka": {"label":"old"},\n  "x": {"label":"X"}\n}\n'
        data = parse_jsonc(ni.menu_install(text))
        self.assertEqual(list(data), ["x"] + NOTATAKA_KEYS)

    def test_a_trailing_comma_and_a_block_comment_are_fine(self):
        text = '{\n  "x": {"a":[1,2,{"b":"}"}]}, /* note } */\n}\n'
        data = parse_jsonc(ni.menu_install(text))
        self.assertEqual(list(data), ["x"] + NOTATAKA_KEYS)

    def test_install_twice_changes_nothing(self):
        once = ni.menu_install('{\n  "x": {"label":"X"}\n}\n')
        self.assertEqual(ni.menu_install(once), once)

    def test_rows_of_older_installers_are_upgraded_and_edited_ones_kept(self):
        text = (
            '{\n  "notataka": {"icon":"󰎞","label":"Notataka"},\n'
            '  "notataka.capture": {"icon":"X","label":"Mine","action":"notataka capture"}\n}\n'
        )
        data = parse_jsonc(ni.menu_install(text))
        self.assertEqual(data["notataka"]["iconFont"], "Notataka Mark")
        self.assertEqual(data["notataka.capture"]["label"], "Mine")

    def test_every_earlier_row_becomes_the_current_one(self):
        # "Record" became "Ramble"; the installed row must follow.
        for key, rows in ni.PREVIOUS_ROWS.items():
            for row in rows:
                merged = ni.menu_install("{\n  " + row + "\n}\n")
                self.assertIn(dict(ni.MENU_ROWS)[key], merged)
                self.assertNotIn(row, merged)
        data = parse_jsonc(ni.menu_install(""))
        self.assertEqual(data["notataka.record"]["label"], "Ramble")

    def test_remove_takes_only_the_notataka_rows(self):
        text = (
            "{\n  // mine\n"
            '  "a": {"label":"A"},\n'
            '  "notable": {"label":"keep"}\n}\n'
        )
        installed = ni.menu_install(text)
        self.assertEqual(ni.menu_remove(installed), text)

    def test_remove_from_the_middle_keeps_the_file_valid(self):
        text = ni.menu_install("{\n}\n")[:-2] + ',\n  "z": {"label":"Z"}\n}\n'
        self.assertEqual(list(parse_jsonc(text)), NOTATAKA_KEYS + ["z"])
        self.assertEqual(list(parse_jsonc(ni.menu_remove(text))), ["z"])

    def test_remove_everything_leaves_an_empty_object(self):
        self.assertEqual(parse_jsonc(ni.menu_remove(ni.menu_install("{\n}\n"))), {})

    def test_a_broken_file_is_refused(self):
        with self.assertRaises(ValueError):
            ni.menu_install('{\n  "x": {"label":"X"}\n')


LISTING = """\
SUPER + K                           → Keybindings
SUPER ALT + N                       → Notataka capture: toggle tiled/floating
SUPER + N                           → Notataka capture
SUPER + R                           → Notataka ramble
SUPER SHIFT ALT + N                 → Notataka library
"""


class Binds(unittest.TestCase):
    def test_the_snippet_has_four_binds(self):
        chords = [chord for chord, _, _ in ni.parse_snippet(SNIPPET)]
        self.assertEqual(
            chords,
            ["SUPER + N", "SUPER + R", "SUPER + SHIFT + ALT + N", "SUPER + ALT + N"],
        )

    def test_a_fresh_install_adds_all_binds_in_one_block(self):
        text, report = ni.binds_install('o.bind("SUPER + K", "Keys", {})\n', SNIPPET, "")
        self.assertEqual(text.count(ni.BEGIN), 1)
        self.assertIn(ni.BEGIN + "\n" + SNIPPET.rstrip("\n") + "\n" + ni.END, text)
        self.assertEqual(len(report), 4)

    def test_a_rerun_replaces_the_block_where_it_was(self):
        # An old focus pattern inside the block is brought up to date.
        old_block = SNIPPET.replace('focus = "^Notataka$"', 'focus = "^io.github.erasmus.notataka$"')
        text = "-- top\n\n" + ni.BEGIN + "\n" + old_block + ni.END + "\n-- bottom\n"
        new, report = ni.binds_install(text, SNIPPET, LISTING)
        self.assertNotIn("^io.github.erasmus.notataka$", new)
        self.assertEqual(new, "-- top\n\n" + ni.BEGIN + "\n" + SNIPPET + ni.END + "\n-- bottom\n")
        # Notataka's own binds in the listing do not count as taken.
        self.assertFalse(any("not added" in line for line in report))
        self.assertEqual(ni.binds_install(new, SNIPPET, LISTING)[0], new)

    def test_each_chord_is_checked_on_its_own(self):
        # A taken SUPER + N used to drop the Library and toggle binds too.
        listing = "SUPER + N                 → New window\nSUPER ALT + N   → Mine\n"
        text, report = ni.binds_install("", SNIPPET, listing)
        self.assertNotIn('o.bind("SUPER + N"', text)
        self.assertNotIn('o.bind("SUPER + ALT + N"', text)
        self.assertIn('o.bind("SUPER + R"', text)
        self.assertIn('o.bind("SUPER + SHIFT + ALT + N"', text)
        self.assertIn('  SUPER + N: not added, it is already bound to "New window"', report)

    def test_a_ramble_bind_appended_outside_the_block_is_folded_in(self):
        stray = 'o.bind("SUPER + R", "Notataka ramble", { launch = "notataka ramble" })\n'
        text = ni.BEGIN + "\nold\n" + ni.END + "\n\n" + stray
        new, _ = ni.binds_install(text, SNIPPET, "")
        self.assertEqual(new.count('"Notataka ramble"'), 1)

    def test_remove_gives_back_the_file_as_it_was(self):
        before = 'o.bind("SUPER + K", "Keys", {})\n'
        installed, _ = ni.binds_install(before, SNIPPET, "")
        self.assertEqual(ni.binds_remove(installed), before)

    def test_all_taken_leaves_no_block(self):
        listing = "\n".join(
            f"{chord} → Mine" for chord, _, _ in ni.parse_snippet(SNIPPET)
        )
        text, _ = ni.binds_install("-- mine\n", SNIPPET, listing)
        self.assertEqual(text, "-- mine\n")


class Files(unittest.TestCase):
    def test_require_line_is_removed(self):
        text = 'require("a")\n\nrequire("hypr.notataka")\n'
        self.assertEqual(ni.require_remove(text), 'require("a")\n')

    def test_a_write_keeps_one_backup_and_a_symlink(self):
        with tempfile.TemporaryDirectory() as tmp:
            real = os.path.join(tmp, "real.jsonc")
            link = os.path.join(tmp, "link.jsonc")
            pathlib.Path(real).write_text("{\n}\n")
            os.symlink(real, link)
            self.assertTrue(ni.write_changed(link, "{\n}\n", "one", False))
            self.assertTrue(ni.write_changed(link, "one", "two", False))
            self.assertTrue(os.path.islink(link))
            self.assertEqual(pathlib.Path(real).read_text(), "two")
            self.assertEqual(pathlib.Path(real + ".notataka-bak").read_text(), "{\n}\n")
            self.assertFalse(ni.write_changed(link, "two", "two", False))
            leftovers = [n for n in os.listdir(tmp) if n.startswith(".notataka-install-")]
            self.assertEqual(leftovers, [])

    def test_config_values_in_either_quote_style(self):
        # `vault = '/data/notes'` was not seen by the sed pattern.
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "config.toml")
            pathlib.Path(path).write_text("vault = '/data/notes'\n[ai]\nmodel = \"m\" # c\n")
            self.assertEqual(ni.config_value(path, "", "vault"), "/data/notes")
            self.assertEqual(ni.config_value(path, "ai", "model"), "m")
            self.assertEqual(ni.config_value(path, "ai", "missing"), "")
            self.assertEqual(ni.config_value(path + "x", "", "vault"), "")


if __name__ == "__main__":
    unittest.main()
