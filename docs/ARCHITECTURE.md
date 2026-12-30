# Architecture

Bird's-eye view of how the pieces fit together. For widget-level detail see
`config/quickshell/DESIGN.md`; for keybinds see `docs/KEYBINDS.md`; for scripts see
`config/scripts/README.md`.

## The stack

```
┌─────────────────────────────────────────────────────────────┐
│                       Hyprland                              │
│  (Wayland compositor — owns windows, workspaces, keybinds)  │
└────┬─────────────────┬──────────────────┬───────────────────┘
     │ exec-once       │ keybinds         │ wl-* protocols
     │                 │ (global)         │
     ▼                 ▼                  ▼
┌──────────┐    ┌──────────────┐    ┌─────────────────────────┐
│ scripts  │    │  Quickshell  │    │  System services        │
│ (daemons │◄───┤  (bar, OSD,  │◄───┤  PipeWire, NetworkMgr,  │
│  & one-  │    │   notifs,    │    │  UPower, Bluetooth,     │
│  shots)  │    │   modals)    │    │  polkit, DBus           │
└────┬─────┘    └──────────────┘    └─────────────────────────┘
     │                  ▲
     │                  │ DBus / IPC
     └──────────────────┘
       dots-sessiond notify,
       cron schedules
```

## Boot sequence

1. User logs into Hyprland.
2. Hyprland loads `hyprland.lua`, which requires the `modules/*.lua` files (and `hyprland-gui.lua` last for HyprMod overrides).
3. `autostart.lua` fires `config/scripts/restart.sh`, which orchestrates every
   userspace service.
4. `restart.sh` starts in sequence: gnome-keyring, xdg-desktop-portal,
   Quickshell, awww-daemon and cliphist. It restarts the
   session daemons that run as systemd user units (`dots-sessiond`, and
   librepods when installed). Logs OK/FAILED per step.
5. Quickshell loads `~/.config/quickshell/shell.qml` (a symlink into the dots
   repo) and renders the bar + every modal as hidden overlays.

## What lives where

| Layer | What it owns |
|---|---|
| **Hyprland compositor** | Window layout, workspaces, keyboard input, layer-shell protocol. |
| **`config/scripts/`** | One-shot actions (screenshot/record/wallpaper/music). All notifications go through `config/scripts/lib/notify.sh`. |
| **`dots-sessiond`** | The session daemon ([`apps/sessiond`](../apps/sessiond/README.md), a systemd user unit): battery warnings, power profile, Bluetooth audio recovery and the config reload, from D-Bus, the sound server and inotify. |
| **Quickshell** | Bar, popups, OSDs, notification daemon (replaces swaync), launcher (replaces rofi), polkit agent (replaces hyprpolkitagent). State for the bar's interactive bits (audio, brightness, BT) comes from `Quickshell.Services.*` modules talking directly to PipeWire / BlueZ / UPower / etc. Wi-Fi, wired, VPN and Tailscale are the Network flyout's, backed by `dots-net` ([`apps/network`](../apps/network/README.md)), which Quickshell runs and which is also NetworkManager's secret agent (the Wi-Fi password prompt). The screenshot card's Edit opens `dots-annotate` ([`apps/annotate`](../apps/annotate/README.md), replaces swappy). |
| **unreel** | Videos and music, on GStreamer ([its own repo](https://github.com/Gren-95/unreel)). Media keys, the day panel, the lock screen and the idle hold reach it over MPRIS like any other player. `music.sh` runs it without a window for the background music. mpv is still installed, for web addresses and playlist files. |
| **`cron` / systemd timer** | Immich syncs hourly from cron; Jellyfin syncs daily from the `jellyfin-sync.timer` user timer (Persistent, so a missed run happens on the next boot); OneDrive hourly from `onedrive-sync.timer` when switched on, else only by hand. Both are switched on and off by `config/scripts/dots-sessiond sync` from the Sync tab of the settings app's Services panel. |

## Dotfiles plumbing

`~/.config/<item>` is a symlink into this repo for every entry in
`CONFIG_ITEMS` (hypr, kitty, quickshell, scripts, wayvnc, fish, ranger,
btop, mpv, fastfetch, gtk-3.0, gtk-4.0, kdeglobals, immich, jellyfin). One
entry point, `dots.sh`:

- `dots.sh install` — curl bootstrap on a fresh machine: clones the repo to
  `~/dotfiles`, then runs `setup`.
- `dots.sh setup` — first-time install. Installs Fedora packages, creates
  symlinks, prompts for Immich/Jellyfin credentials and the Immich schedule.
- `dots.sh backup` / `undo` / `status` / `fix` / `prune` / `units`
  — symlink and unit management. `CONFIG_ITEMS` in `dots.sh` is the single
  source of truth for which configs get symlinked.

## Hot reload

`dots-sessiond` ([`apps/sessiond`](../apps/sessiond/README.md)) watches `~/.config/hypr` and `~/.config/gtk-3.0` with inotify and, on file change:

- `config/hypr/hyprland*.lua` or `config/hypr/modules/*` → `hyprctl reload`
- `config/hypr/idle.conf` → new idle times for dots-sessiond
- `config/gtk-3.0/gtk.css` → notify (changes apply next GTK app launch)

Quickshell auto-watches its own QML files — edits to `config/quickshell/*.qml` are
picked up automatically (sometimes a SIGTERM + restart is needed if the file
watcher missed an atomic write).

## Cross-app communication

| From | To | Mechanism |
|---|---|---|
| Hyprland keybind | Quickshell modal | `hl.dsp.global("quickshell:<name>")` in keys.lua → `GlobalShortcut { name: "<name>" }` (Shortcuts.qml) |
| Scripts | User | `lib/notify.sh notify` → `dots-sessiond notify` → notification daemon (Quickshell) |
| Quickshell | Scripts | `Process { command: ["bash", Paths.scripts + "/<x>.sh"] }` + `startDetached()` (Process does not expand `~`) |
| Quickshell | Hyprland | `Hypr.dispatch("<cmd>")` singleton (wraps `hyprctl dispatch`) |
| Cron / user timer | Sync | Hourly `bash ~/.config/scripts/immich-sync.sh` from cron; daily `jellyfin-sync.timer` |
| Settings app ↔ sync state | — | `services-status.sh` read by the settings app (Services, Sync); toggles call `dots-sessiond sync` |

## See also

- `config/quickshell/DESIGN.md` — QML widget conventions, primitives, recipes
- `config/scripts/README.md` — per-script breakdown
- `docs/KEYBINDS.md` — flat keybind reference
- `config/hypr/MODULES.md` — what each `config/hypr/modules/*.lua` does
- `README.md` — install, dependencies, screenshots
