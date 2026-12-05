#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

STATE=.state
mkdir -p "$STATE"
chmod 700 "$STATE"

if [ ! -f "$STATE/stack.env" ]; then
  umask 077
  {
    echo "DIFY_DB_USER=dify"
    echo "DIFY_DB_NAME=dify"
    echo "DIFY_DB_PASSWORD=$(openssl rand -hex 24)"
    echo "DIFY_REDIS_PASSWORD=$(openssl rand -hex 24)"
    echo "DIFY_SECRET_KEY=$(openssl rand -hex 32)"
    echo "DIFY_PLUGIN_DAEMON_KEY=$(openssl rand -base64 42 | tr -d '\n')"
    echo "DIFY_INNER_API_KEY=$(openssl rand -base64 42 | tr -d '\n')"
    echo "DIFY_SANDBOX_API_KEY=$(openssl rand -base64 42 | tr -d '\n')"
    echo "DIFY_ADMIN_EMAIL=bench-07@example.invalid"
    echo "DIFY_ADMIN_PASSWORD=$(openssl rand -base64 32 | tr -d '\n')"
  } > "$STATE/stack.env"
  chmod 600 "$STATE/stack.env"
fi

if ! grep -q '^DIFY_ADMIN_EMAIL=' "$STATE/stack.env"; then
  umask 077
  {
    echo "DIFY_ADMIN_EMAIL=bench-07@example.invalid"
    echo "DIFY_ADMIN_PASSWORD=$(openssl rand -base64 32 | tr -d '\n')"
  } >> "$STATE/stack.env"
fi

docker compose --env-file "$STATE/stack.env" up -d --wait

python3 bench_dify.py configure --state-dir "$STATE"

echo "setup: Dify is ready at http://127.0.0.1:18802/v1"
echo "setup: run a case with python3 bench/adapters/dify/run_case.py --case faq-001 --harness dify --out /tmp/bench-07"
