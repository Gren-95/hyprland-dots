# dots-sessiond

The session daemon of the dots. It replaced four bash scripts that ran as separate processes and polled or wrapped CLI
monitors (`battery-notify.sh`, `power-auto.sh`, `bt-audio-recover.sh`, `dotwatch.sh`) with one event-driven Rust process
(`zbus` 5, `tokio`, `inotify`, `wayland-client`), and it replaced hypridle. No GUI: it listens to D-Bus, the sound
server, the config folder and the compositor's idle timers, and shows desktop notifications.

Design: `docs/superpowers/specs/2026-12-08-sessiond-design.md`. The scripts were the behavioural reference: same
notification texts, urgency, icons and replace keys.

## Running

```bash
dots-sessiond --version     # prints "dots-sessiond <version>"
dots-sessiond               # same as `dots-sessiond run`: starts the watchers and runs until the session ends
dots-sessiond power-once    # applies the power profile policy once and exits (the settings app runs it after a change)
dots-sessiond fix-audio bluez_card.CC_22_FE_32_52_E4   # switches a sound card off and back on (the Sound flyout runs it)
dots-sessiond gamemode toggle|on|off|status|feral     # game mode (Super+Shift+G, the bar, the settings app's Gaming panel)
dots-sessiond sync status all                          # "immich=0|1 jellyfin=0|1 onedrive=0|1"
dots-sessiond sync status|toggle|enable|disable immich|jellyfin|onedrive
dots-sessiond sync schedule immich "*/30 * * * *"      # cron for Immich; an OnCalendar expression for the timers
dots-sessiond night toggle|on|off|status|resume|apply  # night light (Super+Ctrl+N, Displays in the settings app)
dots-sessiond hold [--with-parent] <app> <reason>     # holds an idle inhibitor while it runs (lib/inhibit.sh, idle-inhibit-hold.sh)
dots-sessiond media next|previous|play-pause|stop     # the media keys, over MPRIS: to the playing player, else the first
dots-sessiond notify [-u U] [-a app] [-i icon] [-k key] [-t ms] <title> [body]   # a notification (lib/notify.sh)
dots-sessiond watch-dir <dir>                          # prints each file written or moved into dir (Quickshell's settings store)
```

`hold`, `media`, `notify` and `watch-dir` replaced the Python inhibitor helper, playerctl, notify-send and
inotifywait. `hold` keeps its inhibitor while it runs and registers it again when dots-sessiond (the ScreenSaver
provider) restarts; with `--with-parent` it also ends when the process that started it ends. `notify`'s `-k` is the
replace key: notifications with the same key replace each other.

`gamemode`, `sync` and `night` replaced `gamemode.sh`, `sync-toggle.sh` and `night.sh` with the same arguments, output and exit status (2
for wrong arguments).

`run` ends, with a message on stderr and exit status 1, only when the session cannot be set up (a bus that cannot be
reached, no `HOME`); systemd starts it again (`Restart=on-failure`, `RestartSec=5`; five starts within a minute leave the
unit failed instead). Each watcher that fails later says what failed on stderr and starts again every 5 s by itself:
UPower restarting or a call to it timing out around a resume (the battery watcher remembers what it warned about, so it
does not warn twice), the sound server going away, inotify having no instance or watch left. So a failure that stays
does not restart the other watchers with it. A power profile that cannot be set is reported on stderr and tried again at
the next change. A lost bus connection is not mended this way: its watchers fail every 5 s until the session ends or
`restart.sh` restarts the unit.

`dots.sh setup` builds it and installs it to `~/.local/bin/dots-sessiond` (a required step: the settings app runs
`dots-sessiond power-once` too) and installs and enables `share/systemd/user/dots-sessiond.service`, which starts with the
graphical session and is restarted by `restart.sh` (Super+B). `doctor.sh` checks that it runs. `dots.sh units` removes
the `battery-notify`, `power-auto` and `bt-audio-recover` units it replaced and starts it in their place.

## What it does

### Battery warnings

UPower's display device (`/org/freedesktop/UPower/devices/DisplayDevice` on the system bus) is read once at the start
and again on every `PropertiesChanged` signal. While it is `Discharging`:

| Percentage | Notification |
|---|---|
| at or below `battery-warn-pct` (critical) | `Battery Critical`, "N% remaining — plug in now!", urgency critical, icon `battery-caution` |
| at or below `battery-low-pct` | `Battery Low`, "N% remaining", urgency normal, icon `battery-low` |

Each is shown once per time the battery is run down: when the display device is in any other state (charging, full,
"not charging" at a charge threshold, unknown) both warnings are armed again. Both notifications use the replace key
`battery`, so the newer one takes the place of the older. A battery that falls past both levels at once gets the critical
warning only: unlike the script, the low warning does not follow it and replace it. The percentage is rounded, as the
shell's battery icon rounds it. `Notifications.qml` dismisses both notifications when power is back.

### Power profile

power-profiles-daemon is put on the profile the policy gives, at the start and on every UPower `PropertiesChanged`
signal of the display device (the charger plugged in or out, the percentage moved), and by `power-once`:

| Power source | Profile |
|---|---|
| charger (anything but the two states below) | `power-on-ac` |
| battery (`Discharging` or `Pending discharge`), percentage below `power-saver-below` | `power-saver` |
| battery, otherwise | `power-on-battery` |

The percentage is cut to a whole number, not rounded, so 29.9% is below 30. A `power-saver-below` of 0 turns the saver
off. Nothing is set when the profile already is the wanted one. Game mode pins the performance profile: while
`$XDG_RUNTIME_DIR/gamemode` says `on`, nothing is switched (`dots-sessiond gamemode` puts the old profile back when it ends).
After a switch a low-urgency notification says "Switched to Performance", "Balanced" or "Power Saver" (title `Power`,
icon `power-profile-<profile>-symbolic`, replace key `power-profile`).

The profile is set on `org.freedesktop.UPower.PowerProfiles`, or on `net.hadess.PowerProfiles` where that is the only
name power-profiles-daemon has.

### Bluetooth audio

A headset can connect and still sit on the card profile `off` (seen with AirPods after a reconnect): the device says
connected, but PipeWire has no output for it. `pactl subscribe` is followed; 5 s after the last card event (`new` or
`change` on a card), and 5 s after the start, `pactl --format=json list cards` is read. Every card named `bluez_card.*`
that is `connected` (`api.bluez5.connection`) and on the `off` profile gets `pactl set-card-profile <card> a2dp-sink`,
and a low-urgency notification (title `Bluetooth audio`, icon `bluetooth`, replace key `bt-audio-recover`) says
"<device description> had no audio profile, switched to A2DP" (the card name when it has no description). A burst of
events causes one check after the last. Setting the profile is itself a card event, so the next check finds nothing.

### Fix audio

`dots-sessiond fix-audio <card>` is what the Sound flyout runs for its round Fix audio button (and `F` on a Bluetooth
output row), the same Fix audio as in the settings app. It finds the card in `pactl --format=json list cards`, reads its
active profile, sets `off` with `pactl set-card-profile`, waits 1 s and sets the profile back. That brings back a
headset that is connected but silent. A card that already is on `off` gets `a2dp-sink`, the profile the recovery above
would pick. It works on its own, whether or not the daemon runs, and says nothing on success.

Exit status 0 means the profile is back. Status 1 comes with one line on stderr: the card is not in the list, has no
active profile, `pactl` cannot be run or answers with no card list, or setting a profile failed (for example
`dots-sessiond: card bluez_card.00_11_22_33_44_55 not found`); no argument prints the usage. The card's output is gone
while it is off, so the flyout keeps a stand-in row for the device until the command ends.

### Idle

What hypridle did (`idle.rs`, `idle_notify.rs`, `screensaver.rs`, `logind.rs`):

| When | What runs | When the user is back |
|---|---|---|
| `$dim_after` s idle | `brightnessctl -s set 10`; `brightnessctl -s -d '*::kbd_backlight' set 0` | `brightnessctl -r` (both devices) |
| `$lock_after` s idle | `loginctl lock-session` | |
| `$screen_off_after` s idle | `hyprctl dispatch 'hl.dsp.dpms("off")'` | DPMS on, `brightnessctl -r` |
| `$suspend_after` s idle | `systemctl suspend` | |
| `loginctl lock-session` (Super+L, the lid, the lock step) | `bash ~/.config/scripts/lock-screen.sh` | |
| before sleep (logind delay inhibitor) | `loginctl lock-session` | |
| after sleep | DPMS on, `brightnessctl -r`, `systemctl --user restart wireplumber` | |

The times are the `$name = seconds` lines of `config/hypr/idle.conf` (0 turns a step off); the settings app edits them
and the config watch hands a saved file to the idle timers at once. The timers are Wayland `ext-idle-notify` ones, so
Wayland idle inhibitors (a browser video) hold them off too. They are also held off while a program holds
`org.freedesktop.ScreenSaver` `Inhibit` (provided here: Quickshell's IdleService for Stay Awake, media, fullscreen and
Claude Code; game mode; `Super+Shift+I`) or a logind idle inhibitor (`systemd-inhibit --what=idle`, upi). A hold ends
with `UnInhibit` from the same connection or when that connection closes; steps that had run get their resume commands
when a hold starts. Locking before sleep goes on while idle is held.

### Game mode

`dots-sessiond gamemode on` does, each when its `gamemode-*` setting (settings app, Gaming) is not 0:

| Setting | On | Off puts back |
|---|---|---|
| `gamemode-effects` | `hyprctl eval`: animations, blur, shadows, gaps and rounding off | `hyprctl reload` |
| `gamemode-performance` | the performance power profile (power-profiles-daemon over D-Bus) | the profile from before |
| `gamemode-syncs` | the syncs that are on switched off, a running OneDrive sync ended | the syncs it switched off |
| `gamemode-night` | night light off when it was on | night light on |
| `gamemode-awake` | an idle inhibitor (the holder of `scripts/lib/inhibit.sh`) | the holder ended |
| `gamemode-docker` | running Docker containers paused | those containers unpaused |
| `gamemode-hugepages` | transparent huge pages `always` (needs `system/tmpfiles.d/90-dots-thp.conf`) | the mode from before |

State is `$XDG_RUNTIME_DIR/gamemode`: `off`, or `on <profile before>`; Quickshell (GameModeService.qml: bar, Do Not
Disturb, Tailscale) and the power watcher read it. What was paused is `$XDG_RUNTIME_DIR/gamemode.paused`, one
`key=value` per line, so only that is resumed. A notification says On or Off. `gamemode feral` writes
`~/.config/gamemode.ini` (Feral GameMode runs `dots-sessiond gamemode on|off` for games started with `gamemoderun`)
when `gamemode-feral` is 1, and removes it when it wrote it; the settings app runs it when that setting changes.

### Sync

`dots-sessiond sync` switches the background syncs. Immich runs from the user's crontab: the line after a
`# QSSYNC:immich` marker (added, switched off, on first use) is commented out while it is off. Jellyfin and OneDrive run
from Persistent user timers (`jellyfin-sync.timer`, `onedrive-sync.timer`), enabled or disabled with `--now`; their
`schedule` is a drop-in `<timer>.d/schedule.conf`. Switching tells Quickshell (`qs ipc call status refresh`). Without
`crontab`, changing the Immich sync shows a notification instead.

### Night light

`dots-sessiond night` runs hyprsunset with the Displays panel's `night-temperature` (default 4000 K). With
`night-schedule` 1 it writes `~/.config/hypr/hyprsunset.conf` (normal colour from `night-to`, warm from `night-from`,
default 07:00 and 21:00) and hyprsunset changes the colour by itself at those times. `resume` (restart.sh, at login)
quietly starts a scheduled night light; `apply` (the settings app, after a `night-*` setting changed) restarts a running
one with the new settings. Without hyprsunset, `toggle`, `on` and `off` say so in a notification.

### Thunderbolt

What `thunderbolt.sh watch` did, over bolt's D-Bus API instead of `boltctl monitor`: when a device is added
(`DeviceAdded`) or a remembered one changes to `connected`, it waits 2 s (bolt allows what it allows on its own by then)
and reads the device's status. A device still `connected` or `auth-error` gets a notification "Thunderbolt device not
allowed" / "<vendor> <name> works once you allow it" (key `thunderbolt-<uid>`) whose Open settings button runs
`~/.local/bin/settings -p thunderbolt`. Without a Thunderbolt controller (`/sys/bus/thunderbolt/devices/domain*`) or
without bolt it says so once and watches nothing.

### Config watch

inotify on `~/.config/hypr` and `~/.config/gtk-3.0` (the dots' symlinks into the repo) and the folders below them. A
file saved, moved in (how most editors save) or created there is looked at as a path below `~/.config`:

| Path | Action |
|---|---|
| `hypr/hyprland*.lua`, `hypr/modules/*` (the `*` also matches slashes) | `hyprctl reload` |
| `hypr/idle.conf` | the idle steps take the new times (see Idle) |
| `gtk-3.0/gtk.css` | notification `GTK CSS updated` / "Restart GTK apps to apply changes" (low urgency, icon `preferences-desktop-theme`, key `dotwatch-gtk`) |

Each of the three runs at most once in two seconds; a request refused by that does not start a new wait. `hyprctl` and
the idle timers need the Wayland and Hyprland environment, which `restart.sh` imports into the systemd user manager before it
restarts the unit. A folder that does not exist, or that cannot be watched or read, is reported and skipped, and the rest
is watched all the same. Unlike `dotwatch.sh` it does not watch the rest of the
config folder, where nothing acted on a change.

## Settings

Read from the settings store, `~/.config/quickshell/settings/<file>`, on every decision, so a change in the settings
app counts at once. The value is the first line of the file; a missing, empty or invalid file is the default
(`config/scripts/lib/settings.sh` has the same rules). A number is digits only, 0 to 99; a choice is one of its
values, spelled exactly.

| File | Default | Meaning |
|---|---|---|
| `battery-low-pct` | `20` | Percentage of the low warning |
| `battery-warn-pct` | `10` | Percentage of the critical warning |
| `power-on-ac` | `performance` | Profile on the charger: `performance`, `balanced` or `power-saver` |
| `power-on-battery` | `balanced` | Profile on the battery, same values |
| `power-saver-below` | `30` | Power saver on the battery below this percentage; 0 is never |

## Notifications

Sent over `org.freedesktop.Notifications` on the session bus as app `hyprland-dots`. Like `notify-send` does against
Quickshell's server, the icon travels in the `image-path` hint, the replace key in `x-canonical-private-synchronous`
and the urgency in `urgency`; the timeout is the server's.

## Debugging

- Everything the daemon says goes to stderr or stdout (`dots-sessiond: ...`, one line per reload), so
  `journalctl --user -u dots-sessiond`, or the terminal when run by hand.
- To see a warning without draining the battery, run the daemon against a private pair of buses with a fake UPower: a
  `dbus-daemon --session --address=unix:path=...` for each of `DBUS_SYSTEM_BUS_ADDRESS` and `DBUS_SESSION_BUS_ADDRESS`,
  `org.freedesktop.UPower` (a display device that you change and announce with `PropertiesChanged`),
  `org.freedesktop.UPower.PowerProfiles` and `org.freedesktop.Notifications` owned on them, and `HOME` and
  `XDG_RUNTIME_DIR` pointing at folders with the settings files, a `gamemode` file and a `.config/hypr`; put stand-ins
  for `pactl`, `hyprctl`, `pkill` and `systemd-run` first in `PATH` to see what it would run.

## Building

```bash
cargo test --locked --manifest-path apps/sessiond/Cargo.toml
cargo build --release --locked --manifest-path apps/sessiond/Cargo.toml
```
