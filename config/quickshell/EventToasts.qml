// System-event confirmations through the OSD pill (charger plugged,
// default audio output changed, Wi-Fi joined or lost, VPN up/down, keyboard
// layout switched).
// Each is opt-in via settingsStore.eventToasts. Suppressed during the
// first seconds after boot so initial property settles don't fire
// spurious toasts.
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland
import Quickshell.Services.Pipewire
import Quickshell.Services.UPower

Scope {
    id: svc
    property bool _ready: false
    Timer { interval: 5000; running: true; onTriggered: svc._ready = true }
    function want(k) {
        const map = settingsStore.eventToasts || {};
        return (k in map ? map[k] : settingsStore.eventToastDefaults[k]) === true;
    }

    Connections {
        target: UPower
        function onOnBatteryChanged() {
            if (!svc._ready || !svc.want("charger")) return;
            const pct = UPower.displayDevice ? Math.round(UPower.displayDevice.percentage * 100) : 0;
            osd.showToast(UPower.onBattery ? "󰂃" : "󰂄",
                UPower.onBattery ? "On battery" : "Charging",
                pct + "%",
                UPower.onBattery ? Theme.accent.yellow : Theme.accent.green);
        }
    }

    PwObjectTracker { objects: [Pipewire.defaultAudioSink] }
    Connections {
        target: Pipewire
        function onDefaultAudioSinkChanged() {
            if (!svc._ready || !svc.want("audio")) return;
            const s = Pipewire.defaultAudioSink;
            osd.showToast("󰓃", "Audio output",
                s ? (s.description || s.name || "unknown") : "none",
                Theme.accent.blue);
        }
    }

    // dots-net's toasts: Wi-Fi joined or lost ("network"), VPNs and
    // Tailscale up or down ("vpn"); a key-less one (a login the bar cannot
    // ask for, a password held while locked) always shows.
    Connections {
        target: netService
        function onToast(text, key) {
            if (key !== "" && (!svc._ready || !svc.want(key))) return;
            if (key === "vpn") {
                // "VPN up: <name>" / "VPN down: <name>"
                const cut = text.indexOf(": ");
                const up = text.startsWith("VPN up");
                osd.showToast("󰒃", text.slice(0, cut), text.slice(cut + 2), up ? Theme.accent.purple : Theme.muted);
            } else if (key === "network") {
                const joined = text.startsWith("Connected");
                osd.showToast(joined ? "󰤨" : "󰤮", "Wi-Fi", text, joined ? Theme.accent.blue : Theme.muted);
            } else {
                osd.showToast("󰤫", "Network", text, Theme.accent.orange);
            }
        }
    }

    // Keyboard layout: Hyprland's activelayout event ("<device>,<layout>")
    // fires for every keyboard on a switch, so the layout name is compared
    // with the last one seen. One hyprctl read at startup seeds it.
    property string _layout: ""
    Process {
        running: true
        command: ["sh", "-c", "hyprctl devices -j | jq -r '.keyboards[] | select(.main) | .active_keymap' | head -1"]
        stdout: StdioCollector {
            onStreamFinished: if (svc._layout === "") svc._layout = text.trim()
        }
    }
    Connections {
        target: Hyprland
        function onRawEvent(event) {
            if (event.name !== "activelayout") return;
            const layout = event.data.slice(event.data.indexOf(",") + 1);
            if (layout === "" || layout === svc._layout) return;
            const seeded = svc._layout !== "";
            svc._layout = layout;
            if (seeded && svc._ready && svc.want("layout"))
                osd.showToast("󰌌", "Keyboard layout", layout, Theme.accent.teal);
        }
    }
}
