# dots-lock (Rust lock screen) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace hyprlock with `dots-lock`, a Rust/iced session lock that looks like the current hyprlock screen and keeps fingerprint unlock working after screen-off, wake and overheat cut-offs.

**Architecture:** New crate `apps/lockscreen` (binary `dots-lock`). The UI is an iced 0.14 program run either by `iced_sessionlock` (real lock, one surface per output) or by `iced::application` (`--preview`, a normal window). Fingerprint logic is a pure state machine (`fingerprint/machine.rs`) driven by a zbus task (`fingerprint/driver.rs`) that talks to fprintd and logind and polls the backlight; the UI only receives prompt/fail/matched updates. Password checks go through PAM (`password-auth`) on a blocking thread. Text content comes from the existing `hyprlock-*.sh` scripts.

**Tech Stack:** Rust 2024, iced 0.14 (`tokio`, `advanced`, `image`), iced_sessionlock 0.19.1, zbus 5 (tokio), pam-client2 0.5.6, bash.

**Spec:** `docs/superpowers/specs/2026-12-07-lockscreen-design.md`

## Global Constraints

- Crate `apps/lockscreen`, package name `dots-lock`, binary `dots-lock`, installed to `~/.local/bin/dots-lock`; scripts call it by full path (`~/.local/bin` is not in Hyprland's PATH).
- Dependencies exactly: `iced = { version = "0.14.0", features = ["tokio", "advanced", "image"] }`, `iced_sessionlock = "0.19.1"`, `zbus = { version = "5", default-features = false, features = ["tokio"] }`, `pam-client2 = "0.5.6"`. Any other crate needs the owner's OK; no `tempfile`, `chrono`, `image` as direct deps.
- `Cargo.lock` pins `winit-core` and `winit-common` to `0.31.0-beta.2` (`cargo update -p winit-common --precise 0.31.0-beta.2`); every build uses `--locked`.
- `[profile.release] lto = "thin"`, `strip = true`; `rustfmt.toml` `max_width = 120` (as `apps/settings`).
- PAM service `password-auth`. Password passed exactly as typed (no trimming).
- Colours: FG `#fafaf9`, MUTED `#a8a29e`, ACCENT `#ff7a1a`, RED `#ff4d5e`, YELLOW `#ffc531`, field border `rgba(120,113,108,0.9)`, field fill `rgba(28,25,23,0.85)`. Font `Iosevka Nerd Font`.
- Fingerprint copy (exact strings): ready `Or touch the fingerprint reader`; present `Reading fingerprint…`; paused `Fingerprint paused, retrying shortly`; no match `Fingerprint did not match`; retry after no match `Could not match fingerprint. Try again.`; too many `Fingerprint auth disabled (too many failed attempts)`; hints `Please retry fingerprint scan`, `Swipe too short - try again`, `Finger not centered - try again`, `Remove your finger and try again`.
- Timings: fingerprint retry 30 s; no-match restart 250 ms; max 3 misses in a row; screen poll 2 s; fail display 2 s; restart delays in `lock-screen.sh` 1, 5, 15, then 30 s forever.
- Exit code 0 only after unlock; any error path exits non-zero and never unlocks.
- No hyprlock fallback anywhere. hyprlock leaves the repo at the end (Task 8).
- Work on branch `lockscreen-rust`. The working tree carries unrelated uncommitted changes (settings audio work, the hyprlock patch files); every commit stages only the files its task names.
- Commit messages: repo style ("As a user I … so that …"), no `Co-Authored-By`.

## Review Focus

- Password typed while the fingerprint is scanning: both stay active; a second Enter while a PAM check runs starts no second check. Test `submit_while_checking_is_ignored` (Task 5).
- No reader, fprintd missing, or no enrolled finger: the fingerprint line stays empty and the driver claims at most once every 30 s. Tests `no_device_is_silent_and_retries_slowly`, `no_enrolled_is_silent` (Task 2).
- Late fprintd signals (a `VerifyStatus` arriving after the screen went off or sleep began) must not restart scanning or show errors. Test `status_while_paused_is_ignored` (Task 2).
- Passwords with leading/trailing spaces or non-ASCII characters reach PAM unchanged. Test `submit_passes_password_verbatim` (Task 5).
- Super+L or hypridle firing while `dots-lock` is restarting after a crash must not start a second lock. Covered by the `flock` in Task 7 and manual check 7 in Task 9.

---

### Task 1: Crate skeleton and look constants

**Files:**
- Create: `apps/lockscreen/Cargo.toml`, `apps/lockscreen/Cargo.lock` (generated), `apps/lockscreen/rustfmt.toml`, `apps/lockscreen/src/main.rs`, `apps/lockscreen/src/look.rs`
- Modify: `.gitignore` only if `apps/*/target` is not already ignored (check `git check-ignore apps/settings/target`)

**Interfaces:**
- Produces: `look::{FONT, FG, MUTED, ACCENT, RED, YELLOW, FIELD_BORDER, FIELD_FILL, SHADOW}` (`iced::Color`/`iced::Font` consts); `look::COL_X = 140.0`, `look::CORNER_X = 56.0`, `look::CORNER_TOP = 40.0`, `look::POWER_BOTTOM = 48.0`, `look::POWER_STEP = 70.0`; `look::place<'a, M>(content: Element<'a, M>, h: H, v: V, x: f32, y: f32) -> Element<'a, M>` with `pub enum H { Left, Right }`, `pub enum V { Top, Center, Bottom }`.
- `place` semantics, hyprlock's: `x` is the distance from the chosen side; for `V::Center`, `y` moves the element's centre up (positive) or down (negative) from the screen centre; for `V::Top`/`V::Bottom`, `y` is the distance from that edge. Implementation: a `container` filling the screen with the alignment and padding; vertical centre shift by `y` = bottom padding `2*y` when `y > 0`, top padding `-2*y` when `y < 0`.

- [ ] **Step 1:** `git switch -c lockscreen-rust`. Create `Cargo.toml` with the Global Constraints dependencies, `edition = "2024"`, `publish = false`, `license = "MIT"`, description "Lock screen for the Hyprland dots". Copy `rustfmt.toml` from `apps/settings`.
- [ ] **Step 2:** `cargo generate-lockfile --manifest-path apps/lockscreen/Cargo.toml && cargo update --manifest-path apps/lockscreen/Cargo.toml -p winit-common --precise 0.31.0-beta.2`. Expected: "Downgrading winit-core v0.31.0-beta.4 -> v0.31.0-beta.2".
- [ ] **Step 3: Write failing tests in `look.rs`:** `center_shift_up_pads_bottom` (`padding_for(V::Center, 50.0)` == `(top 0, bottom 100)`), `center_shift_down_pads_top` (`padding_for(V::Center, -110.0)` == `(top 220, bottom 0)`), `top_uses_distance` (`padding_for(V::Top, 40.0)` == `(top 40, bottom 0)`). `padding_for(v: V, y: f32) -> (f32, f32)` is the pure helper `place` uses.
- [ ] **Step 4:** Run `cargo test --locked --manifest-path apps/lockscreen/Cargo.toml look`; expected FAIL (not defined). Implement `look.rs`; `main.rs` handles `--version` (prints `dots-lock <CARGO_PKG_VERSION>`, exit 0) and otherwise prints usage and exits 1 for now.
- [ ] **Step 5:** Tests pass; `cargo build --locked --release --manifest-path apps/lockscreen/Cargo.toml` succeeds; `apps/lockscreen/target/release/dots-lock --version` prints `dots-lock 0.1.0`.
- [ ] **Step 6: Commit** `apps/lockscreen/{Cargo.toml,Cargo.lock,rustfmt.toml,src}`.

### Task 2: Fingerprint state machine

**Files:**
- Create: `apps/lockscreen/src/fingerprint/mod.rs`, `apps/lockscreen/src/fingerprint/machine.rs`

**Interfaces:**
- Produces (in `fingerprint::machine`):
  - `pub enum FpError { NoDevice, NoEnrolled, Other(String) }`
  - `pub enum Input { Start, Screen { off: bool }, Sleep { start: bool }, Claimed(Result<(), FpError>), VerifyStarted(Result<(), FpError>), Status { result: String, done: bool }, FingerPresent, RetryDue }`
  - `pub enum Effect { ReleaseAndClaim, StartVerify, StopVerify, Retry(Duration), Prompt(String), Fail(String), Matched }` (derive `Debug, PartialEq`)
  - `pub struct Machine`, `Machine::new() -> Self` (screen on, awake, idle), `Machine::handle(&mut self, input: Input) -> Vec<Effect>`
  - consts `RETRY_DELAY = 30 s`, `NO_MATCH_DELAY = 250 ms`, `MAX_MISSES: u8 = 3`, and the copy strings from Global Constraints as `pub const`.
- Rules: at most one retry outstanding; `RetryDue` when nothing is pending, or while paused (screen off / asleep), yields `[]`. A retry pending for a no-match restarts with `StartVerify`; any other retry with `ReleaseAndClaim`. Screen-on and wake reset the miss count and lift the "too many" stop.

- [ ] **Step 1: Write failing tests** (each asserts the exact `Vec<Effect>`):
  - `start_claims`: `Start` → `[ReleaseAndClaim]`; `Claimed(Ok)` → `[StartVerify]`; `VerifyStarted(Ok)` → `[Prompt(READY)]`.
  - `match_unlocks`: while verifying, `Status{"verify-match"}` → `[StopVerify, Matched]`.
  - `no_match_restarts_then_gives_up`: miss 1 and 2 → `[StopVerify, Fail(NO_MATCH), Retry(NO_MATCH_DELAY)]`, `RetryDue` → `[StartVerify]`, `VerifyStarted(Ok)` → `[Prompt(TRY_AGAIN)]`; miss 3 → `[StopVerify, Fail(TOO_MANY), Prompt("")]`; later `RetryDue` → `[]`.
  - `screen_on_after_give_up_starts_fresh`: after 3 misses, `Screen{off:true}` then `Screen{off:false}` → `[ReleaseAndClaim]`, and the next miss is miss 1 again.
  - `hints_keep_scanning`: each of `verify-retry-scan`, `verify-swipe-too-short`, `verify-finger-not-centered`, `verify-remove-and-retry` → `[Prompt(<hint>)]`.
  - `overheat_pauses_and_reclaims`: `Status{"verify-disconnected"}` → `[StopVerify, Prompt(PAUSED), Retry(RETRY_DELAY)]`; `RetryDue` → `[ReleaseAndClaim]`. Same for `verify-unknown-error`, `Claimed(Err(Other))` (no `StopVerify`), `VerifyStarted(Err(Other))` (no `StopVerify`).
  - `no_device_is_silent_and_retries_slowly`: `Claimed(Err(NoDevice))` → `[Prompt(""), Retry(RETRY_DELAY)]`; a second `Claimed(Err(NoDevice))` before `RetryDue` → `[Prompt("")]` (no second retry).
  - `no_enrolled_is_silent`: `VerifyStarted(Err(NoEnrolled))` → `[Prompt(""), Retry(RETRY_DELAY)]`.
  - `finger_present_prompt`: while verifying, `FingerPresent` → `[Prompt(PRESENT)]`; while paused → `[]`.
  - `screen_off_stops_and_screen_on_reclaims`: verifying, `Screen{off:true}` → `[StopVerify, Prompt("")]`; `Screen{off:false}` → `[ReleaseAndClaim]`; repeated `Screen{off:false}` → `[]`.
  - `sleep_stops_and_wake_reclaims`: `Sleep{start:true}` → `[StopVerify]`; `Sleep{start:false}` → `[ReleaseAndClaim]`; wake while screen off → `[]`, then screen on → `[ReleaseAndClaim]`.
  - `status_while_paused_is_ignored`: after `Screen{off:true}`, any `Status{..}` → `[]` and `RetryDue` → `[]`.
- [ ] **Step 2:** `cargo test --locked --manifest-path apps/lockscreen/Cargo.toml machine` → FAIL.
- [ ] **Step 3:** Implement `machine.rs` (a small `Phase` enum: Idle, Claiming, Starting, Verifying, Waiting(pending kind), GaveUp; plus `screen_off`, `asleep`, `misses`, `retry_armed`).
- [ ] **Step 4:** Tests pass.
- [ ] **Step 5: Commit** `apps/lockscreen/src/fingerprint/`, `apps/lockscreen/src/main.rs` (mod line).

### Task 3: Screen/caps probes and the fprintd driver

**Files:**
- Create: `apps/lockscreen/src/probe.rs`, `apps/lockscreen/src/fingerprint/driver.rs`

**Interfaces:**
- Consumes: `machine::{Machine, Input, Effect, FpError}`.
- Produces:
  - `probe::screen_off(backlight_root: &Path) -> bool`: true when at least one `<root>/*/actual_brightness` reads an integer and all such read 0; false with no readable backlight. Production root `/sys/class/backlight`.
  - `probe::caps_lock_on(leds_root: &Path) -> bool`: true when any `<root>/*::capslock/brightness` reads non-zero. Production root `/sys/class/leds`.
  - `driver::updates() -> impl iced::futures::Stream<Item = FpUpdate> + Send + 'static` (for `iced::Subscription::run`), `pub enum FpUpdate { Prompt(String), Fail(String), Matched }` (derive `Debug, Clone`).
- Driver behaviour: one task owns the `Machine`, a system-bus `zbus::Connection`, and merges: logind `PrepareForSleep(b)` (`org.freedesktop.login1`, `/org/freedesktop/login1`, `org.freedesktop.login1.Manager`) → `Input::Sleep`; a 2 s `probe::screen_off` poll, sending `Input::Screen` only on change (initial value sent before `Input::Start`); fprintd signals `VerifyStatus(s, b)` → `Input::Status`, `PropertiesChanged` with `finger-present = true` → `Input::FingerPresent`; armed retry timer → `Input::RetryDue`. Effects: `ReleaseAndClaim` = `Release` (errors ignored) then `Manager.GetDefaultDevice` + `Device.Claim("")` → `Input::Claimed`; `StartVerify` = `VerifyStart("any")` → `Input::VerifyStarted`; `StopVerify` = `VerifyStop` (errors ignored); `Retry(d)` arms the timer; `Prompt`/`Fail` → yield `FpUpdate`; `Matched` = `VerifyStop` + `Release`, then yield `FpUpdate::Matched` and end the stream. Error mapping by D-Bus error name: `net.reactivated.Fprint.Error.NoSuchDevice` → `NoDevice`, `...NoEnrolledPrints` → `NoEnrolled`, everything else (including fprintd not installed) → `Other(name: message)`, except a missing `net.reactivated.Fprint` service (`org.freedesktop.DBus.Error.ServiceUnknown`) → `NoDevice`. Device signals are re-subscribed on each new device proxy. Each fingerprint line is logged to stderr prefixed `fprint:`.

- [ ] **Step 1: Write failing tests in `probe.rs`** using directories under `std::env::temp_dir()` named with the process id and test name (removed at the end): `all_zero_is_off` (two backlights `0`,`0` → true), `any_lit_is_on` (`0`,`96000` → false), `no_backlight_is_on` (empty root → false), `unreadable_value_is_ignored` (one dir with `abc`, one with `0` → true), `caps_on` (`input3::capslock/brightness` = `1` → true), `caps_off` (`0` → false, no leds → false).
- [ ] **Step 2:** Run `cargo test --locked --manifest-path apps/lockscreen/Cargo.toml probe` → FAIL; implement; PASS.
- [ ] **Step 3:** Implement `driver.rs` with `#[zbus::proxy]` traits for `net.reactivated.Fprint.Manager`, `net.reactivated.Fprint.Device`, `org.freedesktop.login1.Manager` (signal only). Add `fn error_kind(e: &zbus::Error) -> FpError` and unit-test it: `no_such_device_maps`, `no_enrolled_maps`, `service_unknown_is_no_device`, `other_keeps_name` (construct `zbus::Error::MethodError` with the names above).
- [ ] **Step 4:** Add a hidden `--fingerprint-test` flag in `main.rs` that runs `driver::updates()` on a tokio runtime and prints each `FpUpdate` until `Matched`. Manual check: run `apps/lockscreen/target/debug/dots-lock --fingerprint-test`, see `Prompt("Or touch the fingerprint reader")`, touch the sensor, see `Matched`, exit 0. Turn the screen off and on (`hyprctl dispatch 'hl.dsp.dpms("off")'`, wait 4 s, `... ("on")`) while it runs; stderr shows a stop and a fresh claim.
- [ ] **Step 5: Commit** `apps/lockscreen/src/`.

### Task 4: Password check and status sources

**Files:**
- Create: `apps/lockscreen/src/password.rs`, `apps/lockscreen/src/status.rs`

**Interfaces:**
- Produces:
  - `password::check(user: &str, password: &str) -> Result<(), String>`: `pam_client2::Context::new("password-auth", Some(user), conv_mock::Conversation::with_credentials(user, password))`, then `authenticate(Flag::NONE)` and `acct_mgmt(Flag::NONE)`; error text is the PAM error's `Display`. Blocking; callers use `tokio::task::spawn_blocking`.
  - `status::Weather { glyph: String, glyph_color: iced::Color, text: String }`, `status::parse_weather(line: &str) -> Option<Weather>`: input `<span foreground="#rrggbb">GLYPH</span>REST`; `text` is `REST` with leading whitespace kept as the two-space gap hyprlock showed (store it as-is); a line without a span gives `glyph = ""`, colour MUTED, `text = line`; empty line → `None`.
  - `status::run(script: &str, arg: Option<&str>) -> impl Future<Output = String>`: runs `bash $HOME/.config/scripts/<script> [arg]` with `tokio::process`, stdout trimmed of the trailing newline, `""` on any failure, stderr discarded.
  - `status::clock() -> impl Future<Output = String>` = `date +%H:%M`; `status::date() -> impl Future<Output = String>` = `date '+%A  ·  %d %B'`.
  - `status::ART_PATH = "/tmp/hyprlock-art.jpg"`, `status::BACKGROUND = "~/.cache/dots-lock/background.jpg"` (expanded with `$HOME`), `status::AVATAR = "~/.config/hypr/avatar.png"`.
- No unit test calls PAM (a wrong password would count against `faillock`); the password check is covered by Task 9's manual run.

- [ ] **Step 1: Write failing tests:** `parses_weather_span` (`<span foreground="#ffc531">󰖙</span>  3°  clear` → glyph `󰖙`, colour `#ffc531`, text `  3°  clear`), `plain_weather_line` (`3°` → glyph `""`, text `3°`), `empty_weather_is_none`, `bad_colour_falls_back_to_muted` (`#zzz` → MUTED).
- [ ] **Step 2:** Run → FAIL; implement `status.rs` and `password.rs`; tests PASS; `cargo build --locked` succeeds (links `-lpam`; needs `pam-devel`).
- [ ] **Step 3: Commit** `apps/lockscreen/src/`.

### Task 5: UI state, update and view (preview mode)

**Files:**
- Create: `apps/lockscreen/src/app.rs`, `apps/lockscreen/src/view.rs`
- Modify: `apps/lockscreen/src/main.rs`

**Interfaces:**
- Consumes: `look::*`, `status::*`, `password::check`, `driver::{updates, FpUpdate}`, `probe::caps_lock_on`.
- Produces:
  - `#[iced_sessionlock::to_session_message] #[derive(Debug, Clone)] pub enum Message { Input(String), Submit, Escape, Checked(Result<(), String>), Fp(FpUpdate), ClearFail, Tick, Minute, Fetched(Field, String), ArtChecked(Option<Vec<u8>>), Caps(bool), Power(PowerAction) }` (the macro adds `UnLock`), `pub enum Field { Title, Artist, Weather, Battery, Clock, Date }`, `pub enum PowerAction { Suspend, Hibernate, Reboot, PowerOff }`.
  - `pub struct App` with `App::new(mode: Mode) -> (App, Task<Message>)`, `App::update(&mut self, m: Message) -> Task<Message>`, `App::subscription(&self) -> Subscription<Message>`; `pub enum Mode { Lock, Preview }`. Unlock = `Task::done(Message::UnLock)` in Lock mode, `iced::exit()` in Preview.
  - `view::view(app: &App) -> Element<'_, Message>`: a `stack!` of `look::place` layers per the spec's "Look" section (positions, sizes, colours there are authoritative). Text shadow: draw the same text in `look::SHADOW` (black 45 %) offset 2 px down-right beneath it. Password field: `text_input` with `.secure(true)`, centred, id `"password"`, focused on start (`text_input::focus` task); outline colour priority checking (ACCENT) > fail shown (RED, with italic `"<reason>  (<attempts>)"` under/in the field) > caps (YELLOW) > `FIELD_BORDER`. Power glyphs `󰤄 󰒲 󰜉 󰐥` with the spec's colours; click → `Message::Power`, which spawns `systemctl suspend|hibernate|reboot|poweroff` detached.
- Update rules: `Submit` with empty password or while checking → `Task::none()`; otherwise set checking, move the password into `spawn_blocking(password::check)`, clear the field; `Checked(Ok)` and `Fp(Matched)` → unlock; `Checked(Err(e))` and `Fp(Fail(r))` → attempts += 1, fail shown, `ClearFail` after 2 s; `Escape` clears the field; `Fp(Prompt(p))` sets the fingerprint line. Subscriptions: driver stream (`Subscription::run(driver::updates)`), `Tick` every 1 s (clock + caps poll), `Minute` every 60 s (date), status refreshes at the spec's intervals (art 3 s, title/artist 2 s, weather 600 s, battery 30 s), keyboard Escape/Enter.
- Fade: the whole view fades in over 0.4 s (ease-out) after start; on unlock it fades out over 0.4 s and then sends the unlock task. Opacity comes from a start/stop `Instant` read on each frame (`iced::window::frames()` subscription while a fade runs).
- Background: `status::BACKGROUND` with `ContentFit::Cover`; when the file is missing, a plain `#1c1917` fill.
- Art: after `hyprlock-art.sh --print`, read `ART_PATH` bytes if the file exists → `ArtChecked(Some(bytes))`, else `None`; the art block (image + title + artist) shows only with `Some`; rebuild the `image::Handle::from_bytes` only when the bytes changed.

- [ ] **Step 1: Write failing tests in `app.rs`** (call `update` directly; ignore returned tasks unless stated): `empty_submit_does_nothing` (no checking, attempts 0), `submit_while_checking_is_ignored` (second `Submit` leaves the state as after the first), `submit_passes_password_verbatim` (`Input("  pä ss ")`, `Submit` → the app records `last_submitted == "  pä ss "`; keep that `#[cfg(test)]` field), `failed_check_counts_and_clears` (`Checked(Err("Authentication failure"))` → attempts 1, fail text `Authentication failure  (1)`, field empty, checking false), `fingerprint_fail_counts` (`Fp(Fail(NO_MATCH))` → attempts 1), `clear_fail_hides_text_keeps_count`, `escape_clears_field`, `outline_priority` (pure `fn outline(&App) -> Color`: checking+caps → ACCENT, fail+caps → RED, caps only → YELLOW, none → FIELD_BORDER).
- [ ] **Step 2:** Run → FAIL; implement; PASS.
- [ ] **Step 3:** `main.rs`: `--preview` runs `iced::application(...)` with `App::new(Mode::Preview)`, window 1920×1080, same font set via `.default_font(look::FONT)`.
- [ ] **Step 4:** Manual check: `dots-lock --preview` next to a hyprlock screenshot (`grim` of a real hyprlock lock taken before this task, saved outside the repo). Positions, sizes and colours match by eye; adjust sizes in `look.rs` if a whole group reads bigger/smaller. Typing the real password in preview exits 0; a wrong one shows the RED outline and `(1)`.
- [ ] **Step 5: Commit** `apps/lockscreen/src/`.

### Task 6: Real session lock

**Files:**
- Modify: `apps/lockscreen/src/main.rs`
- Create: `apps/lockscreen/README.md`

**Interfaces:**
- Consumes: `App`, `Mode::Lock`.
- Produces: default run (no flag) = `iced_sessionlock::application(App::new_lock, App::update, App::view_for)` with `.subscription(App::subscription).default_font(look::FONT).run()`; `view_for(&self, _id: iced::window::Id)` returns the same `view::view` on every output. `run()` error → message on stderr, `std::process::exit(1)`. Normal return after `UnLock` → exit 0.

- [ ] **Step 1:** Implement. `cargo build --locked --release` succeeds.
- [ ] **Step 2: Manual check with a recovery path ready** (hyprlock is still installed until Task 8; if `dots-lock` hangs, switch to a TTY with Ctrl+Alt+F3, log in, `pkill dots-lock`, then `hyprctl --instance 0 dispatch 'hl.dsp.exec_cmd("hyprlock")'` and unlock there): run `apps/lockscreen/target/release/dots-lock` from a terminal. Expected: every monitor shows the lock; unlock by password exits 0; run again, unlock by finger exits 0.
- [ ] **Step 3:** README: what it is, flags (`--version`, `--preview`, `--fingerprint-test`), the fingerprint rules (screen-off pause, re-claim on wake, 30 s retry), the `winit-*` pin and how to lift it, log path.
- [ ] **Step 4: Commit** `apps/lockscreen/`.

### Task 7: Entry script, blurred background, idle hooks

**Files:**
- Modify: `config/scripts/lock-screen.sh` (rewrite), `config/scripts/hyprlock-art.sh`, `config/scripts/paths.sh`, `config/hypr/hypridle.conf`

**Interfaces:**
- Produces: `lock-screen.sh` contract: holds `flock -n` on `$XDG_RUNTIME_DIR/dots-lock.lock` (fd 9) for its whole run, exits 0 at once if taken; runs `hyprlock-art.sh`; if `$HOME/.local/bin/dots-lock --version` fails → `notify-send -u critical "Lock screen failed to start" "The session is NOT locked. Log: ~/.local/state/dots-lock.log"`, exit 1; else loop: run `dots-lock >>"$LOG" 2>&1`, exit 0 on status 0, otherwise log a timestamped restart line to `$LOG`, `notify-send -u critical "Lock screen crashed" "Restarting it; the session stays locked"` on the first crash only, sleep `1 5 15 30 30 …`, repeat. `LOG=$HOME/.local/state/dots-lock.log`, truncated to its last 2000 lines at start.
- `paths.sh`: `LOCK_BG_BLUR="$HOME/.cache/dots-lock/background.jpg"`.
- `hyprlock-art.sh` (non-`--print` mode only, after repointing `$LOCK_BG`): `magick "$LOCK_BG" -resize 25% -blur 0x3 -resize 400% -modulate 55,115 "jpg:$tmp"` then `mv` to `$LOCK_BG_BLUR`; failure leaves the previous file; still always exits 0.
- `hypridle.conf`: `lock_cmd = bash ~/.config/scripts/lock-screen.sh` (no `pidof`), comment says the script's flock prevents a second lock.

- [ ] **Step 1:** Implement. `shellcheck -S warning` and `shfmt -d` clean on the three scripts; `bash -n` passes.
- [ ] **Step 2:** Time the blur: `time bash config/scripts/hyprlock-art.sh` with a 4K wallpaper; expected under 0.5 s. If slower, change the resize factor to 20 %/500 % and re-time.
- [ ] **Step 3:** Manual: Super+L locks with the blurred background; pressing Super+L again while locked starts nothing (`pgrep -c dots-lock` = 1).
- [ ] **Step 4: Commit** the four files.

### Task 8: Install, doctor, and remove hyprlock

**Files:**
- Modify: `dots.sh`, `config/scripts/lib/deps.sh`, `config/scripts/doctor.sh`, `config/scripts/dotwatch.sh`, `config/scripts/hypr-binds.sh`, `docs/gen-keybinds.sh`, `KEYBINDS.md` (regenerate), `config/hypr/modules/general.lua` (comment only if it names hyprlock), `config/quickshell/Settings.qml` (comments), `apps/settings/src/schema.rs` (keywords: `hyprlock` → `lock screen`), `apps/settings/src/fingerprint.rs` (doc comment), `apps/settings/README.md`, `docs/INSTALL.md`, `docs/DAEMONS.md`, `docs/CONFIGURATION.md`, `ARCHITECTURE.md`, `config/scripts/README.md`, `config/hypr/MODULES.md`, `.claude/skills/retake-gallery-shots/SKILL.md`
- Delete: `config/hypr/hyprlock.conf`, `config/scripts/build-hyprlock.sh`, `config/scripts/hyprlock/`

**Interfaces:**
- `dots.sh`: `setup_lockscreen()` (cargo build `--release --locked` of `apps/lockscreen`, `install -Dm755` to `~/.local/bin/dots-lock`, then `sudo rm -f /usr/local/bin/hyprlock` if present) runs as a required `setup_step "Lock screen" setup_lockscreen` before the optional settings/upi question; its failure is reported like other failed required steps.
- `deps.sh`: drop `hyprlock` from `DEPS_REQUIRED` and `DEPS_DNF`; add `pam-devel` to `DEPS_DNF`; `cargo` comment mentions `apps/lockscreen`; `fprintd-list` comment says `dots-lock unlock`.
- `doctor.sh`: replace `check_patched_hyprlock` with `check_lockscreen`: `fail` when `~/.local/bin/dots-lock --version` fails ("dots-lock missing or broken: nothing can lock the session; run dots.sh setup"), else `pass`. Keep `check_fprintd_sleep_stop`; `check_lock_pam` stays (dots-lock uses `password-auth`), with its message updated from hyprlock to dots-lock.
- `dotwatch.sh`: remove `notify_hyprlock` and its case line.

- [ ] **Step 1:** `rtk proxy grep -rn hyprlock --exclude-dir=target --exclude-dir=.git .` before editing; save the list.
- [ ] **Step 2:** Make the edits and deletions. The `hyprlock-*.sh` scripts keep their names (spec); their header comments now say they feed dots-lock.
- [ ] **Step 3:** Re-run the grep. Expected hits only: the three `hyprlock-*.sh` file names and their callers, `/tmp/hyprlock-art.jpg`, `~/.cache/hyprlock-weather*`, the spec/plan docs, `dots.sh`'s removal of `/usr/local/bin/hyprlock`, and git history docs.
- [ ] **Step 4:** `bash config/scripts/doctor.sh` shows `PASS` for dots-lock and the sleep unit; `bash -n dots.sh`; shellcheck/shfmt clean on changed scripts; `cargo build --locked --release --manifest-path apps/settings/Cargo.toml` still succeeds (schema text change).
- [ ] **Step 5: Commit** the listed files and deletions.

### Task 9: Switch-over verification

**Files:**
- Modify: `apps/lockscreen/README.md` (a "Verified" section with date and results)

- [ ] **Step 1:** Install: `bash dots.sh setup` (or `setup_lockscreen` alone) and `sudo systemctl enable dots-fprintd-sleep-stop.service` if not yet enabled.
- [ ] **Step 2:** Run each and record pass/fail with the `fprint:` lines from `~/.local/state/dots-lock.log`:
  1. Super+L, unlock by password.
  2. Super+L, unlock by finger.
  3. Lock, let the screen turn off (or DPMS off), press a key, finger.
  4. Lid close and open (lid-close-action `lock`), finger within 10 s.
  5. Suspend, wake, finger within 10 s.
  6. Lock with the screen on for 5+ minutes (overheat): line shows the paused text, then the ready text again; finger works.
  7. While locked, from another TTY `pkill -SEGV dots-lock`: the session stays locked, a new `dots-lock` appears within ~1 s, and pressing Super+L during the gap starts no second instance.
  8. Two monitors (if available): both show the lock.
  9. A wrong password three times: `(1)`, `(2)`, `(3)`, still locked, then the right one unlocks.
- [ ] **Step 3:** Fix anything failing in the owning task's files, re-run that check, then commit the README update.
