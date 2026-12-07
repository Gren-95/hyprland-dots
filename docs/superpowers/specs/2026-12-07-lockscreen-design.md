# Lock screen in Rust (replaces hyprlock)

Date: 2026-12-07
Status: draft, waiting for approval (builder check done)

## Why

The fingerprint reader stops working on the hyprlock lock screen after a few
minutes locked and after waking from sleep. The cause is in hyprlock and
libfprint, not in the dots:

- libfprint switches a sensor off after about 3 minutes of continuous
  scanning ("Device disabled to prevent overheating", default model 3 min to
  hot, 9 min cool-down constant). Its clock is `g_get_monotonic_time`, which
  stops during suspend, so a sensor that ran hot before sleep still counts as
  hot for minutes after wake.
- fprintd reports that cut-off as `verify-disconnected`. hyprlock treats that
  as final and never scans again for the rest of the lock.
- hyprlock scans the whole time it is locked, including in front of a dark
  screen, so an idle lock always runs into the cut-off.

Patching hyprlock worked partly and has to be redone on every upstream
change. The owner wants a lock screen of our own instead, in Rust, that looks
exactly like the current one and whose fingerprint handling we control.

## Goals

- A Wayland lock screen (`ext-session-lock-v1`) that replaces hyprlock for
  every way the session locks today: Super+L, hypridle's `lock_cmd`,
  `loginctl lock-session` (lid close, idle timeout, before sleep).
- The same layout, fonts, colours and content as `config/hypr/hyprlock.conf`
  (see "Look" below). The bar is "looks the same side by side" on the laptop
  panel at its normal scale, not a screenshot diff: iced renders text with
  cosmic-text, hyprlock with Pango, so glyph details differ. Sizes are
  hyprlock's numbers in logical pixels; if they read visibly smaller or
  bigger, scale them to match by eye. (Builder's call, recorded.)
- Password unlock through PAM, service `password-auth`, as today.
- Fingerprint unlock that works:
  - right after opening the lid or waking from sleep,
  - after the screen was off for a while,
  - again after an overheat cut-off, as soon as libfprint allows it.
- Password and fingerprint both active at the same time.

## Non-goals

- A redesign. Any visual change beyond matching hyprlock is out of scope.
- Login-screen (greeter) duties. GDM stays.
- Replacing hypridle.

## Anti-goals (failure even if it "works")

- The session is ever left unlocked because the lock screen crashed, failed
  to start or hit an error. Any error path must keep the session locked.
- A typed password waits for a finger scan (the reason hyprlock uses
  `password-auth`, which has no `pam_fprintd`).
- The fingerprint reader is driven harder than libfprint's thermal model
  allows. We pause, we do not defeat it.

## Constraints

- Rust, iced 0.14, same as `apps/settings`. New crate `apps/lockscreen`,
  binary `dots-lock`.
- New dependencies (approved by the owner on 2026-12-07): `iced_sessionlock`
  0.19 (waycrate, targets iced 0.14), `zbus` 5, `pam-client2` 0.5.6 (the
  maintained fork of `pam-client`; the original needs libclang to build).
  `tokio` comes with iced. Any other new crate needs the owner's OK first.
- `iced_sessionlock` 0.19.1 does not compile against `winit-core`
  0.31.0-beta.4; `Cargo.lock` pins `winit-core` and `winit-common` to
  0.31.0-beta.2 (`cargo update -p winit-common --precise 0.31.0-beta.2`),
  and builds use `--locked`.
- Fedora 44, Hyprland with `misc:allow_session_lock_restore = true`.
- Builds and installs like the other apps (`dots.sh` setup step, cargo
  `--release --locked`, binary in `~/.local/bin`).

## Approaches considered

1. **iced + `iced_sessionlock`, fprintd over D-Bus (`zbus`), PAM through
   `pam-client`. Picked.** Same toolkit and style code as the settings app.
   Talking to fprintd directly gives the exact status strings (overheat,
   finger present, no match), so we decide when to scan. Cost: every widget
   is rebuilt by hand. Risk: `iced_sessionlock` is a small project; if it
   breaks we patch or wait.
2. **smithay-client-toolkit with hand-drawn UI.** No third-party lock crate,
   but all text, image and input drawing by hand. Far more code for the same
   screen. Kept only as the escape hatch if option 1's crate fails.
3. **Quickshell `WlSessionLock` + `PamContext`.** Least code and reuses the
   shell's widgets, but not Rust, and the fingerprint would go through
   `pam_fprintd` with fixed 30 s scans and no overheat detail.

## Look (copy of hyprlock.conf)

All monitors show the full layout. Font: Iosevka Nerd Font. Colours: FG
`#fafaf9`, MUTED `#a8a29e`, ACCENT `#ff7a1a`, RED `#ff4d5e`, YELLOW
`#ffc531`, field border `rgba(120,113,108,0.9)`, field fill
`rgba(28,25,23,0.85)`. Text labels have a soft dark shadow.

```
 ☀ 3°  overcast                                            󰁹  87%
 (weather, top-left 56,40)                    (battery, top-right 56,40)

      Monday  ·  07 December                         ( avatar 120 )
      22:41            (clock, 150pt bold)               ghost
      [art] Song title                         [ Password           ]
            Artist                         Or touch the fingerprint reader

                                                     󰤄  󰒲  󰜉  󰐥
```

- **Background**: `~/.config/hypr/lockbg` (symlink set by
  `hyprlock-art.sh`), blurred (2 passes, size 4), brightness 0.55, vibrancy
  0.15. Scaled to cover each output. The blurred copy is made by
  `hyprlock-art.sh` with `magick` (already a dependency) when it picks the
  background, into `~/.cache/dots-lock/background.jpg`; `dots-lock` only
  shows that file. (Builder's call, recorded: no image-processing crate.)
- **Left column**, left edge at x = 140, vertically around the centre:
  - date `%A  ·  %d %B`, ACCENT, 18pt, at +165;
  - clock `HH:MM`, FG bold 150pt, at +50;
  - now playing at -110: album art 64 px with 12 px rounded corners from
    `/tmp/hyprlock-art.jpg`, title (FG 15pt) and artist (MUTED 13pt) to its
    right at x = 224. The whole block is absent when nothing plays.
- **Right column**, right edges at x = -140:
  - avatar `~/.config/hypr/avatar.png`, 120 px circle, 3 px ACCENT ring, at
    +115;
  - user name, FG bold 22pt, at +20;
  - password field 340×56, radius 12, 2 px outline, centred dots, placeholder
    "Password" in MUTED, at -50. Outline turns ACCENT while checking, RED on
    failure with text "<reason>  (<attempts>)" in italics, YELLOW while Caps
    Lock is on;
  - fingerprint line, MUTED 13pt, at -102: empty without a reader or an
    enrolled finger, otherwise the current prompt ("Or touch the fingerprint
    reader", "Reading fingerprint…", "Fingerprint paused, retrying shortly").
- **Corners**: weather top-left, battery top-right (MUTED 14pt, 56 px from the
  edges, 40 px from the top). Bottom-right, 48 px from the bottom, right to
  left 70 px apart: power off (RED 85 %), reboot, hibernate, suspend (MUTED
  20pt). Click runs `systemctl poweroff|reboot|hibernate|suspend`.
- Fade in on lock, fade out on unlock (about 0.4 s, ease-out), as hyprlock.
- Cursor stays visible.

## Data sources

The existing scripts stay the source of truth for now, run on the same
intervals hyprlock used. They already honour the settings app toggles
(`lock-show-media`, `lock-show-weather`, `lock-show-battery`,
`lock-background`) and always exit 0 with clean stderr.

| Item | Source | Interval |
|------|--------|----------|
| date | local clock | 60 s |
| clock | local clock | every minute boundary |
| art | `hyprlock-art.sh --print` (prints the file path) | 3 s |
| title / artist | `hyprlock-status.sh title|artist` | 2 s |
| weather | `hyprlock-weather.sh` (one `<span foreground="#hex">glyph</span>` then plain text) | 600 s |
| battery | `hyprlock-status.sh battery` | 30 s |

`lock-screen.sh` keeps running `hyprlock-art.sh` once before starting the
lock (it also picks the background). The scripts keep their names for now;
renaming them is a later cleanup.

## Authentication

### Password

- PAM service `password-auth`, conversation answers the password prompt only.
- Runs off the UI thread. While it runs, the field shows the "checking"
  outline and ignores input.
- On failure: clear the field, show the PAM error text (or "Authentication
  failed") with the attempt count, RED outline. No lockout of our own; PAM's
  `faillock` applies as usually configured.
- Enter on an empty field does nothing (hyprlock's `ignore_empty_input`).
- The password buffer is overwritten and dropped right after the PAM call.

### Fingerprint (the reason for this project)

Talks to fprintd on the system bus (`net.reactivated.Fprint`):
`Manager.GetDefaultDevice`, `Device.Claim("")`, `Device.VerifyStart("any")`,
`Device.VerifyStop`, `Device.Release`, signals `VerifyStatus`,
`VerifyFingerSelected` and the `finger-present` property.

State machine, owned by one task:

- **Scan only while someone can see the screen.** Screen counts as off when
  every `/sys/class/backlight/*/actual_brightness` is 0 (DPMS off reads 0,
  checked on this laptop). No backlight device means always on. Polled every
  2 s. Screen off: `VerifyStop`. Screen on: start again (below).
- **Sleep.** Listen to logind `PrepareForSleep`. On sleep: stop. On wake:
  start again.
- **"Start again" always re-claims**: `Release` (errors ignored), then
  `GetDefaultDevice`, `Claim`, `VerifyStart`. fprintd may have restarted in
  between (see the sleep unit below), so an old claim is not trusted.
- **Results**: `verify-match`: unlock. `verify-no-match`: show "Fingerprint
  did not match", restart verify after a short delay; after 3 misses in a row
  stop and say so until the next screen-on or wake. `verify-retry-scan`,
  `verify-swipe-too-short`, `verify-finger-not-centered`,
  `verify-remove-and-retry`: show the hint, keep going.
  `verify-disconnected` and `verify-unknown-error`, and any D-Bus error from
  claim or verify-start: show "Fingerprint paused, retrying shortly", retry
  every 30 s (fprintd sends `verify-disconnected` for the overheat cut-off,
  and refuses `VerifyStart` until the sensor has cooled).
- No fprintd, no device, or no enrolled finger: the fingerprint line stays
  empty and nothing retries more than once every 30 s.
- On unlock: `VerifyStop` and `Release` before exiting.

### Sleep unit (already written)

`system/systemd/dots-fprintd-sleep-stop.service` stops fprintd before every
sleep, so the next fprintd starts libfprint's thermal model cold (the sensor
really did cool while powered off). Installed by `dots.sh setup`, checked by
`doctor.sh`.

## Locking, crashes and start-up

- `dots-lock` locks through `ext-session-lock-v1` and shows a surface on
  every output, including outputs added while locked.
- If the compositor refuses the lock (another locker holds it), exit
  non-zero without drawing anything.
- `lock-screen.sh` (the single entry point for Super+L and hypridle) holds
  an exclusive `flock` on `$XDG_RUNTIME_DIR/dots-lock.lock` for its whole
  run, so a second lock request while one is running (or restarting) exits
  at once. It runs `hyprlock-art.sh`, then `dots-lock`, with output appended
  to `~/.local/state/dots-lock.log`.
- Exit codes: 0 = unlocked; anything else, including death by signal, is a
  crash. Known limitation: `sessionlockev` ignores the protocol's
  `finished` event, so if a foreign locker already holds the lock,
  `dots-lock` keeps running without a surface. The flock rules this out for
  our own entry points.
- After a crash Hyprland keeps the session locked and, with
  `allow_session_lock_restore`, accepts a new locker: the script starts
  `dots-lock` again, waiting 1 s, 5 s, 15 s, then 30 s between tries, and
  never gives up (giving up would leave a locked session that only a TTY
  can recover). Each restart is logged. (Builder's call, recorded.)
- hypridle's `lock_cmd` drops `pidof hyprlock ||`; the flock does that job.

## Install and cleanup

- `dots.sh` gets `setup_lockscreen`: cargo build, install
  `~/.local/bin/dots-lock`. Required step, see "No fallback".
  `~/.local/bin` is not in Hyprland's PATH, so `lock-screen.sh` calls it by
  full path.
- `doctor.sh`: fail when `dots-lock` is missing or `--version` fails.
- Remove: `config/scripts/build-hyprlock.sh`, `config/scripts/hyprlock/`,
  `check_patched_hyprlock` in `doctor.sh`, `config/hypr/hyprlock.conf`, and
  `/usr/local/bin/hyprlock` (setup removes it, as it already does for other
  retired files in `/usr/local/bin`). See "No fallback" below.
- Docs that name hyprlock (`docs/*.md`, `ARCHITECTURE.md`,
  `config/scripts/README.md`, `apps/settings` texts, `KEYBINDS.md`,
  `hypr-binds.sh`, `gen-keybinds.sh`, `deps.sh`) are updated to the new
  lock screen.

## Testing

- Unit tests (`cargo test`; the pre-commit hook and CI do not run cargo for
  any app, so run it by hand):
  the fingerprint state machine driven by fake events (screen on/off, sleep,
  each `VerifyStatus` value, D-Bus errors, timers), weather markup parsing,
  layout constants.
- A `--preview` flag opens the same UI in a normal window without locking and
  without PAM success unlocking anything, for working on the look.
- Manual checks before switching over: Super+L and unlock by password and by
  finger; lock, wait for the screen to turn off, press a key, finger; lid
  close/open; suspend/wake then finger within 10 s; lock for 5+ minutes with
  the screen on (overheat), then finger once the prompt is back; kill
  `dots-lock` while locked and see it come back.

## Left to the builder

- Module layout inside `apps/lockscreen`, async structure (iced
  subscriptions vs. a separate tokio task for fprintd).
- Exact shadow rendering, as long as it reads like hyprlock's.
- Whether the art/status scripts later become native Rust code.

## No fallback (owner's decision, 2026-12-07)

When `dots-lock` is missing or cannot start at all (never locks, as opposed
to crashing after locking), `lock-screen.sh` does not fall back to hyprlock.
It sends a critical notification ("Lock screen failed to start, the session
is NOT locked", with the log path) and exits non-zero. Consequences:

- hyprlock leaves the dots completely: `deps.sh` (both lists),
  `config/hypr/hyprlock.conf`, the `dotwatch.sh` hyprlock watcher, the
  patched-hyprlock build and its doctor check, and every doc mention.
- Because nothing else can lock, building `dots-lock` is not optional:
  `setup_lockscreen` runs outside the optional "settings app and upi"
  question in `dots.sh setup`, and its build dependencies (Rust toolchain,
  `pam-devel`) are installed with the required packages.
- `doctor.sh` fails (not warns) when `dots-lock` is missing or does not run
  `--version`.
- One switch-over, no trial period: the plan ends with the cleanup.
