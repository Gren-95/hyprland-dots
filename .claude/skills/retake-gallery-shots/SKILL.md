---
name: retake-gallery-shots
description: Retake the README gallery screenshots (images/*.png in the hyprland-dots-demo repo) from the live Quickshell session with config/scripts/gallery-shots.sh. Use after UI changes to a popup, the bar theme, or when asked to refresh, retake or update the gallery pictures.
---

# Retake the README gallery shots

The script is `config/scripts/gallery-shots.sh` (also on PATH as `~/.config/scripts/gallery-shots.sh`). It writes to `images/` of the hyprland-dots-demo repo, cloned next to this one (`git clone https://github.com/Gren-95/hyprland-dots-demo.git` in the same folder), or to `$GALLERY_DIR`. The dots README shows them from https://gren-95.github.io/hyprland-dots-demo/images/.

## Needs

- A live Hyprland + Quickshell session. It cannot run in Docker or over SSH.
- `magick`, `grim`, `hyprctl`, `jq`, `cliphist`, `bluetoothctl`, `dots-sessiond` (its `notify`).

## Run

```bash
~/.config/scripts/gallery-shots.sh --list      # shot names
~/.config/scripts/gallery-shots.sh             # retake every popup shot
~/.config/scripts/gallery-shots.sh sound toast # retake only these
~/.config/scripts/gallery-shots.sh --workspace 9 # on workspace 9 (keep it empty)
```

A busy wallpaper (large text) shows at the crop edges: switch to a calm one
(`awww img ~/Pictures/wallpapers/Blur.jpeg`) for the run and put the old one
back after (`awww query` names it).

Run only the shots affected by the change. Each shot opens a popup through its Quickshell global shortcut, so do not touch the keyboard or mouse while it runs.

## Side effects (warn the user first)

- Switches to an empty workspace, then back to the starting one.
- Replaces the clipboard history with demo entries, then restores it.
- Strips `<Owner>'s ` from Bluetooth device names during capture, then restores them.
- Sends test notifications, so the bell badge count changes.

## After

1. Read each new PNG in the demo repo's `images/` and check: popup fully in frame, no personal content (device names, clipboard text, notification text), no stray windows.
2. Retake any shot that fails the check. Do not commit a shot with personal content.
3. In the demo repo, `git status` should list only the retaken PNGs. Commit them there and push; Pages publishes them.

## Not covered by the script (take by hand)

- `desktop.png`: composed scene with real windows.
- `bar.png`: the bell badge counts every test toast, so take it with no pending notifications.
- `settings-*.png`: the settings app panels, with `apps/settings/scripts/screenshot.sh <panel> <out>`. Crop out the wallpaper folder path (it holds the user name).
- `wallpaper.png`: the deck only deals while Super is held.
- `lockscreen.png`: locking needs the password to get back in. Run `setsid -f bash ~/.config/scripts/lock-screen.sh; sleep 4; grim -o eDP-1 /tmp/lock.png`, unlock, then save it with `magick /tmp/lock.png -resize 1440x -strip ../hyprland-dots-demo/images/lockscreen.png`. Check for personal content (now-playing title, weather location) before committing.
