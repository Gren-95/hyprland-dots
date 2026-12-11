# Settings

A settings app for this Hyprland setup, written in Rust with
[iced](https://iced.rs). A sidebar of panels, like GNOME Settings: Network
and Bluetooth, and the rest over the Quickshell settings store in
`~/.config/quickshell/settings/` (one small file per setting, see
[`config/quickshell/Settings.qml`](../../config/quickshell/Settings.qml)).
Quickshell watches those files, so a change in the app shows in the shell at
once. The app reads the files again every second, so changes made in the
shell show in the app too.

Open it with Super+I, the Settings tile in Quick Actions, `settings` from a
terminal, or `settings -p <panel>` for one panel; several shell flyouts
(Bluetooth, Services) and the launcher open their panel here too.

## Panels

| Name | Settings |
|------|----------|
| `network` | Wi-Fi on/off, nearby networks (connect, disconnect, forget, scan), wired devices, airplane mode (Wi-Fi and Bluetooth off together), a Wi-Fi hotspot (`nmcli device wifi hotspot`, its name and password shown while on), VPN connections (on/off, one at a time: switching one on turns the other VPNs, Tailscale included, off; Details with type, server, address, DNS and Delete; import a WireGuard .conf or OpenVPN .ovpn file; set up WireGuard by hand); Tailscale, when installed, as one VPN row whose Details hold its address to copy, exit node, options (Tailscale DNS, subnet routes, shields up, offer exit node, LAN access), devices with their address and Taildrop send, receive files into ~/Downloads — through `nmcli`; Details on the connected Wi-Fi network or wired device shows its addresses, gateway, DNS, hardware address and interface |
| `sound` | Output and input, each with the device in use (its kind from PipeWire: Bluetooth, headphones, stereo), a dropdown when there are several, its volume with a mute button, the card's mode (profile, e.g. high quality or headset on Bluetooth) and Fix audio (card off and back on), and Test: each speaker says its channel (`pw-play` with the sound theme's channel clips) and the microphone shows a live level (`pw-record`), stopped on Stop or when you leave the panel; every app playing with its volume and mute — through `pw-dump` and `wpctl`; the maximum volume, volume step and alert volume; on-screen display |
| `displays` | Every monitor from `hyprctl monitors all -j`, drawn to scale where it is: click one for its settings; with several, drag one and it snaps against the edge of another, switch one on or off (the last one in use stays on) or let it mirror another. Per monitor: resolution (its own, the ones it reports with its aspect ratio, and lower ones worked out from its own and cached in `~/.cache/dots-settings`; the GPU scales them up), refresh rate, scale, rotation and position, applied at once with `hyprctl eval hl.monitor(...)`; a change goes back by itself after 15 s unless Keep is pressed, and a kept one is saved to `settings.lua` so it holds after a restart; the brightness step; automatic screen brightness and keyboard light from the light sensor (`AutoBrightness.qml`, `AutoKbdBacklight.qml`, shown only when the machine has one); night light on or off (`dots-sessiond night`), its colour temperature and schedule |
| `camera` | Every camera PipeWire offers (`pw-dump`), which apps use each now, the one apps get by default when there are several (`wpctl set-default`), and Test: the camera's picture live under its row (GStreamer `pipewiresrc`), at the picture size picked from the ones the camera offers (Automatic by default), as in a mirror while Mirror is on (by default for a camera that faces you); raw pictures, each allocated before it is shown, so it never blinks; a test stopped or replaced before it started has its process stopped, so it never keeps the camera; it stops on Stop or when you leave the panel |
| `bluetooth` | Bluetooth on/off, visible to other devices for 3 minutes, paired devices (connect, disconnect, rename, trust, block, forget, battery), scanning and pairing — through `bluetoothctl`. Every connected audio device gets, behind Details on its row, its mode (codec, headset) and Fix audio (card off and back on) through `wpctl`; AirPods add battery per bud and case, noise control, conversation awareness and pause when removed from the ear, through librepods and `config/scripts/airpods.sh` |
| `keyboard` | Keyboard layouts (search the XKB list, add, remove, reorder), layout switch shortcut, Caps Lock key, Num Lock at start, key repeat delay and speed — written to `config/hypr/settings.lua` (gitignored, loaded last) and applied with `hyprctl eval`; Open under Shortcuts shows every key bind with its keys (search, change with modifiers and a searchable key list, reset) on its own page; moves are kept in `config/hypr/settings.lua` as `hl.unbind` + `hl.bind`, `keys.lua` is not edited (`-p shortcuts` opens that page) |
| `mouse` | Pointer speed, acceleration, left-handed, natural scrolling and scroll speed for mice; the pointer: hide it when still or while typing, jump to the focused window on a workspace or monitor change, middle-click paste; tap to click, natural scrolling, off while typing, right-click method, middle click and scroll speed for touchpads; workspace swipe direction and distance — Hyprland options saved to `config/hypr/settings.lua` |
| `appearance` | Accent colour, dark or light apps (gsettings color-scheme; adw-gtk3 follows), the GTK 3 theme, icon and cursor themes (each a row with the one in use that opens to the installed themes with previews, recently used first, applied through `config/scripts/icon-theme.sh` and `cursor-theme.sh`, with Open folder), shell font, app font (gsettings font-name), corner roundness, wallpaper folder and a wallpaper picker (a grid of the folder from `wallpaper-thumbs.sh`, applied with `wallpaper.sh`); a random wallpaper at login (`restart.sh`); a link to the lock screen background on Power & lock; `themes` opens it too; the theme lists are cached in `~/.cache/dots-settings` until a theme folder (`icon-theme.sh dirs`, `cursor-theme.sh dirs`) changes |
| `accessibility` | Text size of the shell, high contrast (brighter borders and muted text in the shell, an opaque focused window border), cursor size (`cursor-theme.sh size`), screen zoom around the pointer (Hyprland `cursor:zoom_factor`, kept in `settings.lua`), animations on or off (shell, Hyprland and GTK together) and their speed |
| `windows` | Gaps, border width, corner rounding; animations, animated dragging, wobbly windows and their strength, motion blur; blur with its style (plain, frost, acrylic, aurora and the other Hyprland 0.57 variants), strength, smoothness, menus, see-through to the wallpaper and following transparency; shadows and their size, glow, focused and unfocused opacity, dimming unfocused windows and its strength; tiling layout (dwindle, master, scrolling, monocle), keeping the split direction, focus follows mouse, focus click only focuses, resize by border, centring dragged windows, snapping floating windows, workspace back and forth — rows that only matter while a switch is on hide while it is off (`hyprpage::SHOWN_WHEN`); all Hyprland options in `config/hypr/settings.lua` (they win over HyprMod's `hyprland-gui.lua`); the focused window's border colour (the accent or a fixed colour), gradient and its angle, applied by the shell (`HyprBorder.qml`); window rules for apps with a window open: float (at a size), opacity, the workspace they open on, kept in `~/.config/hypr/settings.json` and written to `settings.lua` as `hl.window_rule` calls (the tracked `rules.lua` is not edited), then Hyprland reloads |
| `bar` | Height, opacity, window title width, workspace icons, activity icons, scroll action; where each bar module, Quick Actions item and tray app shows: on the bar, in Quick Actions or hidden (the shell's placement files); tray apps are read live over D-Bus; the system monitor's refresh interval and sections |
| `datetime` | Time zone (search picker over `timedatectl list-timezones`) and network time, through `timedatectl`, which asks for the password through polkit; 24-hour clock, seconds; the bar's date format typed or picked from presets shown as today's date, first day of the week; ICS feeds of the day panel (`~/.config/quickshell/calendar.url`; links shown shortened as they hold private tokens): add, switch on and off, name, colour, replace the link, move up, remove, and the refresh interval; weather location and Fahrenheit (`-p weather` opens it too) |
| `notifications` | Do not disturb, by hand or every day between two times; toast position, time, count, width and sound; history; auto-dismiss; system event toasts (charger, VPN, Network for Wi-Fi connected or lost, audio output, keyboard layout; a switch missing from `event-toasts.json` reads as its default, as in the shell); per app: show, no toasts or mute |
| `launcher` | Results shown; calculator, quick actions and settings (this app's panels, sections and settings, from `settings index`) among the results; commands on hover (the app under the pointer shows the command its desktop file runs, off by default); clipboard thumbnails; apps hidden from the launcher (Ctrl+D there), each with Show again |
| `recording` | Screenshots (folder, PNG or JPEG, cursor, clipboard, actions sheet) and screen recording (folder, file type, frame rate, quality, codec, cursor, sound), and the installed Tesseract languages text recognition reads (`ocr.rs`) — read by `config/scripts/lib/screenshot.sh`, `screenrecord.sh` and `screenshot-ocr.sh` |
| `about` | Header with the distro logo, system, computer, host name and uptime; processor, memory (size, type, speed, modules, use) and graphics tiles; disk usage meters; kernel, Hyprland, Quickshell, package counts, app version; the dots repository with Open on GitHub and what is not pushed; Copy as text for bug reports (battery and network included); Backup: export every setting to one file, or import one after a list of what it changes; Changed settings under Backup: every setting not at its default, with its panel, its value, Show (opens it there) and Reset, collapsed with a count and a search when there are more than three (`-p changed` opens it there); every panel with settings also ends with "Reset this panel" (asks once more before it resets) |
| `gaming` | Game mode switch; connected controllers with their battery and a Connect button to Bluetooth; the game mode launcher opening on games; Proton versions (collapsed): installed GE-Proton and Valve Proton, the default, games per version, missing versions, the newest GE-Proton release, ProtonPlus; what it does (effects off, hide the bar, Do not disturb, performance profile, keep the screen awake, pause syncs, night light, Docker, Tailscale); turn on with Feral GameMode (`gamemoderun`); variable refresh rate, tearing, direct scanout |
| `services` | In tabs, one group at a time: **At login** — Apps at login (`~/.config/autostart`: switch, remove, add an installed app; started by `autostart-apps.sh`); **Default apps** — browser, mail, terminal, text editor, files, images, video, music, PDF — the first four through `config/scripts/default-app.sh`, the rest as XDG mime defaults (`xdg-mime`); choices are the installed apps that handle each; **Background**, **On demand**, **Optional** and **System** — background services: your systemd user units (switch enables and starts or disables and stops, Restart; dots-sessiond, the session daemon, is one of them); system services (root-level units): the ones changed from the distribution's default and all enabled ones, in collapsed lists with a switch each (`systemctl enable/disable --now`, which asks for the password through polkit; the core ones are read-only), plus the system's user units for the session, read-only; optional services, the installed ones of a short list (Docker off, on demand through docker.socket or always; the TeamViewer daemon; printing; PowerStation; switcheroo-control; the LocalSearch file indexer; GNOME Online Accounts), each saying what it does and what stops working without it, with its memory while it runs: system ones switched with `systemctl enable/disable --now` together with their sockets and paths, user ones that D-Bus starts masked, Online Accounts held off with an override in `~/.local/share/dbus-1/services`; from `config/scripts/services-status.sh`: the on-demand services (Windows VM, games browser) with a switch each, through their toggle scripts; **Sync** — The Immich and Jellyfin syncs: on/off (`dots-sessiond sync`), schedule, Sync now; the folder each uses and the Jellyfin server address — read by `immich-sync.sh` and `jellyfin-music-sync.sh`. Shows the Immich server from the immich CLI login and whether a Jellyfin API key is set (environment or `sync.conf`); keys are never shown or saved by the app; OneDrive, when the onedrive client is installed: its folder, Log in (a terminal for the Microsoft login), Sync now (one two-way sync of the whole OneDrive through `config/scripts/onedrive-sync.sh`), and an OneDrive sync switch in the Syncs list that runs it every hour (`onedrive-sync.timer`, off by default), Stop while one runs, and how the last one ended with its log. `-p sync` and `-p apps` open their tabs |
| `updates` | Update everything: runs `upi` (`apps/upi`) in a kitty window, where it lists what would update, asks once and shows each step live; how the last run went (`~/.local/state/dots/last-update.json`, written by upi), with each step that failed or hit the GitHub limit and a button that opens the run log; the Timeshift snapshots: the list (date, tags in words, comment) with the free space on the snapshot disk, Create with a comment, Delete each, Delete all (asks twice more), Restore (asks first, with the bootloader option in rsync mode, then restarts), and the schedule (each level on or off and how many to keep), the type (Btrfs or rsync) and the disk, from /etc/timeshift/timeshift.json; the list and each action ask for the administrator password once (`pkexec`), and an action shows its progress; missing without Timeshift |
| `users` | A header with your picture, full name and login name; your picture (choose one, or make an initials picture with `generate-avatar.sh`) and full name, through AccountsService over D-Bus (a user may change their own without a password); with a fingerprint reader, the enrolled fingers (delete each) and Add a finger, which enrolls one with `fprintd-enroll` and shows each touch (fprintd asks for the password through polkit); the lock screen and password prompts accept them |
| `privacy` | Which in-use dots show in the bar (camera, microphone, screen recording, remote access, staying awake, syncs); clipboard history length (`clipboard-watch.sh` restarts the watcher with it); clear the clipboard history (`cliphist wipe`) and the recent files list (`~/.local/share/recently-used.xbel`), each after a second press; Thunderbolt devices bolt knows, with a Thunderbolt controller: allow a waiting one once or always (`boltctl authorize`, `boltctl enroll --policy auto`) and forget a remembered one, each asking for the administrator password through polkit (`-p thunderbolt` opens it); then app permissions of each installed Flatpak app, as in effect (`flatpak info --show-permissions`): network, sound, graphics, all devices, printing, SSH agent, the whole session bus, and its files and folders (remove one, add one with a folder picker); changed with user overrides (`flatpak override --user`), Reset removes them; an app picks up a change at its next start |
| `sharing` | Remote access (WayVNC) with a switch and Details: address to connect to, login (show, copy, new password), listen on (tailnet only, this computer only, local network), port, frame rate, view only, drawing the cursor — read by `wayvnc-toggle.sh`; remote login (sshd, switched with `systemctl enable/disable --now`, which asks for the password through polkit); whether Tailscale makes this computer reachable, with a link to the Network panel |
| `power` | In tabs, one group at a time: **Battery** — battery charge, health, cycles, charge limit, power, temperature, model and age; Limit charging (UPower's charge threshold, through polkit) when the battery supports it; the power profile on the charger and on battery and the level below which it saves power — read by `dots-sessiond`; low battery levels and action; **Idle & sleep** — stay awake; idle times (dim, lock, screen off, suspend) edited in `config/hypr/idle.conf`, which dots-sessiond reloads on save; what the lid does (`-p idle` opens this tab); **Lock screen** — what dots-lock shows (now playing, weather, battery), fingerprint unlock, shaking on a failed attempt, a 24- or 12-hour clock and the accent colour or orange (read by dots-lock when it locks); the background: a random wallpaper, the desktop one or a chosen picture (`lock-background.sh`); the lock bind's keys with Change, which opens Keyboard's key binds on it; Lock now (`lock-screen.sh`), Preview (`dots-lock --preview`) and Test fingerprint (`dots-lock --fingerprint-test`, stopped after 20 s; shown while fingerprint unlock is on); **Firmware**, when the machine has it — the firmware (BIOS) settings this machine has through the kernel's firmware-attributes class (dell-wmi-sysman: battery charging mode, keyboard light timeouts, Fn lock, USB charging when off, start on lid open, charger or dock), shown with the administrator password (`pkexec cat`) and changed one by one (`pkexec tee`), with a note when a change waits for a restart (`-p firmware` opens it) |

## Usage

```bash
settings                        # open on the first panel
settings -p notifications       # open on a panel (also --panel notifications)
settings -s "toast"             # open with a search (also --search toast)
settings -p services --section "Default apps"  # open scrolled to a section, outlined (on its tab)
settings --setting bar-height   # open scrolled to a setting, outlined (the panel that has it)
settings --list-panels          # panel names and titles
settings get                    # every setting as "key value"
settings get bar-height         # one value
settings set bar-height 40      # change one, checked like the window checks it
settings export backup.json     # every setting (shell store, Hyprland choices, default apps) in one file
settings import backup.json     # lists what it changes, then asks before writing
settings schema                 # every panel, section and setting as JSON (the web demo draws itself from it)
settings index                  # what the shell's launcher opens here, as JSON
settings --help
```

The search field at the top of the sidebar (Ctrl+F) turns the panel list
into results, like GNOME Settings: the panels whose name or keywords match,
each with the sections whose title or search words match (marked with a
list icon, `schema::PARTS` names the ones pages build themselves) and the
settings whose label, help text or choices match. Clicking a panel opens
it; clicking a section opens its panel scrolled to it and outlines its card;
clicking a setting opens its panel, scrolls to it and outlines it; the
accent outline stays four seconds. Escape empties the field. In a narrow window the sidebar
shows only icons, scrolling when the window is short (always to keep the
open panel in sight), and widens while you
search or after its top button (folded back by the button beside
"Settings", or by opening a panel).

Ctrl+L or Ctrl+R opens quick jump, a search box over the app like the
shell's launcher: type, move with Up and Down, Enter goes to the panel,
section or setting (`src/palette.rs`).

The shell's launcher lists this app's panels, sections and settings among
its results too (Launcher › Also show › Settings): it reads `settings index`
each time it opens, ranks the titles itself (`LauncherRank.js`), and runs
`settings -p <panel> --section <title>` or `--setting <key>` for the one
picked, so typing `default` there opens Default apps.

Sliders write when released. Text fields write on Enter.

Keyboard: the sidebar and the open panel are two zones. Tab, or Down,
moves through the panel's controls (buttons, switches, dropdowns, sliders,
text fields), round to the first after the last, and Up goes back, with a
ring around the one in focus; the panel scrolls to keep it in sight. Enter
or Space presses it (a dropdown steps to its next choice, a switch flips);
Left and Right step it: a switch off or on, the choice before or after in a
dropdown, a slider one step down or up. Shift+Tab or
Alt+Left go back to the sidebar (Alt+Left first leaves a page inside a
panel, such as Key binds), where Up and Down move between panels and Enter
or Alt+Right open one with the focus on its first control. Alt+Down and
Alt+Up open the next and previous panel from anywhere, also from a text
field; Page Down, Page Up, Home and End scroll the panel; Escape closes a
dialog or empties the search.

The Network, Sound and Bluetooth panels ask the system again every three
seconds while open. Volume sliders stop at the maximum volume set in Volume &
OSD. A Wi-Fi password is handed to `nmcli --ask` on
stdin, so it never appears in the process list.

## UI rules

[`UI.md`](UI.md) has the rules every panel follows: which control to use
for which kind of option, button and input groups, confirmations, wording,
states and layout.

## Build

`dots.sh setup` builds it and installs `~/.local/bin/settings` plus the
`dots-settings.desktop` launcher entry. The icons come from `apps/icons`: the
Lucide icons the apps use, pinned to one Lucide release and kept in the repo, so
a build needs no network for them. A new `ico::NAME` needs
`apps/icons/vendor.sh` first (see `apps/icons/README.md`). By hand:

```bash
cd apps/settings
cargo test
cargo build --release
install -Dm755 target/release/settings ~/.local/bin/settings
```

## Code

| File | What it does |
|------|--------------|
| `src/main.rs` | Command line, window |
| `src/args.rs` | Argument parsing |
| `src/cli.rs` | `settings get`, `settings set` and the `settings import` prompt |
| `src/index.rs` | `settings index`: each panel, section and setting with where it is, more words it is found by and the arguments that open it, for the shell's launcher |
| `src/schemajson.rs` | `settings schema`: panels, sections and settings (Hyprland options included) as JSON with their icons, for the [web demo](https://gren-95.github.io/hyprland-dots-demo/settings.html) |
| `src/backup.rs` | Export and import of every setting; the Backup section on About |
| `src/region.rs` | Time zone, network time and date presets on the Date & time panel |
| `src/schema.rs` | The panels and their settings: file, label, control, default. A test checks every file and type against `Settings.qml` |
| `src/store.rs` | Reading and writing the setting files in the format `Settings.qml` uses |
| `src/app.rs` | The iced app: state, messages, the open panel, window-width layout |
| `src/sidebar.rs` | Panel list and search results; in a narrow window the icon list and its open and fold buttons |
| `src/palette.rs` | Quick jump (Ctrl+L or Ctrl+R): the search box over the app and its results |
| `src/search.rs` | Which panels and settings match a search |
| `src/controls.rs` | A setting as a row: label, help and its control |
| `src/network.rs` | Network panel: nmcli output parsing, actions, view |
| `src/bluetooth.rs` | Bluetooth panel: bluetoothctl output parsing, actions, view |
| `src/audio.rs` | Sound panel: pw-dump parsing, wpctl actions, view |
| `src/soundtest.rs` | Sound panel tests: each speaker saying its channel, the microphone's live level |
| `src/airpods.rs` | AirPods section of the Bluetooth panel: librepods state, airpods.sh actions |
| `src/calendar.rs` | Calendar feeds: the calendar.url line format, editing it |
| `src/hypr.rs` | Hyprland settings the app owns: settings.json, the generated settings.lua, `hyprctl eval` |
| `src/hyprpage.rs` | Panels of plain Hyprland options declared as rows (Windows, Mouse & touchpad); `SHOWN_WHEN` hides rows while their switch is off |
| `src/about.rs` | About panel |
| `src/services.rs` | Services panel |
| `src/onedrive.rs` | OneDrive on the Services panel's Sync tab: onedrive-sync.sh status, Log in, Sync now, Stop |
| `src/sync.rs` | Where the syncs connect, on the Services panel's Sync tab |
| `src/startup.rs` | Apps at login (XDG autostart) on the Services panel |
| `src/units.rs` | Systemd user units on the Services panel |
| `src/optional.rs` | Optional services on the Services panel: a short list of services to turn off, by kind (system units, masked user units, a D-Bus override, Docker's modes) |
| `src/sysunits.rs` | System services (root-level units) on the Services panel |
| `src/updates.rs` | Updates panel: upi and its last run |
| `src/snapshots/` | Snapshots section of the Updates panel: Timeshift actions with progress (mod.rs), its rows (view.rs) |
| `src/timeshift.rs` | Timeshift's list, settings file and usable disks |
| `src/displays.rs` | Displays panel: the picked monitor's settings, switching on and off, mirroring, the keep-or-go-back countdown, and the night light switch |
| `src/resolutions.rs` | The resolutions offered for a monitor: the ones it reports with its aspect ratio and lower ones worked out from its own (`steps_down`), cached per monitor |
| `src/monitors.rs` | The monitors from `hyprctl monitors all -j`: names for people, diagonal, place in the layout |
| `src/arrangement.rs` | The monitor layout drawn to scale: picking, dragging, and snapping a dropped monitor against the others' edges |
| `src/camera.rs` | Camera panel: pw-dump parsing (cameras, their users, the default), the tester's view |
| `src/camfeed.rs` | The tester's live picture: gst-launch writing raw RGBA pictures of the preview size to stdout, at most 15 a second passed on |
| `src/users.rs` | Users panel: picture and full name through AccountsService |
| `src/firmware.rs` | Firmware section of the Power & lock panel: firmware-attributes, read and written through pkexec |
| `src/hardware.rs` | What the machine has (backlight, keyboard light, light sensor, battery, lid), read again every few seconds; settings that need one show only with it |
| `src/fingerprint.rs` | Fingerprint section of the Users panel: fprintd-list, fprintd-enroll progress, fprintd-delete |
| `src/privacy.rs` | Clearing the clipboard history and recent files on the Privacy panel |
| `src/changed.rs` | The changed settings on About and the per-panel reset |
| `src/thunderbolt.rs` | Thunderbolt devices on the Privacy panel: boltctl list, authorize, enroll, forget |
| `src/flatpak.rs` | App permissions in the Privacy panel: Flatpak permissions and user overrides |
| `src/sharing.rs` | Sharing panel: remote access, SSH, tailnet |
| `src/vnc.rs` | Remote access (WayVNC) Details on the Sharing panel |
| `src/proton.rs` | Proton versions on the Gaming panel |
| `src/gaming.rs` | Game mode switch and the Display rows on the Gaming panel |
| `src/hiddenapps.rs` | Hidden apps on the Launcher panel |
| `src/focus.rs` | Keyboard focus: the focusable wrapper, Tab and scrolling to the focused control |
| `src/tailscale.rs` | Tailscale row and its Details in the VPN list |
| `src/vpn.rs` | VPN section of the Network panel: list, details, import, WireGuard setup |
| `src/notifapps.rs` | Per-app notification rules on the Notifications panel |
| `src/power.rs` | Battery block on the Power & lock panel |
| `src/powertab.rs` | The Power & lock panel's tabs: which section is on which, the tab search and `-p` open |
| `src/locktab.rs` | Locking section of the Lock screen tab: the lock bind, Lock now, Preview, the fingerprint test |
| `src/memory.rs` | Memory modules (udev), use (/proc/meminfo) and swap |
| `src/infocache.rs` | Disk cache for slow About facts (~/.cache/dots-settings) |
| `src/infoview.rs` | Fact rows, tiles, battery and network blocks shared by About, Power and Network |
| `src/sysinfo.rs` | What the system is, for About: hardware, battery, network, packages, repository |
| `src/windows.rs` | The Windows rows |
| `src/windowrules.rs` | Window rules on the Windows panel |
| `src/mouse.rs` | The Mouse & touchpad rows |
| `src/defaultapps.rs` | Default apps tab of the Services panel: desktop entries, roles |
| `src/shortcuts.rs` | Key binds page of the Keyboard panel |
| `src/keysearch.rs` | Key-combo search, the rules of the Super+F1 viewer |
| `src/themes.rs` | Icon and cursor themes on the Appearance panel |
| `src/appearance.rs` | GTK theme and wallpaper picker on the Appearance panel |
| `src/idle.rs` | Idle times: the variables in idle.conf |
| `src/placement.rs` | Item placement on the Bar panel: placement files and the live tray list |
| `src/keyboard.rs` | Keyboard panel and the XKB layout list |
| `src/system.rs` | Running nmcli and bluetoothctl on a background thread |
| `src/ui.rs` | Shared pieces: section cards, list rows, action buttons |
| `src/popover.rs` | A popover: content floating under a control, over the rows below (the options of dropdowns, checkbox dropdowns and More), closed by a pick, a click outside or Escape |
| `src/widest.rs` | Sizing by the widest of several: a dropdown field as wide as its longest option |
| `src/reveal.rs` | Scrolling a panel to a setting's row (a widget operation) |
| `src/style.rs` | Colours from `config/quickshell/Theme.qml` and widget styles |

To add a setting, add its row to `_schema` in `Settings.qml` first, then a
`Setting` to a panel in `src/schema.rs`.

## Checking the UI

`scripts/screenshot.sh <panel> <out.png> [height] [scroll]` starts the debug
build on a panel, floats it, saves the panel part as a picture and closes
it again; `scroll` moves the window up so the lower part of a long panel
shows. Pages that read system state every few seconds say so in
`Page::polls` (schema.rs); nothing else needs wiring for that.

