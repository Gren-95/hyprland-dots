#!/bin/bash
# teamviewer.sh - Run TeamViewer with its daemon only while the app is open.
#
# teamviewerd does not start at boot: outgoing connections only need it while
# TeamViewer runs. This starts it, runs TeamViewer until it quits (closing the
# window to the tray is not quitting), then stops it again if this script
# started it and no other TeamViewer is left. systemctl asks for the password
# through the polkit agent (Quickshell) both times.
#
# Usage: teamviewer.sh [teamviewer args...]   e.g. --url <teamviewer link>
# The TeamViewer desktop entries in share/applications/ run it as dots-teamviewer
# (~/.local/bin, linked by dots.sh setup).
set -euo pipefail
source "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/lib/notify.sh"

SERVICE="teamviewerd.service"
TEAMVIEWER="/opt/teamviewer/tv_bin/script/teamviewer"

gui_running() { pgrep -x TeamViewer >/dev/null; }

# A second launch only raises the open window; the first launch stops the
# daemon when TeamViewer quits.
if gui_running; then
    exec "$TEAMVIEWER" "$@"
fi

started=0
if ! systemctl is-active --quiet "$SERVICE"; then
    if ! systemctl start "$SERVICE"; then
        notify normal teamviewer TeamViewer "TeamViewer" "Could not start the TeamViewer service" 5000
        exit 1
    fi
    started=1
fi

"$TEAMVIEWER" "$@" || true

if [[ $started == 1 ]] && ! gui_running; then
    systemctl stop "$SERVICE"
fi
