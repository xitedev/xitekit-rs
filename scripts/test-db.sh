#!/usr/bin/env bash
# Runs the database tests (ModelOptions, search, the demo's access cases and catalog) on
# PostgreSQL or MySQL: scripts/test-db.sh postgres|mysql (docs/ci.md).
#
# With XK_TEST_DATABASE_URL set, the tests use that server (its user creates one database per
# test). Without it, the script starts a throwaway server from the binaries on the PATH
# (initdb/pg_ctl, or mysqld/mysqladmin) as the current user, reachable only through a Unix
# socket in a private temporary directory (no TCP), and stops it at the end. With
# XK_TEST_DB_VERSION set (`17`, `8.4`), the server's version must start with it.
# SQLite runs with the plain `cargo test`.
set -euo pipefail

engine="${1:-}"
case "$engine" in
  postgres | mysql) ;;
  *)
    echo "usage: scripts/test-db.sh postgres|mysql" >&2
    exit 2
    ;;
esac

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

need() {
  command -v "$1" >/dev/null 2>&1 || {
    echo "tool $1 missing (install it, or set XK_TEST_DATABASE_URL; docs/ci.md)" >&2
    exit 2
  }
}

check_version() {
  local version="$1"
  echo "server: $version"
  if [[ -n "${XK_TEST_DB_VERSION:-}" && "$version" != *" ${XK_TEST_DB_VERSION}"* ]]; then
    echo "expected $engine ${XK_TEST_DB_VERSION}, found: $version" >&2
    exit 2
  fi
}

if [[ -n "${XK_TEST_DATABASE_URL:-}" ]]; then
  case "$engine:$XK_TEST_DATABASE_URL" in
    postgres:postgres://* | postgres:postgresql://* | mysql:mysql://*) ;;
    *)
      echo "XK_TEST_DATABASE_URL is not a $engine URL" >&2
      exit 2
      ;;
  esac
else
  # Short and private (0700): the socket path stays under the 107-byte limit.
  work="$(mktemp -d /tmp/xk-db.XXXXXX)"
  pid=""
  cleanup() {
    local status=$?
    if [[ $status -ne 0 && -f "$work/log" ]]; then
      echo "--- $engine server log" >&2
      tail -n 50 "$work/log" >&2 || true
    fi
    if [[ "$engine" == postgres ]]; then
      pg_ctl -D "$work/data" -m fast stop >/dev/null 2>&1 || true
    elif [[ -n "$pid" ]]; then
      kill "$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
    fi
    rm -rf "$work"
  }
  trap cleanup EXIT

  if [[ "$engine" == postgres ]]; then
    need initdb
    need pg_ctl
    need postgres
    check_version "$(postgres --version)"
    initdb -D "$work/data" -U xk --auth=trust -E UTF8 --locale=C.UTF-8 >"$work/log" 2>&1
    pg_ctl -D "$work/data" -l "$work/log" -w -t 60 \
      -o "-k '$work' -c listen_addresses='' -c fsync=off" start >/dev/null
    export XK_TEST_DATABASE_URL="postgres://xk@localhost/postgres?host=$work"
  else
    need mysqld
    need mysql
    need mysqladmin
    check_version "$(mysqld --version)"
    socket="$work/mysql.sock"
    mysqld --no-defaults --initialize-insecure --datadir="$work/data" --user="$(id -un)" \
      >"$work/log" 2>&1
    mysqld --no-defaults --datadir="$work/data" --user="$(id -un)" --socket="$socket" \
      --skip-networking --mysqlx=OFF --pid-file="$work/mysqld.pid" --log-error="$work/log" \
      --character-set-server=utf8mb4 --collation-server=utf8mb4_0900_ai_ci &
    pid=$!
    ready=""
    for _ in $(seq 1 60); do
      kill -0 "$pid" 2>/dev/null || {
        echo "mysqld exited during start" >&2
        exit 1
      }
      if mysqladmin --no-defaults --socket="$socket" -uroot ping >/dev/null 2>&1; then
        ready=1
        break
      fi
      sleep 1
    done
    [[ -n "$ready" ]] || {
      echo "mysqld did not answer within 60 s" >&2
      exit 1
    }
    mysql --no-defaults --socket="$socket" -uroot \
      -e "CREATE USER 'xk'@'localhost' IDENTIFIED BY 'xk'; GRANT ALL ON *.* TO 'xk'@'localhost';"
    export XK_TEST_DATABASE_URL="mysql://xk:xk@localhost/mysql?socket=$socket"
  fi
fi

cargo test --locked -p xitekit-laravel-rust \
  --features "testing,model-options,database-$engine" --test model_options
cargo test --locked -p xitekit-laravel-rust \
  --features "testing,model-options,mcp,database-$engine" --test mcp
cargo test --locked -p xitekit-demo --features "database-$engine"
