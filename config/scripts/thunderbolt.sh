#!/bin/bash
# thunderbolt.sh — tell the user when a Thunderbolt device waits to be allowed.
#
# Usage: thunderbolt.sh watch
#   Follows `boltctl monitor`. When a device is plugged in and bolt does not
#   allow it on its own (not remembered, or remembered without auto), a
#   notification says so; its Open settings button opens the settings app
#   on the Thunderbolt devices (Privacy), where it can be allowed once or
#   always. Started by the shell (ThunderboltWatch.qml). Exits 3 when the
#   machine has no Thunderbolt controller or bolt is not installed, so the
#   shell does not start it again; any other end (bolt restarted) is
#   restarted by the shell.
set -uo pipefail

UUID_RE='[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}'

# One field of `boltctl info` ("   |- status:        connected").
field() {
    sed -n "s/^ *[|\`]- $1: *//p" <<<"$2" | head -1
}

# Notify, and open the settings app when the button is pressed. Waits for
# the notification to close, so it runs in the background.
ask() {
    local uuid=$1 title=$2 choice
    choice=$(notify-send -a "hyprland-dots" -u normal -i thunderbolt-symbolic \
        -h "string:x-canonical-private-synchronous:thunderbolt-$uuid" \
        --action=open="Open settings" --wait \
        "Thunderbolt device not allowed" "$title works once you allow it") || return 0
    [[ $choice == open ]] && setsid -f "$HOME/.local/bin/settings" -p thunderbolt >/dev/null 2>&1
    return 0
}

# A moment after a plug, bolt has allowed what it allows on its own; a
# device still only "connected" waits for the user.
check() {
    local uuid=$1 info status
    sleep 2
    info=$(LC_ALL=C boltctl info "$uuid" 2>/dev/null) || return 0
    status=$(field status "$info")
    [[ $status == connected || $status == auth-error ]] || return 0
    ask "$uuid" "$(field vendor "$info") $(field name "$info")"
}

watch() {
    command -v boltctl >/dev/null || exit 3
    compgen -G "/sys/bus/thunderbolt/devices/domain*" >/dev/null || exit 3
    # boltctl buffers its output on a pipe; stdbuf makes it line by line.
    # This shell reads it itself (no subshell loop): when the shell is
    # killed, boltctl loses its reader and ends at its next line.
    local monitor line
    exec {monitor}< <(LC_ALL=C stdbuf -oL boltctl monitor)
    # A plug shows as DeviceAdded (a new device) or as a status change to
    # connected (a remembered one).
    while IFS= read -r line <&"$monitor"; do
        [[ $line == *DeviceAdded* || $line =~ status\ -\>\ connected$ ]] || continue
        [[ $line =~ ($UUID_RE) ]] && check "${BASH_REMATCH[1]}" &
    done
}

case "${1:-}" in
    watch) watch ;;
    *)
        echo "usage: $0 watch" >&2
        exit 2
        ;;
esac
