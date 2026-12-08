# dots-net

The network client of the dots, replacing nm-applet. It reads NetworkManager (Wi-Fi networks, wired, VPNs) and
Tailscale, does what the bar's Network flyout asks of it (join, leave and forget networks, switch the Wi-Fi radio, VPNs
and Tailscale), and is NetworkManager's secret agent: when a connection needs a Wi-Fi password, NetworkManager asks
dots-net, which asks the user through Quickshell. Rust (`zbus` 5, `tokio`), no GUI: Quickshell draws the flyout, the
password prompt and the toasts, and speaks to `dots-net serve` in JSON lines, one JSON object per line on stdin
(commands) and stdout (events).

Design: `docs/superpowers/specs/2026-12-08-network-flyout-design.md`.

## Running

```bash
dots-net --version   # prints "dots-net <version>"; doctor.sh runs it
dots-net serve       # the long-running process: commands on stdin, events on stdout, ends on stdin EOF
dots-net state       # debugging: prints one snapshot as an event line and exits
dots-net cmd '<json>' # debugging: runs one command (e.g. {"cmd":"scan"}) and prints its result;
                      # a password given here shows in the process list
```

`dots.sh setup` builds it and installs it to `~/.local/bin/dots-net` (a required step: without it a Wi-Fi network that
needs a password cannot be joined). `~/.local/bin` is not in Hyprland's PATH, so Quickshell calls it by full path.

## Where it runs

`config/quickshell/NetworkService.qml` (one instance, `netService`, in `shell.qml`'s root scope) runs
`~/.local/bin/dots-net serve` as a `Process` and starts it again 2 s after it exits. `restart.sh` does not start it.
Game mode sends `pause` so Tailscale is not read while a game runs. When Quickshell goes away stdin closes, and `serve`
unregisters the agent and exits, so NetworkManager cancels whatever it was still asking. nm-applet must not run beside
it (two agents would fight over each request): `dots.sh setup` writes a per-user `~/.config/autostart/nm-applet.desktop`
with `Hidden=true` (an existing one is never overwritten: left alone when it has `Hidden=true`, otherwise setup warns and
nm-applet can keep starting from it), `restart.sh` stops a leftover one, and `doctor.sh` warns when one runs.

## Protocol

Commands, one per line on stdin (`{"cmd": "...", ...}`):

| `cmd` | Fields | Does |
|---|---|---|
| `scan` | | Asks for a Wi-Fi scan |
| `wifi` | `on` | Wi-Fi radio on or off |
| `connect` | `ssid`, `password?` | Joins a network: saved, open, or new with the password given (without one, the secret agent asks) |
| `activate` / `disconnect` / `forget` | `uuid` | Activates, drops or deletes a saved connection |
| `vpn` | `uuid`, `on` | A NetworkManager VPN or WireGuard connection; on takes the other NetworkManager VPNs (not NetworkManager's Tailscale plugin connection) and a running Tailscale down first, and what would not go down is in the `result` error without stopping the connection |
| `tailscale` | `on` | `tailscale up` / `down`; on takes the NetworkManager VPNs down first |
| `secret` | `id`, `password` | Answers a `secret` event |
| `cancel` | `id` | Gives a `secret` event up |
| `pause` | `on` | Stops (or resumes) reading Tailscale |

Events, one per line on stdout, each an object with one key:

| Event | Fields | Meaning |
|---|---|---|
| `state` | `wifi {available, enabled, scanning}`, `networks [{ssid, signal, secured, saved, active}]`, `wired {available, connected}`, `vpns [{uuid, name, kind, active}]`, `tailscale {installed, running, tailnet}`, `connecting`, `error` | The full snapshot, sent at the start and whenever it changes |
| `result` | `cmd`, `ok`, `error` | The end of a command, or of a line that is no command (`cmd` is `?`) |
| `secret` | `id`, `name`, `kind` (`wifi` or `other`), `retry` | NetworkManager wants a Wi-Fi password; `retry` means the last one was wrong. Answer with `secret` or `cancel` |
| `secret-gone` | `id` | The request ended without an answer (about 110 s, or NetworkManager took it back): its prompt closes |
| `toast` | `text`, `key?` | A notice for `EventToasts.qml`: `key` is the event-toasts switch (`network`, `vpn`); without one it always shows |

`networks[].saved` is the UUID of the saved connection a click on the row acts on. A network saved more than once gets
the connection that is up on its active row, so that Disconnect and Forget reach it, and else the one that connected
last (the smallest UUID when none did). A network counts as `secured` when it asks for privacy or announces WPA or RSN
key management; the WPS bits of its flags do not.

`connecting` is the network a join is for, until it is up, the join failed, or 30 s. `error` is the last command's, or
"Could not connect to <ssid>" when NetworkManager took a join and the Wi-Fi device then gave up on it (or the network
was not up after 30 s with the device idle) until the next command starts. A password the user gave up is no error.

An invalid line gets a `result` with `ok:false` and a fixed error text (`invalid JSON` or `invalid command`), never an
echo of the line, because any field of it can be a password.

## The secret agent

`serve` registers with NetworkManager's `AgentManager` under the identifier `dots.net` and implements
`org.freedesktop.NetworkManager.SecretAgent`. A Wi-Fi password request (WPA, WPA3, WEP) becomes a `secret` event and
waits for the user; NetworkManager saves the password with the connection. Anything else is refused at once with a
toast that sends the user to Network settings: 802.1X logins, VPN plugins and NetworkManager's own Tailscale plugin.
Requests that may not ask the user (automatic connects) are refused without a word. While dots-lock is running a request
is held and shown after unlock; if NetworkManager cancels first, a toast says which network needs its password. Giving
up on a connection this program created for a join (Esc, cancel, flyout closed) deletes it, so no saved network with a
bad password stays behind; so does ending (stdin EOF) before the join connected. Passwords are never logged, and no
type that holds one prints it in `Debug`.

## Debugging

- `dots-net state | jq` shows what the flyout would draw; `dots-net cmd '{"cmd":"scan"}'` runs one command. Neither
  registers an agent, so they work beside Quickshell's `serve`. A second `serve` cannot: NetworkManager answers "An
  agent with this ID is already registered for this user" while Quickshell's copy runs.
- Anything `serve` prints on stderr (`dots-net: ...`: it cannot reach NetworkManager, could not register the agent,
  ignored a call from something that is not NetworkManager) lands in Quickshell's log, as does `NetworkService:`
  about a failed command: `qs log -t 200 | grep -E 'dots-net|NetworkService'`.
- A request that never shows a prompt: check `state` for `error`, then `journalctl -u NetworkManager -b` for the agent
  (`dots.net`) being registered or refused.
- `pkill -x dots-net` makes Quickshell start a fresh one within 2 s (`netService.state` is empty until its first snapshot).

## Building

```bash
cargo test --locked --manifest-path apps/network/Cargo.toml
cargo build --release --locked --manifest-path apps/network/Cargo.toml
```
