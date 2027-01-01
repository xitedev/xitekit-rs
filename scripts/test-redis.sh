#!/usr/bin/env bash
# The tests that need Redis (`sign_ins_redis`), on the server of XK_TEST_REDIS_URL (a scratch
# one: the tests leave keys that expire) or on a `redis-server` started for them.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -z "${XK_TEST_REDIS_URL:-}" ]; then
  command -v redis-server >/dev/null || {
    echo "test-redis: install redis-server or set XK_TEST_REDIS_URL" >&2
    exit 1
  }
  dir="$(mktemp -d)"
  port="${XK_TEST_REDIS_PORT:-6397}"
  redis-server --port "$port" --bind 127.0.0.1 --save '' --dir "$dir" >"$dir/log" 2>&1 &
  server=$!
  trap 'kill "$server" 2>/dev/null; wait "$server" 2>/dev/null; rm -rf "$dir"' EXIT
  for _ in $(seq 50); do
    (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null && break
    sleep 0.1
  done
  kill -0 "$server" 2>/dev/null || { cat "$dir/log" >&2; exit 1; }
  export XK_TEST_REDIS_URL="redis://127.0.0.1:$port"
fi
cargo test -p xitekit-laravel-rust --all-features --locked --test sign_ins_redis
