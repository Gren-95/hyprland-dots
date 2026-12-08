# dots-lock

The session lock screen of the dots, replacing hyprlock. Rust, iced 0.14,
`ext-session-lock-v1` through `iced_sessionlock`. Looks like the old
`hyprlock.conf`: clock, date and now playing on the left, avatar, name,
password and fingerprint prompt on the right, weather and battery in the top
corners, power buttons bottom right.

Design: `docs/superpowers/specs/2026-12-07-lockscreen-design.md`.

## Running

```bash
dots-lock                    # lock the session; exits 0 after an unlock
dots-lock --preview          # the same screen in a normal window, nothing locked
dots-lock --version
dots-lock --fingerprint-test # only the fingerprint driver, prints updates until a match
```

Normally started by `config/scripts/lock-screen.sh` (Super+L, dots-sessiond's idle lock and before-sleep lock,
lid close), which restarts it if it crashes while locked and logs to
`~/.local/state/dots-lock.log`. `~/.local/bin` is not in Hyprland's PATH, so
scripts call `~/.local/bin/dots-lock` by full path.

## Unlocking

- **Password**: PAM service `password-auth` (Fedora's password-only stack;
  `system-auth` would make a typed password wait for a finger).
- **Fingerprint**: straight from fprintd over D-Bus, at the same time as the
  password field. The rules live in `src/fingerprint/machine.rs`:
  - scans only while the screen is on (a DPMS-off panel reads
    `actual_brightness` 0) and the machine is awake;
  - every start releases and claims the reader again, because
    `dots-fprintd-sleep-stop.service` restarts fprintd across sleep;
  - libfprint switches the sensor off after about 3 minutes of scanning
    ("Device disabled to prevent overheating", sent as
    `verify-disconnected`); that and any other error retry every 30 s;
  - three misses in a row stop it until the screen comes back on or the
    machine wakes.
  - fprintd signals count only from the current owner of
    `net.reactivated.Fprint`, so a spoofed `verify-match` cannot unlock.

## Building

```bash
cargo build --release --locked --manifest-path apps/lockscreen/Cargo.toml
cargo test --locked --manifest-path apps/lockscreen/Cargo.toml
```

Needs `pam-devel`. `Cargo.lock` pins `winit-core` and `winit-common` to
`0.31.0-beta.2`: `iced_sessionlock` 0.19.1 does not compile against beta.4.
To try lifting it: `cargo update -p winit-common` and build; if
`iced_exdevtools` fails with "non-exhaustive patterns", put the pin back
with `cargo update -p winit-common --precise 0.31.0-beta.2`.

## Known limits

- `sessionlockev` ignores the protocol's `finished` event, so if another
  locker already holds the lock, `dots-lock` keeps running without showing
  anything. `lock-screen.sh`'s lock file stops our own entry points from
  starting a second one.
- Only the Regular Iosevka Nerd Font face is installed, so bold text is drawn
  by stacking the regular glyphs (hyprlock got Pango's synthetic bold).
