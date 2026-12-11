#!/bin/bash
# inhibit.sh — hold an org.freedesktop.ScreenSaver idle inhibitor.
#
# A ScreenSaver inhibitor is bound to the D-Bus connection that requested it and
# is released the instant that connection closes, so a one-shot `gdbus call ...
# Inhibit` inhibits for microseconds and is useless. Instead `dots-sessiond
# hold` calls Inhibit and stays running: the inhibitor lives exactly as long as
# that process. Killing it drops the connection and releases the hold.
# dots-sessiond provides ScreenSaver; while it is not there (being restarted)
# the holder waits quietly, and each time it comes back the hold is registered
# again, since a restarted provider starts with no holds.
#
# Source from another script:
#   source "$(dirname "${BASH_SOURCE[0]}")/lib/inhibit.sh"
#
# Usage:
#   inhibit_start <app-name> <reason>   # no-op when a holder is already alive
#   inhibit_stop                        # release the inhibitor
#
# State lives in INHIBIT_HOLDER_PID; callers that exit right after
# inhibit_start (idle-inhibit-toggle.sh) read it to record a pidfile.

INHIBIT_HOLDER_PID=""

inhibit_start() {
    local app=$1 reason=$2
    if [[ -n "$INHIBIT_HOLDER_PID" ]] && kill -0 "$INHIBIT_HOLDER_PID" 2>/dev/null; then
        return 0
    fi
    "$HOME/.local/bin/dots-sessiond" hold "$app" "$reason" &
    INHIBIT_HOLDER_PID=$!
}

inhibit_stop() {
    if [[ -n "$INHIBIT_HOLDER_PID" ]]; then
        kill "$INHIBIT_HOLDER_PID" 2>/dev/null || true
        INHIBIT_HOLDER_PID=""
    fi
}

# Whether process $1 is a holder: `dots-sessiond hold`, or the Python helper
# an older version of this file started.
inhibit_is_holder() {
    local cmdline
    [[ "$1" =~ ^[0-9]+$ ]] || return 1
    cmdline=$(tr '\0' ' ' <"/proc/$1/cmdline" 2>/dev/null) || return 1
    [[ "$cmdline" == *dots-sessiond\ hold\ * || "$(cat "/proc/$1/comm" 2>/dev/null)" == python3* ]]
}
