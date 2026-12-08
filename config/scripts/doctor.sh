#!/bin/bash
# doctor.sh - Read-only health check of the dotfiles install.
#
# Checks: required commands, PyGObject, systemd user units (daemons active, none
# failed), scripts executable, symlinks managed by dots.sh, the PAM
# service the lock screen checks passwords with, the network client and the
# session daemon. Prints PASS/FAIL/WARN lines and a summary; exits 1 when
# anything FAILed. Changes nothing.
#
# Usage: doctor.sh
set -euo pipefail

SCRIPT_PATH="$(readlink -f "${BASH_SOURCE[0]}")"
SCRIPTS_SRC="$(dirname "$SCRIPT_PATH")"
DOTS_DIR="$(dirname "$(dirname "$SCRIPTS_SRC")")"
source "$SCRIPTS_SRC/lib/deps.sh"

# User services that must be running in a graphical session.
DAEMON_UNITS=(dots-sessiond)

if [[ -t 1 ]]; then
    C_PASS=$'\033[0;32m'
    C_FAIL=$'\033[0;31m'
    C_WARN=$'\033[1;33m'
    C_OFF=$'\033[0m'
else
    C_PASS=""
    C_FAIL=""
    C_WARN=""
    C_OFF=""
fi

pass_count=0
fail_count=0
warn_count=0

pass() {
    pass_count=$((pass_count + 1))
    echo "${C_PASS}PASS${C_OFF}  $1"
}
fail() {
    fail_count=$((fail_count + 1))
    echo "${C_FAIL}FAIL${C_OFF}  $1"
}
warn() {
    warn_count=$((warn_count + 1))
    echo "${C_WARN}WARN${C_OFF}  $1"
}

check_commands() {
    local dep missing=0
    for dep in "${DEPS_REQUIRED[@]}"; do
        if ! command -v "$dep" >/dev/null 2>&1; then
            fail "command missing: $dep"
            missing=1
        fi
    done
    if ((missing == 0)); then pass "all ${#DEPS_REQUIRED[@]} required commands found"; fi

    if deps_have_pygobject; then
        pass "python3 can import gi (python3-gobject)"
    else
        fail "python3 cannot import gi: install python3-gobject (media/idle inhibitors)"
    fi

    for dep in "${DEPS_OPTIONAL[@]}"; do
        command -v "$dep" >/dev/null 2>&1 || warn "optional command missing: $dep"
    done
}

check_user_units() {
    local unit state
    state=$(systemctl --user is-system-running 2>/dev/null || true)
    if [[ -z "$state" || "$state" == offline ]]; then
        fail "systemd user manager is not running"
        return 0
    fi

    for unit in "${DAEMON_UNITS[@]}"; do
        if systemctl --user is-active --quiet "$unit.service"; then
            pass "user unit active: $unit.service"
        else
            fail "user unit not active: $unit.service ($(systemctl --user is-enabled "$unit.service" 2>&1 || true))"
        fi
    done

    local failed
    failed=$(systemctl --user --failed --no-legend --plain | awk '{print $1}' || true)
    if [[ -z "$failed" ]]; then
        pass "no failed user units"
    else
        while IFS= read -r unit; do fail "user unit failed: $unit"; done <<<"$failed"
    fi
}

check_scripts_executable() {
    local f bad=0
    for f in "$SCRIPTS_SRC"/*.sh "$SCRIPTS_SRC"/lib/*.sh; do
        [[ -e "$f" ]] || continue
        if [[ ! -x "$f" ]]; then
            fail "not executable: ${f#"$DOTS_DIR"/}"
            bad=1
        fi
    done
    if ((bad == 0)); then pass "all scripts are executable"; fi
}

# Item names come from `dots.sh status` so the list has one owner.
check_symlinks() {
    local status_out item state bad=0
    status_out=$(bash "$DOTS_DIR/dots.sh" status 2>&1) || {
        fail "dots.sh status failed"
        return 0
    }
    while read -r item state _; do
        case "$state" in
            OK | MISSING | BROKEN | INCONSISTENT | DIRECTORY | FILE | UNKNOWN) ;;
            *) continue ;;
        esac
        [[ "$state" == OK ]] && continue
        # Items whose source is not in the repo (per-machine config) are skipped
        # by the manager too.
        [[ -e "$DOTS_DIR/config/$item" ]] || continue
        fail "symlink $item: $state"
        bad=1
    done <<<"$status_out"
    if ((bad == 0)); then pass "dotfiles-manager symlinks intact"; fi
}

# dots-lock (apps/lockscreen) sends the password to password-auth
# (authselect's password-only stack); without it PAM falls back to "other",
# which refuses every password.
check_lock_pam() {
    if [[ -e /etc/pam.d/password-auth ]]; then
        pass "lock screen PAM service found: /etc/pam.d/password-auth"
    else
        fail "/etc/pam.d/password-auth is missing: dots-lock cannot check passwords"
    fi
}

# dots-lock is the only lock screen (lock-screen.sh has no fallback), so a
# missing or broken build means the session cannot lock at all.
check_lockscreen() {
    if "$HOME/.local/bin/dots-lock" --version >/dev/null 2>&1; then
        pass "lock screen runs: ~/.local/bin/dots-lock"
    else
        fail "dots-lock missing or broken: nothing can lock the session; run dots.sh setup"
    fi
}

# dots-net (apps/network) is the bar's Network flyout and NetworkManager's
# secret agent: without it a Wi-Fi network that needs a password cannot be
# joined. nm-applet running beside it answers the same password requests, so
# the two fight over who asks.
check_network() {
    if "$HOME/.local/bin/dots-net" --version >/dev/null 2>&1; then
        pass "network client runs: ~/.local/bin/dots-net"
    else
        fail "dots-net missing or broken: the Network flyout and Wi-Fi passwords do not work; run dots.sh setup"
    fi
    if pgrep -x nm-applet >/dev/null 2>&1; then
        warn "nm-applet is running beside dots-net: stop it (pkill -x nm-applet); restart.sh no longer starts it"
    fi
}

# dots-sessiond (apps/sessiond) gives the battery warnings, switches the power
# profile, recovers Bluetooth audio and reloads Hyprland when its config is saved;
# the settings app calls it too. Its unit being active is checked with the other
# daemons.
check_sessiond() {
    if "$HOME/.local/bin/dots-sessiond" --version >/dev/null 2>&1; then
        pass "session daemon runs: ~/.local/bin/dots-sessiond"
    else
        fail "dots-sessiond missing or broken: no battery warnings, power profile or config reload; run dots.sh setup"
    fi
}

# system/systemd/dots-fprintd-sleep-stop.service restarts fprintd across sleep;
# without it the fingerprint sensor can count as overheated for minutes after
# wake (libfprint's cool-down clock stops during sleep).
check_fprintd_sleep_stop() {
    command -v fprintd-list >/dev/null 2>&1 || return 0
    if systemctl is-enabled --quiet dots-fprintd-sleep-stop.service 2>/dev/null; then
        pass "fprintd stops before sleep (dots-fprintd-sleep-stop.service)"
    else
        warn "dots-fprintd-sleep-stop.service not enabled: fingerprint may stay disabled after wake; run dots.sh setup"
    fi
}

# dots-net and the settings app keep one VPN up at a time themselves. The
# dispatcher script an older setup installed would turn VPNs off behind their
# back.
check_old_one_vpn_dispatcher() {
    local installed=/etc/NetworkManager/dispatcher.d/90-dots-one-vpn
    [[ -e $installed ]] || return 0
    warn "old one-VPN dispatcher script still installed: run dots.sh setup or sudo rm $installed"
}

# A Himax HM1092 IR sensor without its kernel driver blocks the IPU6 webcam
# unless ipu-bridge-noir (system/dkms/ipu-bridge-noir) is the ipu-bridge in use.
check_webcam_ir_fix() {
    [[ -e /sys/bus/i2c/devices/i2c-HIMX1092:00 ]] || return 0
    modinfo hm1092 >/dev/null 2>&1 && return 0
    if [[ $(modinfo -n ipu_bridge 2>/dev/null) == */extra/* ]]; then
        pass "webcam: ipu-bridge-noir in use (IR sensor left out)"
    else
        warn "webcam: the kernel's ipu-bridge waits for the IR sensor; run dots.sh setup (system/dkms/ipu-bridge-noir)"
    fi
}

check_commands
check_user_units
check_scripts_executable
check_symlinks
check_lock_pam
check_lockscreen
check_network
check_sessiond
check_fprintd_sleep_stop
check_old_one_vpn_dispatcher
check_webcam_ir_fix

echo
echo "Summary: $pass_count passed, $fail_count failed, $warn_count warnings"
((fail_count == 0))
