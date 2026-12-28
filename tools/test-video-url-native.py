#!/usr/bin/env python3
"""Offline controller regressions; no guest or native-behavior claims."""
import ast
import copy
import hashlib
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "tools/video-url-native.py"
TREE = ast.parse(SOURCE.read_text())


def helpers(namespace, *names):
    functions = [copy.deepcopy(next(node for node in ast.walk(TREE)
                                   if isinstance(node, ast.FunctionDef) and node.name == name))
                 for name in names]
    exec(compile(ast.Module(body=functions, type_ignores=[]), str(SOURCE), "exec"), namespace)


class Openings(unittest.TestCase):
    def test_source_order_selects_video_not_arcade_and_both_dock_reopens(self):
        namespace = {"ROOT": ROOT, "re": re, "hashlib": hashlib}
        helpers(namespace, "digest", "opening_preflight")
        result = namespace["opening_preflight"]()
        self.assertEqual(result["retained_indices"], {"Browser": 2, "Music": 8, "Video": 3})
        self.assertEqual(result["launcher_clicks"],
                         {"Browser": [626, 145], "Music": [748, 263], "Video": [748, 145]})
        self.assertEqual(result["video_dock_click"], [444, 716])
        self.assertEqual(result["dock"][3], "Video")
        dock_calls = [node for node in ast.walk(TREE)
                      if isinstance(node, ast.Call) and ast.unparse(node.func) == "click_at"
                      and len(node.args) == 1
                      and ast.unparse(node.args[0]) == "*openings['video_dock_click']"]
        self.assertEqual(len(dock_calls), 2)

    def check_open(self, actual, expected, new=False):
        class Guest:
            def __init__(self):
                self.waits = []

            def until(self, prefix, timeout):
                self.waits.append((prefix, timeout))
                return actual if prefix == "\n" else ""

        guest = Guest()
        result = {"opening_observations": []}
        namespace = {"guest": guest, "results": result}
        helpers(namespace, "line", "expect_opened")
        try:
            namespace["expect_opened"](expected, new=new)
        finally:
            self.assertEqual(guest.waits, [("applications: opened ", 60), ("\n", 60)])
            self.assertEqual(result["opening_observations"],
                             [{"expected": expected, "actual": "applications: opened " + actual}])

    def test_first_wrong_app_fails_immediately_instead_of_waiting_for_expected_app(self):
        for actual in ("Arcade existing=false\n", "VideoExtra existing=false\n"):
            with self.subTest(actual=actual), self.assertRaises(AssertionError):
                self.check_open(actual, "Video")

    def test_expected_app_and_required_new_instance(self):
        for title in ("Browser", "Music", "Video"):
            with self.subTest(title=title):
                self.check_open(f"{title} existing=false\n", title, new=True)
        self.check_open("Browser existing=true\n", "Browser")
        with self.assertRaises(AssertionError):
            self.check_open("Video existing=true\n", "Video", new=True)


if __name__ == "__main__":
    unittest.main()
