#!/bin/bash
# Tests the frozen-screen crop in config/scripts/lib/screenshot.sh with a stub
# hyprctl and generated images. Run: bash tests/screenshot-freeze.test.sh
set -u

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
failures=0
BOX=$(mktemp -d)
trap 'rm -rf "$BOX"' EXIT

# A stub hyprctl that prints the monitor layout in $MONITORS.
mkdir -p "$BOX/bin"
cat >"$BOX/bin/hyprctl" <<'EOF'
#!/bin/bash
echo "$MONITORS"
EOF
chmod +x "$BOX/bin/hyprctl"
PATH="$BOX/bin:$PATH"
export MONITORS

# shellcheck source=config/scripts/lib/screenshot.sh
source "$REPO/config/scripts/lib/screenshot.sh"

check() {
    local name=$1 expected=$2 actual=$3
    if [[ $actual == "$expected" ]]; then
        echo "ok   $name"
    else
        echo "FAIL $name: expected '$expected', got '$actual'"
        failures=$((failures + 1))
    fi
}

image() { magick -size "$1" xc:black "$BOX/frozen.png"; }

image 1920x1200
MONITORS='[{"x":0,"y":0,"width":1920,"height":1200,"scale":1}]'
check "one screen at scale 1 crops the same pixels" "300x200+100+50" \
    "$(frozen_crop_geometry "$BOX/frozen.png" "100,50 300x200")"
check "a full-screen region is the whole image" "1920x1200+0+0" \
    "$(frozen_crop_geometry "$BOX/frozen.png" "0,0 1920x1200")"

image 3840x2400
MONITORS='[{"x":0,"y":0,"width":3840,"height":2400,"scale":2}]'
check "scale 2 doubles the logical region" "600x400+200+100" \
    "$(frozen_crop_geometry "$BOX/frozen.png" "100,50 300x200")"

image 3840x1200
MONITORS='[{"x":-1920,"y":0,"width":1920,"height":1200,"scale":1},{"x":0,"y":0,"width":1920,"height":1200,"scale":1}]'
check "a screen left of the origin shifts the crop" "400x300+1920+100" \
    "$(frozen_crop_geometry "$BOX/frozen.png" "0,100 400x300")"

check "a malformed region fails" "failed" \
    "$(frozen_crop_geometry "$BOX/frozen.png" "abc" >/dev/null 2>&1 && echo passed || echo failed)"

if [[ $failures -ne 0 ]]; then
    echo "$failures failed"
    exit 1
fi
echo "all passed"
