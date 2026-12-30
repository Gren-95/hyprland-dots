#!/bin/bash
# Shuffle-play ~/Music in a unreel without a window. Usage: music.sh start|stop|toggle
#
# The player is told apart from any other (a video, a browser) by its name on
# the session bus, so stop only stops this one and start never runs a second
# copy: unreel ends by itself when the name is taken.
# Used by Super+Shift+M / Super+Shift+K and the `music` fish function.

set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/paths.sh"

PLAYER=org.mpris.MediaPlayer2.unreel.music

is_playing() {
    busctl --user status "$PLAYER" >/dev/null 2>&1
}

start() {
    if is_playing; then
        echo "music: already playing"
        return 0
    fi
    if ! command -v unreel >/dev/null; then
        echo "music: unreel is not installed (run dots.sh setup)" >&2
        return 1
    fi
    # -H: ~/Music may be a symlink to another disk; follow it, not links inside.
    if [[ -z $(find -H "$MUSIC_DIR" -type f \( -iname '*.mp3' -o -iname '*.flac' -o -iname '*.og[ag]' \
        -o -iname '*.opus' -o -iname '*.m4a' -o -iname '*.wav' -o -iname '*.aac' -o -iname '*.wma' \) -print -quit) ]]; then
        echo "music: no tracks in $MUSIC_DIR" >&2
        return 1
    fi
    setsid -f unreel --no-window --shuffle "$MUSIC_DIR" >/dev/null 2>&1 </dev/null
}

stop() {
    is_playing || return 0
    busctl --user call "$PLAYER" /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2 Quit
}

case ${1:-} in
    start) start ;;
    stop) stop ;;
    toggle) if is_playing; then stop; else start; fi ;;
    *)
        echo "usage: music.sh start|stop|toggle" >&2
        exit 2
        ;;
esac
