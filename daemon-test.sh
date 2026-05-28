#!/usr/bin/env bash
# End-to-end daemon test: start a transient user service, run the serverbar daemon, and
# read its log to confirm the polling pipeline detects status correctly and
# pushes the right snapshot to the tray (visible in the "pushing tray
# snapshot total=N running=M" log line).
set -e

TMPDIR=$(mktemp -d /tmp/serverbar-daemon-test.XXXXXX)
cleanup() {
    systemctl --user stop serverbar-live-sleeper.service 2>/dev/null || true
    systemctl --user stop serverbar-dead-sleeper.service 2>/dev/null || true
    [[ -n "${DAEMON_PID:-}" ]] && kill "$DAEMON_PID" 2>/dev/null || true
    rm -rf "$TMPDIR"
}
trap cleanup EXIT

export XDG_CONFIG_HOME="$TMPDIR/config"
mkdir -p "$XDG_CONFIG_HOME/serverbar"

cat > "$XDG_CONFIG_HOME/serverbar/config.toml" <<EOF
[[processes]]
nickname = "live-sleeper"
unit_name = "serverbar-live-sleeper.service"
launch_command = "sleep 987654321"
status_command = ""
poll_minutes = 5

[[processes]]
nickname = "dead-sleeper"
unit_name = "serverbar-dead-sleeper.service"
launch_command = "sleep 999888777"
status_command = ""
poll_minutes = 5
EOF

echo "=== Building (silenced) ==="
cargo build --quiet --bin serverbar

# Start the live unit BEFORE the daemon so the +1s initial poll catches it.
systemd-run --user --unit serverbar-live-sleeper --collect sleep 987654321 >/dev/null
sleep 0.5

echo "=== Spawning daemon (logs → daemon.log) ==="
RUST_LOG=serverbar=debug ./target/debug/serverbar > daemon.log 2>&1 &
DAEMON_PID=$!

# Initial poll runs at +1s after each poller spawns. Give it 3s buffer.
sleep 4

echo "=== Killing daemon ==="
kill "$DAEMON_PID" 2>/dev/null || true
wait "$DAEMON_PID" 2>/dev/null || true

# Strip ANSI escapes so grep patterns can target the actual text.
sed -E 's/\x1B\[[0-9;]*[mGKHF]//g' daemon.log > daemon.plain.log

echo "=== daemon.log contents (relevant lines, ansi-stripped) ==="
grep -E "loaded config|systemd unit is active|systemd unit is inactive|status check completed|pushing tray snapshot" daemon.plain.log || true

echo "=== Verification ==="
PASS=true

assert_log() {
    local pattern="$1"
    local description="$2"
    if grep -qE "$pattern" daemon.plain.log; then
        echo "  PASS: $description"
    else
        echo "  FAIL: $description (pattern: $pattern)"
        PASS=false
    fi
}

assert_log "loaded config.*count=2" \
    "config loaded with 2 processes"
assert_log 'systemd unit is active.*nickname=live-sleeper.*unit="serverbar-live-sleeper.service"' \
    "live-sleeper detected via systemd user service"
assert_log 'systemd unit is inactive.*nickname=dead-sleeper.*unit="serverbar-dead-sleeper.service"' \
    "dead-sleeper not found via systemd user service"
assert_log 'nickname=live-sleeper.*now=Running' \
    "live-sleeper status pushed as Running"
assert_log 'nickname=dead-sleeper.*now=Stopped' \
    "dead-sleeper status pushed as Stopped"
assert_log "pushing tray snapshot.*total=2.*running=1" \
    "tray snapshot pushed with running=1/total=2"

if $PASS; then
    echo "=== ALL CHECKS PASSED ==="
    exit 0
else
    echo "=== FAILED — see daemon.log for details ==="
    exit 1
fi
