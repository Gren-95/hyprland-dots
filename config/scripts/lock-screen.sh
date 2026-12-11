#!/bin/bash
# Locks the session with dots-lock (apps/lockscreen). The one entry point for
# Super+L (general.lua), dots-sessiond (idle lock, before sleep) and lid.sh,
# all via loginctl lock-session, which dots-sessiond turns into this script.
#
#   - One lock at a time: the whole run holds an flock, so a second request
#     while locked (or while restarting after a crash) exits at once.
#   - lock-background.sh runs first: it picks and blurs the background.
#   - dots-lock missing, broken, or dying before it ever locked: nothing else
#     can lock (no hyprlock fallback, by decision), so it says so loudly and
#     exits 1. dots-lock writes $XDG_RUNTIME_DIR/dots-lock.locked once its
#     lock surface has drawn; without that file the session was never locked.
#   - dots-lock crashing while locked: Hyprland keeps the session locked and,
#     with misc:allow_session_lock_restore, takes a new locker. It is started
#     again after 1, 5, 15, then every 30 seconds, forever: giving up would
#     leave a locked session that only a TTY can recover.
#
# Output goes to ~/.local/state/dots-lock.log (fingerprint lines start with
# "fprint:"), trimmed to its last 2000 lines on each lock.
set -u
source "$(dirname "${BASH_SOURCE[0]}")/paths.sh"

BIN="$HOME/.local/bin/dots-lock"
LOG="$HOME/.local/state/dots-lock.log"
LOG_LINES=2000
RESTART_DELAYS=(1 5 15 30)
MARKER="$RUNTIME_DIR/dots-lock.locked"

exec 9>"$RUNTIME_DIR/dots-lock.lock"
flock -n 9 || exit 0

mkdir -p "$(dirname "$LOG")"
if [[ -f $LOG ]]; then
    tail -n "$LOG_LINES" "$LOG" >"$LOG.tmp" && mv -f "$LOG.tmp" "$LOG"
fi
log() { printf '%s %s\n' "$(date -Is)" "$*" >>"$LOG"; }

# Always exits 0, so a missing player never stops the lock.
bash "$SCRIPTS_DIR/lock-background.sh"

not_locked() {
    log "$1: the session is NOT locked"
    "$HOME/.local/bin/dots-sessiond" notify -u critical "Lock screen failed to start" \
        "The session is NOT locked. Log: ~/.local/state/dots-lock.log"
    exit 1
}

"$BIN" --version >/dev/null 2>&1 || not_locked "dots-lock missing or broken ($BIN)"

rm -f "$MARKER"

crashes=0
last=$((${#RESTART_DELAYS[@]} - 1))
while :; do
    log "locking"
    # 9>&-: the flock belongs to this script, not to dots-lock.
    "$BIN" 9>&- >>"$LOG" 2>&1 && exit 0
    status=$?
    [[ -e $MARKER ]] || not_locked "dots-lock exited with $status before it locked"
    delay=${RESTART_DELAYS[crashes < last ? crashes : last]}
    log "dots-lock exited with $status while locked, starting it again in ${delay}s"
    if ((crashes == 0)); then
        "$HOME/.local/bin/dots-sessiond" notify -u critical "Lock screen crashed" "Restarting it; the session stays locked"
    fi
    crashes=$((crashes + 1))
    sleep "$delay"
done
