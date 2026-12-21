#!/bin/sh
# Reload / restart the NSH desktop app without tearing down a healthy dev host.
#
# Two traps this script avoids:
#   1. `nsh run . --auto-reload` already rebuilds Rust/TSX while the app keeps
#      running ("the app's Rust code changed: building it while the app runs").
#      Killing the host for every code edit closes the window and interrupts
#      any agent running inside the app.
#   2. `launchctl submit` jobs are KeepAlive: a submitted job that exits is
#      started again. Both the one-shot restarter and the dev host therefore
#      remove their own job on exit; otherwise the restarter fires forever and
#      the app keeps reopening after it is closed.
#
# Usage:
#   scripts/restart-ui.sh           # reload in place if a host is running, else launch one
#   scripts/restart-ui.sh --force   # hard relaunch (kills the running host, and any agent inside it)
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
UI="$ROOT/apps/desktop/ui"
LOG=/tmp/forge-app
UID_NUM="$(/usr/bin/id -u)"
DEV_JOB="com.forge.devui"
RESTART_JOB="com.forge.devui.restart"
DEV_PORT=8791
mkdir -p "$LOG"

log() { printf '%s %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*" >> "$LOG/restart.log"; }

job_state_is_running() {
  /bin/launchctl print "gui/$UID_NUM/$1" 2>/dev/null | /usr/bin/grep -q "state = running"
}

# launchd-submitted processes are not visible to pgrep from the app's sandbox,
# so probe the dev server socket first.
dev_host_alive() {
  /usr/bin/nc -z 127.0.0.1 "$DEV_PORT" >/dev/null 2>&1 && return 0
  /usr/bin/pgrep -f "nsh run \\." >/dev/null 2>&1 && return 0
  job_state_is_running "$DEV_JOB"
}

remove_restart_job() {
  /bin/launchctl remove "$RESTART_JOB" >/dev/null 2>&1 || true
}

launch_detached() {
  cat > "$LOG/restarter.sh" <<EOF
#!/bin/sh
# Re-check right before acting: never close a host that came up in the meantime.
if /usr/bin/nc -z 127.0.0.1 $DEV_PORT >/dev/null 2>&1; then
  launchctl remove $RESTART_JOB >/dev/null 2>&1 || true
  exit 0
fi
if launchctl print "gui/$UID_NUM/$DEV_JOB" 2>/dev/null | /usr/bin/grep -q "state = running"; then
  launchctl remove $RESTART_JOB >/dev/null 2>&1 || true
  exit 0
fi
# Only clear a stale job: no dev host is listening or running at this point.
launchctl remove $DEV_JOB >/dev/null 2>&1 || true
# The dev host removes its own KeepAlive job when nsh exits, so closing the
# window does not reopen the app and code edits rebuild in place.
launchctl submit -l $DEV_JOB -o "$LOG/nsh-run.log" -e "$LOG/nsh-run.err" -- /bin/sh -c "cd '$UI' && PATH='$HOME/.cargo/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin' nsh run . --auto-reload; launchctl remove $DEV_JOB"
# One-shot job: remove it last so launchd cannot schedule this restart again.
launchctl remove $RESTART_JOB >/dev/null 2>&1 || true
EOF
  chmod +x "$LOG/restarter.sh"
  remove_restart_job
  /bin/launchctl submit -l "$RESTART_JOB" -o "$LOG/restart.log" -e "$LOG/restart.err" -- /bin/sh "$LOG/restarter.sh"
}

case "${1:-}" in
  "") ;;
  --force) ;;
  --detached)
    launch_detached
    echo "detached launch submitted"
    exit 0
    ;;
  *)
    echo "unknown option: $1 (expected --force or --detached)" >&2
    exit 2
    ;;
esac

if [ "${1:-}" = "--force" ]; then
  log "force restart requested: stopping the running host"
  /bin/launchctl remove "$DEV_JOB" >/dev/null 2>&1 || true
  /usr/bin/pkill -f "nsh run \\." >/dev/null 2>&1 || true
  /usr/bin/pkill -f "nsh-app-nsh-shadcn" >/dev/null 2>&1 || true
  sleep 1
fi

if dev_host_alive; then
  # Ask nsh's file watcher for a rebuild instead of killing the host. Touching
  # the native extension entry also catches edits made only in dependency
  # crates (nsh watches the whole crate graph of the extension).
  /usr/bin/touch "$UI/ext/ui-native/src/lib.rs"
  log "dev host running: requested in-place rebuild"
  echo "dev host is running: rebuild requested in place (no restart)"
  exit 0
fi

launch_detached
log "no dev host running: detached launch submitted"
echo "dev host not running: detached launch submitted"
