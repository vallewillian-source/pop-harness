import re
import unittest
from pathlib import Path

ADAPTER_DIR = Path(__file__).resolve().parent
COMPOSE = (ADAPTER_DIR / "docker-compose.yml").read_text(encoding="utf-8")
FORBIDDEN = {
    5432,
    6379,
    8080,
    8081,
    8008,
    8045,
    9000,
    18491,
    18777,
    18778,
    18790,
    *range(8096, 8108),
}


class ComposeTest(unittest.TestCase):
    def test_images_are_pinned(self):
        self.assertIn("baptistearno/typebot-builder:3.19.1", COMPOSE)
        self.assertIn("baptistearno/typebot-viewer:3.19.1", COMPOSE)
        self.assertIn("postgres:16.16-alpine", COMPOSE)
        self.assertIn("redis:7.4-alpine", COMPOSE)
        self.assertIn("python:3.12.12-alpine", COMPOSE)
        self.assertNotIn(":latest", COMPOSE)

    def test_the_mock_api_runs_inside_the_compose_network(self):
        self.assertIn("bench-mock:", COMPOSE)
        self.assertIn("SSRF_ALLOWED_HOSTS: bench-mock", COMPOSE)
        self.assertIn("../../mock-api:/mock:ro", COMPOSE)
        self.assertIn("/mock/server.py", COMPOSE)
        self.assertIn("--call-log", COMPOSE)
        self.assertIn("./.state/mock:/state", COMPOSE)
        self.assertNotIn("host.docker.internal", COMPOSE)

    def test_the_session_header_shim_is_mounted(self):
        self.assertIn("./bench-header.cjs:/app/bench-header.cjs:ro", COMPOSE)
        self.assertIn("./builder-entrypoint.sh:/app/builder-entrypoint.sh:ro", COMPOSE)
        self.assertIn("./viewer-entrypoint.sh:/app/viewer-entrypoint.sh:ro", COMPOSE)
        shim = (ADAPTER_DIR / "bench-header.cjs").read_text(encoding="utf-8")
        self.assertIn("x-opencode-session", shim)
        self.assertIn("https://opencode.ai/", shim)
        self.assertIn("bench-08", shim)
        for name in ("builder-entrypoint.sh", "viewer-entrypoint.sh"):
            entrypoint = (ADAPTER_DIR / name).read_text(encoding="utf-8")
            self.assertIn("--require /app/bench-header.cjs", entrypoint)

    def test_the_host_port_map_is_free_and_loopback_only(self):
        host_ports = [int(value) for value in re.findall(r'"(?:\d+\.\d+\.\d+\.\d+:)?(\d+):\d+"', COMPOSE)]
        self.assertEqual(sorted(host_ports), [17017, 17018, 18779, 18810, 18811])
        self.assertTrue(set(host_ports).isdisjoint(FORBIDDEN))
        for mapping in re.findall(r'"(\d+\.\d+\.\d+\.\d+):\d+:\d+"', COMPOSE):
            self.assertEqual(mapping, "127.0.0.1")

    def test_no_model_key_or_bench_secret_is_configured(self):
        self.assertNotIn("sk-", COMPOSE)
        self.assertNotIn("opencode-go-bench", COMPOSE)
        self.assertNotIn("apiKey", COMPOSE)

    def test_the_docker_network_is_named_for_this_task(self):
        self.assertIn("name: bench08-typebot", COMPOSE)
        self.assertIn("bench08-typebot-db", COMPOSE)


if __name__ == "__main__":
    unittest.main()
