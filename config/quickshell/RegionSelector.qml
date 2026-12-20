// Quickshell-native region picker — replaces slurp for screenshot region
// selection. The screen is frozen first (screenshot.sh --freeze) and shown
// under a full-screen overlay per monitor; click-drag to select, live
// dimensions readout; Esc cancels and deletes the frozen image; releasing the
// mouse with a non-trivial selection cuts that "X,Y WxH" region from it
// (screenshot.sh --from).
//
// Bound to Super+Shift+S via a GlobalShortcut in shell.qml.
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Hyprland

Scope {
    id: root
    property bool active: false
    // Selection in global Hyprland coordinates (across all monitors).
    property real startX: 0
    property real startY: 0
    property real curX: 0
    property real curY: 0
    property bool dragging: false

    readonly property real selX:  Math.min(startX, curX)
    readonly property real selY:  Math.min(startY, curY)
    readonly property real selW:  Math.abs(curX - startX)
    readonly property real selH:  Math.abs(curY - startY)

    // The whole screen as it was when the shortcut was pressed. The overlay
    // shows it and the screenshot is cut from it, so flyouts and the launcher
    // that close when the overlay takes focus are still in the picture.
    property string frozenPath: ""

    // Bounds of all screens in global coordinates; the frozen image covers them.
    readonly property real layoutLeft: Math.min(...Quickshell.screens.map(s => s.x))
    readonly property real layoutTop: Math.min(...Quickshell.screens.map(s => s.y))
    readonly property real layoutWidth: Math.max(...Quickshell.screens.map(s => s.x + s.width)) - layoutLeft
    readonly property real layoutHeight: Math.max(...Quickshell.screens.map(s => s.y + s.height)) - layoutTop

    function start() {
        if (active || freezeProc.running) return;
        startX = 0; startY = 0; curX = 0; curY = 0;
        dragging = false;
        freezeProc.running = true;
    }
    function close() { active = false; dragging = false; }
    function cancel() {
        close();
        if (!frozenPath) return;
        discardProc.command = ["bash", Paths.scripts + "/screenshot.sh", "--discard", frozenPath];
        discardProc.running = true;
        frozenPath = "";
    }
    function commit() {
        if (selW < 5 || selH < 5) { cancel(); return; }
        const region = Math.round(selX) + "," + Math.round(selY) + " "
                     + Math.round(selW) + "x" + Math.round(selH);
        captureProc.command = ["bash", Paths.scripts + "/screenshot.sh", "--from", frozenPath, region];
        captureProc.running = true;
        frozenPath = "";
        close();
    }

    // Grab the screen first, then open the overlay over it.
    Process {
        id: freezeProc
        command: ["bash", Paths.scripts + "/screenshot.sh", "--freeze"]
        running: false
        stdout: StdioCollector {
            onStreamFinished: {
                const path = text.trim();
                if (!path) return;
                root.frozenPath = path;
                root.active = true;
            }
        }
    }

    Process {
        id: discardProc
        command: []
        running: false
    }

    // Capture stdout (the saved path) so we can hand it to the
    // ScreenshotActions modal once the file is on disk.
    Process {
        id: captureProc
        command: []
        running: false
        stdout: StdioCollector {
            onStreamFinished: {
                const path = text.trim();
                if (path && settingsStore.shotActions) screenshotActions.show(path);
            }
        }
    }

    // One overlay per screen. Each translates local mouse coords to global
    // Hyprland coords using its screen.x / screen.y offset.
    LazyView {
        shown: root.active
        Variants {
            model: Quickshell.screens
            PanelWindow {
                id: overlay
                required property var modelData
                screen: modelData
                visible: root.active
                color: "transparent"
                anchors { top: true; bottom: true; left: true; right: true }
                WlrLayershell.exclusionMode: ExclusionMode.Ignore
                WlrLayershell.layer: WlrLayer.Overlay
                WlrLayershell.keyboardFocus: root.active
                    ? WlrKeyboardFocus.Exclusive
                    : WlrKeyboardFocus.None

                readonly property int ox: modelData.x
                readonly property int oy: modelData.y

                // This screen's part of the frozen image.
                Item {
                    anchors.fill: parent
                    clip: true
                    Image {
                        x: root.layoutLeft - overlay.ox
                        y: root.layoutTop - overlay.oy
                        width: root.layoutWidth
                        height: root.layoutHeight
                        source: root.frozenPath ? "file://" + root.frozenPath : ""
                        cache: false
                        asynchronous: false
                        smooth: true
                    }
                }

                // Dim everything except the selection rectangle. We draw 4
                // dim rects (top/left/right/bottom of selection) instead of
                // one full-screen dim with a "cutout" because QML has no
                // composite-subtract primitive.
                Rectangle {
                    // Top dim
                    anchors { left: parent.left; right: parent.right; top: parent.top }
                    height: Math.max(0, root.selY - overlay.oy)
                    color: Theme.alpha(Theme.scrim, 0.5)
                    visible: root.dragging
                }
                Rectangle {
                    // Bottom dim
                    anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
                    height: Math.max(0, (overlay.height + overlay.oy) - (root.selY + root.selH))
                    color: Theme.alpha(Theme.scrim, 0.5)
                    visible: root.dragging
                }
                Rectangle {
                    // Left dim
                    anchors { left: parent.left; top: parent.top; bottom: parent.bottom }
                    width: Math.max(0, root.selX - overlay.ox)
                    color: Theme.alpha(Theme.scrim, 0.5)
                    visible: root.dragging
                }
                Rectangle {
                    // Right dim
                    anchors { right: parent.right; top: parent.top; bottom: parent.bottom }
                    width: Math.max(0, (overlay.width + overlay.ox) - (root.selX + root.selW))
                    color: Theme.alpha(Theme.scrim, 0.5)
                    visible: root.dragging
                }
                // Idle dim (whole screen) before drag starts.
                Rectangle {
                    anchors.fill: parent
                    color: Theme.alpha(Theme.scrim, 0.4)
                    visible: !root.dragging
                }

                // Selection outline.
                Rectangle {
                    visible: root.dragging
                    x: root.selX - overlay.ox
                    y: root.selY - overlay.oy
                    width: root.selW
                    height: root.selH
                    color: "transparent"
                    border.color: Theme.accent.blue
                    border.width: 2
                }

                // Dimensions tooltip — anchored just below the selection,
                // flipped above if it would clip off-screen.
                Rectangle {
                    visible: root.dragging && root.selW > 0
                    x: Math.min(overlay.width - implicitWidth - 6,
                                Math.max(6, (root.selX - overlay.ox) + root.selW - implicitWidth))
                    y: {
                        const below = (root.selY - overlay.oy) + root.selH + 6;
                        return below + implicitHeight < overlay.height
                            ? below
                            : (root.selY - overlay.oy) - implicitHeight - 6;
                    }
                    implicitWidth: dimText.implicitWidth + 14
                    implicitHeight: dimText.implicitHeight + 8
                    radius: 6 * Theme.radiusScale
                    color: Theme.alpha(Theme.scrim, 0.87)
                    border.color: Theme.accent.blue
                    border.width: 1
                    Text {
                        id: dimText
                        anchors.centerIn: parent
                        text: Math.round(root.selW) + " × " + Math.round(root.selH)
                        color: Theme.fg
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.sm
                        font.bold: true
                    }
                }

                // Hint text shown before drag begins.
                Text {
                    visible: !root.dragging
                    anchors.centerIn: parent
                    text: "Click and drag to select region · Esc to cancel"
                    color: Theme.fg
                    font.family: Theme.font
                    font.pixelSize: Theme.fontSize.md
                    font.bold: true
                }

                FocusScope {
                    anchors.fill: parent
                    focus: root.active
                    Keys.onPressed: (e) => {
                        if (e.key === Qt.Key_Escape) { root.cancel(); e.accepted = true; }
                        else if (e.key === Qt.Key_Return || e.key === Qt.Key_Enter) {
                            root.commit(); e.accepted = true;
                        }
                    }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.CrossCursor
                        acceptedButtons: Qt.LeftButton | Qt.RightButton
                        onPressed: (e) => {
                            if (e.button === Qt.RightButton) { root.cancel(); return; }
                            root.startX = e.x + overlay.ox;
                            root.startY = e.y + overlay.oy;
                            root.curX = root.startX;
                            root.curY = root.startY;
                            root.dragging = true;
                        }
                        onPositionChanged: (e) => {
                            if (root.dragging) {
                                root.curX = e.x + overlay.ox;
                                root.curY = e.y + overlay.oy;
                            }
                        }
                        onReleased: { if (root.dragging) root.commit(); }
                    }
                }
            }
        }
    }
}
