// One output or input device in the Sound popup, drawn like a Wi-Fi or
// Bluetooth row: round kind badge, name with the device kind under it, a
// check on the default device. Click makes it the default. A Bluetooth
// output also has a round "Fix audio" button (↻): the owner runs it and says
// how it is going through `fixState`, because the row itself is rebuilt while
// the device switches off and on.
import QtQuick
import QtQuick.Layouts

Rectangle {
    id: arow
    property var node
    property string glyph: "󰓃"
    property string kind: ""
    property color accent: Theme.accentPrimary
    property bool isActive: false
    property bool highlighted: false
    // Fix audio: shown when `fixable`; `fixState` is "", "running" or "failed".
    property bool fixable: false
    property string fixState: ""
    readonly property bool fixRunning: fixState === "running"
    signal picked()
    signal hovered()
    signal fixRequested()

    Layout.fillWidth: true
    implicitHeight: 52
    radius: 10 * Theme.radiusScale
    color: arow.highlighted ? Theme.bgActive : (rowMa.containsMouse ? Theme.bgHover : "transparent")
    scale: rowMa.pressed ? 0.985 : 1.0
    Behavior on color { ColorAnimation  { duration: Theme.duration.fast } }
    Behavior on scale { NumberAnimation { duration: Theme.duration.fast; easing.type: Theme.easing.standard } }

    // Selection / default-device accent rail.
    Rectangle {
        anchors.left: parent.left
        anchors.verticalCenter: parent.verticalCenter
        width: 3
        height: parent.height - 18
        radius: 1.5 * Theme.radiusScale
        color: arow.accent
        opacity: arow.isActive ? 1.0 : (arow.highlighted ? 0.8 : 0.0)
        Behavior on opacity { NumberAnimation { duration: Theme.duration.fast } }
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Theme.spacing.lg
        anchors.rightMargin: Theme.spacing.md
        spacing: Theme.spacing.lg

        Rectangle {
            Layout.preferredWidth: 36
            Layout.preferredHeight: 36
            radius: width / 2
            color: arow.isActive ? Theme.alpha(arow.accent, 0.2) : Theme.bgInset
            border.color: arow.isActive ? arow.accent : Theme.borderStrong
            border.width: 1
            Behavior on color { ColorAnimation { duration: Theme.duration.normal } }
            Text {
                anchors.centerIn: parent
                text: arow.glyph
                color: arow.isActive ? Qt.lighter(arow.accent, 1.15) : Theme.mutedDeep
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.lg
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 1
            Text {
                Layout.fillWidth: true
                text: arow.node ? (arow.node.nickname || arow.node.description || arow.node.name || "") : ""
                textFormat: Text.PlainText   // external text: never render markup
                color: arow.isActive ? Theme.fg : Theme.fgMuted
                elide: Text.ElideRight
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.md
                font.bold: arow.isActive
            }
            Text {
                // The line under the name doubles as the Fix audio hint and status.
                text: arow.fixRunning ? "Fixing audio…"
                    : arow.fixState === "failed" ? "Fix audio failed"
                    : fixMa.containsMouse ? "Fix audio"
                    : arow.kind
                color: arow.fixRunning ? Theme.accent.yellow
                    : arow.fixState === "failed" ? Theme.accent.redSoft
                    : fixMa.containsMouse ? Theme.fgMuted
                    : Theme.muted
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.sm
            }
        }

        Text {
            text: "󰄬"
            visible: arow.isActive
            color: arow.accent
            font.family: Theme.font
            font.pixelSize: Theme.fontSize.md
        }

        // Fix audio (Bluetooth outputs): switches the card off and on again.
        Rectangle {
            id: fixBtn
            visible: arow.fixable
            Layout.preferredWidth: 28
            Layout.preferredHeight: 28
            radius: width / 2
            color: fixMa.containsMouse && !arow.fixRunning ? Theme.bgActive : Theme.bgInset
            border.color: fixMa.containsMouse && !arow.fixRunning ? Theme.accentPrimary : Theme.borderStrong
            border.width: 1
            Behavior on color { ColorAnimation { duration: Theme.duration.fast } }
            Behavior on border.color { ColorAnimation { duration: Theme.duration.fast } }
            Text {
                anchors.centerIn: parent
                visible: !arow.fixRunning
                text: "󰑐"
                color: fixMa.containsMouse ? Theme.accentPrimary : Theme.muted
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.md
                Behavior on color { ColorAnimation { duration: Theme.duration.fast } }
            }
            Spinner {
                anchors.centerIn: parent
                visible: arow.fixRunning
                implicitWidth: 14
                implicitHeight: 14
            }
            MouseArea {
                id: fixMa
                anchors.fill: parent
                enabled: !arow.fixRunning
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: arow.fixRequested()
            }
        }
    }

    MouseArea {
        id: rowMa
        anchors.fill: parent
        z: -1   // under the Fix audio button, which has its own click
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: arow.picked()
        onContainsMouseChanged: if (containsMouse) arow.hovered()
    }
}
