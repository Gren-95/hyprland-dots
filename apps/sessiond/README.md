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
```

`run` ends, with a message on stderr and exit status 1, only when the session cannot be set up (a bus that cannot be
reached, no `HOME`); systemd starts it again (`Restart=on-failure`, `RestartSec=5`; five starts within a minute leave the
unit failed instead). Each watcher that fails later says what failed on stderr and starts again every 5 s by itself:
UPower restarting or a call to it timing out around a resume (the battery watcher remembers what it warned about, so it
does not warn twice), the sound server going away, inotify having no instance or watch left. So a failure that stays
does not restart the other watchers with it. A power profile that cannot be set is reported on stderr and tried again at
the next change. A lost bus connection is not mended this way: its watchers fail every 5 s until the session ends or
`restart.sh` restarts the unit.

`dots.sh setup` builds it and installs it to `~/.local/bin/dots-sessiond` (a required step: the settings app runs
`dots-sessiond power-once` too) and installs and enables `systemd/user/dots-sessiond.service`, which starts with the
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
`$XDG_RUNTIME_DIR/gamemode` says `on`, nothing is switched (`gamemode.sh` puts the old profile back when it ends).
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
