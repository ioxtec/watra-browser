"""Check the recovery launcher without starting AppKit or sending input events."""

from contextlib import closing, redirect_stderr
from http.client import HTTPConnection
from io import BytesIO, StringIO
from pathlib import Path
import runpy
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch
from urllib.parse import urlsplit


fixture = runpy.run_path(str(Path(__file__).with_name("smoke-session-recovery.py")))


class SessionFixtureTests(unittest.TestCase):
    def test_split_account_reports_require_distinct_panes_and_matching_storage(self):
        process = Mock()
        process.poll.return_value = None
        with fixture["serve_fixture"](storage="account") as (url, state):
            state["identify_panes"] = True

            def report(pane, cookie="work", body="work|work|work|work"):
                with closing(HTTPConnection("127.0.0.1", urlsplit(url).port, timeout=3)) as client:
                    client.request("POST", "/report", body, {
                        "Cookie": "account=" + cookie, "X-Fixture-Pane": pane,
                    })
                    self.assertEqual(client.getresponse().status, 204)

            check = fixture["check_account_reports"]
            report("right")
            report("left")
            check(state, process, "work", ["left", "right"])
            report("left")
            report("left")
            with self.assertRaises(RuntimeError):
                check(state, process, "work", ["left", "right"])
            report("left", cookie="personal")
            with self.assertRaises(RuntimeError):
                check(state, process, "work", ["left"])
            report("left", body="work|work|personal|work")
            with self.assertRaises(RuntimeError):
                check(state, process, "work", ["left"])

    def test_older_bundle_is_rejected_before_launch(self):
        with TemporaryDirectory() as root:
            binary = Path(root) / "Contents/MacOS/watra-desktop"
            binary.parent.mkdir(parents=True)
            binary.write_bytes(
                b"WATRA_DEV_PROFILE_DIR must be an absolute path\0"
                b"WATRA_BACKGROUND_FIXTURE requires an isolated debug profile"
            )
            errors = StringIO()
            with patch.object(sys, "argv", ["smoke", root, "--live-opfs"]), \
                    patch.object(subprocess, "Popen") as launch, redirect_stderr(errors):
                with self.assertRaises(SystemExit):
                    fixture["main"]()
                launch.assert_not_called()
            self.assertIn("background fixture support", errors.getvalue())

    def test_regular_debug_app_is_rejected_before_launch(self):
        with TemporaryDirectory() as root:
            binary = Path(root) / "Contents/MacOS/watra-desktop"
            binary.parent.mkdir(parents=True)
            binary.write_bytes(
                b"WATRA_DEV_PROFILE_DIR must be an absolute path\0"
                b"Cannot prohibit fixture activation before GPUI launch\0"
                b"Background fixture lost isolation from the desktop"
            )
            errors = StringIO()
            with patch.object(sys, "argv", ["smoke", root, "--all"]), \
                    patch.object(subprocess, "Popen") as launch, redirect_stderr(errors):
                with self.assertRaises(SystemExit):
                    fixture["main"]()
                launch.assert_not_called()
            self.assertIn("--build-fixture", errors.getvalue())

    def test_visibility_failure_after_last_report_fails_the_phase(self):
        with TemporaryDirectory() as directory, patch.object(subprocess, "Popen") as launch:
            child = launch.return_value.__enter__.return_value
            child.poll.return_value = child.wait.return_value = fixture["FOREGROUND_EXIT"]
            with self.assertRaisesRegex(RuntimeError, "restore: Watra became active"):
                with fixture["run_app"]("watra", Path(directory), "restore"):
                    pass

    def test_commands_use_only_the_isolated_child_pipe(self):
        with TemporaryDirectory() as directory, patch.object(subprocess, "Popen") as launch:
            root = Path(directory).resolve()
            child = launch.return_value.__enter__.return_value
            child.poll.side_effect = [None, None, 0, 0]
            child.stdin = BytesIO()
            with fixture["run_app"]("watra", root, "test") as process:
                options = launch.call_args.kwargs
                self.assertIn("--watra-dev-profile", launch.call_args.args[0])
                self.assertEqual(options["env"]["WATRA_DEV_PROFILE_DIR"], str(root))
                self.assertEqual(options["env"]["WATRA_BACKGROUND_FIXTURE"], "1")
                self.assertEqual(options["stdin"], subprocess.PIPE)
                fixture["send_fixture_command"](process, b"N")
                fixture["send_fixture_command"](process, b"R")
                with self.assertRaises(RuntimeError):
                    fixture["send_fixture_command"](process, b"N")
                self.assertEqual(child.stdin.getvalue(), b"NR")


if __name__ == "__main__":
    unittest.main()
