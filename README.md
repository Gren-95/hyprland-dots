# hyprland-dots

A Hyprland desktop with a Quickshell bar, launcher, notifications and popups
in the Tailwind Stone palette, and a native settings app for all of it.

[![lint](https://github.com/Gren-95/hyprland-dots/actions/workflows/lint.yml/badge.svg)](https://github.com/Gren-95/hyprland-dots/actions/workflows/lint.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Fedora / Nobara](https://img.shields.io/badge/distro-Fedora%20%2F%20Nobara-51A2DA?logo=fedora&logoColor=white)](docs/INSTALL.md)
[![Hyprland](https://img.shields.io/badge/Hyprland-0.57%2C%20Lua%20config-58E1FF)](config/hypr/MODULES.md)
[![Quickshell](https://img.shields.io/badge/shell-Quickshell-f97316)](config/quickshell/DESIGN.md)
[![Settings app](https://img.shields.io/badge/settings%20app-Rust%20%2B%20iced-dea584?logo=rust&logoColor=white)](apps/settings/README.md)

**[Try it in your browser](https://gren-95.github.io/hyprland-dots-demo/)**: the bar, launcher and popups as a live demo, the [settings app](https://gren-95.github.io/hyprland-dots-demo/settings.html) with every real setting, and a [picture gallery](https://gren-95.github.io/hyprland-dots-demo/gallery.html).

![Desktop Screenshot](https://gren-95.github.io/hyprland-dots-demo/images/desktop.png)

## Quick start

```bash
bash <(curl -fsSL https://raw.githubusercontent.com/Gren-95/hyprland-dots/main/dots.sh) install
```

It clones the repo to `~/dotfiles` and runs the setup: packages, font,
symlinks and services. Then open `settings` for everything else and
<kbd>Super</kbd>+<kbd>F1</kbd> for the key binds. More in [Setup](#setup).

## Gallery

The top bar (always visible):

![Bar](https://gren-95.github.io/hyprland-dots-demo/images/bar.png)

Modals reachable from keybindings or the bar:

<table>
  <tr>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/spotlight.png" width="100%"/><br><strong>Launcher</strong><br>apps, settings, actions, calculator<br><kbd>Super</kbd>+<kbd>R</kbd></td>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/clipboard.png" width="100%"/><br><strong>Clipboard</strong><br>history with thumbnails<br><kbd>Super</kbd>+<kbd>V</kbd></td>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/quickactions.png" width="100%"/><br><strong>Quick Actions</strong><br>microphone, screenshot, record, color picker<br><kbd>Super</kbd>+<kbd>A</kbd></td>
  </tr>
  <tr>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/network.png" width="100%"/><br><strong>Bluetooth</strong><br>paired devices, scan, pairing<br><kbd>Super</kbd>+<kbd>Shift</kbd>+<kbd>B</kbd></td>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/sound.png" width="100%"/><br><strong>Sound</strong><br>output and input devices, app volumes<br><kbd>Super</kbd>+<kbd>S</kbd></td>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/power.png" width="100%"/><br><strong>Power</strong><br>battery, profile, backlight, session<br><kbd>Super</kbd>+<kbd>Shift</kbd>+<kbd>E</kbd></td>
  </tr>
  <tr>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/systemmonitor.png" width="100%"/><br><strong>System Monitor</strong><br>btop-style graphs: CPU, GPU, memory, network, disks, processes<br><kbd>Super</kbd>+<kbd>M</kbd></td>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/daypanel.png" width="100%"/><br><strong>Day Panel</strong><br>calendar, events, quiet toggles, media, notifications<br><kbd>Super</kbd>+<kbd>N</kbd> / <kbd>Super</kbd>+<kbd>D</kbd></td>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/keybinds.png" width="100%"/><br><strong>Key binds</strong><br>search, filter, run, rebind (settings app)<br><kbd>Super</kbd>+<kbd>F1</kbd></td>
  </tr>
  <tr>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/wallpaper.png" width="100%"/><br><strong>Wallpaper Deck</strong><br>hold <kbd>Super</kbd>, tap <kbd>W</kbd> to deal, release to apply</td>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/toast.png" width="100%"/><br><strong>Notification Toast</strong><br>auto-shown on incoming notification</td>
  </tr>
</table>

### Settings app

Every option of the shell and of Hyprland in one native app (Rust, iced):
network, Bluetooth, sound, displays (drag monitors into place), camera (with a
live tester), appearance, accessibility, windows and window rules, the bar,
date and time, notifications, power and lock, privacy, Flatpak app
permissions, users and fingerprints, updates and Timeshift snapshots,
background and optional services, syncs, and the laptop's firmware (BIOS)
settings, with search, the list of everything you changed (in About) and
export/import. Settings for hardware the machine lacks do not show. The
keyboard reaches everything: Tab or the arrows move, Left and Right change,
Alt and the arrows switch panels, Ctrl+L jumps to any setting. Open it from
the launcher, `settings`, or `settings -p <panel>` for one panel.

<table>
  <tr>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/settings-appearance.png" width="100%"/><br><strong>Appearance</strong><br>accent, dark or light, themes, fonts</td>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/settings-displays.png" width="100%"/><br><strong>Displays</strong><br>monitors to scale, resolution, refresh rate, night light</td>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/settings-accessibility.png" width="100%"/><br><strong>Accessibility</strong><br>text size, contrast, zoom, motion</td>
  </tr>
  <tr>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/settings-sound.png" width="100%"/><br><strong>Sound</strong><br>devices, volume, speaker and microphone tests</td>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/settings-camera.png" width="100%"/><br><strong>Camera</strong><br>cameras in use, live test, mirror, picture size</td>
    <td align="center" width="33%" valign="top"><img src="https://gren-95.github.io/hyprland-dots-demo/images/settings-services.png" width="100%"/><br><strong>Services</strong><br>tabs: login apps, default apps, syncs, services</td>
  </tr>
</table>

More in [`apps/settings/README.md`](apps/settings/README.md).

### Lock screen

The lock screen (<kbd>Super</kbd>+<kbd>L</kbd>): clock, now playing, weather, battery and power buttons over the blurred wallpaper. An enrolled finger unlocks it too, at the same time as the password:

![Lock screen](https://gren-95.github.io/hyprland-dots-demo/images/lockscreen.png)

### Laptop hardware

What the dots use when the machine has it, each shown only with the hardware:

- Fingerprint reader: enroll fingers in Users, unlock the lock screen and answer password prompts. The GDM login screen takes the password only, because only the password unlocks the keyring
- Light sensor: automatic screen brightness and keyboard light that learn from your own changes
- Firmware settings (Dell, through the kernel): battery charging mode, keyboard light timeouts, Fn lock, wake options
- Fan modes the firmware offers beyond the three power profiles (Cool) in the power menu
- Thunderbolt: allow docks once or always, with a toast when one waits
- Webcam on IPU6 laptops whose IR sensor has no kernel driver yet: fixed by a DKMS module ([`system/dkms/ipu-bridge-noir`](system/dkms/ipu-bridge-noir/README.md))

> [!TIP]
> Use `dots.sh setup` for automated installation, or the other `dots.sh` commands for managing symlinks.

> [!NOTE]
> Built on Nobara 44 with Hyprland 0.57.2 and Quickshell 0.3.2. The Hyprland
> config is Lua and uses the `layers` category added in 0.57, so it needs
> Hyprland 0.57+. Some commands are Fedora/Nobara specific.

## Documentation

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — how Hyprland, Quickshell, scripts, and cron fit together
- [`docs/KEYBINDS.md`](docs/KEYBINDS.md) — flat keybind reference (live viewer: `Super+F1`)
- [`docs/INSTALL.md`](docs/INSTALL.md) — dependencies and manual setup
- [`docs/CONFIGURATION.md`](docs/CONFIGURATION.md) — wallpapers, idle timeout, default apps, OSD, screen recording, wayvnc
- [`docs/DAEMONS.md`](docs/DAEMONS.md) — background daemons and the config hot-reload
- [`docs/SERVICES.md`](docs/SERVICES.md) — scheduled jobs, Immich, Jellyfin, WinApps
- [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md) — lint checks and the pre-commit hook
- [`config/quickshell/DESIGN.md`](config/quickshell/DESIGN.md) — QML widget conventions and recipes
- [`config/scripts/README.md`](config/scripts/README.md) — per-script breakdown (what runs when)
- [`apps/settings/README.md`](apps/settings/README.md) — the settings app: every panel and what it changes
- [`apps/upi/README.md`](apps/upi/README.md) — `upi`, the updater: check, snapshot, update every package source
- [unreel](https://github.com/Gren-95/unreel) — `unreel`, the media player for videos, music and background music
- [`apps/type/README.md`](apps/type/README.md) — `dots-type`, which types text into the focused window (the clipboard popup's type button)
- [`config/hypr/MODULES.md`](config/hypr/MODULES.md) — what each `config/hypr/modules/*.lua` owns

## Setup

### One-command Install (Recommended)

```bash
bash <(curl -fsSL https://raw.githubusercontent.com/Gren-95/hyprland-dots/main/dots.sh) install
```

This will clone the repo to `~/dotfiles` and run the setup script automatically.

Dependencies, manual setup and the Firefox profile step are in [`docs/INSTALL.md`](docs/INSTALL.md).

After install, open the settings app (`settings`) for wallpapers, displays and everything else, and `Super+F1` for keybinds; [`docs/CONFIGURATION.md`](docs/CONFIGURATION.md) covers the files behind them.

## Dotfiles Manager

```bash
./dots.sh setup           # First-time install: packages, font, symlinks, units (--yes: unattended)
./dots.sh status          # Check all symlink states
./dots.sh backup          # Create symlinks (backs up existing dirs)
./dots.sh backup --dry-run  # Preview without making changes
./dots.sh fix             # Fix broken or inconsistent symlinks
./dots.sh undo            # Restore backups and remove symlinks
./dots.sh prune           # Remove dangling ~/.config symlinks into this repo
./dots.sh units           # Install the systemd user units (daemons enabled, Jellyfin timer not)
```

`./dots.sh install` is the curl one-liner above; `./dots.sh --help` lists every option.
