#!/bin/bash
# Copies the current MPRIS album art to a fixed path for dots-lock to read, and
# repoints the lock background (Appearance, Lock screen background): a random
# wallpaper, the desktop wallpaper, or a chosen picture, then blurs it. A choice that cannot
# be met (no picture set, awww not answering) leaves the previous background.
#
# Two rules this script has to obey, both learned from it breaking:
#
#   1. It always exits 0. hypridle chains the lock behind it, and a missing
#      album cover must never be the reason a suspend goes unlocked.
#   2. It leaves $LOCK_ART either correct or absent, never stale. Bailing out
#      halfway used to leave the previous track's cover sitting on the lock
#      screen.
#
# With --print it only re-fetches the art (and writes its path to stdout);
# dots-lock runs it every few seconds while locked, so the wallpaper is left
# alone in that mode. stderr is kept clean.

set -uo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/paths.sh"
source "$(dirname "${BASH_SOURCE[0]}")/lib/settings.sh"

DEST="$LOCK_ART"
PRINT=0
[[ ${1:-} == --print ]] && PRINT=1

publish() {
    ((PRINT)) && printf '%s\n' "$DEST"
    exit 0
}

# No art, or we could not get it: drop the file so nothing stale is shown.
give_up() {
    rm -f "$DEST"
    exit 0
}

lock_background() {
    case $(valid "$(setting lock-background random)" 'random|desktop|picture' random) in
        desktop) awww query 2>/dev/null | sed -n 's/.*image: //p' | head -n1 ;;
        picture)
            local p
            p=$(setting lock-picture "")
            printf '%s' "${p/#\~/$HOME}"
            ;;
        *)
            find "$(setting_dir wallpaper-dir "$WALLPAPER_DIR")" -type f \
                \( -name '*.jpg' -o -name '*.jpeg' -o -name '*.png' -o -name '*.webp' \) \
                2>/dev/null | shuf -n1
            ;;
    esac
}

# dots-lock shows LOCK_BG blurred and dimmed like hyprlock's background
# (blur_passes 2, blur_size 4, brightness 0.55, vibrancy 0.15). The picture
# is blurred at a quarter of its size and left small: dots-lock scales it up
# to cover the screen, which smooths it further. Under 0.4 s for 4K. A
# failure keeps the previous picture.
blur_background() {
    local tmp
    mkdir -p "$(dirname "$LOCK_BG_BLUR")" || return
    tmp=$(mktemp "${LOCK_BG_BLUR}.XXXXXX") || return
    if magick "$LOCK_BG" -resize 25% -blur 0x3 -modulate 55,115 "jpg:$tmp" 2>/dev/null; then
        mv -f "$tmp" "$LOCK_BG_BLUR"
    else
        rm -f "$tmp"
    fi
}

if ((!PRINT)); then
    WP=$(lock_background)
    [[ -n $WP && -f $WP ]] && ln -sf "$WP" "$LOCK_BG"
    blur_background
fi

# Media switched off on the lock screen (settings app, lock-show-media).
[[ $(setting lock-show-media 1) == 1 ]] || give_up

# playerctl exits non-zero when no player is registered, which is the normal
# case rather than an error.
url=$(playerctl metadata mpris:artUrl 2>/dev/null) || url=""
[[ -n $url ]] || give_up

tmp=$(mktemp "${DEST}.XXXXXX" 2>/dev/null) || give_up
trap 'rm -f "$tmp"' EXIT

if [[ $url == file://* ]]; then
    # MPRIS percent-encodes the path, so %20 and friends have to be decoded
    # before cp can find the file.
    src=${url#file://}
    src=$(printf '%b' "${src//%/\\x}")
    cp -- "$src" "$tmp" 2>/dev/null || give_up
else
    curl -sf --max-time 5 -o "$tmp" -- "$url" 2>/dev/null || give_up
fi

# A truncated download leaves a zero-byte file, which renders as a broken box.
[[ -s $tmp ]] || give_up

# Center-crop to a square. hyprlock sizes an image by its short side, so a
# 16:9 video thumbnail would render wide and run into the title next to it.
magick "$tmp" -gravity center \
    -crop "%[fx:min(w,h)]x%[fx:min(w,h)]+0+0" +repage "jpg:$tmp" 2>/dev/null || give_up

mv -f "$tmp" "$DEST" 2>/dev/null || give_up
trap - EXIT
publish
