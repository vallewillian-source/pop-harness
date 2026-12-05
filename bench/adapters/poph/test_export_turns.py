import json
import sqlite3
import tempfile
import unittest
from pathlib import Path

import export_turns

TIMINGS = json.dumps(
    {
        "assembly_ms": 12,
        "total_ms": 1234,
        "model": "deepseek-v4.1-flash",
        "tool_rounds": 1,
    }
)
TOOLS = json.dumps(
    {
        "names": ["search_knowledge"],
        "calls": [
            {
                "name": "search_knowledge",
                "state": "executed",
                "arguments": '{"query": "exchange"}',
            }
        ],
    }
)
JEV = json.dumps(
    {
        "chamada": {
            "perguntas": 1,
            "decididas_por_cache": 0,
            "ms": 313,
            "tokens": 644,
            "usage": {"entrada": 609, "saida": 35, "total": 644},
            "failure": None,
        },
        "decisoes": [
            {"gate": "G3", "escolha": "answer", "confianca": 0.9}
        ],
    }
)
INSTRUCTIONS = json.dumps(
    {
        "tools": [
            {"name": "search_knowledge", "enabled": True},
            {"name": "get_order", "enabled": True},
            {"name": "start_exchange", "enabled": True},
            {"name": "list_slots", "enabled": True},
            {"name": "book_slot", "enabled": True},
            {"name": "transfer_to_department", "enabled": True},
            {"name": "consultar_base", "enabled": False},
        ]
    }
)


def build_database(path):
    connection = sqlite3.connect(path)
    connection.executescript(
        """
        CREATE TABLE conversations (
            id TEXT PRIMARY KEY,
            agent_id TEXT,
            external_peer TEXT,
            created_at INTEGER
        );
        CREATE TABLE agent_instructions (
            agent_id TEXT PRIMARY KEY,
            structured_json TEXT
        );
        CREATE TABLE adapter_turns (
            id TEXT PRIMARY KEY,
            engine_turn_id TEXT
        );
        CREATE TABLE turns (
            id TEXT PRIMARY KEY,
            conversation_id TEXT,
            state TEXT,
            input_tokens INTEGER,
            output_tokens INTEGER,
            tools_json TEXT,
            timings_json TEXT,
            jev_json TEXT,
            started_at INTEGER,
            finished_at INTEGER
        );
        CREATE TABLE messages (
            id TEXT PRIMARY KEY,
            turn_id TEXT,
            role TEXT,
            text TEXT,
            created_at INTEGER
        );
        """
    )
    connection.execute(
        "INSERT INTO conversations VALUES ('c1', 'a1', 'faq-001:1:99', 1000)"
    )
    connection.execute(
        "INSERT INTO agent_instructions VALUES ('a1', ?)", (INSTRUCTIONS,)
    )
    connection.execute("INSERT INTO adapter_turns VALUES ('at1', 't1')")
    connection.execute(
        "INSERT INTO turns VALUES "
        "('t1', 'c1', 'done', 318, 59, ?, ?, ?, 1000, 2234)",
        (TOOLS, TIMINGS, JEV),
    )
    connection.execute(
        "INSERT INTO turns VALUES "
        "('t2', 'c1', 'done', 200, 40, ?, ?, '{}', 3000, 4000)",
        (TOOLS, TIMINGS),
    )
    connection.execute(
        "INSERT INTO messages VALUES ('m1', 't1', 'assistant', 'First answer.', 2235)"
    )
    connection.execute(
        "INSERT INTO messages VALUES ('m2', 't2', 'assistant', 'Second answer.', 4001)"
    )
    connection.commit()
    connection.close()


class ExportTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.db = Path(self.directory.name) / "harness.db"
        build_database(self.db)
        self.out = Path(self.directory.name) / "out"
        export_turns.export_conversation(self.db, self.out, conversation_id="c1")

    def tearDown(self):
        self.directory.cleanup()

    def read(self, name):
        return [
            json.loads(line)
            for line in (self.out / name).read_text(encoding="utf-8").splitlines()
            if line.strip()
        ]

    def test_writes_one_record_per_completed_turn(self):
        turns, conversation = export_turns.export_conversation(
            self.db, self.out, conversation_id="c1"
        )
        self.assertEqual(len(turns), 2)
        self.assertEqual([turn["turn"] for turn in turns], [1, 2])
        self.assertEqual(conversation["turns"], 2)
        self.assertEqual(len(self.read("turns.jsonl")), 2)
        self.assertEqual(len(self.read("conversations.jsonl")), 1)

    def test_maps_the_stored_values_to_the_schema(self):
        record = self.read("turns.jsonl")[0]
        self.assertEqual(record["case_id"], "faq-001")
        self.assertEqual(record["harness"], "pop-harness")
        self.assertEqual(record["run"], 1)
        self.assertEqual(record["text"], "First answer.")
        self.assertEqual(record["wall_ms"], 1234)
        self.assertEqual(record["internal_ms"], 12)
        self.assertEqual(record["input_tokens"], 318)
        self.assertEqual(record["output_tokens"], 59)
        self.assertEqual(record["jev"], {"gate": "G3", "decision": "answer"})
        self.assertEqual(record["tool_calls"][0]["args"], {"query": "exchange"})
        self.assertTrue(record["tool_calls"][0]["ok"])

    def test_offers_the_six_tools(self):
        record = self.read("turns.jsonl")[0]
        self.assertEqual(
            record["tools_offered"],
            [
                "search_knowledge",
                "get_order",
                "start_exchange",
                "list_slots",
                "book_slot",
                "transfer_to_department",
            ],
        )

    def test_total_uses_every_turn(self):
        conversation = self.read("conversations.jsonl")[0]
        self.assertEqual(conversation["total_wall_ms"], 2468)
        self.assertEqual(conversation["total_input_tokens"], 518)
        self.assertEqual(conversation["total_output_tokens"], 99)
        self.assertIsNone(conversation["judge"])

    def test_finds_the_conversation_by_case_and_run(self):
        turns, _ = export_turns.export_conversation(
            self.db, self.out, case_id="faq-001", run=1
        )
        self.assertEqual(turns[0]["case_id"], "faq-001")
        self.assertEqual(turns[0]["run"], 1)

    def test_refuses_a_missing_conversation(self):
        with self.assertRaises(export_turns.ExportError):
            export_turns.export_conversation(
                self.db, self.out, case_id="faq-001", run=7
            )

    def test_refuses_a_turn_without_reply(self):
        connection = sqlite3.connect(self.db)
        connection.execute("DELETE FROM messages WHERE turn_id = 't2'")
        connection.commit()
        connection.close()
        with self.assertRaises(export_turns.ExportError):
            export_turns.export_conversation(self.db, self.out, conversation_id="c1")

    def test_records_the_missing_jev_key(self):
        turns, _ = export_turns.export_conversation(
            self.db, self.out, conversation_id="c1", jev_available=False
        )
        self.assertEqual(turns[0]["jev"], export_turns.JEV_UNAVAILABLE)

    def test_writes_the_jev_call_metrics(self):
        rows = self.read("jev_calls.jsonl")
        self.assertEqual(len(rows), 2)
        first = rows[0]
        self.assertEqual(first["case_id"], "faq-001")
        self.assertEqual(first["turn"], 1)
        self.assertEqual(first["calls"], 1)
        self.assertEqual(first["questions"], 1)
        self.assertEqual(first["ms"], 313)
        self.assertEqual(first["tokens"], 644)
        self.assertEqual(first["input_tokens"], 609)
        self.assertEqual(first["output_tokens"], 35)
        self.assertEqual(
            first["decisions"], [{"gate": "G3", "decision": "answer"}]
        )

    def test_writes_zero_jev_calls_without_a_decision(self):
        connection = sqlite3.connect(self.db)
        connection.execute("UPDATE turns SET jev_json = '{}'")
        connection.commit()
        connection.close()
        export_turns.export_conversation(
            self.db, self.out, conversation_id="c1", jev_available=False
        )
        first = self.read("jev_calls.jsonl")[0]
        self.assertEqual(first["calls"], 0)
        self.assertEqual(first["questions"], 0)
        self.assertIsNone(first["ms"])
        self.assertEqual(first["decisions"], [])

    def test_fills_the_arguments_from_the_mock_call_log(self):
        stored = json.dumps(
            {
                "names": ["search_knowledge"],
                "calls": [
                    {
                        "name": "search_knowledge",
                        "state": "executed",
                        "arguments": "null",
                    }
                ],
            }
        )
        connection = sqlite3.connect(self.db)
        connection.execute(
            "UPDATE turns SET tools_json = ? WHERE id = 't1'", (stored,)
        )
        connection.commit()
        connection.close()
        call_log = Path(self.directory.name) / "mock-calls.jsonl"
        call_log.write_text(
            json.dumps(
                {
                    "ts": "2026-12-05T20:00:00.000Z",
                    "tool": "search_knowledge",
                    "arguments": {"query": "exchange window"},
                    "idempotency_key": "at1:call_1",
                }
            )
            + "\n",
            encoding="utf-8",
        )
        turns, _ = export_turns.export_conversation(
            self.db, self.out, conversation_id="c1", call_log=call_log
        )
        self.assertEqual(
            turns[0]["tool_calls"][0]["args"], {"query": "exchange window"}
        )

    def test_keeps_the_placeholder_without_a_call_log(self):
        stored = json.dumps(
            {
                "names": ["search_knowledge"],
                "calls": [
                    {
                        "name": "search_knowledge",
                        "state": "executed",
                        "arguments": "null",
                    }
                ],
            }
        )
        connection = sqlite3.connect(self.db)
        connection.execute(
            "UPDATE turns SET tools_json = ? WHERE id = 't1'", (stored,)
        )
        connection.commit()
        connection.close()
        turns, _ = export_turns.export_conversation(
            self.db, self.out, conversation_id="c1"
        )
        self.assertEqual(turns[0]["tool_calls"][0]["args"], {"summary": "null"})


if __name__ == "__main__":
    unittest.main()
