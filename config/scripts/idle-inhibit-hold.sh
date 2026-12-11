#!/bin/bash
# idle-inhibit-hold.sh - Hold an org.freedesktop.ScreenSaver idle inhibitor
# until terminated. Started and stopped by Quickshell's IdleService while Stay
# Awake is on, media plays, a window is fullscreen or Claude Code works;
# dots-sessiond keeps its idle steps off meanwhile, and still locks before
# sleep.
#
# Usage: idle-inhibit-hold.sh <app-name> <reason>
#
# A ScreenSaver inhibitor lives exactly as long as the D-Bus connection that
# asked for it (see lib/inhibit.sh). This script becomes that process (exec):
# `dots-sessiond hold --with-parent` also ends when its parent does, so even a
# killed Quickshell cannot leave idle held.
exec "$HOME/.local/bin/dots-sessiond" hold --with-parent "${1:-idle-service}" "${2:-Idle inhibit}"
