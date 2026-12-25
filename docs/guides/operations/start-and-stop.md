# Runbook 1 — Start and stop

**When to use:** first start, after restarting the machine, or when putting an instance online.

**Prerequisites:**

- compiled binary (`cargo build -p poph`);
- `POPH_CIPHER_KEY` and the variable named by `llm.key_env` (`LLM_API_KEY` in the example below) set in the session environment;
- `poph.toml` written (see the example above);
- optional: `ffmpeg` at `/usr/bin`, `/usr/local/bin` or `/opt/homebrew/bin` for WhatsApp GIF first-frame
  extraction; without it, GIFs keep the video notice.

## Commands

Check the environment and prepare the databases (server stopped):

```bash
cd pop-harness
export POPH_CIPHER_KEY='<cipher key, kept outside the repository>'
export LLM_API_KEY='<LLM provider key>'
./target/debug/poph --config /tmp/hr58b-run/a/poph.toml doctor
./target/debug/poph --config /tmp/hr58b-run/a/poph.toml migrate
```

Start in the terminal (it stays attached; Ctrl-C stops it):

```bash
./target/debug/poph --config /tmp/hr58b-run/a/poph.toml serve
```

Start in the background, with the log in a file:

```bash
cd pop-harness
setsid nohup ./target/debug/poph --config /tmp/hr58b-run/a/poph.toml serve \
  > /tmp/hr58b-run/a/serve.log 2>&1 < /dev/null &
echo $! > /tmp/hr58b-run/a/serve.pid
```

## What to check afterwards

```bash
curl -s http://127.0.0.1:18961/healthz
```

Response from the verification run:

```json
{"status":"ok","version":"0.5.0","uptime_seconds":2,"databases":{"harness":2,"rag":0}}
```

- `status: ok` with `HTTP 200` = the server is responding.
- `databases` shows the version of each database.
- The log shows `server no ar address=127.0.0.1:18961` ("server up").
- Without the embedding model, the warning `base search off: embedding model unavailable` ("search
  on the knowledge base is off: embedding model unavailable") appears. This is expected until you run
  `poph model install`, which needs internet (**not verified** here).
- Console: `http://127.0.0.1:18961/` returns `HTTP 200`. I did not open the screen in a browser in this verification.

## Stop without corrupting data

- In the terminal where it runs: **Ctrl-C**.
- In the background: `kill -INT $(cat /tmp/hr58b-run/a/serve.pid)`.

Confirmed in the verification: the process exited in about 1 s, the log showed `the server is shutting
down…`, the port was released, and `doctor` run afterwards confirmed both databases intact.

Do not use `kill -9`: I did not test it, and it skips any clean shutdown. Use SIGINT.

## Production

There is no production installation of POP Harness in this repository or on this machine: **not verified**.
The procedure is the same: the same binary, with a different `poph.toml` (port, data folder) and the keys in the
environment of the real installation's process. Do not confuse it with the predecessor system's installation
on the same machine, if one is present.

## If it fails

- `doctor` shows `variable ... missing`: the key is not in the session environment. Set it
  and run again. `doctor` does not show the value.
- `doctor` shows `database ... is not SQLite`: **do not run `migrate`**. The file at the
  database path is not a POP Harness database; check the data folder before anything else.
- Port in use: I did not test the error message. Check with `ss -ltn | grep <port>` and change `port`
  in `poph.toml`.

## What not to do

- Do not put a secret in `poph.toml`.
- Do not delete the data folder to "reset" an installation in use: it holds the conversations, the org
  configuration and the attachments.
