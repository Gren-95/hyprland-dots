#!/bin/bash
# Tests config/scripts/lock-screen.sh against a stub dots-lock in a throwaway
# HOME and XDG_RUNTIME_DIR. Run: bash tests/lock-screen.test.sh
# shellcheck disable=SC2034  # status is read inside check's eval strings
set -u

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPT="$REPO/config/scripts/lock-screen.sh"
failures=0

# A sandbox: fake home with the scripts, a runtime dir, and a dots-sessiond
# stub that records its arguments (the notifications go through
# `dots-sessiond notify`). $1 is the stub dots-lock body.
sandbox() {
    BOX=$(mktemp -d)
    mkdir -p "$BOX/home/.config" "$BOX/home/.local/bin" "$BOX/run" "$BOX/bin"
    ln -s "$REPO/config/scripts" "$BOX/home/.config/scripts"
    printf '#!/bin/bash\nprintf "%%s\\n" "$*" >>"%s/notified"\n' "$BOX" >"$BOX/home/.local/bin/dots-sessiond"
    printf '#!/bin/bash\n[[ ${1:-} == --version ]] && exit 0\n%s\n' "$1" >"$BOX/home/.local/bin/dots-lock"
    chmod +x "$BOX/home/.local/bin/dots-sessiond" "$BOX/home/.local/bin/dots-lock"
}

run_script() {
    HOME="$BOX/home" XDG_RUNTIME_DIR="$BOX/run" PATH="$BOX/bin:$PATH" \
        timeout 20 bash "$SCRIPT" >/dev/null 2>&1
}

check() {
    if eval "$2"; then
        printf 'ok   %s\n' "$1"
    else
        printf 'FAIL %s\n' "$1"
        failures=$((failures + 1))
    fi
}

# dots-lock dies before it ever drew a lock surface: the session is not
# locked, so no restart loop and a "NOT locked" notification.
sandbox 'exit 1'
run_script
status=$?
check "never-locked start exits 1" '((status == 1))'
check "never-locked start says NOT locked" 'grep -q "NOT locked" "$BOX/notified"'
check "never-locked start does not claim it stays locked" '! grep -q "stays locked" "$BOX/notified"'
rm -rf "$BOX"

# dots-lock locks (writes the marker), crashes, and the restart unlocks.
sandbox 'touch "$XDG_RUNTIME_DIR/dots-lock.locked"
if [[ -e "$XDG_RUNTIME_DIR/crashed-once" ]]; then exit 0; fi
touch "$XDG_RUNTIME_DIR/crashed-once"; kill -KILL $$'
run_script
status=$?
check "crash after locking restarts and ends 0" '((status == 0))'
check "crash after locking says it stays locked" 'grep -q "stays locked" "$BOX/notified"'
rm -rf "$BOX"

# A clean unlock.
sandbox 'touch "$XDG_RUNTIME_DIR/dots-lock.locked"; exit 0'
run_script
status=$?
check "clean unlock exits 0" '((status == 0))'
check "clean unlock notifies nothing" '[[ ! -e "$BOX/notified" ]]'
rm -rf "$BOX"

((failures == 0))
