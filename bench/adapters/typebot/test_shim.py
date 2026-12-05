import json
import shutil
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path

ADAPTER_DIR = Path(__file__).resolve().parent
SHIM = ADAPTER_DIR / "bench-header.cjs"

NODE_SCRIPT = """
const shim = process.argv[2];
const calls = [];
globalThis.fetch = async (input, init) => {
  calls.push({
    url: typeof input === "string" ? input : input.url,
    headers: Object.fromEntries(new Headers(init?.headers ?? {}).entries()),
    body: init?.body,
  });
  return new Response("{}", { status: 200 });
};
require(shim);
(async () => {
  await globalThis.fetch("https://opencode.ai/inference/go/openai/v1/chat/completions", {
    method: "POST",
    headers: { "content-type": "application/json", "content-length": "999" },
    body: JSON.stringify({
      model: "deepseek-v4.1-flash",
      temperature: 1,
      messages: [{ role: "user", content: "hello" }],
      tools: [{ type: "function", function: { name: "search_knowledge" } }],
    }),
  });
  await globalThis.fetch("http://bench-mock:18779/tools/search_knowledge", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ query: "policy" }),
  });
  process.stdout.write(JSON.stringify(calls));
})();
"""


@unittest.skipUnless(shutil.which("node"), "node is required for the shim test")
class ShimTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with tempfile.TemporaryDirectory() as directory:
            script = Path(directory) / "shim_test.cjs"
            script.write_text(textwrap.dedent(NODE_SCRIPT), encoding="utf-8")
            result = subprocess.run(
                ["node", str(script), str(SHIM)],
                capture_output=True,
                text=True,
                check=False,
            )
        if result.returncode != 0:
            raise AssertionError(result.stderr)
        cls.calls = json.loads(result.stdout)

    def test_the_upstream_request_carries_the_session_header(self):
        headers = self.calls[0]["headers"]
        self.assertEqual(headers.get("x-opencode-session"), "bench-08")
        self.assertEqual(headers.get("user-agent"), "bench08-typebot/1.0")

    def test_the_upstream_request_carries_temperature_zero(self):
        upstream = json.loads(self.calls[0]["body"])
        self.assertEqual(upstream["temperature"], 0)
        self.assertEqual(upstream["model"], "deepseek-v4.1-flash")
        self.assertEqual(upstream["messages"], [{"role": "user", "content": "hello"}])
        self.assertEqual(upstream["tools"][0]["function"]["name"], "search_knowledge")
        self.assertNotIn("content-length", self.calls[0]["headers"])

    def test_the_mock_api_request_is_untouched(self):
        mock = self.calls[1]
        self.assertNotIn("x-opencode-session", mock["headers"])
        self.assertEqual(json.loads(mock["body"]), {"query": "policy"})


if __name__ == "__main__":
    unittest.main()
