#!/bin/bash
# deps.sh — single source of truth for the commands the dotfiles depend on.
# Used by dots.sh setup (install) and doctor.sh (verify).
#
# Source it:
#   source "<repo>/scripts/lib/deps.sh"
#
# DEPS_REQUIRED   commands that must exist for the session to work
# DEPS_OPTIONAL   commands only some scripts/features need
# DEPS_DNF        dnf packages that provide DEPS_REQUIRED (+ python3-gobject)
#
# Derived from the commands scripts/*.sh and hypr/modules/*.lua actually run.
# shellcheck disable=SC2034  # arrays are consumed by the sourcing script

DEPS_REQUIRED=(
    hyprland hyprctl qs kitty nautilus awww awww-daemon hyprpicker hypridle
    grim slurp swappy wl-copy wl-paste cliphist tesseract convert magick bc
    firefox brightnessctl playerctl powerprofilesctl upower mpv
    gpu-screen-recorder inotifywait gnome-keyring-daemon nmcli
    notify-send busctl gsettings jq curl pactl wpctl bluetoothctl python3 fish ranger
    hyprshutdown timeshift fzf
)

DEPS_OPTIONAL=(
    wayvnc               # scripts/wayvnc-toggle.sh
    tailscale            # wayvnc binding address
    hyprsunset           # scripts/night.sh
    unzip                # scripts/extract.sh, thumbnailers/3mf.thumbnailer
    gnome-thumbnail-font # font thumbnails, also thumbnailers/woff2.thumbnailer
    expect               # scripts/ledvance.sh
    immich               # scripts/immich-sync.sh
    crontab              # sync-toggle.sh (immich schedule)
    docker               # scripts/games-browser-toggle.sh, winvm-toggle.sh, gamemode.sh
    evtest               # quickshell/SuperWatch.qml (falls back to a timer without it)
    zoxide               # fish/config.fish (skipped when missing)
    disktree             # scripts/disktree.sh, fish disktree function
    unsquashfs           # thumbnailers/appimage-thumbnailer (AppImage icons)
    cargo                # apps/settings, apps/lockscreen (dots.sh setup builds them)
    pw-dump              # apps/settings Sound panel
    gst-launch-1.0       # apps/settings Camera tester (with pipewire-gstreamer)
    zenity               # apps/settings folder chooser (Browse buttons)
    fprintd-list         # fprintd: fingerprints (settings Users panel, dots-lock unlock)
    monitor-sensor       # iio-sensor-proxy: automatic screen and keyboard light
    boltctl              # bolt: Thunderbolt devices (settings Privacy, thunderbolt.sh)
    onedrive             # scripts/onedrive-sync.sh (manual OneDrive sync, Services Sync tab)
    speedtest-cli        # Network flyout speed test
)

DEPS_DNF=(
    hyprland hyprland-devel quickshell kitty nautilus cliphist
    awww hyprpicker hypridle grim slurp
    swappy tesseract tesseract-langpack-est ImageMagick wl-clipboard firefox
    brightnessctl playerctl powerprofilesctl gpu-screen-recorder
    network-manager-applet libnotify upower mpv bc curl
    gnome-keyring jq inotify-tools pulseaudio-utils bluez hyprshutdown timeshift fzf gnome-font-viewer squashfs-tools cargo pam-devel pipewire-utils zenity
    gstreamer1-plugins-good pipewire-gstreamer
    fish ranger python3 python3-pillow python3-numpy python3-gobject unzip liberation-sans-fonts adwaita-sans-fonts
)

# Print the required commands that are not on PATH, one per line.
deps_missing_required() {
    local dep
    for dep in "${DEPS_REQUIRED[@]}"; do
        command -v "$dep" >/dev/null 2>&1 || echo "$dep"
    done
}

# Exit 0 when python3 can import PyGObject (idle inhibit helpers need it).
deps_have_pygobject() {
    python3 -c 'import gi' >/dev/null 2>&1
}
