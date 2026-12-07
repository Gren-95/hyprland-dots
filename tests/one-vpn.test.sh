#!/bin/bash
# Tests system/NetworkManager/dispatcher.d/90-dots-one-vpn against a stub
# nmcli. Run: bash tests/one-vpn.test.sh
set -u

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPT="$REPO/system/NetworkManager/dispatcher.d/90-dots-one-vpn"
failures=0

# A stub nmcli: connection types from $BOX/types ("uuid:type" lines), the
# active list from $BOX/active, and every "down" recorded in $BOX/downed.
sandbox() {
    BOX=$(mktemp -d)
    mkdir -p "$BOX/bin"
    cat >"$BOX/bin/nmcli" <<STUB
#!/bin/bash
case "\$*" in
    "-g connection.type connection show "*) grep "^\${@: -1}:" "$BOX/types" | cut -d: -f2 ;;
    "-t -f UUID,TYPE connection show --active") cat "$BOX/active" ;;
    "connection down uuid "*) echo "\${@: -1}" >>"$BOX/downed" ;;
esac
STUB
    printf '#!/bin/bash\n' >"$BOX/bin/logger"
    chmod +x "$BOX/bin/nmcli" "$BOX/bin/logger"
    printf 'p33:wireguard\np62:wireguard\nts:vpn\nwifi:802-11-wireless\n' >"$BOX/types"
}

dispatch() { # <action> <uuid>
    CONNECTION_UUID="$2" PATH="$BOX/bin:$PATH" bash "$SCRIPT" wg0 "$1"
}

downed() { [[ -f $BOX/downed ]] && sort "$BOX/downed" | tr '\n' ' '; }

check() {
    if [[ $2 == "$3" ]]; then
        printf 'ok   %s\n' "$1"
    else
        printf 'FAIL %s: got "%s", want "%s"\n' "$1" "$2" "$3"
        failures=$((failures + 1))
    fi
}

sandbox
printf 'p33:wireguard\np62:wireguard\nts:vpn\nwifi:802-11-wireless\n' >"$BOX/active"
dispatch up p62
check "a WireGuard VPN coming up turns the other VPNs off" "$(downed)" "p33 ts "
rm -rf "$BOX"

sandbox
printf 'p33:wireguard\nts:vpn\nwifi:802-11-wireless\n' >"$BOX/active"
dispatch vpn-up ts
check "Tailscale (vpn-up) turns WireGuard off" "$(downed)" "p33 "
rm -rf "$BOX"

sandbox
printf 'p33:wireguard\nwifi:802-11-wireless\n' >"$BOX/active"
dispatch up wifi
check "Wi-Fi coming up touches nothing" "$(downed)" ""
rm -rf "$BOX"

sandbox
printf 'p33:wireguard\np62:wireguard\n' >"$BOX/active"
dispatch down p62
check "a VPN going down touches nothing" "$(downed)" ""
rm -rf "$BOX"

sandbox
printf 'p33:wireguard\n' >"$BOX/active"
dispatch up p33
check "the only VPN stays up" "$(downed)" ""
rm -rf "$BOX"

((failures == 0))
