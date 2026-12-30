#!/bin/bash
# deps.sh — single source of truth for the commands the dotfiles depend on.
# Used by dots.sh setup (install) and doctor.sh (verify).
#
# Source it:
#   source "<repo>/scripts/lib/deps.sh"
#
# DEPS_REQUIRED   commands that must exist for the session to work
# DEPS_OPTIONAL   commands only some scripts/features need
# DEPS_DNF        dnf packages that provide DEPS_REQUIRED
#
# Derived from the commands scripts/*.sh and hypr/modules/*.lua actually run.
# shellcheck disable=SC2034  # arrays are consumed by the sourcing script

DEPS_REQUIRED=(
    hyprland hyprctl qs kitty nautilus awww awww-daemon hyprpicker
    grim slurp wl-copy wl-paste cliphist tesseract convert magick
    firefox brightnessctl powerprofilesctl upower mpv
    gpu-screen-recorder gnome-keyring-daemon nmcli
    busctl gsettings jq curl pactl wpctl bluetoothctl python3 fish ranger
    hyprshutdown timeshift fzf
)

DEPS_OPTIONAL=(
    wayvnc               # scripts/wayvnc-toggle.sh
    tailscale            # wayvnc binding address
    hyprsunset           # dots-sessiond night
    unzip                # scripts/extract.sh, share/thumbnailers/3mf.thumbnailer
    gnome-thumbnail-font # font thumbnails, also share/thumbnailers/woff2.thumbnailer
    expect               # scripts/ledvance.sh
    immich               # scripts/immich-sync.sh
    crontab              # dots-sessiond sync (immich schedule)
    docker               # scripts/games-browser-toggle.sh, winvm-toggle.sh, dots-sessiond gamemode
    evtest               # quickshell/SuperWatch.qml (falls back to a timer without it)
    zoxide               # fish/config.fish (skipped when missing)
    disktree             # scripts/disktree.sh, fish disktree function
    unsquashfs           # share/thumbnailers/appimage-thumbnailer (AppImage icons)
    cargo                # apps/settings, apps/lockscreen (dots.sh setup builds them)
    pw-dump              # apps/settings Sound panel
    gst-launch-1.0       # apps/settings Camera tester (with pipewire-gstreamer)
    zenity               # apps/settings folder chooser (Browse buttons), unreel (Open files)
    fprintd-list         # fprintd: fingerprints (settings Users panel, dots-lock unlock)
    monitor-sensor       # iio-sensor-proxy: automatic screen and keyboard light
    boltctl              # bolt: Thunderbolt devices (settings Privacy)
    onedrive             # scripts/onedrive-sync.sh (manual OneDrive sync, Services Sync tab)
    speedtest-cli        # Network flyout speed test
    darkly               # Qt widget style (hyprqt6engine.conf); Terra repo, not Fedora; Fusion without it
)

DEPS_DNF=(
    hyprland hyprland-devel quickshell kitty nautilus cliphist
    awww hyprpicker grim slurp
    tesseract tesseract-langpack-est ImageMagick wl-clipboard firefox
    brightnessctl powerprofilesctl gpu-screen-recorder
    network-manager-applet upower mpv curl
    gnome-keyring jq pulseaudio-utils bluez hyprshutdown timeshift fzf gnome-font-viewer squashfs-tools cargo pam-devel pipewire-utils zenity
    gstreamer1-plugins-good pipewire-gstreamer
    gstreamer1-plugins-base gstreamer1-plugins-bad-free gstreamer1-plugin-libav libass # unreel
    fish ranger python3 python3-pillow python3-numpy unzip liberation-sans-fonts adwaita-sans-fonts
)

# Print the required commands that are not on PATH, one per line.
deps_missing_required() {
    local dep
    for dep in "${DEPS_REQUIRED[@]}"; do
        command -v "$dep" >/dev/null 2>&1 || echo "$dep"
    done
}
