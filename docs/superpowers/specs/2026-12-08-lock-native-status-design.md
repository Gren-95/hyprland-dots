# dots-lock reads battery, media and weather itself (issue #279)

Date: 2026-12-08 · Status: approved by the owner (2026-12-08)

Replace the lock screen's shell-script polling with native sources in apps/lockscreen:

- **Battery**: `/sys/class/power_supply/BAT*` capacity + status, same glyphs and text as `hyprlock-status.sh battery`.
- **Media**: MPRIS over the session bus (zbus, already a dependency), following change signals; player choice like `playerctl` (first Playing, else first). Title/artist cut to 42 chars with "…" as today.
- **Art**: from `mpris:artUrl`; `file://` (percent-decoded) read directly, `http(s)` downloaded once per URL with a `curl` child (5 s limit); shown square via `ContentFit::Cover` (no `magick`, no `/tmp/hyprlock-art.jpg`).
- **Weather**: same open-meteo request, settings (`weather-location`, `weather-fahrenheit`), geocode cache, reading cache and stale rule, WMO glyphs/labels/colours as `hyprlock-weather.sh`; fetched with a `curl` child at lock start and every 10 min. JSON via `serde`/`serde_json` (owner-approved 2026-12-08).
- `lock-show-media`, `lock-show-weather`, `lock-show-battery` still hide their parts.
- `hyprlock-status.sh` and `hyprlock-weather.sh` deleted; `hyprlock-art.sh` keeps only the background pick + blur and is renamed `lock-background.sh` (callers: `lock-screen.sh`, hypridle `before_sleep_cmd` if still there, docs).
- The look is unchanged.

Plan: Task 1 battery + media + art (status.rs/app.rs); Task 2 weather; Task 3 script removal/rename and docs. TDD for every pure parse/decision.
