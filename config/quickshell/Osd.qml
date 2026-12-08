// On-screen display for volume, mic, screen brightness, and keyboard backlight.
// Volume/mic react to Pipewire property changes. Brightness/keyboard-backlight
// are detected by watching the sysfs brightness files with inotify:
// any process that changes brightness — key, brightnessctl, the idle dim — triggers
// the OSD.
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Services.Pipewire

Scope {
    id: root

    property string osdIcon: ""
    property string osdLabel: ""
    property real osdLevel: 0
    property bool osdMuted: false
    property color osdAccent: Theme.accent.blue
    property bool osdTextMode: false   // toast mode: free text, no bar/%-line
    property string osdText: ""
    property int osdToken: 0
    property bool _ready: false

    // sysfs device discovery + cached max values
    readonly property string blDev: Backlight.blDev
    readonly property string kbDev: Backlight.kbDev
    property int blMax: 0
    property int kbMax: 0
    property int blLast: -1
    property int kbLast: -1

    // System-event toast: icon + title + free text, no progress bar.
    function showToast(icon, title, text, accent) {
        osdTextMode = true;
        osdIcon = icon;
        osdLabel = title;
        osdText = text;
        osdMuted = false;
        osdAccent = accent;
        osdToken += 1;
        hideTimer.restart();
    }

    function show(icon, level, label, muted, accent) {
        osdTextMode = false;
        osdIcon = icon;
        osdLabel = label;
        osdLevel = Math.max(0, Math.min(1, level));
        osdMuted = muted;
        osdAccent = accent;
        osdToken += 1;
        hideTimer.restart();
    }

    Timer { id: hideTimer; interval: settingsStore.osdDuration; running: false; repeat: false }
    Timer {
        id: readyTimer
        interval: 800
        running: true
        repeat: false
        onTriggered: root._ready = true
    }

    function showVolume() {
        const a = Pipewire.defaultAudioSink && Pipewire.defaultAudioSink.audio;
        if (!a || !settingsStore.osdVolume) return;
        const v = a.volume;
        const icon = a.muted ? "󰸈" : (v < 0.34 ? "󰕿" : v < 0.67 ? "󰖀" : "󰕾");
        root.show(icon, v, "Volume", a.muted, Theme.accent.blue);
    }
    function showMic() {
        const a = Pipewire.defaultAudioSource && Pipewire.defaultAudioSource.audio;
        if (!a || !settingsStore.osdMic) return;
        root.show(a.muted ? "󰍭" : "󰍬", a.volume, "Microphone", a.muted, Theme.accent.green);
    }
    function showBrightness(cur) {
        if (root.blMax <= 0 || !settingsStore.osdBrightness) return;
        const pct = cur / root.blMax;
        const icon = pct < 0.34 ? "󰃞" : pct < 0.67 ? "󰃟" : "󰃠";
        root.show(icon, pct, "Brightness", false, Theme.accent.yellow);
    }
    function showKbBacklight(cur) {
        if (root.kbMax <= 0 || !settingsStore.osdKbBacklight) return;
        const pct = cur / root.kbMax;
        root.show(cur === 0 ? "󰥻" : "󰌌", pct, "Keyboard backlight", false, Theme.accent.purple);
    }

    PwObjectTracker { objects: [Pipewire.defaultAudioSink, Pipewire.defaultAudioSource] }
    Connections {
        target: Pipewire.defaultAudioSink && Pipewire.defaultAudioSink.audio
        function onVolumeChanged() { if (root._ready) root.showVolume(); }
        function onMutedChanged() { if (root._ready) root.showVolume(); }
    }
    Connections {
        target: Pipewire.defaultAudioSource && Pipewire.defaultAudioSource.audio
        function onMutedChanged() { if (root._ready) root.showMic(); }
    }

    // Max values for the devices Backlight discovered, read once.
    onBlDevChanged: readMax()
    Component.onCompleted: readMax()
    function readMax() {
        if (!blDev) return;
        maxProc.command = ["sh", "-c",
            "cat /sys/class/backlight/" + blDev + "/max_brightness; cat /sys/class/leds/" + (kbDev || ".no.") + "/max_brightness 2>/dev/null || echo 0"];
        maxProc.running = true;
    }
    Process {
        id: maxProc
        running: false
        stdout: StdioCollector {
            onStreamFinished: {
                const parts = text.trim().split(/\s+/);
                root.blMax = parseInt(parts[0]) || 0;
                root.kbMax = parseInt(parts[1]) || 0;
            }
        }
    }

    // Change detection: the kernel notifies sysfs watchers whenever a
    // brightness attribute is written, so inotify replaces polling. (udev
    // emits no events for these devices.)
    FileView {
        path: root.blDev ? "/sys/class/backlight/" + root.blDev + "/brightness" : ""
        watchChanges: true
        onFileChanged: reload()
        onLoaded: {
            const bl = parseInt(text());
            if (!isFinite(bl) || bl < 0) return;
            const seeded = root.blLast !== -1;
            const changed = bl !== root.blLast;
            root.blLast = bl;
            // Automatic brightness steps are not shown.
            if (seeded && changed && root._ready && !autoBrightness.writing) root.showBrightness(bl);
        }
    }
    FileView {
        path: root.kbDev ? "/sys/class/leds/" + root.kbDev + "/brightness" : ""
        watchChanges: true
        onFileChanged: reload()
        onLoaded: {
            const kb = parseInt(text());
            if (!isFinite(kb) || kb < 0) return;
            const seeded = root.kbLast !== -1;
            const changed = kb !== root.kbLast;
            root.kbLast = kb;
            // Automatic keyboard light changes are not shown.
            if (seeded && changed && root._ready && !autoKbdBacklight.writing) root.showKbBacklight(kb);
        }
    }

    Variants {
        model: Quickshell.screens
        PanelWindow {
            id: win
            required property var modelData
            screen: modelData
            color: "transparent"

            anchors { bottom: true; left: true; right: true }
            margins.bottom: settingsStore.osdBottomMargin
            implicitHeight: 120
            WlrLayershell.exclusionMode: ExclusionMode.Ignore
            WlrLayershell.layer: WlrLayer.Overlay
            WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
            // Empty input region — the panel is always mapped (so we can fade
            // the card in/out without recreating the surface) but clicks pass
            // straight through to whatever's below it.
            mask: Region {}

            Rectangle {
                id: card
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.bottom: parent.bottom
                implicitWidth: cardRow.implicitWidth + Theme.spacing.xl * 2
                implicitHeight: cardRow.implicitHeight + Theme.spacing.xl * 2
                radius: Theme.radius.lg
                color: Theme.bg
                border.color: Theme.popupBorder
                border.width: 1

                opacity: hideTimer.running ? 1.0 : 0.0
                transform: Translate {
                    y: hideTimer.running ? 0 : 16
                    Behavior on y { NumberAnimation { duration: Theme.duration.normal; easing.type: Theme.easing.standard } }
                }
                Behavior on opacity { NumberAnimation { duration: Theme.duration.slow; easing.type: Theme.easing.standard } }

                RowLayout {
                    id: cardRow
                    anchors.centerIn: parent
                    spacing: Theme.spacing.xl

                    // Icon tile: accent-tinted well, dimmed while muted.
                    Rectangle {
                        readonly property color tint: root.osdMuted ? Theme.mutedDeep : root.osdAccent
                        Layout.preferredWidth: 56
                        Layout.preferredHeight: 56
                        Layout.alignment: Qt.AlignVCenter
                        radius: 10 * Theme.radiusScale
                        color: Theme.alpha(tint, 0.16)
                        border.color: Theme.alpha(tint, 0.6)
                        border.width: 1
                        Behavior on color { ColorAnimation { duration: Theme.duration.fast } }
                        Behavior on border.color { ColorAnimation { duration: Theme.duration.fast } }
                        Text {
                            anchors.centerIn: parent
                            text: root.osdIcon
                            color: parent.tint
                            font.family: Theme.font
                            font.pixelSize: Theme.fontSize.hero
                        }
                    }

                    ColumnLayout {
                        Layout.preferredWidth: root.osdTextMode ? -1 : 220
                        Layout.maximumWidth: 320
                        Layout.alignment: Qt.AlignVCenter
                        spacing: Theme.spacing.sm

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: Theme.spacing.md
                            Text {
                                text: root.osdLabel
                                textFormat: Text.PlainText   // device and network names: never markup
                                color: Theme.muted
                                font.family: Theme.font
                                font.pixelSize: Theme.fontSize.base
                            }
                            Item { Layout.fillWidth: true }
                            Text {
                                visible: !root.osdTextMode
                                text: root.osdMuted ? "Muted" : Math.round(root.osdLevel * 100) + "%"
                                color: root.osdMuted ? Theme.mutedDeep : Theme.fg
                                font.family: Theme.font
                                font.pixelSize: Theme.fontSize.xl
                                font.bold: true
                            }
                        }

                        Text {
                            visible: root.osdTextMode
                            Layout.fillWidth: true
                            text: root.osdText
                            textFormat: Text.PlainText   // device and network names: never markup
                            color: Theme.fg
                            font.family: Theme.font
                            font.pixelSize: Theme.fontSize.xl
                            font.bold: true
                            elide: Text.ElideRight
                        }

                        Rectangle {
                            visible: !root.osdTextMode
                            Layout.fillWidth: true
                            Layout.preferredHeight: 10
                            radius: height / 2
                            color: Theme.bgInset
                            border.color: Theme.borderStrong
                            border.width: 1
                            Rectangle {
                                anchors.left: parent.left
                                anchors.top: parent.top
                                anchors.bottom: parent.bottom
                                anchors.margins: 2
                                width: Math.max(0, (parent.width - 4) * (root.osdMuted ? 0 : root.osdLevel))
                                radius: height / 2
                                color: root.osdAccent
                                Behavior on width { NumberAnimation { duration: Theme.duration.fast; easing.type: Theme.easing.standard } }
                            }
                        }
                    }
                }
            }
        }
    }
}
