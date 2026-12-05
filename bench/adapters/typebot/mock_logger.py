"""Run the benchmark mock API inside the compose network and log every tool call.

The Typebot container cannot reach a process on the host in this rootless
network, so the mock API runs as a compose service on port 18779. Each POST is
answered by the unchanged `bench/mock-api/server.py` and one JSON line with the
call is printed to stdout, which `run_case.py` reads through `docker compose
logs`.
"""

import argparse
import importlib.util
import json
import sys
import time
from http.server import ThreadingHTTPServer
from urllib.parse import urlsplit

MOCK_DIR = "/mock"


def load_mock_api():
    spec = importlib.util.spec_from_file_location("bench_mock_api", MOCK_DIR + "/server.py")
    if spec is None or spec.loader is None:
        raise SystemExit("cannot load the mock API")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def create_handler(module):
    class LoggingHandler(module.MockApiHandler):
        def do_POST(self):
            path = urlsplit(self.path).path
            name = path[len("/tools/") :] if path.startswith("/tools/") else None
            started = time.time()
            arguments = {}
            ok = False
            status = 404
            try:
                if name is None:
                    self.send_json(status, {"error": {"code": "not_found", "message": f"no route for {path}"}})
                    return
                try:
                    arguments = self.read_json()
                    result = module.call_tool(name, arguments)
                except module.ApiError as error:
                    status = error.status
                    self.send_json(status, {"error": {"code": error.code, "message": error.message}})
                    return
                self.send_json(200, result)
                ok = True
                status = 200
            finally:
                print(
                    json.dumps(
                        {
                            "name": name,
                            "args": arguments if isinstance(arguments, dict) else {},
                            "ok": ok,
                            "status": status,
                            "started": started,
                            "finished": time.time(),
                        }
                    ),
                    flush=True,
                )

    return LoggingHandler


def main():
    parser = argparse.ArgumentParser(description="Mock API with a call log for the benchmark.")
    parser.add_argument("--host", default="0.0.0.0")
    parser.add_argument("--port", type=int, default=18779)
    options = parser.parse_args()
    module = load_mock_api()
    server = ThreadingHTTPServer((options.host, options.port), create_handler(module))
    server.daemon_threads = True
    print(f"bench-mock listening on {options.host}:{options.port}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    sys.exit(main())
