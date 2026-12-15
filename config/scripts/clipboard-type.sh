#!/bin/bash
# clipboard-type.sh — type the newest text entry of the clipboard history
# into the focused window, for places that do not take a paste.
#
# Usage: clipboard-type.sh
#
# Bound to Super+Shift+V. Pictures in the history are passed over. dots-type
# (apps/type) does the typing, once the shortcut's modifiers are let go: a key
# typed with Super or Shift still held would run Hyprland's bind for it.
set -uo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/lib/notify.sh"

TITLE="Could not type the clipboard"

fail() {
    notify normal clipboard-type "" "$TITLE" "$1"
    exit 1
}

# cliphist lists "id<TAB>preview", the newest first; a picture's preview is
# "[[ binary data ... ]]".
entry=$(cliphist list | awk -F'\t' '$2 !~ /^\[\[ *binary data .*\]\]$/ { print; exit }')
[[ -n "$entry" ]] || fail "There is no text in the clipboard history"

error=$(printf '%s\n' "$entry" | cliphist decode | "$HOME/.local/bin/dots-type" --released 2>&1 >/dev/null) ||
    fail "${error#dots-type: }"
