# dots-sessiond (issue #280)

Date: 2026-12-08 · Status: approved by the owner (2026-12-08)

## Why

Four bash scripts run as separate processes and poll or wrap CLI monitors:
`battery-notify.sh` (sleep 60 loop), `power-auto.sh` (`upower --monitor-detail`),
`bt-audio-recover.sh` (`pactl subscribe` + `jq`), `dotwatch.sh` (`inotifywait`).
One Rust session daemon replaces them, event-driven, in one process.

## Behaviour (the scripts are the reference — same behaviour, same notification texts and ids)

- **Battery warnings**: on battery (`Discharging`), warn once at `battery-low-pct`
  (default 20) and once at `battery-warn-pct` (critical, default 10); reset both
  when not discharging. Same urgency, icon and text as `battery-notify.sh`.
- **Power profile**: `power-on-ac` [performance] on AC, `power-on-battery`
  [balanced] on battery, `power-saver` below `power-saver-below` % [30; 0 = off];
  read the settings on every decision; same notifications/behaviour as
  `power-auto.sh`. `dots-sessiond power-once` applies the policy once and exits
  (replaces `power-auto.sh once`, called by the settings app after a change).
- **Bluetooth audio**: on card events, wait 5 s for WirePlumber to settle; any
  `bluez_card.*` connected but on profile `off` → `a2dp-sink`, notify as today.
- **Config watch**: as `dotwatch.sh` — Hyprland config reload, hypridle restart,
  gtk.css notification, 2 s cooldown per kind; same watched paths.

## How

- `apps/sessiond`, binary `dots-sessiond`, `~/.local/bin/dots-sessiond`.
- Dependencies: `zbus` 5 (tokio), `tokio`, `serde`, `serde_json`, `inotify`
  (owner-approved 2026-12-08). Nothing else.
- UPower and power-profiles-daemon over D-Bus (system bus); notifications over
  `org.freedesktop.Notifications` (session bus) with the same app name/ids the
  scripts' `lib/notify.sh` uses; PipeWire cards via a `pactl subscribe` child and
  `pactl --format=json list cards` (no `jq`); file changes via `inotify`.
- Settings store: `~/.config/quickshell/settings/<file>`, first line, missing or
  invalid → default (same rules as `config/scripts/lib/settings.sh`).
- One systemd user unit `dots-sessiond.service` replaces `battery-notify`,
  `power-auto` and `bt-audio-recover` units; `restart.sh` stops starting
  `dotwatch.sh` and reports `dots-sessiond`; setup builds/installs it (required
  step) and enables the unit; old units are disabled/removed by setup; doctor
  checks it runs. The four scripts are deleted.

## Testing

Unit tests for every decision (warning thresholds and reset, profile policy,
stuck-card selection from `pactl` JSON, cooldown, path → action mapping,
settings parsing). Manual: run the daemon, check `power-once`, check a config
save reloads Hyprland.
