"""Tests for the Docker stack: pinned images, remapped ports and no scored port."""

import re
import unittest
from pathlib import Path

DIRECTORY = Path(__file__).resolve().parent
COMPOSE = DIRECTORY / "docker-compose.yml"

RESERVED = {
    5432,
    6379,
    8008,
    8045,
    8080,
    8081,
    9000,
    18491,
    18777,
    18790,
}
RESERVED.update(range(8096, 8108))
ALLOWED = {15432, 16379, 18778, 18802, 18804, 18806}


class ComposeTest(unittest.TestCase):
    def setUp(self):
        self.text = COMPOSE.read_text(encoding="utf-8")

    def test_project_has_its_own_name(self):
        self.assertIn("name: bench07-dify", self.text)

    def test_every_image_is_pinned(self):
        images = re.findall(r"^\s+image:\s*(\S+)\s*$", self.text, re.MULTILINE)
        self.assertTrue(images)
        for image in images:
            self.assertNotIn(":latest", image)
            self.assertRegex(image, r":[\w][\w.-]*$")
            self.assertNotIn(" ", image)

    def test_dify_versions_are_pinned(self):
        self.assertIn("langgenius/dify-api:1.13.3", self.text)
        self.assertIn("langgenius/dify-sandbox:0.2.14", self.text)
        self.assertIn("langgenius/dify-plugin-daemon:0.5.3-local", self.text)

    def test_only_loopback_ports_are_published(self):
        published = re.findall(r"^\s+-\s+([0-9.:]+):(\d+):(\d+)\s*$", self.text, re.MULTILINE)
        self.assertTrue(published)
        expected = {
            ("15432", "5432"),
            ("16379", "6379"),
            ("18778", "18778"),
            ("18802", "5001"),
            ("18804", "8194"),
            ("18806", "5002"),
        }
        for host, exposed, container in published:
            self.assertEqual(host, "127.0.0.1")
            self.assertIn((exposed, container), expected)

    def test_remapped_ports_are_the_documented_set(self):
        published = {
            int(match.group(1))
            for match in re.finditer(r"^\s+-\s+127\.0\.0\.1:(\d+):\d+\s*$", self.text, re.MULTILINE)
        }
        self.assertEqual(published, ALLOWED)

    def test_no_reserved_port_is_published(self):
        published = {
            int(match.group(1))
            for match in re.finditer(r"^\s+-\s+127\.0\.0\.1:(\d+):\d+\s*$", self.text, re.MULTILINE)
        }
        self.assertEqual(published & RESERVED, set())

    def test_services_do_not_fix_container_names(self):
        self.assertNotIn("container_name:", self.text)

    def test_stack_carries_no_credential(self):
        lowered = self.text.lower()
        for marker in ("bearer ", "sk-", "password=difyai", "secret_key: sk-"):
            self.assertNotIn(marker, lowered)
        self.assertIn("DIFY_SECRET_KEY:?", self.text)
        self.assertIn("DIFY_DB_PASSWORD:?", self.text)

    def test_mock_api_is_a_read_only_mount(self):
        self.assertIn("../../mock-api:/srv/mock-api:ro", self.text)
        self.assertIn("127.0.0.1:18778:18778", self.text)

    def test_mock_api_writes_the_shared_call_log(self):
        self.assertIn("--call-log", self.text)
        self.assertIn("/state/calls.jsonl", self.text)
        self.assertIn("./.state/mock-api:/state", self.text)
        self.assertNotIn("./.state:/state", self.text)

    def test_no_world_reachable_port(self):
        self.assertNotRegex(self.text, r"^\s+-\s+0\.0\.0\.0:")

    def test_network_is_not_host_network(self):
        self.assertNotIn("network_mode: host", self.text)


if __name__ == "__main__":
    unittest.main()
