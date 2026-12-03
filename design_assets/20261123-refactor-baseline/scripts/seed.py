#!/usr/bin/env python3
import os
import sys
import shutil
import sqlite3
import subprocess
import json

def find_binary(root):
    override = os.environ.get("POPH_BIN")
    if override:
        if not os.path.isfile(override) or not os.access(override, os.X_OK):
            sys.stderr.write(f"POPH_BIN is not an executable: {override}\n")
            sys.exit(1)
        return override
    try:
        meta = subprocess.run(
            ["cargo", "metadata", "--format-version", "1", "--no-deps"],
            cwd=root, capture_output=True, text=True, check=True,
        )
    except (OSError, subprocess.CalledProcessError):
        sys.stderr.write("cargo metadata failed; cannot tell where Cargo stored poph\n")
        sys.exit(1)
    target = json.loads(meta.stdout)["target_directory"]
    for profile in ("debug", "release"):
        candidate = os.path.join(target, profile, "poph")
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    sys.stderr.write(
        f"poph binary not found in {target}/(debug|release); "
        "run `cargo build --locked -p poph` or set POPH_BIN\n"
    )
    sys.exit(1)


def setup_demo_data(target_dir, port=17480):
    root = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../.."))
    binary = find_binary(root)

    data_dir = os.path.join(target_dir, "data")
    if os.path.exists(target_dir):
        shutil.rmtree(target_dir)
    os.makedirs(data_dir, exist_ok=True)

    model_src = os.path.join(root, "data/modelos")
    if os.path.exists(model_src):
        shutil.copytree(model_src, os.path.join(data_dir, "modelos"))

    config_path = os.path.join(target_dir, "poph.toml")
    toml_content = f"""[servidor]
endereco = "127.0.0.1"
porta = {port}

[dados]
diretorio = "{data_dir}"

[admin]
tokens_globais = [
  {{ label = "demo", hash = "$argon2id$v=19$m=19456,t=2,p=1$4K6zKeDwBafMeJSyLp7lMg$XHfGn7qhg8i17nL8vYSmSoWhmuknuSC6MmzsgEVAAC4" }},
]
"""
    with open(config_path, "w", encoding="utf-8") as f:
        f.write(toml_content)

    env = os.environ.copy()
    env["POPH_CHAVE_CIFRA"] = "demo-cifra-123456789012345678901234"
    env["ANTIGRAVITY_API_KEY"] = "test"
    env["POPH_DADOS_DIRETORIO"] = data_dir
    env["POPH_CONFIG"] = config_path

    migrate_res = subprocess.run([binary, "migrate"], env=env, capture_output=True, text=True)
    if migrate_res.returncode != 0:
        sys.stderr.write(f"poph migrate failed:\n{migrate_res.stderr}\n")
        sys.exit(1)

    db_path = os.path.join(data_dir, "harness.db")
    conn = sqlite3.connect(db_path)
    c = conn.cursor()

    ts = 1795484000000

    c.execute("""
    INSERT INTO orgs (id, name, slug, status, config_json, version, created_at, updated_at)
    VALUES 
      ("01a20b31-0000-7000-8000-000000000001", "Acme Demo", "acme", "active", "{}", 1, ?, ?),
      ("01a20b31-0000-7000-8000-000000000002", "Beta Services", "beta", "active", "{}", 1, ?, ?)
    """, (ts, ts, ts, ts))

    c.execute("""
    INSERT INTO departments (id, org_id, name, description, created_at, updated_at)
    VALUES 
      ("01a20b31-0000-7000-8000-000000000010", "01a20b31-0000-7000-8000-000000000001", "Support", "General support", ?, ?)
    """, (ts, ts))

    c.execute("""
    INSERT INTO agents (
      id, org_id, name, slug, description, status, agent_type, category,
      default_department_id, human_handoff_enabled, human_handoff_department_id,
      provider, model, max_context_messages, max_context_tokens,
      grouping_window_ms, max_tool_rounds, max_tool_calls_per_message,
      rag_top_k, rag_min_score, jev_json, version, created_at, updated_at
    ) VALUES (
      "01a20b31-0000-7000-8000-000000000020", "01a20b31-0000-7000-8000-000000000001",
      "Bia Attendant", "bia-attendant", "Acme Demo virtual support agent",
      "active", "custom", "generic", "01a20b31-0000-7000-8000-000000000010",
      0, NULL, "antigravity2api", "gemini-3.8-flash-tiered",
      30, 64000, 2000, 4, 10, 3, 0.0, "{}", 1, ?, ?
    )
    """, (ts, ts))

    inst_struct = {
        "identity": {
            "name": "Bia",
            "role": "Virtual Attendant",
            "company": "Acme Demo",
            "company_description": "Industrial supplies provider"
        },
        "scope": {
            "does": "Answer questions about products, delivery and opening hours",
            "does_not": "Handle complex financial negotiations",
            "handoff": {
                "department_id": "01a20b31-0000-7000-8000-000000000010",
                "reasons": ["Explicit customer request", "Critical complaints"]
            }
        },
        "tone": {
            "style": "professional",
            "format": "simple_lists",
            "language": "en",
            "emoji_policy": "moderate",
            "extra_restrictions": "Never promise deadlines that are not in the knowledge base"
        },
        "principles": [
            "Always act with kindness and brevity.",
            "Check the knowledge base before answering."
        ],
        "flow_steps": [],
        "tools": [],
        "extra_instructions": ""
    }
    inst_md = """# Bia, Virtual Attendant at Acme Demo

## Identity and Role
You are Bia, the Acme Demo virtual attendant, responsible for guiding customers quickly and kindly.

## Tone and Communication Guidelines
- Language: English
- Style: Professional and welcoming
- Format: Short messages and simple lists, ideal for quick reading on WhatsApp
- Emojis: Moderate use

## Scope
- Answer about opening hours, catalog and delivery deadlines.
- Transfer to a human attendant when the customer asks.
"""

    c.execute("""
    INSERT INTO agent_instructions (
      agent_id, org_id, version, structured_json, markdown, derived_from_json, created_at, updated_at
    ) VALUES (
      "01a20b31-0000-7000-8000-000000000020", "01a20b31-0000-7000-8000-000000000001",
      1, ?, ?, 1, ?, ?
    )
    """, (json.dumps(inst_struct), inst_md, ts, ts))

    c.execute("""
    INSERT INTO knowledge_groups (
      id, org_id, name, description, status, version, created_at, updated_at
    ) VALUES (
      "01a20b31-0000-7000-8000-000000000030", "01a20b31-0000-7000-8000-000000000001",
      "Policies and Opening hours", "Operational information and service rules",
      "active", 1, ?, ?
    )
    """, (ts, ts))

    c.execute("""
    INSERT INTO agent_knowledge_groups (org_id, agent_id, group_id, version, created_at)
    VALUES ("01a20b31-0000-7000-8000-000000000001", "01a20b31-0000-7000-8000-000000000020", "01a20b31-0000-7000-8000-000000000030", 1, ?)
    """, (ts,))

    c.execute("""
    INSERT INTO knowledge_items (
      id, org_id, group_id, title, content, tags_json, source_type, position, status, version, created_at, updated_at
    ) VALUES 
      ("01a20b31-0000-7000-8000-000000000031", "01a20b31-0000-7000-8000-000000000001", "01a20b31-0000-7000-8000-000000000030", "Opening hours", "We are open Monday to Friday, from 8 am to 6 pm.", ?, "manual", 0, "active", 1, ?, ?),
      ("01a20b31-0000-7000-8000-000000000032", "01a20b31-0000-7000-8000-000000000001", "01a20b31-0000-7000-8000-000000000030", "Returns and exchanges policy", "Exchanges can be requested within 7 calendar days of receiving the product.", ?, "manual", 1, "active", 1, ?, ?)
    """, (json.dumps(["hours", "support"]), ts, ts, json.dumps(["returns", "policy"]), ts, ts))

    c.execute("""
    INSERT INTO conversations (
      id, org_id, agent_id, channel, status, version, created_at, updated_at, last_message_at
    ) VALUES (
      "01a20b31-0000-7000-8000-000000000040", "01a20b31-0000-7000-8000-000000000001",
      "01a20b31-0000-7000-8000-000000000020", "test", "open", 1, ?, ?, ?)
    """, (ts, ts + 5000, ts + 5000))

    c.execute("""
    INSERT INTO messages (
      id, org_id, conversation_id, direction, role, text, attachments_json, origin, created_at
    ) VALUES 
      ("01a20b31-0000-7000-8000-000000000041", "01a20b31-0000-7000-8000-000000000001", "01a20b31-0000-7000-8000-000000000040", "in", "user", "Hello! What are your opening hours?", "[]", "device", ?),
      ("01a20b31-0000-7000-8000-000000000042", "01a20b31-0000-7000-8000-000000000001", "01a20b31-0000-7000-8000-000000000040", "out", "assistant", "Hello! We are open Monday to Friday, from 8 am to 6 pm. Can I help with anything else?", "[]", "agent", ?)
    """, (ts, ts + 5000))

    conn.commit()
    conn.close()
    print(f"Demo database seeded successfully in {data_dir}")

if __name__ == "__main__":
    target = sys.argv[1] if len(sys.argv) > 1 else "/tmp/poph-baseline-demo"
    port = int(sys.argv[2]) if len(sys.argv) > 2 else 17480
    setup_demo_data(target, port)
