import json
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import lua_conversion_conformance as conformance


class WindowsStdoutComparisonTests(unittest.TestCase):
    def compare(self, on_load, ahead_of_time):
        case = conformance.Case("windows-stdout", "lua51", 'print("answer")')
        emitted = json.dumps(
            {
                "luau": 'print("answer")\n',
                "source_map": {
                    "path": "input.lua",
                    "generated_start": 1,
                    "generated_end": 2,
                    "original_start": 1,
                },
            }
        ).encode()
        results = [
            CompletedProcess(["stock"], 0, b"answer\r\n", b""),
            CompletedProcess(["enabled"], 0, on_load, b""),
            CompletedProcess(["enabled", "convert"], 0, emitted, b""),
            CompletedProcess(["disabled"], 0, ahead_of_time, b""),
        ]
        with (
            TemporaryDirectory() as temporary,
            patch.object(conformance.os, "linesep", "\r\n"),
            patch.object(conformance, "invoke", side_effect=results),
        ):
            return conformance.check_case(case, Path(temporary), "stock", "enabled", "disabled")

    def test_stock_crlf_matches_fino_lf(self):
        self.assertEqual(self.compare(b"answer\n", b"answer\n"), "matches stock Lua")

    def test_extra_cr_in_on_load_output_fails(self):
        with self.assertRaisesRegex(ValueError, "windows-stdout on-load:"):
            self.compare(b"answer\r\n", b"answer\n")

    def test_extra_cr_in_ahead_of_time_output_fails(self):
        with self.assertRaisesRegex(ValueError, "windows-stdout ahead-of-time:"):
            self.compare(b"answer\n", b"answer\r\n")
