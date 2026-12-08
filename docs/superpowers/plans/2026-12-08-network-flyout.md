# Network flyout + dots-net Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace nm-applet with `dots-net` (Rust NetworkManager client + secret agent) and a Quickshell Network flyout and password prompt.

**Architecture:** `dots-net serve` runs as a child of Quickshell, speaks JSON lines (state/secret/result/toast events out, commands in), and does all NetworkManager D-Bus work plus the `tailscale` CLI. QML draws a bar icon + Bluetooth-style flyout (`NetworkModule.qml`) and a PolkitPrompt-style prompt (`NetworkPrompt.qml`) from `NetworkService.qml`.

**Tech Stack:** Rust 2024, zbus 5 (tokio), tokio, serde, serde_json; Quickshell QML.

**Spec:** `docs/superpowers/specs/2026-12-08-network-flyout-design.md`

## Global Constraints

- Crate `apps/network`, package/binary `dots-net`, installed to `~/.local/bin/dots-net`; Quickshell starts it by full path (`~/.local/bin` is not in Hyprland's PATH).
- Dependencies exactly: `zbus = { version = "5", default-features = false, features = ["tokio"] }`, `tokio = { version = "1", features = ["rt", "macros", "time", "io-std", "io-util", "process", "sync"] }`, `serde = { version = "1", features = ["derive"] }`, `serde_json = "1"`. Nothing else.
- `[profile.release] lto = "thin"`, `strip = true`; `rustfmt.toml` `max_width = 120`; builds with `--locked`; `apps/network/target/` in `.gitignore`.
- Protocol: one JSON object per line, UTF-8, both directions. Field names exactly as in the Interfaces blocks.
- Toast switch: key `network` in the existing `event-toasts.json` map (default `true`), not a separate file (ruling: the spec's `toast-network` predates finding the map). Proton/WireGuard toasts use key `vpn`. The "needs a login the bar cannot ask for" toast ignores switches.
- Bar placement id for the new module: `wifi` (label "Network"); `network` is already the Bluetooth module's id.
- Copy: flyout sections "Wi-Fi", "VPN"; footer "Network settings"; prompt title "Wi-Fi network '<ssid>' needs a password"; retry text "Wrong password"; refusal toast "<name> needs a login the bar cannot ask for: use Network settings"; held-while-locked toast "Wi-Fi <ssid> needs its password: open the network flyout"; connect toasts "Connected to <ssid>", "Wi-Fi disconnected"; VPN toasts "VPN up" / "VPN down" with the connection name.
- Passwords never logged, never stored in QML properties after `write()`.
- Branch: `network-flyout` from current `one-vpn-fix`. Stage only named files; the owner's unrelated uncommitted changes stay untouched (hunk-only staging for shared files).
- Commit style: "As a user … so that …", no Co-Authored-By.

## Review Focus

- A secured network chosen with the flyout already showing a stale list (AP vanished): connect must fail with a visible error, not hang the row. Test `connect_to_missing_ssid_reports_error` (Task 3).
- Two secret requests at once (Wi-Fi re-ask + a VPN): Wi-Fi gets a prompt, the VPN one is refused, ids never mixed. Test `concurrent_requests_keep_their_ids` (Task 4).
- Quickshell restarted mid-request: the old `dots-net` exits on stdin EOF and NetworkManager's pending request is cancelled, not left hanging. Test `stdin_eof_ends_serve` (Task 5).
- SSIDs that are not valid UTF-8 or empty (hidden APs): shown escaped / skipped, never crash. Test `ssid_bytes_are_escaped_and_empty_skipped` (Task 2).
- Wi-Fi radio off / no Wi-Fi device (desktop): state reports `wifi.available=false`, flyout shows only VPN and wired. Test `no_wifi_device_is_unavailable` (Task 2).

---

### Task 1: Crate, protocol types, `--version`

**Files:** Create `apps/network/{Cargo.toml,Cargo.lock,rustfmt.toml,README.md}`, `apps/network/src/{main.rs,protocol.rs}`; Modify `.gitignore`.

**Interfaces — Produces (`protocol.rs`):**
- `#[serde(tag = "cmd", rename_all = "kebab-case")] pub enum Command { Scan, Wifi { on: bool }, Connect { ssid: String, password: Option<String> }, Activate { uuid: String }, Disconnect { uuid: String }, Forget { uuid: String }, Vpn { uuid: String, on: bool }, Tailscale { on: bool }, Secret { id: u64, password: String }, Cancel { id: u64 }, Pause { on: bool } }`
- `pub struct State { wifi: WifiState, networks: Vec<Network>, wired: Wired, vpns: Vec<Vpn>, tailscale: Tailscale, connecting: Option<String>, error: Option<String> }`; `WifiState { available: bool, enabled: bool, scanning: bool }`; `Network { ssid: String, signal: u8, secured: bool, saved: Option<String> /* uuid */, active: bool }`; `Wired { available: bool, connected: bool }`; `Vpn { uuid: String, name: String, kind: String, active: bool }`; `Tailscale { installed: bool, running: bool, tailnet: String }` — all `Serialize, Deserialize, Clone, PartialEq, Debug, Default`.
- `#[serde(rename_all = "kebab-case")] pub enum Event { State(State), Secret { id: u64, name: String, kind: SecretKind, retry: bool }, Result { cmd: String, ok: bool, error: Option<String> }, Toast { text: String, key: Option<String> } }` (externally tagged: `{"state":{…}}`), `#[serde(rename_all="lowercase")] pub enum SecretKind { Wifi, Other }`.
- `pub fn parse_command(line: &str) -> Result<Command, String>`, `pub fn event_line(e: &Event) -> String` (no trailing newline).

- [ ] Tests first: `parses_every_command` (one JSON line per variant, e.g. `{"cmd":"connect","ssid":"Café","password":"p w"}` → `Connect{ssid:"Café",password:Some("p w")}`), `rejects_unknown_command` (`{"cmd":"x"}` → Err), `event_lines_are_single_line_json` (each `Event` variant: no `\n`, round-trips through serde_json, `State` serialises as `{"state":{…}}`). Run `cargo test --locked --manifest-path apps/network/Cargo.toml` → FAIL, implement, PASS.
- [ ] `main.rs`: `--version` prints `dots-net <version>`; `serve` (Task 5); else usage, exit 1. Release build passes.
- [ ] Commit.

### Task 2: NetworkManager reading and state building

**Files:** Create `apps/network/src/{nm.rs,networks.rs}`.

**Interfaces:**
- `networks.rs` (pure): `pub struct Ap { ssid: Vec<u8>, strength: u8, secured: bool }`; `pub fn build_networks(aps: &[Ap], saved: &[(Vec<u8>, String)], active_ssid: Option<&[u8]>) -> Vec<Network>` — one row per SSID (strongest), hidden (empty) SSIDs skipped, non-UTF-8 bytes shown via `String::from_utf8_lossy`, order: active, then saved, then strength desc, then name. `pub fn signal_bucket(strength: u8) -> u8` (0–3: <25, <50, <75, ≥75).
- `nm.rs`: `pub struct Nm { conn: zbus::Connection }`, `pub async fn connect() -> zbus::Result<Nm>`, `pub async fn snapshot(&self) -> State` (never panics; missing pieces → defaults), `pub async fn changes(&self) -> impl Stream<Item = ()>` (NetworkManager `PropertiesChanged`/`StateChanged`, device and AP added/removed, `ActiveConnection` changes; debounced 300 ms). Proxies: `org.freedesktop.NetworkManager` (`GetDevices`, `WirelessEnabled`, `ActiveConnections`), `.Device` (`DeviceType` 2 = wifi, 1 = ethernet, `State` 100 = activated), `.Device.Wireless` (`GetAllAccessPoints`, `RequestScan`, `LastScan`), `.AccessPoint` (`Ssid`, `Strength`, `Flags`, `WpaFlags`, `RsnFlags`; secured = any non-zero), `.Settings` (`ListConnections`) and `.Settings.Connection` (`GetSettings`: `connection.type`, `connection.id`, `connection.uuid`, `802-11-wireless.ssid`, `vpn.service-type`). VPN list: types `vpn` and `wireguard`, excluding `vpn.service-type` `org.freedesktop.NetworkManager.tailscale`.

- [ ] Tests first (`networks.rs`): `dedupes_by_ssid_keeping_strongest`, `orders_active_saved_then_signal`, `ssid_bytes_are_escaped_and_empty_skipped`, `signal_buckets` (24→0, 25→1, 74→2, 75→3). And in `nm.rs` a pure helper test `no_wifi_device_is_unavailable` for `fn wifi_state(device_types: &[u32], enabled: bool) -> WifiState`. FAIL → implement → PASS.
- [ ] Manual: hidden `dots-net state` subcommand prints one `event_line(State)`; on this laptop it lists TimeCapsule active, Proton FI-33/FI-62 in `vpns`, `wifi.available=true`.
- [ ] Commit.

### Task 3: Commands (Wi-Fi, connections, VPN, Tailscale)

**Files:** Create `apps/network/src/{commands.rs,tailscale.rs}`.

**Interfaces:**
- `tailscale.rs`: `pub fn parse_status(json: &str) -> Tailscale` (`BackendState == "Running"`, `CurrentTailnet.Name`), `pub async fn status() -> Tailscale` (`tailscale status --json --peers=false`; not installed → `installed=false`), `pub async fn set(on: bool) -> Result<(), String>` (`tailscale up|down`).
- `commands.rs`: `pub async fn run(nm: &Nm, cmd: Command, pending: &mut Joins) -> Event::Result`. `Connect`: saved → `ActivateConnection`; new → `AddAndActivateConnection` with `802-11-wireless` (ssid bytes) and, if `password`, `802-11-wireless-security` (`key-mgmt` `wpa-psk` or `sae` per AP flags, `psk`); record the new connection path in `Joins` (map ssid → path) so a give-up deletes it (Task 4). Unknown SSID → `Result{ok:false, error:"<ssid> is out of range"}`. `Vpn{on:true}` and `Tailscale{on:true}` follow the one-VPN rule (in the apps, no dispatcher script): `Tailscale` on → deactivate active NM `vpn`/`wireguard` first; `Vpn` on → deactivate the other active NM `vpn`/`wireguard` connections (not NM's Tailscale plugin one) and `tailscale down` when Tailscale runs, then activate. `Forget` → `Settings.Connection.Delete`. `Wifi` → set `WirelessEnabled`. `Scan` → `RequestScan({})` on every Wi-Fi device (errors ignored: NM rate-limits).
- [ ] Tests first: `parses_tailscale_status` (Running + tailnet name; Stopped; garbage → `installed=true, running=false`), `connect_to_missing_ssid_reports_error` (pure `fn find_ap<'a>(aps: &'a [Ap], ssid: &str) -> Result<&'a Ap, String>`), `key_mgmt_from_flags` (`fn key_mgmt(rsn_flags: u32, wpa_flags: u32) -> &'static str`: SAE bit `0x400` in RSN → `"sae"`, else `"wpa-psk"`). FAIL → implement → PASS.
- [ ] Manual (owner at the keyboard): via a hidden `dots-net cmd '<json>'` subcommand: `vpn` on FI-33 then FI-62 (one stays), `tailscale` on (Proton goes down), `scan`.
- [ ] Commit.

### Task 4: Secret agent

**Files:** Create `apps/network/src/agent.rs`.

**Interfaces:**
- `pub fn classify(setting_name: &str, conn_type: &str, vpn_service: &str) -> SecretKind` — `802-11-wireless-security` on type `802-11-wireless` → `Wifi`; everything else (incl. tailscale plugin, 802.1X, OpenVPN) → `Other`.
- `pub struct Agent` implementing `#[zbus::interface(name = "org.freedesktop.NetworkManager.SecretAgent")]` at `/org/freedesktop/NetworkManager/SecretAgent`: `GetSecrets(a{sa{sv}}, o, s, as, u) -> a{sa{sv}}`, `CancelGetSecrets(o, s)`, `SaveSecrets`, `DeleteSecrets` (no-ops). Registered with `AgentManager.RegisterWithCapabilities("dots.net", 0)`. `Other` → reply error `org.freedesktop.NetworkManager.SecretAgent.NoSecrets` at once and emit the refusal toast. `Wifi` → new id, emit `Event::Secret{retry: flags & 0x2 (REQUEST_NEW) != 0}`, await `Secret{id}`/`Cancel{id}` on a per-id oneshot (timeout 120 s → `UserCanceled`); answer `{"802-11-wireless-security": {"psk": <password>}}`. While locked (`$XDG_RUNTIME_DIR/dots-lock.locked` exists and `pgrep -x dots-lock` succeeds) hold the event until unlock (poll 2 s); NM cancel while held → held-while-locked toast. Give-up (`Cancel` or timeout or NM cancel) for an ssid in `Joins` → delete that connection.
- [ ] Tests first: `classifies_wifi_and_other` (wifi psk → Wifi; vpn openvpn → Other; tailscale plugin → Other; `802-1x` → Other), `concurrent_requests_keep_their_ids` (pure `Pending` map: two inserts get distinct ids, answering id 2 resolves only id 2), `retry_flag_from_nm_flags` (flags 0x3 → retry true, 0x1 → false). FAIL → implement → PASS.
- [ ] Commit.

### Task 5: `serve` loop

**Files:** Modify `apps/network/src/main.rs`; Create `apps/network/src/serve.rs`.

**Interfaces:** `pub async fn serve(stdin: impl AsyncBufRead + Unpin, stdout: impl AsyncWrite + Unpin) -> Result<(), String>` — connects to NM, registers the agent, emits `State` at start and after every debounced change, after each command, and every 5 s for Tailscale (skipped while `Pause{on:true}`); emits `Toast`s for Wi-Fi active SSID changes (`Connected to <ssid>` / `Wi-Fi disconnected`, key `network`), NM VPN up/down and Tailscale running changes (`VPN up`/`VPN down` + name or tailnet, key `vpn`; replaces TailscaleService's toast); unparseable input → `Result{cmd:"?", ok:false, error}`; returns on stdin EOF after unregistering the agent (NM then cancels pending requests).
- [ ] Tests first: `stdin_eof_ends_serve` and `bad_line_reports_error` using a pure `fn handle_line(line) -> Either<Command, Event>` plus a `serve_io` seam that takes a fake backend trait `Backend { snapshot, run }` (one test double in `serve.rs` tests). FAIL → implement → PASS.
- [ ] Manual: `printf '{"cmd":"scan"}\n' | dots-net serve | head -3` prints a state line and a result line, exits after EOF.
- [ ] Commit.

### Task 6: QML: service, bar icon, flyout, prompt, toasts

**Files:** Create `config/quickshell/{NetworkService.qml,NetworkModule.qml,WifiRow.qml,NetworkPrompt.qml}`; Modify `shell.qml` (root-scope `NetworkService { id: netService }` declared with the other root stores; `NetworkModule` beside `ConnectivityModule` with placement id `wifi`; `NetworkPrompt` with the other overlays; moduleEntries entry `{ id: "wifi", label: "Network", … }`), `Settings.qml` (placement default for `wifi`: `"bar"`; `eventToasts` default gains `network: true`), `EventToasts.qml` (show `netService` toasts by `key` via `want(key)`, key-less always; remove the `TailscaleService` block), `TrayItem.qml` (drop nm-applet tint), `DESIGN.md` (new files in the tables; Connectivity text), delete `TailscaleService.qml` and its `_singletons`/game-mode Binding uses (game mode → `netService.paused`).

**Interfaces:** `NetworkService`: `property var state`, `signal secretRequested(int id, string name, string kind, bool retry)`, `signal toast(string text, string key)`, `function send(obj)` (`proc.write(JSON.stringify(obj) + "\n")`), `property bool paused` → sends `pause`. Process: `command: [Paths.home + "/.local/bin/dots-net", "serve"]`, `stdinEnabled: true`, `stdout: SplitParser`, restarted 2 s after exit.
- [ ] Build to the spec's sketch and copy (Global Constraints); keyboard navigation and pin like `ConnectivityModule`; on open send `scan` and again every 10 s while open; inline password row for `secured && !saved` with a show-password toggle; retry for the row being joined while open, else `NetworkPrompt`; password field cleared right after `send`.
- [ ] Verify: `qs -c dots` (or the repo's reload) logs no QML errors (`journalctl --user` / qs log); screenshot the flyout open next to the Bluetooth flyout; look at it.
- [ ] Commit (QML files only).

### Task 7: Settings app toast switch

**Files:** Modify `apps/settings/src/schema.rs` (the `event-toasts.json` toggles near line 1201: add `network` "Network (Wi-Fi connected / lost)" default on), its tests if they enumerate keys; README line. Hunk-only staging (owner edits in schema.rs).
- [ ] Test first: extend the existing event-toasts test (search.rs/store.rs pattern) with `network`; FAIL → add → PASS; `cargo test --locked` and release build pass; install to `~/.local/bin/settings`.
- [ ] Commit.

### Task 8: Install, doctor, retire nm-applet

**Files:** Modify `dots.sh` (`setup_network`: build `apps/network`, install `~/.local/bin/dots-net`, write `~/.config/autostart/nm-applet.desktop` with `[Desktop Entry]\nHidden=true`; required step next to `setup_lockscreen`), `config/scripts/restart.sh` (drop the nm-applet start and its report line; keep `pkill -x nm-applet`), `config/scripts/lib/deps.sh` (drop `nm-applet` from required), `config/scripts/doctor.sh` (`check_network`: fail when `dots-net --version` fails; warn when `pgrep -x nm-applet`), `config/quickshell/ConnectivityModule.qml` header comment, `docs/INSTALL.md`, `docs/DAEMONS.md`, `config/scripts/README.md`, `apps/network/README.md`.
- [ ] `shellcheck`/`shfmt` clean; `bash -n dots.sh`; doctor shows the new check.
- [ ] Commit.

### Task 9: Switch-over checks (owner)

- [ ] Install (`dots.sh setup` steps or by hand), `pkill nm-applet`, reload Quickshell. Check: flyout opens from the bar and by keyboard; join a saved network; join a new secured network (wrong then right password inline); forget it; Wi-Fi off/on; FI-33 → FI-62 → Tailscale switching keeps one on; prompt while the flyout is closed (forget TimeCapsule's password in settings, reconnect); toasts; `pkill dots-net` → back within 2 s; no tray icon.
- [ ] Record results in `apps/network/README.md` "Verified", commit.
