# Network flyout and dots-net (replaces nm-applet)

Date: 2026-12-08
Status: approach and layout approved by the owner (2026-12-08); builder check done

## Why

nm-applet is the last GTK tray app in the session. The owner does not want a
tray app; networking should be a built-in part of the bar like the Bluetooth
flyout, with the logic in Rust.

## What nm-applet does today (all of it must be covered or consciously dropped)

- Tray icon: Wi-Fi/wired signal; menu to join networks, wired, VPN switches
  (Proton WireGuard, Tailscale through the NetworkManager plugin).
- NetworkManager **secret agent**: the password dialog when joining a
  secured network without saved secrets, or when NetworkManager re-asks
  (password changed). Without an agent such a connect fails.
- Notifications when a connection comes up or drops.
- Started by `config/scripts/restart.sh` (`nm-applet --indicator`), listed in
  `deps.sh`, special-cased in `TrayItem.qml` (icon tint), mentioned in
  `ConnectivityModule.qml`, `TailscaleService.qml`, `DESIGN.md`, docs.

## Goals

- A **Network** bar icon (signal strength / wired / offline / VPN badge)
  that opens a flyout in the style of the Bluetooth flyout
  (`ConnectivityModule.qml`, `BarFlyout.qml`, keyboard navigation, pin,
  `popupManager` single-open policy).
- Flyout content (approved sketch):

  ```
   ┌ Wi-Fi ───────────────────────── [on ●] ┐
   │ ✓ TimeCapsule        󰤨  Connected   ⌄  │  ← details: IP, forget
   │   Neighbour-5G       󰤥  󰌾               │
   │   CafeGuest          󰤢                  │
   │   ↻ Scanning…                           │
   ├ VPN ────────────────────────────────────┤
   │   Tailscale          gren-95.github [●] │
   │   Proton FI-62                     [●] │
   │   Proton FI-33                     [ ] │
   ├─────────────────────────────────────────┤
   │ Wired: not connected · Network settings │
   └─────────────────────────────────────────┘
  ```

  - Wi-Fi radio on/off; networks sorted connected first, then saved, then by
    signal; lock glyph for secured; one row per SSID (strongest AP).
  - Click a network: connect. Saved → activate. New open network → connect.
    New secured network → the row expands into an inline password field
    (Enter connects, Esc cancels), with a show-password toggle.
  - Connected row details: IP address, Forget.
  - VPN section: every NetworkManager VPN/WireGuard connection and Tailscale
    (when installed) with a switch. One VPN at a time, in dots-net and the
    settings app alike (no NetworkManager dispatcher script): turning a VPN on
    takes the other NetworkManager VPNs and a running Tailscale down first,
    turning Tailscale on takes the NetworkManager VPNs down first.
  - Footer: wired state; "Network settings" opens `settings -p network`.
  - Rescan when the flyout opens and every 10 s while it is open.
- A **password prompt** for every other secret request (NetworkManager asks
  while the flyout is closed, or re-asks after a wrong password): centred
  top-drawer prompt in the style of `PolkitPrompt.qml` ("Wi-Fi network
  'X' needs a password"), Enter / Esc, wrong-password message on retry.
- **Toasts** through `EventToasts.qml`: "Connected to X", "Wi-Fi
  disconnected", in the existing toast style (VPN toasts already exist).
- nm-applet leaves the session: not started, removed from deps, its tray
  special case and comments removed or updated.

## Non-goals

- Enterprise Wi-Fi (802.1X), hidden-network entry, hotspot, editing
  connections, VPN plugin login dialogs (OpenVPN username/password etc.):
  the flyout links to the settings app; secret requests the prompt cannot
  answer are cancelled with a toast "… needs a login the bar cannot ask
  for: use Network settings".
- Mobile broadband, Bluetooth tethering.
- Replacing the settings app's Network panel.

## Anti-goals

- A connect silently failing because nobody answered a secret request
  (the reason the agent exists).
- Two agents fighting: nm-applet must not run alongside.
- The bar or flyout freezing while NetworkManager is slow (all D-Bus work in
  dots-net, never blocking QML).
- Passwords written to logs or kept in QML properties after use.

## Approach (approved)

1. **Rust service + QML flyout (picked).** `dots-net` (Rust, zbus) talks to
   NetworkManager and is the secret agent; Quickshell draws the bar icon,
   the flyout and the prompt, matching the existing bar exactly.
2. Rust service + Rust/iced layer-shell popup: everything Rust but a
   separate window imitating the bar; rejected for look/placement drift and
   more work.

## Architecture

- **`apps/network`**, binary **`dots-net`**, installed to
  `~/.local/bin/dots-net` by `dots.sh setup` (required step, like
  dots-lock). Dependencies: `zbus` 5 (tokio), `tokio`, `serde`,
  `serde_json` (all already used in the repo's apps). No others without the
  owner's OK.
- **One long-running process**, started by Quickshell as a `Process`
  (`dots-net serve`), restarted by Quickshell if it exits. Protocol: JSON
  lines.
  - stdout events: `{"state": {...}}` full snapshot on every change
    (wifi enabled, networks [ssid, signal, secured, saved, active], wired,
    vpns [name, uuid, kind, active], tailscale {installed, running,
    tailnet}, connecting ssid, last error); `{"secret": {"id", "ssid" or
    connection name, "kind": "wifi"|"other", "retry": bool}}`;
    `{"result": {"cmd", "ok", "error"}}`; `{"toast": {"text"}}`.
  - stdin commands: `scan`, `wifi {on}`, `connect {ssid, password?}`,
    `activate {uuid}`, `disconnect {uuid}`, `forget {uuid}`,
    `vpn {uuid, on}`, `tailscale {on}`, `secret {id, password}`,
    `cancel {id}`.
- **Secret agent**: dots-net registers with
  `org.freedesktop.NetworkManager.AgentManager` (identifier `dots.net`),
  implements `org.freedesktop.NetworkManager.SecretAgent`
  (`GetSecrets`, `CancelGetSecrets`, `SaveSecrets`, `DeleteSecrets`).
  Wi-Fi PSK/SAE/WEP requests become `secret` events and wait for the
  answer; anything else is refused at once (with the toast above).
  Secrets are saved by NetworkManager (system-owned connection,
  `psk-flags` 0), as nm-applet does today.
- **QML side**: `NetworkService.qml` (root-scope instance, see DESIGN.md
  warning) owns the Process and the parsed state; `NetworkModule.qml` (bar
  icon + flyout, beside `ConnectivityModule`), `WifiRow.qml`,
  `NetworkPrompt.qml` (the prompt). Passwords go straight from the text
  field to `write()` and the field is cleared.
- **Bar icon** glyphs: Nerd Font Wi-Fi strength (4 steps), wired, offline;
  a small dot when a VPN is up.

## Install and cleanup

- `restart.sh`: stop starting nm-applet (and `pkill -x nm-applet` stays so
  an old one goes away); dots-net is started by Quickshell, not here.
- `deps.sh`: drop `nm-applet` from the required commands (the package stays
  installed, see Decisions); `doctor.sh`: fail when `~/.local/bin/dots-net`
  is missing or `--version` fails; warn when nm-applet is running.
- `TrayItem.qml` nm-applet tint, `ConnectivityModule.qml`,
  `TailscaleService.qml`, `DESIGN.md`, `docs/*`, `config/scripts/README.md`
  updated.

## Testing

- Rust unit tests: JSON protocol (parse every command, serialise every
  event), network list building (dedupe by SSID, sort order, signal
  buckets), secret-request classification (Wi-Fi PSK/SAE/WEP vs other),
  one-VPN handling for Tailscale.
- QML has no test harness; manual checks: join a saved network, a new
  secured network (inline password, wrong password then right), toggle
  Wi-Fi, VPN switches incl. Tailscale, prompt while the flyout is closed
  (forget a network's password in settings, reconnect), toasts, keyboard
  navigation, dots-net killed → restarted by Quickshell.

## Decisions from the builder check

- **Wrong password, flyout open** (my call): a `secret` request with
  `retry` for the SSID being joined from the flyout shows in that row
  ("Wrong password", field kept focused); otherwise the top prompt. Giving
  up (Esc, cancel, flyout closed) on a connection that was created by this
  join and never connected deletes it, so no "saved" network with a bad
  password is left behind.
- **Toasts** (my call): new store switch `toast-network` (default on), added
  to the settings app's toast switches next to the existing ones
  (`apps/settings/src/schema.rs`, the "charger/vpn/audio/layout" group);
  "Connected to X" / "Wi-Fi disconnected" use it. WireGuard/VPN up and down
  toasts come from dots-net under the existing `vpn` switch, and
  `TailscaleService.qml` is replaced by dots-net's `tailscale` state. The
  "needs a login the bar cannot ask for" toast ignores the switches.
- **Tailscale** (my call): dots-net runs the `tailscale` CLI (`status
  --json`, `up`, `down`; the user is the operator), as the settings app
  does. The NetworkManager "Tailscale" plugin connection is hidden from
  the VPN list and its secret requests are refused.
- **Locked screen** (my call): a secret request while dots-lock is running
  (`$XDG_RUNTIME_DIR/dots-lock.locked` present, or `pgrep -x dots-lock`)
  is held and shown after unlock if NetworkManager is still waiting; if
  NetworkManager cancels first, toast "Wi-Fi X needs its password: open
  the network flyout".
- **nm-applet package** (owner): kept installed (nm-connection-editor stays
  for enterprise Wi-Fi and similar); only no longer started. doctor warns
  when nm-applet runs. The package's `/etc/xdg/autostart` entry gets a
  systemd unit (`app-nm\x2dapplet@autostart.service`) that this session does
  not start (checked 2026-12-08: inactive); setup still writes a per-user
  `~/.config/autostart/nm-applet.desktop` with `Hidden=true` (my call) so it
  cannot come back that way.

## Left to the builder

- Module/file split inside `apps/network`; how NetworkManager state is
  watched (signals vs. polling `Devices`/`AccessPoints` properties).
- Exact glyphs, spacing and colours within the Bluetooth flyout's style.
- Debounce of state snapshots.
