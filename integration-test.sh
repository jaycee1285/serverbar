#!/usr/bin/env bash
# Integration test for `serverbar status`: spawns a live sleeper, runs the
# subcommand against a temp config containing one running and one not-running
# process, and prints the body output for inspection.
set -e

TMPDIR=$(mktemp -d /tmp/serverbar-it.XXXXXX)
trap 'rm -rf "$TMPDIR"; jobs -p | xargs -r kill 2>/dev/null || true' EXIT

export XDG_CONFIG_HOME="$TMPDIR/config"
mkdir -p "$XDG_CONFIG_HOME/serverbar"

cat > "$XDG_CONFIG_HOME/serverbar/config.toml" <<EOF
[[processes]]
nickname = "live-sleeper"
launch_command = "sleep 987654321"
status_command = ""
poll_minutes = 1

[[processes]]
nickname = "dead-sleeper"
launch_command = "sleep 999888777"
status_command = ""
poll_minutes = 1
EOF

# Stub notify-send so the test doesn't actually pop a notification.
export PATH="$TMPDIR/bin:$PATH"
mkdir -p "$TMPDIR/bin"
cat > "$TMPDIR/bin/notify-send" <<'STUB'
#!/bin/sh
echo "[stubbed notify-send] $*"
exit 0
STUB
chmod +x "$TMPDIR/bin/notify-send"

echo "=== Building (silenced) ==="
cargo build --quiet --bin serverbar

BIN=./target/debug/serverbar

echo
echo "=== Test A: nothing running yet ==="
"$BIN" status 2>&1 | grep -v '^\[' || true

echo
echo "=== Test B: spawn live-sleeper, query again ==="
sleep 987654321 &
LIVE_PID=$!
sleep 0.3
"$BIN" status 2>&1 | grep -v '^\[' || true

echo
echo "=== Test C: kill live-sleeper, query again ==="
kill "$LIVE_PID" 2>/dev/null || true
wait "$LIVE_PID" 2>/dev/null || true
sleep 0.2
"$BIN" status 2>&1 | grep -v '^\[' || true

echo
echo "=== Done ==="
