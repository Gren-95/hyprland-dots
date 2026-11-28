#!/bin/bash
# sync-toggle.sh — enable/disable/schedule background sync for immich (cron)
# and jellyfin and onedrive (Persistent systemd user timers).
#
# QuickActions calls this to toggle background sync on/off. The schedule
# lives in the user's crontab between marker comments. Toggling adds or
# removes a `#` at the start of the schedule line so cron skips it.
#
# Usage:
#   sync-toggle.sh status all                       -> "immich=0|1 jellyfin=0|1 onedrive=0|1"
#   sync-toggle.sh status   <immich|jellyfin|onedrive>       -> "0" or "1"
#   sync-toggle.sh toggle   <immich|jellyfin|onedrive>       -> flips state, prints new state
#   sync-toggle.sh enable   <immich|jellyfin|onedrive>       -> uncomment
#   sync-toggle.sh disable  <immich|jellyfin|onedrive>       -> comment
#   sync-toggle.sh schedule <immich|jellyfin|onedrive> <cron-expr>
#                                                   -> rewrite the 5-field cron
#                                                      schedule, preserving the
#                                                      enabled/disabled state.
#                                                      e.g. "*/30 * * * *"
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/paths.sh"
source "$(dirname "${BASH_SOURCE[0]}")/lib/shell-ipc.sh"
source "$(dirname "${BASH_SOURCE[0]}")/lib/notify.sh"

# jellyfin and onedrive run off Persistent systemd user timers (they catch up
# missed runs on a laptop); immich stays on cron. uses_timer routes the two
# backends. Everything below (status/toggle/enable/disable/schedule) branches
# on it.
timer_for() {
    case "$1" in
        jellyfin) echo "jellyfin-sync.timer" ;;
        onedrive) echo "onedrive-sync.timer" ;;
        *) return 1 ;;
    esac
}
uses_timer() { timer_for "$1" >/dev/null; }
# Schedule override for a timer. A drop-in, so `dots.sh units` can refresh
# the unit from the repo without undoing a schedule set here.
schedule_dropin_for() { echo "$HOME/.config/systemd/user/$(timer_for "$1").d/schedule.conf"; }

# Default cron schedule per kind (used when first installing the entry).
default_schedule_for() {
    case "$1" in
        immich) echo "0 * * * *" ;;
        jellyfin) echo "0 4 * * *" ;;
        *) return 1 ;;
    esac
}

# Script invocation per kind (the trailing portion of the cron line).
script_invocation_for() {
    case "$1" in
        immich) echo "bash $SCRIPTS_DIR/immich-sync.sh" ;;
        jellyfin) echo "bash $SCRIPTS_DIR/jellyfin-music-sync.sh" ;;
        *) return 1 ;;
    esac
}

# Full default cron line (schedule + invocation).
schedule_for() {
    local sched inv
    sched=$(default_schedule_for "$1") || return 1
    inv=$(script_invocation_for "$1")
    echo "$sched $inv"
}

marker_for() { echo "# QSSYNC:$1"; }

# The immich schedule lives in cron, which is an optional dependency. Without
# it immich sync is simply off; changing it explains why instead of failing.
have_cron() { command -v crontab >/dev/null 2>&1; }
cron_missing() {
    echo "sync-toggle: crontab is not installed, so $1 sync cannot be scheduled" >&2
    notify normal sync-toggle dialog-warning "Sync unavailable" "Install cronie to schedule $1 sync."
    return 1
}

# Read the current crontab (empty string if user has none).
read_cron() { crontab -l 2>/dev/null || true; }

# Ensure the marker + schedule line exist (added in disabled state on first run).
ensure_installed() {
    local kind=$1
    local marker schedule cur
    marker=$(marker_for "$kind")
    schedule=$(schedule_for "$kind") || return 1
    cur=$(read_cron)
    if ! grep -qxF "$marker" <<<"$cur"; then
        {
            [[ -n "$cur" ]] && printf '%s\n' "$cur"
            printf '%s\n' "$marker"
            printf '#%s\n' "$schedule"
        } | crontab - >/dev/null 2>&1
    fi
}

# Status: 1 if the line after the marker is enabled (no leading #), else 0.
status_one() {
    local kind=$1
    if uses_timer "$kind"; then
        systemctl --user is-enabled "$(timer_for "$kind")" >/dev/null 2>&1 && echo 1 || echo 0
        return
    fi
    if ! have_cron; then
        echo 0
        return
    fi
    ensure_installed "$kind"
    local marker line
    marker=$(marker_for "$kind")
    line=$(read_cron | awk -v m="$marker" '$0==m {found=1; next} found {print; exit}') || true
    [[ "$line" == \#* ]] && echo 0 || echo 1
}

# Flip the comment on the line after the marker.
flip_one() {
    local kind=$1
    if uses_timer "$kind"; then
        local timer
        timer=$(timer_for "$kind")
        if systemctl --user is-enabled "$timer" >/dev/null 2>&1; then
            systemctl --user disable --now "$timer" >/dev/null 2>&1 || true
        else
            systemctl --user enable --now "$timer" >/dev/null 2>&1 || true
        fi
        return
    fi
    have_cron || cron_missing "$kind" || return 0
    ensure_installed "$kind"
    local marker
    marker=$(marker_for "$kind")
    read_cron | awk -v m="$marker" '
        flip {
            if (substr($0,1,1) == "#") sub(/^#/, "")
            else $0 = "#" $0
            flip = 0
        }
        $0 == m { flip = 1 }
        { print }
    ' | crontab - >/dev/null 2>&1
}

set_one() {
    local kind=$1 desired=$2
    if uses_timer "$kind"; then
        if [[ "$desired" == 1 ]]; then
            systemctl --user enable --now "$(timer_for "$kind")" >/dev/null 2>&1 || true
        else
            systemctl --user disable --now "$(timer_for "$kind")" >/dev/null 2>&1 || true
        fi
        return
    fi
    have_cron || cron_missing "$kind" || return 0
    local cur
    cur=$(status_one "$kind")
    [[ "$cur" == "$desired" ]] && return 0
    flip_one "$kind"
}

# Rewrite the cron schedule (5 fields) on the line after the marker.
# Preserves the enabled/disabled state (the leading `#` is kept or stripped
# based on the existing line). $2 is the new cron expression, e.g. "*/30 * * * *".
schedule_set() {
    local kind=$1 new_sched=$2
    if uses_timer "$kind"; then
        # For the timer $2 is a systemd OnCalendar expression (e.g. "daily" or
        # "*-*-* 04:00:00"), NOT a cron expression. The empty OnCalendar=
        # clears the unit's own schedule before setting the new one.
        local dropin
        dropin=$(schedule_dropin_for "$kind")
        mkdir -p "$(dirname "$dropin")"
        printf '[Timer]\nOnCalendar=\nOnCalendar=%s\n' "$new_sched" >"$dropin"
        systemctl --user daemon-reload >/dev/null 2>&1 || true
        return
    fi
    have_cron || cron_missing "$kind" || return 0
    ensure_installed "$kind"
    local marker inv cur prefix newline
    marker=$(marker_for "$kind")
    inv=$(script_invocation_for "$kind")
    cur=$(status_one "$kind")
    prefix=""
    [[ "$cur" == "0" ]] && prefix="#"
    newline="${prefix}${new_sched} ${inv}"
    read_cron | awk -v m="$marker" -v newline="$newline" '
        rep { print newline; rep = 0; next }
        $0 == m { rep = 1 }
        { print }
    ' | crontab - >/dev/null 2>&1
}

cmd=${1:-}
arg=${2:-}

case "$cmd" in
    status)
        case "$arg" in
            all) echo "immich=$(status_one immich) jellyfin=$(status_one jellyfin) onedrive=$(status_one onedrive)" ;;
            immich | jellyfin | onedrive) status_one "$arg" ;;
            *)
                echo "usage: $0 status {all|immich|jellyfin|onedrive}" >&2
                exit 2
                ;;
        esac
        ;;
    toggle)
        case "$arg" in
            immich | jellyfin | onedrive)
                flip_one "$arg"
                shell_ipc status refresh
                # Print the new state so callers can react in one call.
                status_one "$arg"
                ;;
            *)
                echo "usage: $0 toggle {immich|jellyfin|onedrive}" >&2
                exit 2
                ;;
        esac
        ;;
    enable)
        case "$arg" in
            immich | jellyfin | onedrive)
                set_one "$arg" 1
                shell_ipc status refresh
                ;;
            *)
                echo "usage: $0 enable {immich|jellyfin|onedrive}" >&2
                exit 2
                ;;
        esac
        ;;
    disable)
        case "$arg" in
            immich | jellyfin | onedrive)
                set_one "$arg" 0
                shell_ipc status refresh
                ;;
            *)
                echo "usage: $0 disable {immich|jellyfin|onedrive}" >&2
                exit 2
                ;;
        esac
        ;;
    schedule)
        sched=${3:-}
        case "$arg" in
            immich | jellyfin | onedrive)
                [[ -z "$sched" ]] && {
                    echo "usage: $0 schedule {immich|jellyfin|onedrive} '<cron-expr>'" >&2
                    exit 2
                }
                schedule_set "$arg" "$sched"
                ;;
            *)
                echo "usage: $0 schedule {immich|jellyfin|onedrive} '<cron-expr>'" >&2
                exit 2
                ;;
        esac
        ;;
    *)
        echo "usage: $0 {status|toggle|enable|disable|schedule} {all|immich|jellyfin|onedrive} [args]" >&2
        exit 2
        ;;
esac
