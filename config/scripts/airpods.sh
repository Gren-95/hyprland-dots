#!/bin/bash
# AirPods controls for the Bluetooth flyout (quickshell/AirPodsControls.qml).
#
# Usage:
#   airpods.sh mode <off|anc|transparency|adaptive>   noise control (via librepods)
#   airpods.sh conversation <on|off>                   conversation awareness (via librepods)
#   airpods.sh ear-pause <on|off>                      pause media when a bud leaves the ear (via librepods)
#
# Noise control, conversation awareness and ear pause go to the patched
# librepods daemon over $XDG_RUNTIME_DIR/librepods.sock (see
# librepods/control-socket.patch). The daemon keeps ear pause across restarts.
# The codec and the audio reset (Fix audio) are in the settings app's
# Bluetooth panel, for every audio device.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/paths.sh"

SOCKET="$RUNTIME_DIR/librepods.sock"

send() {
    if [[ ! -S $SOCKET ]]; then
        echo "airpods.sh: librepods is not running (no $SOCKET)" >&2
        exit 1
    fi
    python3 -c 'import socket, sys
s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
s.sendall((sys.argv[2] + "\n").encode())
s.close()' "$SOCKET" "$1"
}

case ${1:-} in
    mode)
        case ${2:-} in
            off) send "listening-mode 1" ;;
            anc) send "listening-mode 2" ;;
            transparency) send "listening-mode 3" ;;
            adaptive) send "listening-mode 4" ;;
            *)
                echo "usage: airpods.sh mode off|anc|transparency|adaptive" >&2
                exit 2
                ;;
        esac
        ;;
    conversation)
        [[ ${2:-} == on || ${2:-} == off ]] || {
            echo "usage: airpods.sh conversation on|off" >&2
            exit 2
        }
        send "conversation-detect $2"
        ;;
    ear-pause)
        [[ ${2:-} == on || ${2:-} == off ]] || {
            echo "usage: airpods.sh ear-pause on|off" >&2
            exit 2
        }
        send "ear-detection $2"
        ;;
    *)
        sed -n '3,7p' "$0" | sed 's/^# \{0,1\}//' >&2
        exit 2
        ;;
esac
