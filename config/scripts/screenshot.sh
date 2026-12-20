#!/bin/bash
# screenshot.sh - Take a screenshot, save to file and copy to clipboard.
#
# Usage:
#   screenshot.sh                          # slurp region picker (fallback)
#   screenshot.sh "X,Y WxH"                # pre-computed region from the live screen
#   screenshot.sh --freeze                 # grab the whole screen, print the frozen image path
#   screenshot.sh --from FILE "X,Y WxH"    # cut the region from a frozen image (RegionSelector)
#   screenshot.sh --discard FILE           # delete a frozen image after a cancelled selection
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/paths.sh"
source "$(dirname "${BASH_SOURCE[0]}")/lib/notify.sh"
source "$(dirname "${BASH_SOURCE[0]}")/lib/settings.sh"
source "$(dirname "${BASH_SOURCE[0]}")/lib/screenshot.sh"

case "${1:-}" in
    --freeze)
        freeze_screen
        ;;
    --from)
        capture_frozen "$2" "$3"
        ;;
    --discard)
        [[ $2 == "$FROZEN_SHOT" ]] && rm -f "$2"
        ;;
    "")
        REGION=$(slurp -d) || exit 0
        capture_region "$REGION"
        ;;
    *)
        capture_region "$1"
        ;;
esac
