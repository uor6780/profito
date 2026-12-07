#!/usr/bin/env bash
# Local smoke test of the phone remote: runs the real daemon (offline simulated market, paper mode, throwaway data folder), pairs a
# Node "phone" over the machine's LAN address and exercises the signed API. No network access beyond this computer, no funds.
set -euo pipefail
cd "$(dirname "$0")/.."
BIN=${PROFITO_BIN:-target/debug/profito}
[ -x "$BIN" ] || cargo build -j 2 -p profito-server --bin profito
T=$(mktemp -d); trap 'kill $PID 2>/dev/null || true; rm -rf "$T"' EXIT
printf '[remote]\nport = 18788\n' > "$T/profito.toml"; cp callers.toml "$T/callers.toml"
PROFITO_DATA_DIR="$T/data" "$BIN" --headless --simulated --paper --port 18787 --config "$T/profito.toml" --ui-dir ui >"$T/log" 2>&1 & PID=$!
for i in $(seq 1 60); do curl -fs http://127.0.0.1:18787/api/health >/dev/null && break; sleep 0.5; done
LINK=$("$BIN" pair --port 18787 | grep -Eo 'http://[^ ]+#p=[A-Za-z0-9_-]+' | head -1)
[ -n "$LINK" ] || { echo "no pairing link"; cat "$T/log"; exit 1; }
node scripts/smoke-phone.js "$LINK" 18787
# the phone listener is off the network again after "desactivar"
curl -fs -X POST -H 'X-Profito: 1' -H 'Content-Type: application/json' -d '{"enabled":false}' http://127.0.0.1:18787/api/remote/enable >/dev/null
sleep 1; if curl -fs -m 2 "http://127.0.0.1:18788/r/ping" >/dev/null 2>&1; then echo "still listening after disable"; exit 1; else echo "listener closed after disable: ok"; fi
