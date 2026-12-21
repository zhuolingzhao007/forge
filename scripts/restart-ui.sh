#!/bin/sh
# Restart the desktop app without killing the calling agent mid-turn:
# a detached launchd job waits for the old app to stop, then starts a new one.
set -u
UI="$(cd "$(dirname "$0")/.." && pwd)/apps/desktop/ui"
LOG=/tmp/forge-app
mkdir -p "$LOG"

if [ "${1:-}" != "--detached" ]; then
  cat > "$LOG/restarter.sh" <<EOF
#!/bin/sh
sleep 1
launchctl remove com.forge.devui >/dev/null 2>&1 || true
pkill -f "nsh run \\." >/dev/null 2>&1 || true
pkill -f "nsh-app-nsh-shadcn" >/dev/null 2>&1 || true
sleep 1
launchctl submit -l com.forge.devui -o "$LOG/nsh-run.log" -e "$LOG/nsh-run.err" -- /bin/sh -c "cd '$UI' && PATH='$HOME/.cargo/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin' exec nsh run . --auto-reload"
launchctl remove com.forge.devui.restart >/dev/null 2>&1 || true
EOF
  chmod +x "$LOG/restarter.sh"
  launchctl remove com.forge.devui.restart >/dev/null 2>&1 || true
  launchctl submit -l com.forge.devui.restart -o "$LOG/restart.log" -e "$LOG/restart.err" -- /bin/sh "$LOG/restarter.sh"
  echo "restart scheduled (com.forge.devui.restart)"
  exit 0
fi
