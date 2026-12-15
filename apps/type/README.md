# dots-type

Types the text on stdin into the focused window, as if it were keyed in. For places that do not take a paste, such
as a password field or a web form that blocks pasting.

## Running

```bash
printf 'õäöü @£$' | dots-type
cliphist list | head -1 | cliphist decode | dots-type --wait 300
dots-type --help
```

| Option | What it does |
|---|---|
| `--wait ms` | waits before the first key (default 0), so that focus can move to the target window |
| `--released` | then waits until Ctrl, Shift, Alt and Super are let go (5 s at most, then it gives up); for a start from a shortcut. It reads the keyboards from `/dev/input`, so the user must be in the `input` group |
| `--delay ms` | waits after each key press and release (default 4); raise it when a slow target drops characters |

The clipboard popup (Quickshell `Clipboard.qml`, `Super+V`) runs it from the keyboard button on the highlighted row
and from `Shift+Enter`. Only text entries can be typed. The clipboard itself is left as it was.

`Super+Shift+V` (`config/scripts/clipboard-type.sh`) types the newest text entry without opening the popup.

## What to know

- A newline is typed as Enter and a tab as Tab. Typed into a shell, a text of several lines runs each line: unlike
  a paste, nothing marks it as pasted.
- Other control characters are left out.
- At most 20 000 characters are typed. More would hold the keyboard for minutes with no way to stop it.
- The keyboard layout does not matter: `õ` is typed as `õ` on any layout.
- It works in windows that read the keyboard's keymap, which is nearly all of them. A window that passes raw key
  numbers on to another machine (a VM console, an RDP client) would get the wrong characters; this is not tested.
- When it fails from the clipboard popup, a notification says why.

## How it works

It is a Wayland virtual keyboard (`zwp_virtual_keyboard_v1`, which Hyprland offers), the same way `wtype` works. A
virtual keyboard brings its own keymap, so dots-type makes one with a key for each distinct character of the text,
hands it to the compositor and presses those keys in order.

Only the key numbers of the digit and letter block of a real keyboard are used, 45 of them. Hyprland matches key
binds by key number too, and the numbers beyond that block are the function, media, brightness and power keys, which
have binds that need no modifier: typing on them would run those binds. So a text with more than 45 distinct
characters is typed in stretches, each with a keymap of its own.

## Code

| File | What it holds |
|---|---|
| `src/main.rs` | arguments, reading stdin, the length limit |
| `src/keymap.rs` | the text as keymaps and key presses |
| `src/held.rs` | whether a modifier is held on a real keyboard, for `--released` |
| `src/wayland.rs` | the virtual keyboard: sends the keymaps and the keys |

Built and installed to `~/.local/bin/dots-type` by `dots.sh setup`; by hand:
`cargo build --release --locked && install -Dm755 target/release/dots-type ~/.local/bin/dots-type`.

Tests: `cargo test`.
