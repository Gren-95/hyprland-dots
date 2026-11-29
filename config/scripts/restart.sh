#!/bin/bash
# Hyprland services restart script
# Restarts the session services (autostart.lua runs this on hyprland.start)
# Uses -uo pipefail (no -e): we want every restart step to run even if some fail.
#
# Runs on hyprland.start (autostart.lua) as well as from Super+B, so its
# runtime is felt directly at login. Everything here is therefore structured
# to avoid fixed sleeps: processes are killed in one batch, started in one
# batch, and only then polled for readiness. A daemon that comes up in 20 ms
# costs 20 ms instead of a flat 200 ms.
set -uo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/paths.sh"
source "$(dirname "${BASH_SOURCE[0]}")/lib/settings.sh"

# Poll until a process matching the pattern exists. $2 = pgrep mode (-f or -x),
# $3 = timeout in centiseconds (default 200 = 2 s).
wait_for() {
    local pattern="$1" mode="${2:--f}" limit="${3:-200}" i=0
    while ((i < limit)); do
        pgrep "$mode" "$pattern" >/dev/null 2>&1 && return 0
        sleep 0.01
        ((i++))
    done
    return 1
}

# Poll until a D-Bus name is actually owned. A portal's process existing is not
# the same as it having acquired its name on the bus, and Quickshell needs the
# latter — waiting on the process alone still lost the registration.
wait_for_dbus() {
    local name="$1" limit="${2:-300}" i=0
    while ((i < limit)); do
        busctl --user list --acquired --no-legend 2>/dev/null |
            awk '{print $1}' | grep -qx "$name" && return 0
        sleep 0.01
        ((i++))
    done
    return 1
}

report() { # name pattern mode
    printf 'Running: %-22s ... ' "$1"
    if wait_for "$2" "${3:--f}"; then echo "OK"; else echo "FAILED"; fi
}

echo "======================================"
echo "Restarting Hyprland Services"
echo "======================================"

################################################################################
# 1. Kill everything up front, in one pass, with no waiting in between.
################################################################################
pkill -f xdg-desktop-portal 2>/dev/null
pkill -f "qs -p" 2>/dev/null
killall awww-daemon 2>/dev/null
killall hypridle 2>/dev/null
pkill -f dotwatch.sh 2>/dev/null
pkill -f "wl-paste.*cliphist" 2>/dev/null
pkill -x nm-applet 2>/dev/null
# Polkit is provided by Quickshell (quickshell/PolkitPrompt.qml); clear any
# agent left over from a previous session.
systemctl --user stop hyprpolkitagent 2>/dev/null
pkill -x hyprpolkitagent 2>/dev/null
pkill -x lxpolkit 2>/dev/null
pkill -x xfce-polkit 2>/dev/null

################################################################################
# 2. gnome-keyring first: its eval exports SSH_AUTH_SOCK into this shell, so it
#    has to run before anything that should inherit it. It is never killed:
#    the daemon PAM starts at a password login holds the unlocked login
#    keyring, and a fresh daemon would start locked and ask for the password.
#    --start joins a running daemon, or starts one when none runs.
################################################################################
printf 'Running: %-22s ... ' "gnome-keyring-daemon"
# stderr must be silenced INSIDE the substitution: $() captures stdout only,
# so the daemon's chatter would otherwise land mid-line on the status output.
eval "$(/usr/bin/gnome-keyring-daemon --start --components=pkcs11,secrets,ssh,gpg 2>/dev/null)" >/dev/null 2>&1
if [[ -n "${SSH_AUTH_SOCK:-}" ]]; then
    export SSH_AUTH_SOCK
    echo "OK"
else
    echo "FAILED"
fi

################################################################################
# 3. Portals BEFORE Quickshell. Quickshell registers with
#    org.freedesktop.portal.Desktop as it starts; if the portal is not up yet
#    it logs "Could not activate remote peer" and loses file-picker/screencast
#    integration for the session. The generic portal in turn needs its
#    Hyprland backend first, so this is a chain — but each link waits on the
#    previous one appearing, not on a fixed delay.
################################################################################
/usr/libexec/xdg-desktop-portal-hyprland >/dev/null 2>&1 &
wait_for_dbus org.freedesktop.impl.portal.desktop.hyprland 300
/usr/libexec/xdg-desktop-portal >/dev/null 2>&1 &
wait_for_dbus org.freedesktop.portal.Desktop 300

################################################################################
# 4. Quickshell — the visible one (bar, notifications, OSDs).
################################################################################
QT_QPA_PLATFORMTHEME=hyprqt6engine qs -p "$HOME/.config/quickshell/shell.qml" -d >/dev/null 2>&1

################################################################################
# 5. Start the rest. All independent of each other, so start them back to back
#    and verify afterwards rather than one-at-a-time.
################################################################################
awww-daemon >/dev/null 2>&1 &
# awww-daemon starts blank; once its socket answers, put back the last
# wallpaper, or deal a random one (Appearance, New wallpaper at login).
(
    for _ in $(seq 40); do
        awww query >/dev/null 2>&1 && break
        sleep 0.25
    done
    if [[ $(setting wallpaper-random-login 0) == 1 ]]; then
        bash "$SCRIPTS_DIR/wallpaper.sh" || awww restore
    else
        awww restore
    fi
) >/dev/null 2>&1 &
hypridle >/dev/null 2>&1 &
# A scheduled night light starts with the session (night.sh resume is quiet).
bash "$SCRIPTS_DIR/night.sh" resume >/dev/null 2>&1
bash "$SCRIPTS_DIR/dotwatch.sh" >/dev/null 2>&1 &
bash "$SCRIPTS_DIR/clipboard-watch.sh" restart
# nm-applet owns Wi-Fi, wired, the Wi-Fi password prompt and Tailscale (via
# the NetworkManager Tailscale VPN plugin). Started after Quickshell, which
# hosts the tray.
nm-applet --indicator >/dev/null 2>&1 &
# The session daemons are systemd user units (systemd/user/*.service), so a
# restart replaces the old instance cleanly, with the unit's own stop grace
# period. The user manager must see the Wayland/Hyprland environment first.
dbus-update-activation-environment --systemd --all >/dev/null 2>&1
# Only the ones still enabled: the settings app (Services) can switch them off.
for unit in battery-notify.service power-auto.service bt-audio-recover.service librepods.service; do
    systemctl --user -q is-enabled "$unit" 2>/dev/null && systemctl --user restart "$unit" >/dev/null 2>&1
done
# Apps in ~/.config/autostart, once per login (autostart-apps.sh).
bash "$SCRIPTS_DIR/autostart-apps.sh" >/dev/null 2>&1 &

################################################################################
# 6. One-shot settings. Measured at ~0.04 s combined, so they stay inline.
################################################################################
nmcli radio wifi on >/dev/null 2>&1
gsettings set org.gnome.desktop.interface gtk-theme "Adwaita" >/dev/null 2>&1
# The icon theme the Icon theme popup picked (scripts/icon-theme.sh).
gsettings set org.gnome.desktop.interface icon-theme "$(bash "$SCRIPTS_DIR/icon-theme.sh" get)" >/dev/null 2>&1
gsettings set org.gnome.desktop.interface color-scheme "prefer-dark" >/dev/null 2>&1
hyprctl eval 'hl.monitor({output="FALLBACK", mode="1920x1080@60", position="auto", scale=1})' >/dev/null 2>&1
# The wallpaper is NOT changed here: `awww restore` (above, once the daemon's
# socket answers) puts back the saved one. Running wallpaper.sh as well would
# race it and replace the restored wallpaper with a random one.

################################################################################
# 7. Verify. By now most daemons are already up, so these return immediately.
################################################################################
report "quickshell" "qs -p"
report "xdg-desktop-portal" "xdg-desktop-portal"
report "awww-daemon" "awww-daemon" -x
report "hypridle" "hypridle" -x
# Units switched off in the settings app are not expected to run.
enabled() { systemctl --user -q is-enabled "$1.service" 2>/dev/null; }
enabled power-auto && report "power-auto" "power-auto.sh"
enabled battery-notify && report "battery-notify" "battery-notify.sh"
enabled bt-audio-recover && report "bt-audio-recover" "bt-audio-recover.sh"
# Only once build-librepods.sh has installed it; it is optional.
[[ -x "$HOME/.local/bin/librepods" ]] && enabled librepods && report "librepods" "librepods" -x
report "cliphist" "wl-paste.*cliphist"
report "dotwatch" "dotwatch.sh"
report "nm-applet" "nm-applet" -x

# WayVNC is not auto-started; stop a stale one (restart with Super+Ctrl+R).
printf 'Running: %-22s ... ' "wayvnc"
if pgrep -x wayvnc >/dev/null; then
    pkill wayvnc
    echo "SKIPPED (stopped — restart with Super+Ctrl+R)"
else
    echo "SKIPPED (not running)"
fi

echo "======================================"
echo "Restart Complete!"
echo "======================================"
