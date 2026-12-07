# Lock screen in the settings app (Power & lock tabs)

Date: 2026-12-07
Status: approved by the owner (2026-12-07)
Builds on: `2026-12-07-lockscreen-design.md` (dots-lock, branch `lockscreen-rust`)

## Why

dots-lock replaced hyprlock. The owner wants its options, actions and
shortcut in the settings app, and the long Power & lock page split into tabs
so the lock screen has a place of its own.

## What

### Power & lock gets tabs

Same pattern as the Services panel (`ServicesTab`, `ui::tabs`):

| Tab | Contents (all existing unless marked new) |
|---|---|
| Battery | battery card (`power.view`), Power mode, Low battery |
| Idle & sleep | Stay awake, the idle times (`idle.view`), Lid |
| Lock screen | Show (media/weather/battery), **new** options, Background (moved from Appearance), **new** Shortcut row, **new** action buttons |
| Firmware | the firmware rows; tab hidden when `firmware.rows()` is `None` and there is no firmware error |

- Opening the panel lands on Battery. `-p power` too.
- A section or setting opened from search/launcher/`--section` lands on the
  tab that holds it (as `ServicesTab::opened_at` does). Search keywords
  "lock screen", "fingerprint", "dots-lock", "shake" reach the Lock screen tab.
- Appearance keeps a link row to the moved background setting ("Lock screen
  background → Power & lock › Lock screen").

### New lock screen options (settings store, `~/.config/quickshell/settings/`)

| File | Control | Default | dots-lock effect |
|---|---|---|---|
| `lock-fingerprint` | toggle "Fingerprint unlock" | on | off: the fingerprint driver never starts, the prompt line stays empty |
| `lock-shake` | toggle "Shake on a failed attempt" | on | off: no shake |
| `lock-clock` | choice 24-hour / 12-hour | `24` | `12`: clock `%I:%M` without leading zero, no AM/PM |
| `lock-accent` | toggle "Use the accent colour" | on | on: date colour, avatar ring and checking outline use the shell's accent (`accent-primary` / `accent-auto-hex`, resolved the same way as the settings app's `style::accent`); off: fixed orange `#ff7a1a` |

dots-lock reads these once when it starts (a lock), with the same rules as
`config/scripts/lib/settings.sh` (missing or unreadable file = default).

### Shortcut row

"Lock the screen" with the current keys from `hypr-binds.sh` (the row whose
action runs `lock-screen.sh`, including any move kept in `settings.lua`), and
a **Change** button that opens Keyboard › Key binds with that bind selected,
using the navigation the app already has. No second rebinding UI.

### Action buttons

- **Lock now**: `bash ~/.config/scripts/lock-screen.sh`, detached.
- **Preview**: `~/.local/bin/dots-lock --preview`, detached.
- **Test fingerprint**: runs `~/.local/bin/dots-lock --fingerprint-test` for
  at most 20 s; the row shows "Touch the reader…", then "Matched" or the last
  prompt/error; the process is killed at the timeout. Disabled while running.
  Hidden when `lock-fingerprint` is off.

## Non-goals

- No changes to the fingerprint rules, PAM or the look beyond the options above.
- No new crates in either app.

## Testing

- dots-lock: unit tests for reading each option (file present, missing,
  garbage) and for the 12-hour clock format and accent resolution.
- settings app: unit tests for tab selection (`opened_at` equivalent) and for
  finding the lock bind in `hypr-binds.sh` JSON; existing schema tests stay
  green. The settings app is rebuilt and installed to `~/.local/bin/settings`.
- Manual: each tab renders; toggles change the next lock; Lock now, Preview,
  Test fingerprint work; Change opens Key binds on the lock row.
