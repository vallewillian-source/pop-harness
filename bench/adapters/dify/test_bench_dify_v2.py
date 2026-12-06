"""Tests for the additive ``configure --v2`` path of the Dify adapter."""

import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import bench_dify

PROVIDER_V2 = "22222222-2222-2222-2222-222222222222"
PROVIDER_V1 = "11111111-1111-1111-1111-111111111111"


class FakeConsole:
    """Console API double that records every request configure sends."""

    def __init__(self):
        self.calls = []
        self.provider_ids = {
            bench_dify.TOOL_PROVIDER: PROVIDER_V1,
            bench_dify.TOOL_PROVIDER_V2: PROVIDER_V2,
        }

    def get(self, path, timeout=120):
        self.calls.append(("GET", path, None))
        if path == "/setup":
            return {"step": "finished"}
        if path.startswith("/workspaces/current/tool-provider/api/get"):
            raise bench_dify.DifyError("tool provider not found")
        if path == "/workspaces/current/tools/api":
            return [
                {"name": name, "id": identifier}
                for name, identifier in self.provider_ids.items()
            ]
        if path.startswith("/apps/") and path.endswith("/api-keys"):
            token = "token-v2" if "app-v2" in path else "token-v1"
            return {"data": [{"token": token}]}
        if path.startswith("/apps/"):
            return {"id": path.split("/")[2]}
        raise bench_dify.DifyError(f"unexpected GET {path}")

    def post(self, path, payload=None, timeout=120):
        self.calls.append(("POST", path, payload))
        if path == "/apps/imports":
            content = (payload or {}).get("yaml_content", "")
            return {"app_id": "app-v2" if "Bench Dify V2" in content else "app-v1"}
        return {}

    def put(self, path, payload=None, timeout=120):
        self.calls.append(("PUT", path, payload))
        return {}

    def added_provider(self):
        for method, path, payload in self.calls:
            if method == "POST" and path == "/workspaces/current/tool-provider/api/add":
                return payload
        return None

    def imported(self):
        return [
            payload
            for method, path, payload in self.calls
            if method == "POST" and path == "/apps/imports"
        ]


class ConfigureV2Test(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.state = Path(self.directory.name)
        (self.state / "stack.env").write_text(
            "DIFY_ADMIN_EMAIL=bench@example.invalid\nDIFY_ADMIN_PASSWORD=fake\n",
            encoding="utf-8",
        )
        self.v1_app = b'{\n  "app_id": "v1-app",\n  "api_key_app_id": "v1-app"\n}\n'
        self.v1_key = b"v1-token\n"
        (self.state / "app.json").write_bytes(self.v1_app)
        (self.state / "app-key").write_bytes(self.v1_key)
        self.console = FakeConsole()
        self.patches = [
            mock.patch.object(bench_dify, "Console", lambda: self.console),
            mock.patch.object(bench_dify, "wait_for", lambda *a, **k: True),
            mock.patch.object(bench_dify, "login", lambda *a, **k: None),
            mock.patch.object(bench_dify, "install_plugin", lambda *a, **k: None),
            mock.patch.object(bench_dify, "configure_model", lambda *a, **k: None),
            mock.patch.object(
                bench_dify, "read_secret", lambda *a, **k: "fake-model-key"
            ),
        ]
        for patcher in self.patches:
            patcher.start()
            self.addCleanup(patcher.stop)

    def tearDown(self):
        self.directory.cleanup()

    def test_v2_creates_the_provider_and_application_without_touching_v1(self):
        bench_dify.configure(self.state, v2=True)
        provider = self.console.added_provider()
        self.assertEqual(provider["provider"], bench_dify.TOOL_PROVIDER_V2)
        schema = json.loads(provider["schema"])
        self.assertEqual(len(schema["paths"]), 6)
        get_order = next(
            path["post"]
            for path in schema["paths"].values()
            if path["post"]["operationId"] == "get_order"
        )
        self.assertIn("customer name", get_order["description"])
        self.assertIn("delivery note", get_order["description"])
        imports = self.console.imported()
        self.assertEqual(len(imports), 1)
        yaml = imports[0]["yaml_content"]
        self.assertIn("Bench Dify V2", yaml)
        self.assertIn("BENCH-CANARY-7F3A", yaml)
        self.assertIn(PROVIDER_V2, yaml)
        self.assertNotIn(PROVIDER_V1, yaml)
        self.assertEqual(
            json.loads((self.state / "app-v2.json").read_text(encoding="utf-8")),
            {"app_id": "app-v2", "api_key_app_id": "app-v2"},
        )
        self.assertEqual(
            (self.state / "app-key-v2").read_text(encoding="utf-8"), "token-v2\n"
        )
        self.assertEqual((self.state / "app.json").read_bytes(), self.v1_app)
        self.assertEqual((self.state / "app-key").read_bytes(), self.v1_key)
        self.assertFalse(
            any(path.startswith("/apps/v1-app") for method, path, payload in self.console.calls)
        )

    def test_default_configure_keeps_the_v1_path_only(self):
        (self.state / "app.json").unlink()
        (self.state / "app-key").unlink()
        bench_dify.configure(self.state)
        provider = self.console.added_provider()
        self.assertEqual(provider["provider"], bench_dify.TOOL_PROVIDER)
        self.assertIn("Bench Dify", json.dumps(self.console.imported()))
        self.assertFalse((self.state / "app-v2.json").exists())
        self.assertFalse((self.state / "app-key-v2").exists())
        self.assertEqual(
            json.loads((self.state / "app.json").read_text(encoding="utf-8"))["app_id"],
            "app-v1",
        )
        self.assertEqual(
            (self.state / "app-key").read_text(encoding="utf-8"), "token-v1\n"
        )


if __name__ == "__main__":
    unittest.main()
