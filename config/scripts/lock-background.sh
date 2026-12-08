#!/bin/bash
# Picks the lock screen background before each lock (Appearance, Lock screen
# background): a random wallpaper, the desktop wallpaper, or a chosen
# picture, points $LOCK_BG at it and writes the blurred copy dots-lock shows
# ($LOCK_BG_BLUR). A choice that cannot be met (no picture set, awww not
# answering) leaves the previous background.
#
# Always exits 0: lock-screen.sh runs it right before locking, and a missing
# picture must never be the reason the session stays unlocked.
set -uo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/paths.sh"
source "$(dirname "${BASH_SOURCE[0]}")/lib/settings.sh"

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

WP=$(lock_background)
[[ -n $WP && -f $WP ]] && ln -sf "$WP" "$LOCK_BG"
blur_background
exit 0
