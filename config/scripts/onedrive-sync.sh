#!/bin/bash
# onedrive-sync.sh — OneDrive, synced by hand only (no timer, no daemon).
#
# Usage: onedrive-sync.sh run      one two-way sync of the whole OneDrive now
#        onedrive-sync.sh auto     the same from onedrive-sync.timer (switched in
#                                  the settings app, off by default): notifies
#                                  only when files changed or the sync failed
#        onedrive-sync.sh login    the one-time Microsoft login, in a kitty window
#        onedrive-sync.sh status   key=value lines for the settings app
#        onedrive-sync.sh stop     end a running sync (game mode)
#
# Uses the onedrive client (abraunegg/onedrive). The folder is the settings
# app's onedrive-folder (~/OneDrive by default); onedrive wants --resync when
# it changes, which run adds. The last run is kept in ONEDRIVE_STATE for the
# Sync tab of the Services panel; the client's output goes to ONEDRIVE_LOG.
set -uo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/paths.sh"
source "$(dirname "${BASH_SOURCE[0]}")/lib/notify.sh"
source "$(dirname "${BASH_SOURCE[0]}")/lib/settings.sh"

ONEDRIVE_LOG="$CACHE_DIR/onedrive-sync.log"
ONEDRIVE_STATE="${XDG_STATE_HOME:-$HOME/.local/state}/dots/onedrive-sync"
# Where the client keeps its login (written by `onedrive --reauth`) and
# what it knows of the files (written by its first sync).
TOKEN_FILE="$CONFIG_DIR/onedrive/refresh_token"
ITEMS_DB="$CONFIG_DIR/onedrive/items.sqlite3"
LOG_MAX_BYTES=$((1024 * 1024))

logged_in() { [[ -s "$TOKEN_FILE" ]]; }
running() { pgrep -x onedrive >/dev/null 2>&1; }

# One field of the last run ("dir", "time", "result", "summary").
last() {
    [[ -f "$ONEDRIVE_STATE" ]] && sed -n "s/^$1=//p" "$ONEDRIVE_STATE" | head -n1
}

# "3 downloaded, 1 uploaded, 2 deleted", from the client's own lines.
summary() {
    local down up gone
    down=$(grep -c "Downloading file: " "$ONEDRIVE_LOG")
    up=$(grep -cE "Uploading (new|modified) file: " "$ONEDRIVE_LOG")
    gone=$(grep -cE "Deleting item from Microsoft OneDrive: |Trying to delete local (file|directory): " "$ONEDRIVE_LOG")
    if ((down + up + gone == 0)); then
        echo "nothing changed"
    else
        echo "$down downloaded, $up uploaded, $gone deleted"
    fi
}

save_state() {
    mkdir -p "$(dirname "$ONEDRIVE_STATE")"
    printf 'time=%s\nresult=%s\ndir=%s\nsummary=%s\n' "$(date +%s)" "$1" "$2" "$3" >"$ONEDRIVE_STATE"
}

# run [quiet]: quiet leaves out the start notification and the one saying
# nothing changed.
run() {
    local quiet=${1:-}
    command -v onedrive >/dev/null || {
        notify normal onedrive dialog-error "OneDrive" "The onedrive client is not installed"
        return 1
    }
    logged_in || {
        notify normal onedrive dialog-error "OneDrive" "Log in first (Services, Sync tab in the settings app)"
        return 1
    }
    if running; then
        [[ -n $quiet ]] || notify low onedrive folder-sync "OneDrive" "A sync is already running"
        return 0
    fi
    local dir extra=() code result note
    dir=$(setting_dir onedrive-folder "$HOME/OneDrive")
    mkdir -p "$dir"
    # The first sync and a new folder: the client refuses to sync until told
    # to start over.
    if [[ ! -f "$ITEMS_DB" ]] || [[ -n "$(last dir)" && "$(last dir)" != "$dir" ]]; then
        extra=(--resync --resync-auth)
    fi

    mkdir -p "$(dirname "$ONEDRIVE_LOG")"
    [[ -f "$ONEDRIVE_LOG" && "$(stat -c %s "$ONEDRIVE_LOG")" -gt "$LOG_MAX_BYTES" ]] &&
        mv -f "$ONEDRIVE_LOG" "$ONEDRIVE_LOG.1"
    [[ -n $quiet ]] || notify low onedrive folder-sync "OneDrive" "Syncing $dir…"
    onedrive --sync --syncdir "$dir" "${extra[@]}" >"$ONEDRIVE_LOG" 2>&1
    code=$?
    # A changed client setting needs --resync too (exit 126): once more with it.
    if ((code == 126 && ${#extra[@]} == 0)) && grep -q "a --resync is required" "$ONEDRIVE_LOG"; then
        onedrive --sync --syncdir "$dir" --resync --resync-auth >"$ONEDRIVE_LOG" 2>&1
        code=$?
    fi
    if ((code == 0)); then
        result=ok note=$(summary)
        [[ -n $quiet && $note == "nothing changed" ]] || notify low onedrive folder-sync "OneDrive synced" "$note"
    else
        result=failed note="onedrive exited with $code; see $ONEDRIVE_LOG"
        notify normal onedrive dialog-error "OneDrive sync failed" "$note"
    fi
    save_state "$result" "$dir" "$note"
    [[ $result == ok ]]
}

login() {
    command -v onedrive >/dev/null || return 1
    setsid -f kitty --title "OneDrive login" -e sh -c \
        'onedrive --reauth; echo; printf "Press Enter to close. "; read -r _' >/dev/null 2>&1
}

status() {
    local installed=0 in=0 now=0
    command -v onedrive >/dev/null && installed=1
    logged_in && in=1
    running && now=1
    printf 'installed=%s\nloggedin=%s\nrunning=%s\n' "$installed" "$in" "$now"
    printf 'dir=%s\n' "$(setting_dir onedrive-folder "$HOME/OneDrive")"
    printf 'time=%s\nresult=%s\nsummary=%s\n' "$(last time)" "$(last result)" "$(last summary)"
}

# SIGINT lets the client finish the file it is on and save its state.
stop() {
    running && pkill -INT -x onedrive
    return 0
}

case "${1:-}" in
    run) run ;;
    auto) run quiet ;;
    login) login ;;
    status) status ;;
    stop) stop ;;
    *)
        echo "usage: $0 run|auto|login|status|stop" >&2
        exit 2
        ;;
esac
