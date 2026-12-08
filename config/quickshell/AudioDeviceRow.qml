// One output or input device in the Sound popup, drawn like a Wi-Fi or
// Bluetooth row: round kind badge, name with the device kind under it, a
// check on the default device. Click makes it the default.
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
    signal picked()
    signal hovered()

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
                text: arow.kind
                color: Theme.muted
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
    }

    MouseArea {
        id: rowMa
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: arow.picked()
        onContainsMouseChanged: if (containsMouse) arow.hovered()
    }
}
