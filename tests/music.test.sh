#!/bin/bash
# Tests config/scripts/music.sh with a real unreel whose sound goes nowhere, on a session bus of its own.
# The player is a build of https://github.com/Gren-95/unreel with its `silent` feature:
#   cargo build --features silent && <dots>/tests/music.test.sh target/debug/unreel
set -uo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
player=$(realpath "${1:?usage: music.test.sh PLAYER, a silent build of unreel}")
if [[ -z ${DOTS_TEST_DIR:-} ]]; then
    # Set before the bus starts, so nothing it starts comes near the real folders.
    DOTS_TEST_DIR=$(mktemp -d)
    export DOTS_TEST_DIR HOME="$DOTS_TEST_DIR/home" XDG_RUNTIME_DIR="$DOTS_TEST_DIR/run"
    export XDG_STATE_HOME="$DOTS_TEST_DIR/state" GIO_USE_VFS=local
    mkdir -p "$HOME/Music" "$DOTS_TEST_DIR/bin" && mkdir -m 700 "$XDG_RUNTIME_DIR"
    exec dbus-run-session -- "$0" "$player"
fi

music_sh="$here/../config/scripts/music.sh"
work=$DOTS_TEST_DIR
ln -s "$player" "$work/bin/unreel"
export PATH="$work/bin:$PATH"
MUSIC=org.mpris.MediaPlayer2.unreel.music
failed=0

on_bus() { busctl --user status "$1" >/dev/null 2>&1; }
until_true() {
    for _ in {1..40}; do "$@" && return 0 || sleep 0.05; done
    return 1
}
gone() { ! on_bus "$1"; }
running() { pgrep -fc -- "^unreel --no-window --shuffle $HOME/Music"; }
finish() {
    "$music_sh" stop >/dev/null 2>&1
    until_true gone "$MUSIC"
    rm -rf "$work"
}
trap finish EXIT
check() {
    local what=$1
    shift
    if "$@"; then echo "ok   $what"; else echo "FAIL $what" && failed=1; fi
}

out=$("$music_sh" start 2>&1)
code=$?
check "an empty folder is said and fails" test "$code:$out" = "1:music: no tracks in $HOME/Music"
check "stop with nothing playing is fine" "$music_sh" stop

for name in a b; do
    gst-launch-1.0 -q audiotestsrc num-buffers=2000 ! audioconvert ! flacenc ! filesink location="$HOME/Music/$name.flac" || exit 1
done

check "start works" "$music_sh" start
check "start puts the music on the bus" until_true on_bus "$MUSIC"
check "a second start is fine" "$music_sh" start
unreel --no-window --shuffle "$HOME/Music" >/dev/null 2>&1
check "a second player leaves at once" test $? = 0
check "one player runs" test "$(running)" = 1

# Something else that plays.
python3 - >/dev/null 2>&1 <<'PY' &
import time
import gi
from gi.repository import Gio, GLib
Gio.bus_own_name(Gio.BusType.SESSION, "org.mpris.MediaPlayer2.unreel.instance1", 0, None, None, None)
GLib.timeout_add_seconds(20, GLib.MainLoop().quit)
GLib.MainLoop().run()
PY
window=$!
until_true on_bus org.mpris.MediaPlayer2.unreel.instance1
check "stop works" "$music_sh" stop
check "stop ends the music" until_true gone "$MUSIC"
check "stop leaves other players alone" on_bus org.mpris.MediaPlayer2.unreel.instance1
kill "$window"

check "toggle starts" "$music_sh" toggle
check "toggle started it" until_true on_bus "$MUSIC"
check "toggle stops" "$music_sh" toggle
check "toggle stopped it" until_true gone "$MUSIC"

"$music_sh" start
until_true on_bus "$MUSIC"
pkill -TERM -f -- "^unreel --no-window --shuffle $HOME/Music"
check "a TERM signal ends it" until_true gone "$MUSIC"
check "nothing is left running" until_true test "$(running)" = 0
exit $failed
