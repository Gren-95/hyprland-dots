// One volume line of the Sound popup, drawn like a Wi-Fi or Bluetooth row:
// a round badge (an app icon or a glyph) that mutes on click, an optional
// name with a sub-label above the slider, and the level on the right.
// Used for the output, the input and every app stream.
import QtQuick
import QtQuick.Layouts

Rectangle {
    id: line
    property string glyph: "󰕾"
    property string iconSource: ""        // app icon file (file://); the glyph shows when empty
    property string label: ""
    property string sublabel: ""
    property real volume: 0
    property bool muted: false
    property color accent: Theme.accentPrimary
    // Keyboard cursor is on this line: tint it, show the rail and the slider thumb.
    property bool highlighted: false
    signal moved(real value)
    signal muteToggled()
    signal hovered()

    Layout.fillWidth: true
    implicitHeight: Math.max(52, body.implicitHeight + 16)
    radius: 10 * Theme.radiusScale
    color: line.highlighted ? Theme.bgActive : (hov.hovered ? Theme.bgHover : "transparent")
    Behavior on color { ColorAnimation { duration: Theme.duration.fast } }
    HoverHandler { id: hov; onHoveredChanged: if (hovered) line.hovered() }

    // Selection rail.
    Rectangle {
        anchors.left: parent.left
        anchors.verticalCenter: parent.verticalCenter
        width: 3
        height: parent.height - 18
        radius: 1.5 * Theme.radiusScale
        color: line.accent
        opacity: line.highlighted ? 0.8 : 0.0
        Behavior on opacity { NumberAnimation { duration: Theme.duration.fast } }
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Theme.spacing.lg
        anchors.rightMargin: Theme.spacing.md
        spacing: Theme.spacing.lg

        // Badge = mute button: the app's icon when it has one, else a glyph;
        // a muted line always shows the red muted glyph.
        Rectangle {
            Layout.preferredWidth: 36
            Layout.preferredHeight: 36
            radius: width / 2
            scale: muteMa.pressed ? 0.9 : 1.0
            color: line.muted ? Theme.alpha(Theme.accent.red, 0.16)
                 : (muteMa.containsMouse ? Theme.bgActive : Theme.alpha(line.accent, 0.2))
            border.color: line.muted ? Theme.accent.red : line.accent
            border.width: 1
            Behavior on color { ColorAnimation { duration: Theme.duration.normal } }
            Behavior on scale { NumberAnimation { duration: Theme.duration.fast; easing.type: Theme.easing.standard } }
            // A plain Image on a file path: Quickshell's IconImage drew
            // nothing when its source arrived through a binding.
            Image {
                anchors.centerIn: parent
                width: 22
                height: 22
                sourceSize.width: 44
                sourceSize.height: 44
                visible: line.iconSource !== "" && !line.muted
                source: line.iconSource
                asynchronous: true
            }
            Text {
                anchors.centerIn: parent
                visible: line.iconSource === "" || line.muted
                text: line.muted ? "󰝟" : line.glyph
                color: line.muted ? Theme.accent.red : Qt.lighter(line.accent, 1.15)
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.lg
            }
            MouseArea {
                id: muteMa
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: line.muteToggled()
            }
        }

        ColumnLayout {
            id: body
            Layout.fillWidth: true
            spacing: 4
            RowLayout {
                Layout.fillWidth: true
                visible: line.label !== ""
                spacing: Theme.spacing.sm
                Text {
                    text: line.label
                    textFormat: Text.PlainText   // external text: never render markup
                    color: line.muted ? Theme.mutedDeep : Theme.fg
                    font.family: Theme.font
                    font.pixelSize: Theme.fontSize.base
                    font.bold: true
                    elide: Text.ElideRight
                    Layout.maximumWidth: body.width * 0.5
                }
                Text {
                    Layout.fillWidth: true
                    text: line.sublabel
                    textFormat: Text.PlainText   // external text: never render markup
                    color: Theme.mutedDeep
                    font.family: Theme.font
                    font.pixelSize: Theme.fontSize.xs
                    elide: Text.ElideRight
                }
            }
            VolumeSlider {
                Layout.fillWidth: true
                implicitHeight: 14
                value: line.volume
                accent: line.accent
                muted: line.muted
                showThumb: line.highlighted
                border.width: 0
                onMoved: line.moved(value)
            }
        }

        Text {
            Layout.preferredWidth: 44
            horizontalAlignment: Text.AlignRight
            text: line.muted ? "Muted" : Math.round(line.volume * 100) + "%"
            color: line.muted ? Theme.accent.red : Theme.fgMuted
            font.family: Theme.font
            font.pixelSize: Theme.fontSize.sm
            font.bold: true
        }
    }
}
