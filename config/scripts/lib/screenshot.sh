#!/bin/bash
# screenshot.sh — shared capture step for screenshot.sh / screenshot-window.sh.
#
# Source (after paths.sh, lib/notify.sh and lib/settings.sh):
#   capture_region <"X,Y WxH">            grim the region from the live screen
#   freeze_screen                          grim the whole screen to a frozen image, print its path
#   capture_frozen <frozen> <"X,Y WxH">   cut the region from a frozen image, then delete it
#
# Each capture saves, copies (wl-copy), notifies and echoes the saved path. The
# settings store (the settings app's Screenshots & recording panel) picks the
# folder (shot-dir), PNG or JPEG (shot-format), the cursor (shot-cursor) and the
# clipboard copy (shot-clipboard).
# A failing wl-copy still notifies (the file is saved); a failing grab notifies
# an error and returns 1. The path goes to stdout only when a file exists, so
# callers such as Quickshell's RegionSelector never open an action modal on a
# missing file.

FROZEN_SHOT="${XDG_RUNTIME_DIR:-/tmp}/dots-screenshot-frozen.png"

# The path of the next screenshot, in the chosen folder and format.
shot_target() {
    local dir format
    dir=$(setting_dir shot-dir "$SCREENSHOTS_DIR")
    format=$(valid "$(setting shot-format png)" 'png|jpg' png)
    mkdir -p "$dir"
    echo "$dir/$(date +%Y%m%d-%H%M%S).$format"
}

# Copy (when enabled), notify and print the saved path.
finish_capture() {
    local file=$1 body="Saved to $1"
    if [[ $(setting shot-clipboard 1) == 1 ]]; then
        wl-copy <"$file" || body="Saved to $file (clipboard copy failed)"
    fi
    notify normal screenshot "$file" "Screenshot" "$body" 3000
    echo "$file"
}

capture_region() {
    local region=$1 file
    local -a grim_args=()
    file=$(shot_target)
    [[ $file == *.jpg ]] && grim_args+=(-t jpeg -q 92)
    [[ $(setting shot-cursor 0) == 1 ]] && grim_args+=(-c)

    if ! grim "${grim_args[@]}" -g "$region" "$file"; then
        notify critical screenshot dialog-error "Screenshot failed" "grim could not capture $region" 3000
        return 1
    fi
    finish_capture "$file"
}

# Whole screen, lossless, before the region selector covers anything.
freeze_screen() {
    local -a grim_args=()
    [[ $(setting shot-cursor 0) == 1 ]] && grim_args+=(-c)
    rm -f "$FROZEN_SHOT"
    if ! (umask 077 && grim "${grim_args[@]}" "$FROZEN_SHOT"); then
        notify critical screenshot dialog-error "Screenshot failed" "grim could not capture the screen" 3000
        return 1
    fi
    echo "$FROZEN_SHOT"
}

# "X,Y WxH" in global layout coordinates to a magick crop geometry in pixels of
# the frozen image. grim writes the whole layout scaled to its largest output
# scale, so the factor is image width over layout width.
frozen_crop_geometry() {
    local frozen=$1 region=$2 image_width
    [[ $region =~ ^-?[0-9]+,-?[0-9]+\ [0-9]+x[0-9]+$ ]] || return 1
    image_width=$(magick identify -format '%w' "$frozen") || return 1
    hyprctl monitors -j | jq -r --arg region "$region" --argjson iw "$image_width" '
        ($region | capture("^(?<x>-?[0-9]+),(?<y>-?[0-9]+) (?<w>[0-9]+)x(?<h>[0-9]+)$")
            | map_values(tonumber)) as $r
        | (map(.x) | min) as $left
        | (map(.y) | min) as $top
        | (map(.x + .width / .scale) | max) as $right
        | ($iw / ($right - $left)) as $k
        | "\($r.w * $k | round)x\($r.h * $k | round)+\(($r.x - $left) * $k | round)+\(($r.y - $top) * $k | round)"'
}

capture_frozen() {
    local frozen=$1 region=$2 file geometry
    local -a quality=()
    file=$(shot_target)
    [[ $file == *.jpg ]] && quality=(-quality 92)

    if ! geometry=$(frozen_crop_geometry "$frozen" "$region") ||
        ! magick "$frozen" -crop "$geometry" +repage "${quality[@]}" "$file"; then
        rm -f "$frozen"
        notify critical screenshot dialog-error "Screenshot failed" "Could not cut $region from the frozen screen" 3000
        return 1
    fi
    rm -f "$frozen"
    finish_capture "$file"
}
