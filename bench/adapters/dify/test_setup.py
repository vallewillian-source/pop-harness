"""Tests for the adapter scripts and for the CLI contract."""

import os
import tempfile
import unittest
from pathlib import Path

import bench_dify
import run_case

DIRECTORY = Path(__file__).resolve().parent


class SetupScriptTest(unittest.TestCase):
    def setUp(self):
        self.text = (DIRECTORY / "setup.sh").read_text(encoding="utf-8")

    def test_script_is_executable(self):
        self.assertTrue(os.access(DIRECTORY / "setup.sh", os.X_OK))

    def test_script_is_strict(self):
        self.assertIn("set -euo pipefail", self.text)

    def test_script_starts_the_pinned_stack(self):
        self.assertIn('docker compose --env-file "$STATE/stack.env" up -d --wait', self.text)
        self.assertIn("python3 bench_dify.py configure --state-dir \"$STATE\"", self.text)

    def test_script_generates_local_secrets_in_ignored_state(self):
        self.assertIn("openssl rand", self.text)
        self.assertIn("$STATE/stack.env", self.text)
        self.assertTrue((DIRECTORY / ".gitignore").read_text(encoding="utf-8").strip() == ".state/")

    def test_script_carries_no_credential(self):
        lowered = self.text.lower()
        for marker in ("sk-", "bearer ", "password=difyai", "opencode.ai"):
            self.assertNotIn(marker, lowered)
        self.assertNotIn("opencode", lowered)


class RunCaseCliTest(unittest.TestCase):
    def test_other_harness_is_refused_before_any_request(self):
        with tempfile.TemporaryDirectory() as directory:
            self.assertEqual(
                run_case.main(["--case", "faq-001", "--harness", "typebot", "--out", directory]),
                2,
            )

    def test_harness_default_is_dify(self):
        self.assertEqual(bench_dify.HARNESS, "dify")

    def test_unreadable_messages_file_is_refused_before_any_request(self):
        with tempfile.TemporaryDirectory() as directory:
            code = run_case.main(
                [
                    "--case",
                    "faq-001",
                    "--out",
                    directory,
                    "--messages",
                    str(Path(directory, "no-such-messages.json")),
                ]
            )
        self.assertEqual(code, 1)


class CredentialTest(unittest.TestCase):
    def test_endpoint_and_function_calling(self):
        credentials = bench_dify.model_credentials("secret-value")
        self.assertEqual(credentials["endpoint_url"], bench_dify.MODEL_BASE_URL)
        self.assertTrue(credentials["endpoint_url"].endswith("/v1"))
        self.assertEqual(credentials["function_calling_type"], "tool_call")
        self.assertEqual(credentials["mode"], "chat")
        self.assertEqual(credentials["api_key"], "secret-value")

    def test_temperature_is_zero_in_the_export(self):
        text = (DIRECTORY / "app-dsl.yml").read_text(encoding="utf-8")
        self.assertRegex(text, r"temperature: 0\b")

    def test_model_name_and_provider(self):
        self.assertEqual(bench_dify.MODEL, "deepseek-v4.1-flash")
        self.assertEqual(bench_dify.MODEL_BASE_URL, "https://opencode.ai/inference/go/openai/v1")
        self.assertEqual(bench_dify.PLUGIN_VERSION, "0.0.87")

    def test_the_secret_file_is_outside_the_repository(self):
        self.assertEqual(bench_dify.SECRET_FILE.name, "opencode-go-bench")
        self.assertNotIn(str(bench_dify.DIRECTORY), str(bench_dify.SECRET_FILE))


if __name__ == "__main__":
    unittest.main()
